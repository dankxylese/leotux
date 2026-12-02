# /save — housekeeping, run98–run99 and T041, 2026-12-02

Owner stopped the queue for this save after the T041 verifier returned. No game
was launched during the save. No runtime result is reinterpreted as a pass or a
timing verdict.

## Stop state

- `delegate_task(action=list)`: zero live subagents.
- No active `gta6*` service and no cargo/rustc process exists.
- Pre-save master: `8d77c5b2ff6e70b11e9c685ff72b14f471ad6f78`, equal to
  `origin/master`, with no staged or unstaged tracked change. Only the
  untracked `worktrees/` directory entry and this new handoff are present.
- External runtime queue: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`.
- Performance store: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.jsonl`
  and `performance.csv`, recorded through `run99-t034-t040-window`.

## Housekeeping completed

The overlapping main-tree and `save/2026-12-02` changes were reconciled without
losing either side. Final code and documentation reviews passed at `80e4674d`;
master was fast-forwarded and the save worktree/local branch removed. The
checkpoint rule is now in AGENTS.md and parallel-development.md: every checkpoint
summary repeats every pending game-run test with candidate, gate, blocker and
approval state. The verification rule now requires one clean or cosmetic-only
fresh verdict; substantive findings require correction and another independent
verifier, with at least one clean/cosmetic-only verdict before integration.
Current master includes those rules and T040/T041 ticket definitions.

## Runtime evidence since the previous pause

- Run98 (`31641b2f`, T039): rejected-correctness. Fourteen world samples, clean
  title shutdown, zero faults/descriptor losses, one class=note whole-span
  disagreement. T035 correctly withheld the clean answer. The fault book did not
  arm in the 156-second run. No timing verdict.
- Run99 (`86de421b`, T040): rejected-crash after 81.801 seconds and three world
  samples at title `+0x18849c`, writing `0x89fcffe8`. Zero epoch disagreements
  and descriptor losses. The fault book preserved 15 earlier same-site
  Fault/Site/Taken sequences on block `0x89fc`; the fatal post-capture gate was
  not identified. No timing verdict.
- `leonida-reviews/run98-epoch-note-dig.md` proves a real note inside T035's
  two-read window, not a premise lapse or stale summary. Its producer remains
  unknown.
- `leonida-reviews/run99-guard-crash-dig.md` establishes the guards' ownership
  of the page and repeated successful recovery, but not the final decline gate.

## T040 and T041 delivered

T040 (`86de421b`) added the clean-read ASKED measurement and read_at/window on
the existing epoch line. Its two intended REDs were measured at `ca10105d` and
`88f989f8`; focused tests passed 13/13 and full serial was 572/3/43. Run99 had
no note event, so its runtime reporting gate remains unexercised.

T041 (`803450d9`) adds five unconditional terminal decline records: NotWrite,
UnderLock, EveryViewRefused, FallbackRefused and Tail, with the appropriate loop
ordinal and state. Both intended REDs were measured; an inert page/offset defect
was corrected at `4bd0037b` and rechecked. Focused guard tests passed 14/14 and
full serial was 576/3/43. A fresh verifier passed with only cosmetic notes, so
no second verifier was required. T041 does not change a resume, protection,
counter or refresh decision and is not a fix.

## Active lanes, exact states and next gates

- Master `8d77c5b`: clean and pushed; contains T034's implementation and the
  merged T038/T010 work. T034 remains open for runtime evidence.
- `worktrees/t041-terminal-decline`, branch
  `leotux-t041-terminal-decline`: clean and pushed at `803450d9`. Candidate
  `run-dirs/leotux-t034/candidate-victory-803450d9.exe`, SHA-256
  `39d5d56ab16d31ed5abf85d5a5d228a28345d3f7d59af7a8ceb2c4c08be5e0c9`.
  Next gate: run100 after explicit owner green light.
- `worktrees/t040-note-window`: clean and pushed at `86de421b`. Run99 rejected;
  no note recurrence exercised read_at/window. Its next use rides the T034 gate.
- `worktrees/integ-t034-t039-faultbook`: clean and pushed at `31641b2f`.
  Run98 rejected; do not relaunch.
- `worktrees/t039-epoch-clear-provenance`: clean and pushed at `98b821b1`.
  T039 remains unmerged; run97 rejected and its binary must not be relaunched.
- `worktrees/integ-t034-t037-run95`: clean at `2aca0f88`. Run96 rejected on one
  whole-span disagreement; do not relaunch.
- `worktrees/t011-carded-range-index`: clean and pushed at `dde5b8d9`.
  Reviewed, unmerged and blocked by T038.
- `/home/manse/A.Projects/GTA6-Emulation/worktrees/coalesce-reland`: clean at
  `ffec7644`, retained tests-only history with no new runtime request.
- T017 has no reviewed post-T034 structural candidate. T004/T008/T009 remain
  the structural implementation backlog; T008 is analysis-only until its
  mandatory censuses are complete.

## Pending game-run tests

Run100 is the only candidate ready for an immediate decision. Every later arm
is dependency-blocked, and every corrected/new candidate needs its own explicit
owner green light immediately before launch.

- Run100-t034-t041-decline: candidate
  `803450d95c1eaa9bea7409f02d6a389b15a683fe`, SHA-256 above. Conditions
  `run-dirs/leotux-t034/conditions-803450d9.txt`. Fresh verifier PASS with only
  cosmetic notes; 14/14 focused and 576/3/43 full serial. Needs at least five
  world samples, clean shutdown, zero unhandled faults, whole-span/collection
  disagreements and descriptor losses, off-lock telemetry and the unconditional
  terminal decline record on any recurrence. Diagnostics only; no FPS verdict.
  **Awaiting explicit owner green light.**
- T017: no reviewed structural candidate exists. After a clean T034, prepare
  and review it, then run matched control/candidate arms with verification off.
  Blocked by T034.
- T038: candidate `421b2449ea923f3c6edc769c46c893af951aa68a`, preserved at
  `run-dirs/leotux-t038/candidate-victory-421b2449.exe`, SHA-256
  `ac4847726c939b02836a2fa9412a143540e303b4b6556cbc083b9b9739d02406`;
  conditions `run-dirs/leotux-t038/conditions-421b2449.txt`. Needs at least five
  world samples, clean exit, zero faults/upcopy/whole-span/collection/descriptor
  failures and non-zero FETCH_CHECK engagement. Diagnostics only; blocked by
  T034 and T017.
- T011 control: `c5694f53ae721ecf907328215cf6819c1bfd5978`,
  `run-dirs/leotux-t017/candidate-victory-c5694f53.exe`, SHA-256
  `7e00e02d4f94ed3c018df763045166542fb181629bcf712e2185d95ad57ea395`.
  T011 index: `dde5b8d9fff53b531b8e2d46aed454d27a587cf2`,
  `run-dirs/leotux-t011/candidate-victory-dde5b8d9.exe`, SHA-256
  `9e087f3accaf55dc93b84ec246f2659400774b449fadb13372dbd644ac584c28`.
  Conditions `run-dirs/leotux-t011/conditions-dde5b8d9.txt`. Both use
  generation walk on, epoch verification off and FETCH_CHECK=0. Run control
  then index after T038 and record each arm.
- T010: candidate `3a42f6f11b73ea1b843d7100414145a8d56a4699`,
  `run-dirs/leotux-t010/candidate-victory-3a42f6f1.exe`, SHA-256
  `6545ed099525afa243610a97ab6e74fc7e00d02ca53d11af3bccb8a212c83030`;
  conditions `run-dirs/leotux-t010/conditions-3a42f6f1.txt`. Needs clean world
  engagement, zero faults/disagreements/descriptor losses and rescued > 0.
  Zero rescued is inconclusive. Blocked behind structural work and T038/T011.

## Save gates

Master Python gates: preflight+dashboard 145 passed, 1 skipped, 52 subtests;
track_run 24, frame_budget 12, i18n 9 and CI registration 14 pass; compileall
passes. `git diff --check` and `scripts/check_no_game_data.py` over the handoff
pass. T041's composed full prefixed serial is the 576/3/43 result above.

Named pre-existing failures, unchanged:

- `test_docs_links.py`: six items — the dev-tools anchor, missing RX9070GRE.txt,
  two Arabic README anchors and two scarlight template targets.
- `test_docs_design_rows.py`: duplicate `strand_grooms` and `ped_catalogues`
  rows in docs/README.md.
- `test_docs_repo_paths.py`: four stale backticked paths in the 2026-11-26
  fork-findings log.
- `test_runtime_paths.py`: `tools/replace_retry.py` is missing from runtime.yml's
  path filter via `tools/rdna2spirv.py`.
- The established full-serial runner-exposure failures remain
  `descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`,
  `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`,
  and `titlewrite::tests::sites_are_not_written_into_the_source_tree`.

## Cosmetic follow-ups, not launch blockers

T041's verifier left documentation/diagnostic-precision notes: remove stale
"inert" comments, narrow Tail's wording, address NotWrite's exception-argument
semantics and address-less region reporting, and add the reachable UnderLock
assertion. T040's verifier noted window=0/none documentation and optional
premise/capture-position test seams. Housekeeping reviewers left optional
dashboard branch-label and failed-`gh`-call reporting cleanups plus the named
pre-existing documentation failures above. None changes a runtime decision or
justifies another verifier by itself.

No architectural constraint changed beyond the two owner rules recorded above.
Proposed commit: this handoff only, pushed immediately. Run100 remains pending
explicit owner green light and was not launched.
