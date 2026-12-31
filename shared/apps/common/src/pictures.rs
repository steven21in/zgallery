//! Pictures as files and in other sizes: PNG written and read, JPEG read, smooth scaling, a size in words.
//! The kernel's and the Gallery's (apps/gallery builds this same file).

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// A picture: pixels as the screen stores them (see `framebuffer::Console::grab`).
#[derive(Clone)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

/// A PNG file of a picture. `rgb` turns a screen pixel into red, green, blue.
pub fn png(p: &Picture, rgb: impl Fn(u32) -> (u8, u8, u8)) -> Vec<u8> {
    // Rows with the "Sub" filter: flat areas (most of a desktop) shrink to almost nothing.
    let mut raw = Vec::with_capacity(p.h * (p.w * 3 + 1));
    for y in 0..p.h {
        raw.push(1);
        let mut prev = (0u8, 0u8, 0u8);
        for x in 0..p.w {
            let c = rgb(p.px[y * p.w + x]);
            raw.push(c.0.wrapping_sub(prev.0));
            raw.push(c.1.wrapping_sub(prev.1));
            raw.push(c.2.wrapping_sub(prev.2));
            prev = c;
        }
    }
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 3);
    drop(raw);
    let table = crc_table();
    let mut out = Vec::with_capacity(z.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(p.w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(p.h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit, RGB, deflate, filters, no interlace
    chunk(&mut out, b"IHDR", &ihdr, &table);
    chunk(&mut out, b"IDAT", &z, &table);
    chunk(&mut out, b"IEND", &[], &table);
    out
}

fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (n, e) in t.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *e = c;
    }
    t
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8], table: &[u32; 256]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut c = 0xFFFF_FFFFu32;
    for &b in &out[start..] {
        c = table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    out.extend_from_slice(&(!c).to_be_bytes());
}

/// Read a PNG made by `png` (8-bit RGB or RGBA, any filters) into 0xRRGGBB pixels.
pub fn read_png(data: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
    if data.len() < 33 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let be = |o: usize| u32::from_be_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) as usize;
    let (w, h) = (be(16), be(20));
    let (depth, kind, interlace) = (data[24], data[25], data[28]);
    let bpp = match (depth, kind) {
        (8, 2) => 3,
        (8, 6) => 4,
        _ => return None,
    };
    if interlace != 0 || w == 0 || h == 0 || w * h > 16_000_000 {
        return None;
    }
    let mut z = Vec::new();
    let mut o = 8;
    while o + 12 <= data.len() {
        let len = be(o);
        let kind = &data[o + 4..o + 8];
        if o + 12 + len > data.len() {
            return None;
        }
        if kind == b"IDAT" {
            z.extend_from_slice(&data[o + 8..o + 8 + len]);
        }
        o += 12 + len;
    }
    let stride = w * bpp;
    // Never unpack more than the picture needs (a bad file can't fill the memory).
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&z, h * (stride + 1)).ok()?;
    if raw.len() < h * (stride + 1) {
        return None;
    }
    let mut prev = alloc::vec![0u8; stride];
    let mut cur = alloc::vec![0u8; stride];
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let f = raw[y * (stride + 1)];
        let line = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        for i in 0..stride {
            let a = if i >= bpp { cur[i - bpp] as i16 } else { 0 };
            let b = prev[i] as i16;
            let c = if i >= bpp { prev[i - bpp] as i16 } else { 0 };
            let add = match f {
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => 0,
            };
            cur[i] = line[i].wrapping_add(add as u8);
        }
        for x in 0..w {
            let p = &cur[x * bpp..];
            out.push((p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32);
        }
        core::mem::swap(&mut prev, &mut cur);
    }
    Some((w, h, out))
}

/// Larger picture files aren't opened for a small look.
pub const FILE_MAX: u64 = 24 << 20;

/// A picture file with the ending `ext`: its width, height and points (of a GIF, the first
/// picture), or what to say. None: not a picture.
pub fn read(ext: &str, data: Vec<u8>) -> Option<Result<(usize, usize, Vec<u32>), &'static str>> {
    Some(match ext {
        "bmp" => bmp(&data).ok_or("Unsupported bitmap"),
        "png" => read_png(&data).ok_or("Unsupported PNG"),
        "jpg" | "jpeg" => jpeg(&data).ok_or("Unsupported JPEG"),
        "gif" => crate::gif::first(data).ok_or("Unsupported GIF"),
        _ => return None,
    })
}

/// Uncompressed 24- or 32-bit BMP.
pub fn bmp(b: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
    let le = |b: &[u8], n: usize, o: usize| b[o..o + n].iter().rev().fold(0u64, |v, x| v << 8 | *x as u64);
    if b.len() < 54 || &b[0..2] != b"BM" {
        return None;
    }
    let off = le(b, 4, 10) as usize;
    let w = le(b, 4, 18) as i32;
    let h = le(b, 4, 22) as i32;
    let bpp = le(b, 2, 28);
    let comp = le(b, 4, 30);
    if w <= 0 || h == 0 || !(bpp == 24 || bpp == 32) || !(comp == 0 || comp == 3) {
        return None;
    }
    let (w, flip) = (w as usize, h > 0);
    let h = h.unsigned_abs() as usize;
    if w > 8000 || h > 8000 {
        return None;
    }
    let bytes = bpp as usize / 8;
    let stride = (w * bytes).div_ceil(4) * 4;
    let mut px = vec![0u32; w * h];
    for y in 0..h {
        let src_row = if flip { h - 1 - y } else { y };
        let o = off + src_row * stride;
        if o + w * bytes > b.len() {
            return None;
        }
        for x in 0..w {
            let p = o + x * bytes;
            px[y * w + x] = (b[p + 2] as u32) << 16 | (b[p + 1] as u32) << 8 | b[p] as u32;
        }
    }
    Some((w, h, px))
}

/// `px` (w x h, neither 0) smoothly scaled to dw x dh.
pub fn resize(mut px: Vec<u32>, mut w: usize, mut h: usize, dw: usize, dh: usize) -> Vec<u32> {
    // Much larger: halve it first (averaging), or fine detail flickers.
    while w >= 2 * dw && h >= 2 * dh {
        let (hw, hh) = (w / 2, h / 2);
        let small = (0..hw * hh)
            .map(|i| {
                let at = i / hw * 2 * w + i % hw * 2;
                let four = [px[at], px[at + 1], px[at + w], px[at + w + 1]];
                let avg = |s: u32| four.iter().map(|v| v >> s & 0xFF).sum::<u32>() / 4 << s;
                avg(16) | avg(8) | avg(0)
            })
            .collect();
        (px, w, h) = (small, hw, hh);
    }
    // Each column's two source columns and the second one's share (of 256).
    let place = |i: usize, d: usize, s: usize| {
        let at = ((i * 2 + 1) * s * 128 / d).saturating_sub(128);
        let k = (at >> 8).min(s - 1);
        (k, (k + 1).min(s - 1), (at & 0xFF) as u32)
    };
    let cols: Vec<(usize, usize, u32)> = (0..dw).map(|x| place(x, dw, w)).collect();
    let mix = |a: u32, b: u32, t: u32| {
        ((a & 0xFF00FF) * (256 - t) + (b & 0xFF00FF) * t) >> 8 & 0xFF00FF | ((a & 0xFF00) * (256 - t) + (b & 0xFF00) * t) >> 8 & 0xFF00
    };
    let mut out = Vec::with_capacity(dw * dh);
    for y in 0..dh {
        let (ya, yb, ty) = place(y, dh, h);
        let (ra, rb) = (&px[ya * w..ya * w + w], &px[yb * w..yb * w + w]);
        out.extend(cols.iter().map(|&(xa, xb, tx)| mix(mix(ra[xa], ra[xb], tx), mix(rb[xa], rb[xb], tx), ty)));
    }
    out
}

/// Largest JPEG opened, in pixels: it takes 7 bytes for each, of a 256 MiB kernel heap.
const JPEG_MAX: usize = 20_000_000;

/// A baseline or progressive JPEG (colour or grey).
pub fn jpeg(b: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
    let mut dec = zune_jpeg::JpegDecoder::new(b);
    dec.decode_headers().ok()?;
    let (w, h) = dec.dimensions()?;
    if w as usize * h as usize > JPEG_MAX {
        return None;
    }
    let rgb = dec.decode().ok()?;
    let (w, h) = dec.dimensions()?;
    let (w, h) = (w as usize, h as usize);
    if w * h * 3 == rgb.len() {
        Some((w, h, rgb.chunks_exact(3).map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect()))
    } else if w * h == rgb.len() {
        Some((w, h, rgb.iter().map(|&g| g as u32 * 0x010101).collect()))
    } else {
        None
    }
}

pub fn size_text(b: u64) -> String {
    match b {
        b if b >= 1_000_000_000 => format!("{:.1} GB", b as f64 / 1e9),
        b if b >= 1_000_000 => format!("{:.1} MB", b as f64 / 1e6),
        b if b >= 1_000 => format!("{} KB", b / 1000),
        b => format!("{b} bytes"),
    }
}
