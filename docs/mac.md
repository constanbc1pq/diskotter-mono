# DiskOtter for Mac

## Internal preview

The arm64 preview targets macOS 13 or later. It has a local ad hoc signature. It has no privileged daemon, Apple notarization, live purchasing or automatic updates. Never turn off system protection to run it. Hardware validation and signed distribution require separate evidence.

Open **Disks & folders**. Stop writing to the source and connect an independent destination first. If the source is noisy, disconnects, or reports repeated errors, stop. The app never repairs a partition, replays a journal, modifies snapshots or requests encryption keys. A running OS and other apps can still change a mounted source. Use an offline image for stable work.

- **Refresh disks** lists candidate external devices, partitions and supported APFS volumes. Confirm the physical device and read scope in the native dialog. A disk selection indexes eligible partitions and groups results by volume and version. It does not read every sector. **Create or resume a full image** requires refreshing the list again, a new confirmation and a separate physical target. Reselect the same destination after an interruption. A partial file is compared byte for byte with the source before appending. A read error stops the operation. The map retains unconfirmed ranges. Only an independent reread and checksum match promote a partial file to IMG.
- **Choose Finder folder** pins the current directory on an external volume. It permits volume metadata needed for lookup. The application compares paths, volume identity and directory IDs. A different birth record fails the historical match. A deleted folder can be opened from a historical tree by selecting the volume or image instead. Text search only narrows the list. Choose an actual directory in the list. Subfolders are included by default. A new selection invalidates the previous results, preview and picks.
- **Open disk image** reads sector-aligned IMG, RAW or DD files. For APFS, select a volume and transaction. The current tree shows existing files. A snapshot can contain deleted, renamed, moved, changed and unchanged entries. Residual results require a surviving earlier checkpoint and current free allocation evidence. They are unverified candidates. No original-byte guarantee follows from free space or a successful copy. Missing snapshots, TRIM, reuse and metadata damage can leave no usable files.
- **Backup copies** reads a folder from system-authorized plaintext, a prior backup or a mounted historical copy. It excludes placeholders, symlinks, mount crossings and multi-link files. It never performs raw startup-disk access. Check Trash, Time Machine and iCloud Recently Deleted first. This mode copies existing files and cannot undelete locked data.
- **Deep search** is a separate whole-image action for a single supported APFS volume. It tries block-aligned, contiguous JPEG and MP4 data in free space within the first 128 MiB. No original path is inferred. **Lost APFS volumes** searches a controlled copy for surviving containers and older volume identities in the first 512 MiB. An erased header is usable only with an independently anchored surviving checkpoint and object map. Destroyed keys and overwritten metadata are outside scope.
- **Save selected copies** requires another physical disk even for different APFS volumes. Disconnect the original media when using an image. DiskOtter identifies the disk holding that image only. Reconnect and reauthorize after sleep, unmount, disconnection or a mount change. Use **Resume a task** to get a hint, rescan with the same scope, then **Load previous selection** and reselect the export parent. Copies are read back before reuse. A changed source, scope or destination blocks reuse.

## Implementation limits

Disk Arbitration and IOKit describe eligible media. The native collector cross-checks diskutil property lists, the mounted filesystem and the boot physical store. It rejects unproven mappings. Unknown SMART status is not a health check. The app accepts explicitly selected external storage only. The native protocol exposes a single read-only medium per connection with an entry ID, size, aligned offsets, bounds and a generation check. No shell or arbitrary file operations are available through the service. The parser enforces selected APFS UUID and directory constraints above the device reader. The OS permission to read a raw partition does not itself isolate sibling APFS volumes.

The supported APFS subset is an unencrypted single physical store with checksummed metadata, supported object maps and ordinary data extents. Sources may exceed the parser budget. Up to 16 checkpoints, 24 snapshots per volume and 128 views are considered. A container has a 384 MiB metadata budget. Linked, compressed, sparse, encrypted, unsupported or uncertain records can be withheld. An ordinary file scan hashes at most 8 GiB and returns up to 20,000 candidates per view. Only clean HFS+ / HFSX catalogs are supported. Data and resource forks are saved as separate files with a .rsrc suffix for the resource fork. Stale catalog leaves need free extents and known parents. NTFS, FAT32 and exFAT reuse the bounded parsers. Choose an NTFS whole volume for quick-format search. Card folder results require a verified chain. The output report identifies the method and, for Mac-specific jobs, a hash of the relative source path.

The implementation follows the [Apple File System Reference](https://developer.apple.com/support/downloads/Apple-File-System-Reference.pdf), [HFS Plus specification](https://developer.apple.com/library/archive/technotes/tn/tn1150.html), [Disk Arbitration guide](https://developer.apple.com/library/archive/documentation/DriversKernelHardware/Conceptual/DiskArbitrationProgGuide/) and [SMAppService](https://developer.apple.com/documentation/servicemanagement/smappservice).

## Reproduce offline checks

Run from the repository root. These commands use synthetic files only.

~~~sh
cargo build --locked -p diskotter
python3 qa/apple_fixtures.py --images var/images --truth var/truth --cli target/debug/diskotter
cargo run --locked -p diskotter-ntfs --example mac_scope -- var/images/case1.img
python3 qa/apple_edges.py --cli target/debug/diskotter
python3 qa/desktop_fixtures.py
cargo run --locked --manifest-path apps/desktop/Cargo.toml -- --smoke-test
cargo test --locked --manifest-path apps/desktop/Cargo.toml retry_matrix -- --ignored
~~~

The command line takes an image only. Use mac-list, mac-scan IMAGE VIEW [DIR] [--direct], mac-deep, mac-lost or mac-research IMAGE VIEW [DIR] [--direct]. Indexes begin at zero. Run mac-lost before mac-research. Keep real truth records inaccessible to the scan account.

## Independent Mac grading

Use python3 apps/research/mac_score.py truth.json observations.json on the evaluation machine. Supply a separately frozen reference manifest with version 1 and a cases array. Every case has a unique opaque id, medium HDD or SSD, history snapshot or residual, and targets. Each target has path (lowercase SHA-256 of the exact UTF-8 relative path with forward slashes), location direct, child or outside, state readable, zero, overwritten, unreadable or unknown, and original sha256 when readable. Freeze eligible targets before scanning. Restrict testing to authorized cases. Hash the final truth file before collecting observations.

The separate observations file has version 1, truth_sha256 and a runs array. Each run names its case id, scope volume, direct or recursive, apple_silicon_host, build_sha256, source, destination, audit_id, source_writes, unscoped_stream_reads, wrong_owners and batches. Use opaque labels for hosts and devices, counts for audit fields and relative batch folder names. Supply distinct copies from each run, including false positives. No recovery is an empty batches list. Verify the read trace independently. The script rereads exported bytes, compares path hashes and methods, counts excluded groups and rejects duplicate cases and reused output. It requires two hosts, one build and all four cells with at least ten readable volume targets per cell. Required volume rates are 90% for snapshots and 80% for residuals. Folder comparisons are exact. Exit code 2 indicates missing or inadequate evidence. The score never authorizes release. Do not count synthetic data as hardware evidence.

## Release and billing

Use python3 apps/release/mac.py preview OUT --build NUMBER with a fresh staging directory. For signed builds set apple_team_id and update_verification_key_hex in config/public.json. Copy config/release.example.json to the ignored config/release.local.json on the signing host only. Set developer_id_identity, notary_keychain_profile and update_seed_hex privately. Install cryptography for Ed25519. The signed build command release OUT --build NUMBER signs the nested daemon and hardened app, submits for notarization and staples tickets. It is an explicit external operation. Only run after separate release approval. The preview command never submits anything.

The operator commands verify APP, install APP_DIRECTORY --archive ZIP, rollback APP_DIRECTORY and uninstall APP_DIRECTORY require a verified signed app. Keep the signed JSON beside the update ZIP. Quit the application before changes. Installation verifies the signed archive and app, rejects older builds and retains the verified prior application. Re-enable the reader through the app after a version change. The uninstaller unregisters the reader and removes managed application bundles only. It preserves user copies, receipts and task folders.

Mac orders reuse the test merchant. mac_purchase_enabled defaults to false, mac_export_policy to preview and mac_approved_configurations to an empty list. Licensed orders also require the receipt key, merchant origin, approved class and existing file evidence. Approved classes include the source and scope, for example mac_apfs_snapshot/physical/recursive. Unverified residuals and anonymous content remain ineligible. Retries require the task, order and valid signed receipt. Sync refunds online. Offline use cannot detect a refund before synchronization. Never upload source files, path hashes or device identities to the merchant.
