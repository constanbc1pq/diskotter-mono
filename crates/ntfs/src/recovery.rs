//! Candidate discovery. Paths are local hints, never destination paths.
use super::*;
use serde::Serialize;
pub mod apple;
pub mod card;
mod carve;
mod folders;
pub mod validate;
pub use folders::{deleted_in, folders, Folder};
#[derive(Serialize)]
pub struct SampleWindow {
    pub first: usize,
    pub count: usize,
    pub total: u32,
}
#[derive(Serialize)]
pub struct Candidate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<diskotter_inspect::fragments::VideoProfile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub samples: Option<SampleWindow>,
    pub record_id: u64,
    pub name: String,
    pub path: Option<String>,
    pub length: String,
    pub sha256: String,
    pub origin: &'static str,
    #[serde(skip)]
    data: Content,
}
enum Content {
    Local(Vec<u8>),
    Ranges(Vec<Run>),
}
#[derive(Serialize)]
pub struct ExcludedSpan {
    pub start: String,
    pub end: String,
    pub reason: &'static str,
}
#[derive(Serialize)]
pub struct Layout {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub excluded: Vec<ExcludedSpan>,
    pub volume_offset: String,
    pub limited: bool,
    pub cluster_bytes: u64,
    pub table_offset: String,
    pub candidates: Vec<Candidate>,
    pub withheld: usize,
}
impl Candidate {
    /// Compact, display-only overview in logical copy order. Return the first
    /// 16 physical spans, keeping offsets as decimal strings for JS precision.
    pub fn range_summary(&self) -> (usize, Vec<(String, String)>) {
        let Content::Ranges(runs) = &self.data else {
            return (0, Vec::new());
        };
        let mut spans = Vec::new();
        let mut count = 0;
        let mut end = None;
        for r in runs {
            if end != Some(r.off) {
                count += 1;
                if count <= 16 {
                    spans.push((r.off.to_string(), String::new()))
                }
            }
            end = r.off.checked_add(r.len);
            if count <= 16 {
                if let (Some(last), Some(stop)) = (spans.last_mut(), end) {
                    last.1 = stop.to_string();
                }
            }
        }
        (count, spans)
    }
    /// Stream a selected candidate through the original read-only source.
    /// Only commit a new output after this returns success.
    pub fn stream(&self, src: &dyn Source, mut consume: impl FnMut(&[u8]) -> bool) -> Result<()> {
        let mut h = Sha256::new();
        let mut push = |b: &[u8]| {
            h.update(b);
            if consume(b) {
                Ok(())
            } else {
                Err(Bad)
            }
        };
        match &self.data {
            Content::Local(b) => push(b)?,
            Content::Ranges(ranges) => {
                for r in ranges {
                    let mut n = 0;
                    while n < r.len {
                        let len = (r.len - n).min(MAX_WINDOW as u64);
                        push(&src.read(r.off + n, len as usize)?)?;
                        n += len;
                    }
                }
            }
        }
        if format!("{:x}", h.finalize()) != self.sha256 {
            return Err(Bad);
        }
        Ok(())
    }
    pub fn preview(&self, src: &dyn Source) -> Result<Vec<u8>> {
        match &self.data {
            Content::Local(b) => Ok(b[..b.len().min(512)].to_vec()),
            Content::Ranges(rr) => {
                let r = rr.first().ok_or(Bad)?;
                Ok(src.read(r.off, r.len.min(512) as usize)?)
            }
        }
    }
}
// Resolve the unnamed $MFT data stream incrementally. An extension record
// must already be addressable through verified runs. Never scan arbitrary
// disk offsets looking for a convenient matching record number.
fn table_runs(v: Volume, first: &Record) -> Result<Vec<Run>> {
    let mut runs = vec![];
    if first.links.is_empty() {
        let [Part {
            data: Data::External { first: 0, map, .. },
            ..
        }] = first.parts.as_slice()
        else {
            return Err(Unsupported);
        };
        return Ok(map.clone());
    }
    let mut expected = 0u64;
    for link in &first.links {
        let id = link.reference & MASK;
        if link.vcn != expected || expected == 0 && id != 0 {
            return Err(Bad);
        }
        let extra;
        let rec = if id == 0 {
            first
        } else {
            let mut skip = id.checked_mul(v.record as u64).ok_or(Bad)?;
            let mut buf = Vec::with_capacity(v.record);
            for r in &runs {
                let r: &Run = r;
                if skip >= r.len {
                    skip -= r.len;
                    continue;
                }
                let n = (v.record - buf.len()).min((r.len - skip) as usize);
                buf.extend(v.read(r.off + skip, n)?);
                skip = 0;
                if buf.len() == v.record {
                    break;
                }
            }
            if buf.len() != v.record {
                return Err(Unsupported);
            }
            extra = parse(v, buf)?;
            if extra.base != first.seq << 48 || extra.deleted || extra.dir {
                return Err(Bad);
            }
            &extra
        };
        if rec.seq != link.reference >> 48 {
            return Err(Bad);
        }
        let part = rec
            .parts
            .iter()
            .find(|p| p.ident == link.ident)
            .ok_or(Bad)?;
        let Data::External {
            first: lo,
            last,
            map,
            ..
        } = &part.data
        else {
            return Err(Bad);
        };
        if *lo != expected || runs.len() + map.len() > 65536 {
            return Err(Bad);
        }
        runs.extend_from_slice(map);
        expected = last.checked_add(1).ok_or(Bad)?;
    }
    Ok(runs)
}
fn records(v: Volume) -> Result<Records> {
    let first = parse(v, v.read(v.mft, v.record)?)?;
    if first.deleted || first.base != 0 || first.name.as_ref().map(|x| x.1.as_str()) != Some("$MFT")
    {
        return Err(Unsupported);
    }
    let map = table_runs(v, &first)?;
    if map.first().map(|r| r.off) != Some(v.mft) {
        return Err(Bad);
    }
    let Data::External {
        first: 0, logical, ..
    } = &first.parts.first().ok_or(Bad)?.data
    else {
        return Err(Bad);
    };
    if *logical > 2u64 << 30
        || *logical % v.record as u64 != 0
        || *logical / v.record as u64 > 2_000_000
    {
        return Err(Limit);
    }
    // MFT runs need not end on file-record boundaries. Carry the unfinished
    // bytes across runs and discard each completed window.
    let mut all = Records::new();
    let mut id = 0u64;
    let mut carry = Vec::new();
    let mut pending = None;
    visit(v, &map, *logical, |chunk| {
        if pending.is_some() {
            return;
        }
        carry.extend_from_slice(chunk);
        let mut blocks = carry.chunks_exact(v.record);
        for block in blocks.by_ref() {
            if &block[..4] == b"FILE" {
                match parse(v, block.to_vec()) {
                    Ok(item) => {
                        all.insert(id, item);
                    }
                    Err(e) if matches!(id, 0 | 5 | 6) => {
                        pending = Some(e);
                        return;
                    }
                    Err(Source(e)) => {
                        pending = Some(Source(e));
                        return;
                    }
                    // Unsupported streams cannot be candidates or ancestors.
                    // Live allocations remain protected by the volume bitmap.
                    Err(_) => {}
                }
            }
            id += 1;
        }
        let keep = blocks.remainder().len();
        carry.drain(..carry.len() - keep);
    })?;
    if let Some(e) = pending {
        return Err(e);
    }
    if !carry.is_empty() {
        return Err(Bad);
    }
    if !all.get(&5).is_some_and(|f| f.dir && !f.deleted) {
        return Err(Bad);
    }
    Ok(all)
}
struct Occupied {
    bits: Vec<u8>,
    cluster: u64,
}
impl Occupied {
    fn new(v: Volume, all: &Records) -> Result<Self> {
        let rec = all
            .get(&6)
            .filter(|r| {
                !r.deleted
                    && r.parts.len() == 1
                    && r.name.as_ref().is_some_and(|n| n.1 == "$Bitmap")
            })
            .ok_or(Bad)?;
        let mut bits = collect(v, &rec.parts[0].data, 256 << 20)?;
        if bits.len() as u64 * 8 < v.size / v.cluster {
            return Err(Bad);
        }
        for r in all.values().filter(|r| !r.deleted) {
            for p in &r.parts {
                if let Data::External { map, .. } = &p.data {
                    for run in map {
                        for cluster in run.off / v.cluster..(run.off + run.len) / v.cluster {
                            let b = bits.get_mut((cluster / 8) as usize).ok_or(Bad)?;
                            *b |= 1 << (cluster % 8);
                        }
                    }
                }
            }
        }
        Ok(Self {
            bits,
            cluster: v.cluster,
        })
    }
    fn free(&self, run: &Run) -> bool {
        (run.off / self.cluster..(run.off + run.len).div_ceil(self.cluster)).all(|c| {
            self.bits
                .get((c / 8) as usize)
                .is_some_and(|b| b & (1 << (c % 8)) == 0)
        })
    }
}
pub fn recycle_path(buf: &[u8], expected: u64) -> Result<String> {
    if num::<8>(buf, 8)? != expected {
        return Err(Bad);
    }
    let text = match num::<8>(buf, 0)? {
        1 => buf.get(24..544).ok_or(Bad)?,
        2 => {
            let n = num::<4>(buf, 24)? as usize;
            if n > 32768 {
                return Err(Limit);
            }
            buf.get(28..28 + 2 * n).ok_or(Bad)?
        }
        _ => return Err(Unsupported),
    };
    let words: Vec<_> = text
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|w| *w != 0)
        .collect();
    let name = String::from_utf16(&words)
        .map_err(|_| Bad)?
        .replace('\\', "/");
    if !name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) || !name[1..].starts_with(":/")
    {
        return Err(Bad);
    }
    let tail = &name[3..];
    if tail
        .split('/')
        .any(|s| s.is_empty() || s == "." || s == ".." || s.contains(':'))
    {
        return Err(Bad);
    }
    Ok(tail.into())
}
fn candidate(
    v: Volume,
    parts: Vec<&Data>,
    used: &Occupied,
    budget: &mut u64,
) -> Result<(Content, u64, String)> {
    let mut hash = Sha256::new();
    let length = match parts.first().ok_or(Bad)? {
        Data::Local(b) => b.len() as u64,
        Data::External {
            first: 0, logical, ..
        } => *logical,
        _ => return Err(Bad),
    };
    if length > *budget {
        return Err(Limit);
    }
    let content = match parts[0] {
        Data::Local(b) => {
            hash.update(b);
            Content::Local(b.clone())
        }
        Data::External { .. } => {
            let mut ranges = vec![];
            let mut left = length;
            for p in parts {
                let Data::External { map, .. } = p else {
                    return Err(Bad);
                };
                for r in map {
                    if left == 0 || !used.free(r) {
                        return Err(Bad);
                    }
                    let n = r.len.min(left);
                    visit(v, std::slice::from_ref(r), n, |b| hash.update(b))?;
                    ranges.push(Run {
                        off: r.off + v.start,
                        len: n,
                    });
                    left -= n;
                }
            }
            if left != 0 || ranges.is_empty() {
                return Err(Bad);
            }
            Content::Ranges(ranges)
        }
    };
    *budget -= length;
    Ok((content, length, format!("{:x}", hash.finalize())))
}
fn build(
    v: Volume,
    all: &Records,
    used: &Occupied,
    old: bool,
    budget: &mut u64,
    scope: Option<folders::Scope<'_>>,
) -> Result<Layout> {
    let mut layout = Layout {
        excluded: vec![],
        volume_offset: v.start.to_string(),
        limited: false,
        cluster_bytes: v.cluster,
        table_offset: v.mft.to_string(),
        candidates: vec![],
        withheld: 0,
    };
    let mut info: BTreeMap<(u64, &str), Vec<&Record>> = BTreeMap::new();
    let recycle = |parent: u64| {
        let Some(node) = all.get(&(parent & MASK)) else {
            return false;
        };
        if !node.dir || node.deleted || node.seq != parent >> 48 || node.reparse {
            return false;
        }
        let Ok(p) = path(all, parent & MASK) else {
            return false;
        };
        let mut names = p.split('/');
        names
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("$Recycle.Bin"))
            && names.next().is_none_or(|s| s.starts_with("S-1-"))
            && names.next().is_none()
    };
    for f in all.values().filter(|f| f.deleted && !f.dir) {
        if let Some((parent, name)) = &f.name {
            if let Some(k) = name.strip_prefix("$I").filter(|_| recycle(*parent)) {
                info.entry((*parent, k)).or_default().push(f)
            }
        }
    }
    for (&id, r) in all {
        if id < 16 || r.dir || r.deleted == old || r.base != 0 {
            continue;
        }
        let Some((parent, name)) = &r.name else {
            continue;
        };
        if recycle(*parent) && name.starts_with("$I") {
            continue;
        }
        if r.reparse {
            continue;
        }
        let Ok(streams) = parts(all, id, r) else {
            if scope.is_none() {
                layout.withheld += 1
            }
            continue;
        };
        let length = match streams.first() {
            Some(Data::Local(b)) => b.len() as u64,
            Some(Data::External { logical, .. }) => *logical,
            None => continue,
        };
        let mut origin = if old {
            "prior_layout"
        } else {
            "deleted_record"
        };
        let mut hint = path(all, id).ok();
        if let Some(k) = name.strip_prefix("$R").filter(|_| recycle(*parent)) {
            origin = "recycle_pair";
            hint = info
                .get(&(*parent, k))
                .filter(|x| x.len() == 1)
                .and_then(|x| match x[0].parts.as_slice() {
                    [Part {
                        data: Data::Local(b),
                        ..
                    }] => recycle_path(b, length).ok(),
                    _ => None,
                });
        }
        // Scope first. Never read or hash an out-of-scope file and never
        // surface an orphan in a folder-only result.
        if let Some(scope) = scope {
            let Some(full) = hint.as_deref() else {
                continue;
            };
            if !scope.contains(all, *parent, full, origin == "recycle_pair") {
                continue;
            }
        }
        if layout.candidates.len() >= 20_000 {
            layout.limited = true;
            break;
        }
        let res = candidate(v, streams, used, budget);
        let (data, length, sha256) = match res {
            Ok(x) => x,
            Err(Limit) => {
                layout.limited = true;
                layout.withheld += 1;
                continue;
            }
            Err(Source(ReadError::InvalidSource)) => return Err(Bad),
            Err(_) => {
                layout.withheld += 1;
                continue;
            }
        };
        let name = hint
            .as_deref()
            .and_then(|s| s.rsplit('/').next())
            .unwrap_or(name)
            .to_string();
        layout.candidates.push(Candidate {
            profile: None,
            samples: None,
            record_id: id,
            name,
            path: hint,
            length: length.to_string(),
            sha256,
            origin,
            data,
        });
    }
    Ok(layout)
}
/// A previously authorized partition. All data offsets remain absolute for
/// later preview and export through the same read-only source.
pub struct Partition<'a>(Volume<'a>);
impl<'a> Partition<'a> {
    pub fn open(src: &'a dyn Source, start: u64, len: u64) -> Result<Self> {
        Ok(Self(Volume::boot(src, start, len)?))
    }
    /// Re-check the current volume bitmap immediately before a live batch.
    /// Re-resolve resident records too, since their payload is cached in RAM.
    pub fn verify_selected(&self, layout: &Layout, indices: &[usize]) -> Result<()> {
        let v = self.0;
        if v.start.to_string() != layout.volume_offset {
            return Err(Bad);
        }
        let active = records(v)?;
        let used = Occupied::new(v, &active)?;
        for &index in indices {
            let file = layout.candidates.get(index).ok_or(Bad)?;
            let historical = matches!(file.origin, "prior_layout" | "anonymous_content");
            if !historical {
                let rec = active.get(&file.record_id).ok_or(Bad)?;
                if !rec.deleted || rec.dir || rec.reparse {
                    return Err(Bad);
                }
                let streams = parts(&active, file.record_id, rec)?;
                let mut budget = MAX_HASH;
                let (content, len, hash) = candidate(v, streams, &used, &mut budget)?;
                if hash != file.sha256 || len.to_string() != file.length {
                    return Err(Bad);
                }
                match (&content, &file.data) {
                    (Content::Local(one), Content::Local(two)) if one == two => {}
                    (Content::Ranges(one), Content::Ranges(two))
                        if one.len() == two.len()
                            && one
                                .iter()
                                .zip(two)
                                .all(|(a, b)| a.off == b.off && a.len == b.len) => {}
                    _ => return Err(Bad),
                }
                if file.origin == "deleted_record"
                    && path(&active, file.record_id).ok() != file.path
                {
                    return Err(Bad);
                }
            }
            if let Content::Ranges(runs) = &file.data {
                for r in runs {
                    let off = r.off.checked_sub(v.start).ok_or(Bad)?;
                    if !used.free(&Run { off, len: r.len }) {
                        return Err(Bad);
                    }
                }
            }
        }
        Ok(())
    }
    pub fn folder_by_reference(&self, path: &str, reference: u64) -> Result<Option<Folder>> {
        Ok(folders::selected(&records(self.0)?, path, reference))
    }
    pub fn folders(&self) -> Result<Vec<Folder>> {
        folders::available(&records(self.0)?)
    }
    pub fn deleted_in(&self, dir: &Folder, recursive: bool) -> Result<Layout> {
        folders::in_volume(self.0, dir, recursive)
    }
    pub fn deleted(&self) -> Result<Layout> {
        deleted_volume(self.0)
    }
    pub fn formatted(&self) -> Result<Vec<Layout>> {
        formatted_volume(self.0)
    }
}
pub fn deleted(source: &dyn Source) -> Result<Layout> {
    deleted_volume(Volume::locate(source)?)
}
fn deleted_volume(v: Volume) -> Result<Layout> {
    let all = records(v)?;
    let used = Occupied::new(v, &all)?;
    let mut budget = MAX_HASH;
    build(v, &all, &used, false, &mut budget, None)
}

/// Find self-describing earlier MFTs. The current BPB is used for volume bounds
/// only. Never join a historical record to the current directory tree.
pub fn formatted(source: &dyn Source) -> Result<Vec<Layout>> {
    formatted_volume(Volume::locate(source)?)
}
fn formatted_volume(live: Volume) -> Result<Vec<Layout>> {
    let current = records(live)?;
    let used = Occupied::new(live, &current)?;
    let mut found = Vec::new();
    let mut off = 0;
    let mut budget = MAX_HASH;
    let mut probes = 0;
    let mut hits = vec![];
    let limit = live.size.min(512 << 20);
    while off < limit {
        let size = (limit - off).min(MAX_WINDOW as u64) as usize;
        let buf = live.read(off, size)?;
        for (i, sector) in buf.chunks_exact(512).enumerate() {
            let pos = off + i as u64 * 512;
            if hits.len() < 4096 {
                if sector.starts_with(&[255, 216, 255]) {
                    hits.push((pos, true))
                } else if &sector[4..8] == b"ftyp" {
                    hits.push((pos, false))
                }
            }
            if pos == live.mft || &sector[..4] != b"FILE" || num::<4>(sector, 44)? != 0 {
                continue;
            }
            probes += 1;
            if probes > 256 {
                return Err(Limit);
            }
            let record = num::<4>(sector, 28)? as usize;
            if !(512..=65536).contains(&record)
                || !record.is_power_of_two()
                || pos + record as u64 > live.size
            {
                continue;
            }
            let first = live.read(pos, record)?;
            for pow in 9..=16 {
                let cluster = 1u64 << pow;
                if pos % cluster != 0 || cluster < live.sector as u64 {
                    continue;
                }
                let old = Volume {
                    record,
                    cluster,
                    mft: pos,
                    ..live
                };
                let Ok(head) = parse(old, first.clone()) else {
                    continue;
                };
                if !matches!(head.parts.as_slice(),[Part{data:Data::External{map,..},..}] if map.first().is_some_and(|run|run.off==pos))
                {
                    continue;
                }
                let Ok(table) = records(old) else { continue };
                let layout = build(old, &table, &used, true, &mut budget, None)?;
                if !layout.candidates.is_empty() {
                    found.push(layout)
                }
                if found.len() >= 16 {
                    return Err(Limit);
                }
                break;
            }
        }
        off += size as u64;
    }
    found.sort_by_key(|l| {
        std::cmp::Reverse((
            l.candidates.len(),
            l.candidates.iter().filter(|f| f.path.is_some()).count(),
        ))
    });
    found.truncate(3);
    if !hits.is_empty() {
        let raw = carve::extract(live, &used, &hits, &mut budget)?;
        if !raw.candidates.is_empty() {
            found.push(raw)
        }
    }
    Ok(found)
}

pub fn video_fragments(src: &dyn Source, active: impl Fn() -> bool) -> Result<Vec<Layout>> {
    let len = src.len().min(128 << 20);
    let mut buf = Vec::with_capacity(len as usize);
    while buf.len() < (len as usize) {
        let n = MAX_WINDOW.min(len as usize - buf.len());
        buf.extend(src.read(buf.len() as u64, n)?)
    }
    let (maps, clips, rejected) = diskotter_inspect::fragments::search(&buf, &active);
    let mut groups = BTreeMap::new();
    for map in maps {
        let id = (map.blocks[0] * map.unit) as u64;
        let mut hash = Sha256::new();
        let mut runs = vec![];
        let mut left = map.bytes;
        for block in map.blocks {
            let off = block * map.unit;
            let n = map.unit.min(left);
            hash.update(&buf[off..off + n]);
            runs.push(Run {
                off: off as u64,
                len: n as u64,
            });
            left -= n
        }
        let mut origin = "avc_reconstruction_unverified";
        if std::env::var_os("DISKOTTER_FFMPEG").is_some() && map.bytes <= 32 << 20 {
            let mut bytes = Vec::with_capacity(map.bytes);
            for r in &runs {
                bytes.extend_from_slice(&buf[r.off as usize..(r.off + r.len) as usize])
            }
            origin = match diskotter_inspect::decode::memory(bytes, &active).status {
                "decoded" => "avc_decoded_origin_unverified",
                "not_verified" => "avc_decode_failed",
                "interrupted" => "avc_decode_interrupted",
                _ => origin,
            };
        }
        let l = groups.entry(map.unit).or_insert_with(|| Layout {
            excluded: vec![],
            cluster_bytes: map.unit as u64,
            table_offset: "0".into(),
            volume_offset: "0".into(),
            limited: len < src.len(),
            candidates: vec![],
            withheld: rejected,
        });
        l.candidates.push(Candidate {
            profile: map.profile,
            samples: None,
            record_id: id,
            name: format!(
                "video-{id:012x}-{}v-{}a.mp4",
                map.video_tracks, map.audio_tracks
            ),
            path: None,
            length: map.bytes.to_string(),
            sha256: format!("{:x}", hash.finalize()),
            origin,
            data: Content::Ranges(runs),
        });
    }
    let mut layouts: Vec<_> = groups.into_values().collect();
    let mut parts = BTreeMap::new();
    for clip in clips {
        let l = parts.entry(clip.unit).or_insert_with(|| Layout {
            excluded: vec![],
            cluster_bytes: clip.unit as u64,
            table_offset: "0".into(),
            volume_offset: "0".into(),
            limited: len < src.len(),
            candidates: vec![],
            withheld: rejected,
        });
        l.candidates.push(Candidate {
            profile: clip.profile,
            samples: Some(SampleWindow {
                first: clip.first,
                count: clip.count,
                total: clip.track_samples,
            }),
            record_id: clip.source as u64,
            name: format!(
                "excerpt-{:012x}-samples-{}-{}.h264",
                clip.source,
                clip.first,
                clip.first + clip.count - 1
            ),
            path: None,
            length: clip.data.len().to_string(),
            sha256: format!("{:x}", Sha256::digest(&clip.data)),
            origin: "silent_avc_excerpt_unverified",
            data: Content::Local(clip.data),
        });
    }
    layouts.extend(parts.into_values());
    Ok(layouts)
}
