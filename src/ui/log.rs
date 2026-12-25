use cpui::{FileDialog, Ui};

use crate::session::{DisplayMode, EncodingKind, EntryKind, HighlightColor, Protocol, Session};
use crate::share::LogShare;
use crate::ui::selection_background;

pub(crate) fn receive_toolbar_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    pending_save: &mut Option<usize>,
    pending_html: &mut Option<usize>,
    pending_log_csv: &mut Option<usize>,
    share: &mut Option<LogShare>,
    upload_url: &mut String,
) {
    let mut display_dirty = false;
    let mut encoding_changed = false;
    let previous_protocol = session.protocol;
    ui.row()
        .w_fill()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            if ui.segmented(&mut session.display_mode).children(|group| {
                group.item(DisplayMode::Ascii, "ASCII");
                group.item(DisplayMode::Hex, "HEX");
                group.item(DisplayMode::Both, "HEX+ASCII");
            }) {
                display_dirty = true;
            }
            let encoding_opts = [(EncodingKind::Utf8, "UTF-8"), (EncodingKind::Gbk, "GBK")];
            if ui
                .select(&mut session.encoding, &encoding_opts)
                .w(92)
                .disabled(session.display_mode != DisplayMode::Ascii)
                .tooltip("ASCII 显示与文本发送编码")
                .changed()
            {
                display_dirty = true;
                encoding_changed = true;
            }
            if ui.checkbox(&mut session.show_time, "时间戳").changed() {
                display_dirty = true;
            }
            if ui
                .checkbox(&mut session.show_delta, "时间差")
                .tooltip("显示与上一条日志的时间差（ΔT）")
                .changed()
            {
                display_dirty = true;
            }
            if ui.checkbox(&mut session.show_tx, "显示发送").changed() {
                display_dirty = true;
            }
            ui.checkbox(&mut session.auto_scroll, "自动滚动")
                .tooltip("自动滚屏；关闭则固定在当前位置（Alt+W 切换）");
            ui.vertical_separator();
            if ui.button("清空").small().tooltip("清空当前日志").clicked() {
                session.clear_log();
            }
            let selected_count = session.selected_log_count();
            if ui
                .button("复制")
                .small()
                .disabled(selected_count == 0)
                .tooltip("复制框选的日志行（鼠标悬停在日志区时 Ctrl+A 全选、Ctrl+C 复制）")
                .clicked()
            {
                let text = session.copy_selected_text();
                if !text.is_empty() {
                    ui.copy_text(text.as_str());
                    session.toast = Some(format!("已复制 {selected_count} 行"));
                }
            }
            if ui
                .button("保存")
                .small()
                .tooltip("保存当前日志到文件")
                .clicked()
            {
                *pending_save = Some(session.id);
                ui.show_file_dialog(
                    "save_log",
                    FileDialog::save_file()
                        .filter("文本日志", &["txt", "log"])
                        .file_name("serial_log.txt"),
                );
            }
            if ui
                .button("HTML")
                .small()
                .tooltip("导出带样式的独立 HTML 日志")
                .clicked()
            {
                *pending_html = Some(session.id);
                ui.show_file_dialog(
                    "export_html",
                    FileDialog::save_file()
                        .filter("HTML 网页", &["html", "htm"])
                        .file_name("serial_log.html"),
                );
            }
            if ui
                .button("CSV")
                .small()
                .tooltip("导出当前日志为 CSV 文件")
                .clicked()
            {
                *pending_log_csv = Some(session.id);
                ui.show_file_dialog(
                    "export_log_csv",
                    FileDialog::save_file()
                        .filter("CSV 文件", &["csv"])
                        .file_name("serial_log.csv"),
                );
            }
            if ui
                .button("上传")
                .small()
                .tooltip("上传当前日志：配置了上传接口则 POST 到该接口，否则生成局域网链接（在“设置”中配置接口）")
                .clicked()
            {
                upload_log(ui, session, share, upload_url);
            }
            ui.vertical_separator();
            let protocol_opts = [
                (Protocol::Raw, "原始数据"),
                (Protocol::ModbusRtu, "Modbus RTU"),
                (Protocol::Custom, "自定义解析"),
            ];
            if ui
                .select(&mut session.protocol, &protocol_opts)
                .w(140)
                .tooltip("接收数据解析协议")
                .changed()
                && session.protocol != previous_protocol
            {
                session.reset_protocol();
                if session.numeric_viz() {
                    session.rebuild_wave_from_log();
                }
            }
        });
    if encoding_changed {
        session.clear_custom_buffer();
    }
    if display_dirty {
        session.rebuild_rows();
        if session.numeric_viz() {
            session.rebuild_wave_from_log();
        }
    }
}


pub(crate) fn upload_log(
    ui: &mut Ui<'_>,
    session: &mut Session,
    share: &mut Option<LogShare>,
    upload_url: &mut String,
) {
    let text = session.export_log_text();
    if text.trim().is_empty() {
        session.toast = Some("日志为空，无法上传".to_string());
        return;
    }
    let endpoint = upload_url.trim().to_string();
    if !endpoint.is_empty() {
        *upload_url = endpoint.clone();
        match crate::upload::post_file(
            &endpoint,
            "serial_log.txt",
            text.as_bytes(),
            "text/plain; charset=utf-8",
        ) {
            Ok(body) => {
                let body = body.trim().to_string();
                let summary = if body.is_empty() {
                    "(空响应)".to_string()
                } else {
                    body.chars().take(300).collect::<String>()
                };
                let copied = if body.is_empty() {
                    endpoint.clone()
                } else {
                    body.clone()
                };
                ui.copy_text(copied.as_str());
                session.push_note(
                    format!("日志已上传到 {endpoint}，响应: {summary}（已复制到剪贴板）"),
                    EntryKind::Note,
                );
                session.toast = Some("日志已上传到接口，响应已复制到剪贴板".to_string());
            }
            Err(e) => {
                session.last_error = Some(e.clone());
                session.toast = Some(e.clone());
                session.push_note(e, EntryKind::Error);
            }
        }
        return;
    }
    if share.is_none() {
        match LogShare::start() {
            Ok(server) => *share = Some(server),
            Err(e) => {
                session.last_error = Some(e.clone());
                session.toast = Some(e.clone());
                session.push_note(e, EntryKind::Error);
                return;
            }
        }
    }
    if let Some(server) = share.as_ref() {
        let url = server.publish(text);
        ui.copy_text(url.as_str());
        session.push_note(
            format!("日志已上传，链接已复制到剪贴板: {url}（同一局域网内其他电脑用浏览器打开）"),
            EntryKind::Note,
        );
        session.toast = Some("日志已上传，链接已复制到剪贴板".to_string());
    }
}


fn highlight_color(theme: &cpui::Theme, color: HighlightColor) -> cpui::Color {
    match color {
        HighlightColor::Red => theme.danger,
        HighlightColor::Orange => cpui::Color::hex(0xf97316),
        HighlightColor::Yellow => theme.warning,
        HighlightColor::Green => theme.success,
        HighlightColor::Blue => theme.accent,
        HighlightColor::Purple => cpui::Color::hex(0xa855f7),
        HighlightColor::Cyan => cpui::Color::hex(0x06b6d4),
    }
}

pub(crate) fn log_ui(ui: &mut Ui<'_>, session: &mut Session, pending_import: &mut Option<usize>) {
    let theme = ui.theme();
    let mut display_dirty = false;
    ui.row()
        .w_fill()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text("搜索").text_sm().muted();
            if ui
                .text_input(&mut session.log_search)
                .w(150)
                .placeholder("过滤/高亮关键字")
                .clearable()
                .changed()
            {
                display_dirty = true;
            }
            if ui
                .checkbox(&mut session.filter_log, "仅显示匹配")
                .tooltip("只显示包含搜索关键字的日志行")
                .changed()
            {
                display_dirty = true;
            }
            ui.text("高亮").text_sm().muted();
            if ui
                .text_input(&mut session.log_keywords)
                .w(120)
                .placeholder("关键字[:颜色]")
                .tooltip("多个关键字用逗号分隔；可用 关键字:颜色 指定高亮色，如 error:red")
                .clearable()
                .changed()
            {
                display_dirty = true;
            }
            if ui
                .button("规则")
                .small()
                .tooltip("编辑高亮关键字与颜色")
                .clicked()
            {
                ui.open_dialog("highlight_rules");
            }
            ui.checkbox(&mut session.keyword_notify, "提示")
                .tooltip("收到匹配高亮关键字的 RX 数据时发出提示音并闪烁任务栏")
                .changed();
            ui.vertical_separator();
            let pause_label = if session.paused { "继续" } else { "暂停" };
            if ui
                .button(pause_label)
                .small()
                .tooltip("暂停/继续采集：暂停期间收到的数据不记录")
                .clicked()
            {
                session.paused = !session.paused;
            }
            if session.paused {
                ui.text("已暂停").text_sm().text_color(theme.danger);
            }
            ui.vertical_separator();
            if ui
                .checkbox(&mut session.auto_save, "自动保存")
                .tooltip("实时把日志写入 logs 目录（约 5MB 自动分片）")
                .changed()
            {
                session.sync_auto_save();
                let message = if session.auto_save {
                    format!(
                        "自动保存到: {}",
                        session
                            .auto_save_path
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default()
                    )
                } else {
                    "已停止自动保存".to_string()
                };
                session.toast = Some(message);
            }
            if session.auto_save {
                if let Some(path) = &session.auto_save_path {
                    ui.text(
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    )
                    .text_sm()
                    .muted()
                    .truncate();
                }
            }
            if ui
                .button("导入")
                .small()
                .tooltip("导入已保存的日志文件；RX 数据会按当前协议重新解析并进入可视化")
                .clicked()
            {
                *pending_import = Some(session.id);
                ui.show_file_dialog(
                    "import_log",
                    FileDialog::open_file().filter("日志文件", &["txt", "log"]),
                );
            }
        });
    if display_dirty {
        session.rebuild_rows();
    }
    if session.rows.is_empty() {
        session.log_hovered = false;
        session.log_selecting = false;
        ui.column()
            .w_fill()
            .h_fill()
            .bordered()
            .rounded_md()
            .center()
            .children(|ui| {
                ui.text("暂无数据，打开设备后接收/发送内容会显示在这里").muted();
            });
        return;
    }

    // 行级框选：按下某行作为锚点，拖动经过的行更新终点；Shift+点击可扩展
    let selection_range = session.selected_log_range();
    let anchor_before = session.log_sel_anchor;
    let pressed = ui.input().pressed;
    let released = ui.input().released;
    let shift = ui.input().shift;
    let mut pressed_row: Option<u64> = None;
    let mut hovered_row: Option<u64> = None;

    let rows = &session.rows;
    let auto_scroll = session.auto_scroll;
    let selected_bg = selection_background(&theme);
    let search_needle = session.log_search.trim().to_lowercase();
    let searching = !search_needle.is_empty();
    let matched_bg = theme
        .background
        .mix(theme.accent, if theme.is_dark() { 0.22 } else { 0.16 });
    let mut list = ui
        .list(rows.len())
        .estimated_row_height(22.0)
        .h_fill()
        .bordered()
        .rounded_md();
    if auto_scroll {
        list = list.stick_to_end();
    }
    let list_response = list.row_key(|row| rows[row].id).show(|ui, row| {
        let entry = &rows[row];
        let selected = selection_range.is_some_and(|(lo, hi)| entry.id >= lo && entry.id <= hi);
        let matched = searching && entry.text.to_lowercase().contains(&search_needle);
        let color = if let Some(highlight) = entry.highlight_color {
            highlight_color(&theme, highlight)
        } else if entry.highlight {
            theme.warning
        } else if matches!(entry.kind, EntryKind::Rx | EntryKind::Tx) && looks_like_json(&entry.text)
        {
            theme.success
        } else {
            match entry.kind {
                EntryKind::Rx => theme.foreground,
                EntryKind::Tx => theme.accent,
                EntryKind::Note => theme.muted_foreground,
                EntryKind::Error => theme.danger,
            }
        };
        let (_, response) = ui
            .row()
            .w_fill()
            .gap(8.0)
            .items_start()
            .px(6.0)
            .when(selected, |row| {
                row.bg(selected_bg).border(1, theme.accent).rounded_sm()
            })
            .when(!selected && matched, |row| row.bg(matched_bg).rounded_sm())
            .children_with_response(|ui| {
                let number_color = if selected {
                    theme.accent
                } else {
                    theme.muted_foreground
                };
                ui.text(format!("{}", row + 1))
                    .mono()
                    .text_sm()
                    .text_color(number_color)
                    .w(28.0);
                ui.text(&entry.text)
                    .mono()
                    .text_sm()
                    .text_color(color)
                    .w_fill();
            });
        if response.hovered() {
            hovered_row = Some(entry.id);
            if pressed {
                pressed_row = Some(entry.id);
            }
        }
    });

    // 鼠标只要在日志内容区域（含行下方空白区域）就允许 Ctrl+A / Ctrl+C
    let pointer_inside_list = ui
        .input()
        .pointer
        .is_some_and(|(x, y)| list_response.rect().contains(x, y));
    session.log_hovered = hovered_row.is_some() || pointer_inside_list;
    if let Some(id) = pressed_row {
        if shift && anchor_before.is_some() {
            session.log_sel_end = Some(id);
        } else {
            session.log_sel_anchor = Some(id);
            session.log_sel_end = Some(id);
        }
        session.log_selecting = true;
    }
    if session.log_selecting {
        if let Some(id) = hovered_row {
            session.log_sel_end = Some(id);
        }
        if released {
            session.log_selecting = false;
        }
    }
}

/// 判断日志内容是否像 JSON（去掉前缀后以 { 或 [ 开头且含双引号），用于高亮成绿色。
pub(crate) fn looks_like_json(text: &str) -> bool {
    let body = text
        .split_once("  ")
        .map(|(_, rest)| rest)
        .unwrap_or(text)
        .trim_start();
    (body.starts_with('{') || body.starts_with('[')) && body.contains('"')
}
