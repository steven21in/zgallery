//! How the gallery looks: the photos by day, the albums, one photo with its film strip and
//! details, and the bars below them (camgallery.rs holds what they show).

use super::*;

/// Row y in the grid's content, height, first photo and how many: for the arrow keys.
static ROWS: Mutex<Vec<(usize, usize, usize, usize)>> = Mutex::new(Vec::new());

const RED: Color = Color(0xFF, 0x4F, 0x64);
const BAR_BG: Color = Color(0x26, 0x29, 0x33);
const CARD: Color = Color(0x22, 0x25, 0x2F);
const WHITE: Color = Color(0xFF, 0xFF, 0xFF);

// Symbols (icons.rs).
const S_PHOTOS: usize = 14;
const S_PENCIL: usize = 2;
const S_HEART: usize = 40;
const S_ALBUMS: usize = 41;
const S_MOVE: usize = 42;
const S_COPY: usize = 43;
const S_PLAY: usize = 44;
const S_BIN: usize = 45;
const S_SPARK: usize = 46;
const S_INFO: usize = 47;
const S_RESTORE: usize = 48;
const S_CLEAN: usize = 49;
const S_LARGE: usize = 50;
const S_SIMILAR: usize = 51;
pub(super) const S_LOCK: usize = 52;
const S_COLLAGE: usize = 53;
const S_STORY: usize = 54;
const S_WALL: usize = 71;
const S_FILM: usize = 60;

/// The row `k` is in, and the photo above or below it.
pub(super) fn next_row(k: usize, down: bool) -> usize {
    let rows = ROWS.lock();
    let Some(r) = rows.iter().position(|r| (r.2..r.2 + r.3).contains(&k)) else { return k };
    let to = if down { rows.get(r + 1) } else { r.checked_sub(1).and_then(|r| rows.get(r)) };
    to.map_or(k, |t| t.2 + (k - rows[r].2).min(t.3 - 1))
}

/// Scroll so that photo `k` (and its day, for the first row of one) is on screen.
pub(super) fn reveal(k: usize) {
    let row = ROWS.lock().iter().find(|r| (r.2..r.2 + r.3).contains(&k)).copied();
    if let Some((y, h, _, _)) = row {
        scrolllist::reveal(scrolllist::GALLERY, y, h);
    }
}

/// The first photo wholly on screen.
pub(super) fn first_on_screen() -> usize {
    let (_, top) = scrolllist::at(scrolllist::GALLERY);
    // (That list counts in steps of a pixel.)
    ROWS.lock().iter().find(|r| r.0 >= top).map_or(0, |r| r.2)
}

pub(in super::super) fn draw(d: &mut Desk) {
    let (page, generation) = {
        let s = STATE.lock();
        (s.page, s.generation)
    };
    if DRAWN_GENERATION.swap(generation, Ordering::Relaxed) != generation {
        // (Their kept pictures show the old photos.)
        scrolllist::forget(scrolllist::GALLERY);
        scrolllist::forget(scrolllist::ALBUMS);
    }
    match page {
        Page::Grid => draw_grid(d),
        Page::One(k) => draw_one(d, k),
        Page::Albums => draw_albums(d),
        Page::Folders => draw_folders(d),
        Page::Clean => draw_clean(d),
        Page::Stories => draw_stories(d),
        Page::Collage => draw_collage(d),
        Page::Film => draw_film(d),
    }
    want_thumbs();
}

fn page_bg() -> Color {
    framebuffer::with_console(|c| c.background()).unwrap_or(colors::BACKGROUND)
}

/// `t` cut to fit `w` pixels.
fn fitted(t: &str, d: &Desk, w: usize) -> String {
    crate::desktop::explorer_fit(t, d.small, w)
}

// ---- the parts of a page ----

/// The way back at the left; returns where the title goes.
fn header_back(d: &mut Desk, t: &str, code: u16) -> usize {
    let (a, b) = (d.win, d.bar);
    let r = Rect { x: a.x + b / 4, y: a.y + b / 4, w: framebuffer::text_width(t, d.small, false) + b, h: b * 3 / 4 };
    round_rect(r.x, r.y, r.w, r.h, r.h / 2, SEG_BG);
    centred(r, t, colors::TEXT, d.small, false);
    d.app_hits.push((r, Target::Cam(code)));
    r.x + r.w + b / 3
}

/// The title from `x` on, a second line under it (or beside it, `beside`), up to `end`.
fn header_title(d: &Desk, x: usize, end: usize, title: &str, more: &str, beside: bool) {
    let (y, h, line) = (d.win.y + d.bar / 4, d.bar * 3 / 4, d.small.val());
    let room = end.saturating_sub(x);
    let title = fitted(title, d, room);
    if beside {
        let y = y + h.saturating_sub(line) / 2;
        text(x, y, &title, colors::TEXT, d.small, true);
        let at = x + framebuffer::text_width(&title, d.small, true) + d.bar / 4;
        if at + framebuffer::text_width(more, d.small, false) <= end {
            text(at, y, more, LABEL, d.small, false);
        }
    } else {
        let y = y + h.saturating_sub(2 * line) / 2;
        text(x, y, &title, colors::TEXT, d.small, true);
        text(x, y + line, &fitted(more, d, room), LABEL, d.small, false);
    }
}

/// A button of the header, its right edge at `right`; returns where the next one ends.
fn header_button(d: &mut Desk, right: usize, t: &str, code: u16, (fill, fg): (Color, Color)) -> usize {
    let b = d.bar;
    let w = framebuffer::text_width(t, d.small, false) + b;
    let r = Rect { x: right.saturating_sub(w), y: d.win.y + b / 4, w, h: b * 3 / 4 };
    round_rect(r.x, r.y, r.w, r.h, r.h / 2, fill);
    centred(r, t, fg, d.small, false);
    d.app_hits.push((r, Target::Cam(code)));
    r.x.saturating_sub(b / 4)
}

/// Where the page starts under the header, and ends above the bar.
fn body(d: &Desk) -> (usize, usize) {
    let (a, b) = (d.win, d.bar);
    (a.y + b * 5 / 4, (a.y + a.h).saturating_sub(b * 5 / 4))
}

/// The bar at the bottom: (symbol, its colour, label, code); `on` is the tab shown. Without
/// room for the labels only the symbols are there. A code of 0 can't be used now.
fn bottom_bar(d: &mut Desk, parts: &[(usize, Color, &str, u16)], on: Option<usize>) {
    let (a, b) = (d.win, d.bar);
    let icon = b * 2 / 5;
    let pad = b / 4;
    let wide = |label: &str, words: bool| 2 * pad + icon + if words { b / 6 + framebuffer::text_width(label, d.small, false) } else { 0 };
    let total = |words: bool| parts.iter().map(|p| wide(p.2, words)).sum::<usize>() + 2 * (b / 8);
    let words = total(true) + b / 2 <= a.w;
    let (w, h) = (total(words), b);
    let mut x = a.x + a.w.saturating_sub(w) / 2;
    let y = a.y + a.h - h - b / 8;
    aa_round(x, y, w, h, h / 2, BAR_BG, page_bg());
    x += b / 8;
    for (k, &(symbol, color, label, code)) in parts.iter().enumerate() {
        let r = Rect { x, y: y + b / 8, w: wide(label, words), h: h - b / 4 };
        let bg = if on == Some(k) { accent() } else { BAR_BG };
        if on == Some(k) {
            aa_round(r.x, r.y, r.w, r.h, r.h / 2, bg, BAR_BG);
        }
        let fg = |c: Color| if code == 0 { Color(0x5C, 0x60, 0x6C) } else { c };
        crate::icons::glyph(symbol, r.x + pad, r.y + (r.h - icon) / 2, icon, fg(color), bg);
        if words {
            let red = if symbol == S_BIN { RED } else { colors::TEXT };
            text(r.x + pad + icon + b / 6, r.y + (r.h - d.small.val()) / 2, label, fg(red), d.small, on == Some(k));
        }
        if code != 0 {
            d.app_hits.push((r, Target::Cam(code)));
        }
        x += r.w;
    }
}

fn tabs(d: &mut Desk, on: usize) {
    bottom_bar(d, &[(S_PHOTOS, colors::TEXT, "Photos", TAB), (S_ALBUMS, colors::TEXT, "Albums", TAB + 1), (S_HEART, colors::TEXT, "Favourites", TAB + 2)], Some(on));
}

/// `put_small` at (x, y), which may lie outside `clip` (x0, y0, x1, y1): only the part inside.
fn put_cut(px: &[u32], w: usize, h: usize, at: (i32, i32), size: (usize, usize), clip: (usize, usize, usize, usize)) {
    let rgb = framebuffer::with_console(|c| c.encode_rgb(0xFF0000) == 0xFF0000).unwrap_or(true);
    let turned: Vec<u32>;
    let px = if rgb {
        px
    } else {
        turned = px.iter().map(|v| (v & 0xFF) << 16 | (v & 0xFF00) | (v >> 16) & 0xFF).collect();
        &turned
    };
    framebuffer::with_console(|c| c.put_scaled(px, w, h, at.0, at.1, size.0, size.1, clip));
}

/// Round the corners of a picture just drawn at (x, y) against `bg`: those inside `clip`.
fn round_off(at: (i32, i32), size: (usize, usize), r: usize, bg: Color, clip: (usize, usize, usize, usize)) {
    let bg = (bg.0 as u32) << 16 | (bg.1 as u32) << 8 | bg.2 as u32;
    framebuffer::with_console(|c| {
        let bg = c.encode_rgb(bg);
        for (right, low) in [(false, false), (true, false), (false, true), (true, true)] {
            let x = at.0 + if right { size.0 - r } else { 0 } as i32;
            let y = at.1 + if low { size.1 - r } else { 0 } as i32;
            if x < clip.0 as i32 || y < clip.1 as i32 || x as usize + r > clip.2 || y as usize + r > clip.3 {
                continue;
            }
            let (x, y) = (x as usize, y as usize);
            let mut px = c.grab(x, y, r, r);
            for (i, v) in px.iter_mut().enumerate() {
                let (cx, cy) = (i % r, i / r);
                let dx = if right { cx as f32 + 0.5 } else { r as f32 - cx as f32 - 0.5 };
                let dy = if low { cy as f32 + 0.5 } else { r as f32 - cy as f32 - 0.5 };
                let out = ((crate::icons::sqrt(dx * dx + dy * dy) - r as f32 + 0.5).clamp(0.0, 1.0) * 256.0) as u32;
                let ch = |s: u32| ((*v >> s & 0xFF) * (256 - out) + (bg >> s & 0xFF) * out) >> 8 << s;
                *v = ch(0) | ch(8) | ch(16);
            }
            c.put_part(&px, r, x, y, x, y, x + r, y + r);
        }
    });
}

/// A frame around a photo of the grid: `seen` is its part on screen, `ys` where it starts
/// and ends (its top and bottom edge show only if they are on screen).
fn outline(seen: Rect, ys: (i32, i32), t: usize, color: Color) {
    framebuffer::with_console(|c| {
        if ys.0 >= seen.y as i32 {
            c.fill_rect(seen.x, seen.y, seen.w, t.min(seen.h), color);
        }
        if ys.1 <= (seen.y + seen.h) as i32 {
            c.fill_rect(seen.x, seen.y + seen.h - t.min(seen.h), seen.w, t.min(seen.h), color);
        }
        c.fill_rect(seen.x, seen.y, t, seen.h, color);
        c.fill_rect(seen.x + seen.w - t, seen.y, t, seen.h, color);
    });
}

/// The circle at the corner of a photo that can be picked, ticked when it is.
fn tick_mark(cx: usize, cy: usize, r: usize, on: bool) {
    disc(cx, cy, r, WHITE);
    disc(cx, cy, r - (r / 7).max(2), if on { accent() } else { Color(0x40, 0x44, 0x50) });
    if on {
        let (q, t) = (r / 4, (r / 6).max(2));
        framebuffer::with_console(|c| {
            for k in 0..q {
                c.fill_rect(cx - 2 * q + k, cy + k, t, t, WHITE);
            }
            for k in 0..=3 * q {
                c.fill_rect(cx - q + k, cy + q - k, t, t, WHITE);
            }
        });
    }
}

/// A small dark label on a picture, its left bottom corner at (x, bottom): a symbol, words.
fn badge(d: &Desk, x: usize, bottom: usize, symbol: usize, color: Color, t: &str) {
    let (h, icon) = (d.small.val() + 4, d.small.val() * 4 / 5);
    let tw = if t.is_empty() { 0 } else { framebuffer::text_width(t, d.small, false) + h / 4 };
    let bg = Color(0x18, 0x1A, 0x22);
    round_rect(x, bottom - h, icon + h / 2 + tw, h, h / 2, bg);
    crate::icons::glyph(symbol, x + h / 4, bottom - h + (h - icon) / 2, icon, color, bg);
    if !t.is_empty() {
        text(x + h / 4 + icon + h / 6, bottom - h + 2, t, colors::TEXT, d.small, false);
    }
}

/// "Today", "Yesterday", "Sunday 20 December", with its year when that isn't this one.
fn day_name(date: u16) -> String {
    let Some(n) = find::day_number(date) else { return String::from("No date") };
    let now = today();
    match now - n {
        0 => String::from("Today"),
        1 => String::from("Yesterday"),
        _ => {
            let (y, m, day) = crate::time::civil_from_days(n);
            // (Day 0, 1970-01-01, was a Thursday.)
            let name = crate::time::DAYS[(n + 4).rem_euclid(7) as usize];
            let month = crate::time::MONTHS[m as usize - 1];
            if crate::time::civil_from_days(now).0 == y { format!("{name} {day} {month}") } else { format!("{name} {day} {month} {y}") }
        }
    }
}

fn clock(time: u16) -> String {
    crate::prefs::time_text((time >> 11) as u8, (time >> 5 & 63) as u8)
}

fn items_text(n: usize) -> String {
    format!("{n} item{}", if n == 1 { "" } else { "s" })
}

// ---- the photos by day ----

fn draw_grid(d: &mut Desk) {
    let (a, b) = (d.win, d.bar);
    let bg = page_bg();
    let (picking, scope, n) = {
        let s = STATE.lock();
        (s.picking, s.scope.clone(), s.items.len())
    };
    let doing = private::doing().filter(|_| scope == Scope::Private);
    let picked = STATE.lock().picked.len();
    let edge = bar::draw_for(d, &scope, picking.then_some(picked), n, doing.is_some());
    if picking {
        let x = header_back(d, "Cancel", SELECT_NONE);
        let bytes: u64 = {
            let s = STATE.lock();
            s.items.iter().filter(|i| s.picked.contains(&i.path)).map(|i| i.size as u64).sum()
        };
        let size = if picked > 0 { crate::files::size_text(bytes) } else { String::new() };
        header_title(d, x, edge, &format!("{picked} selected"), &size, true);
    } else {
        let x = match &scope {
            Scope::All | Scope::Favourites => a.x + b / 4,
            Scope::Album(_) | Scope::Bin | Scope::Private => header_back(d, "Albums", TO_GRID),
            Scope::Find(..) => header_back(d, "Photos", TO_GRID),
            Scope::Copies | Scope::Similar | Scope::Largest => header_back(d, "Clean Up", TO_GRID),
        };
        match &scope {
            Scope::All => bar::search_box(d, x, edge, ""),
            Scope::Find(words, _) => bar::search_box(d, x, edge, words),
            _ => {
                let more = doing.unwrap_or(if n > 0 { items_text(n) } else { String::new() });
                header_title(d, x + b / 8, edge, &scope_name(&scope), &more, true);
            }
        }
    }
    let (mut top, above_tabs) = body(d);
    let kind = match &scope {
        Scope::Find(_, kind) => Some(*kind),
        Scope::All | Scope::Album(_) => Some(STATE.lock().kind),
        _ => None,
    };
    if let Some(kind) = kind {
        draw_kinds(d, top + b / 8, kind);
        top += b;
    }
    // While photos are picked there are no tabs: the photos go on to the bottom. (The list
    // gets as much longer, or its end would jump.)
    let bottom = if picking { a.y + a.h - b / 8 } else { above_tabs };
    let room = bottom.saturating_sub(top);
    if n == 0 {
        let doing = private::doing();
        let s = STATE.lock();
        let t = match (&s.error, &scope) {
            (_, Scope::Private) => doing.as_deref().unwrap_or("Nothing in here yet. Pick photos, tap Move, then Private Album."),
            (Some(e), _) => e.as_str(),
            _ if s.loading => "Reading your photos...",
            _ if kind.is_some_and(|k| k > 0) && !matches!(scope, Scope::Find(..)) => "Nothing of this kind here.",
            (_, Scope::All) => "No photos yet. What you take with the Camera shows up here.",
            (_, Scope::Album(_)) => "This album is empty. Pick photos, then Move or Copy.",
            (_, Scope::Favourites) => "No favourites yet. Open a photo and tap its heart.",
            (_, Scope::Find(..)) => "Nothing found.",
            _ if s.tidy.busy.is_some() => "Still looking...",
            (_, Scope::Copies) => "No picture is there twice.",
            (_, Scope::Similar) => "No similar shots.",
            (_, Scope::Largest) => "No photos yet.",
            (_, Scope::Bin) => "No photos in the Recycle Bin.",
        };
        centred(Rect { x: a.x, y: top + room / 3, w: a.w, h: b }, t, LABEL, d.small, false);
        drop(s);
        return tabs(d, tab_of(&scope));
    }
    // Cells about 2.5, 3.5 or 5 bars wide, filling the width, each day under its name.
    let gap = b / 6;
    let head = d.small.val() + b / 3;
    let x0 = a.x + b / 4;
    let size = crate::prefs::GALLERY_SIZE.load(Ordering::Relaxed).min(2) as usize;
    let grid = |w: usize| {
        let cols = (w / (b * [5, 7, 10][size] / 2 + gap)).max(1);
        let cw = w.saturating_sub(gap * (cols - 1)) / cols;
        (cols, cw, cw * 3 / 4)
    };
    // (y, height, first photo, how many, how many that day: 0 = not its first row)
    let lay = |w: usize| {
        let (cols, _, ch) = grid(w);
        let s = STATE.lock();
        let (mut rows, mut y, mut k, mut group) = (Vec::new(), 0, 0, 0);
        while k < s.items.len() {
            // One heading: a day, or a group of Clean Up.
            let date = s.items[k].date;
            let day = match s.sections.get(group) {
                Some(n) => *n,
                None => s.items[k..].iter().take_while(|i| i.date == date).count(),
            };
            group += 1;
            for first in (0..day).step_by(cols) {
                let above = if first == 0 { head } else { 0 };
                rows.push((y, above + ch + gap, k + first, cols.min(day - first), if first == 0 { day } else { 0 }));
                y += above + ch + gap;
            }
            y += b / 8;
            k += day;
        }
        (rows, y + (bottom - above_tabs))
    };
    let mut w = a.w - b / 2;
    let (mut rows, mut content) = lay(w);
    if content > room {
        // The scroll bar and its gaps take their share.
        w = w.saturating_sub(scrolllist::bar_w(d) + b / 2);
        (rows, content) = lay(w);
    }
    let (_, cw, ch) = grid(w);
    // `place` keeps the pixels around the list for as much as two steps: rows reach out of
    // it by less than one.
    let step = head + ch + gap;
    let sh = scrolllist::place(d, scrolllist::GALLERY, x0, top, a.w - b / 2, room, content, content.saturating_sub(room) as i64, step, 1, bg);
    let px = sh.first * step + sh.frac;
    *ROWS.lock() = rows.iter().map(|r| (r.0, r.1, r.2, r.3)).collect();
    let clip = (x0, top, x0 + w, bottom);
    let shown: Vec<_> = rows.iter().filter(|r| r.0 + r.1 > px && r.0 < px + room).copied().collect();
    let mut s = STATE.lock();
    // The photos may have changed since the rows were laid out: they are drawn again then.
    let shown = if rows.iter().map(|r| r.3).sum::<usize>() == s.items.len() { shown } else { Vec::new() };
    let (from, to) = (shown.first().map_or(0, |r| r.2), shown.last().map_or(0, |r| r.2 + r.3));
    s.seen = (from, to);
    for &(ry, _, first, count, day) in &shown {
        let mut y = (top + ry) as i32 - px as i32;
        if day > 0 {
            if y + head as i32 > top as i32 && y >= 0 {
                let (name, more) = heading(&scope, &s.items[first..first + day]);
                let ty = y as usize + b / 8;
                text(x0 + b / 8, ty, &name, colors::TEXT, d.small, true);
                text(x0 + b / 4 + framebuffer::text_width(&name, d.small, true), ty, &more, LABEL, d.small, false);
            }
            y += head as i32;
        }
        for k in first..first + count {
            let it = &s.items[k];
            let x = x0 + (k - first) * (cw + gap);
            let y0 = y.max(top as i32) as usize;
            let h = ((y + ch as i32).min(bottom as i32) - y0 as i32).max(0) as usize;
            if h == 0 {
                continue;
            }
            let seen = Rect { x, y: y0, w: cw, h };
            match &it.thumb {
                Some(px) => put_cut(px, TW, TH, (x as i32, y), (cw, ch), clip),
                None => framebuffer::with_console(|c| c.fill_rect(seen.x, seen.y, seen.w, seen.h, SEG_BG)).unwrap_or(()),
            }
            let on = s.picked.contains(&it.path);
            if s.cursor == Some(k) || on {
                outline(seen, (y, y + ch as i32), (b / 12).max(3), if s.cursor == Some(k) { WHITE } else { accent() });
            }
            round_off((x as i32, y), (cw, ch), b / 7, bg, clip);
            let low = y + ch as i32;
            if low <= bottom as i32 && low - 2 * b as i32 >= top as i32 {
                let mut bx = x + b / 8;
                if s.favourites.contains(&it.path) {
                    badge(d, bx, low as usize - b / 8, S_HEART, RED, "");
                    bx += d.small.val() * 3 / 2 + b / 8;
                }
                if is_video(&it.path) {
                    let t = it.secs.map_or(String::new(), |s| format!("{}:{:02}", s / 60, s % 60));
                    badge(d, bx, low as usize - b / 8, S_PLAY, WHITE, &t);
                    bx += d.small.val() * 2 + framebuffer::text_width(&t, d.small, false) + b / 8;
                }
                if is_gif(&it.path) {
                    badge(d, bx, low as usize - b / 8, S_PLAY, WHITE, "GIF");
                    bx += d.small.val() * 2 + framebuffer::text_width("GIF", d.small, false) + b / 8;
                }
                // Which of the copies is this? How large is it?
                let room = (x + cw).saturating_sub(bx + d.small.val() * 2 + b / 8);
                match scope {
                    Scope::Copies => badge(d, bx, low as usize - b / 8, S_ALBUMS, WHITE, &fitted(album_name(it.album()), d, room)),
                    Scope::Largest => badge(d, bx, low as usize - b / 8, S_LARGE, WHITE, &fitted(&crate::files::size_text(it.size as u64), d, room)),
                    _ => {}
                }
            }
            let r = b / 4;
            if picking && y >= top as i32 && y as usize + 3 * r <= bottom {
                tick_mark(x + cw - r * 3 / 2, y as usize + r * 3 / 2, r, on);
            }
            d.app_hits.push((seen, Target::Cam(ITEM + k.min((FOLDER_ROW - ITEM - 1) as usize) as u16)));
        }
    }
    drop(s);
    scrolllist::end(d);
    if !picking {
        tabs(d, tab_of(&scope));
    }
}

/// What can be done with photos in the Recycle Bin.
fn bin_bar(d: &mut Desk, any: bool) {
    let on = |code: u16| if any { code } else { 0 };
    bottom_bar(d, &[(S_RESTORE, colors::TEXT, "Restore", on(RESTORE)), (S_BIN, RED, "Delete for Good", on(PURGE))], None);
}

/// What can be done with photos of the private album.
fn private_bar(d: &mut Desk, any: bool) {
    let on = |code: u16| if any { code } else { 0 };
    let t = colors::TEXT;
    bottom_bar(d, &[(S_PLAY, t, "Slide Show", SHOW), (S_MOVE, t, "Move Out", on(TAKE_OUT)), (S_BIN, RED, "Delete for Good", on(DESTROY))], None);
}

fn tab_of(scope: &Scope) -> usize {
    match scope {
        Scope::All | Scope::Find(..) => 0,
        Scope::Favourites => 2,
        _ => 1,
    }
}

fn scope_name(scope: &Scope) -> String {
    match scope {
        Scope::Find(words, _) if !words.is_empty() => format!("\"{words}\""),
        Scope::All => String::from("Photos"),
        Scope::Album(p) => String::from(album_name(p)),
        Scope::Favourites => String::from("Favourites"),
        Scope::Find(..) => String::from("Search"),
        Scope::Copies => String::from("Copies"),
        Scope::Similar => String::from("Similar Shots"),
        Scope::Largest => String::from("Largest Files"),
        Scope::Bin => String::from("Recycle Bin"),
        Scope::Private => String::from(PRIVATE),
    }
}

/// The heading over `items` that go together, and what stands beside it.
fn heading(scope: &Scope, items: &[Item]) -> (String, String) {
    let i = &items[0];
    match scope {
        Scope::Copies => (format!("{} times the same", items.len()), format!("{} each", crate::files::size_text(i.size as u64))),
        Scope::Similar => (format!("{}, {}", day_name(i.date), clock(i.time)), format!("{} shots", items.len())),
        Scope::Largest => (String::from("Largest first"), crate::files::size_text(items.iter().map(|i| i.size as u64).sum())),
        Scope::Bin => (format!("Deleted {}", if i.date == 0 { String::from("earlier") } else { day_name(i.date).replace("Today", "today").replace("Yesterday", "yesterday") }), items_text(items.len())),
        _ => (day_name(i.date), items_text(items.len())),
    }
}

/// The kinds a search can be narrowed to.
fn draw_kinds(d: &mut Desk, y: usize, on: usize) {
    let (a, b) = (d.win, d.bar);
    let pad = b / 3;
    let widths = find::KINDS.map(|t| framebuffer::text_width(t, d.small, false) + 2 * pad);
    let gap = b / 8;
    let mut x = a.x + b / 4;
    for (k, t) in find::KINDS.iter().enumerate() {
        let r = Rect { x, y, w: widths[k], h: b * 5 / 8 };
        if r.x + r.w > a.x + a.w {
            break;
        }
        let fill = if k == on { accent() } else { SEG_BG };
        aa_round(r.x, r.y, r.w, r.h, r.h / 2, fill, page_bg());
        centred(r, t, colors::TEXT, d.small, k == on);
        d.app_hits.push((r, Target::Cam(KIND + k as u16)));
        x += r.w + gap;
    }
}

// ---- Clean Up ----

fn draw_clean(d: &mut Desk) {
    let (a, b) = (d.win, d.bar);
    let x = header_back(d, "Albums", TO_GRID);
    let (busy, done, copies, similar, largest) = {
        let s = STATE.lock();
        let largest: u64 = s.items_by_size().map(|i| i.size as u64).sum();
        (s.tidy.busy, s.tidy.done, find::extra_bytes(&s.all, &s.tidy.copies), find::grouped(&s.all, &s.tidy.similar).1, largest)
    };
    let more = busy.map_or(String::new(), |(k, n)| format!("Looking at your photos, {k} of {n}"));
    header_title(d, x, a.x + a.w - b / 4, "Clean Up", &more, true);
    let waiting = |t: String| if done { t } else { String::from("Looking...") };
    let size = crate::files::size_text;
    let rows = [
        (S_COPY, "Copies", waiting(if copies.0 == 0 { String::from("No picture is there twice") } else { format!("{} extra cop{}, {} to free", copies.0, if copies.0 == 1 { "y" } else { "ies" }, size(copies.1)) })),
        (S_SIMILAR, "Similar Shots", waiting(if similar.is_empty() { String::from("None taken right after one another") } else { format!("{} in {} group{}", items_text(similar.iter().sum()), similar.len(), if similar.len() == 1 { "" } else { "s" }) })),
        (S_LARGE, "Largest Files", size(largest)),
    ];
    let (top, bottom) = body(d);
    let w = (b * 14).min(a.w - b / 2);
    let x = a.x + (a.w - w) / 2;
    let (h, line) = (b * 3 / 2, d.small.val());
    for (k, (symbol, title, more)) in rows.iter().enumerate() {
        let r = Rect { x, y: top + b / 4 + k * (h + b / 5), w, h };
        if r.y + r.h > bottom {
            break;
        }
        aa_round(r.x, r.y, r.w, r.h, b / 4, CARD, page_bg());
        let icon = b * 5 / 8;
        crate::icons::glyph(*symbol, r.x + b / 3, r.y + (h - icon) / 2, icon, Color(0x5E, 0xA8, 0xFF), CARD);
        let tx = r.x + b * 4 / 3;
        let room = w.saturating_sub(b * 2);
        text(tx, r.y + h / 2 - line - line / 8, title, colors::TEXT, d.small, true);
        text(tx, r.y + h / 2 + line / 8, &fitted(more, d, room), LABEL, d.small, false);
        text(r.x + w - b / 2, r.y + (h - line) / 2, ">", LABEL, d.small, true);
        d.app_hits.push((r, Target::Cam(TIDY + k as u16)));
    }
    tabs(d, 1);
}

// ---- the albums ----

fn draw_albums(d: &mut Desk) {
    let (a, b) = (d.win, d.bar);
    let bg = page_bg();
    let (sending, mut albums, tools, at, bin, stories) = {
        let s = STATE.lock();
        (s.sending.as_ref().map(|(m, p)| (*m, p.len())), s.albums.clone(), tools(&s), s.album_at, s.bin.len(), story::list(&s.all).len())
    };
    let real = albums.len();
    albums.extend(tools.iter().map(|t| Album { path: String::from(*t), count: 0, cover: Vec::new() }));
    let mut edge = header_button(d, a.x + a.w - b / 4, "New Album", NEW_ALBUM, (SEG_BG, colors::TEXT));
    match sending {
        Some((moving, n)) => {
            let x = header_back(d, "Cancel", TO_GRID);
            header_title(d, x, edge, &format!("{} {} to...", if moving { "Move" } else { "Copy" }, items_text(n)), "", true);
        }
        None => {
            edge = header_button(d, edge, "Camera Folder", CHANGE_FOLDER, (SEG_BG, colors::TEXT));
            let x = a.x + b / 2;
            header_title(d, x, edge, "Albums", "", true);
        }
    }
    let (top, bottom) = body(d);
    let room = bottom.saturating_sub(top);
    // Covers about five bars wide with two more photos peeping out behind, the name below.
    let gap = b / 3;
    let peep = b / 3;
    let line = d.small.val();
    let mut w = a.w - b / 2;
    let grid = |w: usize| {
        let cols = (w / (b * 5 + gap)).max(1);
        let cw = w.saturating_sub(gap * (cols - 1)) / cols;
        (cols, cw, cw * 5 / 8)
    };
    let step = |ch: usize| peep + ch + b / 6 + 2 * line + gap;
    let (cols, _, ch) = grid(w);
    if albums.len().div_ceil(cols) * step(ch) > room {
        w = w.saturating_sub(scrolllist::bar_w(d) + b / 2);
    }
    let (cols, cw, ch) = grid(w);
    let step = step(ch);
    let x0 = a.x + b / 4;
    let sh = scrolllist::layout(d, scrolllist::ALBUMS, x0, top, a.w - b / 2, room, albums.len(), step, cols, bg);
    let clip = (x0, top, x0 + w, bottom);
    let s = STATE.lock();
    for (k, al) in albums.iter().enumerate().skip(sh.first).take(sh.count) {
        let (col, row) = ((k - sh.first) % cols, (k - sh.first) / cols);
        let x = x0 + col * (cw + gap);
        let y0 = (top + row * step) as i32 - sh.frac as i32;
        if y0 >= bottom as i32 || y0 + step as i32 <= top as i32 {
            continue;
        }
        let thumbs: Vec<Option<&Arc<Vec<u32>>>> = al.cover.iter().map(|c| s.all.iter().find(|i| i.path == *c).and_then(|i| i.thumb.as_ref())).collect();
        let y = y0 + peep as i32;
        // The two behind: strips in the colour of those photos, darker further back.
        for (back, keep) in [(2usize, 150u32), (1, 210)] {
            let Some(t) = thumbs.get(back) else { continue };
            let v = t.and_then(|t| t.get(TW * TH / 4 + TW / 2)).copied().unwrap_or(0x50545F);
            let ch3 = |s: u32| ((v >> s & 0xFF) * keep / 256) as u8;
            let inset = b / 5 * back;
            let sy = y - (peep * 2 / 5 * back) as i32;
            if sy >= top as i32 && sy as usize + b / 4 < bottom {
                aa_round(x + inset, sy as usize, cw - 2 * inset, b / 4 * 2, b / 8, Color(ch3(16), ch3(8), ch3(0)), bg);
            }
        }
        let seen_y = y.max(top as i32) as usize;
        let seen = Rect { x, y: seen_y, w: cw, h: ((y + ch as i32).min(bottom as i32) - seen_y as i32).max(0) as usize };
        if seen.h > 0 {
            match thumbs.first().copied().flatten() {
                // (4:3 pictures in a wider frame: their middle.)
                Some(px) => {
                    let ph = cw * 3 / 4;
                    let c = (x, seen.y, x + cw, seen.y + seen.h);
                    put_cut(px, TW, TH, (x as i32, y - (ph - ch) as i32 / 2), (cw, ph), c);
                }
                None => {
                    framebuffer::with_console(|c| c.fill_rect(seen.x, seen.y, seen.w, seen.h, SEG_BG));
                    if al.count == 0 && y >= top as i32 && y as usize + ch <= bottom {
                        let symbol = match k.checked_sub(real).map(|t| tools[t]) {
                            None => S_PHOTOS,
                            Some("Stories") => S_STORY,
                            Some("Clean Up") => S_CLEAN,
                            Some(PRIVATE) => S_LOCK,
                            Some(_) => S_BIN,
                        };
                        crate::icons::glyph(symbol, x + cw / 2 - b / 2, y as usize + ch / 2 - b / 2, b, Color(0x5C, 0x60, 0x6C), SEG_BG);
                    }
                }
            }
            if at == Some(k) {
                outline(seen, (y, y + ch as i32), (b / 12).max(3), WHITE);
            }
            round_off((x as i32, y), (cw, ch), b / 6, bg, clip);
        }
        let ty = y + (ch + b / 6) as i32;
        if ty + 2 * line as i32 > top as i32 && ty >= 0 && ty < bottom as i32 {
            text(x + b / 12, ty as usize, &fitted(album_name(&al.path), d, cw), colors::TEXT, d.small, true);
            let more = match k.checked_sub(real).map(|t| tools[t]) {
                None => items_text(al.count),
                Some("Stories") => match stories {
                    0 => String::from("From photos of days in a row"),
                    n => format!("{n} stor{}", if n == 1 { "y" } else { "ies" }),
                },
                Some("Clean Up") => String::from("Copies, similar shots, large files"),
                Some(PRIVATE) => String::from("Encrypted, with a password"),
                Some(_) => items_text(bin),
            };
            text(x + b / 12, ty as usize + line, &fitted(&more, d, cw), LABEL, d.small, false);
        }
        let hit_y = y0.max(top as i32) as usize;
        let h = ((y0 + (step - gap) as i32).min(bottom as i32) - hit_y as i32).max(0) as usize;
        d.app_hits.push((Rect { x, y: hit_y, w: cw, h }, Target::Cam(ALBUM + k as u16)));
    }
    drop(s);
    scrolllist::end(d);
    tabs(d, 1);
}

// ---- stories and collages ----

/// The stories, two or more beside each other: the cover, and its title on it.
fn draw_stories(d: &mut Desk) {
    let (a, b) = (d.win, d.bar);
    let bg = page_bg();
    let stories = story::list(&STATE.lock().all);
    let x = header_back(d, "Albums", TO_GRID);
    header_title(d, x, a.x + a.w - b / 4, "Stories", "", true);
    let (top, bottom) = body(d);
    let room = bottom.saturating_sub(top);
    if stories.is_empty() {
        centred(Rect { x: a.x, y: top + room / 3, w: a.w, h: b }, "No stories yet. Five photos from one day, or days in a row, make one.", LABEL, d.small, false);
        return tabs(d, 1);
    }
    let (gap, line) = (b / 3, d.small.val());
    let mut w = a.w - b / 2;
    let grid = |w: usize| {
        let cols = (w / (b * 7 + gap)).max(1);
        let cw = w.saturating_sub(gap * (cols - 1)) / cols;
        (cols, cw, cw * 9 / 16)
    };
    let (cols, _, ch) = grid(w);
    if stories.len().div_ceil(cols) * (ch + gap) > room {
        w = w.saturating_sub(scrolllist::bar_w(d) + b / 2);
    }
    let (cols, cw, ch) = grid(w);
    let x0 = a.x + b / 4;
    let sh = scrolllist::layout(d, scrolllist::ALBUMS, x0, top, a.w - b / 2, room, stories.len(), ch + gap, cols, bg);
    let clip = (x0, top, x0 + w, bottom);
    let s = STATE.lock();
    for (k, st) in stories.iter().enumerate().skip(sh.first).take(sh.count) {
        let x = x0 + (k - sh.first) % cols * (cw + gap);
        let y = (top + (k - sh.first) / cols * (ch + gap)) as i32 - sh.frac as i32;
        let y0 = y.max(top as i32);
        let h = (y + ch as i32).min(bottom as i32) - y0;
        if h <= 0 {
            continue;
        }
        let seen = Rect { x, y: y0 as usize, w: cw, h: h as usize };
        // Its cover: a favourite, else the photo in the middle.
        let cover = st.paths.iter().find(|p| s.favourites.contains(p)).unwrap_or(&st.paths[st.paths.len() / 2]);
        match s.all.iter().find(|i| i.path == *cover).and_then(|i| i.thumb.as_ref()) {
            Some(px) => {
                let ph = cw * 3 / 4;
                put_cut(px, TW, TH, (x as i32, y - (ph - ch) as i32 / 2), (cw, ph), (x, seen.y, x + cw, seen.y + seen.h));
            }
            None => framebuffer::with_console(|c| c.fill_rect(seen.x, seen.y, seen.w, seen.h, SEG_BG)).unwrap_or(()),
        }
        round_off((x as i32, y), (cw, ch), b / 5, bg, clip);
        let low = y + ch as i32;
        if low <= bottom as i32 && low - 3 * line as i32 >= top as i32 {
            let dark = Color(0x18, 0x1A, 0x22);
            let title = fitted(&st.title, d, cw.saturating_sub(b));
            let n = items_text(st.paths.len());
            let tw = framebuffer::text_width(&title, d.small, true).max(framebuffer::text_width(&n, d.small, false)) + b / 2;
            let r = Rect { x: x + b / 5, y: low as usize - b / 5 - 2 * line - b / 5, w: tw, h: 2 * line + b / 5 };
            round_rect(r.x, r.y, r.w, r.h, b / 6, dark);
            text(r.x + b / 4, r.y + b / 10, &title, colors::TEXT, d.small, true);
            text(r.x + b / 4, r.y + b / 10 + line, &n, LABEL, d.small, false);
        }
        // Saving it as a video, at its right top corner.
        let side = b * 3 / 4;
        if y >= top as i32 && y + side as i32 + (b / 5) as i32 <= bottom as i32 {
            let r = Rect { x: x + cw - side - b / 5, y: y as usize + b / 5, w: side, h: side };
            let dark = Color(0x18, 0x1A, 0x22);
            disc(r.x + side / 2, r.y + side / 2, side / 2, dark);
            crate::icons::glyph(S_FILM, r.x + side / 4, r.y + side / 4, side / 2, WHITE, dark);
            d.app_hits.push((r, Target::Cam(STORY_FILM + k as u16)));
        }
        d.app_hits.push((seen, Target::Cam(STORY + k as u16)));
    }
    drop(s);
    scrolllist::end(d);
    tabs(d, 1);
}

fn draw_collage(d: &mut Desk) {
    let (a, b) = (d.win, d.bar);
    let x = header_back(d, "Cancel", TO_GRID);
    let (top, bottom) = body(d);
    let Some(v) = collage::view(Rect { x: a.x + b / 4, y: top, w: a.w - b / 2, h: bottom.saturating_sub(top) }) else { return };
    let ok = v.whole && !v.saving;
    let edge = header_button(d, a.x + a.w - b / 4, if v.saving { "Saving..." } else { "Save" }, SAVE, if ok { (accent(), WHITE) } else { (SEG_BG, LABEL) });
    header_title(d, x, edge, "Collage", if v.held.is_some() { "Tap the photo it changes places with" } else { "Tap two photos to swap them" }, true);
    put_small(&v.px, v.at.w, v.at.h, v.at);
    for (k, c) in v.cells.iter().enumerate() {
        let r = Rect { x: v.at.x + c.x, y: v.at.y + c.y, w: c.w, h: c.h };
        if v.held == Some(k) {
            outline(r, (r.y as i32, (r.y + r.h) as i32), (b / 10).max(3), accent());
        }
        d.app_hits.push((r, Target::Cam(CELL + k as u16)));
    }
    let t = colors::TEXT;
    let [layout, shape, frame, colour] = &v.words;
    bottom_bar(d, &[(S_COLLAGE, t, layout, CHANGE), (S_ALBUMS, t, shape, CHANGE + 1), (S_PHOTOS, t, frame, CHANGE + 2), (S_PENCIL, t, colour, CHANGE + 3)], None);
}

// ---- one photo ----

fn draw_film(d: &mut Desk) {
    let (a, b) = (d.win, d.bar);
    let (top, bottom) = body(d);
    let Some(v) = film::view(Rect { x: a.x + b / 4, y: top, w: a.w - b / 2, h: bottom.saturating_sub(top) }) else { return };
    let x = header_back(d, if v.from == Page::Stories && v.saving.is_none() { "Stories" } else { "Cancel" }, TO_GRID);
    let ok = v.whole && v.saving.is_none();
    let label = v.saving.map_or(String::from("Save"), |p| format!("Saving {p}%"));
    let edge = header_button(d, a.x + a.w - b / 4, &label, SAVE, if ok { (accent(), WHITE) } else { (SEG_BG, LABEL) });
    let title = if v.kind == film::Kind::Gif { "Animated GIF" } else { "Highlight Video" };
    header_title(d, x, edge, title, &format!("{} photos", v.photos), true);
    match &v.now {
        Some(p) => put_small(&p.2, p.0, p.1, v.at),
        None => {
            framebuffer::with_console(|c| c.fill_rect(v.at.x, v.at.y, v.at.w, v.at.h, Color(0, 0, 0)));
            centred(v.at, "Loading...", LABEL, d.small, false);
        }
    }
    let t = colors::TEXT;
    let [first, second, third] = &v.words;
    let code = |k: u16| if v.saving.is_none() { CHANGE + k } else { 0 };
    bottom_bar(d, &[(S_PLAY, t, first, code(0)), (S_LARGE, t, second, code(1)), (if v.kind == film::Kind::Gif { S_RESTORE } else { S_PENCIL }, t, third, code(2))], None);
}

fn draw_one(d: &mut Desk, k: usize) {
    let (a, b) = (d.win, d.bar);
    let bg = page_bg();
    let (it, scope, details, favourite, n) = {
        let s = STATE.lock();
        let Some(it) = s.items.get(k).cloned() else { return };
        let favourite = s.favourites.contains(&it.path);
        (it, s.scope.clone(), s.details, favourite, s.items.len())
    };
    let video = is_video(&it.path);
    let back = scope_name(&scope);
    let back = fitted(&back, d, b * 4);
    let x = header_back(d, &back, TO_GRID);
    // Details, a round button.
    let r = Rect { x: a.x + a.w - b, y: a.y + b / 4, w: b * 3 / 4, h: b * 3 / 4 };
    let fill = if details { accent() } else { SEG_BG };
    aa_round(r.x, r.y, r.w, r.h, r.h / 2, fill, bg);
    crate::icons::glyph(S_INFO, r.x + r.w / 5, r.y + r.h / 5, r.w * 3 / 5, WHITE, fill);
    d.app_hits.push((r, Target::Cam(DETAILS)));
    let when = format!("{}, {}", day_name(it.date), clock(it.time));
    header_title(d, x, r.x.saturating_sub(b / 4), &when, it.name(), false);

    let (top, bottom) = body(d);
    let side = if details { (b * 7).min(a.w * 2 / 5) } else { 0 };
    let mut area = Rect { x: a.x + b / 4, y: top, w: (a.w - b / 2).saturating_sub(side), h: bottom.saturating_sub(top) };
    if details {
        area.w = area.w.saturating_sub(b / 4);
        draw_details(d, Rect { x: area.x + area.w + b / 4, y: top, w: side, h: area.h }, &it, k);
    }
    if area.h > b * 6 && n > 1 {
        let strip = b;
        area.h -= strip + b / 8;
        draw_strip(d, Rect { x: area.x, y: area.y + area.h + b / 8, w: area.w, h: strip }, k);
    }
    let s = STATE.lock();
    match s.big.as_ref().filter(|bg| bg.0 == k) {
        Some((_, w, h, px)) => {
            let r = draw_big(area, px, *w, *h, video);
            let mut g = PLAYER.lock();
            if let Some(p) = g.as_mut().filter(|p| p.k == k) {
                p.rect = Some(r);
                if !p.playing {
                    play_badge(r.x + r.w / 2, r.y + r.h / 2, b);
                }
                d.app_hits.push((r, Target::Cam(PLAY)));
            } else {
                d.app_hits.push((r, Target::Cam(PHOTO)));
            }
        }
        None if s.failed.as_ref() == Some(&it.path) => centred(area, if video { "This video can't be shown." } else { "This photo can't be shown." }, LABEL, d.small, false),
        None => {
            // The small picture until the large one is read, so going through them shows each.
            if let Some(px) = it.thumb.as_ref().filter(|_| !video) {
                let dw = area.w.min(area.h * TW / TH);
                let dh = dw * TH / TW;
                put_small(px, TW, TH, Rect { x: area.x + (area.w - dw) / 2, y: area.y + (area.h - dh) / 2, w: dw, h: dh });
            } else {
                centred(area, if video { "Loading the video..." } else { "Loading..." }, LABEL, d.small, false);
            }
        }
    }
    drop(s);
    // Previous / next at the sides (before the photo's own area, which they lie on).
    let photo = d.app_hits.iter().position(|(_, t)| matches!(t, Target::Cam(PHOTO | PLAY)));
    let side = |d: &mut Desk, x: usize, t: &str, code: u16| {
        let r = Rect { x, y: area.y + area.h / 2 - b / 2, w: b, h: b };
        disc(r.x + b / 2, r.y + b / 2, b / 2, SEG_BG);
        centred(r, t, colors::TEXT, d.big, true);
        d.app_hits.insert(photo.unwrap_or(d.app_hits.len()), (r, Target::Cam(code)));
    };
    if k > 0 {
        side(d, area.x + b / 4, "<", PREV);
    }
    if k + 1 < n {
        side(d, area.x + area.w - b - b / 4, ">", NEXT);
    }
    if scope == Scope::Bin {
        return bin_bar(d, true);
    }
    if scope == Scope::Private {
        return private_bar(d, true);
    }
    let t = colors::TEXT;
    let photo = |code: u16| if video { 0 } else { code };
    let enhancing = ENHANCING.load(Ordering::Relaxed);
    bottom_bar(
        d,
        &[
            (S_HEART, if favourite { RED } else { t }, "Favourite", FAVOURITE),
            (S_PENCIL, t, "Edit in Draw", photo(EDIT)),
            (S_WALL, t, "Wallpaper", photo(WALL)),
            (S_SPARK, t, if enhancing { "Enhancing..." } else { "Enhance" }, if enhancing { 0 } else { if is_gif(&it.path) { 0 } else { photo(ENHANCE) } }),
            (S_PLAY, t, "Slide Show", SHOW),
            (S_MOVE, t, "Move", MOVE),
            (S_COPY, t, "Copy", COPY),
            (S_BIN, RED, "Delete", DELETE),
        ],
        None,
    );
}

/// The photos around number `k`, small, to go to one.
fn draw_strip(d: &mut Desk, r: Rect, k: usize) {
    let b = d.bar;
    let (h, gap) = (r.h * 3 / 4, b / 10);
    let w = h * 4 / 3;
    let around = (r.w / (w + gap)).saturating_sub(1) / 2;
    let mid = r.x + r.w / 2;
    let s = STATE.lock();
    let (from, to) = (k.saturating_sub(around.min(10)), (k + around.min(10)).min(s.items.len().saturating_sub(1)));
    for j in from..=to {
        // The one on show is a little larger, in the middle.
        let (jw, jh) = if j == k { (r.h * 4 / 3, r.h) } else { (w, h) };
        let grown = (r.h * 4 / 3 - w) / 2;
        let off = (j as i64 - k as i64) * (w + gap) as i64 + (j as i64 - k as i64).signum() * grown as i64;
        let at = Rect { x: (mid as i64 + off - jw as i64 / 2) as usize, y: r.y + (r.h - jh) / 2, w: jw, h: jh };
        let clip = (at.x, at.y, at.x + at.w, at.y + at.h);
        match s.items.get(j).and_then(|i| i.thumb.as_ref()) {
            Some(px) => put_cut(px, TW, TH, (at.x as i32, at.y as i32), (at.w, at.h), clip),
            None => framebuffer::with_console(|c| c.fill_rect(at.x, at.y, at.w, at.h, SEG_BG)).unwrap_or(()),
        }
        if j == k {
            outline(at, (at.y as i32, (at.y + at.h) as i32), (b / 16).max(2), accent());
        }
        round_off((at.x as i32, at.y as i32), (at.w, at.h), b / 10, page_bg(), clip);
        d.app_hits.push((at, Target::Cam(ITEM + j.min((FOLDER_ROW - ITEM - 1) as usize) as u16)));
    }
}

/// What is known about the photo.
fn draw_details(d: &mut Desk, r: Rect, it: &Item, k: usize) {
    let (b, line) = (d.bar, d.small.val());
    let (y, m, day) = (1980 + (it.date >> 9), (it.date >> 5 & 15) as u8, (it.date & 31) as u8);
    let mut rows = alloc::vec![(
        if it.album() == crate::recycle::BIN { "Deleted" } else { "Taken" },
        if it.date == 0 { String::from("Unknown") } else { format!("{} {y}, {}", crate::prefs::day_text(m, day), clock(it.time)) },
    )];
    if let Some((_, w, h, _)) = STATE.lock().big.as_ref().filter(|g| g.0 == k) {
        let tenths = (w * h + 50_000) / 100_000;
        rows.push(("Size", if is_video(&it.path) { format!("{w} x {h}") } else { format!("{w} x {h}, {}.{} MP", tenths / 10, tenths % 10) }));
    }
    if let Some(s) = it.secs {
        rows.push(("Length", format!("{}:{:02}", s / 60, s % 60)));
    }
    let kind = it.name().rsplit('.').next().unwrap_or("").to_ascii_uppercase();
    rows.push(("File", format!("{}, {kind}", crate::files::size_text(it.size as u64))));
    rows.push(("Album", String::from(if private::owns(&it.path) { PRIVATE } else { album_name(it.album()) })));
    let rh = line * 7 / 4;
    let h = (b / 3 + line + b / 6 + rows.len() * rh + b / 6).min(r.h);
    aa_round(r.x, r.y, r.w, h, b / 4, CARD, page_bg());
    let x = r.x + b / 3;
    text(x, r.y + b / 4, "DETAILS", Color(0x5E, 0xA8, 0xFF), d.small, true);
    let mut y = r.y + b / 4 + line + b / 6;
    for (label, value) in &rows {
        if y + rh > r.y + r.h {
            break;
        }
        text(x, y, label, LABEL, d.small, false);
        let lw = framebuffer::text_width(label, d.small, false) + b / 4;
        let value = fitted(value, d, (r.w - 2 * (b / 3)).saturating_sub(lw));
        text(r.x + r.w - b / 3 - framebuffer::text_width(&value, d.small, false), y, &value, colors::TEXT, d.small, false);
        y += rh;
    }
}

/// A round play button centred on (cx, cy).
fn play_badge(cx: usize, cy: usize, b: usize) {
    let r = b * 3 / 4;
    disc(cx, cy, r, Color(0x20, 0x22, 0x2A));
    // A triangle pointing right.
    let t = r / 2;
    framebuffer::with_console(|c| {
        for dy in 0..2 * t {
            let half = if dy < t { dy } else { 2 * t - dy };
            c.fill_rect(cx - t / 2, cy - t + dy, half * 3 / 2 + 1, 1, WHITE);
        }
    });
}

// ---- the camera's folder ----

fn draw_folders(d: &mut Desk) {
    let (a, b) = (d.win, d.bar);
    let x = header_back(d, "Albums", TO_GRID);
    header_title(d, x, a.x + a.w - b / 4, "Save Photos and Videos In", "", true);
    let (top, _) = body(d);
    let now = crate::camera::folder();
    let rh = b * 3 / 4;
    let w = (b * 12).min(a.w - b);
    let x = a.x + (a.w - w) / 2;
    let mut rows: Vec<String> = STATE.lock().folders.clone();
    if !rows.iter().any(|r| r == crate::camera::DEFAULT_FOLDER) {
        rows.insert(0, String::from(crate::camera::DEFAULT_FOLDER));
    }
    for (k, f) in rows.iter().enumerate() {
        let r = Rect { x, y: top + k * (rh + b / 8), w, h: rh };
        if r.y + r.h > a.y + a.h {
            break;
        }
        round_rect(r.x, r.y, r.w, r.h, b / 6, if *f == now { tint(Color(0x23, 0x3E, 0x66)) } else { SEG_BG });
        text(r.x + b / 3, r.y + (rh - d.small.val()) / 2, f, colors::TEXT, d.small, false);
        if *f == now {
            let t = "In use";
            let tw = framebuffer::text_width(t, d.small, false);
            text(r.x + r.w - tw - b / 3, r.y + (rh - d.small.val()) / 2, t, LABEL, d.small, false);
        }
        d.app_hits.push((r, Target::Cam(FOLDER_ROW + k as u16)));
    }
    let y = top + rows.len() * (rh + b / 8) + b / 4;
    if y + d.small.val() < a.y + a.h {
        text(x, y, "New folders can be made in Files (File > New Folder).", LABEL, d.small, false);
    }
}

/// The open photo fitted into `area`, or the zoomed-in part of it; where it went.
pub(super) fn draw_big(area: Rect, px: &[u32], w: usize, h: usize, video: bool) -> Rect {
    let dw = area.w.min(area.h * w / h.max(1)).max(1);
    let dh = (dw * h / w.max(1)).max(1);
    let fitted = Rect { x: area.x + (area.w - dw) / 2, y: area.y + (area.h - dh) / 2, w: dw, h: dh };
    let mut zm = ZOOM.lock();
    (zm.s0, zm.w, zm.h, zm.area) = (dw as f32 / w as f32, w as f32, h as f32, Some(area));
    if zm.z <= 1.0 || video {
        drop(zm);
        put_small(px, w, h, fitted);
        return fitted;
    }
    // Zoomed in: the photo fills as much of the area as it covers, and the part around
    // the view's middle is shown.
    let sp = zm.s0 * zm.z;
    let vw = ((w as f32 * sp) as usize).min(area.w).max(1);
    let vh = ((h as f32 * sp) as usize).min(area.h).max(1);
    let (sw, sh) = (vw as f32 / sp, vh as f32 / sp);
    let half = |s: f32, full: f32| (s / full / 2.0).min(0.5);
    let (hx, hy) = (half(sw, w as f32), half(sh, h as f32));
    zm.cx = zm.cx.clamp(hx, 1.0 - hx);
    zm.cy = zm.cy.clamp(hy, 1.0 - hy);
    let sx0 = ((zm.cx - hx) * w as f32).max(0.0);
    let sy0 = ((zm.cy - hy) * h as f32).max(0.0);
    drop(zm);
    let r = Rect { x: area.x + (area.w - vw) / 2, y: area.y + (area.h - vh) / 2, w: vw, h: vh };
    put_zoomed(px, w, h, sx0, sy0, sw, sh, r);
    r
}

/// While fingers zoom or pan: only the photo's area is drawn again, hidden and shown
/// at once (the whole page each move made the picture stutter).
pub(super) fn redraw_big() {
    let Some(area) = ZOOM.lock().area else { return };
    let s = STATE.lock();
    let Page::One(k) = s.page else { return };
    let Some((_, w, h, px)) = s.big.as_ref().filter(|b| b.0 == k) else { return };
    let video = s.items.get(k).is_some_and(|i| is_video(&i.path));
    let was = framebuffer::with_console(|c| c.set_hidden(true)).unwrap_or(false);
    let bgc = page_bg();
    framebuffer::with_console(|c| c.fill_rect(area.x, area.y, area.w, area.h, bgc));
    draw_big(area, px, *w, *h, video);
    framebuffer::with_console(|c| {
        c.set_hidden(was);
        c.show_rect_always(area.x, area.y, area.w, area.h);
    });
}

/// The part (sx0, sy0, sw x sh) of a 0xRRGGBB picture scaled into `r` (zoomed photo).
/// Which photo column and row each screen pixel takes is worked out once per column and
/// row, so the inner loop has no arithmetic.
fn put_zoomed(px: &[u32], w: usize, h: usize, sx0: f32, sy0: f32, sw: f32, sh: f32, r: Rect) {
    let rgb = framebuffer::with_console(|c| c.encode_rgb(0xFF0000) == 0xFF0000).unwrap_or(true);
    let cols: Vec<usize> = (0..r.w).map(|x| ((sx0 + x as f32 * sw / r.w as f32) as usize).min(w - 1)).collect();
    let mut out = Vec::with_capacity(r.w * r.h);
    for y in 0..r.h {
        let row = ((sy0 + y as f32 * sh / r.h as f32) as usize).min(h - 1) * w;
        let line = &px[row..row + w];
        if rgb {
            out.extend(cols.iter().map(|&c| line[c]));
        } else {
            out.extend(cols.iter().map(|&c| {
                let v = line[c];
                (v & 0xFF) << 16 | (v & 0xFF00) | (v >> 16) & 0xFF
            }));
        }
    }
    framebuffer::with_console(|c| c.put_part(&out, r.w, r.x, r.y, r.x, r.y, r.x + r.w, r.y + r.h));
}
