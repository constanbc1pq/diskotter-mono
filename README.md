# DiskOtter

An early read-only workspace for disk images and video copies. Rust supplies the native engine and the WebAssembly checker. Development builds only. Keep an untouched copy of every source and work on complete, stable images.

|Input|Available today|
|---|---|
|MP4 or MOV copy|Check regular AVC track tables and sample offsets. No decode or repair guarantee.|
|Card image|Read windows, inspect a header signature and detect incomplete reads.|
|NTFS folder scan|Select a directory in an image before examining deleted content. Include subfolders by default or scan the current level only.|
|NTFS deletion|Find remaining file records, check allocation conflicts, use sequence numbers for parent paths and show orphans.|
|NTFS quick format|Look for up to three independent prior layouts with intact historical file tables in the first 512 MiB.|
|Desktop candidate list|Filter by name and directory, inspect the first bytes, and select files. Windows has an experimental separate-disk copy flow.|

## Run locally

Use stable Rust, Python 3 and a desktop with Tauri 2 platform dependencies. The desktop app has a separate lockfile. From the checkout root run

```sh
cargo run --locked --manifest-path apps/desktop/Cargo.toml
```

Choose a regular IMG, DD or RAW image with a sector-aligned length. Normal builds use the image picker by default. Native folder access is limited to the Windows test setup below. Use complete images only. A raw image cannot reliably distinguish unmarked acquisition gaps from valid zeros. The dedicated CLI deleted-file command accepts a JSON array of known [offset, length] byte gaps as an optional second input.

```sh
cargo build --locked -p diskotter
cargo run --locked -p diskotter -- inspect clip.mp4
cargo run --locked -p diskotter -- ntfs-index copy.img
cargo run --locked -p diskotter -- ntfs-deleted copy.img
cargo run --locked -p diskotter -- ntfs-folders copy.img
cargo run --locked -p diskotter -- ntfs-folder copy.img Photos
cargo run --locked -p diskotter -- ntfs-folder copy.img Photos --direct
cargo run --locked -p diskotter -- ntfs-formatted copy.img
```

Use **Scan a folder**, open a complete image, and select an existing folder. The folder name is volume-relative in the CLI. Use the exact spelling returned by ntfs-folders. Scope is checked against parent references and record sequence numbers before reading nonresident content. The MFT, its resident data and the allocation bitmap remain volume-wide. A paired recycle record contributes a historical path hint. Orphans stay in the separate Deleted files flow. Changing the folder or depth clears prior selections.

Index and candidate manifests are private local output. They include paths and hashes. Keep them out of public logs and source control. Current NTFS limits include a self-contained MFT mapping up to 64 MiB, ordinary default streams, up to 8 GiB of content hashing per search and the first supported partition. The tool may decline entire unsupported layouts. Allocation checks cannot prove the content has never changed.

Windows copy-out is experimental. Select a folder on a separate physical disk from the image and the original medium. The build checks local disk identity for the image and selected directory, checks space, creates a fresh batch folder, uses flat prefixed names and compares the written bytes against the candidate hash before committing each copy. Previously committed copies survive cancellation. The check cannot identify the original physical device from an image alone. Real disk identity and copy-out validation are pending. Export is disabled on other platforms.

## Windows folder pilot

Only for authorized, disposable test media. The native option is hidden unless DISKOTTER_TEST_VOLUME_ID contains a single allowed test volume GUID (UUID only). No real device is used by the smoke test. In **Scan a folder** use **Choose Windows folder**, pick a directory on that non-system NTFS test volume, verify the displayed location and select the recursion setting. Other directories are never offered in this job. The reader does not request or grant elevated rights. Missing permissions or unsupported source identity require an image instead.

A separate process opens one volume by its allowlisted GUID for bounded reads with sector-aligned buffers. The desktop verifies a simple local partition, rejects boot/system disks and reparse points, and matches the selected folder against the record number, sequence and relative path. The preview retains the existing 64 MiB MFT limit. Some live NTFS layouts are outside these limits. Concurrent changes can invalidate any result. Only image fixtures have been exercised. Do not rely on this preview for physical recovery or live export.

## Build the offline checker

Requires ffmpeg with libx264 for the built-in example and the matching wasm-bindgen CLI.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.114 --locked
sh apps/web/engine.sh
python3 apps/web/build.py
```

Open [English](apps/web/dist/en/tools/mp4-check/index.html) or [Chinese](apps/web/dist/zh/tools/mp4-check/index.html) after building. The generated pages include their own Worker, Wasm and sample. The guide and language links work with the generated directory structure. No server, telemetry or upload is required.

## Development checks

```sh
cargo test --locked --workspace
cargo test --locked --manifest-path apps/desktop/Cargo.toml
python3 qa/desktop_fixtures.py
cargo run --locked --manifest-path apps/desktop/Cargo.toml -- --smoke-test
```

The smoke harness is debug-only and uses generated regular files. It opens five workspaces, checks a video report, surveys a card and previews a candidate from each NTFS mode. See [evidence](evidence/), the [synthetic test corpus](qa/ntfs/README.md) and [field requirements](docs/field-gates.md). Synthetic results do not estimate real recovery rates. No live acquisition, signing, commercial service, public site or device compatibility claim is included.
