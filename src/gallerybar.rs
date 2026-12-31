//! The gallery's toolbar: what can be done with the photos shown, or with the picked ones,
//! each symbol with its name; the search box; and the menu behind More.

use super::*;

const BG: Color = Color(0x17, 0x1B, 0x25);
const LINE: Color = Color(0x2A, 0x2F, 0x3C);
const BOX: Color = Color(0x26, 0x2A, 0x36);
const OFF: Color = Color(0x5C, 0x60, 0x6C);
const RED: Color = Color(0xFF, 0x4F, 0x64);

/// A button: its symbol (icons.rs), name and code (0: can't be used now), and whether it
/// starts a new group.
type Part = (usize, &'static str, u16, bool);
/// In a window too narrow for all of them these go, the first one first.
const GOES_FIRST: [u16; 11] = [CAMERA, STORIES, MAKE_GIF, MAKE_VIDEO, COLLAGE, NEW_PASSWORD, TO_PRIVATE, SIZE, ORDER, COPY, SHOW];

/// What the toolbar offers for `scope` with `n` photos; `picked`: how many are, while picking.
fn parts(scope: &Scope, picked: Option<usize>, n: usize, busy: bool) -> Vec<Part> {
    if let Some(picked) = picked {
        let on = |code: u16| if picked > 0 { code } else { 0 };
        let all = (59, "Select All", SELECT_ALL, false);
        return match scope {
            Scope::Bin => alloc::vec![(48, "Restore", on(RESTORE), false), (45, "Delete for Good", on(PURGE), false), all],
            Scope::Private => alloc::vec![(44, "Slide Show", SHOW, false), (42, "Move Out", on(TAKE_OUT), false), (45, "Delete for Good", on(DESTROY), true), all],
            _ => alloc::vec![
                (40, "Favourite", on(FAVOURITE), false),
                (42, "Move", on(MOVE), false),
                (43, "Copy", on(COPY), false),
                (52, "Private", on(TO_PRIVATE), false),
                (53, "Collage", if picked >= collage::MIN { COLLAGE } else { 0 }, true),
                (61, "GIF", if picked >= film::MIN { MAKE_GIF } else { 0 }, false),
                (60, "Video", if picked >= film::MIN { MAKE_VIDEO } else { 0 }, false),
                (44, "Slide Show", SHOW, false),
                (45, "Delete", on(DELETE_PICKED), true),
                all,
            ],
        };
    }
    let any = |code: u16| if n > 0 { code } else { 0 };
    let mut v = Vec::new();
    if by_day(scope) {
        v.push((55, if prefs::GALLERY_OLDEST.load(Ordering::Relaxed) == 1 { "Oldest" } else { "Newest" }, any(ORDER), false));
    }
    v.push((56, "Size", any(SIZE), false));
    match scope {
        Scope::Private => {
            v.push((44, "Slide Show", any(SHOW), true));
            v.push((52, "Password", if busy { 0 } else { NEW_PASSWORD }, false));
        }
        Scope::Copies => v.push((41, "Select Copies", any(PICK_COPIES), true)),
        Scope::Similar | Scope::Largest | Scope::Bin => {}
        _ => {
            v.push((44, "Slide Show", any(SHOW), true));
            v.push((53, "Collage", if n >= collage::MIN { COLLAGE } else { 0 }, false));
            v.push((54, "Stories", STORIES, false));
            v.push((1, "Camera", CAMERA, false));
        }
    }
    v.push((59, "Select", any(SELECT), true));
    v.push((58, "More", MORE, false));
    v
}

/// Draw the toolbar's ground and its buttons, from the right edge as far as `left`; returns
/// where they start.
pub(super) fn draw(d: &mut Desk, mut parts: Vec<Part>, left: usize) -> usize {
    let (a, b) = (d.win, d.bar);
    let h = b * 5 / 4;
    framebuffer::with_console(|c| {
        c.fill_rect(a.x, a.y, a.w, h, BG);
        c.fill_rect(a.x, a.y + h - 1, a.w, 1, LINE);
    });
    let (icon, gap) = (b * 2 / 5, b / 4);
    let small = d.small;
    let wide = |p: &Part, words: bool| if words { framebuffer::text_width(p.1, small, false).max(icon) + b / 3 } else { b };
    let total = |v: &[Part], words: bool| v.iter().enumerate().map(|(k, p)| wide(p, words) + if p.3 && k > 0 { gap } else { 0 }).sum::<usize>();
    let end = a.x + a.w - b / 8;
    let room = end.saturating_sub(left);
    let words = total(&parts, true) <= room;
    if !words {
        for code in GOES_FIRST {
            if total(&parts, false) <= room {
                break;
            }
            parts.retain(|p| p.2 != code);
        }
    }
    let mut x = end.saturating_sub(total(&parts, words));
    let start = x;
    for (k, p) in parts.iter().enumerate() {
        if p.3 && k > 0 {
            framebuffer::with_console(|c| c.fill_rect(x + gap / 2, a.y + h / 4, 1, h / 2, Color(0x34, 0x3A, 0x49)));
            x += gap;
        }
        let (symbol, name, code, _) = *p;
        let r = Rect { x, y: a.y, w: wide(p, words), h: h - 1 };
        let fg = if code == 0 {
            OFF
        } else if symbol == 45 {
            RED
        } else {
            colors::TEXT
        };
        let tall = if words { icon + b / 12 + small.val() } else { icon };
        let y = a.y + (h - tall) / 2;
        crate::icons::glyph(symbol, r.x + (r.w - icon) / 2, y, icon, fg, BG);
        if words {
            text(r.x + (r.w - framebuffer::text_width(name, small, false)) / 2, y + icon + b / 12, name, fg, small, false);
        }
        if code != 0 {
            d.app_hits.push((r, Target::Cam(code)));
        }
        x += r.w;
    }
    start
}

/// The toolbar over the photos of `scope`.
pub(super) fn draw_for(d: &mut Desk, scope: &Scope, picked: Option<usize>, n: usize, busy: bool) -> usize {
    // (The way back and what is shown need their room at the left.)
    let left = d.win.x + d.bar * if picked.is_some() { 6 } else { 5 };
    draw(d, parts(scope, picked, n, busy), left)
}

/// The search box from `x` on, at most up to `edge`; `words` were searched for.
pub(super) fn search_box(d: &mut Desk, x: usize, edge: usize, words: &str) {
    let b = d.bar;
    let w = edge.saturating_sub(x + b / 4).min(b * 8);
    let r = Rect { x, y: d.win.y + b / 4, w, h: b * 3 / 4 };
    if w < b {
        return;
    }
    crate::desktop::aa_round(r.x, r.y, r.w, r.h, r.h / 2, BOX, BG);
    let icon = b * 3 / 8;
    crate::icons::glyph(57, r.x + b / 4, r.y + (r.h - icon) / 2, icon, LABEL, BOX);
    let at = r.x + b / 4 + icon + b / 6;
    let (t, fg) = if words.is_empty() { ("Search photos", LABEL) } else { (words, colors::TEXT) };
    let t = crate::desktop::explorer_fit(t, d.small, (r.x + r.w).saturating_sub(at + b / 4));
    text(at, r.y + (r.h - d.small.val()) / 2, &t, fg, d.small, false);
    d.app_hits.push((r, Target::Cam(SEARCH)));
}

/// The menu behind More opens under the button, by its right corner (the desktop has it).
pub(super) fn open_more(d: &mut Desk) {
    let Some(r) = d.app_hits.iter().find(|h| h.1 == Target::Cam(MORE)).map(|h| h.0) else { return };
    crate::host::tell(Op::Menu, &[&format!("{}", r.x + r.w), &format!("{}", r.y + r.h)]);
}
