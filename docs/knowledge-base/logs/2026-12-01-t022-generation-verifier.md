# T022: generation-skip runtime verification

## Why this was needed

T017's protocol requires an upchecked candidate. The existing
`VICTORY_EPOCH_VERIFY` path compared only whole-span epoch-clean answers; it
did not check the per-block pages T006's generation collector omits. T022 was
added before the approved launch rather than treating the flag as coverage it
did not provide.

## Implementation

Reviewed code HEAD: 2b966063.

`Journal::written_since` now verifies sampled collected answers against the
raw journal in the same acquisition. Every raw page with `write >
max(page_take, ranged)` must be present in the collected list. A missing page
increments the disagreement tally, logs byte-addressed span/page details, and
returns the complete raw list immediately.

`VICTORY_EPOCH_VERIFY_RATE=1` checks every collected refresh. Whole-span and
collection verification counts are separate (`EPOCH[2]/[3]` versus
`EPOCH[8]/[9]`). Verification off leaves the ordinary collector behavior
unchanged.

## Evidence

- Initial deliberate-drop RED: disagreement count 0 versus 1 required.
- The no-fault control returned only the new page; the fault returned the raw
  old+new list after implementation.
- Review then strengthened the fixture with a second kept dirty page, so the
  unverified short answer is non-empty and only membership checking passes.
- Final focused fault/control test passes with diagnostics on and off.
- Full serial diag/Windows gate: 592 passed, 1 failed, 42 ignored. The only
  failure is the known pre-existing census guarded-page failure.
- Diag/release build checks, clean-room and added-line security scans pass.
- Two fresh-context reviews passed. The final residual note was procedural,
  not a code defect: rate-1 per-range milliseconds include verification work.

## T017 protocol

Use three arms under the user's green light:

1. generation on + `VICTORY_EPOCH_VERIFY=1` +
   `VICTORY_EPOCH_VERIFY_RATE=1`: correctness only; every collected refresh is
   checked. Its per-range and frame timing are not collector-cost evidence.
2. generation on, verification unset: clean candidate timing.
3. generation off, verification unset: clean control timing.

The timed arms use the same Series X settings, launcher, warm-up and scene
stopping point, with workload and matched-scene controls. No keep/revert claim
comes from the rate-1 correctness run.
