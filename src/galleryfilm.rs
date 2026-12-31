//! Making a moving GIF or a highlight video of photos: a page that already plays what will
//! come out, with a few choices under it, and Save. The photos stay as they are.

use super::*;
use collage::Picture;
use show::{FADE_MS, Moving, TITLE_MS};

/// Fewest photos, and most of a GIF. (Of more photos a video takes some from first to last.)
pub(super) const MIN: usize = 2;
const GIF_MAX: usize = 50;
/// The longer side of the photos the preview is made of.
const SMALL: usize = 640;
/// A video's time from picture to picture, as the Camera's.
const FRAME_MS: u64 = 66;
/// Most bytes of a video, all in memory until it is written, and the qualities it is
/// written in: the next lower one when it would come out larger.
const BYTES: usize = 96 * 1024 * 1024;
const QUALITIES: [u32; 5] = [85, 75, 65, 52, 40];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Gif,
    Video,
}

/// The choices, the first of each is set at the start. How long a photo stays (ms).
const GIF_SPEEDS: [(u32, &str); 3] = [(400, "Normal"), (150, "Fast"), (900, "Slow")];
/// The longer side.
const GIF_SIZES: [(usize, &str); 3] = [(480, "Medium"), (640, "Large"), (320, "Small")];
const GIF_ORDERS: [&str; 2] = ["Round and Round", "There and Back"];
const PACES: [(u64, &str); 3] = [(3500, "Normal"), (2000, "Quick"), (5000, "Calm")];
const SHAPES: [(usize, usize, &str); 3] = [(1280, 720, "16:9"), (720, 720, "1:1"), (720, 1280, "9:16")];

struct Film {
    kind: Kind,
    /// Tells it from the ones before and after it.
    id: u32,
    paths: Vec<String>,
    title: String,
    /// The photos, small, as far as they have been read.
    photos: Vec<Option<Arc<Picture>>>,
    choice: [usize; 3],
    /// How much of it is made, of 100, while it is being saved.
    saving: Option<usize>,
    /// Where the page came from.
    from: Page,
    /// Where the preview is on screen, and what it shows.
    rect: Option<Rect>,
    now: Option<Arc<Picture>>,
}

static NOW: Mutex<Option<Film>> = Mutex::new(None);

/// Start one with the photos at `paths`; they are read in the background.
pub(super) fn start(kind: Kind, mut paths: Vec<String>) {
    // In the order they were taken.
    let title = {
        let s = STATE.lock();
        let when = |p: &String| s.everything().find(|i| i.path == *p).map(|i| (i.date, i.time, crate::camera::media_number(i.name())));
        paths.sort_by_key(when);
        let day = |p: Option<&String>| p.and_then(when).and_then(|w| find::day_number(w.0));
        match (day(paths.first()), day(paths.last())) {
            (Some(first), Some(last)) => story::title(first, last),
            _ => String::from("Highlights"),
        }
    };
    begin(kind, paths, title, Page::Grid);
}

/// Start a video of story `k`.
pub(super) fn start_story(k: usize) {
    if let Some((title, paths)) = story::shown(k) {
        begin(Kind::Video, paths, title, Page::Stories);
    }
}

fn begin(kind: Kind, paths: Vec<String>, title: String, from: Page) {
    static IDS: AtomicU32 = AtomicU32::new(0);
    let n = paths.len();
    if n < MIN || (kind == Kind::Gif && n > GIF_MAX) {
        return say(&if kind == Kind::Gif { format!("A GIF takes {MIN} to {GIF_MAX} photos: {n} picked") } else { format!("A video takes {MIN} photos or more") });
    }
    let paths = if kind == Kind::Video { story::some_of(paths) } else { paths };
    stop_video();
    let id = IDS.fetch_add(1, Ordering::Relaxed) + 1;
    *NOW.lock() =
        Some(Film { kind, id, photos: alloc::vec![None; paths.len()], paths, title, choice: [0; 3], saving: None, from, rect: None, now: None });
    let mut s = STATE.lock();
    s.big = None;
    s.page = Page::Film;
    drop(s);
    crate::sched::spawn_sized(512 * 1024, move || read(id));
}

/// Read the photos of film `id`, small; those that can't be read are left out.
fn read(id: u32) {
    loop {
        let next = with(id, |f| f.photos.iter().position(|p| p.is_none()).map(|k| f.paths[k].clone()));
        let Some(Some(path)) = next else { break };
        let photo = read_photo(&path).filter(|(w, h, px)| *w > 0 && *h > 0 && px.len() >= w * h).map(|(w, h, px)| {
            let long = w.max(h);
            let (dw, dh) = if long > SMALL { ((w * SMALL / long).max(1), (h * SMALL / long).max(1)) } else { (w, h) };
            Arc::new((dw, dh, crate::photos::resize(px, w, h, dw, dh)))
        });
        with(id, |f| {
            let Some(k) = f.paths.iter().position(|p| *p == path) else { return };
            if photo.is_some() {
                f.photos[k] = photo;
            } else {
                f.paths.remove(k);
                f.photos.remove(k);
            }
        });
        changed();
    }
    if with(id, |f| f.paths.len() < MIN) == Some(true) {
        back();
        say("These photos couldn't be read.");
        changed();
    }
    redraw_now();
}

/// What `f` returns for film `id`; None: it isn't there any more.
fn with<R>(id: u32, f: impl FnOnce(&mut Film) -> R) -> Option<R> {
    NOW.lock().as_mut().filter(|n| n.id == id).map(f)
}

/// Give it up, also while it is being saved; the page to go back to.
pub(super) fn leave() -> Page {
    NOW.lock().take().map_or(Page::Grid, |f| f.from)
}

/// The next of choice `what`.
pub(super) fn next(what: u16) {
    if let Some(f) = NOW.lock().as_mut().filter(|f| f.saving.is_none()) {
        let n = [[GIF_SPEEDS.len(), GIF_SIZES.len(), GIF_ORDERS.len()], [PACES.len(), SHAPES.len(), 2]][(f.kind == Kind::Video) as usize];
        if let (Some(c), Some(n)) = (f.choice.get_mut(what as usize), n.get(what as usize)) {
            *c = (*c + 1) % n;
        }
    }
}

// ---- what it shows ----

impl Film {
    fn whole(&self) -> bool {
        self.photos.iter().all(|p| p.is_some())
    }

    /// Its width and height.
    fn size(&self) -> (usize, usize) {
        if self.kind == Kind::Video {
            let (w, h, _) = SHAPES[self.choice[1]];
            return (w, h);
        }
        // The first photo's shape, no larger than that photo.
        let (w, h) = self.photos.iter().flatten().next().map_or((4, 3), |p| (p.0, p.1));
        let (long, side) = (w.max(h), GIF_SIZES[self.choice[1]].0);
        let side = if self.whole() { side.min(long) } else { side };
        ((w * side / long).max(1), (h * side / long).max(1))
    }

    /// The photos of a GIF in the order they come.
    fn order(&self) -> Vec<usize> {
        let n = self.photos.len();
        let back = if self.choice[2] == 1 { n.saturating_sub(1) } else { 0 };
        (0..n).chain((1..back).rev()).collect()
    }

    fn stay(&self) -> u64 {
        PACES[self.choice[0]].0
    }

    /// The title, if it has one.
    fn card(&self) -> Option<String> {
        (self.choice[2] == 0).then(|| self.title.clone())
    }
}

/// A video of `n` photos, picture by picture. Two photos at most are kept.
struct Reel<L: FnMut(usize) -> Option<Arc<Picture>>> {
    load: L,
    n: usize,
    w: usize,
    h: usize,
    stay: u64,
    title: Option<String>,
    card: Option<Vec<u32>>,
    kept: Vec<(usize, Moving)>,
}

impl<L: FnMut(usize) -> Option<Arc<Picture>>> Reel<L> {
    fn new(load: L, n: usize, (w, h): (usize, usize), stay: u64, title: Option<String>) -> Self {
        Reel { load, n, w, h, stay, title, card: None, kept: Vec::new() }
    }

    fn head(&self) -> u64 {
        if self.title.is_some() { TITLE_MS } else { 0 }
    }

    /// How long it is, in ms: the last photo goes into black.
    fn length(&self) -> u64 {
        self.head() + self.n as u64 * self.stay + FADE_MS
    }

    /// Photo `k` when `ms` of its time are over. It moves on while the next one comes.
    fn photo(&mut self, k: usize, ms: u64) -> Vec<u32> {
        if !self.kept.iter().any(|p| p.0 == k) {
            if self.kept.len() > 1 {
                self.kept.remove(0);
            }
            let photo = match (self.load)(k) {
                Some(p) => Moving::new(&p.2, p.0, p.1, self.w, self.h, k % 2 == 1).unwrap_or_else(|| Moving::still(p.2.clone(), p.0, p.1, self.w, self.h)),
                None => Moving::still(Vec::new(), 0, 0, self.w, self.h),
            };
            self.kept.push((k, photo));
        }
        let t = (ms * 1000 / (self.stay + FADE_MS)) as usize;
        self.kept.iter().find(|p| p.0 == k).map(|p| p.1.at(t, self.w, self.h)).unwrap_or_default()
    }

    /// The picture at `t` ms.
    fn at(&mut self, t: u64) -> Vec<u32> {
        let share = |ms: u64| (ms.min(FADE_MS) * 256 / FADE_MS) as u32;
        let head = self.head();
        if t < head {
            // The title on the first photo, which then grows light. (Not out of black: the first
            // picture is also the small one in the Gallery.)
            let first = self.photo(0, 0);
            if let (None, Some(title)) = (&self.card, &self.title) {
                self.card = Some(show::title_card(&first, title, self.n, self.w, self.h));
            }
            let Some(card) = &self.card else { return first };
            let left = head - t;
            if left >= FADE_MS {
                return card.clone();
            }
            let mut out = alloc::vec![0; first.len()];
            show::blend(&first, card, share(left), &mut out);
            return out;
        }
        let t = t - head;
        let k = ((t / self.stay) as usize).min(self.n - 1);
        let into = t - k as u64 * self.stay;
        if k > 0 && into < FADE_MS {
            let before = self.photo(k - 1, self.stay + into);
            let now = self.photo(k, into);
            let mut out = alloc::vec![0; now.len()];
            show::blend(&before, &now, share(into), &mut out);
            return out;
        }
        let now = self.photo(k, into);
        if into <= self.stay {
            return now;
        }
        let mut out = alloc::vec![0; now.len()];
        show::blend(&alloc::vec![0; now.len()], &now, share((self.stay + FADE_MS).saturating_sub(into)), &mut out);
        out
    }
}

// ---- the preview ----

/// Play what will come out, small, until the page is left or it is being saved.
fn preview() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::sched::spawn_named_sized("GIF or video preview", 512 * 1024, || {
        while let Some((id, choice, rect)) = wanted() {
            play(id, choice, rect);
        }
        BUSY.store(false, Ordering::SeqCst);
    });
}

type Wanted = (u32, [usize; 3], Rect);

/// What the preview is to play now.
fn wanted() -> Option<Wanted> {
    if !gallery_shown() || STATE.lock().page != Page::Film {
        return None;
    }
    let g = NOW.lock();
    let f = g.as_ref().filter(|f| f.saving.is_none() && f.whole())?;
    Some((f.id, f.choice, f.rect?))
}

fn play(id: u32, choice: [usize; 3], rect: Rect) {
    let Some((kind, photos, order, stay, title)) = with(id, |f| (f.kind, f.photos.clone(), f.order(), f.stay(), f.card())) else { return };
    let photos: Vec<Arc<Picture>> = photos.into_iter().flatten().collect();
    let (w, h) = (rect.w, rect.h);
    let mut reel = Reel::new(|k| photos.get(k).cloned(), photos.len(), (w, h), stay, title);
    // (A GIF's pictures are made once.)
    let mut made: Vec<Option<Vec<u32>>> = alloc::vec![None; photos.len()];
    let start = crate::time::uptime_ms();
    let mut last = usize::MAX;
    while wanted() == Some((id, choice, rect)) {
        let t = crate::time::uptime_ms() - start;
        let px = match kind {
            Kind::Video => reel.at(t % (reel.length() + 700)),
            Kind::Gif => {
                let step = (t / GIF_SPEEDS[choice[0]].0 as u64) as usize % order.len();
                if step == last {
                    crate::sched::sleep_ms(10);
                    continue;
                }
                last = step;
                let k = order[step];
                made[k].get_or_insert_with(|| filled(&photos[k], w, h)).clone()
            }
        };
        put_frame(&px, w, h, rect);
        with(id, |f| f.now = Some(Arc::new((w, h, px))));
        let took = crate::time::uptime_ms() - start - t;
        crate::sched::sleep_ms(FRAME_MS.saturating_sub(took).max(5));
    }
    // (The last picture may have come after the page was drawn with another shape.)
    changed();
}

/// `p` filling w x h.
fn filled(p: &Arc<Picture>, w: usize, h: usize) -> Vec<u32> {
    collage::paint(&[Some(p.clone())], &[Rect { x: 0, y: 0, w, h }], 0, w, h)
}

// ---- saving ----

/// Make it in full size and save it with the camera's photos.
pub(super) fn save() {
    let job = {
        let mut g = NOW.lock();
        let Some(f) = g.as_mut().filter(|f| f.saving.is_none() && f.whole()) else { return };
        f.saving = Some(0);
        (f.kind, f.id, f.paths.clone(), f.size(), f.order(), GIF_SPEEDS[f.choice[0]].0, f.stay(), f.card())
    };
    crate::sched::spawn_sized(512 * 1024, move || {
        let (kind, id, paths, size, order, ms, stay, title) = job;
        let load = |k: usize| read_photo(&paths[k]).map(Arc::new);
        let (name, what) = match kind {
            Kind::Gif => (make_gif(id, load, order, size, ms), "GIF"),
            Kind::Video => (make_video(id, Reel::new(load, paths.len(), size, stay, title)), "Video"),
        };
        match name {
            // (Given up meanwhile.)
            None => {}
            Some(Ok(name)) => {
                NOW.lock().take_if(|f| f.id == id);
                pick_none();
                say(&format!("{what} saved as {name}"));
                show_new(&name);
            }
            Some(Err(e)) => {
                with(id, |f| f.saving = None);
                say(&format!("{what} not saved: {e}"));
            }
        }
        changed();
        redraw_now();
    });
}

/// `done` of `all` parts are made. None: it was given up.
fn progress(id: u32, done: usize, all: usize) -> Option<()> {
    let part = done * 100 / all.max(1);
    if with(id, |f| f.saving.replace(part) != Some(part))? {
        changed();
    }
    Some(())
}

fn make_gif(id: u32, load: impl Fn(usize) -> Option<Arc<Picture>>, order: Vec<usize>, (w, h): (usize, usize), ms: u32) -> Option<Result<String, String>> {
    let mut gif = crate::gif::Writer::new(w, h);
    for (n, k) in order.iter().enumerate() {
        progress(id, n, order.len())?;
        let Some(p) = load(*k) else { return Some(Err(String::from("a photo couldn't be read"))) };
        gif.add(&filled(&p, w, h), ms);
    }
    progress(id, 100, 100)?;
    Some(save_made("IMG_", "GIF", &[&gif.finish()]))
}

fn make_video<L: FnMut(usize) -> Option<Arc<Picture>>>(id: u32, mut reel: Reel<L>) -> Option<Result<String, String>> {
    let n = (reel.length() / FRAME_MS) as usize + 1;
    let mut level = 0;
    let mut enc = crate::mjpeg::Encoder::new(reel.w, reel.h, QUALITIES[level]);
    let mut frames: Vec<Vec<u8>> = Vec::with_capacity(n);
    let mut bytes = 0;
    for k in 0..n {
        progress(id, k, n)?;
        let mut jpeg = enc.encode(&reel.at(k as u64 * FRAME_MS), reel.w);
        jpeg.shrink_to_fit();
        bytes += jpeg.len();
        // More than its share of the room left: the next ones a little coarser.
        if jpeg.len() > BYTES.saturating_sub(bytes) / (n - k) && level + 1 < QUALITIES.len() {
            level += 1;
            enc = crate::mjpeg::Encoder::new(reel.w, reel.h, QUALITIES[level]);
        }
        frames.push(jpeg);
    }
    progress(id, 100, 100)?;
    if bytes > BYTES * 11 / 10 {
        return Some(Err(String::from("it is too long. Take fewer photos, or Quick.")));
    }
    let layout = crate::mjpeg::avi_layout(&frames, reel.w as u32, reel.h as u32, FRAME_MS as u32 * 1000);
    Some(save_made("VID_", "AVI", &crate::mjpeg::avi_parts(&layout, &frames)))
}

// ---- the page ----

/// What the page shows, in `area`.
pub(super) struct View {
    pub kind: Kind,
    pub at: Rect,
    pub now: Option<Arc<Picture>>,
    pub photos: usize,
    /// The names of the three choices.
    pub words: [String; 3],
    pub saving: Option<usize>,
    pub whole: bool,
    pub from: Page,
}

pub(super) fn view(area: Rect) -> Option<View> {
    let v = {
        let mut g = NOW.lock();
        let f = g.as_mut()?;
        let (w, h) = f.size();
        let w2 = area.w.min(area.h * w / h).max(1);
        let h2 = (w2 * h / w).max(1);
        let at = Rect { x: area.x + (area.w - w2) / 2, y: area.y + (area.h - h2) / 2, w: w2, h: h2 };
        f.rect = Some(at);
        let c = f.choice;
        let words = match f.kind {
            Kind::Gif => [format!("Speed: {}", GIF_SPEEDS[c[0]].1), format!("Size: {}", GIF_SIZES[c[1]].1), String::from(GIF_ORDERS[c[2]])],
            Kind::Video => [format!("Pace: {}", PACES[c[0]].1), format!("Shape {}", SHAPES[c[1]].2), String::from(if c[2] == 0 { "Title: On" } else { "Title: Off" })],
        };
        let now = f.now.clone().filter(|p| (p.0, p.1) == (at.w, at.h));
        View { kind: f.kind, at, now, photos: f.paths.len(), words, saving: f.saving, whole: f.whole(), from: f.from }
    };
    preview();
    Some(v)
}

/// For `uistate`: how many of its photos have been read.
pub(super) fn ready() -> usize {
    NOW.lock().as_ref().map_or(0, |f| f.photos.iter().filter(|p| p.is_some()).count())
}
