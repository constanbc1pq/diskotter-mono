//! HFS+ and HFSX. No journal replay, no following symlinks or hard-link stubs.
use super::*;
fn word(b: &[u8], i: usize) -> Result<u64> {
    Ok(u16::from_be_bytes(b.get(i..i + 2).ok_or(Bad)?.try_into().unwrap()) as u64)
}
fn int(b: &[u8], i: usize) -> Result<u64> {
    Ok(u32::from_be_bytes(b.get(i..i + 4).ok_or(Bad)?.try_into().unwrap()) as u64)
}
fn long(b: &[u8], i: usize) -> Result<u64> {
    Ok(u64::from_be_bytes(
        b.get(i..i + 8).ok_or(Bad)?.try_into().unwrap(),
    ))
}
type Extra = BTreeMap<(u64, u8, u64), Vec<u8>>;
struct Disk<'a> {
    src: &'a dyn Source,
    r: Region,
    unit: u64,
    count: u64,
}
impl Disk<'_> {
    fn runs(&self, b: &[u8], id: u64, kind: u8, overflow: &Extra) -> Result<Vec<Run>> {
        let size = long(b, 0)?;
        if size > MAX_HASH {
            return Err(Limit);
        }
        let mut left = size;
        let mut covered = 0;
        let mut ext = b.get(16..80).ok_or(Bad)?;
        let mut runs = vec![];
        while left > 0 {
            let previous = covered;
            for chunk in ext.chunks_exact(8) {
                if left == 0 {
                    break;
                }
                let first = int(chunk, 0)?;
                let count = int(chunk, 4)?;
                if count == 0 {
                    break;
                }
                if first == 0 || first + count > self.count || runs.len() > 65536 {
                    return Err(Bad);
                }
                let len = (count * self.unit).min(left);
                runs.push(Run {
                    off: self.r.abs(first * self.unit, len)?,
                    len,
                });
                left -= len;
                covered += count;
            }
            if left == 0 {
                break;
            }
            if previous == covered {
                return Err(Bad);
            }
            ext = overflow.get(&(id, kind, covered)).ok_or(Bad)?;
        }
        if covered > int(b, 12)? {
            return Err(Bad);
        }
        Ok(runs)
    }
    fn metadata(&self, header: &[u8], id: u64, overflow: &Extra) -> Result<Vec<u8>> {
        let n = long(header, 0)?;
        if n > 128 << 20 {
            return Err(Limit);
        }
        let mut bytes = vec![];
        for run in self.runs(header, id, 0, overflow)? {
            let mut pos = 0;
            while pos < run.len {
                let len = (run.len - pos).min(MAX_WINDOW as u64) as usize;
                bytes.extend(self.src.read(run.off + pos, len)?);
                pos += len as u64;
            }
        }
        Ok(bytes)
    }
}
fn rows(b: &[u8]) -> Result<Vec<&[u8]>> {
    let count = word(b, 10)? as usize;
    let end = b.len().checked_sub(2 * (count + 1)).ok_or(Bad)?;
    let mut rows = vec![];
    for i in 0..count {
        let offset = b.len() - 2 * (i + 1);
        let a = word(b, offset)? as usize;
        let z = word(b, offset - 2)? as usize;
        if a < 14 || z <= a || z > end {
            return Err(Bad);
        }
        rows.push(&b[a..z])
    }
    Ok(rows)
}
fn marked(bitmap: &[u8], i: u64) -> Result<bool> {
    Ok(bitmap.get((i / 8) as usize).ok_or(Bad)? & (128 >> (i % 8)) != 0)
}
fn nodes(b: &[u8], mut each: impl FnMut(&[u8], bool) -> Result<()>) -> Result<()> {
    let n = word(b, 32)? as usize;
    let count = int(b, 36)? as usize;
    if !(512..=32768).contains(&n)
        || !n.is_power_of_two()
        || count == 0
        || count * n > b.len()
        || b[8] != 1
    {
        return Err(Bad);
    }
    let root = rows(&b[..n])?;
    let bits = root.get(2).ok_or(Bad)?;
    let mut at = int(b, 24)? as usize;
    let mut seen = BTreeSet::new();
    while at != 0 {
        if at >= count || !seen.insert(at) {
            return Err(Bad);
        }
        let node = &b[at * n..at * n + n];
        if node[8] != 255 || node[9] != 1 {
            return Err(Bad);
        }
        for row in rows(node)? {
            each(row, false)?
        }
        at = int(node, 0)? as usize
    }
    for i in 1..count.min(bits.len() * 8) {
        if seen.contains(&i) || marked(bits, i as u64)? {
            continue;
        }
        let node = &b[i * n..i * n + n];
        if node[8] == 255 && node[9] == 1 {
            if let Ok(stale) = rows(node) {
                for row in stale {
                    each(row, true)?
                }
            }
        }
    }
    Ok(())
}
fn record(b: &[u8]) -> Result<(u64, String, &[u8])> {
    let size = word(b, 0)? as usize + 2;
    let chars = word(b, 6)? as usize;
    if size != 8 + chars * 2 || chars > 255 || size >= b.len() {
        return Err(Bad);
    }
    let chars: Vec<_> = b[8..size]
        .chunks_exact(2)
        .map(|s| u16::from_be_bytes([s[0], s[1]]))
        .collect();
    let name = String::from_utf16(&chars).map_err(|_| Bad)?;
    Ok((int(b, 2)?, name, &b[size..]))
}
pub(super) fn views(src: &dyn Source, r: Region, out: &mut Catalog) -> Result<()> {
    let b = r.read(src, 1024, 512)?;
    let attr = int(&b, 4)?;
    let format = if &b[..2] == b"HX" { "HFSX" } else { "HFS+" };
    let unit = int(&b, 40)?;
    let count = int(&b, 44)?;
    if !matches!(word(&b, 2)?, 4 | 5)
        || unit < 512
        || !unit.is_power_of_two()
        || count > r.bytes / unit
    {
        return Err(Bad);
    }
    // A dirty filesystem requires independent repair on a clone. Never replay on the input.
    if attr & 0x100 == 0 || attr & 0x800 != 0 {
        return Err(Unsupported);
    }
    let disk = Disk {
        src,
        r,
        unit,
        count,
    };
    let mut extra = Extra::new();
    if long(&b, 192)? > 0 {
        let raw = disk.metadata(&b[192..272], 3, &extra)?;
        nodes(&raw, |row, stale| {
            if !stale && word(row, 0)? == 10 {
                let key = (int(row, 4)?, row[2], int(row, 8)?);
                if extra
                    .insert(key, row.get(12..76).ok_or(Bad)?.to_vec())
                    .is_some()
                {
                    return Err(Bad);
                }
            }
            Ok(())
        })?;
    }
    let bitmap = disk.metadata(&b[112..192], 6, &extra)?;
    let catalog = disk.metadata(&b[272..352], 4, &extra)?;
    let mut current = View::new(r, format, "current", unit);
    current.case_sensitive = format == "HFSX" && catalog.get(51) == Some(&0xbc);
    current.xid = int(&b, 68)?.to_string();
    current.uuid = format!("{:016x}", long(&b, 104)?);
    current.bind(1024, &b);
    let mut old = View::new(r, format, "deleted", unit);
    old.bind(1024, &b);
    old.xid = current.xid.clone();
    old.uuid = current.uuid.clone();
    old.case_sensitive = current.case_sensitive;
    let mut dirs = BTreeMap::new();
    let mut births = BTreeMap::new();
    let mut entries = vec![];
    let mut active = HashSet::new();
    let mut deleted = HashSet::new();
    nodes(&catalog, |row, stale| {
        let Ok((parent, name, data)) = record(row) else {
            return if stale { Ok(()) } else { Err(Bad) };
        };
        if data.len() < 12 || !valid(&name) {
            return Ok(());
        }
        let typ = word(data, 0)?;
        let id = int(data, 8)?;
        if !matches!(typ, 1 | 2) {
            return Ok(());
        }
        if entries.len() + dirs.len() > 200000 {
            return Err(Limit);
        }
        if !stale && !active.insert(id) {
            return Err(Bad);
        }
        if typ == 1 && !stale {
            if id == 2 {
                current.volume = name.clone();
                old.volume = name
            } else {
                births.insert(id, int(data, 12)?);
                dirs.insert(id, (parent, name));
            }
        } else if typ == 2 && data.len() >= 248 {
            entries.push((parent, id, name, data[..248].to_vec(), stale))
        }
        Ok(())
    })?;
    for &id in dirs.keys() {
        if let Some(path) = path_of(id, &dirs) {
            current.parents.insert(id, dirs[&id].0);
            current.folders.push(Directory {
                id,
                born: births[&id],
                path,
            })
        }
    }
    old.folders = current.folders.clone();
    old.parents = current.parents.clone();
    for (parent, id, name, data, stale) in entries {
        let v = if stale { &mut old } else { &mut current };
        if stale
            && (active.contains(&id)
                || !deleted.insert(id)
                || births
                    .get(&parent)
                    .is_some_and(|birth| *birth == 0 || *birth > int(&data, 12).unwrap_or(0)))
        {
            v.risk("reused_catalog_id");
            continue;
        }
        let Some(path) = path_of(parent, &dirs) else {
            v.risk("unknown_parent");
            continue;
        };
        if word(&data, 42)? & 0xf000 != 0x8000 || data[41] & 0x20 != 0 || &data[48..52] == b"hlnk" {
            v.risk("special_or_compressed");
            continue;
        }
        let original = if path.is_empty() {
            name
        } else {
            format!("{path}/{name}")
        };
        for (off, kind) in [(88, 0), (168, 255)] {
            if long(&data, off)? == 0 {
                continue;
            }
            let Ok(parts) = disk.runs(&data[off..], id, kind, &extra) else {
                v.risk("incomplete_fork");
                continue;
            };
            if parts.iter().any(|part| {
                let first = (part.off - r.start) / unit;
                (0..part.len.div_ceil(unit))
                    .any(|n| marked(&bitmap, first + n).ok() != Some(!stale))
            }) {
                v.risk("allocation_conflict");
                continue;
            }
            let path = if kind == 0 {
                original.clone()
            } else {
                format!("{original}.rsrc")
            };
            let origin = match (stale, kind) {
                (true, 0) => "hfs_deleted_unverified",
                (true, _) => "hfs_old_resource_fork",
                (false, 0) => "hfs_data_fork",
                _ => "hfs_resource_fork",
            };
            v.records.push(Item {
                parent,
                id,
                path,
                parts,
                origin,
                created: int(&data, 12)?,
                modified: int(&data, 16)?,
            })
        }
    }
    out.views.extend([current, old]);
    Ok(())
}
