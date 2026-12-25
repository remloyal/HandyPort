//! 本地持久化：发送历史与上传接口配置，存放在 %APPDATA%\serial_port_assistant。

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::session::{
    AutoReplyRule, CustomConfig, DisplayMode, EncodingKind, ImageConfig, Kind, LineEnding,
    Protocol, VizMode,
};
use crate::spectrum::SpectrumWindow;
use crate::transport::{ComConfig, HidConfig, NetConfig};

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

fn state_path() -> PathBuf {
    data_dir().join("state.json")
}

/// 可持久化的单会话配置（不含日志、连接状态和运行时队列）。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub title: String,
    #[serde(default)]
    pub custom_title: bool,
    pub kind: Kind,
    pub com: ComConfig,
    pub hid: HidConfig,
    pub net: NetConfig,
    #[serde(default)]
    pub display_mode: DisplayMode,
    pub encoding: EncodingKind,
    pub show_time: bool,
    #[serde(default)]
    pub show_delta: bool,
    #[serde(default)]
    pub log_keywords: String,
    #[serde(default)]
    pub keyword_notify: bool,
    pub show_tx: bool,
    pub auto_scroll: bool,
    pub protocol: Protocol,
    #[serde(default = "default_protocol_panel_open")]
    pub protocol_panel_open: bool,
    pub send_hex: bool,
    pub line_ending: LineEnding,
    pub auto_interval_ms: u32,
    pub batch_mode: bool,
    pub batch_text: String,
    pub batch_delay_ms: u32,
    pub viz: VizMode,
    pub wave_preset: u8,
    pub wave_pattern: String,
    pub sample_rate_hz: u32,
    #[serde(default)]
    pub spectrum_window: SpectrumWindow,
    #[serde(default)]
    pub spectrum_log: bool,
    pub custom: CustomConfig,
    pub image: ImageConfig,
    pub auto_save: bool,
    #[serde(default)]
    pub auto_reconnect: bool,
    #[serde(default)]
    pub auto_reply: bool,
    #[serde(default)]
    pub auto_reply_rules: Vec<AutoReplyRule>,
    #[serde(default)]
    pub script_enabled: bool,
    #[serde(default)]
    pub script_source: String,
    #[serde(default)]
    pub modbus_slave: bool,
    #[serde(default = "default_modbus_slave_addr")]
    pub modbus_slave_addr: u8,
    #[serde(default)]
    pub modbus_slave_regs_text: String,
    #[serde(default)]
    pub modbus_slave_coils_text: String,
    #[serde(default)]
    pub modbus_table_poll: bool,
    #[serde(default = "default_modbus_table_ms")]
    pub modbus_table_ms: u32,
    #[serde(default)]
    pub modbus_table_text: String,
}

fn default_modbus_slave_addr() -> u8 {
    1
}

fn default_protocol_panel_open() -> bool {
    true
}

fn default_modbus_table_ms() -> u32 {
    1000
}

impl Default for SessionState {
    fn default() -> Self {
        let session = crate::session::Session::new(1, "会话 1".to_string());
        session.to_state()
    }
}

/// 协议/会话配置模板。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConfigTemplate {
    pub name: String,
    pub state: SessionState,
    #[serde(default)]
    pub commands: Vec<(String, String)>,
}

fn config_templates_path() -> PathBuf {
    data_dir().join("config_templates.json")
}

/// 内置协议预设。
pub fn default_config_templates() -> Vec<ConfigTemplate> {
    let raw = SessionState::default();
    let mut modbus = SessionState::default();
    modbus.protocol = Protocol::ModbusRtu;
    let mut custom = SessionState::default();
    custom.protocol = Protocol::Custom;
    custom.custom.frame_sep = "\\n".to_string();
    let commands = default_commands();
    vec![
        ConfigTemplate {
            name: "原始数据".to_string(),
            state: raw,
            commands: commands.clone(),
        },
        ConfigTemplate {
            name: "Modbus RTU".to_string(),
            state: modbus,
            commands: commands.clone(),
        },
        ConfigTemplate {
            name: "自定义解析（按行）".to_string(),
            state: custom,
            commands,
        },
    ]
}

pub fn load_config_templates() -> Vec<ConfigTemplate> {
    match fs::read_to_string(config_templates_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<ConfigTemplate>>(&text).ok())
    {
        Some(templates) => templates,
        None => default_config_templates(),
    }
}

pub fn save_config_templates(templates: &[ConfigTemplate]) -> Result<(), String> {
    let path = config_templates_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(templates).map_err(|e| e.to_string())?;
    fs::write(path, text.as_bytes()).map_err(|e| e.to_string())
}

/// 发送模板行类型：普通文本命令或 Lua 脚本。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SendItemKind {
    #[default]
    Text,
    Lua,
}

/// 发送模板中的一行：可单独启用、延时、重复并附带描述。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SendTemplateItem {
    #[serde(default)]
    pub kind: SendItemKind,
    pub enabled: bool,
    pub delay_ms: u32,
    pub data: String,
    pub repeat: u32,
    pub description: String,
}

impl Default for SendTemplateItem {
    fn default() -> Self {
        Self {
            kind: SendItemKind::Text,
            enabled: true,
            delay_ms: 0,
            data: String::new(),
            repeat: 1,
            description: String::new(),
        }
    }
}

/// 发送文本模板：多行 items 支持变量，content/count 保留兼容并用 count 记录累计使用次数。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SendTemplate {
    pub name: String,
    pub content: String,
    pub count: u64,
    pub items: Vec<SendTemplateItem>,
}

impl SendTemplate {
    /// 旧版只有 content 字段时，转换为单行 items。
    pub fn normalize(&mut self) {
        if self.items.is_empty() && !self.content.trim().is_empty() {
            self.items.push(SendTemplateItem {
                data: self.content.clone(),
                ..Default::default()
            });
        }
    }
}

fn send_templates_path() -> PathBuf {
    data_dir().join("send_templates.json")
}

fn send_template_item(data: &str) -> SendTemplateItem {
    SendTemplateItem {
        data: data.to_string(),
        ..Default::default()
    }
}

pub fn default_send_templates() -> Vec<SendTemplate> {
    vec![
        SendTemplate {
            name: "时间".to_string(),
            content: "{{datetime}}".to_string(),
            count: 0,
            items: vec![send_template_item("{{datetime}}")],
        },
        SendTemplate {
            name: "心跳计数".to_string(),
            content: "PING {{count}}".to_string(),
            count: 0,
            items: vec![send_template_item("PING {{count}}")],
        },
        SendTemplate {
            name: "时间戳".to_string(),
            content: "{{timestamp}}".to_string(),
            count: 0,
            items: vec![send_template_item("{{timestamp}}")],
        },
    ]
}

pub fn load_send_templates() -> Vec<SendTemplate> {
    let mut templates = match fs::read_to_string(send_templates_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<SendTemplate>>(&text).ok())
    {
        Some(templates) => templates,
        None => default_send_templates(),
    };
    for template in &mut templates {
        template.normalize();
    }
    templates
}

pub fn save_send_templates(templates: &[SendTemplate]) -> Result<(), String> {
    let path = send_templates_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(templates).map_err(|e| e.to_string())?;
    fs::write(path, text.as_bytes()).map_err(|e| e.to_string())
}

/// 持久化的全部会话配置与当前选中项。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub sessions: Vec<SessionState>,
    pub active_index: usize,
}

pub fn load_state() -> Option<AppState> {
    let text = fs::read_to_string(state_path()).ok()?;
    let state: AppState = serde_json::from_str(&text).ok()?;
    if state.sessions.is_empty() {
        None
    } else {
        Some(state)
    }
}

pub fn save_state(state: &AppState) -> Result<(), String> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    fs::write(path, text.as_bytes()).map_err(|e| e.to_string())
}

fn commands_path() -> PathBuf {
    data_dir().join("commands.txt")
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

    /// 删除指定索引的历史记录并落盘。
    pub fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.entries.remove(index);
            let _ = self.persist();
        }
    }

    /// 清空全部发送历史并落盘。
    pub fn clear(&mut self) {
        self.entries.clear();
        let _ = self.persist();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// HTTP 上传接口地址；为空时一键上传使用局域网链接。
    pub upload_url: String,
    /// 外观：dark / light / system。
    pub appearance: String,
    /// 日志时间戳格式（chrono strftime）。
    pub timestamp_format: String,
    /// 主题强调色预设名。
    pub theme_accent: String,
    /// 自定义主题强调色（#rrggbb）。
    pub theme_accent_hex: String,
    /// 窗口是否始终置顶。
    pub always_on_top: bool,
    /// 界面语言：zh / en。
    pub language: String,
}

/// 配置备份文件：外观/上传设置、全部会话配置与快捷命令。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConfigBundle {
    pub config: Config,
    pub state: AppState,
    pub commands: Vec<(String, String)>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            upload_url: String::new(),
            appearance: "dark".to_string(),
            timestamp_format: "%Y-%m-%d %H:%M:%S%.3f".to_string(),
            theme_accent: "default".to_string(),
            theme_accent_hex: "#3b82f6".to_string(),
            always_on_top: false,
            language: "zh".to_string(),
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let mut config = Self::default();
        if let Ok(text) = fs::read_to_string(config_path()) {
            for line in text.lines() {
                if let Some(value) = line.strip_prefix("upload_url=") {
                    config.upload_url = value.trim().to_string();
                } else if let Some(value) = line.strip_prefix("appearance=") {
                    let value = value.trim();
                    if matches!(value, "dark" | "light" | "system") {
                        config.appearance = value.to_string();
                    }
                } else if let Some(value) = line.strip_prefix("timestamp_format=") {
                    let value = value.trim();
                    if !value.is_empty() {
                        config.timestamp_format = value.to_string();
                    }
                } else if let Some(value) = line.strip_prefix("theme_accent=") {
                    config.theme_accent = value.trim().to_string();
                } else if let Some(value) = line.strip_prefix("theme_accent_hex=") {
                    let value = value.trim();
                    if !value.is_empty() {
                        config.theme_accent_hex = value.to_string();
                    }
                } else if let Some(value) = line.strip_prefix("always_on_top=") {
                    config.always_on_top = value.trim() == "1" || value.trim() == "true";
                } else if let Some(value) = line.strip_prefix("language=") {
                    let value = value.trim();
                    if matches!(value, "zh" | "en") {
                        config.language = value.to_string();
                    }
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
        fs::write(
            path,
            format!(
                "upload_url={}\nappearance={}\ntimestamp_format={}\ntheme_accent={}\ntheme_accent_hex={}\nalways_on_top={}\nlanguage={}\n",
                self.upload_url.trim(),
                self.appearance,
                self.timestamp_format.trim(),
                self.theme_accent.trim(),
                self.theme_accent_hex.trim(),
                u8::from(self.always_on_top),
                self.language.trim()
            ),
        )
        .map_err(|e| e.to_string())
    }
}

/// 快捷命令默认列表（首次使用且无 commands.txt 时）。
pub fn default_commands() -> Vec<(String, String)> {
    vec![
        ("AT".to_string(), "AT".to_string()),
        ("设备类型".to_string(), "AT+GETDEVTYPE:".to_string()),
        ("序列号".to_string(), "AT+GETSN:".to_string()),
        ("版本".to_string(), "AT+GMR".to_string()),
    ]
}

pub fn load_commands() -> Vec<(String, String)> {
    match fs::read_to_string(commands_path()) {
        Ok(text) => text
            .lines()
            .filter_map(|line| {
                let (name, payload) = line.split_once('\t')?;
                let name = unescape_entry(name);
                let payload = unescape_entry(payload);
                if name.is_empty() && payload.is_empty() {
                    None
                } else {
                    Some((name, payload))
                }
            })
            .collect(),
        Err(_) => default_commands(),
    }
}

pub fn save_commands(commands: &[(String, String)]) -> Result<(), String> {
    let path = commands_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut out = String::new();
    for (name, payload) in commands {
        out.push_str(&escape_entry(name.trim()));
        out.push('\t');
        out.push_str(&escape_entry(payload));
        out.push('\n');
    }
    fs::write(path, out.as_bytes()).map_err(|e| e.to_string())
}

fn escape_entry(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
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
            Some('t') => out.push('\t'),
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
        for text in ["AT+GETSN:", "a\\b", "line1\nline2", "tab\there", "中文 命令"] {
            assert_eq!(unescape_entry(&escape_entry(text)), text);
        }
    }

    #[test]
    fn config_defaults_from_empty_json() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.upload_url, "");
        assert_eq!(config.appearance, "dark");
        assert_eq!(config.timestamp_format, "%Y-%m-%d %H:%M:%S%.3f");
        assert_eq!(config.theme_accent, "default");
        assert_eq!(config.theme_accent_hex, "#3b82f6");
        assert!(!config.always_on_top);
        assert_eq!(config.language, "zh");
    }

    #[test]
    fn config_templates_defaults_and_roundtrip() {
        let templates = default_config_templates();
        assert_eq!(templates.len(), 3);
        assert_eq!(templates[0].name, "原始数据");
        assert_eq!(templates[0].state.protocol, Protocol::Raw);
        assert_eq!(templates[1].name, "Modbus RTU");
        assert_eq!(templates[1].state.protocol, Protocol::ModbusRtu);
        assert_eq!(templates[2].name, "自定义解析（按行）");
        assert_eq!(templates[2].state.protocol, Protocol::Custom);
        assert_eq!(templates[2].state.custom.frame_sep, "\\n");
        assert!(!templates[2].state.custom.rules.is_empty());
        let default_commands = default_commands();
        assert!(templates.iter().all(|t| t.commands == default_commands));

        let mut templates = templates;
        templates[0].commands = vec![("AT".to_string(), "AT\r".to_string())];
        let text = serde_json::to_string_pretty(&templates).unwrap();
        let back: Vec<ConfigTemplate> = serde_json::from_str(&text).unwrap();
        assert_eq!(back.len(), 3);
        assert_eq!(back[0].commands, templates[0].commands);
        assert_eq!(back[2].name, "自定义解析（按行）");
        assert_eq!(back[2].state.protocol, Protocol::Custom);
        assert_eq!(back[2].state.custom.frame_sep, "\\n");

        // 旧 JSON 无 commands 字段时默认为空
        let mut value = serde_json::to_value(&templates[0]).unwrap();
        value.as_object_mut().unwrap().remove("commands");
        let old: ConfigTemplate = serde_json::from_value(value).unwrap();
        assert!(old.commands.is_empty());
    }

    #[test]
    fn send_templates_defaults_and_roundtrip() {
        let templates = default_send_templates();
        assert_eq!(templates.len(), 3);
        assert_eq!(templates[0].name, "时间");
        assert_eq!(templates[0].content, "{{datetime}}");
        assert_eq!(templates[0].items[0].data, "{{datetime}}");
        assert_eq!(templates[1].name, "心跳计数");
        assert_eq!(templates[1].content, "PING {{count}}");
        assert_eq!(templates[1].items[0].data, "PING {{count}}");
        assert_eq!(templates[2].name, "时间戳");
        assert_eq!(templates[2].content, "{{timestamp}}");
        assert_eq!(templates[2].items[0].data, "{{timestamp}}");
        assert!(templates.iter().all(|t| t.count == 0));
        assert!(templates.iter().all(|t| t.items.len() == 1));

        let saved = vec![
            SendTemplate {
                name: "测试".to_string(),
                content: "AT+TEMP? {{datetime}}".to_string(),
                count: 5,
                items: vec![
                    SendTemplateItem {
                        kind: SendItemKind::Text,
                        enabled: true,
                        delay_ms: 100,
                        data: "AT+TEMP? {{datetime}}".to_string(),
                        repeat: 2,
                        description: "查询温度".to_string(),
                    },
                    SendTemplateItem {
                        kind: SendItemKind::Lua,
                        enabled: false,
                        delay_ms: 0,
                        data: "send(\"AT+NEXT\")".to_string(),
                        repeat: 1,
                        description: "备用".to_string(),
                    },
                ],
            },
            SendTemplate {
                name: "空".to_string(),
                content: String::new(),
                count: 0,
                items: Vec::new(),
            },
        ];
        let text = serde_json::to_string_pretty(&saved).unwrap();
        let back: Vec<SendTemplate> = serde_json::from_str(&text).unwrap();
        assert_eq!(back[0].name, "测试");
        assert_eq!(back[0].content, "AT+TEMP? {{datetime}}");
        assert_eq!(back[0].count, 5);
        assert_eq!(back[0].items.len(), 2);
        assert!(back[0].items[0].enabled);
        assert_eq!(back[0].items[0].delay_ms, 100);
        assert_eq!(back[0].items[0].data, "AT+TEMP? {{datetime}}");
        assert_eq!(back[0].items[0].repeat, 2);
        assert_eq!(back[0].items[0].description, "查询温度");
        assert_eq!(back[0].items[0].kind, SendItemKind::Text);
        assert!(!back[0].items[1].enabled);
        assert_eq!(back[0].items[1].kind, SendItemKind::Lua);
        assert_eq!(back[1].name, "空");

        // 旧 JSON 缺省字段使用默认值
        let partial: SendTemplate = serde_json::from_str(r#"{"name":"旧模板"}"#).unwrap();
        assert_eq!(partial.name, "旧模板");
        assert!(partial.content.is_empty());
        assert_eq!(partial.count, 0);
        assert!(partial.items.is_empty());
        let old_item: SendTemplateItem =
            serde_json::from_str(r#"{"data":"AT","enabled":true}"#).unwrap();
        assert_eq!(old_item.kind, SendItemKind::Text);
    }

    #[test]
    fn old_send_template_normalizes_to_single_item() {
        let mut old: SendTemplate =
            serde_json::from_str(r#"{"name":"旧","content":"AT {{count}}","count":2}"#).unwrap();
        old.normalize();
        assert_eq!(old.items.len(), 1);
        assert!(old.items[0].enabled);
        assert_eq!(old.items[0].delay_ms, 0);
        assert_eq!(old.items[0].data, "AT {{count}}");
        assert_eq!(old.items[0].repeat, 1);
        assert_eq!(old.items[0].kind, SendItemKind::Text);
        assert_eq!(old.count, 2);
    }

    #[test]
    fn config_bundle_json_round_trips() {
        let mut saved = SessionState::default();
        saved.title = "测试会话".to_string();
        saved.batch_text = "AT\r\n".to_string();
        let commands = vec![
            ("AT".to_string(), "AT".to_string()),
            ("版本".to_string(), "AT+GMR".to_string()),
        ];
        let bundle = ConfigBundle {
            config: Config {
                upload_url: "https://example.com/upload".to_string(),
                appearance: "light".to_string(),
                timestamp_format: "%H:%M:%S".to_string(),
                theme_accent: "custom".to_string(),
                theme_accent_hex: "#12ab34".to_string(),
                always_on_top: true,
                language: "en".to_string(),
            },
            state: AppState {
                sessions: vec![saved, SessionState::default()],
                active_index: 1,
            },
            commands: commands.clone(),
        };
        let text = serde_json::to_string_pretty(&bundle).unwrap();
        let back: ConfigBundle = serde_json::from_str(&text).unwrap();
        assert_eq!(back.config.upload_url, "https://example.com/upload");
        assert_eq!(back.config.appearance, "light");
        assert_eq!(back.config.timestamp_format, "%H:%M:%S");
        assert_eq!(back.config.theme_accent, "custom");
        assert_eq!(back.config.theme_accent_hex, "#12ab34");
        assert!(back.config.always_on_top);
        assert_eq!(back.config.language, "en");
        assert_eq!(back.state.sessions.len(), 2);
        assert_eq!(back.state.sessions[0].title, "测试会话");
        assert_eq!(back.state.sessions[0].batch_text, "AT\r\n");
        assert_eq!(back.state.active_index, 1);
        assert_eq!(back.commands, commands);
    }
}
