//! Only visit fixed levels of the ISO BMFF tree. Never request mdat payloads.
use crate::{Input, Report, Status, Track};
type Result<T> = std::result::Result<T, Failure>;
const MAX_FILE: u64 = 8 << 30;
const MAX_MOOV: u64 = 24 << 20;
const MAX_SAMPLES: usize = 500_000;
const MAX_BOXES: usize = 4096;
const MAX_READ: u64 = 64 << 20;
#[derive(Debug, Clone, Copy)]
enum Failure {
    Unknown,
    Invalid,
    NoIndex,
    Limit,
    Read,
    Offset,
    Profile,
    Fragmented,
    Tables,
}
use Failure::*;
impl Failure {
    fn apply(self, r: &mut Report) {
        use Status::*;
        let (s, code, why, next) = match self {
            Unknown => (
                Unsupported,
                "unknown_type",
                "No supported container header was identified.",
                "check_format",
            ),
            Invalid => (
                Suspicious,
                "invalid_box",
                "A declared field or box extends beyond its container.",
                "compare_copy",
            ),
            NoIndex => (
                Unchecked,
                "no_index",
                "No movie index was located in the inspected ranges.",
                "look_for_original",
            ),
            Limit => (
                Unchecked,
                "limit",
                "The input exceeds a structural analysis budget.",
                "check_smaller_copy",
            ),
            Read => (
                Unchecked,
                "read_failed",
                "The requested range could not be read completely.",
                "verify_source",
            ),
            Offset => (
                Suspicious,
                "sample_outside_media",
                "A sample points outside the media data.",
                "compare_copy",
            ),
            Profile => (
                Unsupported,
                "profile",
                "A track or sample layout is outside the supported AVC/AAC profile.",
                "check_codec",
            ),
            Fragmented => (
                Unsupported,
                "fragmented",
                "Fragmented movie layouts are outside this check.",
                "check_format",
            ),
            Tables => (
                Suspicious,
                "invalid_table",
                "Required sample tables are missing or inconsistent.",
                "compare_copy",
            ),
        };
        r.structure(s, code, why, next);
    }
}
#[derive(Debug)]
pub struct Analysis {
    pub report: Report,
    // Kept out of the public report. Used by the native oracle test.
    pub packets: Vec<(u32, u64, u32)>,
}
pub fn inspect(len: u64, mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Analysis {
    let mut r = Report::new(Input::VideoCopy, len);
    let mut ranges: Vec<(u64, u64)> = vec![];
    let mut total = 0u64;
    let mut get = |offset: u64, n: usize| {
        let end = offset
            .checked_add(n as u64)
            .filter(|&x| x <= len)
            .ok_or(Invalid)?;
        if n > 1 << 20 || total + n as u64 > MAX_READ {
            return Err(Limit);
        }
        let bytes = read(offset, n).filter(|v| v.len() == n).ok_or(Read)?;
        total += n as u64;
        match ranges.last_mut() {
            Some((_, e)) if *e == offset => *e = end,
            _ => ranges.push((offset, end)),
        }
        Ok(bytes)
    };
    let mut packets = vec![];
    match parse(len, &mut get, &mut r, &mut packets) {
        Ok(()) => r.structure(
            Status::StructureReadable,
            "index_checked",
            "The inspected sample offsets fit within media data. Playback was not tested.",
            "verify_playback",
        ),
        Err(e) => {
            e.apply(&mut r);
            packets.clear();
        }
    }
    r.coverage.bytes_read = total.to_string();
    r.coverage.ranges = ranges
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    Analysis { report: r, packets }
}
fn bytes<const N: usize>(b: &[u8], i: usize) -> Result<[u8; N]> {
    b.get(i..)
        .and_then(|d| d.first_chunk::<N>())
        .copied()
        .ok_or(Invalid)
}
fn u32be(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_be_bytes(bytes(b, i)?))
}
fn u64be(b: &[u8], i: usize) -> Result<u64> {
    Ok(u64::from_be_bytes(bytes(b, i)?))
}
fn span(b: &[u8], remain: u64) -> Result<(u64, u64)> {
    let (size, h) = match u32be(b, 0)? {
        0 => (remain, 8),
        1 => (u64be(b, 8)?, 16),
        n => (n as u64, 8),
    };
    if size < h || size > remain {
        return Err(Invalid);
    }
    Ok((size, h))
}
fn parse(
    len: u64,
    get: &mut impl FnMut(u64, usize) -> Result<Vec<u8>>,
    r: &mut Report,
    packets: &mut Vec<(u32, u64, u32)>,
) -> Result<()> {
    if len > MAX_FILE {
        return Err(Limit);
    }
    if len < 8 {
        return Err(Unknown);
    }
    let mut pos = 0u64;
    let mut movie = None;
    let mut media = vec![];
    let mut budget = MAX_BOXES;
    while pos < len {
        budget = budget.checked_sub(1).ok_or(Limit)?;
        let mut header = get(pos, 8)?;
        let typ = bytes::<4>(&header, 4)?;
        if pos == 0
            && !matches!(
                &typ,
                b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip" | b"moof"
            )
        {
            return Err(Unknown);
        }
        if u32be(&header, 0)? == 1 {
            header.extend(get(pos + 8, 8)?)
        }
        let (size, h) = span(&header, len - pos)?;
        let body = pos + h;
        let end = pos + size;
        match &typ {
            b"ftyp" => {
                if size < h + 8 {
                    return Err(Invalid);
                }
                r.container = Some(if get(body, 4)? == b"qt  " {
                    "MOV"
                } else {
                    "MP4 / ISO BMFF"
                });
            }
            b"moof" => return Err(Fragmented),
            b"moov" => {
                if size - h > MAX_MOOV {
                    return Err(Limit);
                }
                if movie.replace((body, end)).is_some() {
                    return Err(Tables);
                }
            }
            b"mdat" => media.push((body, end)),
            _ => {}
        }
        pos = end;
    }
    let (mut off, end) = movie.ok_or(NoIndex)?;
    let mut buf = Vec::with_capacity((end - off) as usize);
    while off < end {
        let n = (end - off).min(1 << 20) as usize;
        buf.extend(get(off, n)?);
        off += n as u64;
    }
    let moov = atoms(&buf, &mut budget)?;
    if moov.iter().any(|x| &x.0 == b"mvex") {
        return Err(Fragmented);
    }
    for (_, trak) in moov.iter().filter(|x| &x.0 == b"trak") {
        let idx = r.tracks.len();
        if idx >= 16 {
            return Err(Limit);
        }
        let track = parse_track(trak, &media, packets, idx as u32, &mut budget)?;
        r.tracks.push(track);
    }
    if r.tracks.is_empty() {
        return Err(Tables);
    }
    if !r.tracks.iter().any(|t| t.kind == "video") {
        return Err(Profile);
    }
    // Each sample must refer to a distinct extent.
    packets.sort_unstable_by_key(|s| s.1);
    if packets
        .windows(2)
        .any(|pair| pair[0].1 + pair[0].2 as u64 > pair[1].1)
    {
        return Err(Tables);
    }
    Ok(())
}
type Atom<'a> = ([u8; 4], &'a [u8]);
fn atoms<'a>(mut b: &'a [u8], budget: &mut usize) -> Result<Vec<Atom<'a>>> {
    let mut children = vec![];
    while !b.is_empty() {
        *budget = budget.checked_sub(1).ok_or(Limit)?;
        let (size, h) = span(b, b.len() as u64)?;
        children.push((bytes(b, 4)?, &b[h as usize..size as usize]));
        b = &b[size as usize..];
    }
    Ok(children)
}
fn one<'a>(v: &[Atom<'a>], kind: &[u8; 4]) -> Result<&'a [u8]> {
    let mut all = v.iter().filter(|(k, _)| k == kind);
    let data = all.next().ok_or(Tables)?.1;
    if all.next().is_some() {
        return Err(Tables);
    }
    Ok(data)
}
fn count(b: &[u8], width: usize, base: usize) -> Result<usize> {
    let n = u32be(b, base - 4)? as usize;
    if n > MAX_SAMPLES {
        return Err(Limit);
    }
    if n == 0 || b.len() != base + n * width {
        return Err(Tables);
    }
    Ok(n)
}
fn parse_track(
    trak: &[u8],
    media: &[(u64, u64)],
    out: &mut Vec<(u32, u64, u32)>,
    idx: u32,
    budget: &mut usize,
) -> Result<Track> {
    let children = atoms(trak, budget)?;
    let mdia = atoms(one(&children, b"mdia")?, budget)?;
    let header = one(&mdia, b"mdhd")?;
    let (scale, duration) = match header.first() {
        Some(0) => (u32be(header, 12)?, u32be(header, 16)? as u64),
        Some(1) => (u32be(header, 20)?, u64be(header, 24)?),
        _ => return Err(Tables),
    };
    if scale == 0 {
        return Err(Tables);
    }
    let kind = match &bytes::<4>(one(&mdia, b"hdlr")?, 8)? {
        b"vide" => "video",
        b"soun" => "audio",
        _ => return Err(Profile),
    };
    let minf = atoms(one(&mdia, b"minf")?, budget)?;
    let tables = atoms(one(&minf, b"stbl")?, budget)?;
    let desc = one(&tables, b"stsd")?;
    if u32be(desc, 4)? != 1 {
        return Err(Profile);
    }
    let entries = atoms(&desc[8..], budget)?;
    if entries.len() != 1 {
        return Err(Tables);
    }
    let (codec, dimensions) = match (&entries[0].0, kind) {
        (b"avc1" | b"avc3", "video") => {
            let w = u16::from_be_bytes(bytes(entries[0].1, 24)?);
            let h = u16::from_be_bytes(bytes(entries[0].1, 26)?);
            if w == 0 || h == 0 {
                return Err(Tables);
            }
            ("H.264", Some((w, h)))
        }
        (b"mp4a", "audio") => ("mp4a", None),
        _ => return Err(Profile),
    };
    let sizes = one(&tables, b"stsz")?;
    let fixed = u32be(sizes, 4)?;
    let samples = count(sizes, if fixed == 0 { 4 } else { 0 }, 12)?;
    if samples + out.len() > MAX_SAMPLES {
        return Err(Limit);
    }
    let stts = one(&tables, b"stts")?;
    let n = count(stts, 8, 8)?;
    let mut timed = 0u64;
    for i in 0..n {
        timed += u32be(stts, 8 + 8 * i)? as u64
    }
    if timed != samples as u64 {
        return Err(Tables);
    }
    let stsc = one(&tables, b"stsc")?;
    let mappings = count(stsc, 12, 8)?;
    let wide = tables.iter().any(|x| &x.0 == b"co64");
    if wide && tables.iter().any(|x| &x.0 == b"stco") {
        return Err(Tables);
    }
    let offsets = one(&tables, if wide { b"co64" } else { b"stco" })?;
    let chunks = count(offsets, if wide { 8 } else { 4 }, 8)?;
    let mut sample = 0;
    for i in 0..mappings {
        let p = 8 + 12 * i;
        let first = u32be(stsc, p)? as usize;
        let next = if i + 1 < mappings {
            u32be(stsc, p + 12)? as usize
        } else {
            chunks + 1
        };
        let per = u32be(stsc, p + 4)? as usize;
        if (i == 0 && first != 1)
            || first == 0
            || first >= next
            || next > chunks + 1
            || per == 0
            || per > samples
            || u32be(stsc, p + 8)? != 1
        {
            return Err(Tables);
        }
        for chunk in first - 1..next - 1 {
            let mut pos = if wide {
                u64be(offsets, 8 + 8 * chunk)?
            } else {
                u32be(offsets, 8 + 4 * chunk)? as u64
            };
            let m = media.partition_point(|&(_, end)| end <= pos);
            let &(start, end) = media.get(m).ok_or(Offset)?;
            if pos < start {
                return Err(Offset);
            }
            if sample + per > samples {
                return Err(Tables);
            }
            for _ in 0..per {
                let size = if fixed == 0 {
                    u32be(sizes, 12 + 4 * sample)?
                } else {
                    fixed
                };
                let last = pos
                    .checked_add(size as u64)
                    .filter(|&x| x <= end && size > 0)
                    .ok_or(Offset)?;
                out.push((idx, pos, size));
                pos = last;
                sample += 1;
            }
        }
    }
    if sample != samples {
        return Err(Tables);
    }
    Ok(Track {
        kind,
        codec,
        samples: samples as u32,
        dimensions,
        duration_ms: ((duration as u128) * 1000 / scale as u128).to_string(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn check(b: &[u8]) -> Analysis {
        inspect(b.len() as u64, |p, n| {
            Some(b[p as usize..p as usize + n].into())
        })
    }
    #[test]
    fn missing_index_is_inconclusive() {
        for b in [
            b"\0\0\0\0mdat".as_slice(),
            b"\0\0\0\x01mdat\0\0\0\0\0\0\0\x10",
        ] {
            let r = check(b).report;
            assert_eq!(r.checks.structure, Status::Unchecked);
            assert_eq!(r.findings[0].code, "no_index");
        }
        assert_eq!(
            check(b"\0\0\0\x01moov").report.checks.structure,
            Status::Suspicious
        );
        assert_eq!(
            inspect(100, |_, _| None).report.findings[0].code,
            "read_failed"
        );
        assert_eq!(
            inspect(MAX_FILE + 1, |_, _| panic!()).report.findings[0].code,
            "limit"
        );
    }
    #[test]
    fn malformed_headers_terminate() {
        for size in [0u32, 1, 2, 7, 8, 15, 16, 17, 32, 1 << 30, u32::MAX] {
            for len in 0..100 {
                let mut b = [0xff; 100];
                b[..4].copy_from_slice(&size.to_be_bytes());
                b[4..8].copy_from_slice(b"moov");
                check(&b[..len]);
            }
        }
    }
}
