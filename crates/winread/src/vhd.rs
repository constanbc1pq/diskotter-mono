//! Only built for the dedicated Windows unit test. A regular build cannot
//! opt into VHD access or skip the native permission prompt.
use super::*;
use diskotter_source::{ReadError, Source};
use std::os::windows::fs::FileExt;
struct Scratch(std::fs::File, Disk);
impl Source for Scratch {
    fn len(&self) -> u64 {
        self.1.bytes
    }
    fn read(&self, pos: u64, n: usize) -> diskotter_source::Result<Vec<u8>> {
        let (off, len, skip) = self.1.aligned(pos, n).map_err(|_| ReadError::Bounds)?;
        let mut buf = vec![0; len + 4096];
        let pad = buf.as_ptr().align_offset(4096);
        let block = &mut buf[pad..pad + len];
        if self.0.seek_read(block, off)? != len {
            return Err(ReadError::InvalidSource);
        }
        Ok(block[skip..skip + n].to_vec())
    }
}
#[test]
#[ignore = "only the ephemeral read-only CI volume"]
fn scratch_vhd() {
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").unwrap(),
        "github-hosted"
    );
    let mut rows = inventory().expect("query Windows inventory");
    assert_eq!(rows.len(), 1, "expected exactly one scratch device");
    let d = rows.pop().unwrap();
    let p = &d.partitions[0];
    assert_eq!(d.bus, "File Backed Virtual");
    assert!(d.bytes <= 130 << 20);
    assert_eq!(p.guid, std::env::var("DISKOTTER_TEST_VOLUME_ID").unwrap());
    let chosen = std::path::PathBuf::from(format!(r"{}:\Photos", p.letter));
    let (_, relative, reference) = folder(&chosen).expect("directory file reference");
    assert_eq!(disk_number(&chosen), Ok(d.number));
    let src = Scratch(
        platform::device(&d).expect("read-only PhysicalDrive"),
        d.clone(),
    );
    let v = diskotter_ntfs::recovery::Partition::open(&src, p.start, p.bytes).expect("volume boot");
    let selected = v
        .folders()
        .expect("MFT")
        .into_iter()
        .find(|f| f.identifies(&relative, reference))
        .expect("directory binding");
    for (recursive, count) in [(false, 1), (true, 2)] {
        let found = v.deleted_in(&selected, recursive).expect("deleted records");
        assert_eq!(found.candidates.len(), count);
        for item in found.candidates {
            let mut data = vec![];
            item.stream(&src, |b| {
                data.extend_from_slice(b);
                true
            })
            .unwrap();
            match item.path.as_deref() {
                Some("Photos/one.txt") => assert_eq!(data, b"first"),
                Some("Photos/Trips/two.txt") if recursive => assert_eq!(data, b"second"),
                _ => panic!("unexpected path"),
            }
        }
    }
    let all = v.deleted().unwrap();
    assert!(all.candidates.iter().any(|f| f.name == "outside.txt"));
}
