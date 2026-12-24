//! 波形数据缓冲：从接收文本或 Modbus 寄存器中提取数值样本。

use std::collections::VecDeque;

pub struct Waveform {
    samples: VecDeque<f32>,
    capacity: usize,
}

impl Default for Waveform {
    fn default() -> Self {
        Self { samples: VecDeque::new(), capacity: 512 }
    }
}

impl Waveform {
    pub fn push(&mut self, value: f32) {
        if !value.is_finite() {
            return;
        }
        if self.samples.len() >= self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(value);
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn samples(&self) -> &VecDeque<f32> {
        &self.samples
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn last(&self) -> Option<f32> {
        self.samples.back().copied()
    }

    /// (最小值, 最大值)
    pub fn range(&self) -> Option<(f32, f32)> {
        let mut iter = self.samples.iter();
        let first = *iter.next()?;
        let (mut min, mut max) = (first, first);
        for &v in iter {
            min = min.min(v);
            max = max.max(v);
        }
        Some((min, max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_last_and_range() {
        let mut wave = Waveform::default();
        for value in [1.0, 2.5, -3.0, 4.0, 5.0] {
            wave.push(value);
        }
        assert_eq!(wave.len(), 5);
        assert_eq!(wave.last(), Some(5.0));
        assert_eq!(wave.range(), Some((-3.0, 5.0)));
        wave.clear();
        assert_eq!(wave.range(), None);
    }

    #[test]
    fn keeps_capacity_and_skips_nan() {
        let mut wave = Waveform::default();
        for i in 0..600 {
            wave.push(i as f32);
        }
        wave.push(f32::NAN);
        assert_eq!(wave.len(), 512);
        assert_eq!(wave.samples()[0], 88.0);
        assert_eq!(wave.last(), Some(599.0));
    }
}
