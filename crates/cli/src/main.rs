use diskotter_source::{Image, Source};
use std::{env, process::exit};
fn main() {
    let mut args = env::args_os().skip(1);
    let action = args.next().unwrap_or_default();
    let path = args.next();
    let gaps = if action == "ntfs-deleted" {
        args.next()
    } else {
        None
    };
    let Some(path) = path.filter(|_| {
        args.next().is_none()
            && (action == "inspect"
                || action == "packets"
                || action == "survey"
                || action == "ntfs-index"
                || action == "ntfs-deleted"
                || action == "ntfs-formatted")
    }) else {
        eprintln!("usage: diskotter <inspect|packets|survey|ntfs-index|ntfs-formatted|ntfs-deleted> <regular file> [gap-map.json]");
        exit(2);
    };
    let image = Image::open(path).unwrap_or_else(|_| {
        eprintln!("cannot open regular input");
        exit(1)
    });
    if action == "ntfs-deleted" {
        let ranges = if let Some(path) = gaps {
            let map = Image::open(path).unwrap_or_else(|_| exit(2));
            let bytes = map
                .read(0, map.len().try_into().unwrap_or(usize::MAX))
                .unwrap_or_else(|_| exit(2));
            let entries: Vec<(u64, u64)> =
                serde_json::from_slice(&bytes).unwrap_or_else(|_| exit(2));
            entries
                .into_iter()
                .map(|(p, n)| p..p.checked_add(n).unwrap_or_else(|| exit(2)))
                .collect()
        } else {
            vec![]
        };
        let src = diskotter_source::WithGaps::new(image, ranges).unwrap_or_else(|_| exit(2));
        let result = diskotter_ntfs::recovery::deleted(&src).unwrap_or_else(|e| {
            eprintln!("NTFS read stopped ({e:?})");
            exit(1)
        });
        println!("{}", serde_json::to_string(&result).unwrap());
        return;
    }
    if action == "ntfs-formatted" {
        let layouts = diskotter_ntfs::recovery::formatted(&image).unwrap_or_else(|e| {
            eprintln!("NTFS layout search stopped ({e:?})");
            exit(1)
        });
        println!("{}", serde_json::to_string(&layouts).unwrap());
        return;
    }
    if action == "ntfs-index" {
        let entries = diskotter_ntfs::index(&image).unwrap_or_else(|e| {
            eprintln!("cannot index NTFS volume ({e:?})");
            exit(1)
        });
        println!("{}", serde_json::to_string(&entries).unwrap());
        return;
    }
    if action == "survey" {
        let mut task = diskotter_source::scan::Scan::new(&image, 1 << 20).unwrap_or_else(|_| {
            eprintln!("image exceeds budget");
            exit(1)
        });
        while task.advance(&image).unwrap_or_else(|_| {
            eprintln!("read failed");
            exit(1)
        }) {}
        println!("{}", serde_json::to_string(&task).unwrap());
        return;
    }
    let mut result = diskotter_inspect::inspect(image.len(), |o, n| image.read(o, n).ok());
    if action == "packets" {
        result.packets.sort_unstable();
        println!("{}", serde_json::to_string(&result.packets).unwrap());
    } else {
        println!("{}", serde_json::to_string(&result.report).unwrap());
    }
}
