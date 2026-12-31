//! The private album's encryption: its key file and its photo files. Nothing here reads
//! or writes the drive, or knows the gallery (galleryprivate.rs does). Daybreak's saved
//! passwords (vaultfile.rs) have the same key file.
//!
//! A random master key encrypts the photos. The key file holds it, encrypted with a key
//! made from the password by Argon2id, which is slow and needs much memory on purpose:
//! trying many passwords takes long. So a new password needs only a new key file.
//!
//! Every photo file has a head, encrypted with the master key: the photo's name, album,
//! date and size, and a random key of its own. The photo follows in pieces of `PIECE`
//! bytes, each encrypted with that key and its number, the last one marked as the last.
//! A piece that was changed, swapped or left out is noticed. What stays visible: how many
//! files there are, how large, and when each came in.
//!
//! Key file:   "LGPRIV1\0", memory (KiB) and passes (u32 each), salt (16), nonce (24),
//!             the master key (32 + 16).
//! Photo file: "LGPHOTO1", nonce (24), the head (`HEAD` + 16), the pieces (+ 16 each).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, XChaCha20Poly1305};

/// Plain bytes in one piece of a photo file, and what encryption adds to each.
pub const PIECE: usize = 64 * 1024;
pub const TAG: usize = 16;
const HEAD: usize = 4096;
/// Where a photo file's pieces start.
pub const START: usize = 8 + 24 + HEAD + TAG;
/// How long a key file is.
pub const KEY_FILE: usize = 8 + 8 + 16 + 24 + 32 + TAG;
const KEY_MAGIC: &[u8; 8] = b"LGPRIV1\0";
const PHOTO_MAGIC: &[u8; 8] = b"LGPHOTO1";

/// How much work a password takes: 64 MiB, three times over.
pub const COST: Cost = Cost { mem_kib: 64 * 1024, passes: 3 };

#[derive(Clone, Copy)]
pub struct Cost {
    pub mem_kib: u32,
    pub passes: u32,
}

/// Overwrite `b` so that the compiler can't leave it out.
pub fn erase(b: &mut [u8]) {
    for v in b {
        // SAFETY: a plain write to memory borrowed for it.
        unsafe { core::ptr::write_volatile(v, 0) };
    }
}

/// A key, overwritten when it is dropped.
#[derive(Clone)]
pub struct Key([u8; 32]);

impl Key {
    pub fn new(bytes: [u8; 32]) -> Key {
        Key(bytes)
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        erase(&mut self.0);
    }
}

/// Typed text, overwritten when it is dropped.
pub struct Secret(pub String);

impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: zero bytes are valid UTF-8.
        erase(unsafe { self.0.as_bytes_mut() });
    }
}

/// Encrypt a text of any kind (`what`). `nonce` is fresh random bytes.
pub fn seal_text(key: &Key, nonce: [u8; 24], plain: &[u8], what: &[u8]) -> Result<Vec<u8>, String> {
    XChaCha20Poly1305::new(&key.0.into()).encrypt(&nonce.into(), Payload { msg: plain, aad: what }).map_err(|_| String::from("Encryption failed."))
}

/// None: damaged, or of another key.
pub fn open_text(key: &Key, nonce: [u8; 24], sealed: &[u8], what: &[u8]) -> Option<Vec<u8>> {
    XChaCha20Poly1305::new(&key.0.into()).decrypt(&nonce.into(), Payload { msg: sealed, aad: what }).ok()
}

/// The password's key.
fn stretch(password: &[u8], salt: &[u8], cost: Cost) -> Result<Key, String> {
    // (The numbers come from a file: nothing beyond what this kernel can hold.)
    if !(8..=128 * 1024).contains(&cost.mem_kib) || !(1..=20).contains(&cost.passes) {
        return Err(String::from("The key file is damaged."));
    }
    let bad = |_| String::from("The password can't be used.");
    let params = Params::new(cost.mem_kib, cost.passes, 1, Some(32)).map_err(bad)?;
    let mut memory: Vec<Block> = Vec::new();
    memory.try_reserve_exact(params.block_count()).map_err(|_| String::from("Not enough free memory. Close some apps and try again."))?;
    memory.resize(params.block_count(), Block::new());
    let mut key = Key([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into_with_memory(password, salt, &mut key.0, &mut memory[..]).map_err(bad)?;
    Ok(key)
}

/// The key file for `master` and a password. `salt` and `nonce` are fresh random bytes.
pub fn key_file(master: &Key, password: &[u8], cost: Cost, salt: [u8; 16], nonce: [u8; 24]) -> Result<Vec<u8>, String> {
    let mut out = KEY_MAGIC.to_vec();
    out.extend_from_slice(&cost.mem_kib.to_le_bytes());
    out.extend_from_slice(&cost.passes.to_le_bytes());
    out.extend_from_slice(&salt);
    let key = stretch(password, &salt, cost)?;
    let sealed = XChaCha20Poly1305::new(&key.0.into()).encrypt(&nonce.into(), Payload { msg: &master.0, aad: &out }).map_err(|_| String::from("Encryption failed."))?;
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Does this look like a key file?
pub fn is_key_file(file: &[u8]) -> bool {
    file.len() == KEY_FILE && file.starts_with(KEY_MAGIC)
}

/// The master key in a key file; None: that isn't the password.
pub fn open_key_file(file: &[u8], password: &[u8]) -> Result<Option<Key>, String> {
    if !is_key_file(file) {
        return Err(String::from("The key file is damaged."));
    }
    let number = |at: usize| u32::from_le_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]);
    let key = stretch(password, &file[16..32], Cost { mem_kib: number(8), passes: number(12) })?;
    let nonce: [u8; 24] = file[32..56].try_into().unwrap_or([0; 24]);
    let Ok(mut plain) = XChaCha20Poly1305::new(&key.0.into()).decrypt(&nonce.into(), Payload { msg: &file[56..], aad: &file[..32] }) else { return Ok(None) };
    let master = plain[..].try_into().ok().map(Key);
    erase(&mut plain);
    Ok(master)
}

/// What a photo file says about its photo.
pub struct Head {
    /// The key of its pieces.
    key: Key,
    pub name: String,
    pub album: String,
    pub date: u16,
    pub time: u16,
    pub size: u64,
}

impl Head {
    pub fn new(key: [u8; 32], name: &str, album: &str, date: u16, time: u16, size: u64) -> Head {
        Head { key: Key(key), name: String::from(name), album: String::from(album), date, time, size }
    }

    /// How many pieces the photo has (an empty one: one, empty).
    pub fn pieces(&self) -> u64 {
        self.size.div_ceil(PIECE as u64).max(1)
    }

    /// Plain bytes in piece `k`.
    fn piece_len(&self, k: u64) -> usize {
        self.size.saturating_sub(k * PIECE as u64).min(PIECE as u64) as usize
    }

    /// How long the photo file is.
    pub fn file_len(&self) -> u64 {
        START as u64 + self.size + self.pieces() * TAG as u64
    }

    /// The start of the photo file. `nonce` is fresh random bytes.
    pub fn seal(&self, master: &Key, nonce: [u8; 24]) -> Result<Vec<u8>, String> {
        let mut plain = Vec::with_capacity(HEAD);
        plain.extend_from_slice(&self.key.0);
        plain.extend_from_slice(&self.size.to_le_bytes());
        for v in [self.date, self.time, self.name.len() as u16, self.album.len() as u16] {
            plain.extend_from_slice(&v.to_le_bytes());
        }
        plain.extend_from_slice(self.name.as_bytes());
        plain.extend_from_slice(self.album.as_bytes());
        if plain.len() > HEAD {
            return Err(String::from("Its name is too long."));
        }
        plain.resize(HEAD, 0);
        let sealed = XChaCha20Poly1305::new(&master.0.into()).encrypt(&nonce.into(), Payload { msg: &plain, aad: PHOTO_MAGIC });
        erase(&mut plain);
        let mut out = PHOTO_MAGIC.to_vec();
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed.map_err(|_| String::from("Encryption failed."))?);
        Ok(out)
    }

    /// Read the start of a photo file; None: not one, damaged, or of another key.
    pub fn open(master: &Key, start: &[u8]) -> Option<Head> {
        let start = start.get(..START).filter(|s| s.starts_with(PHOTO_MAGIC))?;
        let nonce: [u8; 24] = start[8..32].try_into().ok()?;
        let mut plain = XChaCha20Poly1305::new(&master.0.into()).decrypt(&nonce.into(), Payload { msg: &start[32..], aad: PHOTO_MAGIC }).ok()?;
        let head = (|| {
            let short = |at: usize| u16::from_le_bytes([plain[at], plain[at + 1]]);
            let (name, album) = (48 + short(44) as usize, 48 + short(44) as usize + short(46) as usize);
            let text = |b: &[u8]| core::str::from_utf8(b).ok().map(String::from);
            Some(Head {
                key: Key(plain[..32].try_into().ok()?),
                size: u64::from_le_bytes(plain[32..40].try_into().ok()?),
                date: short(40),
                time: short(42),
                name: text(plain.get(48..name)?)?,
                album: text(plain.get(name..album)?)?,
            })
        })();
        erase(&mut plain);
        head
    }

    fn nonce(&self, k: u64) -> [u8; 12] {
        let mut n = [0; 12];
        n[..8].copy_from_slice(&k.to_le_bytes());
        n[8] = (k + 1 == self.pieces()) as u8;
        n
    }

    /// Encrypt pieces from number `first` on: `plain` starts there and ends with a whole
    /// piece or with the photo.
    pub fn seal_pieces(&self, first: u64, plain: &[u8]) -> Result<Vec<u8>, String> {
        let cipher = ChaCha20Poly1305::new(&self.key.0.into());
        let mut out = Vec::with_capacity(plain.len() + plain.len().div_ceil(PIECE).max(1) * TAG);
        let mut rest = plain;
        let mut k = first;
        loop {
            let (now, later) = rest.split_at(rest.len().min(PIECE));
            if now.len() != self.piece_len(k) || k >= self.pieces() {
                return Err(String::from("The photo changed meanwhile."));
            }
            out.extend_from_slice(&cipher.encrypt(&self.nonce(k).into(), now).map_err(|_| String::from("Encryption failed."))?);
            (rest, k) = (later, k + 1);
            if rest.is_empty() {
                return Ok(out);
            }
        }
    }

    /// Decrypt whole pieces from number `first` on; None: they are damaged.
    pub fn open_pieces(&self, first: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        let cipher = ChaCha20Poly1305::new(&self.key.0.into());
        let mut out = vec![];
        out.try_reserve_exact(sealed.len()).ok()?;
        for (k, piece) in (first..).zip(sealed.chunks(PIECE + TAG)) {
            if k >= self.pieces() || piece.len() != self.piece_len(k) + TAG {
                return None;
            }
            out.extend_from_slice(&cipher.decrypt(&self.nonce(k).into(), piece).ok()?);
        }
        Some(out)
    }
}
