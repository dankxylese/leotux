# 2026-11-29 — test debt, the off-lock handler fallback, and coalescing re-landed

## Outcome

Master is `21b2742b` (`Merge branch 'leotux-coalesce-reland-fixes'`). The earlier accidental
fallback merge `5d53ad51` and its defective implementation `47a7b619` remain in history, per the
owner's instruction; all corrections are commits on top. Nothing was pushed. No game was run.

Final serial Wine gate on master:

    497 passed; 0 failed; 41 ignored (538 total)

`VICTORY_PROTECT_COALESCE=0` passes the old nine-call control. `VICTORY_PROTECT_FALLBACK=0`
makes the real off-lock-window positive test RED again, proving the default-on path is the one
exercised. `git diff --check` and `check_no_game_data.py` pass. Workspace-wide formatting was not
applied because of pre-existing divergence outside these changes.

## Test debt (completed first)

- `acc43a9f` cleared the four safecopy guard failures by restoring `PAGE_GUARD` after the
  consumed guard-page exception while preserving the other protection bits. The copies still
  return failure as required.
- The three placeholder/watch fixtures now notify the runtime of reservation/free just as the
  production paths do; the native-only assertion accepts the existing `told_hole_end` Wine
  fallback. No production hole-detection change was needed.
- The titlewrite source-tree test passed in a clean external worktree and was not changed.
- Gate at this stage: 472 passed / 0 failed / 41 ignored. Two independent reviews passed.

## Handler fallback

The initial `47a7b619` used historical `g.opened` ownership and resumed a give-back without
checking its result. Review rejected it for wrong-owner opens, fault loops and cross-view write
loss. Its replacement (`504fe560`, then integration fixes) uses exact provenance:

- `IN_FLIGHT` covers the off-lock protection call; `g.desynced` records a title-fault open that
  raced it. The claim may outlive the call, so fallback eligibility uses `IN_FLIGHT`, not merely
  `g.protecting`.
- Eligibility requires a committed, whole-64-KiB, non-image view block left exactly
  `PAGE_READONLY`, with no guard ownership or exclusion (foreign, held, absent, kernel, journal,
  left-alone). Title-owned read-only negative controls stay declined.
- A failed give-back never resumes the store and leaves `desynced` for the next fault. A
  successful give-back clears `clean` and `PUBLISHED` so no writable page answers from stale
  journal state.
- An aliased page is invalidated and opened at every view under one `ViewsStep`; partial failure
  declines the current store and records every failed view.
- `title_memory_freed` now includes `desynced` in its noted-range probe, so a stale record cannot
  authorise a recycled, title-protected page. The regression manufactures the state through the
  real apply/fault path before freeing it.

## Coalescing

The re-land is not a literal restoration of the old call-widening code. `apply_runs` now selects
spans under the shard lock before releasing it:

- every block of the actual merged span, gaps included, receives the same claim before any
  off-lock call, preserving one-call-per-block `IN_FLIGHT` ownership;
- gap selection excludes aliases, live claims, holes, held/foreign/resting/journal memory;
- claimed blocks are classified before alias handling, so a view mapped during the window cannot
  cause a second asking to call over the claim;
- post-call give-back has one owner, clears `clean`/`PUBLISHED`, and records every refusal;
- a 64-block production-width test proves an aliased middle block splits the merged calls.

`VICTORY_PROTECT_COALESCE` is default-on (`=0`: one call per piece). The old lock-held merge is
not credited as the run70/75 fix; the fallback plus exact span ownership is.

## Review evidence

The work repeatedly used test-first RED gates for the real `apply_runs` interleaving, failed
give-back, two-view coherence, PUBLISHED invalidation, claim-held writes, alias splitting and
stale-free ownership. Failed reviews were not waived: their crash/write-loss findings led to new
regressions and production fixes. Two full fresh memory-model reviews passed the combined branch;
the stale-free follow-up and final fixture cleanup were then independently reviewed. Test fixture
address-order/census bugs were fixed rather than accepted as runtime evidence.

## Residual / next

- No prologue A/B has been run. Run74 remains the best measured result: 73.2 ms median, 13.7 fps,
  p90 84.2 ms, stdev 8.7 ms. The old ~6-8 ms coalescing estimate is not a result for this build.
- Next run, with the owner's greenlight: prologue A/B against run74, with a keep/revert verdict.
  If it regresses, first inspect per-gap alias-census lookups under the shard lock and per-block
  give-back on aborted spans.
- Unproven residual: `apply_runs`' absent/foreign paths can leave `desynced` after an untold
  decommit/remap. The attempted placeholder test never reached its clean precondition and was
  withdrawn. Add a survey-absent seam before changing those paths; no runtime failure is recorded.
- Architecture and queue updates are in `victory-7900xtx/docs/kernel-watch-probe.md`,
  `docs/knowledge-base/TODO.md`, and `closed-paths.md`.
