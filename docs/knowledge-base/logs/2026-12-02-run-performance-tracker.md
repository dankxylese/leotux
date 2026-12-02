# Run performance tracker

Added `scripts/track_run.py` and `tests/test_track_run.py` so every run gets a
persistent identity, telemetry and correctness record. JSONL is append-only;
CSV is regenerated from it. The tool refuses duplicate run names, resolves full
Git commits, hashes candidates/traces, computes arithmetic mean FPS and applies
world/workload/verification/correctness gates to baseline deltas.

Test-first evidence: the initial record test failed on the missing tool; the
baseline test failed on missing `--baseline`; menu-only input reproduced a null
FPS exception; real-layout conditions reproduced verifier rate 0 instead of 1.
Final gate: 5 tracker tests and all 8 existing frame-budget tests pass.

Real records were generated from preserved telemetry, not typed results:

```
run84        72dce458fb51  valid-world-run        world mean 13.206 FPS (16)
run91-verify c5694f53ae72  rejected-crash         world mean  9.992 FPS (12)
run92-offlock0 c5694f53ae72 rejected-correctness  world mean 11.350 FPS (16)
```

Run91 has status 5 and one unhandled fault. Run92 closed without a crash but
has one generation-verifier disagreement, so neither its feel nor its average
is a performance pass. Run91/run92 verification rates are 1; run84 is 0.
External store: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.jsonl`
and `performance.csv`. Usage and metric definitions are in
`docs/knowledge-base/run-performance-tracker.md`; the parallel pipeline now
requires reporting tracker stdout after every run.

## Correction round after independent review (schema 2)

An independent read-only review of the tool and the three real records found two
blocking faults, both in the guards rather than in the derived numbers (every
stored FPS, sample count, median and workload median re-derived exactly from the
logs):

1. **The comparison verdict hid the reason it existed.** Each gate was
   first-match, so `rejected-current` masked the verification-rate mismatch that
   the same function computed one branch later — and the FPS delta was emitted
   regardless. run91 (−24.34%) and run92 (−14.06%) were therefore recorded
   against run84, a candidate in which the verifier did not exist, while the
   arms' own conditions files say rate-1 verification timing is discarded and
   the T034 control is "not an FPS comparison". Those two numbers are now not
   recorded at all.
2. **The verification-rate guard read the first rate in a multi-arm file.** The
   conditions file in use lists `run91-verify: ... RATE=1`, then
   `run92-candidate: ... VERIFY=0`; the parser returned the first match, so the
   next two planned arms would have been recorded as rate 1 while running
   unverified — the one guard that stops an instrumented run being compared with
   an uninstrumented one. The parser is now run-aware, mirrors the runtime's
   switch-then-rate precedence (`VERIFY=0` wins; `VERIFY=1` with rate 0 or
   absent is 256), refuses an ambiguous file, and confirms the answer against
   the trace's own `verified N` flag.

Also fixed: `clean_shutdown` is now a gate (a title that never ends is not a
valid run) and is visible in the table; `ReportError` becomes exit 2 instead of
a traceback; `descriptor_record_losses` is renamed
`descriptor_record_loss_warnings` with the class list it actually counts, and
has a positive test; a duplicate trace hash is refused; `world_draws`/`world_scope`
are recorded and compared; journal start/finish/wall time are recorded; and
`--rebuild-csv` repairs the table after a failed write instead of leaving no
recovery path.

Verification of the corrected real-file behaviour, run read-only against the
preserved logs: `conditions-c5694f53.txt` now resolves to rate 1 for
`run91-verify` and 0 for `run92-candidate`/`run93-control`; the T034 control
file to rate 1; run84's file to rate 0; the three traces' `verified` flags agree
with those rates in both directions (a deliberate mismatch is refused). Journal
spans: run84 131 s, run91 123 s, run92 132 s. A synthetic end-to-end sweep
covered 33 behaviours, all passing. The real store was not modified; the tool
refuses schema-1 records, so the orchestrator migrates them and regenerates the
table before the next record.

## Verification, migration and 16-session backfill

Fresh independent review `deleg_a77a1e43` passed schema 2 with no blocking
findings. Follow-up tests now also pin the verifier-off summary wording,
independent rejection-plus-rate-mismatch reasons, and malformed store rows
exiting 2 without a traceback. Final gate: **24 tracker tests and 8 frame-budget
tests pass**.

The three original records were migrated to schema 2 with the v1 store backed
up. Their comparisons now carry independent reasons and no FPS deltas; run91
also retains its workload mismatch. The CSV was rebuilt through
`--rebuild-csv`.

A separate extraction agent scanned the latest 16 runtime-bearing sessions:
36 run records, with citations and telemetry paths. Commit/journal/conditions
reconstruction made eight more runs importable. The orchestrator independently
built every record before appending, then imported run80, run81, run82, run83,
run88, run89, run90 and run90b. The store now has **11 schema-2 records**.
Run88 (12.513 mean world FPS) and run89 (11.279) are valid world runs; their
baselines remain inconclusive on workload. Run80-83 and run90/90b retain their
crash rejections. Six master-path runs have no defensible commit and run76's
438 MB trace is cumulative, so those were not imported.

All 11 records and the CSV were revalidated after migration/import: no
non-matched comparison has a numeric FPS delta.
