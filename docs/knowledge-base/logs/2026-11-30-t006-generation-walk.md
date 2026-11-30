# T006: generation-stamped dirty view

## Landed

- T021's corrected decision report merged at 0d20d6b9 before implementation.
- T006 implements `VICTORY_GENERATION_WALK` (on unless 0) in the active
  `victory-7900xtx` tree. The reviewed production/verification HEAD is
  8811dd32.
- `Shadow::update_gap` snapshots the requested span's page/range take stamps
  under the copy-notes lock, releases it, then builds temporary per-piece
  minima. `watch::writes_taken` collects inside the same journal acquisition
  as its asking on every return path.
- The cutoff is `max(page, ranged)`. A whole piece is skipped only against its
  least take; partial pieces and unknown state descend or return the raw list.
  The walk, guards, never-taken arm and `again_at` behavior stay unchanged.

## Test evidence

All test binaries and gates were run centrally by the orchestrator. Agents did
not launch the game or execute tests under Wine.

- Initial real-path RED: 18 visited versus 15 required, with all earlier
  controls green; focused GREEN followed. Surrounding module control was 4/4
  existing tests passing with only the new RED.
- Descent RED: 194 journal entries examined versus at most 2; the real
  region/piece/block descent passes with 2.
- The first full suite exposed a hard-coded-span fixture collision. Dynamic
  unused-span allocation fixed it; no production change was made for that
  failure.
- Final full serial diag/Windows gate: 591 passed, 1 failed, 42 ignored. The
  only failure is the pre-existing
  `census::tests::guarded_pages_count_each_touch_once_and_let_it_go_on` with
  left `(0,1,1,0)` and right `(1,1,1,0)`.
- Diagnostics-off focused suite: 12/12. Diag and release library checks pass.
  `check_no_game_data.py`, `git diff --check` and added-line security scans
  are clear.
- Mutation controls killed range-only, page-only and `min` cutoffs; forced-on
  generation/summaries compatibility failures; the forced raw random arm;
  extra `again_at` pages; and the per-piece `min` to `max` mutation, which
  returned an empty list instead of the stale page.

## Replay evidence

The synthetic replay uses 2,784 blocks, 985 ever-noted blocks, seven dirty in
distinct pieces and 23.8 refreshes/frame. It includes the real snapshot
allocation/copy, per-piece minima and collector, with journal setup outside
the clock.

Two optimized diag runs measured:

- baseline 2,136 / 2,139 ns per refresh;
- candidate 1,830 / 1,824 ns per refresh;
- candidate 43.554 / 43.411 us per frame, about 1.17x cheaper collection.

This is well under the 0.3 ms/frame enumeration budget. It is not an FPS claim
or a measured share of run89's 9.035 ms refresh cost. The fallback sweep's raw
endpoint drifts to about 4.2 us while the adjacent baseline line is 2.14 us;
absolute sweep anchors are therefore qualified, while the adjacent
baseline/candidate ratio is the stable measurement. The sweep varies raw
fallback frequency, not the whole-span-dirty curve in the decision note.

## Independent verification

Three fresh-context verifiers reviewed the integrated diff sequentially. The
first found no release defect and its seam/fallback coverage findings were
fixed. The second found no release defect; its light-mode precondition,
mixed-stamp minimum guard, counter comments and replay documentation findings
were fixed and mutation-checked. The third passed 8811dd32 with no findings.

Both early reviewers agreed that the `pages_mine` reentrant diagnostic window
is pre-existing behavior shared with `Shadow::ranged` and `epoch_clean_at`, not
a new failure mode; it was left unchanged.

## Pending

- T006 is closed. T007 is the next queued ticket.
- T017 remains unqueued pending the user's separate green light immediately
  before a runtime A/B. No game was launched and no runtime saving is claimed.
  The A/B must measure per-range visits, selected blocks, actual refresh time,
  matched workload and correctness, not infer a win from this replay.
- After T017, update `victory-7900xtx/docs/linux-wine.md` with the measured
  runtime result; no runtime-validation claim was added there now.
