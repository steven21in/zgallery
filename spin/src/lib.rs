//! `spin::Mutex` and `spin::Once` for a program: a thread that waits gives up its turn, since
//! the one holding the lock may be waiting for this very processor.
#![no_std]

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SwitchToThread() -> i32;
}

pub struct GiveWay;

impl real::RelaxStrategy for GiveWay {
    fn relax() {
        // SAFETY: no arguments.
        unsafe { SwitchToThread() };
    }
}

pub type Mutex<T> = real::mutex::Mutex<T, GiveWay>;
pub type MutexGuard<'a, T> = real::mutex::MutexGuard<'a, T>;
pub type Once<T> = real::once::Once<T, GiveWay>;
