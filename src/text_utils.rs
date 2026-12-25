//! 文本/时间/HEX 等工具函数。

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use encoding_rs::GBK;
use regex::Regex;

use crate::session_types::{
    CustomConfig, CustomRule, EncodingKind, FrameMode, HighlightColor, HighlightRule,
};
use crate::waveform::Waveform;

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

/// 解析日志时间段输入：完整日期时间、日期（当天 0 点）或时间（今天）；空串表示不限。
pub(crate) fn parse_log_time(text: &str) -> Result<Option<i64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M"))
        .or_else(|_| {
            NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .map(|date| date.and_hms_opt(0, 0, 0).unwrap())
        })
        .or_else(|_| {
            let today = Local::now().date_naive();
            NaiveTime::parse_from_str(text, "%H:%M:%S")
                .or_else(|_| NaiveTime::parse_from_str(text, "%H:%M"))
                .map(|time| NaiveDateTime::new(today, time))
        })
        .map_err(|_| "时间格式无效，请使用 YYYY-MM-DD HH:MM:SS".to_string())?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| Some(dt.timestamp_millis()))
        .ok_or_else(|| "时间格式无效，请使用 YYYY-MM-DD HH:MM:SS".to_string())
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

/// 展开发送模板变量：本地日期/时间、时间戳、毫秒与计数；未知占位符保持不变。
pub(crate) fn expand_send_template(content: &str, count: u64, now_ms: i64) -> String {
    let mut out = content.to_string();
    if let Some(dt) = Local.timestamp_millis_opt(now_ms).single() {
        out = out.replace("{{date}}", &dt.format("%Y-%m-%d").to_string());
        out = out.replace("{{time}}", &dt.format("%H:%M:%S").to_string());
        out = out.replace("{{datetime}}", &dt.format("%Y-%m-%d %H:%M:%S").to_string());
    }
    out = out.replace("{{timestamp}}", &now_ms.div_euclid(1000).to_string());
    out = out.replace("{{ms}}", &now_ms.to_string());
    out = out.replace("{{count}}", &count.to_string());
    out
}

/// 波形数值提取预设（0=所有数值，1=电压 V 后缀，2=电压关键字，3=自定义正则）。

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

pub(crate) fn format_delta(delta_ms: i64) -> String {
    if delta_ms >= 0 {
        format!("+{delta_ms}ms")
    } else {
        format!("{delta_ms}ms")
    }
}

/// HEX + ASCII 同屏格式：每行 16 字节，前有偏移，后接可打印 ASCII。
pub fn format_hex_ascii(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (chunk_index, chunk) in bytes.chunks(16).enumerate() {
        if chunk_index > 0 {
            out.push('\n');
        }
        out.push_str(&format!("{:04X}  ", chunk_index * 16));
        for i in 0..16 {
            if let Some(byte) = chunk.get(i) {
                out.push_str(&format!("{byte:02X} "));
            } else {
                out.push_str("   ");
            }
        }
        out.push_str(" |");
        for &byte in chunk {
            let ch = if (0x20..=0x7E).contains(&byte) {
                byte as char
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push('|');
    }
    out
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

pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

/// CSV 字段转义：含逗号、引号或换行时用双引号包裹并翻倍内部引号。
pub(crate) fn csv_escape(text: &str) -> String {
    if text.contains(|ch: char| matches!(ch, ',' | '"' | '\r' | '\n')) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

pub(crate) fn csv_number(value: f32) -> String {
    let mut text = format!("{value:.6}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

pub(crate) fn compile_rules(rules: &[CustomRule]) -> Result<Vec<(String, Regex)>, String> {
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

pub(crate) fn extract_fields(text: &str, rules: &[(String, Regex)]) -> Vec<(String, String)> {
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

pub(crate) fn pick_plot_value(fields: &[(String, String)], plot_field: &str) -> Option<f32> {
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

pub(crate) fn parse_tag_id(tag: &str, prefix: &str) -> Option<u8> {
    let rest = tag.strip_prefix(prefix)?;
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    inner.parse::<u8>().ok()
}

pub(crate) fn parse_import_body(body: &str) -> Vec<u8> {
    let tokens: Vec<&str> = body.split_whitespace().collect();
    if !tokens.is_empty()
        && tokens
            .iter()
            .all(|token| token.len() == 2 && token.chars().all(|c| c.is_ascii_hexdigit()))
    {
        if let Ok(bytes) = parse_hex(body) {
            return bytes;
        }
    }
    body.as_bytes().to_vec()
}

/// 解析高亮规则文本：`关键字` 或 `关键字:颜色`，逗号/分号/空白分隔。
pub(crate) fn parse_highlight_rules(text: &str) -> Vec<HighlightRule> {
    text.split(|c: char| c == ',' || c == '，' || c == ';' || c == '；' || c.is_whitespace())
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(|token| {
            if let Some((keyword, color)) = token.rsplit_once(':') {
                if let Some(color) = HighlightColor::parse(color) {
                    let keyword = keyword.trim();
                    if !keyword.is_empty() {
                        return HighlightRule {
                            keyword: keyword.to_string(),
                            color,
                        };
                    }
                }
            }
            HighlightRule {
                keyword: token.to_string(),
                color: HighlightColor::Yellow,
            }
        })
        .collect()
}

/// 把高亮规则序列化为持久化字符串。
pub(crate) fn format_highlight_rules(rules: &[HighlightRule]) -> String {
    rules
        .iter()
        .filter(|rule| !rule.keyword.trim().is_empty())
        .map(|rule| format!("{}:{}", rule.keyword.trim(), rule.color.token()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// 返回文本命中的第一条高亮规则颜色（按规则顺序优先）。
pub(crate) fn keyword_highlight(keywords: &str, text: &str) -> Option<HighlightColor> {
    let rules = parse_highlight_rules(keywords);
    if rules.is_empty() {
        return None;
    }
    let lower = text.to_lowercase();
    rules
        .iter()
        .find(|rule| lower.contains(&rule.keyword.to_lowercase()))
        .map(|rule| rule.color)
}

pub(crate) fn parse_keywords(text: &str) -> Vec<String> {
    parse_highlight_rules(text)
        .into_iter()
        .map(|rule| rule.keyword)
        .collect()
}

pub(crate) fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// 解析帧分隔符文本中的转义序列，并按当前编码转成字节。
pub(crate) fn decode_separator(input: &str, encoding: EncodingKind) -> Vec<u8> {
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
pub(crate) fn push_wave_from_text(wave: &mut Waveform, regex: &Regex, text: &str) {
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

/// 在字节流中查找 PNG 或 JPEG 起始位置，返回 (偏移, 是否 JPEG)。
pub(crate) fn find_image_start(buf: &[u8]) -> Option<(usize, bool)> {
    const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    let png = find_subslice(buf, PNG_SIG).map(|pos| (pos, false));
    let jpeg = find_subslice(buf, &[0xFF, 0xD8]).map(|pos| (pos, true));
    match (png, jpeg) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    }
}

/// 查找完整图像帧的结束位置（PNG 到 IEND 块结束，JPEG 到 EOI 标记）。
pub(crate) fn find_image_end(buf: &[u8], jpeg: bool) -> Option<usize> {
    if jpeg {
        find_subslice(&buf[2..], &[0xFF, 0xD9]).map(|pos| pos + 4)
    } else {
        find_subslice(buf, b"IEND").map(|pos| pos + 8).filter(|end| *end <= buf.len())

    }
}

/// 校验自定义拆帧配置，返回用户可读的错误提示。
pub(crate) fn custom_frame_config_error(cfg: &CustomConfig) -> Option<String> {
    let header_used = matches!(
        cfg.frame_mode,
        FrameMode::HeaderFooter | FrameMode::LengthField
    );
    if header_used && !cfg.header.trim().is_empty() && parse_hex(&cfg.header).is_err() {
        return Some("帧头 HEX 格式错误".to_string());
    }
    match cfg.frame_mode {
        FrameMode::HeaderFooter => {
            if cfg.footer.trim().is_empty() {
                return Some("帧尾为空，无法拆帧".to_string());
            }
            if parse_hex(&cfg.footer).is_err() {
                return Some("帧尾 HEX 格式错误".to_string());
            }
        }
        FrameMode::FixedLength if cfg.fixed_length == 0 => {
            return Some("帧长必须大于 0".to_string());
        }
        FrameMode::LengthField => {
            if !matches!(cfg.length_size, 1 | 2 | 4) {
                return Some("长度字节只能是 1、2 或 4".to_string());
            }
            if (cfg.length_offset as usize).saturating_add(cfg.length_size as usize) > 1024 * 1024 {
                return Some("长度偏移过大".to_string());
            }
        }
        _ => {}
    }
    None
}

/// 转义 HTML 特殊字符，用于日志导出。
pub(crate) fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_log_time_handles_formats_and_rejects_invalid() {
        let ms = |y, mo, d, h, mi, s| {
            Local
                .with_ymd_and_hms(y, mo, d, h, mi, s)
                .earliest()
                .unwrap()
                .timestamp_millis()
        };
        assert_eq!(parse_log_time("").unwrap(), None);
        assert_eq!(parse_log_time("   ").unwrap(), None);
        assert_eq!(
            parse_log_time("2026-12-25 08:09:10").unwrap(),
            Some(ms(2026, 12, 25, 8, 9, 10))
        );
        assert_eq!(
            parse_log_time("2026-12-25 08:09").unwrap(),
            Some(ms(2026, 12, 25, 8, 9, 0))
        );
        assert_eq!(
            parse_log_time("2026-12-25").unwrap(),
            Some(ms(2026, 12, 25, 0, 0, 0))
        );
        let time_ms = parse_log_time("08:09:10").unwrap().unwrap();
        let time_dt = Local.timestamp_millis_opt(time_ms).earliest().unwrap();
        assert_eq!(time_dt.format("%H:%M:%S").to_string(), "08:09:10");
        assert_eq!(time_dt.date_naive(), Local::now().date_naive());
        let minute_ms = parse_log_time("08:09").unwrap().unwrap();
        assert_eq!(
            Local.timestamp_millis_opt(minute_ms).earliest().unwrap().format("%H:%M:%S").to_string(),
            "08:09:00"
        );
        assert!(parse_log_time("not a time").is_err());
        assert!(parse_log_time("2026-13-40 25:99:99").is_err());
    }

    #[test]
    fn expand_send_template_replaces_known_variables() {
        let dt = Local
            .with_ymd_and_hms(2026, 12, 25, 8, 9, 10)
            .single()
            .unwrap();
        let now_ms = dt.timestamp_millis() + 123;
        let content = "D={{date}} T={{time}} DT={{datetime}} ts={{timestamp}} ms={{ms}} n={{count}}";
        let expanded = expand_send_template(content, 7, now_ms);
        assert_eq!(
            expanded,
            format!(
                "D=2026-12-25 T=08:09:10 DT=2026-12-25 08:09:10 ts={} ms={now_ms} n=7",
                dt.timestamp()
            )
        );
        // 未知占位符原样保留
        assert_eq!(expand_send_template("{{unknown}} {{date}}", 0, now_ms), "{{unknown}} 2026-12-25");
    }
}
