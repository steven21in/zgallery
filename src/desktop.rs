//! The parts of the desktop (src/desktop.rs) the Gallery's files work with: the window's
//! size, what can be tapped in it, and how fingers become taps, scrolling and gestures.

use crate::framebuffer::{self, Color, RasterHeight, colors};
use crate::host::{self, Op};
use crate::kernel::info;
use crate::theme::{accent, tint};
use crate::touch::TouchEvent;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use spin::Mutex;

#[path = "../shared/src/drawing.rs"]
#[allow(dead_code)]
mod drawing;
#[path = "camgallery.rs"]
pub mod gallery;
#[path = "../shared/src/scrolllist.rs"]
#[allow(dead_code)]
mod scrolllist;
pub(crate) use drawing::aa_round;
use drawing::{TOUCH_COARSE_BAND, TOUCH_SNAP_REACH, fit as explorer_fit, isqrt, nearest_hit, round_rect, segment_under};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x as i32 && y >= self.y as i32 && x < (self.x + self.w) as i32 && y < (self.y + self.h) as i32
    }
}

/// What a finger is on. The Gallery's own are `Cam` and `Scroll`; the shared files name
/// the others.
#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum Target {
    Cam(u16),
    Scroll(u8),
    Set(u16),
}

/// (For scrolllist.rs: there are none here.)
fn is_slider(_: Target) -> bool {
    false
}

/// The Gallery's window.
pub struct Desk {
    /// Its inside; the top left corner is (0, 0).
    win: Rect,
    /// The menu bar's height, which sizes here are counted in.
    bar: usize,
    small: RasterHeight,
    big: RasterHeight,
    app_hits: Vec<(Rect, Target)>,
    pressed: [Option<Target>; 16],
    /// An open menu (the desktop's; never one of ours).
    panel: Option<Rect>,
}

static DESK: Mutex<Option<Desk>> = Mutex::new(None);
/// Per finger: it travelled between press and lift.
static TAP_MOVED: [AtomicBool; 16] = [const { AtomicBool::new(false) }; 16];
/// A finger's lift waits here, for DESK.
static LIFTS_WAITING: AtomicU32 = AtomicU32::new(0);
/// `Desk::bar`, readable without the desktop.
static BAR: AtomicUsize = AtomicUsize::new(0);
/// The Gallery is the app in front.
static FRONT: AtomicBool = AtomicBool::new(false);
/// Where the window's inside starts on the screen.
static TOP: AtomicI32 = AtomicI32::new(0);

/// The one screen here.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    App,
}

fn view() -> View {
    View::App
}

fn in_gallery() -> bool {
    FRONT.load(Ordering::Relaxed)
}

/// Can the Gallery be seen?
pub fn gallery_shown() -> bool {
    info::now(info::SHOWN)
}

pub fn asking_permission() -> bool {
    info::now(info::ASKING)
}

pub fn files_changed() {
    host::tell(Op::FilesChanged, &[]);
}

pub fn notify(title: &str, body: &str) {
    host::tell(Op::Notify, &[title, body]);
}

type Then = Box<dyn FnOnce() + Send>;
/// The question on the screen: its number, and what its button does.
static ASKED: Mutex<Option<(u32, Then)>> = Mutex::new(None);

/// A question with a button (and Cancel).
fn ask_in(_: &Desk, title: &str, body: &str, button: &str, then: impl FnOnce() + Send + 'static) {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let n = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *ASKED.lock() = Some((n, Box::new(then)));
    host::tell(Op::Ask, &[&format!("{n}"), title, body, button]);
}

/// Question `n` was answered with its button.
pub fn answered(n: u32) {
    if let Some((_, then)) = ASKED.lock().take_if(|a| a.0 == n) {
        crate::sched::spawn(then);
    }
}

/// The sheet with a text box over the window (src/wifipw.rs).
pub mod settings {
    use super::*;

    // Keep in step with src/galleryapp.rs.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum TextPurpose {
        Album,
        Photos,
        PrivateOpen,
        PrivateNew,
        PrivateAgain,
    }

    impl TextPurpose {
        pub fn from(n: i32) -> Option<TextPurpose> {
            [TextPurpose::Album, TextPurpose::Photos, TextPurpose::PrivateOpen, TextPurpose::PrivateNew, TextPurpose::PrivateAgain].get(n as usize).copied()
        }
    }

    pub fn text_sheet(purpose: TextPurpose, about: &str, text: &str) {
        host::tell(Op::Sheet, &[&format!("{}", purpose as u8), about, text]);
    }

    pub fn text_sheet_error(t: &str) {
        host::tell(Op::SheetError, &[t]);
    }

    pub fn text_sheet_cancel() {
        host::tell(Op::SheetCancel, &[]);
    }

    pub fn text_sheet_open() -> bool {
        info::now(info::SHEET)
    }
}

/// A sheet's text came.
pub fn typed(purpose: i32) {
    use settings::TextPurpose;
    // (Taken straight into the text that is wiped: a password leaves no copy.)
    let mut b = alloc::vec![0u8; 4096];
    let n = host::fill(Op::Typed, &[], &mut b).unwrap_or(0);
    b.truncate(n);
    let (Some(p), Ok(t)) = (TextPurpose::from(purpose), String::from_utf8(b)) else { return };
    match p {
        TextPurpose::Album => gallery::new_album(t),
        TextPurpose::Photos => gallery::search(t),
        p => gallery::private::typed(p, t),
    }
}

// ---- drawing (as in src/camapp.rs) ----

const SEG_BG: Color = Color(0x2C, 0x2F, 0x3A);
const LABEL: Color = Color(0x8C, 0x92, 0xA0);

#[track_caller]
fn text(x: usize, y: usize, t: &str, fg: Color, size: RasterHeight, bold: bool) {
    let at = core::panic::Location::caller();
    framebuffer::with_console(|c| c.drawn_from(at, |c| c.draw_text_over(x, y, t, fg, size, bold)));
}

#[track_caller]
fn centred(r: Rect, t: &str, fg: Color, size: RasterHeight, bold: bool) {
    let w = framebuffer::text_width(t, size, bold);
    text(r.x + r.w.saturating_sub(w) / 2, r.y + r.h.saturating_sub(size.val()) / 2, t, fg, size, bold);
}

/// A filled circle.
#[track_caller]
fn disc(cx: usize, cy: usize, r: usize, color: Color) {
    let color = if crate::lightlook::on(core::panic::Location::caller()) { crate::lightlook::fill(color) } else { color };
    framebuffer::with_console(|c| {
        for dy in 0..r {
            let half = isqrt((r * r) as i64 - (dy * dy) as i64) as usize;
            c.fill_rect(cx - half, cy + dy, 2 * half, 1, color);
            c.fill_rect(cx - half, cy - dy - 1, 2 * half, 1, color);
        }
    });
}

/// A small 0xRRGGBB picture scaled into `r`.
fn put_small(px: &[u32], w: usize, h: usize, r: Rect) {
    let mut out = Vec::with_capacity(r.w * r.h);
    for y in 0..r.h {
        out.extend((0..r.w).map(|x| px[(y * h / r.h) * w + x * w / r.w]));
    }
    framebuffer::with_console(|c| c.put_part(&out, r.w, r.x, r.y, r.x, r.y, r.x + r.w, r.y + r.h));
}

/// The whole window.
fn draw(d: &mut Desk) {
    d.app_hits.clear();
    let was = framebuffer::with_console(|c| c.set_hidden(true)).unwrap_or(false);
    let a = d.win;
    framebuffer::with_console(|c| c.fill_rect(a.x, a.y, a.w, a.h, colors::BACKGROUND));
    gallery::draw(d);
    framebuffer::with_console(|c| {
        c.set_hidden(was);
        c.show_rect(a.x, a.y, a.w, a.h);
    });
}

fn redraw_list(d: &mut Desk) {
    draw(d);
}

/// The window is `w` x `h` now.
pub fn resize(w: usize, h: usize) {
    let mut g = DESK.lock();
    framebuffer::with_console(|c| c.resize(w, h));
    let win = Rect { x: 0, y: 0, w, h };
    let bar = info::number("bar").max(16);
    BAR.store(bar, Ordering::Relaxed);
    let (big, small) = if info::number("height") >= 1000 { (RasterHeight::Size32, RasterHeight::Size24) } else { (RasterHeight::Size24, RasterHeight::Size16) };
    let d = g.get_or_insert(Desk { win, bar, small, big, app_hits: Vec::new(), pressed: [None; 16], panel: None });
    (d.win, d.bar, d.small, d.big) = (win, bar, small, big);
    if gallery::show::covers() {
        framebuffer::with_console(|c| {
            c.fill_as_is(0, 0, w, h, Color(0, 0, 0));
            c.show_rect_always(0, 0, w, h);
        });
    } else {
        draw(d);
    }
}

/// Another look or font: draw again.
pub fn redraw() {
    if let Some(d) = DESK.lock().as_mut().filter(|_| !gallery::show::covers()) {
        draw(d);
    }
}

/// The window's inside.
fn window_size() -> (usize, usize) {
    framebuffer::with_console(|c| c.size()).unwrap_or((0, 0))
}

/// The app came to the front (or left it).
pub fn front(on: bool) {
    FRONT.store(on, Ordering::Relaxed);
    if on {
        info::read();
        gallery::refresh();
    } else {
        gallery::pause();
    }
}

/// The window is about to go: nothing private stays on it.
pub fn cover() {
    if let Some(d) = DESK.lock().as_mut() {
        gallery::private::cover(d);
    }
}

// ---- fingers ----

/// Where each finger landed.
static LANDED: Mutex<[(i32, i32); 16]> = Mutex::new([(0, 0); 16]);
/// When it did (uptime ms): a busy Gallery hears of it later.
static LANDED_AT: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];

/// How long ago the finger landed (ms), at uptime `now`.
pub fn held_ms(slot: usize, now: u64) -> u64 {
    now.saturating_sub(LANDED_AT[slot & 15].load(Ordering::Relaxed))
}

/// A finger's (or the mouse's) event, in the window; `top` is where the window's inside
/// starts on the screen, `at` when it happened (uptime ms).
pub fn touch(e: TouchEvent, top: i32, at: u64) {
    crate::gesture::track(e);
    if gallery::show::touch(e) {
        return;
    }
    let lift = matches!(e, TouchEvent::Up { .. }) as u32;
    LIFTS_WAITING.fetch_add(lift, Ordering::SeqCst);
    let mut g = DESK.lock();
    LIFTS_WAITING.fetch_sub(lift, Ordering::SeqCst);
    let Some(d) = g.as_mut() else { return };
    match e {
        TouchEvent::Down { slot, x, y } => {
            TOP.store(top, Ordering::Relaxed);
            LANDED.lock()[slot & 15] = (x, y);
            LANDED_AT[slot & 15].store(at, Ordering::Relaxed);
            TAP_MOVED[slot & 15].store(false, Ordering::Relaxed);
            let t = target(d, slot, x, y);
            scrolllist::down(d, slot, x, y, t, true);
            d.pressed[slot & 15] = t;
            if let Some(Target::Cam(c)) = t {
                gallery::down(d, c, slot & 15);
            }
        }
        TouchEvent::Move { slot, x, y } => {
            let (x0, y0) = LANDED.lock()[slot & 15];
            let far = ((crate::gesture::px_per_mm() * 2.5) as i32).clamp(12, (d.bar as i32 / 2).max(12));
            if (x - x0).abs().max((y - y0).abs()) > far {
                TAP_MOVED[slot & 15].store(true, Ordering::Relaxed);
            }
            if scrolllist::moved(d, slot, y).is_some() {
                d.pressed[slot & 15] = Some(Target::Scroll(scrolllist::SCROLLING));
                return;
            }
            let Some(t) = d.pressed[slot & 15] else { return };
            if let Some(n) = segment_under(&d.app_hits, t, x, y) {
                d.pressed[slot & 15] = Some(n);
            } else if let Target::Cam(c) = t {
                gallery::moved(d, c, x, y);
            }
        }
        TouchEvent::Up { slot } => {
            let t = d.pressed[slot & 15].take();
            if !scrolllist::up(slot)
                && let Some(Target::Cam(c)) = t
            {
                // (Held long enough, but the timer had no turn before the lift came.)
                if held_ms(slot, at) >= crate::gesture::LONG_PRESS_MS && !TAP_MOVED[slot & 15].load(Ordering::Relaxed) && gallery::hold_at(d, c, slot & 15) {
                    d.pressed[slot & 15] = None;
                    return;
                }
                gallery::up(d, c);
            }
        }
    }
}

/// What a finger landing at (x, y) is on: as the desktop finds it (src/desktop.rs).
fn target(d: &Desk, slot: usize, x: i32, y: i32) -> Option<Target> {
    // Two fingers on the open photo zoom it, also where one of them lands beside it.
    let pinched = (0..16).filter(|s| *s != slot).find_map(|s| d.pressed[s].filter(|t| matches!(t, Target::Cam(c) if gallery::pinchable(*c))));
    if pinched.is_some() {
        return pinched;
    }
    // A list's own area only takes the touch when nothing else is there.
    let mut t = d.app_hits.iter().filter(|(r, _)| r.contains(x, y)).min_by_key(|(_, t)| scrolllist::is_area(t)).map(|(_, t)| *t);
    if t.is_none() && y + TOP.load(Ordering::Relaxed) < TOUCH_COARSE_BAND {
        t = nearest_hit(&d.app_hits, x, y);
    }
    if t.is_none() && slot != crate::ui::POINTER_SLOT {
        t = nearest_hit(&d.app_hits, x, y).and_then(|n| {
            let (r, _) = d.app_hits.iter().find(|(_, h)| *h == n)?;
            let dist = if y < r.y as i32 { r.y as i32 - y } else { y - (r.y + r.h) as i32 + 1 };
            (dist <= TOUCH_SNAP_REACH && !scrolllist::is_area(&n)).then_some(n)
        });
    }
    t
}

/// The fingers turned out to be one of the desktop's own gestures.
pub fn cancel() {
    if let Some(d) = DESK.lock().as_mut() {
        for slot in 0..16 {
            if d.pressed[slot].take().is_some() {
                scrolllist::up(slot);
                crate::gesture::track(TouchEvent::Up { slot });
            }
        }
    }
}

pub fn wheel(x: i32, y: i32, steps: i32) {
    if let Some(d) = DESK.lock().as_mut() {
        scrolllist::wheel(d, x, y, steps);
    }
}

/// Draw what changed, unless a finger is down.
pub fn tick() {
    if let Some(d) = DESK.lock().as_mut()
        && in_gallery()
        && d.pressed.iter().all(|p| p.is_none())
    {
        gallery::tick(d);
    }
}

/// What the desktop knows of us: what is where, what its menus can do, and the state for
/// the UI tests.
pub fn report() -> String {
    let hits = DESK.lock().as_ref().map(|d| d.app_hits.clone()).unwrap_or_default();
    let mut t = String::new();
    for (r, h) in &hits {
        let name = match h {
            Target::Cam(c) => format!("Cam({c})"),
            Target::Scroll(c) => format!("Scroll({c})"),
            _ => continue,
        };
        t.push_str(&format!("hit {} {} {} {} {name}\n", r.x, r.y, r.w, r.h));
        if let Target::Cam(c) = h
            && let Some(tip) = gallery::tip(*c)
        {
            t.push_str(&format!("tip {} {} {} {} {tip}\n", r.x, r.y, r.w, r.h));
        }
    }
    for l in gallery::COMMANDS.iter().filter(|l| gallery::can(l)) {
        t.push_str(&format!("can {l}\n"));
    }
    t.push_str(&format!("show {}\n", gallery::show::open() as u8));
    t.push_str(&format!("private {}\n", gallery::private_page() as u8));
    t.push_str(&format!("busy {}\n", gallery::busy() as u8));
    t.push_str(&format!("playing {}\n", gallery::playing() as u8));
    t.push_str(&format!("json {}\n", gallery::state()));
    t
}
