# Session 2026-12-05 — resume, and the drift control that prices the gap

Started from /resume at bddaf5a2; ended with run115 recorded, a ~17 ms regression named as
ours, and the next bisect queued. One doc commit (this log, TODO's T045, strategy's current
position). No code changed.

## What was done

- **/resume**: the three most recent logs, strategy, the tracker guide, TODO in full,
  closed-paths, parallel-development and the runtime queue read. All 26 worktrees checked one
  by one: every lane clean, every branch head equal to its origin, master 0/0 against origin,
  no `gta6*` unit active, no game or wine process running. No lane had an uncommitted diff.
- **The question put to the owner**: run run84's commit today to settle whether the ~24 ms
  between run84 (74.9 ms world median) and the current build (98.7) is code or environment.
- **The records were read first**: run115 vs run84 fails nothing — the tracker's own gate
  returns `matched-workload` (draws 0.99, submissions 0.88, copies 0.92, checked MB 1.02) —
  but run114 vs run84 fails on copies (1.75x) and checked MB (1.27x), and the traces already
  put the gap in copies ms/MB (0.62 → 0.78) and the prepare residual (41.7 → 58.3), not in
  protections (+2 ms). The launch went on the one question the records could not settle.
- **run115-run84-repro**: 72dce458 rebuilt today (fresh worktree, `--profile diag --features
  diagnostics`, exit 0 in 2m15s, SHA `3d697c55…eb2326`), run with run84's own switches
  (`VICTORY_EPOCH_VERIFY=0`, `RATE=0`, nothing else) and stopped at run84's point (2m0s,
  status 0, clean shutdown). Log: `2026-12-05-run115-drift-control.md`.
- **Result**: world mean 11.907 fps / median 12.4; frame mean 86.5 / **median 80.8** / p90
  102.4 over 15 samples. Against run84: **median +5.9 ms, mean FPS −9.84 %**.
- **Queue and tracker**: the runtime queue's entry moved to COMPLETE with the result;
  `run-dirs/performance.jsonl` / `.csv` carry `run115-run84-repro`.

## Decisions

- **The strategy's baseline stands.** run84's commit still reads 80.8 ms on today's box at
  matched workload, so the drift is ~6 ms (8 %), not 24. No re-baselining; TODO T000 is not
  reopened.
- **The ~17 ms is ours.** run115 80.8 against run110 97.4 (no fault book, rate 0 — the clean
  timing arm) and run114 98.7 at the same copies MB and the same stops.
- **Not the guard, and not coalescing.** Protections moved +4 ms with the heavier scene and
  then flat; and coalescing was already default-on at run84's commit (`watch.rs:4165`), so it
  cannot explain a gap between the two commits. The earlier "coalescing first" shortlist was
  recorded as wrong.
- **Where it sits** (run115 → run110): prepare residual 44.1 → 53.9, copy-back 19.5 → 22.5,
  copies 28.8 → 29.9 at 0.70 → 0.73 ms/MB, protections 34.7 → 35.5. The frame-account edges
  localise it: **present → first list call 2.1 → 6.3 ms** (run115 = run84's 2.1) and **last
  submission → present 12.9 → 15.4 (old build today) → 19.6 ms**. ~8.4 ms of the ~17 is
  outside the submission, at the frame's start and end.
- **Priority**: an ~17 ms per-frame regression is now the largest single lever — larger than
  the write journal (closed), the fill merge (closed) and the coalescing candidate (~5 ms).
  TODO T045 is opened for the bisect and put first in Selected work.

## Gates

- No code changed; no master gate was run for this commit. The last code-bearing merged-master
  gate remains T042's **587 passed / 2 failed / 43 ignored** at `6353cd00`, whose two failures
  are the recorded descriptor-exposure pair; nothing since then has touched code (docs and the
  two T043 merges, whose own gates are recorded in their logs).
- `python -I scripts/check_no_game_data.py` run over the files this commit touches: clean (no
  game data, no quoted shader bytes).

## Lanes at this save

Every worktree clean, every branch head equal to its origin; master = origin at `bddaf5a2` plus
this commit. No lane is in flight; no agent live. One worktree was added and is kept for the
next control runs: `LeoTux/worktrees/run115-run84-repro` (detached at `72dce458`, clean, diag
target built).

## Pending game-run tests (each needs its own explicit owner green light)

- **T045 bisect, arm 1 — generation walk off**: current master build with
  `VICTORY_GENERATION_WALK=0` (no new build if the exe is rebuilt from `7aeb15ad`), rate 0, no
  fault book, stop at run84's point; gate: whether present → first list call returns toward
  2.1 ms. Prices T006 (`8811dd32`) without a build.
- **T045 bisect, arms 2-4**: builds at T004 `31a3999f`, T008c `1b1e2b13`, and a T035/T039–T042
  point (`6353cd00`), same conditions, same stop; gate: the two frame-account edges and the
  residual, not the whole frame.
- **run113-t043-door** — `2e7cc13e`, candidate SHA `62c785a1…`, door ON
  (`run-dirs/leotux-t017/conditions-run113-t043-door.txt`); gate: a door resume or a refusal at
  the same scene and time. The net for T043's open edges; nothing in this session changes it.
- **run112-t043-control** — off-lock and coalescing both off, so the coalescing share (~5 ms,
  MIXED) is isolated; conditions not yet written; gate: the protection cycle and the frame at
  matched draws.
- **census re-run** — fresh master build with the mask wired (T008b/c/d), prints a real
  `dword-only A / B`; only if the journal is ever reopened (it is closed by measurement).
- **GUARD_BATCH measurement arm** — unset vs `=1`; wins only if protects fall by more than
  ~18x the faults added.
- **run103/run104** — `6d79d010`, SHA `c4ea5415…`, held; lower value after H2 was contradicted.
- **T038** — `421b2449`, SHA `ac484772…`; behind T017.
- **T011** — control `c5694f53` (SHA `7e00e02d…`), index `dde5b8d9`.
- **T010** — `3a42f6f1`, SHA `6545ed09…`; counter engagement only.

## Tracker

`run-dirs/performance.jsonl` (store), `run-dirs/performance.csv` (report); hashes and
conditions for every arm above live in the records and in the queue entries.

## docs/ files

`strategy.md` — Current position gains the drift control's result, the world-sample scope of
the baseline figures and the corrected arithmetic. `docs/knowledge-base/TODO.md` — T045 added
and first in Selected work; the index's issue-line column re-derived from the headings, and
T043/T044 given the index rows they were missing. Nothing in `docs/design.md` or the runtime
contract changed: this session measured, it did not alter behaviour.
