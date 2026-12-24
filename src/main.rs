#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod modbus;
mod session;
mod share;
mod spectrum;
mod storage;
mod transport;
mod upload;
mod waveform;

fn main() {
    let options = cpui::Options::new("串口助手")
        .size(1240, 820)
        .min_size(900, 600);
    if let Err(err) = cpui::run(options, app::App::default()) {
        eprintln!("启动失败: {err}");
    }
}
