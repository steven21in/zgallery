//! The private album: photos and videos kept encrypted in a hidden folder of the drive
//! (gallerylock.rs has the format), opened with a password of its own. While it is open
//! its key and its photos are in memory only; it locks when the gallery shows something
//! else, another app comes in front or the Surface sleeps.
//!
//! A photo goes in or out in this order: the new file is written, read back from the
//! drive and compared with the old one, and only then is the old one removed.

use super::*;
use crate::desktop::settings::{TextPurpose, text_sheet, text_sheet_error};
use crate::fat::{DirEntry, Volume};

use crate::gallerylock::{self as lock, Head, Key, PIECE, START, Secret, TAG};

const FOLDER: &str = "Zarus Private";
/// The one of the made-up photos.
const DEMO_PRIVATE: &str = "Demo Private";
/// The key file, twice: without it no password opens the photos.
const KEY_FILES: [&str; 2] = ["KEY.BIN", "KEY.BAK"];
/// Pieces read or written in one go (1 MiB).
const RUN: u64 = 16;

/// The master key while the album is open.
static KEY: Mutex<Option<Key>> = Mutex::new(None);
/// What the password is asked for.
static WANT: Mutex<Option<Want>> = Mutex::new(None);
/// A new password, typed once.
static FIRST: Mutex<Option<Secret>> = Mutex::new(None);
/// What is being done, for the page.
static DOING: Mutex<Option<String>> = Mutex::new(None);

enum Want {
    Open,
    /// Put these photos in.
    Add(Vec<String>),
    NewPassword,
}

fn folder() -> &'static str {
    if DEMO.load(Ordering::SeqCst) { DEMO_PRIVATE } else { FOLDER }
}

fn random<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    out.copy_from_slice(&crate::crypto::random32()[..N]);
    out
}

fn volume() -> Result<Volume, String> {
    let (disk, start) = crate::files::stick().ok_or("No USB stick.")?;
    Volume::open_at(disk, start)
}

/// Is `path` a photo of the private album?
pub(super) fn owns(path: &str) -> bool {
    split(path).0 == folder()
}

/// What the page says while it works.
pub(super) fn doing() -> Option<String> {
    DOING.lock().clone()
}

fn now_doing(t: Option<String>) {
    *DOING.lock() = t;
    changed();
    redraw_now();
}

// ---- opening and locking ----

/// Ask for the password (or for a new one, the first time) and open the album; `paths`
/// go in.
pub(super) fn open(paths: Vec<String>) {
    *WANT.lock() = Some(if paths.is_empty() { Want::Open } else { Want::Add(paths) });
    ask(false);
}

/// Ask for the password, then twice for a new one.
pub(super) fn new_password() {
    *WANT.lock() = Some(Want::NewPassword);
    ask(false);
}

fn ask(wrong: bool) {
    crate::sched::spawn(move || {
        let there = volume().and_then(|v| match folder_dir(&v, folder())? {
            Some(dir) => key_file(&v, dir),
            None => Ok(None),
        });
        match there {
            Ok(Some(_)) => {
                let what = match &*WANT.lock() {
                    Some(Want::Add(p)) => format!("{} go in and leave their album", items(p.len())),
                    Some(Want::NewPassword) => String::from("First the password it has now"),
                    _ => String::from("Its photos are encrypted"),
                };
                text_sheet(TextPurpose::PrivateOpen, &what, "");
                if wrong {
                    text_sheet_error("That isn't the password.");
                }
            }
            Ok(None) if !crate::crypto::has_random() => say("This computer can't make keys that are safe enough."),
            Ok(None) => text_sheet(TextPurpose::PrivateNew, "", ""),
            Err(e) => say(&e),
        }
        changed();
        redraw_now();
    });
}

fn items(n: usize) -> String {
    format!("{n} item{}", if n == 1 { "" } else { "s" })
}

/// A password from the sheet (the desktop may be held).
pub(in crate::desktop) fn typed(purpose: TextPurpose, text: String) {
    let text = Secret(text);
    match purpose {
        TextPurpose::PrivateNew => {
            *FIRST.lock() = Some(text);
            text_sheet(TextPurpose::PrivateAgain, "", "");
        }
        TextPurpose::PrivateAgain => {
            if FIRST.lock().take().is_none_or(|f| f.0 != text.0) {
                text_sheet(TextPurpose::PrivateNew, "", "");
                text_sheet_error("The two weren't the same. Start again.");
                return;
            }
            crate::sched::spawn_sized(512 * 1024, move || set_password(text));
        }
        _ => {
            crate::sched::spawn_sized(512 * 1024, move || unlock(text));
        }
    }
}

/// The album's page comes up (empty until `enter`).
fn page() {
    stop_video();
    let mut s = STATE.lock();
    s.big = None;
    s.sending = None;
    set_scope(&mut s, Scope::Private);
}

/// Back to the albums, if the album's page is still there.
fn leave() {
    let mut s = STATE.lock();
    if s.scope == Scope::Private {
        set_scope(&mut s, Scope::All);
        s.page = Page::Albums;
    }
}

fn unlock(password: Secret) {
    let want = WANT.lock().take().unwrap_or(Want::Open);
    if !matches!(want, Want::NewPassword) {
        page();
    }
    now_doing(Some(String::from("Checking the password...")));
    let r = volume().and_then(|v| {
        let dir = folder_dir(&v, folder())?.ok_or("The private album isn't there any more.")?;
        let file = key_file(&v, dir)?.ok_or("The private album's key file is gone.")?;
        lock::open_key_file(&file, password.0.as_bytes())
    });
    drop(password);
    now_doing(None);
    match (r, want) {
        (Ok(Some(_)), Want::NewPassword) => {
            *WANT.lock() = Some(Want::NewPassword);
            text_sheet(TextPurpose::PrivateNew, "", "");
        }
        (Ok(Some(key)), want) => enter(key, want),
        (Ok(None), want) => {
            if !matches!(want, Want::NewPassword) {
                leave();
            }
            *WANT.lock() = Some(want);
            ask(true);
        }
        (Err(e), want) => {
            if !matches!(want, Want::NewPassword) {
                leave();
            }
            say(&e);
        }
    }
    changed();
    redraw_now();
}

/// The new password was typed twice: make the album, or give it that password.
fn set_password(password: Secret) {
    let want = WANT.lock().take().unwrap_or(Want::Open);
    let changing = matches!(want, Want::NewPassword);
    let master = if changing {
        match KEY.lock().clone() {
            Some(k) => k,
            None => return say("The password stays as it was: the private album was closed."),
        }
    } else {
        page();
        // (Mixed from two draws; each has the CPU's random numbers in it.)
        let mut seed = [0; 64];
        seed[..32].copy_from_slice(&crate::crypto::random32());
        seed[32..].copy_from_slice(&crate::crypto::random32());
        let k = Key::new(crate::crypto::sha256(&seed));
        lock::erase(&mut seed);
        k
    };
    now_doing(Some(String::from(if changing { "Changing the password..." } else { "Making the private album..." })));
    let r = (|| -> Result<(), String> {
        let v = volume()?;
        let dir = match folder_dir(&v, folder())? {
            Some(d) => d,
            None => {
                let e = v.create_dir_in(v.folder(0), folder())?;
                v.set_attr(&e, 0x10 | 0x02 | 0x04)?; // folder, hidden, system
                v.folder(e.first)
            }
        };
        if !changing && key_file(&v, dir)?.is_some() {
            return Err(String::from("There is a private album already."));
        }
        // (The made-up photos' album is quick to open: it guards nothing.)
        let cost = if DEMO.load(Ordering::SeqCst) { lock::Cost { mem_kib: 256, passes: 1 } } else { lock::COST };
        let file = lock::key_file(&master, password.0.as_bytes(), cost, random(), random())?;
        write_key(&v, dir, &file)
    })();
    drop(password);
    now_doing(None);
    match r {
        Ok(()) if changing => say("The private album has its new password."),
        Ok(()) => enter(master, want),
        Err(e) => {
            if !changing {
                leave();
            }
            say(&e);
        }
    }
    changed();
    redraw_now();
}

/// The key file's contents. An error if only the photos are left.
fn key_file(v: &Volume, dir: u32) -> Result<Option<Vec<u8>>, String> {
    let list = v.list_dir(dir)?;
    for name in KEY_FILES {
        if let Some(e) = list.iter().find(|e| !e.is_dir && e.name.eq_ignore_ascii_case(name)) {
            let file = v.read_file_start(&e.entry(), 4096)?;
            if lock::is_key_file(&file) {
                return Ok(Some(file));
            }
        }
    }
    if list.iter().any(is_photo_file) {
        return Err(String::from("The private album's key file is damaged or gone, so its photos can't be opened."));
    }
    Ok(None)
}

/// Write the key file and its copy, one after the other: one of them is whole at any
/// moment. What stood in the old ones is overwritten (an old password would open it).
fn write_key(v: &Volume, dir: u32, file: &[u8]) -> Result<(), String> {
    for name in KEY_FILES.iter().rev() {
        if let Some(old) = v.find_name(dir, name)? {
            v.wipe(&old.entry())?;
            v.delete_entry(&old)?;
        }
        let e = v.create_file_in(dir, name)?;
        v.replace(&e.entry(), file, |_| {})?;
        let back = v.find_name(dir, name)?.map(|e| v.read_file(&e.entry())).transpose()?;
        if back.as_deref() != Some(file) {
            return Err(String::from("The private album's key couldn't be saved."));
        }
    }
    Ok(())
}

/// The password was right: photos waiting for it go in, then the album shows.
fn enter(key: Key, want: Want) {
    let mut said = None;
    if let Want::Add(paths) = want {
        let (done, error) = work(&paths, "Encrypting", |p| add(&key, p));
        for (old, _) in &done {
            let name = split(old).1;
            crate::camsmart::deleted(name);
            crate::camera::forget_last_photo(name);
        }
        {
            let mut s = STATE.lock();
            s.all.retain(|i| !done.iter().any(|(old, _)| *old == i.path));
            s.favourites.retain(|f| !done.iter().any(|(old, _)| old == f));
        }
        save_favourites();
        reload();
        crate::files::refresh_here();
        crate::desktop::files_changed();
        said = Some(error.unwrap_or_else(|| format!("{} encrypted in the private album", items(done.len()))));
    }
    now_doing(Some(String::from("Opening...")));
    let list = volume().and_then(|v| list(&v, &key));
    let open = {
        let mut s = STATE.lock();
        // (Left meanwhile? Then it stays locked.)
        let open = s.scope == Scope::Private && !crate::power::asleep();
        if open {
            *KEY.lock() = Some(key);
            match list {
                Ok((photos, damaged)) => {
                    s.private = photos;
                    if damaged > 0 && said.is_none() {
                        said = Some(format!("{} of the private album can't be read: damaged", items(damaged)));
                    }
                }
                Err(e) => said = said.or(Some(e)),
            }
            refilter(&mut s);
        }
        open
    };
    now_doing(None);
    if open {
        watch();
    }
    if let Some(t) = said {
        say(&t);
    }
}

/// Everything of the album goes out of memory (called whenever another page shows).
pub(super) fn forget(s: &mut State) {
    if KEY.lock().take().is_none() {
        return;
    }
    s.private.clear();
    s.big = None;
    *PLAYER.lock() = None;
}

/// Lock the album: the albums are shown instead.
fn close_album() {
    leave();
    crate::desktop::settings::text_sheet_cancel();
    changed();
}

/// Another app comes in front: lock the album, and draw the albums over its photos before
/// pictures of this window are taken (for the app switcher, and for the window left behind).
pub(in crate::desktop) fn cover(d: &mut Desk) {
    if STATE.lock().scope != Scope::Private {
        return;
    }
    close_album();
    // (The whole window: the page alone would leave parts of the photos between its own.)
    crate::desktop::draw(d);
}

/// Lock when the Surface sleeps, or the gallery is gone by any other way.
fn watch() {
    crate::sched::spawn(|| {
        loop {
            crate::sched::sleep_ms(500);
            if KEY.lock().is_none() {
                return;
            }
            if crate::power::asleep() || view() != View::App || !in_gallery() {
                return close_album();
            }
        }
    });
}

// ---- the photos ----

fn is_photo_file(e: &DirEntry) -> bool {
    let up = e.name.to_ascii_uppercase();
    !e.is_dir && e.size > 0 && up.starts_with('P') && up.ends_with(".LGP")
}

fn item(file: &str, head: &Head) -> Item {
    let path = format!("{}/{file}|{}", folder(), head.name);
    Item { path, size: head.size as u32, date: head.date, time: head.time, thumb: None, secs: None, sum: None, look: None }
}

/// The photos in the album, newest first, and how many files couldn't be read.
fn list(v: &Volume, key: &Key) -> Result<(Vec<Item>, usize), String> {
    let Some(dir) = folder_dir(v, folder())? else { return Ok((Vec::new(), 0)) };
    let (mut out, mut damaged) = (Vec::new(), 0);
    for e in v.list_dir(dir)?.iter().filter(|e| is_photo_file(e)) {
        match head(v, e, key) {
            Ok(h) => out.push(item(&e.name, &h)),
            Err(_) => damaged += 1,
        }
    }
    newest_first(&mut out);
    Ok((out, damaged))
}

fn head(v: &Volume, e: &DirEntry, key: &Key) -> Result<Head, String> {
    let start = v.read_file_start(&e.entry(), START)?;
    Head::open(key, &start).filter(|h| h.file_len() == e.size as u64).ok_or_else(|| String::from("This photo is damaged."))
}

/// Decrypt the photo in `e` up to its byte `max`, giving `each` a megabyte at a time.
fn decrypt(v: &Volume, e: &DirEntry, h: &Head, max: u64, mut each: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let mut sealed = alloc::vec![0; RUN as usize * (PIECE + TAG)];
    let mut k = 0;
    while k < h.pieces() && k * (PIECE as u64) < max.max(1) {
        let n = v.read_file_range(e.first, e.size as u64, START as u64 + k * (PIECE + TAG) as u64, &mut sealed)?;
        each(&h.open_pieces(k, &sealed[..n]).ok_or("This photo is damaged.")?)?;
        k += RUN;
    }
    Ok(())
}

/// The photo at `path` of the open album: the whole of it, or its first `max` bytes.
pub(super) fn read(path: &str, max: usize) -> Option<Vec<u8>> {
    let key = KEY.lock().clone()?;
    let (v, e) = find(path).ok()?;
    let h = head(&v, &e, &key).ok()?;
    let mut out = Vec::new();
    out.try_reserve_exact(h.size.min(max as u64) as usize).ok()?;
    let r = decrypt(&v, &e, &h, max as u64, |b| {
        out.extend_from_slice(&b[..b.len().min(max - out.len())]);
        Ok(())
    });
    r.ok().map(|_| out)
}

/// Is the photo in `sealed` the same as the plain file `plain`? Both come from the drive.
fn same(v: &Volume, sealed: &DirEntry, plain: &DirEntry, key: &Key) -> Result<bool, String> {
    let h = head(v, sealed, key)?;
    let (mut at, mut equal) = (0, h.size == plain.size as u64);
    let mut there = Vec::new();
    decrypt(v, sealed, &h, u64::MAX, |b| {
        there.resize(b.len(), 0);
        let n = v.read_file_range(plain.first, plain.size as u64, at, &mut there)?;
        equal &= n == b.len() && there == b;
        at += n as u64;
        Ok(())
    })?;
    Ok(equal && at == plain.size as u64)
}

/// Do `each` for all `paths`, saying how far it is; stops at the first that fails.
fn work<T>(paths: &[String], verb: &str, each: impl Fn(&str) -> Result<T, String>) -> (Vec<(String, T)>, Option<String>) {
    let mut done = Vec::new();
    for (k, p) in paths.iter().enumerate() {
        now_doing(Some(if paths.len() == 1 { format!("{verb}...") } else { format!("{verb} {} of {}...", k + 1, paths.len()) }));
        match each(p) {
            Ok(t) => done.push((p.clone(), t)),
            Err(e) => {
                let left = paths.len() - k;
                return (done, Some(format!("{} stayed where {}: {e}", items(left), if left == 1 { "it was" } else { "they were" })));
            }
        }
    }
    (done, None)
}

/// Write a new file `name` in folder `dir` of `len` bytes, which `fill` hands over.
fn write_new(v: &Volume, dir: u32, name: &str, len: u64, fill: impl FnOnce(&mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String>) -> Result<DirEntry, String> {
    if len == 0 {
        return v.create_file_in(dir, name);
    }
    let mut stream = v.stream_start(len as usize)?;
    let filled = fill(&mut |b| v.stream_push(&mut stream, b)).and_then(|_| v.create_file_in(dir, name));
    let e = match filled {
        Ok(e) => e,
        Err(why) => {
            let _ = v.stream_abort(stream);
            return Err(why);
        }
    };
    if let Err(why) = v.stream_finish(stream, &e.entry()) {
        let _ = v.delete_entry(&e);
        return Err(why);
    }
    v.find_name(dir, name)?.ok_or_else(|| String::from("It couldn't be written."))
}

/// Encrypt the photo at `path` into the album, and remove it where it was.
fn add(key: &Key, path: &str) -> Result<(), String> {
    let (v, old) = find(path)?;
    let dir = folder_dir(&v, folder())?.ok_or("The private album isn't there any more.")?;
    let (album, name) = split(path);
    let h = Head::new(random(), name, album, old.date, old.time, old.size as u64);
    let next = v.list_dir(dir)?.iter().filter_map(|e| e.name.get(1..e.name.len().checked_sub(4)?)?.parse::<u32>().ok()).max().unwrap_or(0) + 1;
    let file = format!("P{next:06}.LGP");
    let new = write_new(&v, dir, &file, h.file_len(), |push| {
        push(&h.seal(key, random())?)?;
        let mut plain = alloc::vec![0; RUN as usize * PIECE];
        for k in (0..h.pieces()).step_by(RUN as usize) {
            let n = v.read_file_range(old.first, old.size as u64, k * PIECE as u64, &mut plain)?;
            push(&h.seal_pieces(k, &plain[..n])?)?;
        }
        Ok(())
    })?;
    if !same(&v, &new, &old, key).unwrap_or(false) {
        let _ = v.delete_entry(&new);
        return Err(String::from("the encrypted copy wasn't the same"));
    }
    // (Not to the Recycle Bin: there anyone could still see it.)
    if let Err(e) = v.wipe(&old.entry()) {
        crate::println!("gallery: a photo's old place wasn't overwritten: {e}");
    }
    v.delete_entry(&old)
}

/// Decrypt the photo at `path` back into its album, and remove it here.
fn take_out(key: &Key, path: &str) -> Result<(), String> {
    let (v, old) = find(path)?;
    let h = head(&v, &old, key)?;
    let dir = match folder_dir(&v, &h.album)? {
        Some(d) => d,
        // Its album is gone: into the one new albums are in.
        None => match folder_dir(&v, album_home())? {
            Some(d) => d,
            None => v.folder(v.create_dir_in(v.folder(0), album_home())?.first),
        },
    };
    let name = crate::files::copy_name(&v, dir, &h.name)?;
    let new = write_new(&v, dir, &name, h.size, |push| decrypt(&v, &old, &h, u64::MAX, push))?;
    if !same(&v, &old, &new, key).unwrap_or(false) {
        let _ = v.delete_entry(&new);
        return Err(String::from("the decrypted copy wasn't the same"));
    }
    v.set_date(&new, h.date, h.time)?;
    v.delete_entry(&old)
}

/// Bring photos back into their albums, or delete them for good.
pub(super) fn remove(paths: Vec<String>, back: bool) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    let Some(key) = KEY.lock().clone().filter(|_| !paths.is_empty()) else { return };
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::sched::spawn_sized(512 * 1024, move || {
        stop_video();
        let (done, error) = if back {
            work(&paths, "Decrypting", |p| take_out(&key, p))
        } else {
            work(&paths, "Deleting", |p| find(p).and_then(|(v, e)| v.delete_entry(&e)))
        };
        {
            let mut s = STATE.lock();
            s.private.retain(|i| !done.iter().any(|(p, _)| *p == i.path));
            if s.scope == Scope::Private {
                if matches!(s.page, Page::One(_)) {
                    s.page = Page::Grid;
                    s.big = None;
                }
                refilter(&mut s);
                s.picking &= !s.picked.is_empty();
            }
        }
        BUSY.store(false, Ordering::SeqCst);
        now_doing(None);
        if back {
            reload();
            crate::files::refresh_here();
            crate::desktop::files_changed();
        }
        say(&error.unwrap_or_else(|| format!("{} {}", items(done.len()), if back { "back in their album" } else { "deleted for good" })));
    });
}

/// Remove the made-up photos' album.
pub(super) fn clear_demo(v: &Volume) -> Result<(), String> {
    match v.find_name(v.folder(0), DEMO_PRIVATE)?.filter(|e| e.is_dir && e.attr & 2 != 0) {
        Some(e) => v.delete_tree(&e).map(|_| ()),
        None => Ok(()),
    }
}
