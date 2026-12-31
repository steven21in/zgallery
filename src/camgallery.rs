//! The gallery: the photos and videos on the stick, by day, in albums (folders) and the
//! favourites; one large with its details; picking several to move, copy or delete (to the
//! Recycle Bin). It is an app of its own (GALLERY.EXE); the Camera app's
//! Gallery button opens it.
//!
//! This file holds what there is (reading the folders, small pictures, keys, commands);
//! gallerypages.rs draws it, gallerybar.rs its toolbar, galleryfind.rs is the search, Clean Up and the bin,
//! galleryprivate.rs the private album, gallerycollage.rs collages, gallerystory.rs the
//! stories, and galleryshow.rs shows them and slides over the whole screen.

use super::*;
use crate::host::Op;
use crate::prefs;

/// A photo or video.
#[derive(Clone)]
struct Item {
    /// Its folder and name, from the stick's top: "Camera Roll/IMG_0001.PNG".
    path: String,
    size: u32,
    /// When it was taken (written), as FAT keeps it.
    date: u16,
    time: u16,
    /// A small picture (TW x TH), once read, and a video's length.
    thumb: Option<Arc<Vec<u32>>>,
    secs: Option<u32>,
    /// For Clean Up, once read: the SHA-256 of the file, and what it looks like.
    sum: Option<[u8; 32]>,
    look: Option<find::Look>,
}

impl Item {
    fn name(&self) -> &str {
        shown_name(&self.path)
    }
    fn album(&self) -> &str {
        split(&self.path).0
    }
}

/// "A/B/c.png" -> ("A/B", "c.png").
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// The name to show for `path`: in the bin ("bin/B0001|c.png") the one it had.
fn shown_name(path: &str) -> &str {
    let name = split(path).1;
    name.split_once('|').map_or(name, |n| n.1)
}

/// "A/B" + "c.png".
fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { String::from(name) } else { format!("{folder}/{name}") }
}

/// A folder with photos: how many, and the newest ones (for its cover).
#[derive(Clone)]
struct Album {
    path: String,
    count: usize,
    cover: Vec<String>,
}

/// What the gallery shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Grid,
    /// Photo k large.
    One(usize),
    Albums,
    /// Choosing the camera's folder.
    Folders,
    /// Clean Up: what could go.
    Clean,
    Stories,
    /// Making a collage, a GIF or a video.
    Collage,
    Film,
}

/// Which photos the grid shows.
#[derive(Clone, PartialEq, Eq)]
enum Scope {
    All,
    Album(String),
    Favourites,
    /// The search: its words, and which of `find::KINDS`.
    Find(String, usize),
    /// The same file several times, shots that look alike, the largest files.
    Copies,
    Similar,
    Largest,
    /// Photos in the Recycle Bin.
    Bin,
    /// The private album, open.
    Private,
}

struct State {
    page: Page,
    scope: Scope,
    /// All photos or an album narrowed to one of `find::KINDS`.
    kind: usize,
    /// Everything there is, newest first, and the ones the grid shows.
    all: Vec<Item>,
    items: Vec<Item>,
    /// How many of them go together under one heading (empty: those of a day do).
    sections: Vec<usize>,
    /// The photos in the Recycle Bin.
    bin: Vec<Item>,
    /// The photos of the private album, while it is open.
    private: Vec<Item>,
    tidy: find::Tidy,
    /// The folders shown as albums, and the albums made of them.
    dirs: Vec<String>,
    albums: Vec<Album>,
    favourites: Vec<String>,
    /// Photos waiting for an album to be picked: moved there (true) or copied.
    sending: Option<(bool, Vec<String>)>,
    /// The large photo with its details.
    details: bool,
    loading: bool,
    /// Why the folders couldn't be read.
    error: Option<String>,
    /// The large photo: index and its pixels (0xRRGGBB), once read.
    big: Option<(usize, usize, usize, Vec<u32>)>,
    /// Folders on the stick to choose from (paths from the top).
    folders: Vec<String>,
    /// Choosing photos (each shows a circle to tick), and those picked, by path.
    picking: bool,
    picked: Vec<String>,
    /// The photo the keyboard is on in the grid, and where a Shift+arrow range starts.
    cursor: Option<usize>,
    anchor: usize,
    /// The album the keyboard is on.
    album_at: Option<usize>,
    /// The first and last photo on screen: their small pictures are read first.
    seen: (usize, usize),
    /// The photo that couldn't be opened.
    failed: Option<String>,
    /// The folder changed while it was being read: read it again.
    again: bool,
    /// Changes since the gallery was last drawn.
    generation: u32,
}

impl State {
    /// All photos, wherever they are.
    fn everything(&self) -> impl DoubleEndedIterator<Item = &Item> {
        self.all.iter().chain(&self.bin).chain(&self.private)
    }

    /// The largest files, the largest first.
    fn items_by_size(&self) -> impl Iterator<Item = &Item> {
        let mut list: Vec<&Item> = self.all.iter().collect();
        list.sort_by_key(|i| core::cmp::Reverse(i.size));
        list.into_iter().take(find::LARGEST)
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    page: Page::Grid,
    scope: Scope::All,
    kind: 0,
    all: Vec::new(),
    items: Vec::new(),
    sections: Vec::new(),
    bin: Vec::new(),
    private: Vec::new(),
    tidy: find::Tidy { copies: Vec::new(), similar: Vec::new(), busy: None, done: false },
    dirs: Vec::new(),
    albums: Vec::new(),
    favourites: Vec::new(),
    sending: None,
    details: false,
    loading: false,
    error: None,
    big: None,
    folders: Vec::new(),
    picking: false,
    picked: Vec::new(),
    cursor: None,
    anchor: 0,
    album_at: None,
    seen: (0, 0),
    failed: None,
    again: false,
    generation: 0,
});
static DRAWN_GENERATION: AtomicU32 = AtomicU32::new(u32::MAX);
use alloc::sync::Arc;
use core::sync::atomic::AtomicU32;

#[path = "gallerybar.rs"]
mod bar;
#[path = "gallerycollage.rs"]
mod collage;
#[path = "galleryfilm.rs"]
mod film;
#[path = "galleryfind.rs"]
mod find;
#[path = "gallerypages.rs"]
mod pages;
#[path = "galleryprivate.rs"]
pub(super) mod private;
pub(super) use pages::draw;
#[path = "galleryshow.rs"]
pub(crate) mod show;
#[path = "gallerystory.rs"]
mod story;

const TW: usize = 160;
const TH: usize = 120;

// Tap codes (beyond the camera's).
const CHANGE_FOLDER: u16 = 101;
const TO_GRID: u16 = 102;
const DELETE: u16 = 103;
const PREV: u16 = 104;
const NEXT: u16 = 105;
const PLAY: u16 = 106;
const ENHANCE: u16 = 107;
/// The large photo itself: a finger swiping across it goes to the next or previous one.
const PHOTO: u16 = 108;

/// Zoom on the open photo (after Android's ScaleGestureDetector and double-tap zoom):
/// two fingers pinch and pan, one finger pans once zoomed in, a double tap zooms to
/// 2.5x or back. `z` 1 = fitted; `cx, cy` the middle of the view, 0..1 of the photo;
/// `s0` screen pixels per photo pixel when fitted (set by the drawing).
pub(super) struct Zoom {
    pub z: f32,
    pub cx: f32,
    pub cy: f32,
    pub s0: f32,
    pub w: f32,
    pub h: f32,
    /// The photo's area on the page (set by the drawing).
    pub area: Option<Rect>,
    /// Where the pinch started: zoom, middle, and the fingers' mean movement then.
    start: Option<(f32, f32, f32, i32, i32)>,
    last: Option<(i32, i32)>,
    pinched: bool,
    tap_at: u64,
}
pub(super) static ZOOM: Mutex<Zoom> =
    Mutex::new(Zoom { z: 1.0, cx: 0.5, cy: 0.5, s0: 1.0, w: 1.0, h: 1.0, area: None, start: None, last: None, pinched: false, tap_at: 0 });
const ZOOM_TOP: f32 = 6.0;

/// The open photo (its pinch takes a second finger wherever it lands).
pub(super) fn pinchable(code: u16) -> bool {
    code == PHOTO && matches!(STATE.lock().page, Page::One(_))
}

fn zoom_reset() {
    let mut z = ZOOM.lock();
    (z.z, z.cx, z.cy, z.start, z.last, z.pinched) = (1.0, 0.5, 0.5, None, None, false);
}

/// Shell `gallery zoom [Z]`: the open photo's zoom (tests).
pub fn zoom_cmd(set: Option<f32>) -> f32 {
    if let Some(v) = set {
        let mut z = ZOOM.lock();
        z.z = v.clamp(1.0, ZOOM_TOP);
        drop(z);
        changed();
    }
    ZOOM.lock().z
}

/// A finger moved on the open photo: pinch / pan. True when it was taken.
fn photo_gesture(d: &mut Desk, x: i32, y: i32) -> bool {
    let fingers = crate::gesture::fingers_down();
    let mut z = ZOOM.lock();
    let scale_px = |z: &Zoom| (z.s0 * z.z).max(0.0001);
    if fingers >= 2 {
        let Some((scale, dx, dy)) = crate::gesture::multi() else { return true };
        let now = (z.z, z.cx, z.cy, dx, dy);
        let (z0, cx0, cy0, dx0, dy0) = *z.start.get_or_insert(now);
        z.z = (z0 * scale).clamp(1.0, ZOOM_TOP);
        let sp = scale_px(&z);
        z.cx = cx0 - (dx - dx0) as f32 / sp / z.w;
        z.cy = cy0 - (dy - dy0) as f32 / sp / z.h;
        z.pinched = true;
        z.last = None;
    } else if z.z > 1.0 {
        if let Some((lx, ly)) = z.last {
            let sp = scale_px(&z);
            z.cx -= (x - lx) as f32 / sp / z.w;
            z.cy -= (y - ly) as f32 / sp / z.h;
        }
        z.last = Some((x, y));
        z.pinched = true;
    } else {
        return false;
    }
    drop(z);
    let _ = d;
    pages::redraw_big();
    true
}
/// Choosing several photos: start, all, stop; what to do with them.
const SELECT: u16 = 109;
const SELECT_ALL: u16 = 110;
const SELECT_NONE: u16 = 111;
const SHOW: u16 = 112;
const DELETE_PICKED: u16 = 113;
/// The tabs: Photos, Albums, Favourites.
const TAB: u16 = 120; // + tab
const DETAILS: u16 = 123;
const FAVOURITE: u16 = 124;
const EDIT: u16 = 125;
const WALL: u16 = 199;
const MOVE: u16 = 126;
const COPY: u16 = 127;
const NEW_ALBUM: u16 = 128;
/// Clean Up's three lists.
const TIDY: u16 = 130; // + 0..3
const SEARCH: u16 = 140;
const PICK_COPIES: u16 = 141;
const RESTORE: u16 = 142;
const PURGE: u16 = 143;
/// The private album: photos back out, deleted for good, another password.
const TAKE_OUT: u16 = 144;
const DESTROY: u16 = 145;
const NEW_PASSWORD: u16 = 146;
/// The finger that held a photo, still down: it picks what it slides over.
const HOLDING: u16 = 149;
const COLLAGE: u16 = 147;
const SAVE: u16 = 148;
/// The collage's next layout, shape, frame, colour; its photos.
const CHANGE: u16 = 150; // + 0..4
const CELL: u16 = 160; // + k
/// A story to play, and to save as a video.
const STORY: u16 = 63_000; // + k
const STORY_FILM: u16 = 64_000; // + k
/// The toolbar: into the private album, the order, the size, stories, the Camera, the menu.
const TO_PRIVATE: u16 = 170;
const ORDER: u16 = 171;
const SIZE: u16 = 172;
const STORIES: u16 = 173;
const CAMERA: u16 = 174;
const MORE: u16 = 175;
const MAKE_GIF: u16 = 176;
const MAKE_VIDEO: u16 = 177;
/// What the photos are narrowed to.
const KIND: u16 = 180; // + 0..7
const ITEM: u16 = 200; // + k
const FOLDER_ROW: u16 = 60_000; // + k (far above any photo's code)
const ALBUM: u16 = 62_000; // + k

/// New albums are folders in here.
const HOME: &str = "Pictures";
/// The favourites' paths, a line each, in the stick's top folder.
const FAVOURITES: &str = "FAVPICS.TXT";
/// Small pictures kept (77 KB each, of a 256 MiB kernel heap).
const THUMBS: usize = 600;
/// Photos larger than this get no small picture.
const THUMB_FILE_MAX: u32 = 24_000_000;

/// A notice from the gallery.
fn say(body: &str) {
    notify("Gallery", body);
}

fn changed() {
    STATE.lock().generation += 1;
}

/// The folder setting from the stick (once).
pub(super) fn load_folder_setting() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        // Someone else is reading it (the Camera or the Gallery just opened): wait for it.
        for _ in 0..250 {
            if FOLDER_KNOWN.load(Ordering::SeqCst) {
                break;
            }
            crate::sched::sleep_ms(20);
        }
        return;
    }
    if !DEMO.load(Ordering::SeqCst) {
        read_folder_setting();
        read_favourites();
        crate::camera::tell_folder();
    }
    FOLDER_KNOWN.store(true, Ordering::SeqCst);
}

/// The folder setting has been read (or there is none).
static FOLDER_KNOWN: AtomicBool = AtomicBool::new(false);

fn read_folder_setting() {
    let Some((disk, start)) = crate::files::stick() else { return };
    let Ok(v) = crate::fat::Volume::open_at(disk, start) else { return };
    if let Ok(Some(data)) = v.read_path("CAMERA.BIN") {
        let t = String::from(String::from_utf8_lossy(&data).trim());
        if !t.is_empty() && t.len() < 200 {
            *crate::camera::FOLDER.lock() = t;
        }
    }
}

/// Until the next start the gallery (and the camera) uses `DEMO_FOLDER`, filled up to `n`
/// made-up photos; 0 goes back to the chosen folder. Nobody's own photos are touched.
pub(super) fn demo(n: usize, series: usize) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    // (PNG writing needs a big stack; the shell waits for it.)
    crate::sched::spawn_sized(512 * 1024, move || {
        load_folder_setting();
        *crate::camera::FOLDER.lock() = String::from(if n > 0 { DEMO_FOLDER } else { "" });
        DEMO.store(n > 0, Ordering::SeqCst);
        STATE.lock().favourites.clear();
        if n == 0 {
            read_folder_setting();
            read_favourites();
        }
        crate::camera::tell_folder();
        keep_demo();
        if let Err(e) = clear_demo() {
            crate::println!("gallery: old demo photos not cleared: {e}");
        }
        let mut shots = 0;
        for k in (0..n).chain(core::iter::repeat_n(n, series)) {
            // A sky over a hill, each photo in its own colours.
            let (w, h) = (320usize, 240usize);
            let base = [0x2F6FB0u32, 0xB0562F, 0x3F8F5A, 0x7A4FB0, 0xA8892C][k % 5];
            // (The shots of the series after them differ by a few points.)
            shots += (k == n) as usize;
            let px = (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w + 2 * shots, i / w);
                    let hill = h * 2 / 3 + (x * (k % 7 + 1) / 4) % 60;
                    let part = if y > hill { 128 } else { 160 + (y * 96 / h) as u32 };
                    [16, 8, 0].iter().fold(0, |v, s| v | (((base >> s) & 0xFF) * part / 256) << s)
                })
                .collect();
            let png = crate::clipboard::png(&crate::clipboard::Picture { w, h, px }, |v| ((v >> 16) as u8, (v >> 8) as u8, v as u8));
            if let Err(e) = crate::camera::save_media("IMG_", "PNG", &png) {
                crate::println!("gallery: no demo photo: {e}");
                break;
            }
        }
        if let Err(e) = demo_days() {
            crate::println!("gallery: no demo dates: {e}");
        }
        crate::println!("gallery: photos from \"{}\"", crate::camera::folder());
        BUSY.store(false, Ordering::SeqCst);
    });
    while BUSY.load(Ordering::SeqCst) {
        crate::sched::sleep_ms(20);
    }
}
const DEMO_FOLDER: &str = "Demo Photos";
/// Only the made-up photos are shown (`demo`); favourites aren't kept.
static DEMO: AtomicBool = AtomicBool::new(false);

/// The desktop keeps what `demo` needs until its next start: this program may end before.
fn keep_demo() {
    let names = MADE.lock().join("\n");
    crate::host::tell(Op::Keep, &[&if DEMO.load(Ordering::SeqCst) { format!("demo\n{names}") } else { String::new() }]);
}

/// The program starts: is it among the made-up photos still?
pub(crate) fn start() {
    let kept = crate::host::text(Op::Kept, &[]).unwrap_or_default();
    if let Some(names) = kept.strip_prefix("demo\n") {
        DEMO.store(true, Ordering::SeqCst);
        *crate::camera::FOLDER.lock() = String::from(DEMO_FOLDER);
        *MADE.lock() = names.lines().filter(|l| !l.is_empty()).map(String::from).collect();
    }
}

/// The shell's `gallery ...`: "demo N SERIES" or "zoom [Z]"; what it says back.
pub(crate) fn shell(t: &str) -> String {
    let mut w = t.split_whitespace();
    match w.next() {
        Some("demo") => {
            let mut n = || w.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            demo(n(), n());
            String::new()
        }
        Some("zoom") => format!("{}", zoom_cmd(w.next().and_then(|v| v.parse().ok()))),
        _ => String::new(),
    }
}

/// The rows of the menus (src/appmenu.rs, and the toolbar's More), for `can`.
#[rustfmt::skip]
pub(super) const COMMANDS: [&str; 20] = [
    "Favourite", "Edit in Draw", "Use as Wallpaper", "Make Collage", "Make GIF", "Make Video", "Move to Album...", "Copy to Album...",
    "Move to Private Album...", "Undo Delete", "Delete", "Select All", "Select None", "Slide Show", "Details", "Search...", "Stories",
    "Clean Up", "Recycle Bin", PRIVATE,
];

/// The private album is open.
pub(super) fn private_page() -> bool {
    STATE.lock().scope == Scope::Private
}

/// Something would be lost if the program ended now, or the private album would lock.
pub(super) fn busy() -> bool {
    private_page() || private::doing().is_some() || ENHANCING.load(Ordering::SeqCst) || matches!(STATE.lock().page, Page::Collage | Page::Film)
}

/// A video plays, or a slide show runs.
pub(super) fn playing() -> bool {
    show::open() || PLAYER.lock().as_ref().is_some_and(|p| p.playing && matches!(p.reel, Reel::Video { .. }))
}

/// The newest eight made-up photos are from today, six from yesterday, the rest from a
/// day in 2025.
fn demo_days() -> Result<(), String> {
    let (disk, start) = crate::files::stick().ok_or("No USB stick.")?;
    let v = crate::fat::Volume::open_at(disk, start)?;
    let Some(dir) = folder_dir(&v, DEMO_FOLDER)? else { return Ok(()) };
    let mut list: Vec<_> = v.list_dir(dir)?.into_iter().filter(|e| is_media(&e.name)).collect();
    list.sort_by_key(|e| core::cmp::Reverse(crate::camera::media_number(&e.name)));
    let today = today();
    let n = list.len();
    for (k, e) in list.iter().enumerate() {
        let date = match k {
            0..8 => fat_date(today),
            8..14 => fat_date(today - 1),
            _ => 45 << 9 | 7 << 5 | 14,
        };
        let minute = (n - k) as u16;
        v.set_date(e, date, (8 + minute / 60) << 11 | (minute % 60) << 5)?;
    }
    Ok(())
}

/// Today as a day number (since 1970), and a day number as FAT writes it.
fn today() -> i64 {
    crate::time::date().map_or(0, |(y, m, d, _)| crate::time::days_from_civil(y as i64, m as i64, d as i64))
}

fn fat_date(day: i64) -> u16 {
    let (y, m, d) = crate::time::civil_from_days(day);
    ((y - 1980).clamp(0, 127) as u16) << 9 | (m as u16) << 5 | d as u16
}

/// Remove the made-up photos of an earlier `demo`, those in the bin too, and the folders they leave empty (only
/// small numbered pictures: nothing a person may have put there).
fn clear_demo() -> Result<(), String> {
    let (disk, start) = crate::files::stick().ok_or("No USB stick.")?;
    let v = crate::fat::Volume::open_at(disk, start)?;
    private::clear_demo(&v)?;
    let small = |name: &str, size: u64| size < 400_000 && name.to_ascii_uppercase().starts_with("IMG_") && name.to_ascii_uppercase().ends_with(".PNG");
    for i in crate::recycle::list(disk, start)?.iter().filter(|i| !i.dir && i.folder.first().is_some_and(|f| f == DEMO_FOLDER) && small(&i.name, i.size)) {
        crate::recycle::purge(disk, start, Some(&i.id))?;
    }
    let Some(top) = v.find_name(v.folder(0), DEMO_FOLDER)?.filter(|e| e.is_dir) else { return Ok(()) };
    let clear = |dir: &crate::fat::DirEntry| -> Result<(), String> {
        for e in v.list_dir(v.folder(dir.first))? {
            if !e.is_dir && (small(&e.name, e.size as u64) || MADE.lock().contains(&e.name)) {
                v.delete_entry(&e)?;
            }
        }
        if v.list_dir(v.folder(dir.first))?.is_empty() { v.delete_entry(dir) } else { Ok(()) }
    };
    for e in v.list_dir(v.folder(top.first))?.iter().filter(|e| e.is_dir) {
        clear(e)?;
    }
    clear(&top)
}

fn save_folder_setting(path: &str) -> Result<(), String> {
    crate::host::ask(Op::SetFolder, &[path]).map(|_| ())
}

/// The directory cluster of `folder` ("A/B") on the stick (None: not there).
fn folder_dir(v: &crate::fat::Volume, folder: &str) -> Result<Option<u32>, String> {
    let mut dir = v.folder(0);
    for part in folder.split('/').filter(|p| !p.is_empty()) {
        dir = match v.find_name(dir, part)? {
            Some(e) if e.is_dir => v.folder(e.first),
            _ => return Ok(None),
        };
    }
    Ok(Some(dir))
}

/// The stick, and the entry of the file at `path`.
fn find(path: &str) -> Result<(crate::fat::Volume, crate::fat::DirEntry), String> {
    let (disk, start) = crate::files::stick().ok_or("No USB stick.")?;
    let v = crate::fat::Volume::open_at(disk, start)?;
    let (folder, name) = split(path);
    let name = name.split('|').next().unwrap_or(name); // (in the bin)
    let gone = || format!("\"{name}\" isn't there any more");
    let dir = folder_dir(&v, folder)?.ok_or_else(gone)?;
    let e = v.find_name(dir, name)?.ok_or_else(gone)?;
    Ok((v, e))
}

/// The Gallery app is in front again: the page stays, new photos come in.
pub(super) fn refresh() {
    reload();
    play_gif();
}

/// Stop a playing video where it is.
pub(super) fn pause() {
    if let Some(p) = PLAYER.lock().as_mut() {
        p.playing = false;
    }
}

/// The folders that are albums: the camera's, those with photos (two levels deep), and
/// the ones made here, empty or not. The stick's top folder counts for its screenshots.
fn album_folders(v: &crate::fat::Volume) -> Result<Vec<String>, String> {
    let demo = DEMO.load(Ordering::SeqCst);
    let mut out = if demo { Vec::new() } else { alloc::vec![String::new()] };
    let mut look = alloc::vec![(String::from(if demo { DEMO_FOLDER } else { "" }), 0)];
    if demo {
        out.push(String::from(DEMO_FOLDER));
    }
    while let Some((folder, depth)) = look.pop() {
        let Some(dir) = folder_dir(v, &folder)? else { continue };
        for e in v.list_dir(dir)? {
            // (Hidden and system folders, and Zarus OS's own.)
            if !e.is_dir || e.attr & 6 != 0 || e.name.starts_with('.') || (folder.is_empty() && !demo && crate::recycle::protected(&[], &e.name)) {
                continue;
            }
            let path = join(&folder, &e.name);
            if out.len() < 500 {
                out.push(path.clone());
            }
            if depth < 1 && !demo {
                look.push((path, depth + 1));
            }
        }
    }
    let camera = crate::camera::folder();
    if !out.contains(&camera) {
        out.push(camera);
    }
    Ok(out)
}

/// Read the folders again (the page stays, on the same photo).
fn reload() {
    {
        let mut s = STATE.lock();
        if s.loading {
            s.again = true;
            return;
        }
        s.loading = true;
        s.error = None;
    }
    changed();
    crate::sched::spawn_sized(512 * 1024, || {
        // (The Gallery may be the first to need it.)
        load_folder_setting();
        let r = (|| -> Result<(Vec<String>, Vec<Item>, Vec<Item>), String> {
            let (disk, start) = crate::files::stick().ok_or("No USB stick.")?;
            let v = crate::fat::Volume::open_at(disk, start)?;
            let home = album_home();
            let camera = crate::camera::folder();
            let (mut dirs, mut out) = (Vec::new(), Vec::new());
            for folder in album_folders(&v)? {
                let Some(dir) = folder_dir(&v, &folder)? else { continue };
                let n = out.len();
                for e in v.list_dir(dir)? {
                    let shot = !folder.is_empty() || e.name.to_ascii_uppercase().starts_with("SHOT");
                    if !e.is_dir && is_media(&e.name) && shot && e.attr & 2 == 0 {
                        out.push(Item { path: join(&folder, &e.name), size: e.size, date: e.date, time: e.time, thumb: None, secs: None, sum: None, look: None });
                    }
                }
                if out.len() > n || folder == camera || split(&folder).0 == home {
                    dirs.push(folder);
                }
            }
            newest_first(&mut out);
            Ok((dirs, out, find::in_bin(disk, start)))
        })();
        let again = {
            let mut s = STATE.lock();
            match r {
                Err(e) => {
                    s.error = Some(e);
                    s.page = Page::Grid;
                    s.all.clear();
                }
                Ok((dirs, mut list, mut bin)) => {
                    // Keep small pictures already read.
                    let old: alloc::collections::BTreeMap<String, Item> = core::mem::take(&mut s.all).into_iter().chain(core::mem::take(&mut s.bin)).map(|i| (i.path.clone(), i)).collect();
                    for i in list.iter_mut().chain(&mut bin) {
                        if let Some(o) = old.get(&i.path).filter(|o| (o.size, o.date, o.time) == (i.size, i.date, i.time)) {
                            i.thumb = o.thumb.clone();
                            i.secs = o.secs;
                            i.sum = o.sum;
                            i.look = o.look;
                        }
                    }
                    s.all = list;
                    s.bin = bin;
                    s.dirs = dirs;
                }
            }
            refilter(&mut s);
            s.loading = false;
            core::mem::take(&mut s.again)
        };
        changed();
        load_big(); // (the photo on show may be read under another number now)
        redraw_now();
        if again {
            reload();
        }
    });
}

/// Newest first; taken in the same moment: by the camera's number, then by name.
fn newest_first(list: &mut [Item]) {
    list.sort_by(|a, b| {
        let key = |i: &Item| (i.date, i.time, crate::camera::media_number(i.name()).unwrap_or(0));
        key(b).cmp(&key(a)).then_with(|| a.path.cmp(&b.path))
    });
}

/// What the grid shows, made again from everything there is. The photo on show, the
/// keyboard's and the picked ones stay the same ones.
fn refilter(s: &mut State) {
    if s.scope != Scope::Private {
        private::forget(s); // (it locks when it is left)
    }
    let path = |s: &State, k: usize| s.items.get(k).map(|i| i.path.clone());
    let cursor = s.cursor.and_then(|k| path(s, k));
    let open = match s.page {
        Page::One(k) => path(s, k).map(|p| (k, p)),
        _ => None,
    };
    let mut sections = Vec::new();
    let mut groups = |list| {
        let (items, sizes) = find::grouped(&s.all, list);
        sections = sizes;
        items
    };
    let kind = |i: &&Item| find::is_kind(i, s.kind, s.favourites.contains(&i.path));
    s.items = match &s.scope {
        Scope::All => s.all.iter().filter(kind).cloned().collect(),
        Scope::Album(a) => s.all.iter().filter(|i| i.album() == a).filter(kind).cloned().collect(),
        Scope::Favourites => s.all.iter().filter(|i| s.favourites.contains(&i.path)).cloned().collect(),
        Scope::Find(words, kind) => {
            let now = today();
            s.all.iter().filter(|i| find::matches(i, words, *kind, s.favourites.contains(&i.path), now)).cloned().collect()
        }
        Scope::Copies => groups(&s.tidy.copies),
        Scope::Similar => groups(&s.tidy.similar),
        Scope::Largest => {
            let list: Vec<Item> = s.items_by_size().cloned().collect();
            sections = alloc::vec![list.len(); 1];
            list
        }
        Scope::Bin => s.bin.clone(),
        Scope::Private => s.private.clone(),
    };
    if by_day(&s.scope) && prefs::GALLERY_OLDEST.load(Ordering::Relaxed) == 1 {
        s.items.reverse();
    }
    sections.retain(|n| *n > 0);
    s.sections = sections;
    let at = |s: &State, p: &str| s.items.iter().position(|i| i.path == p);
    s.cursor = cursor.and_then(|p| at(s, &p));
    s.anchor = s.cursor.unwrap_or(0);
    match (s.page, open) {
        (_, Some((k, p))) => {
            let now = at(s, &p);
            follow_photo(s, k, now);
        }
        (Page::One(_), None) => s.page = Page::Grid,
        _ => {}
    }
    let items = &s.items;
    s.picked.retain(|p| items.iter().any(|i| i.path == *p));
    let camera = crate::camera::folder();
    s.albums = s
        .dirs
        .iter()
        .map(|d| {
            let of = || s.all.iter().filter(|i| i.album() == d);
            Album { path: d.clone(), count: of().count(), cover: of().take(3).map(|i| i.path.clone()).collect() }
        })
        .collect();
    // The camera's first, then by name.
    s.albums.sort_by_key(|a| (a.path != camera, album_name(&a.path).to_lowercase()));
}

/// Photos in the order they were taken (it can be turned around).
fn by_day(scope: &Scope) -> bool {
    !matches!(scope, Scope::Copies | Scope::Similar | Scope::Largest | Scope::Bin)
}

/// The folder new albums are made in.
fn album_home() -> &'static str {
    if DEMO.load(Ordering::SeqCst) { DEMO_FOLDER } else { HOME }
}

/// What an album is called.
fn album_name(path: &str) -> &str {
    if path.is_empty() { "Screenshots" } else { split(path).1 }
}

fn read_favourites() {
    let text = (|| {
        let (disk, start) = crate::files::stick()?;
        crate::fat::Volume::open_at(disk, start).ok()?.read_path(FAVOURITES).ok()?
    })();
    if let Some(t) = text {
        STATE.lock().favourites = String::from_utf8_lossy(&t).lines().filter(|l| !l.is_empty()).map(String::from).collect();
    }
}

fn save_favourites() {
    if DEMO.load(Ordering::SeqCst) {
        return;
    }
    crate::sched::spawn(|| {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock();
        let text = STATE.lock().favourites.join("\n");
        let r = crate::files::stick().ok_or(String::from("No USB stick.")).and_then(|(disk, start)| crate::fat::Volume::open_at(disk, start)?.write_path(FAVOURITES, text.as_bytes()));
        if let Err(e) = r {
            say(&format!("Favourites not saved: {e}"));
        }
    });
}

/// Read the small pictures: those on screen first, then the others, up to `THUMBS`.
/// One thread does it, while the gallery is in front.
fn want_thumbs() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if next_thumb().is_none() || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::sched::spawn_sized(512 * 1024, || {
        loop {
            while let Some((path, size)) = next_thumb().filter(|_| gallery_shown()) {
                let (pic, secs) = if is_video(&path) {
                    video_first_frame(&path).map_or((None, None), |(pic, secs)| (Some(pic), secs))
                } else if size <= THUMB_FILE_MAX {
                    (read_photo(&path), None)
                } else {
                    (None, None)
                };
                // (One that can't be read gets a plain one, so it isn't tried again.)
                let thumb = Arc::new(pic.map_or_else(|| alloc::vec![0x2C2F3A; TW * TH], |(w, h, px)| shrink(&px, w, h, TW, TH)));
                keep_thumb(&path, thumb, secs);
            }
            BUSY.store(false, Ordering::SeqCst);
            if !gallery_shown() || next_thumb().is_none() || BUSY.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    });
}

/// The paths whose small pictures are on screen, or nearly.
fn wanted_thumbs(s: &State) -> Vec<&str> {
    let some = |from: usize, to: usize| s.items.iter().take(to).skip(from).map(|i| i.path.as_str()).collect();
    match s.page {
        Page::Grid => some(s.seen.0, s.seen.1 + 12),
        Page::Collage | Page::Film => Vec::new(),
        Page::One(k) => some(k.saturating_sub(10), k + 11),
        _ => s.albums.iter().flat_map(|a| a.cover.iter().map(|c| c.as_str())).collect(),
    }
}

fn next_thumb() -> Option<(String, u32)> {
    let s = STATE.lock();
    let missing = |i: &&Item| i.thumb.is_none();
    let first = wanted_thumbs(&s).into_iter().find_map(|p| s.everything().find(|i| i.path == p).filter(missing));
    let first = first.or_else(|| {
        let have = s.everything().filter(|i| i.thumb.is_some()).count();
        if have < THUMBS { s.items.iter().find(missing).or_else(|| s.all.iter().find(missing)) } else { None }
    });
    first.map(|i| (i.path.clone(), i.size))
}

fn keep_thumb(path: &str, thumb: Arc<Vec<u32>>, secs: Option<u32>) {
    let mut s = STATE.lock();
    // Full: the last one that isn't on screen goes.
    if s.everything().filter(|i| i.thumb.is_some()).count() >= THUMBS {
        let wanted = wanted_thumbs(&s);
        let out = s.everything().rev().find(|i| i.thumb.is_some() && !wanted.contains(&i.path.as_str())).map(|i| i.path.clone());
        if let Some(out) = out {
            set_thumb(&mut s, &out, None, None);
        }
    }
    set_thumb(&mut s, path, Some(thumb), secs);
    s.generation += 1;
}

fn set_thumb(s: &mut State, path: &str, thumb: Option<Arc<Vec<u32>>>, secs: Option<u32>) {
    let State { all, items, bin, private, .. } = s;
    for i in all.iter_mut().chain(items.iter_mut()).chain(bin.iter_mut()).chain(private.iter_mut()).filter(|i| i.path == path) {
        i.thumb = thumb.clone();
        i.secs = secs.or(i.secs);
    }
}

/// The photo on show was number `k` of the last list and is `now` in the new one (None:
/// gone, so the grid instead).
fn follow_photo(s: &mut State, k: usize, now: Option<usize>) {
    if now == Some(k) {
        return;
    }
    s.page = now.map_or(Page::Grid, Page::One);
    if let (Some(big), Some(n)) = (s.big.as_mut().filter(|b| b.0 == k), now) {
        big.0 = n;
    } else {
        s.big = None;
    }
    // (Drawing takes the player with the state held too, in this order.)
    let mut player = PLAYER.lock();
    match (player.as_mut().filter(|p| p.k == k), now) {
        (Some(p), Some(n)) => p.k = n,
        _ => *player = None,
    }
}

fn is_media(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    up.ends_with(".PNG") || is_video(&up) || is_gif(&up) || up.ends_with(".JPG") || up.ends_with(".JPEG")
}

/// Read the photo at `path`; of a GIF that moves its first picture.
fn read_photo(path: &str) -> Option<(usize, usize, Vec<u32>)> {
    let data = read_media(path, usize::MAX)?;
    if is_gif(path) {
        return crate::gif::first(data);
    }
    if path.to_ascii_uppercase().ends_with(".PNG") { crate::clipboard::read_png(&data) } else { crate::files::jpeg(&data) }
}

/// The file at `path`: the whole of it, or its first `max` bytes.
fn read_media(path: &str, max: usize) -> Option<Vec<u8>> {
    if private::owns(path) {
        return private::read(path, max);
    }
    let (v, e) = find(path).ok()?;
    v.read_file_start(&e.entry(), max).ok()
}

/// The first picture of a video and its length in seconds (reads only the start of the file).
fn video_first_frame(path: &str) -> Option<((usize, usize, Vec<u32>), Option<u32>)> {
    let data = read_media(path, 256 * 1024)?;
    let (_, _, us, frames) = crate::mjpeg::avi_frames(&data)?;
    let &(off, len) = frames.first()?;
    let pic = crate::mjpeg::decode(&data[off..off + len], 1)?;
    // (dwTotalFrames of the header, which stands at a fixed place in our files.)
    let count = u32::from_le_bytes(data.get(48..52)?.try_into().ok()?) as u64;
    let secs = count * us as u64 / 1_000_000;
    Some((pic, (count > 0 && secs < 36_000).then_some(secs as u32)))
}

fn is_video(name: &str) -> bool {
    name.to_ascii_uppercase().ends_with(".AVI")
}

fn is_gif(name: &str) -> bool {
    name.to_ascii_uppercase().ends_with(".GIF")
}

// ---- playing a video or a GIF ----

enum Reel {
    /// The whole file, where each picture is in it, their time, and the next one.
    Video { data: Vec<u8>, frames: Vec<(usize, usize)>, us: u32, pos: usize },
    Gif(crate::gif::Movie),
}

struct Player {
    /// Which item.
    k: usize,
    reel: Reel,
    playing: bool,
    /// Where the picture is on screen (set when the page is drawn).
    rect: Option<Rect>,
}
static PLAYER: Mutex<Option<Player>> = Mutex::new(None);

impl Player {
    /// The next picture (None: it can't be read) and how long it stays, in us. None: that
    /// was the last one, the first comes next. A GIF begins again by itself.
    fn next(&mut self) -> Option<(Option<(usize, usize, Vec<u32>)>, u64)> {
        match &mut self.reel {
            Reel::Video { data, frames, us, pos } => {
                let Some(&(o, l)) = frames.get(*pos) else {
                    *pos = 0;
                    return None;
                };
                *pos += 1;
                Some((crate::mjpeg::decode(&data[o..o + l], 1), *us as u64))
            }
            Reel::Gif(m) => {
                let ms = m.next().or_else(|| {
                    m.rewind();
                    m.next()
                })?;
                Some((Some((m.w, m.h, m.picture().to_vec())), ms as u64 * 1000))
            }
        }
    }
}
/// An Enhance is being worked on.
static ENHANCING: AtomicBool = AtomicBool::new(false);

/// Largest video read for playing (the kernel heap is 256 MiB).
const PLAY_MAX: usize = 120 * 1024 * 1024;

/// Read video `name` for playing. False: it can't be played.
fn load_video(name: &str) -> bool {
    let Some(data) = read_media(name, PLAY_MAX + 1) else {
        say("This video couldn't be read.");
        return false;
    };
    if data.len() > PLAY_MAX {
        say("This video is too long to play here.");
        return false;
    }
    let parts = crate::mjpeg::avi_frames(&data).and_then(|(_, _, us, frames)| {
        let &(o, l) = frames.first()?;
        Some((us, crate::mjpeg::decode(&data[o..o + l], 1)?, frames))
    });
    let Some((us, (w, h, px), frames)) = parts else {
        say("This video couldn't be read.");
        return false;
    };
    // (The state stays held while the player is set, in the order drawing takes them.)
    let mut s = STATE.lock();
    if let Some(k) = open_photo(&s, name) {
        s.big = Some((k, w, h, px));
        let reel = Reel::Video { data, frames, us: us.clamp(10_000, 1_000_000), pos: 0 };
        *PLAYER.lock() = Some(Player { k, reel, playing: false, rect: None });
    }
    true
}

/// Read GIF `name`; one that moves plays at once. False: it can't be shown.
fn load_gif(name: &str) -> bool {
    let Some(mut m) = read_media(name, usize::MAX).and_then(crate::gif::Movie::new) else { return false };
    if m.next().is_none() {
        return false;
    }
    let (w, h, px, moves) = (m.w, m.h, m.picture().to_vec(), m.moves());
    let mut s = STATE.lock();
    let Some(k) = open_photo(&s, name) else { return true };
    s.big = Some((k, w, h, px));
    if moves {
        m.rewind();
        *PLAYER.lock() = Some(Player { k, reel: Reel::Gif(m), playing: false, rect: None });
        drop(s);
        play_gif();
    }
    true
}

/// A GIF on show plays by itself, also when the Gallery comes back to it.
fn play_gif() {
    if PLAYER.lock().as_ref().is_some_and(|p| !p.playing && matches!(p.reel, Reel::Gif(_))) {
        play_pause();
    }
}

/// The number of photo `name` if it is the one on show.
fn open_photo(s: &State, name: &str) -> Option<usize> {
    match s.page {
        Page::One(k) if s.items.get(k).is_some_and(|i| i.path == name) => Some(k),
        _ => None,
    }
}

/// Play or pause what is on show.
fn play_pause() {
    /// Counts the starts, so a loop that was stopped doesn't go on beside the next one.
    static STARTS: AtomicU32 = AtomicU32::new(0);
    let playing = {
        let mut g = PLAYER.lock();
        let Some(p) = g.as_mut() else { return };
        p.playing = !p.playing;
        p.playing
    };
    let start = STARTS.fetch_add(1, Ordering::SeqCst) + 1;
    changed();
    if playing {
        crate::sched::spawn_named_sized("Video", 512 * 1024, move || play_loop(|| STARTS.load(Ordering::SeqCst) == start));
    }
}

fn play_loop(mine: impl Fn() -> bool) {
    let mut due = crate::time::uptime_ms() * 1000;
    loop {
        // (The page is looked at first: drawing holds STATE, then PLAYER.)
        let page = STATE.lock().page;
        let (k, next, rect) = {
            let mut g = PLAYER.lock();
            let Some(p) = g.as_mut() else { return };
            if !mine() || !p.playing {
                return;
            }
            if page != Page::One(p.k) || !gallery_shown() {
                p.playing = false;
                return;
            }
            let next = p.next();
            // (The end of a video: back to the first picture, paused.)
            p.playing = next.is_some();
            (p.k, next, p.rect)
        };
        let Some((pic, us)) = next else { return changed() };
        if let Some((w, h, px)) = pic {
            if let Some(r) = rect {
                put_frame(&px, w, h, r);
            }
            // (Drawn again, or paused, the page shows this one.)
            let mut s = STATE.lock();
            if let Some(big) = s.big.as_mut().filter(|b| b.0 == k) {
                *big = (k, w, h, px);
            }
        }
        due += us;
        let now = crate::time::uptime_ms() * 1000;
        if due > now {
            // (A GIF's picture can stay for minutes: a pause is noticed meanwhile.)
            while mine() && due > crate::time::uptime_ms() * 1000 + 999 {
                crate::sched::sleep_ms(((due - crate::time::uptime_ms() * 1000) / 1000).min(200));
            }
        } else if now - due > 500_000 {
            due = now; // far behind (a slow stretch): don't rush to catch up
        }
    }
}

/// Show a moving picture's next frame at `r`, unless something lies over it.
fn put_frame(px: &[u32], w: usize, h: usize, r: Rect) {
    if gallery_shown() {
        put_small(px, w, h, r);
        framebuffer::with_console(|c| c.show_rect(r.x, r.y, r.w, r.h));
    }
}

/// Stop any video (leaving the page).
fn stop_video() {
    *PLAYER.lock() = None;
}

/// `px` (w x h) scaled to fill tw x th (cropped to keep its shape).
fn shrink(px: &[u32], w: usize, h: usize, tw: usize, th: usize) -> Vec<u32> {
    // Crop to the thumbnail's shape, then sample (averaging 2x2 for less shimmer).
    let (cw, ch) = if w * th > h * tw { (h * tw / th, h) } else { (w, w * th / tw) };
    let (cx, cy) = ((w - cw) / 2, (h - ch) / 2);
    let mut out = Vec::with_capacity(tw * th);
    for y in 0..th {
        for x in 0..tw {
            let sx = cx + x * cw / tw;
            let sy = cy + y * ch / th;
            let p = |dx: usize, dy: usize| px[(sy + dy).min(h - 1) * w + (sx + dx).min(w - 1)];
            let (a, b, c, d) = (p(0, 0), p(1, 0), p(0, 1), p(1, 1));
            let avg = |s: u32| (((a >> s) & 0xFF) + ((b >> s) & 0xFF) + ((c >> s) & 0xFF) + ((d >> s) & 0xFF)) / 4;
            out.push(avg(16) << 16 | avg(8) << 8 | avg(0));
        }
    }
    out
}

/// Folders on the stick (two levels), for choosing.
fn list_folders() -> Vec<String> {
    let mut out = Vec::new();
    let Some((disk, start)) = crate::files::stick() else { return out };
    let Ok(v) = crate::fat::Volume::open_at(disk, start) else { return out };
    let top = v.folder(0);
    let Ok(list) = v.list_dir(top) else { return out };
    for e in list.iter().filter(|e| e.is_dir && !e.name.starts_with('.') && !crate::recycle::protected(&[], &e.name)) {
        out.push(e.name.clone());
        if let Ok(inner) = v.list_dir(v.folder(e.first)) {
            for i in inner.iter().filter(|i| i.is_dir && !i.name.starts_with('.')) {
                out.push(format!("{}/{}", e.name, i.name));
            }
        }
        if out.len() > 40 {
            break;
        }
    }
    out
}

pub(super) fn tick(d: &mut Desk) {
    if !show::open() && STATE.lock().generation != DRAWN_GENERATION.load(Ordering::Relaxed) {
        super::draw(d);
    }
}

/// A finger (or the pointer's button) went down on `code`: held on a photo of the grid
/// without moving, it starts selecting with that photo. A right click does so at once.
pub(super) fn down(d: &mut Desk, code: u16, slot: usize) {
    /// Counts the presses, so an earlier one's timer can tell that it is over.
    static PRESS: AtomicU32 = AtomicU32::new(0);
    let press = PRESS.fetch_add(1, Ordering::SeqCst) + 1;
    if code == PHOTO {
        let mut z = ZOOM.lock();
        z.last = None;
        if crate::gesture::fingers_down() >= 2 {
            z.start = None; // a pinch starts from here
        }
    }
    if !(ITEM..FOLDER_ROW).contains(&code) || STATE.lock().page != Page::Grid {
        return;
    }
    if slot == crate::ui::POINTER_SLOT && crate::ui::RIGHT_CLICK.load(Ordering::SeqCst) {
        return hold(d, code, slot);
    }
    crate::sched::spawn(move || {
        crate::sched::sleep_ms(crate::gesture::LONG_PRESS_MS.saturating_sub(super::held_ms(slot, crate::time::uptime_ms())));
        let mut g = DESK.lock();
        let Some(d) = g.as_mut() else { return };
        // (Lifted, or scrolling the photos: then something else is pressed, or nothing.)
        let still = d.pressed[slot] == Some(Target::Cam(code)) && LIFTS_WAITING.load(Ordering::SeqCst) == 0 && !crate::kernel::info::now(crate::kernel::info::LIFTING);
        if still && PRESS.load(Ordering::SeqCst) == press && gallery_shown() && d.panel.is_none() {
            hold(d, code, slot);
        }
    });
}

/// `hold`, if `code` is a photo of the grid. False: it isn't, and nothing happened.
pub(super) fn hold_at(d: &mut Desk, code: u16, slot: usize) -> bool {
    let photo = (ITEM..FOLDER_ROW).contains(&code) && STATE.lock().page == Page::Grid;
    if photo {
        hold(d, code, slot);
    }
    photo
}

/// The photo with `code` was held: it is selected, and the lift does nothing more.
fn hold(d: &mut Desk, code: u16, slot: usize) {
    let k = (code - ITEM) as usize;
    {
        let mut s = STATE.lock();
        let Some(path) = s.items.get(k).filter(|_| s.page == Page::Grid).map(|i| i.path.clone()) else { return };
        *BEFORE.lock() = s.picked.clone();
        if !s.picked.contains(&path) {
            s.picked.push(path);
        }
        s.picking = true;
        s.anchor = k;
    }
    scrolllist::let_go(slot);
    d.pressed[slot] = Some(Target::Cam(HOLDING));
    changed();
    super::draw(d);
}

/// What was picked before the photo was held.
static BEFORE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The finger that held a photo slides on: every photo from there to the one under it is
/// picked too (and no more when it goes back).
pub(super) fn moved(d: &mut Desk, code: u16, x: i32, y: i32) {
    // (The page read first: a guard in the condition would be held through the call.)
    let one = matches!(STATE.lock().page, Page::One(_));
    if code == PHOTO && one && photo_gesture(d, x, y) {
        return;
    }
    if code != HOLDING {
        return;
    }
    let under = d.app_hits.iter().find_map(|(r, t)| match t {
        Target::Cam(c) if (ITEM..FOLDER_ROW).contains(c) && r.contains(x, y) => Some((c - ITEM) as usize),
        _ => None,
    });
    let Some(k) = under else { return };
    {
        let mut s = STATE.lock();
        if s.page != Page::Grid || !s.picking {
            return;
        }
        let (a, b) = (s.anchor.min(k), s.anchor.max(k));
        let mut picked = BEFORE.lock().clone();
        for i in s.items.iter().take(b + 1).skip(a) {
            if !picked.contains(&i.path) {
                picked.push(i.path.clone());
            }
        }
        if picked.len() == s.picked.len() {
            return;
        }
        s.picked = picked;
    }
    changed();
    super::draw(d);
}

/// A tap on `code`.
pub(super) fn up(d: &mut Desk, code: u16) {
    let n = STATE.lock().items.len();
    match code {
        TO_GRID => back(),
        DETAILS => {
            let mut s = STATE.lock();
            s.details = !s.details;
        }
        c if (TAB..TAB + 3).contains(&c) => go_tab(c - TAB),
        FAVOURITE | EDIT | WALL | MOVE | COPY => {
            let label = match code {
                FAVOURITE => "Favourite",
                EDIT => "Edit in Draw",
                WALL => "Use as Wallpaper",
                MOVE => "Move to Album...",
                _ => "Copy to Album...",
            };
            act(label);
        }
        SEARCH => act("Search..."),
        COLLAGE if STATE.lock().picking => act("Make Collage"),
        COLLAGE => {
            STATE.lock().picking = true;
            crate::sched::spawn(|| say(&format!("Pick {} to {} photos, then tap Collage.", collage::MIN, collage::MAX)));
        }
        STORIES => act("Stories"),
        TO_PRIVATE => act("Move to Private Album..."),
        ORDER => {
            prefs::set(&prefs::GALLERY_OLDEST, 1 - prefs::GALLERY_OLDEST.load(Ordering::Relaxed).min(1));
            refilter(&mut STATE.lock());
            scrolllist::reset(scrolllist::GALLERY);
        }
        SIZE => {
            prefs::set(&prefs::GALLERY_SIZE, (prefs::GALLERY_SIZE.load(Ordering::Relaxed) + 1) % 3);
            scrolllist::reset(scrolllist::GALLERY);
        }
        CAMERA => {
            crate::host::tell(Op::Camera, &[]);
            return;
        }
        MORE => {
            bar::open_more(d);
            return;
        }
        MAKE_GIF => act("Make GIF"),
        MAKE_VIDEO => act("Make Video"),
        SAVE => save(),
        c if (CHANGE..CHANGE + 4).contains(&c) => {
            let film = STATE.lock().page == Page::Film;
            (if film { film::next } else { collage::next })(c - CHANGE);
        }
        c if (CELL..CELL + collage::MAX as u16).contains(&c) => collage::tap((c - CELL) as usize),
        c if c >= STORY_FILM => film::start_story((c - STORY_FILM) as usize),
        c if c >= STORY => {
            story::play((c - STORY) as usize);
            return;
        }
        PICK_COPIES => find::pick_copies(&mut STATE.lock()),
        c if (TIDY..TIDY + 3).contains(&c) => open_tidy((c - TIDY) as usize),
        c if (KIND..KIND + find::KINDS.len() as u16).contains(&c) => {
            let mut s = STATE.lock();
            let k = (c - KIND) as usize;
            if let Scope::Find(_, kind) = &mut s.scope {
                *kind = k;
            } else {
                s.kind = k;
            }
            // (Picked photos stay picked if they still show.)
            refilter(&mut s);
            scrolllist::reset(scrolllist::GALLERY);
        }
        RESTORE => find::from_bin(chosen(), true),
        PURGE => {
            let paths = chosen();
            let title = if let [one] = paths.as_slice() { format!("Delete \"{}\" for good?", shown_name(one)) } else { format!("Delete these {} items for good?", paths.len()) };
            ask_in(d, &title, "This can't be undone.", "Delete", move || find::from_bin(paths, false));
            return;
        }
        TAKE_OUT => private::remove(chosen(), true),
        DESTROY => {
            let paths = chosen();
            let title = if let [one] = paths.as_slice() { format!("Delete \"{}\" for good?", shown_name(one)) } else { format!("Delete these {} items for good?", paths.len()) };
            ask_in(d, &title, "They don't go to the Recycle Bin. This can't be undone.", "Delete", move || private::remove(paths, false));
            return;
        }
        NEW_PASSWORD => private::new_password(),
        NEW_ALBUM => crate::desktop::settings::text_sheet(crate::desktop::settings::TextPurpose::Album, "", ""),
        c if c >= ALBUM => open_album((c - ALBUM) as usize),
        SELECT => STATE.lock().picking = true,
        SELECT_ALL => pick_all(),
        SELECT_NONE => pick_none(),
        SHOW => {
            start_show();
            return;
        }
        DELETE_PICKED => {
            let names = STATE.lock().picked.clone();
            let title = if names.len() == 1 { String::from("Delete this item?") } else { format!("Delete these {} items?", names.len()) };
            ask_in(d, &title, "They go to the Recycle Bin.", "Delete", move || to_bin(names));
            return;
        }
        ENHANCE => {
            let Page::One(k) = STATE.lock().page else { return };
            let Some(name) = STATE.lock().items.get(k).map(|i| i.path.clone()) else { return };
            if ENHANCING.swap(true, Ordering::SeqCst) {
                return;
            }
            changed();
            crate::sched::spawn_sized(512 * 1024, move || {
                let r = read_photo(&name).ok_or(String::from("The photo couldn't be read.")).and_then(|(w, h, mut px)| {
                    crate::enhance::enhance(&mut px, w, h);
                    let png = crate::clipboard::png(&crate::clipboard::Picture { w, h, px }, |v| ((v >> 16) as u8, (v >> 8) as u8, v as u8));
                    crate::camera::save_media("IMG_", "PNG", &png)
                });
                ENHANCING.store(false, Ordering::SeqCst);
                match r {
                    Ok(new) => {
                        say(&format!("Enhanced copy of {} saved as {new}", split(&name).1));
                        show_new(&new);
                    }
                    Err(e) => say(&format!("Not enhanced: {e}")),
                }
                changed();
            });
            return;
        }
        CHANGE_FOLDER => {
            STATE.lock().page = Page::Folders;
            crate::sched::spawn(|| {
                let f = list_folders();
                STATE.lock().folders = f;
                changed();
            });
        }
        PHOTO | PLAY => {
            let Some(st) = crate::gesture::last_stroke() else { return };
            let Page::One(k) = STATE.lock().page else { return };
            if code == PHOTO {
                let mut z = ZOOM.lock();
                if z.pinched {
                    // The fingers of a pinch or pan lift: no swipe, no tap.
                    if crate::gesture::fingers_down() == 0 {
                        (z.pinched, z.start, z.last) = (false, None, None);
                        drop(z);
                        changed(); // the whole page again (arrows, strip)
                    }
                    return;
                }
                let slop = crate::gesture::touch_slop();
                if st.dx.abs() <= slop && st.dy.abs() <= slop {
                    // A double tap zooms in to 2.5x, or back out.
                    let now = crate::time::uptime_ms();
                    if now.saturating_sub(z.tap_at) < crate::gesture::DOUBLE_TAP_TIMEOUT_MS {
                        z.tap_at = 0;
                        if z.z > 1.0 {
                            z.z = 1.0;
                        } else {
                            (z.z, z.cx, z.cy) = (2.5, 0.5, 0.5);
                        }
                        drop(z);
                        changed();
                        return;
                    }
                    z.tap_at = now;
                }
                if z.z > 1.0 {
                    return; // zoomed in: a slide pans, it doesn't change photo
                }
            }
            // A swipe across the photo, as in Photos on an iPad: right = previous.
            if st.dx.abs() > d.bar as i32 * 2 && st.dx.abs() > st.dy.abs() * 2 {
                let k2 = if st.dx > 0 { k.saturating_sub(1) } else { (k + 1).min(n.saturating_sub(1)) };
                if k2 != k {
                    crate::println!("gallery: swipe {} -> photo {k2}", st.dx);
                    show_one(k2);
                }
            } else if code == PLAY {
                play_pause();
                return;
            }
        }
        PREV | NEXT => {
            let k = match STATE.lock().page {
                Page::One(k) => k,
                _ => return,
            };
            let k = if code == PREV { k.saturating_sub(1) } else { (k + 1).min(n.saturating_sub(1)) };
            show_one(k);
        }
        DELETE => {
            let Page::One(k) = STATE.lock().page else { return };
            let Some(name) = STATE.lock().items.get(k).map(|i| i.path.clone()) else { return };
            ask_in(d, if is_video(&name) { "Delete this video?" } else { "Delete this photo?" }, &format!("\"{}\" goes to the Recycle Bin.", split(&name).1), "Delete", move || to_bin(alloc::vec![name]));
            return;
        }
        c if (ITEM..FOLDER_ROW).contains(&c) => {
            let k = (c - ITEM) as usize;
            let mods = crate::xhci::MODS_HELD.load(Ordering::Relaxed);
            if k >= n {
            } else if mods & crate::xhci::MOD_SHIFT != 0 {
                let mut s = STATE.lock();
                pick_range(&mut s, k);
            } else if STATE.lock().picking || mods & crate::xhci::MOD_CTRL != 0 {
                toggle(&mut STATE.lock(), k);
            } else {
                show_one(k);
            }
        }
        c if (FOLDER_ROW..ALBUM).contains(&c) => {
            STATE.lock().page = Page::Albums;
            let k = (c - FOLDER_ROW) as usize;
            let mut rows = STATE.lock().folders.clone();
            if !rows.iter().any(|r| r == crate::camera::DEFAULT_FOLDER) {
                rows.insert(0, String::from(crate::camera::DEFAULT_FOLDER));
            }
            if let Some(f) = rows.get(k).cloned() {
                *crate::camera::FOLDER.lock() = f.clone();
                crate::sched::spawn(move || {
                    match save_folder_setting(&f) {
                        Ok(()) => say(&format!("Photos and videos now go to \"{f}\"")),
                        Err(e) => say(&format!("Folder not saved: {e}")),
                    }
                    reload();
                });
            }
        }
        _ => {}
    }
    changed();
}

/// Save the collage, GIF or video being made.
fn save() {
    let film = STATE.lock().page == Page::Film;
    if film { film::save() } else { collage::save() }
}

/// Files made of made-up photos (`demo`): they go when those go.
static MADE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Save something made of photos beside the camera's.
fn save_made(prefix: &str, ext: &str, parts: &[&[u8]]) -> Result<String, String> {
    let name = crate::camera::save_media_parts(prefix, ext, parts)?;
    if DEMO.load(Ordering::SeqCst) {
        MADE.lock().push(name.clone());
        keep_demo();
    }
    Ok(name)
}

/// A photo was just made and saved with the camera's as `name`: show it large.
fn show_new(name: &str) {
    let path = join(&crate::camera::folder(), name);
    let (date, time) = crate::fat::now_fat();
    let at = {
        let mut s = STATE.lock();
        s.all.insert(0, Item { path: path.clone(), size: 0, date, time, thumb: None, secs: None, sum: None, look: None });
        refilter(&mut s);
        if !s.items.iter().any(|i| i.path == path) {
            s.scope = Scope::All;
            s.kind = 0;
            refilter(&mut s);
        }
        s.items.iter().position(|i| i.path == path)
    };
    if let Some(k) = at.filter(|_| gallery_shown()) {
        show_one(k);
    }
    reload();
}

/// Show photo k large (read in the background).
fn show_one(k: usize) {
    zoom_reset();
    {
        let mut s = STATE.lock();
        s.page = Page::One(k);
        s.big = None;
        s.failed = None;
    }
    stop_video();
    changed();
    load_big();
}

/// Read the photo on show until it is there. One thread does it: going through many
/// photos quickly reads only those it gets to.
fn load_big() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    fn wanted() -> Option<String> {
        let s = STATE.lock();
        let Page::One(k) = s.page else { return None };
        let name = &s.items.get(k)?.path;
        (s.big.is_none() && s.failed.as_ref() != Some(name)).then(|| name.clone())
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::sched::spawn_sized(512 * 1024, || {
        loop {
            while let Some(name) = wanted() {
                let ok = if is_video(&name) {
                    load_video(&name)
                } else if is_gif(&name) {
                    load_gif(&name)
                } else {
                    match read_photo(&name) {
                        Some((w, h, px)) => {
                            let mut s = STATE.lock();
                            if let Some(k) = open_photo(&s, &name) {
                                s.big = Some((k, w, h, px));
                            }
                            true
                        }
                        None => false,
                    }
                };
                if !ok {
                    STATE.lock().failed = Some(name);
                }
                changed();
                redraw_now();
            }
            BUSY.store(false, Ordering::SeqCst);
            // (Asked for another one just before that?)
            if wanted().is_none() || BUSY.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    });
}

/// Draw what changed without waiting for the next tick (for callers holding nothing).
fn redraw_now() {
    let mut g = DESK.lock();
    if let Some(d) = g.as_mut() {
        if gallery_shown() {
            tick(d);
        }
    }
}

// ---- picking photos ----

fn toggle(s: &mut State, k: usize) {
    let Some(name) = s.items.get(k).map(|i| i.path.clone()) else { return };
    match s.picked.iter().position(|p| *p == name) {
        Some(at) => {
            s.picked.swap_remove(at);
        }
        None => s.picked.push(name),
    }
    s.picking = true;
    s.anchor = k;
}

/// Pick everything from the anchor to `k` (Shift with a click or an arrow).
fn pick_range(s: &mut State, k: usize) {
    let last = s.items.len().saturating_sub(1);
    let (a, b) = (s.anchor.min(last), k.min(last));
    s.picked = s.items.iter().take(a.max(b) + 1).skip(a.min(b)).map(|i| i.path.clone()).collect();
    s.picking = true;
}

fn pick_all() {
    let mut s = STATE.lock();
    s.picked = s.items.iter().map(|i| i.path.clone()).collect();
    s.picking = !s.picked.is_empty();
}

fn pick_none() {
    let mut s = STATE.lock();
    s.picked.clear();
    s.picking = false;
}

// ---- the keyboard ----

/// A key without a shortcut of its own. True: used. (Called on the keyboard's thread, so
/// the work is done on another.)
pub(crate) fn key(key: crate::xhci::Key) -> bool {
    use crate::xhci::Key;
    match key {
        Key::Left | Key::Right | Key::Up | Key::Down => {}
        Key::Enter | Key::Escape | Key::Backspace | Key::Char(' ') => {}
        _ => return false,
    }
    let shift = crate::xhci::MODS_HELD.load(Ordering::Relaxed) & crate::xhci::MOD_SHIFT != 0;
    crate::sched::spawn(move || {
        let page = STATE.lock().page;
        match page {
            Page::Grid => grid_key(key, shift),
            Page::One(k) => one_key(key, k),
            Page::Albums => albums_key(key),
            Page::Collage | Page::Film if key == Key::Enter => save(),
            _ if key == Key::Escape => back(),
            _ => return,
        }
        changed();
        redraw_now();
    });
    true
}

/// Keys in the grid: arrows go from photo to photo (Shift picks what they pass), Space
/// picks, Enter opens, Backspace deletes (keyboards without Delete), Esc unpicks.
fn grid_key(key: crate::xhci::Key, shift: bool) {
    use crate::xhci::Key;
    match key {
        Key::Escape => {
            let picking = STATE.lock().picking;
            return if picking { pick_none() } else { back() };
        }
        Key::Backspace => return act("Delete"),
        _ => {}
    }
    let mut s = STATE.lock();
    let Some(last) = s.items.len().checked_sub(1) else { return };
    let Some(k) = s.cursor else {
        // The first press only shows where the keyboard is.
        let k = pages::first_on_screen().min(last);
        s.cursor = Some(k);
        s.anchor = k;
        return;
    };
    let to = match key {
        Key::Enter => {
            drop(s);
            return show_one(k);
        }
        Key::Char(_) => return toggle(&mut s, k),
        Key::Left => k.saturating_sub(1),
        Key::Right => (k + 1).min(last),
        Key::Up => pages::next_row(k, false).min(last),
        _ => pages::next_row(k, true).min(last),
    };
    s.cursor = Some(to);
    if shift {
        pick_range(&mut s, to);
    } else {
        s.anchor = to;
    }
    drop(s);
    pages::reveal(to);
}

/// Keys among the albums.
fn albums_key(key: crate::xhci::Key) {
    use crate::xhci::Key;
    let (cols, _) = scrolllist::at(scrolllist::ALBUMS);
    let mut s = STATE.lock();
    let last = s.albums.len() + tools(&s).len();
    let Some(last) = last.checked_sub(1) else { return };
    let to = match (s.album_at, key) {
        (_, Key::Escape) => {
            drop(s);
            return back();
        }
        (Some(k), Key::Enter) => {
            drop(s);
            return open_album(k);
        }
        (_, Key::Enter | Key::Backspace | Key::Char(_)) => return,
        (None, _) => 0,
        (Some(k), Key::Left) => k.saturating_sub(1),
        (Some(k), Key::Right) => (k + 1).min(last),
        (Some(k), Key::Up) => k.checked_sub(cols).unwrap_or(k),
        // (From the row above a short last row: its last album.)
        (Some(k), _) if k / cols < last / cols => (k + cols).min(last),
        (Some(k), _) => k,
    };
    s.album_at = Some(to);
    drop(s);
    scrolllist::reveal_entry(scrolllist::ALBUMS, to);
}

/// Keys on one large photo: Right and Down the next, Left and Up the one before.
fn one_key(key: crate::xhci::Key, k: usize) {
    use crate::xhci::Key;
    let n = STATE.lock().items.len();
    match key {
        Key::Right | Key::Down if k + 1 < n => show_one(k + 1),
        Key::Left | Key::Up if k > 0 => show_one(k - 1),
        Key::Enter | Key::Char(_) => play_pause(),
        Key::Backspace => act("Delete"),
        Key::Escape => {
            back();
            let at = {
                let mut s = STATE.lock();
                s.cursor = s.items.len().checked_sub(1).map(|l| k.min(l));
                s.anchor = k;
                s.cursor
            };
            if let Some(k) = at {
                pages::reveal(k);
            }
        }
        _ => {}
    }
}

// ---- going about ----

/// One step back: from a photo to the grid, from an album to the albums.
fn back() {
    stop_video();
    let mut s = STATE.lock();
    s.big = None;
    s.sending = None;
    match s.page {
        Page::One(_) => {
            s.page = Page::Grid;
            s.cursor = None;
            refilter(&mut s); // (a photo that is no favourite any more goes now)
        }
        Page::Grid if s.kind != 0 && matches!(s.scope, Scope::All | Scope::Album(_)) => {
            s.kind = 0;
            refilter(&mut s);
        }
        Page::Grid if s.scope == Scope::All => {}
        Page::Grid if matches!(s.scope, Scope::Favourites | Scope::Find(..)) => set_scope(&mut s, Scope::All),
        Page::Grid if matches!(s.scope, Scope::Copies | Scope::Similar | Scope::Largest) => {
            set_scope(&mut s, Scope::All);
            s.page = Page::Clean;
            drop(s);
            find::look_through();
        }
        Page::Grid => {
            set_scope(&mut s, Scope::All);
            s.page = Page::Albums;
        }
        Page::Folders | Page::Clean | Page::Stories => s.page = Page::Albums,
        Page::Collage => s.page = Page::Grid, // (the photos stay picked)
        Page::Film => s.page = film::leave(),
        Page::Albums => s.page = Page::Grid,
    }
}

fn set_scope(s: &mut State, scope: Scope) {
    s.page = Page::Grid;
    s.scope = scope;
    s.kind = 0;
    s.cursor = None;
    s.picking = false;
    s.picked.clear();
    refilter(s);
    scrolllist::reset(scrolllist::GALLERY);
}

/// Tab 0 Photos, 1 Albums, 2 Favourites.
fn go_tab(k: u16) {
    stop_video();
    let mut s = STATE.lock();
    s.big = None;
    s.sending = None;
    set_scope(&mut s, if k == 2 { Scope::Favourites } else { Scope::All });
    if k == 1 {
        s.page = Page::Albums;
        s.album_at = None;
    }
}

/// Album `k` was picked: it opens, or takes the photos waiting for one.
fn open_album(k: usize) {
    let mut s = STATE.lock();
    let Some(path) = s.albums.get(k).map(|a| a.path.clone()) else {
        let Some(tool) = tools(&s).get(k - s.albums.len()) else { return };
        if *tool == PRIVATE {
            let paths = s.sending.take().map_or(Vec::new(), |(_, paths)| paths);
            drop(s);
            return private::open(paths);
        }
        drop(s);
        return act(tool);
    };
    match s.sending.take() {
        Some((moving, paths)) => {
            drop(s);
            send(moving, paths, path);
        }
        None => set_scope(&mut s, Scope::Album(path)),
    }
}

/// What stands behind the albums. (Photos can be moved into the private album; a copy in
/// there would leave the photo for all to see.)
fn tools(s: &State) -> &'static [&'static str] {
    match s.sending {
        None => &["Stories", "Clean Up", "Recycle Bin", PRIVATE],
        Some((true, _)) => &[PRIVATE],
        Some((false, _)) => &[],
    }
}
const PRIVATE: &str = "Private Album";

/// One of Clean Up's lists: copies, similar shots, the largest files.
fn open_tidy(k: usize) {
    let scope = [Scope::Copies, Scope::Similar, Scope::Largest][k.min(2)].clone();
    set_scope(&mut STATE.lock(), scope);
}

/// The search sheet's words.
pub(super) fn search(words: String) {
    stop_video();
    let mut s = STATE.lock();
    s.big = None;
    s.sending = None;
    let kind = if let Scope::Find(_, kind) = s.scope { kind } else { 0 };
    set_scope(&mut s, Scope::Find(words, kind));
    drop(s);
    changed();
}

/// The New Album sheet's name: make it, and put the waiting photos in.
pub(super) fn new_album(name: String) {
    if !crate::fat::dirs_valid_name(&name) {
        return say(&format!("\"{name}\" can't be a name (no \\ / : * ? \" < > |)"));
    }
    crate::sched::spawn(move || {
        let path = join(album_home(), &name);
        let r = (|| -> Result<(), String> {
            let (disk, start) = crate::files::stick().ok_or("No USB stick.")?;
            let v = crate::fat::Volume::open_at(disk, start)?;
            let home = match folder_dir(&v, album_home())? {
                Some(d) => d,
                None => v.folder(v.create_dir_in(v.folder(0), album_home())?.first),
            };
            if v.find_name(home, &name)?.is_some() {
                return Err(format!("There is an album \"{name}\" already"));
            }
            v.create_dir_in(home, &name).map(|_| ())
        })();
        if let Err(e) = r {
            return say(&e);
        }
        let waiting = STATE.lock().sending.take();
        match waiting {
            Some((moving, paths)) => send(moving, paths, path),
            None => reload(),
        }
    });
}

/// Move or copy photos to album `to`. The page they were picked on comes back.
fn send(moving: bool, paths: Vec<String>, to: String) {
    {
        let mut s = STATE.lock();
        s.page = Page::Grid;
        s.picking = false;
        s.picked.clear();
    }
    crate::sched::spawn(move || {
        let r = (|| -> Result<Vec<(String, String)>, (Vec<(String, String)>, String)> {
            let mut done = Vec::new();
            for p in paths.iter().filter(|p| !moving || split(p).0 != to) {
                match send_one(moving, p, &to) {
                    Ok(new) => done.push((p.clone(), new)),
                    Err(e) => return Err((done, e)),
                }
            }
            Ok(done)
        })();
        let (done, error) = match r {
            Ok(d) => (d, None),
            Err((d, e)) => (d, Some(e)),
        };
        if moving && !done.is_empty() {
            // Their hearts and small pictures go with them.
            let mut s = STATE.lock();
            for (old, new) in &done {
                for f in s.favourites.iter_mut().filter(|f| *f == old) {
                    f.clone_from(new);
                }
                for i in s.all.iter_mut().filter(|i| i.path == *old) {
                    i.path.clone_from(new);
                }
            }
            refilter(&mut s);
            drop(s);
            save_favourites();
        }
        reload();
        crate::files::refresh_here();
        crate::desktop::files_changed();
        redraw_now();
        let n = done.len();
        say(&match error {
            Some(e) => e,
            None if n == 0 => format!("Already in \"{}\"", album_name(&to)),
            None => format!("{n} item{} {} \"{}\"", if n == 1 { "" } else { "s" }, if moving { "moved to" } else { "copied to" }, album_name(&to)),
        });
    });
}

/// Move or copy one file to folder `to`; returns its new path. It keeps its date.
fn send_one(moving: bool, path: &str, to: &str) -> Result<String, String> {
    let (v, e) = find(path)?;
    let dir = folder_dir(&v, to)?.ok_or_else(|| format!("The album \"{}\" isn't there any more", album_name(to)))?;
    let name = crate::files::copy_name(&v, dir, split(path).1)?;
    if moving {
        v.rename_entry(&e, dir, &name)?;
    } else {
        // (It is read whole; Files has the same limit in mind for its own.)
        if e.size as usize > PLAY_MAX {
            return Err(format!("\"{}\" is too large to copy here", split(path).1));
        }
        let data = v.read_file(&e.entry())?;
        let new = v.create_file_in(dir, &name)?;
        if let Err(why) = v.replace(&new.entry(), &data, |_| {}) {
            if let Ok(Some(half)) = v.find_name(dir, &name) {
                let _ = v.delete_entry(&half);
            }
            return Err(why);
        }
        if let Some(new) = v.find_name(dir, &name)? {
            v.set_date(&new, e.date, e.time)?;
        }
    }
    Ok(join(to, &name))
}

/// The photos a command is about: the open one; else the picked ones; else the one the
/// keyboard is on.
fn chosen() -> Vec<String> {
    let s = STATE.lock();
    let one = |k: usize| s.items.get(k).map(|i| i.path.clone()).into_iter().collect();
    match s.page {
        Page::One(k) => one(k),
        Page::Grid if !s.picked.is_empty() => s.picked.clone(),
        Page::Grid => s.cursor.map(one).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Of those the photos.
fn still_ones() -> Vec<String> {
    chosen().into_iter().filter(|p| !is_video(p)).collect()
}

/// A command of the menus, or its shortcut (the desktop isn't held).
pub(crate) fn command(label: &str) {
    act(label);
    changed();
    redraw_now();
}

/// Do `label` (the caller draws; the desktop may be held).
fn act(label: &str) {
    if !can(label) {
        return;
    }
    match label {
        "Delete" => to_bin(chosen()),
        "Favourite" => {
            let paths = chosen();
            let mut s = STATE.lock();
            // All of them already: none any more.
            if paths.iter().all(|p| s.favourites.contains(p)) {
                s.favourites.retain(|f| !paths.contains(f));
            } else {
                for p in paths {
                    if !s.favourites.contains(&p) {
                        s.favourites.push(p);
                    }
                }
            }
            if s.page == Page::Grid {
                s.picking = false;
                s.picked.clear();
                refilter(&mut s);
            }
            drop(s);
            save_favourites();
        }
        "Move to Album..." | "Copy to Album..." => {
            let paths = chosen();
            stop_video();
            let mut s = STATE.lock();
            s.sending = Some((label.starts_with("Move"), paths));
            s.big = None;
            s.page = Page::Albums;
            s.album_at = None;
        }
        "Use as Wallpaper" => {
            let Some(path) = chosen().pop() else { return };
            crate::host::tell(Op::Wallpaper, &[&path]);
        }
        "Edit in Draw" => {
            let Some(path) = chosen().pop() else { return };
            if let Err(e) = crate::host::ask(Op::Draw, &[&path]) {
                say(&e);
            }
        }
        "Search..." => {
            let words = if let Scope::Find(words, _) = &STATE.lock().scope { words.clone() } else { String::new() };
            crate::desktop::settings::text_sheet(crate::desktop::settings::TextPurpose::Photos, "", &words);
        }
        "Make Collage" => collage::start(still_ones()),
        "Make GIF" => film::start(film::Kind::Gif, still_ones()),
        "Make Video" => film::start(film::Kind::Video, still_ones()),
        "Stories" => {
            stop_video();
            let mut s = STATE.lock();
            s.big = None;
            s.sending = None;
            set_scope(&mut s, Scope::All);
            s.page = Page::Stories;
            scrolllist::reset(scrolllist::ALBUMS);
        }
        "Clean Up" | "Recycle Bin" => {
            stop_video();
            let mut s = STATE.lock();
            s.big = None;
            s.sending = None;
            let clean = label == "Clean Up";
            set_scope(&mut s, if clean { Scope::All } else { Scope::Bin });
            if clean {
                s.page = Page::Clean;
                drop(s);
                find::look_through();
            }
        }
        PRIVATE => private::open(Vec::new()),
        "Move to Private Album..." => private::open(chosen()),
        "Details" => {
            let mut s = STATE.lock();
            s.details = !s.details;
        }
        "Undo Delete" => {
            crate::sched::spawn(|| {
                let r = crate::recycle::undo();
                reload();
                say(&r.unwrap_or_else(|e| e));
            });
        }
        "Select All" => pick_all(),
        "Select None" => pick_none(),
        "Slide Show" => start_show(),
        _ => {}
    }
}

/// Can `label` of the menus be used now?
pub(super) fn can(label: &str) -> bool {
    if crate::desktop::settings::text_sheet_open() {
        return false;
    }
    let s = STATE.lock();
    let grid = s.page == Page::Grid;
    let one = match s.page {
        Page::One(k) => s.items.get(k),
        Page::Grid if s.picked.len() == 1 => s.items.iter().find(|i| i.path == s.picked[0]),
        Page::Grid if s.picked.is_empty() => s.cursor.and_then(|k| s.items.get(k)),
        _ => None,
    };
    // (Those have buttons of their own.)
    let apart = matches!(s.scope, Scope::Bin | Scope::Private);
    match label {
        "Delete" | "Favourite" | "Move to Album..." | "Copy to Album..." | "Move to Private Album..." | "Make Collage" | "Make GIF" | "Make Video" | "Edit in Draw" | "Use as Wallpaper" if apart => false,
        "Delete" | "Favourite" | "Move to Album..." | "Copy to Album..." | "Move to Private Album..." => one.is_some() || (grid && !s.picked.is_empty()),
        "Make Collage" | "Make GIF" | "Make Video" => grid && s.picked.len() >= collage::MIN.max(film::MIN),
        "Edit in Draw" | "Use as Wallpaper" => one.is_some_and(|i| !is_video(&i.path)),
        PRIVATE => s.scope != Scope::Private,
        "Details" => matches!(s.page, Page::One(_)),
        "Select All" => grid && !s.items.is_empty(),
        "Select None" => grid && s.picking,
        "Slide Show" => !matches!(s.page, Page::Folders | Page::Clean | Page::Collage | Page::Film) && s.sending.is_none() && s.items.iter().any(|i| !is_video(&i.path)),
        _ => true,
    }
}

/// Move `names` to the Recycle Bin. After the photo on show comes the one behind it.
fn to_bin(names: Vec<String>) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if names.is_empty() || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::sched::spawn(move || {
        let r = crate::files::stick().ok_or(String::from("No USB stick.")).and_then(|(disk, start)| {
            let list: Vec<(Vec<String>, String)> = names
                .iter()
                .map(|p| {
                    let (folder, name) = split(p);
                    (folder.split('/').filter(|f| !f.is_empty()).map(String::from).collect(), String::from(name))
                })
                .collect();
            crate::recycle::delete_list(disk, start, &list)
        });
        if r.is_ok() {
            for n in &names {
                crate::camsmart::deleted(split(n).1);
            }
            let next = {
                let mut s = STATE.lock();
                let gone = |i: &Item| names.contains(&i.path);
                let open = match s.page {
                    Page::One(k) => s.items.get(k).map(|i| (k, i.path.clone())),
                    _ => None,
                };
                let before = |s: &State, k: usize| k - s.items.iter().take(k).filter(|i| gone(i)).count();
                let cursor = s.cursor.map(|k| before(&s, k));
                let at = open.filter(|(_, p)| names.contains(p)).map(|(k, _)| before(&s, k));
                s.all.retain(|i| !gone(i));
                if at.is_some() {
                    s.page = Page::Grid;
                    s.big = None;
                }
                refilter(&mut s);
                s.picking &= !s.picked.is_empty();
                let last = s.items.len().checked_sub(1);
                s.cursor = cursor.and_then(|k| last.map(|l| k.min(l)));
                s.anchor = s.cursor.unwrap_or(0);
                at.and_then(|k| last.map(|l| k.min(l)))
            };
            if let Some(k) = next {
                show_one(k);
            } else if STATE.lock().page == Page::Grid {
                stop_video();
            }
        }
        BUSY.store(false, Ordering::SeqCst);
        reload();
        redraw_now();
        say(&match (r, names.as_slice()) {
            (Err(e), _) => e,
            (Ok(()), [one]) => format!("\"{}\" moved to the Recycle Bin", split(one).1),
            (Ok(()), many) => format!("{} items moved to the Recycle Bin", many.len()),
        });
    });
}

// ---- the slide show ----

/// The picked photos, or all of them, from the one on show (or the keyboard's) on.
fn start_show() {
    pause();
    let (names, first) = {
        let s = STATE.lock();
        let all = s.picked.is_empty();
        let from = match s.page {
            Page::One(k) => k,
            _ => s.cursor.unwrap_or(0),
        };
        let list: Vec<(usize, String)> =
            s.items.iter().enumerate().filter(|(_, i)| !is_video(&i.path) && (all || s.picked.contains(&i.path))).map(|(k, i)| (k, i.path.clone())).collect();
        let first = list.iter().position(|(k, _)| *k >= from).unwrap_or(0);
        (list.into_iter().map(|(_, n)| n).collect::<Vec<_>>(), first)
    };
    if names.is_empty() {
        return say("A slide show needs photos: videos aren't part of it.");
    }
    show::start(names, first);
}

/// The slide show ended on photo `name`: a large photo follows it.
fn after_show(name: &str) {
    let k = {
        let s = STATE.lock();
        match s.page {
            Page::One(k) => s.items.iter().position(|i| i.path == name).filter(|n| *n != k),
            _ => None,
        }
    };
    if let Some(k) = k {
        show_one(k);
    }
    play_gif();
    changed();
    redraw_now();
}

/// For `uistate`, as JSON (photo names are the camera's plain ones).
pub(super) fn state() -> String {
    let s = STATE.lock();
    let quoted = |n: Option<&str>| n.map_or(String::from("null"), |n| format!("\"{}\"", n.replace(['"', '\\'], "_")));
    let name = |k: Option<usize>| quoted(k.and_then(|k| s.items.get(k)).map(|i| if s.scope == Scope::Private { "(private)" } else { i.name() }));
    let open = match s.page {
        Page::One(k) => Some(k),
        _ => None,
    };
    let page = match (s.page, &s.scope) {
        (Page::Folders, _) => "folders",
        (Page::Clean, _) => "clean",
        (Page::Stories, _) => "stories",
        (Page::Collage, _) => "collage",
        (Page::Film, _) => "film",
        (Page::Albums, _) if s.sending.is_some() => "send",
        (Page::Albums, _) => "albums",
        (_, Scope::All) => "photos",
        (_, Scope::Favourites) => "favourites",
        (_, Scope::Album(a)) => album_name(a),
        (_, Scope::Find(..)) => "search",
        (_, Scope::Copies) => "copies",
        (_, Scope::Similar) => "similar",
        (_, Scope::Largest) => "largest",
        (_, Scope::Bin) => "bin",
        (_, Scope::Private) => "private",
    };
    let show = show::shown();
    format!(
        "{{\"page\":{},\"albums\":{},\"favourites\":{},\"items\":{},\"groups\":{},\"cleaned\":{},\"selected\":{},\"at\":{},\"open\":{},\"loaded\":{},\"stories\":{},\"collage\":{},\"film\":{},\"playing\":{},\"slideshow\":{}}}",
        quoted(Some(page)),
        s.albums.len(),
        s.favourites.len(),
        s.items.len(),
        s.sections.len(),
        s.tidy.done && s.tidy.busy.is_none(),
        s.picked.len(),
        name(s.cursor),
        name(open),
        s.big.is_some(),
        story::list(&s.all).len(),
        collage::ready(),
        film::ready(),
        PLAYER.lock().as_ref().is_some_and(|p| p.playing),
        quoted(show.as_deref().map(|p| if private::owns(p) { "(private)" } else { shown_name(p) }))
    )
}

/// What the icon `code` does (tips.rs).
pub(super) fn tip(code: u16) -> Option<&'static str> {
    Some(match code {
        DETAILS => "Details",
        PREV => "Previous",
        NEXT => "Next",
        DELETE | DELETE_PICKED => "Delete",
        PURGE | DESTROY => "Delete for good",
        RESTORE => "Restore",
        ENHANCE => "Enhance",
        SELECT => "Select",
        SELECT_ALL => "Select all",
        SHOW => "Slide show",
        FAVOURITE => "Favourite",
        EDIT => "Edit in Draw",
        WALL => "Use as Wallpaper",
        MOVE => "Move to an album",
        COPY => "Copy to an album",
        NEW_ALBUM => "New album",
        PICK_COPIES => "Select copies",
        TO_PRIVATE => "Move to the private album",
        TAKE_OUT => "Move out of the private album",
        NEW_PASSWORD => "Change the password",
        ORDER => "Newest or oldest first",
        SIZE => "Size of the pictures",
        COLLAGE => "Collage",
        MAKE_GIF => "Animated GIF",
        MAKE_VIDEO => "Highlight video",
        c if c >= STORY_FILM => "Save as a video",
        STORIES => "Stories",
        CAMERA => "Camera",
        MORE => "More",
        _ => return None,
    })
}
