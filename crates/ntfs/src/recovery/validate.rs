//! Bounded local format checks. No archive extraction, scripting or external
//! relationships are evaluated. Even a positive check cannot prove origin.
use super::*;
use std::io::{Cursor, Read};
const LIMIT: u64 = 32 << 20;

#[derive(Serialize)]
pub struct Evidence {
    pub format: &'static str,
    pub result: &'static str,
    pub thumbnail: bool,
    pub dimensions: Option<(u16, u16)>,
    pub tracks: Vec<diskotter_inspect::Track>,
}
impl Evidence {
    fn new(format: &'static str, result: &'static str) -> Self {
        Self {
            format,
            result,
            thumbnail: false,
            dimensions: None,
            tracks: vec![],
        }
    }
}
fn xml(bytes: &[u8], root: &[u8], child: &[u8]) -> Option<Vec<String>> {
    use quick_xml::{events::Event, Reader};
    let mut reader = Reader::from_reader(bytes);
    let mut depth = 0u32;
    let mut seen = false;
    let mut found = false;
    let mut references = vec![];
    loop {
        let event = reader.read_event().ok()?;
        if matches!(&event, Event::End(_)) {
            depth = depth.checked_sub(1)?
        }
        match &event {
            Event::DocType(_) => return None,
            Event::Start(node) | Event::Empty(node) => {
                if depth == 0 {
                    if seen || node.local_name().as_ref() != root {
                        return None;
                    }
                    seen = true;
                }
                if node.local_name().as_ref() == child {
                    found = true;
                    for a in node.attributes() {
                        let a = a.ok()?;
                        if matches!(a.key.as_ref(), b"Target" | b"PartName" | b"r:id") {
                            if references.len() >= 8192 {
                                return None;
                            }
                            references.push(std::str::from_utf8(&a.value).ok()?.to_owned());
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        if matches!(&event, Event::Start(_)) {
            depth += 1
        }
        if depth > 128 {
            return None;
        }
    }
    (seen && found && depth == 0).then_some(references)
}
fn package(bytes: &[u8]) -> Option<&'static str> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    if zip.len() > 2048 {
        return None;
    }
    let mut entries = BTreeMap::new();
    let mut budget = 64u64 << 20;
    for i in 0..zip.len() {
        let file = zip.by_index(i).ok()?;
        let name = file.name().to_owned();
        if file.enclosed_name().is_none()
            || name.contains(['\\', ':'])
            || file.is_symlink()
            || file.encrypted()
            || entries.contains_key(&name)
        {
            return None;
        }
        if file.is_dir() {
            continue;
        }
        let size = file.size();
        if size > 16 << 20 {
            return None;
        }
        budget = budget.checked_sub(size)?;
        let mut data = Vec::new();
        file.take(size + 1).read_to_end(&mut data).ok()?;
        if data.len() as u64 != size {
            return None;
        }
        entries.insert(name, data);
    }
    let types = xml(entries.get("[Content_Types].xml")?, b"Types", b"Override")?;
    let rels = xml(
        entries.get("_rels/.rels")?,
        b"Relationships",
        b"Relationship",
    )?;
    let main = |p: &str| {
        types.iter().any(|v| v.trim_start_matches('/') == p)
            && rels.iter().any(|v| v.trim_start_matches('/') == p)
    };
    if main("word/document.xml") {
        xml(entries.get("word/document.xml")?, b"document", b"body")?;
        return Some("DOCX");
    }
    if main("xl/workbook.xml") {
        let sheets = xml(entries.get("xl/workbook.xml")?, b"workbook", b"sheet")?;
        let targets = xml(
            entries.get("xl/_rels/workbook.xml.rels")?,
            b"Relationships",
            b"Relationship",
        )?;
        let mut count = 0;
        for target in targets {
            let p = target.trim_start_matches('/').trim_start_matches("xl/");
            if p.starts_with("worksheets/") {
                xml(entries.get(&format!("xl/{p}"))?, b"worksheet", b"sheetData")?;
                count += 1;
            }
        }
        if count > 0 && sheets.len() == count {
            return Some("XLSX");
        }
    }
    None
}
fn verify(len: u64, mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>) -> Evidence {
    let Some(header) = read(0, len.min(16) as usize) else {
        return Evidence::new("unknown", "unreadable");
    };
    if header.get(4..8) == Some(b"ftyp") {
        let v = diskotter_inspect::inspect(len, read);
        let mut out = Evidence::new(
            "MP4 / MOV",
            if v.report.checks.structure == diskotter_inspect::Status::StructureReadable {
                "index_checked"
            } else {
                "unverified"
            },
        );
        out.tracks = v.report.tracks;
        return out;
    }
    let jpeg = header.starts_with(&[255, 216, 255]);
    if !jpeg && !header.starts_with(b"PK\x03\x04") {
        return Evidence::new("unknown", "unchecked");
    }
    if len > LIMIT {
        return Evidence::new("unknown", "limit");
    }
    let mut bytes = Vec::with_capacity(len as usize);
    while bytes.len() < (len as usize) {
        let n = MAX_WINDOW.min(len as usize - bytes.len());
        let Some(data) = read(bytes.len() as u64, n).filter(|d| d.len() == n) else {
            return Evidence::new("unknown", "unreadable");
        };
        bytes.extend_from_slice(&data);
    }
    if jpeg {
        let mut evidence = Evidence::new("JPEG", "unverified");
        evidence.thumbnail = bytes[2..].windows(3).any(|b| b == [255, 216, 255]);
        if carve::jpeg_end(&bytes) == Some(bytes.len()) {
            let mut decoder = jpeg_decoder::Decoder::new(&bytes[..]);
            decoder.set_max_decoding_buffer_size(64 << 20);
            if decoder.read_info().is_ok() {
                if let Some(i) = decoder.info() {
                    evidence.dimensions = Some((i.width, i.height));
                    if u64::from(i.width) * u64::from(i.height) <= 16_000_000
                        && decoder.decode().is_ok()
                    {
                        evidence.result = "image_decoded"
                    }
                }
            }
        }
        return evidence;
    }
    if let Some(format) = package(&bytes) {
        Evidence::new(format, "required_parts_checked")
    } else {
        Evidence::new("ZIP / Office", "unverified")
    }
}
pub fn inspect_file(src: &dyn Source) -> Evidence {
    verify(src.len(), |o, n| src.read(o, n).ok())
}
impl Candidate {
    pub fn validate(&self, src: &dyn Source) -> Evidence {
        verify(self.length.parse().unwrap_or(0), |mut off, n| {
            match &self.data {
                Content::Local(data) => Some(data.get(off as usize..off as usize + n)?.to_vec()),
                Content::Ranges(runs) => {
                    let mut data = Vec::with_capacity(n);
                    for r in runs {
                        if off >= r.len {
                            off -= r.len;
                            continue;
                        }
                        let len = (n - data.len()).min((r.len - off) as usize);
                        data.extend(src.read(r.off + off, len).ok()?);
                        if data.len() == n {
                            break;
                        }
                        off = 0;
                    }
                    (data.len() == n).then_some(data)
                }
            }
        })
    }
}
