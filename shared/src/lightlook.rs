//! The light look. Everything Zarus OS draws names its colours for the dark look; while
//! the light one is on, the drawing functions (Console, `aa_round`, icon symbols) turn
//! them into light ones here. So each app needs to know only one set of colours.
//!
//! Left as they are: strong colours (the accent, green, red), pictures, and all that the
//! files in `DARK` draw: the lock screen, the camera, and what stands on the wallpaper.

use crate::framebuffer::Color;
use core::panic::Location;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[path = "../apps/browser/src/look.rs"]
#[allow(dead_code)]
mod look;

pub static ON: AtomicBool = AtomicBool::new(false);

const DARK: [&str; 8] = ["lockscreen.rs", "camapp.rs", "camera.rs", "shotedit.rs", "deskicons.rs", "crash.rs", "bootanim.rs", "galleryshow.rs"];

/// Whether what is drawn from `at` takes light colours.
pub fn on(at: &Location) -> bool {
    ON.load(Relaxed) && {
        let file = at.file().rsplit(['/', '\\']).next().unwrap_or("");
        !DARK.contains(&file)
    }
}

/// `fill` where the look is light.
pub fn lit(c: Color) -> Color {
    if ON.load(Relaxed) { fill(c) } else { c }
}

fn from(c: Color) -> u32 {
    (c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32
}

fn to(c: u32) -> Color {
    Color((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// A surface: a page, a card, a button.
pub fn fill(c: Color) -> Color {
    if c == crate::theme::accent() { c } else { to(look::fill(from(c))) }
}

/// A thin line: part of a drawing (light grey), or between things (dark grey).
pub fn line(c: Color) -> Color {
    to(look::line(from(c)))
}

/// Letters and thin lines in `c`, standing on `under` (as it is on the screen).
pub fn ink(c: Color, under: Color) -> Color {
    to(look::ink(from(c), from(under)))
}

/// A shade of the standard blue as the same shade of `accent`.
pub fn tint(c: Color, accent: Color) -> Color {
    to(look::tint(from(c), from(accent)))
}

/// For Zarus OS's own programs (`look::set`): the accent colour, and bit 24 for light.
pub fn told() -> u32 {
    from(crate::theme::accent()) | (ON.load(Relaxed) as u32) << 24
}
