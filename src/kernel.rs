//! The other parts of the kernel the Gallery's files name, as far as they need them.

use crate::host::{self, Op};

/// What the kernel says about the clock, the settings and the screen, read again when the
/// Gallery comes to the front.
pub mod info {
    use super::*;
    use alloc::string::String;
    use spin::Mutex;

    static TOLD: Mutex<String> = Mutex::new(String::new());

    pub fn read() {
        if let Ok(t) = host::text(Op::Info, &[]) {
            crate::prefs::GALLERY_OLDEST.store(host::number(&t, "oldest") as u8, core::sync::atomic::Ordering::Relaxed);
            crate::prefs::GALLERY_SIZE.store(host::number(&t, "size") as u8, core::sync::atomic::Ordering::Relaxed);
            *TOLD.lock() = t;
        }
    }

    pub fn number(key: &str) -> usize {
        host::number(&TOLD.lock(), key)
    }

    pub const SHOWN: u64 = 1;
    pub const ASLEEP: u64 = 2;
    pub const ASKING: u64 = 4;
    pub const SHEET: u64 = 8;
    /// A finger's lift is on its way to us.
    pub const LIFTING: u64 = 16;

    /// How things are this moment.
    pub fn now(what: u64) -> bool {
        host::ask(Op::Info, &["now"]).is_ok_and(|v| v & what != 0)
    }
}

pub mod files {
    pub use crate::pictures::{jpeg, size_text};
    use alloc::format;
    use alloc::string::String;

    /// The drive with the photos (the kernel knows which).
    pub fn stick() -> Option<(usize, u64)> {
        Some((0, 0))
    }

    pub fn refresh_here() {
        crate::host::tell(crate::host::Op::FilesChanged, &[]);
    }

    /// "name - Copy.ext", "name - Copy (2).ext", ... (Windows' names for a second copy).
    pub(crate) fn copy_name(v: &crate::fat::Volume, dir: u32, name: &str) -> Result<String, String> {
        if v.find_name(dir, name)?.is_none() {
            return Ok(String::from(name));
        }
        let (base, ext) = match name.rsplit_once('.') {
            Some((b, e)) if !b.is_empty() => (b, format!(".{e}")),
            _ => (name, String::new()),
        };
        for n in 1..1000 {
            let cand = if n == 1 { format!("{base} - Copy{ext}") } else { format!("{base} - Copy ({n}){ext}") };
            if v.find_name(dir, &cand)?.is_none() {
                return Ok(cand);
            }
        }
        Err(String::from("too many copies already"))
    }
}

pub mod photos {
    pub use crate::pictures::resize;
}

pub mod clipboard {
    pub use crate::pictures::{Picture, png, read_png};
}

pub mod camera {
    use super::*;
    use alloc::string::String;
    use alloc::vec::Vec;
    use spin::Mutex;

    pub const DEFAULT_FOLDER: &str = "Camera Roll";
    /// Where photos go (empty: `DEFAULT_FOLDER`).
    pub static FOLDER: Mutex<String> = Mutex::new(String::new());

    pub fn folder() -> String {
        let f = FOLDER.lock();
        if f.is_empty() { String::from(DEFAULT_FOLDER) } else { f.clone() }
    }

    /// The camera saves there too.
    pub fn tell_folder() {
        host::tell(Op::CameraFolder, &[&FOLDER.lock().clone()]);
    }

    pub fn save_media(prefix: &str, ext: &str, data: &[u8]) -> Result<String, String> {
        save_media_parts(prefix, ext, &[data])
    }

    /// Save `parts`, one after another, as the next photo or video: its name.
    pub fn save_media_parts(prefix: &str, ext: &str, parts: &[&[u8]]) -> Result<String, String> {
        let list: Vec<u8> = parts.iter().flat_map(|p| [p.as_ptr() as u64, p.len() as u64]).flat_map(u64::to_le_bytes).collect();
        host::text_for(Op::SaveMedia, &[prefix, ext], &list)
    }

    pub fn forget_last_photo(name: &str) {
        host::tell(Op::ForgetLast, &[name]);
    }

    /// `save_media` with the contents in pieces (see `fat::Volume::replace_parts`).
    /// The NNNN of "IMG_NNNN.PNG" / "VID_NNNN.AVI".
    pub fn media_number(name: &str) -> Option<u32> {
        let up = name.to_ascii_uppercase();
        let rest = up.strip_prefix("IMG_").or_else(|| up.strip_prefix("VID_"))?;
        let digits = rest.split('.').next()?;
        if digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()) {
            digits.parse().ok()
        } else {
            None
        }
    }
}

pub mod camsmart {
    pub fn deleted(name: &str) {
        crate::host::tell(crate::host::Op::Unlearn, &[name]);
    }
}

pub mod recycle {
    use super::*;
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;

    pub const BIN: &str = "Zarus Bin";

    pub struct BinItem {
        pub id: String,
        pub name: String,
        pub folder: Vec<String>,
        pub dir: bool,
        pub size: u64,
        pub date: u16,
        pub time: u16,
    }

    /// Files in the stick's top folder that the system needs: never deleted.
    pub fn protected(folder: &[String], name: &str) -> bool {
        if !folder.is_empty() {
            return false;
        }
        let up = name.to_ascii_uppercase();
        matches!(up.as_str(), "EFI" | "SETTINGS.BIN" | "ACCOUNTS.BIN" | "BTKEYS.BIN" | "WIFIKEYS.BIN" | "DESKTOP.BIN" | "REGISTRY.BIN" | "CAMERA.BIN" | "CAMLEARN.BIN" | "PRIVACY.BIN" | "ZARUS" | "SWAP.BIN" | "FAVPICS.TXT" | "ZARUS PRIVATE")
            || (up.starts_with("FACE") && up.ends_with(".BIN"))
            || name.eq_ignore_ascii_case(BIN)
    }

    pub fn list(_: usize, _: u64) -> Result<Vec<BinItem>, String> {
        let t = host::text(Op::BinList, &[])?;
        let item = |l: &str| {
            let mut p = l.splitn(6, '\t');
            let id = String::from(p.next()?);
            let (dir, size) = (p.next()? == "1", p.next()?.parse().ok()?);
            let (date, time) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?);
            let (folder, name) = p.next()?.rsplit_once('/')?;
            Some(BinItem { id, name: String::from(name), folder: folder.split('/').filter(|f| !f.is_empty()).map(String::from).collect(), dir, size, date, time })
        };
        Ok(t.lines().filter_map(item).collect())
    }

    pub fn restore(_: usize, _: u64, id: &str) -> Result<(), String> {
        host::ask(Op::Restore, &[id]).map(|_| ())
    }

    pub fn purge(_: usize, _: u64, id: Option<&str>) -> Result<(), String> {
        host::ask(Op::Purge, &[id.ok_or("Not the whole bin.")?]).map(|_| ())
    }

    pub fn delete_list(_: usize, _: u64, list: &[(Vec<String>, String)]) -> Result<(), String> {
        let paths: Vec<String> = list.iter().map(|(f, n)| if f.is_empty() { n.clone() } else { format!("{}/{n}", f.join("/")) }).collect();
        host::send(Op::ToBin, &[], paths.join("\n").as_bytes()).map(|_| ())
    }

    pub fn undo() -> Result<String, String> {
        host::text(Op::Undo, &[])
    }
}

pub mod prefs {
    use super::*;
    use alloc::format;
    use alloc::string::String;
    use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

    pub static GALLERY_OLDEST: AtomicU8 = AtomicU8::new(0);
    pub static GALLERY_SIZE: AtomicU8 = AtomicU8::new(1);

    pub fn set(what: &AtomicU8, to: u8) {
        what.store(to, Relaxed);
        host::tell(Op::Prefs, &[&format!("{}", GALLERY_OLDEST.load(Relaxed)), &format!("{}", GALLERY_SIZE.load(Relaxed))]);
    }

    /// "17:05" or "5:05 pm".
    pub fn time_text(h: u8, m: u8) -> String {
        if info::number("clock12") == 0 { format!("{h:02}:{m:02}") } else { format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "am" } else { "pm" }) }
    }

    /// Day and month: "22 Dec", "22/12" or "12/22".
    pub fn day_text(month: u8, day: u8) -> String {
        const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        match info::number("dates") {
            0 => format!("{day} {}", MON[(month as usize).clamp(1, 12) - 1]),
            1 => format!("{day}/{month}"),
            _ => format!("{month}/{day}"),
        }
    }
}

pub mod power {
    pub fn asleep() -> bool {
        super::info::now(super::info::ASLEEP)
    }
}

pub mod idle {
    /// Somebody looks at the screen: it stays on.
    pub fn activity() {
        crate::host::tell(crate::host::Op::Activity, &[]);
    }
}

pub mod theme {
    use crate::framebuffer::Color;
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

    static ACCENT: AtomicU32 = AtomicU32::new(0x0A84FF);

    /// What LzGuiLook says: the accent colour, and whether the look is light.
    pub fn set(told: u32) {
        ACCENT.store(told & 0xFF_FFFF, Relaxed);
        crate::lightlook::ON.store(told & 1 << 24 != 0, Relaxed);
    }

    /// A shade of the standard blue as the same shade of the accent colour.
    pub fn tint(c: Color) -> Color {
        if accent() == Color(0x0A, 0x84, 0xFF) { c } else { crate::lightlook::tint(c, accent()) }
    }

    pub fn accent() -> Color {
        let v = ACCENT.load(Relaxed);
        Color((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
}

pub mod touch {
    #[derive(Clone, Copy)]
    pub enum TouchEvent {
        Down { slot: usize, x: i32, y: i32 },
        Move { slot: usize, x: i32, y: i32 },
        Up { slot: usize },
    }
}

pub mod ui {
    use core::sync::atomic::AtomicBool;
    /// The finger number of the mouse (src/ui.rs).
    pub const POINTER_SLOT: usize = 15;
    /// Its press is the right button's.
    pub static RIGHT_CLICK: AtomicBool = AtomicBool::new(false);
}

pub mod xhci {
    use core::sync::atomic::AtomicU8;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Key {
        Char(char),
        Enter,
        Backspace,
        Escape,
        Up,
        Down,
        Left,
        Right,
        Shortcut(u8, u8),
    }

    pub const MOD_CTRL: u8 = 1;
    pub const MOD_SHIFT: u8 = 2;
    /// Held with the last key or touch.
    pub static MODS_HELD: AtomicU8 = AtomicU8::new(0);
}
