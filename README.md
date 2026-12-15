# DiskOtter

DiskOtter is a local Rust recovery preview for Windows x64 and Apple silicon. Keep an untouched source. Use disposable test media or stable sector images. The Windows development executable is unsigned, requires WebView2 and has no live checkout. Hardware compatibility and recovery rates are unverified.

## Development workflow

Follow [the project development rules](AGENTS.md). Continue across tasks and milestones, perform focused engineering checks, and reserve physical-device acceptance for the user at final handoff.

## Shared UI

The desktop app and the self-contained web tools share the daisyUI theme and Web Components in [the UI kit](apps/desktop/ui/kit). No remote fonts, assets or scripts are required. The compiled component styles include their MIT license. To regenerate them after changing the component list, run `npm ci` and `npm run build` in apps/ui-library. Check page templates with `python3 qa/ui_components.py` and include apps/web/dist as a positional argument after a web build.

## Save a recovery task

Use **Check & save task** on another physical drive. **Resume a task** helps reconstruct the scan after restarting. Reopen the same source and folder depth. Use **Load previous selection** to verify a matching batch. Existing exports are checked before they can be skipped. The Windows artifact includes a per-user setup option and a portable executable. See [local controls](docs/operations.md) and [field evaluation](docs/field.md).

## Recover files from this computer

See the [local recovery guide in Chinese](docs/local-recovery.md). Limit writes while recovering from an active system. Check Trash or Recycle Bin first. Use a different physical drive for recovered files. Do not change disk protection settings.

## Windows workflows

* **Deleted files** → **Refresh disks**. Choose an eligible local NTFS volume, including C: or a separate D: on the same SSD. On non-system disks you can also choose every eligible NTFS partition on one physical disk, a single partition or a complete sector image. Check the disk number and letter before granting read access.
* **Scan a folder** → **Choose folder** or a Desktop, Documents or Downloads shortcut. Select an existing local NTFS directory below the root. **Include subfolders** defaults to on. Changing the depth revokes the old selection. A saved folder selection includes the exact record, path and recursion setting in its fingerprint. To restore it, use the same settings even if both searches found the same files. A scan reads volume metadata and limits candidate content reads to verified paths. For an absent or recreated directory, run an independent volume search and inspect unassigned results.
* **Previous versions** compares a folder with an existing readable shadow copy or a matching older folder you choose. **Recycle Bin** lists accessible entries for the current account on the home drive.
* **Quick format** on non-system media checks the first 512 MiB of a readable NTFS partition for up to three surviving historical tables. Contiguous JPEG and indexed MP4 data in free space appear separately with generated names.
* **Cards & imaging** can make a full image of an eligible USB, SD or MMC disk. A .partial file preserves a verified prefix on another physical disk. Reselect the same source and destination folder to compare the prefix and continue. The destination receives an append-only JSONL range log per attempt. A read error pauses the job at the first failed window. The suffix remains explicitly unconfirmed. Failed read-back leaves the image incomplete. Do not repeatedly retry an unstable source.
* Reopen a card image for FAT32 or exFAT. Current records, deleted chains and potential earlier filesystem layouts are separated. Deleted FAT32 chains may be contiguous guesses. For historical results, expand blocked mappings to see the first conflicting byte range per file. Long names, the exFAT valid length and allocation bitmap are checked.
* **Video fragments** looks for AVC tracks in the first 128 MiB of a small image. It needs a surviving index. Silent H.264 excerpts start at independent frames after a gap and have no original sound or timestamps. They are separate from MP4 candidates. Select an excerpt to see the sample positions it covers in decode order, other excerpts from the same header and gaps. The chart does not assume a frame rate. Similar timing and a larger indexed track can flag a smaller recording as a possible proxy even if the larger stream is incomplete. This hint does not establish that two recordings belong together.
* **Video copy** checks track tables. Optionally point DISKOTTER_FFMPEG to an absolute path to a trusted compatible local FFmpeg binary with the fd input protocol. This enables a separate, time-limited process for a video copy and for reconstructed candidates up to 32 MiB. The decoder is not bundled. Missing support leaves playback unverified.

The UI process never accepts a device path from JavaScript. Windows enumerates healthy direct disks, limits startup media to one confirmed NTFS volume through a read-only volume handle and resolves an opaque selection in native code. The separate reader requests elevation and a per-job confirmation, then rechecks the disk and volume extents. Selecting a folder binds its drive, NTFS record, sequence and path. Reparse points and ambiguous devices are rejected. The optional DISKOTTER_TEST_VOLUME_ID environment variable narrows access to a volume UUID and disables full-device imaging. Clearing it restores interactive selection.

Candidate previews include up to 16 source ranges in copy order when available, file signatures, local structure checks and up to 16 MiB of selected media. Save at most 1,000 candidates per batch to another physical drive. The client creates a sanitized hierarchy, reads back each temporary copy and commits without replacing an existing file. To resume after reopening, rescan the same source, click **Load previous selection** and choose the prior batch directory. Only matching selections can be loaded. Review the checkboxes and choose the original parent folder to verify and reuse completed copies. Local selection metadata contains indices and a fingerprint, never a target path or authorization token. Keep output away from the original medium as well as the image. DiskOtter cannot infer the original physical drive from a standalone image.

## Mac recovery preview

Select **简体中文** or **English** in the top right. DiskOtter remembers your choice on this Mac and updates the workspace in place. See the [Mac bilingual copy guide](docs/mac-language.md).

On Apple Silicon, open **Disks & folders** to check Trash, compare a startup Data folder with an existing local snapshot or backup, or select a raw image, an eligible external device, a partition, a volume or a Finder folder. Choose the volume and historical view before scanning. Subfolders are included by default. Existing APFS snapshots, residual checkpoints and anonymous searches have separate results. Open **Backup copies** for authorized plaintext folders.

Raw device access needs existing read permission or the separately signed reader. The local preview has no privileged service. Mounting a selected snapshot read-only may require macOS authorization. Searching earlier APFS records on the startup Data volume requires direct read permission and an unencrypted, single-store container. It can be unavailable on Apple silicon. Use another physical disk for output. Keep the original disconnected when working from an image, since only the storage hosting that image is identifiable. See [Mac limits and release controls](docs/mac.md). Hardware acceptance is pending.

On both platforms the batch folder includes a selection file and a verified-copy report once all writes succeed. For an independent readback use [the local verifier](apps/research/verify_batch.py). See [operator setup](docs/operations.md) for optional sandbox and release settings. The desktop preview stays free with purchase disabled.

## Run locally

Use stable Rust, Python 3 and a desktop with Tauri 2 platform dependencies. The desktop app has a separate lockfile. From the checkout root run

```sh
cargo run --locked --manifest-path apps/desktop/Cargo.toml
```

Choose a regular, sector-aligned IMG, DD or RAW image. A raw copy cannot distinguish zeroes inserted by an external imaging tool from original zeroes. Image exports on macOS resolve the local physical store and reject unknown, shared or virtual destinations. CLI manifests contain private names and hashes, so keep them local.

```sh
cargo build --locked -p diskotter
cargo run --locked -p diskotter -- inspect clip.mp4
cargo run --locked -p diskotter -- verify-media clip.mp4
cargo run --locked -p diskotter -- check-file document.docx
cargo run --locked -p diskotter -- card-files copy.img
cargo run --locked -p diskotter -- card-layouts copy.img
cargo run --locked -p diskotter -- video-fragments copy.img
cargo run --locked -p diskotter -- ntfs-index copy.img
cargo run --locked -p diskotter -- ntfs-deleted copy.img
cargo run --locked -p diskotter -- ntfs-folders copy.img
cargo run --locked -p diskotter -- ntfs-folder copy.img Photos
cargo run --locked -p diskotter -- ntfs-folder copy.img Photos --direct
cargo run --locked -p diskotter -- ntfs-formatted copy.img
```

Use **Scan a folder**, open a complete image, and select an existing folder. The folder name is volume-relative in the CLI. Use the exact spelling returned by ntfs-folders. Scope is checked against parent references and record sequence numbers before reading nonresident content. The MFT, its resident data and the allocation bitmap remain volume-wide. A paired recycle record contributes a historical path hint. Orphans stay in the separate Deleted files flow. Changing the folder or depth clears prior selections.

Recovery streams the MFT in bounded windows up to 2 GiB or two million records. Recovery accepts ordinary unnamed streams, caps hashing at 8 GiB per search and limits listings to 20,000 candidates per layout. Unsupported records can be omitted. The independent ntfs-index diagnostic retains a 64 MiB table limit. For raw images, the CLI starts at the first supported partition. The Windows disk picker can address multiple NTFS partitions. Live disks can change during a scan. Hashes verify the bytes copied, not the original file.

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

The smoke harness is debug-only and uses generated regular files. It opens six workspaces, checks a video report, surveys a card and previews a candidate from each NTFS mode. See [evidence](evidence/), the [synthetic test corpus](qa/ntfs/README.md) and [field requirements](docs/field-gates.md). Synthetic results do not estimate real recovery rates. No live acquisition, signing, commercial service, public site or device compatibility claim is included.


Windows CI separately creates a disposable VHD and checks directory identity, a read-only broker session and export from a generated image across virtual disks. The test uses a test-only process launcher, a test volume allowlist and virtual destination checks. A real UAC prompt, two independent devices, removal during I/O, power interruption and signed installer testing remain field work.

The delivery and orders crates implement local eligibility rules, Ed25519 receipts, integrity checks and a SQLite sandbox ledger. The ledger starts with new orders disabled and has no production provider or keys. See [the engineering evidence](docs/preview-evidence.md).
