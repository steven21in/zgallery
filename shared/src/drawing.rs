//! Shapes, fitted text and what a finger near a button means: the desktop's, and the same
//! for the programs that look like it (apps/gallery builds this same file).

use super::{Rect, Target};
use crate::framebuffer::{self, Color, RasterHeight};
use crate::lightlook;
use crate::theme::accent;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::Ordering::Relaxed;

/// Near the top edge the touch panel reports a finger's height only in steps of about
/// 70 px (it keeps the height it landed with until it hands over to a new contact).
/// A touch there that hits nothing goes to the nearest button above or below it.
pub(super) const TOUCH_COARSE_BAND: i32 = 260;
pub(super) const TOUCH_COARSE_REACH: i32 = 70;

/// A touch away from the top that hits nothing goes to the nearest button above or
/// below it within this reach (the panel's coarse heights land between rows).
pub(super) const TOUCH_SNAP_REACH: i32 = 36;

/// Sliding from choice `t` of a segmented row: the choice of the same row now under
/// (x, y), if it is another one. A row = hits of the same kind, same top and height,
/// side by side; the finger may stray up or down by a row's height.
pub(super) fn segment_under(hits: &[(Rect, Target)], t: Target, x: i32, y: i32) -> Option<Target> {
    // Only kinds that draw segmented rows (Camera, Settings/firewall); a Files grid
    // row also looks like one but handles its own drags.
    if !matches!(t, Target::Cam(_) | Target::Set(_)) {
        return None;
    }
    let (r0, _) = hits.iter().find(|(_, h)| *h == t)?;
    if (y - (r0.y + r0.h / 2) as i32).abs() > r0.h as i32 {
        return None;
    }
    let same = |r: &Rect, h: &Target| {
        *h != t && core::mem::discriminant(h) == core::mem::discriminant(&t) && r.y == r0.y && r.h == r0.h && r.w <= r0.w * 2 && r0.w <= r.w * 2
    };
    // Cells of a segmented row touch (or nearly): walk outwards from the pressed one.
    let row: Vec<&(Rect, Target)> = hits.iter().filter(|(r, h)| same(r, h)).collect();
    let adjacent = |a: &Rect, b: &Rect| {
        let gap = (a.x as i32 - (b.x + b.w) as i32).max(b.x as i32 - (a.x + a.w) as i32);
        gap <= (r0.h as i32 / 4).max(4)
    };
    let mut group: Vec<Rect> = alloc::vec![*r0];
    loop {
        let before = group.len();
        for (r, _) in &row {
            if !group.contains(r) && group.iter().any(|g| adjacent(g, r)) {
                group.push(*r);
            }
        }
        if group.len() == before {
            break;
        }
    }
    row.iter()
        .find(|(r, _)| group.contains(r) && x >= r.x as i32 && x < (r.x + r.w) as i32)
        .map(|(_, h)| *h)
}

pub(super) fn nearest_hit(hits: &[(Rect, Target)], x: i32, y: i32) -> Option<Target> {
    hits.iter()
        .filter(|(r, _)| x >= r.x as i32 && x < (r.x + r.w) as i32)
        .map(|(r, t)| {
            let (top, bot) = (r.y as i32, (r.y + r.h) as i32 - 1);
            (if y < top { top - y } else { y - bot }, *t)
        })
        .filter(|(dist, _)| *dist <= TOUCH_COARSE_REACH)
        .min_by_key(|(dist, _)| *dist)
        .map(|(_, t)| t)
}

/// A rounded rectangle with smooth (anti-aliased) corners, over a plain `bg`.
#[track_caller]
pub(crate) fn aa_round(x: usize, y: usize, w: usize, h: usize, r: usize, color: Color, bg: Color) {
    if !lightlook::on(core::panic::Location::caller()) {
        return aa_round_on(x, y, w, h, r, color, |_, _, _| bg);
    }
    // In the light look `bg` can be from either: the very corner, which this never paints,
    // shows what is there.
    let bg = if r < 2 || w < 2 || h < 2 { lightlook::fill(bg) } else { framebuffer::with_console(|c| c.read_rect(x, y, 1, 1)[0]).unwrap_or(bg) };
    aa_round_on(x, y, w, h, r, lightlook::fill(color), |_, _, _| bg);
}

/// `aa_round` where the colour behind changes: `under(console, x, y)`.
pub(super) fn aa_round_on(x: usize, y: usize, w: usize, h: usize, r: usize, color: Color, under: impl Fn(&framebuffer::Console, usize, usize) -> Color) {
    if w == 0 || h == 0 {
        return;
    }
    let r = r.min(w / 2).min(h / 2);
    let (cx, cy, hw, hh) = (x as f32 + w as f32 / 2.0, y as f32 + h as f32 / 2.0, w as f32 / 2.0, h as f32 / 2.0);
    framebuffer::with_console(|c| {
        // The middle band has no corners: plain fill.
        c.fill_as_is(x, y + r, w, h - 2 * r, color);
        for py in (y..y + r).chain(y + h - r..y + h) {
            // Between the two corners the row is solid: only the corners need blending.
            if w > 2 * r {
                c.fill_as_is(x + r, py, w - 2 * r, 1, color);
            }
            // Only the pixels on the curve are blended; those inside it are one run
            // each side (every pixel was blended before: round sliders, all corner,
            // made Control Centre slow).
            let rf = r as f32;
            let fy = py as f32 + 0.5;
            let dyc = if py < y + r { (y + r) as f32 - fy } else { fy - (y + h - r) as f32 };
            let chord = (rf * rf - dyc * dyc).max(0.0).sqrt_approx();
            let inset = rf - chord; // where the curve crosses this row, from the side
            let solid = ((inset + 1.0) as usize).min(r); // first pixel surely inside
            let edge = (inset - 1.0).max(0.0) as usize; // first pixel that may show
            if solid < r {
                c.fill_as_is(x + solid, py, r - solid, 1, color);
                c.fill_as_is(x + w - r, py, r - solid, 1, color);
            }
            let blend_px = |c: &mut framebuffer::Console, px: usize| {
                let d = crate::icons::rrect_px(px as f32 + 0.5, fy, cx, cy, hw, hh, rf);
                let a = (0.5 - d).clamp(0.0, 1.0);
                if a > 0.0 {
                    let bg = under(c, px, py);
                    let m = |p: u8, q: u8| (p as f32 + (q as f32 - p as f32) * a + 0.5) as u8;
                    c.put_rgb(px, py, Color(m(bg.0, color.0), m(bg.1, color.1), m(bg.2, color.2)));
                }
            };
            for k in edge..solid.max(edge) {
                blend_px(c, x + k);
                blend_px(c, x + w - 1 - k);
            }
        }
    });
}

/// Fill a rectangle with rounded corners (radius `r`).
#[track_caller]
pub(super) fn round_rect(x: usize, y: usize, w: usize, h: usize, r: usize, color: Color) {
    let r = r.min(w / 2).min(h / 2);
    let color = if lightlook::on(core::panic::Location::caller()) { lightlook::fill(color) } else { color };
    framebuffer::with_console(|c| {
        c.fill_as_is(x, y + r, w, h - 2 * r, color);
        for k in 0..r {
            // Row k from the top edge: inset where the corner circle starts.
            let dy = (r - k) as i64;
            let rr = r as i64;
            let inset = rr - isqrt(rr * rr - (dy - 1) * (dy - 1)) as i64;
            let inset = inset.max(0) as usize;
            c.fill_as_is(x + inset, y + k, w - 2 * inset, 1, color);
            c.fill_as_is(x + inset, y + h - 1 - k, w - 2 * inset, 1, color);
        }
    });
}

pub(super) fn isqrt(v: i64) -> i64 {
    if v <= 0 {
        return 0;
    }
    let mut x = v;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + v / x) / 2;
    }
    x
}

/// `t` cut to `w` pixels with "..." at the end.
pub(super) fn fit(t: &str, size: RasterHeight, w: usize) -> String {
    if framebuffer::text_width(t, size, false) <= w {
        return String::from(t);
    }
    // Binary search for the longest start that fits with "..." (measuring letter by
    // letter was slow for long names on every scroll frame).
    let chars: Vec<char> = t.chars().collect();
    let room = w.saturating_sub(framebuffer::text_width("...", size, false));
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s: String = chars[..mid].iter().collect();
        if framebuffer::text_width(&s, size, false) <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let s: String = chars[..lo].iter().collect();
    format!("{s}...")
}

pub(super) trait SqrtApprox {
    fn sqrt_approx(self) -> f32;
}

impl SqrtApprox for f32 {
    fn sqrt_approx(self) -> f32 {
        use core::arch::x86_64::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};
        // SAFETY: SSE is always present on x86_64.
        unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(self.max(0.0)))) }
    }
}

// ---- the look of controls ----

/// iOS-like colours.
pub(super) const IOS_GREEN: Color = Color(0x34, 0xC7, 0x59);
pub(super) const IOS_BLUE: Color = Color(0x0A, 0x84, 0xFF);
pub(super) const IOS_FILL: Color = Color(0x3A, 0x3D, 0x48);
pub(super) const CELL_BG: Color = Color(0x1E, 0x22, 0x2C);

/// `aa_round` for part of a picture: its colour is the same in the light look.
pub(super) fn aa_round_own(x: usize, y: usize, w: usize, h: usize, r: usize, color: Color, bg: Color) {
    let light = lightlook::ON.load(Relaxed);
    let bg = if light { framebuffer::with_console(|c| c.read_rect(x, y, 1, 1)[0]).unwrap_or(bg) } else { bg };
    aa_round_on(x, y, w, h, r, color, |_, _, _| bg);
}

/// A round knob (switches, sliders) with a soft shadow.
pub(super) fn knob(x: usize, y: usize, size: usize, under: Color) {
    if lightlook::ON.load(Relaxed) {
        // White on white: a grey edge, a little heavier below.
        let under = framebuffer::with_console(|c| c.read_rect(x, y, 1, 1)[0]).unwrap_or(under);
        let edge = Color(0xBC, 0xC1, 0xCD);
        aa_round_on(x, y, size, size + 1, size / 2, edge, |_, _, _| under);
        return aa_round_on(x + 1, y + 1, size - 2, size - 2, size / 2 - 1, Color(0xFF, 0xFF, 0xFF), |_, _, _| edge);
    }
    let shadow = Color(under.0 / 2, under.1 / 2, under.2 / 2);
    aa_round(x, y + 1, size, size, size / 2, shadow, under);
    aa_round(x, y, size, size, size / 2, Color(0xFF, 0xFF, 0xFF), under);
}

/// An on/off switch, `h` tall, at (x, y) on `under`.
pub(super) fn toggle(x: usize, y: usize, h: usize, on: bool, under: Color) -> Rect {
    let w = h * 13 / 8;
    // (Green with the standard blue, as always; else in the accent colour.)
    let lit = if accent() == IOS_BLUE { IOS_GREEN } else { accent() };
    aa_round(x, y, w, h, h / 2, if on { lit } else { IOS_FILL }, under);
    let k = h - 4;
    let kx = if on { x + w - k - 2 } else { x + 2 };
    knob(kx, y + 2, k, if on { lit } else { IOS_FILL });
    Rect { x, y, w, h }
}

/// A magnifying glass, `s` pixels square at (x, y).
pub(super) fn draw_magnifier(x: usize, y: usize, s: usize, fg: Color) {
    let r = s as f32 * 0.32;
    let (cx, cy) = (x as f32 + s as f32 * 0.42, y as f32 + s as f32 * 0.42);
    let t = (s as f32 * 0.09).max(1.5);
    framebuffer::with_console(|c| {
        for py in y..y + s {
            for px in x..x + s {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let d = crate::icons::sqrt((fx - cx) * (fx - cx) + (fy - cy) * (fy - cy));
                let ring = (d - r).abs() - t / 2.0;
                // Handle: from the ring towards the bottom right corner.
                let (hx, hy) = (cx + r * 0.72, cy + r * 0.72);
                let (ex, ey) = (x as f32 + s as f32 * 0.92, y as f32 + s as f32 * 0.92);
                let (vx, vy) = (ex - hx, ey - hy);
                let tt = (((fx - hx) * vx + (fy - hy) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
                let (qx, qy) = (hx + vx * tt - fx, hy + vy * tt - fy);
                let handle = crate::icons::sqrt(qx * qx + qy * qy) - t * 0.7;
                let dist = ring.min(handle);
                if dist < 0.5 {
                    let a = (0.5 - dist).clamp(0.0, 1.0);
                    if a >= 0.5 {
                        c.fill_rect(px, py, 1, 1, fg);
                    }
                }
            }
        }
    });
}

/// smooth edge over whatever is already on the screen. Back buffer only.
pub(crate) fn draw_round_px(src: &[u32], s: usize, cx: usize, cy: usize, r: usize) {
    if r == 0 || cx < r || cy < r || src.len() < s * s {
        return;
    }
    let d = 2 * r;
    let (x0, y0) = (cx - r, cy - r);
    framebuffer::with_console(|c| {
        let mut px = c.grab(x0, y0, d, d);
        if px.len() < d * d {
            return;
        }
        let rf = r as f32;
        for y in 0..d {
            let fy = y as f32 + 0.5 - rf;
            // Bilinear sample (smooth when the picture is drawn bigger than it is).
            let sy = ((y as f32 + 0.5) * s as f32 / d as f32 - 0.5).clamp(0.0, (s - 1) as f32);
            let (y1, ty) = (sy as usize, sy - (sy as usize) as f32);
            let y2 = (y1 + 1).min(s - 1);
            for x in 0..d {
                let fx = x as f32 + 0.5 - rf;
                let dist = crate::icons::sqrt(fx * fx + fy * fy);
                let cover = (rf - dist + 0.5).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                let sx = ((x as f32 + 0.5) * s as f32 / d as f32 - 0.5).clamp(0.0, (s - 1) as f32);
                let (x1, tx) = (sx as usize, sx - (sx as usize) as f32);
                let x2 = (x1 + 1).min(s - 1);
                let ch = |sh: u32| {
                    let g = |p: u32| ((p >> sh) & 0xFF) as f32;
                    let a = g(src[y1 * s + x1]) * (1.0 - tx) + g(src[y1 * s + x2]) * tx;
                    let b = g(src[y2 * s + x1]) * (1.0 - tx) + g(src[y2 * s + x2]) * tx;
                    a * (1.0 - ty) + b * ty
                };
                let (r1, g1, b1) = (ch(16), ch(8), ch(0));
                let k = y * d + x;
                let under = c.decode(px[k]);
                let m = |p: f32, u: u8| (p * cover + u as f32 * (1.0 - cover)) as u32;
                px[k] = c.encode_rgb(m(r1, under.0) << 16 | m(g1, under.1) << 8 | m(b1, under.2));
            }
        }
        c.put_part(&px, d, x0, y0, x0, y0, x0 + d, y0 + d);
    });
}
