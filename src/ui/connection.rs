use cpui::Ui;

use crate::app::HidPanel;
use crate::i18n::tr;
use crate::session::{EntryKind, Kind, Session, Status, format_hex_inline};
use crate::transport::{
    FlowKind, NetMode, ParityKind, PortEntry, StopBitsKind, WakeSlot, list_hid_devices,
    list_ports, parse_hex_u16,
};

pub(crate) fn refresh_hid(hid: &mut HidPanel) {
    hid.loaded = true;
    match list_hid_devices() {
        Ok(devices) => {
            hid.devices = devices;
            hid.error = None;
        }
        Err(e) => {
            hid.devices.clear();
            hid.error = Some(e);
        }
    }
}

pub(crate) fn filtered_hid_indices(hid: &HidPanel) -> Vec<usize> {
    let vid = parse_hex_u16(&hid.vid_filter);
    let pid = parse_hex_u16(&hid.pid_filter);
    if (!hid.vid_filter.trim().is_empty() && vid.is_none())
        || (!hid.pid_filter.trim().is_empty() && pid.is_none())
    {
        return Vec::new();
    }
    hid.devices
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            (hid.show_all || !d.system)
                && vid.is_none_or(|v| d.info.vendor_id() == v)
                && pid.is_none_or(|p| d.info.product_id() == p)
        })
        .map(|(i, _)| i)
        .collect()
}

pub(crate) fn connection_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    ports: &mut Vec<PortEntry>,
    hid: &mut HidPanel,
    wake: &WakeSlot,
) {
    let open = session.is_open();
    let previous_kind = session.kind;
    let theme = ui.theme();
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            let changed = ui.segmented(&mut session.kind).children(|group| {
                group.item(Kind::Com, tr("COM 串口", "COM Port"));
                group.item(Kind::Hid, "USB HID");
                group.item(Kind::Net, tr("网络", "Network"));
            });
            if changed && open {
                session.kind = previous_kind;
            }
            match session.kind {
                Kind::Com => com_controls(ui, session, ports, open),
                Kind::Hid => hid_controls(ui, session, hid, open),
                Kind::Net => net_controls(ui, session, open),
            }
            let button = ui
                .button(if open {
                    tr("关闭", "Close")
                } else {
                    tr("打开", "Open")
                })
                .when(open, |b| b.danger())
                .when(!open, |b| b.primary());
            if button.clicked() {
                if open {
                    session.close();
                } else {
                    match session.kind {
                        Kind::Com => session.open_com(wake),
                        Kind::Net => session.open_net(wake),
                        Kind::Hid => open_hid_selected(session, hid, wake),
                    }
                }
            }
            ui.checkbox(&mut session.auto_reconnect, tr("自动重连", "Auto Reconnect"))
                .tooltip(tr(
                    "连接意外断开后每 2 秒自动尝试重新打开",
                    "Automatically retry opening every 2s after an unexpected disconnect",
                ));
            match session.kind {
                Kind::Com => com_advanced_controls(ui, session, open),
                Kind::Hid => hid_advanced_controls(ui, session, hid, open),
                Kind::Net => {}
            }
            ui.spacer();
            let (status_text, status_color) = match &session.status {
                Status::Closed => (tr("未连接", "Disconnected").to_string(), theme.danger),
                Status::Open(_) => (tr("已连接", "Connected").to_string(), theme.success),
                Status::Error(message) => (
                    format!("{}: {message}", tr("错误", "Error")),
                    theme.danger,
                ),
            };
            ui.text(status_text)
                .text_sm()
                .text_color(status_color)
                .truncate();
            ui.text(format!("RX {}  TX {}", session.rx_bytes, session.tx_bytes))
                .mono()
                .text_sm()
                .muted();
        });
}

fn open_hid_selected(session: &mut Session, hid: &HidPanel, wake: &WakeSlot) {
    let entry = hid
        .devices
        .iter()
        .find(|d| d.path_key == session.hid.device_path)
        .cloned();
    match entry {
        Some(entry) => session.open_hid(&entry, wake),
        None => {
            let message = tr("请选择 HID 设备", "Please select a HID device").to_string();
            session.last_error = Some(message.clone());
            session.toast = Some(message.clone());
            session.status = Status::Error(message.clone());
            session.push_note(message, EntryKind::Error);
        }
    }
}

pub(crate) fn com_controls(
    ui: &mut Ui<'_>,
    session: &mut Session,
    ports: &mut Vec<PortEntry>,
    open: bool,
) {
    let danger = ui.theme().danger;
    if ports.is_empty() {
        ui.text(tr("未发现串口", "No serial ports found"))
            .text_sm()
            .text_color(danger);
    } else {
        let options: Vec<(usize, String)> = ports
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.label.clone()))
            .collect();
        let mut selected = ports
            .iter()
            .position(|p| p.name == session.com.port_name)
            .unwrap_or(usize::MAX);
        if selected == usize::MAX {
            selected = 0;
            session.com.port_name = ports[0].name.clone();
        }
        if ui
            .select(&mut selected, &options)
            .disabled(open)
            .w(210)
            .changed()
        {
            if let Some(entry) = ports.get(selected) {
                session.com.port_name = entry.name.clone();
            }
        }
    }
    if ui.button(tr("刷新", "Refresh")).small().clicked() {
        *ports = list_ports();
    }

    const PRESETS: [u32; 8] = [
        9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600,
    ];
    let custom = session.com_baud_custom || !PRESETS.contains(&session.com.baud);
    if custom {
        if ui
            .number_input(&mut session.com.baud, 1..=4_000_000)
            .w(86)
            .no_steppers()
            .disabled(open)
            .tooltip(tr("波特率", "Baud rate"))
            .changed()
            && PRESETS.contains(&session.com.baud)
        {
            session.com_baud_custom = false;
        }
    } else {
        let mut selected = PRESETS
            .iter()
            .position(|b| *b == session.com.baud)
            .unwrap_or(0);
        let mut options: Vec<(usize, String)> = PRESETS
            .iter()
            .enumerate()
            .map(|(i, b)| (i, b.to_string()))
            .collect();
        options.push((PRESETS.len(), tr("自定义", "Custom").to_string()));
        if ui
            .select(&mut selected, &options)
            .disabled(open)
            .w(100)
            .tooltip(tr("波特率", "Baud rate"))
            .changed()
        {
            if let Some(baud) = PRESETS.get(selected) {
                session.com.baud = *baud;
                session.com_baud_custom = false;
            } else {
                session.com_baud_custom = true;
            }
        }
    }
}

/// 串口高级设置：数据位/校验/停止位/流控与 DTR/RTS。
pub(crate) fn com_advanced_controls(ui: &mut Ui<'_>, session: &mut Session, open: bool) {
    let parity = match session.com.parity {
        ParityKind::None => tr("无校验", "None"),
        ParityKind::Odd => tr("奇校验", "Odd"),
        ParityKind::Even => tr("偶校验", "Even"),
    };
    let stop = match session.com.stop_bits {
        StopBitsKind::One => tr("1 停止位", "1 stop bit"),
        StopBitsKind::Two => tr("2 停止位", "2 stop bits"),
    };
    let flow = match session.com.flow {
        FlowKind::None => tr("无流控", "None"),
        FlowKind::RtsCts => "RTS/CTS",
        FlowKind::XonXoff => "XON/XOFF",
    };
    let summary = format!(
        "{} {} · {parity} · {stop} · {flow}",
        session.com.data_bits,
        tr("数据位", "data bits")
    );
    let trigger = ui
        .button(tr("高级", "Advanced"))
        .small()
        .ghost()
        .tooltip(summary)
        .response();
    ui.popover(&trigger).w(320.0).children(|ui| {
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text(tr("数据位", "Data bits")).text_sm().muted();
            let data_bits_opts = [(5u8, "5"), (6, "6"), (7, "7"), (8, "8")];
            ui.select(&mut session.com.data_bits, &data_bits_opts)
                .disabled(open)
                .w(72);
            ui.text(tr("校验", "Parity")).text_sm().muted();
            let parity_opts = [
                (ParityKind::None, tr("无校验", "None")),
                (ParityKind::Odd, tr("奇校验", "Odd")),
                (ParityKind::Even, tr("偶校验", "Even")),
            ];
            ui.select(&mut session.com.parity, &parity_opts)
                .disabled(open)
                .w(88);
        });
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text(tr("停止位", "Stop bits")).text_sm().muted();
            let stop_opts = [
                (StopBitsKind::One, tr("1 停止位", "1 stop bit")),
                (StopBitsKind::Two, tr("2 停止位", "2 stop bits")),
            ];
            ui.select(&mut session.com.stop_bits, &stop_opts)
                .disabled(open)
                .w(96);
            ui.text(tr("流控", "Flow")).text_sm().muted();
            let flow_opts = [
                (FlowKind::None, tr("无流控", "None")),
                (FlowKind::RtsCts, "RTS/CTS"),
                (FlowKind::XonXoff, "XON/XOFF"),
            ];
            ui.select(&mut session.com.flow, &flow_opts)
                .disabled(open)
                .w(96);
        });
        ui.row().w_fill().gap(12.0).items_center().children(|ui| {
            if ui.switch(&mut session.com.dtr, "DTR").changed() {
                let value = session.com.dtr;
                if session.is_open() {
                    session.set_dtr(value);
                }
            }
            if ui.switch(&mut session.com.rts, "RTS").changed() {
                let value = session.com.rts;
                if session.is_open() {
                    session.set_rts(value);
                }
            }
        });
        // 输入信号线状态：亮色表示有效，否则灰色
        if open {
            let theme = ui.theme();
            let tip = tr(
                "串口输入信号线状态（CTS/DSR/CD/RI）",
                "Serial input signal line states (CTS/DSR/CD/RI)",
            );
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(tr("信号", "Signals")).text_sm().muted().tooltip(tip);
                for (index, name) in ["CTS", "DSR", "CD", "RI"].into_iter().enumerate() {
                    let active = session.signals & (1 << index) != 0;
                    let color = if active {
                        theme.success
                    } else {
                        theme.muted_foreground
                    };
                    ui.text(name).text_sm().text_color(color).tooltip(tip);
                }
            });
        }
    });
}

pub(crate) fn net_controls(ui: &mut Ui<'_>, session: &mut Session, open: bool) {
    let mode_opts = [
        (NetMode::TcpClient, tr("TCP 客户端", "TCP Client")),
        (NetMode::TcpServer, tr("TCP 服务端", "TCP Server")),
        (NetMode::Udp, "UDP"),
    ];
    ui.select(&mut session.net.mode, &mode_opts)
        .disabled(open)
        .w(120);
    ui.text_input(&mut session.net.host)
        .placeholder("127.0.0.1")
        .w(170)
        .disabled(open);
    ui.number_input(&mut session.net.port, 1..=65535)
        .w(70)
        .no_steppers()
        .disabled(open);
}

pub(crate) fn hid_controls(
    ui: &mut Ui<'_>,
    session: &mut Session,
    hid: &mut HidPanel,
    open: bool,
) {
    if !hid.loaded {
        refresh_hid(hid);
    }
    let danger = ui.theme().danger;
    if let Some(err) = &hid.error {
        ui.text(err).text_sm().text_color(danger);
    }
    let indices = filtered_hid_indices(hid);
    if indices.is_empty() {
        ui.text(tr("未发现匹配的 HID 设备", "No matching HID devices found"))
            .text_sm()
            .muted();
    } else {
        let options: Vec<(usize, String)> = indices
            .iter()
            .map(|&i| (i, hid.devices[i].label.clone()))
            .collect();
        let mut selected = indices
            .iter()
            .copied()
            .find(|&i| hid.devices[i].path_key == session.hid.device_path)
            .unwrap_or(usize::MAX);
        if selected == usize::MAX {
            selected = indices[0];
            session.hid.device_path = hid.devices[selected].path_key.clone();
            session.hid_info = None;
        }
        if ui.select(&mut selected, &options).disabled(open).w(360).changed() {
            if let Some(entry) = hid.devices.get(selected) {
                if entry.path_key != session.hid.device_path {
                    session.hid.device_path = entry.path_key.clone();
                    session.hid_info = None;
                }
            }
        }
    }
    if ui
        .button(tr("刷新", "Refresh"))
        .small()
        .disabled(open)
        .clicked()
    {
        refresh_hid(hid);
    }
}

/// HID 高级设置：VID/PID 过滤、系统设备、报告设置与 Feature 读写。
pub(crate) fn hid_advanced_controls(
    ui: &mut Ui<'_>,
    session: &mut Session,
    hid: &mut HidPanel,
    open: bool,
) {
    let trigger = ui
        .button(tr("高级", "Advanced"))
        .small()
        .ghost()
        .tooltip(tr(
            "VID/PID 过滤、报告与 Feature 设置",
            "VID/PID filters, report and Feature settings",
        ))
        .response();
    ui.popover(&trigger).w(360.0).children(|ui| {
        ui.row().w_fill().gap(6.0).items_center().children(|ui| {
            ui.text("VID").text_sm().muted();
            ui.text_input(&mut hid.vid_filter)
                .placeholder("1234")
                .w(78)
                .mono()
                .clearable()
                .disabled(open);
            ui.text("PID").text_sm().muted();
            ui.text_input(&mut hid.pid_filter)
                .placeholder("5678")
                .w(78)
                .mono()
                .clearable()
                .disabled(open);
        });
        ui.switch(&mut hid.show_all, tr("显示系统设备", "Show system devices"))
            .disabled(open);
        ui.separator();
        hid_extra_controls(ui, session);
    });
}

pub(crate) fn hid_extra_controls(ui: &mut Ui<'_>, session: &mut Session) {
    let open = session.is_open();
    let mut display_dirty = false;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            match session.hid_info.clone() {
                Some(info) => {
                    if info.numbered {
                        let mut ids = info.output_ids();
                        for id in info.input_ids() {
                            if !ids.contains(&id) {
                                ids.push(id);
                            }
                        }
                        ids.sort_unstable();
                        ui.text(tr("报告 ID", "Report ID")).text_sm().muted();
                        if ids.is_empty() {
                            ui.text(tr("无", "None")).text_sm().muted();
                        } else {
                            if !ids.contains(&session.hid.report_id) {
                                session.hid.report_id = ids[0];
                            }
                            let options: Vec<(u8, String)> = ids
                                .iter()
                                .map(|&id| (id, format!("{} {id}", tr("报告 ID", "Report ID"))))
                                .collect();
                            ui.select(&mut session.hid.report_id, &options)
                                .w(128)
                                .disabled(open);
                        }
                    } else {
                        ui.text(tr("报告 ID：无编号（0）", "Report ID: unnumbered (0)"))
                            .text_sm()
                            .muted();
                        session.hid.report_id = 0;
                    }
                    ui.text(format!(
                        "{}: {}",
                        tr("报告布局", "Report layout"),
                        info.summary()
                    ))
                    .text_sm()
                    .muted();
                }
                None => {
                    ui.text(tr("报告 ID", "Report ID")).text_sm().muted();
                    ui.number_input(&mut session.hid.report_id, 0..=255)
                        .w(68)
                        .disabled(open)
                        .tooltip(tr(
                            "输出报告首字节（默认 1）；设备无编号报告时填 0",
                            "First byte of output report (default 1); use 0 if the device has no report IDs",
                        ));
                    ui.text(tr("输出长度", "Output Length")).text_sm().muted();
                    ui.number_input(&mut session.hid.output_len_override, 0..=4096)
                        .w(68)
                        .disabled(open)
                        .tooltip(tr(
                            "描述符解析失败时手动指定输出报告总字节数（含报告 ID），0=交给系统",
                            "Total output report bytes (including report ID) when descriptor parsing fails; 0 = system default",
                        ));
                }
            }
            if ui
                .switch(&mut session.hid.trim_padding, tr("裁剪尾部填充", "Trim Trailing Padding"))
                .tooltip(tr(
                    "HID ASCII 显示：遇到 0x00 截断并去掉尾部 0xFF；HEX 保留原始长度",
                    "HID ASCII display: stop at 0x00 and strip trailing 0xFF; HEX keeps raw length",
                ))
                .changed()
            {
                display_dirty = true;
            }
            ui.vertical_separator();
            ui.text("Feature").text_sm().muted();
            ui.text_input(&mut session.feature_write)
                .w(150)
                .mono()
                .placeholder(tr("写入 HEX", "Write HEX"))
                .disabled(!open);
            if ui
                .button(tr("读", "Read"))
                .small()
                .disabled(!open)
                .tooltip(tr(
                    "读取当前报告 ID 的 Feature 报告",
                    "Read the Feature report for the current report ID",
                ))
                .clicked()
            {
                session.read_feature_report();
            }
            if ui
                .button(tr("写", "Write"))
                .small()
                .disabled(!open)
                .tooltip(tr(
                    "把左侧 HEX 写入当前报告 ID 的 Feature 报告",
                    "Write the HEX on the left to the Feature report for the current report ID",
                ))
                .clicked()
            {
                session.write_feature_report();
            }
            if let Some((report_id, data)) = &session.feature_last {
                ui.text(format!(
                    "{} Feature({report_id}): {}",
                    tr("上次读取", "Last read"),
                    format_hex_inline(data)
                ))
                .text_sm()
                .muted()
                .truncate();
            }
        });
    if display_dirty {
        session.rebuild_rows();
        if session.numeric_viz() {
            session.rebuild_wave_from_log();
        }
    }
}
