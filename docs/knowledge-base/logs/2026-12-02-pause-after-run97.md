# /save — pause after run97, 2026-12-02

Owner asked for a pause after the run97 investigation. This is a documentation-only
save. No game was launched during the save, no runtime approval was inferred, and
no FPS/KEEP/REVERT claim was made. All runtime work is paused.

## Stop-state snapshot

- `delegate_task(action=list)` returned zero live subagents.
- No active `gta6*` service and no cargo/rustc process exists at the snapshot.
- Master is `421b2449ea923f3c6edc769c46c893af951aa68a`, equal to `origin/master`.
- Master has 49 modified tracked files (371 insertions, 242 deletions), no staged
  change, four earlier untracked run logs, this handoff log, and the untracked
  `worktrees/` directory entry. Exact paths and stat:
  `run-dirs/review-gates/pause-2026-12-02/master-status.txt`; worktree list:
  `run-dirs/review-gates/pause-2026-12-02/worktrees.txt`.
- The main-tree diff overlaps but is not identical to the clean, pushed
  `save/2026-12-02` branch. Do not reset or blindly reapply it.

## Runtime work completed before the pause

### Run94 — T035 passed and is closed

`run94-t035-epoch` (842c52dc) reached 16 world samples with a clean shutdown,
zero unhandled faults, zero whole-span or collection disagreements and zero
descriptor-record loss warnings. Generation walk, refresh epochs and rate-1
verification were confirmed. The tracker recorded `valid-world-run`. T035 is
closed. The user's 4-5 FPS-lower observation and the stored rate-1 telemetry are
not a timing verdict.

### Run95 — T034 crashed; the first mechanism was rejected

`run95-t034-guard` (2d5c3875) reached nine world samples, then exited 5 at title
image `+0x1d9f06` on a read-only write to `0x8e619308`. Zero verifier
disagreements and descriptor losses. The tracker recorded `rejected-crash`.
The initial `regions_of` partial-success theory and its foreign-section RED were
independently rejected. The candidate also predated T037.

### Run96 — no protection crash, but one whole-span disagreement

Corrected candidate 2aca0f88 (T034+T035+T010+T037, no T038) was built and its
T037 focused pair passed 2/2. `run96-t034-t037-guard` closed normally with 15
world samples, zero unhandled faults and zero descriptor losses, but one whole-
span disagreement. T035's fail-closed path withheld the clean answer and took
the ordinary copy. The tracker recorded `rejected-correctness`. T010's rescue
counter engaged (521.8/frame, zero left null), but this rejected run closes
nothing and gives no timing verdict.

T039 was then implemented test-first: behavior-preserving clear-site and test
seams, seven intended RED cases with three green controls, focused GREEN 10/10,
and full prefixed serial 564/3/42 with exactly the established three failures.
Two independent memory-model reviews PASSed at 86da4dde. T039 captures the exact
PUBLISHED/BESIDE words and lock-free last-clear provenance without changing the
epoch counter, fail-closed return, collector, refresh decisions or zero-
disagreement gate.

### Run97 — T039 quiet, but a different wide-store crash

`run97-t034-t039-guard` (98b821b1, 2aca0f88 plus T039, no T038) reached ten world
samples with zero whole-span/collection disagreements and zero descriptor losses,
then exited 5 at title image `+0x35a4a82` on a 32-byte store to `0x8e646f58`.
The tracker recorded `rejected-crash`. There was no epoch premise lapse to
classify and no evidence of T039 involvement. Rate-1 and T039 overhead make all
timing observations non-comparative.

The disassembly and independent pause review are preserved at:

- `leonida-reviews/run97-wide-store-dig.md`
- `leonida-reviews/run97-wide-store-verify.md`

The verified conclusion is narrow: a guard-side decline is established, but the
protection author, exact gate and whether there is a layer defect are not. The
reported read-write state is a later observation. The proposed two-view fixture
is setup-invalid and must not be used. No source change is justified by the
current evidence.

Next runtime gate, only on a future approved T034 candidate:

- `VICTORY_FAULT_BOOK=<new output path>`
- `VICTORY_FAULT_BOOK_AT=545,550,555`
- Preserve Taken/Asked/Alias/Fault/Open evidence for block `0x8e64`.
- Do not relaunch 98b821b1 and do not treat run96 as a clean performance control.
- Obtain a fresh owner green light immediately before that launch.

## Relevant master gate

Exact master `421b2449ea923f3c6edc769c46c893af951aa68a`:

- Full prefixed diagnostic Windows-target serial:
  `run-dirs/review-gates/pause-2026-12-02/master-421b2449-full-prefixed.log`.
  Result: **562 passed, 3 failed, 43 ignored**. The failures are exactly the
  established runner-exposure baseline:
  - `descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`
  - `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`
  - `titlewrite::tests::sites_are_not_written_into_the_source_tree`
  No new named failure appeared; this is not called a uniformly green suite.
- `test_make_game_preflight.py`: **95 passed, 1 skipped**.
- `test_progress_dashboard.py`: **42 passed**.
- `test_track_run.py`: **24 passed**.
- `test_frame_budget.py`: **12 passed**.
- `test_i18n_index.py`: **9 passed**.
- `python -m compileall -q make_game.py tools tests`: pass.
- `git diff --check`: pass.
- `scripts/check_no_game_data.py` over the changed tracked files and run logs: pass.

Gate logs are under `run-dirs/review-gates/pause-2026-12-02/` and include the
exact master SHA. The dashboard count is 42 on this main tree, not the 51 of the
separate final save branch.

## Active lanes, exact HEADs and next gates

### Master and the earlier save branch

- Master: `421b2449ea923f3c6edc769c46c893af951aa68a`; dirty as above.
- `worktrees/save-2026-12-02`: clean and pushed at
  `ba0f033eb1815026e46b8d20af2b93bcb12a3eab`.
- That branch carries `ec3d7195` (dashboard migration), `d7f78e80`
  (documentation corrections) and the earlier final handoff. It is not merged
  into master. Next gate: reconcile its reviewed changes with the overlapping
  main-tree diff instead of discarding either side.

### T034 / T037 integration

- Worktree `worktrees/integ-t034-t037-run95`, clean at
  `2aca0f8825bacf6b4a82400f5fc325e6cb7e2884`.
- Run96 rejected on one whole-span disagreement. Do not relaunch it.
- Next gate is the future fault-book T034 candidate described above, not another
  stack of guard changes.

### T039 — epoch clear provenance

- Worktree `worktrees/t039-epoch-clear-provenance`, branch
  `leotux-t039-epoch-clear-provenance`, clean and pushed at
  `98b821b192b4bba1d1daddb2ab4ffed7ccf6f9ba`.
- Implementation reviewed at `86da4dde993d224b72378cd352580145176ada55`;
  later changes are documentation/comments only.
- Candidate `run-dirs/leotux-t034/candidate-victory-98b821b1.exe`, SHA-256
  `e7917ae04979f78408e4161a2f93118b49429022c88b58660859539b1800e6fc`.
- T039 remains unmerged. Run97 had no epoch event for it to classify. Its next
  use is subordinate to T034's fault-book investigation, not a timing arm.

### T035

- Merged and closed at candidate `842c52dca1baa3de9f348e4c3bd1625377ad2542`.
- Run94 is the successful correctness record. No dedicated worktree remains and
  no further run is required by its ticket.

### T017

- No reviewed post-T034/T035 structural candidate exists yet.
- Next gate: after a clean T034 candidate, prepare and review that structural
  candidate, then run matched control/candidate arms with verification off.
- No launch was authorized by this save.

### T038

- Merged on master at `421b2449`; runtime-awaiting, no dedicated worktree.
- Candidate `run-dirs/leotux-t038/candidate-victory-421b2449.exe`, SHA-256
  `ac4847726c939b02836a2fa9412a143540e303b4b6556cbc083b9b9739d02406`.
- Conditions `run-dirs/leotux-t038/conditions-421b2449.txt`.
- Next gate after T017: FETCH_CHECK/RELAY_COPY/UPCOPY_CHECK plus rate-1 epoch
  verification. Require at least five world samples, clean exit, zero faults,
  whole-span/collection/upcopy disagreements or descriptor losses, and non-zero
  FETCH_CHECK engagement. Diagnostics only, no FPS verdict.

### T011 — CARDED range index

- Worktree `worktrees/t011-carded-range-index`, clean and pushed at
  `dde5b8d9fff53b531b8e2d46aed454d27a587cf2`.
- Reviewed but unmerged and blocked on T038.
- Control `c5694f53`, candidate `dde5b8d9`; conditions
  `run-dirs/leotux-t011/conditions-dde5b8d9.txt`.
- Next gates: control then index, separate launches. Both timing arms use
  generation walk on, epoch verification off and **FETCH_CHECK=0**. Require
  matched workload, world engagement, zero faults/upcheck mismatches/descriptor
  losses, scanned/visited engagement and copied parity. Record each arm.

### T010 — CBV alignment

- Merged and runtime-awaiting at candidate `3a42f6f11b73ea1b843d7100414145a8d56a4699`.
- Conditions `run-dirs/leotux-t010/conditions-3a42f6f1.txt`; candidate SHA-256
  `6545ed099525afa243610a97ab6e74fc7e00d02ca53d11af3bccb8a212c83030`.
- Next gate after the structural work and T038/T011: clean world engagement and
  correctness counters with rescued > 0. Zero rescued is inconclusive. Run96's
  rescue engagement does not close this ticket because that run was rejected.

### Other retained worktree

`/home/manse/A.Projects/GTA6-Emulation/worktrees/coalesce-reland` is clean at
`ffec76441537be333751c726750b6b9b9e29e2a2`. It is tests-only history with no
new runtime request.

### Structural implementation not started

T004, T008 and T009 remain the structural implementation queue after T039.
T008 is analysis-only for its mandatory per-key compare/store-class censuses.
No new lane was started during the runtime queue.

## Tracker stores and pending approvals

- Ticket tracker: `docs/knowledge-base/TODO.md`; all 40 index rows and physical
  issue lines were rechecked after the updates.
- External queue: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`.
- Performance: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.jsonl`
  and `performance.csv`; run94 through run97 are recorded. No comparison delta
  was invented for any rejected or rate-1 run.
- T039 reviews: `leonida-reviews/t039-review1.md` and `t039-review2.md`.
- Run97 review: `leonida-reviews/run97-wide-store-dig.md` and
  `run97-wide-store-verify.md`.
- Every future game launch requires a fresh explicit owner green light. The
  current pause is not approval for T034, T017, T038, T011 or T010.

## Architectural/documentation changes and commit proposal

T039 adds diagnostics only: it does not alter epoch verdicts, refresh decisions,
collector behavior or memory protection. No architectural constraint changed
beyond the documented lock-free provenance. No other `docs/` system-file update
is required beyond this handoff and the TODO updates.

Proposed commit when the owner agrees: this handoff log, the run94-run97 session
logs, and `docs/knowledge-base/TODO.md`. Leave the other 48 modified tracked
files and all worktrees untouched while the owner reconciles the separate
`save/2026-12-02` branch. Do not stage or commit them as part of this pause.
Push immediately after any commit the owner approves; no commit was made by this
save itself.
