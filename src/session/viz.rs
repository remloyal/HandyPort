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

const IMAGE_ZOOM_MIN: f32 = 0.25;
const IMAGE_ZOOM_MAX: f32 = 32.0;

/// 计算图像在当前视图中的缩放比例（适配视图 × zoom）。
pub(crate) fn image_scale(
    view_w: f32,
    view_h: f32,
    image_w: u32,
    image_h: u32,
    zoom: f32,
) -> f32 {
    if image_w == 0 || image_h == 0 || view_w <= 0.0 || view_h <= 0.0 {
        return 1.0;
    }
    let zoom = zoom.clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX);
    (view_w / image_w as f32).min(view_h / image_h as f32) * zoom
}

/// 限制平移偏移，避免图像被拖出可视范围。
pub(crate) fn image_pan_clamp(
    view_w: f32,
    view_h: f32,
    image_w: u32,
    image_h: u32,
    zoom: f32,
    pan: (f32, f32),
) -> (f32, f32) {
    let scale = image_scale(view_w, view_h, image_w, image_h, zoom);
    let limit_x = ((image_w as f32 * scale - view_w) / 2.0).max(0.0);
    let limit_y = ((image_h as f32 * scale - view_h) / 2.0).max(0.0);
    (pan.0.clamp(-limit_x, limit_x), pan.1.clamp(-limit_y, limit_y))
}

/// 以光标位置为锚点缩放图像视图，返回 (zoom, pan)。cursor 为画布局部坐标。
#[allow(clippy::too_many_arguments)]
pub(crate) fn image_zoom_view(
    view_w: f32,
    view_h: f32,
    image_w: u32,
    image_h: u32,
    zoom: f32,
    pan: (f32, f32),
    cursor: (f32, f32),
    factor: f32,
) -> (f32, (f32, f32)) {
    if image_w == 0 || image_h == 0 || view_w <= 0.0 || view_h <= 0.0 {
        return (zoom.clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX), pan);
    }
    let zoom = zoom.clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX);
    let pan = image_pan_clamp(view_w, view_h, image_w, image_h, zoom, pan);
    let scale = image_scale(view_w, view_h, image_w, image_h, zoom);
    let offset_x = (view_w - image_w as f32 * scale) / 2.0 + pan.0;
    let offset_y = (view_h - image_h as f32 * scale) / 2.0 + pan.1;
    // 光标下的图像坐标在缩放前后保持不动
    let image_x = (cursor.0 - offset_x) / scale;
    let image_y = (cursor.1 - offset_y) / scale;
    let new_zoom = (zoom * factor).clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX);
    let new_scale = image_scale(view_w, view_h, image_w, image_h, new_zoom);
    let new_pan = (
        cursor.0 - image_x * new_scale - (view_w - image_w as f32 * new_scale) / 2.0,
        cursor.1 - image_y * new_scale - (view_h - image_h as f32 * new_scale) / 2.0,
    );
    (
        new_zoom,
        image_pan_clamp(view_w, view_h, image_w, image_h, new_zoom, new_pan),
    )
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

    /// 导出当前曲线为 SVG 矢量图。
    pub fn export_curve_svg(&self) -> String {
        let width = 900.0f32;
        let height = 420.0f32;
        let left = 64.0f32;
        let right = 20.0f32;
        let top = 28.0f32;
        let bottom = 36.0f32;
        let plot_w = (width - left - right).max(1.0);
        let plot_h = (height - top - bottom).max(1.0);
        let mut series: Vec<(String, Vec<f32>)> = Vec::new();
        if self.protocol == Protocol::Custom && !self.channels.is_empty() {
            for channel in &self.channels {
                series.push((
                    channel.name.clone(),
                    channel.samples.iter().copied().collect(),
                ));
            }
        } else if self.wave.len() > 0 {
            series.push((
                "value".to_string(),
                self.wave.samples().iter().copied().collect(),
            ));
        }
        let mut out = String::new();
        out.push_str(&format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"##
        ));
        out.push_str(r##"<rect width="100%" height="100%" fill="#18181b"/>"##);
        out.push_str(&format!(
            r##"<text x="{left}" y="18" fill="#e4e4e7" font-family="sans-serif" font-size="13">{}</text>"##,
            html_escape(&self.title)
        ));
        for i in 0..=4 {
            let y = top + plot_h * i as f32 / 4.0;
            out.push_str(&format!(
                r##"<line x1="{left}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="#2e2e33" stroke-width="1"/>"##,
                width - right
            ));
        }
        let max_len = series.iter().map(|(_, values)| values.len()).max().unwrap_or(0);
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for (_, values) in &series {
            for &value in values {
                if value.is_finite() {
                    min = min.min(value);
                    max = max.max(value);
                }
            }
        }
        if max_len < 2 || !min.is_finite() || !max.is_finite() {
            out.push_str(&format!(
                r##"<text x="{left}" y="{:.1}" fill="#a1a1aa" font-family="sans-serif" font-size="12">No data</text>"##,
                height / 2.0
            ));
        } else {
            if (max - min).abs() < f32::EPSILON {
                min -= 1.0;
                max += 1.0;
            }
            let pad = (max - min) * 0.1;
            let (lo, hi) = (min - pad, max + pad);
            let colors = [
                "#3b82f6", "#22c55e", "#f59e0b", "#ef4444", "#a855f7", "#0891b2",
            ];
            for (index, (name, values)) in series.iter().enumerate() {
                let color = colors[index % colors.len()];
                let mut points = String::new();
                for (sample, &value) in values.iter().enumerate() {
                    if !value.is_finite() {
                        continue;
                    }
                    let x = left + (sample as f32 / (max_len - 1) as f32) * plot_w;
                    let y = top + (1.0 - (value - lo) / (hi - lo)) * plot_h;
                    if !points.is_empty() {
                        points.push(' ');
                    }
                    points.push_str(&format!("{x:.1},{y:.1}"));
                }
                out.push_str(&format!(
                    r##"<polyline fill="none" stroke="{color}" stroke-width="1.5" points="{points}"/>"##
                ));
                if index < 6 {
                    let ly = 18.0 + index as f32 * 14.0;
                    out.push_str(&format!(
                        r##"<text x="{:.1}" y="{ly:.1}" fill="{color}" font-family="sans-serif" font-size="11">{}</text>"##,
                        width - right - 120.0,
                        html_escape(name)
                    ));
                }
            }
            out.push_str(&format!(
                r##"<text x="8" y="{:.1}" fill="#a1a1aa" font-family="monospace" font-size="11">{hi:.3}</text>"##,
                top + 10.0
            ));
            out.push_str(&format!(
                r##"<text x="8" y="{:.1}" fill="#a1a1aa" font-family="monospace" font-size="11">{lo:.3}</text>"##,
                height - bottom
            ));
            out.push_str(&format!(
                r##"<text x="{left}" y="{:.1}" fill="#a1a1aa" font-family="monospace" font-size="11">#0</text>"##,
                height - 12.0
            ));
            out.push_str(&format!(
                r##"<text x="{:.1}" y="{:.1}" fill="#a1a1aa" font-family="monospace" font-size="11">#{}</text>"##,
                width - right - 40.0,
                height - 12.0,
                max_len - 1
            ));
        }
        out.push_str("</svg>\n");
        out
    }

    /// 导出当前频谱为 SVG 矢量图。
    pub fn export_spectrum_svg(&self) -> String {
        let width = 900.0f32;
        let height = 360.0f32;
        let left = 64.0f32;
        let right = 20.0f32;
        let top = 28.0f32;
        let bottom = 36.0f32;
        let plot_w = (width - left - right).max(1.0);
        let plot_h = (height - top - bottom).max(1.0);
        let samples: Vec<f32> = self.wave.samples().iter().copied().collect();
        let (bins, n) =
            crate::spectrum::magnitude_spectrum_window(&samples, 512, self.spectrum_window);
        let max_mag = bins.iter().skip(1).copied().fold(0.0f32, f32::max);
        let mut out = String::new();
        out.push_str(&format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"##
        ));
        out.push_str(r##"<rect width="100%" height="100%" fill="#18181b"/>"##);
        out.push_str(&format!(
            r##"<text x="{left}" y="18" fill="#e4e4e7" font-family="sans-serif" font-size="13">{} - Spectrum</text>"##,
            html_escape(&self.title)
        ));
        for i in 0..=4 {
            let y = top + plot_h * i as f32 / 4.0;
            out.push_str(&format!(
                r##"<line x1="{left}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="#2e2e33" stroke-width="1"/>"##,
                width - right
            ));
        }
        if bins.len() < 2 || max_mag <= 0.0 {
            out.push_str(&format!(
                r##"<text x="{left}" y="{:.1}" fill="#a1a1aa" font-family="sans-serif" font-size="12">No data</text>"##,
                height / 2.0
            ));
        } else {
            let count = bins.len() - 1;
            let step_x = plot_w / count.max(1) as f32;
            let mut points = String::new();
            let mut peak_bin: Option<usize> = None;
            for index in 1..bins.len() {
                if peak_bin.is_none_or(|best| bins[index] > bins[best]) {
                    peak_bin = Some(index);
                }
                let x = left + (index - 1) as f32 * step_x + step_x * 0.5;
                let raw = (bins[index] / max_mag).clamp(0.0, 1.0);
                let value = if self.spectrum_log {
                    let db = 20.0 * (raw + 1e-6).log10();
                    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
                } else {
                    raw
                };
                let y = top + (1.0 - value) * plot_h;
                if !points.is_empty() {
                    points.push(' ');
                }
                points.push_str(&format!("{x:.1},{y:.1}"));
            }
            out.push_str(&format!(
                r##"<polyline fill="none" stroke="#3b82f6" stroke-width="1.5" points="{points}"/>"##
            ));
            if let Some(bin) = peak_bin.filter(|&bin| bin >= 1 && bin < bins.len()) {
                let x = left + (bin - 1) as f32 * step_x + step_x * 0.5;
                let hz = bin as f32 * self.sample_rate_hz as f32 / n as f32;
                out.push_str(&format!(
                    r##"<line x1="{x:.1}" y1="{top:.1}" x2="{x:.1}" y2="{:.1}" stroke="#f59e0b" stroke-width="1" stroke-dasharray="4 3"/>"##,
                    height - bottom
                ));
                out.push_str(&format!(
                    r##"<text x="{:.1}" y="{:.1}" fill="#f59e0b" font-family="sans-serif" font-size="11">Peak {hz:.1} Hz</text>"##,
                    (x + 6.0).min(width - right - 120.0).max(left),
                    top + 12.0
                ));
            }
        }
        out.push_str(&format!(
            r##"<text x="{left}" y="{:.1}" fill="#a1a1aa" font-family="monospace" font-size="11">0 Hz</text>"##,
            height - 12.0
        ));
        out.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" fill="#a1a1aa" font-family="monospace" font-size="11">{:.1} Hz</text>"##,
            width - right - 80.0,
            height - 12.0,
            self.sample_rate_hz as f32 / 2.0
        ));
        out.push_str("</svg>\n");
        out
    }

    pub fn clear_image(&mut self) {
        self.image_buf.clear();
        self.image_frame.clear();
        self.image_decoded = None;
        self.image_frames = 0;
        self.image_original = None;
        self.image_zoom = 1.0;
        self.image_pan = (0.0, 0.0);
        self.image_drag = None;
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

    /// 把当前图像帧保存为 PNG 文件。
    pub fn save_image_png(&self, path: &std::path::Path) -> Result<(), String> {
        if !self.image_has_frame() {
            return Err("没有完整图像帧".to_string());
        }
        let (width, height) = self.image_dims();
        let format = self.image_effective_format();
        let mut img = image::RgbImage::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let (r, g, b) = image_pixel_rgb(&self.image_frame, format, (y * width + x) as usize)
                    .unwrap_or((0, 0, 0));
                img.put_pixel(x, y, image::Rgb([r, g, b]));
            }
        }
        img.save(path).map_err(|e| e.to_string())
    }

    /// 保存压缩图像的原始压缩帧字节（PNG/JPEG 原样写入）。
    pub fn save_image_original(&self, path: &std::path::Path) -> Result<(), String> {
        let bytes = self
            .image_original
            .as_ref()
            .ok_or_else(|| "没有原始压缩图像".to_string())?;
        std::fs::write(path, bytes).map_err(|e| e.to_string())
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
            self.image_frames += 1;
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
                    self.image_original = Some(frame);
                    self.image_frames += 1;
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
