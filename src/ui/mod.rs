use cpui::{Color, Theme};

pub mod auto_reply;
pub mod config_templates;
pub mod connection;
pub mod highlight;
pub mod history;
pub mod log;
pub mod log_history;
pub mod modbus_slave;
pub mod modbus_table;
pub mod palette;
pub mod rename;
pub mod script;
pub mod send;
pub mod send_templates;
pub mod settings;
pub mod viz;

/// 在系统文件管理器中打开目录（Windows 资源管理器 / macOS Finder / Linux xdg-open）。
pub(crate) fn open_in_file_manager(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(not(any(windows, unix)))]
    let _ = path;
}

/// 列表选中行背景：在明暗主题下都带明显的强调色。
pub(crate) fn selection_background(theme: &Theme) -> Color {
    if theme.is_dark() {
        theme.background.mix(theme.accent, 0.45)
    } else {
        theme.background.mix(theme.accent, 0.32)
    }
}

/// 日志区背景：做成下沉的“内容井”，与主背景和发送卡片拉开层次。
pub(crate) fn log_background(theme: &Theme) -> Color {
    if theme.is_dark() {
        theme.background.mix(Color::hex(0x000000), 0.30)
    } else {
        theme.background.mix(theme.muted, 0.60)
    }
}

/// 日志区边框：带一点强调色，和普通面板区分。
pub(crate) fn log_border(theme: &Theme) -> Color {
    theme
        .border
        .mix(theme.accent, if theme.is_dark() { 0.22 } else { 0.18 })
}

/// 发送区背景：略抬升并带强调色的“输入卡片”。
pub(crate) fn send_background(theme: &Theme) -> Color {
    if theme.is_dark() {
        theme.surface.mix(theme.accent, 0.12)
    } else {
        theme.background.mix(theme.accent, 0.05)
    }
}

/// 发送区边框：比普通面板更明显。
pub(crate) fn send_border(theme: &Theme) -> Color {
    theme
        .border
        .mix(theme.accent, if theme.is_dark() { 0.40 } else { 0.30 })
}
