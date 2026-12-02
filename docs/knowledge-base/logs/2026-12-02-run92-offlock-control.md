# Run92: off-lock control is stable but the generation verifier disagrees once

The user described the run as almost as stable as the best, with peaks 1-2 FPS
lower. The preserved journal has no failure record and the trace ends with the
title's normal `title suspended; ending the title`; there is no unhandled fault
and no descriptor-record loss warning. This is useful T034 control evidence:
`VICTORY_PROTECT_OFFLOCK=0` was the only launch delta from run91, whose title
descriptor-store AV did not recur.

It is not a clean T017 result. At 06:46:20.468607Z the verifier still reported
zero cumulative disagreements. At 06:46:20.519698Z it logged the exact
whole-span error: `epoch_compare` found that a clean answer's second opinion
walked a write in span `0x8b586980..0x8b586c00`, page `0x8b580000`, since
112269, written at 112541. At 06:46:25.647642Z the cumulative count was one and
stayed there. No collection-verifier error appears in the trace.

This is not the generation-collector miss originally recorded here. The
whole-span path has no raw-list fallback: `Shadow::epoch_clean_at` can still
return clean after that disagreement, so the old claim that the raw list
prevented a stale answer was wrong. T035 is scoped to diagnose and fail closed
on this whole-span path without changing T006's collector unless separate
collection evidence appears. Off-lock protection was disabled, so it cannot
explain the disagreement. The leading hypothesis is a clean/second-opinion
TOCTOU, with a published-only transition as the alternative; neither is yet
root-caused.

The run-performance tracker independently computed from telemetry:

- commit `c5694f53ae721ecf907328215cf6819c1bfd5978`;
- 16 world samples (draws >= 500), world mean FPS 11.350, median FPS 11.800;
- mean/median/p90 world frame time 90.825/84.500/120.500 ms;
- one generation disagreement, no unhandled fault and no descriptor loss.

Run84 is the current valid baseline: world mean 13.206 FPS. The numerical
run92-minus-run84 difference is not a performance verdict: run92 had rate-1
verification, a different switch, and a correctness rejection. The user's
stability report and the p90 are recorded alongside that limitation, not used
to promote the change.

Artifacts: `run-dirs/leotux-t017/run92-offlock0*` and the external
`run-dirs/performance.{jsonl,csv}`. T034 remains open pending a deterministic
all-view/diagnosis; T035 blocks the T017 timing arms together with T034.
