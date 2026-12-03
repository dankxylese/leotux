# /save — Run100 root cause and T042 review complete, 2026-12-03

## Stop state

- `delegate_task(action=list)`: zero live subagents.
- No active `gta6*` service and no cargo/rustc process exists.
- Master is `29b0dc2473e19fce10ca5be899861f6ae7295566`, equal to `origin/master`.
- Master has documentation-only changes: `docs/knowledge-base/TODO.md`, the Run100 log,
  and this handoff. The untracked `worktrees/` directory entry is a container, not a code diff.
  No uncommitted production or test code exists in any lane.
- External runtime queue: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`.
- Performance store: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.jsonl` and
  `performance.csv`, recorded through `run100-t034-t041-decline`.
- No game was launched after Run100. T042 is review-complete and unmerged; no next candidate
  has been built and no runtime approval has been requested.

## Run100 result and root cause

Run100-t034-t041-decline used `803450d95c1eaa9bea7409f02d6a389b15a683fe`, SHA-256
`39d5d56ab16d31ed5abf85d5a5d228a28345d3f7d59af7a8ceb2c4c08be5e0c9`, with
`run-dirs/leotux-t034/conditions-803450d9.txt`. The owner explicitly greenlit that exact run.
It exited 5 after 122.350 seconds with nine world samples, one unhandled title-image
`+0x325bd6c` write to `0x89fef028`, one class=note whole-span disagreement and zero
descriptor-record losses. The tracker records `rejected-crash`; rate-1 diagnostics make all
timing non-comparative. Off-lock telemetry and six fault books are preserved.

T041 captured `gate=tail` on block `0x89fe`: loops=3, opened=0, refused=false,
writable=false, bit=false, in-flight=false, regions=false/true, elsewhere=0,
changes=197314, thread=776, with `marks.known=false`. The last proven successful give-back
in the books is 6.81 seconds before the decline line; all 96 captured faults opened exactly
one block. T040 captured `read_at=96017`, `written_at=96018`, `window=1` on the separate
note event. T041 is closed. The run rejects, not passes, every correctness and timing gate.

The root-cause report is `leonida-reviews/run100-guard-decline-dig.md`. Early claims were
independently rejected: `bit=false` is sampled after later give-backs can clear it, and a
bounded retry would not preserve fault-time state. The final report has a clean/cosmetic-only
PASS. It establishes only no protected entry at the carried locked read and no bit/page
writable at the record. It excludes no antecedent: off-lock, fallback and came_back-open
give-back outcomes are all unrecorded in T041.

## T042 delivered and verified

T042 (`worktrees/t042-decline-attempts`, branch `leotux-t042-decline-attempts`) captures
up to five came_back attempts with ordinal, pre-open entry/desynced and opened/refused,
the last pre-open Marks/watched/IN_FLIGHT, CHANGING/no-open and ended reason, and the
off-lock/fallback outcomes. It is fixed-size and allocation-free, reads under the shard lock
already held, and changes no guard, protection, refresh, counter or resume decision.

Final HEAD: `2a9d99c0df11aa7ea279c04fefe877678298f55f`, clean and pushed. Review-complete
and unmerged. Next gate: build/preserve a T034 diagnostic candidate and request the owner's
separate runtime green light.

Deterministic evidence:

- Inert contract `8a7773fa`, tests `ba3f739a`; seven intended REDs measured centrally, with
  three controls green after the small inert-format exception `2baf0b9b`
  (`review-gates/t042/red2-format-fix.log`).
- Production `4049283f`: focused **10/10** (`focused-4049283f.log`).
- Four discriminating mutations killed: dropped entry, dropped refusal, post-open snapshot,
  and swapped off-lock/fallback assignment sites. The first post-open attempt was a compile
  failure and is explicitly superseded by the compiling `mutate-post-open-snapshot-valid.log`.
- Full prefixed serial at `d6dde159`: **586 passed, 3 failed, 43 ignored**, with exactly the
  established runner-exposure failures and no new name (`full-d6dde159-serial-prefixed.log`).
- Independent memory-model PASS at `368248e5`; final incremental PASS at `df8c945e` after the
  evidence corrections. Non-blocking notes: mutation logs would be more self-verifying with
  commit headers and diff excerpts; the strengthened fallback test requires its default-on
  switch. These do not block integration or the later runtime request.

## Active lanes, exact states and next gates

- Master `29b0dc24`: documentation-only changes named above; no uncommitted code. Next:
  commit this handoff after owner approval, then build the T042 candidate in its own lane.
- `worktrees/t042-decline-attempts`: clean and pushed at `2a9d99c`; review-complete,
  unmerged. Next: build/preserve the diagnostic candidate and request explicit approval.
- `worktrees/t041-terminal-decline`: clean and pushed at `803450d9`; T041 closed. Run100
  rejected; do not relaunch that binary.
- `worktrees/t040-note-window`: clean and pushed at `86de421b`. Run99 rejected; do not
  relaunch. Run100 exercised its note-window reporting; any later use rides the T034 gate.
- `worktrees/integ-t034-t039-faultbook`: clean and pushed at `31641b2f`. Run98 rejected on
  one class=note disagreement; do not relaunch.
- `worktrees/t039-epoch-clear-provenance`: clean and pushed at `98b821b1`. Run97 rejected;
  do not relaunch. T039 remains unmerged.
- `worktrees/integ-t034-t037-run95`: clean at `2aca0f88`. Run96 rejected on one whole-span
  disagreement; do not relaunch.
- `worktrees/t011-carded-range-index`: clean and pushed at `dde5b8d9`. Reviewed, unmerged
  and blocked by T038.
- `/home/manse/A.Projects/GTA6-Emulation/worktrees/coalesce-reland`: clean at `ffec7644`,
  retained tests-only history with no new runtime request.

No lane has an uncommitted production or test file.

## Pending game-run tests

Every corrected/new candidate and every later arm needs its own explicit owner green light
immediately before launch. A queue entry is not approval.

- **T034/T042:** no corrected candidate exists. Next: build and preserve the reviewed T042
  diagnostic candidate and its complete conditions, then request approval. The run needs at
  least five world samples, clean shutdown, zero unhandled faults, zero whole-span and
  collection disagreements, zero descriptor losses, off-lock telemetry and the new attempt /
  post-loop evidence on any decline. Diagnostics only; no FPS verdict.
- **T017:** no reviewed structural candidate exists. After a clean T034, prepare and review
  it, then run matched control/candidate arms with verification off. Blocked by T034; each
  arm needs explicit approval.
- **T038:** candidate `421b2449ea923f3c6edc769c46c893af951aa68a`, preserved at
  `run-dirs/leotux-t038/candidate-victory-421b2449.exe`, SHA-256
  `ac4847726c939b02836a2fa9412a143540e303b4b6556cbc083b9b9739d02406`;
  conditions `run-dirs/leotux-t038/conditions-421b2449.txt`. Needs clean world engagement,
  zero faults/upcopy/whole-span/collection/descriptor failures and non-zero FETCH_CHECK
  engagement. Diagnostics only; blocked by T034/T017 and needs explicit approval when free.
- **T011 control:** `c5694f53ae721ecf907328215cf6819c1bfd5978`,
  `run-dirs/leotux-t017/candidate-victory-c5694f53.exe`, SHA-256
  `7e00e02d4f94ed3c018df763045166542fb181629bcf712e2185d95ad57ea395`.
  **T011 index:** `dde5b8d9fff53b531b8e2d46aed454d27a587cf2`,
  `run-dirs/leotux-t011/candidate-victory-dde5b8d9.exe`, SHA-256
  `9e087f3accaf55dc93b84ec246f2659400774b449fadb13372dbd644ac584c28`.
  Conditions `run-dirs/leotux-t011/conditions-dde5b8d9.txt`. Both use generation walk on,
  epoch verification off and FETCH_CHECK=0. Run control then index after T038; require clean
  world engagement, zero faults/upcheck mismatches/descriptor losses, mechanism engagement
  and copied parity before matched timing. Each arm needs its own green light.
- **T010:** candidate `3a42f6f11b73ea1b843d7100414145a8d56a4699`,
  `run-dirs/leotux-t010/candidate-victory-3a42f6f1.exe`, SHA-256
  `6545ed099525afa243610a97ab6e74fc7e00d02ca53d11af3bccb8a212c83030`;
  conditions `run-dirs/leotux-t010/conditions-3a42f6f1.txt`. Needs clean world engagement,
  zero faults/disagreements/descriptor losses and rescued > 0. Zero rescued is inconclusive.
  Blocked behind structural work and T038/T011; explicit approval required.

## /save gates

This is a documentation-only tree, so the `/save` documentation-only rule skips a new code
review fan-out and full test-suite rerun. T042's code had already passed the independent
reviews and focused/full gates above.

Master Python/static gates:

- Preflight + dashboard: **161 passed, 1 skipped, 54 subtests passed**
  (`run-dirs/review-gates/save-2026-12-03/preflight-dashboard-system.log`).
- `track_run`: **24 passed**; `frame_budget`: **12 passed**; `i18n_index`: **9 passed**;
  CI registration: **14 passed** (`trackers.log`).
- `compileall`, `git diff --check` and `scripts/check_no_game_data.py` pass (`static.log`).
- Documentation baseline: **4 failed, 17 passed, 11 subtests passed**
  (`docs-baseline-system.log`). The failures are exactly the established 13 items:
  six links (dev-tools anchor, missing RX9070GRE.txt, two Arabic README anchors and two
  scarlight template targets), two `docs/README.md` duplicate rows (`strand_grooms` and
  `ped_catalogues`), four stale backticked paths in the 2026-11-26 fork-findings log, and
  `tools/replace_retry.py` missing from runtime.yml's path filter via `tools/rdna2spirv.py`.
  No new documentation failure appeared. The active Hermes Python initially lacked pytest;
  `/usr/bin/pytest` supplied the existing system test runner with no installation.

No architectural constraint changed. T042 remains observation-only. Runtime review PASS and
runtime KEEP/REVERT are separate verdicts. Proposed commit: documentation only — TODO,
Run100's session log and this handoff — then push immediately under the standing rule.
