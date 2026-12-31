//! Finding and tidying in the gallery: the search, copies of the same picture, similar
//! shots, the largest files, and what the Recycle Bin holds.

use super::*;

// ---- the search ----

/// The kinds the photos (all, an album's, or what a search found) can be narrowed to.
pub(super) const KINDS: [&str; 7] = ["All", "Photos", "Videos", "Favourites", "Screenshots", "Edited", "Camera"];

fn screenshot(i: &Item) -> bool {
    let name = i.name().to_ascii_uppercase();
    i.album().is_empty() || (name.starts_with("SHOT") && name[4..].starts_with(|c: char| c.is_ascii_digit())) || name.starts_with("SCREENSHOT")
}

pub(super) fn is_kind(i: &Item, kind: usize, favourite: bool) -> bool {
    match kind {
        1 => !is_video(&i.path) && !screenshot(i),
        2 => is_video(&i.path),
        3 => favourite,
        4 => screenshot(i),
        // (What Draw saves of a photo.)
        5 => i.name().to_ascii_lowercase().contains(" edited"),
        6 => i.album() == crate::camera::folder(),
        _ => true,
    }
}

/// Is `i` what `query` asks for? Every word has to fit something: the name, the album, the
/// date (july, 2025, 14, sunday, today) or the kind (video, screenshot, favourite).
pub(super) fn matches(i: &Item, query: &str, kind: usize, favourite: bool, today: i64) -> bool {
    if !is_kind(i, kind, favourite) {
        return false;
    }
    let (name, album) = (i.name().to_lowercase(), album_name(i.album()).to_lowercase());
    let day = day_number(i.date);
    query.to_lowercase().split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).all(|w| {
        name.contains(w) || album.contains(w) || kind_word(i, w, favourite) || day.is_some_and(|n| date_word(n, w, today))
    })
}

fn kind_word(i: &Item, w: &str, favourite: bool) -> bool {
    match w {
        "photo" | "photos" | "picture" | "pictures" => is_kind(i, 1, favourite),
        "video" | "videos" | "film" | "films" => is_kind(i, 2, favourite),
        "screenshot" | "screenshots" => is_kind(i, 4, favourite),
        "edited" => is_kind(i, 5, favourite),
        "favourite" | "favourites" | "favorite" | "favorites" => favourite,
        _ => false,
    }
}

fn date_word(n: i64, w: &str, today: i64) -> bool {
    let (y, m, d) = crate::time::civil_from_days(n);
    if let Ok(v) = w.parse::<i64>() {
        return if w.len() == 4 { v == y as i64 } else { v == d as i64 };
    }
    // (Three letters are enough: "jul", "sun".)
    let starts = |name: &str| w.len() >= 3 && name.to_ascii_lowercase().starts_with(w);
    match w {
        "today" => n == today,
        "yesterday" => n == today - 1,
        // (Day 0, 1970-01-01, was a Thursday.)
        _ => starts(crate::time::MONTHS[(m as usize - 1).min(11)]) || starts(crate::time::DAYS[(n + 4).rem_euclid(7) as usize]),
    }
}

/// A FAT date as a day number since 1970 (None: it has none).
pub(super) fn day_number(date: u16) -> Option<i64> {
    let (m, d) = ((date >> 5 & 15) as i64, (date & 31) as i64);
    (date != 0 && (1..=12).contains(&m) && d > 0).then(|| crate::time::days_from_civil(1980 + (date >> 9) as i64, m, d))
}

// ---- copies and similar shots ----

/// Similar shots were taken one after another, no more than this many minutes apart.
const SERIES_MINUTES: i64 = 5;
/// Files listed as the largest.
pub(super) const LARGEST: usize = 60;

/// What a photo looks like, roughly: where it gets darker from left to right on a grid of
/// 8 x 8, and the mean colour of its four quarters.
#[derive(Clone, Copy)]
pub(super) struct Look {
    edges: u64,
    colours: [u8; 12],
    /// It can't be read, or is one plain colour: like nothing.
    plain: bool,
}

impl Look {
    const PLAIN: Look = Look { edges: 0, colours: [0; 12], plain: true };

    /// Of a small picture (TW x TH).
    pub(super) fn of(px: &[u32]) -> Look {
        if px.len() != TW * TH || px.iter().all(|p| *p == px[0]) {
            return Look::PLAIN;
        }
        // The mean of a part, one colour or (3) the lightness.
        let mean = |x0: usize, x1: usize, y0: usize, y1: usize, c: usize| {
            let mut sum = 0u32;
            for y in y0..y1 {
                for p in &px[y * TW + x0..y * TW + x1] {
                    let (r, g, b) = (p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF);
                    sum += [r, g, b, (r * 3 + g * 6 + b) / 10][c];
                }
            }
            sum / ((x1 - x0) * (y1 - y0)) as u32
        };
        let mut edges = 0;
        for row in 0..8 {
            let line: [u32; 9] = core::array::from_fn(|k| mean(k * TW / 9, (k + 1) * TW / 9, row * TH / 8, (row + 1) * TH / 8, 3));
            for k in 0..8 {
                // (A little darker is noise.)
                edges = edges << 1 | (line[k] > line[k + 1] + 2) as u64;
            }
        }
        let colours = core::array::from_fn(|k| {
            let (x, y) = (k / 3 % 2 * TW / 2, k / 6 * TH / 2);
            mean(x, x + TW / 2, y, y + TH / 2, k % 3) as u8
        });
        Look { edges, colours, plain: false }
    }

    pub(super) fn like(&self, other: &Look) -> bool {
        !self.plain
            && !other.plain
            && (self.edges ^ other.edges).count_ones() <= 12
            && self.colours.iter().zip(&other.colours).all(|(a, b)| a.abs_diff(*b) <= 28)
    }
}

/// What Clean Up found (paths), and how far it is with looking.
pub(super) struct Tidy {
    pub(super) copies: Vec<Vec<String>>,
    pub(super) similar: Vec<Vec<String>>,
    /// Looked at, of how many. None: nothing is being looked at.
    pub(super) busy: Option<(usize, usize)>,
    /// It has looked through everything once.
    pub(super) done: bool,
}

/// Clean Up is on screen: its page, or what it found.
fn cleaning() -> bool {
    gallery_shown() && {
        let s = STATE.lock();
        s.page == Page::Clean || matches!(s.scope, Scope::Copies | Scope::Similar)
    }
}

/// Minutes since 1970 (None: no date).
fn minutes(i: &Item) -> Option<i64> {
    day_number(i.date).map(|n| n * 1440 + (i.time >> 11) as i64 * 60 + (i.time >> 5 & 63) as i64)
}

/// Taken right after one another?
fn close(a: &Item, b: &Item) -> bool {
    matches!((minutes(a), minutes(b)), (Some(a), Some(b)) if (a - b).abs() <= SERIES_MINUTES)
}

/// What still has to be read: files with another one of the same size (are they the same?),
/// and photos taken right before or after another one (do they look alike?).
fn unread(all: &[Item]) -> Vec<(String, bool)> {
    let mut sizes = alloc::collections::BTreeMap::new();
    for i in all {
        *sizes.entry(i.size).or_insert(0) += 1;
    }
    let mut out: Vec<(String, bool)> =
        all.iter().filter(|i| i.sum.is_none() && i.size > 0 && i.size as usize <= PLAY_MAX && sizes[&i.size] > 1).map(|i| (i.path.clone(), true)).collect();
    let photos: Vec<&Item> = all.iter().filter(|i| !is_video(&i.path) && i.size <= THUMB_FILE_MAX).collect();
    for (k, i) in photos.iter().enumerate() {
        let near = |n: Option<&&Item>| n.is_some_and(|n| close(i, n));
        if i.look.is_none() && (near(photos.get(k + 1)) || near(k.checked_sub(1).and_then(|k| photos.get(k)))) {
            out.push((i.path.clone(), false));
        }
    }
    out
}

/// Look for copies and similar shots in the background, for as long as Clean Up is on
/// screen. What was read is remembered until Zarus OS restarts.
pub(super) fn look_through() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::sched::spawn_sized(512 * 1024, || {
        let mut done = 0;
        while cleaning() {
            let next = {
                let mut s = STATE.lock();
                let list = unread(&s.all);
                s.tidy.busy = (!list.is_empty()).then(|| (done, done + list.len()));
                list.into_iter().next()
            };
            let Some((path, whole)) = next else {
                finish();
                break;
            };
            if done % 8 == 0 {
                changed();
            }
            if whole {
                // (Not readable: a sum of its own, so it is no copy of anything.)
                let sum = read_media(&path, PLAY_MAX).map(|data| crate::crypto::sha256(&data)).unwrap_or_else(|| crate::crypto::sha256(path.as_bytes()));
                each(&path, |i| i.sum = Some(sum));
            } else {
                let thumb = STATE.lock().all.iter().find(|i| i.path == path).and_then(|i| i.thumb.clone());
                let look = match thumb {
                    Some(t) => Look::of(&t),
                    None => read_photo(&path).map_or(Look::PLAIN, |(w, h, px)| Look::of(&shrink(&px, w, h, TW, TH))),
                };
                each(&path, |i| i.look = Some(look));
            }
            done += 1;
        }
        STATE.lock().tidy.busy = None;
        BUSY.store(false, Ordering::SeqCst);
        changed();
        redraw_now();
        // (Opened again, or a new photo, just before that?)
        if cleaning() && !unread(&STATE.lock().all).is_empty() {
            look_through();
        }
    });
}

fn each(path: &str, f: impl Fn(&mut Item)) {
    STATE.lock().all.iter_mut().filter(|i| i.path == path).for_each(f);
}

/// Everything is read: put the same and the similar ones together.
fn finish() {
    let mut s = STATE.lock();
    let mut same: alloc::collections::BTreeMap<(u32, [u8; 32]), Vec<&Item>> = alloc::collections::BTreeMap::new();
    for i in &s.all {
        if let Some(sum) = i.sum {
            same.entry((i.size, sum)).or_default().push(i);
        }
    }
    let mut copies: Vec<(u32, Vec<String>)> = same
        .into_values()
        .filter(|g| g.len() > 1)
        .map(|mut g| {
            // The one to keep comes first: a favourite, else the oldest.
            g.sort_by_key(|i| (!s.favourites.contains(&i.path), i.date, i.time, i.path.len()));
            (g[0].size, g.iter().map(|i| i.path.clone()).collect())
        })
        .collect();
    copies.sort_by_key(|(size, g)| core::cmp::Reverse(*size as u64 * (g.len() as u64 - 1)));
    let copies: Vec<Vec<String>> = copies.into_iter().map(|c| c.1).collect();

    // Copies are dealt with there: only the first of them counts among the similar ones.
    let extra: alloc::collections::BTreeSet<&String> = copies.iter().flat_map(|g| &g[1..]).collect();
    let mut similar: Vec<Vec<&Item>> = Vec::new();
    for i in s.all.iter().filter(|i| i.look.is_some() && !extra.contains(&i.path)) {
        let last = similar.last_mut().filter(|g| g.last().is_some_and(|l| close(l, i) && matches!((l.look, i.look), (Some(a), Some(b)) if a.like(&b))));
        match last {
            Some(g) => g.push(i),
            None => similar.push(alloc::vec![i]),
        }
    }
    let similar = similar.into_iter().filter(|g| g.len() > 1).map(|g| g.iter().map(|i| i.path.clone()).collect()).collect();
    s.tidy = Tidy { copies, similar, busy: None, done: true };
    refilter(&mut s);
}

/// The groups of `list` that are still there, two or more each, as the grid shows them:
/// the photos, and how many are in each group.
pub(super) fn grouped(all: &[Item], list: &[Vec<String>]) -> (Vec<Item>, Vec<usize>) {
    let by: alloc::collections::BTreeMap<&str, &Item> = all.iter().map(|i| (i.path.as_str(), i)).collect();
    let (mut items, mut sizes) = (Vec::new(), Vec::new());
    for g in list {
        let there: Vec<Item> = g.iter().filter_map(|p| by.get(p.as_str()).map(|i| (*i).clone())).collect();
        if there.len() > 1 {
            sizes.push(there.len());
            items.extend(there);
        }
    }
    (items, sizes)
}

/// Bytes of all but the first of each group.
pub(super) fn extra_bytes(all: &[Item], list: &[Vec<String>]) -> (usize, u64) {
    let (items, sizes) = grouped(all, list);
    let (mut at, mut n, mut bytes) = (0, 0, 0);
    for size in sizes {
        n += size - 1;
        bytes += items[at + 1..at + size].iter().map(|i| i.size as u64).sum::<u64>();
        at += size;
    }
    (n, bytes)
}

/// Pick the extra copies: all but the first of each group.
pub(super) fn pick_copies(s: &mut State) {
    let mut at = 0;
    let mut picked = Vec::new();
    for size in &s.sections {
        picked.extend(s.items[at + 1..at + size].iter().map(|i| i.path.clone()));
        at += size;
    }
    s.picking = !picked.is_empty();
    s.picked = picked;
}

// ---- the Recycle Bin ----

/// The photos and videos in the Recycle Bin, newest there first. Their paths are
/// "bin folder/B0001|IMG_0001.PNG": what the file is called now, and was.
pub(super) fn in_bin(disk: usize, start: u64) -> Vec<Item> {
    let demo = DEMO.load(Ordering::SeqCst);
    let list = crate::recycle::list(disk, start).unwrap_or_default();
    list.into_iter()
        .filter(|i| !i.dir && is_media(&i.name) && (!demo || i.folder.first().is_some_and(|f| f == DEMO_FOLDER)))
        .map(|i| {
            let path = format!("{}/{}|{}", crate::recycle::BIN, i.id, i.name);
            Item { path, size: i.size.min(u32::MAX as u64) as u32, date: i.date, time: i.time, thumb: None, secs: None, sum: None, look: None }
        })
        .collect()
}

/// Bring items of the bin back, or delete them for good. `finally` runs after it.
pub(super) fn from_bin(paths: Vec<String>, back: bool) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if paths.is_empty() || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::sched::spawn(move || {
        let mut done: Vec<&String> = Vec::new();
        let r = crate::files::stick().ok_or(String::from("No USB stick.")).and_then(|(disk, start)| {
            for p in &paths {
                let id = split(p).1.split('|').next().unwrap_or("");
                if back {
                    crate::recycle::restore(disk, start, id)?;
                } else {
                    crate::recycle::purge(disk, start, Some(id))?;
                }
                done.push(p);
            }
            Ok(())
        });
        {
            let mut s = STATE.lock();
            s.bin.retain(|i| !done.contains(&&i.path));
            if matches!(s.page, Page::One(_)) && s.scope == Scope::Bin {
                s.page = Page::Grid;
                s.big = None;
            }
            refilter(&mut s);
            s.picking &= !s.picked.is_empty();
        }
        BUSY.store(false, Ordering::SeqCst);
        stop_video();
        reload();
        crate::files::refresh_here();
        crate::desktop::files_changed();
        redraw_now();
        let n = done.len();
        say(&match r {
            Err(e) => e,
            Ok(()) => format!("{n} item{} {}", if n == 1 { "" } else { "s" }, if back { "restored" } else { "deleted for good" }),
        });
    });
}
