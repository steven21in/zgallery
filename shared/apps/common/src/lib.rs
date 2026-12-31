//! What the system and its apps both do with pictures, film and dates: nothing in here asks
//! the system for anything, so it is the same code on both sides.

#![no_std]

extern crate alloc;

pub mod calendar;
pub mod campic;
pub mod crypto;
pub mod enhance;
pub mod gallerylock;
pub mod gif;
pub mod mjpeg;
pub mod pictures;
