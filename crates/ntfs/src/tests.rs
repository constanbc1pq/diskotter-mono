use super::*;
use diskotter_source::Memory;
#[test]
fn fixup_rejects_torn_sectors() {
    let mut b = [0u8; 1024];
    b[..4].copy_from_slice(b"FILE");
    b[4] = 48;
    b[6] = 3;
    b[20] = 56;
    b[48..54].copy_from_slice(&[3, 4, 10, 11, 12, 13]);
    b[510..512].copy_from_slice(&[3, 4]);
    let mut short = b;
    assert!(fix(&mut short, 512).is_err());
    b[1022..].copy_from_slice(&[3, 4]);
    fix(&mut b, 512).unwrap();
    assert_eq!(b[510..512], [10, 11]);
    assert_eq!(b[1022..], [12, 13]);
}
#[test]
fn signed_runs_and_bounds() {
    let map = runs(&[0x11, 1, 7, 0x11, 2, 0xfc, 0], 4096, 8 * 4096).unwrap();
    assert_eq!(map[1].off, 3 * 4096);
    for b in [
        &[0x11, 1, 8, 0][..],
        &[1, 1, 0],
        &[0x11, 0, 1, 0],
        &[0x11, 2, 0xff, 0],
        &[0x81, 1, 1],
    ] {
        assert!(runs(b, 4096, 8 * 4096).is_err());
    }
}
#[test]
fn links_must_reference_the_right_base_and_sequence() {
    let mut blob = [0u8; 64];
    for (i, slot) in blob.chunks_mut(32).enumerate() {
        slot[0] = 128;
        slot[4] = 32;
        slot[8] = i as u8;
        slot[16] = 41 + i as u8;
        slot[22] = 1;
        slot[24] = 2;
    }
    let mut table = Records::new();
    let record = |i: u64| Record {
        seq: 1,
        base: if i == 0 { 0 } else { (1 << 48) + 41 },
        parts: vec![Part {
            ident: 2,
            data: Data::External {
                first: i,
                last: i,
                logical: 8192,
                map: vec![],
            },
        }],
        ..Record::default()
    };
    let mut r = record(0);
    r.links = parse_list(&blob).unwrap();
    table.insert(41, r);
    table.insert(42, record(1));
    assert_eq!(parts(&table, 41, &table[&41]).unwrap().len(), 2);
    table.get_mut(&42).unwrap().base += 1;
    assert!(parts(&table, 41, &table[&41]).is_err());
    table.get_mut(&42).unwrap().base -= 1;
    table.get_mut(&42).unwrap().seq += 1;
    assert!(parts(&table, 41, &table[&41]).is_err());
    blob[4] = 0;
    assert!(parse_list(&blob).is_err());
}
#[test]
fn stale_and_circular_parents_are_not_paths() {
    let mut table = Records::new();
    for i in [5, 17, 18] {
        table.insert(
            i,
            Record {
                seq: 1,
                dir: i != 18,
                name: Some(((1 << 48) + if i == 18 { 17 } else { 5 }, format!("f{i}"))),
                ..Record::default()
            },
        );
    }
    assert_eq!(path(&table, 18).unwrap(), "f17/f18");
    table.get_mut(&17).unwrap().name.as_mut().unwrap().0 = (1 << 48) + 17;
    assert!(path(&table, 18).is_err());
    table.get_mut(&17).unwrap().seq = 2;
    assert!(path(&table, 18).is_err());
}
#[test]
fn bad_bpb_and_partition_bounds() {
    for size in [0, 1, 511, 512, 513, 4095, 8192] {
        let mut b = vec![255; size];
        if size >= 512 {
            b[3..11].copy_from_slice(b"NTFS    ");
            b[510..512].copy_from_slice(&[85, 170]);
        }
        assert!(index(&Memory::new(b)).is_err());
    }
}
