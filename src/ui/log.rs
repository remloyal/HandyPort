use cpui::{FileDialog, Font, Rect, Sizing, Ui};

use crate::i18n::tr;
use crate::session::{DisplayMode, EncodingKind, EntryKind, HighlightColor, LogPos, Session};
use crate::share::LogShare;
use crate::text_utils::parse_highlight_rules;
use crate::ui::{log_background, log_border, selection_background};

/// 日志区顶部紧凑工具栏：显示、搜索/高亮、操作与“更多”菜单合为一行。
pub(crate) fn log_toolbar_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    pending_save: &mut Option<usize>,
    pending_html: &mut Option<usize>,
    pending_log_csv: &mut Option<usize>,
    pending_import: &mut Option<usize>,
    share: &mut Option<LogShare>,
    upload_url: &mut String,
) {
    let theme = ui.theme();
    let mut display_dirty = false;
    let mut encoding_changed = false;
    ui.row()
        .w_fill()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            // 显示选项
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
                .w(88)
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
            ui.checkbox(&mut session.auto_scroll, tr("自动滚动", "Auto Scroll"))
                .tooltip(tr(
                    "自动滚屏；关闭则固定在当前位置（Alt+W 切换）",
                    "Auto-scroll; when off, stay at current position (Alt+W toggles)",
                ));
            ui.vertical_separator();
            // 搜索与高亮
            if ui
                .text_input(&mut session.log_search)
                .w(140)
                .placeholder(tr("搜索/过滤日志", "Search/filter log"))
                .clearable()
                .changed()
            {
                display_dirty = true;
            }
            if ui
                .checkbox(&mut session.filter_log, tr("仅匹配", "Match Only"))
                .tooltip(tr(
                    "只显示包含搜索关键字的日志行",
                    "Only show log lines containing the search keyword",
                ))
                .changed()
            {
                display_dirty = true;
            }
            ui.vertical_separator();
            // 操作按钮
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
                    "拖动选中任意日志文字（可跨行），Ctrl+A 全选、Ctrl+C 复制",
                    "Drag to select any log text across lines; Ctrl+A selects all, Ctrl+C copies",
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
            let export = ui
                .button(tr("导出", "Export"))
                .small()
                .tooltip(tr("导出日志 / 上传", "Export log / Upload"))
                .response();
            let _ = ui.popover(&export).children(|ui| {
                if ui.menu_item(tr("保存文本日志", "Save Text Log")).clicked() {
                    *pending_save = Some(session.id);
                    ui.show_file_dialog(
                        "save_log",
                        FileDialog::save_file()
                            .filter(tr("文本日志", "Text logs"), &["txt", "log"])
                            .file_name("serial_log.txt"),
                    );
                }
                if ui.menu_item(tr("导出 HTML", "Export HTML")).clicked() {
                    *pending_html = Some(session.id);
                    ui.show_file_dialog(
                        "export_html",
                        FileDialog::save_file()
                            .filter(tr("HTML 网页", "HTML pages"), &["html", "htm"])
                            .file_name("serial_log.html"),
                    );
                }
                if ui.menu_item(tr("导出 CSV", "Export CSV")).clicked() {
                    *pending_log_csv = Some(session.id);
                    ui.show_file_dialog(
                        "export_log_csv",
                        FileDialog::save_file()
                            .filter(tr("CSV 文件", "CSV files"), &["csv"])
                            .file_name("serial_log.csv"),
                    );
                }
                ui.menu_separator();
                if ui.menu_item(tr("上传", "Upload")).clicked() {
                    upload_log(ui, session, share, upload_url);
                }
            });
            let more = ui
                .button(tr("更多", "More"))
                .small()
                .tooltip(tr("更多显示与日志选项", "More display and log options"))
                .response();
            let rule_count = parse_highlight_rules(&session.log_keywords).len();
            let rules_desc = if rule_count > 0 {
                format!(
                    "{} ({rule_count})",
                    tr("编辑高亮关键字与颜色", "Edit highlight keywords and colors")
                )
            } else {
                tr(
                    "编辑高亮关键字与颜色",
                    "Edit highlight keywords and colors",
                )
                .to_string()
            };
            let _ = ui.popover(&more).children(|ui| {
                if ui
                    .menu_item(tr("高亮规则", "Highlight Rules"))
                    .description(rules_desc)
                    .clicked()
                {
                    ui.open_dialog("highlight_rules");
                }
                ui.menu_separator();
                if ui
                    .menu_item(tr("时间差", "Delta"))
                    .checked(session.show_delta)
                    .description(tr(
                        "显示与上一条日志的时间差（ΔT）",
                        "Show time delta from the previous log entry (ΔT)",
                    ))
                    .clicked()
                {
                    session.show_delta = !session.show_delta;
                    display_dirty = true;
                }
                if ui
                    .menu_item(tr("显示发送", "Show TX"))
                    .checked(session.show_tx)
                    .description(tr(
                        "在日志中显示发送内容",
                        "Show sent data in the log",
                    ))
                    .clicked()
                {
                    session.show_tx = !session.show_tx;
                    display_dirty = true;
                }
                if ui
                    .menu_item(tr("提示", "Alert"))
                    .checked(session.keyword_notify)
                    .description(tr(
                        "关键字命中时发出提示音并闪烁任务栏",
                        "Play a sound and flash taskbar when a highlight keyword matches",
                    ))
                    .clicked()
                {
                    session.keyword_notify = !session.keyword_notify;
                }
                ui.menu_separator();
                if ui
                    .menu_item(tr("自动保存", "Auto Save"))
                    .checked(session.auto_save)
                    .description(tr(
                        "实时写入 logs 目录（约 5MB 自动分片）",
                        "Write log to the logs directory in real time (~5MB auto-split)",
                    ))
                    .clicked()
                {
                    session.auto_save = !session.auto_save;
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
                ui.menu_separator();
                if ui
                    .menu_item(tr("历史日志", "Log History"))
                    .description(tr(
                        "查看自动保存的日志并按时间段导出",
                        "Browse auto-saved logs and export by time range",
                    ))
                    .clicked()
                {
                    ui.open_dialog("log_history");
                }
                if ui
                    .menu_item(tr("导入日志", "Import Log"))
                    .description(tr(
                        "导入日志文件并按当前协议重新解析",
                        "Import a saved log and re-parse with the current protocol",
                    ))
                    .clicked()
                {
                    *pending_import = Some(session.id);
                    ui.show_file_dialog(
                        "import_log",
                        FileDialog::open_file()
                            .filter(tr("日志文件", "Log files"), &["txt", "log"]),
                    );
                }
            });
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

const ROW_H: f32 = 20.0;
const TOP_PAD: f32 = 4.0;
const LEFT_PAD: f32 = 4.0;
const GAP: f32 = 6.0;
const SCROLL_W: f32 = 8.0;

/// 双击选词：返回 byte 所在单词的字节区间（非单词字符则选该字符）。
fn word_span(text: &str, byte: usize) -> (usize, usize) {
    fn is_word(ch: char) -> bool {
        ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':' | '/')
    }
    let byte = clamp_char_boundary(text, byte);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    if chars.is_empty() {
        return (0, 0);
    }
    let mut k = chars.iter().position(|(i, _)| *i >= byte).unwrap_or(chars.len());
    if k >= chars.len() {
        k = chars.len() - 1;
    }
    if !is_word(chars[k].1) {
        let start = chars[k].0;
        return (start, start + chars[k].1.len_utf8());
    }
    let mut start_k = k;
    while start_k > 0 && is_word(chars[start_k - 1].1) {
        start_k -= 1;
    }
    let mut end_k = k;
    while end_k + 1 < chars.len() && is_word(chars[end_k + 1].1) {
        end_k += 1;
    }
    (
        chars[start_k].0,
        chars[end_k].0 + chars[end_k].1.len_utf8(),
    )
}

fn clamp_char_boundary(text: &str, byte: usize) -> usize {
    let mut b = byte.min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    b
}

/// 按绘制宽度把行内 x 偏移换算成最近的字符边界字节偏移。
fn offset_at_x(p: &cpui::Painter<'_>, font: Font, text: &str, rel_x: f32) -> usize {
    if rel_x <= 0.0 {
        return 0;
    }
    let bounds: Vec<usize> = text
        .char_indices()
        .map(|(i, ch)| i + ch.len_utf8())
        .collect();
    let mut lo = 0usize;
    let mut hi = bounds.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if p.measure(font, &text[..bounds[mid]]) <= rel_x {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo == 0 { 0 } else { bounds[lo - 1] }
}

pub(crate) fn log_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    if session.rows.is_empty() {
        session.log_hovered = false;
        session.log_selecting = false;
        session.log_scroll_y = 0.0;
        session.log_scroll_drag = None;
        ui.column()
            .w_fill()
            .h_fill()
            .bg(log_background(&theme))
            .border(1, log_border(&theme))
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

    // 自绘日志区：字符级跨行选区、行号、搜索高亮与滚动条
    let input_pointer = ui.input().pointer;
    let input_pressed = ui.input().pressed;
    let input_down = ui.input().down;
    let input_released = ui.input().released;
    let input_scroll = ui.input().scroll;
    let input_shift = ui.input().shift;

    let row_count = session.rows.len();
    let rows = &session.rows;
    let selected_bg = selection_background(&theme);
    let search_needle = session.log_search.trim().to_lowercase();
    let searching = !search_needle.is_empty();
    let matched_bg = theme
        .background
        .mix(theme.accent, if theme.is_dark() { 0.22 } else { 0.16 });

    let mut sel_anchor = session.log_sel_anchor;
    let mut sel_end = session.log_sel_end;
    let mut selecting = session.log_selecting;
    let mut scroll_y = session.log_scroll_y;
    let mut scroll_drag = session.log_scroll_drag;
    let mut auto_scroll = session.auto_scroll;
    let mut last_click = session.log_last_click;
    let mut hovered = false;
    let mut canvas_response = None;

    ui.column()
        .w_fill()
        .h_fill()
        .bg(log_background(&theme))
        .border(1, log_border(&theme))
        .rounded_md()
        .children(|ui| {
            let response = ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
                let (w, h) = p.size();
                let t = *p.theme();
                let rect = p.response().rect();
                let local_pointer = input_pointer.map(|(px, py)| (px - rect.x, py - rect.y));
                p.rect(Rect::new(0.0, 0.0, w, h), log_background(&t));
                if w <= 2.0 || h <= 2.0 {
                    return;
                }
                let font = Font::mono(12.0);
                // 行号宽度按当前最大行号动态计算，避免少量日志时左侧留白过多
                let digits = rows.len().to_string().len().max(1);
                let line_no_w = p.measure(font, &"0".repeat(digits)) + 2.0;
                let text_x = LEFT_PAD + line_no_w + GAP;
                let total_h = rows.len() as f32 * ROW_H + TOP_PAD * 2.0;
                let max_scroll = (total_h - h).max(0.0);
                if auto_scroll {
                    scroll_y = max_scroll;
                }
                scroll_y = scroll_y.clamp(0.0, max_scroll);

                let inside =
                    local_pointer.is_some_and(|(x, y)| x >= 0.0 && x <= w && y >= 0.0 && y <= h);

                // 滚动条几何（内容超出时显示）
                let show_scrollbar = total_h > h && w > SCROLL_W + 2.0;
                let track_x = w - SCROLL_W;
                let track_y = 4.0;
                let track_h = (h - 8.0).max(1.0);
                let thumb_h = (track_h * h / total_h).max(24.0).min(track_h);
                let initial_thumb_y = if max_scroll > 0.0 {
                    track_y + scroll_y / max_scroll * (track_h - thumb_h)
                } else {
                    track_y
                };
                let on_scrollbar = show_scrollbar
                    && local_pointer.is_some_and(|(x, y)| {
                        x >= track_x && x <= w && y >= track_y && y <= track_y + track_h
                    });

                if show_scrollbar {
                    if input_pressed {
                        if let Some((_, ly)) = local_pointer {
                            if on_scrollbar && ly >= initial_thumb_y && ly <= initial_thumb_y + thumb_h
                            {
                                scroll_drag = Some(ly - initial_thumb_y);
                            } else if on_scrollbar {
                                let travel = (track_h - thumb_h).max(1.0);
                                let ratio =
                                    ((ly - track_y - thumb_h / 2.0) / travel).clamp(0.0, 1.0);
                                scroll_y = ratio * max_scroll;
                                scroll_drag = Some(thumb_h / 2.0);
                                auto_scroll = false;
                            }
                        }
                    }
                    if input_down {
                        if let (Some(offset), Some((_, ly))) = (scroll_drag, local_pointer) {
                            let travel = (track_h - thumb_h).max(1.0);
                            let ratio = ((ly - offset - track_y) / travel).clamp(0.0, 1.0);
                            scroll_y = ratio * max_scroll;
                            auto_scroll = false;
                        }
                    }
                    if !input_down || input_released {
                        scroll_drag = None;
                    }
                } else {
                    scroll_drag = None;
                }

                // 滚轮滚动：cpui 的 scroll 已是逻辑像素且向下为正，直接加到 scroll_y
                if inside && input_scroll != 0.0 {
                    scroll_y = (scroll_y + input_scroll).clamp(0.0, max_scroll);
                    if scroll_y < max_scroll - 0.5 {
                        auto_scroll = false;
                    }
                }
                scroll_y = scroll_y.clamp(0.0, max_scroll);
                let thumb_y = if max_scroll > 0.0 {
                    track_y + scroll_y / max_scroll * (track_h - thumb_h)
                } else {
                    track_y
                };

                // 鼠标命中：仅在按下或拖选时计算，避免悬停时反复测量长行
                let hit_pos = if input_pressed || selecting {
                    local_pointer.and_then(|(lx, ly)| {
                        if !inside || on_scrollbar || lx < 0.0 || ly < 0.0 {
                            return None;
                        }
                        let idx_f = ((ly - TOP_PAD + scroll_y) / ROW_H).floor();
                        if idx_f < 0.0 {
                            return None;
                        }
                        let row = rows.get(idx_f as usize)?;
                        let rel_x = (lx - text_x).max(0.0);
                        let byte = offset_at_x(p, font, &row.text, rel_x);
                        Some(LogPos { row: row.id, byte })
                    })
                } else {
                    None
                };

                if input_pressed && !on_scrollbar {
                    if let Some(pos) = hit_pos {
                        let now = std::time::Instant::now();
                        let double = last_click.is_some_and(|(at, prev)| {
                            prev.row == pos.row
                                && now.duration_since(at) < std::time::Duration::from_millis(400)
                        });
                        if double {
                            if let Some(row) = rows.iter().find(|row| row.id == pos.row) {
                                let (start, end) = word_span(&row.text, pos.byte);
                                sel_anchor = Some(LogPos {
                                    row: pos.row,
                                    byte: start,
                                });
                                sel_end = Some(LogPos {
                                    row: pos.row,
                                    byte: end,
                                });
                                selecting = false;
                                last_click = None;
                            }
                        } else {
                            if input_shift && sel_anchor.is_some() {
                                sel_end = Some(pos);
                            } else {
                                sel_anchor = Some(pos);
                                sel_end = Some(pos);
                            }
                            selecting = true;
                            last_click = Some((now, pos));
                        }
                    }
                }
                if selecting && input_down {
                    if let Some(pos) = hit_pos {
                        sel_end = Some(pos);
                    }
                }
                if input_released {
                    selecting = false;
                }

                let endpoints = match (sel_anchor, sel_end) {
                    (Some(a), Some(b)) => Some(if (a.row, a.byte) <= (b.row, b.byte) {
                        (a, b)
                    } else {
                        (b, a)
                    }),
                    _ => None,
                };

                let first_idx = ((scroll_y - TOP_PAD) / ROW_H).floor().max(0.0) as usize;
                let last_idx =
                    (first_idx + (h / ROW_H).ceil() as usize + 2).min(rows.len());
                for idx in first_idx..last_idx {
                    let row = &rows[idx];
                    let y = TOP_PAD + idx as f32 * ROW_H - scroll_y;
                    if searching && row.text.to_lowercase().contains(&search_needle) {
                        p.rect(Rect::new(0.0, y, w, ROW_H), matched_bg);
                    }
                    let color = if let Some(highlight) = row.highlight_color {
                        highlight_color(&t, highlight)
                    } else if row.highlight {
                        t.warning
                    } else if matches!(row.kind, EntryKind::Rx | EntryKind::Tx)
                        && looks_like_json(&row.text)
                    {
                        t.success
                    } else {
                        match row.kind {
                            EntryKind::Rx => t.foreground,
                            EntryKind::Tx => t.accent,
                            EntryKind::Note => t.muted_foreground,
                            EntryKind::Error => t.danger,
                        }
                    };
                    let selected_span = endpoints.and_then(|(lo, hi)| {
                        if row.id < lo.row || row.id > hi.row {
                            return None;
                        }
                        let start = if row.id == lo.row {
                            clamp_char_boundary(&row.text, lo.byte)
                        } else {
                            0
                        };
                        let end = if row.id == hi.row {
                            clamp_char_boundary(&row.text, hi.byte)
                        } else {
                            row.text.len()
                        };
                        (start < end).then_some((start, end))
                    });
                    if let Some((start, end)) = selected_span {
                        let x1 = p.measure(font, &row.text[..start]);
                        let x2 = p.measure(font, &row.text[..end]);
                        p.rect(
                            Rect::new(
                                text_x + x1,
                                y + 1.0,
                                (x2 - x1).max(1.0),
                                ROW_H - 2.0,
                            ),
                            selected_bg,
                        );
                    }
                    let overlaps = endpoints
                        .is_some_and(|(lo, hi)| row.id >= lo.row && row.id <= hi.row);
                    let number = format!("{}", idx + 1);
                    let number_w = p.measure(font, &number);
                    let number_color = if overlaps {
                        t.accent
                    } else {
                        t.muted_foreground
                    };
                    p.text(
                        font,
                        (LEFT_PAD + (line_no_w - number_w).max(0.0), y + 3.0),
                        number,
                        number_color,
                    );
                    p.text(font, (text_x, y + 3.0), &row.text, color);
                }

                if show_scrollbar {
                    p.rect(
                        Rect::new(track_x, track_y, 5.0, track_h),
                        t.muted.alpha(0.35),
                    );
                    let thumb_color = if scroll_drag.is_some() {
                        t.accent
                    } else {
                        t.border_strong
                    };
                    p.rect(Rect::new(track_x, thumb_y, 5.0, thumb_h), thumb_color);
                }
            });
            let rect = response.rect();
            hovered = input_pointer.is_some_and(|(px, py)| rect.contains(px, py));
            canvas_response = Some(response);
        });

    session.log_sel_anchor = sel_anchor;
    session.log_sel_end = sel_end;
    session.log_selecting = selecting;
    session.log_scroll_y = scroll_y;
    session.log_scroll_drag = scroll_drag;
    session.auto_scroll = auto_scroll;
    session.log_last_click = last_click;
    session.log_hovered = hovered;

    if let Some(response) = canvas_response {
        // 右键菜单：复制选区 / 全选 / 清空日志
        let has_selection = session.selected_log_count() > 0;
        let _ = ui.context_menu(&response).children(|ui| {
            if ui
                .menu_item(tr("复制", "Copy"))
                .disabled(!has_selection)
                .clicked()
            {
                let text = session.copy_selected_text();
                if !text.is_empty() {
                    let count = session.selected_log_count();
                    ui.copy_text(text.as_str());
                    session.toast = Some(format!(
                        "{} {count} {}",
                        tr("已复制", "Copied"),
                        tr("行", "lines")
                    ));
                }
            }
            if ui.menu_item(tr("全选", "Select All")).clicked() {
                session.select_all_log();
            }
            ui.menu_separator();
            if ui
                .menu_item(tr("清空日志", "Clear Log"))
                .danger()
                .clicked()
            {
                session.clear_log();
            }
        });

        // 键盘滚动：PageUp/PageDown/Home/End（鼠标位于日志区时）
        if session.log_hovered {
            let rect = response.rect();
            let max_scroll = (row_count as f32 * ROW_H + TOP_PAD * 2.0 - rect.h).max(0.0);
            let page = (rect.h - ROW_H * 2.0).max(ROW_H);
            if ui.key_pressed(cpui::Key::PageUp) {
                session.log_scroll_y = (session.log_scroll_y - page).max(0.0);
                session.auto_scroll = false;
            }
            if ui.key_pressed(cpui::Key::PageDown) {
                session.log_scroll_y = (session.log_scroll_y + page).min(max_scroll);
                session.auto_scroll = false;
            }
            if ui.key_pressed(cpui::Key::Home) {
                session.log_scroll_y = 0.0;
                session.auto_scroll = false;
            }
            if ui.key_pressed(cpui::Key::End) {
                session.auto_scroll = true;
            }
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
