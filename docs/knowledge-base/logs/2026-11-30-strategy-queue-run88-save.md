# Strategy queue, run88 and T005 session save

## Landed since the strategy/TODO reset

- T000/T001: the native 30 FPS strategy and repeatable frame-budget parser.
  `scripts/frame_budget.py` passes 8/8 tests and reproduces the recorded run84
  and run84/run87 anchors.
- T019: independent remapped/page-written journal-overflow recovery, merged at
  1440b7b8. The bounded journals keep their existing capacities and semantics;
  overflow selects a full appropriate rescan instead of losing ranges.
- T002: diagnostics-only `VICTORY_GPU_ATTRIB=1`, merged through 0a921c66. It
  preserves submission grouping and adds no queue waits. Pure planner/accounting
  passes 30/30; the combined renderer gate measured 578 passed, 1 failed, 41
  ignored, with only the known census failure.
- Run88: normal exit status 0, no fatal/device signatures. World frames were
  73.9 ms median and 92.9 ms p90; workload comparisons with runs 84/87 are
  inconclusive. Attribution engaged with zero refused, unread or dropped probe
  samples. Last-30 medians: title 28.25 ms, compares 4.97 ms, preludes 0.98 ms,
  steps/fills 0.36 ms per frame. No journal overflow occurred, so T019's
  recovery path remains deterministic-test-only. See the run88 log and external
  `run-dirs/leotux-run88/` reports.
- T003: reviewed refresh-readiness design merged at 84b52a14. It specifies
  per-run publication but whole-copy consumption, a dedicated plan worker,
  epoch-change refusal followed by plain update, journal-lock ordering and
  fail-closed worker/panic behavior. No production code changed. T004 is
  unblocked but remains in its existing queue position.

## klbf-lab decisions

The candidate was reviewed at b05f94f8 with a general scout, a T002-specific
scout and three independent verifiers. The journal fix landed in revised form.
The byte-range mapping lock is deferred: its remap/remap behavior violates the
current guard-state assumption, and the configured hold-still wait is already
zero. T020 carries only the sound GLC coherence and store-proven UAV inference
pieces; blanket glc-only promotion is not accepted. The AOT pipeline prebuild is
a deferred structural experiment. No candidate performance figure is treated as
a local win without a matched measurement.

## In flight and pending

T005's census is committed and pushed on `leotux-t005-allocation-census` at
9141cc51, but is NOT merged. It selects the 174 MiB host copy and reports 6.43
ms/frame in run84 and 6.78 ms/frame in run88, with roughly 4,264 MB walked to
copy 9.38 MB per frame. Its recommendation is GO only for an allocation-local
dirty-block index over the existing journal with guards unchanged and a
whole-run fail-closed fallback; it is NO-GO for replacing guards with the
originally imagined exact-store journal.

The first independent T005 review rejected the central walk-cost model: the
default sparse walk visits fewer blocks than the draft assumed, and the proposed
index must be differentiated from the journal's existing `block_last`/`untouched`
machinery. The census is being revised. Until a re-review passes, T006's scope
is unchanged. T005 remains the first queue item; T007 follows in the existing
order.

## Verification and constraints

No uncommitted production code exists in the master worktree. This save is
documentation-only, so no new test suite or diff-review fan-out was run. Prior
code gates and run88 evidence are recorded above and in their dedicated logs.
No game data, traces or generated reports are committed. The new architectural
switch and its limitations are documented in `victory-7900xtx/docs/linux-wine.md`;
T003's implementation obligations live in `docs/knowledge-base/
t003-refresh-readiness.md` for T004.

Immediate next step: complete the T005 review, then either merge its census and
revise T006 to the verified narrow scope, or send the defects back before any
tracker change.
