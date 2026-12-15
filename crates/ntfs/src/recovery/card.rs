//! Read-only FAT32/exFAT image recovery. Never follow a deleted directory or
//! treat an inferred contiguous chain as proven provenance.
use super::*;
use std::collections::VecDeque;

struct Card<'a> {
    src: &'a dyn Source,
    base: u64,
    fat: Vec<u8>,
    bitmap: Vec<u8>,
    heap: u64,
    cluster: u64,
    count: u64,
    root: u64,
    ex: bool,
}
struct Entry {
    name: String,
    first: u64,
    bytes: u64,
    valid: u64,
    dir: bool,
    deleted: bool,
    linear: bool,
}
fn read(src: &dyn Source, pos: u64, n: u64) -> Result<Vec<u8>> {
    if n > 128 << 20 || pos.checked_add(n).is_none_or(|end| end > src.len()) {
        return Err(Limit);
    }
    let mut out = Vec::with_capacity(n as usize);
    while out.len() < n as usize {
        let amount = (n as usize - out.len()).min(MAX_WINDOW);
        out.extend(src.read(pos + out.len() as u64, amount)?);
    }
    Ok(out)
}
fn utf16(data: &[u8]) -> Result<String> {
    let words: Vec<_> = data
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|&w| w != 0 && w != 0xffff)
        .collect();
    String::from_utf16(&words).map_err(|_| Bad)
}
fn clean(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}
fn short_name(row: &[u8], lfn: &[&[u8]]) -> Result<String> {
    let deleted = row[0] == 229;
    if !lfn.is_empty() && lfn.len() <= 20 {
        let sum = lfn[0][13];
        let valid = lfn.iter().rev().enumerate().all(|(i, p)| {
            let order = (i + 1) as u8 | if i + 1 == lfn.len() { 64 } else { 0 };
            p[13] == sum && p[12] == 0 && p[0] == if deleted { 229 } else { order }
        });
        let checksum = |first: u8| {
            row[1..11]
                .iter()
                .fold(first, |a, b| a.rotate_right(1).wrapping_add(*b))
        };
        if valid
            && (if deleted {
                (1..=255).any(|b| checksum(b) == sum)
            } else {
                checksum(row[0]) == sum
            })
        {
            let mut bytes = vec![];
            for part in lfn.iter().rev() {
                for span in [1..11, 14..26, 28..32] {
                    bytes.extend_from_slice(&part[span]);
                }
            }
            let long = utf16(&bytes)?;
            if clean(&long) {
                return Ok(long);
            }
        }
    }
    let mut base = row[..8].to_vec();
    if deleted {
        base[0] = b'_'
    }
    let mut name = std::str::from_utf8(&base)
        .map_err(|_| Bad)?
        .trim_end()
        .to_owned();
    let mut ext = std::str::from_utf8(&row[8..11])
        .map_err(|_| Bad)?
        .trim_end()
        .to_owned();
    if row[12] & 8 != 0 {
        name.make_ascii_lowercase()
    }
    if row[12] & 16 != 0 {
        ext.make_ascii_lowercase()
    }
    if !ext.is_empty() {
        name.push('.');
        name.push_str(&ext)
    }
    Ok(name)
}
fn ex_entry(set: &[u8]) -> Result<Entry> {
    let deleted = set[0] == 5;
    let active = if deleted { 0 } else { 128 };
    let mut sum = 0u16;
    for (i, &b) in set.iter().enumerate() {
        if i != 2 && i != 3 {
            sum = sum
                .rotate_right(1)
                .wrapping_add((if i % 32 == 0 { b | 128 } else { b }) as u16)
        }
    }
    if num::<2>(set, 2)? != sum as u64 {
        return Err(Bad);
    }
    let stream = set.get(32..64).ok_or(Bad)?;
    if stream[0] != active | 64 || stream[1] & 1 == 0 {
        return Err(Bad);
    }
    let mut chars = vec![];
    for row in set[64..].chunks_exact(32) {
        if row[0] != active | 65 {
            return Err(Unsupported);
        }
        chars.extend_from_slice(&row[2..]);
    }
    let n = stream[3] as usize * 2;
    if n == 0 || n > chars.len() || chars.len() - n >= 30 {
        return Err(Bad);
    }
    let name = utf16(&chars[..n])?;
    if name.encode_utf16().count() * 2 != n {
        return Err(Bad);
    }
    Ok(Entry {
        name,
        dir: set[4] & 16 != 0,
        deleted,
        linear: stream[1] & 2 != 0,
        first: num::<4>(stream, 20)?,
        valid: num::<8>(stream, 8)?,
        bytes: num::<8>(stream, 24)?,
    })
}

impl<'a> Card<'a> {
    fn open(src: &'a dyn Source, base: u64, size: u64) -> Result<Self> {
        Self::from_header(src, base, size, base)
    }
    fn from_header(src: &'a dyn Source, base: u64, size: u64, at: u64) -> Result<Self> {
        if at < base || at.checked_add(512).is_none_or(|end| end - base > size) {
            return Err(Bad);
        }
        if size < 512 || base.checked_add(size).is_none_or(|end| end > src.len()) {
            return Err(Bad);
        }
        let b = src.read(at, 512)?;
        if b[510..] != [85, 170] {
            return Err(Bad);
        }
        let ex = &b[3..11] == b"EXFAT   ";
        let (sector, spc, table, nfat, heap, count, root, end) = if ex {
            if !(9..=12).contains(&b[108]) || b[109] > 25 - b[108] || b[110] != 1 {
                return Err(Unsupported);
            }
            let sector = 1u64 << b[108];
            let spc = 1u64 << b[109];
            if at - base + sector * 12 > size {
                return Err(Bad);
            }
            let boot = read(src, at, sector * 12)?;
            let check = boot[..sector as usize * 11]
                .iter()
                .enumerate()
                .filter(|(i, _)| !matches!(i, 106 | 107 | 112))
                .fold(0u32, |a, (_, b)| a.rotate_right(1).wrapping_add(*b as u32));
            if !boot[sector as usize * 11..]
                .chunks_exact(4)
                .all(|r| r == check.to_le_bytes())
            {
                return Err(Bad);
            }
            (
                sector,
                spc,
                num::<4>(&b, 80)?,
                num::<4>(&b, 84)?,
                num::<4>(&b, 88)?,
                num::<4>(&b, 92)?,
                num::<4>(&b, 96)?,
                num::<8>(&b, 72)?,
            )
        } else {
            let sector = num::<2>(&b, 11)?;
            let spc = b[13] as u64;
            let start = num::<2>(&b, 14)?;
            let tables = b[16] as u64;
            let nfat = num::<4>(&b, 36)?;
            let end = num::<4>(&b, 32)?;
            let heap = start + tables * nfat;
            if num::<2>(&b, 17)? != 0
                || num::<2>(&b, 22)? != 0
                || !matches!(tables, 1 | 2)
                || !spc.is_power_of_two()
                || heap >= end
                || !sector.is_power_of_two()
                || !(512..=4096).contains(&sector)
            {
                return Err(Bad);
            }
            let index = if b[40] & 128 != 0 {
                (b[40] & 15) as u64
            } else {
                0
            };
            if index >= tables {
                return Err(Bad);
            }
            (
                sector,
                spc,
                start + index * nfat,
                nfat,
                heap,
                (end - heap) / spc,
                num::<4>(&b, 44)?,
                end,
            )
        };
        if end > size / sector
            || count == 0
            || count > 0xffffffed
            || table == 0
            || table + nfat > heap
            || heap + spc * count > end
            || (count + 2) * 4 > nfat * sector
        {
            return Err(Bad);
        }
        let fat = read(src, base + sector * table, (count + 2) * 4)?;
        let mut card = Self {
            src,
            base,
            fat,
            heap: base + heap * sector,
            cluster: sector * spc,
            count,
            root,
            ex,
            bitmap: vec![],
        };
        if ex {
            let dir = card.directory(root, None)?;
            let map = dir
                .chunks_exact(32)
                .take_while(|r| r[0] != 0)
                .find(|r| r[0] == 129 && r[1] == 0)
                .ok_or(Bad)?;
            let length = num::<8>(map, 24)?;
            if length != count.div_ceil(8) || length > 64 << 20 {
                return Err(Bad);
            }
            card.bitmap = card.directory(num::<4>(map, 20)?, Some((length, false)))?;
        }
        Ok(card)
    }
    fn next(&self, c: u64) -> Result<u64> {
        if c < 2 || c >= self.count + 2 {
            return Err(Bad);
        }
        let raw = num::<4>(&self.fat, c as usize * 4)?;
        Ok(if self.ex { raw } else { raw & 0x0fffffff })
    }
    fn allocated(&self, c: u64) -> Result<bool> {
        let next = self.next(c)?;
        if !self.ex {
            return Ok(next != 0);
        }
        Ok(*self.bitmap.get(((c - 2) / 8) as usize).ok_or(Bad)? & (1 << ((c - 2) % 8)) != 0)
    }
    fn chain(
        &self,
        start: u64,
        need: Option<u64>,
        linear: bool,
        deleted: bool,
    ) -> Result<Vec<Run>> {
        let mut c = start;
        let mut seen = HashSet::new();
        let mut runs: Vec<Run> = vec![];
        if need == Some(0) {
            return Ok(vec![]);
        }
        let limit = need.unwrap_or((32u64 << 20) / self.cluster).min(2_000_000);
        loop {
            if seen.len() as u64 >= limit || runs.len() > 65536 || !seen.insert(c) {
                return Err(Limit);
            }
            let next = self.next(c)?;
            if (!self.ex || !self.bitmap.is_empty()) && self.allocated(c)? == deleted {
                return Err(Bad);
            }
            let off = self.heap + (c - 2) * self.cluster;
            if let Some(last) = runs.last_mut().filter(|r| r.off + r.len == off) {
                last.len += self.cluster
            } else {
                runs.push(Run {
                    off,
                    len: self.cluster,
                })
            }
            if need == Some(seen.len() as u64) {
                break;
            }
            if linear || (!self.ex && deleted) {
                c += 1;
                continue;
            }
            if next >= if self.ex { 0xfffffff8 } else { 0x0ffffff8 } {
                break;
            }
            c = next;
        }
        if need.is_some_and(|n| n != seen.len() as u64) {
            return Err(Bad);
        }
        Ok(runs)
    }
    fn directory(&self, start: u64, hint: Option<(u64, bool)>) -> Result<Vec<u8>> {
        let runs = self.chain(
            start,
            hint.map(|p| p.0.div_ceil(self.cluster)),
            hint.is_some_and(|p| p.1),
            false,
        )?;
        let mut bytes = vec![];
        for r in runs {
            if bytes.len() as u64 + r.len > 64 << 20 {
                return Err(Limit);
            }
            bytes.extend(read(self.src, r.off, r.len)?)
        }
        if let Some((size, _)) = hint {
            bytes.truncate(size as usize)
        }
        Ok(bytes)
    }
    fn entries(&self, data: &[u8], skipped: &mut usize) -> Result<Vec<Entry>> {
        let mut rows = data.chunks_exact(32);
        let mut entries = vec![];
        let mut lfn = vec![];
        while let Some(r) = rows.next() {
            if r[0] == 0 {
                break;
            }
            if entries.len() >= 100_000 {
                return Err(Limit);
            }
            if self.ex {
                if !matches!(r[0], 5 | 133) {
                    continue;
                }
                let n = r[1] as usize;
                if !(2..=18).contains(&n) || n > rows.len() {
                    *skipped += 1;
                    continue;
                }
                let mut set = r.to_vec();
                for item in rows.by_ref().take(n) {
                    set.extend_from_slice(item)
                }
                match ex_entry(&set) {
                    Ok(e) => entries.push(e),
                    Err(_) => *skipped += 1,
                }
            } else {
                if r[11] == 15 {
                    if lfn.len() >= 20 {
                        lfn.clear()
                    }
                    lfn.push(r);
                    continue;
                }
                let name = short_name(r, &lfn);
                lfn.clear();
                if r[11] & 8 != 0 || r[0] == b'.' {
                    continue;
                }
                let Ok(name) = name else {
                    *skipped += 1;
                    continue;
                };
                let bytes = num::<4>(r, 28)?;
                entries.push(Entry {
                    name,
                    dir: r[11] & 16 != 0,
                    first: num::<2>(r, 26)? | (num::<2>(r, 20)? << 16),
                    deleted: r[0] == 229,
                    linear: false,
                    bytes,
                    valid: bytes,
                })
            }
        }
        Ok(entries)
    }
    // First conflicting cluster intersection in each old run. The current
    // allocation map is authoritative. A missing entry never implies free space.
    fn conflict(&self, run: &Run) -> Option<ExcludedSpan> {
        let stop = run.off.saturating_add(run.len);
        let span = |lo: u64, hi: u64, reason| ExcludedSpan {
            start: lo.to_string(),
            end: hi.to_string(),
            reason,
        };
        if run.off < self.heap {
            return Some(span(run.off, stop.min(self.heap), "allocation_unknown"));
        }
        let mut pos = run.off;
        while pos < stop {
            let i = (pos - self.heap) / self.cluster;
            let end = self
                .heap
                .saturating_add((i + 1).saturating_mul(self.cluster))
                .min(stop);
            if i >= self.count {
                return Some(span(pos, stop, "allocation_unknown"));
            }
            match self.allocated(i + 2) {
                Ok(false) => pos = end,
                Ok(true) => return Some(span(pos, end, "allocated_now")),
                Err(_) => return Some(span(pos, end, "allocation_unknown")),
            }
        }
        None
    }
    fn search(&self, current: Option<&Card>) -> Result<Layout> {
        self.scoped(current, None, None)
    }
    fn scoped(
        &self,
        current: Option<&Card>,
        mut folders: Option<&mut Vec<(u64, String)>>,
        scope: Option<(u64, &str, bool)>,
    ) -> Result<Layout> {
        let mut result = Layout {
            excluded: vec![],
            volume_offset: self.base.to_string(),
            cluster_bytes: self.cluster,
            table_offset: (self.heap - self.base).to_string(),
            limited: false,
            withheld: 0,
            candidates: vec![],
        };
        let mut seen = HashSet::new();
        let mut pending = VecDeque::from([(String::new(), self.root, None, false)]);
        let mut budget = MAX_HASH;
        let mut meta = 256usize << 20;
        let mut count = 0;
        while let Some((parent, start, hint, ancestor)) = pending.pop_front() {
            let direct = scope.is_some_and(|s| s.0 == start && s.1 == parent.trim_end_matches('/'));
            let within = direct || ancestor && scope.is_some_and(|s| s.2);
            if !seen.insert(start) || parent.len() > 2048 {
                result.withheld += 1;
                continue;
            }
            let data = match self.directory(start, hint) {
                Ok(b) => b,
                Err(e) if parent.is_empty() || matches!(e, Source(_)) => return Err(e),
                Err(_) => {
                    result.withheld += 1;
                    continue;
                }
            };
            if !parent.is_empty() {
                if let Some(list) = folders.as_deref_mut() {
                    if list.len() >= 50000 {
                        return Err(Limit);
                    }
                    list.push((start, parent.trim_end_matches('/').to_owned()));
                }
            }
            meta = meta.checked_sub(data.len()).ok_or(Limit)?;
            for file in self.entries(&data, &mut result.withheld)? {
                count += 1;
                if !clean(&file.name) || file.valid > file.bytes {
                    result.withheld += 1;
                    continue;
                }
                let path = format!("{parent}{}", file.name);
                if file.dir {
                    if !file.deleted && pending.len() < 50000 {
                        pending.push_back((
                            path + "/",
                            file.first,
                            self.ex.then_some((file.bytes, file.linear)),
                            within,
                        ))
                    } else {
                        result.withheld += 1
                    }
                    continue;
                }
                if folders.is_some() || (scope.is_some() && (!within || !file.deleted)) {
                    continue;
                }
                if file.valid > budget || result.candidates.len() >= 20000 {
                    result.limited = true;
                    continue;
                }
                let mut runs = match self.chain(
                    file.first,
                    Some(file.bytes.div_ceil(self.cluster)),
                    file.linear,
                    file.deleted,
                ) {
                    Ok(r) => r,
                    Err(_) => {
                        result.withheld += 1;
                        continue;
                    }
                };
                if let Some(span) =
                    current.and_then(|live| runs.iter().find_map(|r| live.conflict(r)))
                {
                    if result.excluded.len() < 1024 {
                        result.excluded.push(span);
                    } else {
                        result.limited = true;
                    }
                    result.withheld += 1;
                    continue;
                }
                let mut left = file.valid;
                let mut hash = Sha256::new();
                for r in &mut runs {
                    r.len = r.len.min(left);
                    let mut n = 0;
                    while n < r.len {
                        let bytes = (r.len - n).min(MAX_WINDOW as u64) as usize;
                        hash.update(self.src.read(r.off + n, bytes)?);
                        n += bytes as u64;
                    }
                    left -= r.len;
                }
                runs.retain(|r| r.len > 0);
                if left != 0 {
                    result.withheld += 1;
                    continue;
                }
                budget -= file.valid;
                let origin = if current.is_some() {
                    "previous_card_layout_guess"
                } else {
                    match (self.ex, file.deleted, file.linear) {
                        (true, false, _) => "exfat_live",
                        (false, false, _) => "fat32_live",
                        (false, true, _) => "fat32_deleted_contiguous_guess",
                        (true, true, true) => "exfat_deleted_contiguous",
                        (true, true, false) => "exfat_deleted_chain",
                    }
                };
                result.candidates.push(Candidate {
                    profile: None,
                    samples: None,
                    record_id: count,
                    name: file.name,
                    path: Some(path),
                    length: file.valid.to_string(),
                    sha256: format!("{:x}", hash.finalize()),
                    origin,
                    data: Content::Ranges(runs),
                });
            }
        }
        Ok(result)
    }
}
fn locate(src: &dyn Source) -> Result<Card<'_>> {
    if let Ok(card) = Card::open(src, 0, src.len()) {
        return Ok(card);
    }
    let header = src.read(0, 512)?;
    if header[510..] != [85, 170] {
        return Err(Bad);
    }
    for e in header[446..510].chunks_exact(16) {
        if matches!(e[4], 7 | 11 | 12 | 27 | 28) {
            if let Ok(card) = Card::open(src, num::<4>(e, 8)? * 512, num::<4>(e, 12)? * 512) {
                return Ok(card);
            }
        }
        if e[4] == 238 {
            for sector in [512, 4096] {
                let mut h = src.read(sector, sector as usize)?;
                if &h[..8] != b"EFI PART" {
                    continue;
                }
                let n = num::<4>(&h, 12)? as usize;
                let crc = num::<4>(&h, 16)? as u32;
                h[16..20].fill(0);
                if n < 92 || n > h.len() || crc32fast::hash(&h[..n]) != crc {
                    return Err(Bad);
                }
                let width = num::<4>(&h, 84)?;
                let count = num::<4>(&h, 80)?;
                if !(128..=4096).contains(&width) || count > 4096 {
                    return Err(Bad);
                }
                let entries = read(
                    src,
                    num::<8>(&h, 72)?.checked_mul(sector).ok_or(Bad)?,
                    count * width,
                )?;
                if crc32fast::hash(&entries) != num::<4>(&h, 88)? as u32 {
                    return Err(Bad);
                }
                for r in entries.chunks_exact(width as usize) {
                    let (a, b) = (num::<8>(r, 32)?, num::<8>(r, 40)?);
                    if a == 0 || a > b || b >= src.len() / sector {
                        continue;
                    }
                    if let Ok(card) = Card::open(src, a * sector, (b - a + 1) * sector) {
                        return Ok(card);
                    }
                }
            }
        }
    }
    Err(Unsupported)
}

pub fn scan(src: &dyn Source) -> Result<Layout> {
    locate(src)?.search(None)
}
/// Search a bounded region for surviving boot records. Older data is
/// withheld unless every physical cluster is free in the active layout.
pub fn layouts(src: &dyn Source) -> Result<Vec<Layout>> {
    let live = locate(src)?;
    let current = live.search(None)?;
    let mut seen = HashSet::from([(live.base, live.heap, live.cluster, live.root)]);
    let end = (live.heap + live.cluster * live.count).min(src.len());
    let limit = (live.base + (32 << 20)).min(end);
    let mut off = live.base;
    let mut older = vec![];
    let mut budget = 32u32;
    while off < limit && budget > 0 {
        let n = MAX_WINDOW.min((limit - off) as usize);
        let data = src.read(off, n)?;
        for (i, row) in data.chunks_exact(512).enumerate() {
            if row[510..] != [85, 170] || !matches!(row[0], 0xe9 | 0xeb) {
                continue;
            }
            let at = off + i as u64 * 512;
            let backup = if &row[3..11] == b"EXFAT   " && (9..=12).contains(&row[108]) {
                12u64 << row[108]
            } else if &row[82..90] == b"FAT32   " {
                num::<2>(row, 50)? * num::<2>(row, 11)?
            } else {
                continue;
            };
            if at == live.base {
                continue;
            }
            for base in [at.checked_sub(backup), Some(at)].into_iter().flatten() {
                if base < live.base || budget == 0 {
                    continue;
                }
                budget -= 1;
                let Ok(card) = Card::from_header(src, base, end - base, at) else {
                    continue;
                };
                if !seen.insert((base, card.heap, card.cluster, card.root)) {
                    continue;
                }
                let Ok(layout) = card.search(Some(&live)) else {
                    continue;
                };
                if !layout.candidates.is_empty() || !layout.excluded.is_empty() {
                    older.push(layout)
                }
                if older.len() >= 8 {
                    budget = 0;
                    break;
                }
            }
        }
        off += n as u64;
    }
    older.sort_by_key(|layout| std::cmp::Reverse(layout.candidates.len()));
    older.truncate(3);
    let mut result = vec![current];
    result.extend(older);
    Ok(result)
}

pub(super) fn directory_list(src: &dyn Source, base: u64, size: u64) -> Result<Vec<(u64, String)>> {
    let mut out = vec![];
    Card::open(src, base, size)?.scoped(None, Some(&mut out), None)?;
    Ok(out)
}
pub(super) fn slice_scan(
    src: &dyn Source,
    base: u64,
    size: u64,
    scope: Option<(u64, &str, bool)>,
) -> Result<Layout> {
    let card = Card::open(src, base, size)?;
    if let Some((id, path, _)) = scope {
        let list = directory_list(src, base, size)?;
        if list.iter().filter(|(k, v)| *k == id && v == path).count() != 1 {
            return Err(Bad);
        }
    }
    card.scoped(None, None, scope)
}
