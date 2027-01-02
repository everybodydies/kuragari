//! HDR pictures for a screen that expects SDR. mpv can do this too, but only
//! with a library (zimg) that the iPhone's doesn't have.

/// How HDR video says how bright something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Curve {
    /// HDR10 and most Dolby Vision (SMPTE ST 2084).
    Pq,
    Hlg,
}

impl Curve {
    /// By mpv's name for it.
    pub(crate) fn named(name: &str) -> Option<Self> {
        match name {
            "pq" => Some(Curve::Pq),
            "hlg" => Some(Curve::Hlg),
            _ => None,
        }
    }

    /// The light that `v` (0 to 1) stands for. 1 is the white of a page.
    fn light(self, v: f32) -> f32 {
        match self {
            Curve::Pq => {
                let p = v.powf(1.0 / 78.84375);
                let light = ((p - 0.835_937_5).max(0.0) / (18.851_562 - 18.6875 * p)).powf(1.0 / 0.159_301_76);
                light * 10_000.0 / WHITE
            }
            Curve::Hlg => {
                let scene = if v <= 0.5 { v * v / 3.0 } else { (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0 };
                // As a screen of 1000 cd/m² shows it.
                scene.powf(1.2) * 1000.0 / WHITE
            }
        }
    }
}

/// The white of a page in HDR video, in cd/m² (ITU-R BT.2408).
const WHITE: f32 = 203.0;

/// The brightest light that still differs from what is brighter: 1000 cd/m².
const PEAK: f32 = 1000.0 / WHITE;

/// Changes the pixels of `rgb` from `curve` and the wide colours of BT.2020 to
/// plain sRGB.
pub(crate) fn to_sdr(rgb: &mut [u8], curve: Curve) {
    let light: [f32; 256] = std::array::from_fn(|v| curve.light(v as f32 / 255.0));
    for pixel in rgb.as_chunks_mut::<3>().0 {
        let [r, g, b] = [0, 1, 2].map(|i| light[usize::from(pixel[i])]);
        // By the brightest of the three, so colours keep their hue.
        let most = r.max(g).max(b);
        let scale = if most > 0.0 { squeezed(most) / most } else { 0.0 };
        let [r, g, b] = [r * scale, g * scale, b * scale];
        let plain = [
            1.6605 * r - 0.5876 * g - 0.0728 * b,
            -0.1246 * r + 1.1329 * g - 0.0083 * b,
            -0.0182 * r - 0.1006 * g + 1.1187 * b,
        ];
        for (out, light) in pixel.iter_mut().zip(plain) {
            *out = (srgb(light.clamp(0.0, 1.0)) * 255.0).round() as u8;
        }
    }
}

/// Fits light up to [`PEAK`] into 0 to 1 (Reinhard's curve with a white point).
fn squeezed(light: f32) -> f32 {
    (light * (1.0 + light / (PEAK * PEAK)) / (1.0 + light)).min(1.0)
}

fn srgb(light: f32) -> f32 {
    if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_greys_stay_grey_and_in_order() {
        for curve in [Curve::Pq, Curve::Hlg] {
            let mut greys: Vec<u8> = (0..=255).flat_map(|v| [v; 3]).collect();
            to_sdr(&mut greys, curve);
            assert_eq!(greys[..3], [0; 3]);
            assert_eq!(greys[765..], [255; 3]);
            let mut last = 0;
            for p in greys.as_chunks::<3>().0 {
                assert!(p.iter().all(|c| c.abs_diff(p[0]) <= 1), "{curve:?} {p:?}");
                assert!(p[0] >= last, "{curve:?} {p:?}");
                last = p[0];
            }
        }
    }

    #[test]
    fn a_white_page_in_hdr_is_bright_but_not_the_brightest() {
        // 203 cd/m² is at 58 % in PQ and 75 % in HLG.
        for (curve, code) in [(Curve::Pq, 148), (Curve::Hlg, 191)] {
            let mut page = [code; 3];
            to_sdr(&mut page, curve);
            assert!((175..225).contains(&page[0]), "{curve:?} {page:?}");
        }
    }
}
