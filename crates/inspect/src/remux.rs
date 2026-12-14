//! Small non-fragmented MP4 only. Relocate a terminal movie index without
//! changing a sample, its ordering, or timing. Reject unfamiliar layouts.
use super::{inspect, Status};
use std::ops::Range;
fn word(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}
fn boxes(b: &[u8]) -> Option<Vec<([u8; 4], Range<usize>)>> {
    let mut items = vec![];
    let mut i = 0;
    while i < b.len() {
        let n = word(b, i)?;
        if n < 8 || n > b.len() - i || items.len() >= 4096 {
            return None;
        }
        items.push((b[i + 4..i + 8].try_into().ok()?, i..i + n));
        i += n;
    }
    Some(items)
}
fn offsets(b: &mut [u8], level: usize, delta: usize) -> Option<usize> {
    let mut count = 0;
    for (tag, r) in boxes(b)? {
        let body = &mut b[r.start + 8..r.end];
        if level == 4 && matches!(&tag, b"stco" | b"co64") {
            let n = word(body, 4)?;
            let width = if tag == *b"co64" { 8 } else { 4 };
            if word(body, 0)? != 0 || n > 1_000_000 || body.len() != 8 + n * width {
                return None;
            }
            for item in body[8..].chunks_exact_mut(width) {
                if width == 4 {
                    let old = word(item, 0)?;
                    item.copy_from_slice(
                        &u32::try_from(old.checked_add(delta)?).ok()?.to_be_bytes(),
                    )
                } else {
                    let old = u64::from_be_bytes(item[..].try_into().ok()?);
                    item.copy_from_slice(&old.checked_add(delta as u64)?.to_be_bytes())
                }
            }
            count += 1;
        } else if level < 4 && &tag == [b"trak", b"mdia", b"minf", b"stbl"][level] {
            count += offsets(body, level + 1, delta)?;
        } else if matches!(
            &tag,
            b"saio" | b"senc" | b"cmov" | b"mvex" | b"iloc" | b"uuid"
        ) {
            return None;
        }
    }
    Some(count)
}
fn analyze(data: &[u8]) -> super::Analysis {
    inspect(data.len() as u64, |o, n| {
        Some(data.get(o as usize..o as usize + n)?.to_vec())
    })
}
pub fn fast_start(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > 32 << 20 {
        return None;
    }
    let original = analyze(data);
    if original.report.checks.structure != Status::StructureReadable
        || original.report.container != Some("MP4 / ISO BMFF")
    {
        return None;
    }
    let all = boxes(data)?;
    let (tag, movie) = all.last()?;
    if tag != b"moov"
        || all.first()?.0 != *b"ftyp"
        || all.iter().filter(|(t, _)| t == b"mdat").count() != 1
        || all[1..all.len() - 1]
            .iter()
            .any(|(t, _)| !matches!(t, b"mdat" | b"free" | b"wide" | b"skip"))
    {
        return None;
    }
    let insert = all[0].1.end;
    let mut output = Vec::with_capacity(data.len());
    output.extend_from_slice(&data[..insert]);
    output.extend_from_slice(&data[movie.clone()]);
    if offsets(&mut output[insert + 8..], 0, movie.len())? != original.report.tracks.len() {
        return None;
    }
    output.extend_from_slice(&data[insert..movie.start]);
    let after = analyze(&output);
    if after.report.checks.structure != Status::StructureReadable
        || after.packets.len() != original.packets.len()
    {
        return None;
    }
    for ((track, old, n), (t, new, len)) in original.packets.into_iter().zip(after.packets) {
        let (a, b) = (old as usize, new as usize);
        if t != track
            || len != n
            || b != a + movie.len()
            || data.get(a..a + n as usize)? != output.get(b..b + n as usize)?
        {
            return None;
        }
    }
    Some(output)
}
