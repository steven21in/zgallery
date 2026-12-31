//! GIF pictures: reading them, moving ones frame by frame, and writing moving ones from
//! photos, each frame with the 256 colours that suit it best.
//!
//! Integer arithmetic only.

use alloc::vec;
use alloc::vec::Vec;

/// Largest picture opened, in points: it takes 5 bytes for each, of a 256 MiB kernel heap.
const LARGEST: usize = 20_000_000;
/// What see-through parts lie on: most such pictures were made for white pages.
const GROUND: u32 = 0xFFFFFF;
/// Codes of the packing have at most 12 bits.
const CODES: usize = 4096;

fn le16(d: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?) as usize)
}

// ---- reading ----

/// Where a frame lies in the picture, and how it makes room for the next.
#[derive(Clone, Copy)]
struct Place {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

enum Leave {
    /// The next frame is drawn over it.
    Stay,
    /// Its place is emptied.
    Empty(Place),
    /// What was there before comes back.
    Before(Vec<u32>),
}

/// An open GIF: `next` draws the next frame into `picture`.
pub struct Movie {
    data: Vec<u8>,
    pub w: usize,
    pub h: usize,
    colours: Vec<u32>,
    /// Where the frames begin, and where the next one does.
    start: usize,
    at: usize,
    canvas: Vec<u32>,
    leave: Leave,
}

impl Movie {
    pub fn new(data: Vec<u8>) -> Option<Movie> {
        if !matches!(data.get(..6)?, b"GIF87a" | b"GIF89a") {
            return None;
        }
        let (w, h) = (le16(&data, 6)?, le16(&data, 8)?);
        if w == 0 || h == 0 || w * h > LARGEST {
            return None;
        }
        let (colours, start) = palette(&data, *data.get(10)?, 13)?;
        Some(Movie { w, h, colours, start, at: start, canvas: vec![GROUND; w * h], leave: Leave::Stay, data })
    }

    /// The frame drawn last, 0xRRGGBB.
    pub fn picture(&self) -> &[u32] {
        &self.canvas
    }

    pub fn rewind(&mut self) {
        self.at = self.start;
        self.canvas.fill(GROUND);
        self.leave = Leave::Stay;
    }

    /// Has it more than one frame?
    pub fn moves(&self) -> bool {
        let mut at = self.start;
        let mut frames = 0;
        while let Some((_, _, end)) = self.frame(at) {
            frames += 1;
            if frames > 1 {
                return true;
            }
            at = end;
        }
        false
    }

    /// The frame that begins at or after `at`: what stands before it about it (its flags,
    /// its time in 1/100 s, its see-through colour), where it is described, and its end.
    fn frame(&self, mut at: usize) -> Option<((u8, usize, u8), usize, usize)> {
        let d = &self.data;
        let mut about = (0, 0, 0);
        loop {
            match *d.get(at)? {
                0x21 => {
                    if *d.get(at + 1)? == 0xF9 && *d.get(at + 2)? >= 4 {
                        about = (*d.get(at + 3)?, le16(d, at + 4)?, *d.get(at + 6)?);
                    }
                    at = blocks(d, at + 2)?.1;
                }
                0x2C => {
                    let (_, codes) = palette(d, *d.get(at + 9)?, at + 10)?;
                    // (A file cut short: what there is of its last frame.)
                    let end = blocks(d, codes + 1).map_or(d.len(), |b| b.1);
                    return Some((about, at, end));
                }
                _ => return None,
            }
        }
    }

    /// Draw the next frame; how long it stays, in ms. None: there is no other.
    pub fn next(&mut self) -> Option<u32> {
        let ((flags, time, clear), at, end) = self.frame(self.at)?;
        let d = &self.data;
        let place = Place { x: le16(d, at + 1)?, y: le16(d, at + 3)?, w: le16(d, at + 5)?, h: le16(d, at + 7)? };
        if place.w * place.h > LARGEST {
            return None;
        }
        let form = *d.get(at + 9)?;
        let (own, codes) = palette(d, form, at + 10)?;
        let mut packed = Vec::with_capacity(end - codes);
        let mut b = codes + 1;
        while let Some(&n) = d.get(b).filter(|n| **n > 0) {
            packed.extend_from_slice(&d[b + 1..(b + 1 + n as usize).min(d.len())]);
            b += 1 + n as usize;
        }
        let points = unpack(&packed, *d.get(codes)? as u32, place.w * place.h)?;
        self.at = end;
        // The frame before makes room.
        match core::mem::replace(&mut self.leave, Leave::Stay) {
            Leave::Stay => {}
            Leave::Empty(p) => {
                for y in p.y..(p.y + p.h).min(self.h) {
                    let row = &mut self.canvas[y * self.w..(y + 1) * self.w];
                    row[p.x.min(self.w)..(p.x + p.w).min(self.w)].fill(GROUND);
                }
            }
            Leave::Before(px) => self.canvas = px,
        }
        self.leave = match flags >> 2 & 7 {
            2 => Leave::Empty(place),
            3 => Leave::Before(self.canvas.clone()),
            _ => Leave::Stay,
        };
        let colours = if own.is_empty() { &self.colours } else { &own };
        let clear = (flags & 1 != 0).then_some(clear);
        let seen = place.w.min(self.w.saturating_sub(place.x));
        let rows = rows(place.h, form & 0x40 != 0);
        for (row, y) in points.chunks(place.w.max(1)).zip(rows) {
            if place.y + y >= self.h {
                continue;
            }
            let to = (place.y + y) * self.w + place.x;
            for (k, &c) in row.iter().take(seen).enumerate().filter(|(_, c)| Some(**c) != clear) {
                self.canvas[to + k] = colours.get(c as usize).copied().unwrap_or(0);
            }
        }
        // (No time, or next to none: 0.1 s, as browsers do it.)
        Some(if time < 2 { 100 } else { time as u32 * 10 })
    }
}

/// The first frame of a GIF, as a photo: its width, height and points.
pub fn first(data: Vec<u8>) -> Option<(usize, usize, Vec<u32>)> {
    let mut m = Movie::new(data)?;
    m.next()?;
    Some((m.w, m.h, m.canvas))
}

/// The colour table at `at` that `flags` announce (empty: there is none), and what follows it.
fn palette(d: &[u8], flags: u8, at: usize) -> Option<(Vec<u32>, usize)> {
    if flags & 0x80 == 0 {
        return Some((Vec::new(), at));
    }
    let end = at + 3 * (2 << (flags & 7));
    let list = d.get(at..end)?.chunks_exact(3).map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    Some((list, end))
}

/// Pass over the blocks of data at `at`: how much is in them, and what follows them.
fn blocks(d: &[u8], mut at: usize) -> Option<(usize, usize)> {
    let mut n = 0;
    loop {
        let len = *d.get(at)? as usize;
        at += 1 + len;
        if len == 0 {
            return Some((n, at));
        }
        n += len;
    }
}

/// The order in which the rows of a frame `h` high come: in four rounds if `laced`.
fn rows(h: usize, laced: bool) -> impl Iterator<Item = usize> {
    const ROUNDS: [(usize, usize); 4] = [(0, 8), (4, 8), (2, 4), (1, 2)];
    const ONE: [(usize, usize); 1] = [(0, 1)];
    let rounds: &'static [(usize, usize)] = if laced { &ROUNDS } else { &ONE };
    rounds.iter().flat_map(move |&(from, by)| (from..h).step_by(by))
}

/// Undo the packing: `n` points, those that are missing are 0.
fn unpack(d: &[u8], least: u32, n: usize) -> Option<Vec<u8>> {
    if !(1..=8).contains(&least) {
        return None;
    }
    let (clear, end) = (1usize << least, (1usize << least) + 1);
    // What each code stands for: another code, and one more point.
    let mut before = [0u16; CODES];
    let mut last = [0u8; CODES];
    (0..clear).for_each(|k| last[k] = k as u8);
    let mut out = Vec::with_capacity(n);
    let mut turned = [0u8; CODES + 1];
    let (mut size, mut free, mut prev) = (least + 1, end + 1, None::<usize>);
    let (mut bits, mut have) = (0u32, 0u32);
    let mut bytes = d.iter();
    while out.len() < n {
        while have < size {
            let Some(&b) = bytes.next() else {
                out.resize(n, 0);
                return Some(out);
            };
            bits |= (b as u32) << have;
            have += 8;
        }
        let code = (bits & ((1 << size) - 1)) as usize;
        bits >>= size;
        have -= size;
        if code == clear {
            (size, free, prev) = (least + 1, end + 1, None);
            continue;
        }
        if code == end {
            break;
        }
        // (The code being made just now: the one before and its own first point.)
        let whole = if code < free {
            code
        } else {
            match prev {
                Some(p) if code == free => p,
                _ => break,
            }
        };
        let mut len = 0;
        let mut c = whole;
        while c >= clear {
            turned[len] = last[c];
            len += 1;
            c = before[c] as usize;
        }
        turned[len] = last[c];
        let first = last[c];
        out.extend(turned[..=len].iter().rev());
        if whole != code {
            out.push(first);
        }
        if let Some(p) = prev.filter(|_| free < CODES) {
            before[free] = p as u16;
            last[free] = first;
            free += 1;
            if free == 1 << size && size < 12 {
                size += 1;
            }
        }
        prev = Some(code);
    }
    out.resize(n, 0);
    Some(out)
}

// ---- writing ----

/// A moving GIF being written, shown again and again.
pub struct Writer {
    out: Vec<u8>,
    w: usize,
    h: usize,
}

impl Writer {
    pub fn new(w: usize, h: usize) -> Writer {
        let mut out = Vec::new();
        out.extend_from_slice(b"GIF89a");
        for v in [w, h] {
            out.extend_from_slice(&(v as u16).to_le_bytes());
        }
        out.extend_from_slice(&[0x70, 0, 0]);
        out.extend_from_slice(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x00\x00\x00");
        Writer { out, w, h }
    }

    /// The next frame, 0xRRGGBB, on show for `ms`.
    pub fn add(&mut self, px: &[u32], ms: u32) {
        let (colours, points) = reduce(px, self.w, self.h);
        self.out.extend_from_slice(&[0x21, 0xF9, 4, 0x04]);
        self.out.extend_from_slice(&((ms / 10) as u16).to_le_bytes());
        self.out.extend_from_slice(&[0, 0, 0x2C, 0, 0, 0, 0]);
        for v in [self.w, self.h] {
            self.out.extend_from_slice(&(v as u16).to_le_bytes());
        }
        self.out.push(0x87);
        for k in 0..256 {
            let c = colours.get(k).copied().unwrap_or(0);
            self.out.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
        self.out.push(8);
        for part in pack(&points).chunks(255) {
            self.out.push(part.len() as u8);
            self.out.extend_from_slice(part);
        }
        self.out.push(0);
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.out.push(0x3B);
        self.out
    }
}

/// A colour of the picture, rounded to 5 bits a channel: the sums of what was rounded to
/// it, and how many points that were.
#[derive(Clone, Copy, Default)]
struct Shade {
    sum: [u32; 3],
    n: u32,
}

impl Shade {
    fn mean(&self, c: usize) -> u32 {
        self.sum[c] / self.n.max(1)
    }
}

fn channels(v: u32) -> [u32; 3] {
    [v >> 16 & 0xFF, v >> 8 & 0xFF, v & 0xFF]
}

fn rounded(c: [i32; 3]) -> usize {
    ((c[0] >> 3) << 10 | (c[1] >> 3) << 5 | c[2] >> 3) as usize
}

/// The at most 256 colours that suit `px` best: all its shades are one box at first, and the
/// box that counts most is cut in two again and again.
fn palette_of(px: &[u32]) -> Vec<u32> {
    let mut all = vec![Shade::default(); 1 << 15];
    for &v in px {
        let c = channels(v);
        let s = &mut all[rounded(c.map(|v| v as i32))];
        (0..3).for_each(|k| s.sum[k] += c[k]);
        s.n += 1;
    }
    all.retain(|s| s.n > 0);
    // A box: its shades from..to, its widest channel, and how much it needs cutting.
    let look = |shades: &[Shade], from: usize, to: usize| {
        let part = &shades[from..to];
        let wide = |c: usize| {
            let of = part.iter().map(|s| s.mean(c));
            of.clone().max().unwrap_or(0) - of.min().unwrap_or(0)
        };
        let (width, c) = (0..3).map(|c| (wide(c), c)).max().unwrap_or((0, 0));
        let points: u64 = part.iter().map(|s| s.n as u64).sum();
        // (Large quiet parts matter, but not so much that small bright ones go grey.)
        (from, to, c, if to - from < 2 { 0 } else { width as u64 * width as u64 * root(points) })
    };
    let mut boxes = vec![look(&all, 0, all.len())];
    while boxes.len() < 256 {
        let Some(k) = (0..boxes.len()).max_by_key(|&k| boxes[k].3).filter(|&k| boxes[k].3 > 0) else { break };
        let (from, to, c, _) = boxes[k];
        all[from..to].sort_unstable_by_key(|s| s.mean(c));
        let half = all[from..to].iter().map(|s| s.n as u64).sum::<u64>() / 2;
        let mut seen = 0;
        let cut = all[from..to].iter().position(|s| {
            seen += s.n as u64;
            seen > half
        });
        let cut = (from + cut.unwrap_or(0)).clamp(from + 1, to - 1);
        boxes[k] = look(&all, from, cut);
        boxes.push(look(&all, cut, to));
    }
    boxes
        .iter()
        .map(|&(from, to, ..)| {
            let n = all[from..to].iter().map(|s| s.n as u64).sum::<u64>().max(1);
            (0..3).fold(0, |v, c| v << 8 | (all[from..to].iter().map(|s| s.sum[c] as u64).sum::<u64>() / n) as u32)
        })
        .collect()
}

fn root(n: u64) -> u64 {
    n.isqrt()
}

/// `px` in at most 256 colours: them, and which one each point has. What a point is off by
/// goes to the points right of it and below, so soft changes stay soft.
fn reduce(px: &[u32], w: usize, h: usize) -> (Vec<u32>, Vec<u8>) {
    const UNKNOWN: u16 = u16::MAX;
    let colours = palette_of(px);
    let list: Vec<[i32; 3]> = colours.iter().map(|&c| channels(c).map(|v| v as i32)).collect();
    let mut nearest = vec![UNKNOWN; 1 << 15];
    let mut points = Vec::with_capacity(w * h);
    // (In 1/16; a place more at both ends.)
    let mut now = vec![[0i32; 3]; w + 2];
    let mut below = now.clone();
    for row in px.chunks(w).take(h) {
        for (x, &v) in row.iter().enumerate() {
            let c = channels(v);
            let want: [i32; 3] = core::array::from_fn(|k| (c[k] as i32 + (now[x + 1][k] >> 4)).clamp(0, 255));
            let at = &mut nearest[rounded(want)];
            if *at == UNKNOWN {
                let far = |c: &[i32; 3]| (0..3).map(|k| (c[k] - want[k]) * (c[k] - want[k]) * [3, 6, 1][k]).sum::<i32>();
                *at = (0..list.len()).min_by_key(|&k| far(&list[k])).unwrap_or(0) as u16;
            }
            let has = list[*at as usize];
            points.push(*at as u8);
            for k in 0..3 {
                let off = want[k] - has[k];
                now[x + 2][k] += off * 7;
                below[x][k] += off * 3;
                below[x + 1][k] += off * 5;
                below[x + 2][k] += off;
            }
        }
        core::mem::swap(&mut now, &mut below);
        below.fill([0; 3]);
    }
    (colours, points)
}

/// Pack points of 8 bits: rows of them seen before become one code.
fn pack(points: &[u8]) -> Vec<u8> {
    const CLEAR: u32 = 256;
    const PLACES: usize = 1 << 14;
    let mut out = Vec::with_capacity(points.len() / 2);
    let (mut bits, mut have) = (0u32, 0u32);
    let mut put = |code: u32, size: u32| {
        bits |= code << have;
        have += size;
        while have >= 8 {
            out.push(bits as u8);
            bits >>= 8;
            have -= 8;
        }
    };
    // The known rows: a code and the point after it (0: a free place), and their own code.
    let mut known = vec![(0u32, 0u32); PLACES];
    let (mut size, mut free) = (9, CLEAR + 2);
    put(CLEAR, size);
    let mut points = points.iter().map(|p| *p as u32);
    let Some(mut code) = points.next() else {
        put(CLEAR + 1, size);
        put(0, 7);
        return out;
    };
    for p in points {
        let key = (code << 8 | p) + 1;
        let mut at = key.wrapping_mul(0x9E37_79B1) as usize >> 18;
        while known[at].0 != 0 && known[at].0 != key {
            at = (at + 1) % PLACES;
        }
        if known[at].0 == key {
            code = known[at].1;
            continue;
        }
        put(code, size);
        code = p;
        if free < CODES as u32 {
            known[at] = (key, free);
            // (The reader is one code behind.)
            if free == 1 << size {
                size += 1;
            }
            free += 1;
        } else {
            put(CLEAR, size);
            known.fill((0, 0));
            (size, free) = (9, CLEAR + 2);
        }
    }
    put(code, size);
    // (The reader's next code may need another bit now.)
    if free == 1 << size && size < 12 {
        size += 1;
    }
    put(CLEAR + 1, size);
    put(0, 7);
    out
}
