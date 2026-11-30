# T001 checkpoint: frame-budget report contract, stopped before implementation

## State at /save

The owner asked work to stop when the current T001 subagent returned and to save
that checkpoint. T001 remains **open**. No parser/report implementation exists,
no runtime was launched, and no production code changed in this work session.

Published checkpoint: `5d590715` (`tests: pin the frame-budget report contract
before the tool (T001)`), which adds only `tests/test_frame_budget.py`. The file
contains eight standard-library, black-box CLI tests with inline synthetic
fixtures and ANSI coverage. It does not contain real game logs or fixture traces.
The agent ran `python -m py_compile` successfully; the orchestrator did **not**
run the tests. The expected next failure is the absent CLI, not a measured parser
regression. Do not claim the RED gate was run.

The tree at the checkpoint was clean except for the pre-existing untracked
`worktrees/` directory. `master` and `origin/master` were both at `5d590715`
before this session log.

## Telemetry rules established for the implementation

The report must keep sample scopes explicit rather than silently mixing them:

- Run84's 22 FPS rows reproduce 67.8 ms median, 80.5 ms p90, and 14.8 FPS
  median. Its `draws >= 500` subset has 16 rows and instead gives 74.9 ms median,
  89.0 ms p90, and 13.35 FPS median (13.3 to one decimal place). The p90
  convention to preserve is `sorted[int(0.9 * (n - 1))]`; median is
  `statistics.median`.
- GPU busy is derived, not a direct field: for every card-clock row, use the
  most recent preceding FPS row in log order and compute
  `frame_ms * busy_pct / 100`. Rows before the first FPS sample are dropped and
  counted. Run84 has 106 usable pairs: 34.74 ms median overall and 41.52 ms over
  the last 20 pairs, whose paired frame median is 80.5 ms. A same-block or
  nearest-time join is a different metric and must not replace this baseline.
- The last 30 submitting-thread rows reproduce 9.75 ms putting title bytes
  under flights' writes, 4.50 ms for copies in the card's memory, and 3.25 ms
  planning card steps.
- Guard accounting is all-thread accounting, not serial frame time. The last 30
  rows give 32.75 ms median changing protections and 625.5 blocks made
  read-only. Final samples explain the strategy's roughly 32-42 ms range.
- Workload controls come from the copystat series: submissions, title copies
  and MB, checked MB, and guard faults. Compare coverage comes from
  `card compare by declaration: per frame` lines: whole-buffer and precise-span
  pieces/MB. No other telemetry series is needed for this ticket.
- Menu-only run85 has zero world samples and must not be reported as an A/B.
  Missing series produce null/zero-count coverage, never fabricated zero-valued
  metrics. A trace with neither FPS samples nor recognized telemetry is an error;
  telemetry-only traces remain reportable with null frame metrics.
  `--require-world` on a menu-only trace is also an error.
- Two-trace comparison reports deltas and workload ratios. `matched-workload`
  requires at least five world samples per side and world draws, submissions,
  title copies, and checked-MB ratios within 0.8..1.25 inclusive; otherwise it is
  inconclusive. The comparison does not label a delta a win.

## Test contract added in 5d590715

The eight tests cover:

1. Run84's all/world anchors and configurable world-draw threshold.
2. Log-order GPU pairing, pre-FPS dropping, repeated pairs, and short-window
   labels.
3. Submit, guard, workload, and compare fields with `last30(n=N)` and
   `all_threads` scopes.
4. Identical metrics from ANSI and plain inputs.
5. Menu-only, empty, and missing traces.
6. Matched and mismatched two-trace comparisons, deltas, ratios, and verdicts.
7. Truncated, partial, and decoy lines without phantom samples.
8. Deterministic text/JSON output and complete scope/definition labels.

## Next implementation step

Resume T001 by running `python -I tests/test_frame_budget.py` and recording the
actual RED results. Then implement `scripts/frame_budget.py` using only the
Python standard library, run the eight tests, and verify the real traces without
committing them:

- run84: all 22 and world 16 anchors above; 106 GPU pairs at 34.74/41.52 ms;
  submit 9.75/4.50/3.25 ms; guard 32.75 ms and 625.5 blocks.
- run85: menu-only, world count zero.
- run86: short/crashed trace with ten FPS samples and four world samples.
- run87: world 15 samples, 71.9 ms median, 83.4 ms p90, 13.9 FPS median.

After those checks, review the implementation, update and close T001 in
`docs/knowledge-base/TODO.md` only when its completion criteria are actually
met, and push every commit immediately. No runtime A/B is implied by this
parser ticket.
