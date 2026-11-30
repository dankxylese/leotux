# T021 instrumentation landed; measurement remains open

The per-(address,len) visited/copied-block diagnostics are implemented and
reviewed at 7898348c. T021 is NOT closed: no runtime counter reading or T006
GO/NO-GO has been produced.

## Test evidence

- 9f2a58a2 committed three range-report tests alone. The orchestrator measured
  the expected RED: one missing `ranges` import and six two-extra-argument
  errors, seven total.
- 7979ec82 implemented the counters. The three range tests plus the sparse-walk
  source-counting test pass. The latter had been added with implementation, so
  it was also applied by itself to the pre-implementation tree: eight missing
  `copied`-field errors confirmed its RED, alongside the original seven.
- Independent review passed, then requested gating the run-list count out of
  non-diagnostics builds and direct piece-dedup coverage. 7898348c adds both;
  the focused re-review passed.
- Five focused tests pass. The final serial renderer gate measured 583 passed,
  1 failed, 41 ignored, with only the pre-existing census guarded-page failure.
  Diagnostics-off library and test checks pass. Added-line security and
  clean-room scans are clear.

## Counter meaning and limitations

Rows are keyed by `(address,len)`, not a unique host-copy identity. `copied` is
the number of 64 KiB blocks the walk selected, once per block however many
4 KiB parts it contains; it is not the number of bytes or sub-block pages sent.
The selection is recorded at walk time and can precede the deferred take by a
few microseconds.

A zero walked/copied pair is ambiguous between an epoch-clean skip, an unwatched
whole refresh, and a walk that selected nothing. Whole-copy paths deliberately
return zero blocks. Before using a zero-heavy row for T006, the runtime report
must separate those cases with the existing whole-copy line or add a per-row
marker; do not read zero as proof that no refresh work occurred.

Non-diagnostics builds do not execute `blocks_in`; the new reporting work is
compiled only for tests/diagnostics.

## Next

A fresh user green light is required before the ordinary counter-engagement run.
That report must measure the selected 174 MiB range key, explain zero rows, and
then price a bit set versus per-page generation stamps against
`block_last`/`untouched`, including per-note fan-out and a fallback-rate sweep.
T006 remains unqueued and no saving or FPS effect is claimed.
