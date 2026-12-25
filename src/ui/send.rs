use cpui::{FileDialog, Key, Shortcut, Ui};

use crate::i18n::tr;
use crate::session::{
    ChecksumKind, CustomRule, FrameMode, LineEnding, Session, custom_frame_config_error,
    format_hex_inline,
};
use crate::storage::{QuickCommand, SendHistory};

pub(crate) fn custom_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let mut frame_changed = false;
    let mut apply = false;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text(tr("拆帧方式", "Framing")).text_sm().muted();
            let mode_opts = [
                (FrameMode::Separator, tr("分隔符", "Delimiter")),
                (FrameMode::HeaderFooter, tr("帧头帧尾", "Header/Footer")),
                (FrameMode::LengthField, tr("长度字段", "Length Field")),
                (FrameMode::FixedLength, tr("固定长度", "Fixed Length")),
            ];
            if ui
                .select(&mut session.custom.frame_mode, &mode_opts)
                .w(104)
                .tooltip(tr(
                    "分隔符：按分隔符拆帧；帧头帧尾：按 HEX 帧头/帧尾拆帧；长度字段：按帧内长度值拆帧；固定长度：每 N 字节一帧",
                    "Delimiter: split by delimiter; Header/Footer: split by HEX header/footer; Length Field: split by length value in frame; Fixed Length: one frame per N bytes",
                ))
                .changed()
            {
                frame_changed = true;
            }
            match session.custom.frame_mode {
                FrameMode::Separator => {
                    ui.text(tr("帧分隔符", "Frame Delimiter")).text_sm().muted();
                    if ui
                        .text_input(&mut session.custom.frame_sep)
                        .mono()
                        .w(70)
                        .placeholder("\\n")
                        .tooltip(tr(
                            "帧分隔符，支持 \\n \\r \\t \\0 \\xNN 转义；留空表示每次接收为一段",
                            "Frame delimiter, supports \\n \\r \\t \\0 \\xNN escapes; empty = each receive is one chunk",
                        ))
                        .changed()
                    {
                        frame_changed = true;
                    }
                }
                FrameMode::HeaderFooter => {
                    ui.text(tr("帧头", "Header")).text_sm().muted();
                    if ui
                        .text_input(&mut session.custom.header)
                        .mono()
                        .w(90)
                        .placeholder("AA 55")
                        .tooltip(tr(
                            "帧头 HEX，字节用空格分隔，如 AA 55；留空表示不限制帧头",
                            "Header HEX, space-separated bytes e.g. AA 55; empty = no header constraint",
                        ))
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text(tr("帧尾", "Footer")).text_sm().muted();
                    if ui
                        .text_input(&mut session.custom.footer)
                        .mono()
                        .w(90)
                        .placeholder("0D 0A")
                        .tooltip(tr(
                            "帧尾 HEX，如 0D 0A；为空时无法判断帧结束，暂不拆帧",
                            "Footer HEX e.g. 0D 0A; if empty, frame end cannot be detected and framing is skipped",
                        ))
                        .changed()
                    {
                        frame_changed = true;
                    }
                }
                FrameMode::LengthField => {
                    ui.text(tr("帧头", "Header")).text_sm().muted();
                    if ui
                        .text_input(&mut session.custom.header)
                        .mono()
                        .w(90)
                        .placeholder("AA 55")
                        .tooltip(tr(
                            "帧头 HEX，字节用空格分隔，如 AA 55；留空表示无帧头",
                            "Header HEX, space-separated bytes e.g. AA 55; empty = no header",
                        ))
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text(tr("长度偏移", "Length Offset")).text_sm().muted();
                    if ui
                        .number_input(&mut session.custom.length_offset, 0..=65_535)
                        .w(64)
                        .tooltip(tr(
                            "长度字段距帧起始（含帧头）的字节偏移",
                            "Byte offset of length field from frame start (including header)",
                        ))
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text(tr("长度字节", "Length Bytes")).text_sm().muted();
                    let size_opts = [(1u8, "1"), (2, "2"), (4, "4")];
                    if ui
                        .select(&mut session.custom.length_size, &size_opts)
                        .w(56)
                        .tooltip(tr("长度字段占用的字节数", "Bytes occupied by the length field"))
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text(tr("端序", "Endian")).text_sm().muted();
                    let endian_opts = [(false, tr("小端", "Little")), (true, tr("大端", "Big"))];
                    if ui
                        .select(&mut session.custom.length_big_endian, &endian_opts)
                        .w(76)
                        .tooltip(tr("长度字段的字节序", "Byte order of the length field"))
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text(tr("调整", "Adjust")).text_sm().muted();
                    if ui
                        .number_input(&mut session.custom.length_adjust, -4096..=4096)
                        .w(72)
                        .tooltip(tr(
                            "总帧长 = 长度字段值 + 调整值；可补偿长度是否含帧头/帧尾或校验",
                            "Total frame length = length value + adjust; compensates for header/footer or checksum inclusion",
                        ))
                        .changed()
                    {
                        frame_changed = true;
                    }
                }
                FrameMode::FixedLength => {
                    ui.text(tr("帧长", "Frame Length")).text_sm().muted();
                    if ui
                        .number_input(&mut session.custom.fixed_length, 1..=65_536)
                        .w(72)
                        .tooltip(tr("每帧固定字节数", "Fixed bytes per frame"))
                        .changed()
                    {
                        frame_changed = true;
                    }
                }
            }
            ui.checkbox(&mut session.custom.checksum_enabled, tr("校验", "Checksum"))
                .tooltip(tr(
                    "校验整帧末尾的校验字节（CRC16/CRC32/累加和），范围为前面的全部字节",
                    "Validate trailing checksum bytes (CRC16/CRC32/Sum8) over all preceding bytes",
                ));
            if session.custom.checksum_enabled {
                let checksum_opts = [
                    (ChecksumKind::Crc16, "CRC16"),
                    (ChecksumKind::Crc32, "CRC32"),
                    (ChecksumKind::Sum8, tr("累加和", "Sum8")),
                ];
                ui.select(&mut session.custom.checksum_kind, &checksum_opts)
                    .w(84)
                    .tooltip(tr(
                        "帧末尾校验算法：CRC16/CRC32 为 2/4 字节，累加和为 1 字节",
                        "Trailing checksum: CRC16/CRC32 use 2/4 bytes, Sum8 uses 1 byte",
                    ));
                let endian_opts = [(false, tr("小端", "Little")), (true, tr("大端", "Big"))];
                ui.select(&mut session.custom.checksum_big_endian, &endian_opts)
                    .w(76)
                    .disabled(session.custom.checksum_kind == ChecksumKind::Sum8)
                    .tooltip(tr(
                        "CRC16/CRC32 校验字节的字节序（累加和无字节序）",
                        "Byte order of CRC16/CRC32 checksum bytes (not applicable to Sum8)",
                    ));
                ui.checkbox(&mut session.custom.checksum_drop, tr("失败丢弃", "Drop Invalid"))
                    .tooltip(tr(
                        "校验失败时丢弃该帧；取消勾选则保留帧并高亮",
                        "Drop the frame on checksum mismatch; unchecked keeps and highlights it",
                    ));
            }
            ui.text(tr("关键字", "Keywords")).text_sm().muted();
            ui.text_input(&mut session.custom.keywords)
                .w(180)
                .placeholder(tr("过滤/高亮，逗号分隔", "Filter/highlight, comma-separated"))
                .clearable();
            ui.text(tr("波形字段", "Plot Field")).text_sm().muted();
            ui.text_input(&mut session.custom.plot_field)
                .w(96)
                .placeholder(tr("首个数值", "First number"))
                .clearable();
            if ui.button(tr("应用规则", "Apply Rules")).small().clicked() {
                apply = true;
            }
            if let Some(err) = custom_frame_config_error(&session.custom) {
                ui.text(err).text_sm().text_color(theme.danger);
            }
            if let Some(err) = &session.custom_rules_error {
                ui.text(err).text_sm().text_color(theme.danger);
            }
        });

    let mut remove: Option<usize> = None;
    for index in 0..session.custom.rules.len() {
        ui.row()
            .w_fill()
            .gap(6.0)
            .items_center()
            .children(|ui| {
                ui.text(tr("字段名", "Field Name")).text_sm().muted();
                ui.text_input(&mut session.custom.rules[index].name)
                    .w(96)
                    .placeholder(tr("名称", "Name"));
                ui.text(tr("正则", "Regex")).text_sm().muted();
                let submitted = ui
                    .text_input(&mut session.custom.rules[index].pattern)
                    .mono()
                    .w(360)
                    .placeholder(tr(
                        "正则表达式，取第 1 个捕获组或整个匹配",
                        "Regex; uses capture group 1 or the whole match",
                    ))
                    .submitted();
                if ui.button(tr("删除", "Delete")).small().clicked() {
                    remove = Some(index);
                }
                if submitted {
                    apply = true;
                }
            });
    }
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            if ui.button(tr("+ 添加规则", "+ Add Rule")).small().clicked() {
                session.custom.rules.push(CustomRule {
                    name: format!("{}{}", tr("字段", "Field "), session.custom.rules.len() + 1),
                    pattern: String::new(),
                });
            }
            ui.text(tr(
                "按选中方式拆帧后逐条应用字段正则；关键字非空时只显示命中帧并高亮",
                "Frames are split as selected, then each field regex is applied; if keywords are set, only matching frames are shown and highlighted",
            ))
                .text_sm()
                .muted();
        });
    if let Some(index) = remove {
        if index < session.custom.rules.len() {
            session.custom.rules.remove(index);
            apply = true;
        }
    }
    if frame_changed {
        session.clear_custom_buffer();
    }
    if apply {
        session.apply_custom_rules();
    }
}


pub(crate) fn send_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    history: &mut SendHistory,
    commands: &[QuickCommand],
    pending_send_file: &mut Option<usize>,
) {
    let open = session.is_open();
    let theme = ui.theme();
    let send_bg = crate::ui::send_background(&theme);
    let send_border = crate::ui::send_border(&theme);
    ui.column()
        .w_fill()
        .bg(send_bg)
        .border(1, send_border)
        .rounded_md()
        .p(6.0)
        .gap(6.0)
        .children(|ui| {
            // 快捷命令 + 文本工具合并成一行
            ui.row()
                .w_fill()
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr("快捷", "Quick")).text_sm().muted();
                    // 按首次出现顺序分组；全部无分组时不显示额外标签
                    let mut groups: Vec<(&str, Vec<&QuickCommand>)> = Vec::new();
                    for command in commands {
                        match groups
                            .iter_mut()
                            .find(|(group, _)| *group == command.group)
                        {
                            Some((_, items)) => items.push(command),
                            None => groups.push((command.group.as_str(), vec![command])),
                        }
                    }
                    for (group, items) in groups {
                        if !group.is_empty() {
                            ui.text(format!("{group}:")).text_sm().muted();
                        }
                        for command in items {
                            if ui
                                .button(command.name.as_str())
                                .small()
                                .tooltip(command.payload.as_str())
                                .clicked()
                            {
                                session.send_text = command.payload.clone();
                                if session.send_current() {
                                    let text = session.send_text.clone();
                                    history.record(&text);
                                    session.history_index = 0;
                                }
                            }
                        }
                    }
                    if ui
                        .button(tr("编辑", "Edit"))
                        .small()
                        .tooltip(tr("编辑快捷命令列表", "Edit quick commands"))
                        .clicked()
                    {
                        ui.open_dialog("commands");
                    }
                    ui.vertical_separator();
                    if ui
                        .button(tr("模板", "Templates"))
                        .small()
                        .tooltip(tr(
                            "发送文本模板，支持日期/时间/计数等变量",
                            "Send text templates with date/time/count variables",
                        ))
                        .clicked()
                    {
                        ui.open_dialog("send_templates");
                    }
                    let tools = ui
                        .button(tr("工具", "Tools"))
                        .small()
                        .tooltip(tr(
                            "文本、校验与扩展工具",
                            "Text, checksum and extra tools",
                        ))
                        .response();
                    let _ = ui.popover(&tools).children(|ui| {
                        if ui
                            .menu_item(tr("HEX↔文本", "HEX↔Text"))
                            .shortcut(Shortcut::new('e').alt())
                            .clicked()
                        {
                            session.toggle_hex_text();
                        }
                        if ui
                            .menu_item(tr("时间戳", "Timestamp"))
                            .shortcut(Shortcut::new('d').alt())
                            .clicked()
                        {
                            session.toggle_timestamp();
                        }
                        if ui
                            .menu_item("JSON")
                            .shortcut(Shortcut::new(Key::F2))
                            .clicked()
                        {
                            session.format_json();
                        }
                        if ui
                            .menu_item(tr("合并行", "Merge Lines"))
                            .shortcut(Shortcut::new(Key::F3))
                            .clicked()
                        {
                            session.merge_lines();
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item("CRC16")
                            .description(tr(
                                "在 HEX 发送内容后追加 CRC16-Modbus（低字节在前）",
                                "Append CRC16-Modbus to HEX send data (low byte first)",
                            ))
                            .clicked()
                        {
                            session.append_checksum(ChecksumKind::Crc16);
                        }
                        if ui
                            .menu_item("CRC32")
                            .description(tr(
                                "追加 CRC32 (IEEE，小端)",
                                "Append CRC32 (IEEE, little-endian)",
                            ))
                            .clicked()
                        {
                            session.append_checksum(ChecksumKind::Crc32);
                        }
                        if ui
                            .menu_item(tr("累加和", "Sum8"))
                            .description(tr("追加 8 位累加和", "Append 8-bit sum"))
                            .clicked()
                        {
                            session.append_checksum(ChecksumKind::Sum8);
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item(tr("发送文件", "Send File"))
                            .description(tr(
                                "选择本地文件，按当前连接分块发送",
                                "Pick a local file and send it in chunks over the current connection",
                            ))
                            .clicked()
                        {
                            *pending_send_file = Some(session.id);
                            ui.show_file_dialog("send_file", FileDialog::open_file());
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item(tr("自动应答", "Auto Reply"))
                            .description(tr(
                                "配置收到匹配内容时自动发送的回复规则",
                                "Configure rules that auto-send replies when received data matches",
                            ))
                            .clicked()
                        {
                            ui.open_dialog("auto_reply");
                        }
                        if ui
                            .menu_item(tr("脚本", "Script"))
                            .description(tr(
                                "用 Lua 脚本在收发数据时做转换/自动回复",
                                "Use Lua scripts to transform/auto-reply on send and receive",
                            ))
                            .clicked()
                        {
                            ui.open_dialog("script");
                        }
                    });
                    let file_status = session
                        .file_sending_name
                        .clone()
                        .map(|name| (name, session.file_queue_len()));
                    if let Some((name, remaining)) = file_status {
                        ui.text(format!(
                            "{} {name}: {} {remaining} {}",
                            tr("发送文件", "Sending file"),
                            tr("剩余", "remaining"),
                            tr("包", "packets")
                        ))
                        .text_sm()
                        .muted();
                        if ui.button(tr("停止文件", "Stop File")).small().clicked() {
                            session.cancel_file();
                        }
                    }
                });
            ui.row()
                .w_fill()
                .gap(8.0)
                .items_center()
                .children(|ui| {
                    let submitted = ui
                        .text_input(&mut session.send_text)
                        .placeholder(tr("输入发送内容，Enter 发送", "Enter send content, press Enter to send"))
                        .mono()
                        .w_fill()
                        .submitted();
                    let clicked = ui
                        .button(tr("发送", "Send"))
                        .primary()
                        .disabled(!open)
                        .clicked();
                    if (clicked || submitted) && session.send_current() {
                        let text = session.send_text.clone();
                        history.record(&text);
                        session.history_index = 0;
                    }
                });
            ui.row()
                .w_fill()
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    ui.checkbox(&mut session.send_hex, tr("HEX 发送", "Send HEX"));
                    let endings = [
                        (LineEnding::None, tr("无行尾", "No ending")),
                        (LineEnding::CrLf, "\\r\\n"),
                        (LineEnding::Lf, "\\n"),
                        (LineEnding::Cr, "\\r"),
                    ];
                    ui.select(&mut session.line_ending, &endings)
                        .w(100)
                        .tooltip(tr("发送时追加的行尾", "Line ending appended when sending"));

                    ui.vertical_separator();
                    let entries = history.entries();
                    let mut options: Vec<(usize, String)> = Vec::with_capacity(entries.len() + 1);
                    options.push((0, tr("历史记录", "History").to_string()));
                    for (index, item) in entries.iter().enumerate() {
                        let mut label = item.replace(['\r', '\n'], " ");
                        if label.chars().count() > 48 {
                            label = label.chars().take(45).collect::<String>() + "…";
                        }
                        options.push((index + 1, label));
                    }
                    let mut selected = session.history_index.min(options.len() - 1);
                    if ui
                        .select(&mut selected, &options)
                        .w(160)
                        .tooltip(tr("所有会话共享，已保存到本地", "Shared across sessions, saved locally"))
                        .changed()
                    {
                        if selected > 0 {
                            if let Some(text) = entries.get(selected - 1) {
                                session.send_text = text.clone();
                            }
                        }
                        session.history_index = selected;
                    }
                    if ui
                        .button(tr("管理", "Manage"))
                        .small()
                        .tooltip(tr("搜索、使用或删除发送历史", "Search, use, or delete send history"))
                        .clicked()
                    {
                        ui.open_dialog("history");
                    }

                    ui.vertical_separator();
                    // 循环发送：独立功能，单行时重复当前内容，多行批量时逐条轮发
                    if ui
                        .checkbox(&mut session.loop_send, tr("循环发送", "Loop Send"))
                        .tooltip(if session.batch_mode {
                            tr(
                                "按设定间隔在批量文本的各行之间循环发送",
                                "Cycle through batch text lines at the configured interval",
                            )
                        } else {
                            tr(
                                "按设定间隔重复发送上方单行内容",
                                "Repeat the single-line content above at the configured interval",
                            )
                        })
                        .changed()
                    {
                        session.reset_auto_timer();
                        session.batch_index = 0;
                    }
                    if ui
                        .number_input(&mut session.auto_interval_ms, 10..=600_000)
                        .step(10)
                        .no_steppers()
                        .w(78)
                        .tooltip(tr("循环发送间隔（毫秒）", "Loop send interval (ms)"))
                        .changed()
                    {
                        session.reset_auto_timer();
                    }
                    ui.text("ms").text_sm().muted();

                    ui.vertical_separator();
                    // 多行批量：独立功能，控制批量文本框与一次性批量发送
                    if ui
                        .checkbox(&mut session.batch_mode, tr("多行批量", "Batch Mode"))
                        .changed()
                    {
                        session.reset_auto_timer();
                        session.batch_index = 0;
                    }

                    let template_queued = session.template_queue_len();
                    if template_queued > 0 {
                        ui.text(format!(
                            "{} {template_queued} {}",
                            tr("模板队列剩余", "Template queue remaining"),
                            tr("条", "items")
                        ))
                        .text_sm()
                        .mono();
                        if ui.button(tr("停止", "Stop")).small().clicked() {
                            session.cancel_template_queue();
                            session.toast = Some(
                                tr("已停止模板发送", "Template send stopped").to_string(),
                            );
                        }
                    }

                    if let Some(err) = &session.send_error {
                        ui.text(err).text_sm().text_color(theme.danger);
                    }
                });
            if session.batch_mode {
                ui.column().w_fill().gap(6.0).children(|ui| {
                    ui.textarea(&mut session.batch_text)
                        .mono()
                        .h(76.0)
                        .w_fill()
                        .placeholder(tr(
                            "每行一条命令，空行忽略；HEX 模式下每行按十六进制解析",
                            "One command per line, blank lines ignored; in HEX mode each line is parsed as hex",
                        ));
                    let line_count = session.batch_lines().len();
                    ui.row()
                        .w_fill()
                        .gap(8.0)
                        .items_center()
                        .flex_wrap()
                        .children(|ui| {
                            if ui
                                .button(tr("批量发送", "Send Batch"))
                                .primary()
                                .disabled(!open || line_count == 0)
                                .clicked()
                            {
                                match session.queue_batch() {
                                    Ok(count) => {
                                        for line in session.batch_lines() {
                                            history.record(&line);
                                        }
                                        session.history_index = 0;
                                        session.toast = Some(format!(
                                            "{} {count} {} ({} {} ms)",
                                            tr("开始批量发送", "Batch send started:"),
                                            tr("条", "items"),
                                            tr("间隔", "interval"),
                                            session.batch_delay_ms
                                        ));
                                    }
                                    Err(e) => {
                                        session.last_error = Some(e.clone());
                                        session.send_error = Some(e.clone());
                                        session.toast = Some(e);
                                    }
                                }
                            }
                            ui.text(tr("行间隔", "Line Delay")).text_sm().muted();
                            ui.number_input(&mut session.batch_delay_ms, 0..=10_000)
                                .step(10)
                                .w(64)
                                .tooltip(tr(
                                    "批量发送每行之间的间隔（毫秒，0 = 连续发送）",
                                    "Delay between batch lines (ms, 0 = continuous)",
                                ));
                            ui.text("ms").text_sm().muted();
                            let queued = session.batch_queue_len();
                            if queued > 0 {
                                ui.text(format!(
                                    "{} {queued} {}",
                                    tr("队列剩余", "Queued"),
                                    tr("条", "items")
                                ))
                                .text_sm()
                                .mono();
                                if ui.button(tr("停止", "Stop")).small().clicked() {
                                    session.cancel_batch();
                                    session.toast = Some(
                                        tr("已停止批量发送", "Batch send stopped").to_string(),
                                    );
                                }
                            }
                            ui.text(format!(
                                "{} {line_count} {}; {}",
                                tr("共", "Total"),
                                tr("条", "items"),
                                tr(
                                    "开启“循环发送”后按上方间隔逐条轮发",
                                    "enable Loop Send to cycle through them at the interval above"
                                )
                            ))
                            .text_sm()
                            .muted();
                        });
                });
            }
        });
}

pub(crate) fn modbus_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let fc = session.modbus_build.fc;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text(tr("Modbus 组帧", "Modbus Builder")).text_sm().muted();
            ui.text(tr("从机", "Slave")).text_sm().muted();
            ui.number_input(&mut session.modbus_build.addr, 1..=247)
                .w(56)
                .no_steppers();
            let fc_opts = [
                (1u8, tr("01 读线圈", "01 Read Coils")),
                (2, tr("02 读离散输入", "02 Read Discrete Inputs")),
                (3, tr("03 读保持寄存器", "03 Read Holding Registers")),
                (4, tr("04 读输入寄存器", "04 Read Input Registers")),
                (5, tr("05 写单个线圈", "05 Write Single Coil")),
                (6, tr("06 写单个寄存器", "06 Write Single Register")),
                (0x08, tr("08 诊断", "08 Diagnostics")),
                (0x0F, tr("0F 写多个线圈", "0F Write Multiple Coils")),
                (0x10, tr("10 写多个寄存器", "10 Write Multiple Registers")),
                (0x11, tr("11 报告从站 ID", "11 Report Server ID")),
            ];
            ui.select(&mut session.modbus_build.fc, &fc_opts).w(185);
            if fc == 0x08 {
                ui.text(tr("子功能", "Subfunction")).text_sm().muted();
                ui.number_input(&mut session.modbus_build.start, 0..=65535)
                    .w(70)
                    .no_steppers()
                    .tooltip(tr(
                        "常用 0 = 返回查询数据",
                        "Common: 0 = Return Query Data",
                    ));
            } else if fc != 0x11 {
                ui.text(tr("起始", "Start")).text_sm().muted();
                ui.number_input(&mut session.modbus_build.start, 0..=65535)
                    .w(78)
                    .no_steppers();
            }
            match fc {
                0x08 => {
                    ui.text(tr("数据", "Data")).text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 0..=65535)
                        .w(78)
                        .no_steppers();
                }
                0x11 => {
                    ui.text(tr("无参数，直接发送", "No parameters")).text_sm().muted();
                }
                5 => {
                    ui.text(tr("值", "Value")).text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 0..=1)
                        .w(50)
                        .no_steppers()
                        .tooltip("0 = OFF, 1 = ON");
                }
                6 => {
                    ui.text(tr("写入值", "Write Value")).text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 0..=65535)
                        .w(78)
                        .no_steppers();
                }
                0x0F => {
                    ui.text_input(&mut session.modbus_build.values_text)
                        .placeholder(tr(
                            "线圈值 1/0，逗号分隔，如 1,0,1,1",
                            "Coil values 1/0, comma-separated, e.g. 1,0,1,1",
                        ))
                        .w(210)
                        .mono();
                }
                0x10 => {
                    ui.text_input(&mut session.modbus_build.values_text)
                        .placeholder(tr(
                            "写入值，逗号分隔，如 0x0001, 2",
                            "Write values, comma-separated, e.g. 0x0001, 2",
                        ))
                        .w(210)
                        .mono();
                }
                1 | 2 => {
                    ui.text(tr("数量", "Count")).text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 1..=2000)
                        .w(70)
                        .no_steppers();
                }
                _ => {
                    ui.text(tr("数量", "Count")).text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 1..=125)
                        .w(64)
                        .no_steppers();
                }
            }
            if ui.button(tr("生成并填入", "Build & Fill")).small().clicked() {
                match session.modbus_build.build() {
                    Ok(bytes) => {
                        session.send_text = format_hex_inline(&bytes);
                        session.send_hex = true;
                        session.send_error = None;
                        session.modbus_build.error = None;
                    }
                    Err(e) => session.modbus_build.error = Some(e),
                }
            }
            ui.vertical_separator();
            if ui
                .checkbox(&mut session.modbus_poll, tr("循环读取", "Poll"))
                .tooltip(tr("按当前组帧内容定时发送请求", "Send the built request periodically"))
                .changed()
            {
                if session.modbus_poll {
                    session.modbus_slave = false;
                    session.reset_modbus_slave();
                    session.modbus_table_poll = false;
                    session.modbus_table_next = None;
                    session.modbus_table_pending = None;
                    session.modbus_table_index = 0;
                }
                session.reset_modbus_poll();
            }
            if session.modbus_poll {
                if ui
                    .number_input(&mut session.modbus_poll_ms, 50..=600_000)
                    .step(50)
                    .w(78)
                    .tooltip(tr("循环读取间隔（毫秒）", "Poll interval (ms)"))
                    .changed()
                {
                    session.reset_modbus_poll();
                }
                ui.text("ms").text_sm().muted();
            }
            ui.vertical_separator();
            if ui
                .checkbox(&mut session.modbus_slave, tr("从站模拟", "Slave Sim"))
                .tooltip(tr(
                    "启用后自动解析 Modbus 请求并按从站数据回复匹配地址的请求",
                    "Parse Modbus requests and reply to matching addresses using slave data",
                ))
                .changed()
            {
                if session.modbus_slave {
                    session.modbus_poll = false;
                    session.reset_modbus_poll();
                    session.modbus_table_poll = false;
                    session.modbus_table_next = None;
                    session.modbus_table_pending = None;
                    session.modbus_table_index = 0;
                }
                session.reset_modbus_slave();
            }
            if ui
                .button(tr("从站数据", "Slave Data"))
                .small()
                .tooltip(tr("设置从机地址与线圈/寄存器数据", "Set slave address and coil/register data"))
                .clicked()
            {
                ui.open_dialog("modbus_slave");
            }
            if ui
                .button(tr("批量轮询", "Batch Poll"))
                .small()
                .tooltip(tr(
                    "配置多条 Modbus 读请求并轮询显示结果",
                    "Configure multiple Modbus read requests and poll results",
                ))
                .clicked()
            {
                ui.open_dialog("modbus_table");
            }
            if session.modbus_table_poll {
                ui.text(format!(
                    "{} {} {}",
                    tr("批量", "Batch"),
                    session.modbus_table_entries.len(),
                    tr("项", "items")
                ))
                .text_sm()
                .muted();
            }
            if let Some(err) = &session.modbus_build.error {
                ui.text(err).text_sm().text_color(theme.danger);
            }
        });
}
