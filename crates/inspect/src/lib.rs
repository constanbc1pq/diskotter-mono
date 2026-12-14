//! Shared report contract. The report never holds names, paths or payload bytes.
#![forbid(unsafe_code)]
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Unchecked,
    Suspicious,
    PartiallyUsable,
    Unsupported,
    StructureReadable,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    VideoCopy,
    CardImage,
    NtfsDeleted,
    NtfsFormatted,
}
#[derive(Serialize, Debug)]
pub struct Checks {
    pub structure: Status,
    pub provenance: Status,
    pub decode: Status,
    pub export: Status,
}
#[derive(Serialize, Debug, Default)]
pub struct Coverage {
    pub length: String,
    pub bytes_read: String,
    pub ranges: Vec<(String, String)>,
}
#[derive(Serialize, Debug)]
pub struct Track {
    pub kind: &'static str,
    pub codec: &'static str,
    pub samples: u32,
    pub duration_ms: String,
    pub dimensions: Option<(u16, u16)>,
}
#[derive(Serialize, Debug)]
pub struct Finding {
    pub code: &'static str,
    pub reason: &'static str,
}
#[derive(Serialize, Debug)]
pub struct Report {
    pub schema_version: u32,
    pub engine_version: &'static str,
    pub input_kind: Input,
    pub checks: Checks,
    pub findings: Vec<Finding>,
    pub coverage: Coverage,
    pub limitations: Vec<&'static str>,
    pub next_action: &'static str,
    pub tracks: Vec<Track>,
    pub container: Option<&'static str>,
}
impl Report {
    pub fn new(kind: Input, len: u64) -> Self {
        use Status::Unchecked;
        Self {
            schema_version: 1,
            engine_version: env!("CARGO_PKG_VERSION"),
            input_kind: kind,
            checks: Checks {
                structure: Unchecked,
                provenance: Unchecked,
                decode: Unchecked,
                export: Unchecked,
            },
            findings: vec![],
            coverage: Coverage {
                length: len.to_string(),
                bytes_read: "0".into(),
                ranges: vec![],
            },
            limitations: vec![
                "provenance_unchecked",
                "decode_unchecked",
                "export_unchecked",
            ],
            next_action: match kind {
                Input::VideoCopy => "inspect_copy",
                Input::CardImage => "survey_image",
                Input::NtfsDeleted => "preserve_deleted_volume",
                Input::NtfsFormatted => "preserve_prior_layout",
            },
            tracks: vec![],
            container: None,
        }
    }
    pub fn structure(
        &mut self,
        status: Status,
        code: &'static str,
        reason: &'static str,
        next: &'static str,
    ) {
        self.checks.structure = status;
        self.findings.push(Finding { code, reason });
        self.next_action = next;
    }
}
#[test]
fn triage_and_independent_outcomes() {
    use Input::*;
    for (input, route) in [
        (VideoCopy, "inspect_copy"),
        (CardImage, "survey_image"),
        (NtfsDeleted, "preserve_deleted_volume"),
        (NtfsFormatted, "preserve_prior_layout"),
    ] {
        let mut r = Report::new(input, u64::MAX);
        assert_eq!(r.next_action, route);
        for state in [
            Status::Unchecked,
            Status::Suspicious,
            Status::PartiallyUsable,
            Status::Unsupported,
        ] {
            r.structure(state, "test", "example only", "review");
            let j = serde_json::to_value(&r).unwrap();
            assert_eq!(j["coverage"]["length"], u64::MAX.to_string());
            assert_eq!(
                j["checks"]["structure"],
                serde_json::to_value(state).unwrap()
            );
            for key in ["decode", "provenance", "export"] {
                assert_eq!(j["checks"][key], "unchecked")
            }
        }
    }
}

mod mp4;
pub use mp4::{inspect, Analysis};
#[cfg(not(target_arch = "wasm32"))]
pub mod decode;
pub mod fragments;
pub mod remux;
