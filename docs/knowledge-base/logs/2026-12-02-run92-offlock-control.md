# Run92: off-lock control is stable but the generation verifier disagrees once

The user described the run as almost as stable as the best, with peaks 1-2 FPS
lower. The preserved journal has no failure record and the trace ends with the
title's normal `title suspended; ending the title`; there is no unhandled fault
and no descriptor-record loss warning. This is useful T034 control evidence:
`VICTORY_PROTECT_OFFLOCK=0` was the only launch delta from run91, whose title
descriptor-store AV did not recur.

It is not a clean T017 result. At 06:47:17.451778Z the verifier still reported
zero cumulative disagreements. At 06:47:18.676064Z it reported one omitted
write and used the raw-list fallback. Every later line retained that count.
T035 is now open to capture the exact span/page and reproduce it before any
collector change. Off-lock protection was disabled, so it cannot explain this
collector miss.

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
