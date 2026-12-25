use chrono::Local;
use cpui::{FileDialog, Ui};

use crate::app::{
    ACCENT_PRESETS, App, apply_windows_titlebar, appearance_from_choice, target_dark,
};
use crate::session::{
    DEFAULT_TIME_FORMAT, TIME_FORMAT_PRESETS, format_timestamp, is_valid_time_format,
};

const TABS: [&str; 4] = ["外观", "上传", "数据", "快捷键"];

pub(crate) fn settings_ui(ui: &mut Ui<'_>, app: &mut App) {
    let mut save = false;
    ui.dialog("settings").title("设置").children(|ui| {
        let mut submitted = false;
        ui.row().w_fill().gap(12.0).items_start().children(|ui| {
            ui.column().w(92.0).gap(4.0).children(|ui| {
                for (index, label) in TABS.iter().enumerate() {
                    let selected = app.settings_tab == index as u8;
                    if ui
                        .button(*label)
                        .small()
                        .w_fill()
                        .when(selected, |button| button.primary())
                        .clicked()
                    {
                        app.settings_tab = index as u8;
                    }
                }
            });
            ui.column().w_fill().gap(8.0).children(|ui| match app.settings_tab {
                1 => submitted = upload_tab(ui, app),
                2 => data_tab(ui, app),
                3 => shortcuts_tab(ui),
                _ => appearance_tab(ui, app),
            });
        });
        ui.separator();
        ui.row()
            .w_fill()
            .gap(8.0)
            .justify_end()
            .children(|ui| {
                if ui.button("关闭").clicked() {
                    ui.close_dialog("settings");
                }
                if ui.button("保存").primary().clicked() {
                    save = true;
                    ui.close_dialog("settings");
                }
            });
        if submitted {
            save = true;
            ui.close_dialog("settings");
        }
    });
    if save {
        app.upload_url = app.upload_url.trim().to_string();
        app.persist_config();
    }
}

fn appearance_tab(ui: &mut Ui<'_>, app: &mut App) {
    let danger = ui.theme().danger;
    ui.text("外观").text_sm().muted();
    let themes = [(0u8, "深色"), (1, "浅色"), (2, "跟随系统")];
    if ui
        .select(&mut app.appearance_choice, &themes)
        .w(120)
        .changed()
    {
        ui.set_appearance(appearance_from_choice(app.appearance_choice));
        // 立即刷新原生标题栏并持久化，避免需要切到后台再恢复才生效/重启丢失
        let dark = target_dark(app.appearance_choice);
        app.titlebar_dark = Some(dark);
        apply_windows_titlebar(ui, dark, &app.theme_accent);
        app.persist_config();
    }
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text("主题配色").text_sm().muted();
            let mut accent_idx = ACCENT_PRESETS
                .iter()
                .position(|(key, _, _)| *key == app.theme_accent)
                .unwrap_or(0) as u8;
            let accent_opts: Vec<(u8, String)> = ACCENT_PRESETS
                .iter()
                .enumerate()
                .map(|(index, (_, label, _))| (index as u8, (*label).to_string()))
                .collect();
            if ui.select(&mut accent_idx, &accent_opts).w(96).changed() {
                app.theme_accent = ACCENT_PRESETS[accent_idx as usize].0.to_string();
                let dark = target_dark(app.appearance_choice);
                app.titlebar_dark = Some(dark);
                apply_windows_titlebar(ui, dark, &app.theme_accent);
                app.persist_config();
            }
        });
    ui.text("时间戳格式").text_sm().muted();
    let mut preset = TIME_FORMAT_PRESETS
        .iter()
        .position(|(_, format)| *format == app.time_format)
        .map(|index| index as u8)
        .unwrap_or(TIME_FORMAT_PRESETS.len() as u8);
    let mut preset_options: Vec<(u8, String)> = TIME_FORMAT_PRESETS
        .iter()
        .enumerate()
        .map(|(index, (label, _))| (index as u8, (*label).to_string()))
        .collect();
    preset_options.push((TIME_FORMAT_PRESETS.len() as u8, "自定义".to_string()));
    if ui.select(&mut preset, &preset_options).w(230).changed() {
        if let Some((_, format)) = TIME_FORMAT_PRESETS.get(preset as usize) {
            app.time_format = (*format).to_string();
            app.persist_config();
        }
    }
    let response = ui
        .text_input(&mut app.time_format)
        .mono()
        .w_fill()
        .placeholder(DEFAULT_TIME_FORMAT)
        .response();
    if response.submitted() || response.lost_focus() {
        app.time_format = app.time_format.trim().to_string();
        if is_valid_time_format(&app.time_format) {
            app.persist_config();
        }
    }
    if is_valid_time_format(&app.time_format) {
        ui.text(format!(
            "示例: {}",
            format_timestamp(Local::now().timestamp_millis(), &app.time_format)
        ))
        .text_sm()
        .muted();
    } else {
        ui.text("格式无效：请使用 chrono 时间格式，如 %Y-%m-%d %H:%M:%S%.3f")
            .text_sm()
            .text_color(danger);
    }
}

fn upload_tab(ui: &mut Ui<'_>, app: &mut App) -> bool {
    ui.text("上传接口").text_sm().muted();
    let submitted = ui
        .text_input(&mut app.upload_url)
        .mono()
        .w_fill()
        .placeholder("https://example.com/api/upload（留空则使用局域网链接）")
        .autofocus()
        .submitted();
    ui.text(
        "配置接口后，“一键上传”会用 POST multipart/form-data 上传当前日志（字段名 file，文件名 serial_log.txt）；留空则生成局域网链接。",
    )
    .text_sm()
    .muted();
    submitted
}

fn data_tab(ui: &mut Ui<'_>, app: &mut App) {
    ui.text(format!(
        "发送历史：{} 条（所有会话共享，已保存到本地）",
        app.send_history.entries().len()
    ))
    .text_sm()
    .muted();
    if ui.button("清空发送历史").small().clicked() {
        app.send_history.clear();
    }
    ui.separator();
    let dir = crate::storage::data_dir();
    ui.text(format!("数据目录: {}", dir.display()))
        .text_sm()
        .muted();
    if ui
        .button("打开数据目录")
        .small()
        .tooltip("在文件资源管理器中打开配置与日志所在目录")
        .clicked()
    {
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("explorer").arg(&dir).spawn();
        }
        #[cfg(not(windows))]
        {
            let _ = &dir;
        }
    }
    ui.separator();
    ui.text("配置备份").text_sm().muted();
    ui.text("导出/导入包含外观、主题、上传接口、全部会话配置与快捷命令的 JSON 文件")
        .text_sm()
        .muted();
    ui.row().w_fill().gap(8.0).children(|ui| {
        if ui
            .button("导出配置")
            .small()
            .tooltip("把全部配置导出为 JSON 文件")
            .clicked()
        {
            app.pending_export_config = true;
            ui.show_file_dialog(
                "export_config",
                FileDialog::save_file()
                    .filter("JSON 文件", &["json"])
                    .file_name("serial_assistant_config.json"),
            );
        }
        if ui
            .button("导入配置")
            .small()
            .tooltip("从 JSON 文件导入配置并覆盖当前配置")
            .clicked()
        {
            app.pending_import_config = true;
            ui.show_file_dialog(
                "import_config",
                FileDialog::open_file().filter("JSON 文件", &["json"]),
            );
        }
    });
}

fn shortcuts_tab(ui: &mut Ui<'_>) {
    ui.text("快捷键").text_sm().muted();
    for line in [
        "Ctrl+Q 打开/关闭当前串口    Ctrl+T 收起/展开发送栏",
        "Alt+Q 全屏    Alt+T 窗口置顶    Alt+W 滚屏/固定",
        "Alt+E HEX↔文本    Alt+D 时间戳↔时间",
        "F2 格式化 JSON    F3 合并为一行",
        "Ctrl+A 全选日志    Ctrl+C 复制选中日志",
    ] {
        ui.text(line).text_sm().muted();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App as CpuiApp, Context, Offscreen, Theme};

    struct SettingsApp {
        app: App,
        opened: bool,
        tab: u8,
    }

    impl CpuiApp for SettingsApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if !self.opened {
                ui.open_dialog("settings");
                self.app.settings_tab = self.tab;
                self.opened = true;
            }
            settings_ui(ui, &mut self.app);
        }
    }

    fn write_bmp(path: &str, width: u32, height: u32, pixels: &[u32]) {
        let row_bytes = width * 4;
        let data_size = row_bytes * height;
        let mut out = Vec::with_capacity(54 + data_size as usize);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + data_size).to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&data_size.to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        for y in (0..height).rev() {
            for x in 0..width {
                let px = pixels[(y * width + x) as usize];
                out.push((px & 0xff) as u8);
                out.push(((px >> 8) & 0xff) as u8);
                out.push(((px >> 16) & 0xff) as u8);
                out.push(0xff);
            }
        }
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn render_settings_headless() {
        for tab in 0..4u8 {
            let mut app = SettingsApp {
                app: App::default(),
                opened: false,
                tab,
            };
            let mut target = Offscreen::new(900.0, 600.0, 1.0).unwrap();
            let mut ctx = Context::new(Theme::light());
            for _ in 0..4 {
                ctx.frame(&mut target, &mut app);
            }
            let snap = target.snapshot();
            assert!(snap.pixels.iter().any(|&px| px & 0x00ff_ffff != 0x00ff_ffff));
            if std::env::var_os("HEADLESS_SNAPSHOT").is_some() {
                write_bmp(
                    &format!("target/settings_tab{tab}.bmp"),
                    snap.width,
                    snap.height,
                    &snap.pixels,
                );
            }
        }
    }
}
