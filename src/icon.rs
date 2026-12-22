//! Draws the ghost. Shared with build.rs, which makes the .exe icon from it.

fn inside(x: f32, y: f32) -> bool {
    const L: f32 = 0.12;
    const R: f32 = 0.88;
    const HEAD: f32 = 0.43;
    if !(L..=R).contains(&x) {
        return false;
    }
    let eye = |cx: f32| ((x - cx) / 0.075).powi(2) + ((y - 0.42) / 0.11).powi(2) < 1.0;
    if eye(0.36) || eye(0.64) {
        return false;
    }
    if y < HEAD {
        return (x - 0.5).powi(2) + (y - HEAD).powi(2) < 0.38 * 0.38;
    }
    let feet = ((x - L) / (R - L) * 3.0 * std::f32::consts::PI).sin().abs();
    y < 0.80 + 0.15 * feet
}

/// One icon image in the DIB form that .ico files and CreateIconFromResourceEx use.
pub fn image(size: u32, rgb: [u8; 3]) -> Vec<u8> {
    const SAMPLES: u32 = 8;
    let mask_stride = size.div_ceil(32) * 4;
    let mut out = Vec::new();
    for v in [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0u32] {
        out.extend(v.to_le_bytes());
    }
    for y in (0..size).rev() {
        for x in 0..size {
            let at = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / SAMPLES as f32) / size as f32;
            let hits = (0..SAMPLES * SAMPLES)
                .filter(|s| inside(at(x, s % SAMPLES), at(y, s / SAMPLES)))
                .count() as u32;
            let alpha = (hits * 255 / (SAMPLES * SAMPLES)) as u8;
            out.extend([rgb[2], rgb[1], rgb[0], alpha]);
        }
    }
    out.resize(out.len() + (mask_stride * size) as usize, 0);
    out
}
