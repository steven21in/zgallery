//! The kernel's `sched` for the Gallery. A program gets 1024 threads in its life at most,
//! so the ones that are done wait for the next piece of work.

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use core::ffi::c_void;
use spin::{Mutex, Once};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(security: *const c_void, stack: usize, start: extern "system" fn(*mut c_void) -> u32, with: *mut c_void, flags: u32, id: *mut u32) -> *mut c_void;
    fn CreateSemaphoreW(security: *const c_void, now: i32, most: i32, name: *const u16) -> *mut c_void;
    fn ReleaseSemaphore(h: *mut c_void, n: i32, before: *mut i32) -> i32;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn Sleep(ms: u32);
}

type Work = Box<dyn FnOnce() + Send>;

/// Work nobody has taken, and how many threads wait for some.
static TODO: Mutex<(VecDeque<Work>, usize)> = Mutex::new((VecDeque::new(), 0));

/// Counts the threads to wake.
fn bell() -> *mut c_void {
    static BELL: Once<usize> = Once::new();
    // SAFETY: a plain system call; the handle is kept until the program ends.
    *BELL.call_once(|| unsafe { CreateSemaphoreW(core::ptr::null(), 0, i32::MAX, core::ptr::null()) } as usize) as *mut c_void
}

/// PNG writing and the password's hash need a big stack.
const STACK: usize = 1 << 20;

extern "system" fn work(_: *mut c_void) -> u32 {
    loop {
        let next = {
            let mut t = TODO.lock();
            let next = t.0.pop_front();
            if next.is_none() {
                t.1 += 1;
            }
            next
        };
        match next {
            Some(f) => f(),
            // SAFETY: our own handle.
            None => unsafe {
                WaitForSingleObject(bell(), u32::MAX);
            },
        }
    }
}

pub fn spawn(f: impl FnOnce() + Send + 'static) {
    let waits = {
        let mut t = TODO.lock();
        t.0.push_back(Box::new(f));
        // (That one is spoken for: the next piece of work needs another.)
        let waits = t.1 > 0;
        t.1 -= waits as usize;
        waits
    };
    // SAFETY: our own handle; `work` uses nothing it is given.
    unsafe {
        if waits {
            ReleaseSemaphore(bell(), 1, core::ptr::null_mut());
        } else {
            let h = CreateThread(core::ptr::null(), STACK, work, core::ptr::null_mut(), 0, core::ptr::null_mut());
            if !h.is_null() {
                CloseHandle(h);
            }
        }
    }
}

pub fn spawn_sized(_: usize, f: impl FnOnce() + Send + 'static) {
    spawn(f);
}

pub fn spawn_named_sized(_: &str, _: usize, f: impl FnOnce() + Send + 'static) {
    spawn(f);
}

pub fn sleep_ms(ms: u64) {
    // SAFETY: a plain system call.
    unsafe { Sleep(ms as u32) }
}
