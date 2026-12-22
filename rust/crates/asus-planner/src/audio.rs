//! Pure audio-level calculations from app/Helpers/AudioVisualizer.cs.
//!
//! Audio capture, FFT generation, subscriptions and endpoint notifications stay
//! outside the planner. The caller supplies FFT magnitudes and an observation
//! timestamp.

use crate::color::{Hsv, Rgb};

pub const BANDS: usize = 8;

#[derive(Clone, Debug)]
pub struct AudioLevels {
    pub bars: [f64; BANDS],
    pub scale: f64,
    pub brightness: f64,
    maxes: Vec<f64>,
    decay: f64,
    decay_multiplier: f64,
    last_present: i64,
    peak: f64,
    envelope: f64,
    smoothed_hue: f64,
}

impl AudioLevels {
    pub fn new(decay: f64, decay_multiplier: f64) -> Self {
        Self {
            bars: [0.0; BANDS],
            scale: 1.0,
            brightness: 0.0,
            maxes: Vec::new(),
            decay,
            decay_multiplier,
            last_present: 0,
            peak: 0.0,
            envelope: 0.0,
            smoothed_hue: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.maxes.clear();
        self.last_present = 0;
        self.envelope = 0.0;
        self.smoothed_hue = 0.0;
    }

    /// Updates the level state when at least 50 ms elapsed and eight bands exist.
    pub fn update(&mut self, now_ms: i64, fft_magnitude: &[f64]) -> bool {
        if now_ms.abs_diff(self.last_present) < 50 {
            return false;
        }
        self.last_present = now_ms;
        if fft_magnitude.len() < BANDS {
            return false;
        }

        self.peak = 0.0;
        for (bar, magnitude) in self.bars.iter_mut().zip(fft_magnitude) {
            *bar = (magnitude * 10_000.0).sqrt();
            if *bar > self.peak {
                self.peak = *bar;
            }
        }

        self.maxes.push(self.peak);
        if self.maxes.len() > 100 {
            self.maxes.remove(0);
        }
        let mut sorted = self.maxes.clone();
        sorted.sort_by(|left, right| right.total_cmp(left));
        self.scale = 1.0_f64.max(sorted[sorted.len() / 10]);

        self.envelope = (self.envelope * self.decay * self.decay_multiplier).max(self.peak);
        let envelope_ratio = (self.envelope / self.scale).min(1.0);
        self.brightness = envelope_ratio * envelope_ratio * envelope_ratio;
        true
    }

    /// 音频脉冲：主色乘以当前亮度（`Aura.OnAudioSpectrum`）。
    pub fn pulse(&self, base_color: Rgb) -> Rgb {
        let dim = |channel: u8| (f64::from(channel) * self.brightness) as u8;
        Rgb::new(dim(base_color.r), dim(base_color.g), dim(base_color.b))
    }

    /// 音频频谱：八个灯区各显示一个频段。
    pub fn zone_colors(&self, base_color: Rgb) -> [Rgb; BANDS] {
        let base_hue = Hsv::from_rgb(base_color).hue;
        std::array::from_fn(|zone| {
            let ratio = (self.bars[zone] / self.scale).min(1.0);
            Hsv {
                hue: (base_hue + zone as f64 / (BANDS - 1) as f64 * (2.0 / 3.0)) % 1.0,
                saturation: 1.0,
                value: ratio * ratio * ratio,
            }
            .to_rgb()
        })
    }

    pub fn dominant_color(&mut self, base_color: Rgb) -> Rgb {
        let mut dominant = 1;
        let mut dominant_weighted = self.bars[1];
        for (index, bar) in self.bars.iter().enumerate().skip(2) {
            let weighted = *bar * (1.0 + (index - 1) as f64 * 0.15);
            if weighted > dominant_weighted {
                dominant_weighted = weighted;
                dominant = index;
            }
        }

        if self.peak > self.scale * 0.3 {
            let base_hue = Hsv::from_rgb(base_color).hue;
            let target_hue =
                (base_hue + (dominant - 1) as f64 / (BANDS - 2) as f64 * (2.0 / 3.0)) % 1.0;
            self.smoothed_hue = self.smoothed_hue * 0.6 + target_hue * 0.4;
        }

        Hsv {
            hue: self.smoothed_hue,
            saturation: 1.0,
            value: self.brightness,
        }
        .to_rgb()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_requires_eight_bands_and_a_fifty_millisecond_window() {
        let mut levels = AudioLevels::new(0.7, 1.0);
        assert!(!levels.update(1_000, &[1.0; BANDS - 1]));
        assert!(!levels.update(1_000, &[0.01, 0.02, 0.03, 0.04, 0.05, 0.06, 0.07, 0.08]));
        assert!(levels.update(1_050, &[1.0; BANDS]));
        assert!(!levels.update(1_099, &[1.0; BANDS]));
    }

    #[test]
    fn update_tracks_bars_scale_envelope_and_cubic_brightness() {
        let mut levels = AudioLevels::new(0.5, 1.0);
        assert!(levels.update(1_000, &[0.01; BANDS]));
        assert_eq!(levels.bars, [10.0; BANDS]);
        assert_eq!(levels.scale, 10.0);
        assert_eq!(levels.brightness, 1.0);

        assert!(levels.update(2_000, &[0.0025; BANDS]));
        assert_eq!(levels.bars, [5.0; BANDS]);
        assert_eq!(levels.brightness, 0.125);
    }

    #[test]
    fn dominant_color_uses_weighted_band_and_smooths_hue() {
        let mut levels = AudioLevels::new(0.7, 1.0);
        assert!(levels.update(1_000, &[0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01]));
        let first = levels.dominant_color(Rgb::new(255, 0, 0));
        assert_ne!(first, Rgb::new(0, 0, 0));
        let second = levels.dominant_color(Rgb::new(255, 0, 0));
        assert_ne!(second, first);
        assert_ne!(second, Rgb::new(0, 0, 0));
    }

    #[test]
    fn zones_follow_their_own_band_and_pulse_follows_the_loudest() {
        let mut levels = AudioLevels::new(0.5, 1.0);
        let mut bands = [0.0025; BANDS];
        bands[0] = 0.01;
        assert!(levels.update(1_000, &bands));
        let zones = levels.zone_colors(Rgb::new(255, 0, 0));
        assert_eq!(zones[0], Rgb::new(255, 0, 0));
        // 最后一个灯区的色相多三分之二，亮度是一半的立方。
        assert_eq!((zones[7].r, zones[7].g), (0, 0));
        assert!((30..=33).contains(&zones[7].b));
        assert_eq!(levels.pulse(Rgb::new(200, 100, 0)), Rgb::new(200, 100, 0));
        assert!(levels.update(2_000, &[0.0025; BANDS]));
        assert_eq!(levels.pulse(Rgb::new(200, 100, 0)), Rgb::new(25, 12, 0));
    }

    #[test]
    fn reset_clears_observation_state() {
        let mut levels = AudioLevels::new(0.7, 1.0);
        assert!(levels.update(1_000, &[0.01; BANDS]));
        levels.dominant_color(Rgb::new(255, 0, 0));
        levels.reset();
        assert_eq!(levels.bars, [10.0; BANDS]);
        assert_eq!(levels.scale, 10.0);
        assert_eq!(levels.brightness, 1.0);
        assert!(levels.update(1_020, &[0.01; BANDS]));
    }
}
