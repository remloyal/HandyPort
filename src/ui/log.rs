use cpui::{FileDialog, Ui};

use crate::i18n::tr;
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
                .tooltip(tr(
                    "ASCII 显示与文本发送编码",
                    "Encoding for ASCII display and text sending",
                ))
                .changed()
            {
                display_dirty = true;
                encoding_changed = true;
            }
            if ui
                .checkbox(&mut session.show_time, tr("时间戳", "Timestamp"))
                .changed()
            {
                display_dirty = true;
            }
            if ui
                .checkbox(&mut session.show_delta, tr("时间差", "Delta"))
                .tooltip(tr(
                    "显示与上一条日志的时间差（ΔT）",
                    "Show time delta from the previous log entry (ΔT)",
                ))
                .changed()
            {
                display_dirty = true;
            }
            if ui
                .checkbox(&mut session.show_tx, tr("显示发送", "Show TX"))
                .changed()
            {
                display_dirty = true;
            }
            ui.checkbox(&mut session.auto_scroll, tr("自动滚动", "Auto Scroll"))
                .tooltip(tr(
                    "自动滚屏；关闭则固定在当前位置（Alt+W 切换）",
                    "Auto-scroll; when off, stay at current position (Alt+W toggles)",
                ));
            ui.vertical_separator();
            if ui
                .button(tr("清空", "Clear"))
                .small()
                .tooltip(tr("清空当前日志", "Clear current log"))
                .clicked()
            {
                session.clear_log();
            }
            let selected_count = session.selected_log_count();
            if ui
                .button(tr("复制", "Copy"))
                .small()
                .disabled(selected_count == 0)
                .tooltip(tr(
                    "复制框选的日志行（鼠标悬停在日志区时 Ctrl+A 全选、Ctrl+C 复制）",
                    "Copy selected log lines (with pointer over log: Ctrl+A selects all, Ctrl+C copies)",
                ))
                .clicked()
            {
                let text = session.copy_selected_text();
                if !text.is_empty() {
                    ui.copy_text(text.as_str());
                    session.toast = Some(format!(
                        "{} {selected_count} {}",
                        tr("已复制", "Copied"),
                        tr("行", "lines")
                    ));
                }
            }
            if ui
                .button(tr("保存", "Save"))
                .small()
                .tooltip(tr("保存当前日志到文件", "Save current log to a file"))
                .clicked()
            {
                *pending_save = Some(session.id);
                ui.show_file_dialog(
                    "save_log",
                    FileDialog::save_file()
                        .filter(tr("文本日志", "Text logs"), &["txt", "log"])
                        .file_name("serial_log.txt"),
                );
            }
            if ui
                .button("HTML")
                .small()
                .tooltip(tr(
                    "导出带样式的独立 HTML 日志",
                    "Export a standalone styled HTML log",
                ))
                .clicked()
            {
                *pending_html = Some(session.id);
                ui.show_file_dialog(
                    "export_html",
                    FileDialog::save_file()
                        .filter(tr("HTML 网页", "HTML pages"), &["html", "htm"])
                        .file_name("serial_log.html"),
                );
            }
            if ui
                .button("CSV")
                .small()
                .tooltip(tr("导出当前日志为 CSV 文件", "Export current log as a CSV file"))
                .clicked()
            {
                *pending_log_csv = Some(session.id);
                ui.show_file_dialog(
                    "export_log_csv",
                    FileDialog::save_file()
                        .filter(tr("CSV 文件", "CSV files"), &["csv"])
                        .file_name("serial_log.csv"),
                );
            }
            if ui
                .button(tr("上传", "Upload"))
                .small()
                .tooltip(tr(
                    "上传当前日志：配置了上传接口则 POST 到该接口，否则生成局域网链接（在“设置”中配置接口）",
                    "Upload current log: POST to the configured endpoint, or generate a LAN link (configure in Settings)",
                ))
                .clicked()
            {
                upload_log(ui, session, share, upload_url);
            }
            ui.vertical_separator();
            let protocol_opts = [
                (Protocol::Raw, tr("原始数据", "Raw")),
                (Protocol::ModbusRtu, "Modbus RTU"),
                (Protocol::Custom, tr("自定义解析", "Custom Parse")),
            ];
            if ui
                .select(&mut session.protocol, &protocol_opts)
                .w(140)
                .tooltip(tr("接收数据解析协议", "Protocol for parsing received data"))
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
        session.toast = Some(tr("日志为空，无法上传", "Log is empty, nothing to upload").to_string());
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
                    tr("(空响应)", "(empty response)").to_string()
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
                    format!(
                        "{} {endpoint}, {}: {summary} ({})",
                        tr("日志已上传到", "Log uploaded to"),
                        tr("响应", "response"),
                        tr("已复制到剪贴板", "copied to clipboard")
                    ),
                    EntryKind::Note,
                );
                session.toast = Some(
                    tr(
                        "日志已上传到接口，响应已复制到剪贴板",
                        "Log uploaded to endpoint, response copied to clipboard",
                    )
                    .to_string(),
                );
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
            format!(
                "{}: {url} ({})",
                tr(
                    "日志已上传，链接已复制到剪贴板",
                    "Log uploaded, link copied to clipboard"
                ),
                tr(
                    "同一局域网内其他电脑用浏览器打开",
                    "open in a browser on another PC on the same LAN"
                )
            ),
            EntryKind::Note,
        );
        session.toast = Some(
            tr(
                "日志已上传，链接已复制到剪贴板",
                "Log uploaded, link copied to clipboard",
            )
            .to_string(),
        );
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
            ui.text(tr("搜索", "Search")).text_sm().muted();
            if ui
                .text_input(&mut session.log_search)
                .w(150)
                .placeholder(tr("过滤/高亮关键字", "Filter/highlight keyword"))
                .clearable()
                .changed()
            {
                display_dirty = true;
            }
            if ui
                .checkbox(&mut session.filter_log, tr("仅显示匹配", "Matches Only"))
                .tooltip(tr(
                    "只显示包含搜索关键字的日志行",
                    "Only show log lines containing the search keyword",
                ))
                .changed()
            {
                display_dirty = true;
            }
            ui.text(tr("高亮", "Highlight")).text_sm().muted();
            if ui
                .text_input(&mut session.log_keywords)
                .w(120)
                .placeholder(tr("关键字[:颜色]", "keyword[:color]"))
                .tooltip(tr(
                    "多个关键字用逗号分隔；可用 关键字:颜色 指定高亮色，如 error:red",
                    "Separate keywords with commas; use keyword:color to set a color, e.g. error:red",
                ))
                .clearable()
                .changed()
            {
                display_dirty = true;
            }
            if ui
                .button(tr("规则", "Rules"))
                .small()
                .tooltip(tr("编辑高亮关键字与颜色", "Edit highlight keywords and colors"))
                .clicked()
            {
                ui.open_dialog("highlight_rules");
            }
            ui.checkbox(&mut session.keyword_notify, tr("提示", "Alert"))
                .tooltip(tr(
                    "收到匹配高亮关键字的 RX 数据时发出提示音并闪烁任务栏",
                    "Play a sound and flash taskbar when RX data matches a highlight keyword",
                ))
                .changed();
            ui.vertical_separator();
            let pause_label = if session.paused {
                tr("继续", "Resume")
            } else {
                tr("暂停", "Pause")
            };
            if ui
                .button(pause_label)
                .small()
                .tooltip(tr(
                    "暂停/继续采集：暂停期间收到的数据不记录",
                    "Pause/resume capture: data received while paused is not recorded",
                ))
                .clicked()
            {
                session.paused = !session.paused;
            }
            if session.paused {
                ui.text(tr("已暂停", "Paused"))
                    .text_sm()
                    .text_color(theme.danger);
            }
            ui.vertical_separator();
            if ui
                .checkbox(&mut session.auto_save, tr("自动保存", "Auto Save"))
                .tooltip(tr(
                    "实时把日志写入 logs 目录（约 5MB 自动分片）",
                    "Write log to the logs directory in real time (~5MB auto-split)",
                ))
                .changed()
            {
                session.sync_auto_save();
                let message = if session.auto_save {
                    format!(
                        "{}: {}",
                        tr("自动保存到", "Auto-saving to"),
                        session
                            .auto_save_path
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default()
                    )
                } else {
                    tr("已停止自动保存", "Auto-save stopped").to_string()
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
                .button(tr("导入", "Import"))
                .small()
                .tooltip(tr(
                    "导入已保存的日志文件；RX 数据会按当前协议重新解析并进入可视化",
                    "Import a saved log file; RX data is re-parsed with the current protocol and fed to visualization",
                ))
                .clicked()
            {
                *pending_import = Some(session.id);
                ui.show_file_dialog(
                    "import_log",
                    FileDialog::open_file().filter(tr("日志文件", "Log files"), &["txt", "log"]),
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
                ui.text(tr(
                    "暂无数据，打开设备后接收/发送内容会显示在这里",
                    "No data yet. Open a device and sent/received content will appear here",
                ))
                .muted();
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
