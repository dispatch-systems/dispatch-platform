//! sRGB to CIELAB under D65, then CIE94 with the graphic arts weights.
use dispatch_core::{Result, ensure};

#[derive(Clone, Copy)]
pub(super) struct Lab {
    light: f64,
    a: f64,
    b: f64,
}

impl Lab {
    pub(super) fn from_hex(hex: &str) -> Result<Self> {
        ensure(
            hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid_input",
            400,
        )?;
        let channel = |at: usize| {
            let c = f64::from(u8::from_str_radix(&hex[at..at + 2], 16).expect("two hex digits"))
                / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (channel(0), channel(2), channel(4));
        let lab = |v: f64| {
            if v > 0.008856 {
                v.cbrt()
            } else {
                7.787 * v + 16.0 / 116.0
            }
        };
        let x = lab((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
        let y = lab(0.2126 * r + 0.7152 * g + 0.0722 * b);
        let z = lab((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
        Ok(Self {
            light: 116.0 * y - 16.0,
            a: 500.0 * (x - y),
            b: 200.0 * (y - z),
        })
    }

    /// CIE94 is asymmetric. The guess supplies the chroma used for both weights.
    pub(super) fn difference(self, target: Self) -> f64 {
        let chroma = self.a.hypot(self.b);
        let dc = chroma - target.a.hypot(target.b);
        let hue_squared = (self.a - target.a).powi(2) + (self.b - target.b).powi(2) - dc.powi(2);
        ((self.light - target.light).powi(2)
            + (dc / (1.0 + 0.045 * chroma)).powi(2)
            + hue_squared.max(0.0) / (1.0 + 0.015 * chroma).powi(2))
        .sqrt()
    }
}

pub(super) fn score(guess: &str, target: &str) -> Result<u8> {
    let difference = Lab::from_hex(guess)?.difference(Lab::from_hex(target)?);
    Ok((100.0 - difference).max(0.0).round() as u8)
}
