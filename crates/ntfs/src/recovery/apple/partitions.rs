use super::*;
pub(super) fn discover(src: &dyn Source, research: bool) -> Result<Vec<Region>> {
    let whole = Region {
        start: 0,
        bytes: src.len(),
    };
    if research {
        let mut list = vec![];
        let limit = src.len().min(512 << 20);
        let mut off = 0;
        while off + 4096 <= limit {
            let n = (limit - off).min(MAX_WINDOW as u64);
            let bytes = src.read(off, n as usize)?;
            for (i, b) in bytes.chunks_exact(512).enumerate() {
                if &b[32..36] != b"NXSB" {
                    continue;
                }
                let size = num::<4>(b, 36)?;
                if !matches!(size, 4096 | 8192 | 16384 | 32768 | 65536) {
                    continue;
                }
                let at = off + i as u64 * 512;
                let Some(length) = size.checked_mul(num::<8>(b, 40)?) else {
                    continue;
                };
                if length > src.len() - at
                    || length < size
                    || list
                        .iter()
                        .any(|r: &Region| at >= r.start && at < r.start + r.bytes)
                {
                    continue;
                }
                let sb = src.read(at, size as usize)?;
                if apfs::checksum(&sb) && list.len() < 16 {
                    list.push(Region {
                        start: at,
                        bytes: length,
                    })
                }
            }
            off += n
        }
        return Ok(list);
    }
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
