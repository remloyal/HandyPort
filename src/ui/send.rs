use cpui::{FileDialog, Ui};

use crate::session::{
    ChecksumKind, CustomRule, FrameMode, LineEnding, Session, custom_frame_config_error,
    format_hex_inline,
};
use crate::storage::SendHistory;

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
            ui.text("自定义解析").text_sm().muted();
            ui.text("拆帧方式").text_sm().muted();
            let mode_opts = [
                (FrameMode::Separator, "分隔符"),
                (FrameMode::HeaderFooter, "帧头帧尾"),
                (FrameMode::LengthField, "长度字段"),
                (FrameMode::FixedLength, "固定长度"),
            ];
            if ui
                .select(&mut session.custom.frame_mode, &mode_opts)
                .w(104)
                .tooltip("分隔符：按分隔符拆帧；帧头帧尾：按 HEX 帧头/帧尾拆帧；长度字段：按帧内长度值拆帧；固定长度：每 N 字节一帧")
                .changed()
            {
                frame_changed = true;
            }
            match session.custom.frame_mode {
                FrameMode::Separator => {
                    ui.text("帧分隔符").text_sm().muted();
                    if ui
                        .text_input(&mut session.custom.frame_sep)
                        .mono()
                        .w(70)
                        .placeholder("\\n")
                        .tooltip("帧分隔符，支持 \\n \\r \\t \\0 \\xNN 转义；留空表示每次接收为一段")
                        .changed()
                    {
                        frame_changed = true;
                    }
                }
                FrameMode::HeaderFooter => {
                    ui.text("帧头").text_sm().muted();
                    if ui
                        .text_input(&mut session.custom.header)
                        .mono()
                        .w(90)
                        .placeholder("AA 55")
                        .tooltip("帧头 HEX，字节用空格分隔，如 AA 55；留空表示不限制帧头")
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text("帧尾").text_sm().muted();
                    if ui
                        .text_input(&mut session.custom.footer)
                        .mono()
                        .w(90)
                        .placeholder("0D 0A")
                        .tooltip("帧尾 HEX，如 0D 0A；为空时无法判断帧结束，暂不拆帧")
                        .changed()
                    {
                        frame_changed = true;
                    }
                }
                FrameMode::LengthField => {
                    ui.text("帧头").text_sm().muted();
                    if ui
                        .text_input(&mut session.custom.header)
                        .mono()
                        .w(90)
                        .placeholder("AA 55")
                        .tooltip("帧头 HEX，字节用空格分隔，如 AA 55；留空表示无帧头")
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text("长度偏移").text_sm().muted();
                    if ui
                        .number_input(&mut session.custom.length_offset, 0..=65_535)
                        .w(64)
                        .tooltip("长度字段距帧起始（含帧头）的字节偏移")
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text("长度字节").text_sm().muted();
                    let size_opts = [(1u8, "1"), (2, "2"), (4, "4")];
                    if ui
                        .select(&mut session.custom.length_size, &size_opts)
                        .w(56)
                        .tooltip("长度字段占用的字节数")
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text("端序").text_sm().muted();
                    let endian_opts = [(false, "小端"), (true, "大端")];
                    if ui
                        .select(&mut session.custom.length_big_endian, &endian_opts)
                        .w(76)
                        .tooltip("长度字段的字节序")
                        .changed()
                    {
                        frame_changed = true;
                    }
                    ui.text("调整").text_sm().muted();
                    if ui
                        .number_input(&mut session.custom.length_adjust, -4096..=4096)
                        .w(72)
                        .tooltip("总帧长 = 长度字段值 + 调整值；可补偿长度是否含帧头/帧尾或校验")
                        .changed()
                    {
                        frame_changed = true;
                    }
                }
                FrameMode::FixedLength => {
                    ui.text("帧长").text_sm().muted();
                    if ui
                        .number_input(&mut session.custom.fixed_length, 1..=65_536)
                        .w(72)
                        .tooltip("每帧固定字节数")
                        .changed()
                    {
                        frame_changed = true;
                    }
                }
            }
            ui.text("关键字").text_sm().muted();
            ui.text_input(&mut session.custom.keywords)
                .w(180)
                .placeholder("过滤/高亮，逗号分隔")
                .clearable();
            ui.text("波形字段").text_sm().muted();
            ui.text_input(&mut session.custom.plot_field)
                .w(96)
                .placeholder("首个数值")
                .clearable();
            if ui.button("应用规则").small().clicked() {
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
                ui.text("字段名").text_sm().muted();
                ui.text_input(&mut session.custom.rules[index].name)
                    .w(96)
                    .placeholder("名称");
                ui.text("正则").text_sm().muted();
                let submitted = ui
                    .text_input(&mut session.custom.rules[index].pattern)
                    .mono()
                    .w(360)
                    .placeholder("正则表达式，取第 1 个捕获组或整个匹配")
                    .submitted();
                if ui.button("删除").small().clicked() {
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
            if ui.button("+ 添加规则").small().clicked() {
                session.custom.rules.push(CustomRule {
                    name: format!("字段{}", session.custom.rules.len() + 1),
                    pattern: String::new(),
                });
            }
            ui.text("按选中方式拆帧后逐条应用字段正则；关键字非空时只显示命中帧并高亮")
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
    commands: &[(String, String)],
    pending_send_file: &mut Option<usize>,
) {
    let open = session.is_open();
    let theme = ui.theme();
    ui.column()
        .w_fill()
        .bg_surface()
        .bordered()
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
                    ui.text("快捷").text_sm().muted();
                    for (name, payload) in commands {
                        if ui
                            .button(name.as_str())
                            .small()
                            .tooltip(payload.as_str())
                            .clicked()
                        {
                            session.send_text = payload.clone();
                            if session.send_current() {
                                let text = session.send_text.clone();
                                history.record(&text);
                                session.history_index = 0;
                            }
                        }
                    }
                    if ui
                        .button("编辑")
                        .small()
                        .tooltip("编辑快捷命令列表")
                        .clicked()
                    {
                        ui.open_dialog("commands");
                    }
                    ui.vertical_separator();
                    ui.text("工具").text_sm().muted();
                    if ui.button("HEX↔文本").small().tooltip("Alt+E：十六进制与文本互转").clicked() {
                        session.toggle_hex_text();
                    }
                    if ui
                        .button("时间戳")
                        .small()
                        .tooltip("Alt+D：Unix 时间戳↔本地时间")
                        .clicked()
                    {
                        session.toggle_timestamp();
                    }
                    if ui
                        .button("JSON")
                        .small()
                        .tooltip("F2：格式化发送框中的 JSON")
                        .clicked()
                    {
                        session.format_json();
                    }
                    if ui
                        .button("合并行")
                        .small()
                        .tooltip("F3：把发送框内容合并为一行")
                        .clicked()
                    {
                        session.merge_lines();
                    }
                    ui.vertical_separator();
                    if ui
                        .button("CRC16")
                        .small()
                        .tooltip("在 HEX 发送内容后追加 CRC16-Modbus（低字节在前）")
                        .clicked()
                    {
                        session.append_checksum(ChecksumKind::Crc16);
                    }
                    if ui
                        .button("CRC32")
                        .small()
                        .tooltip("追加 CRC32 (IEEE，小端)")
                        .clicked()
                    {
                        session.append_checksum(ChecksumKind::Crc32);
                    }
                    if ui
                        .button("累加和")
                        .small()
                        .tooltip("追加 8 位累加和")
                        .clicked()
                    {
                        session.append_checksum(ChecksumKind::Sum8);
                    }
                    ui.vertical_separator();
                    if ui
                        .button("发送文件")
                        .small()
                        .tooltip("选择本地文件，按当前连接分块发送")
                        .clicked()
                    {
                        *pending_send_file = Some(session.id);
                        ui.show_file_dialog("send_file", FileDialog::open_file());
                    }
                    if ui
                        .button("自动应答")
                        .small()
                        .tooltip("配置收到匹配内容时自动发送的回复规则")
                        .clicked()
                    {
                        ui.open_dialog("auto_reply");
                    }
                    if ui
                        .button("脚本")
                        .small()
                        .tooltip("用 Lua 脚本在收发数据时做转换/自动回复")
                        .clicked()
                    {
                        ui.open_dialog("script");
                    }
                    let file_status = session
                        .file_sending_name
                        .clone()
                        .map(|name| (name, session.file_queue_len()));
                    if let Some((name, remaining)) = file_status {
                        ui.text(format!("发送文件 {name}: 剩余 {remaining} 包"))
                            .text_sm()
                            .muted();
                        if ui.button("停止文件").small().clicked() {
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
                        .placeholder("输入发送内容，Enter 发送")
                        .mono()
                        .w_fill()
                        .submitted();
                    let clicked = ui.button("发送").primary().disabled(!open).clicked();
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
                    ui.checkbox(&mut session.send_hex, "HEX 发送");
                    let endings = [
                        (LineEnding::None, "无行尾"),
                        (LineEnding::CrLf, "\\r\\n"),
                        (LineEnding::Lf, "\\n"),
                        (LineEnding::Cr, "\\r"),
                    ];
                    ui.select(&mut session.line_ending, &endings)
                        .w(100)
                        .tooltip("发送时追加的行尾");

                    let entries = history.entries();
                    let mut options: Vec<(usize, String)> = Vec::with_capacity(entries.len() + 1);
                    options.push((0, "历史记录".to_string()));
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
                        .tooltip("所有会话共享，已保存到本地")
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
                        .button("管理")
                        .small()
                        .tooltip("搜索、使用或删除发送历史")
                        .clicked()
                    {
                        ui.open_dialog("history");
                    }

                    ui.vertical_separator();
                    // 循环发送：独立功能，单行时重复当前内容，多行批量时逐条轮发
                    if ui
                        .checkbox(&mut session.loop_send, "循环发送")
                        .tooltip(if session.batch_mode {
                            "按设定间隔在批量文本的各行之间循环发送"
                        } else {
                            "按设定间隔重复发送上方单行内容"
                        })
                        .changed()
                    {
                        session.reset_auto_timer();
                        session.batch_index = 0;
                    }
                    if ui
                        .number_input(&mut session.auto_interval_ms, 10..=600_000)
                        .step(10)
                        .w(78)
                        .tooltip("循环发送间隔（毫秒）")
                        .changed()
                    {
                        session.reset_auto_timer();
                    }
                    ui.text("ms").text_sm().muted();

                    ui.vertical_separator();
                    // 多行批量：独立功能，控制批量文本框与一次性批量发送
                    if ui.checkbox(&mut session.batch_mode, "多行批量").changed() {
                        session.reset_auto_timer();
                        session.batch_index = 0;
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
                        .placeholder("每行一条命令，空行忽略；HEX 模式下每行按十六进制解析");
                    let line_count = session.batch_lines().len();
                    ui.row()
                        .w_fill()
                        .gap(8.0)
                        .items_center()
                        .flex_wrap()
                        .children(|ui| {
                            if ui
                                .button("批量发送")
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
                                            "开始批量发送 {count} 条（间隔 {} ms）",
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
                            ui.text("行间隔").text_sm().muted();
                            ui.number_input(&mut session.batch_delay_ms, 0..=10_000)
                                .step(10)
                                .w(64)
                                .tooltip("批量发送每行之间的间隔（毫秒，0 = 连续发送）");
                            ui.text("ms").text_sm().muted();
                            let queued = session.batch_queue_len();
                            if queued > 0 {
                                ui.text(format!("队列剩余 {queued} 条"))
                                    .text_sm()
                                    .mono();
                                if ui.button("停止").small().clicked() {
                                    session.cancel_batch();
                                    session.toast = Some("已停止批量发送".to_string());
                                }
                            }
                            ui.text(format!(
                                "共 {line_count} 条；开启“循环发送”后按上方间隔逐条轮发"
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
            ui.text("Modbus 组帧").text_sm().muted();
            ui.text("从机").text_sm().muted();
            ui.number_input(&mut session.modbus_build.addr, 1..=247)
                .w(56)
                .no_steppers();
            let fc_opts = [
                (1u8, "01 读线圈"),
                (2, "02 读离散输入"),
                (3, "03 读保持寄存器"),
                (4, "04 读输入寄存器"),
                (5, "05 写单个线圈"),
                (6, "06 写单个寄存器"),
                (0x0F, "0F 写多个线圈"),
                (0x10, "10 写多个寄存器"),
            ];
            ui.select(&mut session.modbus_build.fc, &fc_opts).w(185);
            ui.text("起始").text_sm().muted();
            ui.number_input(&mut session.modbus_build.start, 0..=65535)
                .w(78)
                .no_steppers();
            match fc {
                5 => {
                    ui.text("值").text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 0..=1)
                        .w(50)
                        .no_steppers()
                        .tooltip("0 = OFF，1 = ON");
                }
                6 => {
                    ui.text("写入值").text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 0..=65535)
                        .w(78)
                        .no_steppers();
                }
                0x0F => {
                    ui.text_input(&mut session.modbus_build.values_text)
                        .placeholder("线圈值 1/0，逗号分隔，如 1,0,1,1")
                        .w(210)
                        .mono();
                }
                0x10 => {
                    ui.text_input(&mut session.modbus_build.values_text)
                        .placeholder("写入值，逗号分隔，如 0x0001, 2")
                        .w(210)
                        .mono();
                }
                1 | 2 => {
                    ui.text("数量").text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 1..=2000)
                        .w(70)
                        .no_steppers();
                }
                _ => {
                    ui.text("数量").text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 1..=125)
                        .w(64)
                        .no_steppers();
                }
            }
            if ui.button("生成并填入").small().clicked() {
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
                .checkbox(&mut session.modbus_poll, "循环读取")
                .tooltip("按当前组帧内容定时发送请求")
                .changed()
            {
                if session.modbus_poll {
                    session.modbus_slave = false;
                    session.reset_modbus_slave();
                }
                session.reset_modbus_poll();
            }
            if session.modbus_poll {
                if ui
                    .number_input(&mut session.modbus_poll_ms, 50..=600_000)
                    .step(50)
                    .w(78)
                    .tooltip("循环读取间隔（毫秒）")
                    .changed()
                {
                    session.reset_modbus_poll();
                }
                ui.text("ms").text_sm().muted();
            }
            ui.vertical_separator();
            if ui
                .checkbox(&mut session.modbus_slave, "从站模拟")
                .tooltip("启用后自动解析 Modbus 请求并按从站数据回复匹配地址的请求")
                .changed()
            {
                if session.modbus_slave {
                    session.modbus_poll = false;
                    session.reset_modbus_poll();
                }
                session.reset_modbus_slave();
            }
            if ui
                .button("从站数据")
                .small()
                .tooltip("设置从机地址与线圈/寄存器数据")
                .clicked()
            {
                ui.open_dialog("modbus_slave");
            }
            if let Some(err) = &session.modbus_build.error {
                ui.text(err).text_sm().text_color(theme.danger);
            }
        });
}
