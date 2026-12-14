//! Only built for the dedicated Windows unit test. A regular build cannot
//! opt into VHD access or skip the native permission prompt.
use super::*;
use diskotter_source::Source;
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
    let src = Reader::open(d.clone()).expect("scoped command channel");
    assert!(src.read(0, 512).is_err());
    assert_eq!(
        src.read(p.start + 1, 1).unwrap(),
        src.read(p.start, 512).unwrap()[1..2]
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
