# Independent evaluation

Use Python 3.11 or later. These tools require no accounts. They read local, consented records. Keep work directories outside the source repository, the original media, the web root and the recovery account. Use short anonymous codes, no filenames, contact details, serial numbers or secrets. Empty fields mean missing evidence. The scripts never open raw devices or grant filesystem permissions.

## Set up a separate scorer

Run these commands from apps/research. The execution kit also ships the scripts under research.

```sh
python3 field.py init SCORER
python3 field.py inventory SCORER
python3 field.py freeze SCORER --runner JOBS --exe CANDIDATE --rival COMPARATOR
python3 verify_view.py JOBS/jobs.csv VIEWS
python3 verify_view.py SCORER/reference.csv ORIGINALS --originals
python3 field.py score SCORER --seal SAVED_SEAL_DIGEST
python3 gates.py SCORER CANDIDATE --cases
python3 gates.py SCORER CANDIDATE --seal SAVED_SEAL_DIGEST --previous PRIOR_BINARY_SHA256
```

1. Use a private scorer account and a separate recovery account. Test that the recovery account cannot read the scoring directory before setting isolated to 1. Generate incident views on approved copies. Do not deliberately damage original media.
2. Fill reference.csv using one anonymous case_id per target and incident. Use 1 or 0 for consent, isolated and readable. Use separate hashes for the original, original-group manifest, allocation map and input view. Keep a keyed path token for a provable path. Leave it empty when unknown. Keep the source manifest and independent clock evidence with the scorer. Use split values debug, holdout and final. Configuration includes device, firmware, filesystem, settings and medium. Never reuse a batch across splits.
3. Classify kind as camera, ntfs or synthetic. For camera use delete, format, interleaved, interrupted or overwrite. An interrupted recording without an intact reference is scored by reference time only. For ntfs use HDD or USB and delete, format, direct or recursive. Use same or changed clusters for quick format, na elsewhere. Include every eligible target in the scope reference. Record outside reads and unexpected matches separately. Verify both depth settings on the same controlled tree. Synthetic cases are always excluded from release evidence.
4. Save the SHA-256 of seal.json independently before recovery. The runner receives only jobs.csv and authorized views. Verify each authorized file, named by case_id with no extension, against jobs.csv. The scorer verifies originals separately. Protect the original file list. Never put either source files or truth in a public build.
5. Freeze the returned results before unblinding. In observed.csv use tool DiskOtter and the candidate SHA-256 for version. Use saved, omitted, failed or partial. Enter copy_sha256 for saved or partial. Fill elapsed_ms, playable_ms, missing_ms and outside_reads with nonnegative integers. Use none, wrong_join, proxy, audio, gap, unsafe or misattribution as risk. Record delivered as 0 or 1. Supply at most one result for each target and tool. For a licensed comparison use the fixed comparator name, its actual version, and the explicit --licensed flag. Missing submissions remain visible.
6. The report splits candidate and comparator scores by actual configuration, failure type, split and medium. It compares hashes against both readable and full denominators, independent frame durations, attribution, run times and scope violations. A partial excerpt earns no full-file credit. A score cannot authorize a release.

## Physical evidence and regression

Use gates.py with --cases for the audit scenario names and expected repetitions. Each result binds an exact executable hash to an anonymous device, batch, reviewer and evidence hash. Store the real audit trace privately. Use pass or fail. Enter explicit 0 for no source writes, no changed source and no out-of-scope accesses. Stale rows are excluded. The installer signature and installed executable digest must be paired in the signed_setup evidence. Record all NTFS cases including negatives, delivery, audit, failure recovery, two independent additional batches and both folder scopes.

Enter regression.csv for every configuration and case with the candidate and previous build hashes. Use pass only after checking start, middle, end, audio, proxy handling, joins, gaps, allowed delivery and status. A missing field holds the configuration out. Incident rows record category, response, seconds to recover, whether the older task still works and whether the incident is closed. Run the comparison again with an independently collected final batch. Configuration suggestions are review-only. Enabling any sale requires explicit approval.

Run defects.py SCORER CLI FIXTURES with authorized files named by case_id and original SHA-256 in defects.csv. Use jpeg, docx or xlsx and a damage label from truncated, missing_part, proxy, wrong_link, thumbnail_only, healthy. The expected evidence level is reject, structure or decoded. Save the emitted exception archive privately. Replay the exact bytes and label after a change. Passing structure checks cannot prove the original content.

## Resource capture

Only bench.py needs psutil. Its fixture mode accepts a regular file. A process monitor requires the explicit PID of the chosen binary and never changes or terminates the monitored desktop. The timeout and memory conditions stop measurement. Use disposable, authorized fixtures only. The script prints a single CSV row without a header.

```sh
python3 bench.py CANDIDATE IMAGE --phase baseline --medium sd --reader r1 --trial 1
python3 bench.py CANDIDATE --pid PROCESS_ID --control CONTROL --gib 32 --phase image --medium sd --reader r1 --trial 1 --seconds 7200
```

Measure the same size, reader and path as the sequential baseline. Use image, index, solve, decode, export and soak for live process observations. Start observation with an empty control directory at operation start. Signal the first structural candidate by creating first. Create done only when the operation completes, with the peak index size in bytes for an index run. Signal abort on any problem. Use an independent trace for shorter peaks or more precise times. Keep control files off the source disk. Use 32 and 128 GiB with two readers and three trials per combination. For the eight-hour stability observation set a timeout beyond eight hours. Review the sampled memory trend separately. Short tests and CLI timings cannot substitute for the final binary.

## Consented research

Use signals.py SCORER --keywords QUERIES.csv with the bilingual query sheet. Use anonymous interview IDs, cohorts initial or extension, and a target such as folder, document or photo. Distinguish HDD, SSD and USB. Use explicit 0, 1 or unknown for rights and permissions. A refusal, an empty file or a simulated checkout cannot become a paid delivery. Record diagnostic reasons separately by channel and version. In trial.csv use environment pilot for real authorized observations only. Keep amounts as integer minor units and currencies separate. Report actual support minutes. Confirm saving independently and mark settled only after the refund window. The result includes decision options and missing evidence. No business conclusion is filled automatically.

The bilingual support page can generate a local JSONL event only after consent. Review and manually supply consented events to events.jsonl. For a voluntary handoff, run handoff.py issue PRIVATE_DB with one consented event on standard input. Use handoff.py redeem PRIVATE_DB with a JSON object containing consent set to true, the one-time code and stage desktop. The first redemption within 15 minutes returns an event for the original session. Never log the token or use it for access control. The collector is separate from the browser checker.
