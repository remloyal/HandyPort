use super::*;

fn clamp_char_boundary(text: &str, byte: usize) -> usize {
    let mut b = byte.min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    b
}

impl Session {
    pub fn clear_log(&mut self) {
        self.entries.clear();
        self.rows.clear();
        self.total_log_bytes = 0;
        self.clear_log_selection();
        self.log_scroll_y = 0.0;
        self.log_scroll_drag = None;
        self.log_last_click = None;
    }

    /// 选区按 (行 id, 字节偏移) 排序后的起止端点。
    fn ordered_endpoints(&self) -> Option<(LogPos, LogPos)> {
        match (self.log_sel_anchor, self.log_sel_end) {
            (Some(a), Some(b)) => {
                if (a.row, a.byte) <= (b.row, b.byte) {
                    Some((a, b))
                } else {
                    Some((b, a))
                }
            }
            _ => None,
        }
    }

    /// 选区覆盖的行数（单行内选择也计 1 行）。
    pub fn selected_log_count(&self) -> usize {
        let Some((lo, hi)) = self.ordered_endpoints() else {
            return 0;
        };
        if lo == hi {
            return 0;
        }
        self.rows
            .iter()
            .filter(|row| row.id >= lo.row && row.id <= hi.row)
            .count()
    }

    /// 选区纯文本：按行截取对应字节区间，行间以 CRLF 连接。
    pub fn copy_selected_text(&self) -> String {
        let Some((lo, hi)) = self.ordered_endpoints() else {
            return String::new();
        };
        if lo == hi {
            return String::new();
        }
        let mut parts: Vec<&str> = Vec::new();
        for row in &self.rows {
            if row.id < lo.row || row.id > hi.row {
                continue;
            }
            let text = row.text.as_str();
            let start = if row.id == lo.row {
                clamp_char_boundary(text, lo.byte)
            } else {
                0
            };
            let end = if row.id == hi.row {
                clamp_char_boundary(text, hi.byte)
            } else {
                text.len()
            };
            parts.push(&text[start..end.max(start)]);
        }
        parts.join("\r\n")
    }

    pub fn clear_log_selection(&mut self) {
        self.log_sel_anchor = None;
        self.log_sel_end = None;
        self.log_selecting = false;
    }

    /// 全选当前日志行（Ctrl+A）。
    pub fn select_all_log(&mut self) {
        if let (Some(first), Some(last)) = (self.rows.front(), self.rows.back()) {
            self.log_sel_anchor = Some(LogPos {
                row: first.id,
                byte: 0,
            });
            self.log_sel_end = Some(LogPos {
                row: last.id,
                byte: last.text.len(),
            });
            self.log_selecting = false;
        }
    }

    pub fn save_log(&self, path: &Path) -> Result<usize, String> {
        std::fs::write(path, self.export_log_text().as_bytes()).map_err(|e| e.to_string())?;
        Ok(self.rows.len())
    }

    /// 生成带样式的独立 HTML 日志，便于在浏览器中查看或分享。
    pub fn export_log_html(&self) -> String {
        let mut out = String::with_capacity(self.rows.len() * 96 + 1024);
        out.push_str("<!DOCTYPE html>
<html lang=\"zh-CN\">
<head>
<meta charset=\"utf-8\">
<title>");
        out.push_str(&html_escape(&self.title));
        out.push_str(" - 串口日志</title>
<style>");
        out.push_str(
            "body{margin:0;background:#18181b;color:#e4e4e7;font:13px/1.55 Consolas,'Cascadia Mono',monospace}             header{padding:12px 16px;border-bottom:1px solid #2e2e33;color:#a1a1aa;font-family:system-ui,sans-serif}             h1{font-size:15px;margin:0 0 4px;color:#f4f4f5}             .log{padding:10px 16px 24px}             .row{padding:1px 6px;white-space:pre-wrap;word-break:break-all;border-radius:4px}             .rx{color:#e4e4e7}.tx{color:#60a5fa}.note{color:#a1a1aa}.error{color:#f87171}             .hl-red{color:#f87171}.hl-orange{color:#fb923c}.hl-yellow{color:#fbbf24}             .hl-green{color:#4ade80}.hl-blue{color:#60a5fa}.hl-purple{color:#c084fc}.hl-cyan{color:#22d3ee}             .hl-red,.hl-orange,.hl-yellow,.hl-green,.hl-blue,.hl-purple,.hl-cyan{background:rgba(255,255,255,.05)}",
        );
        out.push_str("</style>
</head>
<body>
<header><h1>");
        out.push_str(&html_escape(&self.title));
        out.push_str("</h1><div>导出时间: ");
        out.push_str(&Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
        out.push_str(&format!(
            " · 共 {} 行 · RX {} B · TX {} B</div></header>
<div class=\"log\">
",
            self.rows.len(),
            self.rx_bytes,
            self.tx_bytes
        ));
        for row in &self.rows {
            let kind = match row.kind {
                EntryKind::Rx => "rx",
                EntryKind::Tx => "tx",
                EntryKind::Note => "note",
                EntryKind::Error => "error",
            };
            let class = if let Some(color) = row.highlight_color {
                format!("{kind} hl-{}", color.token())
            } else if row.highlight {
                format!("{kind} hl-yellow")
            } else {
                kind.to_string()
            };
            out.push_str(&format!(
                "<div class=\"row {class}\">{}</div>
",
                html_escape(&row.text)
            ));
        }
        out.push_str("</div>
</body>
</html>
");
        out
    }

    pub fn save_log_html(&self, path: &Path) -> Result<usize, String> {
        std::fs::write(path, self.export_log_html().as_bytes()).map_err(|e| e.to_string())?;
        Ok(self.rows.len())
    }

    /// 导出当前日志为 CSV（带 UTF-8 BOM，便于 Excel 识别中文）。
    pub fn export_log_csv(&self) -> String {
        let mut out = String::with_capacity(self.rows.len() * 64 + 64);
        out.push('\u{feff}');
        out.push_str("序号,类型,内容\r\n");
        for (index, row) in self.rows.iter().enumerate() {
            let kind = match row.kind {
                EntryKind::Rx => "RX",
                EntryKind::Tx => "TX",
                EntryKind::Note => "提示",
                EntryKind::Error => "错误",
            };
            out.push_str(&format!(
                "{},{},{}\r\n",
                index + 1,
                kind,
                csv_escape(&row.text)
            ));
        }
        out
    }

    pub fn save_log_csv(&self, path: &Path) -> Result<usize, String> {
        std::fs::write(path, self.export_log_csv().as_bytes()).map_err(|e| e.to_string())?;
        Ok(self.rows.len())
    }

    /// 按时间段导出当前日志纯文本（起止时间均可为空，含全部条目类型）。
    pub fn export_log_range_text(&self, start_ms: Option<i64>, end_ms: Option<i64>) -> String {
        let mut out = String::new();
        for entry in &self.entries {
            if start_ms.is_some_and(|start| entry.time_ms < start)
                || end_ms.is_some_and(|end| entry.time_ms > end)
            {
                continue;
            }
            out.push_str(&self.format_entry(entry));
            out.push_str("\r\n");
        }
        out
    }

    /// 按时间段导出当前日志 CSV（带 UTF-8 BOM）。
    pub fn export_log_range_csv(&self, start_ms: Option<i64>, end_ms: Option<i64>) -> String {
        let mut out = String::new();
        out.push('\u{feff}');
        out.push_str("序号,类型,内容\r\n");
        let mut index = 0usize;
        for entry in &self.entries {
            if start_ms.is_some_and(|start| entry.time_ms < start)
                || end_ms.is_some_and(|end| entry.time_ms > end)
            {
                continue;
            }
            index += 1;
            let kind = match entry.kind {
                EntryKind::Rx => "RX",
                EntryKind::Tx => "TX",
                EntryKind::Note => "提示",
                EntryKind::Error => "错误",
            };
            out.push_str(&format!(
                "{},{},{}\r\n",
                index,
                kind,
                csv_escape(&self.format_entry(entry))
            ));
        }
        out
    }

    /// 当前显示日志的纯文本（保存与一键上传共用）。
    pub fn export_log_text(&self) -> String {
        let mut out = String::with_capacity(self.rows.iter().map(|r| r.text.len() + 2).sum());
        for row in &self.rows {
            out.push_str(&row.text);
            out.push_str("\r\n");
        }
        out
    }

    /// 显示选项变化后重建显示行缓存。
    pub fn rebuild_rows(&mut self) {
        let mut rows = VecDeque::with_capacity(self.entries.len());
        for entry in &self.entries {
            if self.row_visible(entry.kind) {
                let text = self.format_entry(entry);
                if self.search_allows(&text) {
                    let color = keyword_highlight(&self.log_keywords, &text)
                        .or_else(|| entry.highlight.then_some(HighlightColor::Yellow));
                    rows.push_back(LogRow {
                        id: entry.id,
                        text,
                        kind: entry.kind,
                        highlight: color.is_some(),
                        highlight_color: color,
                    });
                }
            }
        }
        self.rows = rows;
    }

    pub(crate) fn row_visible(&self, kind: EntryKind) -> bool {
        match kind {
            EntryKind::Tx => self.show_tx,
            _ => true,
        }
    }

    pub(crate) fn search_allows(&self, text: &str) -> bool {
        let needle = self.log_search.trim();
        if needle.is_empty() || !self.filter_log {
            return true;
        }
        text.to_lowercase().contains(&needle.to_lowercase())
    }

    /// 开关自动保存后同步文件（开启时把已有日志写入首个文件）。
    pub fn sync_auto_save(&mut self) {
        if !self.auto_save {
            self.auto_save_file = None;
            return;
        }
        if self.auto_save_file.is_none() {
            self.rotate_auto_save();
            let lines: Vec<String> = self.rows.iter().map(|row| row.text.clone()).collect();
            for line in lines {
                self.write_auto_save(&line);
            }
        }
    }

    pub(crate) fn rotate_auto_save(&mut self) {
        let dir = crate::storage::data_dir().join("logs");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = Local::now().format("%Y%m%d_%H%M%S_%3f").to_string();
        let title: String = self
            .title
            .chars()
            .map(|ch| {
                if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let path = dir.join(format!("{title}_{}_{}.log", self.id, stamp));
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            Ok(file) => {
                self.auto_save_file = Some(file);
                self.auto_save_size = 0;
                self.auto_save_path = Some(path);
            }
            Err(_) => {
                self.auto_save_file = None;
            }
        }
    }

    pub(crate) fn write_auto_save(&mut self, line: &str) {
        if !self.auto_save {
            return;
        }
        if self.auto_save_file.is_none() || self.auto_save_size >= 5 * 1024 * 1024 {
            self.rotate_auto_save();
        }
        if let Some(file) = &mut self.auto_save_file {
            use std::io::Write;
            if writeln!(file, "{line}").is_ok() {
                self.auto_save_size += line.len() as u64 + 2;
            }
        }
    }

    pub(crate) fn auto_save_line(&mut self, line: &str) {
        if self.auto_save {
            self.write_auto_save(line);
        }
    }

    pub(crate) fn format_entry(&self, entry: &LogEntry) -> String {
        let tag = match entry.kind {
            EntryKind::Rx => match entry.report_id {
                Some(id) => format!("RX({id})"),
                None => "RX".to_string(),
            },
            EntryKind::Tx => match entry.report_id {
                Some(id) => format!("TX({id})"),
                None => "TX".to_string(),
            },
            EntryKind::Note => "提示".to_string(),
            EntryKind::Error => "错误".to_string(),
        };
        let body = match entry.kind {
            EntryKind::Rx | EntryKind::Tx => {
                // HID 接收的 ASCII 显示按需裁掉定长报告的尾部填充
                let bytes = if entry.kind == EntryKind::Rx
                    && self.kind == Kind::Hid
                    && self.hid.trim_padding
                {
                    trim_hid_padding(&entry.bytes)
                } else {
                    &entry.bytes
                };
                match self.display_mode {
                    DisplayMode::Ascii => decode_text(bytes, self.encoding),
                    DisplayMode::Hex => format_hex(&entry.bytes),
                    DisplayMode::Both => format_hex_ascii(bytes),
                }
            }
            EntryKind::Note | EntryKind::Error => entry.note.clone(),
        };
        let mut text = String::new();
        let show_delta = self.show_delta && entry.delta_ms.is_some();
        if self.show_time || show_delta {
            text.push('[');
            if self.show_time {
                text.push_str(&format_timestamp(entry.time_ms, &self.time_format));
            }
            if show_delta {
                if self.show_time {
                    text.push(' ');
                }
                text.push_str(&format_delta(entry.delta_ms.unwrap_or(0)));
            }
            text.push_str("] ");
        }
        text.push_str(&tag);
        text.push_str("  ");
        text.push_str(&body);
        text
    }

    pub(crate) fn push_entry(&mut self, kind: EntryKind, bytes: Vec<u8>, report_id: Option<u8>) {
        self.push_entry_ex(kind, bytes, report_id, false);
    }

    pub(crate) fn push_entry_ex(
        &mut self,
        kind: EntryKind,
        bytes: Vec<u8>,
        report_id: Option<u8>,
        highlight: bool,
    ) {
        let time_ms = Local::now().timestamp_millis();
        let delta_ms = self.entries.back().map(|prev| time_ms - prev.time_ms);
        let id = self.next_id;
        self.next_id += 1;
        self.total_log_bytes += bytes.len();
        let text_for_keyword = if kind == EntryKind::Rx {
            decode_text(&bytes, self.encoding)
        } else {
            String::new()
        };
        let keyword_color = keyword_highlight(&self.log_keywords, &text_for_keyword);
        if kind == EntryKind::Rx && keyword_color.is_some() && self.keyword_notify {
            self.keyword_alert = true;
        }
        let entry = LogEntry {
            id,
            time_ms,
            delta_ms,
            kind,
            bytes,
            note: String::new(),
            report_id,
            highlight,
        };
        let pending = if self.row_visible(kind) {
            let text = self.format_entry(&entry);
            if self.search_allows(&text) {
                let row_color = keyword_highlight(&self.log_keywords, &text)
                    .or_else(|| highlight.then_some(HighlightColor::Yellow));
                Some((text, row_color))
            } else {
                None
            }
        } else {
            None
        };
        self.entries.push_back(entry);
        if let Some((text, row_color)) = pending {
            self.auto_save_line(&text);
            self.rows.push_back(LogRow {
                id,
                text,
                kind,
                highlight: row_color.is_some(),
                highlight_color: row_color,
            });
        }
        self.trim_log();
    }

    pub fn push_note(&mut self, note: impl Into<String>, kind: EntryKind) {
        let note = note.into();
        let time_ms = Local::now().timestamp_millis();
        let delta_ms = self.entries.back().map(|prev| time_ms - prev.time_ms);
        let id = self.next_id;
        self.next_id += 1;
        let entry = LogEntry {
            id,
            time_ms,
            delta_ms,
            kind,
            bytes: Vec::new(),
            note,
            report_id: None,
            highlight: false,
        };
        let text = self.format_entry(&entry);
        let row_color = keyword_highlight(&self.log_keywords, &text);
        self.entries.push_back(entry);
        if self.search_allows(&text) {
            self.auto_save_line(&text);
            self.rows.push_back(LogRow {
                id,
                text,
                kind,
                highlight: row_color.is_some(),
                highlight_color: row_color,
            });
        }
        self.trim_log();
    }

    pub(crate) fn trim_log(&mut self) {
        while self.entries.len() > MAX_ENTRIES || self.total_log_bytes > MAX_LOG_BYTES {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.total_log_bytes = self.total_log_bytes.saturating_sub(old.bytes.len());
            while let Some(front) = self.rows.front() {
                if front.id <= old.id {
                    self.rows.pop_front();
                } else {
                    break;
                }
            }
        }
    }
}
