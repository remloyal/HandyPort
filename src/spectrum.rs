//! 频谱计算：对波形样本加汉宁窗后做基 2 FFT，返回幅度谱。

use std::f32::consts::PI;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SpectrumWindow {
    #[default]
    Hann,
    Hamming,
    Blackman,
    Rect,
}

/// 取最近 `max_len` 个样本中最大的 2 的幂长度（至少 4）做 FFT（默认汉宁窗）。
#[cfg(test)]
pub fn magnitude_spectrum(samples: &[f32], max_len: usize) -> (Vec<f32>, usize) {
    magnitude_spectrum_window(samples, max_len, SpectrumWindow::Hann)
}

/// 取最近 `max_len` 个样本中最大的 2 的幂长度（至少 4）做 FFT，使用指定窗函数。
/// 返回 (幅度谱 bins 0..n/2, 实际使用点数 n)；样本不足 4 个返回空。
pub fn magnitude_spectrum_window(
    samples: &[f32],
    max_len: usize,
    window: SpectrumWindow,
) -> (Vec<f32>, usize) {
    let limit = samples.len().min(max_len);
    if limit < 4 {
        return (Vec::new(), 0);
    }
    let mut n = 1usize;
    while n * 2 <= limit {
        n *= 2;
    }
    let slice = &samples[samples.len() - n..];
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    for (i, &value) in slice.iter().enumerate() {
        let x = i as f32 / (n as f32 - 1.0);
        let factor = match window {
            SpectrumWindow::Rect => 1.0,
            SpectrumWindow::Hann => 0.5 - 0.5 * (2.0 * PI * x).cos(),
            SpectrumWindow::Hamming => 0.54 - 0.46 * (2.0 * PI * x).cos(),
            SpectrumWindow::Blackman => {
                0.42 - 0.5 * (2.0 * PI * x).cos() + 0.08 * (4.0 * PI * x).cos()
            }
        };
        re[i] = value * factor;
    }

    // 位反转置换
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // 迭代蝶形运算
    let mut len = 2usize;
    while len <= n {
        let angle = -2.0 * PI / len as f32;
        let (w_re, w_im) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut cur_re, mut cur_im) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let i = start + k;
                let j = i + len / 2;
                let t_re = re[j] * cur_re - im[j] * cur_im;
                let t_im = re[j] * cur_im + im[j] * cur_re;
                re[j] = re[i] - t_re;
                im[j] = im[i] - t_im;
                re[i] += t_re;
                im[i] += t_im;
                let next_re = cur_re * w_re - cur_im * w_im;
                cur_im = cur_re * w_im + cur_im * w_re;
                cur_re = next_re;
            }
        }
        len <<= 1;
    }

    let half = n / 2;
    let mut bins = Vec::with_capacity(half);
    for k in 0..half {
        bins.push((re[k] * re[k] + im[k] * im[k]).sqrt());
    }
    (bins, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sine_peak_bin() {
        let n = 128;
        let k = 9;
        let samples: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * k as f32 * i as f32 / n as f32).sin())
            .collect();
        let (bins, used) = magnitude_spectrum(&samples, 512);
        assert_eq!(used, n);
        assert_eq!(bins.len(), n / 2);
        let peak = bins
            .iter()
            .enumerate()
            .skip(1)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        assert!((peak as i32 - k as i32).abs() <= 1, "peak {peak} vs {k}");
    }

    #[test]
    fn short_input_returns_empty() {
        assert!(magnitude_spectrum(&[1.0, 2.0], 512).0.is_empty());
    }

    #[test]
    fn uses_latest_power_of_two() {
        let samples = vec![0.0f32; 300];
        let (bins, used) = magnitude_spectrum(&samples, 512);
        assert_eq!(used, 256);
        assert_eq!(bins.len(), 128);
    }
}
