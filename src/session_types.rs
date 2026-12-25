//! 会话配置、协议与日志行等数据类型。

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

pub const MAX_ENTRIES: usize = 10_000;
pub const MAX_LOG_BYTES: usize = 8 * 1024 * 1024;

pub const WAVE_PATTERNS: [&str; 3] = [
    r"-?\d+(?:\.\d+)?",
    r"(-?\d+(?:\.\d+)?)\s*[Vv]",
    r"(?i)(?:电压|voltage|volt)\s*[:：=]?\s*(-?\d+(?:\.\d+)?)",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Com,
    Hid,
    Net,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncodingKind {
    Utf8,
    Gbk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEnding {
    None,
    CrLf,
    Lf,
    Cr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    Raw,
    ModbusRtu,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DisplayMode {
    #[default]
    Ascii,
    Hex,
    Both,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomRule {
    pub name: String,
    pub pattern: String,
}

/// 自定义解析的拆帧方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FrameMode {
    /// 按分隔符拆帧。
    #[default]
    Separator,
    /// 按帧头/帧尾拆帧。
    HeaderFooter,
    /// 按帧内长度字段拆帧。
    LengthField,
    /// 每帧固定字节数。
    FixedLength,
}

/// 自定义解析配置：按所选方式拆帧，正则提取字段，关键字过滤/高亮，字段数值送入波形。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomConfig {
    pub frame_mode: FrameMode,
    /// 帧分隔符文本，支持 `\n` `\r` `\t` `\0` `\\` `\xNN` 转义；留空表示每次接收为一段。
    pub frame_sep: String,
    /// 帧头与帧尾，HEX 文本（如 `AA 55`），用于帧头帧尾/长度字段模式。
    pub header: String,
    pub footer: String,
    /// 长度字段距帧起始（含帧头）的字节偏移。
    pub length_offset: u32,
    /// 长度字段字节数：1、2 或 4。
    pub length_size: u8,
    pub length_big_endian: bool,
    /// 总帧长 = 长度值 + 调整值。
    pub length_adjust: i32,
    /// 固定帧长（字节）。
    pub fixed_length: u32,
    /// 是否校验整帧末尾的校验字节（位于 frame_bytes 最后 N 字节）。
    pub checksum_enabled: bool,
    pub checksum_kind: ChecksumKind,
    /// 仅影响 CRC16/CRC32：false 小端，true 大端。
    pub checksum_big_endian: bool,
    /// 校验失败时丢弃帧；false 则保留帧并高亮。
    pub checksum_drop: bool,
    /// 关键字过滤/高亮，逗号或空白分隔；非空时只显示包含任一关键字的帧。
    pub keywords: String,
    /// 送入波形的字段名；留空则取第一个能解析为数字的字段。
    pub plot_field: String,
    pub rules: Vec<CustomRule>,
}

impl Default for CustomConfig {
    fn default() -> Self {
        Self {
            frame_mode: FrameMode::Separator,
            frame_sep: "\\n".to_string(),
            header: String::new(),
            footer: String::new(),
            length_offset: 0,
            length_size: 2,
            length_big_endian: false,
            length_adjust: 0,
            fixed_length: 8,
            checksum_enabled: false,
            checksum_kind: ChecksumKind::Crc16,
            checksum_big_endian: false,
            checksum_drop: true,
            keywords: String::new(),
            plot_field: String::new(),
            rules: vec![CustomRule {
                name: "数值".to_string(),
                pattern: r"-?\d+(?:\.\d+)?".to_string(),
            }],
        }
    }
}

/// 自动应答规则：收到匹配内容时自动回复。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoReplyRule {
    pub enabled: bool,
    /// 关键字（忽略大小写子串匹配），或以 `re:` 开头的正则。
    pub pattern: String,
    /// 回复内容：文本（追加当前行尾）或 HEX。
    pub reply: String,
    pub hex: bool,
    /// 匹配后延迟多少毫秒发送。
    pub delay_ms: u32,
}

/// 数据可视化模式（对应纸飞机的数据可视化菜单）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VizMode {
    Off,
    Curve,
    Values,
    Spectrum,
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageFormat {
    Gray8,
    Rgb565,
    Rgb565Be,
    Rgb888,
    Bgr888,
    /// PNG/JPEG 压缩流：自动识别完整帧并解码为 RGB888。
    Compressed,
}

impl ImageFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            ImageFormat::Gray8 => 1,
            ImageFormat::Rgb565 | ImageFormat::Rgb565Be => 2,
            ImageFormat::Rgb888 | ImageFormat::Bgr888 | ImageFormat::Compressed => 3,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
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
        if self.format == ImageFormat::Compressed {
            return 0;
        }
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
        ImageFormat::Rgb565 | ImageFormat::Rgb565Be => {
            let first = *frame.get(pixel * 2)? as u16;
            let second = *frame.get(pixel * 2 + 1)? as u16;
            let value = match format {
                ImageFormat::Rgb565 => first | (second << 8),
                _ => (first << 8) | second,
            };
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
        ImageFormat::Bgr888 => {
            let base = pixel * 3;
            Some((
                *frame.get(base + 2)?,
                *frame.get(base + 1)?,
                *frame.get(base)?,
            ))
        }
        // 压缩流解码后统一存为 RGB888
        ImageFormat::Compressed => {
            let base = pixel * 3;
            Some((
                *frame.get(base)?,
                *frame.get(base + 1)?,
                *frame.get(base + 2)?,
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChecksumKind {
    Crc16,
    Crc32,
    Sum8,
}

impl Default for ChecksumKind {
    fn default() -> Self {
        Self::Crc16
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
    /// 与上一条日志的时间差（毫秒）。
    pub delta_ms: Option<i64>,
    pub kind: EntryKind,
    pub bytes: Vec<u8>,
    pub note: String,
    /// HID 编号报告的报告 ID（已从数据中剥离，单独标注）。
    pub report_id: Option<u8>,
    /// 是否命中自定义解析的关键字（日志中高亮显示）。
    pub highlight: bool,
}

/// 显示行缓存，供虚拟列表直接渲染。
/// 日志高亮颜色（由主题映射到具体色值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Cyan,
}

impl HighlightColor {
    pub const ALL: [HighlightColor; 7] = [
        HighlightColor::Red,
        HighlightColor::Orange,
        HighlightColor::Yellow,
        HighlightColor::Green,
        HighlightColor::Blue,
        HighlightColor::Purple,
        HighlightColor::Cyan,
    ];

    pub fn token(self) -> &'static str {
        match self {
            HighlightColor::Red => "red",
            HighlightColor::Orange => "orange",
            HighlightColor::Yellow => "yellow",
            HighlightColor::Green => "green",
            HighlightColor::Blue => "blue",
            HighlightColor::Purple => "purple",
            HighlightColor::Cyan => "cyan",
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            HighlightColor::Red => "红色",
            HighlightColor::Orange => "橙色",
            HighlightColor::Yellow => "黄色",
            HighlightColor::Green => "绿色",
            HighlightColor::Blue => "蓝色",
            HighlightColor::Purple => "紫色",
            HighlightColor::Cyan => "青色",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "red" | "红" | "红色" => Some(HighlightColor::Red),
            "orange" | "橙" | "橙色" => Some(HighlightColor::Orange),
            "yellow" | "黄" | "黄色" => Some(HighlightColor::Yellow),
            "green" | "绿" | "绿色" => Some(HighlightColor::Green),
            "blue" | "蓝" | "蓝色" => Some(HighlightColor::Blue),
            "purple" | "紫" | "紫色" => Some(HighlightColor::Purple),
            "cyan" | "青" | "青色" => Some(HighlightColor::Cyan),
            _ => None,
        }
    }
}

/// 单条日志高亮规则。
#[derive(Clone, Debug)]
pub struct HighlightRule {
    pub keyword: String,
    pub color: HighlightColor,
}

pub struct LogRow {
    pub id: u64,
    pub text: String,
    pub kind: EntryKind,
    pub highlight: bool,
    pub highlight_color: Option<HighlightColor>,
}

/// 日志选区端点：行 id + 行内字节偏移（始终落在字符边界）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogPos {
    pub row: u64,
    pub byte: usize,
}

/// 自定义解析字段的数值序列（多通道曲线用）。
pub struct WaveChannel {
    pub name: String,
    pub samples: VecDeque<f32>,
}
