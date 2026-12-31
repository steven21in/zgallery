//! What the kernel's `framebuffer` is to its own apps, for the Gallery and Files: a picture
//! to draw on, letters, colours. Here it is the inside of the app's window; what is drawn goes
//! to the desktop when `with_console` ends, unless it is held back (`set_hidden`, `freeze`).

use crate::lightlook;
use alloc::vec;
use alloc::vec::Vec;
use core::panic::Location;
use spin::Mutex;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RasterHeight {
    Size16,
    Size24,
    Size32,
}

impl RasterHeight {
    pub fn val(self) -> usize {
        match self {
            RasterHeight::Size16 => 16,
            RasterHeight::Size24 => 24,
            RasterHeight::Size32 => 32,
        }
    }
}

// The kernel's (src/framebuffer.rs).
#[allow(dead_code)]
pub mod colors {
    use super::Color;
    pub const BACKGROUND: Color = Color(0x10, 0x14, 0x1C);
    pub const TEXT: Color = Color(0xE6, 0xE9, 0xEF);
    pub const DIM: Color = Color(0x8A, 0x93, 0xA6);
}

pub struct Console {
    /// The window's inside, 0xRRGGBB, and the surface the desktop reads.
    px: Vec<u32>,
    surface: *mut u32,
    w: usize,
    h: usize,
    /// The whole screen's size (a finger's millimetres are counted by it).
    screen: (usize, usize),
    hidden: bool,
    frozen: u32,
    /// Drawn and not shown yet: x0, y0, x1, y1.
    dirty: Option<(usize, usize, usize, usize)>,
    /// Who helpers draw for (`drawn_from`).
    from: Option<&'static Location<'static>>,
}

// SAFETY: the surface is this program's own memory until it ends, and only used under the lock.
unsafe impl Send for Console {}

static CONSOLE: Mutex<Option<Console>> = Mutex::new(None);

/// Draw on `surface`, which has room for the whole screen.
pub fn init(surface: *mut u32, screen: (usize, usize)) {
    *CONSOLE.lock() = Some(Console { px: Vec::new(), surface, w: 0, h: 0, screen, hidden: false, frozen: 0, dirty: None, from: None });
}

pub fn with_console<R>(f: impl FnOnce(&mut Console) -> R) -> Option<R> {
    let mut g = CONSOLE.lock();
    let c = g.as_mut()?;
    let r = f(c);
    c.flush();
    Some(r)
}

fn rgb(c: Color) -> u32 {
    (c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32
}

impl Console {
    /// The window has another size: everything is drawn again after this.
    pub fn resize(&mut self, w: usize, h: usize) {
        (self.w, self.h) = (w, h);
        self.px = vec![rgb(colors::BACKGROUND); w * h];
        self.dirty = None;
    }

    /// The window's inside.
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    pub fn width(&self) -> usize {
        self.screen.0
    }

    pub fn height(&self) -> usize {
        self.screen.1
    }

    pub fn background(&self) -> Color {
        colors::BACKGROUND
    }

    pub fn encode_rgb(&self, v: u32) -> u32 {
        v & 0xFF_FFFF
    }

    pub fn decode(&self, v: u32) -> Color {
        Color((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    fn mark(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) {
        let (x1, y1) = (x1.min(self.w), y1.min(self.h));
        if self.hidden || x0 >= x1 || y0 >= y1 {
            return;
        }
        self.dirty = Some(self.dirty.map_or((x0, y0, x1, y1), |d| (d.0.min(x0), d.1.min(y0), d.2.max(x1), d.3.max(y1))));
    }

    fn flush(&mut self) {
        if self.frozen == 0
            && let Some((x0, y0, x1, y1)) = self.dirty.take()
        {
            self.give(x0, y0, x1, y1);
        }
    }

    /// Copy a part to the surface and tell the desktop.
    fn give(&self, x0: usize, y0: usize, x1: usize, y1: usize) {
        for y in y0..y1 {
            let row = &self.px[y * self.w + x0..y * self.w + x1];
            // SAFETY: the surface holds w * h pixels, and the part lies inside.
            unsafe { core::ptr::copy_nonoverlapping(row.as_ptr(), self.surface.add(y * self.w + x0), row.len()) };
        }
        crate::host::present(x0, y0, x1 - x0, y1 - y0);
    }

    /// Hold drawing back. Returns the setting before.
    pub fn set_hidden(&mut self, hidden: bool) -> bool {
        core::mem::replace(&mut self.hidden, hidden)
    }

    pub fn freeze(&mut self) {
        self.frozen += 1;
    }

    pub fn thaw(&mut self) {
        self.frozen = self.frozen.saturating_sub(1);
    }

    pub fn show_rect(&mut self, x: usize, y: usize, w: usize, h: usize) {
        self.mark(x, y, x + w, y + h);
    }

    pub fn show_rect_always(&mut self, x: usize, y: usize, w: usize, h: usize) {
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x < x1 && y < y1 {
            self.give(x, y, x1, y1);
        }
    }

    pub fn grab(&self, x: usize, y: usize, w: usize, h: usize) -> Vec<u32> {
        let mut out = vec![rgb(colors::BACKGROUND); w * h];
        for row in 0..h.min(self.h.saturating_sub(y)) {
            let n = w.min(self.w.saturating_sub(x));
            let src = (y + row) * self.w + x;
            out[row * w..row * w + n].copy_from_slice(&self.px[src..src + n]);
        }
        out
    }

    pub fn put_part(&mut self, src: &[u32], sw: usize, ax: usize, ay: usize, x0: usize, y0: usize, x1: usize, y1: usize) {
        let (x1, y1) = (x1.min(self.w).min(ax + sw), y1.min(self.h));
        if x0 >= x1 || x0 < ax || y0 < ay {
            return;
        }
        for y in y0..y1 {
            let from = (y - ay) * sw + (x0 - ax);
            if from + (x1 - x0) > src.len() {
                break;
            }
            self.px[y * self.w + x0..y * self.w + x1].copy_from_slice(&src[from..from + (x1 - x0)]);
        }
    }

    pub fn put_scaled(&mut self, src: &[u32], sw: usize, sh: usize, x: i32, y: i32, w: usize, h: usize, clip: (usize, usize, usize, usize)) {
        if w == 0 || h == 0 || sw == 0 || sh == 0 {
            return;
        }
        let (cx0, cy0, cx1, cy1) = (clip.0, clip.1, clip.2.min(self.w), clip.3.min(self.h));
        let xa = (x.max(cx0 as i32)) as usize;
        let xb = ((x + w as i32).min(cx1 as i32)).max(0) as usize;
        if xa >= xb {
            return;
        }
        let cols: Vec<usize> = (xa..xb).map(|px| ((px as i32 - x) as usize * sw / w).min(sw - 1)).collect();
        let ya = (y.max(cy0 as i32)) as usize;
        let yb = ((y + h as i32).min(cy1 as i32)).max(0) as usize;
        for py in ya..yb {
            let sy = ((py as i32 - y) as usize * sh / h).min(sh - 1);
            let row = &src[sy * sw..sy * sw + sw];
            let dst = &mut self.px[py * self.w + xa..py * self.w + xb];
            for (d, &c) in dst.iter_mut().zip(cols.iter()) {
                *d = row[c];
            }
        }
    }

    pub fn read_rect(&self, x: usize, y: usize, w: usize, h: usize) -> Vec<Color> {
        let mut out = Vec::with_capacity(w * h);
        for row in y..y + h {
            for col in x..x + w {
                out.push(if col < self.w && row < self.h { self.decode(self.px[row * self.w + col]) } else { colors::BACKGROUND });
            }
        }
        out
    }

    pub fn write_rect(&mut self, x: usize, y: usize, w: usize, h: usize, px: &[Color], show: bool) {
        for row in 0..h.min(self.h.saturating_sub(y)) {
            for col in 0..w.min(self.w.saturating_sub(x)) {
                self.px[(y + row) * self.w + x + col] = rgb(px[row * w + col]);
            }
        }
        if show {
            self.mark(x, y, x + w, y + h);
        }
    }

    pub fn blend_over(&mut self, x: usize, y: usize, w: usize, h: usize, px: &[(Color, u8)], mix: impl Fn(Color, u8, Color) -> Color) {
        if px.len() < w * h {
            return;
        }
        for row in 0..h.min(self.h.saturating_sub(y)) {
            for col in 0..w.min(self.w.saturating_sub(x)) {
                let (face, a) = px[row * w + col];
                let at = (y + row) * self.w + x + col;
                match a {
                    0 => {}
                    255 => self.px[at] = rgb(face),
                    a => self.px[at] = rgb(mix(face, a, self.decode(self.px[at]))),
                }
            }
        }
    }

    pub fn put_rgb(&mut self, x: usize, y: usize, c: Color) {
        if x < self.w && y < self.h {
            self.px[y * self.w + x] = rgb(c);
            self.mark(x, y, x + 1, y + 1);
        }
    }

    #[track_caller]
    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: Color) {
        let color = match lightlook::on(self.from.unwrap_or(Location::caller())) {
            true if w.min(h) <= 4 => lightlook::line(color),
            true => lightlook::fill(color),
            false => color,
        };
        self.fill_as_is(x, y, w, h, color);
    }

    pub fn fill_as_is(&mut self, x: usize, y: usize, w: usize, h: usize, color: Color) {
        let x1 = (x + w).min(self.w);
        if x >= x1 {
            return;
        }
        for row in y..(y + h).min(self.h) {
            self.px[row * self.w + x..row * self.w + x1].fill(rgb(color));
        }
        self.mark(x, y, x1, y + h);
    }

    /// What `f` draws, `at` draws: for helpers that draw for other files.
    pub fn drawn_from(&mut self, at: &'static Location<'static>, f: impl FnOnce(&mut Console)) {
        let before = self.from.replace(at);
        f(self);
        self.from = before;
    }

    /// Letters on what is there already.
    #[track_caller]
    pub fn draw_text_over(&mut self, x: usize, y: usize, text: &str, fg: Color, size: RasterHeight, bold: bool) {
        let wide = text_width(text, size, bold);
        let fg = if lightlook::on(self.from.unwrap_or(Location::caller())) {
            lightlook::ink(fg, self.read_rect(x, y + size.val() / 2, 1, 1)[0])
        } else {
            fg
        };
        self.letters(x, y, text, fg, size, bold);
        self.mark(x.saturating_sub(4), y, x + wide + 4, y + size.val());
    }

    /// Letters on a box of colour `bg`, as big as they are.
    #[allow(dead_code)]
    #[track_caller]
    pub fn draw_text_sized(&mut self, x: usize, y: usize, text: &str, fg: Color, bg: Color, size: RasterHeight, bold: bool) {
        let light = lightlook::on(self.from.unwrap_or(Location::caller()));
        let bg = if light { lightlook::fill(bg) } else { bg };
        let fg = if light { lightlook::ink(fg, bg) } else { fg };
        self.fill_as_is(x, y, text_width(text, size, bold), size.val(), bg);
        self.letters(x, y, text, fg, size, bold);
    }

    fn letters(&mut self, x: usize, y: usize, text: &str, fg: Color, size: RasterHeight, bold: bool) {
        let mix = |f: u8, b: u8, i: u8| -> u8 { ((f as u16 * i as u16 + b as u16 * (255 - i as u16)) / 255) as u8 };
        let mut cx = x as isize;
        for ch in text.chars() {
            let Some(g) = glyph(ch, size, bold) else { continue };
            for row in 0..g.h {
                for col in 0..g.w {
                    let a = g.alpha[row * g.w + col];
                    let (px, py) = (cx + g.xoff as isize + col as isize, y + row);
                    if a == 0 || px < 0 || px as usize >= self.w || py >= self.h {
                        continue;
                    }
                    let at = py * self.w + px as usize;
                    let under = self.decode(self.px[at]);
                    self.px[at] = rgb(Color(mix(fg.0, under.0, a), mix(fg.1, under.1, a), mix(fg.2, under.2, a)));
                }
            }
            cx += g.adv as isize;
        }
    }
}

// ---- letters ----

struct Glyph {
    adv: usize,
    xoff: i8,
    w: usize,
    h: usize,
    alpha: &'static [u8],
}

/// The desktop's font (tools/mkfont.py), lent by the kernel.
struct Font {
    text: &'static [u8],
    /// (line height, where each glyph starts) per size and weight.
    index: Vec<(usize, Vec<usize>)>,
}

static FONT: Mutex<Option<&'static Font>> = Mutex::new(None);

/// Another font. Its bytes stay where they are until the program ends.
pub fn use_font(text: &'static [u8]) {
    let index = || {
        let mut index = Vec::new();
        let mut at = 4;
        while at < text.len() {
            let h = *text.get(at)? as usize;
            at += 1;
            let mut offs = Vec::with_capacity(95);
            for _ in 32..127 {
                offs.push(at);
                at += 3 + *text.get(at + 2)? as usize * h;
            }
            index.push((h, offs));
        }
        (at == text.len()).then_some(index)
    };
    if let Some(index) = index() {
        *FONT.lock() = Some(alloc::boxed::Box::leak(alloc::boxed::Box::new(Font { text, index })));
    }
}

fn glyph(ch: char, size: RasterHeight, bold: bool) -> Option<Glyph> {
    let f = (*FONT.lock())?;
    let font = f.index.iter().filter(|(h, _)| *h == size.val()).nth(bold as usize)?;
    let code = ch as usize;
    let code = if (32..127).contains(&code) { code } else { '?' as usize };
    let (at, t) = (font.1[code - 32], f.text);
    let w = t[at + 2] as usize;
    Some(Glyph { adv: t[at] as usize, xoff: t[at + 1] as i8, w, h: font.0, alpha: &t[at + 3..at + 3 + w * font.0] })
}

/// Width in pixels of `text` in the desktop font.
pub fn text_width(text: &str, size: RasterHeight, bold: bool) -> usize {
    text.chars().map(|c| glyph(c, size, bold).map_or(0, |g| g.adv)).sum()
}

/// `text` apart from any screen: its width and height, and how much (of 255) a letter
/// covers each point.
pub fn text_mask(text: &str, size: RasterHeight, bold: bool) -> (usize, usize, Vec<u8>) {
    let glyphs = || text.chars().filter_map(|c| glyph(c, size, bold));
    let (w, h) = (glyphs().map(|g| g.adv).sum::<usize>(), size.val());
    let mut out = vec![0u8; w * h];
    let mut x = 0;
    for g in glyphs() {
        for (k, &a) in g.alpha.iter().enumerate() {
            let at = x as isize + g.xoff as isize + (k % g.w) as isize;
            if (0..w as isize).contains(&at) {
                let o = &mut out[k / g.w * w + at as usize];
                *o = a.max(*o);
            }
        }
        x += g.adv;
    }
    (w, h, out)
}
