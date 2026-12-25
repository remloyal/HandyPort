use cpui::{Color, FileDialog, Font, Rect, Sizing, Theme, Ui};

use crate::i18n::tr;
use crate::session::{
    ImageFormat, Protocol, Session, curve_pan_by, curve_zoom_view, image_pan_clamp,
    image_pixel_rgb, image_scale, image_zoom_view,
};
use crate::spectrum::{SpectrumWindow, magnitude_spectrum_window};

pub(crate) fn series_color(theme: &Theme, index: usize) -> Color {
    let palette = [
        theme.accent,
        theme.success,
        theme.warning,
        theme.danger,
        Color::hex(0xa855f7),
        Color::hex(0x0891b2),
    ];
    palette[index % palette.len()]
}

/// 曲线数据源：自定义解析协议优先用多字段通道，否则用单一波形样本。
pub(crate) fn curve_series(session: &Session) -> Vec<(String, Vec<f32>)> {
    if session.protocol == Protocol::Custom && !session.channels.is_empty() {
        return session
            .channels
            .iter()
            .map(|channel| {
                (
                    channel.name.clone(),
                    channel.samples.iter().copied().collect(),
                )
            })
            .collect();
    }
    if session.wave.len() == 0 {
        return Vec::new();
    }
    vec![(
        tr("数值", "Value").to_string(),
        session.wave.samples().iter().copied().collect(),
    )]
}

pub(crate) fn curve_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    pending_export_csv: &mut Option<usize>,
    pending_export_curve_svg: &mut Option<usize>,
) {
    let theme = ui.theme();
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text(tr("曲线绘图器", "Curve Plotter")).text_sm().muted();
            if session.protocol == Protocol::Custom {
                let text = if !session.channels.is_empty() {
                    format!(
                        "{} {} {}",
                        tr("多字段曲线", "Multi-field curves:"),
                        session.channels.len(),
                        tr("条", "series")
                    )
                } else {
                    let field = if session.custom.plot_field.trim().is_empty() {
                        tr("首个数值字段", "First numeric field").to_string()
                    } else {
                        session.custom.plot_field.trim().to_string()
                    };
                    format!("{}: {field}", tr("取自自定义解析字段", "From custom parsed field"))
                };
                ui.text(text).text_sm().muted();
            } else {
                let presets = [
                    (0u8, tr("所有数值", "All numbers")),
                    (1, tr("电压 (V 后缀)", "Voltage (V suffix)")),
                    (2, tr("电压 (关键字)", "Voltage (keyword)")),
                    (3, tr("自定义正则", "Custom regex")),
                ];
                if ui
                    .select(&mut session.wave_preset, &presets)
                    .w(150)
                    .tooltip(tr(
                        "从接收日志文本中提取数值的规则",
                        "Rule for extracting numbers from received log text",
                    ))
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
                        .placeholder(tr(
                            "正则表达式，取第 1 个捕获组",
                            "Regex, uses capture group 1",
                        ))
                        .submitted();
                    let apply = ui.button(tr("应用", "Apply")).small().clicked();
                    if submitted || apply {
                        session.apply_wave_rule();
                    }
                }
                if let Some(err) = &session.wave_rule_error {
                    ui.text(err).text_sm().text_color(theme.danger);
                }
            }
            if ui.button(tr("清空", "Clear")).small().clicked() {
                session.clear_numeric_data();
            }
            if ui
                .button(tr("导出 CSV", "Export CSV"))
                .small()
                .tooltip(tr(
                    "把当前曲线数据导出为 CSV 文件",
                    "Export current curve data as a CSV file",
                ))
                .clicked()
            {
                *pending_export_csv = Some(session.id);
                ui.show_file_dialog(
                    "export_csv",
                    FileDialog::save_file()
                        .filter(tr("CSV 文件", "CSV files"), &["csv"])
                        .file_name("curve.csv"),
                );
            }
            if ui
                .button(tr("导出 SVG", "Export SVG"))
                .small()
                .tooltip(tr(
                    "把当前曲线导出为 SVG 矢量图",
                    "Export current curve as an SVG vector image",
                ))
                .clicked()
            {
                *pending_export_curve_svg = Some(session.id);
                ui.show_file_dialog(
                    "export_curve_svg",
                    FileDialog::save_file()
                        .filter(tr("SVG 图像", "SVG image"), &["svg"])
                        .file_name("curve.svg"),
                );
            }
            if ui.button(tr("重置视图", "Reset View")).small().clicked() {
                session.curve_zoom = 1.0;
                session.curve_pan = 0.0;
                session.curve_drag_x = None;
                session.curve_hover_x = None;
            }
            if session.curve_zoom > 1.01 {
                ui.text(format!("×{:.1}", session.curve_zoom))
                    .text_sm()
                    .mono();
            }
            ui.text(tr(
                "滚轮缩放 · 拖动平移 · 双击重置",
                "Scroll to zoom · Drag to pan · Double-click to reset",
            ))
            .text_sm()
            .muted();
            if let Some((min, max)) = session.wave.range() {
                ui.text(format!(
                    "{} {}  {} {}  {} {}  {} {}",
                    tr("样本", "Samples"),
                    session.wave.len(),
                    tr("最新", "Last"),
                    fmt_number(session.wave.last().unwrap_or(0.0)),
                    tr("最小", "Min"),
                    fmt_number(min),
                    tr("最大", "Max"),
                    fmt_number(max)
                ))
                .text_sm()
                .mono();
            } else if !session.channels.is_empty() {
                let max_samples = session
                    .channels
                    .iter()
                    .map(|c| c.samples.len())
                    .max()
                    .unwrap_or(0);
                ui.text(format!(
                    "{} {}  {} {}",
                    tr("通道", "Channels"),
                    session.channels.len(),
                    tr("样本", "Samples"),
                    max_samples
                ))
                .text_sm()
                .mono();
            } else {
                ui.text(tr("等待数值样本…", "Waiting for numeric samples…"))
                    .text_sm()
                    .muted();
            }
        });

    let series = curve_series(session);
    let colors: Vec<Color> = (0..series.len())
        .map(|index| series_color(&theme, index))
        .collect();
    if !series.is_empty() && (session.protocol == Protocol::Custom || series.len() > 1) {
        ui.row()
            .w_fill()
            .gap(10.0)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                for (index, (name, values)) in series.iter().enumerate() {
                    ui.row().gap(4.0).items_center().children(|ui| {
                        ui.text("●").text_sm().text_color(colors[index]);
                        let latest = values
                            .last()
                            .map(|value| fmt_number(*value))
                            .unwrap_or_else(|| "-".to_string());
                        ui.text(format!("{name}: {latest}"))
                            .text_sm()
                            .mono();
                    });
                }
            });
    }

    // 输入和视图状态先复制到局部变量，避免 paint 闭包与 session 可变借用冲突
    let input_pointer = ui.input().pointer;
    let input_scroll = ui.input().scroll;
    let input_pressed = ui.input().pressed;
    let input_down = ui.input().down;
    let input_released = ui.input().released;
    let zoom = session.curve_zoom.clamp(1.0, 50.0);
    let span = 1.0 / zoom;
    let pan = session.curve_pan.clamp(0.0, 1.0 - span);
    let hover_x = session.curve_hover_x;

    let response = ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
        let (w, h) = p.size();
        let theme = *p.theme();
        p.rect(Rect::new(0.0, 0.0, w, h), theme.surface);
        if w <= 2.0 || h <= 2.0 {
            return;
        }
        let font = Font::ui(11.0);
        let max_len = series
            .iter()
            .map(|(_, values)| values.len())
            .max()
            .unwrap_or(0);
        if max_len < 2 {
            p.text(
                font,
                (10.0, 10.0),
                tr("等待数值样本…", "Waiting for numeric samples…"),
                theme.muted_foreground,
            );
            return;
        }
        for i in 1..4 {
            let y = h * i as f32 / 4.0;
            p.line((0.0, y), (w, y), 1.0, theme.border);
            let x = w * i as f32 / 4.0;
            p.line((x, 0.0), (x, h), 1.0, theme.border);
        }
        let start_f = pan * (max_len - 1) as f32;
        let end_f = (pan + span) * (max_len - 1) as f32;
        let denom = (end_f - start_f).max(1e-6);
        let x_of = |index: f32| (((index - start_f) / denom) * w).clamp(0.0, w);
        let first = start_f.floor().max(0.0) as usize;
        let last = end_f.ceil().min((max_len - 1) as f32).max(0.0) as usize;
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for (_, values) in &series {
            for index in first..=last {
                if let Some(&value) = values.get(index) {
                    if value.is_finite() {
                        min = min.min(value);
                        max = max.max(value);
                    }
                }
            }
        }
        if !min.is_finite() || !max.is_finite() {
            return;
        }
        if (max - min).abs() < f32::EPSILON {
            min -= 1.0;
            max += 1.0;
        }
        let padding = (max - min) * 0.1;
        let (lo, hi) = (min - padding, max + padding);
        let top = 8.0;
        let plot_h = (h - 16.0).max(1.0);
        let y_of = |value: f32| top + (1.0 - (value - lo) / (hi - lo)) * plot_h;
        for (series_index, (_, values)) in series.iter().enumerate() {
            let color = colors[series_index];
            let mut previous: Option<(f32, f32)> = None;
            for index in first..=last {
                let Some(&value) = values.get(index) else {
                    previous = None;
                    continue;
                };
                if !value.is_finite() {
                    previous = None;
                    continue;
                }
                let point = (x_of(index as f32), y_of(value));
                if let Some(from) = previous {
                    p.line(from, point, 1.5, color);
                }
                previous = Some(point);
            }
        }
        let hi_label = format!("{:.3}", hi);
        let hi_w = p.measure(font, &hi_label);
        p.text(
            font,
            ((w - hi_w - 8.0).max(8.0), 4.0),
            hi_label,
            theme.muted_foreground,
        );
        p.text(font, (8.0, h - 16.0), format!("{:.3}", lo), theme.muted_foreground);
        let end_label = format!("#{last}");
        let end_w = p.measure(font, &end_label);
        p.text(font, (56.0, h - 16.0), format!("#{first}"), theme.muted_foreground);
        p.text(
            font,
            ((w - end_w - 8.0).max(56.0), h - 16.0),
            end_label,
            theme.muted_foreground,
        );
        // 悬停十字线 + 当前样本读数
        if let Some(hx) = hover_x {
            if hx > 0.0 && hx < w {
                p.line((hx, 0.0), (hx, h), 1.0, theme.muted_foreground);
                let sample = (start_f + (hx / w) * denom)
                    .round()
                    .clamp(0.0, (max_len - 1) as f32) as usize;
                let mut line = 0usize;
                for (series_index, (name, values)) in series.iter().enumerate() {
                    if line >= 6 {
                        break;
                    }
                    let Some(&value) = values.get(sample) else {
                        continue;
                    };
                    if !value.is_finite() {
                        continue;
                    }
                    let color = colors[series_index];
                    p.circle((x_of(sample as f32), y_of(value)), 2.5, 1.0, color);
                    let text = if line == 0 {
                        format!(
                            "{} #{sample}  {name}={}",
                            tr("样本", "Sample"),
                            fmt_number(value)
                        )
                    } else {
                        format!("{name}={}", fmt_number(value))
                    };
                    p.text(font, (8.0, 4.0 + 14.0 * line as f32), text, color);
                    line += 1;
                }
            }
        }
    });
    let rect = response.rect();
    let inside = input_pointer.is_some_and(|(px, py)| rect.contains(px, py));
    if inside {
        let (px, _) = input_pointer.unwrap();
        let local_x = (px - rect.x).clamp(0.0, rect.w);
        session.curve_hover_x = Some(local_x);
        if input_scroll != 0.0 && rect.w > 1.0 {
            let factor = if input_scroll < 0.0 { 1.15 } else { 1.0 / 1.15 };
            let (new_zoom, new_pan) = curve_zoom_view(
                session.curve_zoom,
                session.curve_pan,
                (local_x / rect.w).clamp(0.0, 1.0),
                factor,
            );
            session.curve_zoom = new_zoom;
            session.curve_pan = new_pan;
        }
        if input_pressed {
            session.curve_drag_x = Some(local_x);
        }
        if input_down && !input_released {
            if let Some(prev) = session.curve_drag_x {
                let delta = (local_x - prev) / rect.w.max(1.0);
                session.curve_pan = curve_pan_by(session.curve_zoom, session.curve_pan, delta);
                session.curve_drag_x = Some(local_x);
            }
        } else {
            session.curve_drag_x = None;
        }
        if response.double_clicked() {
            session.curve_zoom = 1.0;
            session.curve_pan = 0.0;
            session.curve_drag_x = None;
        }
    } else {
        session.curve_hover_x = None;
        if !input_down || input_released {
            session.curve_drag_x = None;
        }
    }
}

pub(crate) fn values_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let mut cards: Vec<(String, String)> = Vec::new();
    let from_custom = session.protocol == Protocol::Custom && !session.custom_last_fields.is_empty();
    if from_custom {
        cards = session.custom_last_fields.clone();
    } else if let Some((min, max)) = session.wave.range() {
        cards.push((
            tr("最新值", "Latest").to_string(),
            fmt_number(session.wave.last().unwrap_or(0.0)),
        ));
        cards.push((tr("最小值", "Min").to_string(), fmt_number(min)));
        cards.push((tr("最大值", "Max").to_string(), fmt_number(max)));
        cards.push((tr("样本数", "Samples").to_string(), session.wave.len().to_string()));
    }
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text(tr("数值显示", "Values")).text_sm().muted();
            if ui.button(tr("清空", "Clear")).small().clicked() {
                session.clear_numeric_data();
            }
            if from_custom {
                ui.text(tr("来自自定义解析字段", "From custom parsed fields"))
                    .text_sm()
                    .muted();
            } else {
                ui.text(tr(
                    "取波形数值样本（按当前协议/规则提取）",
                    "Waveform numeric samples (extracted by current protocol/rule)",
                ))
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
                ui.text(tr("等待数值…", "Waiting for values…")).muted();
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

pub(crate) fn spectrum_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    pending_export_spectrum: &mut Option<usize>,
    pending_export_spectrum_svg: &mut Option<usize>,
) {
    let samples: Vec<f32> = session.wave.samples().iter().copied().collect();
    let (bins, n) = magnitude_spectrum_window(&samples, 512, session.spectrum_window);
    let log_scale = session.spectrum_log;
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
            ui.text(tr("频谱图", "Spectrum")).text_sm().muted();
            ui.text(tr("采样率", "Sample Rate")).text_sm().muted();
            ui.number_input(&mut session.sample_rate_hz, 1..=1_000_000)
                .w(86)
                .tooltip(tr(
                    "用于把频点换算成频率（Hz）",
                    "Used to convert bins to frequency (Hz)",
                ));
            ui.text("Hz").text_sm().muted();
            let windows = [
                (SpectrumWindow::Hann, tr("窗: 汉宁", "Window: Hann")),
                (SpectrumWindow::Hamming, tr("窗: 海明", "Window: Hamming")),
                (SpectrumWindow::Blackman, "Window: Blackman"),
                (SpectrumWindow::Rect, tr("窗: 矩形", "Window: Rect")),
            ];
            ui.select(&mut session.spectrum_window, &windows)
                .w(124)
                .tooltip(tr(
                    "FFT 加窗类型：减少频谱泄漏",
                    "FFT window type: reduces spectral leakage",
                ));
            ui.checkbox(&mut session.spectrum_log, tr("对数幅度", "Log Magnitude"))
                .tooltip(tr("以 dB 刻度显示幅度（0 ~ -60dB）", "Show magnitude in dB (0 to -60 dB)"));
            if ui.button(tr("清空", "Clear")).small().clicked() {
                session.wave.clear();
            }
            if ui
                .button(tr("导出 CSV", "Export CSV"))
                .small()
                .tooltip(tr(
                    "把当前频谱数据导出为 CSV 文件",
                    "Export current spectrum data as a CSV file",
                ))
                .clicked()
            {
                *pending_export_spectrum = Some(session.id);
                ui.show_file_dialog(
                    "export_spectrum_csv",
                    FileDialog::save_file()
                        .filter(tr("CSV 文件", "CSV files"), &["csv"])
                        .file_name("spectrum.csv"),
                );
            }
            if ui
                .button(tr("导出 SVG", "Export SVG"))
                .small()
                .tooltip(tr(
                    "把当前频谱导出为 SVG 矢量图",
                    "Export current spectrum as an SVG vector image",
                ))
                .clicked()
            {
                *pending_export_spectrum_svg = Some(session.id);
                ui.show_file_dialog(
                    "export_spectrum_svg",
                    FileDialog::save_file()
                        .filter(tr("SVG 图像", "SVG image"), &["svg"])
                        .file_name("spectrum.svg"),
                );
            }
            if bins.len() < 2 {
                ui.text(tr("需要至少 4 个数值样本", "At least 4 numeric samples required"))
                    .text_sm()
                    .muted();
            } else if let Some(bin) = peak_bin {
                let hz = bin as f32 * sample_rate as f32 / n as f32;
                ui.text(format!(
                    "{} {:.1} Hz ({} {}, N={n}, {} {})",
                    tr("峰值", "Peak"),
                    hz,
                    tr("频点", "bin"),
                    bin,
                    tr("样本", "samples"),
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
            p.text(
                Font::ui(12.0),
                (10.0, 10.0),
                tr("无信号", "No signal"),
                theme.muted_foreground,
            );
            return;
        }
        let count = bins.len() - 1;
        let step_x = w / count.max(1) as f32;
        let mut previous: Option<(f32, f32)> = None;
        for index in 1..bins.len() {
            let x = (index - 1) as f32 * step_x + step_x * 0.5;
            let raw = (bins[index] / max_mag).clamp(0.0, 1.0);
            let value = if log_scale {
                let db = 20.0 * (raw + 1e-6).log10();
                ((db + 60.0) / 60.0).clamp(0.0, 1.0)
            } else {
                raw
            };
            let y = h - 8.0 - value * (h - 24.0);
            if let Some(from) = previous {
                p.line(from, (x, y), 1.5, theme.accent);
            }
            previous = Some((x, y));
        }
        let font = Font::ui(11.0);
        if let Some(bin) = peak_bin.filter(|&b| b >= 1 && b < bins.len()) {
            let x = (bin - 1) as f32 * step_x + step_x * 0.5;
            p.line((x, 8.0), (x, h - 8.0), 1.0, theme.warning);
            let raw = (bins[bin] / max_mag).clamp(0.0, 1.0);
            let value = if log_scale {
                let db = 20.0 * (raw + 1e-6).log10();
                ((db + 60.0) / 60.0).clamp(0.0, 1.0)
            } else {
                raw
            };
            let y = h - 8.0 - value * (h - 24.0);
            p.circle((x, y), 3.0, 1.5, theme.warning);
            let hz = bin as f32 * sample_rate as f32 / n as f32;
            let label = format!("{} {:.1} Hz", tr("峰值", "Peak"), hz);
            let text_w = p.measure(font, &label);
            let text_x = (x + 6.0).min(w - text_w - 4.0).max(4.0);
            p.text(font, (text_x, 8.0), label, theme.warning);
        }
        p.text(font, (8.0, h - 16.0), "0 Hz", theme.muted_foreground);
        p.text(
            font,
            ((w - 80.0).max(0.0), h - 16.0),
            format!("{:.1} Hz", sample_rate as f32 / 2.0),
            theme.muted_foreground,
        );
    });
}

pub(crate) fn image_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    pending_export_image: &mut Option<usize>,
    pending_export_image_png: &mut Option<usize>,
    pending_export_image_original: &mut Option<usize>,
) {
    let mut config_changed = false;
    ui.row()
        .w_fill()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.text(tr("图像调试", "Image Debug")).text_sm().muted();
            let compressed = session.image.format == ImageFormat::Compressed;
            ui.text(tr("宽", "Width")).text_sm().muted();
            if ui
                .number_input(&mut session.image.width, 1..=1024)
                .w(70)
                .no_steppers()
                .disabled(compressed)
                .changed()
            {
                config_changed = true;
            }
            ui.text(tr("高", "Height")).text_sm().muted();
            if ui
                .number_input(&mut session.image.height, 1..=1024)
                .w(70)
                .no_steppers()
                .disabled(compressed)
                .changed()
            {
                config_changed = true;
            }
            let formats = [
                (ImageFormat::Gray8, tr("灰度 8bit", "Grayscale 8-bit")),
                (ImageFormat::Rgb565, tr("RGB565 小端", "RGB565 LE")),
                (ImageFormat::Rgb565Be, tr("RGB565 大端", "RGB565 BE")),
                (ImageFormat::Rgb888, "RGB888"),
                (ImageFormat::Bgr888, "BGR888"),
                (ImageFormat::Compressed, tr("PNG/JPEG 自动", "PNG/JPEG Auto")),
            ];
            if ui
                .select(&mut session.image.format, &formats)
                .w(128)
                .tooltip(tr(
                    "原始像素格式，或自动识别 PNG/JPEG 压缩图像",
                    "Raw pixel format, or auto-detect compressed PNG/JPEG",
                ))
                .changed()
            {
                config_changed = true;
            }
            if ui.button(tr("清空", "Clear")).small().clicked() {
                session.clear_image();
            }
            if ui
                .button(tr("保存图像", "Save Image"))
                .small()
                .tooltip(tr(
                    "把当前完整图像帧保存为 BMP 文件",
                    "Save the current full image frame as a BMP file",
                ))
                .clicked()
            {
                *pending_export_image = Some(session.id);
                ui.show_file_dialog(
                    "export_image",
                    FileDialog::save_file()
                        .filter(tr("BMP 图像", "BMP images"), &["bmp"])
                        .file_name("image.bmp"),
                );
            }
            if ui
                .button("PNG")
                .small()
                .tooltip(tr(
                    "把当前图像帧保存为 PNG 文件",
                    "Save the current image frame as a PNG file",
                ))
                .clicked()
            {
                *pending_export_image_png = Some(session.id);
                ui.show_file_dialog(
                    "export_image_png",
                    FileDialog::save_file()
                        .filter(tr("PNG 图像", "PNG images"), &["png"])
                        .file_name("image.png"),
                );
            }
            if compressed
                && session.image_original.is_some()
                && ui
                    .button(tr("保存原图", "Save Original"))
                    .small()
                    .tooltip(tr(
                        "保存压缩图像解码前的原始 PNG/JPEG 数据",
                        "Save the original PNG/JPEG data before decoding",
                    ))
                    .clicked()
            {
                *pending_export_image_original = Some(session.id);
                ui.show_file_dialog(
                    "export_image_original",
                    FileDialog::save_file()
                        .filter(tr("图像文件", "Image files"), &["jpg", "jpeg", "png"])
                        .file_name("image.jpg"),
                );
            }
            if ui.button(tr("重置视图", "Reset View")).small().clicked() {
                session.image_zoom = 1.0;
                session.image_pan = (0.0, 0.0);
                session.image_drag = None;
            }
            if (session.image_zoom - 1.0).abs() > 0.01 {
                ui.text(format!("×{:.1}", session.image_zoom))
                    .text_sm()
                    .mono();
            }
            ui.text(tr(
                "滚轮缩放 · 拖动平移 · 双击重置",
                "Scroll to zoom · Drag to pan · Double-click to reset",
            ))
            .text_sm()
            .muted();
            let (w, h) = session.image_dims();
            let mut status = format!(
                "{} {} {}; {} {w}×{h}; {} {} B; {}",
                tr("已接收", "Received"),
                session.image_frames,
                tr("帧", "frames"),
                tr("宽高", "Size"),
                tr("已缓存", "Buffered"),
                session.image_buf_len(),
                if session.image_has_frame() {
                    tr("已显示", "displayed")
                } else {
                    tr("等待", "waiting")
                }
            );
            if compressed {
                if let Some(original) = &session.image_original {
                    status.push_str(&format!(
                        "; {} {} B",
                        tr("原图", "Original"),
                        original.len()
                    ));
                }
            } else {
                status.push_str(&format!(
                    "; {} {} B",
                    tr("帧大小", "Frame size"),
                    session.image.frame_size()
                ));
            }
            ui.text(status).text_sm().muted();
        });
    if config_changed {
        session.clear_image();
    }

    let frame = &session.image_frame;
    let format = session.image_effective_format();
    let (image_w, image_h) = session.image_dims();
    let compressed = session.image.format == ImageFormat::Compressed;
    let frame_size = (image_w as usize)
        .saturating_mul(image_h as usize)
        .saturating_mul(format.bytes_per_pixel());
    // 输入和视图状态先复制到局部变量，避免 paint 闭包与 session 借用冲突
    let input_pointer = ui.input().pointer;
    let input_scroll = ui.input().scroll;
    let input_pressed = ui.input().pressed;
    let input_down = ui.input().down;
    let input_released = ui.input().released;
    let image_zoom = session.image_zoom;
    let image_pan = session.image_pan;
    let response = ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
        let (w, h) = p.size();
        let theme = *p.theme();
        p.rect(Rect::new(0.0, 0.0, w, h), theme.surface);
        if w <= 2.0
            || h <= 2.0
            || frame_size == 0
            || frame.len() < frame_size
            || image_w == 0
            || image_h == 0
        {
            p.text(
                Font::ui(12.0),
                (10.0, 10.0),
                if compressed {
                    tr(
                        "等待图像数据（自动识别完整 PNG/JPEG 帧并解码）",
                        "Waiting for image data (auto-detect and decode full PNG/JPEG frames)",
                    )
                } else {
                    tr(
                        "等待图像数据（按 宽 × 高 × 每像素字节数 接收原始帧）",
                        "Waiting for image data (raw frames of width × height × bytes per pixel)",
                    )
                },
                theme.muted_foreground,
            );
            return;
        }
        let width = image_w as usize;
        let height = image_h as usize;
        let scale = image_scale(w, h, image_w, image_h, image_zoom);
        let pan = image_pan_clamp(w, h, image_w, image_h, image_zoom, image_pan);
        let display_w = width as f32 * scale;
        let display_h = height as f32 * scale;
        let offset_x = (w - display_w) / 2.0 + pan.0;
        let offset_y = (h - display_h) / 2.0 + pan.1;
        // 大图按步长抽样绘制，避免每帧提交过多矩形
        let stride = (((width * height) as f32 / 20_000.0).sqrt().ceil().max(1.0)) as usize;
        let cell = scale * stride as f32;
        let mut y = 0usize;
        while y < height {
            let mut x = 0usize;
            while x < width {
                let pixel = y * width + x;
                if let Some((r, g, b)) = image_pixel_rgb(frame, format, pixel) {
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
    let rect = response.rect();
    let inside = input_pointer.is_some_and(|(px, py)| rect.contains(px, py));
    if inside {
        let (px, py) = input_pointer.unwrap();
        let local = (px - rect.x, py - rect.y);
        if input_scroll != 0.0 && image_w > 0 && image_h > 0 && rect.w > 1.0 && rect.h > 1.0 {
            let factor = if input_scroll < 0.0 { 1.15 } else { 1.0 / 1.15 };
            let (new_zoom, new_pan) = image_zoom_view(
                rect.w,
                rect.h,
                image_w,
                image_h,
                session.image_zoom,
                session.image_pan,
                local,
                factor,
            );
            session.image_zoom = new_zoom;
            session.image_pan = new_pan;
        }
        if input_pressed {
            session.image_drag = Some(local);
        }
        if input_down && !input_released {
            if let Some(prev) = session.image_drag {
                let delta = (local.0 - prev.0, local.1 - prev.1);
                let pan = (session.image_pan.0 + delta.0, session.image_pan.1 + delta.1);
                session.image_pan = image_pan_clamp(
                    rect.w,
                    rect.h,
                    image_w,
                    image_h,
                    session.image_zoom,
                    pan,
                );
                session.image_drag = Some(local);
            }
        } else {
            session.image_drag = None;
        }
        if response.double_clicked() {
            session.image_zoom = 1.0;
            session.image_pan = (0.0, 0.0);
            session.image_drag = None;
        }
    } else if !input_down || input_released {
        session.image_drag = None;
    }
}


pub(crate) fn fmt_number(value: f32) -> String {
    if value == 0.0 {
        "0".to_string()
    } else if value.abs() >= 1e-4 && value.abs() < 1e9 {
        let text = format!("{value:.3}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        format!("{value:.3e}")
    }
}
