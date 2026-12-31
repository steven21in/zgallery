//! GALLERY.EXE: Zarus OS's photos and videos, a program of its own.
//!
//! It draws the whole inside of its window into a surface that is never shown as a window;
//! the desktop copies the parts it presents (src/galleryapp.rs) and passes it fingers, keys
//! and menu commands (src/user/gallery.rs: LzGal* calls). Until 2026-12-30 it was a part of
//! the kernel: its files still use the kernel's names, which framebuffer.rs, fat.rs,
//! desktop.rs and kernel.rs here stand in for, and some files are the kernel's own.
//!
//! Build: cargo build --release   (in this folder), then copy
//! target/x86_64-pc-windows-msvc/release/gallery.exe to apps/bin/gallery.exe

#![no_std]
#![no_main]
#![allow(clippy::too_many_arguments)]

extern crate alloc;

/// A line in the kernel's log.
macro_rules! println {
    ($($t:tt)*) => { $crate::host::tell($crate::host::Op::Log, &[&alloc::format!($($t)*)]) };
}
pub(crate) use println;

use lzcommon::crypto;
mod desktop;
mod fat;
mod framebuffer;
#[path = "../shared/src/gesture.rs"]
#[allow(dead_code)]
mod gesture;
mod heap;
mod host;
#[path = "../shared/src/icons.rs"]
#[allow(dead_code)]
mod icons;
mod kernel;
#[path = "../shared/src/lightlook.rs"]
#[allow(dead_code)]
mod lightlook;
mod sched;
mod time;
use kernel::{camera, camsmart, clipboard, files, idle, photos, power, prefs, recycle, theme, touch, ui, xhci};

use alloc::string::String;
use core::sync::atomic::Ordering;
use desktop::gallery;
use host::{Event, Op};
use touch::TouchEvent;
use xhci::Key;
use lzapp::calls::*;
use lzcommon::{calendar, enhance, gallerylock, gif, mjpeg, pictures};

lzapp::program!();

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
}

/// The desktop's look and font.
fn look() {
    // SAFETY: system calls; a font stays where it is until we end.
    unsafe {
        theme::set(LzGuiLook() as u32);
        let f = LzGuiFont();
        if !f.is_null() {
            framebuffer::use_font(core::slice::from_raw_parts(f.add(8), (f as *const u64).read() as usize));
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    // SAFETY: plain system calls; the surface stays mapped until we end.
    unsafe {
        let screen = LzGuiScreen();
        let (w, h) = (screen as u32, (screen >> 32) as u32);
        let title = [b'G' as u16, 0];
        let id = LzGuiCreate(w, h, title.as_ptr());
        let px = LzGuiBuffer(id);
        if id == 0 || px.is_null() {
            ExitProcess(1);
        }
        host::SURFACE.store(id, Ordering::Relaxed);
        framebuffer::init(px, (w as usize, h as usize));
        look();
        kernel::info::read();
        gallery::start();
        run(id, w as usize * h as usize)
    }
}

fn run(id: u64, room: usize) -> ! {
    let mut told = String::new();
    let mut kept: Option<Event> = None;
    loop {
        if let Some(e) = kept.take().or_else(|| host::event(250)) {
            handle(e, id, room, &mut kept);
        }
        // What that changed is drawn before the desktop hears of it.
        desktop::tick();
        let now = desktop::report();
        if now != told {
            host::tell(Op::Report, &[&now]);
            told = now;
        }
    }
}

fn handle(e: Event, id: u64, room: usize, kept: &mut Option<Event>) {
    if matches!(e.kind, host::EV_DOWN | host::EV_UP | host::EV_KEY) {
        xhci::MODS_HELD.store((e.b >> 8) as u8, Ordering::Relaxed);
    }
    let slot = e.slot as usize & 15;
    match e.kind {
        host::EV_SIZE => {
            let (w, h) = (e.x.max(1) as usize, e.y.max(1) as usize);
            // SAFETY: our own surface; the kernel refuses sizes that don't fit it.
            if w * h <= room && unsafe { LzGuiResize(id, w as u32, h as u32) } != 0 {
                kernel::info::read();
                desktop::resize(w, h);
            }
        }
        host::EV_LOOK => {
            look();
            desktop::redraw();
        }
        host::EV_DOWN | host::EV_MOVE | host::EV_UP => {
            // The latest of several moves that wait is enough.
            let mut e = e;
            while e.kind == host::EV_MOVE {
                match host::event(0) {
                    Some(n) if n.kind == host::EV_MOVE && n.slot == e.slot => {
                        crate::gesture::set_stamp(e.t * 1000);
                        crate::gesture::track(TouchEvent::Move { slot, x: e.x, y: e.y });
                        e = n;
                    }
                    n => {
                        *kept = n;
                        break;
                    }
                }
            }
            crate::gesture::set_stamp(e.t * 1000);
            if e.kind == host::EV_DOWN {
                ui::RIGHT_CLICK.store(e.b & 1 != 0, Ordering::SeqCst);
            }
            desktop::touch(
                match e.kind {
                    host::EV_DOWN => TouchEvent::Down { slot, x: e.x, y: e.y },
                    host::EV_MOVE => TouchEvent::Move { slot, x: e.x, y: e.y },
                    _ => TouchEvent::Up { slot },
                },
                e.a,
                e.t,
            );
            crate::gesture::set_stamp(0);
        }
        host::EV_CANCEL => desktop::cancel(),
        host::EV_WHEEL => desktop::wheel(e.x, e.y, e.a),
        host::EV_KEY => {
            let key = match char::from_u32(e.a as u32) {
                Some('\r') => Key::Enter,
                Some('\u{1b}') => Key::Escape,
                Some('\u{8}') => Key::Backspace,
                Some('\u{2190}') => Key::Left,
                Some('\u{2191}') => Key::Up,
                Some('\u{2192}') => Key::Right,
                Some('\u{2193}') => Key::Down,
                // (F11, which ends a slide show.)
                Some('\u{E044}') => Key::Shortcut(0, 0x44),
                Some(c) => Key::Char(c),
                None => return,
            };
            if !gallery::show::key(key) {
                gallery::key(key);
            }
        }
        host::EV_COMMAND => {
            if let Ok(l) = host::text(Op::Command, &[]) {
                sched::spawn(move || gallery::command(&l));
            }
        }
        host::EV_GIVEN => {
            if let Ok(t) = host::text(Op::Asked, &[]) {
                sched::spawn(move || host::tell(Op::Reply, &[&gallery::shell(&t)]));
            }
        }
        host::EV_FRONT => desktop::front(e.a != 0),
        host::EV_COVER => desktop::cover(),
        host::EV_ANSWERED => desktop::answered(e.a as u32),
        host::EV_TYPED => desktop::typed(e.a),
        _ => {}
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    host::tell(Op::Log, &[&alloc::format!("stopped: {info}")]);
    // SAFETY: ends the program.
    unsafe { ExitProcess(255) }
}
