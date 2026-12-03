# /save — Run102 rejection, T004/T008a deterministic work, 2026-12-03

## Stop state

- `delegate_task(action=list)`: zero live subagents. No active `gta6*` service
  and no cargo/rustc process exists.
- Master is `6d79d010b7d4db2333c6aaa7a244f2ed3c258bf0`, equal to
  `origin/master`. Its uncommitted changes are documentation only: TODO,
  closed-paths, the run-performance tracker, the Run101/Run102 logs and this
  handoff. The untracked `worktrees/` entry is a container, not a code diff.
- T004 and T008a each have one modified lane log, documentation only. No lane
  has uncommitted production or test code. The interrupted T004 flush mutation
  was restored and its control passed again.
- External runtime queue: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`.
  Performance store: `run-dirs/performance.jsonl` and `performance.csv`,
  recorded through run102-t017-verify.
- No game was launched after run102. Run105 is review-FAIL and its conditions
  are marked DO NOT LAUNCH. Run103/104 and every later runtime arm are held.

## Runtime outcomes and strategic position

Run101-t034-t042-attempts used reviewed `2a9d99c0` and was a valid world run:
15 samples, clean shutdown, zero unhandled faults, whole-span/collection
disagreements and descriptor losses. Off-lock telemetry engaged and seven fault
books were preserved. T034's correctness gate passed. T042 is runtime-passed
and unmerged; its attempt capture did not engage because no tail decline occurred.
The owner's ~4-FPS-below-best observation was rate-1 diagnostics, not timing.

Run102-t017-verify used reviewed `6d79d010`, SHA-256
`c4ea54156d45eba86b12784f59a7f51422b4650e9ecbb83c26d5c13700a4a249`.
The generic tracker records valid-world-run: seven samples, clean shutdown,
zero unhandled faults, whole-span/collection disagreements and descriptor
losses, and eight fault books. The required upcheck gate nevertheless rejects
correctness: 31 nonzero lines begin at frame 6743, with card/CPU-side divergence
and at-rest differences. The tracker does not count upcheck mismatches, so its
label is not the T017 verdict. The owner's 0-4 FPS/hanging report and the
recorded 0.300 median FPS are diagnostic-only, not a T006 timing result.

The caught-between fixture went from 12/12 wrong with FETCH_CHECK=0 to 0/12
wrong with FETCH_CHECK=1. A later review established that run102 used stage 2
with RELAY_COPY unset, so the torn check was never constructed there. The
fixture convicts its own configuration, not run102's producer. Run105's proposed
RELAY=1/RELAY_COPY=1 would create then repair a different mechanism; its flat
zero-upcheck gate and fault-book windows were invalid too. The producer remains
unidentified and T006 is acquitted only in the observed population. No FPS,
KEEP or REVERT claim follows.

T009 is closed as a measured NO-GO: CBV alignment makes only 18 fills/frame
(0.7%) eligible before source adjacency, too small to justify a merge or another
run. T004 has deterministic GREEN but no runtime candidate. T008a has a review
FAIL on evidence coverage, not a demonstrated code defect. No structural 30 FPS
candidate has earned a timing result yet.

## Active lanes, exact states and next gates

- Master `6d79d010`: documentation-only changes named above. Next: commit this
  handoff after owner approval, then finish T004's remaining deterministic
  gates, T008a's evidence corrections and the Run102 instrument redesign.
- `worktrees/t004-fine-readiness`, branch `leotux-t004-fine-readiness`, HEAD
  `2ea9f51d8224b0571b5f8b1b4df80ad0bfcb9ad9`, pushed. State: GREEN, review
  pending; only its lane log is modified. All six discriminating tests and all
  nine controls pass; full serial 568/3/43 has exactly the established failures.
  Epoch, prefix-join and flush-resolution mutations were killed and the restored
  flush control passed. Next: catch-unwind and resolve_all mutations, switch
  control and an independent verdict. No runtime candidate or benefit is claimed.
- `worktrees/t008-journal-census`, branch `leotux-t008-journal-census`, HEAD
  `d845933b0a323ea7916b39802d25a31ef630086e`, production `7a467cc4`, pushed.
  State: REVIEW-FAIL, unmerged; only its lane log is modified. Host tests 13/13,
  marker/cache round-trips GREEN, full serial 564/3/43 with exactly the
  established failures. Semantic's 47 image-atomic and one d16 failures
  reproduce on master. Next: derive store coverage from actual Lower::buffer
  match arms, run the correct index-3 class mutation with restore, and obtain
  another independent verdict. T008b/c/d and journal production wait.
- `worktrees/t042-decline-attempts`: clean and pushed at `2a9d99c0`;
  runtime-passed, unmerged. Next: sequential integration and merged-master gate,
  not another run.
- `worktrees/t041-terminal-decline`: clean and pushed at `803450d9`. Run100
  rejected; do not relaunch that binary.
- `worktrees/t040-note-window`: clean and pushed at `86de421b`. Run99 rejected;
  do not relaunch.
- `worktrees/t039-epoch-clear-provenance`: clean and pushed at `98b821b1`.
  Run97 rejected; do not relaunch.
- `worktrees/integ-t034-t039-faultbook`: clean and pushed at `31641b2f`. Run98
  rejected on a class=note disagreement; do not relaunch.
- `worktrees/integ-t034-t037-run95`: clean at `2aca0f88`. Run96 rejected on a
  whole-span disagreement; do not relaunch.
- `worktrees/t011-carded-range-index`: clean and pushed at `dde5b8d9`.
  Reviewed, unmerged and blocked behind T017/T038.
- `worktrees/t009-fill-batch`: clean at `6d79d010`; T009 is closed. Remove the
  worktree during the next housekeeping pass.
- `/home/manse/A.Projects/GTA6-Emulation/worktrees/coalesce-reland`: clean at
  `ffec7644`, retained tests-only history with no runtime request.

## Save gates

This is a documentation-only main tree, so the `/save` documentation-only rule
skips a new code-review fan-out and full test-suite rerun. Existing lane evidence
is listed separately; no lane is signed off by the author alone.

Master Python/static gates:

- Preflight + dashboard: **161 passed, 1 skipped, 54 subtests passed**
  (`run-dirs/review-gates/save-2026-12-03-run102/preflight-dashboard.log`).
- `track_run`: **24 passed**; `frame_budget`: **12 passed**; `i18n_index`:
  **9 passed**; CI registration: **14 passed** (same directory).
- `compileall`, `make_game.py --help`, `git diff --check` and
  `scripts/check_no_game_data.py` pass (`static.log`).
- Documentation baseline: **4 failed, 17 passed, 11 subtests passed**
  (`docs-baseline.log`). The failures are exactly the established 13 items:
  six links (dev-tools anchor, missing RX9070GRE.txt, two Arabic README anchors
  and two scarlight template targets), two duplicate docs/README rows
  (`strand_grooms`, `ped_catalogues`), four stale backticked paths in the
  2026-11-26 fork-findings log, and `tools/replace_retry.py` missing from
  runtime.yml's path filter via `tools/rdna2spirv.py`. The new T004 lane-log
  path failure was corrected to the external findings path and is gone.

Lane-specific deterministic evidence:

- T004: 15/15 focused tests; full prefixed serial **568/3/43** with exactly the
  established runner-exposure failures. Three discriminating mutations killed.
  `cargo fmt --check` was unavailable because the pinned toolchain lacks the
  rustfmt component; nothing was installed.
- T008a: host 13/13; full prefixed serial **564/3/43** with exactly the same
  baseline. FORMAT and MAGIC mutations killed; restored pair 2/2. The earlier
  class-word mutation was invalid evidence (it changed `at`), now explicitly
  marked pending rather than claimed. Semantic's two failing files reproduce
  on unmodified master (47 image-atomic and one d16). The attempted Linux
  workspace command fails in pre-existing Windows-only loader code and is not
  treated as a valid gate.

## Pending game-run tests

Every corrected/new candidate and every later arm needs its own explicit owner
green light immediately before launch, unless separately pre-authorized. A queue
entry is not approval.

- **T017 run103-t017-candidate / run104-t017-control:** candidate
  `6d79d010b7d4db2333c6aaa7a244f2ed3c258bf0`,
  `run-dirs/leotux-t017/candidate-victory-6d79d010.exe`, SHA-256
  `c4ea54156d45eba86b12784f59a7f51422b4650e9ecbb83c26d5c13700a4a249`;
  conditions `run-dirs/leotux-t017/conditions-6d79d010.txt`. Both are blocked
  by run102's upcheck rejection. Their next gate is a corrected/reviewed
  correctness arm and a fresh green light for each launch.
- **Run105-t017-fetchcheck:** rejected draft on the same candidate/hash. Its
  conditions are marked DO NOT LAUNCH. Next: written instrument/population
  design with scene coverage, per-class divergence ledgers, torn::STATS
  interpretation and reproducibility, then independent review and a separate
  green light. The current draft must not be reused.
- **T038:** candidate `421b2449ea923f3c6edc769c46c893af951aa68a`,
  `run-dirs/leotux-t038/candidate-victory-421b2449.exe`, SHA-256
  `ac4847726c939b02836a2fa9412a143540e303b4b6556cbc083b9b9739d02406`;
  conditions `run-dirs/leotux-t038/conditions-421b2449.txt`. Needs clean world
  engagement, zero faults/upcopy/whole-span/collection/descriptor failures and
  non-zero FETCH_CHECK engagement. Diagnostics only; blocked by T017 and needs
  explicit approval when free.
- **T011 control:** `c5694f53ae721ecf907328215cf6819c1bfd5978`,
  `run-dirs/leotux-t017/candidate-victory-c5694f53.exe`, SHA-256
  `7e00e02d4f94ed3c018df763045166542fb181629bcf712e2185d95ad57ea395`.
  **T011 index:** `dde5b8d9fff53b531b8e2d46aed454d27a587cf2`,
  `run-dirs/leotux-t011/candidate-victory-dde5b8d9.exe`, SHA-256
  `9e087f3accaf55dc93b84ec246f2659400774b449fadb13372dbd644ac584c28`.
  Conditions `run-dirs/leotux-t011/conditions-dde5b8d9.txt`. Both use generation
  walk on, epoch verification off and FETCH_CHECK=0. Run control then index after
  T038; require clean world engagement, zero faults/upcheck
  mismatches/descriptor losses, mechanism engagement and copied parity before
  matched timing. Each arm needs its own green light.
- **T010:** candidate `3a42f6f11b73ea1b843d7100414145a8d56a4699`,
  `run-dirs/leotux-t010/candidate-victory-3a42f6f1.exe`, SHA-256
  `6545ed099525afa243610a97ab6e74fc7e00d02ca53d11af3bccb8a212c83030`;
  conditions `run-dirs/leotux-t010/conditions-3a42f6f1.txt`. Needs clean world
  engagement, zero faults/disagreements/descriptor losses and rescued > 0. Zero
  rescued is inconclusive. Blocked behind T038/T011; explicit approval required.

No architectural constraint changed beyond T009's documented closure and the
tracker's explicit warning that custom upcheck gates need separate audit.
Proposed commit: documentation only — the main-tree TODO/closed-paths/tracker,
Run101/Run102 logs and this handoff, plus the T004 and T008a lane-log updates.
Push each commit immediately under the standing rule.
