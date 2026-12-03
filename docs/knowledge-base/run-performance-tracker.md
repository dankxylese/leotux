# Run performance tracker

Every run gets one immutable record keyed by run name. The committed tool is
`scripts/track_run.py` (schema version 2); run data stays outside Git at:

- `/home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.jsonl` — full
  append-only records, one JSON object per run;
- `/home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.csv` — flat table
  regenerated from those records after every accepted record, and on request
  with `--rebuild-csv`.

A duplicate run name, and a trace already recorded under another name, are both
refused rather than silently double-counted. Do not rename a rerun to evade
that check: preserve a new run's own unit and trace. `--allow-retrace` exists
only for a deliberate re-record of the same trace.

## Record after every run

Export the unit's journal first, then invoke the tracker with the run's exact
inputs. For example:

```
python -I scripts/track_run.py \
  --run run92-offlock0 \
  --unit gta6-leotux-run92-offlock0.service \
  --repo /home/manse/A.Projects/GTA6-Emulation/LeoTux \
  --commit c5694f53 \
  --trace /home/manse/A.Projects/GTA6-Emulation/run-dirs/leotux-t017/run92-offlock0-trace.log \
  --journal /home/manse/A.Projects/GTA6-Emulation/run-dirs/leotux-t017/run92-offlock0-journal.log \
  --launcher-log /home/manse/A.Projects/GTA6-Emulation/run-dirs/leotux-t017/run92-offlock0.log \
  --conditions /home/manse/A.Projects/GTA6-Emulation/run-dirs/leotux-t017/conditions-t034-offlock-control.txt \
  --candidate /home/manse/A.Projects/GTA6-Emulation/run-dirs/leotux-t017/candidate-victory-c5694f53.exe \
  --baseline run84 \
  --store /home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.jsonl \
  --csv /home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.csv
```

Relay its stdout to the user after every run. `--baseline` is optional; without
it the run is recorded without a comparison. The tool resolves the full Git
commit itself and hashes the candidate and trace when supplied.

Exit 0 means the record was appended and the table regenerated; exit 2 means
nothing was recorded and the reason is on stderr. One case leaves the store one
record ahead of the table: the JSONL append is fsynced before the table is
written, so a failure in between prints the repair command. Run it, do not
hand-edit either file:

```
python -I scripts/track_run.py --rebuild-csv --store S --csv V
```

`--rebuild-csv` reads the store and rewrites the table from it; it records
nothing and refuses a store whose records are not the current schema version.

## Verification rate: which arm, and how it is confirmed

`VICTORY_EPOCH_VERIFY` / `VICTORY_EPOCH_VERIFY_RATE` are read the way the
runtime reads them (`watch::verifying`, `watch::verify_rate`):

- `VICTORY_EPOCH_VERIFY` absent or `0` — verification off, **rate 0**, whatever
  `VICTORY_EPOCH_VERIFY_RATE` says. The switch wins; the rate is never consulted.
- switch on and the rate parses above zero — that rate.
- switch on and the rate is absent, unparsable or zero — **256**, the runtime's
  default.

A conditions file may hold several arms: the T017 brief lists `run91-verify:`
and `run92-candidate:` on separate lines, and a T034 control file lists only the
one switch that changed plus an `Unchanged:` block. The tool groups consecutive
assignment lines into blocks, labels each block from the text before its first
assignment, and selects the block whose label names the run being recorded (a
whole token, so `run92` does not match `run92-candidate`). It refuses — exit 2,
nothing recorded — when:

- no block names a verification switch at all (there is nothing to read;
  guessing 0 is how a rate-1 run was once recorded as unverified);
- the blocks it can choose from disagree on the effective rate and none is
  labelled for this run;
- one block sets a switch twice to different values.

Blocks that agree are not ambiguous: several arms at the same rate resolve.

The rate is then confirmed against the trace's own flag, `refresh epochs per
frame (VICTORY_REFRESH_EPOCH=1, verified N)`. All-zero flags with a rate above
zero, or a non-zero flag with rate 0, is a contradiction: exit 2, nothing
recorded. A trace with no such field (older binaries) records
`verification.trace_verified: null` instead of a claim.

## Metrics, gates and results

`world mean FPS` is the arithmetic mean of the FPS values in telemetry samples
with at least `--world-draws` draws (default 500); the record stores that
threshold as `world_draws` and `world_scope`. The record also contains median
FPS, mean/median/p90 frame time, sample count, all-sample equivalents and
workload medians. Mean FPS is not `1000 / mean frame ms` and does not replace
the frame-time distribution.

`result` is one value, gated in this order (first match wins):

| result | gate |
| --- | --- |
| `rejected-crash` | journal exit status other than 0, a `Failed with result` line, or any unhandled fault in the launcher log |
| `rejected-unclean-exit` | no `title suspended; ending the title` in the trace, i.e. the title never ended (a non-zero status is already `rejected-crash`) |
| `rejected-correctness` | any generation-verifier disagreement, or any descriptor record loss warning |
| `rejected-no-world` | no telemetry sample reached the draws floor |
| `valid-world-run` | none of the above |

`exit.clean_shutdown`, `exit.status` and `exit.result` are all stored and all
appear in the table, so validity can be audited without re-reading the logs. A
missing exit line in an exported journal stays `status: null`; clean-shutdown
evidence is never rewritten into a status of 0.

`exit.started_at` / `exit.finished_at` / `exit.wall_seconds` come from the
journal's own timestamps (first `Started` line to last stamped line). A journal
with no `Started` line records no wall time rather than an invented one.

`verification.descriptor_record_loss_warnings` counts `watch::lost` lines for
the three descriptor record classes (`descriptor record`,
`descriptor render target record`, `descriptor depth record`) — the classes the
run briefs require to be zero. Other loss classes (`descriptor copy`, shader
writes, host copies) are not counted, which is why the field is named for
warnings of those three.

`VICTORY_UPCOPY_CHECK` mismatches are **not** included in the tracker's result
gate. When a run's conditions require zero older-value overwrites, at-rest
CPU/GPU differences or stale copies, audit those lines separately before
accepting the run. A `valid-world-run` label can therefore coexist with a
custom upcheck rejection, as Run102 demonstrated; never use the tracker label
alone to clear such an arm.

## Comparisons: reasons first, numbers last

Every gate is evaluated independently and recorded in `comparison.reasons`:

| reason | meaning |
| --- | --- |
| `current-<result>` | the current run is not `valid-world-run` |
| `baseline-<result>` | the baseline run is not `valid-world-run` |
| `verification-mismatch` | the two runs' effective verification rates differ |
| `world-threshold-mismatch` | the two runs used different `--world-draws` |
| `insufficient-world-samples` | either run has fewer than five world samples |
| `workload-mismatch` | any workload ratio is missing or outside 0.80–1.25 |

`verdict` is `matched-workload` only when `reasons` is empty;
`incomparable` when any result/verification/threshold reason is present;
`inconclusive-workload` when only sample count or workload differs.

`fps_mean_delta`, `fps_mean_delta_percent` and `frame_ms_median_delta` are
**null unless the verdict is `matched-workload`**. A rejected run and a rate-1
run paired against a verification-off baseline therefore carry no delta at all:
the numbers that used to sit next to `rejected-current` (`-24.3%` and `-14.1%`
for run91/run92 against run84) are exactly the numbers that get quoted without
the rejection. Workload ratios are still recorded — they are diagnostics, not
claims — together with `baseline_verification_rate` and `baseline_world_draws`
so a comparison states what it was made against.

`run84` is not a legal timing baseline for a `VICTORY_EPOCH_VERIFY=1` arm: the
verifier did not exist in that candidate, and full verification is work the
baseline never did. The tool now says so instead of printing a delta.

## Initial real records

- run84, commit `72dce458fb514741b1d0027ee6e584105b041ef7`: valid baseline,
  world mean 13.206 FPS, median 13.350 FPS, 16 samples, verification rate 0,
  clean shutdown with no failure record, journal 07:33:04 → 07:35:15Z.
- run91-verify, commit `c5694f53ae721ecf907328215cf6819c1bfd5978`: world mean
  9.992 FPS, 12 samples, rejected-crash (status 5, one unhandled fault,
  verification rate 1). Its FPS is not a T017 timing result.
- run92-offlock0, the same candidate: world mean 11.350 FPS, median 11.800 FPS,
  16 samples, rejected-correctness (one generation-verifier disagreement,
  verification rate 1). Useful T034 control evidence, not a timing pass.

Neither run91 nor run92 carries a comparison delta: both are rejected, and both
were recorded against a verification-off baseline.

## Migrating a schema-1 store

The tool reads and writes schema version 2 only, and refuses a store at any
other version with the line number and run name. Per record:

- `schema_version`: 1 → 2.
- add `world_draws: 500` and `world_scope: "world.draws>=500"` (all three
  records were made with the default floor).
- `verification.descriptor_record_losses` → `verification.descriptor_record_loss_warnings`,
  same value.
- `verification`: add `trace_verified` — `true` when the trace's `verified N`
  flag agrees with the recorded rate, `null` when the trace has no such field —
  and `conditions_arm`, the arm label the rate came from, or `null` for a
  single-arm file.
- `exit`: add `started_at`, `finished_at`, `wall_seconds` from the journal.
- `comparison`: replace the single `verdict` with `reasons`, add
  `baseline_verification_rate`, `baseline_world_draws`,
  `current_verification_rate`, `current_world_draws`, and set the three delta
  fields to `null` unless the reasons are empty and the verdict is
  `matched-workload`. Schema-1 `rejected-current`, `rejected-baseline` and
  `incomparable-verification` become `incomparable` plus the matching reasons.
- regenerate the table with `--rebuild-csv`; do not hand-edit the CSV.

No `result` value changes in that migration. Only the comparison block and the
additive fields do.

Tests: `python -I tests/test_track_run.py` (24 tests) and
`python -I tests/test_frame_budget.py` (8 tests).
