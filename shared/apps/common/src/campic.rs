//! The camera's picture making: raw sensor frames to colour, noise reduction for dark
//! rooms (over time for the live view and video, several frames merged for a photo),
//! and what the learning part (`camlearn.rs`) needs to know about a frame.
//!
//! All whole-number arithmetic: the kernel's target does floating point in software.
//! Half-size pixels are packed three to a u64 (`pack`), 21 bits a colour, each a
//! 10-bit sensor value with 6 more bits below the point, so that averages keep
//! their precision and three colours are blended with one multiplication.
//!
//! Only `core` + `alloc`, so the same file is compiled on a PC for its tests.

use alloc::vec;
use alloc::vec::Vec;

/// What the Camera app's sliders and switches ask for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Adjust {
    pub auto_exp: bool,
    /// Manual exposure, 0..=100 (log scale from very short to the longest at 8x gain).
    pub exposure: u8,
    /// -50..=50 each.
    pub brightness: i8,
    pub contrast: i8,
    pub saturation: i8,
    /// 0 auto, 1 sun, 2 cloud, 3 lamp.
    pub wb: u8,
}

impl Adjust {
    pub const DEFAULT: Adjust = Adjust { auto_exp: true, exposure: 50, brightness: 0, contrast: 0, saturation: 0, wb: 0 };
}

/// A RAW10 BGGR frame's shape as the receiver writes it.
#[derive(Clone, Copy)]
pub struct Geom {
    pub w: usize,
    pub h: usize,
    pub bpl: usize,
    pub black: u16,
}

/// What one frame looked like, for auto exposure.
#[derive(Clone, Copy, Default)]
pub struct FrameStats {
    /// Average green above black in the centre of the picture.
    pub mean: u32,
    /// The same over the whole picture.
    pub all: u32,
    /// Per mille of pixels that are clipped.
    pub clipped: u32,
}

/// Bits below the point in a packed colour.
const FINE: u32 = 6;
const LANE: u64 = 0x1F_FFFF;

#[inline]
fn pack(r: u32, g: u32, b: u32) -> u64 {
    r as u64 | (g as u64) << 21 | (b as u64) << 42
}

#[inline]
fn unpack(v: u64) -> (u32, u32, u32) {
    ((v & LANE) as u32, (v >> 21 & LANE) as u32, (v >> 42) as u32)
}

/// Brightness of a packed pixel for comparing pixels: r + 2g + b.
#[inline]
fn sum4(v: u64) -> i32 {
    let (r, g, b) = unpack(v);
    (r + 2 * g + b) as i32
}

/// A line packed 25 pixels per 32 bytes into plain 10-bit values.
fn unpack_line(line: &[u8], out: &mut [u16]) {
    for (src, dst) in line.chunks_exact(32).zip(out.chunks_mut(25)) {
        let mut px = [0u16; 25];
        for k in 0..6 {
            // Four pixels in five bytes.
            let s = &src[k * 5..k * 5 + 5];
            let v = s[0] as u64 | (s[1] as u64) << 8 | (s[2] as u64) << 16 | (s[3] as u64) << 24 | (s[4] as u64) << 32;
            for i in 0..4 {
                px[k * 4 + i] = (v >> (10 * i)) as u16 & 0x3FF;
            }
        }
        px[24] = (src[30] as u16 | (src[31] as u16) << 8) & 0x3FF;
        dst.copy_from_slice(&px[..dst.len()]);
    }
}

/// A frame at half size (one packed pixel per 2x2 Bayer block). The sensor's black
/// level is still in it: noise swings below black too, and cutting that off before
/// averaging would turn shadows grey and tinted. `remove_black` comes after.
pub fn half(frame: &[u8], g: &Geom) -> (Vec<u64>, FrameStats) {
    let (w, h) = (g.w / 2, g.h / 2);
    let mut out = Vec::with_capacity(w * h);
    let (mut l0, mut l1) = (vec![0u16; g.w], vec![0u16; g.w]);
    let (mut clipped, mut all, mut centre) = (0u32, 0u64, 0u64);
    for y in 0..h {
        unpack_line(&frame[2 * y * g.bpl..][..g.bpl], &mut l0);
        unpack_line(&frame[(2 * y + 1) * g.bpl..][..g.bpl], &mut l1);
        let start = out.len();
        for (a, b) in l0.chunks_exact(2).zip(l1.chunks_exact(2)) {
            // BGGR: blue and green, then green and red.
            clipped += (a[1].max(b[0]) >= 1000) as u32;
            let green = a[1] as u32 + b[0] as u32;
            out.push(pack((b[1] as u32) << FINE, green << (FINE - 1), (a[0] as u32) << FINE));
        }
        let row = &out[start..];
        let line = |r: &[u64]| r.iter().map(|v| v >> 21 & LANE).sum::<u64>() >> FINE;
        all += line(row);
        if y >= h / 4 && y < h * 3 / 4 {
            centre += line(&row[w / 4..w * 3 / 4]);
        }
    }
    // The sensor's first line comes out wrong (a thin cyan line along the top of the
    // Surface's pictures): the top row is a copy of the one below it.
    if h > 1 {
        out.copy_within(w..2 * w, 0);
    }
    let n = (w * h) as u64;
    let centre_n = ((w * 3 / 4 - w / 4) * (h * 3 / 4 - h / 4)) as u64;
    let level = |sum: u64, n: u64| (sum / n.max(1)).saturating_sub(g.black as u64) as u32;
    (out, FrameStats { mean: level(centre, centre_n), all: level(all, n), clipped: (clipped as u64 * 1000 / n) as u32 })
}

/// Take the sensor's black level off (after any averaging).
pub fn remove_black(px: &mut [u64], black: u16) {
    let k = (black as u32) << FINE;
    for v in px {
        let (r, g, b) = unpack(*v);
        *v = pack(r.saturating_sub(k), g.saturating_sub(k), b.saturating_sub(k));
    }
}

/// The levels and grey balance measured on a picture.
#[derive(Clone, Copy, Debug)]
pub struct Levels {
    /// Red and blue gains to make the average grey, x1024.
    pub gr: u64,
    pub gb: u64,
    /// Black and white points (green, FINE more bits).
    pub lo: u64,
    pub hi: u64,
}

impl Levels {
    pub fn measure(px: &[u64]) -> Levels {
        let mut hist = [0u32; 1024];
        let (mut sr, mut sg, mut sb, mut n) = (0u64, 0u64, 0u64, 0u64);
        for &v in px.iter().step_by(3) {
            let (r, g, b) = unpack(v);
            sr += r as u64;
            sg += g as u64;
            sb += b as u64;
            hist[(g >> FINE).min(1023) as usize] += 1;
            n += 1;
        }
        let one = n << FINE;
        let (mr, mg, mb) = (sr.max(one), sg.max(one), sb.max(one));
        let pick = |per_mille: u64| {
            let want = n * per_mille / 1000;
            let mut acc = 0u64;
            for (v, c) in hist.iter().enumerate() {
                acc += *c as u64;
                if acc >= want {
                    return v as u64;
                }
            }
            1023
        };
        let lo = pick(10);
        let hi = pick(995).max(lo + 64);
        Levels { gr: mg * 1024 / mr, gb: mg * 1024 / mb, lo: lo << FINE, hi: hi << FINE }
    }

    /// A quarter of the way to `new`: levels measured frame by frame make video flicker.
    pub fn ease(&mut self, new: &Levels) {
        let e = |a: &mut u64, b: u64| *a = (*a * 3 + b + 2) / 4;
        e(&mut self.gr, new.gr);
        e(&mut self.gb, new.gb);
        e(&mut self.lo, new.lo);
        e(&mut self.hi, new.hi);
    }
}

/// How a frame's colours are turned into picture colours.
pub struct Tone {
    gr: u64,
    gb: u64,
    lo: u64,
    /// 1023 / (white - black), x2^20.
    mul: u64,
    /// Linear 0..1023 (after levels) -> 0..255 with gamma, contrast and brightness.
    lut: [u8; 1024],
    /// Saturation x100.
    sat: i32,
}

impl Tone {
    pub fn new(l: &Levels, a: &Adjust) -> Tone {
        let mut lut = [0u8; 1024];
        let k = 100 + a.contrast as i32; // 50..150 %
        // Gamma ~1/2: square root of 0..65025 (it only grows along the table).
        let mut root = 0u32;
        for (i, o) in lut.iter_mut().enumerate() {
            let t = i as u32 * 65025 / 1023;
            while (root + 1) * (root + 1) <= t {
                root += 1;
            }
            let v = (root as i32 - 128) * k / 100 + 128 + a.brightness as i32 * 128 / 100;
            *o = v.clamp(0, 255) as u8;
        }
        // White balance presets: warmer or cooler than the measured grey.
        let (mr, mb) = match a.wb {
            1 => (1075, 950),
            2 => (1150, 890),
            3 => (870, 1200),
            _ => (1024, 1024),
        };
        let span = l.hi.saturating_sub(l.lo).max(1);
        Tone { gr: l.gr * mr / 1024, gb: l.gb * mb / 1024, lo: l.lo, mul: (1023 << 20) / span, lut, sat: 100 + 2 * a.saturation as i32 }
    }

    /// A linear colour (FINE bits below the point) to 0xRRGGBB.
    #[inline]
    fn rgb(&self, r: u32, g: u32, b: u32) -> u32 {
        let c = |v: u32, k: u64| -> i32 {
            let v = (v as u64 * k) >> 10;
            self.lut[((v.saturating_sub(self.lo) * self.mul) >> 20).min(1023) as usize] as i32
        };
        let (mut r, mut g, mut b) = (c(r, self.gr), c(g, 1024), c(b, self.gb));
        if self.sat != 100 {
            let y = (r * 77 + g * 150 + b * 29) >> 8;
            r = (y + (r - y) * self.sat / 100).clamp(0, 255);
            g = (y + (g - y) * self.sat / 100).clamp(0, 255);
            b = (y + (b - y) * self.sat / 100).clamp(0, 255);
        }
        (r as u32) << 16 | (g as u32) << 8 | b as u32
    }

    /// A half-size picture as 0xRRGGBB.
    pub fn apply(&self, px: &[u64]) -> Vec<u32> {
        px.iter()
            .map(|&v| {
                let (r, g, b) = unpack(v);
                self.rgb(r, g, b)
            })
            .collect()
    }
}

// ---- noise ----

/// How strong the noise is at each brightness (black level included): standard
/// deviation of `sum4`, in 64 steps of brightness.
#[derive(Clone, Copy)]
pub struct Noise {
    sd: [i32; 64],
    black: u16,
}

/// `sum4` of a white pixel is 4 * 1023 << FINE: 18 bits; the top six index `Noise::sd`.
const LEVEL_SHIFT: u32 = 12;

fn isqrt(v: u64) -> u64 {
    if v < 2 {
        return v;
    }
    let mut x = 1u64 << (v.ilog2() / 2 + 1);
    loop {
        let y = (x + v / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

impl Noise {
    /// Measured on one frame: in small blocks, how much neighbouring pixels differ. The
    /// calmest quarter of the blocks of similar brightness are flat areas, where that
    /// is noise and not detail. A line (variance = a + b x brightness, as sensors
    /// behave) through those gives the noise at every brightness.
    pub fn measure(px: &[u64], w: usize, h: usize, black: u16) -> Noise {
        const N: usize = 8;
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); 64];
        for by in (0..h.saturating_sub(N)).step_by(N * 2) {
            for bx in (0..w.saturating_sub(N + 1)).step_by(N * 2) {
                let (mut dif, mut sum) = (0u32, 0u32);
                for y in by..by + N {
                    let row = &px[y * w + bx..][..N + 1];
                    let mut last = sum4(row[0]);
                    for &v in &row[1..] {
                        let s = sum4(v);
                        dif += s.abs_diff(last);
                        sum += s as u32;
                        last = s;
                    }
                }
                let n = (N * N) as u32;
                bins[((sum / n) >> LEVEL_SHIFT).min(63) as usize].push(dif / n);
            }
        }
        // Weighted least squares over the bins: x = brightness step, y = variance.
        let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0i64, 0i64, 0i64, 0i64, 0i64);
        for (k, b) in bins.iter_mut().enumerate() {
            if b.len() < 8 {
                continue;
            }
            b.sort_unstable();
            // Mean |difference| of two pixels = 1.128 sd; the quarter point of
            // blocks this size reads a few percent low.
            let sd = b[b.len() / 4] as i64 * 15 / 16;
            let (x, y, wt) = (k as i64, sd * sd, (b.len() as i64).min(200));
            n += wt;
            sx += wt * x;
            sy += wt * y;
            sxx += wt * x * x;
            sxy += wt * x * y;
        }
        let mut sd = [0i32; 64];
        if n > 0 {
            let det = n * sxx - sx * sx;
            // More light never means less noise.
            let slope = if det > 0 { ((n as i128 * sxy as i128 - sx as i128 * sy as i128) / det as i128).max(0) as i64 } else { 0 };
            let base = (sy - slope * sx) / n;
            for (k, s) in sd.iter_mut().enumerate() {
                *s = isqrt((base + slope * k as i64).max(1) as u64) as i32;
            }
        }
        Noise { sd, black }
    }

    /// No noise known (single frames, where nothing is compared).
    pub fn none() -> Noise {
        Noise { sd: [0; 64], black: 0 }
    }

    #[inline]
    fn at(&self, s: i32) -> i32 {
        self.sd[(s >> LEVEL_SHIFT).clamp(0, 63) as usize]
    }

    /// How noisy the picture looks once its levels are stretched: the noise in the
    /// darker tones as per mille of the white - black range.
    pub fn visible(&self, l: &Levels) -> u32 {
        let s = 4 * (l.lo + (l.hi - l.lo) / 4 + ((self.black as u64) << FINE)) as i32;
        (self.at(s) as u64 * 1000 / (4 * (l.hi - l.lo).max(1))) as u32
    }

    /// From this on (per mille, `visible`), noise reduction is worth its time.
    pub const WORTH: u32 = 12;
}

/// Side of the squares motion is judged in (half-size pixels).
const CELL: usize = 4;

/// Noise reduction over time: a running average that starts again wherever something
/// moved.
pub struct Temporal {
    w: usize,
    h: usize,
    /// The average (black level included).
    avg: Vec<u64>,
    /// Frames averaged so far, per cell.
    n: Vec<u8>,
}

impl Temporal {
    /// Most frames the average leans on (a new frame then counts 2/16).
    const MOST: u8 = 7;

    pub fn new(w: usize, h: usize) -> Temporal {
        Temporal { w, h, avg: Vec::new(), n: vec![0; w.div_ceil(CELL) * h.div_ceil(CELL)] }
    }

    /// Forget the average (another picture altogether).
    pub fn reset(&mut self) {
        self.avg = Vec::new();
    }

    /// Per mille of the picture that moved, and `px` averaged with the frames before.
    /// `exposure_moved`: the sensor's exposure changed lately, so brightness as a
    /// whole may have shifted without anything moving.
    pub fn add(&mut self, px: &mut [u64], noise: &Noise, exposure_moved: bool) -> u32 {
        let (w, h) = (self.w, self.h);
        if self.avg.len() != px.len() {
            self.avg = px.to_vec();
            self.n.fill(1);
            return 0;
        }
        if exposure_moved {
            let black = (noise.black as u64) << FINE;
            let n = px.len().div_ceil(7) as u64;
            let total = |p: &[u64]| p.iter().step_by(7).map(|v| v >> 21 & LANE).sum::<u64>().saturating_sub(n * black).max(n);
            let k = (total(px) * 1024 / total(&self.avg)).clamp(128, 8192) as i64;
            if (k - 1024).abs() > 12 {
                for v in self.avg.iter_mut() {
                    let (r, g, b) = unpack(*v);
                    let black = black as i64;
                    let s = |c: u32| (((c as i64 - black) * k >> 10) + black).clamp(0, 0xFFFF) as u32;
                    *v = pack(s(r), s(g), s(b));
                }
            }
        }
        let cw = w.div_ceil(CELL);
        let ch = h.div_ceil(CELL);
        // How far each cell's average moved, against what noise alone would do.
        let mut moved = vec![0u8; cw * ch]; // 0 still, 1 perhaps, 2 yes
        let mut dif = vec![(0i32, 0i32, 0i32); cw];
        let mut movers = 0u32;
        for cy in 0..ch {
            dif.fill((0, 0, 0));
            let rows = CELL.min(h - cy * CELL);
            for y in cy * CELL..cy * CELL + rows {
                let (a, b) = (&px[y * w..][..w], &self.avg[y * w..][..w]);
                for ((a, b), d) in a.chunks(CELL).zip(b.chunks(CELL)).zip(dif.iter_mut()) {
                    for (&p, &q) in a.iter().zip(b) {
                        let ((r, g, b), (r1, g1, b1)) = (unpack(p), unpack(q));
                        let (red, blue) = (r as i32 - r1 as i32, b as i32 - b1 as i32);
                        // Brightness, and colour: something red may pass in front of
                        // something equally bright.
                        d.0 += red + blue + 2 * (g as i32 - g1 as i32);
                        d.1 += (r1 + 2 * g1 + b1) as i32;
                        d.2 += red - blue;
                    }
                }
            }
            for (cx, d) in dif.iter().enumerate() {
                let count = (rows * CELL.min(w - cx * CELL)) as i32;
                let sd = noise.at(d.1 / count).max(1);
                // The mean of 16 pixels is four times steadier: 3 and 6 deviations.
                let m = d.0.abs().max(d.2.abs()) / count;
                moved[cy * cw + cx] = if m * 4 > sd * 6 { 2 } else { (m * 4 > sd * 3) as u8 };
                movers += (m * 4 > sd * 6) as u32;
            }
        }
        for cy in 0..ch {
            for cx in 0..cw {
                // The edge of something moving crosses into the cells beside it.
                let mut worst = moved[cy * cw + cx];
                let mut near = 0;
                for y in cy.saturating_sub(1)..(cy + 2).min(ch) {
                    for x in cx.saturating_sub(1)..(cx + 2).min(cw) {
                        near = near.max(moved[y * cw + x]);
                    }
                }
                if near == 2 {
                    worst = 2;
                }
                let n = &mut self.n[cy * cw + cx];
                *n = match worst {
                    0 => (*n + 1).min(Self::MOST + 1),
                    1 => (*n / 2 + 1).max(2),
                    _ => 1,
                };
            }
        }
        // avg += (new - avg) / n, in sixteenths.
        const SHARE: [u64; 9] = [16, 16, 8, 5, 4, 3, 3, 2, 2];
        const LOW20: u64 = 0xFFFF | 0xFFFF << 21 | 0xFFFF << 42;
        const HALF: u64 = 8 | 8 << 21 | 8 << 42;
        for y in 0..h {
            let ns = &self.n[y / CELL * cw..][..cw];
            let (a, b) = (&mut px[y * w..][..w], &mut self.avg[y * w..][..w]);
            for ((a, b), &n) in a.chunks_mut(CELL).zip(b.chunks_mut(CELL)).zip(ns) {
                let k = SHARE[n as usize];
                for (p, q) in a.iter_mut().zip(b) {
                    let v = ((*p * k + *q * (16 - k) + HALF) >> 4) & LOW20;
                    *p = v;
                    *q = v;
                }
            }
        }
        movers * 1000 / (cw * ch) as u32
    }

    /// Smooth what noise is left: each pixel becomes the average of those of its
    /// neighbours that differ from it by no more than noise would (edges stay).
    /// Cells averaged over many frames need less, or none (`visible`: `Noise::visible`).
    pub fn smooth(&self, px: &mut [u64], noise: &Noise, visible: u32) {
        let (w, h) = (self.w, self.h);
        if w < 3 || h < 3 || px.len() != w * h || self.avg.len() != px.len() {
            return;
        }
        let cw = w.div_ceil(CELL);
        // What is left of the noise after n frames, x16, times 2.5.
        const LEFT: [i32; 9] = [40, 40, 28, 23, 20, 17, 16, 15, 14];
        let done: [bool; 9] = core::array::from_fn(|n| visible * LEFT[n] as u32 / 40 <= Noise::WORTH);
        let mut s0: Vec<i32> = px[..w].iter().map(|&v| sum4(v)).collect();
        let mut s1: Vec<i32> = px[w..2 * w].iter().map(|&v| sum4(v)).collect();
        let mut up: Vec<u64> = px[..w].to_vec();
        for y in 1..h - 1 {
            let s2: Vec<i32> = px[(y + 1) * w..][..w].iter().map(|&v| sum4(v)).collect();
            let mid: Vec<u64> = px[y * w..][..w].to_vec();
            let ns = &self.n[y / CELL * cw..][..cw];
            let (head, below) = px.split_at_mut((y + 1) * w);
            let out = &mut head[y * w..];
            for x in 1..w - 1 {
                if done[ns[x / CELL] as usize] {
                    continue;
                }
                let c = s1[x];
                let t = noise.at(c) * LEFT[ns[x / CELL] as usize] >> 4;
                let (mut sum, mut n) = (0u64, 0u32);
                for (row, s) in [(&up[x - 1..x + 2], &s0[x - 1..x + 2]), (&mid[x - 1..x + 2], &s1[x - 1..x + 2]), (&below[x - 1..x + 2], &s2[x - 1..x + 2])] {
                    for i in 0..3 {
                        let near = (s[i] - c).abs() <= t;
                        sum += row[i] & (near as u64).wrapping_neg();
                        n += near as u32;
                    }
                }
                let (r, g, b) = unpack(sum);
                let k = RECIP[n as usize];
                out[x] = pack((r * k) >> 12, (g * k) >> 12, (b * k) >> 12);
            }
            up = mid;
            s0 = core::mem::replace(&mut s1, s2);
        }
    }
}

/// 4096 / n, rounded (n = 0 never happens: a pixel is always like itself).
const RECIP: [u32; 26] = {
    let mut t = [4096u32; 26];
    let mut n = 1;
    while n < 26 {
        t[n] = (4096 + n as u32 / 2) / n as u32;
        n += 1;
    }
    t
};

// ---- photos ----

/// Several full-size frames added up into one, for photos in the dark. Where something
/// moved after the first frame, the first frame is kept as it was.
pub struct Burst {
    g: Geom,
    sum: Vec<u16>,
    /// Frames added, per block of 2*CELL sensor pixels.
    n: Vec<u8>,
    /// The first frame's blocks: sum of all pixels, and red less blue.
    first: Vec<(i32, i32)>,
    pub frames: u32,
}

impl Burst {
    const SIDE: usize = 2 * CELL;
    /// Most frames that fit 16 bits (64 x 1023).
    pub const MOST: u32 = 16;

    pub fn new(g: Geom) -> Burst {
        let blocks = g.w.div_ceil(Self::SIDE) * g.h.div_ceil(Self::SIDE);
        Burst { g, sum: vec![0; g.w * g.h], n: vec![0; blocks], first: vec![(0, 0); blocks], frames: 0 }
    }

    /// Add a frame (`noise`: as measured on its half-size picture).
    pub fn add(&mut self, frame: &[u8], noise: &Noise) {
        let (g, side) = (self.g, Self::SIDE);
        if self.frames >= Self::MOST {
            return;
        }
        let bw = g.w.div_ceil(side);
        let mut lines = vec![0u16; g.w * side];
        for by in 0..g.h.div_ceil(side) {
            let rows = side.min(g.h - by * side);
            for y in 0..rows {
                unpack_line(&frame[(by * side + y) * g.bpl..][..g.bpl], &mut lines[y * g.w..][..g.w]);
            }
            for bx in 0..bw {
                let (x0, x1) = (bx * side, ((bx + 1) * side).min(g.w));
                let mut s = (0i32, 0i32);
                for y in (0..rows & !1).step_by(2) {
                    let (l0, l1) = (&lines[y * g.w + x0..y * g.w + x1], &lines[(y + 1) * g.w + x0..(y + 1) * g.w + x1]);
                    for (a, b) in l0.chunks_exact(2).zip(l1.chunks_exact(2)) {
                        let (blue, red) = (a[0] as i32, b[1] as i32);
                        s.0 += blue + red + a[1] as i32 + b[0] as i32;
                        s.1 += red - blue;
                    }
                }
                let k = by * bw + bx;
                let count = (rows * (x1 - x0)) as i32;
                if self.frames == 0 {
                    self.first[k] = s;
                } else {
                    // In `sum4` units: four pixels, FINE bits. The mean of 16 cells
                    // each from two frames: sd * sqrt(2) / 4.
                    let first = self.first[k];
                    let mean = (first.0 / count * 4) << FINE;
                    let d = (((s.0 - first.0).abs().max((s.1 - first.1).abs()) * 4) << FINE) / count;
                    if d * 4 > noise.at(mean) * 5 {
                        continue;
                    }
                }
                self.n[k] += 1;
                for y in 0..rows {
                    let at = (by * side + y) * g.w;
                    for (o, &v) in self.sum[at + x0..at + x1].iter_mut().zip(&lines[y * g.w + x0..y * g.w + x1]) {
                        *o += v;
                    }
                }
            }
        }
        self.frames += 1;
    }

    /// The photo, (w-1) x (h-1): each pixel from the 2x2 Bayer window starting there
    /// (one red, one blue, two greens whatever the parity).
    pub fn develop(self, tone: &Tone) -> (usize, usize, Vec<u32>) {
        let Burst { g, sum, n, .. } = self;
        let bw = g.w.div_ceil(Self::SIDE);
        // Sums to averages, black removed, FINE bits kept.
        let mut plane = sum;
        for (y, row) in plane.chunks_mut(g.w).enumerate() {
            let ns = &n[y / Self::SIDE * bw..][..bw];
            for (px, &k) in row.chunks_mut(Self::SIDE).zip(ns) {
                let k = k.max(1) as u32;
                for v in px {
                    *v = (((*v as u32) << FINE) / k).saturating_sub((g.black as u32) << FINE) as u16;
                }
            }
        }
        // The first line is wrong (see `half`): the top two are copies of the next two.
        if g.h > 3 {
            plane.copy_within(2 * g.w..4 * g.w, 0);
        }
        let (w, h) = (g.w - 1, g.h - 1);
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            // Blue lines (even) and red lines (odd), whichever comes first.
            let (l0, l1) = (&plane[y * g.w..][..g.w], &plane[(y + 1) * g.w..][..g.w]);
            let (bl, rl) = if y & 1 == 0 { (l0, l1) } else { (l1, l0) };
            for x in 0..w {
                let (b, g1) = if x & 1 == 0 { (bl[x], bl[x + 1]) } else { (bl[x + 1], bl[x]) };
                let (g2, r) = if x & 1 == 0 { (rl[x], rl[x + 1]) } else { (rl[x + 1], rl[x]) };
                out.push(tone.rgb(r as u32, (g1 as u32 + g2 as u32) / 2, b as u32));
            }
        }
        (w, h, out)
    }
}

/// Take the noise left out of a finished photo (0xRRGGBB): as `Temporal::smooth`, over
/// 5x5 pixels, with the noise measured on the photo itself.
pub fn clean_photo(px: &mut [u32], w: usize, h: usize) {
    if w < 16 || h < 16 || px.len() < w * h {
        return;
    }
    let sum = |v: u32| ((v >> 16 & 0xFF) + 2 * (v >> 8 & 0xFF) + (v & 0xFF)) as i32;
    // Noise by brightness: the calm quarter of blocks, pixels two apart (neighbours
    // share sensor pixels).
    let mut bins: [Vec<u32>; 8] = Default::default();
    for by in (0..h - 8).step_by(16) {
        for bx in (0..w - 10).step_by(16) {
            let (mut dif, mut tot) = (0u32, 0u32);
            for y in by..by + 8 {
                let row = &px[y * w + bx..][..10];
                for i in 0..8 {
                    let s = sum(row[i]);
                    dif += s.abs_diff(sum(row[i + 2]));
                    tot += s as u32;
                }
            }
            bins[(tot / 64 / 128).min(7) as usize].push(dif);
        }
    }
    let mut limit = [0i32; 8];
    let mut last = 0;
    for (l, b) in limit.iter_mut().zip(bins.iter_mut()) {
        if b.len() >= 8 {
            b.sort_unstable();
            // x 0.94 (difference to deviation) x 2.5; no more than a visible edge.
            last = (b[b.len() / 4] as i32 * 5 / 2 / 64).min(140);
        }
        *l = last;
    }
    if limit.iter().all(|&l| l < 6) {
        return; // clean already
    }
    let src: Vec<u32> = px[..w * h].to_vec();
    let sums: Vec<i16> = src.iter().map(|&v| sum(v) as i16).collect();
    for y in 2..h - 2 {
        for x in 2..w - 2 {
            let i = y * w + x;
            let c = sums[i] as i32;
            let t = limit[(c as usize / 128).min(7)];
            let (mut rb, mut g, mut n) = (0u32, 0u32, 0u32);
            for dy in 0..5 {
                let at = i + dy * w - 2 * w - 2;
                for (&v, &s) in src[at..at + 5].iter().zip(&sums[at..at + 5]) {
                    if (s as i32 - c).abs() <= t {
                        // Red and blue side by side: 25 x 255 fits 16 bits.
                        rb += v & 0xFF00FF;
                        g += v >> 8 & 0xFF;
                        n += 1;
                    }
                }
            }
            let k = RECIP[n as usize];
            let d = |v: u32| ((v * k + 2048) >> 12).min(255);
            px[i] = d(rb >> 16) << 16 | d(g) << 8 | d(rb & 0xFFFF);
        }
    }
}

// ---- how good a picture looks ----

/// Every so manyth pixel, for trying settings on.
pub fn sample(px: &[u64]) -> Vec<u64> {
    // A prime step, so the samples don't line up in columns.
    px.iter().step_by(97).copied().collect()
}

/// How far a picture developed this way is from a well-made one (lower is better), on
/// `sample`d pixels. Counts: brightness, contrast, lost shadows and highlights, colour,
/// and noise made visible (`noise`, per mille, `Noise::visible`); staying near neutral
/// settings counts a little, so that only real gains move them.
/// `night` 0..=100: how dark the place is. A dark room should still look like one.
pub fn badness(samples: &[u64], levels: &Levels, a: &Adjust, noise: u32, night: i64) -> i64 {
    let t = Tone::new(levels, a);
    let n = samples.len().max(1) as i64;
    let (mut sum, mut sq, mut chroma, mut lost) = (0i64, 0i64, 0i64, 0i64);
    for &v in samples {
        let (r, g, b) = unpack(v);
        let c = t.rgb(r, g, b);
        let (r, g, b) = ((c >> 16 & 0xFF) as i64, (c >> 8 & 0xFF) as i64, (c & 0xFF) as i64);
        let y = (r * 77 + g * 150 + b * 29) >> 8;
        sum += y;
        sq += y * y;
        chroma += r.max(g).max(b) - r.min(g).min(b);
        lost += (y <= 3 || y >= 252) as i64;
    }
    let mean = sum / n;
    let sd = isqrt((sq / n - mean * mean).max(0) as u64) as i64;
    let chroma = chroma / n;
    let lost = (lost * 1000 / n - 15).max(0);
    let far = |v: i64, want: i64, slack: i64| {
        let d = ((v - want).abs() - slack).max(0);
        d * d
    };
    let (br, co, sa) = (a.brightness as i64, a.contrast as i64, a.saturation as i64);
    // Noise as it comes out: contrast enlarges all of it, saturation the coloured part.
    let grain = noise as i64 * (100 + co) * (200 + sa) / 20_000;
    2 * far(mean, 118 - night * 30 / 100, 14)
        + 2 * far(sd, 60 - night * 8 / 100, 6)
        + far(chroma, 42 - night * 14 / 100, 10)
        + lost * lost / 40
        + grain * grain / 4
        + (br * br + co * co + sa * sa) / 4
}
