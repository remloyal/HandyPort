#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod i18n;
mod modbus;
mod notify;
mod script;
mod session;
mod session_types;
mod share;
mod shortcuts;
mod spectrum;
mod storage;
mod template_script;
mod text_utils;
mod transport;
mod ui;
mod upload;
mod waveform;

fn main() {
    let config = storage::Config::load();
    let en = config.language == "en";
    i18n::set_language(if en { i18n::Language::En } else { i18n::Language::Zh });
    let appearance = match config.appearance.as_str() {
        "light" => cpui::Appearance::Light,
        "system" => cpui::Appearance::System,
        _ => cpui::Appearance::Dark,
    };
    let options = cpui::Options::new("HandyPort")
        .icon(app::app_icon().clone())
        .app_id("com.remloyal.HandyPort")
        .size(1240, 820)
        .min_size(900, 600)
        .appearance(appearance)
        .decorations(false);
    if let Err(err) = cpui::run(options, app::App::default()) {
        eprintln!("启动失败: {err}");
    }
}
