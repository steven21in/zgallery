//! Making a collage of two to nine photos: layouts, a frame around the photos and its
//! colour, and which photo goes where. It is saved as a new photo; the others stay.

use super::*;

/// Fewest and most photos of a collage.
pub(super) const MIN: usize = 2;
pub(super) const MAX: usize = 9;
/// The saved picture's longer side.
const SIDE: usize = 2400;
/// Its shapes (width to height), the frame's widths (of 1000 of its longer side) and colours.
const SHAPES: [(usize, usize, &str); 4] = [(4, 3, "4:3"), (1, 1, "1:1"), (16, 9, "16:9"), (3, 4, "3:4")];
const FRAMES: [(usize, &str); 3] = [(8, "Thin"), (20, "Wide"), (0, "None")];
const COLOURS: [(u32, &str); 4] = [(0xFFFFFF, "White"), (0x101218, "Black"), (0xF1E6D2, "Cream"), (0x31476B, "Blue")];
/// Lengths in a layout are in these parts of the whole.
const PARTS: usize = 1200;

pub(super) type Picture = (usize, usize, Vec<u32>);

pub(super) struct Collage {
    paths: Vec<String>,
    /// The photos, small enough to keep all of them; filled in one by one.
    photos: Vec<Option<Arc<Picture>>>,
    layout: usize,
    shape: usize,
    frame: usize,
    colour: usize,
    /// The photo to change places with the next one tapped.
    held: Option<usize>,
    saving: bool,
}

pub(super) static NOW: Mutex<Option<Collage>> = Mutex::new(None);

/// Rows with so many photos each.
const ROWS: [&[&[usize]]; MAX + 1] =
    [&[], &[], &[&[2], &[1, 1]], &[&[1, 2], &[3]], &[&[2, 2], &[1, 3]], &[&[2, 3], &[1, 2, 2]], &[&[3, 3], &[2, 2, 2], &[1, 2, 3]], &[&[2, 3, 2], &[3, 4]], &[&[3, 2, 3], &[4, 4]], &[&[3, 3, 3], &[2, 3, 4]]];

/// The ways to lay out `n` photos: (x, y, width, height) of each, in `PARTS`.
fn layouts(n: usize) -> Vec<Vec<[usize; 4]>> {
    let mut out: Vec<Vec<[usize; 4]>> = ROWS[n.min(MAX)]
        .iter()
        .map(|rows| {
            let h = PARTS / rows.len();
            rows.iter().enumerate().flat_map(|(r, &m)| (0..m).map(move |k| [k * PARTS / m, r * h, PARTS / m, h])).collect()
        })
        .collect();
    // One large at the left, the others in one or two columns beside it.
    if n >= 3 {
        let rest = n - 1;
        let cols = if rest > 4 { 2 } else { 1 };
        let big = if cols == 2 { PARTS / 2 } else { PARTS * 2 / 3 };
        let side = (PARTS - big) / cols;
        let mut l = alloc::vec![[0, 0, big, PARTS]];
        for c in 0..cols {
            let m = if c == 0 { rest.div_ceil(cols) } else { rest / cols };
            l.extend((0..m).map(|k| [big + c * side, k * PARTS / m, side, PARTS / m]));
        }
        out.push(l);
    }
    // The first way turned on its side.
    if let Some(turned) = out.first().filter(|_| n > 2).map(|l| l.iter().map(|&[x, y, w, h]| [y, x, h, w]).collect::<Vec<_>>())
        && !out.contains(&turned)
    {
        out.push(turned);
    }
    out
}

/// Start one with the photos at `paths`; they are read in the background.
pub(super) fn start(paths: Vec<String>) {
    let n = paths.len();
    if !(MIN..=MAX).contains(&n) {
        return say(&format!("A collage takes {MIN} to {MAX} photos: {n} picked"));
    }
    stop_video();
    *NOW.lock() = Some(Collage { photos: alloc::vec![None; n], paths: paths.clone(), layout: 0, shape: 0, frame: 0, colour: 0, held: None, saving: false });
    let mut s = STATE.lock();
    s.big = None;
    s.page = Page::Collage;
    drop(s);
    crate::sched::spawn_sized(512 * 1024, move || {
        let side = if n <= 4 { 1600 } else { 1100 };
        for p in &paths {
            let photo = read_photo(p).filter(|(w, h, px)| *w > 0 && *h > 0 && px.len() >= w * h).map(|(w, h, px)| {
                let long = w.max(h);
                let (dw, dh) = if long > side { ((w * side / long).max(1), (h * side / long).max(1)) } else { (w, h) };
                (dw, dh, crate::photos::resize(px, w, h, dw, dh))
            });
            let mut g = NOW.lock();
            // (Another one begun meanwhile, or given up?)
            let Some(c) = g.as_mut() else { return };
            let Some(k) = c.paths.iter().position(|q| q == p).filter(|_| c.paths.len() == n) else { return };
            c.photos[k] = Some(Arc::new(photo.unwrap_or((1, 1, alloc::vec![0x2C2F3A]))));
            drop(g);
            changed();
        }
        redraw_now();
    });
}

/// The width and height of a collage of that shape whose longer side is `side`.
fn size(shape: usize, side: usize) -> (usize, usize) {
    let (w, h, _) = SHAPES[shape];
    let long = w.max(h);
    (side * w / long, side * h / long)
}

/// Where each photo is in a picture of `w` x `h`, its frame `gap` wide.
fn cells(c: &Collage, w: usize, h: usize) -> Vec<Rect> {
    let gap = w.max(h) * FRAMES[c.frame].0 / 1000;
    let ways = layouts(c.paths.len());
    let (iw, ih) = (w - gap, h - gap);
    ways[c.layout % ways.len()]
        .iter()
        .map(|&[x, y, cw, ch]| {
            let (x0, y0) = (gap + x * iw / PARTS, gap + y * ih / PARTS);
            let (x1, y1) = ((x + cw) * iw / PARTS, (y + ch) * ih / PARTS);
            Rect { x: x0, y: y0, w: x1.saturating_sub(x0).max(1), h: y1.saturating_sub(y0).max(1) }
        })
        .collect()
}

/// The collage as a picture of `w` x `h`; photos still being read are grey.
pub(super) fn paint(photos: &[Option<Arc<Picture>>], cells: &[Rect], colour: u32, w: usize, h: usize) -> Vec<u32> {
    let mut out = alloc::vec![colour; w * h];
    for (r, photo) in cells.iter().zip(photos) {
        let Some(p) = photo else {
            (r.y..r.y + r.h).for_each(|y| out[y * w + r.x..y * w + r.x + r.w].fill(0x50545F));
            continue;
        };
        // As small as fills the cell; what is too much is cut off at both sides. Of faces
        // more is above than below the middle, so less goes at the top.
        let (pw, ph, px) = &**p;
        let (dw, dh) = if pw * r.h > ph * r.w { (r.h * pw / ph, r.h) } else { (r.w, r.w * ph / pw) };
        let (dw, dh) = (dw.max(r.w), dh.max(r.h));
        let big = crate::photos::resize(px.clone(), *pw, *ph, dw, dh);
        let (cx, cy) = ((dw - r.w) / 2, (dh - r.h) / 3);
        for y in 0..r.h {
            let from = (cy + y) * dw + cx;
            let to = (r.y + y) * w + r.x;
            out[to..to + r.w].copy_from_slice(&big[from..from + r.w]);
        }
    }
    out
}

/// A tap on photo `k` of it: the first is held, the second changes places with it.
pub(super) fn tap(k: usize) {
    if let Some(c) = NOW.lock().as_mut().filter(|c| k < c.photos.len()) {
        match c.held.take() {
            None => c.held = Some(k),
            Some(j) => {
                c.paths.swap(j, k);
                c.photos.swap(j, k);
            }
        }
    }
}

/// The next layout (0), shape (1), frame (2) or colour (3).
pub(super) fn next(what: u16) {
    if let Some(c) = NOW.lock().as_mut() {
        c.held = None;
        match what {
            0 => c.layout = (c.layout + 1) % layouts(c.paths.len()).len(),
            1 => c.shape = (c.shape + 1) % SHAPES.len(),
            2 => c.frame = (c.frame + 1) % FRAMES.len(),
            _ => c.colour = (c.colour + 1) % COLOURS.len(),
        }
    }
}

/// Make the large picture and save it with the camera's photos.
pub(super) fn save() {
    let job = {
        let mut g = NOW.lock();
        let Some(c) = g.as_mut().filter(|c| !c.saving && c.photos.iter().all(|p| p.is_some())) else { return };
        c.saving = true;
        let (w, h) = size(c.shape, SIDE);
        (c.photos.clone(), cells(c, w, h), COLOURS[c.colour].0, w, h)
    };
    crate::sched::spawn_sized(512 * 1024, move || {
        let (photos, cells, colour, w, h) = job;
        let px = paint(&photos, &cells, colour, w, h);
        drop(photos);
        let png = crate::clipboard::png(&crate::clipboard::Picture { w, h, px }, |v| ((v >> 16) as u8, (v >> 8) as u8, v as u8));
        match save_made("IMG_", "PNG", &[&png]) {
            Ok(name) => {
                *NOW.lock() = None;
                pick_none();
                say(&format!("Collage saved as {name}"));
                show_new(&name);
            }
            Err(e) => {
                if let Some(c) = NOW.lock().as_mut() {
                    c.saving = false;
                }
                say(&format!("Collage not saved: {e}"));
            }
        }
        changed();
        redraw_now();
    });
}

/// For `uistate`: how many of its photos have been read.
pub(super) fn ready() -> usize {
    NOW.lock().as_ref().map_or(0, |c| c.photos.iter().filter(|p| p.is_some()).count())
}

/// What the page shows, in `area`.
pub(super) struct View {
    pub at: Rect,
    pub px: Vec<u32>,
    pub cells: Vec<Rect>,
    pub held: Option<usize>,
    /// The names of shape, frame and colour, and which layout of how many.
    pub words: [String; 4],
    pub saving: bool,
    pub whole: bool,
}

pub(super) fn view(area: Rect) -> Option<View> {
    let (photos, mut v, colour) = {
        let g = NOW.lock();
        let c = g.as_ref()?;
        let (w, h) = size(c.shape, 1000);
        let w2 = area.w.min(area.h * w / h).max(1);
        let h2 = (w2 * h / w).max(1);
        let at = Rect { x: area.x + (area.w - w2) / 2, y: area.y + (area.h - h2) / 2, w: w2, h: h2 };
        let ways = layouts(c.paths.len()).len();
        let words = [format!("Layout {}/{ways}", c.layout % ways + 1), format!("Shape {}", SHAPES[c.shape].2), format!("Frame: {}", FRAMES[c.frame].1), String::from(COLOURS[c.colour].1)];
        let v = View { at, px: Vec::new(), cells: cells(c, w2, h2), held: c.held, words, saving: c.saving, whole: c.photos.iter().all(|p| p.is_some()) };
        (c.photos.clone(), v, COLOURS[c.colour].0)
    };
    v.px = paint(&photos, &v.cells, colour, v.at.w, v.at.h);
    Some(v)
}
