//! Conservative small-image AVC reconstruction. Recover a single physical
//! assignment per logical block. Ambiguous slots are never guessed.
use super::{inspect, Status};
use std::collections::HashSet;

/// Comparative hint only. A matching timeline cannot prove common origin.
#[derive(serde::Serialize, Clone)]
pub struct VideoProfile {
    pub width: u16,
    pub height: u16,
    pub samples: u32,
    pub duration_ms: u64,
    pub possible_proxy: bool,
}
impl VideoProfile {
    fn from_tracks(tracks: &[super::Track]) -> Option<Self> {
        let mut videos = tracks.iter().filter(|t| t.kind == "video");
        let v = videos.next()?;
        let (width, height) = v.dimensions?;
        let duration_ms = v.duration_ms.parse().ok()?;
        if videos.next().is_some()
            || width == 0
            || height == 0
            || duration_ms == 0
            || v.samples == 0
        {
            return None;
        }
        Some(Self {
            width,
            height,
            duration_ms,
            samples: v.samples,
            possible_proxy: false,
        })
    }
    fn smaller_than(&self, other: &Self) -> bool {
        let (w, h) = (u64::from(self.width), u64::from(self.height));
        let (x, y) = (u64::from(other.width), u64::from(other.height));
        self.samples == other.samples
            && self.duration_ms.abs_diff(other.duration_ms) <= 40
            && 2 * w * h <= x * y
            && (w * y).abs_diff(x * h) * 100 <= x * h
    }
}
pub struct Mapping {
    pub profile: Option<VideoProfile>,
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
/// Each elementary stream begins with the codec configuration and an IDR.
/// No synthetic padding, audio or invented timestamps are inserted.
pub struct Clip {
    pub profile: Option<VideoProfile>,
    pub source: usize,
    pub unit: usize,
    pub first: usize,
    pub track_samples: u32,
    pub count: usize,
    pub data: Vec<u8>,
}
fn annex_config(b: &[u8]) -> Option<Vec<u8>> {
    let marker = b.windows(4).position(|s| s == b"avcC")?;
    let size = word(b, marker.checked_sub(4)?)?;
    let data = b.get(marker + 4..marker - 4 + size)?;
    if *data.first()? != 1 || data.get(4)? & 3 != 3 {
        return None;
    }
    let mut pos = 5;
    let mut out = vec![];
    for kind in [7, 8] {
        let n = data.get(pos)? & if kind == 7 { 31 } else { 255 };
        if n == 0 {
            return None;
        }
        pos += 1;
        for _ in 0..n {
            let len = u16::from_be_bytes(data.get(pos..pos + 2)?.try_into().ok()?) as usize;
            pos += 2;
            let part = data.get(pos..pos + len)?;
            if part.first()? & 31 != kind {
                return None;
            }
            out.extend([0, 0, 0, 1]);
            out.extend(part);
            pos += len;
        }
    }
    Some(out)
}
fn annex_sample(
    raw: &[u8],
    slots: &[Option<usize>],
    unit: usize,
    mut at: usize,
    len: usize,
) -> Option<(bool, Vec<u8>)> {
    if len > 8 << 20 {
        return None;
    }
    let mut data = Vec::with_capacity(len);
    while data.len() < len {
        let off = slots.get(at / unit)?.as_ref()? * unit + at % unit;
        let n = (unit - at % unit).min(len - data.len());
        data.extend_from_slice(raw.get(off..off + n)?);
        at += n
    }
    let mut i = 0;
    let mut idr = false;
    let mut slice = false;
    for _ in 0..128 {
        let n = word(&data, i)?;
        let typ = *data.get(i + 4)? & 31;
        if n == 0
            || i + 4 + n > len
            || data[i + 4] & 128 != 0
            || !matches!(typ, 1 | 5 | 6 | 7 | 8 | 9 | 12)
        {
            return None;
        }
        idr |= typ == 5;
        slice |= matches!(typ, 1 | 5);
        data[i..i + 4].copy_from_slice(&[0, 0, 0, 1]);
        i += n + 4;
        if i == len {
            return slice.then_some((idr, data));
        }
    }
    None
}
fn solve(
    raw: &[u8],
    unit: usize,
    start: usize,
    movies: &[usize],
    budget: &mut u64,
    clips: &mut Vec<Clip>,
    active: &mut impl FnMut() -> bool,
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
    let mut movie = 0;
    let mut split_tail = None;
    let total = if front {
        end
    } else {
        let mut options = movies.iter().copied().filter(|p| p % unit == end % unit);
        let m = options.next()?;
        movie = end;
        if options.next().is_some() {
            return None;
        }
        let n = word(raw, m)?;
        if n < 16 || n > 16 << 20 {
            return None;
        }
        let clusters = (m % unit + n).div_ceil(unit);
        if clusters == 2 {
            fixed.push((end / unit, m / unit));
            split_tail = Some(end / unit + 1);
        } else {
            if m + n > raw.len() {
                return None;
            }
            for j in 0..clusters {
                fixed.push((end / unit + j, m / unit + j));
            }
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
    let mapped = |slots: &[Option<usize>], off: usize, n: usize| {
        if off.checked_add(n)? > total {
            return None;
        }
        let mut out = Vec::with_capacity(n);
        let mut cur = off;
        while out.len() < n {
            let phys = slots[cur / unit]? * unit + cur % unit;
            let size = (unit - cur % unit).min(n - out.len());
            out.extend_from_slice(raw.get(phys..phys + size)?);
            cur += size;
        }
        Some(out)
    };
    let parse =
        |slots: &[Option<usize>]| inspect(total as u64, |off, n| mapped(slots, off as usize, n));
    // A fragmented two-block tail index cannot assume physical adjacency.
    // Require a unique continuation that satisfies the complete track tables.
    // Charge the full search up front so a truncated search never wins.
    if let Some(logical) = split_tail {
        let trials = raw.len() / unit;
        if trials > 4096 {
            return None;
        }
        let cost = ((total - movie).div_ceil(32).max(128) as u64).checked_mul(trials as u64)?;
        *budget = budget.checked_sub(cost)?;
        let mut best = None;
        for k in 0..trials {
            if k % 32 == 0 && !active() {
                return None;
            }
            if taken.contains(&k) {
                continue;
            }
            slots[logical] = Some(k);
            if parse(&slots).report.checks.structure == Status::StructureReadable
                && best.replace(k).is_some()
            {
                return None;
            }
        }
        let k = best?;
        slots[logical] = Some(k);
        taken.insert(k);
    }
    let parsed = parse(&slots);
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
            continue;
        }
        let mut best = None;
        for (k, chunk) in raw.chunks_exact(unit).enumerate() {
            if k % 1024 == 0 && !active() {
                return None;
            }
            if taken.contains(&k) {
                continue;
            }
            *budget = budget.checked_sub(1)?;
            if rules[i].iter().all(|&(p, n)| check_nal(chunk, p, n)) {
                if best.replace(k).is_some() {
                    best = None;
                    break;
                }
            }
        }
        let Some(k) = best else { continue };
        slots[i] = Some(k);
        taken.insert(k);
    }
    if slots.iter().any(Option::is_none) {
        let video: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.kind == "video")
            .collect();
        if video.len() != 1 || slots.iter().flatten().count() < 2 {
            return None;
        }
        let config = annex_config(&mapped(
            &slots,
            movie,
            if front {
                unit.min(total)
            } else {
                total - movie
            },
        )?)?;
        let mut pieces = vec![];
        let mut current: Option<Clip> = None;
        for (i, &(_, off, len)) in parsed
            .packets
            .iter()
            .filter(|p| p.0 as usize == video[0].0)
            .enumerate()
        {
            if i % 512 == 0 && !active() {
                return None;
            }
            let Some((idr, frame)) = annex_sample(raw, &slots, unit, off as usize, len as usize)
            else {
                if let Some(piece) = current.take() {
                    pieces.push(piece)
                }
                if pieces.len() >= 64 {
                    break;
                }
                continue;
            };
            if current.is_none() && idr {
                current = Some(Clip {
                    profile: VideoProfile::from_tracks(tracks),
                    source: start,
                    unit,
                    first: i,
                    track_samples: video[0].1.samples,
                    count: 0,
                    data: config.clone(),
                });
            }
            if let Some(clip) = &mut current {
                clip.data.extend(frame);
                clip.count += 1;
            }
        }
        if let Some(piece) = current {
            pieces.push(piece)
        }
        let score = |parts: &Vec<Clip>| parts.iter().map(|p| p.count).sum::<usize>();
        if score(&pieces) > score(clips) {
            *clips = pieces
        }
        return None;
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
        profile: VideoProfile::from_tracks(tracks),
        bytes: total,
        blocks,
        unit,
        video_tracks: tracks.iter().filter(|t| t.kind == "video").count(),
        audio_tracks: tracks.iter().filter(|t| t.kind == "audio").count(),
    })
}

pub fn search(raw: &[u8], mut active: impl FnMut() -> bool) -> (Vec<Mapping>, Vec<Clip>, usize) {
    let mut movies = vec![];
    for (i, &c) in raw.iter().enumerate() {
        if i % (1 << 20) == 0 && !active() {
            return (vec![], vec![], 1);
        }
        if c == b'm' && i >= 4 && raw.get(i..i + 4) == Some(b"moov") {
            movies.push(i - 4);
            if movies.len() > 2048 {
                return (vec![], vec![], 1);
            }
        }
    }
    let mut budget = 8_000_000u64;
    let mut rejected = 0;
    let mut found = vec![];
    let mut occupied = vec![];
    let mut clips = vec![];
    let mut remaining = 128usize << 20;
    for (block, chunk) in raw.chunks_exact(4096).enumerate() {
        if &chunk[4..8] != b"ftyp" {
            continue;
        }
        if rejected + found.len() >= 128 || budget == 0 || !active() {
            rejected += 1;
            break;
        }
        let start = block * 4096;
        let mut partial = vec![];
        let mapping = [65536, 32768, 131072, 16384, 8192, 4096]
            .into_iter()
            .filter(|n| start % n == 0)
            .find_map(|unit| {
                solve(
                    raw,
                    unit,
                    start,
                    &movies,
                    &mut budget,
                    &mut partial,
                    &mut active,
                )
            });
        let Some(map) = mapping else {
            for clip in partial {
                if clip.data.len() > remaining || clips.len() >= 256 {
                    break;
                }
                remaining -= clip.data.len();
                clips.push(clip);
            }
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
    // A larger stream might only have an excerpt. Its original index still
    // helps prevent mistaking a complete smaller proxy for the main file.
    let profiles: Vec<_> = found
        .iter()
        .filter_map(|m| m.profile.clone())
        .chain(clips.iter().filter_map(|c| c.profile.clone()))
        .collect();
    for profile in found
        .iter_mut()
        .filter_map(|m| m.profile.as_mut())
        .chain(clips.iter_mut().filter_map(|c| c.profile.as_mut()))
    {
        profile.possible_proxy = profiles.iter().any(|other| profile.smaller_than(other));
    }
    (found, clips, rejected)
}
