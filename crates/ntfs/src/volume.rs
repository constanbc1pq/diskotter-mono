use super::*;
use diskotter_source::{Source, MAX_WINDOW};
#[derive(Clone, Copy)]
pub(super) struct Volume<'a> {
    pub src: &'a dyn Source,
    pub start: u64,
    pub size: u64,
    pub cluster: u64,
    pub record: usize,
    pub sector: usize,
    pub mft: u64,
}
impl<'a> Volume<'a> {
    pub(super) fn boot(src: &'a dyn Source, start: u64, max: u64) -> Result<Self> {
        if max < 512 || start.checked_add(max).is_none_or(|end| end > src.len()) {
            return Err(Bad);
        }
        let b = src.read(start, 512)?;
        if b.get(3..11) != Some(b"NTFS    ") || b.get(510..512) != Some(&[85, 170]) {
            return Err(Bad);
        }
        let sector = num::<2>(&b, 11)?;
        let spc = b[13] as u64;
        if !sector.is_power_of_two() || !(512..=4096).contains(&sector) || !spc.is_power_of_two() {
            return Err(Bad);
        }
        let cluster = sector * spc;
        let code = b[64] as i8;
        let record = match code {
            -16..=-9 => 1u64 << (-code as u32),
            1..=127 => code as u64 * cluster,
            _ => return Err(Bad),
        };
        let mft = num::<8>(&b, 48)?.checked_mul(cluster).ok_or(Bad)?;
        let size = num::<8>(&b, 40)?.checked_mul(sector).ok_or(Bad)?;
        if !record.is_power_of_two()
            || record > 65536
            || size > max
            || size < record
            || mft > size - record
            || mft < sector
        {
            return Err(Bad);
        }
        Ok(Self {
            src,
            start,
            size,
            cluster,
            sector: sector as usize,
            record: record as usize,
            mft,
        })
    }

    // Only the first readable NTFS data partition is selected in this CLI build.
    pub fn locate(src: &'a dyn Source) -> Result<Self> {
        let b = src.read(0, 512)?;
        if &b[3..11] == b"NTFS    " {
            return Self::boot(src, 0, src.len());
        }
        if b[510..] != [85, 170] {
            return Err(Bad);
        }
        for i in 0..4 {
            let p = 446 + i * 16;
            match b[p + 4] {
                0xee => {
                    for sector in [512u64, 4096] {
                        if src.len() >= sector * 2 {
                            let g = src.read(sector, sector as usize)?;
                            if g.get(..8) == Some(b"EFI PART") {
                                return Self::gpt(src, sector, g);
                            }
                        }
                    }
                    return Err(Bad);
                }
                7 => {
                    let off = num::<4>(&b, p + 8)? * 512;
                    let len = num::<4>(&b, p + 12)? * 512;
                    if off >= 512 && off + len <= src.len() {
                        if let Ok(v) = Self::boot(src, off, len) {
                            return Ok(v);
                        }
                    }
                }
                _ => {}
            }
        }
        Err(Bad)
    }
    fn gpt(src: &'a dyn Source, sector: u64, mut h: Vec<u8>) -> Result<Self> {
        let size = num::<4>(&h, 12)? as usize;
        let sum = num::<4>(&h, 16)? as u32;
        h[16..20].fill(0);
        if !(92..=h.len()).contains(&size)
            || crc32fast::hash(&h[..size]) != sum
            || num::<8>(&h, 24)? != 1
        {
            return Err(Bad);
        }
        let start = num::<8>(&h, 72)?.checked_mul(sector).ok_or(Bad)?;
        let count = num::<4>(&h, 80)? as usize;
        let width = num::<4>(&h, 84)? as usize;
        if count > 4096 || !(128..=4096).contains(&width) || count * width > MAX_WINDOW {
            return Err(Limit);
        }
        let entries = src.read(start, count * width)?;
        if crc32fast::hash(&entries) != num::<4>(&h, 88)? as u32 {
            return Err(Bad);
        }
        for e in entries.chunks_exact(width) {
            if e[..16]
                != [
                    0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7,
                    0x26, 0x99, 0xc7,
                ]
            {
                continue;
            }
            let lo = num::<8>(e, 32)?;
            let hi = num::<8>(e, 40)?;
            if lo > hi
                || lo < num::<8>(&h, 40)?
                || hi > num::<8>(&h, 48)?
                || hi >= src.len() / sector
            {
                return Err(Bad);
            }
            if let Ok(v) = Self::boot(src, lo * sector, (hi - lo + 1) * sector) {
                return Ok(v);
            }
        }
        Err(Bad)
    }
    pub fn read(self, off: u64, len: usize) -> Result<Vec<u8>> {
        if off.checked_add(len as u64).ok_or(Bad)? > self.size {
            return Err(Bad);
        }
        Ok(self.src.read(self.start + off, len)?)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Run {
    pub off: u64,
    pub len: u64,
}

pub(super) fn runs(b: &[u8], cluster: u64, size: u64) -> Result<Vec<Run>> {
    let mut pos = 0;
    let mut lcn = 0i128;
    let mut out = vec![];
    loop {
        let header = *b.get(pos).ok_or(Bad)?;
        if header == 0 {
            break;
        }
        if out.len() >= 4096 {
            return Err(Limit);
        }
        pos += 1;
        let n = (header & 15) as usize;
        let d = (header >> 4) as usize;
        if !(1..=8).contains(&n) || !(1..=8).contains(&d) {
            return Err(Unsupported);
        }
        let count = le(b.get(pos..pos + n).ok_or(Bad)?);
        pos += n;
        let delta = le(b.get(pos..pos + d).ok_or(Bad)?);
        let shift = 64 - 8 * d;
        lcn += (((delta << shift) as i64) >> shift) as i128;
        pos += d;
        let off = u64::try_from(lcn)
            .map_err(|_| Bad)?
            .checked_mul(cluster)
            .ok_or(Bad)?;
        let len = count.checked_mul(cluster).filter(|x| *x != 0).ok_or(Bad)?;
        if off.checked_add(len).ok_or(Bad)? > size {
            return Err(Bad);
        }
        out.push(Run { off, len })
    }
    Ok(out)
}
