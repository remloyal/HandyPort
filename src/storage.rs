//! 本地持久化：发送历史与上传接口配置，存放在 %APPDATA%\serial_port_assistant。

use std::fs;
use std::path::PathBuf;

const MAX_HISTORY: usize = 200;

pub fn data_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(dir) => PathBuf::from(dir).join("serial_port_assistant"),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    }
}

fn history_path() -> PathBuf {
    data_dir().join("history.txt")
}

fn config_path() -> PathBuf {
    data_dir().join("config.txt")
}

/// 跨会话、跨启动共享的发送历史。
pub struct SendHistory {
    entries: Vec<String>,
}

impl SendHistory {
    pub fn load() -> Self {
        let entries = fs::read_to_string(history_path())
            .map(|text| {
                text.lines()
                    .map(unescape_entry)
                    .filter(|line| !line.is_empty())
                    .take(MAX_HISTORY)
                    .collect()
            })
            .unwrap_or_default();
        Self { entries }
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// 记录一条发送内容（去重并置顶），随后写入磁盘。
    pub fn record(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.entries.retain(|item| item != text);
        self.entries.insert(0, text.to_string());
        self.entries.truncate(MAX_HISTORY);
        let _ = self.persist();
    }

    pub fn persist(&self) -> Result<(), String> {
        let path = history_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = String::new();
        for entry in &self.entries {
            out.push_str(&escape_entry(entry));
            out.push('\n');
        }
        fs::write(path, out.as_bytes()).map_err(|e| e.to_string())
    }

    /// 清空全部发送历史并落盘。
    pub fn clear(&mut self) {
        self.entries.clear();
        let _ = self.persist();
    }
}

#[derive(Clone, Debug, Default)]
pub struct Config {
    /// HTTP 上传接口地址；为空时一键上传使用局域网链接。
    pub upload_url: String,
}

impl Config {
    pub fn load() -> Self {
        let mut config = Self::default();
        if let Ok(text) = fs::read_to_string(config_path()) {
            for line in text.lines() {
                if let Some(value) = line.strip_prefix("upload_url=") {
                    config.upload_url = value.trim().to_string();
                }
            }
        }
        config
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(path, format!("upload_url={}\n", self.upload_url.trim()))
            .map_err(|e| e.to_string())
    }
}

fn escape_entry(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

fn unescape_entry(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_escaping_round_trips() {
        for text in ["AT+GETSN:", "a\\b", "line1\nline2", "中文 命令"] {
            assert_eq!(unescape_entry(&escape_entry(text)), text);
        }
    }
}
