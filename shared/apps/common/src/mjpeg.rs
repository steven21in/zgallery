//! Motion JPEG video: a small baseline JPEG encoder and decoder (for the files we
//! write ourselves: 8-bit, 4:2:0, the standard Huffman tables) and the AVI file
//! around the frames, as the Camera app records them.
//!
//! Integer arithmetic only.

use alloc::vec;
use alloc::vec::Vec;

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29,
    22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const LUMA_Q: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109,
    103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const CHROMA_Q: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

// The standard Huffman tables (JPEG Annex K): code counts per length, then symbols.
const DC_L_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_L_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_C_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_C_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_L_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_L_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23,
    0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a,
    0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
    0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94,
    0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2,
    0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8,
    0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];
const AC_C_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const AC_C_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1,
    0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63,
    0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92,
    0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9,
    0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7,
    0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

/// cos((2x+1)uπ/16) × C(u) × 2^13, C(0) = 1/√2 (the 1/2 of the 8-point DCT is in the shifts).
const COS: [[i32; 8]; 8] = {
    // Precomputed: round(8192 * c(u) * cos((2x+1) u pi / 16)).
    [
        [5793, 5793, 5793, 5793, 5793, 5793, 5793, 5793],
        [8035, 6811, 4551, 1598, -1598, -4551, -6811, -8035],
        [7568, 3135, -3135, -7568, -7568, -3135, 3135, 7568],
        [6811, -1598, -8035, -4551, 4551, 8035, 1598, -6811],
        [5793, -5793, -5793, 5793, 5793, -5793, -5793, 5793],
        [4551, -8035, 1598, 6811, -6811, -1598, 8035, -4551],
        [3135, -7568, 7568, -3135, -3135, 7568, -7568, 3135],
        [1598, -4551, 6811, -8035, 8035, -6811, 4551, -1598],
    ]
};

/// Forward DCT of a block of samples (level-shifted, -128..127), giving
/// coefficients in natural order, scaled like the JPEG spec (DC = 8 × mean).
fn fdct(b: &[i32; 64], out: &mut [i32; 64]) {
    let mut tmp = [0i32; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut s = 0i32;
            for x in 0..8 {
                s += b[y * 8 + x] * COS[u][x];
            }
            tmp[y * 8 + u] = s >> 11; // the 1/2 of the transform, kept 2^3 larger
        }
    }
    for u in 0..8 {
        for v in 0..8 {
            let mut s = 0i64;
            for y in 0..8 {
                s += tmp[y * 8 + u] as i64 * COS[v][y] as i64;
            }
            out[v * 8 + u] = ((s + (1 << 16)) >> 17) as i32; // / 2^13 / 2 / 2^3
        }
    }
}

/// Inverse of `fdct`: coefficients (natural order) back to samples (-128..127 + noise).
fn idct(c: &[i32; 64], out: &mut [i32; 64]) {
    let mut tmp = [0i32; 64];
    for v in 0..8 {
        for x in 0..8 {
            let mut s = 0i32;
            for u in 0..8 {
                s += c[v * 8 + u] * COS[u][x];
            }
            tmp[v * 8 + x] = s >> 11;
        }
    }
    for x in 0..8 {
        for y in 0..8 {
            let mut s = 0i64;
            for v in 0..8 {
                s += tmp[v * 8 + x] as i64 * COS[v][y] as i64;
            }
            out[y * 8 + x] = ((s + (1 << 16)) >> 17) as i32;
        }
    }
}

fn scaled_table(base: &[u16; 64], quality: u32) -> [u8; 64] {
    let q = quality.clamp(1, 100);
    let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let mut t = [0u8; 64];
    for i in 0..64 {
        t[i] = ((base[i] as u32 * scale + 50) / 100).clamp(1, 255) as u8;
    }
    t
}

/// Code (and length) of each symbol, from a table in the DHT form.
fn huff_codes(bits: &[u8; 16], vals: &[u8]) -> [(u16, u8); 256] {
    let mut out = [(0u16, 0u8); 256];
    let mut code = 0u16;
    let mut k = 0;
    for len in 1..=16u8 {
        for _ in 0..bits[len as usize - 1] {
            out[vals[k] as usize] = (code, len);
            code += 1;
            k += 1;
        }
        code <<= 1;
    }
    out
}

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl BitWriter {
    fn put(&mut self, code: u32, len: u32) {
        self.acc = (self.acc << len) | (code & ((1 << len) - 1));
        self.n += len;
        while self.n >= 8 {
            let b = (self.acc >> (self.n - 8)) as u8;
            self.out.push(b);
            if b == 0xFF {
                self.out.push(0);
            }
            self.n -= 8;
        }
        self.acc &= (1 << self.n) - 1;
    }
    fn flush(&mut self) {
        if self.n > 0 {
            let pad = 8 - self.n;
            self.put((1 << pad) - 1, pad);
        }
    }
}

fn magnitude(v: i32) -> (u32, u32) {
    let a = v.unsigned_abs();
    let size = 32 - a.leading_zeros();
    let bits = if v < 0 { (v - 1) as u32 } else { v as u32 };
    (size, bits)
}

/// Encoder state reused from frame to frame.
pub struct Encoder {
    q: [[u8; 64]; 2],
    dc: [[(u16, u8); 256]; 2],
    ac: [[(u16, u8); 256]; 2],
    header: Vec<u8>,
    w: usize,
    h: usize,
}

impl Encoder {
    /// For `w` x `h` pictures (multiples of 16), `quality` 1..100.
    pub fn new(w: usize, h: usize, quality: u32) -> Encoder {
        let q = [scaled_table(&LUMA_Q, quality), scaled_table(&CHROMA_Q, quality)];
        let mut hd = vec![0xFF, 0xD8];
        // DQT
        hd.extend_from_slice(&[0xFF, 0xDB, 0x00, 132]);
        for (i, t) in q.iter().enumerate() {
            hd.push(i as u8);
            for k in 0..64 {
                hd.push(t[ZIGZAG[k]]);
            }
        }
        // SOF0: 8 bits, h, w, 3 components: Y 2x2, Cb 1x1, Cr 1x1.
        hd.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        // DHT: the four standard tables.
        for (class_id, bits, vals) in [(0x00u8, &DC_L_BITS, &DC_L_VALS[..]), (0x10, &AC_L_BITS, &AC_L_VALS[..]), (0x01, &DC_C_BITS, &DC_C_VALS[..]), (0x11, &AC_C_BITS, &AC_C_VALS[..])] {
            let len = 2 + 1 + 16 + vals.len();
            hd.extend_from_slice(&[0xFF, 0xC4, (len >> 8) as u8, len as u8, class_id]);
            hd.extend_from_slice(bits);
            hd.extend_from_slice(vals);
        }
        // SOS
        hd.extend_from_slice(&[0xFF, 0xDA, 0, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);
        Encoder {
            q,
            dc: [huff_codes(&DC_L_BITS, &DC_L_VALS), huff_codes(&DC_C_BITS, &DC_C_VALS)],
            ac: [huff_codes(&AC_L_BITS, &AC_L_VALS), huff_codes(&AC_C_BITS, &AC_C_VALS)],
            header: hd,
            w,
            h,
        }
    }

    fn block(&self, bw: &mut BitWriter, b: &[i32; 64], t: usize, pred: &mut i32) {
        let mut c = [0i32; 64];
        fdct(b, &mut c);
        let q = &self.q[t];
        let mut z = [0i32; 64];
        for k in 0..64 {
            let v = c[ZIGZAG[k]];
            let d = q[ZIGZAG[k]] as i32;
            z[k] = if v >= 0 { (v + d / 2) / d } else { -((-v + d / 2) / d) };
        }
        let diff = z[0] - *pred;
        *pred = z[0];
        let (s, bits) = magnitude(diff);
        let (code, len) = self.dc[t][s as usize];
        bw.put(code as u32, len as u32);
        if s > 0 {
            bw.put(bits, s);
        }
        let mut run = 0;
        for k in 1..64 {
            if z[k] == 0 {
                run += 1;
                continue;
            }
            while run > 15 {
                let (code, len) = self.ac[t][0xF0];
                bw.put(code as u32, len as u32);
                run -= 16;
            }
            let (s, bits) = magnitude(z[k]);
            let (code, len) = self.ac[t][(run << 4 | s) as usize];
            bw.put(code as u32, len as u32);
            bw.put(bits, s);
            run = 0;
        }
        if run > 0 {
            let (code, len) = self.ac[t][0x00];
            bw.put(code as u32, len as u32);
        }
    }

    /// One picture: `px` 0xRRGGBB rows of `stride` pixels, the top-left `w` x `h` used.
    pub fn encode(&self, px: &[u32], stride: usize) -> Vec<u8> {
        let mut bw = BitWriter { out: Vec::with_capacity(self.w * self.h / 4), acc: 0, n: 0 };
        bw.out.extend_from_slice(&self.header);
        let mut pred = [0i32; 3];
        let (mut yb, mut cb, mut cr) = ([[0i32; 64]; 4], [0i32; 64], [0i32; 64]);
        for my in (0..self.h).step_by(16) {
            for mx in (0..self.w).step_by(16) {
                cb.fill(0);
                cr.fill(0);
                for dy in 0..16 {
                    let row = &px[(my + dy) * stride + mx..];
                    for dx in 0..16 {
                        let v = row[dx];
                        let (r, g, b) = ((v >> 16 & 0xFF) as i32, (v >> 8 & 0xFF) as i32, (v & 0xFF) as i32);
                        let y = (19595 * r + 38470 * g + 7471 * b + 32768) >> 16;
                        yb[(dy / 8) * 2 + dx / 8][(dy % 8) * 8 + dx % 8] = y - 128;
                        let k = (dy / 2) * 8 + dx / 2;
                        cb[k] += (-11059 * r - 21709 * g + 32768 * b) >> 16;
                        cr[k] += (32768 * r - 27439 * g - 5329 * b) >> 16;
                    }
                }
                for k in 0..64 {
                    cb[k] = (cb[k] + 2) >> 2;
                    cr[k] = (cr[k] + 2) >> 2;
                }
                for b in &yb {
                    self.block(&mut bw, b, 0, &mut pred[0]);
                }
                self.block(&mut bw, &cb, 1, &mut pred[1]);
                self.block(&mut bw, &cr, 1, &mut pred[2]);
            }
        }
        bw.flush();
        bw.out.extend_from_slice(&[0xFF, 0xD9]);
        bw.out
    }
}

// ---- decoding (our own files) ----

struct Huff {
    /// (code, length) -> symbol, by length: first code and index of each length.
    min: [i32; 17],
    max: [i32; 17],
    idx: [usize; 17],
    vals: Vec<u8>,
}

fn huff_table(bits: &[u8], vals: &[u8]) -> Huff {
    let mut h = Huff { min: [0; 17], max: [-1; 17], idx: [0; 17], vals: vals.to_vec() };
    let (mut code, mut k) = (0i32, 0usize);
    for len in 1..=16 {
        let n = bits[len - 1] as usize;
        h.idx[len] = k;
        h.min[len] = code;
        code += n as i32;
        k += n;
        h.max[len] = if n > 0 { code - 1 } else { -1 };
        code <<= 1;
    }
    h
}

struct BitReader<'a> {
    d: &'a [u8],
    p: usize,
    acc: u32,
    n: u32,
}

impl BitReader<'_> {
    fn bit(&mut self) -> Option<u32> {
        if self.n == 0 {
            let b = *self.d.get(self.p)?;
            self.p += 1;
            if b == 0xFF {
                let nx = *self.d.get(self.p)?;
                if nx != 0 {
                    return None; // a marker: the data ended
                }
                self.p += 1;
            }
            self.acc = b as u32;
            self.n = 8;
        }
        self.n -= 1;
        Some(self.acc >> self.n & 1)
    }
    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | self.bit()?;
        }
        Some(v)
    }
    fn symbol(&mut self, h: &Huff) -> Option<u8> {
        let mut code = 0i32;
        for len in 1..=16 {
            code = code << 1 | self.bit()? as i32;
            if h.max[len] >= code && code >= h.min[len] && h.max[len] >= 0 {
                return h.vals.get(h.idx[len] + (code - h.min[len]) as usize).copied();
            }
        }
        None
    }
}

fn extend(v: u32, s: u32) -> i32 {
    if s == 0 {
        0
    } else if v < 1 << (s - 1) {
        v as i32 - (1 << s) + 1
    } else {
        v as i32
    }
}

/// Decode a baseline 4:2:0 JPEG (as `Encoder` writes them) to 0xRRGGBB, at 1/`shrink`
/// size (1: full, 8: one pixel per block, from the DC alone; fast).
pub fn decode(data: &[u8], shrink: usize) -> Option<(usize, usize, Vec<u32>)> {
    let mut q = [[0u16; 64]; 4];
    let mut hts: [Option<Huff>; 8] = Default::default();
    let (mut w, mut h) = (0usize, 0usize);
    let mut comps: Vec<(u8, u8, u8)> = Vec::new(); // id, sampling, q table
    let mut p = 2;
    if data.get(0..2)? != [0xFF, 0xD8] {
        return None;
    }
    let scan_at;
    let mut scan_tables: Vec<(u8, u8)> = Vec::new();
    loop {
        if *data.get(p)? != 0xFF {
            return None;
        }
        let m = *data.get(p + 1)?;
        let len = (*data.get(p + 2)? as usize) << 8 | *data.get(p + 3)? as usize;
        let seg = data.get(p + 4..p + 2 + len)?;
        match m {
            0xDB => {
                let mut s = seg;
                while s.len() >= 65 {
                    let id = (s[0] & 3) as usize;
                    for k in 0..64 {
                        q[id][ZIGZAG[k]] = s[1 + k] as u16;
                    }
                    s = &s[65..];
                }
            }
            0xC0 => {
                h = (seg[1] as usize) << 8 | seg[2] as usize;
                w = (seg[3] as usize) << 8 | seg[4] as usize;
                for c in 0..seg[5] as usize {
                    comps.push((seg[6 + c * 3], seg[7 + c * 3], seg[8 + c * 3]));
                }
            }
            0xC4 => {
                let mut s = seg;
                while s.len() > 17 {
                    let tc = s[0];
                    let n: usize = s[1..17].iter().map(|&b| b as usize).sum();
                    let t = huff_table(&s[1..17], s.get(17..17 + n)?);
                    hts[((tc >> 4) * 4 + (tc & 3)) as usize] = Some(t);
                    s = &s[17 + n..];
                }
            }
            0xDA => {
                for c in 0..seg[0] as usize {
                    scan_tables.push((seg[1 + c * 2], seg[2 + c * 2]));
                }
                scan_at = p + 2 + len;
                break;
            }
            0xD9 => return None,
            _ => {}
        }
        p += 2 + len;
    }
    if comps.len() != 3 || comps[0].1 != 0x22 || w == 0 || h == 0 || scan_tables.len() != 3 {
        return None;
    }
    let shrink = if shrink >= 8 { 8 } else { 1 };
    let (ow, oh) = (w / shrink, h / shrink);
    let mut out = vec![0u32; ow * oh];
    let mut br = BitReader { d: &data[scan_at..], p: 0, acc: 0, n: 0 };
    let mut pred = [0i32; 3];
    let mut blocks = [[0i32; 64]; 6];
    let mut coef = [0i32; 64];
    for my in (0..h).step_by(16) {
        for mx in (0..w).step_by(16) {
            for (bi, blk) in blocks.iter_mut().enumerate() {
                let ci = if bi < 4 { 0 } else { bi - 3 };
                let (dc_t, ac_t) = (scan_tables[ci].1 >> 4, scan_tables[ci].1 & 3);
                let qt = &q[comps[ci].2 as usize & 3];
                coef.fill(0);
                let s = br.symbol(hts[dc_t as usize].as_ref()?)? as u32;
                let diff = extend(br.bits(s)?, s);
                pred[ci] += diff;
                coef[0] = pred[ci] * qt[0] as i32;
                let mut k = 1;
                while k < 64 {
                    let rs = br.symbol(hts[4 + ac_t as usize].as_ref()?)?;
                    let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
                    if s == 0 {
                        if r == 15 {
                            k += 16;
                            continue;
                        }
                        break;
                    }
                    k += r;
                    if k > 63 {
                        return None;
                    }
                    let z = ZIGZAG[k];
                    coef[z] = extend(br.bits(s)?, s) * qt[z] as i32;
                    k += 1;
                }
                if shrink == 8 {
                    blk[0] = (coef[0] + 4) / 8;
                } else {
                    idct(&coef, blk);
                }
            }
            // Colour.
            let clamp = |v: i32| v.clamp(0, 255) as u32;
            if shrink == 8 {
                for k in 0..4 {
                    let (x, y) = (mx / 8 + k % 2, my / 8 + k / 2);
                    if x < ow && y < oh {
                        let (yy, cb, cr) = (blocks[k][0] + 128, blocks[4][0], blocks[5][0]);
                        out[y * ow + x] = ycc(yy, cb, cr, clamp);
                    }
                }
                continue;
            }
            for dy in 0..16 {
                for dx in 0..16 {
                    let (x, y) = (mx + dx, my + dy);
                    if x >= ow || y >= oh {
                        continue;
                    }
                    let yy = blocks[(dy / 8) * 2 + dx / 8][(dy % 8) * 8 + dx % 8] + 128;
                    let k = (dy / 2) * 8 + dx / 2;
                    out[y * ow + x] = ycc(yy, blocks[4][k], blocks[5][k], clamp);
                }
            }
        }
    }
    Some((ow, oh, out))
}

fn ycc(y: i32, cb: i32, cr: i32, clamp: impl Fn(i32) -> u32) -> u32 {
    let r = y + ((91881 * cr) >> 16);
    let g = y - ((22554 * cb + 46802 * cr) >> 16);
    let b = y + ((116130 * cb) >> 16);
    clamp(r) << 16 | clamp(g) << 8 | clamp(b)
}

// ---- AVI ----

fn le32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn le16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// An AVI file of MJPEG `frames` (`w` x `h`), `us_per_frame` apart. No sound.
#[allow(dead_code)]
pub fn avi(frames: &[Vec<u8>], w: u32, h: u32, us_per_frame: u32) -> Vec<u8> {
    let (head, chunks, tail) = avi_layout(frames, w, h, us_per_frame);
    let mut v = head;
    for (c, f) in chunks.iter().zip(frames) {
        v.extend_from_slice(c);
        v.extend_from_slice(f);
        if f.len() & 1 == 1 {
            v.push(0);
        }
    }
    v.extend_from_slice(&tail);
    v
}

/// The AVI around `frames`, without copying them: the file is `head`, then for each
/// frame its 8-byte chunk header, the frame, and a 0 byte if its length is odd, then
/// `tail`.
pub fn avi_layout(frames: &[Vec<u8>], w: u32, h: u32, us_per_frame: u32) -> (Vec<u8>, Vec<[u8; 8]>, Vec<u8>) {
    let n = frames.len() as u32;
    let biggest = frames.iter().map(|f| f.len()).max().unwrap_or(0) as u32;
    let movi_len: usize = frames.iter().map(|f| 8 + f.len() + (f.len() & 1)).sum();
    let mut v = Vec::with_capacity(512);
    v.extend_from_slice(b"RIFF");
    le32(&mut v, 0); // fixed below
    v.extend_from_slice(b"AVI ");
    // hdrl
    v.extend_from_slice(b"LIST");
    le32(&mut v, 4 + 8 + 56 + 8 + 4 + 8 + 56 + 8 + 40);
    v.extend_from_slice(b"hdrl");
    v.extend_from_slice(b"avih");
    le32(&mut v, 56);
    for x in [us_per_frame, biggest.saturating_mul(1_000_000 / us_per_frame.max(1)), 0, 0x10, n, 0, 1, biggest, w, h, 0, 0, 0, 0] {
        le32(&mut v, x);
    }
    v.extend_from_slice(b"LIST");
    le32(&mut v, 4 + 8 + 56 + 8 + 40);
    v.extend_from_slice(b"strl");
    v.extend_from_slice(b"strh");
    le32(&mut v, 56);
    v.extend_from_slice(b"vidsMJPG");
    le32(&mut v, 0); // flags
    le32(&mut v, 0); // priority, language
    le32(&mut v, 0); // initial frames
    le32(&mut v, us_per_frame); // scale
    le32(&mut v, 1_000_000); // rate: fps = rate / scale
    le32(&mut v, 0); // start
    le32(&mut v, n); // length
    le32(&mut v, biggest); // buffer size
    le32(&mut v, u32::MAX); // quality
    le32(&mut v, 0); // sample size
    le16(&mut v, 0);
    le16(&mut v, 0);
    le16(&mut v, w as u16);
    le16(&mut v, h as u16);
    v.extend_from_slice(b"strf");
    le32(&mut v, 40);
    le32(&mut v, 40);
    le32(&mut v, w);
    le32(&mut v, h);
    le16(&mut v, 1);
    le16(&mut v, 24);
    v.extend_from_slice(b"MJPG");
    le32(&mut v, w * h * 3);
    for _ in 0..4 {
        le32(&mut v, 0);
    }
    // movi
    v.extend_from_slice(b"LIST");
    le32(&mut v, 4 + movi_len as u32);
    v.extend_from_slice(b"movi");
    let mut chunks = Vec::with_capacity(frames.len());
    let mut tail = Vec::with_capacity(8 + frames.len() * 16);
    tail.extend_from_slice(b"idx1");
    le32(&mut tail, n * 16);
    let mut off = 4u32; // from the "movi" tag
    for f in frames {
        let mut c = [0u8; 8];
        c[..4].copy_from_slice(b"00dc");
        c[4..].copy_from_slice(&(f.len() as u32).to_le_bytes());
        chunks.push(c);
        tail.extend_from_slice(b"00dc");
        le32(&mut tail, 0x10); // key frame
        le32(&mut tail, off);
        le32(&mut tail, f.len() as u32);
        off += 8 + f.len() as u32 + (f.len() & 1) as u32;
    }
    let total = (v.len() - 8 + movi_len + tail.len()) as u32;
    v[4..8].copy_from_slice(&total.to_le_bytes());
    (v, chunks, tail)
}

/// The whole file made of what `avi_layout` returned, in pieces for writing it.
pub fn avi_parts<'a>((head, chunks, tail): &'a (Vec<u8>, Vec<[u8; 8]>, Vec<u8>), frames: &'a [Vec<u8>]) -> Vec<&'a [u8]> {
    let mut parts: Vec<&[u8]> = Vec::with_capacity(frames.len() * 3 + 2);
    parts.push(head);
    for (c, f) in chunks.iter().zip(frames) {
        parts.push(c);
        parts.push(f);
        if f.len() & 1 == 1 {
            parts.push(&[0]);
        }
    }
    parts.push(tail);
    parts
}

/// The frames of an AVI written by `avi`: (w, h, µs per frame, (offset, length) of each JPEG).
pub fn avi_frames(d: &[u8]) -> Option<(u32, u32, u32, Vec<(usize, usize)>)> {
    if d.get(0..4)? != b"RIFF" || d.get(8..12)? != b"AVI " {
        return None;
    }
    let rd = |p: usize| -> Option<u32> { Some(u32::from_le_bytes(d.get(p..p + 4)?.try_into().ok()?)) };
    // avih is at a fixed place in our files: RIFF(12) LIST(8) hdrl(4) avih(8).
    let at = 12 + 12;
    if d.get(at..at + 4)? != b"avih" {
        return None;
    }
    let us = rd(at + 8)?;
    let (w, h) = (rd(at + 8 + 32)?, rd(at + 8 + 36)?);
    // Walk the top-level chunks for movi.
    let mut p = 12;
    while p + 12 <= d.len() {
        let len = rd(p + 4)? as usize;
        if d.get(p..p + 4)? == b"LIST" && d.get(p + 8..p + 12)? == b"movi" {
            let end = (p + 8 + len).min(d.len());
            let mut q = p + 12;
            let mut out = Vec::new();
            while q + 8 <= end {
                let l = rd(q + 4)? as usize;
                if d.get(q + 2..q + 4)? == b"dc" && q + 8 + l <= d.len() {
                    out.push((q + 8, l));
                }
                q += 8 + l + (l & 1);
            }
            return Some((w, h, us, out));
        }
        p += 8 + len + (len & 1);
    }
    None
}
