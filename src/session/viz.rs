use super::*;

/// 自定义拆帧的缓冲上限与最大帧长。
const MAX_CUSTOM_BUF: usize = MAX_CUSTOM_FRAME + 64 * 1024;
const MAX_CUSTOM_FRAME: usize = 1024 * 1024;

/// 按字节序读取长度字段（1/2/4 字节）。
fn length_value(raw: &[u8], big_endian: bool) -> i64 {
    match raw.len() {
        1 => raw[0] as i64,
        4 => {
            let bytes = [raw[0], raw[1], raw[2], raw[3]];
            if big_endian {
                u32::from_be_bytes(bytes) as i64
            } else {
                u32::from_le_bytes(bytes) as i64
            }
        }
        _ => {
            let bytes = [raw[0], raw[1]];
            if big_endian {
                u16::from_be_bytes(bytes) as i64
            } else {
                u16::from_le_bytes(bytes) as i64
            }
        }
    }
}

/// 校验整帧末尾的校验字节，返回 (是否通过, 期望值, 实际值)。
fn verify_frame_checksum(frame: &[u8], custom: &CustomConfig) -> (bool, Vec<u8>, Vec<u8>) {
    let n = match custom.checksum_kind {
        ChecksumKind::Crc16 => 2,
        ChecksumKind::Crc32 => 4,
        ChecksumKind::Sum8 => 1,
    };
    let data_len = frame.len().saturating_sub(n);
    let data = &frame[..data_len];
    let expected = match custom.checksum_kind {
        ChecksumKind::Crc16 => {
            let crc = crate::modbus::crc16(data);
            if custom.checksum_big_endian {
                crc.to_be_bytes().to_vec()
            } else {
                crc.to_le_bytes().to_vec()
            }
        }
        ChecksumKind::Crc32 => {
            let crc = crc32(data);
            if custom.checksum_big_endian {
                crc.to_be_bytes().to_vec()
            } else {
                crc.to_le_bytes().to_vec()
            }
        }
        ChecksumKind::Sum8 => vec![data.iter().fold(0u8, |acc, b| acc.wrapping_add(*b))],
    };
    let actual = frame[data_len..].to_vec();
    // 帧长不足校验字节 + 至少 1 字节数据时一律视为失败
    let ok = frame.len() >= n + 1 && actual == expected;
    (ok, expected, actual)
}

/// 把缓冲对齐到帧头：找到则丢弃前面的垃圾；找不到则保留可能被截断的帧头尾部。
fn align_to_header(buf: &mut Vec<u8>, header: &[u8]) -> bool {
    if header.is_empty() {
        return true;
    }
    match find_subslice(buf, header) {
        Some(pos) => {
            if pos > 0 {
                buf.drain(..pos);
            }
            true
        }
        None => {
            let keep = header.len() - 1;
            if buf.len() > keep {
                let drop = buf.len() - keep;
                buf.drain(..drop);
            }
            false
        }
    }
}

/// 以光标位置为锚点缩放视图，返回 (zoom, pan)。
pub(crate) fn curve_zoom_view(zoom: f32, pan: f32, cursor_frac: f32, factor: f32) -> (f32, f32) {
    let zoom = zoom.clamp(1.0, 50.0);
    let span = 1.0 / zoom;
    let pan = pan.clamp(0.0, 1.0 - span);
    let cursor_frac = cursor_frac.clamp(0.0, 1.0);
    let data_pos = pan + cursor_frac * span;
    let new_zoom = (zoom * factor).clamp(1.0, 50.0);
    let new_span = 1.0 / new_zoom;
    let new_pan = (data_pos - cursor_frac * new_span).clamp(0.0, 1.0 - new_span);
    (new_zoom, new_pan)
}

/// 按光标横向移动量平移视图，返回新的 pan。
pub(crate) fn curve_pan_by(zoom: f32, pan: f32, delta_frac: f32) -> f32 {
    let span = 1.0 / zoom.clamp(1.0, 50.0);
    (pan - delta_frac * span).clamp(0.0, 1.0 - span)
}

impl Session {
    pub fn numeric_viz(&self) -> bool {
        matches!(self.viz, VizMode::Curve | VizMode::Values | VizMode::Spectrum)
    }

    pub fn clear_numeric_data(&mut self) {
        self.wave.clear();
        self.custom_last_fields.clear();
        self.channels.clear();
        self.curve_zoom = 1.0;
        self.curve_pan = 0.0;
        self.curve_drag_x = None;
        self.curve_hover_x = None;
    }

    pub(crate) fn push_channel(&mut self, name: &str, value: f32) {
        if let Some(channel) = self.channels.iter_mut().find(|c| c.name == name) {
            if channel.samples.len() >= 512 {
                channel.samples.pop_front();
            }
            channel.samples.push_back(value);
        } else {
            let mut samples = VecDeque::new();
            samples.push_back(value);
            self.channels.push(WaveChannel {
                name: name.to_string(),
                samples,
            });
        }
    }

    /// 导出当前曲线数据为 CSV 文本。
    pub fn export_csv_text(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        if !self.channels.is_empty() {
            let header: Vec<&str> = self
                .channels
                .iter()
                .map(|c| c.name.as_str())
                .collect();
            lines.push(format!("sample,{}", header.join(",")));
            let max_len = self
                .channels
                .iter()
                .map(|c| c.samples.len())
                .max()
                .unwrap_or(0);
            for index in 0..max_len {
                let mut row = vec![index.to_string()];
                for channel in &self.channels {
                    let len = channel.samples.len();
                    let value = if index < len {
                        csv_number(channel.samples[index])
                    } else {
                        String::new()
                    };
                    row.push(value);
                }
                lines.push(row.join(","));
            }
        } else {
            lines.push("sample,value".to_string());
            for (index, value) in self.wave.samples().iter().enumerate() {
                lines.push(format!("{index},{}", csv_number(*value)));
            }
        }
        let mut out = lines.join("\r\n");
        out.push_str("\r\n");
        out
    }

    /// 导出当前频谱数据为 CSV（频率 Hz 与幅度，带 UTF-8 BOM）。
    pub fn export_spectrum_csv(&self) -> String {
        let samples: Vec<f32> = self.wave.samples().iter().copied().collect();
        let (bins, n) =
            crate::spectrum::magnitude_spectrum_window(&samples, 512, self.spectrum_window);
        let mut out = String::with_capacity(bins.len() * 32 + 32);
        out.push('\u{feff}');
        out.push_str("频率(Hz),幅度\r\n");
        let rate = self.sample_rate_hz as f32;
        for (bin, &magnitude) in bins.iter().enumerate() {
            let hz = bin as f32 * rate / n as f32;
            out.push_str(&format!("{},{}\r\n", csv_number(hz), csv_number(magnitude)));
        }
        out
    }

    pub fn clear_image(&mut self) {
        self.image_buf.clear();
        self.image_frame.clear();
        self.image_decoded = None;
    }

    /// 实际用于显示的像素格式：压缩流解码后按 RGB888 存储。
    pub fn image_effective_format(&self) -> ImageFormat {
        match self.image.format {
            ImageFormat::Compressed => ImageFormat::Rgb888,
            other => other,
        }
    }

    /// 当前图像的宽高：压缩流取解码结果，原始格式取配置值。
    pub fn image_dims(&self) -> (u32, u32) {
        if self.image.format == ImageFormat::Compressed {
            self.image_decoded.unwrap_or((0, 0))
        } else {
            (self.image.width, self.image.height)
        }
    }

    pub fn image_has_frame(&self) -> bool {
        let (width, height) = self.image_dims();
        if width == 0 || height == 0 {
            return false;
        }
        let need = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(self.image_effective_format().bytes_per_pixel());
        self.image_frame.len() >= need
    }

    /// 导入已保存的日志文本：RX/TX 行还原为字节重新写入日志，RX 会按当前协议重新解析并进入可视化。
    /// 返回 (导入的 RX/TX 条数, 其中 RX 条数)。
    pub fn import_log_text(&mut self, text: &str) -> (usize, usize) {
        let mut records: Vec<(String, String)> = Vec::new();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.starts_with('[') {
                if let Some(pos) = line.find("] ") {
                    let rest = &line[pos + 2..];
                    let (tag, body) = match rest.split_once("  ") {
                        Some((tag, body)) => (tag.to_string(), body.to_string()),
                        None => (rest.to_string(), String::new()),
                    };
                    records.push((tag, body));
                    continue;
                }
            }
            if let Some(last) = records.last_mut() {
                if !last.1.is_empty() {
                    last.1.push('\n');
                }
                last.1.push_str(line);
            }
        }
        let mut total = 0usize;
        let mut rx_count = 0usize;
        for (tag, body) in records {
            if tag.starts_with("RX") {
                let bytes = parse_import_body(&body);
                if !bytes.is_empty() {
                    self.on_rx(bytes, parse_tag_id(&tag, "RX"));
                    total += 1;
                    rx_count += 1;
                }
            } else if tag.starts_with("TX") {
                let bytes = parse_import_body(&body);
                if !bytes.is_empty() {
                    self.push_entry(EntryKind::Tx, bytes, parse_tag_id(&tag, "TX"));
                    total += 1;
                }
            }
        }
        (total, rx_count)
    }

    /// 把当前图像帧保存为 24 位 BMP 文件。
    pub fn save_image_bmp(&self, path: &std::path::Path) -> Result<(), String> {
        if !self.image_has_frame() {
            return Err("没有完整图像帧".to_string());
        }
        let (width, height) = self.image_dims();
        let width = width as usize;
        let height = height as usize;
        let format = self.image_effective_format();
        let row_pad = (4 - (width * 3) % 4) % 4;
        let row_size = width * 3 + row_pad;
        let pixel_size = row_size * height;
        let file_size = 54 + pixel_size;
        let mut out = Vec::with_capacity(file_size);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(file_size as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(pixel_size as u32).to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for y in (0..height).rev() {
            for x in 0..width {
                let (r, g, b) = image_pixel_rgb(&self.image_frame, format, y * width + x)
                .unwrap_or((0, 0, 0));
                out.push(b);
                out.push(g);
                out.push(r);
            }
            out.extend(std::iter::repeat_n(0u8, row_pad));
        }
        std::fs::write(path, out).map_err(|e| e.to_string())
    }

    pub fn image_buf_len(&self) -> usize {
        self.image_buf.len()
    }

    pub(crate) fn image_feed(&mut self, bytes: &[u8]) {
        if self.image.format == ImageFormat::Compressed {
            self.compressed_image_feed(bytes);
            return;
        }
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

    /// 从压缩流缓冲中提取完整 PNG/JPEG 帧并解码为 RGB888。
    fn compressed_image_feed(&mut self, bytes: &[u8]) {
        self.image_buf.extend_from_slice(bytes);
        loop {
            let Some((start, jpeg)) = find_image_start(&self.image_buf) else {
                // 保留末尾几个字节，避免图像头跨两次接收被丢弃
                if self.image_buf.len() > 8 {
                    let keep = self.image_buf.len() - 8;
                    self.image_buf.drain(..keep);
                }
                break;
            };
            if start > 0 {
                self.image_buf.drain(..start);
            }
            let Some(end) = find_image_end(&self.image_buf, jpeg) else {
                if self.image_buf.len() > 8 * 1024 * 1024 {
                    self.image_buf.clear();
                }
                break;
            };
            let frame: Vec<u8> = self.image_buf.drain(..end).collect();
            match image::load_from_memory(&frame) {
                Ok(decoded) => {
                    let rgb = decoded.to_rgb8();
                    self.image_decoded = Some((rgb.width(), rgb.height()));
                    self.image_frame = rgb.into_raw();
                }
                Err(e) => {
                    self.last_error = Some(format!("图像解码失败: {e}"));
                }
            }
        }
    }

}

impl Session {
    pub fn reset_protocol(&mut self) {
        self.modbus_rx.reset();
        self.modbus_tx.reset();
        self.modbus_slave_rx.reset();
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

    pub(crate) fn custom_feed(&mut self, data: Vec<u8>) {
        self.custom_buf.extend_from_slice(&data);
        match self.custom.frame_mode {
            FrameMode::Separator => self.custom_feed_separator(),
            FrameMode::FixedLength => self.custom_feed_fixed(),
            FrameMode::HeaderFooter => self.custom_feed_header_footer(),
            FrameMode::LengthField => self.custom_feed_length(),
        }
    }

    fn custom_feed_separator(&mut self) {
        let sep = decode_separator(&self.custom.frame_sep, self.encoding);
        if sep.is_empty() {
            let frame = std::mem::take(&mut self.custom_buf);
            self.custom_frame(&frame, &frame);
            return;
        }
        while let Some(pos) = find_subslice(&self.custom_buf, &sep) {
            let frame: Vec<u8> = self.custom_buf[..pos].to_vec();
            self.custom_buf.drain(..pos + sep.len());
            self.custom_frame(&frame, &frame);
        }
        if self.custom_buf.len() > 16 * 1024 {
            let frame = std::mem::take(&mut self.custom_buf);
            self.custom_frame(&frame, &frame);
        }
    }

    /// 固定长度拆帧：不足一帧的尾部保留到下次接收。
    fn custom_feed_fixed(&mut self) {
        let size = self.custom.fixed_length.clamp(1, 65_536) as usize;
        while self.custom_buf.len() >= size {
            let frame: Vec<u8> = self.custom_buf.drain(..size).collect();
            self.custom_frame(&frame, &frame);
        }
    }

    /// 帧头帧尾拆帧：帧尾为空时无法判断帧结束，只保留缓冲等待配置修正。
    fn custom_feed_header_footer(&mut self) {
        let header = parse_hex(&self.custom.header).unwrap_or_default();
        let footer = parse_hex(&self.custom.footer).unwrap_or_default();
        if footer.is_empty() {
            self.trim_custom_buf();
            return;
        }
        loop {
            if !align_to_header(&mut self.custom_buf, &header) {
                break;
            }
            match find_subslice(&self.custom_buf[header.len()..], &footer) {
                Some(pos) => {
                    let payload_end = header.len() + pos;
                    let end = payload_end + footer.len();
                    let frame: Vec<u8> = self.custom_buf.drain(..end).collect();
                    self.custom_frame(&frame, &frame[header.len()..payload_end]);
                }
                None => break,
            }
        }
        self.trim_custom_buf();
    }

    /// 长度字段拆帧：按帧内长度值计算总帧长，长度非法时丢弃字节重新同步。
    fn custom_feed_length(&mut self) {
        let header = parse_hex(&self.custom.header).unwrap_or_default();
        let size = match self.custom.length_size {
            1 => 1,
            4 => 4,
            _ => 2,
        };
        let field_start = self.custom.length_offset as usize;
        let field_end = match field_start.checked_add(size) {
            Some(end) if end <= MAX_CUSTOM_FRAME => end,
            _ => {
                self.custom_buf.clear();
                return;
            }
        };
        let adjust = self.custom.length_adjust as i64;
        let mut skip = 0usize;
        loop {
            if !header.is_empty() {
                if skip > 0 {
                    self.custom_buf.drain(..skip);
                    skip = 0;
                }
                if !align_to_header(&mut self.custom_buf, &header) {
                    break;
                }
            }
            let available = &self.custom_buf[skip..];
            if available.len() < field_end {
                break;
            }
            let raw = &available[field_start..field_end];
            let total = length_value(raw, self.custom.length_big_endian) + adjust;
            // 总帧长至少覆盖帧头与长度字段（length_offset 已含帧头）
            let min_len = header.len().max(field_end) as i64;
            if total < min_len || total > MAX_CUSTOM_FRAME as i64 {
                if header.is_empty() {
                    skip += 1;
                    if skip >= self.custom_buf.len() {
                        break;
                    }
                } else {
                    // 有帧头时丢弃首字节，下轮重新对齐帧头
                    self.custom_buf.remove(0);
                }
                continue;
            }
            let total = total as usize;
            if available.len() < total {
                break;
            }
            let frame = self.custom_buf[skip..skip + total].to_vec();
            let payload_start = field_end.max(header.len()).min(frame.len());
            self.custom_buf.drain(..skip + total);
            skip = 0;
            self.custom_frame(&frame, &frame[payload_start..]);
        }
        if skip > 0 {
            self.custom_buf.drain(..skip);
        }
        self.trim_custom_buf();
    }

    fn trim_custom_buf(&mut self) {
        if self.custom_buf.len() > MAX_CUSTOM_BUF {
            let drop = self.custom_buf.len() - MAX_CUSTOM_BUF;
            self.custom_buf.drain(..drop);
        }
    }

    pub(crate) fn custom_frame(&mut self, frame_bytes: &[u8], payload: &[u8]) {
        if frame_bytes.is_empty() {
            return;
        }
        let mut checksum_failed = false;
        if self.custom.checksum_enabled {
            let (ok, expected, actual) = verify_frame_checksum(frame_bytes, &self.custom);
            if !ok {
                self.push_note(
                    format!(
                        "自定义帧校验失败: 期望 {}, 实际 {}",
                        format_hex_inline(&expected),
                        format_hex_inline(&actual)
                    ),
                    EntryKind::Error,
                );
                if self.custom.checksum_drop {
                    return;
                }
                checksum_failed = true;
            }
        }
        let text = decode_text(payload, self.encoding);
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
        self.push_entry_ex(
            EntryKind::Rx,
            frame_bytes.to_vec(),
            report_id,
            highlighted || checksum_failed,
        );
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
                for (name, value) in &fields {
                    if let Ok(parsed) = value.trim().parse::<f32>() {
                        if parsed.is_finite() {
                            self.push_channel(name, parsed);
                        }
                    }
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
                self.channels.clear();
            }
        }
    }

    /// 按当前规则从全部接收日志重建波形（用于开启波形、切换规则或编码后回填）。
    pub fn rebuild_wave_from_log(&mut self) {
        self.wave.clear();
        self.channels.clear();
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
            let mut new_channels: Vec<WaveChannel> = Vec::new();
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
                    for (name, value) in &fields {
                        if let Ok(parsed) = value.trim().parse::<f32>() {
                            if parsed.is_finite() {
                                if let Some(channel) =
                                    new_channels.iter_mut().find(|c| c.name == *name)
                                {
                                    if channel.samples.len() >= 512 {
                                        channel.samples.pop_front();
                                    }
                                    channel.samples.push_back(parsed);
                                } else {
                                    let mut samples = VecDeque::new();
                                    samples.push_back(parsed);
                                    new_channels.push(WaveChannel {
                                        name: name.clone(),
                                        samples,
                                    });
                                }
                            }
                        }
                    }
                    last_fields = Some(fields);
                }
            }
            if last_fields.is_some() {
                self.custom_last_fields = last_fields.unwrap_or_default();
            }
            self.channels = new_channels;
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

}
