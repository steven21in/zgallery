//! The kernel's `fat` for the Gallery: folders and files by their paths, which the kernel
//! checks. A folder's or file's number (`first`) stands for its path here.

use crate::host::{self, Op};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use spin::Mutex;

/// Paths by number, and their numbers. 0 is the top folder.
static PATHS: Mutex<(Vec<String>, BTreeMap<String, u32>)> = Mutex::new((Vec::new(), BTreeMap::new()));

fn number(path: &str) -> u32 {
    if path.is_empty() {
        return 0;
    }
    let mut p = PATHS.lock();
    if let Some(n) = p.1.get(path) {
        return *n;
    }
    p.0.push(String::from(path));
    let n = p.0.len() as u32;
    p.1.insert(String::from(path), n);
    n
}

fn path(n: u32) -> String {
    n.checked_sub(1).and_then(|k| PATHS.lock().0.get(k as usize).cloned()).unwrap_or_default()
}

fn within(dir: u32, name: &str) -> String {
    let d = path(dir);
    if d.is_empty() { String::from(name) } else { format!("{d}/{name}") }
}

#[derive(Clone)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u32,
    pub first: u32,
    pub date: u16,
    pub time: u16,
    pub attr: u8,
}

impl DirEntry {
    pub fn entry(&self) -> Entry {
        Entry { first: self.first, size: self.size }
    }

    /// From a line of the kernel's: attributes, date, time, size, name.
    fn from_line(dir: u32, l: &str) -> Option<DirEntry> {
        let mut p = l.splitn(5, '\t');
        let mut n = || p.next()?.parse::<u32>().ok();
        let (attr, date, time, size) = (n()?, n()?, n()?, n()?);
        let name = p.next()?;
        Some(DirEntry { name: String::from(name), is_dir: attr & 0x10 != 0, size, first: number(&within(dir, name)), date: date as u16, time: time as u16, attr: attr as u8 })
    }
}

pub struct Entry {
    first: u32,
    size: u32,
}

/// A file being written piece by piece.
pub struct Stream(u64);

/// The drive with the photos.
#[derive(Clone, Copy)]
pub struct Volume;

/// Bytes read in one call.
const PIECE: usize = 1 << 20;

impl Volume {
    pub fn open_at(_disk: usize, _start: u64) -> Result<Volume, String> {
        Ok(Volume)
    }

    pub fn folder(&self, first: u32) -> u32 {
        first
    }

    pub fn list_dir(&self, dir: u32) -> Result<Vec<DirEntry>, String> {
        let t = host::text(Op::List, &[&path(dir)])?;
        Ok(t.lines().filter_map(|l| DirEntry::from_line(dir, l)).collect())
    }

    pub fn find_name(&self, dir: u32, name: &str) -> Result<Option<DirEntry>, String> {
        let t = host::text(Op::List, &[&path(dir), name])?;
        Ok(t.lines().next().and_then(|l| DirEntry::from_line(dir, l)))
    }

    /// Fills `into` from `offset` on, as far as the file goes: how much that was.
    pub fn read_file_range(&self, first: u32, size: u64, offset: u64, into: &mut [u8]) -> Result<usize, String> {
        let want = (size.saturating_sub(offset) as usize).min(into.len());
        let p = path(first);
        let mut done = 0;
        while done < want {
            let end = (done + PIECE).min(want);
            let n = host::fill(Op::Read, &[&format!("{}", offset + done as u64), &p], &mut into[done..end])?;
            if n == 0 {
                break;
            }
            done += n;
        }
        Ok(done)
    }

    pub fn read_file_start(&self, e: &Entry, max: usize) -> Result<Vec<u8>, String> {
        let mut v = alloc::vec![0u8; (e.size as usize).min(max)];
        let n = self.read_file_range(e.first, e.size as u64, 0, &mut v)?;
        if n < v.len() {
            return Err(String::from("The file ends early."));
        }
        Ok(v)
    }

    pub fn read_file(&self, e: &Entry) -> Result<Vec<u8>, String> {
        self.read_file_start(e, usize::MAX)
    }

    pub fn read_path(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.find_name(0, name)?.map(|e| self.read_file(&e.entry())).transpose()
    }

    pub fn write_path(&self, p: &str, data: &[u8]) -> Result<(), String> {
        host::send(Op::Write, &[p], data).map(|_| ())
    }

    pub fn replace(&self, e: &Entry, data: &[u8], _progress: impl Fn(&str)) -> Result<(), String> {
        self.write_path(&path(e.first), data)
    }

    fn made(&self, op: Op, dir: u32, name: &str) -> Result<DirEntry, String> {
        host::ask(op, &[&within(dir, name)])?;
        self.find_name(dir, name)?.ok_or_else(|| format!("\"{name}\" couldn't be made."))
    }

    pub fn create_file_in(&self, dir: u32, name: &str) -> Result<DirEntry, String> {
        self.made(Op::NewFile, dir, name)
    }

    pub fn create_dir_in(&self, dir: u32, name: &str) -> Result<DirEntry, String> {
        self.made(Op::NewDir, dir, name)
    }

    pub fn rename_entry(&self, e: &DirEntry, to_dir: u32, to_name: &str) -> Result<(), String> {
        host::ask(Op::Rename, &[&path(e.first), &path(to_dir), to_name]).map(|_| ())
    }

    pub fn delete_entry(&self, e: &DirEntry) -> Result<(), String> {
        host::ask(Op::Delete, &[&path(e.first)]).map(|_| ())
    }

    pub fn delete_tree(&self, e: &DirEntry) -> Result<usize, String> {
        host::ask(Op::DeleteTree, &[&path(e.first)]).map(|n| n as usize)
    }

    pub fn set_attr(&self, e: &DirEntry, attr: u8) -> Result<(), String> {
        host::ask(Op::Attr, &[&path(e.first), &format!("{attr}")]).map(|_| ())
    }

    pub fn set_date(&self, e: &DirEntry, date: u16, time: u16) -> Result<(), String> {
        host::ask(Op::Date, &[&path(e.first), &format!("{date}"), &format!("{time}")]).map(|_| ())
    }

    /// Write over what the file holds.
    pub fn wipe(&self, e: &Entry) -> Result<(), String> {
        host::ask(Op::Wipe, &[&path(e.first)]).map(|_| ())
    }

    pub fn stream_start(&self, len: usize) -> Result<Stream, String> {
        host::ask(Op::StreamStart, &[&format!("{len}")]).map(Stream)
    }

    pub fn stream_push(&self, s: &mut Stream, data: &[u8]) -> Result<(), String> {
        for part in data.chunks(PIECE) {
            host::send(Op::StreamPush, &[&format!("{}", s.0)], part)?;
        }
        Ok(())
    }

    pub fn stream_finish(&self, s: Stream, e: &Entry) -> Result<(), String> {
        host::ask(Op::StreamFinish, &[&format!("{}", s.0), &path(e.first)]).map(|_| ())
    }

    pub fn stream_abort(&self, s: Stream) -> Result<(), String> {
        host::ask(Op::StreamAbort, &[&format!("{}", s.0)]).map(|_| ())
    }
}

/// The date and time as FAT writes them.
pub fn now_fat() -> (u16, u16) {
    let (y, mo, d) = crate::time::date().map_or((2026, 1, 1), |(y, mo, d, _)| (y, mo, d));
    let (h, mi) = crate::time::clock();
    (y.saturating_sub(1980) << 9 | (mo as u16) << 5 | d as u16, (h as u16) << 11 | (mi as u16) << 5)
}

/// Can `name` be a file's or folder's?
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.chars().any(|c| (c as u32) < 32 || "\"*/:<>?\\|".contains(c))
        && !name.ends_with(' ')
        && !name.ends_with('.')
}
pub use valid_name as dirs_valid_name;
