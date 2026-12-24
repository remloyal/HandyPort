//! 应用界面：会话标签栏、连接栏、接收/波形区、发送区与多会话管理。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Local;
use cpui::{Appearance, Color, FileDialog, Font, Key, Rect, Shortcut, Sizing, Theme, Ui};

use crate::session::{
    CustomRule, DEFAULT_TIME_FORMAT, EncodingKind, EntryKind, ImageFormat, Kind, LineEnding,
    Protocol, Session, Status, TIME_FORMAT_PRESETS, VizMode, format_hex_inline, format_timestamp,
    image_pixel_rgb, is_valid_time_format,
};
use crate::spectrum::magnitude_spectrum;
use crate::share::LogShare;
use crate::storage::{Config, SendHistory, load_commands, save_commands};
use crate::transport::{
    FlowKind, HidEntry, ParityKind, PortEntry, StopBitsKind, WakeSlot, list_hid_devices, list_ports,
    parse_hex_u16,
};

pub struct HidPanel {
    pub loaded: bool,
    pub devices: Vec<HidEntry>,
    pub vid_filter: String,
    pub pid_filter: String,
    pub show_all: bool,
    pub error: Option<String>,
}

impl Default for HidPanel {
    fn default() -> Self {
        Self {
            loaded: false,
            devices: Vec::new(),
            vid_filter: String::new(),
            pid_filter: String::new(),
            show_all: false,
            error: None,
        }
    }
}

pub struct App {
    sessions: Vec<Session>,
    active: usize,
    next_seq: usize,
    ports: Vec<PortEntry>,
    ports_loaded: bool,
    hid: HidPanel,
    wake: WakeSlot,
    pending_save: Option<usize>,
    share: Option<LogShare>,
    send_history: SendHistory,
    upload_url: String,
    appearance_choice: u8,
    time_format: String,
    commands: Vec<(String, String)>,
    send_collapsed: bool,
    fullscreen: bool,
    titlebar_dark: Option<bool>,
}

fn appearance_from_choice(choice: u8) -> Appearance {
    match choice {
        1 => Appearance::Light,
        2 => Appearance::System,
        _ => Appearance::Dark,
    }
}

fn appearance_name(choice: u8) -> &'static str {
    match choice {
        1 => "light",
        2 => "system",
        _ => "dark",
    }
}

/// 当前选择应使用的深色/浅色（跟随系统时读取 Windows 个性化设置）。
fn target_dark(choice: u8) -> bool {
    match choice {
        0 => true,
        1 => false,
        _ => system_prefers_dark(),
    }
}

#[cfg(windows)]
fn system_prefers_dark() -> bool {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            value_type: *mut u32,
            data: *mut core::ffi::c_void,
            data_size: *mut u32,
        ) -> i32;
    }
    const HKEY_CURRENT_USER: isize = 0x80000001u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let value: Vec<u16> = "AppsUseLightTheme"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut core::ffi::c_void,
            &mut size,
        )
    };
    result == 0 && data == 0
}

#[cfg(not(windows))]
fn system_prefers_dark() -> bool {
    false
}

/// 立即刷新 Windows 原生标题栏的深色/浅色状态（否则切换后要等窗口重新激活才变化）。
#[cfg(windows)]
fn apply_windows_titlebar(ui: &Ui<'_>, dark: bool) {
    use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            attribute: u32,
            value: *const core::ffi::c_void,
            size: u32,
        ) -> i32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowPos(
            hwnd: isize,
            after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn RedrawWindow(
            hwnd: isize,
            rect: *const core::ffi::c_void,
            region: isize,
            flags: u32,
        ) -> i32;
    }

    let Ok(handle) = ui.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get();
    let value: i32 = i32::from(dark);
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const RDW_INVALIDATE: u32 = 0x0001;
    const RDW_UPDATENOW: u32 = 0x0100;
    const RDW_ALLCHILDREN: u32 = 0x0080;
    const RDW_FRAME: u32 = 0x0400;
    unsafe {
        // Windows 10 2004+ 使用属性 20，旧版本使用 19
        for attribute in [20u32, 19u32] {
            if DwmSetWindowAttribute(
                hwnd,
                attribute,
                &value as *const i32 as *const core::ffi::c_void,
                4,
            ) == 0
            {
                break;
            }
        }
        // 强制非客户区立即重绘
        SetWindowPos(
            hwnd,
            0,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        RedrawWindow(
            hwnd,
            std::ptr::null(),
            0,
            RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN,
        );
    }
}

#[cfg(not(windows))]
fn apply_windows_titlebar(_ui: &Ui<'_>, _dark: bool) {}

/// 列表选中行背景：在明暗主题下都带明显的强调色。
fn selection_background(theme: &Theme) -> Color {
    if theme.is_dark() {
        theme.background.mix(theme.accent, 0.45)
    } else {
        theme.background.mix(theme.accent, 0.32)
    }
}

impl Default for App {
    fn default() -> Self {
        let config = Config::load();
        let appearance_choice = match config.appearance.as_str() {
            "light" => 1,
            "system" => 2,
            _ => 0,
        };
        let mut app = Self {
            sessions: Vec::new(),
            active: 1,
            next_seq: 2,
            ports: Vec::new(),
            ports_loaded: false,
            hid: HidPanel::default(),
            wake: Arc::new(Mutex::new(None)),
            pending_save: None,
            share: None,
            send_history: SendHistory::load(),
            upload_url: config.upload_url,
            appearance_choice,
            time_format: if is_valid_time_format(&config.timestamp_format) {
                config.timestamp_format.trim().to_string()
            } else {
                DEFAULT_TIME_FORMAT.to_string()
            },
            commands: load_commands(),
            send_collapsed: false,
            fullscreen: false,
            titlebar_dark: None,
        };
        let mut first = Session::new(1, "会话 1".to_string());
        first.time_format = app.time_format.clone();
        app.sessions.push(first);
        app
    }
}

impl App {
    fn active_index(&self) -> usize {
        self.sessions
            .iter()
            .position(|s| s.id == self.active)
            .unwrap_or(0)
            .min(self.sessions.len().saturating_sub(1))
    }

    fn refresh_ports(&mut self) {
        self.ports = list_ports();
        self.ports_loaded = true;
    }

    fn pump_all(&mut self) {
        for session in &mut self.sessions {
            session.pump();
        }
    }

    fn add_session(&mut self) {
        let id = self.next_seq;
        self.next_seq += 1;
        let mut session = Session::new(id, format!("会话 {id}"));
        session.time_format = self.effective_time_format();
        self.sessions.push(session);
        self.active = id;
    }

    fn effective_time_format(&self) -> String {
        if is_valid_time_format(&self.time_format) {
            self.time_format.trim().to_string()
        } else {
            DEFAULT_TIME_FORMAT.to_string()
        }
    }

    fn persist_config(&self) {
        let _ = Config {
            upload_url: self.upload_url.trim().to_string(),
            appearance: appearance_name(self.appearance_choice).to_string(),
            timestamp_format: self.effective_time_format(),
        }
        .save();
    }

    fn close_session(&mut self, id: usize) {
        let Some(pos) = self.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        self.sessions[pos].close();
        if self.sessions.len() == 1 {
            let new_id = self.next_seq;
            self.next_seq += 1;
            self.sessions[0] = Session::new(new_id, format!("会话 {new_id}"));
            self.active = new_id;
        } else {
            self.sessions.remove(pos);
            if self.active == id {
                let next = pos.min(self.sessions.len() - 1);
                self.active = self.sessions[next].id;
            }
        }
    }

    fn sidebar_ui(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let selected_bg = selection_background(&theme);
        ui.column()
            .w(200.0)
            .h_fill()
            .bg_surface()
            .bordered()
            .rounded_md()
            .p(8.0)
            .gap(6.0)
            .children(|ui| {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text("串口助手").font_semibold().text_size(15.0);
                    ui.spacer();
                    if ui.button("+").small().tooltip("新建会话").clicked() {
                        self.add_session();
                    }
                });
                ui.separator();
                let mut switch_to: Option<usize> = None;
                let mut close_id: Option<usize> = None;
                ui.scroll().w_fill().h_fill().gap(4.0).children(|ui| {
                    for session in &self.sessions {
                        let id = session.id;
                        let active = id == self.active;
                        let title = session.title.clone();
                        let dot = match &session.status {
                            Status::Open(_) => theme.success,
                            Status::Error(_) => theme.warning,
                            Status::Closed => theme.danger,
                        };
                        let title_color = if active { theme.accent } else { theme.foreground };
                        let (_, response) = ui
                            .row()
                            .w_fill()
                            .gap(6.0)
                            .items_center()
                            .px(6.0)
                            .py(4.0)
                            .rounded_sm()
                            .when(active, |row| row.bg(selected_bg).border(1, theme.accent))
                            .children_with_response(|ui| {
                                ui.text("●").text_sm().text_color(dot);
                                ui.text(&title)
                                    .text_sm()
                                    .mono()
                                    .text_color(title_color)
                                    .w_fill()
                                    .truncate();
                                if ui.button("×").small().ghost().tooltip("关闭会话").clicked() {
                                    close_id = Some(id);
                                }
                            });
                        if response.clicked() {
                            switch_to = Some(id);
                        }
                    }
                });
                if let Some(id) = switch_to {
                    self.active = id;
                }
                if let Some(id) = close_id {
                    self.close_session(id);
                }
                ui.separator();
                if ui.button("设置").small().w_fill().clicked() {
                    ui.open_dialog("settings");
                }
            });
    }

    fn handle_shortcuts(&mut self, ui: &mut Ui<'_>) {
        let idx = self.active_index();
        // Ctrl+Q 打开/关闭当前串口或 HID
        if ui.shortcut_pressed(Shortcut::new('q').ctrl()) {
            if self.sessions.get(idx).is_some_and(|s| s.kind == Kind::Hid) && !self.hid.loaded {
                refresh_hid(&mut self.hid);
            }
            let wake = self.wake.clone();
            let hid_devices = self.hid.devices.clone();
            if let Some(session) = self.sessions.get_mut(idx) {
                if session.is_open() {
                    session.close();
                } else {
                    match session.kind {
                        Kind::Com => session.open_com(&wake),
                        Kind::Hid => match hid_devices
                            .iter()
                            .find(|d| d.path_key == session.hid.device_path)
                        {
                            Some(entry) => session.open_hid(entry, &wake),
                            None => {
                                let message = "请选择 HID 设备".to_string();
                                session.last_error = Some(message.clone());
                                session.toast = Some(message.clone());
                                session.status = Status::Error(message.clone());
                                session.push_note(message, EntryKind::Error);
                            }
                        },
                    }
                }
            }
        }
        if ui.shortcut_pressed(Shortcut::new('t').ctrl()) {
            self.send_collapsed = !self.send_collapsed;
        }
        if ui.shortcut_pressed(Shortcut::new('q').alt()) {
            self.fullscreen = !self.fullscreen;
            ui.set_fullscreen(self.fullscreen);
        }
        if ui.shortcut_pressed(Shortcut::new('w').alt()) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.auto_scroll = !session.auto_scroll;
            }
        }
        // 鼠标悬停在日志区时 Ctrl+A 全选日志行（不影响输入框内的全选）
        if ui.shortcut_pressed(Shortcut::command('a')) {
            if let Some(session) = self.sessions.get_mut(idx) {
                if session.log_hovered {
                    session.select_all_log();
                }
            }
        }
        if ui.shortcut_pressed(Shortcut::new('e').alt()) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.toggle_hex_text();
            }
        }
        if ui.shortcut_pressed(Shortcut::new('d').alt()) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.toggle_timestamp();
            }
        }
        if ui.shortcut_pressed(Shortcut::new(Key::F2)) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.format_json();
            }
        }
        if ui.shortcut_pressed(Shortcut::new(Key::F3)) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.merge_lines();
            }
        }
    }

    fn commands_dialog_ui(&mut self, ui: &mut Ui<'_>) {
        let mut save = false;
        ui.dialog("commands").title("编辑快捷命令").children(|ui| {
            ui.text("点击快捷命令按钮会把内容填入发送框并发送（受当前 HEX 发送 / 行尾设置影响）")
                .text_sm()
                .muted();
            let mut remove: Option<usize> = None;
            for index in 0..self.commands.len() {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text_input(&mut self.commands[index].0)
                        .w(96)
                        .placeholder("名称");
                    ui.text_input(&mut self.commands[index].1)
                        .w(260)
                        .mono()
                        .placeholder("发送内容");
                    if ui.button("删除").small().clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                self.commands.remove(index);
            }
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("+ 添加命令").small().clicked() {
                    self.commands
                        .push((format!("命令{}", self.commands.len() + 1), String::new()));
                }
                ui.spacer();
                if ui.button("关闭").clicked() {
                    ui.close_dialog("commands");
                }
                if ui.button("保存").primary().clicked() {
                    save = true;
                    ui.close_dialog("commands");
                }
            });
        });
        if save {
            let _ = save_commands(&self.commands);
        }
    }

    fn session_ui(&mut self, ui: &mut Ui<'_>, idx: usize) {
        let ports = &mut self.ports;
        let hid = &mut self.hid;
        let wake = &self.wake;
        let pending_save = &mut self.pending_save;
        let share = &mut self.share;
        let history = &mut self.send_history;
        let upload_url = &mut self.upload_url;
        let commands = &self.commands;
        let send_collapsed = &mut self.send_collapsed;
        let session = &mut self.sessions[idx];
        let theme = ui.theme();

        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text(&session.title).font_semibold().text_size(16.0);
            let (status_text, status_color) = match &session.status {
                Status::Closed => ("未连接".to_string(), theme.danger),
                Status::Open(_) => ("已连接".to_string(), theme.success),
                Status::Error(message) => (format!("错误: {message}"), theme.danger),
            };
            ui.text(status_text)
                .text_sm()
                .text_color(status_color)
                .truncate();
            ui.spacer();
            ui.text(format!("RX {}  TX {}", session.rx_bytes, session.tx_bytes))
                .mono()
                .text_sm()
                .muted();
        });
        connection_ui(ui, session, ports, hid, wake);
        // 日志 / 可视化视图切换标签（图表独占主内容区，显示面积更大）
        let previous_viz = session.viz;
        let viz_tabs = [
            (VizMode::Off, "日志"),
            (VizMode::Curve, "曲线绘图器"),
            (VizMode::Values, "数值显示"),
            (VizMode::Spectrum, "频谱图"),
            (VizMode::Image, "图像调试"),
        ];
        if ui
            .tabs(&mut session.viz, &viz_tabs)
            .line()
            .changed()
            && session.viz != previous_viz
        {
            match session.viz {
                VizMode::Curve | VizMode::Values | VizMode::Spectrum => {
                    session.apply_wave_rule();
                }
                VizMode::Image => session.clear_image(),
                VizMode::Off => {}
            }
        }
        match session.viz {
            VizMode::Off => log_ui(ui, session),
            VizMode::Curve => curve_ui(ui, session),
            VizMode::Values => values_ui(ui, session),
            VizMode::Spectrum => spectrum_ui(ui, session),
            VizMode::Image => image_ui(ui, session),
        }
        receive_toolbar_ui(ui, session, pending_save, share, upload_url);
        if session.protocol == Protocol::Custom {
            custom_ui(ui, session);
        }
        if *send_collapsed {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text("发送栏已收起（Ctrl+T 展开）").text_sm().muted();
                ui.spacer();
                if ui.button("展开发送栏").small().clicked() {
                    *send_collapsed = false;
                }
            });
        } else {
            send_ui(ui, session, history, commands);
            if session.protocol == Protocol::ModbusRtu {
                modbus_ui(ui, session);
            }
        }
    }

    fn settings_ui(&mut self, ui: &mut Ui<'_>) {
        let mut save = false;
        let danger = ui.theme().danger;
        ui.dialog("settings").title("设置").children(|ui| {
            ui.text("外观").text_sm().muted();
            let themes = [(0u8, "深色"), (1, "浅色"), (2, "跟随系统")];
            if ui
                .select(&mut self.appearance_choice, &themes)
                .w(120)
                .changed()
            {
                ui.set_appearance(appearance_from_choice(self.appearance_choice));
                // 立即刷新原生标题栏并持久化，避免需要切到后台再恢复才生效/重启丢失
                let dark = target_dark(self.appearance_choice);
                self.titlebar_dark = Some(dark);
                apply_windows_titlebar(ui, dark);
                self.persist_config();
            }
            ui.text("时间戳格式").text_sm().muted();
            let mut preset = TIME_FORMAT_PRESETS
                .iter()
                .position(|(_, format)| *format == self.time_format)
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
                    self.time_format = (*format).to_string();
                    self.persist_config();
                }
            }
            let response = ui
                .text_input(&mut self.time_format)
                .mono()
                .w_fill()
                .placeholder(DEFAULT_TIME_FORMAT)
                .response();
            if response.submitted() || response.lost_focus() {
                self.time_format = self.time_format.trim().to_string();
                if is_valid_time_format(&self.time_format) {
                    self.persist_config();
                }
            }
            if is_valid_time_format(&self.time_format) {
                ui.text(format!(
                    "示例: {}",
                    format_timestamp(Local::now().timestamp_millis(), &self.time_format)
                ))
                .text_sm()
                .muted();
            } else {
                ui.text("格式无效：请使用 chrono 时间格式，如 %Y-%m-%d %H:%M:%S%.3f")
                    .text_sm()
                    .text_color(danger);
            }
            ui.separator();
            ui.text("上传接口").text_sm().muted();
            let submitted = ui
                .text_input(&mut self.upload_url)
                .mono()
                .w_fill()
                .placeholder("https://example.com/api/upload（留空则使用局域网链接）")
                .autofocus()
                .submitted();
            if submitted {
                save = true;
                ui.close_dialog("settings");
            }
            ui.text(
                "配置接口后，“一键上传”会用 POST multipart/form-data 上传当前日志（字段名 file，文件名 serial_log.txt）；留空则生成局域网链接。",
            )
            .text_sm()
            .muted();
            ui.separator();
            ui.text(format!(
                "发送历史：{} 条（所有会话共享，已保存到本地）",
                self.send_history.entries().len()
            ))
            .text_sm()
            .muted();
            if ui.button("清空发送历史").small().clicked() {
                self.send_history.clear();
            }
            ui.text(format!("数据目录: {}", crate::storage::data_dir().display()))
                .text_sm()
                .muted();
            ui.separator();
            ui.text("快捷键").text_sm().muted();
            for line in [
                "Ctrl+Q 打开/关闭当前串口    Ctrl+T 收起/展开发送栏",
                "Alt+Q 全屏    Alt+W 滚屏/固定",
                "Alt+E HEX↔文本    Alt+D 时间戳↔时间",
                "F2 格式化 JSON    F3 合并为一行    Ctrl+A 全选日志  Ctrl+C 复制选中日志",
            ] {
                ui.text(line).text_sm().muted();
            }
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
        });
        if save {
            self.upload_url = self.upload_url.trim().to_string();
            self.persist_config();
        }
    }
}

impl cpui::App for App {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        // 每帧按配置强制同步外观（含窗口标题栏明暗），避免启动时被系统主题覆盖
        ui.set_appearance(appearance_from_choice(self.appearance_choice));
        let dark = target_dark(self.appearance_choice);
        if self.titlebar_dark != Some(dark) {
            self.titlebar_dark = Some(dark);
            apply_windows_titlebar(ui, dark);
        }
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(ui.waker());
        }
        if !self.ports_loaded {
            self.refresh_ports();
        }
        self.pump_all();
        let time_format = self.effective_time_format();
        for session in &mut self.sessions {
            if session.time_format != time_format {
                session.time_format = time_format.clone();
                session.rebuild_rows();
            }
        }
        self.handle_shortcuts(ui);

        // 保存日志对话框返回
        let save_path = ui
            .file_dialog_result("save_log")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = save_path {
            if let Some(id) = self.pending_save.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    match session.save_log(&path) {
                        Ok(count) => {
                            session.push_note(
                                format!("日志已保存: {}（{count} 行）", path.display()),
                                EntryKind::Note,
                            );
                            session.toast = Some(format!("日志已保存（{count} 行）"));
                        }
                        Err(e) => {
                            let message = format!("保存日志失败: {e}");
                            session.push_note(message.clone(), EntryKind::Error);
                            session.toast = Some(message);
                        }
                    }
                }
            }
        }

        ui.row()
            .w_fill()
            .h_fill()
            .px(10.0)
            .pt(14.0)
            .pb(10.0)
            .gap(8.0)
            .children(|ui| {
                self.sidebar_ui(ui);
                ui.column()
                    .w_fill()
                    .h_fill()
                    .gap(6.0)
                    .children(|ui| {
                        let idx = self.active_index();
                        if idx < self.sessions.len() {
                            self.session_ui(ui, idx);
                        }
                    });
            });

        // 日志框选后按 Ctrl+C 复制（鼠标悬停在日志区时生效，避免抢占输入框的复制）
        if ui.shortcut_pressed(cpui::Shortcut::command('c')) {
            let idx = self.active_index();
            if let Some(session) = self.sessions.get_mut(idx) {
                let count = session.selected_log_count();
                if session.log_hovered && count > 0 {
                    let text = session.copy_selected_text();
                    if !text.is_empty() {
                        ui.copy_text(text.as_str());
                        session.toast = Some(format!("已复制 {count} 行"));
                    }
                }
            }
        }

        self.settings_ui(ui);
        self.commands_dialog_ui(ui);

        // 一次性提示（包含本帧交互与后台事件触发的提示）
        let toasts: Vec<String> = self
            .sessions
            .iter_mut()
            .filter_map(|s| s.toast.take())
            .collect();
        for message in toasts {
            ui.toast(message);
        }

        // 自动发送定时（所有会话，不限于当前标签页）
        let mut next_delay: Option<Duration> = None;
        let mut sent_now = false;
        for session in &mut self.sessions {
            if let Some((delay, sent)) = session.loop_send_tick() {
                sent_now |= sent;
                next_delay = Some(match next_delay {
                    Some(current) => current.min(delay),
                    None => delay,
                });
            }
        }
        if sent_now {
            ui.request_repaint();
        }
        if let Some(delay) = next_delay {
            ui.request_repaint_after(delay);
        }
    }
}

fn refresh_hid(hid: &mut HidPanel) {
    hid.loaded = true;
    match list_hid_devices() {
        Ok(devices) => {
            hid.devices = devices;
            hid.error = None;
        }
        Err(e) => {
            hid.devices.clear();
            hid.error = Some(e);
        }
    }
}

fn filtered_hid_indices(hid: &HidPanel) -> Vec<usize> {
    let vid = parse_hex_u16(&hid.vid_filter);
    let pid = parse_hex_u16(&hid.pid_filter);
    if (!hid.vid_filter.trim().is_empty() && vid.is_none())
        || (!hid.pid_filter.trim().is_empty() && pid.is_none())
    {
        return Vec::new();
    }
    hid.devices
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            (hid.show_all || !d.system)
                && vid.is_none_or(|v| d.info.vendor_id() == v)
                && pid.is_none_or(|p| d.info.product_id() == p)
        })
        .map(|(i, _)| i)
        .collect()
}

fn connection_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    ports: &mut Vec<PortEntry>,
    hid: &mut HidPanel,
    wake: &WakeSlot,
) {
    let open = session.is_open();
    let previous_kind = session.kind;
    ui.column().w_fill().gap(6.0).children(|ui| {
        ui.row()
            .w_fill()
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                let changed = ui.segmented(&mut session.kind).children(|group| {
                    group.item(Kind::Com, "COM 串口");
                    group.item(Kind::Hid, "USB HID");
                });
                if changed && open {
                    session.kind = previous_kind;
                }
                match session.kind {
                    Kind::Com => com_controls(ui, session, ports, open, wake),
                    Kind::Hid => hid_controls(ui, session, hid, open, wake),
                }
            });
        if session.kind == Kind::Hid {
            hid_extra_controls(ui, session);
        }
    });
}

fn com_controls(
    ui: &mut Ui<'_>,
    session: &mut Session,
    ports: &mut Vec<PortEntry>,
    open: bool,
    wake: &WakeSlot,
) {
    let danger = ui.theme().danger;
    ui.text("串口").text_sm().muted();
    if ports.is_empty() {
        ui.text("未发现串口").text_sm().text_color(danger);
    } else {
        let options: Vec<(usize, String)> = ports
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.label.clone()))
            .collect();
        let mut selected = ports
            .iter()
            .position(|p| p.name == session.com.port_name)
            .unwrap_or(usize::MAX);
        if selected == usize::MAX {
            selected = 0;
            session.com.port_name = ports[0].name.clone();
        }
        if ui
            .select(&mut selected, &options)
            .disabled(open)
            .w(210)
            .changed()
        {
            if let Some(entry) = ports.get(selected) {
                session.com.port_name = entry.name.clone();
            }
        }
    }
    if ui.button("刷新").small().clicked() {
        *ports = list_ports();
    }

    ui.number_input(&mut session.com.baud, 1..=4_000_000)
        .w(86)
        .disabled(open)
        .tooltip("波特率");
    const PRESETS: [u32; 7] = [9600, 19200, 38400, 57600, 115200, 230400, 921600];
    let mut preset_idx: i32 = PRESETS
        .iter()
        .position(|b| *b == session.com.baud)
        .map(|i| i as i32 + 1)
        .unwrap_or(0);
    let preset_opts: Vec<(i32, String)> = std::iter::once((0, "常用波特率".to_string()))
        .chain(
            PRESETS
                .iter()
                .enumerate()
                .map(|(i, b)| (i as i32 + 1, b.to_string())),
        )
        .collect();
    if ui
        .select(&mut preset_idx, &preset_opts)
        .disabled(open)
        .w(100)
        .changed()
        && preset_idx > 0
    {
        session.com.baud = PRESETS[(preset_idx - 1) as usize];
    }

    let data_bits_opts = [(5u8, "5"), (6, "6"), (7, "7"), (8, "8")];
    ui.select(&mut session.com.data_bits, &data_bits_opts)
        .disabled(open)
        .w(56)
        .tooltip("数据位");
    let parity_opts = [
        (ParityKind::None, "无校验"),
        (ParityKind::Odd, "奇校验"),
        (ParityKind::Even, "偶校验"),
    ];
    ui.select(&mut session.com.parity, &parity_opts)
        .disabled(open)
        .w(100)
        .tooltip("校验位");
    let stop_opts = [(StopBitsKind::One, "1 停止位"), (StopBitsKind::Two, "2 停止位")];
    ui.select(&mut session.com.stop_bits, &stop_opts)
        .disabled(open)
        .w(110)
        .tooltip("停止位");
    let flow_opts = [
        (FlowKind::None, "无流控"),
        (FlowKind::RtsCts, "RTS/CTS"),
        (FlowKind::XonXoff, "XON/XOFF"),
    ];
    ui.select(&mut session.com.flow, &flow_opts)
        .disabled(open)
        .w(104)
        .tooltip("流控");

    if ui.switch(&mut session.com.dtr, "DTR").changed() {
        let value = session.com.dtr;
        if session.is_open() {
            session.set_dtr(value);
        }
    }
    if ui.switch(&mut session.com.rts, "RTS").changed() {
        let value = session.com.rts;
        if session.is_open() {
            session.set_rts(value);
        }
    }

    let button = ui
        .button(if open { "关闭" } else { "打开" })
        .when(open, |b| b.danger())
        .when(!open, |b| b.primary());
    if button.clicked() {
        if open {
            session.close();
        } else {
            session.open_com(wake);
        }
    }
}

fn hid_controls(
    ui: &mut Ui<'_>,
    session: &mut Session,
    hid: &mut HidPanel,
    open: bool,
    wake: &WakeSlot,
) {
    if !hid.loaded {
        refresh_hid(hid);
    }
    let danger = ui.theme().danger;
    ui.text("VID").text_sm().muted();
    ui.text_input(&mut hid.vid_filter)
        .placeholder("1234")
        .w(78)
        .mono()
        .clearable()
        .disabled(open);
    ui.text("PID").text_sm().muted();
    ui.text_input(&mut hid.pid_filter)
        .placeholder("5678")
        .w(78)
        .mono()
        .clearable()
        .disabled(open);
    ui.switch(&mut hid.show_all, "显示系统设备").disabled(open);
    if ui.button("刷新").small().disabled(open).clicked() {
        refresh_hid(hid);
    }

    if let Some(err) = &hid.error {
        ui.text(err).text_sm().text_color(danger);
    }
    let indices = filtered_hid_indices(hid);
    if indices.is_empty() {
        ui.text("未发现匹配的 HID 设备").text_sm().muted();
    } else {
        let options: Vec<(usize, String)> = indices
            .iter()
            .map(|&i| (i, hid.devices[i].label.clone()))
            .collect();
        let mut selected = indices
            .iter()
            .copied()
            .find(|&i| hid.devices[i].path_key == session.hid.device_path)
            .unwrap_or(usize::MAX);
        if selected == usize::MAX {
            selected = indices[0];
            session.hid.device_path = hid.devices[selected].path_key.clone();
            session.hid_info = None;
        }
        if ui.select(&mut selected, &options).disabled(open).w(360).changed() {
            if let Some(entry) = hid.devices.get(selected) {
                if entry.path_key != session.hid.device_path {
                    session.hid.device_path = entry.path_key.clone();
                    session.hid_info = None;
                }
            }
        }
    }

    let button = ui
        .button(if open { "关闭" } else { "打开" })
        .when(open, |b| b.danger())
        .when(!open, |b| b.primary());
    if button.clicked() {
        if open {
            session.close();
        } else {
            let entry = hid
                .devices
                .iter()
                .find(|d| d.path_key == session.hid.device_path)
                .cloned();
            match entry {
                Some(entry) => session.open_hid(&entry, wake),
                None => {
                    let message = "请选择 HID 设备".to_string();
                    session.last_error = Some(message.clone());
                    session.toast = Some(message.clone());
                    session.status = Status::Error(message.clone());
                    session.push_note(message, EntryKind::Error);
                }
            }
        }
    }
}

fn hid_extra_controls(ui: &mut Ui<'_>, session: &mut Session) {
    let open = session.is_open();
    let mut display_dirty = false;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            match session.hid_info.clone() {
                Some(info) => {
                    if info.numbered {
                        let mut ids = info.output_ids();
                        for id in info.input_ids() {
                            if !ids.contains(&id) {
                                ids.push(id);
                            }
                        }
                        ids.sort_unstable();
                        ui.text("报告 ID").text_sm().muted();
                        if ids.is_empty() {
                            ui.text("无").text_sm().muted();
                        } else {
                            if !ids.contains(&session.hid.report_id) {
                                session.hid.report_id = ids[0];
                            }
                            let options: Vec<(u8, String)> = ids
                                .iter()
                                .map(|&id| (id, format!("报告 ID {id}")))
                                .collect();
                            ui.select(&mut session.hid.report_id, &options)
                                .w(128)
                                .disabled(open);
                        }
                    } else {
                        ui.text("报告 ID：无编号（0）").text_sm().muted();
                        session.hid.report_id = 0;
                    }
                    ui.text(format!("报告布局: {}", info.summary()))
                        .text_sm()
                        .muted();
                }
                None => {
                    ui.text("报告 ID").text_sm().muted();
                    ui.number_input(&mut session.hid.report_id, 0..=255)
                        .w(68)
                        .disabled(open)
                        .tooltip("输出报告首字节（默认 1）；设备无编号报告时填 0");
                }
            }
            if ui
                .switch(&mut session.hid.trim_padding, "裁剪尾部填充")
                .tooltip("HID ASCII 显示：遇到 0x00 截断并去掉尾部 0xFF；HEX 保留原始长度")
                .changed()
            {
                display_dirty = true;
            }
        });
    if display_dirty {
        session.rebuild_rows();
        if session.numeric_viz() {
            session.rebuild_wave_from_log();
        }
    }
}

fn receive_toolbar_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    pending_save: &mut Option<usize>,
    share: &mut Option<LogShare>,
    upload_url: &mut String,
) {
    let mut display_dirty = false;
    let mut encoding_changed = false;
    let previous_protocol = session.protocol;
    ui.row()
        .w_fill()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            if ui.segmented(&mut session.show_hex).children(|group| {
                group.item(false, "ASCII");
                group.item(true, "HEX");
            }) {
                display_dirty = true;
            }
            let encoding_opts = [(EncodingKind::Utf8, "UTF-8"), (EncodingKind::Gbk, "GBK")];
            if ui
                .select(&mut session.encoding, &encoding_opts)
                .w(92)
                .disabled(session.show_hex)
                .tooltip("ASCII 显示与文本发送编码")
                .changed()
            {
                display_dirty = true;
                encoding_changed = true;
            }
            if ui.checkbox(&mut session.show_time, "时间戳").changed() {
                display_dirty = true;
            }
            if ui.checkbox(&mut session.show_tx, "显示发送").changed() {
                display_dirty = true;
            }
            ui.checkbox(&mut session.auto_scroll, "自动滚动")
                .tooltip("自动滚屏；关闭则固定在当前位置（Alt+W 切换）");
            ui.vertical_separator();
            if ui.button("清空").small().tooltip("清空当前日志").clicked() {
                session.clear_log();
            }
            let selected_count = session.selected_log_count();
            if ui
                .button("复制")
                .small()
                .disabled(selected_count == 0)
                .tooltip("复制框选的日志行（鼠标悬停在日志区时 Ctrl+A 全选、Ctrl+C 复制）")
                .clicked()
            {
                let text = session.copy_selected_text();
                if !text.is_empty() {
                    ui.copy_text(text.as_str());
                    session.toast = Some(format!("已复制 {selected_count} 行"));
                }
            }
            if ui
                .button("保存")
                .small()
                .tooltip("保存当前日志到文件")
                .clicked()
            {
                *pending_save = Some(session.id);
                ui.show_file_dialog(
                    "save_log",
                    FileDialog::save_file()
                        .filter("文本日志", &["txt", "log"])
                        .file_name("serial_log.txt"),
                );
            }
            if ui
                .button("上传")
                .small()
                .tooltip("上传当前日志：配置了上传接口则 POST 到该接口，否则生成局域网链接（在“设置”中配置接口）")
                .clicked()
            {
                upload_log(ui, session, share, upload_url);
            }
            ui.vertical_separator();
            let protocol_opts = [
                (Protocol::Raw, "原始数据"),
                (Protocol::ModbusRtu, "Modbus RTU"),
                (Protocol::Custom, "自定义解析"),
            ];
            if ui
                .select(&mut session.protocol, &protocol_opts)
                .w(140)
                .tooltip("接收数据解析协议")
                .changed()
                && session.protocol != previous_protocol
            {
                session.reset_protocol();
                if session.numeric_viz() {
                    session.rebuild_wave_from_log();
                }
            }
        });
    if encoding_changed {
        session.clear_custom_buffer();
    }
    if display_dirty {
        session.rebuild_rows();
        if session.numeric_viz() {
            session.rebuild_wave_from_log();
        }
    }
}

fn custom_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let mut separator_changed = false;
    let mut apply = false;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text("自定义解析").text_sm().muted();
            ui.text("帧分隔符").text_sm().muted();
            if ui
                .text_input(&mut session.custom.frame_sep)
                .mono()
                .w(70)
                .placeholder("\\n")
                .tooltip("帧分隔符，支持 \\n \\r \\t \\0 \\xNN 转义；留空表示每次接收为一段")
                .changed()
            {
                separator_changed = true;
            }
            ui.text("关键字").text_sm().muted();
            ui.text_input(&mut session.custom.keywords)
                .w(180)
                .placeholder("过滤/高亮，逗号分隔")
                .clearable();
            ui.text("波形字段").text_sm().muted();
            ui.text_input(&mut session.custom.plot_field)
                .w(96)
                .placeholder("首个数值")
                .clearable();
            if ui.button("应用规则").small().clicked() {
                apply = true;
            }
            if let Some(err) = &session.custom_rules_error {
                ui.text(err).text_sm().text_color(theme.danger);
            }
        });

    let mut remove: Option<usize> = None;
    for index in 0..session.custom.rules.len() {
        ui.row()
            .w_fill()
            .gap(6.0)
            .items_center()
            .children(|ui| {
                ui.text("字段名").text_sm().muted();
                ui.text_input(&mut session.custom.rules[index].name)
                    .w(96)
                    .placeholder("名称");
                ui.text("正则").text_sm().muted();
                let submitted = ui
                    .text_input(&mut session.custom.rules[index].pattern)
                    .mono()
                    .w(360)
                    .placeholder("正则表达式，取第 1 个捕获组或整个匹配")
                    .submitted();
                if ui.button("删除").small().clicked() {
                    remove = Some(index);
                }
                if submitted {
                    apply = true;
                }
            });
    }
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            if ui.button("+ 添加规则").small().clicked() {
                session.custom.rules.push(CustomRule {
                    name: format!("字段{}", session.custom.rules.len() + 1),
                    pattern: String::new(),
                });
            }
            ui.text("按分隔符切帧后逐条应用字段正则；关键字非空时只显示命中帧并高亮")
                .text_sm()
                .muted();
        });
    if let Some(index) = remove {
        if index < session.custom.rules.len() {
            session.custom.rules.remove(index);
            apply = true;
        }
    }
    if separator_changed {
        session.clear_custom_buffer();
    }
    if apply {
        session.apply_custom_rules();
    }
}

fn upload_log(
    ui: &mut Ui<'_>,
    session: &mut Session,
    share: &mut Option<LogShare>,
    upload_url: &mut String,
) {
    let text = session.export_log_text();
    if text.trim().is_empty() {
        session.toast = Some("日志为空，无法上传".to_string());
        return;
    }
    let endpoint = upload_url.trim().to_string();
    if !endpoint.is_empty() {
        *upload_url = endpoint.clone();
        match crate::upload::post_file(
            &endpoint,
            "serial_log.txt",
            text.as_bytes(),
            "text/plain; charset=utf-8",
        ) {
            Ok(body) => {
                let body = body.trim().to_string();
                let summary = if body.is_empty() {
                    "(空响应)".to_string()
                } else {
                    body.chars().take(300).collect::<String>()
                };
                let copied = if body.is_empty() {
                    endpoint.clone()
                } else {
                    body.clone()
                };
                ui.copy_text(copied.as_str());
                session.push_note(
                    format!("日志已上传到 {endpoint}，响应: {summary}（已复制到剪贴板）"),
                    EntryKind::Note,
                );
                session.toast = Some("日志已上传到接口，响应已复制到剪贴板".to_string());
            }
            Err(e) => {
                session.last_error = Some(e.clone());
                session.toast = Some(e.clone());
                session.push_note(e, EntryKind::Error);
            }
        }
        return;
    }
    if share.is_none() {
        match LogShare::start() {
            Ok(server) => *share = Some(server),
            Err(e) => {
                session.last_error = Some(e.clone());
                session.toast = Some(e.clone());
                session.push_note(e, EntryKind::Error);
                return;
            }
        }
    }
    if let Some(server) = share.as_ref() {
        let url = server.publish(text);
        ui.copy_text(url.as_str());
        session.push_note(
            format!("日志已上传，链接已复制到剪贴板: {url}（同一局域网内其他电脑用浏览器打开）"),
            EntryKind::Note,
        );
        session.toast = Some("日志已上传，链接已复制到剪贴板".to_string());
    }
}

fn log_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    if session.rows.is_empty() {
        session.log_hovered = false;
        session.log_selecting = false;
        ui.column()
            .w_fill()
            .h_fill()
            .bordered()
            .rounded_md()
            .center()
            .children(|ui| {
                ui.text("暂无数据，打开设备后接收/发送内容会显示在这里").muted();
            });
        return;
    }

    // 行级框选：按下某行作为锚点，拖动经过的行更新终点；Shift+点击可扩展
    let selection_range = session.selected_log_range();
    let anchor_before = session.log_sel_anchor;
    let pressed = ui.input().pressed;
    let released = ui.input().released;
    let shift = ui.input().shift;
    let mut pressed_row: Option<u64> = None;
    let mut hovered_row: Option<u64> = None;

    let rows = &session.rows;
    let auto_scroll = session.auto_scroll;
    let selected_bg = selection_background(&theme);
    let mut list = ui
        .list(rows.len())
        .estimated_row_height(22.0)
        .h_fill()
        .bordered()
        .rounded_md();
    if auto_scroll {
        list = list.stick_to_end();
    }
    let list_response = list.row_key(|row| rows[row].id).show(|ui, row| {
        let entry = &rows[row];
        let selected = selection_range.is_some_and(|(lo, hi)| entry.id >= lo && entry.id <= hi);
        let color = if entry.highlight {
            theme.warning
        } else if matches!(entry.kind, EntryKind::Rx | EntryKind::Tx) && looks_like_json(&entry.text)
        {
            theme.success
        } else {
            match entry.kind {
                EntryKind::Rx => theme.foreground,
                EntryKind::Tx => theme.accent,
                EntryKind::Note => theme.muted_foreground,
                EntryKind::Error => theme.danger,
            }
        };
        let (_, response) = ui
            .row()
            .w_fill()
            .gap(8.0)
            .items_start()
            .px(6.0)
            .when(selected, |row| {
                row.bg(selected_bg).border(1, theme.accent).rounded_sm()
            })
            .children_with_response(|ui| {
                let number_color = if selected {
                    theme.accent
                } else {
                    theme.muted_foreground
                };
                ui.text(format!("{}", row + 1))
                    .mono()
                    .text_sm()
                    .text_color(number_color)
                    .w(28.0);
                ui.text(&entry.text)
                    .mono()
                    .text_sm()
                    .text_color(color)
                    .w_fill();
            });
        if response.hovered() {
            hovered_row = Some(entry.id);
            if pressed {
                pressed_row = Some(entry.id);
            }
        }
    });

    // 鼠标只要在日志内容区域（含行下方空白区域）就允许 Ctrl+A / Ctrl+C
    let pointer_inside_list = ui
        .input()
        .pointer
        .is_some_and(|(x, y)| list_response.rect().contains(x, y));
    session.log_hovered = hovered_row.is_some() || pointer_inside_list;
    if let Some(id) = pressed_row {
        if shift && anchor_before.is_some() {
            session.log_sel_end = Some(id);
        } else {
            session.log_sel_anchor = Some(id);
            session.log_sel_end = Some(id);
        }
        session.log_selecting = true;
    }
    if session.log_selecting {
        if let Some(id) = hovered_row {
            session.log_sel_end = Some(id);
        }
        if released {
            session.log_selecting = false;
        }
    }
}

/// 判断日志内容是否像 JSON（去掉前缀后以 { 或 [ 开头且含双引号），用于高亮成绿色。
fn looks_like_json(text: &str) -> bool {
    let body = text
        .split_once("  ")
        .map(|(_, rest)| rest)
        .unwrap_or(text)
        .trim_start();
    (body.starts_with('{') || body.starts_with('[')) && body.contains('"')
}

fn curve_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text("曲线绘图器").text_sm().muted();
            if session.protocol == Protocol::Custom {
                let field = if session.custom.plot_field.trim().is_empty() {
                    "首个数值字段".to_string()
                } else {
                    session.custom.plot_field.trim().to_string()
                };
                ui.text(format!("取自自定义解析字段: {field}"))
                    .text_sm()
                    .muted();
            } else {
                let presets = [
                    (0u8, "所有数值"),
                    (1, "电压 (V 后缀)"),
                    (2, "电压 (关键字)"),
                    (3, "自定义正则"),
                ];
                if ui
                    .select(&mut session.wave_preset, &presets)
                    .w(150)
                    .tooltip("从接收日志文本中提取数值的规则")
                    .changed()
                {
                    let preset = session.wave_preset;
                    session.set_wave_preset(preset);
                }
                if session.wave_preset == 3 {
                    let submitted = ui
                        .text_input(&mut session.wave_pattern)
                        .mono()
                        .w(230)
                        .placeholder("正则表达式，取第 1 个捕获组")
                        .submitted();
                    let apply = ui.button("应用").small().clicked();
                    if submitted || apply {
                        session.apply_wave_rule();
                    }
                }
                if let Some(err) = &session.wave_rule_error {
                    ui.text(err).text_sm().text_color(theme.danger);
                }
            }
            if ui.button("清空").small().clicked() {
                session.clear_numeric_data();
            }
            if let Some((min, max)) = session.wave.range() {
                ui.text(format!(
                    "样本 {}  最新 {}  最小 {}  最大 {}",
                    session.wave.len(),
                    fmt_number(session.wave.last().unwrap_or(0.0)),
                    fmt_number(min),
                    fmt_number(max)
                ))
                .text_sm()
                .mono();
            } else {
                ui.text("等待数值样本…").text_sm().muted();
            }
        });

    let wave = &session.wave;

    ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
        let (w, h) = p.size();
        let theme = *p.theme();
        p.rect(Rect::new(0.0, 0.0, w, h), theme.surface);
        if w <= 2.0 || h <= 2.0 {
            return;
        }
        for i in 1..4 {
            let y = h * i as f32 / 4.0;
            p.line((0.0, y), (w, y), 1.0, theme.border);
        }
        let samples = wave.samples();
        if samples.len() < 2 {
            return;
        }
        let Some((mut min, mut max)) = wave.range() else {
            return;
        };
        if (max - min).abs() < f32::EPSILON {
            min -= 1.0;
            max += 1.0;
        }
        let padding = (max - min) * 0.1;
        let (lo, hi) = (min - padding, max + padding);
        let top = 8.0;
        let plot_h = (h - 16.0).max(1.0);
        let step_x = w / (samples.len() - 1) as f32;
        let y_of = |value: f32| top + (1.0 - (value - lo) / (hi - lo)) * plot_h;
        let mut previous: Option<(f32, f32)> = None;
        for (index, &value) in samples.iter().enumerate() {
            let point = (index as f32 * step_x, y_of(value));
            if let Some(from) = previous {
                p.line(from, point, 1.5, theme.accent);
            }
            previous = Some(point);
        }
        let font = Font::ui(11.0);
        p.text(font, (8.0, 4.0), format!("{:.3}", hi), theme.muted_foreground);
        p.text(font, (8.0, h - 16.0), format!("{:.3}", lo), theme.muted_foreground);
    });
}

fn values_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let mut cards: Vec<(String, String)> = Vec::new();
    let from_custom = session.protocol == Protocol::Custom && !session.custom_last_fields.is_empty();
    if from_custom {
        cards = session.custom_last_fields.clone();
    } else if let Some((min, max)) = session.wave.range() {
        cards.push((
            "最新值".to_string(),
            fmt_number(session.wave.last().unwrap_or(0.0)),
        ));
        cards.push(("最小值".to_string(), fmt_number(min)));
        cards.push(("最大值".to_string(), fmt_number(max)));
        cards.push(("样本数".to_string(), session.wave.len().to_string()));
    }
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text("数值显示").text_sm().muted();
            if ui.button("清空").small().clicked() {
                session.clear_numeric_data();
            }
            if from_custom {
                ui.text("来自自定义解析字段").text_sm().muted();
            } else {
                ui.text("取波形数值样本（按当前协议/规则提取）")
                    .text_sm()
                    .muted();
            }
        });
    if cards.is_empty() {
        ui.column()
            .w_fill()
            .h_fill()
            .center()
            .bordered()
            .rounded_md()
            .children(|ui| {
                ui.text("等待数值…").muted();
            });
        return;
    }
    ui.row()
        .w_fill()
        .gap(8.0)
        .flex_wrap()
        .items_start()
        .children(|ui| {
            for (name, value) in &cards {
                ui.column()
                    .min_w(130.0)
                    .p(10.0)
                    .gap(2.0)
                    .bg_surface()
                    .bordered()
                    .rounded_md()
                    .children(|ui| {
                        ui.text(name).text_sm().muted();
                        ui.text(value)
                            .text_size(22.0)
                            .mono()
                            .text_color(theme.accent);
                    });
            }
        });
}

fn spectrum_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let samples: Vec<f32> = session.wave.samples().iter().copied().collect();
    let (bins, n) = magnitude_spectrum(&samples, 512);
    let mut peak_bin: Option<usize> = None;
    for (index, &magnitude) in bins.iter().enumerate().skip(1) {
        if peak_bin.is_none_or(|best| magnitude > bins[best]) {
            peak_bin = Some(index);
        }
    }
    let sample_rate = session.sample_rate_hz;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text("频谱图").text_sm().muted();
            ui.text("采样率").text_sm().muted();
            ui.number_input(&mut session.sample_rate_hz, 1..=1_000_000)
                .w(86)
                .tooltip("用于把频点换算成频率（Hz）");
            ui.text("Hz").text_sm().muted();
            if ui.button("清空").small().clicked() {
                session.wave.clear();
            }
            if bins.len() < 2 {
                ui.text("需要至少 4 个数值样本").text_sm().muted();
            } else if let Some(bin) = peak_bin {
                let hz = bin as f32 * sample_rate as f32 / n as f32;
                ui.text(format!(
                    "峰值 {:.1} Hz（频点 {}，N={}，样本 {}）",
                    hz,
                    bin,
                    n,
                    samples.len()
                ))
                .text_sm()
                .mono();
            }
        });

    ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
        let (w, h) = p.size();
        let theme = *p.theme();
        p.rect(Rect::new(0.0, 0.0, w, h), theme.surface);
        if w <= 2.0 || h <= 2.0 || bins.len() < 2 {
            return;
        }
        for i in 1..4 {
            let y = h * i as f32 / 4.0;
            p.line((0.0, y), (w, y), 1.0, theme.border);
        }
        let max_mag = bins.iter().skip(1).copied().fold(0.0f32, f32::max);
        if max_mag <= 0.0 {
            p.text(Font::ui(12.0), (10.0, 10.0), "无信号", theme.muted_foreground);
            return;
        }
        let count = bins.len() - 1;
        let step_x = w / count.max(1) as f32;
        let mut previous: Option<(f32, f32)> = None;
        for index in 1..bins.len() {
            let x = (index - 1) as f32 * step_x + step_x * 0.5;
            let value = (bins[index] / max_mag).clamp(0.0, 1.0);
            let y = h - 8.0 - value * (h - 24.0);
            if let Some(from) = previous {
                p.line(from, (x, y), 1.5, theme.accent);
            }
            previous = Some((x, y));
        }
        let font = Font::ui(11.0);
        p.text(font, (8.0, h - 16.0), "0 Hz", theme.muted_foreground);
        p.text(
            font,
            ((w - 80.0).max(0.0), h - 16.0),
            format!("{:.1} Hz", sample_rate as f32 / 2.0),
            theme.muted_foreground,
        );
    });
}

fn image_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let mut config_changed = false;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text("图像调试").text_sm().muted();
            ui.text("宽").text_sm().muted();
            if ui
                .number_input(&mut session.image.width, 1..=1024)
                .w(70)
                .no_steppers()
                .changed()
            {
                config_changed = true;
            }
            ui.text("高").text_sm().muted();
            if ui
                .number_input(&mut session.image.height, 1..=1024)
                .w(70)
                .no_steppers()
                .changed()
            {
                config_changed = true;
            }
            let formats = [
                (ImageFormat::Gray8, "灰度 8bit"),
                (ImageFormat::Rgb565, "RGB565"),
                (ImageFormat::Rgb888, "RGB888"),
            ];
            if ui
                .select(&mut session.image.format, &formats)
                .w(112)
                .tooltip("原始像素格式")
                .changed()
            {
                config_changed = true;
            }
            if ui.button("清空").small().clicked() {
                session.clear_image();
            }
            let frame_size = session.image.frame_size();
            let has_frame = frame_size > 0 && session.image_frame.len() >= frame_size;
            ui.text(format!(
                "帧大小 {} B；已缓存 {} B；{}",
                frame_size,
                session.image_buf_len(),
                if has_frame { "已显示一帧" } else { "等待完整帧" }
            ))
            .text_sm()
            .muted();
        });
    if config_changed {
        session.clear_image();
    }

    let frame = &session.image_frame;
    let image = session.image.clone();
    let frame_size = image.frame_size();
    ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
        let (w, h) = p.size();
        let theme = *p.theme();
        p.rect(Rect::new(0.0, 0.0, w, h), theme.surface);
        if w <= 2.0
            || h <= 2.0
            || frame_size == 0
            || frame.len() < frame_size
            || image.width == 0
            || image.height == 0
        {
            p.text(
                Font::ui(12.0),
                (10.0, 10.0),
                "等待图像数据（按 宽 × 高 × 每像素字节数 接收原始帧）",
                theme.muted_foreground,
            );
            return;
        }
        let width = image.width as usize;
        let height = image.height as usize;
        let scale = (w / width as f32).min(h / height as f32).max(0.01);
        let display_w = width as f32 * scale;
        let display_h = height as f32 * scale;
        let offset_x = (w - display_w) / 2.0;
        let offset_y = (h - display_h) / 2.0;
        // 大图按步长抽样绘制，避免每帧提交过多矩形
        let stride = (((width * height) as f32 / 20_000.0).sqrt().ceil().max(1.0)) as usize;
        let cell = scale * stride as f32;
        let mut y = 0usize;
        while y < height {
            let mut x = 0usize;
            while x < width {
                let pixel = y * width + x;
                if let Some((r, g, b)) = image_pixel_rgb(frame, image.format, pixel) {
                    let color =
                        cpui::Color::hex(((r as u32) << 16) | ((g as u32) << 8) | b as u32);
                    p.rect(
                        Rect::new(
                            offset_x + x as f32 * scale,
                            offset_y + y as f32 * scale,
                            cell,
                            cell,
                        ),
                        color,
                    );
                }
                x += stride;
            }
            y += stride;
        }
    });
}

fn send_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    history: &mut SendHistory,
    commands: &[(String, String)],
) {
    let open = session.is_open();
    let theme = ui.theme();
    ui.column()
        .w_fill()
        .bg_surface()
        .bordered()
        .rounded_md()
        .p(6.0)
        .gap(6.0)
        .children(|ui| {
            // 快捷命令 + 文本工具合并成一行
            ui.row()
                .w_fill()
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    ui.text("快捷").text_sm().muted();
                    for (name, payload) in commands {
                        if ui
                            .button(name.as_str())
                            .small()
                            .tooltip(payload.as_str())
                            .clicked()
                        {
                            session.send_text = payload.clone();
                            if session.send_current() {
                                let text = session.send_text.clone();
                                history.record(&text);
                                session.history_index = 0;
                            }
                        }
                    }
                    if ui
                        .button("编辑")
                        .small()
                        .tooltip("编辑快捷命令列表")
                        .clicked()
                    {
                        ui.open_dialog("commands");
                    }
                    ui.vertical_separator();
                    ui.text("工具").text_sm().muted();
                    if ui.button("HEX↔文本").small().tooltip("Alt+E：十六进制与文本互转").clicked() {
                        session.toggle_hex_text();
                    }
                    if ui
                        .button("时间戳")
                        .small()
                        .tooltip("Alt+D：Unix 时间戳↔本地时间")
                        .clicked()
                    {
                        session.toggle_timestamp();
                    }
                    if ui
                        .button("JSON")
                        .small()
                        .tooltip("F2：格式化发送框中的 JSON")
                        .clicked()
                    {
                        session.format_json();
                    }
                    if ui
                        .button("合并行")
                        .small()
                        .tooltip("F3：把发送框内容合并为一行")
                        .clicked()
                    {
                        session.merge_lines();
                    }
                });
            ui.row()
                .w_fill()
                .gap(8.0)
                .items_center()
                .children(|ui| {
                    let submitted = ui
                        .text_input(&mut session.send_text)
                        .placeholder("输入发送内容，Enter 发送")
                        .mono()
                        .w_fill()
                        .submitted();
                    let clicked = ui.button("发送").primary().disabled(!open).clicked();
                    if (clicked || submitted) && session.send_current() {
                        let text = session.send_text.clone();
                        history.record(&text);
                        session.history_index = 0;
                    }
                });
            ui.row()
                .w_fill()
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    ui.checkbox(&mut session.send_hex, "HEX 发送");
                    let endings = [
                        (LineEnding::None, "无行尾"),
                        (LineEnding::CrLf, "\\r\\n"),
                        (LineEnding::Lf, "\\n"),
                        (LineEnding::Cr, "\\r"),
                    ];
                    ui.select(&mut session.line_ending, &endings)
                        .w(100)
                        .tooltip("发送时追加的行尾");

                    let entries = history.entries();
                    let mut options: Vec<(usize, String)> = Vec::with_capacity(entries.len() + 1);
                    options.push((0, "历史记录".to_string()));
                    for (index, item) in entries.iter().enumerate() {
                        let mut label = item.replace(['\r', '\n'], " ");
                        if label.chars().count() > 48 {
                            label = label.chars().take(45).collect::<String>() + "…";
                        }
                        options.push((index + 1, label));
                    }
                    let mut selected = session.history_index.min(options.len() - 1);
                    if ui
                        .select(&mut selected, &options)
                        .w(160)
                        .tooltip("所有会话共享，已保存到本地")
                        .changed()
                    {
                        if selected > 0 {
                            if let Some(text) = entries.get(selected - 1) {
                                session.send_text = text.clone();
                            }
                        }
                        session.history_index = selected;
                    }

                    ui.vertical_separator();
                    // 循环发送：独立功能，单行时重复当前内容，多行批量时逐条轮发
                    if ui
                        .checkbox(&mut session.loop_send, "循环发送")
                        .tooltip(if session.batch_mode {
                            "按设定间隔在批量文本的各行之间循环发送"
                        } else {
                            "按设定间隔重复发送上方单行内容"
                        })
                        .changed()
                    {
                        session.reset_auto_timer();
                        session.batch_index = 0;
                    }
                    if ui
                        .number_input(&mut session.auto_interval_ms, 10..=600_000)
                        .step(10)
                        .w(78)
                        .tooltip("循环发送间隔（毫秒）")
                        .changed()
                    {
                        session.reset_auto_timer();
                    }
                    ui.text("ms").text_sm().muted();

                    ui.vertical_separator();
                    // 多行批量：独立功能，控制批量文本框与一次性批量发送
                    if ui.checkbox(&mut session.batch_mode, "多行批量").changed() {
                        session.reset_auto_timer();
                        session.batch_index = 0;
                    }

                    if let Some(err) = &session.send_error {
                        ui.text(err).text_sm().text_color(theme.danger);
                    }
                });
            if session.batch_mode {
                ui.column().w_fill().gap(6.0).children(|ui| {
                    ui.textarea(&mut session.batch_text)
                        .mono()
                        .h(76.0)
                        .w_fill()
                        .placeholder("每行一条命令，空行忽略；HEX 模式下每行按十六进制解析");
                    let line_count = session.batch_lines().len();
                    ui.row()
                        .w_fill()
                        .gap(8.0)
                        .items_center()
                        .flex_wrap()
                        .children(|ui| {
                            if ui
                                .button("批量发送")
                                .primary()
                                .disabled(!open || line_count == 0)
                                .clicked()
                            {
                                match session.send_batch() {
                                    Ok(count) => {
                                        for line in session.batch_lines() {
                                            history.record(&line);
                                        }
                                        session.history_index = 0;
                                        session.toast = Some(format!("已批量发送 {count} 条"));
                                    }
                                    Err(e) => {
                                        session.last_error = Some(e.clone());
                                        session.send_error = Some(e.clone());
                                        session.toast = Some(e);
                                    }
                                }
                            }
                            ui.text(format!(
                                "共 {line_count} 条；点“批量发送”一次发完；开启“循环发送”后按间隔逐条轮发"
                            ))
                            .text_sm()
                            .muted();
                        });
                });
            }
        });
}

fn modbus_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let fc = session.modbus_build.fc;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text("Modbus 组帧").text_sm().muted();
            ui.text("从机").text_sm().muted();
            ui.number_input(&mut session.modbus_build.addr, 1..=247)
                .w(56)
                .no_steppers();
            let fc_opts = [
                (3u8, "03 读保持寄存器"),
                (4, "04 读输入寄存器"),
                (6, "06 写单个寄存器"),
                (0x10, "10 写多个寄存器"),
            ];
            ui.select(&mut session.modbus_build.fc, &fc_opts).w(185);
            ui.text("起始").text_sm().muted();
            ui.number_input(&mut session.modbus_build.start, 0..=65535)
                .w(78)
                .no_steppers();
            match fc {
                6 => {
                    ui.text("写入值").text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 0..=65535)
                        .w(78)
                        .no_steppers();
                }
                0x10 => {
                    ui.text_input(&mut session.modbus_build.values_text)
                        .placeholder("写入值，逗号分隔，如 0x0001, 2")
                        .w(200)
                        .mono();
                }
                _ => {
                    ui.text("数量").text_sm().muted();
                    ui.number_input(&mut session.modbus_build.quantity, 1..=125)
                        .w(64)
                        .no_steppers();
                }
            }
            if ui.button("生成并填入").small().clicked() {
                match session.modbus_build.build() {
                    Ok(bytes) => {
                        session.send_text = format_hex_inline(&bytes);
                        session.send_hex = true;
                        session.send_error = None;
                        session.modbus_build.error = None;
                    }
                    Err(e) => session.modbus_build.error = Some(e),
                }
            }
            if let Some(err) = &session.modbus_build.error {
                ui.text(err).text_sm().text_color(theme.danger);
            }
        });
}

fn fmt_number(value: f32) -> String {
    if value == 0.0 {
        "0".to_string()
    } else if value.abs() >= 1e-4 && value.abs() < 1e9 {
        let text = format!("{value:.3}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        format!("{value:.3e}")
    }
}
