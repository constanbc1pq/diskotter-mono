use super::*;
pub(super) fn discover(src: &dyn Source) -> Result<Vec<Region>> {
    let whole = Region {
        start: 0,
        bytes: src.len(),
    };
    let b = src.read(0, 2048)?;
    if &b[32..36] == b"NXSB"
        || matches!(&b[1024..1026], b"H+" | b"HX")
        || matches!(&b[3..11], b"NTFS    " | b"EXFAT   ")
        || &b[82..90] == b"FAT32   "
    {
        return Ok(vec![whole]);
    }
    if b[510..512] != [85, 170] {
        return Err(Bad);
    }
    let mut slices = vec![];
    for p in b[446..510].chunks_exact(16) {
        if p[4] == 0xee {
            for size in [512, 4096u64] {
                if src.len() < size * 2 {
                    continue;
                }
                let mut hdr = src.read(size, size as usize)?;
                if &hdr[..8] != b"EFI PART" {
                    continue;
                }
                let n = num::<4>(&hdr, 12)? as usize;
                let crc = num::<4>(&hdr, 16)?;
                hdr[16..20].fill(0);
                if !(92..=hdr.len()).contains(&n)
                    || crc32fast::hash(&hdr[..n]) as u64 != crc
                    || num::<8>(&hdr, 24)? != 1
                {
                    return Err(Bad);
                }
                let width = num::<4>(&hdr, 84)?;
                let count = num::<4>(&hdr, 80)?;
                if !(128..=4096).contains(&width)
                    || count > 4096
                    || width * count > MAX_WINDOW as u64
                {
                    return Err(Limit);
                }
                let entries = src.read(
                    num::<8>(&hdr, 72)?.checked_mul(size).ok_or(Bad)?,
                    (count * width) as usize,
                )?;
                if num::<4>(&hdr, 88)? != crc32fast::hash(&entries) as u64 {
                    return Err(Bad);
                }
                slices.clear();
                for e in entries.chunks_exact(width as usize) {
                    if e[..16] == [0; 16] {
                        continue;
                    }
                    let lo = num::<8>(e, 32)?;
                    let hi = num::<8>(e, 40)?;
                    if hi < lo
                        || lo < num::<8>(&hdr, 40)?
                        || hi > num::<8>(&hdr, 48)?
                        || hi >= src.len() / size
                    {
                        return Err(Bad);
                    }
                    slices.push(Region {
                        start: lo * size,
                        bytes: (hi - lo + 1) * size,
                    });
                }
                return validated(slices, src.len());
            }
            return Err(Bad);
        }
        if p[4] != 0 {
            slices.push(Region {
                start: num::<4>(p, 8)? * 512,
                bytes: num::<4>(p, 12)? * 512,
            })
        }
    }
    validated(slices, src.len())
}
fn validated(mut list: Vec<Region>, len: u64) -> Result<Vec<Region>> {
    list.sort_by_key(|r| r.start);
    let mut end = 512;
    for part in &list {
        if part.start < end || part.bytes == 0 {
            return Err(Bad);
        }
        end = part.start.checked_add(part.bytes).ok_or(Bad)?;
        if end > len {
            return Err(Bad);
        }
    }
    Ok(list)
}

/// On a clone only. When block zero was cleared, derive the original origin
/// from the last descriptor of a checksummed checkpoint. Do not mix UUIDs.
pub(super) fn research(src: &dyn Source) -> Result<Vec<(Region, u64)>> {
    let mut groups: BTreeMap<u64, (Region, u64, u64, Vec<u8>)> = BTreeMap::new();
    let limit = src.len().min(512 << 20);
    let mut off = 0;
    let mut hits = 0;
    while off + 4096 <= limit {
        let n = (limit - off).min(MAX_WINDOW as u64);
        let bytes = src.read(off, n as usize)?;
        for (i, b) in bytes.chunks_exact(512).enumerate() {
            if &b[32..36] != b"NXSB" {
                continue;
            }
            let unit = num::<4>(b, 36)?;
            if !matches!(unit, 4096 | 8192 | 16384 | 32768 | 65536) {
                continue;
            }
            let here = off + i as u64 * 512;
            let Some(length) = unit.checked_mul(num::<8>(b, 40)?) else {
                continue;
            };
            if length < unit || unit > src.len() - here {
                continue;
            }
            hits += 1;
            if hits > 8192 {
                return Err(Limit);
            }
            let sb = src.read(here, unit as usize)?;
            if !apfs::checksum(&sb) || num::<4>(b, 24)? & 0xffff != 1 {
                continue;
            }
            let uuid = &b[72..88];
            let tx = num::<8>(b, 16)?;
            let (blocks, base, first, num) = (
                num::<4>(b, 104)?,
                num::<8>(b, 112)?,
                num::<4>(b, 136)?,
                num::<4>(b, 140)?,
            );
            let mut start = here;
            if blocks > 0 && blocks <= 4096 && first < blocks && num > 0 && num <= blocks {
                let ring = base.checked_add((first + num - 1) % blocks).ok_or(Bad)?;
                if let Some(pos) = here.checked_sub(ring.checked_mul(unit).ok_or(Bad)?) {
                    if length <= src.len() - pos && ring < length / unit {
                        let header = src.read(pos, unit as usize)?;
                        if &header[32..36] == b"NXSB" && apfs::checksum(&header) {
                            if header[72..88] == *uuid {
                                continue;
                            }
                        } else if header.iter().all(|v| *v == 0)
                            && valid_map(src, pos, length, unit, b)?
                        {
                            start = pos;
                        }
                    }
                }
            }
            if length > src.len() - start || !valid_map(src, start, length, unit, b)? {
                continue;
            }
            if let Some((_, _, prior, id)) = groups.get(&start) {
                if id != uuid {
                    return Err(Bad);
                }
                if *prior >= tx {
                    continue;
                }
            }
            if groups.values().any(|(r, _, _, _)| {
                r.start != start && r.start < start + length && start < r.start + r.bytes
            }) {
                continue;
            }
            groups.insert(
                start,
                (
                    Region {
                        start,
                        bytes: length,
                    },
                    here - start,
                    tx,
                    uuid.to_vec(),
                ),
            );
            if groups.len() > 16 {
                return Err(Limit);
            }
        }
        off += n
    }
    Ok(groups.into_values().map(|(r, a, _, _)| (r, a)).collect())
}

fn valid_map(src: &dyn Source, start: u64, len: u64, unit: u64, nx: &[u8]) -> Result<bool> {
    let p = num::<8>(nx, 160)?;
    if p == 0 || p >= len / unit {
        return Ok(false);
    }
    let b = src.read(start + p * unit, unit as usize)?;
    Ok(num::<4>(&b, 24)? & 0xffff == 11 && num::<8>(&b, 8)? == p && apfs::checksum(&b))
}
