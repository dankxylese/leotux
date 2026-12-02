# Parallel development and verification pipeline

Owner-approved 2026-12-02. This is the execution strategy for independent TODO
tickets. AGENTS.md governs correctness, test-first work, publication and runtime approval.

## Lanes

- The orchestrator coordinates rather than leading implementation. A high-risk
  ticket is delegated to an owning agent and reviewed under step 4; it is not
  kept in the orchestrator's hands by default.
- The orchestrator writes code only for unusually sensitive work that needs the
  stronger model, or for a small one-file fix with an existing failing test (or
  one added assertion) and no new public behavior. The session log names the
  reason for either exception. Either way the change runs the same test-first
  handoff, verifier review and sequential merge: the exception changes who
  writes it, not which gate it passes.
- A lane that fails repeatedly, has conflicting edits or makes no useful
  progress is re-briefed and re-dispatched to a replacement owning agent, with
  its worktree, branch and commits intact. The orchestrator does not absorb the
  lane into its own hands. Provider failure alone does not change the ticket's
  design.
- Each delegated ticket has one worktree, one branch, one owner agent and a
  unique session log. The owner is an agent, not the orchestrator, except under
  the two exceptions above. Agents do not edit the shared TODO index; the
  orchestrator updates it during integration.
- Tickets must have disjoint production file sets. Interacting guard,
  descriptor, lifecycle or emitted-code work is integrated and reviewed as one
  combined change, not treated as independent merely because tests passed in
  separate worktrees.
- Every commit is pushed immediately to its own branch. Game data, binaries,
  traces and run reports remain outside Git.

## Test and implementation handoff

1. The lane inspects the active tree, writes a short design and deterministic
   regression tests, then commits tests alone. It returns the exact test names,
   commands and predicted failure to the orchestrator.
2. The orchestrator runs the writable/setup controls and intentional RED under
   Wine. A setup failure or unexpected GREEN is not evidence. The same lane is
   resumed for production only after the intended failure is measured.
3. The lane implements the minimal production change and commits separately.
   The orchestrator runs focused GREEN, fallback/mutation controls and the full
   serial gate, then investigates every new named failure before review.
4. A fresh-context verifier reviews the actual diff and measured evidence.
   One verdict with no findings or only cosmetic findings is sufficient.
   Substantive findings return to the same lane for correction and require
   another independent verifier; integration needs at least one clean or
   cosmetic-only verdict.
5. Required runtime evidence is queued with an exact binary hash and complete
   environment. Only the orchestrator launches it, after the user's explicit
   green light for that specific run. The orchestrator audits journal exit
   status, scene/mechanism engagement and correctness counters before accepting
   the result. After every run it records the commit, workload, mean/median FPS
   and correctness verdict with `scripts/track_run.py` and relays that report
   to the user; see `run-performance-tracker.md`.
6. The orchestrator merges lanes sequentially, updates the shared TODO, adds the
  integration entry to the lane's session log, reruns the merged-master gate,
  and pushes. The owning agent keeps the lane's own state log current; for an
  orchestrator-authored exception, the orchestrator keeps that log. A runtime
  performance KEEP/REVERT decision remains separate from a correctness review PASS.

Subagents never launch the game or run Windows-target test binaries. They do
not invoke cargo while any `gta6*` unit is active; otherwise build checks use
`CARGO_BUILD_JOBS=2 nice -n 19`. The orchestrator applies the same active-unit
rule to its own builds and tests.

## Queue states

Each lane's unique session log names its current state:

`design -> tests-ready -> RED-proven -> production-ready -> GREEN -> review ->
runtime-awaiting -> runtime-passed -> integrating -> merged`

A failed gate returns to the prior state rather than being relabeled. An agent
whose runtime is waiting continues only with independent work; it must not stack
another interacting production change into the same binary.

## Runtime queue

The external queue is `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`.
Each request names the ticket, branch/commit, preserved candidate and hash,
complete launch deltas, correctness/mechanism gates and the evidence required
for acceptance. The user can approve a queued request without reconstructing
its conditions. A queue entry is not launch approval.

While the user is away, design, tests, orchestrator gates and verifier reviews
continue as far as independently possible. Runtime requests remain queued
unless that exact launch was explicitly authorized in advance.

## Pause and resume

- Before a pause snapshot, stop every live agent and confirm none are running.
  Record active game units so no writer can race the handoff.
- Record every lane's HEAD, worktree, uncommitted files and next required gate,
  the relevant master-gate results and all pending runtime approvals. A branch
  name alone is not a queue state.
- Every checkpoint summary, including run reports and pause/resume handoffs,
  repeats every pending game-run test by ticket/run name, exact commit or
  candidate, next gate and blocker, plus the need for an explicit owner green
  light. A queue-link-only summary is incomplete.
- If the owner says "without committing", leave the handoff log uncommitted and
  do not stage or commit any lane. Otherwise follow the normal publication rule.
- On resume, read the latest handoff and external runtime queue, then restore
  each lane's actual branch, worktree, queue state and uncommitted diff before
  dispatching more work.
