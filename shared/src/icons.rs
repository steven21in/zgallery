//! App icons, drawn smoothly at any size: a rounded square with a soft colour gradient
//! and a white line-art symbol on it. Shapes are signed distance functions, so every
//! edge gets one pixel of anti-aliasing against what is underneath.

use crate::framebuffer::{self, Color};

#[derive(Clone, Copy)]
struct P(f32, f32);

pub fn sqrt(v: f32) -> f32 {
    use core::arch::x86_64::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};
    // SAFETY: SSE is always present on x86_64.
    unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(v.max(0.0)))) }
}

fn len(x: f32, y: f32) -> f32 {
    sqrt(x * x + y * y)
}

fn abs(v: f32) -> f32 {
    if v < 0.0 { -v } else { v }
}

/// Distance to a circle's edge (negative inside).
fn circle(p: P, c: P, r: f32) -> f32 {
    len(p.0 - c.0, p.1 - c.1) - r
}

/// A ring of half-thickness `t`.
fn ring(p: P, c: P, r: f32, t: f32) -> f32 {
    abs(circle(p, c, r)) - t
}

/// A line from a to b with round ends, half-thickness `r`.
fn seg(p: P, a: P, b: P, r: f32) -> f32 {
    let (px, py, bx, by) = (p.0 - a.0, p.1 - a.1, b.0 - a.0, b.1 - a.1);
    let h = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    len(px - bx * h, py - by * h) - r
}

/// A rounded rectangle: centre, half size, corner radius.
fn rrect(p: P, c: P, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = abs(p.0 - c.0) - hw + r;
    let qy = abs(p.1 - c.1) - hh + r;
    len(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Distance in pixels from (x, y) to a rounded rectangle (centre, half sizes, radius).
pub fn rrect_px(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    rrect(P(x, y), P(cx, cy), hw, hh, r)
}

/// Keep only the part of `d` above the line through `c` turned `k` (|dx| < -dy * k),
/// for arcs (Wi-Fi) opening upwards.
fn wedge_up(d: f32, p: P, c: P, k: f32) -> f32 {
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    // Distance outside the wedge, roughly: how far |dx| exceeds -dy*k.
    let out = (abs(dx) + dy * k) / sqrt(1.0 + k * k);
    d.max(out)
}

fn min(a: f32, b: f32) -> f32 {
    a.min(b)
}

/// A triangle from its flat side at x `a` to its point at x `b`, 1.1 high.
fn triangle(p: P, a: f32, b: f32) -> f32 {
    let (w, h) = (b - a, 0.55);
    let slant = ((p.0 - a) * h + abs(p.1) * w - w * h) / sqrt(w * w + h * h);
    slant.max(a - p.0)
}

/// The symbol of app `i`, as a distance at point p (unit square -1..1, y down).
fn symbol(i: usize, p: P) -> f32 {
    const W: f32 = 0.075; // line half-thickness
    match i {
        // Terminal: a window, a prompt chevron and a cursor.
        0 => {
            let frame = abs(rrect(p, P(0.0, 0.0), 0.62, 0.5, 0.12)) - W * 0.8;
            let chev = min(seg(p, P(-0.38, -0.2), P(-0.14, 0.02), W), seg(p, P(-0.14, 0.02), P(-0.38, 0.24), W));
            let cursor = seg(p, P(0.02, 0.24), P(0.34, 0.24), W);
            min(frame, min(chev, cursor))
        }
        // Camera: a body with a hump, the lens cut out, a small flash dot.
        1 => {
            let body = min(rrect(p, P(0.0, 0.1), 0.62, 0.42, 0.14), rrect(p, P(-0.12, -0.36), 0.22, 0.12, 0.06));
            let lens = circle(p, P(0.0, 0.12), 0.27);
            let inner = circle(p, P(0.0, 0.12), 0.15);
            let flash = circle(p, P(0.4, -0.12), 0.06);
            body.max(-lens).min(inner).max(-flash)
        }
        // Draw: a pencil.
        2 => {
            let shaft = seg(p, P(-0.3, 0.3), P(0.4, -0.4), 0.15);
            let tip = seg(p, P(-0.5, 0.5), P(-0.3, 0.3), 0.06);
            // A thin cut across the shaft: the eraser's band.
            let cut = seg(p, P(0.09, -0.39), P(0.39, -0.09), 0.025);
            min(shaft, tip).max(-cut)
        }
        // Wi-Fi: three arcs and a dot.
        3 => {
            let c = P(0.0, 0.42);
            let mut d = circle(p, c, 0.1);
            for r in [0.32f32, 0.56, 0.8] {
                d = min(d, wedge_up(ring(p, c, r, W), p, c, 1.0));
            }
            d
        }
        // Bluetooth rune.
        4 => {
            let (t, b) = (P(0.0, -0.62), P(0.0, 0.62));
            let (r1, r2) = (P(0.3, -0.31), P(0.3, 0.31));
            let mut d = seg(p, t, b, W);
            d = min(d, seg(p, t, r1, W));
            d = min(d, seg(p, r1, P(-0.3, 0.29), W));
            d = min(d, seg(p, b, r2, W));
            min(d, seg(p, r2, P(-0.3, -0.29), W))
        }
        // Sensors: a dial with a needle.
        5 => {
            let c = P(0.0, 0.0);
            let rings = min(ring(p, c, 0.58, W * 0.8), ring(p, c, 0.32, W * 0.6));
            let needle = seg(p, c, P(0.36, -0.36), W);
            min(min(rings, needle), circle(p, c, 0.12))
        }
        // Face ID: corner brackets, eyes and a smile.
        6 => {
            let mut d = f32::MAX;
            for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = P(0.58 * sx, 0.58 * sy);
                d = min(d, seg(p, corner, P(0.3 * sx, 0.58 * sy), W));
                d = min(d, seg(p, corner, P(0.58 * sx, 0.3 * sy), W));
            }
            d = min(d, seg(p, P(-0.2, -0.16), P(-0.2, -0.06), W));
            d = min(d, seg(p, P(0.2, -0.16), P(0.2, -0.06), W));
            d = min(d, seg(p, P(0.02, -0.12), P(0.02, 0.1), W * 0.8));
            // Smile: lower half of a ring.
            let smile = ring(p, P(0.0, 0.06), 0.24, W * 0.8).max(0.12 - p.1);
            min(d, smile)
        }
        // Settings: a gear.
        7 => {
            let c = P(0.0, 0.0);
            let mut d = circle(p, c, 0.44);
            const DIRS: [(f32, f32); 8] = [(1.0, 0.0), (0.7071, 0.7071), (0.0, 1.0), (-0.7071, 0.7071), (-1.0, 0.0), (-0.7071, -0.7071), (0.0, -1.0), (0.7071, -0.7071)];
            for (cx, cy) in DIRS {
                // A tooth: a short thick line pointing outwards.
                d = min(d, seg(p, P(cx * 0.44, cy * 0.44), P(cx * 0.6, cy * 0.6), 0.1));
            }
            d.max(-circle(p, c, 0.2))
        }
        // Activity Monitor: a pulse line across a rounded screen.
        9 => {
            let frame = abs(rrect(p, P(0.0, 0.0), 0.62, 0.5, 0.12)) - W * 0.7;
            let pts = [P(-0.5, 0.05), P(-0.24, 0.05), P(-0.12, -0.28), P(0.04, 0.3), P(0.16, -0.08), P(0.26, 0.05), P(0.5, 0.05)];
            let mut d = frame;
            for k in 0..pts.len() - 1 {
                d = min(d, seg(p, pts[k], pts[k + 1], W * 0.85));
            }
            d
        }
        // Files: a folder with a tab and a line where the front flap starts.
        10 => {
            let back = rrect(p, P(0.0, 0.06), 0.62, 0.44, 0.1);
            let tab = rrect(p, P(-0.3, -0.38), 0.28, 0.12, 0.08);
            let flap = seg(p, P(-0.62, -0.16), P(0.62, -0.16), 0.035);
            min(back, tab).max(-flap)
        }
        // Settings: display (a sun).
        20 => {
            let c = P(0.0, 0.0);
            let mut d = circle(p, c, 0.24);
            const DIRS: [(f32, f32); 8] = [(1.0, 0.0), (0.7071, 0.7071), (0.0, 1.0), (-0.7071, 0.7071), (-1.0, 0.0), (-0.7071, -0.7071), (0.0, -1.0), (0.7071, -0.7071)];
            for (cx, cy) in DIRS {
                d = min(d, seg(p, P(cx * 0.42, cy * 0.42), P(cx * 0.6, cy * 0.6), W));
            }
            d
        }
        // Settings: keyboard (a slab with key dots and a space bar).
        21 => {
            let frame = abs(rrect(p, P(0.0, 0.0), 0.66, 0.42, 0.1)) - W * 0.7;
            let mut d = frame;
            for row in 0..2 {
                for k in 0..5 {
                    let (x, y) = (-0.4 + k as f32 * 0.2, -0.18 + row as f32 * 0.18);
                    d = min(d, rrect(p, P(x, y), 0.055, 0.045, 0.02));
                }
            }
            min(d, seg(p, P(-0.24, 0.2), P(0.24, 0.2), W * 0.7))
        }
        // Settings: battery.
        22 => {
            let shell = abs(rrect(p, P(-0.06, 0.0), 0.56, 0.3, 0.1)) - W * 0.7;
            let cap = rrect(p, P(0.58, 0.0), 0.06, 0.13, 0.04);
            let fill = rrect(p, P(-0.2, 0.0), 0.32, 0.16, 0.04);
            min(min(shell, cap), fill)
        }
        // Settings: a padlock.
        23 => {
            let body = rrect(p, P(0.0, 0.2), 0.42, 0.34, 0.08);
            let shackle = ring(p, P(0.0, -0.14), 0.26, W).max(p.1 + 0.14);
            let legs = min(seg(p, P(-0.26, -0.14), P(-0.26, 0.0), W), seg(p, P(0.26, -0.14), P(0.26, 0.0), W));
            let hole = circle(p, P(0.0, 0.18), 0.07);
            min(body, min(shackle, legs)).max(-hole)
        }
        // A Windows program: an app window with its title bar and three buttons.
        11 => {
            let frame = abs(rrect(p, P(0.0, 0.02), 0.62, 0.5, 0.1)) - W * 0.8;
            let bar = seg(p, P(-0.62, -0.24), P(0.62, -0.24), W * 0.8);
            let mut d = min(frame, bar);
            for k in [0.22f32, 0.36, 0.5] {
                d = min(d, circle(p, P(k - 0.04, -0.37), 0.045));
            }
            d
        }
        // Settings: storage (a drive with a light).
        24 => {
            let body = rrect(p, P(0.0, 0.0), 0.62, 0.36, 0.12);
            let line = seg(p, P(-0.62, 0.02), P(0.62, 0.02), 0.03);
            let led = circle(p, P(0.36, 0.2), 0.06);
            body.max(-line).max(-led)
        }
        // Accounts: a person.
        25 => {
            let head = circle(p, P(0.0, -0.22), 0.24);
            let body = circle(p, P(0.0, 0.62), 0.5).max(p.1 - 0.5);
            min(head, body)
        }
        // This PC: a monitor on a stand.
        26 => {
            let screen = abs(rrect(p, P(0.0, -0.12), 0.62, 0.4, 0.08)) - W * 0.8;
            let neck = seg(p, P(0.0, 0.3), P(0.0, 0.46), W);
            let foot = seg(p, P(-0.26, 0.5), P(0.26, 0.5), W);
            min(screen, min(neck, foot))
        }
        // USB stick: a body with a connector and its two holes.
        27 => {
            let body = rrect(p, P(0.0, 0.18), 0.3, 0.46, 0.1);
            let plug = abs(rrect(p, P(0.0, -0.42), 0.2, 0.16, 0.03)) - W * 0.6;
            let holes = min(rrect(p, P(-0.08, -0.44), 0.04, 0.04, 0.01), rrect(p, P(0.08, -0.44), 0.04, 0.04, 0.01));
            min(body, plug.min(holes))
        }
        // Settings: privacy (an eye).
        28 => {
            let lens = circle(p, P(0.0, 0.42), 0.76).max(circle(p, P(0.0, -0.42), 0.76));
            min(abs(lens) - W, circle(p, P(0.0, 0.0), 0.17))
        }
        // Settings: firewall (a brick wall).
        29 => {
            let mut d = rrect(p, P(0.0, 0.0), 0.62, 0.5, 0.08);
            const CUT: f32 = 0.045;
            for y in [-0.17f32, 0.17] {
                d = d.max(-seg(p, P(-0.7, y), P(0.7, y), CUT));
            }
            for (x, y) in [(0.0f32, -0.34f32), (-0.3, 0.0), (0.3, 0.0), (0.0, 0.34)] {
                d = d.max(-rrect(p, P(x, y), CUT, 0.17, 0.0));
            }
            d
        }
        // Sound: a speaker with waves, or crossed out.
        30 | 33 => {
            let grille = rrect(p, P(-0.42, 0.0), 0.16, 0.19, 0.05);
            let cone = ((abs(p.1) - 0.19 - (p.0 + 0.32) * 0.9) / 1.345).max(p.0 + 0.02).max(-0.34 - p.0);
            let body = min(grille, cone);
            if i == 33 {
                return min(body, min(seg(p, P(0.2, -0.2), P(0.6, 0.2), W), seg(p, P(0.6, -0.2), P(0.2, 0.2), W)));
            }
            let c = P(-0.06, 0.0);
            let right = (abs(p.1) - (p.0 - c.0) * 0.95) / 1.38;
            min(body, min(ring(p, c, 0.34, W), ring(p, c, 0.62, W)).max(right))
        }
        // Microphone on its stand.
        32 => {
            let head = rrect(p, P(0.0, -0.24), 0.18, 0.38, 0.18);
            let cup = ring(p, P(0.0, -0.06), 0.38, W * 0.9).max(-0.06 - p.1);
            let foot = min(seg(p, P(0.0, 0.34), P(0.0, 0.58), W * 0.9), seg(p, P(-0.2, 0.6), P(0.2, 0.6), W * 0.9));
            min(head, min(cup, foot))
        }
        // Settings: a calendar page.
        31 => {
            let page = abs(rrect(p, P(0.0, 0.06), 0.52, 0.48, 0.1)) - W * 0.8;
            let head = rrect(p, P(0.0, -0.26), 0.52, 0.16, 0.08);
            let rings = min(seg(p, P(-0.24, -0.58), P(-0.24, -0.4), W), seg(p, P(0.24, -0.58), P(0.24, -0.4), W));
            min(min(page, head), min(rings, rrect(p, P(0.2, 0.26), 0.11, 0.1, 0.03)))
        }
        // Zarus OS's browser, Daybreak: someone rises with open arms, and arms and body are
        // the lines of a globe that is open at the top.
        13 => {
            let q = P(abs(p.0), p.1);
            let hand = circle(q, P(0.4, -0.415), W);
            let head = circle(p, P(0.0, -0.3), 0.15);
            let open = 0.06 - p.1 > 0.766 * (circle(p, P(0.0, 0.06), 0.0));
            let globe = if open { hand } else { ring(p, P(0.0, 0.06), 0.62, W) };
            let arms = if p.1 > -0.415 { ring(p, P(0.0, -0.415), 0.4, W) } else { hand };
            let body = seg(p, P(0.0, 0.0), P(0.0, 0.66), W);
            let across = (abs(p.1 - 0.3) - W * 0.75).max(circle(p, P(0.0, 0.06), 0.62));
            min(min(head, globe), min(arms, min(body, across)))
        }
        // Time zones: a globe.
        76 => {
            let edge = abs(circle(p, P(0.0, 0.0), 0.58)) - W * 0.8;
            // The meridian: where two wide circles meet.
            let lens = circle(p, P(-0.5, 0.0), 0.77).max(circle(p, P(0.5, 0.0), 0.77));
            let lines = min(abs(lens) - W * 0.6, seg(p, P(-0.56, 0.0), P(0.56, 0.0), W * 0.6));
            min(edge, lines)
        }
        // Gallery: a picture with a sun over hills, another one peeking out behind it.
        14 => {
            let c = P(-0.08, 0.1);
            let frame = abs(rrect(p, c, 0.5, 0.42, 0.12)) - W * 0.8;
            let sun = circle(p, P(-0.28, -0.08), 0.09);
            let hills = min(min(seg(p, P(-0.42, 0.36), P(-0.14, 0.1), W), seg(p, P(-0.14, 0.1), P(0.02, 0.26), W)), min(seg(p, P(0.02, 0.26), P(0.14, 0.12), W), seg(p, P(0.14, 0.12), P(0.28, 0.3), W)));
            let behind = min(seg(p, P(-0.3, -0.54), P(0.5, -0.54), W * 0.8), seg(p, P(0.62, -0.42), P(0.62, 0.26), W * 0.8));
            let corner = ring(p, P(0.5, -0.42), 0.12, W * 0.8).max(0.5 - p.0).max(p.1 + 0.42);
            min(min(frame, min(sun, hills)), min(behind, corner))
        }
        // Text Editor: lines of text, and the caret after the last one.
        15 => {
            let lines = min(seg(p, P(-0.54, -0.44), P(0.46, -0.44), W), min(seg(p, P(-0.54, -0.1), P(0.16, -0.1), W), seg(p, P(-0.54, 0.24), P(-0.08, 0.24), W)));
            let caret = min(seg(p, P(0.32, -0.02), P(0.32, 0.54), W), min(seg(p, P(0.18, -0.06), P(0.46, -0.06), W * 0.8), seg(p, P(0.18, 0.58), P(0.46, 0.58), W * 0.8)));
            min(lines, caret)
        }
        // Music: two notes under one beam.
        16 => {
            let notes = min(circle(p, P(-0.3, 0.42), 0.19), circle(p, P(0.38, 0.28), 0.19));
            let stems = min(seg(p, P(-0.17, 0.4), P(-0.17, -0.42), W * 0.8), seg(p, P(0.51, 0.26), P(0.51, -0.56), W * 0.8));
            min(min(notes, stems), min(seg(p, P(-0.17, -0.42), P(0.51, -0.56), W * 1.1), seg(p, P(-0.17, -0.3), P(0.51, -0.44), W * 1.1)))
        }
        // Video: a screen with a play sign.
        17 => {
            let screen = abs(rrect(p, P(0.0, 0.0), 0.68, 0.5, 0.14)) - W * 0.8;
            min(screen, triangle(P(p.0 * 2.0, p.1 * 2.0), -0.36, 0.56) * 0.5)
        }
        // zStore: a shopping bag.
        18 => {
            let bag = abs(rrect(p, P(0.0, 0.14), 0.52, 0.48, 0.14)) - W * 0.8;
            let handle = ring(p, P(0.0, -0.3), 0.26, W * 0.8).max(p.1 + 0.3);
            let sides = seg(P(abs(p.0), p.1), P(0.26, -0.3), P(0.26, -0.1), W * 0.8);
            min(bag, min(handle, sides))
        }
        // System Log: a sheet with lines, the first of each a dot.
        12 => {
            let sheet = abs(rrect(p, P(0.0, 0.0), 0.5, 0.62, 0.1)) - W * 0.8;
            let mut d = sheet;
            for y in [-0.3f32, 0.0, 0.3] {
                d = min(d, circle(p, P(-0.26, y), 0.07));
                d = min(d, seg(p, P(-0.06, y), P(0.28, y), W * 0.75));
            }
            d
        }
        // The Gallery's buttons. A heart:
        40 => {
            let half = P(abs(p.0), p.1);
            let lobe = circle(half, P(0.3, -0.2), 0.34);
            // (Below the lobes: between the two lines down to the point.)
            let side = (half.0 * 0.76 + (half.1 - 0.62) * 0.65).max(-half.1 - 0.1);
            min(lobe, side)
        }
        // Albums: a frame with two edges behind.
        41 => {
            let frame = abs(rrect(p, P(0.0, 0.2), 0.56, 0.42, 0.1)) - W * 0.8;
            min(frame, min(seg(p, P(-0.4, -0.42), P(0.4, -0.42), W * 0.8), seg(p, P(-0.26, -0.62), P(0.26, -0.62), W * 0.8)))
        }
        // Move: an arrow into a frame.
        42 => {
            let frame = (abs(rrect(p, P(0.0, 0.0), 0.6, 0.5, 0.1)) - W * 0.8).max(-rrect(p, P(-0.6, 0.0), 0.2, 0.2, 0.0));
            let head = min(seg(p, P(0.02, -0.2), P(0.24, 0.0), W * 0.8), seg(p, P(0.02, 0.2), P(0.24, 0.0), W * 0.8));
            min(frame, min(seg(p, P(-0.66, 0.0), P(0.24, 0.0), W * 0.8), head))
        }
        // Copy: two sheets.
        43 => {
            let front = rrect(p, P(0.14, 0.14), 0.42, 0.46, 0.1);
            let behind = (abs(rrect(p, P(-0.16, -0.16), 0.42, 0.46, 0.1)) - W * 0.8).max(-front + 0.1);
            min(abs(front) - W * 0.8, behind)
        }
        // Play, for a slide show.
        44 => {
            let (a, b, c) = (P(-0.34, -0.52), P(0.5, 0.0), P(-0.34, 0.52));
            min(seg(p, a, b, W * 0.9), min(seg(p, b, c, W * 0.9), seg(p, c, a, W * 0.9)))
        }
        // Delete: a bin.
        45 => {
            let body = abs(rrect(p, P(0.0, 0.16), 0.38, 0.46, 0.1)) - W * 0.8;
            let lid = min(seg(p, P(-0.56, -0.36), P(0.56, -0.36), W * 0.8), seg(p, P(-0.16, -0.58), P(0.16, -0.58), W * 0.8));
            min(body.max(-0.34 - p.1), min(lid, min(seg(p, P(-0.13, 0.0), P(-0.13, 0.34), W * 0.7), seg(p, P(0.13, 0.0), P(0.13, 0.34), W * 0.7))))
        }
        // Enhance: a spark.
        46 => {
            let mut d = f32::MAX;
            for (x, y) in [(1.0f32, 0.0f32), (0.0, 1.0), (0.7, 0.7), (0.7, -0.7)] {
                d = min(d, min(seg(p, P(x * 0.26, y * 0.26), P(x * 0.6, y * 0.6), W * 0.8), seg(p, P(-x * 0.26, -y * 0.26), P(-x * 0.6, -y * 0.6), W * 0.8)));
            }
            d
        }
        // Details: an i in a ring.
        47 => {
            let i = min(circle(p, P(0.0, -0.28), W * 1.2), seg(p, P(0.0, -0.02), P(0.0, 0.3), W * 0.9));
            min(ring(p, P(0.0, 0.0), 0.62, W * 0.8), i)
        }
        // Restore: an arrow turning back.
        48 => {
            let arc = ring(p, P(0.04, 0.06), 0.46, W * 0.8).max(-rrect(p, P(-0.4, -0.3), 0.3, 0.3, 0.0));
            let head = min(seg(p, P(-0.44, -0.62), P(-0.44, -0.2), W * 0.8), seg(p, P(-0.44, -0.2), P(-0.02, -0.2), W * 0.8));
            min(arc, min(head, seg(p, P(-0.44, -0.2), P(-0.2, -0.36), W * 0.8)))
        }
        // Clean Up: a broom.
        49 => {
            let stick = seg(p, P(0.56, -0.62), P(0.08, -0.06), W * 0.8);
            let brush = min(seg(p, P(-0.14, -0.16), P(0.24, 0.16), W * 0.8), min(seg(p, P(-0.14, -0.16), P(-0.62, 0.3), W * 0.8), seg(p, P(0.24, 0.16), P(-0.1, 0.66), W * 0.8)));
            min(stick, min(brush, min(seg(p, P(-0.62, 0.3), P(-0.1, 0.66), W * 0.8), seg(p, P(0.02, 0.02), P(-0.36, 0.46), W * 0.6))))
        }
        // Large files: bars, longest first.
        50 => min(seg(p, P(-0.56, -0.4), P(0.56, -0.4), W), min(seg(p, P(-0.56, 0.0), P(0.2, 0.0), W), seg(p, P(-0.56, 0.4), P(-0.16, 0.4), W))),
        // Similar shots: three frames in a fan.
        51 => {
            let front = rrect(p, P(-0.2, 0.0), 0.4, 0.52, 0.1);
            let edge = min(seg(p, P(0.4, -0.44), P(0.4, 0.44), W * 0.8), seg(p, P(0.62, -0.32), P(0.62, 0.32), W * 0.8));
            min(abs(front) - W * 0.8, edge)
        }
        // The private album: a padlock.
        52 => {
            let body = abs(rrect(p, P(0.0, 0.24), 0.46, 0.38, 0.1)) - W * 0.8;
            let bow = ring(p, P(0.0, -0.26), 0.28, W * 0.8).max(p.1 + 0.26);
            let sides = seg(P(abs(p.0), p.1), P(0.28, -0.26), P(0.28, -0.14), W * 0.8);
            min(min(body, circle(p, P(0.0, 0.24), 0.1)), min(bow, sides))
        }
        // A collage: a large part and two small ones.
        53 => {
            let part = |c: P, hw: f32, hh: f32| abs(rrect(p, c, hw, hh, 0.08)) - W * 0.7;
            min(part(P(-0.26, 0.0), 0.3, 0.54), min(part(P(0.38, -0.3), 0.2, 0.24), part(P(0.38, 0.3), 0.2, 0.24)))
        }
        // Stories: a photo playing.
        54 => {
            let frame = abs(rrect(p, P(0.0, 0.0), 0.6, 0.5, 0.14)) - W * 0.8;
            let sides = min(seg(p, P(-0.14, -0.22), P(0.24, 0.0), W * 0.8), min(seg(p, P(0.24, 0.0), P(-0.14, 0.22), W * 0.8), seg(p, P(-0.14, 0.22), P(-0.14, -0.22), W * 0.8)));
            min(frame, sides)
        }
        // The order: an arrow down beside lines getting shorter.
        55 => {
            let arrow = min(seg(p, P(-0.4, -0.5), P(-0.4, 0.5), W * 0.8), min(seg(p, P(-0.62, 0.28), P(-0.4, 0.5), W * 0.8), seg(p, P(-0.18, 0.28), P(-0.4, 0.5), W * 0.8)));
            min(arrow, min(seg(p, P(0.06, -0.4), P(0.62, -0.4), W * 0.8), min(seg(p, P(0.06, 0.0), P(0.44, 0.0), W * 0.8), seg(p, P(0.06, 0.4), P(0.26, 0.4), W * 0.8))))
        }
        // How large the photos are: four frames.
        56 => abs(rrect(P(abs(p.0), abs(p.1)), P(0.32, 0.32), 0.22, 0.22, 0.05)) - W * 0.7,
        // Search: a magnifier.
        57 => min(ring(p, P(-0.12, -0.12), 0.42, W * 0.8), seg(p, P(0.2, 0.2), P(0.56, 0.56), W * 0.8)),
        // More: three dots.
        58 => min(circle(p, P(0.0, 0.0), 0.1), circle(P(abs(p.0), p.1), P(0.46, 0.0), 0.1)),
        // Select: a tick.
        59 => min(seg(p, P(-0.56, 0.04), P(-0.18, 0.42), W * 0.9), seg(p, P(-0.18, 0.42), P(0.56, -0.38), W * 0.9)),
        // Wallpaper: a screen with hills and a sun.
        71 => {
            let frame = abs(rrect(p, P(0.0, 0.0), 0.62, 0.5, 0.12)) - W * 0.8;
            let hills = min(seg(p, P(-0.5, 0.34), P(-0.18, -0.02), W * 0.8), min(seg(p, P(-0.18, -0.02), P(0.1, 0.26), W * 0.8), min(seg(p, P(0.1, 0.26), P(0.26, 0.08), W * 0.8), seg(p, P(0.26, 0.08), P(0.5, 0.34), W * 0.8))));
            min(frame, min(hills, circle(p, P(0.24, -0.2), 0.1)))
        }
        // A video: a film camera.
        60 => {
            let body = abs(rrect(p, P(-0.18, 0.0), 0.44, 0.36, 0.12)) - W * 0.8;
            let lens = min(seg(p, P(0.3, -0.06), P(0.62, -0.28), W * 0.8), min(seg(p, P(0.62, -0.28), P(0.62, 0.28), W * 0.8), seg(p, P(0.62, 0.28), P(0.3, 0.06), W * 0.8)));
            min(body, lens)
        }
        // A GIF: its name in a frame.
        61 => {
            let line = |a: P, b: P| seg(p, a, b, W * 0.6);
            let g = min(line(P(-0.16, -0.2), P(-0.4, -0.2)), min(line(P(-0.4, -0.2), P(-0.4, 0.2)), min(line(P(-0.4, 0.2), P(-0.16, 0.2)), min(line(P(-0.16, 0.2), P(-0.16, 0.02)), line(P(-0.16, 0.02), P(-0.26, 0.02))))));
            let f = min(line(P(0.18, -0.2), P(0.18, 0.2)), min(line(P(0.18, -0.2), P(0.4, -0.2)), line(P(0.18, 0.0), P(0.36, 0.0))));
            min(abs(rrect(p, P(0.0, 0.0), 0.62, 0.44, 0.12)) - W * 0.7, min(min(g, f), line(P(0.01, -0.2), P(0.01, 0.2))))
        }
        // Themes: a palette.
        70 => {
            let body = abs(circle(p, P(0.0, 0.0), 0.62).max(-circle(p, P(0.42, 0.44), 0.26))) - W * 0.8;
            let dots = min(circle(p, P(-0.3, 0.02), 0.08), min(circle(p, P(-0.12, -0.3), 0.08), circle(p, P(0.24, -0.26), 0.08)));
            min(body, dots)
        }
        BLANK => 9.0,
        // What plays in Control Centre: play, pause, next, previous.
        62 => triangle(p, -0.4, 0.62),
        63 => rrect(P(abs(p.0), p.1), P(0.3, 0.0), 0.13, 0.58, 0.05),
        64 => min(triangle(p, -0.52, 0.42), rrect(p, P(0.52, 0.0), 0.09, 0.52, 0.04)),
        65 => min(triangle(P(-p.0, p.1), -0.52, 0.42), rrect(p, P(-0.52, 0.0), 0.09, 0.52, 0.04)),
        // Antivirus: a shield with a tick cut out.
        72 => {
            let shield = min(rrect(p, P(0.0, -0.2), 0.5, 0.44, 0.1), triangle(P(p.1, p.0 * 1.1), 0.0, 0.72));
            let tick = min(seg(p, P(-0.22, -0.02), P(-0.05, 0.16), W), seg(p, P(-0.05, 0.16), P(0.25, -0.18), W));
            shield.max(-tick)
        }
        // Notifications: a bell with its clapper.
        73 => {
            let dome = circle(p, P(0.0, -0.18), 0.36);
            let skirt = rrect(P(p.0 / (1.0 + (p.1 + 0.18).max(0.0) * 0.35), p.1), P(0.0, 0.08), 0.36, 0.26, 0.03);
            let rim = seg(p, P(-0.5, 0.34), P(0.5, 0.34), W);
            let knob = circle(p, P(0.0, -0.58), 0.09);
            min(min(min(dome, skirt), min(rim, knob)), circle(p, P(0.0, 0.52), 0.12))
        }
        // Advanced: three sliders.
        74 => {
            let slider = |y: f32, x: f32| min(seg(p, P(-0.54, y), P(0.54, y), W * 0.8), circle(p, P(x, y), 0.15));
            min(slider(-0.36, 0.24), min(slider(0.0, -0.26), slider(0.36, 0.1)))
        }
        // Touch: a fingertip and the ring around it.
        75 => min(circle(p, P(0.0, 0.0), 0.24), ring(p, P(0.0, 0.0), 0.5, W * 0.8)),
        // System: a chip with pins.
        _ => {
            let body = rrect(p, P(0.0, 0.0), 0.4, 0.4, 0.08);
            let core = rrect(p, P(0.0, 0.0), 0.2, 0.2, 0.04);
            let mut d = body.max(-core.max(-(core + 0.08)));
            d = d.max(-(abs(rrect(p, P(0.0, 0.0), 0.28, 0.28, 0.05)) - 0.035));
            for k in [-0.24f32, 0.0, 0.24] {
                d = min(d, seg(p, P(k, -0.62), P(k, -0.4), W * 0.8));
                d = min(d, seg(p, P(k, 0.62), P(k, 0.4), W * 0.8));
                d = min(d, seg(p, P(-0.62, k), P(-0.4, k), W * 0.8));
                d = min(d, seg(p, P(0.62, k), P(0.4, k), W * 0.8));
            }
            d
        }
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t + 0.5) as u8;
    Color(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

fn lighten(c: Color, t: f32) -> Color {
    mix(c, Color(255, 255, 255), t)
}

fn darken(c: Color, t: f32) -> Color {
    mix(c, Color(0, 0, 0), t)
}

/// Draw icon `i` in colour `color`, `size` pixels square at (x, y). `under(y)` is the
/// colour beneath (for smooth edges and the shadow). `pressed` dims it. `shadow` adds
/// a soft drop shadow (on the wallpaper).
/// `bg_key` must change whenever `under` would give other colours (it keys a cache of
/// finished icons, so redrawing the desktop and pressing icons stays quick).
#[allow(clippy::too_many_arguments)]
pub fn draw(i: usize, color: Color, x: usize, y: usize, size: usize, under: &dyn Fn(usize) -> Color, bg_key: u64, pressed: bool, shadow: bool) {
    let key = ((i as u64) | (size as u64) << 8 | (y as u64) << 20 | (pressed as u64) << 34 | (shadow as u64) << 35 | bg_key << 36) ^ color_key(color).rotate_left(17);
    let pad = if shadow { size / 10 } else { 0 };
    let (w, h) = (size + pad / 2, size + pad);
    let x0 = x as isize - (pad / 4) as isize;
    let cached = CACHE.lock().iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
    let pixels = match cached {
        Some(v) => v,
        None => {
            let v = render(i, color, y, size, under, pressed, shadow);
            let mut c = CACHE.lock();
            if c.len() >= 64 {
                c.remove(0);
            }
            c.push((key, v.clone()));
            v
        }
    };
    framebuffer::with_console(|c| {
        for py in 0..h {
            for qx in 0..w {
                let sx = x0 + qx as isize;
                if sx >= 0 {
                    c.put_rgb(sx as usize, y + py, pixels[py * w + qx]);
                }
            }
        }
    });
}

/// In the light look: a symbol's colour, and what is behind it at (x, y) of the screen.
fn light_pair(at: &core::panic::Location, x: usize, y: usize, fg: Color, bg: Color) -> (Color, Color) {
    if !crate::lightlook::on(at) {
        return (fg, bg);
    }
    let bg = framebuffer::with_console(|c| c.read_rect(x, y, 1, 1)[0]).unwrap_or(bg);
    (crate::lightlook::ink(fg, bg), bg)
}

/// Just the symbol of app `i` (no tile), in `fg` on a solid `bg`: for the menu bar.
#[track_caller]
pub fn glyph(i: usize, x: usize, y: usize, size: usize, fg: Color, bg: Color) {
    let (fg, bg) = light_pair(core::panic::Location::caller(), x, y, fg, bg);
    // The symbol's shape is worked out once per symbol and size (Control Centre drew
    // its sliders' symbols from scratch each time).
    let key = (i as u64) << 16 | size as u64;
    let cached = GLYPH_CACHE.lock().iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
    let cover = match cached {
        Some(v) => v,
        None => {
            let s = size as f32;
            let px = 2.0 / s;
            let mut v = alloc::vec![0u8; size * size];
            for py in 0..size {
                for qx in 0..size {
                    let p = P((qx as f32 + 0.5) / s * 2.0 - 1.0, (py as f32 + 0.5) / s * 2.0 - 1.0);
                    v[py * size + qx] = ((0.5 - symbol(i, p) / px).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
            let mut c = GLYPH_CACHE.lock();
            if c.len() >= 64 {
                c.remove(0);
            }
            c.push((key, v.clone()));
            v
        }
    };
    let picture: alloc::vec::Vec<Color> = cover.iter().map(|&a| mix(bg, fg, a as f32 / 255.0)).collect();
    framebuffer::with_console(|c| c.write_rect(x, y, size, size, &picture, true));
}

/// Symbol shapes (cover 0..=255 per pixel), by symbol and size.
static GLYPH_CACHE: spin::Mutex<alloc::vec::Vec<(u64, alloc::vec::Vec<u8>)>> = spin::Mutex::new(alloc::vec::Vec::new());

/// Draw icon `i` blended over whatever is on screen (anti-aliased corners against
/// each pixel), into the back buffer only: the caller shows the area afterwards.
pub fn draw_over(i: usize, color: Color, x: usize, y: usize, size: usize, pressed: bool) {
    let px = alpha_pic(i, color, size, pressed);
    put_straight(x, y, size, size, &px);
}

/// Icon `i`'s picture (colour, cover) at `size`, made once and kept.
fn alpha_pic(i: usize, color: Color, size: usize, pressed: bool) -> AlphaPixels {
    let key = (i as u64) | (size as u64) << 8 | (pressed as u64) << 34 | color_key(color);
    let cached = ALPHA_CACHE.lock().iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
    match cached {
        Some(v) => v,
        None => {
            let v = render_alpha(i, color, size, pressed);
            let mut c = ALPHA_CACHE.lock();
            if c.len() >= 512 {
                c.remove(0);
            }
            c.push((key, v.clone()));
            v
        }
    }
}

/// Lay a (colour, cover) picture over the back buffer.
pub(crate) fn put_straight(x: usize, y: usize, w: usize, h: usize, px: &[(Color, u8)]) {
    framebuffer::with_console(|c| {
        c.blend_over(x, y, w, h, px, |face, a, u| {
            let (a, b) = (a as u32, 255 - a as u32);
            let m = |f: u8, g: u8| ((f as u32 * a + g as u32 * b) / 255) as u8;
            Color(m(face.0, u.0), m(face.1, u.1), m(face.2, u.2))
        });
    });
}

/// Lay a premultiplied (colour already times cover) picture over the back buffer.
fn put_premul(x: usize, y: usize, w: usize, h: usize, px: &[(Color, u8)]) {
    framebuffer::with_console(|c| {
        // Even full cover goes through the sum (the same as it always did).
        c.blend_over(x, y, w, h, px, |p, a, o| {
            let k = 255 - a as u32;
            let m = |f: u8, g: u8| (f as u32 + g as u32 * k / 255).min(255) as u8;
            Color(m(p.0, o.0), m(p.1, o.1), m(p.2, o.2))
        });
    });
}

/// How tall a leaned icon looks against its width.
const LEAN_HEIGHT: f32 = 0.86;

/// For the dock zoom, whose icons pass through dozens of sizes: icon `i` (leaned back
/// when `leaned`) at `size`, standing in the square at (x, y). A size already made
/// exactly is used as it is; any other is scaled (bilinear, whole numbers only) from
/// one picture made at `master` and kept, instead of being made afresh at every new
/// size the first time the finger passes (that took most of each zoom frame).
#[allow(clippy::too_many_arguments)]
pub fn draw_over_zoom(i: usize, color: Color, x: usize, y: usize, size: usize, pressed: bool, leaned: bool, master: usize) {
    let hh = if leaned { (size as f32 * LEAN_HEIGHT) as usize } else { size };
    let base = (i as u64) | (size as u64) << 8 | (pressed as u64) << 34 | color_key(color);
    // The exact caches' keys (leaned ones carry bit 40), and this cache's own.
    let (exact, key) = if leaned { (&LEANED_CACHE, base | 1 << 40) } else { (&ALPHA_CACHE, base) };
    let zkey = base | (leaned as u64) << 36;
    let have = exact.lock().iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
    let px = match have.or_else(|| ZOOM_CACHE.lock().iter().find(|(k, _)| *k == zkey).map(|(_, v)| v.clone())) {
        Some(v) => v,
        None => {
            let master = master.max(size);
            let (big, bh) = if leaned {
                let bh = (master as f32 * LEAN_HEIGHT) as usize;
                (leaned_pic(i, color, master, pressed, bh), bh)
            } else {
                (alpha_pic(i, color, master, pressed), master)
            };
            let v = alloc::sync::Arc::new(scale_pic(&big, master, bh, size, hh, leaned));
            let mut c = ZOOM_CACHE.lock();
            if c.len() >= 256 {
                c.remove(0);
            }
            c.push((zkey, v.clone()));
            v
        }
    };
    if leaned {
        put_premul(x, y + size - hh, size, hh, &px);
    } else {
        put_straight(x, y, size, size, &px);
    }
}

/// Zoom pictures scaled from a bigger one, by icon, size, state and lean.
static ZOOM_CACHE: spin::Mutex<alloc::vec::Vec<(u64, AlphaPixels)>> = spin::Mutex::new(alloc::vec::Vec::new());

/// Scale a (colour, cover) picture `sw` x `sh` to `w` x `h`, bilinear in 1/256 steps.
/// `premul`: colours are already times cover; otherwise they are weighted by cover.
fn scale_pic(src: &[(Color, u8)], sw: usize, sh: usize, w: usize, h: usize, premul: bool) -> alloc::vec::Vec<(Color, u8)> {
    let mut out = alloc::vec![(Color(0, 0, 0), 0u8); w * h];
    if sw == 0 || sh == 0 || w == 0 || h == 0 || src.len() < sw * sh {
        return out;
    }
    // Source position of a destination pixel's centre, in 1/256 pixels.
    let at = |d: usize, sn: usize, dn: usize| -> (usize, usize, u32) {
        let f = ((2 * d + 1) * sn * 128 / dn).saturating_sub(128);
        let i0 = (f >> 8).min(sn - 1);
        (i0, (i0 + 1).min(sn - 1), (f & 255) as u32)
    };
    let cols: alloc::vec::Vec<(usize, usize, u32)> = (0..w).map(|x| at(x, sw, w)).collect();
    for y in 0..h {
        let (y0, y1, ty) = at(y, sh, h);
        for (x, &(x0, x1, tx)) in cols.iter().enumerate() {
            let taps = [(y0 * sw + x0, (256 - tx) * (256 - ty)), (y0 * sw + x1, tx * (256 - ty)), (y1 * sw + x0, (256 - tx) * ty), (y1 * sw + x1, tx * ty)];
            let (mut r, mut g, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
            for (k, wt) in taps {
                let (c, cov) = src[k];
                let wc = if premul { wt } else { wt * cov as u32 / 255 };
                r += c.0 as u32 * wc;
                g += c.1 as u32 * wc;
                b += c.2 as u32 * wc;
                a += cov as u32 * wt;
            }
            let cov = (a + 32768) >> 16;
            if cov == 0 {
                continue;
            }
            let c = if premul {
                Color(((r + 32768) >> 16).min(255) as u8, ((g + 32768) >> 16).min(255) as u8, ((b + 32768) >> 16).min(255) as u8)
            } else {
                // Weighted by cover: divide by the cover's own weight.
                let wsum = (a / 255).max(1);
                Color((r / wsum).min(255) as u8, (g / wsum).min(255) as u8, (b / wsum).min(255) as u8)
            };
            out[y * w + x] = (c, cov.min(255) as u8);
        }
    }
    out
}

/// Like `draw_over`, but leaning back into the screen in perspective: the bottom edge
/// stays where it is (standing on the dock), the top edge is narrower and lower.
/// `x`, `y`, `size` are the upright square.
pub fn draw_over_leaned(i: usize, color: Color, x: usize, y: usize, size: usize, pressed: bool) {
    let hh = (size as f32 * LEAN_HEIGHT) as usize;
    let top = y + size - hh;
    let px = leaned_pic(i, color, size, pressed, hh);
    put_premul(x, top, size, hh, &px);
}

/// The leaned picture of icon `i` at `size` (`hh` high), made once per icon and size
/// (it was resampled pixel by pixel at every dock repaint, ten times a plain icon's
/// cost: the dock felt sluggish with apps open).
fn leaned_pic(i: usize, color: Color, size: usize, pressed: bool, hh: usize) -> AlphaPixels {
    let key = (i as u64) | (size as u64) << 8 | (pressed as u64) << 34 | color_key(color) | 1 << 40;
    let cached = LEANED_CACHE.lock().iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
    match cached {
        Some(v) => v,
        None => {
            let v = alloc::sync::Arc::new(render_leaned(i, color, size, pressed, hh));
            let mut c = LEANED_CACHE.lock();
            if c.len() >= 64 {
                c.remove(0);
            }
            c.push((key, v.clone()));
            v
        }
    }
}

/// Leaned pictures (premultiplied colour, cover), by icon, size and state.
static LEANED_CACHE: spin::Mutex<alloc::vec::Vec<(u64, AlphaPixels)>> = spin::Mutex::new(alloc::vec::Vec::new());

/// Icon `i` leaned back (a touch of perspective), `size` wide and `hh` high: each
/// pixel's colour already multiplied by how much it covers.
fn render_leaned(i: usize, color: Color, size: usize, pressed: bool, hh: usize) -> alloc::vec::Vec<(Color, u8)> {
    const TOP: f32 = 0.82; // top edge width against the bottom edge
    let key = (i as u64) | (size as u64) << 8 | (pressed as u64) << 34 | color_key(color);
    let cached = ALPHA_CACHE.lock().iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
    let px = match cached {
        Some(v) => v,
        None => {
            let v = render_alpha(i, color, size, pressed);
            let mut c = ALPHA_CACHE.lock();
            if c.len() >= 512 {
                c.remove(0);
            }
            c.push((key, v.clone()));
            v
        }
    };
    let s = size as f32;
    let sample = |u: f32, v: f32| -> (f32, f32, f32, f32) {
        let (u, v) = (u - 0.5, v - 0.5);
        let fl = |f: f32| {
            let t = f as i32 as f32;
            if t > f { t - 1.0 } else { t }
        };
        let (x0, y0) = (fl(u), fl(v));
        let (fx, fy) = (u - x0, v - y0);
        let mut acc = (0.0, 0.0, 0.0, 0.0);
        for (dx, dy, w) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
            let (sx, sy) = (x0 as i32 + dx, y0 as i32 + dy);
            if sx < 0 || sy < 0 || sx >= size as i32 || sy >= size as i32 || w <= 0.0 {
                continue;
            }
            let (c, a) = px[sy as usize * size + sx as usize];
            let a = a as f32 / 255.0 * w;
            acc.0 += c.0 as f32 * a;
            acc.1 += c.1 as f32 * a;
            acc.2 += c.2 as f32 * a;
            acc.3 += a;
        }
        acc
    };
    let mut out = alloc::vec![(Color(0, 0, 0), 0u8); size * hh];
    let cx = s / 2.0;
    for row in 0..hh {
        // t: 0 at the top edge, 1 at the bottom. Rows near the top are farther
        // away, so they cover more of the picture (a touch of perspective).
        let t = (row as f32 + 0.5) / hh as f32;
        let v = s * (t * (1.0 + 0.12 * (1.0 - t)));
        let scale = TOP + (1.0 - TOP) * t;
        // Farther (upper) rows a little darker, like light falling off.
        let shade = 0.88 + 0.12 * t;
        for col in 0..size {
            let u = (col as f32 + 0.5 - cx) / scale + cx;
            if u < -1.0 || u > s + 1.0 {
                continue;
            }
            let (r, g, b, a) = sample(u, v);
            if a <= 0.0 {
                continue;
            }
            let q = |f: f32| (f * shade).clamp(0.0, 255.0) as u8;
            out[row * size + col] = (Color(q(r), q(g), q(b)), (a.min(1.0) * 255.0 + 0.5) as u8);
        }
    }
    out
}

/// Fill the blend cache for icon `i` at `size` (see `draw_over`).
pub fn prerender(i: usize, color: Color, size: usize) {
    let key = (i as u64) | (size as u64) << 8 | color_key(color);
    if ALPHA_CACHE.lock().iter().any(|(k, _)| *k == key) {
        return;
    }
    let v = render_alpha(i, color, size, false);
    let mut c = ALPHA_CACHE.lock();
    if c.len() >= 512 {
        c.remove(0);
    }
    c.push((key, v));
}

/// The colour's part of a cache key (one symbol can come in two colours).
fn color_key(c: Color) -> u64 {
    (c.0 as u64) << 40 | (c.1 as u64) << 48 | (c.2 as u64) << 56
}

type AlphaPixels = alloc::sync::Arc<alloc::vec::Vec<(Color, u8)>>;
static ALPHA_CACHE: spin::Mutex<alloc::vec::Vec<(u64, AlphaPixels)>> = spin::Mutex::new(alloc::vec::Vec::new());

fn render_alpha(i: usize, color: Color, size: usize, pressed: bool) -> AlphaPixels {
    alloc::sync::Arc::new(pixels(style(), i, color, size, pressed))
}

fn pixels(k: u8, i: usize, color: Color, size: usize, pressed: bool) -> alloc::vec::Vec<(Color, u8)> {
    let s = size as f32;
    let px = 2.0 / s;
    let face = Face::new(k, i, color, px, 1.18);
    let mut out = alloc::vec::Vec::with_capacity(size * size);
    for py in 0..size {
        for qx in 0..size {
            let p = P((qx as f32 + 0.5) / s * 2.0 - 1.0, (py as f32 + 0.5) / s * 2.0 - 1.0);
            let d_tile = outline(k, p, px);
            let a = (0.5 - d_tile / px).clamp(0.0, 1.0);
            if a <= 0.0 {
                out.push((Color(0, 0, 0), 0));
                continue;
            }
            let mut c = face.at(p, d_tile);
            if pressed {
                c = darken(c, 0.35);
            }
            out.push((c, (a * 255.0 + 0.5) as u8));
        }
    }
    out
}

const WHITE: Color = Color(255, 255, 255);

/// A tile with no symbol on it, for pictures drawn on top (the Recycle Bin).
pub const BLANK: usize = 99;

/// How icons look (theme::STYLES).
static STYLE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

pub fn style() -> u8 {
    STYLE.load(core::sync::atomic::Ordering::Relaxed)
}

pub fn set_style(k: u8) {
    if STYLE.swap(k, core::sync::atomic::Ordering::Relaxed) != k {
        forget();
        ALPHA_CACHE.lock().clear();
    }
}

/// The distance to the edge of a tile in style `k`, `less` smaller than the whole square.
fn outline(k: u8, p: P, less: f32) -> f32 {
    match k {
        2 => circle(p, P(0.0, 0.0), 1.0 - less),
        4 => rrect(p, P(0.0, 0.0), 1.0 - less, 1.0 - less, 0.64),
        _ => rrect(p, P(0.0, 0.0), 1.0 - less, 1.0 - less, 0.45),
    }
}

/// Icon `i` in style `k`, ready to be asked for the colour of each of its pixels.
struct Face {
    k: u8,
    i: usize,
    color: Color,
    /// The tile's colour at its top and its bottom.
    tile: (Color, Color),
    /// The size of a pixel.
    px: f32,
    /// How much smaller the symbol is than the tile.
    zoom: f32,
}

impl Face {
    fn new(k: u8, i: usize, color: Color, px: f32, zoom: f32) -> Face {
        let (tile, color) = match k {
            1 => ((color, color), WHITE),
            2 => ((lighten(color, 0.14), darken(color, 0.10)), WHITE),
            3 => ((Color(0x0D, 0x14, 0x20), Color(0x0D, 0x14, 0x20)), lighten(color, 0.22)),
            4 => ((mix(WHITE, color, 0.24), mix(WHITE, color, 0.24)), darken(color, 0.22)),
            5 => ((Color(0x5A, 0x60, 0x6C), Color(0x3A, 0x3F, 0x49)), Color(0xEE, 0xF0, 0xF4)),
            _ => ((lighten(color, 0.22), darken(color, 0.18)), WHITE),
        };
        Face { k, i, color, tile, px, zoom: if k == 2 { zoom * 1.12 } else { zoom } }
    }

    /// The colour at `p`, which is `d` from the tile's edge (`outline`; inside: less than 0).
    fn at(&self, p: P, d: f32) -> Color {
        let (px, zoom, t) = (self.px, self.zoom, (p.1 + 1.0) / 2.0);
        let sym = (0.5 - symbol(self.i, P(p.0 * zoom, p.1 * zoom)) / zoom / px).clamp(0.0, 1.0);
        let tile = if self.tile.0 == self.tile.1 { self.tile.0 } else { mix(self.tile.0, self.tile.1, t) };
        match self.k {
            // A ring in the symbol's colour.
            3 => mix(tile, self.color, (0.5 - (abs(d + 0.05) - 0.045) / px).clamp(0.0, 1.0).max(sym)),
            0 => {
                // A faint lighter rim at the top edge.
                let rim = (1.0 - abs(d + 2.0 * px) / (1.5 * px)).clamp(0.0, 1.0) * (1.0 - t) * 0.35;
                mix(lighten(tile, rim), self.color, sym * 0.97)
            }
            _ => mix(tile, self.color, sym),
        }
    }
}

/// Icon `i` in style `k` as colours and how solid each is, to show the styles.
pub fn sample(k: u8, i: usize, color: Color, size: usize) -> alloc::vec::Vec<(Color, u8)> {
    pixels(k, i, color, size, false)
}

/// The finished icons on the wallpaper no longer fit it: it changed.
pub fn forget() {
    CACHE.lock().clear();
}

static CACHE: spin::Mutex<alloc::vec::Vec<(u64, alloc::sync::Arc<alloc::vec::Vec<Color>>)>> = spin::Mutex::new(alloc::vec::Vec::new());

fn render(i: usize, color: Color, y: usize, size: usize, under: &dyn Fn(usize) -> Color, pressed: bool, shadow: bool) -> alloc::sync::Arc<alloc::vec::Vec<Color>> {
    let s = size as f32;
    let px = 2.0 / s; // one pixel in unit coordinates
    let pad = if shadow { size / 10 } else { 0 };
    let k = style();
    let face = Face::new(k, i, color, px, 1.18);
    let w = size + pad / 2;
    let mut out = alloc::vec![Color(0, 0, 0); w * (size + pad)];
    {
        for py in 0..size + pad {
            let bg = under(y + py);
            for qx in 0..size + pad / 2 {
                let qxi = qx as isize - (pad / 4) as isize;
                let p = P((qxi as f32 + 0.5) / s * 2.0 - 1.0, (py as f32 + 0.5) / s * 2.0 - 1.0);
                // The tile: a rounded square with iOS-like corners.
                let d_tile = outline(k, p, px);
                let tile_a = (0.5 - d_tile / px).clamp(0.0, 1.0);
                let mut col = bg;
                if shadow {
                    let ds = outline(k, P(p.0, p.1 - 0.08), 0.04);
                    let a = (1.0 - ds / 0.14).clamp(0.0, 1.0) * 0.35;
                    if a > 0.0 {
                        col = darken(col, a);
                    }
                }
                if tile_a > 0.0 {
                    let mut c = face.at(p, d_tile);
                    if pressed {
                        c = darken(c, 0.35);
                    }
                    col = mix(col, c, tile_a);
                }
                out[py * w + qx] = col;
            }
        }
    }
    alloc::sync::Arc::new(out)
}

/// A small Settings-style badge: symbol `i` in white on a rounded square of
/// `color`, `size` pixels at (x, y), with smooth corners against `under`.
#[allow(dead_code)] // (for Settings' program)
#[track_caller]
pub fn badge(i: usize, color: Color, x: usize, y: usize, size: usize, under: Color) {
    let (_, under) = light_pair(core::panic::Location::caller(), x, y, WHITE, under);
    let s = size as f32;
    let px = 2.0 / s;
    let r = s * 0.24;
    let h = s / 2.0;
    let k = style();
    let face = Face::new(k, i, color, px, 0.92);
    framebuffer::with_console(|c| {
        for py in 0..size {
            for qx in 0..size {
                let (fx, fy) = (qx as f32 + 0.5, py as f32 + 0.5);
                if k != 0 {
                    let p = P(fx / s * 2.0 - 1.0, fy / s * 2.0 - 1.0);
                    let d = outline(k, p, 0.0);
                    let a = (0.5 - d / px).clamp(0.0, 1.0);
                    if a > 0.0 {
                        c.put_rgb(x + qx, y + py, mix(under, face.at(p, d), a));
                    }
                    continue;
                }
                let edge = rrect_px(fx, fy, h, h, h, h, r);
                let a_tile = (0.5 - edge).clamp(0.0, 1.0);
                if a_tile <= 0.0 {
                    continue;
                }
                // The symbol a little bigger than on the big icons (it is small here).
                const K: f32 = 0.85;
                let p = P((fx / s * 2.0 - 1.0) * K, (fy / s * 2.0 - 1.0) * K);
                let a_sym = (0.5 - symbol(i, p) / (px * K)).clamp(0.0, 1.0);
                let tile = mix(color, Color(255, 255, 255), a_sym);
                c.put_rgb(x + qx, y + py, mix(under, tile, a_tile));
            }
        }
    });
}
