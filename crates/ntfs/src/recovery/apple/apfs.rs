//! NX checkpoints, physical and virtual trees, volume and snapshot history.
//! All offsets are relative to a single physical store until a stream is proven.
use super::*;
use std::cell::Cell;
const MASK: u64 = (1 << 60) - 1;
fn u16at(b: &[u8], i: usize) -> Result<usize> {
    Ok(num::<2>(b, i)? as usize)
}
fn u32at(b: &[u8], i: usize) -> Result<u64> {
    num::<4>(b, i)
}
fn u64at(b: &[u8], i: usize) -> Result<u64> {
    num::<8>(b, i)
}
fn text(b: &[u8]) -> Result<String> {
    let data = b.split(|v| *v == 0).next().ok_or(Bad)?;
    Ok(std::str::from_utf8(data).map_err(|_| Bad)?.to_owned())
}
fn uuid(b: &[u8]) -> String {
    b.iter().map(|n| format!("{n:02X}")).collect()
}
pub(super) fn checksum(b: &[u8]) -> bool {
    if b.len() < 32 || b.len() % 4 != 0 {
        return false;
    }
    let m = 0xffff_ffffu64;
    let mut a = 0;
    let mut c = 0;
    for x in b[8..].chunks_exact(4) {
        a = (a + le(x)) % m;
        c = (c + a) % m
    }
    let lo = m - (a + c) % m;
    let hi = m - (a + lo) % m;
    le(&b[..8]) == lo | (hi << 32)
}
type Map = BTreeMap<(u64, u64), Option<u64>>;
fn resolve(map: &Map, oid: u64, at: u64) -> Result<u64> {
    map.range((oid, 0)..=(oid, at))
        .next_back()
        .and_then(|(_, x)| *x)
        .ok_or(Bad)
}
struct Container<'a> {
    src: &'a dyn Source,
    r: Region,
    unit: u64,
    count: u64,
    budget: Cell<u64>,
}
impl Container<'_> {
    fn raw(&self, p: u64) -> Result<Vec<u8>> {
        if p >= self.count {
            return Err(Bad);
        }
        self.budget
            .set(self.budget.get().checked_sub(self.unit).ok_or(Limit)?);
        self.r.read(self.src, p * self.unit, self.unit as usize)
    }
    fn object(&self, p: u64, kind: u64, at: u64) -> Result<Vec<u8>> {
        let b = self.raw(p)?;
        if !checksum(&b) || u32at(&b, 24)? & 0x3000ffff != kind || u64at(&b, 16)? > at {
            return Err(Bad);
        }
        Ok(b)
    }
    // A fixed-size node uses a 4-byte table entry. Variable keys and values
    // use 8 bytes. Values grow backwards from the end, before the root footer.
    fn walk(
        &self,
        root: u64,
        sub: u64,
        map: Option<&Map>,
        xid: u64,
        mut visit: impl FnMut(&[u8], &[u8]) -> Result<()>,
    ) -> Result<()> {
        let mut stack = vec![(root, None)];
        let mut seen = HashSet::new();
        let mut count = 0;
        while let Some((oid, level)) = stack.pop() {
            let p = if let Some(m) = map {
                resolve(m, oid, xid)?
            } else {
                oid
            };
            if !seen.insert(p) || seen.len() > 65536 {
                return Err(Limit);
            }
            let b = self.object(p, if level.is_some() { 3 } else { 2 }, xid)?;
            if u64at(&b, 8)? != oid || u32at(&b, 28)? & 0xffff != sub {
                return Err(Bad);
            }
            let flags = u16at(&b, 32)?;
            let depth = u16at(&b, 34)?;
            if depth > 12
                || level.is_some_and(|expected| expected != depth)
                || (flags & 1 != 0) != level.is_none()
                || (flags & 2 != 0) != (depth == 0)
                || flags & 0x18 != 0
            {
                return Err(Bad);
            }
            let n = u32at(&b, 36)? as usize;
            let fixed = flags & 4 != 0;
            let stride = if fixed { 4 } else { 8 };
            let table = 56 + u16at(&b, 40)?;
            let start = table + u16at(&b, 42)?;
            let end = b.len() - if level.is_none() { 40 } else { 0 };
            if start > end || table + n * stride > start {
                return Err(Bad);
            }
            count += n;
            if count > 1_000_000 {
                return Err(Limit);
            }
            for i in 0..n {
                let o = table + i * stride;
                let ko = start + u16at(&b, o)?;
                let (kl, vo, vl) = if fixed {
                    let (k, v) = match sub {
                        11 => (16, 16),
                        15 => (8, 20),
                        19 => (8, 16),
                        _ => return Err(Unsupported),
                    };
                    (k, u16at(&b, o + 2)?, if depth == 0 { v } else { 8 })
                } else {
                    (u16at(&b, o + 2)?, u16at(&b, o + 4)?, u16at(&b, o + 6)?)
                };
                let vs = end.checked_sub(vo).ok_or(Bad)?;
                if kl < 8 || ko + kl > vs || vs + vl > end {
                    return Err(Bad);
                }
                let key = &b[ko..ko + kl];
                let val = &b[vs..vs + vl];
                if depth == 0 {
                    visit(key, val)?
                } else {
                    if val.len() != 8 {
                        return Err(Bad);
                    }
                    stack.push((u64at(val, 0)?, Some(depth - 1)))
                }
            }
        }
        Ok(())
    }
    fn omap(&self, p: u64, at: u64) -> Result<Map> {
        let h = self.object(p, 11, at)?;
        let mut map = Map::new();
        self.walk(u64at(&h, 48)?, 11, None, at, |k, v| {
            let oid = u64at(k, 0)?;
            let xid = u64at(k, 8)?;
            if xid > at {
                return Ok(());
            }
            let flags = u32at(v, 0)?;
            let block = if flags & 13 != 0 || u32at(v, 4)? != self.unit {
                None
            } else {
                Some(u64at(v, 8)?)
            };
            if map.insert((oid, xid), block).is_some() {
                return Err(Bad);
            }
            Ok(())
        })?;
        Ok(map)
    }
    fn nx(&self, b: &[u8]) -> Result<u64> {
        if !checksum(b)
            || u32at(b, 24)? & 0xffff != 1
            || &b[32..36] != b"NXSB"
            || u32at(b, 36)? != self.unit
            || u64at(b, 40)? != self.count
            || u64at(b, 64)? & !3 != 0
            || u32at(b, 180)? > 100
            || b[72..88] == [0; 16]
        {
            return Err(Bad);
        }
        u64at(b, 16)
    }
    fn checkpoints(&self, anchor: u64) -> Result<Vec<(u64, Vec<u8>)>> {
        let zero = self.raw(anchor)?;
        let first = self.nx(&zero)?;
        let base = u64at(&zero, 112)?;
        let len = u32at(&zero, 104)?;
        if len > 4096 || base.checked_add(len).ok_or(Bad)? > self.count {
            return Err(Unsupported);
        }
        let mut found = BTreeMap::from([(first, (anchor, zero.clone()))]);
        for p in base..base + len {
            let b = self.raw(p)?;
            if &b[32..36] != b"NXSB" || b[72..88] != zero[72..88] {
                continue;
            }
            if let Ok(tx) = self.nx(&b) {
                found.insert(tx, (p, b));
            }
        }
        Ok(found.into_values().rev().take(16).collect())
    }
    fn volume_headers(&self, nx: &[u8]) -> Result<Vec<Vec<u8>>> {
        let xid = u64at(nx, 16)?;
        let map = self.omap(u64at(nx, 160)?, xid)?;
        let mut records = vec![];
        for i in 0..u32at(nx, 180)? as usize {
            let oid = u64at(nx, 184 + i * 8)?;
            if oid == 0 {
                continue;
            }
            let p = resolve(&map, oid, xid)?;
            let b = self.object(p, 13, xid)?;
            if u64at(&b, 8)? != oid || &b[32..36] != b"APSB" || b[240..256] == [0; 16] {
                return Err(Bad);
            }
            records.push(b)
        }
        Ok(records)
    }
    fn allocation(&self, nx: &[u8]) -> Result<Space> {
        let xid = u64at(nx, 16)?;
        let base = u64at(nx, 112)?;
        let len = u32at(nx, 104)?;
        let first = u32at(nx, 136)?;
        let active = u32at(nx, 140)?;
        if len == 0 || len > 4096 || active > len || first >= len {
            return Err(Bad);
        }
        let mut loc = None;
        for i in 0..active {
            let p = base.checked_add((first + i) % len).ok_or(Bad)?;
            let m = self.raw(p)?;
            if u32at(&m, 24)? & 0xffff != 12 || u64at(&m, 16)? != xid {
                continue;
            }
            if !checksum(&m) {
                return Err(Bad);
            }
            for j in 0..u32at(&m, 36)? as usize {
                let off = 40 + j * 40;
                if u64at(&m, off + 24)? == u64at(nx, 152)? && u32at(&m, off)? & 0xffff == 5 {
                    loc = Some((u64at(&m, off + 32)?, u32at(&m, off + 8)?));
                }
            }
        }
        let (p, size) = loc.ok_or(Bad)?;
        if size < self.unit || size > 16 << 20 || size % self.unit != 0 {
            return Err(Limit);
        }
        let mut sm = vec![];
        for i in 0..size / self.unit {
            sm.extend(self.raw(p.checked_add(i).ok_or(Bad)?)?)
        }
        if !checksum(&sm)
            || u32at(&sm, 24)? & 0xffff != 5
            || u64at(&sm, 8)? != u64at(nx, 152)?
            || u64at(&sm, 16)? > xid
            || u32at(&sm, 32)? != self.unit
            || u64at(&sm, 48)? != self.count
        {
            return Err(Bad);
        }
        let n = u32at(&sm, 64)?;
        let groups = u32at(&sm, 68)?;
        let pos = u32at(&sm, 80)? as usize;
        if n > 65536 || groups > 65536 {
            return Err(Limit);
        }
        let mut blocks = vec![];
        if groups == 0 {
            for i in 0..n as usize {
                blocks.push(u64at(&sm, pos + 8 * i)?)
            }
        } else {
            for i in 0..groups as usize {
                let cab = self.object(u64at(&sm, pos + 8 * i)?, 6, xid)?;
                for j in 0..u32at(&cab, 36)? as usize {
                    blocks.push(u64at(&cab, 40 + j * 8)?);
                    if blocks.len() > n as usize {
                        return Err(Bad);
                    }
                }
            }
        }
        if n != blocks.len() as u64 {
            return Err(Bad);
        }
        let mut chunks = BTreeMap::new();
        let mut next = 0;
        for p in blocks {
            let cib = self.object(p, 7, xid)?;
            for i in 0..u32at(&cib, 36)? as usize {
                let idx = 40 + 32 * i;
                let start = u64at(&cib, idx + 8)?;
                let count = u32at(&cib, idx + 16)?;
                let free = u32at(&cib, idx + 20)?;
                let bits = u64at(&cib, idx + 24)?;
                if u64at(&cib, idx)? > xid
                    || start != next
                    || count == 0
                    || count > 8 * self.unit
                    || free > count
                    || bits >= self.count
                {
                    return Err(Bad);
                }
                next = next.checked_add(count).ok_or(Bad)?;
                chunks.insert(start, (count, free, bits));
            }
        }
        if next != self.count {
            return Err(Bad);
        }
        Ok(Space {
            chunks,
            cache: HashMap::new(),
        })
    }
}
struct Space {
    chunks: BTreeMap<u64, (u64, u64, u64)>,
    cache: HashMap<u64, Vec<u8>>,
}
impl Space {
    fn free(&mut self, c: &Container, p: u64) -> Result<bool> {
        let (&start, &(count, free, bits)) = self.chunks.range(..=p).next_back().ok_or(Bad)?;
        if p - start >= count {
            return Err(Bad);
        }
        if bits == 0 {
            return Ok(free == count);
        }
        if free == 0 {
            return Ok(false);
        }
        if !self.cache.contains_key(&bits) {
            if self.cache.len() as u64 * c.unit >= 32 << 20 {
                self.cache.clear()
            }
            let data = c.raw(bits)?;
            let used = (0..count)
                .filter(|k| data[(k / 8) as usize] & (1 << (k % 8)) != 0)
                .count() as u64;
            if count - used != free {
                return Err(Bad);
            }
            self.cache.insert(bits, data);
        }
        let i = p - start;
        Ok(self.cache[&bits][(i / 8) as usize] & (1 << (i % 8)) == 0)
    }
}
struct Inode {
    parent: u64,
    private: u64,
    born: u64,
    modified: u64,
    mode: usize,
    links: u64,
    flags: u64,
    size: Option<u64>,
}
fn inode(b: &[u8]) -> Result<Inode> {
    let mut item = Inode {
        parent: u64at(b, 0)?,
        private: u64at(b, 8)?,
        born: u64at(b, 16)?,
        modified: u64at(b, 24)?,
        mode: u16at(b, 80)? & 0xf000,
        links: u32at(b, 56)?,
        flags: u32at(b, 68)?,
        size: None,
    };
    if b.len() == 92 {
        return Ok(item);
    }
    let count = u16at(b, 92)?;
    let mut at = 96 + 4 * count;
    if at > b.len() || count > 256 {
        return Err(Bad);
    }
    for i in 0..count {
        let kind = b[96 + i * 4];
        let n = u16at(b, 98 + i * 4)?;
        if at + n > b.len() {
            return Err(Bad);
        }
        if kind == 8 {
            if n != 40 || item.size.is_some() {
                return Err(Bad);
            }
            item.size = Some(u64at(b, at)?)
        }
        at += (n + 7) & !7
    }
    Ok(item)
}
fn supported(sb: &[u8]) -> Result<()> {
    if &sb[32..36] != b"APSB"
        || u64at(sb, 264)? & 1 == 0
        || u64at(sb, 56)? & !9 != 0
        || u64at(sb, 160)? != 0
        || !matches!(u16at(sb, 964)?, 0 | 2 | 64)
    {
        return Err(Unsupported);
    }
    Ok(())
}
fn extents(c: &Container, rows: &[(u64, u64, u64)], size: u64) -> Result<Vec<Run>> {
    if size == 0 || size > MAX_HASH {
        return Err(Limit);
    }
    let mut pos = 0;
    let mut out = vec![];
    for &(off, p, bytes) in rows {
        if pos != off
            || pos >= size
            || bytes == 0
            || bytes % c.unit != 0
            || p == 0
            || p >= c.count
            || bytes / c.unit > c.count - p
        {
            return Err(Bad);
        }
        out.push(Run {
            off: c.r.abs(p * c.unit, bytes)?,
            len: bytes.min(size - pos),
        });
        pos = pos.checked_add(bytes).ok_or(Bad)?;
    }
    if pos < size {
        return Err(Bad);
    }
    Ok(out)
}
fn filesystem(c: &Container, sb: &[u8], map: &Map, xid: u64, kind: &'static str) -> Result<View> {
    supported(sb)?;
    let mut view = View::new(c.r, "APFS", kind, c.unit);
    view.volume = text(&sb[704..960])?;
    view.uuid = uuid(&sb[240..256]);
    view.xid = xid.to_string();
    let flags = u64at(sb, 56)?;
    view.case_sensitive = flags & 1 == 0;
    let mut inodes = BTreeMap::new();
    let mut links = vec![];
    let mut names = BTreeMap::new();
    let mut streams: BTreeMap<u64, Vec<(u64, u64, u64)>> = BTreeMap::new();
    let mut rejected = HashSet::new();
    let mut shared = HashSet::new();
    c.walk(u64at(sb, 136)?, 14, Some(map), xid, |key, v| {
        let raw = u64at(key, 0)?;
        let id = raw & MASK;
        match raw >> 60 {
            3 => {
                if inodes.insert(id, inode(v)?).is_some() {
                    return Err(Bad);
                }
            }
            4 => {
                if key.get(10..).is_some_and(|s| {
                    s.starts_with(b"com.apple.decmpfs") || s.starts_with(b"com.apple.ResourceFork")
                }) {
                    rejected.insert(id);
                }
            }
            5 => {
                rejected.insert(id);
            }
            6 if u32at(v, 0)? > 1 => {
                shared.insert(id);
            }
            8 => {
                let length = u64at(v, 0)?;
                if length >> 56 != 0 {
                    rejected.insert(id);
                }
                streams.entry(id).or_default().push((
                    u64at(key, 8)?,
                    u64at(v, 8)?,
                    length & 0x00ff_ffff_ffff_ffff,
                ));
            }
            9 => {
                let (off, n) = if flags & 9 != 0 {
                    (12, u32at(key, 8)? as usize & 1023)
                } else {
                    (10, u16at(key, 8)?)
                };
                if n < 2
                    || off + n != key.len()
                    || key[off + n - 1] != 0
                    || key[off..off + n - 1].contains(&0)
                {
                    return Err(Bad);
                }
                let name = text(&key[off..])?;
                if valid(&name) {
                    *names
                        .entry((id, normalized(&name, view.case_sensitive)))
                        .or_insert(0u32) += 1;
                    links.push((id, u64at(v, 0)?, name, u16at(v, 16)? & 15));
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    if !inodes.get(&2).is_some_and(|i| i.mode == 0x4000) {
        return Err(Bad);
    }
    let mut dirs = BTreeMap::new();
    let mut files = vec![];
    let mut freq = HashMap::new();
    for (_, id, _, _) in &links {
        *freq.entry(*id).or_insert(0usize) += 1
    }
    for (parent, id, name, typ) in links {
        let Some(meta) = inodes.get(&id) else {
            view.risk("dangling_record");
            continue;
        };
        if names[&(parent, normalized(&name, view.case_sensitive))] != 1
            || meta.parent != parent
            || freq[&id] != 1
            || rejected.contains(&id)
        {
            view.risk("ambiguous_parent");
            continue;
        }
        if typ == 4 && meta.mode == 0x4000 && id != 2 {
            dirs.insert(id, (parent, name));
        } else if typ == 8 && meta.mode == 0x8000 && meta.links == 1 {
            files.push((parent, id, name))
        } else {
            view.risk("link_or_special_file")
        }
    }
    let mut paths = BTreeMap::from([(2, String::new())]);
    for &id in dirs.keys() {
        if let Some(path) = path_of(id, &dirs) {
            view.parents.insert(id, dirs[&id].0);
            view.folders.push(Directory {
                id,
                born: inodes[&id].born,
                path: path.clone(),
            });
            paths.insert(id, path);
        } else {
            view.risk("broken_chain")
        }
    }
    for runs in streams.values_mut() {
        runs.sort_unstable()
    }
    let mut owners = HashSet::new();
    for (parent, id, name) in files {
        let meta = &inodes[&id];
        let Some(dir) = paths.get(&parent) else {
            view.risk("orphan");
            continue;
        };
        if meta.flags & 0x40000020 != 0
            || rejected.contains(&id)
            || rejected.contains(&meta.private)
        {
            view.risk("unsupported_storage");
            continue;
        }
        let Some(data) = streams.get(&meta.private) else {
            view.risk("no_extents");
            continue;
        };
        let Ok(parts) = extents(c, data, meta.size.unwrap_or(0)) else {
            view.risk("missing_or_sparse");
            continue;
        };
        if shared.contains(&meta.private) || !owners.insert(meta.private) {
            view.shared += 1
        }
        let path = if dir.is_empty() {
            name
        } else {
            format!("{dir}/{name}")
        };
        view.records.push(Item {
            id,
            parent,
            created: meta.born,
            modified: meta.modified,
            path,
            parts,
            origin: "apfs_current",
        })
    }
    Ok(view)
}

fn snapshots(c: &Container, b: &[u8], map: &Map, xid: u64) -> Result<Vec<(u64, u64, String)>> {
    let root = u64at(b, 152)?;
    if root == 0 {
        return Ok(vec![]);
    }
    let mut shots = vec![];
    let physical = u32at(b, 124)? & 0x40000000 != 0;
    c.walk(
        root,
        16,
        if physical { None } else { Some(map) },
        xid,
        |k, v| {
            let key = u64at(k, 0)?;
            if key >> 60 == 1 {
                let tx = key & MASK;
                if tx > xid || tx == 0 {
                    return Err(Bad);
                }
                let len = u16at(v, 48)?;
                if len > 1024 {
                    return Err(Bad);
                }
                shots.push((tx, u64at(v, 8)?, text(v.get(50..50 + len).ok_or(Bad)?)?));
            }
            Ok(())
        },
    )?;
    shots.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(shots)
}
fn differences(old: &mut View, current: &View) {
    let active: HashMap<_, _> = current
        .records
        .iter()
        .map(|r| ((r.id, r.created), r))
        .collect();
    for item in &mut old.records {
        item.origin = match active.get(&(item.id, item.created)) {
            None => "apfs_snapshot_deleted",
            Some(live) if live.parent != item.parent => "apfs_snapshot_moved",
            Some(live) if live.path != item.path => "apfs_snapshot_renamed",
            Some(live)
                if live.modified != item.modified
                    || !live
                        .parts
                        .iter()
                        .map(|r| (r.off, r.len))
                        .eq(item.parts.iter().map(|r| (r.off, r.len))) =>
            {
                "apfs_snapshot_version"
            }
            Some(_) => "apfs_snapshot_unchanged",
        };
    }
}
fn retain_free(
    c: &Container,
    space: &mut Space,
    old: &mut View,
    active: &BTreeMap<u64, u64>,
) -> Result<()> {
    let mut checked = 0;
    for mut item in std::mem::take(&mut old.records) {
        if old.kind != "erased"
            && !matches!(
                item.origin,
                "apfs_snapshot_deleted" | "apfs_snapshot_version"
            )
        {
            continue;
        }
        let mut ok = true;
        for r in &item.parts {
            if active
                .range(..r.off + r.len)
                .next_back()
                .is_some_and(|(_, end)| *end > r.off)
            {
                ok = false;
                break;
            }
            let p = (r.off - c.r.start) / c.unit;
            for i in 0..r.len.div_ceil(c.unit) {
                checked += 1;
                if checked > 2_097_152 {
                    return Err(Limit);
                }
                if !space.free(c, p + i)? {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            old.risk("occupied_or_shared");
            continue;
        }
        item.origin = if old.kind == "erased" {
            "apfs_lost_volume_unverified"
        } else if item.origin == "apfs_snapshot_version" {
            "apfs_earlier_bytes_unverified"
        } else {
            "apfs_residual_unverified"
        };
        old.records.push(item)
    }
    Ok(())
}
pub(super) fn views(
    src: &dyn Source,
    r: Region,
    only: Option<&str>,
    research: bool,
    anchor: u64,
    out: &mut Catalog,
) -> Result<()> {
    let b = r.read(src, anchor, 512)?;
    let unit = u32at(&b, 36)?;
    let count = u64at(&b, 40)?;
    if !matches!(unit, 4096 | 8192 | 16384 | 32768 | 65536) || count == 0 || count > r.bytes / unit
    {
        return Err(Bad);
    }
    let c = Container {
        src,
        r,
        unit,
        count,
        budget: Cell::new(384 << 20),
    };
    let points = c.checkpoints(anchor / unit)?;
    let (location, nx) = &points[0];
    let tx = u64at(nx, 16)?;
    let heads = c.volume_headers(nx)?;
    let mut space = match c.allocation(nx) {
        Ok(v) => Some(v),
        Err(Source(e)) => return Err(Source(e)),
        Err(_) => None,
    };
    let mut active = BTreeMap::new();
    let mut identities = HashSet::new();
    let mut current = HashMap::new();
    let mut seen = HashSet::new();
    let zero = c.raw(0)?;
    let length = u32at(nx, 104)?;
    let next_anchor = if length > 0 {
        let pos = u64at(nx, 112)?
            .checked_add(u32at(nx, 128)? % length)
            .ok_or(Bad)?;
        Some((pos, c.raw(pos)?))
    } else {
        None
    };
    let proof = |v: &mut View| {
        v.bind(*location * unit, nx);
        if *location != 0 {
            v.bind(0, &zero);
        }
        if let Some((pos, data)) = &next_anchor {
            v.bind(*pos * unit, data)
        }
    };
    for sb in &heads {
        let id = uuid(&sb[240..256]);
        if !identities.insert(id.clone()) {
            return Err(Bad);
        }
        if only.is_some_and(|u| u != id) {
            continue;
        }
        if supported(sb).is_err() {
            out.skipped
                .push("Encrypted, system or unsupported APFS volume".into());
            continue;
        }
        let at = u64at(sb, 16)?;
        let map = c.omap(u64at(sb, 128)?, tx)?;
        let mut view = filesystem(&c, sb, &map, at, "current")?;
        proof(&mut view);
        for item in &view.records {
            for run in &item.parts {
                active.insert(run.off, run.off + run.len);
            }
        }
        if research {
            view.kind = if anchor > 0 {
                "erased_container"
            } else {
                "partition"
            };
            for r in &mut view.records {
                r.origin = "apfs_partition_research"
            }
        }
        current.insert(id.clone(), out.views.len());
        seen.insert((id.clone(), at));
        let snapshots = match snapshots(&c, sb, &map, tx) {
            Ok(v) => v,
            Err(Source(e)) => return Err(Source(e)),
            Err(_) => {
                view.risk("snapshot_index_unavailable");
                vec![]
            }
        };
        if snapshots.len() > 24 {
            view.limited = true
        }
        out.views.push(view);
        for (time, p, label) in snapshots.into_iter().take(24) {
            let shot = (|| {
                let snap = c.object(p, 13, tx)?;
                if snap[240..256] != sb[240..256] {
                    return Err(Bad);
                }
                let mut old = filesystem(&c, &snap, &map, time, "snapshot")?;
                old.name = label;
                proof(&mut old);
                old.bind(p * unit, &snap);
                differences(&mut old, &out.views[current[&id]]);
                Ok(old)
            })();
            match shot {
                Ok(old) => {
                    seen.insert((id.clone(), time));
                    out.views.push(old)
                }
                Err(Source(e)) => return Err(Source(e)),
                Err(_) => out
                    .skipped
                    .push(format!("Unreadable snapshot · XID {time}")),
            }
        }
        if out.views.len() >= 96 {
            return Err(Limit);
        }
    }
    if only.is_some() && current.is_empty() {
        return Err(Unsupported);
    }
    if points.len() >= 16 {
        out.skipped.push("Newest 16 checkpoints only".into())
    }
    let Some(space) = space.as_mut() else {
        out.skipped
            .push("Allocation not proven · residual search disabled".into());
        return Ok(());
    };
    for (p, old_nx) in points.iter().skip(1) {
        let old_tx = u64at(old_nx, 16)?;
        let headers = match c.volume_headers(old_nx) {
            Ok(v) => v,
            Err(Source(e)) => return Err(Source(e)),
            Err(_) => continue,
        };
        for sb in &headers {
            if out.views.len() >= 128 {
                return Err(Limit);
            }
            let id = uuid(&sb[240..256]);
            if only.is_some_and(|u| u != id) || supported(sb).is_err() {
                continue;
            }
            let at = u64at(sb, 16)?;
            if !seen.insert((id.clone(), at)) {
                continue;
            }
            let live = current.get(&id);
            if live.is_none() && (!research || identities.contains(&id)) {
                continue;
            }
            let prior = (|| {
                let map = c.omap(u64at(sb, 128)?, old_tx)?;
                let mut old = filesystem(
                    &c,
                    sb,
                    &map,
                    at,
                    if live.is_some() { "residual" } else { "erased" },
                )?;
                proof(&mut old);
                old.bind(*p * unit, old_nx);
                if let Some(&idx) = live {
                    differences(&mut old, &out.views[idx]);
                }
                retain_free(&c, space, &mut old, &active)?;
                Ok(old)
            })();
            match prior {
                Ok(v) if !v.records.is_empty() || v.withheld > 0 => out.views.push(v),
                Ok(_) => {}
                Err(Source(e)) => return Err(Source(e)),
                Err(_) => out
                    .skipped
                    .push(format!("Checkpoint unavailable · XID {old_tx}")),
            }
            if out.views.len() >= 96 {
                return Ok(());
            }
        }
    }
    Ok(())
}

// Whole-image opt-in only. Anonymous hits have no folder or historical identity.
pub(super) fn anonymous(src: &dyn Source, r: Region) -> Result<Layout> {
    let b = r.read(src, 0, 512)?;
    let unit = u32at(&b, 36)?;
    let count = u64at(&b, 40)?;
    if !matches!(unit, 4096 | 8192 | 16384 | 32768 | 65536) || count == 0 || count > r.bytes / unit
    {
        return Err(Bad);
    }
    let c = Container {
        src,
        r,
        unit,
        count,
        budget: Cell::new(384 << 20),
    };
    let points = c.checkpoints(0)?;
    let (at, nx) = &points[0];
    let vols = c.volume_headers(nx)?;
    let [sb] = vols.as_slice() else {
        return Err(Unsupported);
    };
    supported(sb)?;
    let mut space = c.allocation(nx)?;
    let mut view = View::new(r, "APFS", "anonymous", unit);
    view.bind(*at * unit, nx);
    view.xid = u64at(nx, 16)?.to_string();
    let limit = count.min((128 << 20) / unit);
    view.limited = limit < count;
    let mut budget = 256usize << 20;
    let mut pos = 0;
    while pos < limit && budget >= unit as usize {
        if !space.free(&c, pos)? {
            pos += 1;
            continue;
        }
        let mut data = c.raw(pos)?;
        budget -= unit as usize;
        if !data.starts_with(&[255, 216, 255]) && data.get(4..8) != Some(b"ftyp") {
            pos += 1;
            continue;
        }
        let jpeg = data[0] == 255;
        let mut next = pos + 1;
        while next < limit
            && data.len() < 16 << 20
            && budget >= unit as usize
            && space.free(&c, next)?
        {
            if jpeg
                && data
                    .windows(2)
                    .rev()
                    .take(unit as usize)
                    .any(|v| v == [255, 217])
            {
                break;
            }
            data.extend_from_slice(&c.raw(next)?);
            budget -= unit as usize;
            next += 1
        }
        let (n, ext) = if jpeg {
            (carve::jpeg_end(&data), "jpg")
        } else {
            (movie_size(&data), "mp4")
        };
        if let Some(n) = n {
            let len = n as u64;
            view.records.push(Item {
                id: pos,
                parent: 0,
                created: 0,
                modified: 0,
                path: format!("anonymous-{pos}.{ext}"),
                parts: vec![Run {
                    off: r.abs(pos * unit, len)?,
                    len,
                }],
                origin: "anonymous_free_space_unverified",
            });
            pos += len.div_ceil(unit)
        } else {
            view.risk("fragment");
            pos += 1
        }
    }
    view.limited |= pos < limit;
    let mut out = view.scan(src, None, false)?;
    for f in &mut out.candidates {
        f.path = None
    }
    Ok(out)
}
fn movie_size(data: &[u8]) -> Option<usize> {
    let (mut p, mut media, mut index) = (0usize, false, false);
    for _ in 0..256 {
        let h = data.get(p..p + 8)?;
        let len = u32::from_be_bytes(h[..4].try_into().ok()?) as usize;
        if len < 8 || len > data.len() - p {
            return None;
        }
        match &h[4..] {
            b"ftyp" if p == 0 && len >= 16 => {}
            b"mdat" if len > 8 => media = true,
            b"moov" if len > 8 => index = true,
            b"free" | b"wide" | b"skip" => {}
            _ => return None,
        }
        p += len;
        if media && index {
            return Some(p);
        }
    }
    None
}
