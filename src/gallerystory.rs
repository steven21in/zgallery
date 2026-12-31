//! Stories: photos taken on the same day or on days in a row, put together by themselves
//! and shown over the whole screen with a title, each photo slowly moving.

use super::*;

/// So many photos make a story, and so many are shown of a long one.
const MIN: usize = 5;
const MAX: usize = 24;
/// A story covers no more days than these, however many are in a row.
const DAYS: i64 = 14;
const STORIES: usize = 60;

#[derive(Clone)]
pub(super) struct Story {
    pub title: String,
    /// All its photos, the first taken first.
    pub paths: Vec<String>,
}

/// The stories there are, newest first.
pub(super) fn list(all: &[Item]) -> Vec<Story> {
    // (Screenshots are no memories, and the slide show plays no videos.)
    let mut photos = all.iter().filter(|i| !i.album().is_empty() && !is_video(&i.path)).filter_map(|i| Some((find::day_number(i.date)?, i))).peekable();
    let mut out = Vec::new();
    while let Some((last, first_item)) = photos.next() {
        let (mut first, mut group) = (last, alloc::vec![first_item]);
        while let Some((day, i)) = photos.next_if(|(day, _)| first - day <= 1 && last - day < DAYS) {
            first = day;
            group.push(i);
        }
        if group.len() >= MIN && out.len() < STORIES {
            out.push(Story { title: title(first, last), paths: group.iter().rev().map(|i| i.path.clone()).collect() });
        }
    }
    out
}

/// "Today", "14 July 2025", "14 to 18 July", "30 June to 2 July 2024".
pub(super) fn title(first: i64, last: i64) -> String {
    let now = today();
    if (first, last) == (now - 1, now) {
        return String::from("Yesterday and Today");
    }
    if first == last && now - last < 2 {
        return String::from(if last == now { "Today" } else { "Yesterday" });
    }
    let this = crate::time::civil_from_days(now).0;
    let ((y1, m1, d1), (y2, m2, d2)) = (crate::time::civil_from_days(first), crate::time::civil_from_days(last));
    let month = |m: u32| crate::time::MONTHS[m as usize - 1];
    let end = if y2 == this { format!("{d2} {}", month(m2 as u32)) } else { format!("{d2} {} {y2}", month(m2 as u32)) };
    if first == last {
        end
    } else if (y1, m1) == (y2, m2) {
        format!("{d1} to {end}")
    } else if y1 == y2 {
        format!("{d1} {} to {end}", month(m1 as u32))
    } else {
        format!("{d1} {} {y1} to {end}", month(m1 as u32))
    }
}

/// Play story `k` of the page.
pub(super) fn play(k: usize) {
    if let Some((title, names)) = shown(k) {
        show::start_story(names, title);
    }
}

/// The title of story `k` and the photos of it that are shown.
pub(super) fn shown(k: usize) -> Option<(String, Vec<String>)> {
    let (story, names) = {
        let s = STATE.lock();
        let story = list(&s.all).into_iter().nth(k)?;
        let by: alloc::collections::BTreeMap<&str, &Item> = s.all.iter().map(|i| (i.path.as_str(), i)).collect();
        // Of shots that look alike right after one another only the first, and favourites.
        let mut names: Vec<String> = Vec::new();
        let mut before: Option<find::Look> = None;
        for p in &story.paths {
            let look = by.get(p.as_str()).and_then(|i| i.look.or_else(|| i.thumb.as_ref().map(|t| find::Look::of(t))));
            let alike = matches!((&before, &look), (Some(a), Some(b)) if a.like(b));
            if !alike || s.favourites.contains(p) {
                names.push(p.clone());
            }
            before = look;
        }
        (story, names)
    };
    Some((story.title, some_of(names)))
}

/// Of many photos some from the first to the last.
pub(super) fn some_of(names: Vec<String>) -> Vec<String> {
    let n = names.len();
    if n > MAX { (0..MAX).map(|i| names[i * (n - 1) / (MAX - 1)].clone()).collect() } else { names }
}
