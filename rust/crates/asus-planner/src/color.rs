//! Pure color helpers from app/Helpers/ColorUtilities.cs.
//!
//! The source uses System.Drawing.Color and Bitmap. This module uses RGB
//! values and pixel slices supplied by the caller, so it performs no image or
//! operating-system access.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

fn round_component(value: f64) -> u8 {
    value.round_ties_even().clamp(0.0, 255.0) as u8
}

/// Returns the weighted average used by ColorUtils.GetWeightedAverage.
pub fn weighted_average(first: Rgb, second: Rgb, weight: f64) -> Rgb {
    let mix = |a: u8, b: u8| round_component(f64::from(a) * (1.0 - weight) + f64::from(b) * weight);
    Rgb::new(
        mix(first.r, second.r),
        mix(first.g, second.g),
        mix(first.b, second.b),
    )
}

/// Returns the integer midpoint used by ColorUtils.GetMidColor.
pub fn mid_color(first: Rgb, second: Rgb) -> Rgb {
    Rgb::new(
        ((u16::from(first.r) + u16::from(second.r)) / 2) as u8,
        ((u16::from(first.g) + u16::from(second.g)) / 2) as u8,
        ((u16::from(first.b) + u16::from(second.b)) / 2) as u8,
    )
}

/// Calculates the integer average of supplied pixels.
pub fn dominant_color(pixels: &[Rgb]) -> Option<Rgb> {
    if pixels.is_empty() {
        return None;
    }
    let (r, g, b) = pixels.iter().fold((0u64, 0u64, 0u64), |sum, pixel| {
        (
            sum.0 + u64::from(pixel.r),
            sum.1 + u64::from(pixel.g),
            sum.2 + u64::from(pixel.b),
        )
    });
    let count = pixels.len() as u64;
    Some(Rgb::new(
        (r / count) as u8,
        (g / count) as u8,
        (b / count) as u8,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub hue: f64,
    pub saturation: f64,
    pub value: f64,
}

impl Hsv {
    /// Converts HSV values in the source's normalized ranges to RGB.
    pub fn to_rgb(self) -> Rgb {
        let hue = self.hue * 6.0;
        let saturation = self.saturation;
        let value = self.value;

        if saturation == 0.0 {
            return Rgb::new(
                round_component(value * 255.0),
                round_component(value * 255.0),
                round_component(value * 255.0),
            );
        }

        let index = hue.floor() as i32;
        let fraction = hue - f64::from(index);
        let p = value * (1.0 - saturation);
        let q = value * (1.0 - saturation * fraction);
        let t = value * (1.0 - saturation * (1.0 - fraction));
        let (red, green, blue) = match index.rem_euclid(6) {
            0 => (value, t, p),
            1 => (q, value, p),
            2 => (p, value, t),
            3 => (p, q, value),
            4 => (t, p, value),
            _ => (value, p, q),
        };
        Rgb::new(
            round_component(red * 255.0),
            round_component(green * 255.0),
            round_component(blue * 255.0),
        )
    }

    pub fn from_rgb(rgb: Rgb) -> Self {
        let red = f64::from(rgb.r) / 255.0;
        let green = f64::from(rgb.g) / 255.0;
        let blue = f64::from(rgb.b) / 255.0;
        let min = red.min(green.min(blue));
        let max = red.max(green.max(blue));
        let delta = max - min;
        let saturation = if max != 0.0 { delta / max } else { 0.0 };
        let hue = if delta == 0.0 {
            0.0
        } else if red == max {
            ((green - blue) / delta + if green < blue { 6.0 } else { 0.0 }) / 6.0
        } else if green == max {
            (2.0 + (blue - red) / delta) / 6.0
        } else {
            (4.0 + (red - green) / delta) / 6.0
        };
        Self {
            hue,
            saturation,
            value: max,
        }
    }
}

/// Increases saturation using HSV, preserving grayscale colors.
pub fn up_saturation(rgb: Rgb, increase: f64) -> Rgb {
    if rgb.r == rgb.g && rgb.g == rgb.b {
        return rgb;
    }
    let mut hsv = Hsv::from_rgb(rgb);
    hsv.saturation = (hsv.saturation + increase).min(1.0);
    hsv.to_rgb()
}

/// Stateful smoothing equivalent to the source's SmoothColor.RGB getter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmoothColor {
    target: Rgb,
    previous: Rgb,
    smooth: f64,
}

impl Default for SmoothColor {
    fn default() -> Self {
        Self::new()
    }
}

impl SmoothColor {
    pub const fn new() -> Self {
        Self {
            target: Rgb::new(0, 0, 0),
            previous: Rgb::new(0, 0, 0),
            smooth: 0.65,
        }
    }

    pub const fn with_smooth(smooth: f64) -> Self {
        Self {
            target: Rgb::new(0, 0, 0),
            previous: Rgb::new(0, 0, 0),
            smooth,
        }
    }

    pub fn set(&mut self, target: Rgb) {
        self.target = target;
    }

    pub fn sample(&mut self) -> Rgb {
        let interpolate = |first: u8, second: u8| {
            (f64::from(first) + (f64::from(second) - f64::from(first)) * self.smooth) as u8
        };
        self.previous = Rgb::new(
            interpolate(self.target.r, self.previous.r),
            interpolate(self.target.g, self.previous.g),
            interpolate(self.target.b, self.previous.b),
        );
        self.previous
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_averages_match_source_rounding_and_integer_midpoint() {
        assert_eq!(
            weighted_average(Rgb::new(0, 1, 255), Rgb::new(255, 2, 0), 0.5),
            Rgb::new(128, 2, 128)
        );
        assert_eq!(
            mid_color(Rgb::new(0, 1, 255), Rgb::new(255, 2, 0)),
            Rgb::new(127, 1, 127)
        );
        assert_eq!(
            weighted_average(Rgb::new(0, 0, 0), Rgb::new(1, 1, 1), 0.5),
            Rgb::new(0, 0, 0)
        );
    }

    #[test]
    fn dominant_color_uses_floor_average_and_handles_empty_input() {
        assert_eq!(
            dominant_color(&[Rgb::new(0, 10, 20), Rgb::new(255, 11, 21)]),
            Some(Rgb::new(127, 10, 20))
        );
        assert_eq!(dominant_color(&[]), None);
    }

    #[test]
    fn hsv_round_trips_primary_colors_and_preserves_gray_saturation() {
        for rgb in [
            Rgb::new(255, 0, 0),
            Rgb::new(0, 255, 0),
            Rgb::new(0, 0, 255),
        ] {
            assert_eq!(Hsv::from_rgb(rgb).to_rgb(), rgb);
        }
        let gray = Rgb::new(80, 80, 80);
        assert_eq!(up_saturation(gray, 0.2), gray);
    }

    #[test]
    fn smooth_color_moves_from_previous_toward_target() {
        let mut smooth = SmoothColor::with_smooth(0.5);
        smooth.set(Rgb::new(100, 0, 0));
        assert_eq!(smooth.sample(), Rgb::new(50, 0, 0));
        assert_eq!(smooth.sample(), Rgb::new(75, 0, 0));
    }
}
