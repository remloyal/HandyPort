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

/// 列表选中行背景：在明暗主题下都带明显的强调色。
pub(crate) fn selection_background(theme: &Theme) -> Color {
    if theme.is_dark() {
        theme.background.mix(theme.accent, 0.45)
    } else {
        theme.background.mix(theme.accent, 0.32)
    }
}
