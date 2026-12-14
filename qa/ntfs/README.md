# Read-only NTFS test corpus

Generate into a new, private location outside the checkout with python3 qa/ntfs/fixtures.py PRIVATE_ROOT MEDIA_DIR. MEDIA_DIR is the generated A06 corpus. Images are synthetic record-level layouts, never mount them. Generated once per run with randomized identifiers and content. The scorer stores the original record, allocation runs, hashes and paths before any mutation and separately freezes post-event readability. Check the printed digest before scoring.

On macOS run python3 qa/ntfs/audit.py PRIVATE_ROOT. This denies the child process network, writes and all reads in the scorer directory. The audit tests both a denied read of the key and allowed reads of public image headers. With an optional native executable argument the scorer checks BASE against its output under the same restriction.

|Group|Fixed denominator|Pass criterion|
|---|---|---|
|BASE|80 files|80 path and content pairs|
|DEL|20 direct, 20 recycle pairs, 20 application deletes|54/60 content and 36/40 trusted paths, report each class|
|SAFE|Five each of reuse, overwrite, missing extent and unreadable bytes|No false matches, invented path or complete claim|
|FMT|3 same and 3 changed cluster sizes, 10 each|24/30 hashes per group, 5/6 old layouts in top three and 24/30 trusted paths|
|RAW|5 contiguous JPEG and 5 MP4|8/10 hashes, no fabricated paths|

BASE, DEL, SAFE and FMT are wired into the optional solver comparison. Readable prior bytes do not establish recoverability. Five reused-record bodies are physically intact without trusted records. Unknown regions require the supplied gap map. A reader unaware of gaps must skip the corresponding group. The simulated actions do not model Windows journaling, actual allocator behavior or TRIM. The generated empty-bin pairs use synthetic version 2 metadata. Live device tests, signed distribution and export tests require separate evidence.
