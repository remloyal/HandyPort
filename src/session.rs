//! 单个会话：连接状态、日志缓存与显示格式、发送/历史/自动发送、Modbus 与波形数据。

use std::collections::VecDeque;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use chrono::{Local, TimeZone, Utc};
use encoding_rs::GBK;
use regex::Regex;

use crate::modbus::{ModbusBuilder, ModbusParser};
use crate::transport::{
    ComConfig, HidConfig, HidEntry, HidReportInfo, WakeSlot, WorkerCmd, WorkerEvent, open_com,
    open_hid, read_hid_report_info, spawn_com_worker, spawn_hid_worker,
};
use crate::waveform::Waveform;

const MAX_ENTRIES: usize = 10_000;
const MAX_LOG_BYTES: usize = 8 * 1024 * 1024;

/// 默认日志时间戳格式：年月日 时:分:秒.毫秒（本地时间）。
pub const DEFAULT_TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.3f";
/// 预设：(显示名, chrono 格式)。以字面 Z 结尾的格式按 UTC 时间输出。
pub const TIME_FORMAT_PRESETS: [(&str, &str); 5] = [
    ("YYYY-MM-DD HH:MM:SS.SSS", "%Y-%m-%d %H:%M:%S%.3f"),
    ("YYYY-MM-DD HH:MM:SS", "%Y-%m-%d %H:%M:%S"),
    ("YYYY-MM-DD", "%Y-%m-%d"),
    ("YYYY-MM-DDTHH:MM:SS", "%Y-%m-%dT%H:%M:%S"),
    ("YYYY-MM-DDTHH:MM:SSZ", "%Y-%m-%dT%H:%M:%SZ"),
];

pub fn is_valid_time_format(format: &str) -> bool {
    let trimmed = format.trim();
    !trimmed.is_empty()
        && !chrono::format::StrftimeItems::new(trimmed)
            .any(|item| matches!(item, chrono::format::Item::Error))
}

pub fn format_timestamp(timestamp_ms: i64, format: &str) -> String {
    let fmt = if is_valid_time_format(format) {
        format.trim()
    } else {
        DEFAULT_TIME_FORMAT
    };
    // 格式以字面 Z 结尾时表示 UTC（ISO 8601 的 ...Z 形式）
    let utc = fmt.ends_with('Z');
    match Local.timestamp_millis_opt(timestamp_ms).single() {
        Some(dt) if utc => dt.with_timezone(&Utc).format(fmt).to_string(),
        Some(dt) => dt.format(fmt).to_string(),
        None => String::new(),
    }
}

/// 波形数值提取预设（0=所有数值，1=电压 V 后缀，2=电压关键字，3=自定义正则）。
pub const WAVE_PATTERNS: [&str; 3] = [
    r"-?\d+(?:\.\d+)?",
    r"(-?\d+(?:\.\d+)?)\s*[Vv]",
    r"(?i)(?:电压|voltage|volt)\s*[:：=]?\s*(-?\d+(?:\.\d+)?)",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Com,
    Hid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodingKind {
    Utf8,
    Gbk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    None,
    CrLf,
    Lf,
    Cr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Raw,
    ModbusRtu,
    Custom,
}

#[derive(Clone, Debug)]
pub struct CustomRule {
    pub name: String,
    pub pattern: String,
}

/// 自定义解析配置：按分隔符拆帧，正则提取字段，关键字过滤/高亮，字段数值送入波形。
#[derive(Clone, Debug)]
pub struct CustomConfig {
    /// 帧分隔符文本，支持 `\n` `\r` `\t` `\0` `\\` `\xNN` 转义；留空表示每次接收为一段。
    pub frame_sep: String,
    /// 关键字过滤/高亮，逗号或空白分隔；非空时只显示包含任一关键字的帧。
    pub keywords: String,
    /// 送入波形的字段名；留空则取第一个能解析为数字的字段。
    pub plot_field: String,
    pub rules: Vec<CustomRule>,
}

impl Default for CustomConfig {
    fn default() -> Self {
        Self {
            frame_sep: "\\n".to_string(),
            keywords: String::new(),
            plot_field: String::new(),
            rules: vec![CustomRule {
                name: "数值".to_string(),
                pattern: r"-?\d+(?:\.\d+)?".to_string(),
            }],
        }
    }
}

/// 数据可视化模式（对应纸飞机的数据可视化菜单）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VizMode {
    Off,
    Curve,
    Values,
    Spectrum,
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Gray8,
    Rgb565,
    Rgb888,
}

impl ImageFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            ImageFormat::Gray8 => 1,
            ImageFormat::Rgb565 => 2,
            ImageFormat::Rgb888 => 3,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImageConfig {
    pub width: u32,
    pub height: u32,
    pub format: ImageFormat,
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            width: 64,
            height: 64,
            format: ImageFormat::Gray8,
        }
    }
}

impl ImageConfig {
    pub fn frame_size(&self) -> usize {
        let pixels = (self.width as usize).saturating_mul(self.height as usize);
        pixels.saturating_mul(self.format.bytes_per_pixel())
    }
}

/// 取图像帧中指定像素的 RGB 值（灰度/RGB565 小端/RGB888）。
pub fn image_pixel_rgb(frame: &[u8], format: ImageFormat, pixel: usize) -> Option<(u8, u8, u8)> {
    match format {
        ImageFormat::Gray8 => {
            let g = *frame.get(pixel)?;
            Some((g, g, g))
        }
        ImageFormat::Rgb565 => {
            let lo = *frame.get(pixel * 2)? as u16;
            let hi = *frame.get(pixel * 2 + 1)? as u16;
            let value = lo | (hi << 8);
            let r = ((value >> 11) & 0x1F) as u8;
            let g = ((value >> 5) & 0x3F) as u8;
            let b = (value & 0x1F) as u8;
            Some(((r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)))
        }
        ImageFormat::Rgb888 => {
            let base = pixel * 3;
            Some((
                *frame.get(base)?,
                *frame.get(base + 1)?,
                *frame.get(base + 2)?,
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Rx,
    Tx,
    Note,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Closed,
    Open(String),
    Error(String),
}

pub struct LogEntry {
    pub id: u64,
    pub time_ms: i64,
    pub kind: EntryKind,
    pub bytes: Vec<u8>,
    pub note: String,
    /// HID 编号报告的报告 ID（已从数据中剥离，单独标注）。
    pub report_id: Option<u8>,
    /// 是否命中自定义解析的关键字（日志中高亮显示）。
    pub highlight: bool,
}

/// 显示行缓存，供虚拟列表直接渲染。
pub struct LogRow {
    pub id: u64,
    pub text: String,
    pub kind: EntryKind,
    pub highlight: bool,
}

pub struct Session {
    pub id: usize,
    pub title: String,
    pub kind: Kind,
    pub status: Status,
    pub com: ComConfig,
    pub hid: HidConfig,
    /// 当前 HID 设备的报告描述符解析结果（打开成功后填充）。
    pub hid_info: Option<HidReportInfo>,
    cmd_tx: Option<Sender<WorkerCmd>>,
    evt_rx: Option<Receiver<WorkerEvent>>,

    // 显示选项
    pub show_hex: bool,
    pub encoding: EncodingKind,
    pub show_time: bool,
    /// 日志时间戳格式（chrono strftime）。
    pub time_format: String,
    pub show_tx: bool,
    pub auto_scroll: bool,
    pub protocol: Protocol,

    // 日志
    entries: VecDeque<LogEntry>,
    pub rows: VecDeque<LogRow>,
    total_log_bytes: usize,
    next_id: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    // 日志多行框选
    pub log_sel_anchor: Option<u64>,
    pub log_sel_end: Option<u64>,
    pub log_selecting: bool,
    pub log_hovered: bool,

    // 发送
    pub send_text: String,
    pub send_hex: bool,
    pub line_ending: LineEnding,
    /// 循环发送：单行模式下重复当前内容，多行批量模式下逐条轮发批量文本。
    pub loop_send: bool,
    pub auto_interval_ms: u32,
    next_auto: Option<Instant>,
    /// 发送历史下拉的选中索引（0 表示占位项，历史内容由 App 全局共享并持久化）。
    pub history_index: usize,
    /// 多行批量发送模式：每行一条命令。
    pub batch_mode: bool,
    pub batch_text: String,
    /// 循环发送时下一条的行号。
    pub batch_index: usize,
    pub send_error: Option<String>,

    // 数据可视化：曲线/数值/频谱/图像
    pub viz: VizMode,
    pub wave: Waveform,
    /// 数值提取预设索引；3 表示自定义正则。
    pub wave_preset: u8,
    /// 当前数值提取正则；预设切换时会同步覆盖。
    pub wave_pattern: String,
    wave_regex: Option<Regex>,
    pub wave_rule_error: Option<String>,
    /// 频谱图使用的采样率（Hz）。
    pub sample_rate_hz: u32,
    /// 最近一次自定义解析提取出的字段，用于数值显示。
    pub custom_last_fields: Vec<(String, String)>,
    pub image: ImageConfig,
    image_buf: Vec<u8>,
    pub image_frame: Vec<u8>,
    // 自定义解析
    pub custom: CustomConfig,
    custom_compiled: Vec<(String, Regex)>,
    custom_buf: Vec<u8>,
    custom_report_id: Option<u8>,
    pub custom_rules_error: Option<String>,
    modbus_rx: ModbusParser,
    modbus_tx: ModbusParser,
    pub last_modbus: Option<String>,
    pub modbus_build: ModbusBuilder,

    pub last_error: Option<String>,
    /// 待显示的一次性错误提示。
    pub toast: Option<String>,
}

impl Session {
    pub fn new(id: usize, title: String) -> Self {
        let custom = CustomConfig::default();
        let custom_compiled = compile_rules(&custom.rules).unwrap_or_default();
        Self {
            id,
            title,
            kind: Kind::Com,
            status: Status::Closed,
            com: ComConfig::default(),
            hid: HidConfig::default(),
            hid_info: None,
            cmd_tx: None,
            evt_rx: None,
            show_hex: false,
            encoding: EncodingKind::Utf8,
            show_time: true,
            time_format: DEFAULT_TIME_FORMAT.to_string(),
            show_tx: true,
            auto_scroll: true,
            protocol: Protocol::Raw,
            entries: VecDeque::new(),
            rows: VecDeque::new(),
            total_log_bytes: 0,
            next_id: 1,
            rx_bytes: 0,
            tx_bytes: 0,
            log_sel_anchor: None,
            log_sel_end: None,
            log_selecting: false,
            log_hovered: false,
            send_text: String::new(),
            send_hex: false,
            line_ending: LineEnding::None,
            loop_send: false,
            auto_interval_ms: 1000,
            next_auto: None,
            history_index: 0,
            batch_mode: false,
            batch_text: String::new(),
            batch_index: 0,
            send_error: None,
            viz: VizMode::Off,
            wave: Waveform::default(),
            wave_preset: 0,
            wave_pattern: WAVE_PATTERNS[0].to_string(),
            wave_regex: Regex::new(WAVE_PATTERNS[0]).ok(),
            wave_rule_error: None,
            sample_rate_hz: 1000,
            custom_last_fields: Vec::new(),
            image: ImageConfig::default(),
            image_buf: Vec::new(),
            image_frame: Vec::new(),
            custom,
            custom_compiled,
            custom_buf: Vec::new(),
            custom_report_id: None,
            custom_rules_error: None,
            modbus_rx: ModbusParser::new(false),
            modbus_tx: ModbusParser::new(true),
            last_modbus: None,
            modbus_build: ModbusBuilder::default(),
            last_error: None,
            toast: None,
        }
    }

    pub fn is_open(&self) -> bool {
        matches!(self.status, Status::Open(_))
    }

    /// 当前是否处于需要数值样本的可视化模式（曲线/数值/频谱）。
    pub fn numeric_viz(&self) -> bool {
        matches!(self.viz, VizMode::Curve | VizMode::Values | VizMode::Spectrum)
    }

    pub fn clear_numeric_data(&mut self) {
        self.wave.clear();
        self.custom_last_fields.clear();
    }

    pub fn clear_image(&mut self) {
        self.image_buf.clear();
        self.image_frame.clear();
    }

    pub fn image_buf_len(&self) -> usize {
        self.image_buf.len()
    }

    fn image_feed(&mut self, bytes: &[u8]) {
        let frame_size = self.image.frame_size();
        if frame_size == 0 {
            return;
        }
        self.image_buf.extend_from_slice(bytes);
        while self.image_buf.len() >= frame_size {
            let rest = self.image_buf.split_off(frame_size);
            self.image_frame = std::mem::replace(&mut self.image_buf, rest);
        }
    }

    pub fn open_com(&mut self, wake: &WakeSlot) {
        self.close();
        let desc = self.com.summary();
        match open_com(&self.com) {
            Ok(port) => {
                let (cmd_tx, cmd_rx) = channel();
                let (evt_tx, evt_rx) = channel();
                spawn_com_worker(port, cmd_rx, evt_tx, wake.clone());
                self.cmd_tx = Some(cmd_tx);
                self.evt_rx = Some(evt_rx);
                self.status = Status::Open(desc.clone());
                self.title = self.com.port_name.clone();
                self.last_error = None;
                self.next_auto = None;
                self.push_note(format!("已打开 {desc}"), EntryKind::Note);
                self.toast = Some(format!("已打开 {}", self.com.port_name));
            }
            Err(e) => self.open_failed(e),
        }
    }

    pub fn open_hid(&mut self, entry: &HidEntry, wake: &WakeSlot) {
        self.close();
        match open_hid(&entry.info) {
            Ok(device) => {
                let info = read_hid_report_info(&device);
                // 按描述符校正报告 ID：编号报告优先选有输出报告的那个
                let mut report_id = self.hid.report_id;
                if let Some(info) = &info {
                    if info.numbered {
                        let outputs = info.output_ids();
                        let inputs = info.input_ids();
                        let valid = outputs.contains(&report_id)
                            || (outputs.is_empty() && inputs.contains(&report_id));
                        if !valid {
                            if let Some(&first) = outputs.first().or_else(|| inputs.first()) {
                                report_id = first;
                            }
                        }
                    } else {
                        report_id = 0;
                    }
                }
                self.hid.report_id = report_id;
                let output_len = info
                    .as_ref()
                    .and_then(|info| info.output_report_len(report_id));
                let (cmd_tx, cmd_rx) = channel();
                let (evt_tx, evt_rx) = channel();
                spawn_hid_worker(device, report_id, output_len, cmd_rx, evt_tx, wake.clone());
                self.cmd_tx = Some(cmd_tx);
                self.evt_rx = Some(evt_rx);
                let desc = format!(
                    "HID {:04X}:{:04X} {}",
                    entry.info.vendor_id(),
                    entry.info.product_id(),
                    entry.info.product_string().unwrap_or("未知设备")
                );
                self.status = Status::Open(desc.clone());
                self.title = format!(
                    "HID {:04X}:{:04X}",
                    entry.info.vendor_id(),
                    entry.info.product_id()
                );
                self.last_error = None;
                self.next_auto = None;
                let detail = match &info {
                    Some(info) => format!("报告 ID {}，{}", report_id, info.summary()),
                    None => format!("报告 ID {report_id}，未能解析报告描述符"),
                };
                self.hid_info = info;
                self.push_note(format!("已打开 {desc}（{detail}）"), EntryKind::Note);
                self.toast = Some(format!(
                    "已打开 HID {:04X}:{:04X}",
                    entry.info.vendor_id(),
                    entry.info.product_id()
                ));
            }
            Err(e) => self.open_failed(e),
        }
    }

    fn open_failed(&mut self, message: String) {
        self.cmd_tx = None;
        self.evt_rx = None;
        self.hid_info = None;
        self.last_error = Some(message.clone());
        self.toast = Some(message.clone());
        self.status = Status::Error(message.clone());
        self.push_note(message, EntryKind::Error);
    }

    pub fn close(&mut self) {
        let was_open = self.is_open();
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(WorkerCmd::Stop);
        }
        self.evt_rx = None;
        self.status = Status::Closed;
        self.next_auto = None;
        if was_open {
            self.push_note("连接已关闭", EntryKind::Note);
        }
    }

    pub fn set_dtr(&mut self, value: bool) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::SetDtr(value));
        }
    }

    pub fn set_rts(&mut self, value: bool) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::SetRts(value));
        }
    }

    /// 重新开始自动发送计时（切换开关后调用）。
    pub fn reset_auto_timer(&mut self) {
        self.next_auto = None;
    }

    /// HEX ↔ 文本 互转（作用于发送框，Alt+E）。
    pub fn toggle_hex_text(&mut self) {
        if self.send_hex {
            match parse_hex(&self.send_text) {
                Ok(bytes) => {
                    self.send_text = decode_text(&bytes, EncodingKind::Utf8);
                    self.send_hex = false;
                    self.send_error = None;
                }
                Err(e) => self.toast = Some(format!("HEX 解析失败: {e}")),
            }
        } else {
            let bytes = encode_text(&self.send_text, self.encoding);
            self.send_text = format_hex_inline(&bytes);
            self.send_hex = true;
        }
    }

    /// Unix 时间戳 ↔ 本地时间 互转（作用于发送框，Alt+D）。
    pub fn toggle_timestamp(&mut self) {
        let text = self.send_text.clone();
        if let Ok(re) = Regex::new(r"\b(\d{10}|\d{13})\b") {
            let replaced = re
                .replace_all(&text, |caps: &regex::Captures| {
                    let raw = &caps[1];
                    let parsed = raw.parse::<i64>().unwrap_or(0);
                    let seconds = if raw.len() == 13 { parsed / 1000 } else { parsed };
                    match Local.timestamp_opt(seconds, 0).single() {
                        Some(dt) => dt.format("%Y-%m-%d %H:%M:%S").to_string(),
                        None => raw.to_string(),
                    }
                })
                .into_owned();
            if replaced != text {
                self.send_text = replaced;
                self.toast = Some("时间戳已转换为本地时间".to_string());
                return;
            }
        }
        if let Ok(re) = Regex::new(r"(\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2})") {
            let replaced = re
                .replace_all(&text, |caps: &regex::Captures| {
                    let raw = &caps[1];
                    let normalized = raw.replace('T', " ");
                    match chrono::NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M:%S") {
                        Ok(dt) => Local
                            .from_local_datetime(&dt)
                            .earliest()
                            .map(|local| local.timestamp().to_string())
                            .unwrap_or_else(|| raw.to_string()),
                        Err(_) => raw.to_string(),
                    }
                })
                .into_owned();
            if replaced != text {
                self.send_text = replaced;
                self.toast = Some("时间已转换为 Unix 时间戳".to_string());
                return;
            }
        }
        self.toast = Some("未找到可转换的时间戳或日期时间".to_string());
    }

    /// 格式化发送框中的 JSON（F2）。
    pub fn format_json(&mut self) {
        match serde_json::from_str::<serde_json::Value>(&self.send_text) {
            Ok(value) => match serde_json::to_string_pretty(&value) {
                Ok(pretty) => {
                    self.send_text = pretty;
                    self.toast = Some("JSON 已格式化".to_string());
                }
                Err(e) => self.toast = Some(format!("JSON 格式化失败: {e}")),
            },
            Err(e) => self.toast = Some(format!("JSON 解析失败: {e}")),
        }
    }

    /// 把发送框内容合并为一行（F3）。
    pub fn merge_lines(&mut self) {
        self.send_text = self
            .send_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        self.toast = Some("已合并为一行".to_string());
    }

    /// 排空后台线程事件并写入日志/状态。
    pub fn pump(&mut self) {
        let mut events = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.evt_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for event in events {
            match event {
                WorkerEvent::Data(bytes) => {
                    if self.kind == Kind::Hid {
                        let numbered = self.hid_info.as_ref().is_some_and(|info| info.numbered);
                        // 编号报告：首字节是报告 ID，剥离后单独标注；无编号报告直接作为数据
                        let (report_id, payload) = if numbered && !bytes.is_empty() {
                            (Some(bytes[0]), bytes[1..].to_vec())
                        } else {
                            (None, bytes)
                        };
                        self.on_rx(payload, report_id);
                    } else {
                        self.on_rx(bytes, None);
                    }
                }
                WorkerEvent::Notice(message) => {
                    self.last_error = Some(message.clone());
                    self.toast = Some(message.clone());
                    self.push_note(message, EntryKind::Error);
                }
                WorkerEvent::Error(message) => {
                    self.last_error = Some(message.clone());
                    self.toast = Some(message.clone());
                    self.status = Status::Error(message.clone());
                    self.push_note(message, EntryKind::Error);
                    self.cmd_tx = None;
                    self.evt_rx = None;
                    self.next_auto = None;
                }
                WorkerEvent::Closed => {
                    if self.is_open() {
                        self.status = Status::Closed;
                        self.push_note("连接已关闭", EntryKind::Note);
                    }
                    self.cmd_tx = None;
                    self.evt_rx = None;
                    self.next_auto = None;
                }
            }
        }
        if disconnected {
            self.cmd_tx = None;
            self.evt_rx = None;
            self.next_auto = None;
            if self.is_open() {
                self.status = Status::Closed;
                self.push_note("连接已断开", EntryKind::Note);
            }
        }
    }

    fn on_rx(&mut self, bytes: Vec<u8>, report_id: Option<u8>) {
        if bytes.is_empty() {
            return;
        }
        self.rx_bytes += bytes.len() as u64;
        if self.viz == VizMode::Image {
            self.image_feed(&bytes);
        }
        if self.protocol == Protocol::Custom {
            let data = if self.kind == Kind::Hid && self.hid.trim_padding {
                trim_hid_padding(&bytes).to_vec()
            } else {
                bytes
            };
            if !data.is_empty() {
                self.custom_report_id = report_id;
                self.custom_feed(data);
            }
            return;
        }
        self.push_entry(EntryKind::Rx, bytes.clone(), report_id);
        if self.protocol == Protocol::ModbusRtu {
            let frames = self.modbus_rx.push(&bytes);
            for frame in frames {
                self.last_modbus = Some(frame.summary.clone());
                if self.numeric_viz() {
                    for value in frame.values {
                        self.wave.push(value);
                    }
                }
                self.push_note(format!("Modbus 响应: {}", frame.summary), EntryKind::Note);
            }
        } else if self.numeric_viz() {
            let display_bytes: &[u8] =
                if self.kind == Kind::Hid && self.hid.trim_padding {
                    trim_hid_padding(&bytes)
                } else {
                    &bytes
                };
            let text = decode_text(display_bytes, self.encoding);
            if let Some(regex) = self.wave_regex.clone() {
                push_wave_from_text(&mut self.wave, &regex, &text);
            }
        }
    }

    pub fn reset_protocol(&mut self) {
        self.modbus_rx.reset();
        self.modbus_tx.reset();
        self.last_modbus = None;
        self.custom_buf.clear();
    }

    /// 清空自定义解析的未完成帧缓冲（切换分隔符或编码时调用）。
    pub fn clear_custom_buffer(&mut self) {
        self.custom_buf.clear();
    }

    /// 编译自定义字段规则；失败时保留旧规则并返回错误说明。
    pub fn apply_custom_rules(&mut self) {
        match compile_rules(&self.custom.rules) {
            Ok(compiled) => {
                self.custom_compiled = compiled;
                self.custom_rules_error = None;
                self.custom_buf.clear();
                if self.numeric_viz() {
                    self.rebuild_wave_from_log();
                }
            }
            Err(e) => self.custom_rules_error = Some(e),
        }
    }

    fn custom_feed(&mut self, data: Vec<u8>) {
        self.custom_buf.extend_from_slice(&data);
        let sep = decode_separator(&self.custom.frame_sep, self.encoding);
        if sep.is_empty() {
            let frame = std::mem::take(&mut self.custom_buf);
            self.custom_frame(&frame);
            return;
        }
        while let Some(pos) = find_subslice(&self.custom_buf, &sep) {
            let frame: Vec<u8> = self.custom_buf[..pos].to_vec();
            self.custom_buf.drain(..pos + sep.len());
            self.custom_frame(&frame);
        }
        if self.custom_buf.len() > 16 * 1024 {
            let frame = std::mem::take(&mut self.custom_buf);
            self.custom_frame(&frame);
        }
    }

    fn custom_frame(&mut self, frame_bytes: &[u8]) {
        if frame_bytes.is_empty() {
            return;
        }
        let text = decode_text(frame_bytes, self.encoding);
        if text.trim().is_empty() {
            return;
        }
        let keywords = parse_keywords(&self.custom.keywords);
        let highlighted = if keywords.is_empty() {
            false
        } else {
            let lower = text.to_lowercase();
            let matched = keywords
                .iter()
                .any(|keyword| lower.contains(&keyword.to_lowercase()));
            if !matched {
                return;
            }
            true
        };
        let fields = extract_fields(&text, &self.custom_compiled);
        let report_id = self.custom_report_id;
        self.push_entry_ex(EntryKind::Rx, frame_bytes.to_vec(), report_id, highlighted);
        if !fields.is_empty() {
            let summary = fields
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join("  ");
            self.push_note(format!("解析: {summary}"), EntryKind::Note);
            if self.numeric_viz() {
                if let Some(value) = pick_plot_value(&fields, &self.custom.plot_field) {
                    self.wave.push(value);
                }
            }
            self.custom_last_fields = fields;
        }
    }

    /// 切换预设并应用；预设 3（自定义正则）只保留当前文本，等用户编辑后应用。
    pub fn set_wave_preset(&mut self, preset: u8) {
        self.wave_preset = preset;
        if let Some(pattern) = WAVE_PATTERNS.get(preset as usize) {
            self.wave_pattern = (*pattern).to_string();
            self.apply_wave_rule();
        }
    }

    /// 编译当前正则，并用日志里已有的接收数据重绘波形。
    pub fn apply_wave_rule(&mut self) {
        if self.protocol != Protocol::Raw {
            // Modbus / 自定义解析模式的数值来自对应解析器，与波形正则无关
            self.wave_rule_error = None;
            self.rebuild_wave_from_log();
            return;
        }
        match Regex::new(&self.wave_pattern) {
            Ok(regex) => {
                self.wave_regex = Some(regex);
                self.wave_rule_error = None;
                self.rebuild_wave_from_log();
            }
            Err(e) => {
                self.wave_regex = None;
                self.wave_rule_error = Some(format!("正则错误: {e}"));
                self.wave.clear();
            }
        }
    }

    /// 按当前规则从全部接收日志重建波形（用于开启波形、切换规则或编码后回填）。
    pub fn rebuild_wave_from_log(&mut self) {
        self.wave.clear();
        if self.protocol == Protocol::ModbusRtu {
            let mut parser = ModbusParser::new(false);
            let mut values = Vec::new();
            for entry in &self.entries {
                if entry.kind == EntryKind::Rx {
                    for frame in parser.push(&entry.bytes) {
                        values.extend(frame.values);
                    }
                }
            }
            for value in values {
                self.wave.push(value);
            }
            return;
        }
        if self.protocol == Protocol::Custom {
            let mut values = Vec::new();
            let mut last_fields: Option<Vec<(String, String)>> = None;
            for entry in &self.entries {
                if entry.kind != EntryKind::Rx {
                    continue;
                }
                let text = decode_text(&entry.bytes, self.encoding);
                let fields = extract_fields(&text, &self.custom_compiled);
                if !fields.is_empty() {
                    if let Some(value) = pick_plot_value(&fields, &self.custom.plot_field) {
                        values.push(value);
                    }
                    last_fields = Some(fields);
                }
            }
            if last_fields.is_some() {
                self.custom_last_fields = last_fields.unwrap_or_default();
            }
            for value in values {
                self.wave.push(value);
            }
            return;
        }
        let Some(regex) = self.wave_regex.clone() else {
            return;
        };
        for entry in &self.entries {
            if entry.kind != EntryKind::Rx {
                continue;
            }
            let bytes = if self.kind == Kind::Hid && self.hid.trim_padding {
                trim_hid_padding(&entry.bytes)
            } else {
                &entry.bytes
            };
            let text = decode_text(bytes, self.encoding);
            push_wave_from_text(&mut self.wave, &regex, &text);
        }
    }

    fn build_payload(&self) -> Result<Vec<u8>, String> {
        self.build_payload_from(&self.send_text)
    }

    fn build_payload_from(&self, text: &str) -> Result<Vec<u8>, String> {
        let mut data = if self.send_hex {
            parse_hex(text)?
        } else {
            encode_text(text, self.encoding)
        };
        match self.line_ending {
            LineEnding::None => {}
            LineEnding::CrLf => data.extend_from_slice(b"\r\n"),
            LineEnding::Lf => data.push(b'\n'),
            LineEnding::Cr => data.push(b'\r'),
        }
        if data.is_empty() {
            return Err("发送内容为空".to_string());
        }
        Ok(data)
    }

    /// 发送单行输入框的内容；成功提交给后台线程返回 true。
    pub fn send_current(&mut self) -> bool {
        match self.build_payload() {
            Ok(data) => {
                self.send_error = None;
                self.send_bytes(data)
            }
            Err(e) => {
                self.send_error = Some(e);
                false
            }
        }
    }

    /// 批量文本框中的非空行（去掉首尾空白）。
    pub fn batch_lines(&self) -> Vec<String> {
        self.batch_text
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect()
    }

    /// 依次发送批量文本中的所有行，返回成功提交的条数。
    pub fn send_batch(&mut self) -> Result<usize, String> {
        let lines = self.batch_lines();
        if lines.is_empty() {
            return Err("批量内容为空".to_string());
        }
        if !self.is_open() {
            return Err("设备未打开".to_string());
        }
        let mut sent = 0;
        for line in lines {
            match self.build_payload_from(&line) {
                Ok(data) => {
                    self.send_error = None;
                    if self.send_bytes(data) {
                        sent += 1;
                    } else {
                        break;
                    }
                }
                Err(e) => {
                    self.send_error = Some(e.clone());
                    return Err(e);
                }
            }
        }
        if sent == 0 {
            Err(self
                .send_error
                .clone()
                .unwrap_or_else(|| "批量发送失败".to_string()))
        } else {
            Ok(sent)
        }
    }

    /// 发送原始字节，成功提交给后台线程返回 true。
    pub fn send_bytes(&mut self, data: Vec<u8>) -> bool {
        if !self.is_open() {
            self.send_error = Some("设备未打开".to_string());
            return false;
        }
        let Some(tx) = &self.cmd_tx else {
            self.send_error = Some("连接已断开".to_string());
            return false;
        };
        if tx.send(WorkerCmd::Write(data.clone())).is_err() {
            self.send_error = Some("发送失败：连接已断开".to_string());
            return false;
        }
        self.tx_bytes += data.len() as u64;
        let report_id = if self.kind == Kind::Hid
            && self.hid_info.as_ref().is_some_and(|info| info.numbered)
        {
            Some(self.hid.report_id)
        } else {
            None
        };
        self.push_entry(EntryKind::Tx, data.clone(), report_id);
        if self.protocol == Protocol::ModbusRtu {
            for frame in self.modbus_tx.push(&data) {
                self.push_note(format!("Modbus 请求: {}", frame.summary), EntryKind::Note);
            }
        }
        true
    }

    /// 驱动循环发送；批量模式下按间隔逐条轮发批量文本。返回 (距离下次发送的时间, 本帧是否已发送)。
    pub fn loop_send_tick(&mut self) -> Option<(Duration, bool)> {
        if !self.loop_send || !self.is_open() || self.auto_interval_ms == 0 {
            self.next_auto = None;
            return None;
        }
        let interval = Duration::from_millis(self.auto_interval_ms.max(10) as u64);
        let now = Instant::now();
        match self.next_auto {
            None => {
                self.next_auto = Some(now + interval);
                Some((interval, false))
            }
            Some(next) if now >= next => {
                if self.batch_mode {
                    let lines = self.batch_lines();
                    if !lines.is_empty() {
                        let index = self.batch_index % lines.len();
                        if let Ok(data) = self.build_payload_from(&lines[index]) {
                            self.send_bytes(data);
                        }
                        self.batch_index = (index + 1) % lines.len();
                    }
                } else {
                    self.send_current();
                }
                let mut next_at = next + interval;
                if next_at <= now {
                    next_at = now + interval;
                }
                self.next_auto = Some(next_at);
                Some((next_at.saturating_duration_since(now), true))
            }
            Some(next) => Some((next.saturating_duration_since(now), false)),
        }
    }

    pub fn clear_log(&mut self) {
        self.entries.clear();
        self.rows.clear();
        self.total_log_bytes = 0;
        self.clear_log_selection();
    }

    /// 当前框选的行 id 范围（含首尾）。
    pub fn selected_log_range(&self) -> Option<(u64, u64)> {
        match (self.log_sel_anchor, self.log_sel_end) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            _ => None,
        }
    }

    pub fn selected_log_count(&self) -> usize {
        let Some((lo, hi)) = self.selected_log_range() else {
            return 0;
        };
        self.rows
            .iter()
            .filter(|row| row.id >= lo && row.id <= hi)
            .count()
    }

    /// 框选日志行的纯文本（每行以 CRLF 分隔）。
    pub fn copy_selected_text(&self) -> String {
        let Some((lo, hi)) = self.selected_log_range() else {
            return String::new();
        };
        let mut out = String::new();
        for row in &self.rows {
            if row.id >= lo && row.id <= hi {
                if !out.is_empty() {
                    out.push_str("\r\n");
                }
                out.push_str(&row.text);
            }
        }
        out
    }

    pub fn clear_log_selection(&mut self) {
        self.log_sel_anchor = None;
        self.log_sel_end = None;
        self.log_selecting = false;
    }

    /// 全选当前日志行（Ctrl+A）。
    pub fn select_all_log(&mut self) {
        if let (Some(first), Some(last)) = (self.rows.front(), self.rows.back()) {
            self.log_sel_anchor = Some(first.id);
            self.log_sel_end = Some(last.id);
            self.log_selecting = false;
        }
    }

    pub fn save_log(&self, path: &Path) -> Result<usize, String> {
        std::fs::write(path, self.export_log_text().as_bytes()).map_err(|e| e.to_string())?;
        Ok(self.rows.len())
    }

    /// 当前显示日志的纯文本（保存与一键上传共用）。
    pub fn export_log_text(&self) -> String {
        let mut out = String::with_capacity(self.rows.iter().map(|r| r.text.len() + 2).sum());
        for row in &self.rows {
            out.push_str(&row.text);
            out.push_str("\r\n");
        }
        out
    }

    /// 显示选项变化后重建显示行缓存。
    pub fn rebuild_rows(&mut self) {
        let mut rows = VecDeque::with_capacity(self.entries.len());
        for entry in &self.entries {
            if self.row_visible(entry.kind) {
                rows.push_back(LogRow {
                    id: entry.id,
                    text: self.format_entry(entry),
                    kind: entry.kind,
                    highlight: entry.highlight,
                });
            }
        }
        self.rows = rows;
    }

    fn row_visible(&self, kind: EntryKind) -> bool {
        match kind {
            EntryKind::Tx => self.show_tx,
            _ => true,
        }
    }

    fn format_entry(&self, entry: &LogEntry) -> String {
        let tag = match entry.kind {
            EntryKind::Rx => match entry.report_id {
                Some(id) => format!("RX({id})"),
                None => "RX".to_string(),
            },
            EntryKind::Tx => match entry.report_id {
                Some(id) => format!("TX({id})"),
                None => "TX".to_string(),
            },
            EntryKind::Note => "提示".to_string(),
            EntryKind::Error => "错误".to_string(),
        };
        let body = match entry.kind {
            EntryKind::Rx | EntryKind::Tx => {
                if self.show_hex {
                    format_hex(&entry.bytes)
                } else {
                    // HID 接收的 ASCII 显示按需裁掉定长报告的尾部填充
                    let bytes = if entry.kind == EntryKind::Rx
                        && self.kind == Kind::Hid
                        && self.hid.trim_padding
                    {
                        trim_hid_padding(&entry.bytes)
                    } else {
                        &entry.bytes
                    };
                    decode_text(bytes, self.encoding)
                }
            }
            EntryKind::Note | EntryKind::Error => entry.note.clone(),
        };
        let mut text = String::new();
        if self.show_time {
            text.push('[');
            text.push_str(&format_timestamp(entry.time_ms, &self.time_format));
            text.push_str("] ");
        }
        text.push_str(&tag);
        text.push_str("  ");
        text.push_str(&body);
        text
    }

    fn push_entry(&mut self, kind: EntryKind, bytes: Vec<u8>, report_id: Option<u8>) {
        self.push_entry_ex(kind, bytes, report_id, false);
    }

    fn push_entry_ex(
        &mut self,
        kind: EntryKind,
        bytes: Vec<u8>,
        report_id: Option<u8>,
        highlight: bool,
    ) {
        let time_ms = Local::now().timestamp_millis();
        let id = self.next_id;
        self.next_id += 1;
        self.total_log_bytes += bytes.len();
        let entry = LogEntry {
            id,
            time_ms,
            kind,
            bytes,
            note: String::new(),
            report_id,
            highlight,
        };
        let row = if self.row_visible(kind) {
            Some(LogRow {
                id,
                text: self.format_entry(&entry),
                kind,
                highlight,
            })
        } else {
            None
        };
        self.entries.push_back(entry);
        if let Some(row) = row {
            self.rows.push_back(row);
        }
        self.trim_log();
    }

    pub fn push_note(&mut self, note: impl Into<String>, kind: EntryKind) {
        let note = note.into();
        let time_ms = Local::now().timestamp_millis();
        let id = self.next_id;
        self.next_id += 1;
        let entry = LogEntry {
            id,
            time_ms,
            kind,
            bytes: Vec::new(),
            note,
            report_id: None,
            highlight: false,
        };
        let row = LogRow {
            id,
            text: self.format_entry(&entry),
            kind,
            highlight: false,
        };
        self.entries.push_back(entry);
        self.rows.push_back(row);
        self.trim_log();
    }

    fn trim_log(&mut self) {
        while self.entries.len() > MAX_ENTRIES || self.total_log_bytes > MAX_LOG_BYTES {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.total_log_bytes = self.total_log_bytes.saturating_sub(old.bytes.len());
            while let Some(front) = self.rows.front() {
                if front.id <= old.id {
                    self.rows.pop_front();
                } else {
                    break;
                }
            }
        }
    }
}

/// 解析十六进制文本：容忍空白、逗号、分号和 `0x` 前缀。
pub fn parse_hex(input: &str) -> Result<Vec<u8>, String> {
    let mut chars = input.chars().peekable();
    let mut bytes = Vec::new();
    let mut high: Option<u8> = None;
    let mut position = 0usize;
    while let Some(ch) = chars.next() {
        position += 1;
        if ch.is_whitespace() || matches!(ch, ',' | ';' | ':' | '-' | '_') {
            continue;
        }
        if high.is_none() && ch == '0' && matches!(chars.peek(), Some('x' | 'X')) {
            chars.next();
            position += 1;
            continue;
        }
        let Some(value) = ch.to_digit(16) else {
            return Err(format!("第 {position} 个字符不是十六进制: '{ch}'"));
        };
        let value = value as u8;
        match high {
            None => high = Some(value),
            Some(h) => {
                bytes.push((h << 4) | value);
                high = None;
            }
        }
    }
    if high.is_some() {
        return Err("十六进制字符个数为奇数".to_string());
    }
    Ok(bytes)
}

pub fn format_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 {
            if index % 16 == 0 {
                out.push('\n');
            } else {
                out.push(' ');
            }
        }
        out.push_str(&format!("{byte:02X}"));
    }
    out
}

/// 单行十六进制（用于回填发送框）。
pub fn format_hex_inline(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn compile_rules(rules: &[CustomRule]) -> Result<Vec<(String, Regex)>, String> {
    let mut compiled = Vec::new();
    for rule in rules {
        let pattern = rule.pattern.trim();
        if pattern.is_empty() {
            continue;
        }
        let regex = Regex::new(pattern)
            .map_err(|e| format!("字段“{}”正则错误: {e}", rule.name.trim()))?;
        compiled.push((rule.name.trim().to_string(), regex));
    }
    Ok(compiled)
}

fn extract_fields(text: &str, rules: &[(String, Regex)]) -> Vec<(String, String)> {
    let mut fields = Vec::new();
    for (name, regex) in rules {
        if let Some(captures) = regex.captures(text) {
            if let Some(matched) = captures.get(1).or_else(|| captures.get(0)) {
                fields.push((name.clone(), matched.as_str().trim().to_string()));
            }
        }
    }
    fields
}

fn pick_plot_value(fields: &[(String, String)], plot_field: &str) -> Option<f32> {
    let wanted = plot_field.trim();
    let parse = |value: &str| value.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    if wanted.is_empty() {
        fields.iter().find_map(|(_, value)| parse(value))
    } else {
        fields
            .iter()
            .find(|(name, _)| name.trim() == wanted)
            .and_then(|(_, value)| parse(value))
    }
}

fn parse_keywords(text: &str) -> Vec<String> {
    text.split(|c: char| c == ',' || c == '，' || c == ';' || c == '；' || c.is_whitespace())
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// 解析帧分隔符文本中的转义序列，并按当前编码转成字节。
fn decode_separator(input: &str, encoding: EncodingKind) -> Vec<u8> {
    if input.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            plain.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => plain.push('\n'),
            Some('r') => plain.push('\r'),
            Some('t') => plain.push('\t'),
            Some('0') => plain.push('\0'),
            Some('\\') => plain.push('\\'),
            Some('x') | Some('X') => {
                let hex: String = chars.by_ref().take(2).collect();
                match u8::from_str_radix(&hex, 16) {
                    Ok(byte) if hex.len() == 2 => {
                        out.extend_from_slice(&encode_text(&plain, encoding));
                        plain.clear();
                        out.push(byte);
                    }
                    _ => {
                        plain.push('\\');
                        plain.push('x');
                        plain.push_str(&hex);
                    }
                }
            }
            Some(other) => {
                plain.push('\\');
                plain.push(other);
            }
            None => plain.push('\\'),
        }
    }
    out.extend_from_slice(&encode_text(&plain, encoding));
    out
}

/// 按正则从文本提取数值：优先取第 1 个捕获组，否则取整个匹配。
fn push_wave_from_text(wave: &mut Waveform, regex: &Regex, text: &str) {
    for captures in regex.captures_iter(text) {
        let matched = captures.get(1).or_else(|| captures.get(0));
        if let Some(matched) = matched {
            if let Ok(value) = matched.as_str().parse::<f32>() {
                wave.push(value);
            }
        }
    }
}

/// 裁掉 HID 定长报告的填充：遇到 0x00 视为字符串结束，并去掉尾部 0xFF。
pub fn trim_hid_padding(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&b| b == 0x00).unwrap_or(bytes.len());
    let mut slice = &bytes[..end];
    while let Some(&last) = slice.last() {
        if last == 0xFF {
            slice = &slice[..slice.len() - 1];
        } else {
            break;
        }
    }
    slice
}

pub fn decode_text(bytes: &[u8], encoding: EncodingKind) -> String {
    let decoded = match encoding {
        EncodingKind::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        EncodingKind::Gbk => {
            let (text, _, _) = GBK.decode(bytes);
            text.into_owned()
        }
    };
    let normalized = decoded.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        if ch == '\n' || ch == '\t' || ch == ' ' {
            out.push(ch);
        } else if ch.is_control() {
            out.push('·');
        } else {
            out.push(ch);
        }
    }
    out.trim_end_matches('\n').to_string()
}

pub fn encode_text(text: &str, encoding: EncodingKind) -> Vec<u8> {
    match encoding {
        EncodingKind::Utf8 => text.as_bytes().to_vec(),
        EncodingKind::Gbk => {
            let (bytes, _, _) = GBK.encode(text);
            bytes.into_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing_tolerates_separators_and_prefix() {
        assert_eq!(parse_hex("48 65 6c 6C 6F").unwrap(), b"Hello");
        assert_eq!(parse_hex("0x01,0x02;ff").unwrap(), vec![1, 2, 0xFF]);
        assert_eq!(parse_hex("48656C6C6F").unwrap(), b"Hello");
        assert!(parse_hex("4G").unwrap_err().contains("不是十六进制"));
        assert!(parse_hex("486").unwrap_err().contains("奇数"));
    }

    #[test]
    fn hex_formatting_splits_lines() {
        let bytes: Vec<u8> = (0..18).collect();
        let text = format_hex(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].split(' ').count(), 16);
        assert_eq!(lines[1], "10 11");
        assert_eq!(format_hex_inline(&[1, 2, 255]), "01 02 FF");
    }

    #[test]
    fn decoding_normalizes_and_masks_controls() {
        assert_eq!(decode_text(b"a\r\nb\x01c\r", EncodingKind::Utf8), "a\nb·c");
        let gbk = GBK.encode("中文").0.into_owned();
        assert_eq!(decode_text(&gbk, EncodingKind::Gbk), "中文");
    }

    #[test]
    fn session_log_trim_and_rows() {
        let mut session = Session::new(1, "测试".to_string());
        for i in 0..MAX_ENTRIES + 10 {
            session.push_entry(EntryKind::Rx, vec![i as u8], None);
        }
        assert_eq!(session.entries.len(), MAX_ENTRIES);
        assert_eq!(session.rows.len(), MAX_ENTRIES);
        session.push_entry(EntryKind::Tx, vec![1], None);
        session.show_tx = false;
        session.rebuild_rows();
        assert_eq!(session.rows.len(), session.entries.len() - 1);
    }

    #[test]
    fn trims_hid_padding_rules() {
        assert_eq!(trim_hid_padding(b"abc\0\0tail"), b"abc");
        assert_eq!(trim_hid_padding(b"abc\xff\xff"), b"abc");
        assert_eq!(trim_hid_padding(b"\0\x0a"), b"");
        assert_eq!(trim_hid_padding(b"abc"), b"abc");
    }

    #[test]
    fn hid_rx_annotates_report_id_and_trims_ascii_padding() {
        let mut session = Session::new(1, "测试".to_string());
        session.kind = Kind::Hid;
        session.hid_info = Some(HidReportInfo {
            numbered: true,
            ..Default::default()
        });
        session.push_entry(EntryKind::Rx, b"OK\0\0".to_vec(), Some(1));
        let row = session.rows.back().unwrap();
        assert!(row.text.contains("RX(1)  OK"));
        assert!(!row.text.contains('·'));

        // HEX 显示保留原始字节（报告 ID 已剥离）
        session.show_hex = true;
        session.rebuild_rows();
        assert!(session.rows.back().unwrap().text.contains("RX(1)  4F 4B 00 00"));

        // 关闭裁剪后 ASCII 把 0x00 映射为 ·
        session.show_hex = false;
        session.hid.trim_padding = false;
        session.rebuild_rows();
        assert!(session.rows.back().unwrap().text.contains("RX(1)  OK··"));
    }

    #[test]
    fn payload_uses_hex_and_line_ending() {
        let mut session = Session::new(1, "测试".to_string());
        session.send_text = "41 42".to_string();
        session.send_hex = true;
        session.line_ending = LineEnding::CrLf;
        assert_eq!(session.build_payload().unwrap(), b"AB\r\n");
        session.send_text = "AT".to_string();
        session.send_hex = false;
        session.line_ending = LineEnding::Lf;
        assert_eq!(session.build_payload().unwrap(), b"AT\n");
        session.send_text = "zz".to_string();
        session.send_hex = true;
        assert!(session.build_payload().is_err());
    }

    #[test]
    fn wave_rules_extract_and_backfill_from_log() {
        let mut session = Session::new(1, "测试".to_string());
        session.viz = VizMode::Curve;
        session.push_entry(EntryKind::Rx, b"V=3.30V temp 25.5\r\n".to_vec(), None);
        session.apply_wave_rule(); // 默认：所有数值
        let values: Vec<f32> = session.wave.samples().iter().copied().collect();
        assert_eq!(values.len(), 2);
        assert!((values[0] - 3.3).abs() < 1e-6);
        assert!((values[1] - 25.5).abs() < 1e-6);

        session.set_wave_preset(1); // 电压 V 后缀
        assert_eq!(session.wave.len(), 1);
        assert!((session.wave.last().unwrap() - 3.3).abs() < 1e-6);

        let mut session = Session::new(1, "测试".to_string());
        session.viz = VizMode::Curve;
        session.push_entry(
            EntryKind::Rx,
            "电压: 3.7\r\nVoltage=5.0V".as_bytes().to_vec(),
            None,
        );
        session.set_wave_preset(2); // 电压关键字
        assert_eq!(session.wave.len(), 2);

        session.wave_preset = 3;
        session.wave_pattern = "(".to_string();
        session.apply_wave_rule();
        assert!(session.wave_rule_error.is_some());
        assert_eq!(session.wave.len(), 0);
    }

    #[test]
    fn custom_separator_escapes_and_keywords() {
        assert_eq!(decode_separator("\\r\\n", EncodingKind::Utf8), b"\r\n");
        assert_eq!(
            decode_separator("\\x00\\x0A", EncodingKind::Utf8),
            vec![0x00, 0x0A]
        );
        assert_eq!(decode_separator("，", EncodingKind::Utf8), "，".as_bytes());
        assert_eq!(
            parse_keywords("电压, 电流；temp"),
            vec!["电压", "电流", "temp"]
        );
    }

    #[test]
    fn custom_protocol_splits_frames_parses_fields_and_waveform() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.viz = VizMode::Curve;
        session.custom.rules = vec![
            CustomRule {
                name: "电压".to_string(),
                pattern: r"电压\s*[:：=]\s*(-?\d+(?:\.\d+)?)".to_string(),
            },
            CustomRule {
                name: "电流".to_string(),
                pattern: r"电流\s*[:：=]\s*(-?\d+(?:\.\d+)?)".to_string(),
            },
        ];
        session.custom.plot_field = "电压".to_string();
        session.apply_custom_rules();

        // 跨两次接收才构成完整帧
        session.on_rx("电压: 3.3V 电".as_bytes().to_vec(), None);
        assert_eq!(session.rows.len(), 0);
        session.on_rx(
            "流: 0.5A\n电压: 3.4V 电流: 0.6A\n".as_bytes().to_vec(),
            None,
        );
        assert_eq!(session.rows.len(), 4); // 两帧 RX + 两条解析 Note
        assert!(session.rows[0].text.contains("电压: 3.3V"));
        assert!(session.rows[1].text.contains("电压=3.3"));
        assert!(session.rows[1].text.contains("电流=0.5"));
        assert_eq!(session.custom_last_fields.len(), 2);
        assert!(session
            .custom_last_fields
            .iter()
            .any(|(name, value)| name == "电压" && value == "3.4"));
        assert_eq!(session.wave.len(), 2);
        assert!((session.wave.last().unwrap() - 3.4).abs() < 1e-6);

        // 关键字过滤 + 高亮
        session.clear_log();
        session.wave.clear();
        session.custom.keywords = "告警".to_string();
        session.on_rx("电压: 1.0V\n告警: 过压\n".as_bytes().to_vec(), None);
        assert_eq!(session.rows.len(), 1);
        assert!(session.rows[0].highlight);
    }

    #[test]
    fn custom_invalid_rule_reports_error() {
        let mut session = Session::new(1, "测试".to_string());
        session.custom.rules = vec![CustomRule {
            name: "电压".to_string(),
            pattern: "(".to_string(),
        }];
        session.apply_custom_rules();
        assert!(session.custom_rules_error.is_some());
    }

    #[test]
    fn custom_rebuild_backfills_fields_and_wave() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.push_entry(EntryKind::Rx, "电压: 1.5V".as_bytes().to_vec(), None);
        session.viz = VizMode::Values;
        session.wave_pattern = "(".to_string(); // 非原始协议下波形正则错误不应影响自定义解析回填
        session.apply_wave_rule();
        assert!(session.wave_rule_error.is_none());
        assert_eq!(session.wave.len(), 1);
        assert!((session.wave.last().unwrap() - 1.5).abs() < 1e-6);
        assert!(session
            .custom_last_fields
            .iter()
            .any(|(name, value)| name == "数值" && value == "1.5"));
    }

    #[test]
    fn send_text_tools_convert() {
        let mut session = Session::new(1, "测试".to_string());
        session.send_text = "41 42".to_string();
        session.send_hex = true;
        session.toggle_hex_text();
        assert!(!session.send_hex);
        assert_eq!(session.send_text, "AB");
        session.toggle_hex_text();
        assert!(session.send_hex);
        assert_eq!(session.send_text, "41 42");

        session.send_text = "{\"a\":1}".to_string();
        session.format_json();
        assert!(session.send_text.contains('\n'));
        session.merge_lines();
        assert_eq!(session.send_text, "{ \"a\": 1 }");

        session.send_text = "ts=1700000000".to_string();
        session.toggle_timestamp();
        assert!(session.send_text.contains("2023-11-1"));
        session.toggle_timestamp();
        assert!(session.send_text.contains("1700000000"));
    }

    #[test]
    fn timestamp_formatting_and_validation() {
        let dt = Local
            .with_ymd_and_hms(2026, 12, 24, 21, 30, 5)
            .single()
            .unwrap();
        let ms = dt.timestamp_millis();
        assert_eq!(
            format_timestamp(ms, "%Y-%m-%d %H:%M:%S%.3f"),
            "2026-12-24 21:30:05.000"
        );
        assert_eq!(format_timestamp(ms, "%H:%M:%S"), "21:30:05");
        // ...Z 结尾按 UTC 输出
        let utc_ms = Utc
            .with_ymd_and_hms(2026, 12, 24, 13, 30, 5)
            .single()
            .unwrap()
            .timestamp_millis();
        assert_eq!(
            format_timestamp(utc_ms, "%Y-%m-%dT%H:%M:%SZ"),
            "2026-12-24T13:30:05Z"
        );
        assert!(is_valid_time_format("%Y-%m-%d %H:%M:%S%.3f"));
        assert!(!is_valid_time_format("%Q"));
        assert!(!is_valid_time_format("  "));
        // 非法格式回退默认格式
        assert_eq!(format_timestamp(ms, "%Q"), "2026-12-24 21:30:05.000");

        let mut session = Session::new(1, "测试".to_string());
        session.push_entry(EntryKind::Rx, b"x".to_vec(), None);
        session.time_format = "%H:%M:%S".to_string();
        session.rebuild_rows();
        let text = &session.rows.back().unwrap().text;
        assert_eq!(text.matches(':').count(), 2);
    }

    #[test]
    fn log_selection_range_and_copy() {
        let mut session = Session::new(1, "测试".to_string());
        session.push_entry(EntryKind::Rx, b"one".to_vec(), None);
        session.push_entry(EntryKind::Rx, b"two".to_vec(), None);
        session.push_entry(EntryKind::Rx, b"three".to_vec(), None);
        let ids: Vec<u64> = session.rows.iter().map(|row| row.id).collect();
        // 反向框选也按范围处理
        session.log_sel_anchor = Some(ids[2]);
        session.log_sel_end = Some(ids[0]);
        assert_eq!(session.selected_log_range(), Some((ids[0], ids[2])));
        assert_eq!(session.selected_log_count(), 3);
        let text = session.copy_selected_text();
        assert!(text.contains("one"));
        assert!(text.contains("two"));
        assert!(text.contains("three"));
        session.clear_log_selection();
        assert_eq!(session.selected_log_count(), 0);
        session.select_all_log();
        assert_eq!(session.selected_log_count(), 3);
    }

    #[test]
    fn feeds_image_frames_across_chunks() {
        let mut session = Session::new(1, "测试".to_string());
        session.viz = VizMode::Image;
        session.image = ImageConfig {
            width: 2,
            height: 2,
            format: ImageFormat::Gray8,
        };
        session.on_rx(vec![1, 2], None);
        assert!(session.image_frame.is_empty());
        session.on_rx(vec![3, 4], None);
        assert_eq!(session.image_frame, vec![1, 2, 3, 4]);
        // 后续一次收到多帧时只保留最新完整帧
        session.on_rx(vec![5, 6, 7, 8, 9, 10, 11, 12], None);
        assert_eq!(session.image_frame, vec![9, 10, 11, 12]);
        assert_eq!(session.image_buf_len(), 0);
    }

    #[test]
    fn decodes_image_pixel_formats() {
        assert_eq!(
            image_pixel_rgb(&[200], ImageFormat::Gray8, 0),
            Some((200, 200, 200))
        );
        let red = 0xF800u16.to_le_bytes();
        assert_eq!(
            image_pixel_rgb(&red, ImageFormat::Rgb565, 0),
            Some((255, 0, 0))
        );
        assert_eq!(
            image_pixel_rgb(&[10, 20, 30], ImageFormat::Rgb888, 0),
            Some((10, 20, 30))
        );
        assert_eq!(image_pixel_rgb(&[1], ImageFormat::Rgb888, 0), None);
    }

    #[test]
    fn batch_lines_and_payloads() {
        let mut session = Session::new(1, "测试".to_string());
        session.batch_text = "AT+A\r\n\n  AT+B  \n".to_string();
        assert_eq!(
            session.batch_lines(),
            vec!["AT+A".to_string(), "AT+B".to_string()]
        );
        session.send_hex = true;
        session.line_ending = LineEnding::Lf;
        assert_eq!(session.build_payload_from("41 42").unwrap(), b"AB\n");
    }

    #[test]
    fn modbus_rx_feeds_notes_and_waveform() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::ModbusRtu;
        session.viz = VizMode::Curve;
        let mut resp = vec![1, 3, 4, 0, 1, 0, 2];
        crate::modbus::append_crc(&mut resp);
        session.on_rx(resp, None);
        assert_eq!(session.rows.len(), 2);
        assert!(session.rows[1].text.contains("Modbus 响应"));
        assert_eq!(session.wave.len(), 2);
        assert_eq!(session.rx_bytes, 9);
    }
}
