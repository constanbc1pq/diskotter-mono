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
    pub detail: Option<&'static str>,
    pub dimensions: Option<(u16, u16)>,
    pub tracks: Vec<diskotter_inspect::Track>,
}
impl Evidence {
    fn new(format: &'static str, result: &'static str) -> Self {
        Self {
            format,
            result,
            thumbnail: false,
            detail: None,
            dimensions: None,
            tracks: vec![],
        }
    }
}
type Attributes = BTreeMap<String, String>;
fn xml(bytes: &[u8], root: &[u8], child: &[u8]) -> Option<Vec<Attributes>> {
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
            Event::Text(v) if depth == 0 && !v.as_ref().iter().all(u8::is_ascii_whitespace) => {
                return None
            }
            Event::CData(_) if depth == 0 => return None,
            Event::Start(node) | Event::Empty(node) => {
                if depth == 0 {
                    if seen || node.local_name().as_ref() != root {
                        return None;
                    }
                    seen = true;
                }
                if node.local_name().as_ref() == child {
                    found = true;
                    if references.len() >= 8192 || depth == 0 {
                        return None;
                    }
                    let mut attrs = Attributes::new();
                    for a in node.attributes() {
                        let a = a.ok()?;
                        let key = std::str::from_utf8(a.key.as_ref()).ok()?;
                        if matches!(
                            key,
                            "Target"
                                | "PartName"
                                | "r:id"
                                | "Type"
                                | "Id"
                                | "ContentType"
                                | "TargetMode"
                        ) {
                            if a.value.len() > 4096 {
                                return None;
                            }
                            let v = std::str::from_utf8(&a.value).ok()?;
                            if attrs.insert(key.to_owned(), v.to_owned()).is_some() {
                                return None;
                            }
                        }
                    }
                    references.push(attrs);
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
fn package(bytes: &[u8], detail: &mut Option<&'static str>) -> Option<&'static str> {
    *detail = Some("invalid_or_unsupported_archive");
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
            || name.split('/').any(|v| matches!(v, "." | ".."))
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
    *detail = Some("content_types_missing_or_invalid");
    let types = xml(entries.get("[Content_Types].xml")?, b"Types", b"Override")?;
    *detail = Some("root_relationship_missing_or_invalid");
    let rels = xml(
        entries.get("_rels/.rels")?,
        b"Relationships",
        b"Relationship",
    )?;
    let is_rel = |r: &Attributes, kind: &str| {
        r.get("Type").is_some_and(|s| {
            s.strip_prefix("http://schemas.openxmlformats.org/officeDocument/2006/relationships/")
                == Some(kind)
                || s.strip_prefix("http://purl.oclc.org/ooxml/officeDocument/relationships/")
                    == Some(kind)
        })
    };
    let mut roots = rels.iter().filter(|r| is_rel(r, "officeDocument"));
    let root = roots.next()?;
    if roots.next().is_some() || root.contains_key("TargetMode") {
        return None;
    }
    let path = root.get("Target")?.trim_start_matches('/');
    let content_type = |path: &str, kind: &str| {
        let mut matching = types.iter().filter(|v| {
            v.get("PartName")
                .is_some_and(|p| p.strip_prefix('/') == Some(path))
        });
        let ok = matching
            .next()
            .and_then(|r| r.get("ContentType"))
            .is_some_and(|s| {
                s.strip_prefix("application/vnd.openxmlformats-officedocument.") == Some(kind)
            });
        ok && matching.next().is_none()
    };
    *detail = Some("unknown_root_or_mismatched_content_type");
    if path == "word/document.xml" && content_type(path, "wordprocessingml.document.main+xml") {
        *detail = Some("document_body_missing_or_invalid");
        let doc = entries.get(path)?;
        let body = xml(doc, b"document", b"body")?;
        if body.len() != 1 {
            return None;
        }
        *detail = Some("document_relationship_invalid");
        let mut embedded = std::collections::BTreeSet::new();
        let mut reader = quick_xml::Reader::from_reader(doc.as_slice());
        loop {
            use quick_xml::events::Event;
            match reader.read_event().ok()? {
                Event::Start(e) | Event::Empty(e) => {
                    for a in e.attributes() {
                        let a = a.ok()?;
                        if matches!(a.key.as_ref(), b"r:embed" | b"r:link") {
                            embedded.insert(a.unescape_value().ok()?.into_owned());
                        }
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        if let Some(refs) = entries.get("word/_rels/document.xml.rels") {
            let mut seen = std::collections::BTreeSet::new();
            for r in xml(refs, b"Relationships", b"Relationship")? {
                let id = r.get("Id")?;
                if !seen.insert(id.clone()) {
                    return None;
                }
                if !is_rel(&r, "image") {
                    continue;
                }
                if r.contains_key("TargetMode") {
                    return None;
                }
                embedded.remove(id);
                *detail = Some("linked_image_missing_or_empty");
                let target = r.get("Target")?;
                let name = if target.starts_with('/') {
                    target[1..].to_owned()
                } else {
                    format!("word/{target}")
                };
                if entries.get(&name)?.is_empty() {
                    return None;
                }
            }
        }
        if !embedded.is_empty() {
            *detail = Some("missing_image_relationship");
            return None;
        }
        return Some("DOCX");
    }
    if path == "xl/workbook.xml" && content_type(path, "spreadsheetml.sheet.main+xml") {
        *detail = Some("workbook_or_relationship_invalid");
        let sheets = xml(entries.get(path)?, b"workbook", b"sheet")?;
        let targets = xml(
            entries.get("xl/_rels/workbook.xml.rels")?,
            b"Relationships",
            b"Relationship",
        )?;
        let mut ids = BTreeMap::new();
        let mut visited = std::collections::BTreeSet::new();
        for r in &targets {
            if ids.insert(r.get("Id")?, r).is_some() {
                return None;
            }
        }
        *detail = Some("worksheet_or_reference_missing_or_invalid");
        for sheet in sheets {
            let r = ids.remove(sheet.get("r:id")?)?;
            if !is_rel(r, "worksheet") || r.contains_key("TargetMode") {
                return None;
            }
            let refname = r.get("Target")?;
            let name = if refname.starts_with('/') {
                refname[1..].to_owned()
            } else {
                format!("xl/{refname}")
            };
            if !name.starts_with("xl/worksheets/")
                || !content_type(&name, "spreadsheetml.worksheet+xml")
                || !visited.insert(name.clone())
            {
                return None;
            }
            xml(entries.get(&name)?, b"worksheet", b"sheetData")?;
        }
        if ids.values().any(|v| is_rel(v, "worksheet")) {
            return None;
        }
        return Some("XLSX");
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
        if evidence.result != "image_decoded" {
            evidence.detail = Some("jpeg_incomplete_or_decode_limit")
        }
        return evidence;
    }
    let mut detail = None;
    if let Some(format) = package(&bytes, &mut detail) {
        Evidence::new(format, "required_parts_checked")
    } else {
        let mut out = Evidence::new("ZIP / Office", "unverified");
        out.detail = detail;
        out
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
