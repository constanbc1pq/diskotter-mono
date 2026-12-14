//! Conservative small-image AVC reconstruction. Recover a single physical
//! assignment per logical block. Ambiguous slots are never guessed.
use super::{inspect, Status};
use std::collections::HashSet;

pub struct Mapping {
    pub bytes: usize,
    pub blocks: Vec<usize>,
    pub unit: usize,
    pub video_tracks: usize,
    pub audio_tracks: usize,
}
fn word(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}
fn check_nal(chunk: &[u8], pos: usize, n: usize) -> bool {
    let mut i = pos;
    let end = i + n;
    for _ in 0..128 {
        if i + 5 > chunk.len() {
            return i > pos;
        }
        let Some(size) = word(chunk, i) else {
            return false;
        };
        let kind = chunk[i + 4];
        if size == 0 || kind & 128 != 0 || !matches!(kind & 31, 1 | 5 | 6 | 7 | 8 | 9 | 12) {
            return false;
        }
        i += 4 + size;
        if i >= end {
            return i == end;
        }
    }
    false
}
fn solve(
    raw: &[u8],
    unit: usize,
    start: usize,
    movies: &[usize],
    budget: &mut u64,
) -> Option<Mapping> {
    let head = raw.get(start..start + unit)?;
    let mut front = false;
    let mut at = 0;
    let mut end = None;
    for _ in 0..32 {
        let n = word(head, at)?;
        if n < 8 {
            return None;
        }
        match head.get(at + 4..at + 8)? {
            b"moov" => front = true,
            b"mdat" => {
                end = Some(at + n);
                break;
            }
            b"free" | b"wide" | b"ftyp" | b"skip" => {}
            _ => return None,
        }
        at += n;
    }
    let end = end?;
    if end > raw.len() {
        return None;
    }
    let mut fixed = vec![(0, start / unit)];
    let total = if front {
        end
    } else {
        let mut options = movies.iter().copied().filter(|p| p % unit == end % unit);
        let m = options.next()?;
        if options.next().is_some() {
            return None;
        }
        let n = word(raw, m)?;
        if n < 16 || n > 16 << 20 || m + n > raw.len() {
            return None;
        }
        for j in 0..(m % unit + n).div_ceil(unit) {
            fixed.push((end / unit + j, m / unit + j));
        }
        end + n
    };
    if total > raw.len() || total > 64 << 20 {
        return None;
    }
    let mut slots = vec![None; total.div_ceil(unit)];
    let mut taken = HashSet::new();
    for (l, p) in fixed {
        if slots[l] == Some(p) {
            continue;
        }
        if slots[l].replace(p).is_some() || !taken.insert(p) {
            return None;
        }
    }
    let parsed = inspect(total as u64, |off, n| {
        let mut out = Vec::with_capacity(n);
        let mut cur = off as usize;
        while out.len() < n {
            let phys = slots[cur / unit]? * unit + cur % unit;
            let size = (unit - cur % unit).min(n - out.len());
            out.extend(raw.get(phys..phys + size)?);
            cur += size;
        }
        Some(out)
    });
    if parsed.report.checks.structure != Status::StructureReadable {
        return None;
    }
    let tracks = &parsed.report.tracks;
    let mut rules = vec![vec![]; slots.len()];
    for &(track, offset, len) in &parsed.packets {
        if tracks[track as usize].kind != "video" {
            continue;
        }
        let off = offset as usize;
        if off % unit + 5 <= unit {
            rules[off / unit].push((off % unit, len as usize))
        }
    }
    let mut todo: Vec<_> = (0..slots.len()).filter(|&i| slots[i].is_none()).collect();
    todo.sort_by_key(|&i| std::cmp::Reverse(rules[i].len()));
    for i in todo {
        if rules[i].is_empty() {
            return None;
        }
        let mut best = None;
        for (k, chunk) in raw.chunks_exact(unit).enumerate() {
            if taken.contains(&k) {
                continue;
            }
            *budget = budget.checked_sub(1)?;
            if rules[i].iter().all(|&(p, n)| check_nal(chunk, p, n)) {
                if best.replace(k).is_some() {
                    return None;
                }
            }
        }
        let k = best?;
        slots[i] = Some(k);
        taken.insert(k);
    }
    let blocks = slots.into_iter().collect::<Option<Vec<_>>>()?;
    // Revalidate the complete NAL sequence across every join, including a
    // length field split across two non-adjacent physical blocks.
    let mut bytes = Vec::with_capacity(total);
    for &k in &blocks {
        let count = unit.min(total - bytes.len());
        bytes.extend(raw.get(k * unit..k * unit + count)?);
    }
    for &(track, off, n) in &parsed.packets {
        if tracks[track as usize].kind == "video" && !check_nal(&bytes, off as usize, n as usize) {
            return None;
        }
    }
    Some(Mapping {
        bytes: total,
        blocks,
        unit,
        video_tracks: tracks.iter().filter(|t| t.kind == "video").count(),
        audio_tracks: tracks.iter().filter(|t| t.kind == "audio").count(),
    })
}

pub fn search(raw: &[u8], mut active: impl FnMut() -> bool) -> (Vec<Mapping>, usize) {
    let mut movies = vec![];
    for (i, &c) in raw.iter().enumerate() {
        if c == b'm' && i >= 4 && raw.get(i..i + 4) == Some(b"moov") {
            movies.push(i - 4);
            if movies.len() > 2048 {
                return (vec![], 1);
            }
        }
    }
    let mut budget = 8_000_000u64;
    let mut rejected = 0;
    let mut found = vec![];
    let mut occupied = vec![];
    for (block, chunk) in raw.chunks_exact(4096).enumerate() {
        if &chunk[4..8] != b"ftyp" {
            continue;
        }
        if rejected + found.len() >= 128 || budget == 0 || !active() {
            rejected += 1;
            break;
        }
        let start = block * 4096;
        let mapping = [65536, 32768, 131072, 16384, 8192, 4096]
            .into_iter()
            .filter(|n| start % n == 0)
            .find_map(|unit| solve(raw, unit, start, &movies, &mut budget));
        let Some(map) = mapping else {
            rejected += 1;
            continue;
        };
        let ranges: Vec<_> = map
            .blocks
            .iter()
            .map(|&k| k * map.unit..(k + 1) * map.unit)
            .collect();
        if ranges.iter().any(|r| {
            occupied
                .iter()
                .any(|q: &std::ops::Range<usize>| q.start < r.end && r.start < q.end)
        }) {
            rejected += 1;
            continue;
        }
        occupied.extend(ranges);
        found.push(map);
    }
    (found, rejected)
}
