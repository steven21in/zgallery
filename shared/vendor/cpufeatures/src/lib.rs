//! Stands in for RustCrypto's `cpufeatures` in the kernel (Cargo.toml, [patch.crates-io]).
//!
//! The real one asks the CPU, and the encryption crates then use AVX2 when it is there.
//! A thread switch here saves the SSE registers only (sched.rs, `fxsave64`), so the upper
//! halves of the AVX ones could change in the middle of a calculation: photos would be
//! encrypted wrongly, now and then. This one always answers no, and they use plain code.
#![no_std]

#[macro_export]
macro_rules! new {
    ($name:ident $(, $feature:tt)* $(,)?) => {
        #[allow(dead_code)]
        mod $name {
            #[derive(Clone, Copy, Debug)]
            pub struct InitToken;

            impl InitToken {
                #[inline(always)]
                pub fn get(&self) -> bool {
                    false
                }
            }

            #[inline(always)]
            pub fn init() -> InitToken {
                InitToken
            }

            #[inline(always)]
            pub fn init_get() -> (InitToken, bool) {
                (InitToken, false)
            }

            #[inline(always)]
            pub fn get() -> bool {
                false
            }
        }
    };
}
