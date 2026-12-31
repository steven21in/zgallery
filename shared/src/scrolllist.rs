//! One scrolling behaviour for every list on the desktop (Settings pages, the App
//! Manager, Activity Monitor, command apps): a finger dragging anywhere on the list
//! scrolls it once it has moved a little (its lift then taps nothing), a quick
//! flick keeps it going (Android's fling curve), a thin Windows 11 style scroll bar
//! shows where you are (drag its thumb, or tap the track to jump), and a mouse
//! wheel or two-finger touchpad scroll moves it a row per notch.
//!
//! Lists move by pixels, not whole rows: a list calls `layout` while it draws and
//! gets the first entry, how far that entry is pulled up (`frac`) and the width
//! left for its rows; it draws its rows from `y - frac` and calls `end` after them,
//! which puts back what the rows drew above and below the list. Moves are drawn at
//! most once per screen frame, on their own thread (drawing in the touch thread on
//! every report made scrolling stutter). The list's area and its bar become `Target::Scroll`
//! hits; the desktop sends every finger and wheel through `down`, `moved`, `up`
//! and `wheel` here first.

use super::{aa_round, view, Desk, Rect, Target, DESK};
use crate::framebuffer::{self, Color};
use spin::Mutex;

/// List ids.
pub(super) const APPS: u8 = 0;
pub(super) const SECTIONS: u8 = 1;
pub(super) const FIREWALL: u8 = 3;
pub(super) const ACTIVITY: u8 = 4;
pub(super) const LOG: u8 = 5;
/// Settings: the list on the left, and the cards on the right.
pub(super) const SIDE: u8 = 6;
pub(super) const CARDS: u8 = 7;
/// The gallery's grid of photos.
pub(super) const GALLERY: u8 = 8;
/// Its albums.
pub(super) const ALBUMS: u8 = 9;
const N: usize = 10;

/// Hit code of a finger that is scrolling (its lift taps nothing).
pub(super) const SCROLLING: u8 = 0xFF;

pub(super) const TRACK_C: Color = Color(0x33, 0x37, 0x42);
pub(super) const THUMB_C: Color = Color(0x8A, 0x8F, 0x9C);

#[derive(Clone, Copy)]
struct List {
    /// How far the list is scrolled (pixels), the largest that makes sense, pixels
    /// per row, entries per row.
    px: i64,
    max_px: i64,
    step: usize,
    cols: usize,
    /// The bar: track top, track height, thumb height (0 = no bar).
    track: (usize, usize, usize),
    /// The view that drew it last (a list of another app never answers).
    owner: u8,
    /// Pulled past an end (pixels, rubber band): below 0 = past the top, above 0 =
    /// past the bottom. The rows are drawn at `px` and moved by this afterwards.
    over: i64,
    /// Where its rows go (x, top, width, height), the content's height, the bar's
    /// left edge and width, the colour under the bar.
    geo: (usize, usize, usize, usize, usize),
    bar: (usize, usize),
    bg: Color,
    /// Where it was last drawn for real (what the screen shows when no scroll runs).
    drawn: i64,
}

const EMPTY: List = List { px: 0, max_px: 0, step: 1, cols: 1, track: (0, 0, 0), owner: u8::MAX, over: 0, geo: (0, 0, 0, 0, 0), bar: (0, 0), bg: Color(0, 0, 0), drawn: 0 };

/// A picture of a scrolling list's whole content, drawn once when a scroll starts
/// (a page at a time): its frames are then copies out of it, not a whole page drawn
/// again (the App Manager scrolled roughly while Files, which moves
/// pixels, was smooth). Dropped, and the page drawn for real, when the scroll ends.
struct Cache {
    id: u8,
    owner: u8,
    geo: (usize, usize, usize, usize, usize),
    pix: alloc::vec::Vec<u32>,
}
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
/// The list being scrolled now.
static ACTIVE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
/// The cache is being made (its draws aren't real ones).
static BUILDING: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// A cache will be made in the background soon.
static PREBUILD: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static LISTS: Mutex<[List; N]> = Mutex::new([EMPTY; N]);

#[derive(Clone, Copy)]
enum Finger {
    Thumb(u8),
    /// `stop`: it landed while the list moved (or just after a scroll): it only
    /// stops it, and its lift taps nothing.
    List { id: u8, y0: i32, px0: i64, active: bool, stop: bool },
}
static FINGERS: Mutex<[Option<Finger>; 16]> = Mutex::new([None; 16]);
/// When a finger scroll last ended (ms) and on which list: the panel can lose a
/// finger for a moment; the touch that comes back carries on scrolling.
static SCROLL_END: Mutex<(u64, u8)> = Mutex::new((0, 0));

/// A fling under way: list, offset it started from, the curve.
static FLING: Mutex<Option<(u8, i64, crate::gesture::Fling)>> = Mutex::new(None);
/// Where the finger wants the list (id, px): the frames glide there over a few
/// frames instead of jumping with each touch report (the panel's reports come
/// unevenly and its Y sometimes in ~69 px steps).
static TARGET: Mutex<Option<(u8, i64)>> = Mutex::new(None);
/// The list being scrolled follows the finger frame by frame (gesture::Follow).
static FOLLOW: Mutex<crate::gesture::Follow> = Mutex::new(crate::gesture::Follow::new(0.0));
/// A list springing back from past an end: list, how far past it was, since (us),
/// and over how long.
static SPRING: Mutex<Option<(u8, i64, u64, u64)>> = Mutex::new(None);
/// A fling that ran into an end: list, bounce size, since (us).
static BOUNCE: Mutex<Option<(u8, i64, u64)>> = Mutex::new(None);
/// Scroll frame times (`scroll stats`): per kind, frames, total and longest (us).
/// 0 whole frame, 1 page drawing, 2 showing it, 3 gap between frames.
static STATS: Mutex<[(u32, u64, u64); 4]> = Mutex::new([(0, 0, 0); 4]);
static RENDERING: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static DIRTY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// What a list shows now: first entry, how many entries to draw (one row more than
/// fit, for the part rows at the edges), how far the first row is pulled up above
/// the list's top, the width left for the rows, and the list's top and height.
#[derive(Clone, Copy)]
pub(super) struct Shown {
    pub first: usize,
    pub count: usize,
    pub frac: usize,
    pub w: usize,
    #[allow(dead_code)]
    pub y: usize,
    pub h: usize,
}

/// What `end` puts back: the screen above and below the list, and where the
/// list's hits start in `app_hits`.
struct Clip {
    x: usize,
    w: usize,
    above: (usize, alloc::vec::Vec<u32>),
    below: (usize, alloc::vec::Vec<u32>),
    strip: usize,
    top: usize,
    bottom: usize,
    hits_from: usize,
    bg: Color,
    over: i64,
}
static CLIP: Mutex<Option<Clip>> = Mutex::new(None);

/// The bar's width (thin, like Windows 11's).
pub(super) fn bar_w(d: &Desk) -> usize {
    (d.bar / 7).max(6)
}

/// How far a finger moves before it scrolls instead of tapping.
fn slop(d: &Desk) -> i32 {
    crate::gesture::touch_slop().max((d.bar / 6) as i32).max(8)
}

/// Lay out list `id` at (x, y), `w` wide and up to `h` high: `total` entries,
/// `cols` per row, rows `step` pixels apart. Draws the scroll bar at the right
/// when they don't all fit (on `bgc`) and adds the list's hits.
pub(super) fn layout(d: &mut Desk, id: u8, x: usize, y: usize, w: usize, h: usize, total: usize, step: usize, cols: usize, bgc: Color) -> Shown {
    let cols = cols.max(1);
    let step = step.max(1);
    let rows = total.div_ceil(cols);
    let content = rows * step;
    let max_px = content.saturating_sub(h) as i64;
    place(d, id, x, y, w, h, content, max_px, step, cols, bgc)
}

/// `layout` by heights: the content is `content` pixels high and scrolls up to
/// `max_px`; `step` is a row's height (entries per row `cols`). Lists whose rows
/// differ in height use this.
pub(super) fn place(d: &mut Desk, id: u8, x: usize, y: usize, w: usize, h: usize, content: usize, max_px: i64, step: usize, cols: usize, bgc: Color) -> Shown {
    let cols = cols.max(1);
    let step = step.max(1);
    let mut lists = LISTS.lock();
    let l = &mut lists[id as usize % N];
    l.max_px = max_px.max(0);
    l.px = l.px.clamp(0, l.max_px);
    l.step = step;
    l.cols = cols;
    l.owner = view() as u8;
    l.track = (0, 0, 0);
    let px = l.px;
    let code = id << 1;
    d.app_hits.retain(|(_, t)| !matches!(t, Target::Scroll(c) if *c >> 1 == id));
    let mut rows_w = w;
    l.geo = (x, y, w, h, content);
    l.bg = bgc;
    l.bar = (0, 0);
    if l.max_px > 0 {
        let sbw = bar_w(d);
        let gap = d.bar / 4;
        rows_w = w.saturating_sub(sbw + gap * 2);
        let track_h = h;
        let thumb_h = (track_h * h / content.max(1)).max(d.bar).min(track_h);
        let thumb_y = y + ((track_h - thumb_h) as i64 * px / l.max_px.max(1)) as usize;
        let tx = x + w - sbw;
        l.bar = (tx, sbw);
        aa_round(tx, y, sbw, track_h, sbw / 2, TRACK_C, bgc);
        aa_round(tx, thumb_y, sbw, thumb_h, sbw / 2, THUMB_C, TRACK_C);
        // A wide touch area: the bar itself is thin. First in the list, so it wins.
        let grab = d.bar / 2;
        d.app_hits.insert(0, (Rect { x: tx.saturating_sub(grab), y, w: sbw + grab, h: track_h }, Target::Scroll(code | 1)));
        l.track = (y, track_h, thumb_h);
    }
    // The list's whole area: fingers that land on it can scroll it. Other hits
    // there (its rows) still win the tap.
    l.geo.2 = rows_w;
    let building = BUILDING.load(core::sync::atomic::Ordering::Relaxed);
    if !building {
        l.drawn = px;
        let fits = CACHE.lock().as_ref().is_some_and(|c| c.id == id && c.geo == l.geo && c.owner == l.owner);
        if l.max_px > 0 && !fits {
            prebuild_soon(id);
        }
    }
    d.app_hits.push((Rect { x, y, w, h }, Target::Scroll(code)));
    let first_row = (px / step as i64) as usize;
    let frac = (px % step as i64) as usize;
    // Keep the screen just above and below the list: rows cut by its edges are
    // drawn whole, then `end` puts these back.
    let strip = step * 2 + 2;
    let grab = |yy: usize| framebuffer::with_console(|c| c.grab(x, yy, rows_w, strip)).unwrap_or_default();
    let above_y = y.saturating_sub(strip);
    *CLIP.lock() = Some(Clip { x, w: rows_w, above: (above_y, grab(above_y)), below: (y + h, grab(y + h)), strip, top: y, bottom: y + h, hits_from: d.app_hits.len(), bg: bgc, over: l.over.clamp(-(h as i64) / 2, h as i64 / 2) });
    Shown { first: first_row * cols, count: (h / step + 2) * cols, frac, w: rows_w, y, h }
}

/// After a list's rows: put back what they drew outside the list, and cut their
/// hits to the list.
pub(super) fn end(d: &mut Desk) {
    let Some(c) = CLIP.lock().take() else { return };
    if c.over != 0 && c.bottom > c.top {
        // Pulled past an end: the rows move with the finger, the gap shows the page.
        let h = c.bottom - c.top;
        let o = c.over.unsigned_abs() as usize;
        framebuffer::with_console(|con| {
            let pic = con.grab(c.x, c.top, c.w, h);
            if pic.len() >= c.w * h {
                if c.over < 0 {
                    con.put_part(&pic, c.w, c.x, c.top + o, c.x, c.top + o, c.x + c.w, c.bottom);
                    con.fill_rect(c.x, c.top, c.w, o, c.bg);
                } else {
                    let shifted: alloc::vec::Vec<u32> = pic[o * c.w..].to_vec();
                    con.put_part(&shifted, c.w, c.x, c.top, c.x, c.top, c.x + c.w, c.bottom - o);
                    con.fill_rect(c.x, c.bottom - o, c.w, o, c.bg);
                }
            }
        });
    }
    framebuffer::with_console(|con| {
        let (ay, a) = &c.above;
        if !a.is_empty() {
            con.put_part(a, c.w, c.x, *ay, c.x, *ay, c.x + c.w, (*ay + c.strip).min(c.top));
        }
        let (by, b) = &c.below;
        if !b.is_empty() {
            con.put_part(b, c.w, c.x, *by, c.x, *by, c.x + c.w, *by + c.strip);
        }
    });
    let from = c.hits_from.min(d.app_hits.len());
    let mut kept = alloc::vec::Vec::new();
    for (r, t) in d.app_hits.drain(from..) {
        let y0 = r.y.max(c.top);
        let y1 = (r.y + r.h).min(c.bottom);
        if y1 > y0 + 4 {
            kept.push((Rect { x: r.x, y: y0, w: r.w, h: y1 - y0 }, t));
        }
    }
    d.app_hits.extend(kept);
}

/// Forget where list `id` was scrolled to (a new page, folder or search).
pub(super) fn reset(id: u8) {
    let mut lists = LISTS.lock();
    lists[id as usize % N].px = 0;
    lists[id as usize % N].over = 0;
}

/// Entries per row of list `id`, and the first one that is wholly on screen.
pub(super) fn at(id: u8) -> (usize, usize) {
    let l = LISTS.lock()[id as usize % N];
    (l.cols, (l.px.max(0) as usize).div_ceil(l.step) * l.cols)
}

/// Scroll list `id` just enough for entry `k` to be on screen (the caller draws it).
pub(super) fn reveal_entry(id: u8, k: usize) {
    let l = LISTS.lock()[id as usize % N];
    reveal(id, k / l.cols * l.step, l.step);
}

/// The same for the part of its content from `top` on, `h` high.
pub(super) fn reveal(id: u8, top: usize, h: usize) {
    let mut lists = LISTS.lock();
    let l = &mut lists[id as usize % N];
    let low = (top + h) as i64 - l.geo.3 as i64;
    let top = top as i64;
    l.px = l.px.min(top).max(low.min(top)).clamp(0, l.max_px);
    l.over = 0;
}

/// List `id` shows something else now: its kept picture is no good any more.
pub(super) fn forget(id: u8) {
    let mut c = CACHE.lock();
    if c.as_ref().is_some_and(|c| c.id == id) {
        *c = None;
    }
}

/// Rubber band: a finger `x` pixels past an end moves the list less and less, up
/// to `d` (iOS's curve).
fn rubber(x: i64, d: i64) -> i64 {
    let (x, d) = (x as f32, d.max(1) as f32);
    ((1.0 - 1.0 / (x * 0.55 / d + 1.0)) * d) as i64
}

/// Add a frame time (kind 0..3) for `scroll stats`.
pub(super) fn stat(kind: usize, us: u64) {
    let mut s = STATS.lock();
    let e = &mut s[kind % 4];
    e.0 += 1;
    e.1 += us;
    e.2 = e.2.max(us);
}

/// Shell `scroll stats`: how long scroll frames took since the last ask (then cleared).
pub fn stats_text() -> alloc::string::String {
    let mut s = STATS.lock();
    let names = ["frame", "page drawing", "showing", "between frames"];
    let mut out = alloc::string::String::from("scroll frames:");
    for (k, e) in s.iter().enumerate() {
        let avg = if e.0 > 0 { e.1 / e.0 as u64 } else { 0 };
        out += &alloc::format!("\n  {}: {} times, average {}.{} ms, longest {}.{} ms", names[k], e.0, avg / 1000, avg % 1000 / 100, e.2 / 1000, e.2 % 1000 / 100);
    }
    *s = [(0, 0, 0); 4];
    out
}

/// From the hits under a finger, the one it taps: a list's own area only when
/// nothing else is there.
pub(super) fn is_area(t: &Target) -> bool {
    matches!(t, Target::Scroll(c) if c & 1 == 0 && *c != SCROLLING)
}

fn px_from_thumb(l: &List, y: i32) -> i64 {
    let (top, track, thumb) = l.track;
    let room = track.saturating_sub(thumb).max(1) as i64;
    let at = (y as i64 - top as i64 - thumb as i64 / 2).clamp(0, room);
    at * l.max_px / room
}

/// The list under (x, y) in this view, if any.
fn area_at(d: &Desk, x: i32, y: i32) -> Option<u8> {
    let v = view() as u8;
    let lists = LISTS.lock();
    d.app_hits
        .iter()
        .filter(|(r, t)| is_area(t) && r.contains(x, y))
        .map(|(_, t)| match t {
            Target::Scroll(c) => c >> 1,
            _ => 0,
        })
        .find(|id| lists[*id as usize % N].owner == v)
}

/// A finger landed at (x, y) on `t` (already picked). Stops a fling; on the bar,
/// the list jumps there.
pub(super) fn down(d: &mut Desk, slot: usize, x: i32, y: i32, t: Option<Target>, in_app: bool) {
    let was_moving = FLING.lock().take().is_some() | SPRING.lock().take().is_some() | BOUNCE.lock().take().is_some();
    let (end_ms, end_id) = *SCROLL_END.lock();
    let recent = crate::time::uptime_ms().saturating_sub(end_ms) < 250;
    let mut fingers = FINGERS.lock();
    fingers[slot % 16] = None;
    // A finger on a slider stays its: drifting up or down doesn't scroll the page.
    if !in_app || t.is_some_and(super::is_slider) {
        return;
    }
    if let Some(Target::Scroll(c)) = t {
        if c & 1 == 1 && c != SCROLLING {
            let id = c >> 1;
            fingers[slot % 16] = Some(Finger::Thumb(id));
            ACTIVE.store(id, core::sync::atomic::Ordering::Relaxed);
            let mut lists = LISTS.lock();
            let l = &mut lists[id as usize % N];
            l.px = px_from_thumb(l, y);
            l.over = 0;
            drop(lists);
            render_soon();
            return;
        }
    }
    if let Some(id) = area_at(d, x, y) {
        let l = LISTS.lock()[id as usize % N];
        if l.max_px > 0 {
            // Right after a scroll of this list (the panel lost the finger for a
            // moment): it scrolls straight away, no slop to cross again.
            let resume = recent && end_id == id;
            if resume {
                ACTIVE.store(id, core::sync::atomic::Ordering::Relaxed);
            }
            fingers[slot % 16] = Some(Finger::List { id, y0: y, px0: l.px + l.over, active: resume, stop: was_moving || recent });
        }
    }
}

/// The finger moved. `None`: not ours. `Some(())`: the finger scrolls a list now
/// (the desktop marks it so its lift taps nothing).
pub(super) fn moved(d: &Desk, slot: usize, y: i32) -> Option<()> {
    let mut fingers = FINGERS.lock();
    let f = fingers[slot % 16].as_mut()?;
    let mut lists = LISTS.lock();
    match f {
        Finger::Thumb(id) => {
            let l = &mut lists[*id as usize % N];
            l.px = px_from_thumb(l, y);
        }
        Finger::List { id, y0, px0, active, .. } => {
            let dy = *y0 - y;
            if !*active {
                if dy.abs() < slop(d) {
                    return None;
                }
                // Start from here: the list doesn't jump by the slop.
                *y0 = y;
                *active = true;
                FOLLOW.lock().reset(lists[*id as usize % N].px as f32);
                ACTIVE.store(*id, core::sync::atomic::Ordering::Relaxed);
                return Some(());
            }
            let l = &mut lists[*id as usize % N];
            let want = *px0 + dy as i64;
            let room = (l.track.1 as i64).max(l.step as i64 * 3) / 3;
            *TARGET.lock() = Some((*id, want.clamp(0, l.max_px)));
            FOLLOW.lock().aim(want.clamp(0, l.max_px) as f32, crate::time::uptime_us());
            l.over = if want < 0 { -rubber(-want, room) } else if want > l.max_px { rubber(want - l.max_px, room) } else { 0 };
        }
    }
    drop(lists);
    drop(fingers);
    render_soon();
    Some(())
}

/// The finger is used for something else now: moving it scrolls nothing.
pub(super) fn let_go(slot: usize) {
    FINGERS.lock()[slot % 16] = None;
}

/// The finger lifted. True if it was scrolling (it taps nothing); a quick flick
/// keeps the list going.
pub(super) fn up(slot: usize) -> bool {
    let f = FINGERS.lock()[slot % 16].take();
    match f {
        Some(Finger::Thumb(_)) => true,
        Some(Finger::List { id, active: true, .. }) => {
            *SCROLL_END.lock() = (crate::time::uptime_ms(), id);
            // Where the finger left it: a fling or spring starts from there.
            if let Some((tid, px)) = TARGET.lock().take() {
                if tid == id {
                    LISTS.lock()[id as usize % N].px = px;
                    render_soon();
                }
            }
            let (_, vy) = crate::gesture::velocity(slot);
            let over = LISTS.lock()[id as usize % N].over;
            if over != 0 {
                // Let go past an end: it springs back.
                *SPRING.lock() = Some((id, over, crate::time::uptime_us(), 350_000));
                render_soon();
            } else if vy.abs() >= crate::gesture::min_fling_px_s() {
                let px = LISTS.lock()[id as usize % N].px;
                // Finger moving up = towards later entries.
                *FLING.lock() = Some((id, px, crate::gesture::Fling::new(-vy, crate::time::uptime_us())));
                render_soon();
            }
            true
        }
        // It stopped a moving list, or wandered on it without scrolling: no tap.
        Some(Finger::List { stop, .. }) => stop || super::TAP_MOVED[slot & 15].load(core::sync::atomic::Ordering::Relaxed),
        _ => false,
    }
}

/// A mouse wheel or two-finger touchpad scroll at (x, y): `steps` notches,
/// positive = up. True if a list there took it.
pub(super) fn wheel(d: &Desk, x: i32, y: i32, steps: i32) -> bool {
    let Some(id) = area_at(d, x, y) else { return false };
    *FLING.lock() = None;
    ACTIVE.store(id, core::sync::atomic::Ordering::Relaxed);
    {
        let mut lists = LISTS.lock();
        let l = &mut lists[id as usize % N];
        // A third of a row per notch: touchpads send many small notches.
        let by = (l.step as i64 / 3).max(8);
        l.px = (l.px - steps as i64 * by).clamp(0, l.max_px);
        l.over = 0;
    }
    render_soon();
    true
}

/// A finger is scrolling a list (dragging it or its bar).
fn finger_scrolling() -> bool {
    FINGERS.lock().iter().any(|f| matches!(f, Some(Finger::Thumb(_)) | Some(Finger::List { active: true, .. })))
}

/// Draw list `id`'s whole content into the cache, a list-height at a time (the
/// screen frozen meanwhile). False if it can't (too long, not on screen).
fn build_cache(d: &mut Desk, id: u8) -> bool {
    let l = LISTS.lock()[id as usize % N];
    let (x, top, w, h, content) = l.geo;
    if l.owner != view() as u8 || h == 0 || w == 0 || content <= h || w * content > 4 << 20 {
        return false;
    }
    framebuffer::with_console(|c| c.freeze());
    BUILDING.store(true, core::sync::atomic::Ordering::Relaxed);
    let mut pix = alloc::vec![0u32; w * content];
    let mut p = 0i64;
    loop {
        let at = p.min(l.max_px);
        {
            let mut lists = LISTS.lock();
            lists[id as usize % N].px = at;
            lists[id as usize % N].over = 0;
        }
        super::redraw_list(d);
        let shot = framebuffer::with_console(|c| c.grab(x, top, w, h)).unwrap_or_default();
        let rows = h.min(content - at as usize);
        if shot.len() >= w * rows {
            pix[at as usize * w..(at as usize + rows) * w].copy_from_slice(&shot[..w * rows]);
        }
        if at >= l.max_px {
            break;
        }
        p += h as i64;
    }
    {
        let mut lists = LISTS.lock();
        lists[id as usize % N].px = l.px;
        lists[id as usize % N].over = l.over;
    }
    BUILDING.store(false, core::sync::atomic::Ordering::Relaxed);
    framebuffer::with_console(|c| c.thaw());
    *CACHE.lock() = Some(Cache { id, owner: l.owner, geo: l.geo, pix });
    true
}

/// A frame out of the cache: the content at the list's offset (gaps past the ends
/// in the page colour), the bar, onto the screen. False if the cache doesn't fit.
fn draw_cached(id: u8) -> bool {
    let guard = CACHE.lock();
    let Some(c) = guard.as_ref().filter(|c| c.id == id && c.owner == view() as u8) else { return false };
    let l = LISTS.lock()[id as usize % N];
    if l.geo != c.geo {
        return false;
    }
    let (x, top, w, h, content) = c.geo;
    let off = l.px + l.over.clamp(-(h as i64) / 2, h as i64 / 2);
    let was = framebuffer::with_console(|con| con.set_hidden(true)).unwrap_or(false);
    framebuffer::with_console(|con| {
        // Content rows off..off+h go to screen rows top..top+h.
        let first = off.max(0) as usize;
        let last = ((off + h as i64).max(0) as usize).min(content);
        if off < 0 {
            con.fill_rect(x, top, w, ((-off) as usize).min(h), l.bg);
        }
        if last > first {
            let ay = (top as i64 + first as i64 - off) as usize;
            con.put_part(&c.pix[first * w..], w, x, ay, x, ay, x + w, ay + (last - first));
        }
        let shown_to = (top as i64 + last as i64 - off).max(top as i64) as usize;
        if shown_to < top + h {
            con.fill_rect(x, shown_to, w, top + h - shown_to, l.bg);
        }
    });
    drop(guard);
    // The bar (aa_round takes the screen itself).
    let (tx, sbw) = l.bar;
    let (ty, track_h, thumb_h) = l.track;
    if sbw > 0 {
        let thumb_y = ty + ((track_h - thumb_h) as i64 * l.px / l.max_px.max(1)) as usize;
        aa_round(tx, ty, sbw, track_h, sbw / 2, TRACK_C, l.bg);
        aa_round(tx, thumb_y, sbw, thumb_h, sbw / 2, THUMB_C, TRACK_C);
    }
    let right = if sbw > 0 { tx + sbw } else { x + w };
    framebuffer::with_console(|con| {
        con.set_hidden(was);
        con.show_rect(x, top, right - x, h);
    });
    true
}

/// The cache still shows what's on screen for list `id` (nothing on the page
/// changed since it was made): compared where the list was last drawn.
fn cache_current(id: u8) -> bool {
    let guard = CACHE.lock();
    let Some(c) = guard.as_ref().filter(|c| c.id == id && c.owner == view() as u8) else { return false };
    let l = LISTS.lock()[id as usize % N];
    let (x, top, w, h, content) = c.geo;
    if l.geo != c.geo || l.drawn < 0 || l.drawn as usize + h > content {
        return false;
    }
    let shot = framebuffer::with_console(|con| con.grab(x, top, w, h)).unwrap_or_default();
    let at = l.drawn as usize * w;
    shot.len() == w * h && shot[..] == c.pix[at..at + w * h]
}

/// Make list `id`'s cache in the background while nothing happens, so the first
/// scroll doesn't wait for it.
fn prebuild_soon(id: u8) {
    use core::sync::atomic::Ordering;
    if PREBUILD.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = crate::sched::spawn(move || {
        crate::sched::sleep_ms(700);
        PREBUILD.store(false, Ordering::SeqCst);
        if RENDERING.load(Ordering::SeqCst) || FINGERS.lock().iter().any(|f| f.is_some()) {
            return;
        }
        let Some(mut g) = DESK.try_lock() else { return };
        let Some(d) = g.as_mut() else { return };
        if d.pressed.iter().any(|p| p.is_some()) || d.panel.is_some() {
            return;
        }
        if build_cache(d, id) {
            // The page for real again (the cache's draws moved the rows' hits).
            super::redraw_list(d);
        }
    });
}

/// Draw the moved list on the next frame (at most one draw per frame), and run a
/// fling's frames.
fn render_soon() {
    use core::sync::atomic::Ordering;
    DIRTY.store(true, Ordering::SeqCst);
    if RENDERING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = crate::sched::spawn(|| {
        let mut last_frame = 0u64;
        let mut checked = false;
        let mut used = false;
        loop {
            let start = crate::time::uptime_us();
            let fling = *FLING.lock();
            if let Some((id, px0, f)) = fling {
                let (off, done) = f.offset(start);
                let mut lists = LISTS.lock();
                let l = &mut lists[id as usize % N];
                let want = px0 + off as i64;
                let now = want.clamp(0, l.max_px);
                let hit_end = want != now;
                if now != l.px {
                    l.px = now;
                    DIRTY.store(true, Ordering::SeqCst);
                }
                // Ran into an end still moving: a small bounce, bigger when faster.
                let speed = if hit_end && !done {
                    let (a, _) = f.offset(start.saturating_sub(16_000));
                    (off - a).abs() as i64
                } else {
                    0
                };
                let room = (l.track.1 as i64).max(l.step as i64 * 3) / 3;
                drop(lists);
                if done || hit_end {
                    let mut fl = FLING.lock();
                    if fl.is_some_and(|(i, s, _)| i == id && s == px0) {
                        *fl = None;
                        if speed > 0 {
                            let amp = (speed * 4).min(room / 2).max(8);
                            *BOUNCE.lock() = Some((id, if want < 0 { -amp } else { amp }, start));
                        }
                    }
                }
            }
            let target = *TARGET.lock();
            if let Some((id, want)) = target {
                // (Before LISTS: `moved` takes FINGERS then LISTS.)
                let scrolling = finger_scrolling();
                let mut lists = LISTS.lock();
                let l = &mut lists[id as usize % N];
                if scrolling {
                    // Eased towards the finger each frame, leading it by its speed.
                    let mut f = FOLLOW.lock();
                    if (f.pos - l.px as f32).abs() > 1.5 {
                        f.reset(l.px as f32); // something else moved the list
                        f.aim(want as f32, start);
                    }
                    let p = f.step(start, 0.0, l.max_px as f32);
                    let px = (p + 0.5) as i64;
                    if px != l.px {
                        l.px = px.clamp(0, l.max_px);
                        DIRTY.store(true, Ordering::SeqCst);
                    }
                } else {
                    let gap = want - l.px;
                    if gap != 0 {
                        // Half the way each frame, at least 2 px.
                        let step = if gap.abs() <= 2 { gap } else { gap / 2 + gap.signum() };
                        l.px += step;
                        DIRTY.store(true, Ordering::SeqCst);
                    }
                }
            }
            let bounce = *BOUNCE.lock();
            if let Some((id, amp, t0)) = bounce {
                // Out over 120 ms (ease-out), then springs back.
                let t = start.saturating_sub(t0);
                let mut lists = LISTS.lock();
                if t < 120_000 {
                    let e = t as f32 / 120_000.0;
                    lists[id as usize % N].over = (amp as f32 * (1.0 - (1.0 - e) * (1.0 - e))) as i64;
                } else {
                    lists[id as usize % N].over = amp;
                    *BOUNCE.lock() = None;
                    *SPRING.lock() = Some((id, amp, start, 300_000));
                }
                DIRTY.store(true, Ordering::SeqCst);
            }
            let spring = *SPRING.lock();
            if let Some((id, from, t0, len)) = spring {
                let t = (start.saturating_sub(t0) as f32 / len as f32).min(1.0);
                // Ease-out cubic back to the end.
                let e = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
                LISTS.lock()[id as usize % N].over = (from as f32 * (1.0 - e)) as i64;
                if t >= 1.0 {
                    *SPRING.lock() = None;
                }
                DIRTY.store(true, Ordering::SeqCst);
            }
            if DIRTY.swap(false, Ordering::SeqCst) {
                if last_frame != 0 {
                    stat(3, start - last_frame);
                }
                last_frame = start;
                let id = ACTIVE.load(Ordering::Relaxed);
                let mut g = DESK.lock();
                if let Some(d) = g.as_mut() {
                    // Checked once per scroll, before its first frame changes the screen.
                    let have = if checked { CACHE.lock().as_ref().is_some_and(|c| c.id == id) } else { cache_current(id) };
                    checked = true;
                    if (have || build_cache(d, id)) && draw_cached(id) {
                        used = true;
                    } else {
                        *CACHE.lock() = None;
                        super::redraw_list(d);
                    }
                }
                drop(g);
                stat(0, crate::time::uptime_us() - start);
            } else if FLING.lock().is_none() && SPRING.lock().is_none() && BOUNCE.lock().is_none() && !finger_scrolling() {
                // Still for a moment (another flick usually follows at once): then
                // the page for real (its rows' hits where they are now).
                if used && start.saturating_sub(last_frame) < 300_000 && !FINGERS.lock().iter().any(|f| f.is_some()) {
                    crate::sched::sleep_ms(16);
                    continue;
                }
                if used {
                    let mut g = DESK.lock();
                    if let Some(d) = g.as_mut() {
                        super::redraw_list(d);
                    }
                }
                break;
            }
            // One frame every 16 ms, counting the drawing (at least 2 ms rest).
            let spent = (crate::time::uptime_us() - start) / 1000;
            crate::sched::sleep_ms(16u64.saturating_sub(spent).max(2));
        }
        RENDERING.store(false, Ordering::SeqCst);
        if DIRTY.load(Ordering::SeqCst) {
            render_soon();
        }
    });
}
