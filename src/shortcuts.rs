//! 可自定义快捷键：动作定义、绑定序列化与 shortcuts.json 持久化。

use std::fs;
use std::path::PathBuf;

use cpui::{Key, KeyCode, Shortcut};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShortcutAction {
    ToggleConnection,
    CommandPalette,
    ToggleSendPanel,
    Fullscreen,
    AlwaysOnTop,
    AutoScroll,
    ToggleHexText,
    ToggleTimestamp,
    FormatJson,
    MergeLines,
}

impl ShortcutAction {
    pub const ALL: [ShortcutAction; 10] = [
        ShortcutAction::ToggleConnection,
        ShortcutAction::CommandPalette,
        ShortcutAction::ToggleSendPanel,
        ShortcutAction::Fullscreen,
        ShortcutAction::AlwaysOnTop,
        ShortcutAction::AutoScroll,
        ShortcutAction::ToggleHexText,
        ShortcutAction::ToggleTimestamp,
        ShortcutAction::FormatJson,
        ShortcutAction::MergeLines,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ShortcutAction::ToggleConnection => tr("打开/关闭连接", "Open/Close Connection"),
            ShortcutAction::CommandPalette => tr("命令面板", "Command Palette"),
            ShortcutAction::ToggleSendPanel => {
                tr("收起/展开发送栏", "Collapse/Expand Send Panel")
            }
            ShortcutAction::Fullscreen => tr("切换全屏", "Toggle Fullscreen"),
            ShortcutAction::AlwaysOnTop => tr("窗口置顶", "Always on Top"),
            ShortcutAction::AutoScroll => tr("自动滚屏", "Auto-scroll"),
            ShortcutAction::ToggleHexText => tr("HEX↔文本", "HEX↔Text"),
            ShortcutAction::ToggleTimestamp => tr("时间戳↔时间", "Timestamp↔Time"),
            ShortcutAction::FormatJson => tr("格式化 JSON", "Format JSON"),
            ShortcutAction::MergeLines => tr("合并为一行", "Merge into One Line"),
        }
    }

    pub fn default_binding(self) -> KeyBinding {
        let (ctrl, alt, key) = match self {
            ShortcutAction::ToggleConnection => (true, false, "q"),
            ShortcutAction::CommandPalette => (true, false, "k"),
            ShortcutAction::ToggleSendPanel => (true, false, "t"),
            ShortcutAction::Fullscreen => (false, true, "q"),
            ShortcutAction::AlwaysOnTop => (false, true, "t"),
            ShortcutAction::AutoScroll => (false, true, "w"),
            ShortcutAction::ToggleHexText => (false, true, "e"),
            ShortcutAction::ToggleTimestamp => (false, true, "d"),
            ShortcutAction::FormatJson => (false, false, "F2"),
            ShortcutAction::MergeLines => (false, false, "F3"),
        };
        KeyBinding {
            ctrl,
            alt,
            shift: false,
            key: key.to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyBinding {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl KeyBinding {
    pub fn is_empty(&self) -> bool {
        self.key.trim().is_empty()
    }

    /// cpui 按键事件转规范绑定；忽略纯修饰键与未知命名键。
    pub fn from_shortcut(shortcut: Shortcut) -> Option<KeyBinding> {
        let key = match shortcut.key {
            KeyCode::Char(c) => {
                if c.is_control() || c.is_whitespace() {
                    return None;
                }
                c.to_ascii_lowercase().to_string()
            }
            KeyCode::Named(key) => named_key_name(key)?.to_string(),
        };
        Some(KeyBinding {
            ctrl: shortcut.mods.ctrl,
            alt: shortcut.mods.alt,
            shift: shortcut.mods.shift,
            key,
        })
    }

    pub fn to_shortcut(&self) -> Option<Shortcut> {
        let key = self.key.trim();
        if key.is_empty() {
            return None;
        }
        let mut chars = key.chars();
        let first = chars.next()?;
        let mut shortcut = if chars.next().is_none() {
            Shortcut::new(first.to_ascii_lowercase())
        } else {
            Shortcut::new(named_key(key)?)
        };
        shortcut.mods.ctrl = self.ctrl;
        shortcut.mods.alt = self.alt;
        shortcut.mods.shift = self.shift;
        Some(shortcut)
    }

    pub fn display(&self) -> String {
        if self.is_empty() {
            return tr("未设置", "Unset").to_string();
        }
        match self.to_shortcut() {
            Some(shortcut) => shortcut.to_string(),
            None => self.key.clone(),
        }
    }
}

fn named_key_name(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::Escape => "Escape",
        Key::Enter => "Enter",
        Key::Space => "Space",
        Key::Tab => "Tab",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::Home => "Home",
        Key::End => "End",
        Key::Left => "Left",
        Key::Right => "Right",
        Key::Up => "Up",
        Key::Down => "Down",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        _ => return None,
    })
}

fn named_key(name: &str) -> Option<Key> {
    Some(match name.to_ascii_lowercase().as_str() {
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        "escape" => Key::Escape,
        "enter" => Key::Enter,
        "space" => Key::Space,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "insert" => Key::Insert,
        "home" => Key::Home,
        "end" => Key::End,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        _ => return None,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub action: ShortcutAction,
    pub binding: KeyBinding,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutConfig {
    pub bindings: Vec<ShortcutBinding>,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            bindings: ShortcutAction::ALL
                .iter()
                .map(|&action| ShortcutBinding {
                    action,
                    binding: action.default_binding(),
                })
                .collect(),
        }
    }
}

impl ShortcutConfig {
    pub fn get(&self, action: ShortcutAction) -> KeyBinding {
        self.bindings
            .iter()
            .find(|entry| entry.action == action)
            .map(|entry| entry.binding.clone())
            .unwrap_or_else(|| action.default_binding())
    }

    pub fn set(&mut self, action: ShortcutAction, binding: KeyBinding) {
        if let Some(entry) = self.bindings.iter_mut().find(|entry| entry.action == action) {
            entry.binding = binding;
        } else {
            self.bindings.push(ShortcutBinding { action, binding });
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

fn shortcuts_path() -> PathBuf {
    crate::storage::data_dir().join("shortcuts.json")
}

pub fn load_shortcuts() -> ShortcutConfig {
    fs::read_to_string(shortcuts_path())
        .ok()
        .and_then(|text| serde_json::from_str::<ShortcutConfig>(&text).ok())
        .unwrap_or_default()
}

pub fn save_shortcuts(config: &ShortcutConfig) -> Result<(), String> {
    let path = shortcuts_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    fs::write(path, text.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::Shortcut;

    #[test]
    fn default_bindings_cover_all_actions() {
        let config = ShortcutConfig::default();
        assert_eq!(ShortcutAction::ALL.len(), 10);
        assert_eq!(
            config.get(ShortcutAction::ToggleConnection),
            KeyBinding { ctrl: true, alt: false, shift: false, key: "q".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::CommandPalette),
            KeyBinding { ctrl: true, alt: false, shift: false, key: "k".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::ToggleSendPanel),
            KeyBinding { ctrl: true, alt: false, shift: false, key: "t".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::Fullscreen),
            KeyBinding { ctrl: false, alt: true, shift: false, key: "q".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::AlwaysOnTop),
            KeyBinding { ctrl: false, alt: true, shift: false, key: "t".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::AutoScroll),
            KeyBinding { ctrl: false, alt: true, shift: false, key: "w".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::ToggleHexText),
            KeyBinding { ctrl: false, alt: true, shift: false, key: "e".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::ToggleTimestamp),
            KeyBinding { ctrl: false, alt: true, shift: false, key: "d".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::FormatJson),
            KeyBinding { ctrl: false, alt: false, shift: false, key: "F2".into() }
        );
        assert_eq!(
            config.get(ShortcutAction::MergeLines),
            KeyBinding { ctrl: false, alt: false, shift: false, key: "F3".into() }
        );
    }

    #[test]
    fn shortcut_config_json_round_trip() {
        let mut config = ShortcutConfig::default();
        let custom = KeyBinding::from_shortcut(Shortcut::new('j').ctrl().shift()).unwrap();
        config.set(ShortcutAction::FormatJson, custom.clone());
        config.set(ShortcutAction::MergeLines, KeyBinding::default());
        let text = serde_json::to_string_pretty(&config).unwrap();
        let back: ShortcutConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back.get(ShortcutAction::FormatJson), custom);
        assert!(back.get(ShortcutAction::MergeLines).is_empty());
        assert_eq!(
            back.get(ShortcutAction::ToggleConnection),
            ShortcutAction::ToggleConnection.default_binding()
        );
        let empty: ShortcutConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(empty.bindings.len(), ShortcutAction::ALL.len());
        config.reset();
        assert_eq!(
            config.get(ShortcutAction::FormatJson),
            ShortcutAction::FormatJson.default_binding()
        );
    }

    #[test]
    fn from_shortcut_and_to_shortcut_round_trip() {
        for (label, shortcut) in [
            ("Ctrl+Q", Shortcut::new('q').ctrl()),
            ("Alt+T", Shortcut::new('t').alt()),
            ("F2", Shortcut::new(Key::F2)),
            ("Ctrl+Shift+K", Shortcut::new('k').ctrl().shift()),
        ] {
            let binding = KeyBinding::from_shortcut(shortcut).unwrap();
            assert_eq!(binding.to_shortcut(), Some(shortcut), "{label}");
        }
        let binding = KeyBinding::from_shortcut(Shortcut::new(Key::PageUp).alt()).unwrap();
        assert_eq!(binding.key, "PageUp");
        assert_eq!(binding.to_shortcut(), Some(Shortcut::new(Key::PageUp).alt()));
    }

    #[test]
    fn display_formats_shortcuts_and_unset() {
        // 各平台修饰键符号不同（macOS 为 ⌃⌥⇧⌘），与 cpui 的格式化保持一致即可
        for shortcut in [
            Shortcut::new('q').ctrl(),
            Shortcut::new('t').alt(),
            Shortcut::new(Key::F2),
            Shortcut::new('k').ctrl().shift(),
        ] {
            let binding = KeyBinding::from_shortcut(shortcut).unwrap();
            assert_eq!(binding.display(), shortcut.to_string());
            assert!(!binding.display().is_empty());
        }
        let empty = KeyBinding::default();
        assert!(empty.is_empty());
        assert_eq!(empty.to_shortcut(), None);
        assert!(matches!(empty.display().as_str(), "未设置" | "Unset"));
    }
}
