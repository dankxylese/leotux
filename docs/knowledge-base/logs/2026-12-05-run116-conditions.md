# Session 2026-12-05 (second) — T045 arm 1: the generation walk priced in one run

Started from `/resume` at `4b543aea` (master = origin, 0/0). Ended with run116 authored, reviewed five
times and queued; no code changed, no launch, no commit yet.

## What was done

- **/resume** restored: three most recent logs, `strategy.md`, the tracker guide, TODO in full,
  closed-paths, parallel-development and the runtime queue read; 26 worktrees checked one by one
  (every lane clean, every head equal to its origin, no `gta6*` unit, no Wine or game process). The
  only non-clean line is the pre-existing `?? worktrees/` container directory.
- **Arm 1 redesigned before authoring.** T045's first arm was queued as "the current build with
  `VICTORY_GENERATION_WALK=0`", compared across builds. `VICTORY_GENERATION_WALK` is read through
  `crate::toggled!` and `ab::bit` matches any name in `VICTORY_AB`, so one run can hold both sides:
  `VICTORY_AB=15,VICTORY_GENERATION_WALK` alternates the collector off/on every 15 s in the same
  process and scene. That makes the ticket's own "no arm's scene difference can pose as a commit"
  structural rather than a workload gate, and needs no build (candidate `7aeb15ad`, run114's binary).
- **Conditions authored** (lane agent) at
  `run-dirs/leotux-t045/conditions-run116-t045-walk-ab.txt` (527 lines) with rationale
  `run-dirs/fleet/run116-conditions-rationale.md`. Candidate re-hashed at authoring and again here:
  SHA-256 `fc3f791e…5ba0`, 17,166,336 B.
- **Five independent review rounds**, each with a fresh verifier, each verdict acted on:
  1. FAIL — the stop instruction was the warm-load figure (~85 s short on this arm's cold library);
     an environment gate expected nine `VICTORY_` lines a correct launch cannot produce (run114's
     eight include the two fault-book variables this arm drops); the epoch gate named the `/proc`
     capture as authoritative although launcher `defaults` never appear there; rows (a)/(c)/(e)
     overlapped under first-match-wins; the same-sign rule lived outside the rows; one sentence
     mis-described edge 2.
  2. FAIL — the repair left (a) and (e) both matching the modal "one edge moved, the other flat"
     table, whose remedies are opposite (cancel the `8811dd32` arm vs order the bisect).
  3. FAIL — the copies-ms qualifier added to close that was not decidable (no sign convention, no
     bucketing, no per-pair rule, no magnitude floor) and selected the confounded configuration.
  4. FAIL — same qualifier: its scope was contested between the two documents and, under the file's
     only defined sign convention, it refused the clean case (§9's own "the OFF side copies more and
     the tail still falls").
  5. **PASS WITH NOTES, cosmetic only** — after the qualifier was removed on the design ground that
     copy volume is downstream of the switch being flipped (every difference it shows is already
     T006's cost, so the figure is a required reported diagnostic, not a validity gate). The 16-cell
     partition was checked exclusive and total, twice, mechanically.
- **Queue**: `run-dirs/review-queue/queue.md` gains an AWAITING OWNER GREEN LIGHT entry for
  `run116-t045-walk-ab` with candidate, conditions, arm, gates, the diagnostics-only limits and the
  known cold-cache wall. The entry is not approval.

## Decisions

- **Arm 1 is an in-band A/B, not a cross-build comparison.** The switch is `toggled!`; naming it in
  `VICTORY_AB` stops it reading its own variable, so the ON side is the phase bit. One factor by
  construction.
- **`VICTORY_REFRESH_EPOCH=1` is a gate, not a default to trust.** `collecting()` is
  `generation_walk() && summarised()`, and `summarised()` is `epoch() || verifying()`; with the epoch
  off and verification at 0 both phases are identical and the arm would read a clean null. The trace's
  epochs line is the witness because the `/proc` capture cannot show a launcher default (measured: no
  `REFRESH_EPOCH` line in run110/111/114's environ files).
- **The copies-ms figure is a diagnostic, never a gate.** Copy volume is decided by the walk's own
  filter, so any change it shows is the mechanism under test; a sign test refused the clean case and
  admitted the confounded one, and none of its terms was decidable from the prints.
- **Reading rows (a)-(e) partition on two per-edge verdicts** (toward ≤ -2 ms in every surviving pair
  / worse / flat ±1 / mixed), with (d) the gate and (e) the complement. The 2 ms threshold sits near
  the measured 3.0/4.3 ms phase noise floor; a 17 ms effect reads cleanly, a 2-4 ms one may land in
  (e), and that is the intended conservative outcome.
- **The 15 s phase length is arithmetic, not taste**: 75 s of window less a 15 s worst-case boundary
  offset is 4 complete phases = 2 independent pairs; 20 s gives 1 pair and run110's own 20 s A/B shows
  exactly that.

## Gates

- No code changed; no master gate was run for this work. The last code-bearing merged-master gate
  remains T042's **587 passed / 2 failed / 43 ignored** at `6353cd00` (the recorded descriptor
  exposure pair); the T043 merges carry their own gates in their logs.
- `python -I scripts/check_no_game_data.py` run over every file this session touches (conditions,
  rationale, queue, this log, TODO): clean.
- Tracker parse of the conditions file measured `(0, 'run116-t045-walk-ab')`; the label is cosmetic
  (§6 explains why it differs from run110/114/115's `(0, None)`) and cannot alter a record.

## Lanes at this save

Every worktree clean, every branch head equal to its origin; master = origin at `4b543aea` plus this
commit. No lane in flight, no agent live. `LeoTux/worktrees/run115-run84-repro` is kept detached at
`72dce458` with the diag target built, for the next control runs.

## Pending game-run tests (each needs its own explicit owner green light)

- **run116-t045-walk-ab** — candidate `7aeb15ad`, SHA-256 `fc3f791e…5ba0`, conditions written and
  reviewed (final verdict PASS WITH NOTES, cosmetic only); no new build. Gate: the launch itself,
  then the arm's own §8 gates and rows (a)-(e). No blocker — held only for the owner's green light.
- **T045 arms 2-4** — builds at T004 `31a3999f`, T008c `1b1e2b13`, T039–T042 `6353cd00`, same
  conditions and stop; each needs a build, conditions and its own green light. No blocker.
- **run113-t043-door** — `2e7cc13e`, SHA `62c785a1…`, door ON, conditions reviewed; gate: a door
  resume (the fault book's `Open` note) or a refusal at the same scene and time.
- **run112-t043-control** — off-lock and coalescing both off; conditions not yet written; gate: the
  protection cycle and the frame at matched draws.
- **T010** — `3a42f6f1`, SHA `6545ed09…`; counter engagement only (rescued > 0, zero is inconclusive).
- **T038** — `421b2449`, SHA `ac484772…`; diagnostics, behind T017.
- **T011** — control `c5694f53` (SHA `7e00e02d…`), index `dde5b8d9`; blocked on T038.
- **run103/run104** — `6d79d010`, held; lower value after H2 was contradicted.
- **census re-run** — fresh master build with the mask wired; only if the journal is ever reopened
  (it is closed by measurement).
- **GUARD_BATCH measurement arm** — unset vs `=1`; wins only if protects fall by more than ~18x the
  faults added.

## Tracker

No run recorded this session. `run-dirs/performance.jsonl` still ends at `run115-run84-repro` (32
records).

## docs/ files

`docs/knowledge-base/TODO.md` — T045 gains the arm-1 update (in-band shape, the two findings, the
final verdict, the queue). `strategy.md` unchanged: nothing measured. No `docs/design.md` or runtime
contract change.
