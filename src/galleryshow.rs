//! The gallery's slide show: photos over the whole screen, one fading into the next.
//! A tap, Esc or F11 ends it; a swipe or an arrow key goes to the next or previous photo,
//! Space holds the one on show.
//!
//! The window has the whole screen meanwhile, as Video's has.

use super::*;
use core::sync::atomic::{AtomicI32, AtomicU64};

/// How long a photo stays, and how long it takes to fade into the next.
const STAY_MS: u64 = 4000;
pub(super) const FADE_MS: u64 = 450;
/// The screen stays awake for this long after the last touch or key; then the usual
/// sleep timer counts, so a forgotten slide show doesn't empty the battery.
const AWAKE_MS: u64 = 30 * 60 * 1000;

static OPEN: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
/// Photos to go on (or back) by, asked for by a key or a swipe.
static STEP: AtomicI32 = AtomicI32::new(0);
static LAST_USER: AtomicU64 = AtomicU64::new(0);
/// The photo on show.
static SHOWN: Mutex<String> = Mutex::new(String::new());
/// The finger on the screen: slot, where it landed, where it is.
static FINGER: Mutex<Option<(usize, i32, i32)>> = Mutex::new(None);

pub(in crate::desktop) fn open() -> bool {
    OPEN.load(Ordering::SeqCst)
}

/// For `uistate`: the photo on show.
pub(super) fn shown() -> Option<String> {
    open().then(|| SHOWN.lock().clone()).filter(|n| !n.is_empty())
}

/// Show `names`, from number `first` on.
pub(super) fn start(names: Vec<String>, first: usize) {
    if begin(&names) {
        crate::sched::spawn_sized(512 * 1024, move || run(|sw, sh| play(&names, first % names.len(), sw, sh)));
    }
}

/// Take the screen, if there is something to show and nothing is shown yet.
fn begin(names: &[String]) -> bool {
    if names.is_empty() || OPEN.swap(true, Ordering::SeqCst) {
        return false;
    }
    STOP.store(false, Ordering::SeqCst);
    PAUSED.store(false, Ordering::SeqCst);
    STEP.store(0, Ordering::SeqCst);
    LAST_USER.store(crate::time::uptime_ms(), Ordering::Relaxed);
    *FINGER.lock() = None;
    SHOWN.lock().clear();
    true
}

/// A key while the slide show runs (every one is its). False: there is none.
pub(crate) fn key(key: crate::xhci::Key) -> bool {
    use crate::xhci::Key;
    if !open() {
        return false;
    }
    LAST_USER.store(crate::time::uptime_ms(), Ordering::Relaxed);
    match key {
        Key::Escape | Key::Shortcut(0, 0x44) => STOP.store(true, Ordering::SeqCst),
        Key::Right | Key::Down => step(1),
        Key::Left | Key::Up => step(-1),
        Key::Char(' ') => {
            PAUSED.fetch_xor(true, Ordering::SeqCst);
        }
        _ => {}
    }
    true
}

fn step(by: i32) {
    STEP.fetch_add(by, Ordering::SeqCst);
}

/// A finger while the slide show runs: a swipe goes on or back, a tap ends it.
pub(in crate::desktop) fn touch(event: crate::touch::TouchEvent) -> bool {
    use crate::touch::TouchEvent;
    if !open() {
        return false;
    }
    LAST_USER.store(crate::time::uptime_ms(), Ordering::Relaxed);
    let mut f = FINGER.lock();
    match event {
        TouchEvent::Down { slot, x, .. } => *f = Some((slot, x, x)),
        TouchEvent::Move { slot, x, .. } => {
            if let Some(f) = f.as_mut().filter(|f| f.0 == slot) {
                f.2 = x;
            }
        }
        TouchEvent::Up { slot } => {
            if let Some((_, from, to)) = f.take_if(|f| f.0 == slot) {
                let far = 2 * BAR.load(Ordering::Relaxed).max(20) as i32;
                match to - from {
                    dx if dx <= -far => step(1),
                    dx if dx >= far => step(-1),
                    _ => STOP.store(true, Ordering::SeqCst),
                }
            }
        }
    }
    true
}

/// The show is over and the window goes back to its size: the page is drawn again.
static LEAVING: AtomicBool = AtomicBool::new(false);

/// The window is the show's: the page isn't drawn on it.
pub(in crate::desktop) fn covers() -> bool {
    open() && !LEAVING.load(Ordering::SeqCst)
}

/// Give the window the whole screen (or its own size again) and wait until it has it.
fn whole_screen(on: bool) -> (usize, usize) {
    let before = window_size();
    if crate::host::ask(Op::Full, &[if on { "1" } else { "0" }]).is_ok_and(|changes| changes != 0) {
        for _ in 0..100 {
            if window_size() != before {
                break;
            }
            crate::sched::sleep_ms(10);
        }
    }
    window_size()
}

fn run(play: impl FnOnce(usize, usize)) {
    LEAVING.store(false, Ordering::SeqCst);
    let (sw, sh) = whole_screen(true);
    framebuffer::with_console(|c| c.freeze());
    if sw * sh > 0 {
        play(sw, sh);
    }
    LEAVING.store(true, Ordering::SeqCst);
    framebuffer::with_console(|c| c.thaw());
    whole_screen(false);
    let last = core::mem::take(&mut *SHOWN.lock());
    OPEN.store(false, Ordering::SeqCst);
    after_show(&last);
}

fn over() -> bool {
    STOP.load(Ordering::SeqCst) || !gallery_shown() || crate::desktop::asking_permission()
}

fn play(names: &[String], first: usize, sw: usize, sh: usize) {
    let n = names.len();
    let from = |k: usize, by: i32| (k as i64 + by as i64).rem_euclid(n as i64) as usize;
    let mut now = alloc::vec![0u32; sw * sh];
    show(&now, sw, sh);
    let mut shown: Option<usize> = None;
    let (mut target, mut due, mut failed) = (first, 0u64, 0usize);
    let mut way = 1; // (going back, an unreadable photo is passed backwards)
    'photos: loop {
        let next = read_photo(&names[target]).map(|(w, h, px)| fit(px, w, h, sw, sh));
        if next.is_none() {
            // (Not readable: the one after it.)
            failed += 1;
            if failed >= n {
                say("These photos couldn't be read.");
                return;
            }
            target = from(target, way);
        }
        loop {
            if over() {
                return;
            }
            let by = STEP.swap(0, Ordering::SeqCst);
            if let (true, Some(s)) = (by != 0, shown) {
                let want = from(s, by);
                way = by.signum();
                if want != target {
                    target = want;
                    continue 'photos;
                }
                due = 0;
            }
            if next.is_none() {
                continue 'photos;
            }
            let hold = PAUSED.load(Ordering::SeqCst) && due != 0;
            if shown.is_none() || (n > 1 && !hold && crate::time::uptime_ms() >= due) {
                break;
            }
            crate::sched::sleep_ms(20);
        }
        let Some(next) = next else { continue };
        failed = 0;
        fade(&now, &next, sw, sh);
        now = next;
        *SHOWN.lock() = names[target].clone();
        shown = Some(target);
        way = 1;
        target = from(target, 1);
        due = crate::time::uptime_ms() + STAY_MS;
        if crate::time::uptime_ms() < LAST_USER.load(Ordering::Relaxed) + AWAKE_MS {
            crate::idle::activity();
        }
    }
}

fn show(px: &[u32], sw: usize, sh: usize) {
    framebuffer::with_console(|c| {
        c.put_part(px, sw, 0, 0, 0, 0, sw, sh);
        c.show_rect_always(0, 0, sw, sh);
    });
}

/// `t` of 256 on the way from picture `a` to `b`.
pub(super) fn blend(a: &[u32], b: &[u32], t: u32, out: &mut [u32]) {
    for ((m, &a), &b) in out.iter_mut().zip(a).zip(b) {
        // (Red and blue together, their sums can't run into each other.)
        let rb = ((a & 0xFF00FF) * (256 - t) + (b & 0xFF00FF) * t) >> 8 & 0xFF00FF;
        let g = ((a & 0xFF00) * (256 - t) + (b & 0xFF00) * t) >> 8 & 0xFF00;
        *m = rb | g;
    }
}

/// From one picture into the other; cut short when the next is already asked for.
fn fade(a: &[u32], b: &[u32], sw: usize, sh: usize) {
    let start = crate::time::uptime_ms();
    let mut mix = alloc::vec![0u32; sw * sh];
    loop {
        let t = crate::time::uptime_ms() - start;
        if t >= FADE_MS || STEP.load(Ordering::SeqCst) != 0 || STOP.load(Ordering::SeqCst) {
            break;
        }
        let t = (t * 256 / FADE_MS) as u32;
        blend(a, b, t, &mut mix);
        show(&mix, sw, sh);
        crate::sched::sleep_ms(4);
    }
    show(b, sw, sh);
}

/// A photo as large as it fits on a black screen, in the screen's colour order.
fn fit(px: Vec<u32>, w: usize, h: usize, sw: usize, sh: usize) -> Vec<u32> {
    let mut out = alloc::vec![0u32; sw * sh];
    if w == 0 || h == 0 || px.len() < w * h {
        return out;
    }
    let dw = sw.min(sh * w / h).max(1);
    let dh = (dw * h / w).clamp(1, sh);
    let (x0, y0) = ((sw - dw) / 2, (sh - dh) / 2);
    let mut small = crate::photos::resize(px, w, h, dw, dh);
    screen_order(&mut small);
    for (y, row) in small.chunks(dw).enumerate() {
        let to = (y0 + y) * sw + x0;
        out[to..to + dw].copy_from_slice(row);
    }
    out
}

/// 0xRRGGBB into what the screen takes.
fn screen_order(px: &mut [u32]) {
    if !framebuffer::with_console(|c| c.encode_rgb(0xFF0000) == 0xFF0000).unwrap_or(true) {
        px.iter_mut().for_each(|v| *v = (*v & 0xFF) << 16 | (*v & 0xFF00) | (*v >> 16) & 0xFF);
    }
}

// ---- stories ----

/// How long a story's title stays, and the share (of 1000) a photo moves.
pub(super) const TITLE_MS: u64 = 2600;
const MOVE: usize = 70;

/// A story's photo: larger than the screen by a little, and moving across it.
pub(super) struct Moving {
    px: Vec<u32>,
    w: usize,
    /// How far it can move, right and down, and whether it goes the other way.
    room: (usize, usize),
    turned: bool,
}

impl Moving {
    /// None: its shape is too unlike the screen's, it would lose too much.
    pub(super) fn new(px: &[u32], w: usize, h: usize, sw: usize, sh: usize, turned: bool) -> Option<Moving> {
        if w == 0 || h == 0 || px.len() < w * h {
            return None;
        }
        // The whole of the screen filled, and `MOVE` more.
        let (fw, fh) = if w * sh > h * sw { (sh * w / h, sh) } else { (sw, sw * h / w) };
        if fw * 10 > sw * 15 || fh * 10 > sh * 15 {
            return None;
        }
        let (dw, dh) = (fw.max(sw) * (1000 + MOVE) / 1000, fh.max(sh) * (1000 + MOVE) / 1000);
        Some(Moving { px: crate::photos::resize(px.to_vec(), w, h, dw, dh), w: dw, room: (dw - sw, dh - sh), turned })
    }

    /// The whole of a photo of another shape, on itself, blurred and dark. It keeps still.
    pub(super) fn still(px: Vec<u32>, w: usize, h: usize, sw: usize, sh: usize) -> Moving {
        if w == 0 || h == 0 || px.len() < w * h {
            return Moving { px: alloc::vec![0; sw * sh], w: sw, room: (0, 0), turned: false };
        }
        let dw = sw.min(sh * w / h).max(1);
        let dh = (dw * h / w).clamp(1, sh);
        let small = crate::photos::resize(px, w, h, dw, dh);
        let (tw, th) = ((sw / 40).max(2), (sh / 40).max(2));
        let mut out = crate::photos::resize(crate::photos::resize(small.clone(), dw, dh, tw, th), tw, th, sw, sh);
        out.iter_mut().for_each(|v| *v = *v >> 1 & 0x7F7F7F);
        let (x0, y0) = ((sw - dw) / 2, (sh - dh) / 2);
        for (y, row) in small.chunks(dw).enumerate() {
            let to = (y0 + y) * sw + x0;
            out[to..to + dw].copy_from_slice(row);
        }
        Moving { px: out, w: sw, room: (0, 0), turned: false }
    }

    /// The part on screen after `t` of 1000 of its time.
    pub(super) fn at(&self, t: usize, sw: usize, sh: usize) -> Vec<u32> {
        let t = if self.turned { 1000 - t.min(1000) } else { t.min(1000) };
        let (x, y) = (self.room.0 * t / 1000, self.room.1 * t / 1000);
        let mut out = Vec::with_capacity(sw * sh);
        for r in 0..sh {
            let from = (y + r) * self.w + x;
            out.extend_from_slice(&self.px[from..from + sw]);
        }
        out
    }
}

/// `px` darker with a story's title large in the middle; red and blue may be either way round.
pub(super) fn title_card(px: &[u32], title: &str, n: usize, sw: usize, sh: usize) -> Vec<u32> {
    let mut out: Vec<u32> = px.iter().map(|v| (v >> 2 & 0x3F3F3F) + (v >> 3 & 0x1F1F1F)).collect();
    let size = framebuffer::RasterHeight::Size32;
    // (The largest letters there are, made `times` larger on a screen of 1200 lines.)
    let mut line = |t: &str, times: usize, middle: usize, bold: bool| {
        let (w, th, mask) = framebuffer::text_mask(t, size, bold);
        if w == 0 {
            return;
        }
        let h = size.val() * 5 / 4;
        let mut letters: Vec<u32> = mask.iter().map(|a| *a as u32 * 0x010101).collect();
        letters.resize(w * h.max(th), 0);
        let dw = (w * times * sh / 1200).clamp(1, sw * 9 / 10);
        let dh = (h * dw / w).max(1);
        let large = crate::photos::resize(letters, w, h, dw, dh);
        let (x0, y0) = ((sw - dw) / 2, middle.saturating_sub(dh / 2));
        for (y, row) in large.chunks(dw).enumerate().take(sh - y0) {
            for (o, v) in out[(y0 + y) * sw + x0..].iter_mut().zip(row) {
                let part = v & 0xFF;
                let ch = |s: u32| ((*o >> s & 0xFF) * (255 - part) + 0xFF * part) / 255 << s;
                *o = ch(0) | ch(8) | ch(16);
            }
        }
    };
    let unit = sh / 24;
    line(title, 3, sh / 2 - unit, true);
    line(&format!("{n} photos"), 1, sh / 2 + 2 * unit, false);
    out
}

/// Wait until `due`, moving `photo` meanwhile. False: the show is over.
fn wait(photo: Option<&Moving>, due: u64, whole: u64, now: &mut Vec<u32>, sw: usize, sh: usize) -> bool {
    let mut due = due;
    let mut last = usize::MAX;
    loop {
        if over() {
            return false;
        }
        let t = crate::time::uptime_ms();
        if STEP.load(Ordering::SeqCst) != 0 || t >= due {
            return true;
        }
        if PAUSED.load(Ordering::SeqCst) {
            crate::sched::sleep_ms(20);
            due += crate::time::uptime_ms() - t;
            continue;
        }
        if let Some(p) = photo {
            // (By whole pixels, so it stays sharp.)
            let far = 1000 - ((due - t) * 1000 / whole).min(1000) as usize;
            let step = p.room.0.max(p.room.1) * far / 1000;
            if step != last {
                last = step;
                *now = p.at(far, sw, sh);
                show(now, sw, sh);
            }
        }
        crate::sched::sleep_ms(8);
    }
}

/// Show `names` as a story called `title`.
pub(super) fn start_story(names: Vec<String>, title: String) {
    if begin(&names) {
        crate::sched::spawn_sized(512 * 1024, move || run(|sw, sh| story(&names, &title, sw, sh)));
    }
}

/// The title, then every photo once.
fn story(names: &[String], title: &str, sw: usize, sh: usize) {
    let mut now = alloc::vec![0u32; sw * sh];
    show(&now, sw, sh);
    let mut k = 0;
    let mut titled = false;
    let mut way = 1;
    while k < names.len() {
        let Some((w, h, px)) = read_photo(&names[k]) else {
            // (Not readable: the next one, or going back the one before.)
            k = if way < 0 && k > 0 { k - 1 } else { k + 1 };
            way = if k == 0 { 1 } else { way };
            if over() {
                return;
            }
            continue;
        };
        let mut moving = Moving::new(&px, w, h, sw, sh, k % 2 == 1);
        if let Some(m) = &mut moving {
            screen_order(&mut m.px);
        }
        let first = match &moving {
            Some(m) => m.at(0, sw, sh),
            None => fit(px, w, h, sw, sh),
        };
        if !titled {
            titled = true;
            let card = title_card(&first, title, names.len(), sw, sh);
            fade(&now, &card, sw, sh);
            now = card;
            if !wait(None, crate::time::uptime_ms() + TITLE_MS, TITLE_MS, &mut now, sw, sh) {
                return;
            }
            STEP.store(0, Ordering::SeqCst);
        }
        fade(&now, &first, sw, sh);
        now = first;
        SHOWN.lock().clone_from(&names[k]);
        if crate::time::uptime_ms() < LAST_USER.load(Ordering::Relaxed) + AWAKE_MS {
            crate::idle::activity();
        }
        if !wait(moving.as_ref(), crate::time::uptime_ms() + STAY_MS, STAY_MS, &mut now, sw, sh) {
            return;
        }
        way = STEP.swap(0, Ordering::SeqCst).signum();
        k = if way < 0 { k.saturating_sub(1) } else { k + 1 };
    }
    // Out into black.
    fade(&now, &alloc::vec![0u32; sw * sh], sw, sh);
}
