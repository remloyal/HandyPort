use chrono::Local;
use cpui::{FileDialog, Ui};

use crate::app::{
    ACCENT_PRESETS, App, accent_label, appearance_from_choice, color_to_hex, parse_hex_color,
};
use crate::i18n::{Language, set_language, tr};
use crate::session::{
    DEFAULT_TIME_FORMAT, TIME_FORMAT_PRESETS, format_timestamp, is_valid_time_format,
};
use crate::shortcuts::{ShortcutAction, save_shortcuts};

pub(crate) fn settings_ui(ui: &mut Ui<'_>, app: &mut App) {
    let mut save = false;
    let tabs = [
        tr("外观", "Appearance"),
        tr("上传", "Upload"),
        tr("数据", "Data"),
        tr("快捷键", "Shortcuts"),
    ];
    ui.dialog("settings").title(tr("设置", "Settings")).children(|ui| {
        let mut submitted = false;
        ui.row().w_fill().gap(12.0).items_start().children(|ui| {
            ui.column().w(92.0).gap(4.0).children(|ui| {
                for (index, label) in tabs.iter().enumerate() {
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
                3 => shortcuts_tab(ui, app),
                _ => appearance_tab(ui, app),
            });
        });
        ui.separator();
        ui.row()
            .w_fill()
            .gap(8.0)
            .justify_end()
            .children(|ui| {
                if ui.button(tr("关闭", "Close")).clicked() {
                    ui.close_dialog("settings");
                }
                if ui.button(tr("保存", "Save")).primary().clicked() {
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
    ui.text(tr("外观", "Appearance")).text_sm().muted();
    let themes = [
        (0u8, tr("深色", "Dark")),
        (1, tr("浅色", "Light")),
        (2, tr("跟随系统", "System")),
    ];
    if ui
        .select(&mut app.appearance_choice, &themes)
        .w(120)
        .changed()
    {
        ui.set_appearance(appearance_from_choice(app.appearance_choice));
        app.persist_config();
    }
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text(tr("语言", "Language")).text_sm().muted();
            let mut lang_idx = u8::from(app.language == "en");
            let lang_opts = [(0u8, "简体中文"), (1, "English")];
            if ui.select(&mut lang_idx, &lang_opts).w(120).changed() {
                app.language = if lang_idx == 1 { "en" } else { "zh" }.to_string();
                set_language(if lang_idx == 1 {
                    Language::En
                } else {
                    Language::Zh
                });
                app.persist_config();
            }
            ui.text(tr("主题配色", "Accent")).text_sm().muted();
            let mut accent_idx = ACCENT_PRESETS
                .iter()
                .position(|(key, _)| *key == app.theme_accent)
                .unwrap_or(0) as u8;
            let accent_opts: Vec<(u8, String)> = ACCENT_PRESETS
                .iter()
                .enumerate()
                .map(|(index, (key, _))| (index as u8, accent_label(key).to_string()))
                .collect();
            if ui.select(&mut accent_idx, &accent_opts).w(96).changed() {
                app.theme_accent = ACCENT_PRESETS[accent_idx as usize].0.to_string();
                app.persist_config();
            }
        });
    if app.theme_accent == "custom" {
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text(tr("自定义颜色", "Custom Color")).text_sm().muted();
            let mut color = parse_hex_color(&app.theme_accent_hex)
                .unwrap_or_else(|| cpui::Color::hex(0x3b82f6));
            if ui.color_picker(&mut color).changed() {
                app.theme_accent = "custom".to_string();
                app.theme_accent_hex = color_to_hex(color);
                app.persist_config();
            }
        });
    }
    ui.text(tr("时间戳格式", "Timestamp Format")).text_sm().muted();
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
    preset_options.push((TIME_FORMAT_PRESETS.len() as u8, tr("自定义", "Custom").to_string()));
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
            "{}: {}",
            tr("示例", "Example"),
            format_timestamp(Local::now().timestamp_millis(), &app.time_format)
        ))
        .text_sm()
        .muted();
    } else {
        ui.text(tr(
            "格式无效：请使用 chrono 时间格式，如 %Y-%m-%d %H:%M:%S%.3f",
            "Invalid format: use a chrono format, e.g. %Y-%m-%d %H:%M:%S%.3f",
        ))
            .text_sm()
            .text_color(danger);
    }
}

fn upload_tab(ui: &mut Ui<'_>, app: &mut App) -> bool {
    ui.text(tr("上传接口", "Upload Endpoint")).text_sm().muted();
    let submitted = ui
        .text_input(&mut app.upload_url)
        .mono()
        .w_fill()
        .placeholder(tr(
            "https://example.com/api/upload（留空则使用局域网链接）",
            "https://example.com/api/upload (leave empty to use LAN link)",
        ))
        .autofocus()
        .submitted();
    ui.text(tr(
        "配置接口后，“一键上传”会用 POST multipart/form-data 上传当前日志（字段名 file，文件名 serial_log.txt）；留空则生成局域网链接。",
        "When configured, Upload sends the current log via POST multipart/form-data (field name file, filename serial_log.txt); leave empty to generate a LAN link.",
    ))
    .text_sm()
    .muted();
    submitted
}

fn data_tab(ui: &mut Ui<'_>, app: &mut App) {
    ui.text(format!(
        "{}: {} ({})",
        tr("发送历史", "Send history"),
        app.send_history.entries().len(),
        tr("所有会话共享，已保存到本地", "shared across sessions, saved locally"),
    ))
    .text_sm()
    .muted();
    if ui
        .button(tr("清空发送历史", "Clear Send History"))
        .small()
        .clicked()
    {
        app.send_history.clear();
    }
    ui.separator();
    let dir = crate::storage::data_dir();
    ui.text(format!("{}: {}", tr("数据目录", "Data directory"), dir.display()))
        .text_sm()
        .muted();
    if ui
        .button(tr("打开数据目录", "Open Data Directory"))
        .small()
        .tooltip(tr(
            "在文件资源管理器中打开配置与日志所在目录",
            "Open the config and log directory in File Explorer",
        ))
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
    ui.text(tr("配置备份", "Config Backup")).text_sm().muted();
    ui.text(tr(
        "导出/导入包含外观、主题、上传接口、全部会话配置与快捷命令的 JSON 文件",
        "Export/import a JSON file with appearance, accent, upload endpoint, all session configs and quick commands",
    ))
    .text_sm()
    .muted();
    ui.row().w_fill().gap(8.0).children(|ui| {
        if ui
            .button(tr("导出配置", "Export Config"))
            .small()
            .tooltip(tr("把全部配置导出为 JSON 文件", "Export all config to a JSON file"))
            .clicked()
        {
            app.pending_export_config = true;
            ui.show_file_dialog(
                "export_config",
                FileDialog::save_file()
                    .filter(tr("JSON 文件", "JSON files"), &["json"])
                    .file_name("serial_assistant_config.json"),
            );
        }
        if ui
            .button(tr("导入配置", "Import Config"))
            .small()
            .tooltip(tr(
                "从 JSON 文件导入配置并覆盖当前配置",
                "Import config from a JSON file and overwrite current config",
            ))
            .clicked()
        {
            app.pending_import_config = true;
            ui.show_file_dialog(
                "import_config",
                FileDialog::open_file().filter(tr("JSON 文件", "JSON files"), &["json"]),
            );
        }
    });
}

fn shortcuts_tab(ui: &mut Ui<'_>, app: &mut App) {
    ui.text(tr("快捷键", "Shortcuts")).text_sm().muted();
    ui.text(tr(
        "点击快捷键按钮后按下新的组合键；Esc 取消，Backspace 清除。",
        "Click a shortcut button, then press a new combination; Esc cancels, Backspace clears.",
    ))
    .text_sm()
    .muted();
    let mut capture = app.shortcut_capture;
    for action in ShortcutAction::ALL {
        let capturing = capture == Some(action);
        let text = if capturing {
            tr("按下快捷键…", "Press shortcut…").to_string()
        } else {
            app.shortcuts.get(action).display()
        };
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text(action.label()).text_sm();
            ui.spacer();
            if ui
                .button(text)
                .small()
                .w(140.0)
                .when(capturing, |button| button.primary())
                .clicked()
            {
                capture = Some(action);
            }
        });
    }
    if capture != app.shortcut_capture {
        app.shortcut_capture = capture;
    }
    ui.separator();
    if ui
        .button(tr("恢复默认快捷键", "Reset Defaults"))
        .small()
        .clicked()
    {
        app.shortcuts.reset();
        let _ = save_shortcuts(&app.shortcuts);
        app.shortcut_capture = None;
    }
    ui.text(tr(
        "Ctrl+A 全选日志    Ctrl+C 复制选中日志（固定，不可自定义）",
        "Ctrl+A Select all log    Ctrl+C Copy selected log (fixed, not customizable)",
    ))
    .text_sm()
    .muted();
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
