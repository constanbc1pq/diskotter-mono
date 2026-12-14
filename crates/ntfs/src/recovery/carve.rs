//! Anonymous extraction from free, contiguous clusters. No directory or
//! original-name attribution is made, even beside an older file table.
use super::*;

pub(super) fn jpeg_end(data: &[u8]) -> Option<usize> {
    if !data.starts_with(&[255, 216, 255]) {
        return None;
    }
    let mut pos = 2;
    let (mut frame, mut scan, mut entropy) = (false, false, false);
    while pos < data.len() {
        if entropy {
            pos += data[pos..].iter().position(|&b| b == 255)?;
        }
        if *data.get(pos)? != 255 {
            return None;
        }
        while *data.get(pos)? == 255 {
            pos += 1
        }
        let tag = data[pos];
        pos += 1;
        match tag {
            0 | 0xd0..=0xd7 if entropy => continue,
            0xd9 => return (frame && scan).then_some(pos),
            0xd8 | 0x00 | 0x01 | 0xd0..=0xd7 => return None,
            _ => {}
        }
        entropy = false;
        let len = u16::from_be_bytes(data.get(pos..pos + 2)?.try_into().ok()?) as usize;
        if len < 2 || pos + len > data.len() {
            return None;
        }
        if matches!(tag,0xc0..=0xc3|0xc5..=0xc7|0xc9..=0xcb|0xcd..=0xcf) {
            if len < 11 || data[pos + 3..pos + 5] == [0, 0] || data[pos + 5..pos + 7] == [0, 0] {
                return None;
            }
            frame = true;
        }
        if tag == 0xda {
            if len < 6 || !frame {
                return None;
            }
            scan = true;
            entropy = true;
        }
        pos += len
    }
    None
}
fn jpeg(v: Volume, start: u64, used: &Occupied, budget: &mut u64) -> Result<u64> {
    let mut buf = Vec::new();
    let max = (v.size - start).min(32 << 20).min(*budget);
    while (buf.len() as u64) < max {
        let off = start + buf.len() as u64;
        let n = (max - buf.len() as u64).min(256 << 10) as usize;
        let before = buf.len();
        buf.extend(v.read(off, n)?);
        *budget -= n as u64;
        if buf[before.saturating_sub(1)..]
            .windows(2)
            .any(|b| b == [255, 217])
        {
            if let Some(end) = jpeg_end(&buf) {
                if used.free(&Run {
                    off: start,
                    len: end as u64,
                }) {
                    return Ok(end as u64);
                }
                return Err(Bad);
            }
        }
    }
    Err(Bad)
}

fn video(v: Volume, start: u64, used: &Occupied) -> Result<u64> {
    let mut pos = start;
    let (mut moov, mut mdat) = (false, false);
    for i in 0..64 {
        if v.size - pos < 16 {
            break;
        }
        let h = v.read(pos, 16)?;
        let size = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        let len = if size == 1 {
            u64::from_be_bytes(h[8..16].try_into().unwrap())
        } else {
            size
        };
        match &h[4..8] {
            b"ftyp" if i == 0 => {}
            b"moov" if !moov => moov = true,
            b"mdat" => mdat = true,
            b"free" | b"wide" | b"skip" | b"uuid" => {}
            _ => break,
        }
        if len < (if size == 1 { 16 } else { 8 }) || len > v.size - pos {
            return Err(Bad);
        }
        pos += len;
        if moov && mdat {
            let total = pos - start;
            if total > MAX_HASH
                || !used.free(&Run {
                    off: start,
                    len: total,
                })
            {
                return Err(Bad);
            }
            let a = diskotter_inspect::inspect(total, |o, n| v.read(start + o, n).ok());
            return if a.report.checks.structure == diskotter_inspect::Status::StructureReadable {
                Ok(total)
            } else {
                Err(Bad)
            };
        }
    }
    Err(Bad)
}

pub(super) fn extract(
    v: Volume,
    used: &Occupied,
    hits: &[(u64, bool)],
    budget: &mut u64,
) -> Result<Layout> {
    let mut layout = Layout {
        excluded: vec![],
        volume_offset: v.start.to_string(),
        cluster_bytes: v.cluster,
        table_offset: "0".into(),
        candidates: vec![],
        withheld: 0,
        limited: hits.len() >= 4096 || v.size > 512 << 20,
    };
    let mut read_budget = 512u64 << 20;
    let mut after = 0;
    for &(start, photo) in hits {
        if start < after || !used.free(&Run { off: start, len: 1 }) {
            continue;
        }
        if read_budget == 0 || *budget == 0 {
            layout.limited = true;
            break;
        }
        let size = if photo {
            jpeg(v, start, used, &mut read_budget)
        } else {
            video(v, start, used)
        };
        let len = match size {
            Ok(n) if n <= *budget => n,
            Err(Source(e)) => return Err(Source(e)),
            _ => {
                layout.withheld += 1;
                continue;
            }
        };
        let mut hash = Sha256::new();
        visit(v, &[Run { off: start, len }], len, |b| hash.update(b))?;
        *budget -= len;
        after = start + len;
        let suffix = if photo { "jpg" } else { "mp4" };
        layout.candidates.push(Candidate {
            profile: None,
            samples: None,
            record_id: start,
            name: format!("anonymous-{start:012x}.{suffix}"),
            path: None,
            length: len.to_string(),
            sha256: format!("{:x}", hash.finalize()),
            origin: "anonymous_content",
            data: Content::Ranges(vec![Run {
                off: start + v.start,
                len,
            }]),
        })
    }
    Ok(layout)
}
