//! The kernel's `time` for the Gallery.

pub use crate::calendar::{DAYS, MONTHS, civil_from_days, days_from_civil};
use crate::host::{self, Op};
use spin::Once;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
    fn QueryPerformanceFrequency(f: *mut u64) -> i32;
}

pub fn rdtsc() -> u64 {
    // SAFETY: only reads the counter.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// Since the Surface started, on the kernel's clock (events carry its times).
pub fn uptime_us() -> u64 {
    /// The counter at some moment, that moment in us, and counts per second.
    static BASE: Once<(u64, u64, u64)> = Once::new();
    let (from, at, per_s) = *BASE.call_once(|| {
        let mut f = 0;
        // SAFETY: plain system calls.
        unsafe {
            QueryPerformanceFrequency(&mut f);
            (rdtsc(), GetTickCount64() * 1000, f.max(1))
        }
    });
    at + (rdtsc().saturating_sub(from) as u128 * 1_000_000 / per_s as u128) as u64
}

pub fn uptime_ms() -> u64 {
    uptime_us() / 1000
}

/// Year, month, day and weekday.
pub fn date() -> Option<(u16, u8, u8, u8)> {
    let t = host::text(Op::Info, &[]).ok()?;
    let n = |k| host::number(&t, k);
    (n("year") > 0).then(|| (n("year") as u16, n("month") as u8, n("day") as u8, 0))
}

/// Hour and minute.
pub fn clock() -> (u8, u8) {
    let t = host::text(Op::Info, &[]).unwrap_or_default();
    (host::number(&t, "hour") as u8, host::number(&t, "minute") as u8)
}
