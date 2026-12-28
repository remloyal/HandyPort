//! 应用界面：会话标签栏、连接栏、接收/波形区、发送区与多会话管理。

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cpui::{Appearance, Bitmap, FileDialog, IconName, Key, KeyCode, Shortcut, Ui};

use crate::session::{
    DEFAULT_TIME_FORMAT, EntryKind, FrameMode, Kind, Protocol, Session, Status, VizMode,
    is_valid_time_format,
};
use crate::i18n::{self, Language, tr};
use crate::share::LogShare;
use crate::shortcuts::{
    KeyBinding, ShortcutAction, ShortcutConfig, load_shortcuts, save_shortcuts,
};
use crate::storage::{
    AppState, Config, ConfigBundle, ConfigTemplate, QuickCommand, SendHistory, SendTemplate,
    load_commands, load_config_templates, load_send_templates, load_state, save_commands,
    save_state,
};
use crate::transport::{HidEntry, PortEntry, WakeSlot, list_ports};
use crate::ui::connection::{connection_ui, refresh_hid};
use crate::ui::auto_reply::auto_reply_dialog_ui;
use crate::ui::config_templates::config_templates_dialog_ui;
use crate::ui::highlight::highlight_dialog_ui;
use crate::ui::history::history_dialog_ui;
use crate::ui::modbus_slave::modbus_slave_dialog_ui;
use crate::ui::modbus_table::modbus_table_dialog_ui;
use crate::ui::rename::rename_session_dialog_ui;
use crate::ui::script::script_dialog_ui;
use crate::ui::send_templates::send_templates_dialog_ui;
use crate::ui::settings::settings_ui;
use crate::ui::log::{log_toolbar_ui, log_ui, upload_log};
use crate::ui::log_history::log_history_dialog_ui;
use crate::ui::palette::{PaletteAction, command_palette_ui};
use crate::ui::selection_background;
use crate::ui::send::{custom_ui, modbus_ui, send_ui};
use crate::ui::viz::{curve_ui, image_ui, spectrum_ui, values_ui};

static APP_ICON: OnceLock<Bitmap> = OnceLock::new();
static TITLEBAR_ICON: OnceLock<Bitmap> = OnceLock::new();

/// 应用图标：嵌入的 512px PNG，用于窗口/任务栏图标。
pub(crate) fn app_icon() -> &'static Bitmap {
    APP_ICON.get_or_init(|| {
        Bitmap::from_png(include_bytes!("../assets/icon.png"))
            .expect("embedded app icon is a valid PNG")
    })
}

/// 标题栏 20px 图标：使用放大核心细节的小尺寸版本。
fn titlebar_icon() -> &'static Bitmap {
    TITLEBAR_ICON.get_or_init(|| {
        Bitmap::from_png(include_bytes!("../assets/icon-small.png"))
            .expect("embedded titlebar icon is a valid PNG")
    })
}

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
    pending_export_html: Option<usize>,
    pending_export_log_csv: Option<usize>,
    pending_export_range_text: Option<(usize, Option<i64>, Option<i64>)>,
    pending_export_range_csv: Option<(usize, Option<i64>, Option<i64>)>,
    range_start: String,
    range_end: String,
    log_history_refresh: bool,
    pending_send_file: Option<usize>,
    pending_export_csv: Option<usize>,
    pending_export_curve_svg: Option<usize>,
    pending_export_spectrum: Option<usize>,
    pending_export_spectrum_svg: Option<usize>,
    pending_export_image: Option<usize>,
    pending_export_image_png: Option<usize>,
    pending_export_image_original: Option<usize>,
    pending_import: Option<usize>,
    pub(crate) pending_export_config: bool,
    pub(crate) pending_import_config: bool,
    rename_target: Option<usize>,
    rename_text: String,
    duplicate_requested: Option<usize>,
    share: Option<LogShare>,
    pub(crate) send_history: SendHistory,
    pub(crate) history_search: String,
    config_templates: Vec<ConfigTemplate>,
    config_template_name: String,
    config_template_selected: Option<usize>,
    config_template_edit_commands: String,
    config_template_tab: u8,
    config_template_dirty: bool,
    send_templates: Vec<SendTemplate>,
    send_template_selected: Option<usize>,
    send_template_dirty: bool,
    pub(crate) upload_url: String,
    palette_query: String,
    pub(crate) appearance_choice: u8,
    pub(crate) theme_accent: String,
    pub(crate) theme_accent_hex: String,
    pub(crate) always_on_top: bool,
    pub(crate) language: String,
    pub(crate) settings_tab: u8,
    pub(crate) time_format: String,
    commands: Vec<QuickCommand>,
    send_collapsed: bool,
    pub(crate) shortcuts: ShortcutConfig,
    pub(crate) shortcut_capture: Option<ShortcutAction>,
    fullscreen: bool,
    titlebar_close_hovered: bool,
    topmost_applied: Option<bool>,
    persist_snapshot: String,
    persist_dirty: Option<Instant>,
    next_port_scan: Option<Instant>,
    next_hid_scan: Option<Instant>,
}

pub(crate) fn appearance_from_choice(choice: u8) -> Appearance {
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
pub(crate) const ACCENT_PRESETS: [(&str, u32); 9] = [
    ("default", 0),
    ("blue", 0x3b82f6),
    ("green", 0x16a34a),
    ("purple", 0x7c3aed),
    ("orange", 0xf97316),
    ("cyan", 0x0891b2),
    ("rose", 0xe11d48),
    ("indigo", 0x4f46e5),
    ("custom", 0),
];

pub(crate) fn accent_label(key: &str) -> &'static str {
    match key {
        "blue" => tr("蓝色", "Blue"),
        "green" => tr("绿色", "Green"),
        "purple" => tr("紫色", "Purple"),
        "orange" => tr("橙色", "Orange"),
        "cyan" => tr("青色", "Cyan"),
        "rose" => tr("玫红", "Rose"),
        "indigo" => tr("靛蓝", "Indigo"),
        "custom" => tr("自定义", "Custom"),
        _ => tr("默认", "Default"),
    }
}

/// 解析 "#RRGGBB" 或 "RRGGBB" 颜色。
pub(crate) fn parse_hex_color(text: &str) -> Option<cpui::Color> {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(cpui::Color::hex)
}

/// cpui 颜色转小写 "#rrggbb"。
pub(crate) fn color_to_hex(color: cpui::Color) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        byte(color.r),
        byte(color.g),
        byte(color.b)
    )
}

/// 协议面板标题旁的当前配置简述。
fn protocol_summary(session: &Session) -> String {
    match session.protocol {
        Protocol::ModbusRtu => {
            let build = &session.modbus_build;
            format!(
                "FC {:02X} · {} {} · {} {} · {} {} · {} {}",
                build.fc,
                tr("从机", "Slave"),
                build.addr,
                tr("起始", "Start"),
                build.start,
                tr("数量", "Count"),
                build.quantity,
                tr("循环", "Loop"),
                if session.modbus_poll {
                    tr("开", "On")
                } else {
                    tr("关", "Off")
                }
            )
        }
        Protocol::Custom => {
            let custom = &session.custom;
            let frame = match custom.frame_mode {
                FrameMode::Separator => format!(
                    "{} {}",
                    tr("分隔符", "Delimiter"),
                    if custom.frame_sep.is_empty() {
                        tr("空", "empty")
                    } else {
                        custom.frame_sep.as_str()
                    }
                ),
                FrameMode::HeaderFooter => tr("帧头帧尾", "Header/Footer").to_string(),
                FrameMode::LengthField => tr("长度字段", "Length Field").to_string(),
                FrameMode::FixedLength => {
                    format!("{} {} B", tr("固定长度", "Fixed Length"), custom.fixed_length)
                }
            };
            format!(
                "{} · {} {} · {} {}",
                frame,
                tr("规则", "Rules"),
                custom.rules.len(),
                tr("校验", "Checksum"),
                if custom.checksum_enabled {
                    tr("开", "On")
                } else {
                    tr("关", "Off")
                }
            )
        }
        Protocol::Raw => String::new(),
    }
}

fn styled_theme(dark: bool, accent: &str, accent_hex: &str) -> cpui::Theme {
    let mut theme = if dark {
        cpui::Theme::dark()
    } else {
        cpui::Theme::light()
    };
    let accent = if accent == "custom" {
        // 自定义颜色无效时回退到默认蓝色
        Some(parse_hex_color(accent_hex).unwrap_or_else(|| cpui::Color::hex(0x3b82f6)))
    } else {
        ACCENT_PRESETS
            .iter()
            .find(|(key, hex)| *key == accent && *hex != 0)
            .map(|(_, hex)| cpui::Color::hex(*hex))
    };
    if let Some(accent) = accent {
        theme = theme.with_accent(accent);
        // 用强调色轻微染背景/表面/边框，让整体配色在浅色和深色下都更明显
        let dark = theme.is_dark();
        theme.background = theme
            .background
            .mix(accent, if dark { 0.10 } else { 0.07 });
        theme.surface = theme.surface.mix(accent, if dark { 0.12 } else { 0.09 });
        theme.muted = theme.muted.mix(accent, if dark { 0.18 } else { 0.14 });
        theme.secondary = theme
            .secondary
            .mix(accent, if dark { 0.15 } else { 0.12 });
        theme.border = theme.border.mix(accent, if dark { 0.28 } else { 0.24 });
        theme.border_strong = theme
            .border_strong
            .mix(accent, if dark { 0.38 } else { 0.34 });
        theme.selection = accent.alpha(if dark { 0.38 } else { 0.30 });
        theme.ring = accent.alpha(0.35);
    }
    theme
}

pub(crate) fn target_dark(choice: u8) -> bool {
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

#[cfg(target_os = "macos")]
fn system_prefers_dark() -> bool {
    static DARK: OnceLock<bool> = OnceLock::new();
    *DARK.get_or_init(|| {
        std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
            .map(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .trim()
                    .eq_ignore_ascii_case("Dark")
            })
            .unwrap_or(false)
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_prefers_dark() -> bool {
    false
}

impl Default for App {
    fn default() -> Self {
        let config = Config::load();
        let appearance_choice = match config.appearance.as_str() {
            "light" => 1,
            "system" => 2,
            _ => 0,
        };
        let time_format = if is_valid_time_format(&config.timestamp_format) {
            config.timestamp_format.trim().to_string()
        } else {
            DEFAULT_TIME_FORMAT.to_string()
        };
        let language = if config.language == "en" { "en" } else { "zh" }.to_string();
        i18n::set_language(if language == "en" { Language::En } else { Language::Zh });
        let mut app = Self {
            sessions: Vec::new(),
            active: 1,
            next_seq: 1,
            ports: Vec::new(),
            ports_loaded: false,
            hid: HidPanel::default(),
            wake: Arc::new(Mutex::new(None)),
            pending_save: None,
            pending_export_html: None,
            pending_export_log_csv: None,
            pending_export_range_text: None,
            pending_export_range_csv: None,
            range_start: String::new(),
            range_end: String::new(),
            log_history_refresh: false,
            pending_send_file: None,
            pending_export_csv: None,
            pending_export_curve_svg: None,
            pending_export_spectrum: None,
            pending_export_spectrum_svg: None,
            pending_export_image: None,
            pending_export_image_png: None,
            pending_export_image_original: None,
            pending_import: None,
            pending_export_config: false,
            pending_import_config: false,
            rename_target: None,
            rename_text: String::new(),
            duplicate_requested: None,
            share: None,
            send_history: SendHistory::load(),
            history_search: String::new(),
            config_templates: load_config_templates(),
            config_template_name: String::new(),
            config_template_selected: None,
            config_template_edit_commands: String::new(),
            config_template_tab: 0,
            config_template_dirty: false,
            send_templates: load_send_templates(),
            send_template_selected: None,
            send_template_dirty: false,
            upload_url: config.upload_url,
            palette_query: String::new(),
            appearance_choice,
            theme_accent: config.theme_accent,
            theme_accent_hex: config.theme_accent_hex,
            always_on_top: config.always_on_top,
            language,
            settings_tab: 0,
            time_format,
            commands: load_commands(),
            send_collapsed: false,
            shortcuts: load_shortcuts(),
            shortcut_capture: None,
            fullscreen: false,
            titlebar_close_hovered: false,
            topmost_applied: None,
            persist_snapshot: String::new(),
            persist_dirty: None,
            next_port_scan: None,
            next_hid_scan: None,
        };
        if let Some(state) = load_state() {
            let count = state.sessions.len();
            for (index, saved) in state.sessions.iter().enumerate() {
                let mut session = Session::new(index + 1, saved.title.clone());
                session.time_format = app.time_format.clone();
                session.apply_state(saved);
                app.sessions.push(session);
            }
            app.next_seq = count + 1;
            let active_index = state.active_index.min(count.saturating_sub(1));
            app.active = app.sessions[active_index].id;
        } else {
            let mut first = Session::new(1, tr("会话 1", "Session 1").to_string());
            first.time_format = app.time_format.clone();
            app.sessions.push(first);
            app.next_seq = 2;
            app.active = 1;
        }
        app.persist_snapshot = app.state_snapshot();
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
        let mut session = Session::new(id, format!("{} {id}", tr("会话", "Session")));
        session.time_format = self.effective_time_format();
        self.sessions.push(session);
        self.active = id;
    }

    fn app_state(&self) -> AppState {
        AppState {
            sessions: self.sessions.iter().map(Session::to_state).collect(),
            active_index: self.active_index(),
        }
    }

    fn state_snapshot(&self) -> String {
        serde_json::to_string(&self.app_state()).unwrap_or_default()
    }

    fn flush_state(&mut self) {
        let _ = save_state(&self.app_state());
        self.persist_snapshot = self.state_snapshot();
        self.persist_dirty = None;
    }

    fn effective_time_format(&self) -> String {
        if is_valid_time_format(&self.time_format) {
            self.time_format.trim().to_string()
        } else {
            DEFAULT_TIME_FORMAT.to_string()
        }
    }

    fn current_config(&self) -> Config {
        Config {
            upload_url: self.upload_url.trim().to_string(),
            appearance: appearance_name(self.appearance_choice).to_string(),
            timestamp_format: self.effective_time_format(),
            theme_accent: self.theme_accent.clone(),
            theme_accent_hex: self.theme_accent_hex.clone(),
            always_on_top: self.always_on_top,
            language: self.language.clone(),
        }
    }

    pub(crate) fn persist_config(&self) {
        let _ = self.current_config().save();
    }

    fn close_session(&mut self, id: usize) {
        let Some(pos) = self.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        self.sessions[pos].close();
        if self.sessions.len() == 1 {
            let new_id = self.next_seq;
            self.next_seq += 1;
            self.sessions[0] = Session::new(new_id, format!("{} {new_id}", tr("会话", "Session")));
            self.active = new_id;
        } else {
            self.sessions.remove(pos);
            if self.active == id {
                let next = pos.min(self.sessions.len() - 1);
                self.active = self.sessions[next].id;
            }
        }
    }

    fn duplicate_session(&mut self, id: usize) {
        let Some(pos) = self.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        // 复制当前配置（不含日志和连接状态）
        let state = self.sessions[pos].to_state();
        let new_id = self.next_seq;
        self.next_seq += 1;
        let mut session = Session::new(new_id, state.title.clone());
        session.time_format = self.effective_time_format();
        session.apply_state(&state);
        session.title = format!("{} {}", state.title, tr("副本", "Copy"));
        session.custom_title = true;
        self.sessions.push(session);
        self.active = new_id;
    }

    fn sidebar_ui(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let selected_bg = selection_background(&theme);
        ui.column()
            .w(220.0)
            .h_fill()
            .bg_surface()
            .bordered()
            .rounded_md()
            .p(8.0)
            .gap(6.0)
            .children(|ui| {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text(format!("{} ({})", tr("会话", "Sessions"), self.sessions.len()))
                        .text_sm()
                        .muted();
                    ui.spacer();
                    if ui.button("+").small().tooltip(tr("新建会话", "New session")).clicked() {
                        self.add_session();
                    }
                });
                ui.separator();
                let mut switch_to: Option<usize> = None;
                let mut close_id: Option<usize> = None;
                let mut rename_id: Option<usize> = None;
                let mut duplicate_id: Option<usize> = None;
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
                                if active {
                                    let more = ui
                                        .button("⋯")
                                        .small()
                                        .ghost()
                                        .tooltip(tr("重命名 / 复制会话", "Rename / duplicate session"))
                                        .response();
                                    let _ = ui.popover(&more).children(|ui| {
                                        if ui
                                            .menu_item(tr("重命名会话", "Rename Session"))
                                            .clicked()
                                        {
                                            rename_id = Some(id);
                                        }
                                        if ui
                                            .menu_item(tr("复制当前会话", "Duplicate Session"))
                                            .clicked()
                                        {
                                            duplicate_id = Some(id);
                                        }
                                    });
                                }
                                if ui
                                    .button("×")
                                    .small()
                                    .ghost()
                                    .tooltip(tr("关闭会话", "Close session"))
                                    .clicked()
                                {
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
                if let Some(id) = rename_id {
                    if let Some(session) = self.sessions.iter().find(|s| s.id == id) {
                        self.rename_target = Some(id);
                        self.rename_text = session.title.clone();
                    }
                    ui.open_dialog("rename_session");
                }
                if let Some(id) = duplicate_id {
                    self.duplicate_requested = Some(id);
                }
                ui.separator();
                ui.row().w_fill().gap(6.0).children(|ui| {
                    let topmost = self.always_on_top;
                    if ui
                        .button(if topmost {
                            tr("取消置顶", "Unpin")
                        } else {
                            tr("置顶", "Pin")
                        })
                        .small()
                        .w_fill()
                        .when(topmost, |button| button.primary())
                        .tooltip(tr(
                            "Alt+T：窗口始终保持在最前",
                            "Alt+T: keep window always on top",
                        ))
                        .clicked()
                    {
                        self.always_on_top = !self.always_on_top;
                        self.persist_config();
                    }
                    if ui
                        .button(tr("模板", "Templates"))
                        .small()
                        .w_fill()
                        .tooltip(tr(
                            "保存/应用会话配置模板",
                            "Save/apply session config templates",
                        ))
                        .clicked()
                    {
                        ui.open_dialog("config_templates");
                    }
                    if ui
                        .button(tr("设置", "Settings"))
                        .small()
                        .w_fill()
                        .clicked()
                    {
                        ui.open_dialog("settings");
                    }
                });
            });
    }

    /// 打开/关闭当前会话连接（串口、网络或 HID）。
    fn toggle_connection(&mut self) {
        let idx = self.active_index();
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
                    Kind::Net => session.open_net(&wake),
                    Kind::Hid => match hid_devices
                        .iter()
                        .find(|d| d.path_key == session.hid.device_path)
                    {
                        Some(entry) => session.open_hid(entry, &wake),
                        None => {
                            let message =
                                tr("请选择 HID 设备", "Please select a HID device").to_string();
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

    /// 执行命令面板选中的动作。
    fn apply_palette_action(&mut self, ui: &mut Ui<'_>, action: PaletteAction) {
        use PaletteAction::*;
        let idx = self.active_index();
        match action {
            NewSession => self.add_session(),
            DuplicateSession => {
                if let Some(session) = self.sessions.get(idx) {
                    self.duplicate_requested = Some(session.id);
                }
            }
            RenameSession => {
                if let Some(session) = self.sessions.get(idx) {
                    self.rename_target = Some(session.id);
                    self.rename_text = session.title.clone();
                }
                ui.open_dialog("rename_session");
            }
            ToggleConnection => self.toggle_connection(),
            ClearLog => {
                if let Some(session) = self.sessions.get_mut(idx) {
                    session.clear_log();
                }
            }
            TogglePause => {
                if let Some(session) = self.sessions.get_mut(idx) {
                    session.paused = !session.paused;
                }
            }
            OpenSaveLog => {
                if let Some(session) = self.sessions.get(idx) {
                    self.pending_save = Some(session.id);
                    ui.show_file_dialog(
                        "save_log",
                        FileDialog::save_file()
                            .filter(tr("文本日志", "Text logs"), &["txt", "log"])
                            .file_name("serial_log.txt"),
                    );
                }
            }
            OpenExportHtml => {
                if let Some(session) = self.sessions.get(idx) {
                    self.pending_export_html = Some(session.id);
                    ui.show_file_dialog(
                        "export_html",
                        FileDialog::save_file()
                            .filter(tr("HTML 网页", "HTML pages"), &["html", "htm"])
                            .file_name("serial_log.html"),
                    );
                }
            }
            OpenExportLogCsv => {
                if let Some(session) = self.sessions.get(idx) {
                    self.pending_export_log_csv = Some(session.id);
                    ui.show_file_dialog(
                        "export_log_csv",
                        FileDialog::save_file()
                            .filter(tr("CSV 文件", "CSV files"), &["csv"])
                            .file_name("serial_log.csv"),
                    );
                }
            }
            UploadLog => {
                if let Some(session) = self.sessions.get_mut(idx) {
                    upload_log(ui, session, &mut self.share, &mut self.upload_url);
                }
            }
            OpenSettings => ui.open_dialog("settings"),
            OpenCommands => ui.open_dialog("commands"),
            OpenConfigTemplates => ui.open_dialog("config_templates"),
            OpenSendTemplates => ui.open_dialog("send_templates"),
            OpenHistory => ui.open_dialog("history"),
            OpenAutoReply => ui.open_dialog("auto_reply"),
            OpenScript => ui.open_dialog("script"),
            OpenHighlight => ui.open_dialog("highlight_rules"),
            OpenModbusTable => ui.open_dialog("modbus_table"),
            OpenModbusSlave => ui.open_dialog("modbus_slave"),
            ToggleAlwaysOnTop => {
                self.always_on_top = !self.always_on_top;
                self.persist_config();
            }
            ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                ui.set_fullscreen(self.fullscreen);
            }
            ToggleSendCollapsed => self.send_collapsed = !self.send_collapsed,
            SwitchVizLog
            | SwitchVizCurve
            | SwitchVizValues
            | SwitchVizSpectrum
            | SwitchVizImage => {
                let viz = match action {
                    SwitchVizCurve => VizMode::Curve,
                    SwitchVizValues => VizMode::Values,
                    SwitchVizSpectrum => VizMode::Spectrum,
                    SwitchVizImage => VizMode::Image,
                    _ => VizMode::Off,
                };
                if let Some(session) = self.sessions.get_mut(idx) {
                    session.viz = viz;
                    match viz {
                        VizMode::Curve | VizMode::Values | VizMode::Spectrum => {
                            session.apply_wave_rule()
                        }
                        VizMode::Image => session.clear_image(),
                        VizMode::Off => {}
                    }
                }
            }
            ProtocolRaw | ProtocolModbus | ProtocolCustom => {
                let protocol = match action {
                    ProtocolModbus => Protocol::ModbusRtu,
                    ProtocolCustom => Protocol::Custom,
                    _ => Protocol::Raw,
                };
                if let Some(session) = self.sessions.get_mut(idx) {
                    session.protocol = protocol;
                    session.reset_protocol();
                    if session.numeric_viz() {
                        session.rebuild_wave_from_log();
                    }
                }
            }
        }
    }

    fn shortcut_pressed(&self, ui: &Ui<'_>, action: ShortcutAction) -> bool {
        self.shortcuts
            .get(action)
            .to_shortcut()
            .is_some_and(|shortcut| ui.shortcut_pressed(shortcut))
    }

    fn handle_shortcuts(&mut self, ui: &mut Ui<'_>) {
        let idx = self.active_index();
        // 鼠标悬停在日志区时 Ctrl+A 全选日志行（不影响输入框内的全选）
        if ui.shortcut_pressed(Shortcut::command('a')) {
            if let Some(session) = self.sessions.get_mut(idx) {
                if session.log_hovered {
                    session.select_all_log();
                }
            }
        }
        // 捕获快捷键时不触发任何可自定义动作
        if self.shortcut_capture.is_some() {
            return;
        }
        if self.shortcut_pressed(ui, ShortcutAction::CommandPalette) {
            self.palette_query.clear();
            ui.open_dialog("command_palette");
        }
        if self.shortcut_pressed(ui, ShortcutAction::ToggleConnection) {
            self.toggle_connection();
        }
        if self.shortcut_pressed(ui, ShortcutAction::ToggleSendPanel) {
            self.send_collapsed = !self.send_collapsed;
        }
        if self.shortcut_pressed(ui, ShortcutAction::Fullscreen) {
            self.fullscreen = !self.fullscreen;
            ui.set_fullscreen(self.fullscreen);
        }
        if self.shortcut_pressed(ui, ShortcutAction::AlwaysOnTop) {
            self.always_on_top = !self.always_on_top;
            self.persist_config();
        }
        if self.shortcut_pressed(ui, ShortcutAction::AutoScroll) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.auto_scroll = !session.auto_scroll;
            }
        }
        if self.shortcut_pressed(ui, ShortcutAction::ToggleHexText) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.toggle_hex_text();
            }
        }
        if self.shortcut_pressed(ui, ShortcutAction::ToggleTimestamp) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.toggle_timestamp();
            }
        }
        if self.shortcut_pressed(ui, ShortcutAction::FormatJson) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.format_json();
            }
        }
        if self.shortcut_pressed(ui, ShortcutAction::MergeLines) {
            if let Some(session) = self.sessions.get_mut(idx) {
                session.merge_lines();
            }
        }
    }

    /// 捕获新的快捷键：Esc 取消，无修饰 Backspace/Delete 清除，其余按下的组合键保存。
    fn handle_shortcut_capture(&mut self, ui: &mut Ui<'_>) {
        let Some(action) = self.shortcut_capture else {
            return;
        };
        // 设置窗口已关闭或不在快捷键页时结束捕获
        if !ui.is_dialog_open("settings") || self.settings_tab != 3 {
            self.shortcut_capture = None;
            return;
        }
        // 取走 Esc，避免同时关闭设置对话框
        if ui.take_key(Key::Escape) {
            self.shortcut_capture = None;
            return;
        }
        let shortcuts = ui.input().shortcuts.clone();
        for shortcut in shortcuts {
            let no_mods = !shortcut.mods.ctrl
                && !shortcut.mods.alt
                && !shortcut.mods.shift
                && !shortcut.mods.cmd;
            // 无修饰 Backspace/Delete 清除绑定
            if no_mods
                && matches!(
                    shortcut.key,
                    KeyCode::Named(Key::Backspace) | KeyCode::Named(Key::Delete)
                )
            {
                if let KeyCode::Named(key) = shortcut.key {
                    ui.take_key(key);
                }
                self.shortcuts.set(action, KeyBinding::default());
                let _ = save_shortcuts(&self.shortcuts);
                self.shortcut_capture = None;
                self.toast_shortcut_updated();
                return;
            }
            // 普通字符必须带修饰键，避免把日常输入当作快捷键
            if matches!(shortcut.key, KeyCode::Char(_)) && no_mods {
                continue;
            }
            let Some(binding) = KeyBinding::from_shortcut(shortcut) else {
                continue;
            };
            if let KeyCode::Named(key) = shortcut.key {
                ui.take_key(key);
            }
            self.shortcuts.set(action, binding);
            let _ = save_shortcuts(&self.shortcuts);
            self.shortcut_capture = None;
            self.toast_shortcut_updated();
            return;
        }
    }

    fn toast_shortcut_updated(&mut self) {
        let idx = self.active_index();
        if let Some(session) = self.sessions.get_mut(idx) {
            session.toast = Some(tr("快捷键已更新", "Shortcut updated").to_string());
        }
    }

    fn commands_dialog_ui(&mut self, ui: &mut Ui<'_>) {
        let mut save = false;
        ui.dialog("commands")
            .title(tr("编辑快捷命令", "Edit Quick Commands"))
            .children(|ui| {
            ui.text(tr(
                "点击快捷命令按钮会把内容填入发送框并发送（受当前 HEX 发送 / 行尾设置影响）",
                "Clicking a quick command fills the send box and sends it (subject to current HEX / line ending settings)",
            ))
            .text_sm()
            .muted();
            let mut remove: Option<usize> = None;
            let mut move_up: Option<usize> = None;
            let mut move_down: Option<usize> = None;
            let count = self.commands.len();
            for index in 0..count {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text_input(&mut self.commands[index].group)
                        .w(64)
                        .placeholder(tr("分组", "Group"));
                    ui.text_input(&mut self.commands[index].name)
                        .w(76)
                        .placeholder(tr("名称", "Name"));
                    ui.text_input(&mut self.commands[index].payload)
                        .w_fill()
                        .mono()
                        .placeholder(tr("发送内容", "Payload"));
                    if ui
                        .button("↑")
                        .small()
                        .ghost()
                        .disabled(index == 0)
                        .tooltip(tr("上移", "Move Up"))
                        .clicked()
                    {
                        move_up = Some(index);
                    }
                    if ui
                        .button("↓")
                        .small()
                        .ghost()
                        .disabled(index + 1 >= count)
                        .tooltip(tr("下移", "Move Down"))
                        .clicked()
                    {
                        move_down = Some(index);
                    }
                    if ui.button(tr("删除", "Delete")).small().clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                self.commands.remove(index);
            }
            if let Some(index) = move_up {
                if index > 0 && index < self.commands.len() {
                    self.commands.swap(index, index - 1);
                    save = true;
                }
            }
            if let Some(index) = move_down {
                if index + 1 < self.commands.len() {
                    self.commands.swap(index, index + 1);
                    save = true;
                }
            }
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui
                    .button(tr("+ 添加命令", "+ Add Command"))
                    .small()
                    .clicked()
                {
                    self.commands.push(QuickCommand {
                        group: String::new(),
                        name: format!("{}{}", tr("命令", "Command "), self.commands.len() + 1),
                        payload: String::new(),
                    });
                }
                ui.spacer();
                if ui.button(tr("关闭", "Close")).clicked() {
                    ui.close_dialog("commands");
                }
                if ui.button(tr("保存", "Save")).primary().clicked() {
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
        let pending_export_html = &mut self.pending_export_html;
        let pending_export_log_csv = &mut self.pending_export_log_csv;
        let share = &mut self.share;
        let history = &mut self.send_history;
        let upload_url = &mut self.upload_url;
        let commands = &self.commands;
        let send_collapsed = &mut self.send_collapsed;
        let pending_send_file = &mut self.pending_send_file;
        let pending_export_csv = &mut self.pending_export_csv;
        let pending_export_curve_svg = &mut self.pending_export_curve_svg;
        let pending_export_spectrum = &mut self.pending_export_spectrum;
        let pending_export_spectrum_svg = &mut self.pending_export_spectrum_svg;
        let pending_export_image = &mut self.pending_export_image;
        let pending_export_image_png = &mut self.pending_export_image_png;
        let pending_export_image_original = &mut self.pending_export_image_original;
        let pending_import = &mut self.pending_import;
        let session = &mut self.sessions[idx];

        connection_ui(ui, session, ports, hid, wake);
        // 日志 / 可视化视图切换标签（图表独占主内容区，显示面积更大）
        let previous_viz = session.viz;
        let viz_tabs = [
            (VizMode::Off, tr("日志", "Log")),
            (VizMode::Curve, tr("曲线绘图器", "Curve Plotter")),
            (VizMode::Values, tr("数值显示", "Values")),
            (VizMode::Spectrum, tr("频谱图", "Spectrum")),
            (VizMode::Image, tr("图像调试", "Image Debug")),
        ];
        let previous_protocol = session.protocol;
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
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
            ui.spacer();
            ui.text(tr("协议", "Protocol")).text_sm().muted();
            let protocol_opts = [
                (Protocol::Raw, tr("原始数据", "Raw")),
                (Protocol::ModbusRtu, "Modbus RTU"),
                (Protocol::Custom, tr("自定义解析", "Custom Parse")),
            ];
            if ui
                .select(&mut session.protocol, &protocol_opts)
                .w(140)
                .tooltip(tr("接收数据解析协议", "Protocol for parsing received data"))
                .changed()
                && session.protocol != previous_protocol
            {
                session.reset_protocol();
                if session.numeric_viz() {
                    session.rebuild_wave_from_log();
                }
            }
            if session.protocol != Protocol::Raw {
                let open = session.protocol_panel_open;
                if ui
                    .button(tr("设置", "Settings"))
                    .small()
                    .when(open, |button| button.primary())
                    .when(!open, |button| button.ghost())
                    .tooltip(protocol_summary(session))
                    .clicked()
                {
                    session.protocol_panel_open = !session.protocol_panel_open;
                }
            }
        });
        if session.protocol != Protocol::Raw && session.protocol_panel_open {
            ui.column()
                .w_fill()
                .bg_surface()
                .bordered()
                .rounded_md()
                .p(6.0)
                .gap(4.0)
                .children(|ui| {
                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                        let title = match session.protocol {
                            Protocol::ModbusRtu => tr("Modbus RTU 工具", "Modbus RTU Tools"),
                            Protocol::Custom => tr("自定义解析设置", "Custom Parser Settings"),
                            Protocol::Raw => "",
                        };
                        ui.text(title).text_sm().muted();
                        ui.text(protocol_summary(session))
                            .text_sm()
                            .muted()
                            .w_fill()
                            .truncate();
                        if ui
                            .button(tr("收起", "Collapse"))
                            .small()
                            .clicked()
                        {
                            session.protocol_panel_open = false;
                        }
                    });
                    match session.protocol {
                        Protocol::ModbusRtu => modbus_ui(ui, session),
                        Protocol::Custom => custom_ui(ui, session),
                        Protocol::Raw => {}
                    }
                });
        }
        if session.viz == VizMode::Off {
            log_toolbar_ui(
                ui,
                session,
                pending_save,
                pending_export_html,
                pending_export_log_csv,
                pending_import,
                share,
                upload_url,
            );
        }
        match session.viz {
            VizMode::Off => log_ui(ui, session),
            VizMode::Curve => curve_ui(ui, session, pending_export_csv, pending_export_curve_svg),
            VizMode::Values => values_ui(ui, session),
            VizMode::Spectrum => {
                spectrum_ui(ui, session, pending_export_spectrum, pending_export_spectrum_svg)
            }
            VizMode::Image => image_ui(
                ui,
                session,
                pending_export_image,
                pending_export_image_png,
                pending_export_image_original,
            ),
        }
        if *send_collapsed {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(tr("发送栏已收起（Ctrl+T 展开）", "Send panel collapsed (Ctrl+T to expand)"))
                    .text_sm()
                    .muted();
                ui.spacer();
                if ui
                    .button(tr("展开发送栏", "Expand Send Panel"))
                    .small()
                    .clicked()
                {
                    *send_collapsed = false;
                }
            });
        } else {
            send_ui(ui, session, history, commands, pending_send_file);
        }
    }

    /// 自绘标题栏：左侧应用图标与标题，右侧最小化/最大化/关闭按钮。
    fn titlebar_ui(&mut self, ui: &mut Ui<'_>) {
        ui.row()
            .w_fill()
            .h(36.0)
            .px(10.0)
            .gap(8.0)
            .items_center()
            .bg_surface()
            .drag_window()
            .children(|ui| {
                ui.image(titlebar_icon()).size(20, 20);
                ui.text("HandyPort")
                    .font_semibold()
                    .text_size(13.0);
                ui.spacer();
                if ui
                    .button("")
                    .icon(IconName::Minus)
                    .icon_only()
                    .small()
                    .ghost()
                    .w(36.0)
                    .tooltip(tr("最小化", "Minimize"))
                    .clicked()
                {
                    ui.minimize_window();
                }
                let maximize_icon = if ui.window_maximized() {
                    IconName::WindowRestore
                } else {
                    IconName::WindowMaximize
                };
                if ui
                    .button("")
                    .icon(maximize_icon)
                    .icon_only()
                    .small()
                    .ghost()
                    .w(36.0)
                    .tooltip(tr("最大化/还原", "Maximize/Restore"))
                    .clicked()
                {
                    ui.set_window_maximized(!ui.window_maximized());
                }
                let close = ui
                    .button("")
                    .icon(IconName::Close)
                    .icon_only()
                    .small()
                    .w(36.0)
                    .when(self.titlebar_close_hovered, |button| button.danger())
                    .when(!self.titlebar_close_hovered, |button| button.ghost())
                    .tooltip(tr("关闭", "Close"))
                    .response();
                // 悬停时关闭按钮显示危险色
                self.titlebar_close_hovered = close.hovered();
                if close.clicked() {
                    ui.close_window();
                }
            });
    }
}

impl cpui::App for App {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        // 每帧按配置强制同步外观
        ui.set_themes(
            styled_theme(false, &self.theme_accent, &self.theme_accent_hex),
            styled_theme(true, &self.theme_accent, &self.theme_accent_hex),
        );
        // 跟随系统时按系统个性化设置选择深色/浅色
        let appearance = if self.appearance_choice == 2 {
            if target_dark(2) {
                Appearance::Dark
            } else {
                Appearance::Light
            }
        } else {
            appearance_from_choice(self.appearance_choice)
        };
        ui.set_appearance(appearance);
        // 仅在置顶状态变化时通知 cpui
        if self.topmost_applied != Some(self.always_on_top) {
            self.topmost_applied = Some(self.always_on_top);
            ui.set_always_on_top(self.always_on_top);
        }
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(ui.waker());
        }
        // 设备列表自动刷新：串口 2 秒，HID 5 秒（支持热插拔）
        let scan_now = Instant::now();
        if !self.ports_loaded || self.next_port_scan.is_none_or(|at| scan_now >= at) {
            self.refresh_ports();
            self.next_port_scan = Some(scan_now + Duration::from_secs(2));
        }
        if self.hid.loaded && self.next_hid_scan.is_none_or(|at| scan_now >= at) {
            refresh_hid(&mut self.hid);
            self.next_hid_scan = Some(scan_now + Duration::from_secs(5));
        }
        let mut next_scan = self.next_port_scan;
        if self.hid.loaded {
            if let Some(hid_scan) = self.next_hid_scan {
                next_scan = Some(next_scan.map_or(hid_scan, |port_scan| port_scan.min(hid_scan)));
            }
        }
        if let Some(scan_at) = next_scan {
            ui.request_repaint_after(scan_at.saturating_duration_since(scan_now));
        }
        self.pump_all();
        if self.sessions.iter_mut().any(|s| std::mem::take(&mut s.keyword_alert)) {
            crate::notify::alert(ui);
        }
        let time_format = self.effective_time_format();
        for session in &mut self.sessions {
            if session.time_format != time_format {
                session.time_format = time_format.clone();
                session.rebuild_rows();
            }
        }
        // 断线自动重连
        let now = Instant::now();
        let due: Vec<usize> = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| {
                session.reconnect_at.is_some_and(|at| at <= now) && !session.is_open()
            })
            .map(|(index, _)| index)
            .collect();
        for index in due {
            let wake = self.wake.clone();
            let hid_devices = self.hid.devices.clone();
            if let Some(session) = self.sessions.get_mut(index) {
                session.reconnect_at = None;
                session.push_note(tr("尝试自动重连…", "Reconnecting…"), EntryKind::Note);
                match session.kind {
                    Kind::Com => session.open_com(&wake),
                    Kind::Net => session.open_net(&wake),
                    Kind::Hid => match hid_devices
                        .iter()
                        .find(|d| d.path_key == session.hid.device_path)
                    {
                        Some(entry) => session.open_hid(entry, &wake),
                        None => {
                            session.push_note(
                                tr("自动重连失败：未找到 HID 设备", "Reconnect failed: HID device not found"),
                                EntryKind::Error,
                            );
                        }
                    },
                }
                if !session.is_open() && session.auto_reconnect {
                    session.schedule_reconnect();
                }
            }
        }
        self.handle_shortcuts(ui);
        self.handle_shortcut_capture(ui);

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
                                format!(
                                    "{} {} ({} {})",
                                    tr("日志已保存:", "Log saved:"),
                                    path.display(),
                                    count,
                                    tr("行", "lines")
                                ),
                                EntryKind::Note,
                            );
                            session.toast = Some(format!(
                                "{} ({} {})",
                                tr("日志已保存", "Log saved"),
                                count,
                                tr("行", "lines")
                            ));
                        }
                        Err(e) => {
                            let message = format!("{}: {e}", tr("保存日志失败", "Failed to save log"));
                            session.push_note(message.clone(), EntryKind::Error);
                            session.toast = Some(message);
                        }
                    }
                }
            }
        }

        // 导出 HTML 日志对话框返回
        let html_path = ui
            .file_dialog_result("export_html")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = html_path {
            if let Some(id) = self.pending_export_html.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    match session.save_log_html(&path) {
                        Ok(count) => {
                            session.push_note(
                                format!(
                                    "{} {} ({} {})",
                                    tr("日志已导出 HTML:", "Log exported as HTML:"),
                                    path.display(),
                                    count,
                                    tr("行", "lines")
                                ),
                                EntryKind::Note,
                            );
                            session.toast = Some(format!(
                                "{} ({} {})",
                                tr("HTML 日志已导出", "HTML log exported"),
                                count,
                                tr("行", "lines")
                            ));
                        }
                        Err(e) => {
                            let message =
                                format!("{}: {e}", tr("导出 HTML 日志失败", "Failed to export HTML log"));
                            session.push_note(message.clone(), EntryKind::Error);
                            session.toast = Some(message);
                        }
                    }
                }
            }
        }

        // 导出日志 CSV 对话框返回
        let log_csv_path = ui
            .file_dialog_result("export_log_csv")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = log_csv_path {
            if let Some(id) = self.pending_export_log_csv.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    match session.save_log_csv(&path) {
                        Ok(count) => {
                            session.push_note(
                                format!(
                                    "{} {} ({} {})",
                                    tr("日志已导出 CSV:", "Log exported as CSV:"),
                                    path.display(),
                                    count,
                                    tr("行", "lines")
                                ),
                                EntryKind::Note,
                            );
                            session.toast = Some(format!(
                                "{} ({} {})",
                                tr("日志 CSV 已导出", "Log CSV exported"),
                                count,
                                tr("行", "lines")
                            ));
                        }
                        Err(e) => {
                            let message =
                                format!("{}: {e}", tr("导出日志 CSV 失败", "Failed to export log CSV"));
                            session.push_note(message.clone(), EntryKind::Error);
                            session.toast = Some(message);
                        }
                    }
                }
            }
        }

        // 按时间段导出文本日志对话框返回
        let range_text_path = ui
            .file_dialog_result("export_range_text")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = range_text_path {
            if let Some((id, start, end)) = self.pending_export_range_text.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    let text = session.export_log_range_text(start, end);
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => {
                            session.push_note(
                                format!(
                                    "{} {}",
                                    tr("已导出时间段日志:", "Time-range log exported:"),
                                    path.display()
                                ),
                                EntryKind::Note,
                            );
                            session.toast = Some(
                                tr("时间段日志已导出", "Time-range log exported").to_string(),
                            );
                        }
                        Err(e) => {
                            let message = format!(
                                "{}: {e}",
                                tr("导出时间段日志失败", "Failed to export time-range log")
                            );
                            session.last_error = Some(message.clone());
                            session.toast = Some(message.clone());
                            session.push_note(message, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 按时间段导出 CSV 日志对话框返回
        let range_csv_path = ui
            .file_dialog_result("export_range_csv")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = range_csv_path {
            if let Some((id, start, end)) = self.pending_export_range_csv.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    let csv = session.export_log_range_csv(start, end);
                    match std::fs::write(&path, csv.as_bytes()) {
                        Ok(()) => {
                            session.push_note(
                                format!(
                                    "{} {}",
                                    tr("已导出时间段 CSV:", "Time-range CSV exported:"),
                                    path.display()
                                ),
                                EntryKind::Note,
                            );
                            session.toast = Some(
                                tr("时间段日志 CSV 已导出", "Time-range log CSV exported").to_string(),
                            );
                        }
                        Err(e) => {
                            let message = format!(
                                "{}: {e}",
                                tr("导出时间段 CSV 失败", "Failed to export time-range CSV")
                            );
                            session.last_error = Some(message.clone());
                            session.toast = Some(message.clone());
                            session.push_note(message, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 发送文件对话框返回
        let send_file_path = ui
            .file_dialog_result("send_file")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = send_file_path {
            if let Some(id) = self.pending_send_file.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| tr("文件", "File").to_string());
                    match std::fs::read(&path) {
                        Ok(data) => match session.queue_file(&name, data) {
                            Ok(count) => {
                                session.toast = Some(format!(
                                    "{} {name} ({count} {})",
                                    tr("开始发送", "Sending"),
                                    tr("包", "packets")
                                ));
                            }
                            Err(e) => {
                                session.last_error = Some(e.clone());
                                session.toast = Some(e.clone());
                                session.push_note(e, EntryKind::Error);
                            }
                        },
                        Err(e) => {
                            let message = format!("{}: {e}", tr("读取文件失败", "Failed to read file"));
                            session.last_error = Some(message.clone());
                            session.toast = Some(message.clone());
                            session.push_note(message, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 曲线 CSV 导出对话框返回
        let csv_path = ui
            .file_dialog_result("export_csv")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = csv_path {
            if let Some(id) = self.pending_export_csv.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    let text = session.export_csv_text();
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => {
                            session.push_note(
                                format!("{} {}", tr("曲线数据已导出:", "Curve data exported:"), path.display()),
                                EntryKind::Note,
                            );
                            session.toast = Some(tr("曲线数据已导出 CSV", "Curve data exported as CSV").to_string());
                        }
                        Err(e) => {
                            let message = format!("{}: {e}", tr("导出 CSV 失败", "Failed to export CSV"));
                            session.last_error = Some(message.clone());
                            session.toast = Some(message.clone());
                            session.push_note(message, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 频谱 CSV 导出对话框返回
        let spectrum_path = ui
            .file_dialog_result("export_spectrum_csv")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = spectrum_path {
            if let Some(id) = self.pending_export_spectrum.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    let text = session.export_spectrum_csv();
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => {
                            session.push_note(
                                format!("{} {}", tr("频谱数据已导出:", "Spectrum data exported:"), path.display()),
                                EntryKind::Note,
                            );
                            session.toast = Some(tr("频谱数据已导出 CSV", "Spectrum data exported as CSV").to_string());
                        }
                        Err(e) => {
                            let message = format!("{}: {e}", tr("导出频谱 CSV 失败", "Failed to export spectrum CSV"));
                            session.last_error = Some(message.clone());
                            session.toast = Some(message.clone());
                            session.push_note(message, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 曲线 SVG 导出对话框返回
        let curve_svg_path = ui
            .file_dialog_result("export_curve_svg")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = curve_svg_path {
            if let Some(id) = self.pending_export_curve_svg.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    let text = session.export_curve_svg();
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => {
                            session.push_note(
                                format!(
                                    "{} {}",
                                    tr("曲线 SVG 已导出:", "Curve SVG exported:"),
                                    path.display()
                                ),
                                EntryKind::Note,
                            );
                            session.toast =
                                Some(tr("曲线 SVG 已导出", "Curve SVG exported").to_string());
                        }
                        Err(e) => {
                            let message =
                                format!("{}: {e}", tr("导出曲线 SVG 失败", "Failed to export curve SVG"));
                            session.last_error = Some(message.clone());
                            session.toast = Some(message.clone());
                            session.push_note(message, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 频谱 SVG 导出对话框返回
        let spectrum_svg_path = ui
            .file_dialog_result("export_spectrum_svg")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = spectrum_svg_path {
            if let Some(id) = self.pending_export_spectrum_svg.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    let text = session.export_spectrum_svg();
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => {
                            session.push_note(
                                format!(
                                    "{} {}",
                                    tr("频谱 SVG 已导出:", "Spectrum SVG exported:"),
                                    path.display()
                                ),
                                EntryKind::Note,
                            );
                            session.toast =
                                Some(tr("频谱 SVG 已导出", "Spectrum SVG exported").to_string());
                        }
                        Err(e) => {
                            let message = format!(
                                "{}: {e}",
                                tr("导出频谱 SVG 失败", "Failed to export spectrum SVG")
                            );
                            session.last_error = Some(message.clone());
                            session.toast = Some(message.clone());
                            session.push_note(message, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 图像保存 BMP 对话框返回
        let image_path = ui
            .file_dialog_result("export_image")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = image_path {
            if let Some(id) = self.pending_export_image.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    match session.save_image_bmp(&path) {
                        Ok(()) => {
                            session.push_note(
                                format!("{} {}", tr("图像已保存:", "Image saved:"), path.display()),
                                EntryKind::Note,
                            );
                            session.toast = Some(tr("图像已保存为 BMP", "Image saved as BMP").to_string());
                        }
                        Err(e) => {
                            session.last_error = Some(e.clone());
                            session.toast = Some(e.clone());
                            session.push_note(e, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 图像导出 PNG 对话框返回
        let image_png_path = ui
            .file_dialog_result("export_image_png")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = image_png_path {
            if let Some(id) = self.pending_export_image_png.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    match session.save_image_png(&path) {
                        Ok(()) => {
                            session.push_note(
                                format!(
                                    "{} {}",
                                    tr("图像已导出 PNG:", "Image exported as PNG:"),
                                    path.display()
                                ),
                                EntryKind::Note,
                            );
                            session.toast =
                                Some(tr("图像已导出 PNG", "Image exported as PNG").to_string());
                        }
                        Err(e) => {
                            session.last_error = Some(e.clone());
                            session.toast = Some(e.clone());
                            session.push_note(e, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 保存原始压缩图像对话框返回
        let image_original_path = ui
            .file_dialog_result("export_image_original")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = image_original_path {
            if let Some(id) = self.pending_export_image_original.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    match session.save_image_original(&path) {
                        Ok(()) => {
                            session.push_note(
                                format!(
                                    "{} {}",
                                    tr("原始图像已保存:", "Original image saved:"),
                                    path.display()
                                ),
                                EntryKind::Note,
                            );
                            session.toast =
                                Some(tr("原始图像已保存", "Original image saved").to_string());
                        }
                        Err(e) => {
                            session.last_error = Some(e.clone());
                            session.toast = Some(e.clone());
                            session.push_note(e, EntryKind::Error);
                        }
                    }
                }
            }
        }

        // 导出配置对话框返回
        let config_path = ui
            .file_dialog_result("export_config")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = config_path {
            if std::mem::take(&mut self.pending_export_config) {
                let bundle = ConfigBundle {
                    config: self.current_config(),
                    state: self.app_state(),
                    commands: self.commands.clone(),
                };
                let result = serde_json::to_string_pretty(&bundle)
                    .map_err(|e| e.to_string())
                    .and_then(|text| std::fs::write(&path, text).map_err(|e| e.to_string()));
                match result {
                    Ok(()) => {
                        ui.toast(tr("配置已导出", "Config exported"));
                    }
                    Err(e) => {
                        ui.toast(format!("{}: {e}", tr("导出配置失败", "Failed to export config")));
                    }
                }
            }
        }

        // 导入配置对话框返回
        let config_path = ui
            .file_dialog_result("import_config")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = config_path {
            if std::mem::take(&mut self.pending_import_config) {
                let parsed = std::fs::read_to_string(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|text| {
                        serde_json::from_str::<ConfigBundle>(&text).map_err(|e| e.to_string())
                    });
                match parsed {
                    Ok(bundle) => {
                        // 停止所有旧会话的工作线程
                        for session in &mut self.sessions {
                            session.close();
                        }
                        let config = bundle.config;
                        self.upload_url = config.upload_url;
                        self.appearance_choice = match config.appearance.as_str() {
                            "light" => 1,
                            "system" => 2,
                            _ => 0,
                        };
                        self.theme_accent = config.theme_accent;
                        self.theme_accent_hex = config.theme_accent_hex;
                        self.always_on_top = config.always_on_top;
                        self.language = if config.language == "en" { "en" } else { "zh" }.to_string();
                        i18n::set_language(if self.language == "en" {
                            Language::En
                        } else {
                            Language::Zh
                        });
                        self.time_format = if is_valid_time_format(&config.timestamp_format) {
                            config.timestamp_format.trim().to_string()
                        } else {
                            DEFAULT_TIME_FORMAT.to_string()
                        };
                        let saved_sessions = bundle.state.sessions;
                        let mut new_sessions = Vec::with_capacity(saved_sessions.len().max(1));
                        if saved_sessions.is_empty() {
                            let mut session =
                                Session::new(1, tr("会话 1", "Session 1").to_string());
                            session.time_format = self.effective_time_format();
                            new_sessions.push(session);
                        } else {
                            for (index, saved) in saved_sessions.iter().enumerate() {
                                let mut session = Session::new(index + 1, saved.title.clone());
                                session.time_format = self.effective_time_format();
                                session.apply_state(saved);
                                new_sessions.push(session);
                            }
                        }
                        self.next_seq = new_sessions.len() + 1;
                        let active_index = bundle
                            .state
                            .active_index
                            .min(new_sessions.len().saturating_sub(1));
                        self.active = new_sessions[active_index].id;
                        self.sessions = new_sessions;
                        // 强制下一帧同步置顶状态
                        self.topmost_applied = None;
                        self.persist_config();
                        self.commands = bundle.commands;
                        let _ = save_commands(&self.commands);
                        self.flush_state();
                        ui.toast(tr("配置已导入", "Config imported"));
                    }
                    Err(e) => {
                        ui.toast(format!("{}: {e}", tr("导入配置失败", "Failed to import config")));
                    }
                }
            }
        }

        // 日志导入对话框返回
        let import_path = ui
            .file_dialog_result("import_log")
            .and_then(|paths| paths.first().cloned());
        if let Some(path) = import_path {
            if let Some(id) = self.pending_import.take() {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
                    match std::fs::read(&path) {
                        Ok(bytes) => {
                            let text = String::from_utf8_lossy(&bytes);
                            let (total, rx) = session.import_log_text(&text);
                            session.push_note(
                                format!(
                                    "{} {}: {total} {} (RX {rx}, {})",
                                    tr("已导入日志", "Imported log"),
                                    path.display(),
                                    tr("条", "entries"),
                                    tr("已重新解析", "re-parsed")
                                ),
                                EntryKind::Note,
                            );
                            session.toast = Some(format!(
                                "{} {total} {}",
                                tr("已导入", "Imported"),
                                tr("条日志", "log entries")
                            ));
                        }
                        Err(e) => {
                            let message =
                                format!("{}: {e}", tr("读取日志文件失败", "Failed to read log file"));
                            session.last_error = Some(message.clone());
                            session.toast = Some(message.clone());
                            session.push_note(message, EntryKind::Error);
                        }
                    }
                }
            }
        }

        if !self.fullscreen {
            self.titlebar_ui(ui);
        }
        ui.row()
            .w_fill()
            .h_fill()
            .px(10.0)
            .pt(8.0)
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

        if let Some(action) = command_palette_ui(ui, &mut self.palette_query, &self.shortcuts) {
            self.apply_palette_action(ui, action);
        }

        if let Some(id) = self.duplicate_requested.take() {
            self.duplicate_session(id);
        }

        // 日志框选后按 Ctrl+C 复制（鼠标悬停在日志区时生效，避免抢占输入框的复制）
        if ui.shortcut_pressed(cpui::Shortcut::command('c')) {
            let idx = self.active_index();
            if let Some(session) = self.sessions.get_mut(idx) {
                let count = session.selected_log_count();
                if session.log_hovered && count > 0 {
                    let text = session.copy_selected_text();
                    if !text.is_empty() {
                        ui.copy_text(text.as_str());
                        session.toast = Some(format!(
                            "{} {count} {}",
                            tr("已复制", "Copied"),
                            tr("行", "lines")
                        ));
                    }
                }
            }
        }

        settings_ui(ui, self);
        self.commands_dialog_ui(ui);
        rename_session_dialog_ui(
            ui,
            &mut self.sessions,
            &mut self.rename_target,
            &mut self.rename_text,
        );
        let active_idx = self.active_index();
        if let Some(session) = self.sessions.get_mut(active_idx) {
            auto_reply_dialog_ui(ui, session);
            modbus_slave_dialog_ui(ui, session);
            modbus_table_dialog_ui(ui, session);
            script_dialog_ui(ui, session);
            highlight_dialog_ui(ui, session);
            log_history_dialog_ui(
                ui,
                session,
                &mut self.pending_export_range_text,
                &mut self.pending_export_range_csv,
                &mut self.range_start,
                &mut self.range_end,
                &mut self.log_history_refresh,
            );
            history_dialog_ui(
                ui,
                &mut self.send_history,
                session,
                &mut self.history_search,
            );
            config_templates_dialog_ui(
                ui,
                session,
                &mut self.config_templates,
                &mut self.config_template_name,
                &mut self.commands,
                &mut self.config_template_selected,
                &mut self.config_template_edit_commands,
                &mut self.config_template_tab,
                &mut self.config_template_dirty,
            );
            send_templates_dialog_ui(
                ui,
                session,
                &mut self.send_history,
                &mut self.send_templates,
                &mut self.send_template_selected,
                &mut self.send_template_dirty,
            );
        }

        // 一次性提示（包含本帧交互与后台事件触发的提示）
        let toasts: Vec<String> = self
            .sessions
            .iter_mut()
            .filter_map(|s| s.toast.take())
            .collect();
        for message in toasts {
            ui.toast(message);
        }

        // 发送定时/队列（循环发送、批量发送、文件分块）
        let mut next_delay: Option<Duration> = None;
        let mut sent_now = false;
        for session in &mut self.sessions {
            for result in [
                session.loop_send_tick(),
                session.batch_tick(),
                session.template_tick(),
                session.file_tick(),
                session.modbus_poll_tick(),
                session.modbus_table_tick(),
                session.auto_reply_tick(),
            ] {
                if let Some((delay, sent)) = result {
                    sent_now |= sent;
                    next_delay = Some(match next_delay {
                        Some(current) => current.min(delay),
                        None => delay,
                    });
                }
            }
            if let Some(delay) = session.reconnect_delay() {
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

        // 会话配置持久化（500ms 防抖；关闭窗口时也会强制写入）
        let snapshot = self.state_snapshot();
        if snapshot != self.persist_snapshot {
            self.persist_snapshot = snapshot;
            self.persist_dirty = Some(Instant::now());
        }
        if let Some(since) = self.persist_dirty {
            let elapsed = since.elapsed();
            if elapsed >= Duration::from_millis(500) {
                self.flush_state();
            } else {
                ui.request_repaint_after(Duration::from_millis(500) - elapsed);
            }
        }
    }

    fn close_requested(&mut self, _window: cpui::Window) -> bool {
        self.flush_state();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_color_round_trips() {
        for hex in ["#3b82f6", "#000000", "#ffffff", "#123456", "#abcdef"] {
            let color = parse_hex_color(hex).unwrap();
            assert_eq!(color_to_hex(color), hex);
            assert_eq!(color_to_hex(parse_hex_color(&hex[1..]).unwrap()), hex);
        }
        assert_eq!(
            parse_hex_color("3B82F6").map(color_to_hex).as_deref(),
            Some("#3b82f6")
        );
    }

    #[test]
    fn hex_color_rejects_invalid_input() {
        for bad in ["", "#", "12345", "#12345g", "red", "#1234567", "#-12345"] {
            assert!(parse_hex_color(bad).is_none(), "{bad:?}");
        }
    }
}
