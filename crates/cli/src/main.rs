use diskotter_source::{Image, Source};
use std::{env, process::exit};
fn main() {
    let mut args = env::args_os().skip(1);
    let action = args.next().unwrap_or_default();
    let path = args.next();
    if matches!(
        action.to_str(),
        Some("mac-list" | "mac-scan" | "mac-lost" | "mac-research" | "mac-deep")
    ) {
        let src = path
            .and_then(|p| Image::open(p).ok())
            .unwrap_or_else(|| exit(2));
        if action == "mac-deep" {
            let data = diskotter_ntfs::recovery::apple::anonymous(&src).unwrap_or_else(|_| exit(1));
            println!("{}", serde_json::to_string(&data).unwrap());
            return;
        }
        let views = diskotter_ntfs::recovery::apple::Catalog::open(
            &src,
            &[],
            None,
            action == "mac-lost" || action == "mac-research",
        )
        .unwrap_or_else(|_| exit(1));
        if action == "mac-list" || action == "mac-lost" {
            println!("{}", serde_json::to_string(&views).unwrap());
        } else {
            let parse = |s: std::ffi::OsString| {
                s.to_str()
                    .and_then(|k| k.parse::<usize>().ok())
                    .unwrap_or_else(|| exit(2))
            };
            let index = args.next().map(parse).unwrap_or_else(|| exit(2));
            let folder = args.next().map(parse);
            let recurse = match args.next() {
                None => true,
                Some(x) if x == "--direct" => false,
                _ => exit(2),
            };
            let v = views.views.get(index).unwrap_or_else(|| exit(1));
            let layout = v.scan(&src, folder, recurse).unwrap_or_else(|_| exit(1));
            println!("{}", serde_json::to_string(&layout).unwrap());
        }
        return;
    }
    let folder = if action == "ntfs-folder" {
        let Some(folder) = args.next().and_then(|s| s.into_string().ok()) else {
            eprintln!(
                "usage: diskotter ntfs-folder <image> <volume-relative-directory> [--direct]"
            );
            exit(2)
        };
        let recursive = match args.next() {
            None => true,
            Some(s) if s == "--direct" => false,
            _ => exit(2),
        };
        Some((folder.replace(char::from(92), "/"), recursive))
    } else {
        None
    };
    let gaps = if action == "ntfs-deleted" {
        args.next()
    } else {
        None
    };
    let Some(path) = path.filter(|_| {
        args.next().is_none()
            && (action == "inspect"
                || action == "packets"
                || action == "verify-media"
                || action == "check-file"
                || action == "survey"
                || action == "card-files"
                || action == "card-layouts"
                || action == "video-fragments"
                || action == "ntfs-folders"
                || folder.is_some()
                || action == "ntfs-index"
                || action == "ntfs-deleted"
                || action == "ntfs-formatted")
    }) else {
        eprintln!("usage: diskotter <inspect|packets|verify-media|check-file|survey|card-files|card-layouts|video-fragments|ntfs-index|ntfs-folders|ntfs-folder|ntfs-formatted|ntfs-deleted> <regular file> [gap-map.json]");
        exit(2);
    };
    let image = Image::open(path).unwrap_or_else(|_| {
        eprintln!("cannot open regular input");
        exit(1)
    });
    if action == "check-file" {
        let evidence = diskotter_ntfs::recovery::validate::inspect_file(&image);
        println!("{}", serde_json::to_string(&evidence).unwrap());
        return;
    }
    if action == "verify-media" {
        let a = diskotter_inspect::inspect(image.len(), |o, n| image.read(o, n).ok());
        let report = diskotter_inspect::decode::verify(
            image.decoder_input().unwrap_or_else(|_| exit(1)),
            &a.report,
            || true,
        );
        println!("{}", serde_json::to_string(&report).unwrap());
        return;
    }
    if action == "video-fragments" {
        let result =
            diskotter_ntfs::recovery::video_fragments(&image, || true).unwrap_or_else(|_| exit(1));
        println!("{}", serde_json::to_string(&result).unwrap());
        return;
    }
    if action == "card-layouts" {
        let layouts = diskotter_ntfs::recovery::card::layouts(&image).unwrap_or_else(|_| exit(1));
        println!("{}", serde_json::to_string(&layouts).unwrap());
        return;
    }
    if action == "card-files" {
        let layout = diskotter_ntfs::recovery::card::scan(&image).unwrap_or_else(|e| {
            eprintln!("Card metadata unavailable ({e:?})");
            exit(1)
        });
        println!("{}", serde_json::to_string(&layout).unwrap());
        return;
    }
    if action == "ntfs-folders" || folder.is_some() {
        use diskotter_ntfs::recovery::{deleted_in, folders};
        let dirs = folders(&image).unwrap_or_else(|_| {
            eprintln!("cannot read NTFS folders");
            exit(1)
        });
        if let Some((name, recursive)) = folder {
            let selected = dirs
                .iter()
                .find(|d| d.path == name.trim_matches('/'))
                .unwrap_or_else(|| {
                    eprintln!("no matching folder in this volume");
                    exit(2)
                });
            let result = deleted_in(&image, selected, recursive).unwrap_or_else(|_| {
                eprintln!("folder no longer available");
                exit(1)
            });
            println!("{}", serde_json::to_string(&result).unwrap());
        } else {
            println!("{}", serde_json::to_string(&dirs).unwrap());
        }
        return;
    }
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
