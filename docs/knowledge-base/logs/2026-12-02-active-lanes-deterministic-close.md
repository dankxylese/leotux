# Active-lane deterministic close and runtime handoff — 2026-12-02

Owner asked to close the already active lanes before starting other work. No
new engineering ticket was started. The runtime tree is `victory-7900xtx`.
No game was launched, no FPS/KEEP/REVERT claim was made, and every runtime
request remains subject to its own immediate owner green light.

## Master and stop state

- Reviewed production/integration master before this records commit:
  `2aca0f8825bacf6b4a82400f5fc325e6cb7e2884`, pushed.
- This records commit also folds forward the comment-only citation correction
  from remote-only T037 follow-up `cf0f85fb` (`writable_one` 5649). No
  production or test instruction changed after the measured `2aca0f88` tree.
- No live subagent, active `gta6*` unit or cargo/rustc process remained at the
  stop-state check.
- Merged T037 worktrees were removed after confirming they had no uncommitted
  work or run directories. The remote branch and its history remain.
- The two older uncommitted handoff logs remain untouched and untracked.
  Runtime conditions, candidates, hashes and gate logs are outside Git.

## T034 + T035 — merged, runtime-awaiting

- Exact integration/master `2d5c3875`: full normal diag serial **547/0/42**;
  fresh combined memory-model review PASS at that HEAD.
- T035 has successful memory-model reviews at `cf24f441` and `9bbeee1e`.
- T035 candidate: `run-dirs/leotux-t035/candidate-victory-842c52dc.exe`,
  commit `842c52dc`, SHA-256
  `9461f6dfae4e3f1db423ae620a539025fe9c4ad625fb17fd03022f43b1ebe7e8`.
  Conditions: `run-dirs/leotux-t035/conditions-842c52dc.txt`.
- T034 candidate: `run-dirs/leotux-t034/candidate-victory-2d5c3875.exe`,
  commit `2d5c3875`, SHA-256
  `7750adc9be85e26bf8d385609120622269e234c78c3912cc8b0d8666c7afc0d7`.
  Conditions: `run-dirs/leotux-t034/conditions-2d5c3875.txt`.
- Order: standalone T035 first, then T034. Both use rate-1 epoch verification;
  T034 also explicitly engages off-lock protection. Required: world engagement,
  clean exit, zero unhandled faults, zero whole-span/collection disagreements
  and zero descriptor losses. No timing verdict.
- A T035 approval request timed out unanswered. It was **not launched**.

## T010 — merged, counter-engagement runtime-awaiting

- Reviewed branch `1378e928`: two descriptor-lifecycle PASS reviews.
- Integration `462386c9`: focused **9/9 CBV** and **2/2 exact-fill**.
- Full prefixed: **555/3/42**, exactly the established three runner-exposure
  failures. Full unprefixed: **547/11/42**, all eleven new host-backed tests
  explicitly refusing the absent D3D12 device. Neither profile is called
  uniformly green.
- Final integrated review PASS at `3a42f6f1`; master advanced to that exact
  production tree.
- Candidate: `run-dirs/leotux-t010/candidate-victory-3a42f6f1.exe`, SHA-256
  `6545ed099525afa243610a97ab6e74fc7e00d02ca53d11af3bccb8a212c83030`.
  Conditions: `run-dirs/leotux-t010/conditions-3a42f6f1.txt`.
- Run after T035/T034 with off-lock protection and rate-1 verification. Require
  world engagement, clean correctness counters and rescued > 0. Zero rescued
  is inconclusive, not a pass. No timing verdict.

## T037 — merged and CLOSED deterministically

- Valid hardened RED at `e84ff526`; production `df647088` in
  `unguard_blocks`, per-block `regions_writable` re-ask and exact `desynced`
  provenance on refusal, with no fallback-admission widening.
- Focused **14/14**, success control and all named title/foreign/partial-run
  controls green. Reverting only production reproduced the exact RED while the
  success control stayed green. Restored pair **2/2** and branch full serial
  **549/0/42**.
- Two memory-model reviews PASSed at `e5e72da4`.
- Final integration `2aca0f88`: pair **2/2**, full prefixed **557/3/42** with
  exactly the three established failures, full unprefixed **549/11/42** with
  only T010's no-device failures; final composed review PASS.
- T037 is `[x]` and removed from the active queue. Its done contract needs no
  separate runtime request; T034/T035/T010 runtime evidence remains separate.
- Both review pairs recorded pre-existing `set_read_only`/`writable_one`
  PAGE_READONLY ownership-acceptance asymmetries, Held foreign-mark asymmetry,
  absent-record hardening and a partial-unguard fixture gap. T037 does not
  introduce or widen them. They were not turned into new work under the
  owner's active-lanes-first instruction.

## T011 — reviewed, waiting for matched runtime A/B

- Branch `leotux-t011-carded-range-index`, HEAD `dde5b8d9`, clean and pushed;
  deterministic gate **552/0/42**.
- Control: `run-dirs/leotux-t017/candidate-victory-c5694f53.exe`, SHA-256
  `7e00e02d4f94ed3c018df763045166542fb181629bcf712e2185d95ad57ea395`.
- Candidate: `run-dirs/leotux-t011/candidate-victory-dde5b8d9.exe`, SHA-256
  `9e087f3accaf55dc93b84ec246f2659400774b449fadb13372dbd644ac584c28`.
- Conditions: `run-dirs/leotux-t011/conditions-dde5b8d9.txt`.
- Control unit first, then index unit; each requires its own immediate owner
  green light. Epoch verification is off and FETCH_CHECK is on for both arms.
  Require matched workload, world engagement, zero faults/upcheck mismatches/
  descriptor losses, scanned/visited engagement and copied parity before any
  frame or submit-lane verdict.

## Remaining queue and dependencies

External queue: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`.
It now records T037 COMPLETE and the T035, T034, T010 and T011 runtime requests.

T017 remains blocked on T034/T035 runtime correctness; T037 is no longer a
blocker. T008 remains analysis-only for its per-key compare and store-class
censuses. No other queued ticket was started. Every later game launch still
needs its own explicit approval, and every completed run must be recorded with
`scripts/track_run.py` and have its report relayed to the owner.
