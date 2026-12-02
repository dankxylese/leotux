# Final /save — active-lane close, 2026-12-02

Owner asked to finish the close as per `/save`. This is a documentation-only
save. The runtime tree is `victory-7900xtx`. No game was launched, no runtime
approval was inferred, and no FPS/KEEP/REVERT claim was made.

The two older handoff logs, `2026-12-02-pause-handoff.md` and
`2026-12-02-save-t010-t034-t037-handoff.md`, are committed unchanged as
historical snapshots under the owner's current save request. Their instructions
to remain uncommitted applied to those earlier saves. Their lane states are
stale; the current state is this record, `2026-12-02-active-lanes-deterministic-close.md`,
`docs/knowledge-base/TODO.md`, and the external runtime queue.

## Stop-state snapshot

- Master at the gate and before this records commit:
  `7cb0f164407c0314636375f5d09d4810138b5ed0`, equal to `origin/master`.
- `delegate_task(action=list)` returned zero live subagents.
- No active `gta6*` unit and no cargo/rustc process existed at the snapshot.
- Every registered worktree listed below was clean, with no staged or unstaged
  change. Master had no tracked modification; its only untracked files were the
  two older handoffs and the `worktrees/` directory entry.
- This save adds no production, test, tracker or architectural change. No new
  implementation review is triggered by the documentation-only diff; the code
  verdicts remain the fresh reviews recorded below.

## Relevant current-master gate

The full prefixed diagnostic Windows-target serial gate was run on the exact
master above:

```sh
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1
```

Environment: title Wine prefix with native
`d3dcompiler_47/d3d12/d3d12core/dxgi`, `WINEDEBUG=-all`, RX 7800 XT selection,
`VKD3D_CONFIG=ignore_shared_fence`, the project Mesa cache,
`CARGO_BUILD_JOBS=2`, and `nice -n 19`. Full command and environment:
`run-dirs/review-gates/save-2026-12-02/master-7cb0f164-conditions.txt`.

Measured result over 602 tests: **557 passed, 3 failed, 42 ignored**. The three
failures exactly match the established runner-exposure baseline:

- `descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`
- `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`
- `titlewrite::tests::sites_are_not_written_into_the_source_tree`

There was no new named failure. This is not called a uniformly green suite.
Output: `run-dirs/review-gates/save-2026-12-02/master-7cb0f164-full-prefixed.log`.
The census guarded-page test passed in this gate; its older failure is not
reported as a current failure.

## Deterministic close already recorded

- T007 and T036 are closed. T008 remains analysis-only for its per-key compare
  and store-class censuses; no journal production or runtime request is queued.
- T037 is merged and closed. Final composed review PASSed at `2aca0f88`; its
  done contract has no separate runtime request. T034 carries the guard-refusal
  runtime evidence. The merged T037 worktrees were removed.
- T034, T035 and T010 are merged but remain open for their own runtime evidence.
- T011 remains on its reviewed branch pending the matched runtime A/B.
- No architectural constraint changed in this save, and no further `docs/`
  system-file update is required beyond these session records and the already
  updated tracker.

## Active lanes, exact HEADs and next gates

### T035 — whole-span epoch correctness, next runtime arm

- Merged on master; no dedicated active worktree remains.
- Deterministic evidence and both memory-model reviews are recorded in TODO.
- Candidate commit `842c52dca1baa3de9f348e4c3bd1625377ad2542`.
- Candidate `run-dirs/leotux-t035/candidate-victory-842c52dc.exe`, re-hashed at
  this save: `9461f6dfae4e3f1db423ae620a539025fe9c4ad625fb17fd03022f43b1ebe7e8`.
- Conditions `run-dirs/leotux-t035/conditions-842c52dc.txt`.
- Next gate: standalone `gta6-leotux-t035-epoch.service`, generation walk and
  refresh epochs on with rate-1 epoch verification. Require world engagement,
  clean exit, zero unhandled faults, zero whole-span/collection disagreements
  and zero descriptor losses. No timing verdict. Its earlier approval request
  timed out; it was not launched and still needs an immediate owner green light.

### T034 — off-lock guard refusal, runtime after T035

- Branch/worktree `worktrees/t034-guard-refusal`, HEAD
  `80648eaec63a45ad9469a7dcdb5a41ec767ab719`, clean and pushed.
- Integration worktree `worktrees/integ-t034-t035`, HEAD
  `2d5c38752d58f6ace952b23523a9c0e18ff827ae`, clean; full serial 547/0/42 and
  combined memory-model PASS are recorded at that integration.
- Candidate `run-dirs/leotux-t034/candidate-victory-2d5c3875.exe`, re-hashed:
  `7750adc9be85e26bf8d385609120622269e234c78c3912cc8b0d8666c7afc0d7`.
- Conditions `run-dirs/leotux-t034/conditions-2d5c3875.txt`.
- Next gate: `gta6-leotux-t034-guard.service` only after T035, with off-lock
  protection and rate-1 verification. Require world engagement, clean exit,
  zero unhandled faults, zero whole-span/collection disagreements and zero
  descriptor losses. Zero recoveries are an unexercised smoke. Separate owner
  green light required; no timing verdict.

### T010 — CBV alignment, counter-engagement runtime after T034

- Branch/worktree `worktrees/t010-cbv-alignment`, HEAD
  `1378e9289a7559603051b518dd9dc2daa56de214`, clean and pushed. Two descriptor-
  lifecycle reviews PASSed at this HEAD.
- Integration worktree `worktrees/integ-t010`, HEAD
  `3a42f6f11b73ea1b843d7100414145a8d56a4699`, clean; final integrated review
  PASSed at this HEAD.
- Detached historical RED worktree `worktrees/t010-tests-only-637`, HEAD
  `637859278e29943958bbb606b9e25e369b83ee66`, clean.
- Candidate `run-dirs/leotux-t010/candidate-victory-3a42f6f1.exe`, re-hashed:
  `6545ed099525afa243610a97ab6e74fc7e00d02ca53d11af3bccb8a212c83030`.
- Conditions `run-dirs/leotux-t010/conditions-3a42f6f1.txt`.
- Next gate: `gta6-leotux-t010-cbv.service` after T035/T034, with off-lock
  protection and rate-1 verification. Require world engagement, clean
  correctness counters and rescued > 0. Zero rescued is inconclusive, not a
  pass. Separate owner green light required; no timing verdict.

### T011 — CARDED range index, reviewed but unmerged

- Branch/worktree `worktrees/t011-carded-range-index`, HEAD
  `dde5b8d9fff53b531b8e2d46aed454d27a587cf2`, clean and pushed.
- Deterministic gate: 552 passed, 0 failed, 42 ignored.
- Candidate `run-dirs/leotux-t011/candidate-victory-dde5b8d9.exe`, re-hashed:
  `9e087f3accaf55dc93b84ec246f2659400774b449fadb13372dbd644ac584c28`.
- Control `run-dirs/leotux-t017/candidate-victory-c5694f53.exe`, re-hashed:
  `7e00e02d4f94ed3c018df763045166542fb181629bcf712e2185d95ad57ea395`.
- Conditions `run-dirs/leotux-t011/conditions-dde5b8d9.txt`.
- Next gates: control unit first, then index unit, each with its own immediate
  owner green light. Both use generation walk on, epoch verification off and
  FETCH_CHECK on. Require matched workload, world engagement, zero faults/
  upcheck mismatches/descriptor losses, scanned/visited engagement and copied
  parity before any frame or submit-lane verdict. Record both with
  `scripts/track_run.py`.

## Other retained worktree

`/home/manse/A.Projects/GTA6-Emulation/worktrees/coalesce-reland`, HEAD
`ffec76441537be333751c726750b6b9b9e29e2a2`, is clean and intentionally
retained as tests-only historical work. It has no uncommitted file and no new
runtime request.

## Tracker stores and remaining approvals

- Ticket tracker: `docs/knowledge-base/TODO.md`; T037 is closed and removed from
  the active queue. T034, T035, T010 and T011 remain open as documented.
- Runtime queue: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`.
  It records T037 COMPLETE and the T035, T034, T010 and T011 runtime requests.
- Performance stores: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.jsonl`
  and `performance.csv`.
- T017 remains blocked on T034/T035 runtime correctness. T037 is no longer a
  blocker. No other queued ticket was started during this close.
- Every queued runtime request is still unapproved. A queue entry, candidate,
  clean deterministic gate or this save is never launch approval. Each future
  launch needs its own explicit owner green light immediately beforehand and a
  `track_run.py` report afterward.

## Final merged-lane housekeeping

After the initial records commit, the owner asked to continue the close. The
following worktrees were re-checked with all untracked files shown, found clean,
and removed without force:

- `worktrees/integ-t010`
- `worktrees/integ-t034-t035`
- `worktrees/t010-cbv-alignment`
- `worktrees/t010-tests-only-637`
- `worktrees/t034-guard-refusal`

Their local merged branch references `integ/t010`, `integ/t034-t035`,
`leotux-t010-cbv-alignment` and `leotux-t034-guard-refusal` were deleted with
`git branch -d`. The remote branches and all commits remain; the candidate
binaries and conditions live outside Git and were not touched.

Only two non-master worktrees remain: T011's clean, unmerged
`worktrees/t011-carded-range-index` at `dde5b8d9`, and the intentionally retained
clean historical `/home/manse/A.Projects/GTA6-Emulation/worktrees/coalesce-reland`
at `ffec7644`. No game or build process was started. This addendum is
documentation-only, so the measured master gate above remains the relevant code
gate.
