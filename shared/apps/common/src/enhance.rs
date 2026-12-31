//! "Enhance": a one-tap fix for a photo, done here on the device.
//!
//! 1. Levels: the darkest and brightest 0.5% of each colour move toward black and
//!    white (half a correction per channel, which also eases a colour cast), at most
//!    a 2x stretch so noise isn't blown up.
//! 2. A dark picture gets its mid-tones lifted (gamma) toward a normal brightness.
//! 3. A little more colour (+10%).
//! 4. Sharpening of the brightness detail, skipping very small differences (grain).

use alloc::vec::Vec;

/// Enhance `px` (w x h, 0xRRGGBB) in place.
pub fn enhance(px: &mut [u32], w: usize, h: usize) {
    if w < 3 || h < 3 || px.len() < w * h {
        return;
    }
    // 1. Levels.
    let mut hist = [[0u32; 256]; 3];
    for &v in px.iter().step_by(3) {
        hist[0][(v >> 16 & 0xFF) as usize] += 1;
        hist[1][(v >> 8 & 0xFF) as usize] += 1;
        hist[2][(v & 0xFF) as usize] += 1;
    }
    let n: u32 = hist[0].iter().sum();
    let cut = (n / 200).max(1);
    let mut luts = [[0u8; 256]; 3];
    let mut ranges = [(0usize, 255usize); 3];
    for c in 0..3 {
        let (mut lo, mut acc) = (0usize, 0u32);
        while lo < 255 && acc + hist[c][lo] < cut {
            acc += hist[c][lo];
            lo += 1;
        }
        let (mut hi, mut acc) = (255usize, 0u32);
        while hi > 0 && acc + hist[c][hi] < cut {
            acc += hist[c][hi];
            hi -= 1;
        }
        ranges[c] = (lo, hi);
    }
    // Half of each channel's own correction (a full one over-corrects colour), and
    // at most 2x stretch (a span of 128 or more), so noise isn't blown up.
    let (glo, ghi) = (ranges.iter().map(|r| r.0).min().unwrap_or(0), ranges.iter().map(|r| r.1).max().unwrap_or(255));
    for r in ranges.iter_mut() {
        let (mut lo, mut hi) = ((r.0 + glo) / 2, (r.1 + ghi) / 2);
        if hi < lo + 128 {
            // Widen downward only, so whites stay white in every channel.
            hi = hi.max(128);
            lo = hi - 128;
        }
        *r = (lo, hi);
    }
    // 2. Mean brightness after levels decides the gamma.
    let mut sum = 0u64;
    let mut cnt = 0u64;
    for &v in px.iter().step_by(7) {
        let mut l = 0u64;
        for (c, sh) in [(0, 16), (1, 8), (2, 0)] {
            let (lo, hi) = ranges[c];
            let x = ((v >> sh & 0xFF) as usize).clamp(lo, hi);
            l += ((x - lo) * 255 / (hi - lo).max(1)) as u64 * [77, 150, 29][c];
        }
        sum += l >> 8;
        cnt += 1;
    }
    let mean = (sum / cnt.max(1)) as f32 / 255.0;
    // Aim the mean at ~0.42; only ever brighten, by at most gamma 0.7.
    let gamma = if mean > 0.02 && mean < 0.4 { (ln(0.42) / ln(mean)).clamp(0.7, 1.0) } else { 1.0 };
    for c in 0..3 {
        let (lo, hi) = ranges[c];
        for i in 0..256 {
            let x = (i.clamp(lo, hi) - lo) as f32 / (hi - lo).max(1) as f32;
            luts[c][i] = (pow(x, gamma) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    // Levels, gamma and saturation (+10%), pixel by pixel.
    for v in px.iter_mut() {
        let r = luts[0][(*v >> 16 & 0xFF) as usize] as i32;
        let g = luts[1][(*v >> 8 & 0xFF) as usize] as i32;
        let b = luts[2][(*v & 0xFF) as usize] as i32;
        let y = (77 * r + 150 * g + 29 * b) >> 8;
        let sat = |c: i32| (y + (c - y) * 11 / 10).clamp(0, 255) as u32;
        *v = sat(r) << 16 | sat(g) << 8 | sat(b);
    }
    // 4. Sharpen: add back half the detail (pixel minus its 3x3 average) in
    // brightness, when the detail is bigger than grain.
    let luma: Vec<u8> = px.iter().map(|&v| ((77 * (v >> 16 & 0xFF) + 150 * (v >> 8 & 0xFF) + 29 * (v & 0xFF)) >> 8) as u8).collect();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let mut s = 0i32;
            for dy in [w * 0, w, 2 * w] {
                let r = i - w + dy;
                s += luma[r - 1] as i32 + luma[r] as i32 + luma[r + 1] as i32;
            }
            let detail = luma[i] as i32 - s / 9;
            if detail.abs() <= 3 {
                continue;
            }
            let add = detail / 2;
            let v = px[i];
            let ch = |sh: u32| ((((v >> sh) & 0xFF) as i32 + add).clamp(0, 255) as u32) << sh;
            px[i] = ch(16) | ch(8) | ch(0);
        }
    }
}

/// Natural log (good to ~1e-4 for 0 < x <= 1; no libm in the kernel).
pub fn ln(x: f32) -> f32 {
    if x <= 0.0 {
        return -20.0;
    }
    // x = m * 2^e, m in [1, 2)
    let bits = x.to_bits();
    let e = ((bits >> 23) & 0xFF) as i32 - 127;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    // ln(m) via atanh series: ln(m) = 2 * (t + t^3/3 + t^5/5 + ...), t = (m-1)/(m+1)
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let mut term = t;
    let mut s = 0.0;
    for k in 0..8 {
        s += term / (2 * k + 1) as f32;
        term *= t2;
    }
    2.0 * s + e as f32 * core::f32::consts::LN_2
}

pub fn exp(x: f32) -> f32 {
    // e^x = 2^k * e^r, |r| <= ln2/2
    let k = (x / core::f32::consts::LN_2 + if x < 0.0 { -0.5 } else { 0.5 }) as i32;
    let r = x - k as f32 * core::f32::consts::LN_2;
    let mut term = 1.0;
    let mut s = 1.0;
    for i in 1..10 {
        term *= r / i as f32;
        s += term;
    }
    if k < -126 {
        return 0.0;
    }
    s * f32::from_bits(((k + 127).clamp(1, 254) as u32) << 23)
}

fn pow(x: f32, y: f32) -> f32 {
    if x <= 0.0 {
        0.0
    } else {
        exp(y * ln(x))
    }
}
