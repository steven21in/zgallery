//! What the Gallery asks of the kernel (src/user/gallery.rs): files, the bin, sheets and
//! questions, other apps. Each thread's answers and errors are kept apart there.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use lzapp::PIECE;
use lzapp::calls::*;
pub use lzapp::event::*;
pub use lzapp::gallery::Op;

pub fn event(ms: u32) -> Option<Event> {
    let mut e = Event::default();
    // SAFETY: the kernel fills one event.
    (unsafe { LzGalEvent(&mut e, ms) } != 0).then_some(e)
}

/// The surface the window is drawn on (main.rs).
pub static SURFACE: AtomicU64 = AtomicU64::new(0);

pub fn present(x: usize, y: usize, w: usize, h: usize) {
    // SAFETY: the kernel checks the numbers against the surface.
    unsafe { LzGalPresent(SURFACE.load(Ordering::Relaxed), x as u64 | (y as u64) << 32, w as u64 | (h as u64) << 32) };
}

/// None: it failed (`error` says why).
fn call(op: Op, parts: &[&str], data: *mut u8, len: usize) -> Option<u64> {
    let t = parts.join("\0");
    // SAFETY: the kernel checks every address it is given.
    let r = unsafe { LzGalHost(op as u32, t.as_ptr(), t.len() as u64, data, len as u64) };
    (r != lzapp::gallery::FAILED).then_some(r)
}

fn error() -> String {
    let mut b = vec![0u8; 1024];
    let n = call(Op::Error, &[], b.as_mut_ptr(), b.len()).unwrap_or(0) as usize;
    b.truncate(n);
    if b.is_empty() { String::from("Zarus OS didn't do it.") } else { String::from_utf8_lossy(&b).into_owned() }
}

/// Do `op`; its number.
pub fn ask(op: Op, parts: &[&str]) -> Result<u64, String> {
    call(op, parts, core::ptr::null_mut(), 0).ok_or_else(error)
}

/// `ask` where nobody waits for the outcome.
pub fn tell(op: Op, parts: &[&str]) {
    call(op, parts, core::ptr::null_mut(), 0);
}

/// `ask`, with bytes that go along.
pub fn send(op: Op, parts: &[&str], data: &[u8]) -> Result<u64, String> {
    // (The kernel only reads them.)
    call(op, parts, data.as_ptr() as *mut u8, data.len()).ok_or_else(error)
}

/// `ask`, for bytes: how many came.
pub fn fill(op: Op, parts: &[&str], room: &mut [u8]) -> Result<usize, String> {
    call(op, parts, room.as_mut_ptr(), room.len()).map(|n| (n as usize).min(room.len())).ok_or_else(error)
}

fn whole(n: u64) -> Result<Vec<u8>, String> {
    let mut v = vec![0u8; n as usize];
    let mut at = 0;
    while at < v.len() {
        let end = (at + PIECE).min(v.len());
        let got = fill(Op::Answer, &[&alloc::format!("{at}")], &mut v[at..end])?;
        if got == 0 {
            return Err(String::from("The answer didn't come whole."));
        }
        at += got;
    }
    Ok(v)
}

/// Do `op`, which answers with a text.
pub fn text(op: Op, parts: &[&str]) -> Result<String, String> {
    let n = ask(op, parts)?;
    Ok(String::from_utf8_lossy(&whole(n)?).into_owned())
}

/// `text`, with bytes that go along.
pub fn text_for(op: Op, parts: &[&str], data: &[u8]) -> Result<String, String> {
    let n = send(op, parts, data)?;
    Ok(String::from_utf8_lossy(&whole(n)?).into_owned())
}

/// The rest of the line of `t` that starts with `key` and a space, as a number.
pub fn number(t: &str, key: &str) -> usize {
    t.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' ')?.parse().ok()).unwrap_or(0)
}
