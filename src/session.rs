//! 单个会话：连接状态、日志缓存与显示格式、发送/历史/自动发送、Modbus 与波形数据。

use std::collections::VecDeque;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use chrono::{Local, TimeZone};
use regex::Regex;

use crate::modbus::{
    ModbusBuilder, ModbusParser, ModbusTableEntry, SlaveStore, build_read_request,
    decode_table_response, parse_table_entries,
};
pub use crate::session_types::*;
use crate::spectrum::SpectrumWindow;
use crate::storage::SessionState;
pub(crate) use crate::text_utils::*;
pub(crate) use viz::{
    curve_pan_by, curve_zoom_view, image_pan_clamp, image_scale, image_zoom_view,
};
use crate::transport::{
    ComConfig, HidConfig, HidEntry, HidReportInfo, NetConfig, WakeSlot, WorkerCmd, WorkerEvent,
    open_com, open_hid, open_net as open_net_transport, read_hid_report_info, spawn_com_worker,
    spawn_hid_worker, spawn_net_worker,
};
use crate::waveform::Waveform;

mod auto_reply;
mod log;
mod script;
mod transfer;
mod viz;

#[cfg(test)]
mod tests;

pub struct Session {
    pub id: usize,
    pub title: String,
    /// 用户手动重命名后不再随连接自动修改标题。
    pub custom_title: bool,
    pub kind: Kind,
    pub status: Status,
    /// 串口输入信号线状态位：bit0 CTS、bit1 DSR、bit2 CD、bit3 RI。
    pub signals: u8,
    pub com: ComConfig,
    pub hid: HidConfig,
    pub net: NetConfig,
    /// 当前 HID 设备的报告描述符解析结果（打开成功后填充）。
    pub hid_info: Option<HidReportInfo>,
    /// HID Feature 报告写入内容（HEX）与最近一次读取结果。
    pub feature_write: String,
    pub feature_last: Option<(u8, Vec<u8>)>,
    /// 意外断开后每 2 秒自动尝试重连。
    pub auto_reconnect: bool,
    pub reconnect_at: Option<Instant>,
    cmd_tx: Option<Sender<WorkerCmd>>,
    evt_rx: Option<Receiver<WorkerEvent>>,

    // 显示选项
    pub display_mode: DisplayMode,
    pub encoding: EncodingKind,
    pub show_time: bool,
    /// 显示与上一条日志的时间差（ΔT）。
    pub show_delta: bool,
    /// 日志时间戳格式（chrono strftime）。
    pub time_format: String,
    pub show_tx: bool,
    pub auto_scroll: bool,
    pub protocol: Protocol,
    /// 协议设置面板是否展开（位于视图标签下方，仅运行时有效）。
    pub protocol_panel_open: bool,
    /// 波特率下拉是否选择了“自定义”（仅运行时有效）。
    pub com_baud_custom: bool,

    // 日志
    entries: VecDeque<LogEntry>,
    pub rows: VecDeque<LogRow>,
    total_log_bytes: usize,
    next_id: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    // 日志字符级选区（支持跨行）与视图滚动状态
    pub log_sel_anchor: Option<LogPos>,
    pub log_sel_end: Option<LogPos>,
    pub log_selecting: bool,
    pub log_hovered: bool,
    pub log_scroll_y: f32,
    pub log_scroll_drag: Option<f32>,
    /// 上次左键点击的日志位置，用于双击选词。
    pub log_last_click: Option<(Instant, LogPos)>,
    /// 暂停采集（丢弃暂停期间的接收数据）。
    pub paused: bool,
    // 日志搜索/过滤与自动保存
    pub log_search: String,
    pub filter_log: bool,
    /// 日志高亮关键字（逗号/空白分隔）。
    pub log_keywords: String,
    /// 收到匹配高亮关键字的 RX 数据时发出提示音并闪烁任务栏。
    pub keyword_notify: bool,
    pub keyword_alert: bool,
    /// 高亮规则弹窗的编辑副本（仅运行时使用）。
    pub highlight_editor: Vec<HighlightRule>,
    pub highlight_editor_loaded: bool,
    pub auto_save: bool,
    auto_save_file: Option<std::fs::File>,
    auto_save_size: u64,
    pub auto_save_path: Option<std::path::PathBuf>,

    // 发送
    pub send_text: String,
    pub send_hex: bool,
    pub line_ending: LineEnding,
    /// 循环发送：单行模式下重复当前内容，多行批量模式下逐条轮发批量文本。
    pub loop_send: bool,
    pub auto_interval_ms: u32,
    next_auto: Option<Instant>,
    /// 发送历史下拉的选中索引（0 表示占位项，历史内容由 App 全局共享并持久化）。
    pub history_index: usize,
    /// 多行批量发送模式：每行一条命令。
    pub batch_mode: bool,
    pub batch_text: String,
    /// 批量发送时每行之间的间隔（毫秒，0 = 立即连续发送）。
    pub batch_delay_ms: u32,
    batch_queue: VecDeque<String>,
    batch_next: Option<Instant>,
    /// 模板多行发送队列：(发送前等待毫秒, 已展开变量的负载)。
    template_queue: VecDeque<(u32, Vec<u8>)>,
    template_next: Option<Instant>,
    /// 循环发送时下一条的行号。
    pub batch_index: usize,
    /// 发送文件队列（按传输分块）与状态。
    file_queue: VecDeque<Vec<u8>>,
    file_next: Option<Instant>,
    pub file_sending_name: Option<String>,
    pub send_error: Option<String>,

    // Lua 脚本钩子
    pub script_enabled: bool,
    pub script_source: String,
    pub(crate) script_engine: Option<crate::script::ScriptEngine>,
    pub script_error: Option<String>,

    // 自动应答：收到匹配内容时自动发送回复
    pub auto_reply: bool,
    pub auto_reply_rules: Vec<AutoReplyRule>,
    auto_reply_compiled: Vec<Option<Regex>>,
    pub auto_reply_error: Option<String>,
    auto_reply_queue: VecDeque<(Instant, Vec<u8>)>,
    auto_reply_last: Vec<Option<Instant>>,

    // 数据可视化：曲线/数值/频谱/图像
    pub viz: VizMode,
    pub wave: Waveform,
    /// 自定义解析多字段曲线（每个数值字段一条曲线）。
    pub channels: Vec<WaveChannel>,
    /// 曲线缩放倍数（1.0 为原始视图）与平移起点（归一化 0..=1）。
    pub curve_zoom: f32,
    pub curve_pan: f32,
    /// 拖动起点与悬停位置（画布局部坐标，仅运行时）。
    pub curve_drag_x: Option<f32>,
    pub curve_hover_x: Option<f32>,
    /// 数值提取预设索引；3 表示自定义正则。
    pub wave_preset: u8,
    /// 当前数值提取正则；预设切换时会同步覆盖。
    pub wave_pattern: String,
    wave_regex: Option<Regex>,
    pub wave_rule_error: Option<String>,
    /// 频谱图使用的采样率（Hz）。
    pub sample_rate_hz: u32,
    /// 频谱加窗类型。
    pub spectrum_window: SpectrumWindow,
    /// 频谱是否使用对数（dB）幅度显示。
    pub spectrum_log: bool,
    /// 最近一次自定义解析提取出的字段，用于数值显示。
    pub custom_last_fields: Vec<(String, String)>,
    pub image: ImageConfig,
    image_buf: Vec<u8>,
    pub image_frame: Vec<u8>,
    /// 已接收的完整图像帧数（原始帧与成功解码的压缩帧）。
    pub image_frames: u64,
    /// 压缩图像最近一次解码的原始压缩帧字节。
    pub image_original: Option<Vec<u8>>,
    /// 压缩图像解码后的宽高。
    image_decoded: Option<(u32, u32)>,
    /// 图像视图缩放倍数与平移偏移（屏幕像素），以及拖动起点（仅运行时）。
    pub image_zoom: f32,
    pub image_pan: (f32, f32),
    pub(crate) image_drag: Option<(f32, f32)>,
    // 自定义解析
    pub custom: CustomConfig,
    custom_compiled: Vec<(String, Regex)>,
    custom_buf: Vec<u8>,
    custom_report_id: Option<u8>,
    pub custom_rules_error: Option<String>,
    modbus_rx: ModbusParser,
    modbus_tx: ModbusParser,
    pub last_modbus: Option<String>,
    pub modbus_build: ModbusBuilder,
    /// Modbus 循环读取（按 modbus_build 生成的帧定时发送）。
    pub modbus_poll: bool,
    pub modbus_poll_ms: u32,
    modbus_poll_next: Option<Instant>,
    /// Modbus 从站模拟：自动响应匹配从机地址的请求。
    pub modbus_slave: bool,
    pub modbus_slave_addr: u8,
    pub modbus_slave_regs_text: String,
    pub modbus_slave_coils_text: String,
    pub(crate) modbus_slave_store: SlaveStore,
    pub modbus_slave_error: Option<String>,
    modbus_slave_rx: ModbusParser,
    /// Modbus 批量轮询表：多条读请求按顺序定时发送并展示结果。
    pub modbus_table_poll: bool,
    pub modbus_table_ms: u32,
    pub modbus_table_text: String,
    pub modbus_table_error: Option<String>,
    pub modbus_table_entries: Vec<ModbusTableEntry>,
    pub modbus_table_values: Vec<Vec<String>>,
    pub modbus_table_status: Vec<String>,
    pub modbus_table_next: Option<Instant>,
    pub modbus_table_index: usize,
    pub modbus_table_pending: Option<usize>,

    pub last_error: Option<String>,
    /// 待显示的一次性错误提示。
    pub toast: Option<String>,
}

impl Session {
    pub fn new(id: usize, title: String) -> Self {
        let custom = CustomConfig::default();
        let custom_compiled = compile_rules(&custom.rules).unwrap_or_default();
        Self {
            id,
            title,
            custom_title: false,
            kind: Kind::Com,
            status: Status::Closed,
            signals: 0,
            com: ComConfig::default(),
            hid: HidConfig::default(),
            net: NetConfig::default(),
            hid_info: None,
            feature_write: String::new(),
            feature_last: None,
            auto_reconnect: false,
            reconnect_at: None,
            cmd_tx: None,
            evt_rx: None,
            display_mode: DisplayMode::Ascii,
            encoding: EncodingKind::Utf8,
            show_time: true,
            show_delta: false,
            time_format: DEFAULT_TIME_FORMAT.to_string(),
            show_tx: true,
            auto_scroll: true,
            protocol: Protocol::Raw,
            protocol_panel_open: false,
            com_baud_custom: false,
            entries: VecDeque::new(),
            rows: VecDeque::new(),
            total_log_bytes: 0,
            next_id: 1,
            rx_bytes: 0,
            tx_bytes: 0,
            log_sel_anchor: None,
            log_sel_end: None,
            log_selecting: false,
            log_hovered: false,
            log_scroll_y: 0.0,
            log_scroll_drag: None,
            log_last_click: None,
            paused: false,
            log_search: String::new(),
            filter_log: false,
            log_keywords: String::new(),
            keyword_notify: false,
            keyword_alert: false,
            highlight_editor: Vec::new(),
            highlight_editor_loaded: false,
            auto_save: false,
            auto_save_file: None,
            auto_save_size: 0,
            auto_save_path: None,
            send_text: String::new(),
            send_hex: false,
            line_ending: LineEnding::None,
            loop_send: false,
            auto_interval_ms: 1000,
            next_auto: None,
            history_index: 0,
            batch_mode: false,
            batch_text: String::new(),
            batch_delay_ms: 50,
            batch_queue: VecDeque::new(),
            batch_next: None,
            template_queue: VecDeque::new(),
            template_next: None,
            batch_index: 0,
            file_queue: VecDeque::new(),
            file_next: None,
            file_sending_name: None,
            send_error: None,
            script_enabled: false,
            script_source: String::new(),
            script_engine: None,
            script_error: None,
            auto_reply: false,
            auto_reply_rules: Vec::new(),
            auto_reply_compiled: Vec::new(),
            auto_reply_error: None,
            auto_reply_queue: VecDeque::new(),
            auto_reply_last: Vec::new(),
            viz: VizMode::Off,
            wave: Waveform::default(),
            channels: Vec::new(),
            curve_zoom: 1.0,
            curve_pan: 0.0,
            curve_drag_x: None,
            curve_hover_x: None,
            wave_preset: 0,
            wave_pattern: WAVE_PATTERNS[0].to_string(),
            wave_regex: Regex::new(WAVE_PATTERNS[0]).ok(),
            wave_rule_error: None,
            sample_rate_hz: 1000,
            spectrum_window: SpectrumWindow::Hann,
            spectrum_log: false,
            custom_last_fields: Vec::new(),
            image: ImageConfig::default(),
            image_buf: Vec::new(),
            image_frame: Vec::new(),
            image_frames: 0,
            image_original: None,
            image_decoded: None,
            image_zoom: 1.0,
            image_pan: (0.0, 0.0),
            image_drag: None,
            custom,
            custom_compiled,
            custom_buf: Vec::new(),
            custom_report_id: None,
            custom_rules_error: None,
            modbus_rx: ModbusParser::new(false),
            modbus_tx: ModbusParser::new(true),
            last_modbus: None,
            modbus_build: ModbusBuilder::default(),
            modbus_poll: false,
            modbus_poll_ms: 1000,
            modbus_poll_next: None,
            modbus_slave: false,
            modbus_slave_addr: 1,
            modbus_slave_regs_text: String::new(),
            modbus_slave_coils_text: String::new(),
            modbus_slave_store: SlaveStore::default(),
            modbus_slave_error: None,
            modbus_slave_rx: ModbusParser::new(true),
            modbus_table_poll: false,
            modbus_table_ms: 1000,
            modbus_table_text: String::new(),
            modbus_table_error: None,
            modbus_table_entries: Vec::new(),
            modbus_table_values: Vec::new(),
            modbus_table_status: Vec::new(),
            modbus_table_next: None,
            modbus_table_index: 0,
            modbus_table_pending: None,
            last_error: None,
            toast: None,
        }
    }

    pub fn is_open(&self) -> bool {
        matches!(self.status, Status::Open(_))
    }

    pub fn to_state(&self) -> SessionState {
        SessionState {
            title: self.title.clone(),
            custom_title: self.custom_title,
            kind: self.kind,
            com: self.com.clone(),
            hid: self.hid.clone(),
            net: self.net.clone(),
            display_mode: self.display_mode,
            encoding: self.encoding,
            show_time: self.show_time,
            show_delta: self.show_delta,
            log_keywords: self.log_keywords.clone(),
            keyword_notify: self.keyword_notify,
            show_tx: self.show_tx,
            auto_scroll: self.auto_scroll,
            protocol: self.protocol,
            send_hex: self.send_hex,
            line_ending: self.line_ending,
            auto_interval_ms: self.auto_interval_ms,
            batch_mode: self.batch_mode,
            batch_text: self.batch_text.clone(),
            batch_delay_ms: self.batch_delay_ms,
            viz: self.viz,
            wave_preset: self.wave_preset,
            wave_pattern: self.wave_pattern.clone(),
            sample_rate_hz: self.sample_rate_hz,
            spectrum_window: self.spectrum_window,
            spectrum_log: self.spectrum_log,
            custom: self.custom.clone(),
            image: self.image.clone(),
            auto_save: self.auto_save,
            auto_reconnect: self.auto_reconnect,
            auto_reply: self.auto_reply,
            auto_reply_rules: self.auto_reply_rules.clone(),
            script_enabled: self.script_enabled,
            script_source: self.script_source.clone(),
            modbus_slave: self.modbus_slave,
            modbus_slave_addr: self.modbus_slave_addr,
            modbus_slave_regs_text: self.modbus_slave_regs_text.clone(),
            modbus_slave_coils_text: self.modbus_slave_coils_text.clone(),
            modbus_table_poll: self.modbus_table_poll,
            modbus_table_ms: self.modbus_table_ms,
            modbus_table_text: self.modbus_table_text.clone(),
        }
    }

    pub fn apply_state(&mut self, state: &SessionState) {
        self.title = state.title.clone();
        self.custom_title = state.custom_title;
        self.kind = state.kind;
        self.com = state.com.clone();
        self.hid = state.hid.clone();
        self.net = state.net.clone();
        self.display_mode = state.display_mode;
        self.encoding = state.encoding;
        self.show_time = state.show_time;
        self.show_delta = state.show_delta;
        self.log_keywords = state.log_keywords.clone();
        self.keyword_notify = state.keyword_notify;
        self.show_tx = state.show_tx;
        self.auto_scroll = state.auto_scroll;
        self.protocol = state.protocol;
        // 协议面板不跨启动保持展开状态
        self.protocol_panel_open = false;
        self.com_baud_custom = false;
        self.send_hex = state.send_hex;
        self.line_ending = state.line_ending;
        self.auto_interval_ms = state.auto_interval_ms;
        self.batch_mode = state.batch_mode;
        self.batch_text = state.batch_text.clone();
        self.batch_delay_ms = state.batch_delay_ms;
        self.viz = state.viz;
        self.wave_preset = state.wave_preset;
        self.wave_pattern = state.wave_pattern.clone();
        self.sample_rate_hz = state.sample_rate_hz;
        self.spectrum_window = state.spectrum_window;
        self.spectrum_log = state.spectrum_log;
        self.custom = state.custom.clone();
        let image_changed = self.image.width != state.image.width
            || self.image.height != state.image.height
            || self.image.format != state.image.format;
        self.image = state.image.clone();
        if image_changed {
            self.clear_image();
        }
        self.auto_save = state.auto_save;
        self.auto_reconnect = state.auto_reconnect;
        self.auto_reply = state.auto_reply;
        self.auto_reply_rules = state.auto_reply_rules.clone();
        self.apply_auto_reply_rules();
        self.script_enabled = state.script_enabled;
        self.script_source = state.script_source.clone();
        self.apply_script();
        self.modbus_slave = state.modbus_slave;
        self.modbus_slave_addr = if (1..=247).contains(&state.modbus_slave_addr) {
            state.modbus_slave_addr
        } else {
            1
        };
        self.modbus_slave_regs_text = state.modbus_slave_regs_text.clone();
        self.modbus_slave_coils_text = state.modbus_slave_coils_text.clone();
        self.apply_modbus_slave_data();
        self.modbus_table_poll = state.modbus_table_poll;
        self.modbus_table_ms = state.modbus_table_ms;
        self.modbus_table_text = state.modbus_table_text.clone();
        self.apply_modbus_table();
        self.reconnect_at = None;
        // 运行时状态保持默认
        self.status = Status::Closed;
        self.paused = false;
        self.loop_send = false;
        self.modbus_poll = false;
        self.modbus_poll_next = None;
        self.clear_transfers();
        self.auto_save_file = None;
        self.auto_save_size = 0;
        self.auto_save_path = None;
        self.reset_protocol();
        match Regex::new(&self.wave_pattern) {
            Ok(regex) => {
                self.wave_regex = Some(regex);
                self.wave_rule_error = None;
            }
            Err(e) => {
                self.wave_regex = None;
                self.wave_rule_error = Some(format!("正则错误: {e}"));
            }
        }
        match compile_rules(&self.custom.rules) {
            Ok(compiled) => {
                self.custom_compiled = compiled;
                self.custom_rules_error = None;
            }
            Err(e) => self.custom_rules_error = Some(e),
        }
    }

    /// 应用配置模板：保留当前标题与自定义标题标记，应用前关闭连接并清理运行时状态。
    pub fn apply_template(&mut self, state: &SessionState) {
        let title = self.title.clone();
        let custom_title = self.custom_title;
        self.close();
        self.apply_state(state);
        self.title = title;
        self.custom_title = custom_title;
    }

    fn clear_transfers(&mut self) {
        self.batch_queue.clear();
        self.batch_next = None;
        self.template_queue.clear();
        self.template_next = None;
        self.file_queue.clear();
        self.file_next = None;
        self.file_sending_name = None;
        self.auto_reply_queue.clear();
    }

    /// 当前是否处于需要数值样本的可视化模式（曲线/数值/频谱）。
    pub fn open_com(&mut self, wake: &WakeSlot) {
        self.close();
        let desc = self.com.summary();
        match open_com(&self.com) {
            Ok(port) => {
                let (cmd_tx, cmd_rx) = channel();
                let (evt_tx, evt_rx) = channel();
                spawn_com_worker(port, cmd_rx, evt_tx, wake.clone());
                self.cmd_tx = Some(cmd_tx);
                self.evt_rx = Some(evt_rx);
                self.reconnect_at = None;
                self.status = Status::Open(desc.clone());
                self.signals = 0;
                if !self.custom_title {
                    self.title = self.com.port_name.clone();
                }
                self.last_error = None;
                self.next_auto = None;
                self.push_note(format!("已打开 {desc}"), EntryKind::Note);
                self.toast = Some(format!("已打开 {}", self.com.port_name));
            }
            Err(e) => self.open_failed(e),
        }
    }

    pub fn open_hid(&mut self, entry: &HidEntry, wake: &WakeSlot) {
        self.close();
        match open_hid(&entry.info) {
            Ok(device) => {
                let info = read_hid_report_info(&device);
                // 按描述符校正报告 ID：编号报告优先选有输出报告的那个
                let mut report_id = self.hid.report_id;
                if let Some(info) = &info {
                    if info.numbered {
                        let outputs = info.output_ids();
                        let inputs = info.input_ids();
                        let valid = outputs.contains(&report_id)
                            || (outputs.is_empty() && inputs.contains(&report_id));
                        if !valid {
                            if let Some(&first) = outputs.first().or_else(|| inputs.first()) {
                                report_id = first;
                            }
                        }
                    } else {
                        report_id = 0;
                    }
                }
                self.hid.report_id = report_id;
                let output_len = info
                    .as_ref()
                    .and_then(|info| info.output_report_len(report_id))
                    .or_else(|| {
                        (self.hid.output_len_override > 0)
                            .then_some(self.hid.output_len_override as usize)
                    });
                let (cmd_tx, cmd_rx) = channel();
                let (evt_tx, evt_rx) = channel();
                spawn_hid_worker(device, report_id, output_len, cmd_rx, evt_tx, wake.clone());
                self.cmd_tx = Some(cmd_tx);
                self.evt_rx = Some(evt_rx);
                self.reconnect_at = None;
                let desc = format!(
                    "HID {:04X}:{:04X} {}",
                    entry.info.vendor_id(),
                    entry.info.product_id(),
                    entry.info.product_string().unwrap_or("未知设备")
                );
                self.status = Status::Open(desc.clone());
                self.signals = 0;
                if !self.custom_title {
                    self.title = format!(
                        "HID {:04X}:{:04X}",
                        entry.info.vendor_id(),
                        entry.info.product_id()
                    );
                }
                self.last_error = None;
                self.next_auto = None;
                let detail = match &info {
                    Some(info) => format!("报告 ID {}，{}", report_id, info.summary()),
                    None => format!("报告 ID {report_id}，未能解析报告描述符"),
                };
                self.hid_info = info;
                self.push_note(format!("已打开 {desc}（{detail}）"), EntryKind::Note);
                self.toast = Some(format!(
                    "已打开 HID {:04X}:{:04X}",
                    entry.info.vendor_id(),
                    entry.info.product_id()
                ));
            }
            Err(e) => self.open_failed(e),
        }
    }

    pub fn open_net(&mut self, wake: &WakeSlot) {
        self.close();
        let desc = self.net.summary();
        match open_net_transport(&self.net) {
            Ok(handle) => {
                let (cmd_tx, cmd_rx) = channel();
                let (evt_tx, evt_rx) = channel();
                spawn_net_worker(handle, cmd_rx, evt_tx, wake.clone());
                self.cmd_tx = Some(cmd_tx);
                self.evt_rx = Some(evt_rx);
                self.reconnect_at = None;
                self.status = Status::Open(desc.clone());
                self.signals = 0;
                if !self.custom_title {
                    self.title = format!("{}:{}", self.net.host.trim(), self.net.port);
                }
                self.last_error = None;
                self.next_auto = None;
                self.push_note(format!("已打开 {desc}"), EntryKind::Note);
                self.toast = Some(format!("已打开 {desc}"));
            }
            Err(e) => self.open_failed(e),
        }
    }

    fn open_failed(&mut self, message: String) {
        self.cmd_tx = None;
        self.evt_rx = None;
        self.hid_info = None;
        self.signals = 0;
        self.last_error = Some(message.clone());
        self.toast = Some(message.clone());
        self.status = Status::Error(message.clone());
        self.push_note(message, EntryKind::Error);
    }

    pub fn close(&mut self) {
        let was_open = self.is_open();
        self.clear_transfers();
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(WorkerCmd::Stop);
        }
        self.evt_rx = None;
        self.status = Status::Closed;
        self.signals = 0;
        self.next_auto = None;
        self.modbus_table_pending = None;
        self.reconnect_at = None;
        if was_open {
            self.push_note("连接已关闭", EntryKind::Note);
        }
    }

    pub fn reconnect_delay(&self) -> Option<Duration> {
        self.reconnect_at
            .map(|at| at.saturating_duration_since(Instant::now()))
    }

    pub fn schedule_reconnect(&mut self) {
        if self.auto_reconnect {
            self.reconnect_at = Some(Instant::now() + Duration::from_secs(2));
        }
    }

    pub fn read_feature_report(&mut self) {
        if self.kind != Kind::Hid {
            return;
        }
        match &self.cmd_tx {
            Some(tx) => {
                if tx.send(WorkerCmd::GetFeature(self.hid.report_id)).is_err() {
                    self.toast = Some("读取 Feature 失败：连接已断开".to_string());
                }
            }
            None => self.toast = Some("设备未打开".to_string()),
        }
    }

    pub fn write_feature_report(&mut self) {
        if self.kind != Kind::Hid {
            return;
        }
        match parse_hex(&self.feature_write) {
            Ok(bytes) if !bytes.is_empty() => match &self.cmd_tx {
                Some(tx) => {
                    if tx
                        .send(WorkerCmd::SetFeature(self.hid.report_id, bytes))
                        .is_err()
                    {
                        self.toast = Some("写入 Feature 失败：连接已断开".to_string());
                    }
                }
                None => self.toast = Some("设备未打开".to_string()),
            },
            Ok(_) => self.toast = Some("Feature 写入内容为空".to_string()),
            Err(e) => self.toast = Some(format!("Feature HEX 解析失败: {e}")),
        }
    }

    pub fn set_dtr(&mut self, value: bool) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::SetDtr(value));
        }
    }

    pub fn set_rts(&mut self, value: bool) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::SetRts(value));
        }
    }

    /// 重新开始自动发送计时（切换开关后调用）。
    pub fn reset_auto_timer(&mut self) {
        self.next_auto = None;
    }

    /// HEX ↔ 文本 互转（作用于发送框，Alt+E）。
    pub fn toggle_hex_text(&mut self) {
        if self.send_hex {
            match parse_hex(&self.send_text) {
                Ok(bytes) => {
                    self.send_text = decode_text(&bytes, EncodingKind::Utf8);
                    self.send_hex = false;
                    self.send_error = None;
                }
                Err(e) => self.toast = Some(format!("HEX 解析失败: {e}")),
            }
        } else {
            let bytes = encode_text(&self.send_text, self.encoding);
            self.send_text = format_hex_inline(&bytes);
            self.send_hex = true;
        }
    }

    /// Unix 时间戳 ↔ 本地时间 互转（作用于发送框，Alt+D）。
    pub fn toggle_timestamp(&mut self) {
        let text = self.send_text.clone();
        if let Ok(re) = Regex::new(r"\b(\d{10}|\d{13})\b") {
            let replaced = re
                .replace_all(&text, |caps: &regex::Captures| {
                    let raw = &caps[1];
                    let parsed = raw.parse::<i64>().unwrap_or(0);
                    let seconds = if raw.len() == 13 { parsed / 1000 } else { parsed };
                    match Local.timestamp_opt(seconds, 0).single() {
                        Some(dt) => dt.format("%Y-%m-%d %H:%M:%S").to_string(),
                        None => raw.to_string(),
                    }
                })
                .into_owned();
            if replaced != text {
                self.send_text = replaced;
                self.toast = Some("时间戳已转换为本地时间".to_string());
                return;
            }
        }
        if let Ok(re) = Regex::new(r"(\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2})") {
            let replaced = re
                .replace_all(&text, |caps: &regex::Captures| {
                    let raw = &caps[1];
                    let normalized = raw.replace('T', " ");
                    match chrono::NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M:%S") {
                        Ok(dt) => Local
                            .from_local_datetime(&dt)
                            .earliest()
                            .map(|local| local.timestamp().to_string())
                            .unwrap_or_else(|| raw.to_string()),
                        Err(_) => raw.to_string(),
                    }
                })
                .into_owned();
            if replaced != text {
                self.send_text = replaced;
                self.toast = Some("时间已转换为 Unix 时间戳".to_string());
                return;
            }
        }
        self.toast = Some("未找到可转换的时间戳或日期时间".to_string());
    }

    /// 格式化发送框中的 JSON（F2）。
    pub fn format_json(&mut self) {
        match serde_json::from_str::<serde_json::Value>(&self.send_text) {
            Ok(value) => match serde_json::to_string_pretty(&value) {
                Ok(pretty) => {
                    self.send_text = pretty;
                    self.toast = Some("JSON 已格式化".to_string());
                }
                Err(e) => self.toast = Some(format!("JSON 格式化失败: {e}")),
            },
            Err(e) => self.toast = Some(format!("JSON 解析失败: {e}")),
        }
    }

    /// 把发送框内容合并为一行（F3）。
    pub fn merge_lines(&mut self) {
        self.send_text = self
            .send_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        self.toast = Some("已合并为一行".to_string());
    }

    /// 对当前 HEX 发送内容计算校验并追加到末尾。
    pub fn append_checksum(&mut self, kind: ChecksumKind) {
        if !self.send_hex {
            self.toast = Some("请先勾选 HEX 发送，再追加校验".to_string());
            return;
        }
        let bytes = match parse_hex(&self.send_text) {
            Ok(bytes) if !bytes.is_empty() => bytes,
            Ok(_) => {
                self.toast = Some("发送内容为空".to_string());
                return;
            }
            Err(e) => {
                self.toast = Some(format!("HEX 解析失败: {e}"));
                return;
            }
        };
        let (extra, label) = match kind {
            ChecksumKind::Crc16 => (
                crate::modbus::crc16(&bytes).to_le_bytes().to_vec(),
                "CRC16",
            ),
            ChecksumKind::Crc32 => (crc32(&bytes).to_le_bytes().to_vec(), "CRC32"),
            ChecksumKind::Sum8 => (
                vec![bytes.iter().fold(0u8, |acc, byte| acc.wrapping_add(*byte))],
                "累加和",
            ),
        };
        self.send_text = format!(
            "{} {}",
            self.send_text.trim(),
            format_hex_inline(&extra)
        );
        self.toast = Some(format!("已追加 {label}"));
    }

    /// 排空后台线程事件并写入日志/状态。
    pub fn pump(&mut self) {
        let mut events = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.evt_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for event in events {
            match event {
                WorkerEvent::Data(bytes) => {
                    if self.paused {
                        continue;
                    }
                    if self.kind == Kind::Hid {
                        let numbered = self.hid_info.as_ref().is_some_and(|info| info.numbered);
                        // 编号报告：首字节是报告 ID，剥离后单独标注；无编号报告直接作为数据
                        let (report_id, payload) = if numbered && !bytes.is_empty() {
                            (Some(bytes[0]), bytes[1..].to_vec())
                        } else {
                            (None, bytes)
                        };
                        self.on_rx(payload, report_id);
                    } else {
                        self.on_rx(bytes, None);
                    }
                }
                WorkerEvent::Notice(message) => {
                    self.last_error = Some(message.clone());
                    self.toast = Some(message.clone());
                    self.push_note(message, EntryKind::Error);
                }
                WorkerEvent::Info(message) => {
                    self.push_note(message, EntryKind::Note);
                }
                WorkerEvent::FeatureData(report_id, data) => {
                    self.feature_last = Some((report_id, data.clone()));
                    self.push_note(
                        format!("Feature(ID {report_id}): {}", format_hex_inline(&data)),
                        EntryKind::Note,
                    );
                }
                WorkerEvent::Signals(bits) => {
                    self.signals = bits;
                }
                WorkerEvent::Error(message) => {
                    let was_open = self.is_open();
                    self.last_error = Some(message.clone());
                    self.toast = Some(message.clone());
                    self.status = Status::Error(message.clone());
                    self.push_note(message, EntryKind::Error);
                    self.cmd_tx = None;
                    self.evt_rx = None;
                    self.signals = 0;
                    self.next_auto = None;
                    self.clear_transfers();
                    if was_open {
                        self.schedule_reconnect();
                    }
                }
                WorkerEvent::Closed => {
                    let was_open = self.is_open();
                    if was_open {
                        self.status = Status::Closed;
                        self.push_note("连接已关闭", EntryKind::Note);
                    }
                    self.cmd_tx = None;
                    self.evt_rx = None;
                    self.signals = 0;
                    self.next_auto = None;
                    self.clear_transfers();
                    if was_open {
                        self.schedule_reconnect();
                    }
                }
            }
        }
        if disconnected {
            let was_open = self.is_open();
            self.cmd_tx = None;
            self.evt_rx = None;
            self.signals = 0;
            self.next_auto = None;
            self.clear_transfers();
            if was_open {
                self.status = Status::Closed;
                self.push_note("连接已断开", EntryKind::Note);
                self.schedule_reconnect();
            }
        }
    }

    fn on_rx(&mut self, mut bytes: Vec<u8>, report_id: Option<u8>) {
        if bytes.is_empty() {
            return;
        }
        let actions = self.run_after_receive_script(&mut bytes);
        if bytes.is_empty() {
            self.finish_script_actions(actions);
            return;
        }
        self.rx_bytes += bytes.len() as u64;
        self.auto_reply_check(&bytes);
        if self.viz == VizMode::Image {
            self.image_feed(&bytes);
        }
        if self.protocol == Protocol::Custom {
            let data = if self.kind == Kind::Hid && self.hid.trim_padding {
                trim_hid_padding(&bytes).to_vec()
            } else {
                bytes
            };
            if !data.is_empty() {
                self.custom_report_id = report_id;
                self.custom_feed(data);
            }
            self.finish_script_actions(actions);
            return;
        }
        self.push_entry(EntryKind::Rx, bytes.clone(), report_id);
        if self.protocol == Protocol::ModbusRtu {
            if self.modbus_slave {
                let frames = self.modbus_slave_rx.push(&bytes);
                for frame in frames {
                    self.push_note(format!("Modbus 请求: {}", frame.summary), EntryKind::Note);
                    if frame.raw[0] == 0 || frame.raw[0] == self.modbus_slave_addr {
                        if let Some(resp) = self.modbus_slave_store.handle_request(&frame.raw) {
                            self.send_slave_response(resp);
                        }
                    }
                }
            } else {
                let frames = self.modbus_rx.push(&bytes);
                for frame in frames {
                    self.last_modbus = Some(frame.summary.clone());
                    if let Some(index) = self.modbus_table_pending.take() {
                        if index < self.modbus_table_entries.len() {
                            match decode_table_response(
                                &self.modbus_table_entries[index],
                                &frame.raw,
                            ) {
                                Ok(values) => {
                                    if let Some(slot) = self.modbus_table_values.get_mut(index) {
                                        *slot = values;
                                    }
                                    if let Some(status) = self.modbus_table_status.get_mut(index) {
                                        status.clear();
                                    }
                                }
                                Err(e) => {
                                    if let Some(status) = self.modbus_table_status.get_mut(index) {
                                        *status = e;
                                    }
                                }
                            }
                        }
                    }
                    if self.numeric_viz() {
                        for value in frame.values {
                            self.wave.push(value);
                        }
                    }
                    self.push_note(format!("Modbus 响应: {}", frame.summary), EntryKind::Note);
                }
            }
        } else if self.numeric_viz() {
            let display_bytes: &[u8] =
                if self.kind == Kind::Hid && self.hid.trim_padding {
                    trim_hid_padding(&bytes)
                } else {
                    &bytes
                };
            let text = decode_text(display_bytes, self.encoding);
            if let Some(regex) = self.wave_regex.clone() {
                push_wave_from_text(&mut self.wave, &regex, &text);
            }
        }
        self.finish_script_actions(actions);
    }

    /// 按文本重新加载从站线圈/寄存器数据，并清空请求解析缓冲。
    pub fn apply_modbus_slave_data(&mut self) {
        match self
            .modbus_slave_store
            .apply_text(&self.modbus_slave_coils_text, &self.modbus_slave_regs_text)
        {
            Ok(()) => self.modbus_slave_error = None,
            Err(e) => self.modbus_slave_error = Some(e),
        }
        self.modbus_slave_rx.reset();
    }

    /// 清空从站请求解析缓冲与错误提示（切换开关时调用）。
    pub fn reset_modbus_slave(&mut self) {
        self.modbus_slave_rx.reset();
        self.modbus_rx.reset();
        self.modbus_slave_error = None;
    }

    /// 解析批量轮询表并重置结果；解析失败时保留旧条目，仅记录错误。
    pub fn apply_modbus_table(&mut self) {
        match parse_table_entries(&self.modbus_table_text) {
            Ok(entries) => {
                self.modbus_table_values = vec![Vec::new(); entries.len()];
                self.modbus_table_status = vec![String::new(); entries.len()];
                self.modbus_table_entries = entries;
                self.modbus_table_error = None;
            }
            Err(e) => self.modbus_table_error = Some(e),
        }
        self.modbus_table_next = None;
        self.modbus_table_index = 0;
        self.modbus_table_pending = None;
    }

    /// 直接向后台线程发送从站响应，不经过请求解析和发送前脚本。
    fn send_slave_response(&mut self, data: Vec<u8>) {
        if self.send_chunk_raw(data.clone()) {
            let report_id = if self.kind == Kind::Hid
                && self.hid_info.as_ref().is_some_and(|info| info.numbered)
            {
                Some(self.hid.report_id)
            } else {
                None
            };
            self.push_entry(EntryKind::Tx, data, report_id);
        }
    }
}
