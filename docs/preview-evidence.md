# Development evidence and field gates

All counts below apply to generated inputs in this repository's engineering workflow. They do not estimate a customer's probability of recovery.

|Flow|Observed result|Boundary|
|---|---|---|
|Windows NTFS|The Windows runner created and remounted a disposable 128 MiB VHD read-only. The child process read via PhysicalDrive and the local pipe. A parent-level search recovered one file, recursive search recovered two and a volume search included the outside file.|The test-only launcher runs under the CI identity. The interactive elevation and approval dialogs still need a person on Windows.|
|Export|All [ten image scopes](../evidence/C07.md) rejected the same virtual disk. A separate destination accepted the selected copies twice, reused one batch directory and retained the source image hash. A cancelled job rejected a further save. Ten additional selection sets reloaded after rescanning. An edited destination was left untouched.|The test configuration permits virtual media. Release code requires a supported physical bus.|
|NTFS records|60/60 deleted hashes, 40/40 assessable paths, 20/20 unsafe cases excluded. Quick format matched 30/30 for each cluster-size group and all six historical tables were in the first three results.|The generator preserves old records. Real formatting may overwrite them.|
|Anonymous extraction|Five JPEG and five MP4 files matched. An allocated decoy was excluded.|Contiguous files on an image with a readable allocation bitmap.|
|Card metadata|Both FAT32 and exFAT matched 30 live and 20 deleted records each, and excluded five conflicts each.|Generated structures only. With two embedded old layouts, both remained visible in six [card cases](../evidence/D01.md). These simplified images are not camera reformats.|
|AVC reconstruction|Group A matched 24/24 intact targets and group B matched 30/36. The six corrupt cases still looked plausible from the index alone. With the opt-in decoder, all six were flagged as failed decodes.|Existing synthetic groups. No new camera footage or independent blind score. The client labels excerpts unverified. A separate [frame comparison](../evidence/E02.md) covers a generated subset.|
|Separate synthetic layouts|19/20 interleaved and 19/20 shuffled matched the complete reference sets. No whole candidate was returned for 10 ambiguous and 10 erased inputs.|[Generated after the initial experiments](../evidence/D06.md). No independent scoring or real camera claims. See [sparse cases](../evidence/C06.md).|
|Format checks|For each of JPEG, DOCX and XLSX, 20 generated inputs passed the specific image or package checks and 10 truncated or missing-part inputs remained unverified.|The Office fixtures contain minimal required XML parts. Missing pages and semantic correctness are outside this check.|
|WebAssembly|20 fast-start copies preserved packet hashes and timing in FFprobe. All 20 truncated cases were rejected. Chrome loaded both languages offline and played and saved the sample.|Small MP4 with a complete final index. [Cross-browser report parity](../evidence/B08.md) is recorded separately from playback and saving.|
|Sandbox|30 local SQLite transactions covered successful, duplicate, reordered, cancelled, amount mismatch and refunded notifications. Offline task binding rejected a changed manifest and modified signatures.|No merchant, remote webhook, real order, or receipt in the production UI.|

See [frame checks](../evidence/E02.md), [batch failure injection](../evidence/F05.md), [sandbox controls](../evidence/F04.md) and [directory limits](../evidence/H03.md). macOS now checks physical ownership for image exports. Actual removable-media acceptance is outstanding.

## Reproduce a targeted check

Use a private scratch directory outside the repository. The media cases need FFmpeg and FFprobe. The two media generators write only synthetic content.

```sh
cargo build --release --locked -p diskotter
python3 qa/card_check.py target/release/diskotter "$SCRATCH"
python3 qa/old_card_check.py target/release/diskotter "$SCRATCH"
# Unix only. The profile check records child RSS with the resource module.
python3 qa/profile_check.py target/release/diskotter "$SCRATCH"
python3 qa/ntfs/raw_check.py target/release/diskotter "$SCRATCH"
python3 qa/fragment_check.py target/release/diskotter "$SCRATCH"
python3 qa/parts_check.py target/release/diskotter "$SCRATCH"
python3 qa/media_fixtures.py "$SCRATCH/media"
node qa/remux_check.mjs "$SCRATCH/media" "$SCRATCH"
cargo test --locked -p diskotter-delivery -p diskotter-orders
```

## Release status

Do not enable purchase, publish drive compatibility or ship an updater from this preview. An independent test still needs disposable HDD and USB devices, a separate destination, traceable original data, camera capture batches and appropriately authorized test participants. A release also needs a provider sandbox, signing identity, signed clean-install and rollback checks. See [field gates](field-gates.md).
