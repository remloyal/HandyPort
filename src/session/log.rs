use super::*;

impl Session {
    pub fn clear_log(&mut self) {
        self.entries.clear();
        self.rows.clear();
        self.total_log_bytes = 0;
        self.clear_log_selection();
    }

    /// 当前框选的行 id 范围（含首尾）。
    pub fn selected_log_range(&self) -> Option<(u64, u64)> {
        match (self.log_sel_anchor, self.log_sel_end) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            _ => None,
        }
    }

    pub fn selected_log_count(&self) -> usize {
        let Some((lo, hi)) = self.selected_log_range() else {
            return 0;
        };
        self.rows
            .iter()
            .filter(|row| row.id >= lo && row.id <= hi)
            .count()
    }

    /// 框选日志行的纯文本（每行以 CRLF 分隔）。
    pub fn copy_selected_text(&self) -> String {
        let Some((lo, hi)) = self.selected_log_range() else {
            return String::new();
        };
        let mut out = String::new();
        for row in &self.rows {
            if row.id >= lo && row.id <= hi {
                if !out.is_empty() {
                    out.push_str("\r\n");
                }
                out.push_str(&row.text);
            }
        }
        out
    }

    pub fn clear_log_selection(&mut self) {
        self.log_sel_anchor = None;
        self.log_sel_end = None;
        self.log_selecting = false;
    }

    /// 全选当前日志行（Ctrl+A）。
    pub fn select_all_log(&mut self) {
        if let (Some(first), Some(last)) = (self.rows.front(), self.rows.back()) {
            self.log_sel_anchor = Some(first.id);
            self.log_sel_end = Some(last.id);
            self.log_selecting = false;
        }
    }

    pub fn save_log(&self, path: &Path) -> Result<usize, String> {
        std::fs::write(path, self.export_log_text().as_bytes()).map_err(|e| e.to_string())?;
        Ok(self.rows.len())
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
