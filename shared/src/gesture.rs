//! Shared touch measures and finger speed, for every app (stage 1 of the touch plan).
//!
//! The constants follow Android's `ViewConfiguration`, and `VelocityTracker` follows
//! the default ("lsq2") strategy of Android's `VelocityTracker` (a least-squares
//! quadratic fit over the last 100 ms of a finger's movement). Both are from the
//! Android Open Source Project:
//!   frameworks/base/core/java/android/view/ViewConfiguration.java
//!   frameworks/native/libs/input/VelocityTracker.cpp
//!   frameworks/base/core/java/android/widget/OverScroller.java (fling curve)
//! Copyright (C) The Android Open Source Project.
//! Licensed under the Apache License, Version 2.0 (see NOTICE at the top of the repo);
//! the ideas and numbers are re-written here in Rust, not copied.
#![allow(dead_code)] // tap/double-tap measures: used by the gesture recogniser (stage 4)

use core::sync::atomic::{AtomicU64, Ordering};
use spin::Mutex;

use crate::touch::TouchEvent;

/// The screen's physical width (Surface Go 1: 10" 3:2 panel, about 211 x 141 mm).
const SCREEN_W_MM: f32 = 211.0;

/// Screen pixels per millimetre, from the framebuffer's current width (rotation aware).
pub fn px_per_mm() -> f32 {
    let (w, h) = crate::framebuffer::with_console(|c| (c.width(), c.height())).unwrap_or((1800, 1200));
    // The long side is always the 211 mm side.
    w.max(h) as f32 / SCREEN_W_MM
}

/// Android's "dp" is 1/160 inch; its constants are in dp, ours in millimetres.
const MM_PER_DP: f32 = 25.4 / 160.0;

fn dp(v: f32) -> f32 {
    v * MM_PER_DP * px_per_mm()
}

/// How far a finger may move before a touch counts as a drag, not a tap (8 dp).
pub fn touch_slop() -> i32 {
    dp(8.0) as i32
}

/// Two taps closer than this (100 dp) can make a double tap.
pub fn double_tap_slop() -> i32 {
    dp(100.0) as i32
}

/// Slowest and fastest flings, in pixels per second (50 and 8000 dp/s).
pub fn min_fling_px_s() -> f32 {
    dp(50.0)
}
pub fn max_fling_px_s() -> f32 {
    dp(8000.0)
}

/// A tap held longer than this is a press, not a tap (ms).
pub const TAP_TIMEOUT_MS: u64 = 100;
/// The second tap of a double tap must come within this time of the first lifting.
pub const DOUBLE_TAP_TIMEOUT_MS: u64 = 300;
/// ... but not sooner than this (a bouncing finger).
pub const DOUBLE_TAP_MIN_MS: u64 = 40;
/// Long press. Android uses 400 ms; the desktop has used 550 ms since launch, which
/// the owner is used to, so it stays.
pub const LONG_PRESS_MS: u64 = 550;

// ---------------------------------------------------------------------------------

/// Samples kept per finger, the time span the fit looks at, and the gap after which
/// the finger counts as having stopped (older samples are dropped).
const HISTORY: usize = 20;
const HORIZON_US: u64 = 100_000;
const ASSUME_STOPPED_US: u64 = 40_000;

#[derive(Clone, Copy)]
struct Sample {
    t_us: u64,
    x: f32,
    y: f32,
}

/// Movement history of one finger.
#[derive(Clone, Copy)]
pub struct VelocityTracker {
    samples: [Sample; HISTORY],
    len: usize,
    /// Index of the newest sample.
    head: usize,
}

impl VelocityTracker {
    pub const fn new() -> Self {
        Self { samples: [Sample { t_us: 0, x: 0.0, y: 0.0 }; HISTORY], len: 0, head: 0 }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// A finger position at time `t_us`.
    pub fn add(&mut self, t_us: u64, x: i32, y: i32) {
        if self.len > 0 {
            let last = self.samples[self.head].t_us;
            if t_us < last {
                return; // out of order
            }
            if t_us - last > ASSUME_STOPPED_US {
                self.len = 0; // it stopped: the old movement says nothing now
            }
        }
        self.head = (self.head + 1) % HISTORY;
        self.samples[self.head] = Sample { t_us, x: x as f32, y: y as f32 };
        self.len = (self.len + 1).min(HISTORY);
    }

    /// Speed in pixels per second (x, y) as of `now_us`. Zero when the finger has not
    /// moved for a while or there is too little history.
    pub fn velocity(&self, now_us: u64) -> (f32, f32) {
        if self.len < 2 {
            return (0.0, 0.0);
        }
        let newest = self.samples[self.head];
        if now_us.saturating_sub(newest.t_us) > ASSUME_STOPPED_US {
            return (0.0, 0.0);
        }
        // Samples within the horizon, newest first; time in seconds before the newest.
        let mut t = [0f64; HISTORY];
        let mut xs = [0f64; HISTORY];
        let mut ys = [0f64; HISTORY];
        let mut n = 0;
        for k in 0..self.len {
            let s = self.samples[(self.head + HISTORY - k) % HISTORY];
            let age = newest.t_us - s.t_us;
            if age > HORIZON_US {
                break;
            }
            t[n] = -(age as f64) / 1e6;
            xs[n] = s.x as f64;
            ys[n] = s.y as f64;
            n += 1;
        }
        if n < 2 {
            return (0.0, 0.0);
        }
        // Quadratic fit when there are 3+ points (as lsq2), else a straight line.
        let degree = if n >= 3 { 2 } else { 1 };
        let vx = fit_slope(&t[..n], &xs[..n], degree);
        let vy = fit_slope(&t[..n], &ys[..n], degree);
        match (vx, vy) {
            (Some(vx), Some(vy)) => (vx as f32, vy as f32),
            _ => (0.0, 0.0),
        }
    }
}

/// Least-squares polynomial fit of `v` against `t` (t = 0 at the newest sample);
/// returns the first-order coefficient, which is the speed at the newest sample.
fn fit_slope(t: &[f64], v: &[f64], degree: usize) -> Option<f64> {
    let m = degree + 1;
    // Normal equations A^T A c = A^T v, with A's columns 1, t, t^2.
    let mut a = [[0f64; 4]; 3];
    for (ti, vi) in t.iter().zip(v) {
        let p = [1.0, *ti, ti * ti];
        for r in 0..m {
            for c in 0..m {
                a[r][c] += p[r] * p[c];
            }
            a[r][3] += p[r] * vi;
        }
    }
    // Gaussian elimination with partial pivoting.
    for col in 0..m {
        let piv = (col..m).max_by(|&i, &j| a[i][col].abs().partial_cmp(&a[j][col].abs()).unwrap_or(core::cmp::Ordering::Equal))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        for r in 0..m {
            if r != col {
                let f = a[r][col] / a[col][col];
                for c in col..4 {
                    a[r][c] -= f * a[col][c];
                }
            }
        }
    }
    Some(a[1][3] / a[1][1])
}

// ---------------------------------------------------------------------------------
// Every finger's history, fed from ui::handle for all touch and pointer events.

const SLOTS: usize = 32;
static TRACKERS: Mutex<[VelocityTracker; SLOTS]> = Mutex::new([VelocityTracker::new(); SLOTS]);
/// Time of the event being handled now (us since boot), set by the touch driver from
/// when the panel's report was read; 0 = use the current time.
static STAMP_US: AtomicU64 = AtomicU64::new(0);

/// The touch driver: the next events come from a report read at `t_us`.
pub fn set_stamp(t_us: u64) {
    STAMP_US.store(t_us, Ordering::Relaxed);
}

/// When the event being handled happened (us since boot).
pub fn event_us() -> u64 {
    let now = crate::time::uptime_us();
    match STAMP_US.load(Ordering::Relaxed) {
        // Only a fresh stamp counts (a mouse event on another thread meanwhile
        // must not take the touch report's time).
        t if t != 0 && t <= now && now - t < 20_000 => t,
        _ => now,
    }
}

/// Record an event (called once per event, before anything else sees it).
pub fn track(e: TouchEvent) {
    let t = event_us();
    let Some(mut tr) = TRACKERS.try_lock() else { return };
    match e {
        TouchEvent::Down { slot, x, y } => {
            UP_LATE_US[slot % SLOTS].store(0, Ordering::Relaxed);
            let v = &mut tr[slot % SLOTS];
            v.clear();
            v.add(t, x, y);
        }
        TouchEvent::Move { slot, x, y } => tr[slot % SLOTS].add(t, x, y),
        TouchEvent::Up { .. } => {}
    }
    drop(tr);
    let mut f = FINGERS.lock();
    match e {
        TouchEvent::Down { slot, x, y } if slot < 16 => f[slot] = Some(Finger { start: (x, y), last: (x, y), t0_us: t }),
        TouchEvent::Move { slot, x, y } if slot < 16 => {
            if let Some(g) = f[slot].as_mut() {
                g.last = (x, y);
            }
        }
        TouchEvent::Up { slot } if slot < 16 => {
            if let Some(g) = f[slot].take() {
                *LAST_STROKE.lock() = Some(Stroke { dx: g.last.0 - g.start.0, dy: g.last.1 - g.start.1, ms: t.saturating_sub(g.t0_us) / 1000 });
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------
// Several fingers at once (as Android's ScaleGestureDetector): how many, how far
// they spread compared to where they started, and how far they moved together.

#[derive(Clone, Copy)]
struct Finger {
    start: (i32, i32),
    last: (i32, i32),
    t0_us: u64,
}

static FINGERS: Mutex<[Option<Finger>; 16]> = Mutex::new([None; 16]);

/// A finger that lifted: how far it went and how long it was down.
#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    pub dx: i32,
    pub dy: i32,
    pub ms: u64,
}

static LAST_STROKE: Mutex<Option<Stroke>> = Mutex::new(None);

/// Square root by Newton's method (no floating-point library here).
fn sqrt_f(v: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    let mut r = if v > 1.0 { v / 2.0 } else { 1.0 };
    for _ in 0..20 {
        r = 0.5 * (r + v / r);
    }
    r
}

/// The stroke of the finger that lifted last (read it on its Up).
pub fn last_stroke() -> Option<Stroke> {
    *LAST_STROKE.lock()
}

/// Touch fingers (not the mouse) on the screen now.
pub fn fingers_down() -> usize {
    FINGERS.lock().iter().flatten().count()
}

/// The fingers down now: their spread now / at their start (below 1 = pinching in),
/// and their mean movement (dx, dy). None with fewer than two fingers or a start
/// spread too small to compare (fingers landing on top of each other).
pub fn multi() -> Option<(f32, i32, i32)> {
    let f = FINGERS.lock();
    let pts: alloc::vec::Vec<Finger> = f.iter().flatten().copied().collect();
    drop(f);
    if pts.len() < 2 {
        return None;
    }
    let n = pts.len() as f32;
    let spread = |sel: &dyn Fn(&Finger) -> (i32, i32)| {
        let (cx, cy) = (pts.iter().map(|p| sel(p).0 as f32).sum::<f32>() / n, pts.iter().map(|p| sel(p).1 as f32).sum::<f32>() / n);
        pts.iter()
            .map(|p| {
                let (x, y) = sel(p);
                let (ex, ey) = (x as f32 - cx, y as f32 - cy);
                sqrt_f(ex * ex + ey * ey)
            })
            .sum::<f32>()
            / n
    };
    let s0 = spread(&|p: &Finger| p.start);
    let s1 = spread(&|p: &Finger| p.last);
    let dx = (pts.iter().map(|p| p.last.0 - p.start.0).sum::<i32>() as f32 / n) as i32;
    let dy = (pts.iter().map(|p| p.last.1 - p.start.1).sum::<i32>() as f32 / n) as i32;
    if s0 < 1.0 {
        return None;
    }
    Some((s1 / s0, dx, dy))
}

/// How long after the finger really left the touch reader sent its Up (it waits a
/// little for a finger the panel loses mid-drag), per slot, in microseconds.
static UP_LATE_US: [core::sync::atomic::AtomicU64; SLOTS] = [const { core::sync::atomic::AtomicU64::new(0) }; SLOTS];

/// The touch reader, just before an Up it held back: the finger was last seen `us` ago.
pub fn set_up_late(slot: usize, us: u64) {
    UP_LATE_US[slot % SLOTS].store(us, Ordering::Relaxed);
}

/// On Up: how long ago the finger really lifted, in ms (0 for an Up sent at once).
pub fn up_late_ms(slot: usize) -> u64 {
    UP_LATE_US[slot % SLOTS].load(Ordering::Relaxed) / 1000
}

/// A finger's speed in pixels per second (x, y) as of now. Call it on Up for flings:
/// the history is kept until that finger's next Down. An Up held back is measured at
/// the moment the finger really left (else every flick read as stopped).
pub fn velocity(slot: usize) -> (f32, f32) {
    let late = UP_LATE_US[slot % SLOTS].load(Ordering::Relaxed);
    let now = crate::time::uptime_us().max(event_us()).saturating_sub(late);
    TRACKERS.lock()[slot % SLOTS].velocity(now)
}

/// Shell `touch speed`: a self-test of the tracker on a made-up stroke.
pub fn self_test() -> alloc::string::String {
    let mut v = VelocityTracker::new();
    // 1000 px/s to the right, 500 px/s up, a sample every 8 ms, with +-1 px of noise.
    for k in 0..12u64 {
        let t = k * 8_000;
        let noise = if k % 2 == 0 { 1 } else { -1 };
        v.add(t, (k as i32 * 8) + noise, 600 - (k as i32 * 4));
    }
    let (vx, vy) = v.velocity(88_000);
    let stopped = v.velocity(88_000 + 60_000);
    let f = Fling::new(2000.0, 0);
    let (half, _) = f.offset(f.duration_us / 2);
    alloc::format!(
        "fling at 2000 px/s: {:.0} px over {} ms ({:.0} px by half time)\nvelocity tracker: moving {vx:.0}, {vy:.0} px/s (expect ~1000, -500); after 60 ms still {:.0}, {:.0}; slop {} px, fling {:.0}..{:.0} px/s, {:.2} px/mm",
        f.distance,
        f.duration_us / 1000,
        half,
        stopped.0,
        stopped.1,
        touch_slop(),
        min_fling_px_s(),
        max_fling_px_s(),
        px_per_mm()
    )
}

// ---------------------------------------------------------------------------------
// Fling: how far and how long content keeps moving after a flick, on Android's
// OverScroller spline (fast at first, easing out; distance and time grow with speed
// the way they do on a phone).

const INFLEXION: f32 = 0.35;
const START_TENSION: f32 = 0.5;
const END_TENSION: f32 = 1.0;
const P1: f32 = START_TENSION * INFLEXION;
const P2: f32 = 1.0 - END_TENSION * (1.0 - INFLEXION);
const NB_SAMPLES: usize = 100;
/// ViewConfiguration.SCROLL_FRICTION.
const FRICTION: f32 = 0.015;
const GRAVITY: f32 = 9.80665;

/// The spline's position (0..1) at NB_SAMPLES+1 evenly spaced times.
static SPLINE: spin::Once<[f32; NB_SAMPLES + 1]> = spin::Once::new();

fn spline() -> &'static [f32; NB_SAMPLES + 1] {
    SPLINE.call_once(|| {
        let mut pos = [0f32; NB_SAMPLES + 1];
        let mut x_min = 0.0f32;
        for (i, p) in pos.iter_mut().enumerate().take(NB_SAMPLES) {
            let alpha = i as f32 / NB_SAMPLES as f32;
            let mut x_max = 1.0f32;
            let (mut x, mut coef);
            loop {
                x = x_min + (x_max - x_min) / 2.0;
                coef = 3.0 * x * (1.0 - x);
                let tx = coef * ((1.0 - x) * P1 + x * P2) + x * x * x;
                if (tx - alpha).abs() < 1e-5 || x_max - x_min < 1e-7 {
                    break;
                }
                if tx > alpha {
                    x_max = x;
                } else {
                    x_min = x;
                }
            }
            *p = coef * ((1.0 - x) * START_TENSION + x) + x * x * x;
        }
        pos[NB_SAMPLES] = 1.0;
        pos
    })
}

/// One fling in one direction.
#[derive(Clone, Copy, Debug)]
pub struct Fling {
    pub start_us: u64,
    pub duration_us: u64,
    /// Total distance in pixels, signed like the speed.
    pub distance: f32,
}

impl Fling {
    /// A fling at `v` pixels per second, starting now.
    pub fn new(v: f32, start_us: u64) -> Fling {
        let ln = crate::enhance::ln;
        let exp = crate::enhance::exp;
        let rate = ln(0.78) / ln(0.9); // DECELERATION_RATE
        let ppi = px_per_mm() * 25.4;
        let coeff = GRAVITY * 39.37 * ppi * 0.84; // physical coefficient
        let speed = v.abs().min(max_fling_px_s());
        if speed < 1.0 {
            return Fling { start_us, duration_us: 0, distance: 0.0 };
        }
        let l = ln(INFLEXION * speed / (FRICTION * coeff));
        let duration_ms = 1000.0 * exp(l / (rate - 1.0));
        let distance = FRICTION * coeff * exp(rate / (rate - 1.0) * l);
        Fling { start_us, duration_us: (duration_ms * 1000.0) as u64, distance: distance.copysign(v) }
    }

    /// Distance covered by `now_us`, and whether the fling is over.
    pub fn offset(&self, now_us: u64) -> (f32, bool) {
        if self.duration_us == 0 {
            return (0.0, true);
        }
        let t = now_us.saturating_sub(self.start_us) as f32 / self.duration_us as f32;
        if t >= 1.0 {
            return (self.distance, true);
        }
        let s = spline();
        let i = (t * NB_SAMPLES as f32) as usize;
        let t0 = i as f32 / NB_SAMPLES as f32;
        let frac = (t - t0) * NB_SAMPLES as f32;
        let p = s[i] + (s[i + 1] - s[i]) * frac;
        (self.distance * p, false)
    }
}

/// Frame-paced following, after Android's input resampling and Choreographer: the
/// finger's place comes in uneven reports (every 4-12 ms, with stalls), and moving
/// the content to each one as it lands made scrolls and drags step. Instead each
/// screen frame eases the content towards the finger, leading it by the finger's
/// smoothed speed (which cancels most of the easing lag), and glides more slowly
/// over the jump after a panel silence. One axis; use two for a 2-D drag.
#[derive(Clone, Copy)]
pub struct Follow {
    /// Where the content is shown (sub-pixel), and where the finger wants it.
    pub pos: f32,
    target: f32,
    /// When the target last changed (us), its smoothed speed (px/ms), the last
    /// frame (us), and when it jumped after a silence (us).
    t_seen: u64,
    vel: f32,
    t_frame: u64,
    t_jump: u64,
}

/// Easing time constant (ms) and the most the content may lead the finger (px).
pub const FOLLOW_MS: f32 = 14.0;
pub const FOLLOW_LEAD_MAX: f32 = 24.0;

impl Follow {
    pub const fn new(pos: f32) -> Self {
        Follow { pos, target: pos, t_seen: 0, vel: 0.0, t_frame: 0, t_jump: 0 }
    }

    /// The finger moved: the content should be at `t`.
    pub fn aim(&mut self, t: f32, now_us: u64) {
        if t == self.target {
            return;
        }
        if self.t_seen == 0 {
            self.target = t;
            self.t_seen = now_us;
            return;
        }
        let dt = (now_us.saturating_sub(self.t_seen) as f32 / 1000.0).max(4.0);
        let n = (t - self.target) / dt;
        // After a stall the step is a jump, not speed.
        if dt > 60.0 {
            self.vel = 0.0;
            if (t - self.target).abs() > 12.0 {
                self.t_jump = now_us;
            }
        } else {
            self.vel = self.vel * 0.5 + n * 0.5;
        }
        self.target = t;
        self.t_seen = now_us;
    }

    /// One frame: the new place (`lo..=hi` bounds the lead, not the finger).
    pub fn step(&mut self, now_us: u64, lo: f32, hi: f32) -> f32 {
        let age = now_us.saturating_sub(self.t_seen) as f32 / 1000.0;
        // No new report for a while: the finger has probably stopped; stop leading.
        let fade = if age <= 16.0 { 1.0 } else { (1.0 - (age - 16.0) / 40.0).max(0.0) };
        let lead = (self.vel * FOLLOW_MS * fade).clamp(-FOLLOW_LEAD_MAX, FOLLOW_LEAD_MAX);
        let goal = if self.target < lo || self.target > hi { self.target } else { (self.target + lead).clamp(lo, hi) };
        let dt = if self.t_frame == 0 { 8.0 } else { (now_us.saturating_sub(self.t_frame) as f32 / 1000.0).clamp(1.0, 50.0) };
        self.t_frame = now_us;
        let tau = if now_us.saturating_sub(self.t_jump) < 200_000 { FOLLOW_MS * 3.0 } else { FOLLOW_MS };
        let d = goal - self.pos;
        self.pos = if d.abs() < 0.5 { goal } else { self.pos + d * dt / (dt + tau) };
        self.pos
    }

    /// Settled on the finger (nothing left to draw once the finger is still).
    pub fn settled(&self) -> bool {
        (self.target - self.pos).abs() < 0.5 && self.vel.abs() * FOLLOW_MS < 0.5
    }

    /// Jump to `pos` (a new stroke, or something else moved the content).
    pub fn reset(&mut self, pos: f32) {
        *self = Follow::new(pos);
    }
}
