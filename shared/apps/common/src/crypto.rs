//! The cryptography WPA2-Personal needs: SHA-1, HMAC-SHA1, PBKDF2 (password -> PMK),
//! the 802.11 PRF (PMK -> PTK), and AES-128 with RFC 3394 key unwrap (group key).
//! Small, constant-size and allocation-light; the radio does the bulk (CCMP) encryption.

use alloc::vec::Vec;

pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut s = Sha1::new();
    s.update(data);
    s.finish()
}

fn sha1_block(h: &mut [u32; 5], block: &[u8]) {
    let mut w = [0u32; 80];
    for i in 0..16 {
        w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
    }
    for i in 16..80 {
        w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *h;
    for (i, &wi) in w.iter().enumerate() {
        let (f, k) = match i {
            0..=19 => ((b & c) | (!b & d), 0x5A827999),
            20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
            40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
            _ => (b ^ c ^ d, 0xCA62C1D6),
        };
        let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = t;
    }
    for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
        *x = x.wrapping_add(y);
    }
}

/// SHA-1 fed piece by piece (older Authenticode signatures, codesign.rs).
pub struct Sha1 {
    h: [u32; 5],
    part: [u8; 64],
    fill: usize,
    len: u64,
}

impl Sha1 {
    pub fn new() -> Self {
        Sha1 { h: [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0], part: [0; 64], fill: 0, len: 0 }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        if self.fill > 0 {
            let n = (64 - self.fill).min(data.len());
            self.part[self.fill..self.fill + n].copy_from_slice(&data[..n]);
            self.fill += n;
            data = &data[n..];
            if self.fill < 64 {
                return;
            }
            let p = self.part;
            sha1_block(&mut self.h, &p);
            self.fill = 0;
        }
        let full = data.len() / 64 * 64;
        for b in data[..full].chunks_exact(64) {
            sha1_block(&mut self.h, b);
        }
        let rest = &data[full..];
        self.part[..rest.len()].copy_from_slice(rest);
        self.fill = rest.len();
    }

    pub fn finish(self) -> [u8; 20] {
        let mut tail = [0u8; 128];
        tail[..self.fill].copy_from_slice(&self.part[..self.fill]);
        tail[self.fill] = 0x80;
        let n = if self.fill < 56 { 64 } else { 128 };
        tail[n - 8..n].copy_from_slice(&(self.len * 8).to_be_bytes());
        let mut h = self.h;
        for b in tail[..n].chunks_exact(64) {
            sha1_block(&mut h, b);
        }
        let mut out = [0u8; 20];
        for (i, v) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }
}

pub fn hmac_sha1(key: &[u8], parts: &[&[u8]]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..20].copy_from_slice(&sha1(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    for p in parts {
        inner.extend_from_slice(p);
    }
    let ih = sha1(&inner);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&ih);
    sha1(&outer)
}

/// WPA2 passphrase -> 32-byte PMK: PBKDF2-HMAC-SHA1, 4096 rounds, salt = SSID.
pub fn wpa_pmk(passphrase: &[u8], ssid: &[u8]) -> [u8; 32] {
    let mut pmk = [0u8; 32];
    for block in 1..=2u32 {
        let mut salt = ssid.to_vec();
        salt.extend_from_slice(&block.to_be_bytes());
        let mut u = hmac_sha1(passphrase, &[&salt]);
        let mut t = u;
        for _ in 1..4096 {
            u = hmac_sha1(passphrase, &[&u]);
            for (x, y) in t.iter_mut().zip(u.iter()) {
                *x ^= y;
            }
        }
        let off = (block as usize - 1) * 20;
        let n = (32 - off).min(20);
        pmk[off..off + n].copy_from_slice(&t[..n]);
    }
    pmk
}

/// IEEE 802.11 PRF-n (HMAC-SHA1 based), `len` bytes.
pub fn prf(key: &[u8], label: &[u8], data: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0u8;
    while out.len() < len {
        out.extend_from_slice(&hmac_sha1(key, &[label, &[0], data, &[i]]));
        i += 1;
    }
    out.truncate(len);
    out
}

// ---- AES-128 (encryption only; key unwrap uses the inverse cipher below) ----

const SBOX: [u8; 256] = {
    let mut s = [0u8; 256];
    // Build the AES S-box from the GF(2^8) inverse and the affine transform.
    let mut p: u8 = 1;
    let mut q: u8 = 1;
    loop {
        // p = p * 3
        p = p ^ (p << 1) ^ if p & 0x80 != 0 { 0x1b } else { 0 };
        // q = q / 3
        q ^= q << 1;
        q ^= q << 2;
        q ^= q << 4;
        if q & 0x80 != 0 {
            q ^= 0x09;
        }
        let x = q ^ q.rotate_left(1) ^ q.rotate_left(2) ^ q.rotate_left(3) ^ q.rotate_left(4);
        s[p as usize] = x ^ 0x63;
        if p == 1 {
            break;
        }
    }
    s[0] = 0x63;
    s
};

const INV_SBOX: [u8; 256] = {
    let mut inv = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        inv[SBOX[i] as usize] = i as u8;
        i += 1;
    }
    inv
};

fn xtime(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 != 0 { 0x1b } else { 0 }
}

fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0;
    while b != 0 {
        if b & 1 != 0 {
            r ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    r
}

fn expand_key(key: &[u8; 16]) -> [[u8; 16]; 11] {
    let mut w = [[0u8; 4]; 44];
    for i in 0..4 {
        w[i].copy_from_slice(&key[i * 4..i * 4 + 4]);
    }
    let mut rcon = 1u8;
    for i in 4..44 {
        let mut t = w[i - 1];
        if i % 4 == 0 {
            t = [SBOX[t[1] as usize] ^ rcon, SBOX[t[2] as usize], SBOX[t[3] as usize], SBOX[t[0] as usize]];
            rcon = xtime(rcon);
        }
        for j in 0..4 {
            w[i][j] = w[i - 4][j] ^ t[j];
        }
    }
    let mut rk = [[0u8; 16]; 11];
    for r in 0..11 {
        for c in 0..4 {
            rk[r][c * 4..c * 4 + 4].copy_from_slice(&w[r * 4 + c]);
        }
    }
    rk
}

#[allow(dead_code)] // used by the tests; key unwrap needs only decryption
pub fn aes128_encrypt(key: &[u8; 16], block: &mut [u8; 16]) {
    aes128_encrypt_rk(&expand_key(key), block);
}

/// The round keys for `aes128_encrypt_rk` (expand once, encrypt many blocks).
pub fn aes128_round_keys(key: &[u8; 16]) -> [[u8; 16]; 11] {
    expand_key(key)
}

pub fn aes128_encrypt_rk(rk: &[[u8; 16]; 11], block: &mut [u8; 16]) {
    for i in 0..16 {
        block[i] ^= rk[0][i];
    }
    for round in 1..11 {
        for b in block.iter_mut() {
            *b = SBOX[*b as usize];
        }
        // shift rows (column-major state: byte r + 4c)
        let s = *block;
        for c in 0..4 {
            for r in 0..4 {
                block[r + 4 * c] = s[r + 4 * ((c + r) % 4)];
            }
        }
        if round != 10 {
            for c in 0..4 {
                let col = [block[4 * c], block[4 * c + 1], block[4 * c + 2], block[4 * c + 3]];
                for r in 0..4 {
                    block[4 * c + r] = gmul(col[r], 2) ^ gmul(col[(r + 1) % 4], 3) ^ col[(r + 2) % 4] ^ col[(r + 3) % 4];
                }
            }
        }
        for i in 0..16 {
            block[i] ^= rk[round][i];
        }
    }
}

pub fn aes128_decrypt(key: &[u8; 16], block: &mut [u8; 16]) {
    let rk = expand_key(key);
    for i in 0..16 {
        block[i] ^= rk[10][i];
    }
    for round in (0..10).rev() {
        // inverse shift rows
        let s = *block;
        for c in 0..4 {
            for r in 0..4 {
                block[r + 4 * ((c + r) % 4)] = s[r + 4 * c];
            }
        }
        for b in block.iter_mut() {
            *b = INV_SBOX[*b as usize];
        }
        for i in 0..16 {
            block[i] ^= rk[round][i];
        }
        if round != 0 {
            for c in 0..4 {
                let col = [block[4 * c], block[4 * c + 1], block[4 * c + 2], block[4 * c + 3]];
                for r in 0..4 {
                    block[4 * c + r] = gmul(col[r], 14)
                        ^ gmul(col[(r + 1) % 4], 11)
                        ^ gmul(col[(r + 2) % 4], 13)
                        ^ gmul(col[(r + 3) % 4], 9);
                }
            }
        }
    }
}

/// RFC 3394 AES key unwrap. None if the integrity check fails.
pub fn aes_key_unwrap(kek: &[u8; 16], wrapped: &[u8]) -> Option<Vec<u8>> {
    if wrapped.len() < 24 || wrapped.len() % 8 != 0 {
        return None;
    }
    let n = wrapped.len() / 8 - 1;
    let mut a: [u8; 8] = wrapped[..8].try_into().unwrap();
    let mut r: Vec<[u8; 8]> = wrapped[8..].chunks(8).map(|c| c.try_into().unwrap()).collect();
    for j in (0..6).rev() {
        for i in (1..=n).rev() {
            let t = (n * j + i) as u64;
            let mut b = [0u8; 16];
            for (k, x) in t.to_be_bytes().iter().enumerate() {
                b[k] = a[k] ^ x;
            }
            b[8..].copy_from_slice(&r[i - 1]);
            aes128_decrypt(kek, &mut b);
            a.copy_from_slice(&b[..8]);
            r[i - 1].copy_from_slice(&b[8..]);
        }
    }
    if a != [0xa6; 8] {
        return None;
    }
    Some(r.concat())
}

/// HMAC-SHA1 truncated to 16 bytes: the EAPOL-Key MIC for key descriptor version 2.
pub fn eapol_mic(kck: &[u8], frame: &[u8]) -> [u8; 16] {
    hmac_sha1(kck, &[frame])[..16].try_into().unwrap()
}

/// Does the CPU make random numbers? (Without it `random32` can be guessed.)
pub fn has_random() -> bool {
    core::arch::x86_64::__cpuid(1).ecx & (1 << 30) != 0
}

/// 32 random bytes: the CPU's RDRAND when it has one, mixed with timer readings.
pub fn random32() -> [u8; 32] {
    let has_rdrand = has_random();
    let mut seed = Vec::new();
    for _ in 0..16 {
        if has_rdrand {
            let (v, ok): (u64, u8);
            // SAFETY: CPUID said RDRAND is there; it only writes the named registers.
            unsafe { core::arch::asm!("rdrand {v}", "setc {ok}", v = out(reg) v, ok = out(reg_byte) ok, options(nomem, nostack)) };
            if ok != 0 {
                seed.extend_from_slice(&v.to_le_bytes());
            }
        }
        // SAFETY: every x86_64 processor has this counter; it is only read.
        seed.extend_from_slice(&unsafe { core::arch::x86_64::_rdtsc() }.to_le_bytes());
    }
    let mut out = [0u8; 32];
    seed.push(0);
    out[..20].copy_from_slice(&sha1(&seed));
    *seed.last_mut().unwrap() = 1;
    out[20..].copy_from_slice(&sha1(&seed)[..12]);
    out
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
    0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
    0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
    0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
    0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
    0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

fn sha256_block(h: &mut [u32; 8], b: &[u8]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let [mut a, mut b2, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b2) ^ (a & c) ^ (b2 & c);
        let t2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b2;
        b2 = a;
        a = t1.wrapping_add(t2);
    }
    for (x, y) in h.iter_mut().zip([a, b2, c, d, e, f, g, hh]) {
        *x = x.wrapping_add(y);
    }
}

/// SHA-256 fed piece by piece: a file hashed while it streams in (a big download
/// checked by the malware scanner without holding it all in memory).
pub struct Sha256 {
    h: [u32; 8],
    part: [u8; 64],
    fill: usize,
    len: u64,
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 { h: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19], part: [0; 64], fill: 0, len: 0 }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        if self.fill > 0 {
            let n = (64 - self.fill).min(data.len());
            self.part[self.fill..self.fill + n].copy_from_slice(&data[..n]);
            self.fill += n;
            data = &data[n..];
            if self.fill < 64 {
                return;
            }
            let p = self.part;
            sha256_block(&mut self.h, &p);
            self.fill = 0;
        }
        let full = data.len() / 64 * 64;
        for b in data[..full].chunks_exact(64) {
            sha256_block(&mut self.h, b);
        }
        let rest = &data[full..];
        self.part[..rest.len()].copy_from_slice(rest);
        self.fill = rest.len();
    }

    pub fn finish(mut self) -> [u8; 32] {
        // The rest, 0x80, zeros, and the length in bits: one or two more blocks.
        let mut tail = [0u8; 128];
        tail[..self.fill].copy_from_slice(&self.part[..self.fill]);
        tail[self.fill] = 0x80;
        let n = if self.fill < 56 { 64 } else { 128 };
        tail[n - 8..n].copy_from_slice(&(self.len * 8).to_be_bytes());
        for b in tail[..n].chunks_exact(64) {
            sha256_block(&mut self.h, b);
        }
        let mut out = [0u8; 32];
        for (i, v) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }
}

/// SHA-256 of `data` (FIPS 180-4), in one go and without copying it: the malware
/// scanner (malscan.rs) hashes whole programs and installers with it.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut s = Sha256::new();
    s.update(data);
    s.finish()
}

const SHA512_K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc, 0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2, 0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65, 0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4, 0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df, 0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30, 0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8, 0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec, 0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178, 0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c, 0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

#[allow(dead_code)] // for apps/scanner
fn sha512_block(h: &mut [u64; 8], b: &[u8]) {
    let mut w = [0u64; 80];
    for i in 0..16 {
        w[i] = u64::from_be_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
    }
    for i in 16..80 {
        let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
        let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let [mut a, mut bb, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..80 {
        let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA512_K[i]).wrapping_add(w[i]);
        let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
        let maj = (a & bb) ^ (a & c) ^ (bb & c);
        let t2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = bb;
        bb = a;
        a = t1.wrapping_add(t2);
    }
    for (x, y) in h.iter_mut().zip([a, bb, c, d, e, f, g, hh]) {
        *x = x.wrapping_add(y);
    }
}

/// SHA-512, or SHA-384 (the same with other starting values, cut to 48 bytes), fed
/// piece by piece: Authenticode signatures and certificates that use them (codesign.rs).
#[allow(dead_code)]
pub struct Sha512 {
    h: [u64; 8],
    part: [u8; 128],
    fill: usize,
    len: u64,
    out: usize,
}

#[allow(dead_code)]
impl Sha512 {
    pub fn new() -> Self {
        Sha512 {
            h: [0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179],
            part: [0; 128],
            fill: 0,
            len: 0,
            out: 64,
        }
    }

    pub fn new384() -> Self {
        Sha512 {
            h: [0xcbbb9d5dc1059ed8, 0x629a292a367cd507, 0x9159015a3070dd17, 0x152fecd8f70e5939, 0x67332667ffc00b31, 0x8eb44a8768581511, 0xdb0c2e0d64f98fa7, 0x47b5481dbefa4fa4],
            part: [0; 128],
            fill: 0,
            len: 0,
            out: 48,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        if self.fill > 0 {
            let n = (128 - self.fill).min(data.len());
            self.part[self.fill..self.fill + n].copy_from_slice(&data[..n]);
            self.fill += n;
            data = &data[n..];
            if self.fill < 128 {
                return;
            }
            let p = self.part;
            sha512_block(&mut self.h, &p);
            self.fill = 0;
        }
        let full = data.len() / 128 * 128;
        for b in data[..full].chunks_exact(128) {
            sha512_block(&mut self.h, b);
        }
        let rest = &data[full..];
        self.part[..rest.len()].copy_from_slice(rest);
        self.fill = rest.len();
    }

    /// The digest: 64 bytes (SHA-512) or 48 (SHA-384).
    pub fn finish(self) -> Vec<u8> {
        let mut tail = [0u8; 256];
        tail[..self.fill].copy_from_slice(&self.part[..self.fill]);
        tail[self.fill] = 0x80;
        let n = if self.fill < 112 { 128 } else { 256 };
        tail[n - 16..n].copy_from_slice(&((self.len as u128) * 8).to_be_bytes());
        let mut h = self.h;
        for b in tail[..n].chunks_exact(128) {
            sha512_block(&mut h, b);
        }
        let mut out: Vec<u8> = h.iter().flat_map(|v| v.to_be_bytes()).collect();
        out.truncate(self.out);
        out
    }
}
