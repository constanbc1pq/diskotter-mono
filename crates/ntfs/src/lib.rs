//! Local, bounded reader for the unnamed data stream of live NTFS files.
//! Any unsupported mapping, stale link or untrusted boundary stops this prototype.
#![forbid(unsafe_code)]
use diskotter_source::{ReadError, Source, MAX_WINDOW};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
pub mod recovery;
mod volume;
use volume::{runs, Run, Volume};

#[derive(Debug)]
pub enum Error {
    Bad,
    Limit,
    Unsupported,
    Source(ReadError),
}
use Error::*;
impl From<ReadError> for Error {
    fn from(e: ReadError) -> Self {
        Self::Source(e)
    }
}
type Result<T> = std::result::Result<T, Error>;
const MAX_MFT: u64 = 64 << 20;
const MAX_HASH: u64 = 8 << 30;
const MASK: u64 = (1u64 << 48) - 1;
fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |a, x| (a << 8) | *x as u64)
}
fn num<const N: usize>(b: &[u8], offset: usize) -> Result<u64> {
    Ok(le(b.get(offset..).and_then(|t| t.get(..N)).ok_or(Bad)?))
}
fn fix(b: &mut [u8], sector: usize) -> Result<()> {
    if b.get(..4) != Some(b"FILE") {
        return Err(Bad);
    }
    let pos = num::<2>(b, 4)? as usize;
    let n = num::<2>(b, 6)? as usize;
    if n < 2
        || pos < 42
        || pos + 2 * n > num::<2>(b, 20)? as usize
        || pos + 2 * n > 510
        || pos + 2 * n > b.len()
    {
        return Err(Bad);
    }
    let stride = b.len() / (n - 1);
    if ![512, sector].contains(&stride) || stride * (n - 1) != b.len() {
        return Err(Bad);
    }
    for i in 1..n {
        let end = i * stride;
        if b[end - 2..end] != b[pos..pos + 2] {
            return Err(Bad);
        }
        b.copy_within(pos + i * 2..pos + i * 2 + 2, end - 2);
    }
    Ok(())
}
#[derive(Debug)]
enum Data {
    Local(Vec<u8>),
    External {
        first: u64,
        last: u64,
        logical: u64,
        map: Vec<Run>,
    },
}
#[derive(Debug)]
struct Part {
    ident: u64,
    data: Data,
}
#[derive(Debug)]
struct Link {
    vcn: u64,
    reference: u64,
    ident: u64,
}
#[derive(Default, Debug)]
struct Record {
    reparse: bool,
    deleted: bool,
    seq: u64,
    base: u64,
    dir: bool,
    name: Option<(u64, String)>,
    parts: Vec<Part>,
    links: Vec<Link>,
}
fn parse_list(buf: &[u8]) -> Result<Vec<Link>> {
    let mut out = vec![];
    let mut rem = buf;
    while !rem.is_empty() {
        let tag = num::<4>(rem, 0)?;
        if tag == u32::MAX as u64 {
            break;
        }
        let n = num::<2>(rem, 4)? as usize;
        if n < 26 || n > rem.len() {
            return Err(Bad);
        }
        if tag == 0x80 && rem[6] == 0 {
            if out.len() >= 256 {
                return Err(Limit);
            }
            out.push(Link {
                vcn: num::<8>(rem, 8)?,
                reference: num::<8>(rem, 16)?,
                ident: num::<2>(rem, 24)?,
            });
        }
        rem = &rem[n..];
    }
    Ok(out)
}
fn fields(a: &[u8], v: Volume) -> Result<Data> {
    if num::<2>(a, 12)? != 0 {
        return Err(Unsupported);
    }
    if a[8] == 0 {
        let off = num::<2>(a, 20)? as usize;
        let n = num::<4>(a, 16)? as usize;
        if off < 24 {
            return Err(Bad);
        }
        return Ok(Data::Local(a.get(off..off + n).ok_or(Bad)?.to_vec()));
    }
    if a[8] != 1 {
        return Err(Bad);
    }
    let offset = num::<2>(a, 32)? as usize;
    let first = num::<8>(a, 16)?;
    let last = num::<8>(a, 24)?;
    let logical = num::<8>(a, 48)?;
    if offset < 64 || last < first || last >= v.size / v.cluster {
        return Err(Bad);
    }
    if first == 0 && num::<8>(a, 56)? != logical {
        return Err(Unsupported);
    }
    let map = runs(a.get(offset..).ok_or(Bad)?, v.cluster, v.size)?;
    let total = map
        .iter()
        .try_fold(0u64, |x, r| x.checked_add(r.len))
        .ok_or(Bad)?;
    if total / v.cluster != last - first + 1 {
        return Err(Bad);
    }
    Ok(Data::External {
        first,
        last,
        logical,
        map,
    })
}
fn parse(v: Volume, mut b: Vec<u8>) -> Result<Record> {
    fix(&mut b, v.sector)?;
    let used = num::<4>(&b, 24)? as usize;
    let mut pos = num::<2>(&b, 20)? as usize;
    let flags = num::<2>(&b, 22)?;
    if used > b.len() || pos < 48 {
        return Err(Bad);
    }
    let mut rec = Record {
        deleted: flags & 1 == 0,
        seq: num::<2>(&b, 16)?,
        base: num::<8>(&b, 32)?,
        dir: flags & 2 != 0,
        ..Default::default()
    };
    let mut best = 0;
    let mut seen_list = false;
    let b = &b[..used];
    loop {
        let kind = num::<4>(b, pos)?;
        if kind == 0xffff_ffff {
            break;
        }
        let n = num::<4>(b, pos + 4)? as usize;
        if n < 24 || n > b.len() - pos || !n.is_multiple_of(8) {
            return Err(Bad);
        }
        let a = &b[pos..pos + n];
        pos += n;
        if kind == 0xc0 {
            rec.reparse = true;
        }
        if a[9] != 0 {
            continue;
        }
        match kind {
            0x30 => {
                let Data::Local(f) = fields(a, v)? else {
                    return Err(Bad);
                };
                if f.len() < 66 {
                    return Err(Bad);
                }
                let rank = match f[65] {
                    1 | 3 => 3,
                    0 => 2,
                    2 => 1,
                    _ => return Err(Bad),
                };
                if rank <= best {
                    continue;
                }
                let raw = f.get(66..66 + f[64] as usize * 2).ok_or(Bad)?;
                let chars: Vec<_> = raw
                    .chunks_exact(2)
                    .map(|p| u16::from_le_bytes([p[0], p[1]]))
                    .collect();
                let name = String::from_utf16(&chars).map_err(|_| Bad)?;
                if name.is_empty() || name.contains(['/', char::from(92), char::from(0)]) {
                    return Err(Bad);
                }
                best = rank;
                rec.name = Some((num::<8>(&f, 0)?, name));
            }
            0x80 => rec.parts.push(Part {
                ident: num::<2>(a, 14)?,
                data: fields(a, v)?,
            }),
            0x20 => {
                if seen_list {
                    return Err(Bad);
                }
                seen_list = true;
                let list = fields(a, v)?;
                let buf = collect(v, &list, MAX_WINDOW as u64)?;
                rec.links = parse_list(&buf)?;
            }
            _ => {}
        }
    }
    Ok(rec)
}
fn visit(v: Volume, map: &[Run], mut remain: u64, mut f: impl FnMut(&[u8])) -> Result<()> {
    for run in map {
        let mut off = run.off;
        let mut n = run.len.min(remain);
        remain -= n;
        while n > 0 {
            let size = n.min(MAX_WINDOW as u64);
            f(&v.read(off, size as usize)?);
            off += size;
            n -= size;
        }
    }
    if remain != 0 {
        return Err(Bad);
    }
    Ok(())
}
fn collect(v: Volume, data: &Data, limit: u64) -> Result<Vec<u8>> {
    match data {
        Data::Local(b) => Ok(b.clone()),
        Data::External {
            first: 0,
            logical,
            map,
            ..
        } if *logical <= limit => {
            let mut bytes = Vec::with_capacity(*logical as usize);
            visit(v, map, *logical, |part| bytes.extend_from_slice(part))?;
            Ok(bytes)
        }
        _ => Err(Limit),
    }
}
type Records = BTreeMap<u64, Record>;
fn path(records: &Records, mut id: u64) -> Result<String> {
    let mut visited = HashSet::new();
    let mut names = vec![];
    while id != 5 {
        if !visited.insert(id) || visited.len() > 128 {
            return Err(Bad);
        }
        let r = records.get(&id).ok_or(Bad)?;
        let (parent, name) = r.name.as_ref().ok_or(Bad)?;
        if name == "." || name == ".." {
            return Err(Bad);
        }
        names.push(name.as_str());
        id = parent & MASK;
        let folder = records.get(&id).ok_or(Bad)?;
        if folder.reparse
            || folder.deleted
            || !folder.dir
            || folder.seq != parent >> 48
            || folder.base != 0
        {
            return Err(Bad);
        }
    }
    names.reverse();
    Ok(names.join("/"))
}
fn parts<'a>(records: &'a Records, id: u64, r: &'a Record) -> Result<Vec<&'a Data>> {
    if r.links.is_empty() {
        if r.parts.len() != 1 {
            return Err(Unsupported);
        }
        return Ok(vec![&r.parts[0].data]);
    }
    let mut links = vec![];
    let mut expected = 0;
    for link in &r.links {
        let number = link.reference & MASK;
        let extent = records.get(&number).ok_or(Bad)?;
        if extent.deleted != r.deleted
            || link.vcn != expected
            || extent.seq != link.reference >> 48
            || (number != id && extent.base != (id | (r.seq << 48)))
        {
            return Err(Bad);
        }
        let part = extent
            .parts
            .iter()
            .find(|p| p.ident == link.ident)
            .ok_or(Bad)?;
        match &part.data {
            Data::External { first, last, .. } if *first == expected => expected = *last + 1,
            Data::Local(_) if r.links.len() == 1 => {}
            _ => return Err(Bad),
        }
        links.push(&part.data)
    }
    Ok(links)
}
#[derive(serde::Serialize)]
pub struct Entry {
    pub path: String,
    pub sha256: String,
    pub length: String,
    pub record_id: u64,
}
/// Explicit local manifest. Contains private paths and digests. Never log it automatically.
pub fn index(source: &dyn Source) -> Result<Vec<Entry>> {
    let v = Volume::locate(source)?;
    let head = parse(v, v.read(v.mft, v.record)?)?;
    if head.deleted || !head.links.is_empty() || head.parts.len() != 1 {
        return Err(Unsupported);
    }
    let table = collect(v, &head.parts[0].data, MAX_MFT)?;
    if table.is_empty() || table.len() % v.record != 0 {
        return Err(Bad);
    }
    let mut records = BTreeMap::new();
    for (i, b) in table.chunks_exact(v.record).enumerate() {
        if &b[..4] != b"FILE" || num::<2>(b, 22)? & 1 == 0 {
            continue;
        }
        if i < 16 && i != 5 {
            continue;
        }
        let rec = parse(v, b.to_vec())?;
        records.insert(i as u64, rec);
    }
    if !records.get(&5).is_some_and(|r| r.dir) {
        return Err(Bad);
    }
    let mut budget = MAX_HASH;
    let mut output = vec![];
    for (&id, record) in &records {
        if record.dir || record.base != 0 || id < 16 {
            continue;
        }
        let path = path(&records, id)?;
        let parts = parts(&records, id, record)?;
        let mut h = Sha256::new();
        let length = match parts.first().ok_or(Bad)? {
            Data::Local(b) => {
                h.update(b);
                b.len() as u64
            }
            Data::External {
                first: 0, logical, ..
            } => {
                if *logical > budget {
                    return Err(Limit);
                }
                let mut left = *logical;
                for part in parts.iter() {
                    let Data::External {
                        first, last, map, ..
                    } = part
                    else {
                        return Err(Bad);
                    };
                    let take = left.min((last - first + 1) * v.cluster);
                    if take == 0 {
                        return Err(Bad);
                    }
                    visit(v, map, take, |b| h.update(b))?;
                    left -= take;
                }
                if left != 0 {
                    return Err(Bad);
                }
                *logical
            }
            _ => return Err(Bad),
        };
        budget = budget.checked_sub(length).ok_or(Limit)?;
        output.push(Entry {
            record_id: id,
            path,
            sha256: format!("{:x}", h.finalize()),
            length: length.to_string(),
        })
    }
    Ok(output)
}
#[cfg(test)]
mod tests;
