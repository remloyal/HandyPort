//! 串口 / USB HID 的设备枚举、打开与后台收发线程。

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpui::Waker;
use hidapi::{DeviceInfo, HidApi, HidDevice};
use serde::{Deserialize, Serialize};
use serialport::{DataBits, FlowControl, Parity, SerialPort, SerialPortType, StopBits};

/// UI 线程每帧把最新的 Waker 放进槽里，后台线程通过它唤醒重绘。
pub type WakeSlot = Arc<Mutex<Option<Waker>>>;

pub fn wake_ui(slot: &WakeSlot) {
    if let Ok(guard) = slot.lock() {
        if let Some(waker) = guard.as_ref() {
            waker.wake();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParityKind {
    None,
    Odd,
    Even,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopBitsKind {
    One,
    Two,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlowKind {
    None,
    RtsCts,
    XonXoff,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ComConfig {
    pub port_name: String,
    pub baud: u32,
    pub data_bits: u8,
    pub parity: ParityKind,
    pub stop_bits: StopBitsKind,
    pub flow: FlowKind,
    pub dtr: bool,
    pub rts: bool,
}

impl Default for ComConfig {
    fn default() -> Self {
        Self {
            port_name: String::new(),
            baud: 115200,
            data_bits: 8,
            parity: ParityKind::None,
            stop_bits: StopBitsKind::One,
            flow: FlowKind::None,
            dtr: false,
            rts: false,
        }
    }
}

impl ComConfig {
    /// 串口参数简述，如 `COM3 @ 115200 8N1`。
    pub fn params(&self) -> String {
        let parity = match self.parity {
            ParityKind::None => "N",
            ParityKind::Odd => "O",
            ParityKind::Even => "E",
        };
        let stop = match self.stop_bits {
            StopBitsKind::One => "1",
            StopBitsKind::Two => "2",
        };
        let flow = match self.flow {
            FlowKind::None => String::new(),
            FlowKind::RtsCts => " RTS/CTS".to_string(),
            FlowKind::XonXoff => " XON/XOFF".to_string(),
        };
        format!("@ {} {}{}{}{}", self.baud, self.data_bits, parity, stop, flow)
    }

    pub fn summary(&self) -> String {
        format!("{} {}", self.port_name, self.params())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum NetMode {
    #[default]
    TcpClient,
    TcpServer,
    Udp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct NetConfig {
    pub mode: NetMode,
    pub host: String,
    pub port: u16,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            mode: NetMode::TcpClient,
            host: "127.0.0.1".to_string(),
            port: 8080,
        }
    }
}

impl NetConfig {
    /// 网络参数简述，如 `TCP 客户端 127.0.0.1:8080`。
    pub fn summary(&self) -> String {
        let mode = match self.mode {
            NetMode::TcpClient => "TCP 客户端",
            NetMode::TcpServer => "TCP 服务端",
            NetMode::Udp => "UDP",
        };
        format!("{mode} {}:{}", self.host.trim(), self.port)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct HidConfig {
    /// 设备 path（字符串形式），用于在刷新后重新匹配设备。
    pub device_path: String,
    /// 输出报告 ID；编号报告使用设备描述符中的 ID，无编号报告为 0。
    pub report_id: u8,
    /// 接收的 ASCII 显示是否裁掉定长报告的尾部填充（0x00 视为字符串结束，并去掉尾部 0xFF）。
    pub trim_padding: bool,
    /// 描述符解析失败时手动指定的输出报告总长度（含报告 ID）；0 = 交给系统。
    pub output_len_override: u32,
}

impl Default for HidConfig {
    fn default() -> Self {
        Self {
            device_path: String::new(),
            report_id: 1,
            trim_padding: true,
            output_len_override: 0,
        }
    }
}

/// 从 HID 报告描述符解析出的报告布局。
#[derive(Clone, Debug, Default)]
pub struct HidReportInfo {
    /// 是否使用编号报告（描述符中出现过 Report ID 项）。
    pub numbered: bool,
    /// 各报告 ID 的输入报告位数（含常量填充位）。
    pub input_bits: BTreeMap<u8, usize>,
    /// 各报告 ID 的输出报告位数（含常量填充位）。
    pub output_bits: BTreeMap<u8, usize>,
}

impl HidReportInfo {
    pub fn input_ids(&self) -> Vec<u8> {
        self.input_bits.keys().copied().collect()
    }

    pub fn output_ids(&self) -> Vec<u8> {
        self.output_bits.keys().copied().collect()
    }

    /// 输出报告负载字节数（不含报告 ID 字节）。
    pub fn output_len(&self, id: u8) -> Option<usize> {
        self.output_bits.get(&id).map(|bits| bits.div_ceil(8))
    }

    /// 传给 `hidapi::HidDevice::write` 的整份报告长度（含首字节报告 ID）。
    pub fn output_report_len(&self, id: u8) -> Option<usize> {
        self.output_len(id).map(|len| len + 1)
    }

    /// 形如 `输入: ID 1 (8 B)；输出: ID 1 (8 B)` 的说明。
    pub fn summary(&self) -> String {
        fn part(prefix: &str, bits: &BTreeMap<u8, usize>, numbered: bool) -> String {
            if bits.is_empty() {
                return format!("{prefix}: 无");
            }
            let items: Vec<String> = bits
                .iter()
                .map(|(id, bits)| {
                    let bytes = bits.div_ceil(8);
                    if numbered {
                        format!("ID {id} ({bytes} B)")
                    } else {
                        format!("{bytes} B")
                    }
                })
                .collect();
            format!("{prefix}: {}", items.join(" / "))
        }
        format!(
            "{}；{}",
            part("输入", &self.input_bits, self.numbered),
            part("输出", &self.output_bits, self.numbered)
        )
    }
}

/// 解析 HID 报告描述符，统计各报告 ID 的输入/输出位数。
pub fn parse_report_descriptor(desc: &[u8]) -> HidReportInfo {
    let mut info = HidReportInfo::default();
    let mut report_size = 0usize;
    let mut report_count = 0usize;
    let mut report_id = 0u8;
    let mut index = 0usize;
    while index < desc.len() {
        let prefix = desc[index];
        if prefix == 0xFE {
            // 长项：0xFE, bDataSize, bLongItemTag, data...
            if index + 3 > desc.len() {
                break;
            }
            index += 3 + desc[index + 1] as usize;
            continue;
        }
        let size = match prefix & 0x03 {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        if index + 1 + size > desc.len() {
            break;
        }
        let mut value = 0usize;
        for (offset, &byte) in desc[index + 1..index + 1 + size].iter().enumerate() {
            value |= (byte as usize) << (8 * offset);
        }
        let kind = (prefix >> 2) & 0x03;
        let tag = (prefix >> 4) & 0x0F;
        match (kind, tag) {
            (1, 7) => report_size = value,  // Report Size
            (1, 8) => {
                // Report ID
                report_id = value as u8;
                info.numbered = true;
            }
            (1, 9) => report_count = value, // Report Count
            (0, 8) => {
                // Input
                *info.input_bits.entry(report_id).or_insert(0) +=
                    report_size.saturating_mul(report_count);
            }
            (0, 9) => {
                // Output
                *info.output_bits.entry(report_id).or_insert(0) +=
                    report_size.saturating_mul(report_count);
            }
            _ => {}
        }
        index += 1 + size;
    }
    info
}

/// 读取并解析已打开设备的报告描述符。
pub fn read_hid_report_info(device: &HidDevice) -> Option<HidReportInfo> {
    let mut buf = vec![0u8; 4096];
    let len = device.get_report_descriptor(&mut buf).ok()?;
    if len == 0 {
        return None;
    }
    let info = parse_report_descriptor(&buf[..len]);
    if info.input_bits.is_empty() && info.output_bits.is_empty() {
        None
    } else {
        Some(info)
    }
}

#[derive(Clone)]
pub struct PortEntry {
    pub name: String,
    pub label: String,
}

#[derive(Clone)]
pub struct HidEntry {
    pub info: DeviceInfo,
    pub path_key: String,
    pub label: String,
    /// 键盘、鼠标、消费类等系统设备，默认隐藏。
    pub system: bool,
}

pub fn list_ports() -> Vec<PortEntry> {
    let mut ports: Vec<PortEntry> = match serialport::available_ports() {
        Ok(list) => list
            .into_iter()
            .map(|p| {
                let label = match &p.port_type {
                    SerialPortType::UsbPort(usb) => {
                        let product = match &usb.product {
                            Some(name) => format!(" {name}"),
                            None => String::new(),
                        };
                        format!("{} (USB {:04X}:{:04X}{})", p.port_name, usb.vid, usb.pid, product)
                    }
                    _ => p.port_name.clone(),
                };
                PortEntry { name: p.port_name, label }
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    ports.sort_by(|a, b| port_sort_key(&a.name).cmp(&port_sort_key(&b.name)));
    ports
}

/// COM2 排在 COM10 前面。
fn port_sort_key(name: &str) -> (String, u32) {
    let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = &name[prefix.len()..];
    (prefix.to_string(), number.parse().unwrap_or(0))
}

pub fn list_hid_devices() -> Result<Vec<HidEntry>, String> {
    let api = HidApi::new().map_err(|e| format!("HID 初始化失败: {e}"))?;
    let mut entries: Vec<HidEntry> = api
        .device_list()
        .map(|info| {
            let product = info.product_string().unwrap_or("未知设备").to_string();
            let serial = match info.serial_number() {
                Some(sn) => format!(" SN:{sn}"),
                None => String::new(),
            };
            let label = format!(
                "{:04X}:{:04X} {} [UP:{:02X} U:{:02X}]{}",
                info.vendor_id(),
                info.product_id(),
                product,
                info.usage_page(),
                info.usage(),
                serial
            );
            HidEntry {
                info: info.clone(),
                path_key: info.path().to_string_lossy().into_owned(),
                label,
                system: is_system_hid(info.usage_page(), info.usage()),
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        (a.info.vendor_id(), a.info.product_id(), a.path_key.as_str())
            .cmp(&(b.info.vendor_id(), b.info.product_id(), b.path_key.as_str()))
    });
    Ok(entries)
}

fn is_system_hid(usage_page: u16, usage: u16) -> bool {
    matches!(
        (usage_page, usage),
        (0x01, 0x02) | (0x01, 0x06) | (0x01, 0x80) | (0x0C, _)
    )
}

pub fn parse_hex_u16(text: &str) -> Option<u16> {
    let t = text.trim().trim_start_matches("0x").trim_start_matches("0X");
    if t.is_empty() {
        None
    } else {
        u16::from_str_radix(t, 16).ok()
    }
}

pub fn open_com(cfg: &ComConfig) -> Result<Box<dyn SerialPort>, String> {
    if cfg.port_name.trim().is_empty() {
        return Err("未选择串口".to_string());
    }
    let mut port = serialport::new(&cfg.port_name, cfg.baud)
        .data_bits(match cfg.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            _ => DataBits::Eight,
        })
        .parity(match cfg.parity {
            ParityKind::None => Parity::None,
            ParityKind::Odd => Parity::Odd,
            ParityKind::Even => Parity::Even,
        })
        .stop_bits(match cfg.stop_bits {
            StopBitsKind::One => StopBits::One,
            StopBitsKind::Two => StopBits::Two,
        })
        .flow_control(match cfg.flow {
            FlowKind::None => FlowControl::None,
            FlowKind::RtsCts => FlowControl::Hardware,
            FlowKind::XonXoff => FlowControl::Software,
        })
        .timeout(Duration::from_millis(10))
        .open()
        .map_err(|e| format!("打开 {} 失败: {e}", cfg.port_name))?;
    // 部分虚拟串口不支持控制信号，设置失败不影响打开。
    let _ = port.write_data_terminal_ready(cfg.dtr);
    let _ = port.write_request_to_send(cfg.rts);
    Ok(port)
}

pub fn open_hid(info: &DeviceInfo) -> Result<HidDevice, String> {
    let api = HidApi::new().map_err(|e| format!("HID 初始化失败: {e}"))?;
    info.open_device(&api)
        .map_err(|e| format!("打开 HID 设备失败: {e}"))
}

pub enum WorkerCmd {
    Write(Vec<u8>),
    SetDtr(bool),
    SetRts(bool),
    GetFeature(u8),
    SetFeature(u8, Vec<u8>),
    Stop,
}

pub enum WorkerEvent {
    Data(Vec<u8>),
    /// 非致命错误（如写入失败、控制信号设置失败），连接仍保持。
    Notice(String),
    /// 普通提示信息（如 Feature 报告操作结果）。
    Info(String),
    /// HID Feature 报告读取结果：(报告 ID, 原始字节)。
    FeatureData(u8, Vec<u8>),
    /// 串口输入信号线状态位：bit0 CTS、bit1 DSR、bit2 CD、bit3 RI。
    Signals(u8),
    /// 致命错误，随后会收到 Closed。
    Error(String),
    Closed,
}

/// 组装 HID 输出报告：首字节为报告 ID，`total_len` 为整份报告长度时截断或补零。
pub fn build_hid_report(report_id: u8, data: &[u8], total_len: Option<usize>) -> Vec<u8> {
    let mut report = Vec::with_capacity(total_len.unwrap_or(1 + data.len()));
    report.push(report_id);
    report.extend_from_slice(data);
    if let Some(target) = total_len {
        if report.len() < target {
            report.resize(target, 0);
        } else if report.len() > target {
            report.truncate(target);
        }
    }
    report
}

pub fn spawn_com_worker(
    mut port: Box<dyn SerialPort>,
    cmds: Receiver<WorkerCmd>,
    events: Sender<WorkerEvent>,
    wake_slot: WakeSlot,
) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut last_signals: Option<u8> = None;
        let mut last_poll = Instant::now();
        'outer: loop {
            loop {
                match cmds.try_recv() {
                    Ok(WorkerCmd::Write(data)) => {
                        if let Err(e) = port.write_all(&data).and_then(|()| port.flush()) {
                            let _ = events.send(WorkerEvent::Error(format!("写入失败: {e}")));
                            let _ = events.send(WorkerEvent::Closed);
                            wake_ui(&wake_slot);
                            break 'outer;
                        }
                    }
                    Ok(WorkerCmd::SetDtr(v)) => {
                        if let Err(e) = port.write_data_terminal_ready(v) {
                            let _ = events.send(WorkerEvent::Notice(format!("设置 DTR 失败: {e}")));
                            wake_ui(&wake_slot);
                        }
                    }
                    Ok(WorkerCmd::SetRts(v)) => {
                        if let Err(e) = port.write_request_to_send(v) {
                            let _ = events.send(WorkerEvent::Notice(format!("设置 RTS 失败: {e}")));
                            wake_ui(&wake_slot);
                        }
                    }
                    Ok(WorkerCmd::GetFeature(_)) | Ok(WorkerCmd::SetFeature(_, _)) => {}
                    Ok(WorkerCmd::Stop) => {
                        let _ = events.send(WorkerEvent::Closed);
                        wake_ui(&wake_slot);
                        break 'outer;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break 'outer,
                }
            }

            match port.read(&mut buf) {
                Ok(0) => {}
                Ok(n) => {
                    let _ = events.send(WorkerEvent::Data(buf[..n].to_vec()));
                    wake_ui(&wake_slot);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(e) => {
                    let _ = events.send(WorkerEvent::Error(format!("读取失败: {e}")));
                    let _ = events.send(WorkerEvent::Closed);
                    wake_ui(&wake_slot);
                    break;
                }
            }

            // 每 200ms 轮询一次输入信号线，状态变化时才通知 UI
            if last_poll.elapsed() >= Duration::from_millis(200) {
                let bits = (port.read_clear_to_send().unwrap_or(false) as u8)
                    | ((port.read_data_set_ready().unwrap_or(false) as u8) << 1)
                    | ((port.read_carrier_detect().unwrap_or(false) as u8) << 2)
                    | ((port.read_ring_indicator().unwrap_or(false) as u8) << 3);
                if last_signals != Some(bits) {
                    last_signals = Some(bits);
                    let _ = events.send(WorkerEvent::Signals(bits));
                    wake_ui(&wake_slot);
                }
                last_poll = Instant::now();
            }
        }
    });
}

pub fn spawn_hid_worker(
    device: HidDevice,
    report_id: u8,
    output_len: Option<usize>,
    cmds: Receiver<WorkerCmd>,
    events: Sender<WorkerEvent>,
    wake_slot: WakeSlot,
) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        'outer: loop {
            loop {
                match cmds.try_recv() {
                    Ok(WorkerCmd::Write(data)) => {
                        let report = build_hid_report(report_id, &data, output_len);
                        if let Err(e) = device.write(&report) {
                            let _ = events.send(WorkerEvent::Notice(format!("HID 写入失败: {e}")));
                            wake_ui(&wake_slot);
                        }
                    }
                    // HID 不支持 DTR/RTS，忽略。
                    Ok(WorkerCmd::SetDtr(_)) | Ok(WorkerCmd::SetRts(_)) => {}
                    Ok(WorkerCmd::GetFeature(report_id)) => {
                        let mut feature = vec![0u8; 4096];
                        feature[0] = report_id;
                        match device.get_feature_report(&mut feature) {
                            Ok(n) => {
                                let data = feature[..n.min(feature.len())].to_vec();
                                let _ = events.send(WorkerEvent::FeatureData(report_id, data));
                            }
                            Err(e) => {
                                let _ = events.send(WorkerEvent::Notice(format!(
                                    "读取 Feature 报告失败: {e}"
                                )));
                            }
                        }
                        wake_ui(&wake_slot);
                    }
                    Ok(WorkerCmd::SetFeature(report_id, data)) => {
                        let mut report = Vec::with_capacity(1 + data.len());
                        report.push(report_id);
                        report.extend_from_slice(&data);
                        match device.send_feature_report(&report) {
                            Ok(()) => {
                                let _ = events.send(WorkerEvent::Info(format!(
                                    "Feature 报告(ID {report_id})已写入 {} 字节",
                                    data.len()
                                )));
                            }
                            Err(e) => {
                                let _ = events.send(WorkerEvent::Notice(format!(
                                    "写入 Feature 报告失败: {e}"
                                )));
                            }
                        }
                        wake_ui(&wake_slot);
                    }
                    Ok(WorkerCmd::Stop) => {
                        let _ = events.send(WorkerEvent::Closed);
                        wake_ui(&wake_slot);
                        break 'outer;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break 'outer,
                }
            }

            match device.read_timeout(&mut buf, 10) {
                Ok(0) => {}
                Ok(n) => {
                    let _ = events.send(WorkerEvent::Data(buf[..n].to_vec()));
                    wake_ui(&wake_slot);
                }
                Err(e) => {
                    let _ = events.send(WorkerEvent::Error(format!("HID 读取失败: {e}")));
                    let _ = events.send(WorkerEvent::Closed);
                    wake_ui(&wake_slot);
                    break;
                }
            }
        }
    });
}

/// 已打开的网络连接句柄，由后台线程接管。
pub enum NetHandle {
    TcpClient(TcpStream),
    TcpServer(TcpListener),
    Udp(UdpSocket, SocketAddr),
}

fn resolve_net_addr(host: &str, port: u16) -> Result<SocketAddr, String> {
    (host.trim(), port)
        .to_socket_addrs()
        .map_err(|e| format!("解析地址失败: {e}"))?
        .next()
        .ok_or_else(|| "无法解析地址".to_string())
}

fn is_timeout(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

fn configure_stream(stream: &TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_nodelay(true);
}

pub fn open_net(config: &NetConfig) -> Result<NetHandle, String> {
    let host = config.host.trim();
    if host.is_empty() {
        return Err("主机地址不能为空".to_string());
    }
    match config.mode {
        NetMode::TcpClient => {
            let addr = resolve_net_addr(host, config.port)?;
            let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
                .map_err(|e| format!("连接 {host}:{} 失败: {e}", config.port))?;
            configure_stream(&stream);
            Ok(NetHandle::TcpClient(stream))
        }
        NetMode::TcpServer => {
            let listener = TcpListener::bind((host, config.port))
                .map_err(|e| format!("监听 {host}:{} 失败: {e}", config.port))?;
            listener
                .set_nonblocking(true)
                .map_err(|e| format!("设置非阻塞失败: {e}"))?;
            Ok(NetHandle::TcpServer(listener))
        }
        NetMode::Udp => {
            let remote = resolve_net_addr(host, config.port)?;
            let socket =
                UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("绑定 UDP 失败: {e}"))?;
            socket
                .set_read_timeout(Some(Duration::from_millis(10)))
                .map_err(|e| format!("设置超时失败: {e}"))?;
            Ok(NetHandle::Udp(socket, remote))
        }
    }
}

pub fn spawn_net_worker(
    handle: NetHandle,
    cmds: Receiver<WorkerCmd>,
    events: Sender<WorkerEvent>,
    wake_slot: WakeSlot,
) {
    match handle {
        NetHandle::TcpClient(stream) => spawn_tcp_client_worker(stream, cmds, events, wake_slot),
        NetHandle::TcpServer(listener) => {
            spawn_tcp_server_worker(listener, cmds, events, wake_slot)
        }
        NetHandle::Udp(socket, remote) => spawn_udp_worker(socket, remote, cmds, events, wake_slot),
    }
}

fn spawn_tcp_client_worker(
    mut stream: TcpStream,
    cmds: Receiver<WorkerCmd>,
    events: Sender<WorkerEvent>,
    wake_slot: WakeSlot,
) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        'outer: loop {
            loop {
                match cmds.try_recv() {
                    Ok(WorkerCmd::Write(data)) => {
                        if let Err(e) = stream.write_all(&data).and_then(|()| stream.flush()) {
                            let _ = events.send(WorkerEvent::Error(format!("写入失败: {e}")));
                            let _ = events.send(WorkerEvent::Closed);
                            wake_ui(&wake_slot);
                            break 'outer;
                        }
                    }
                    // 网络连接不支持控制信号与 Feature 报告，忽略。
                    Ok(WorkerCmd::SetDtr(_))
                    | Ok(WorkerCmd::SetRts(_))
                    | Ok(WorkerCmd::GetFeature(_))
                    | Ok(WorkerCmd::SetFeature(_, _)) => {}
                    Ok(WorkerCmd::Stop) => {
                        let _ = events.send(WorkerEvent::Closed);
                        wake_ui(&wake_slot);
                        break 'outer;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break 'outer,
                }
            }

            match stream.read(&mut buf) {
                Ok(0) => {
                    let _ = events.send(WorkerEvent::Error("对端已关闭连接".to_string()));
                    let _ = events.send(WorkerEvent::Closed);
                    wake_ui(&wake_slot);
                    break;
                }
                Ok(n) => {
                    let _ = events.send(WorkerEvent::Data(buf[..n].to_vec()));
                    wake_ui(&wake_slot);
                }
                Err(e) if is_timeout(&e) => {}
                Err(e) => {
                    let _ = events.send(WorkerEvent::Error(format!("读取失败: {e}")));
                    let _ = events.send(WorkerEvent::Closed);
                    wake_ui(&wake_slot);
                    break;
                }
            }
        }
    });
}

fn spawn_tcp_server_worker(
    listener: TcpListener,
    cmds: Receiver<WorkerCmd>,
    events: Sender<WorkerEvent>,
    wake_slot: WakeSlot,
) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut stream: Option<TcpStream> = None;
        'outer: loop {
            loop {
                match cmds.try_recv() {
                    Ok(WorkerCmd::Write(data)) => match stream.as_mut() {
                        Some(s) => {
                            if let Err(e) = s.write_all(&data).and_then(|()| s.flush()) {
                                let _ = events.send(WorkerEvent::Notice(format!(
                                    "写入失败，客户端已断开: {e}"
                                )));
                                stream = None;
                            }
                        }
                        None => {
                            let _ = events.send(WorkerEvent::Notice(
                                "尚无客户端连接".to_string(),
                            ));
                        }
                    },
                    Ok(WorkerCmd::SetDtr(_))
                    | Ok(WorkerCmd::SetRts(_))
                    | Ok(WorkerCmd::GetFeature(_))
                    | Ok(WorkerCmd::SetFeature(_, _)) => {}
                    Ok(WorkerCmd::Stop) => {
                        let _ = events.send(WorkerEvent::Closed);
                        wake_ui(&wake_slot);
                        break 'outer;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break 'outer,
                }
            }

            if stream.is_none() {
                match listener.accept() {
                    Ok((s, peer)) => {
                        configure_stream(&s);
                        let _ = events.send(WorkerEvent::Info(format!("客户端已连接: {peer}")));
                        wake_ui(&wake_slot);
                        stream = Some(s);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        let _ = events
                            .send(WorkerEvent::Notice(format!("接受连接失败: {e}")));
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                }
            }

            let mut disconnected = false;
            if let Some(s) = stream.as_mut() {
                match s.read(&mut buf) {
                    Ok(0) => {
                        let _ = events.send(WorkerEvent::Notice("客户端已断开".to_string()));
                        disconnected = true;
                    }
                    Ok(n) => {
                        let _ = events.send(WorkerEvent::Data(buf[..n].to_vec()));
                        wake_ui(&wake_slot);
                    }
                    Err(e) if is_timeout(&e) => {}
                    Err(e) => {
                        let _ = events
                            .send(WorkerEvent::Notice(format!("客户端已断开: {e}")));
                        disconnected = true;
                    }
                }
            }
            if disconnected {
                wake_ui(&wake_slot);
                stream = None;
            }
        }
    });
}

fn spawn_udp_worker(
    socket: UdpSocket,
    remote: SocketAddr,
    cmds: Receiver<WorkerCmd>,
    events: Sender<WorkerEvent>,
    wake_slot: WakeSlot,
) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        'outer: loop {
            loop {
                match cmds.try_recv() {
                    Ok(WorkerCmd::Write(data)) => {
                        if let Err(e) = socket.send_to(&data, remote) {
                            let _ = events
                                .send(WorkerEvent::Notice(format!("UDP 发送失败: {e}")));
                            wake_ui(&wake_slot);
                        }
                    }
                    Ok(WorkerCmd::SetDtr(_))
                    | Ok(WorkerCmd::SetRts(_))
                    | Ok(WorkerCmd::GetFeature(_))
                    | Ok(WorkerCmd::SetFeature(_, _)) => {}
                    Ok(WorkerCmd::Stop) => {
                        let _ = events.send(WorkerEvent::Closed);
                        wake_ui(&wake_slot);
                        break 'outer;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break 'outer,
                }
            }

            match socket.recv_from(&mut buf) {
                Ok((n, _)) => {
                    let _ = events.send(WorkerEvent::Data(buf[..n].to_vec()));
                    wake_ui(&wake_slot);
                }
                Err(e) if is_timeout(&e) => {}
                Err(e) => {
                    let _ = events.send(WorkerEvent::Error(format!("读取失败: {e}")));
                    let _ = events.send(WorkerEvent::Closed);
                    wake_ui(&wake_slot);
                    break;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hid_report_prepends_id_and_pads() {
        assert_eq!(build_hid_report(0, &[1, 2], Some(4)), vec![0, 1, 2, 0]);
        assert_eq!(build_hid_report(2, &[1, 2], None), vec![2, 1, 2]);
        assert_eq!(build_hid_report(0, &[1, 2, 3, 4], Some(3)), vec![0, 1, 2]);
    }

    #[test]
    fn parses_report_descriptor() {
        let desc = [
            0x05, 0x01, // Usage Page (Generic Desktop)
            0x09, 0x06, // Usage (Keyboard)
            0xA1, 0x01, // Collection (Application)
            0x85, 0x01, // Report ID (1)
            0x75, 0x08, // Report Size (8)
            0x95, 0x08, // Report Count (8)
            0x81, 0x02, // Input (Data,Var,Abs)
            0x95, 0x08, // Report Count (8)
            0x91, 0x02, // Output (Data,Var,Abs)
            0xC0, // End Collection
        ];
        let info = parse_report_descriptor(&desc);
        assert!(info.numbered);
        assert_eq!(info.input_ids(), vec![1]);
        assert_eq!(info.input_bits.get(&1), Some(&64));
        assert_eq!(info.output_ids(), vec![1]);
        assert_eq!(info.output_len(1), Some(8));
        assert_eq!(info.output_report_len(1), Some(9));
        assert!(info.summary().contains("ID 1 (8 B)"));

        // 无编号报告且含常量填充位：3 + 5 位合计 8 位 = 1 字节
        let unnumbered = [
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x01, 0x75, 0x05,
            0x95, 0x01, 0x81, 0x03, 0xC0,
        ];
        let info = parse_report_descriptor(&unnumbered);
        assert!(!info.numbered);
        assert_eq!(info.input_ids(), vec![0]);
        assert_eq!(info.input_bits.get(&0), Some(&8));
    }

    #[test]
    fn ports_sort_naturally() {
        let mut names = vec!["COM10", "COM2", "COM1"];
        names.sort_by_key(|n| port_sort_key(n));
        assert_eq!(names, vec!["COM1", "COM2", "COM10"]);
    }

    #[test]
    fn hex_filter_parses() {
        assert_eq!(parse_hex_u16("1234"), Some(0x1234));
        assert_eq!(parse_hex_u16("0xABCD"), Some(0xABCD));
        assert_eq!(parse_hex_u16("zz"), None);
        assert_eq!(parse_hex_u16(""), None);
    }

    #[test]
    fn net_config_summary() {
        let cfg = |mode, host: &str, port| NetConfig {
            mode,
            host: host.to_string(),
            port,
        };
        assert_eq!(
            cfg(NetMode::TcpClient, "127.0.0.1", 8080).summary(),
            "TCP 客户端 127.0.0.1:8080"
        );
        assert_eq!(
            cfg(NetMode::TcpServer, "0.0.0.0", 8080).summary(),
            "TCP 服务端 0.0.0.0:8080"
        );
        assert_eq!(
            cfg(NetMode::Udp, "127.0.0.1", 8080).summary(),
            "UDP 127.0.0.1:8080"
        );
        // 旧配置缺省字段使用默认值
        let parsed: NetConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed.mode, NetMode::TcpClient);
        assert_eq!(parsed.host, "127.0.0.1");
        assert_eq!(parsed.port, 8080);
    }
}
