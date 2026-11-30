# Run85–87: guard validation and the null-container scan

## Outcome

The run80 guard work is merged and published on master. The final split-protection
and unknown-region fixes passed their focused regressions, two independent reviews,
and the merged-master gates. The inherited wave64 test expectations were repaired.
A new run86 title-race crash was root-caused and received its own fail-closed
recovery, tests, and two independent reviews. Run87 then closed normally without a
crash and with performance in the established range.

The specific new `VICTORY_SKIP_NULL_SCAN` path did **not** fire in run87. Its unit
acceptance test and production wiring are verified, but title-side engagement is
not. Do not describe run87 as proof that the recovery engaged.

## Published commits

- `69dc57fa` — refuse split protections during block/run give-back and treat a
  failed or non-advancing region walk as unknown, never absent. The four focused
  regressions were measured RED before the fix and GREEN afterward. Two fresh
  integrated reviews passed. Merged-master gates were victory-gpu 521 passed / 0
  failed / 41 ignored and victory-loader 79 passed / 0 failed; diag and release
  builds passed.
- `d5b264e6` — update two wave64 branch expectations for the existing
  `(branches, unsafe_loop)` tuple. This was inherited test debt, reproduced at the
  pre-merge baseline, not a merge regression. The focused tests and matched suite
  were run; the suite still has the unrelated zero-DXIL-digest stub-pipeline
  failure below.
- `215de8cc` — tests-only acceptance and fail-closed controls for run86's bounded
  null-container scan. The main test was measured RED at the intended epilogue
  assertion; altered-exit, altered-back-edge, and nonzero-base controls passed.
- `d75e26d8` — add independent `VICTORY_SKIP_NULL_SCAN` and `NULL_SCAN_SKIPS`.
  The exact loop head, count read, empty back-edge, register state, and function
  epilogue are required before landing once on that epilogue. The generic chain
  guard and its eight-per-site/60-second breaker are unchanged.
- `80205869` — add the truncated-code-page refusal control. Final serial Wine
  loader gate: **85 passed, 0 failed**. Diag and release builds passed. Two fresh
  reviews of `215de8cc..80205869` passed with no blocking defect.

## Run85 — invalid gameplay comparison

Artifacts: `run-dirs/leotux-run85/`.

The run stayed on the title screen for 11m25s and was closed normally. Every FPS
sample was the title's 30 FPS / 33.3 ms frame with about 13 draws, not world
rendering. It is neither survival evidence for a world-streaming race nor an FPS
A/B. This distinction is now in the runbook.

## Run86 — null-chain loop-breaker crash

Artifacts: `run-dirs/leotux-run86/`; journal and trace are preserved there.

The title entered the world and exited with code 5 after about one minute. The
fault was a read of `0x18` at image offset `0x4f4207d`, with a null `r13` base.
Disassembly proved that the load sits in a bounded 24-slot loop. The generic
load-of-zero answer takes the loop's back edge, so one empty-container scan needs
24 faults at the same RIP. The shared eight-skip allowance refused the ninth at
`rdi=8`; the first eight skips and refusal occurred within about 240 microseconds.

The null-arm shortcut is semantically the loop's own empty return: the exact null
arm does not write the container base or publish records, and the branch-derived
landing is the function's real epilogue. The caller's stack and saved registers
are preserved. Raising the generic cap would only move the failure and was
rejected.

Run86 produced only four world samples (median 83.0 ms), too few for a performance
verdict. Its last two samples were 64.3 and 65.6 ms. The pre-change run84 already
had a different null-chain skip, so the title race predates the give-back query
change. Whether the extra query shifted this interleaving is unproven; no lost
write or causal attribution to `69dc57fa` was established.

## Run87 — clean stability smoke, recovery not engaged

Artifacts: `run-dirs/leotux-run87/`, including `run87.journal`, `run87.log`, and
`run87-trace.log`.

The run included the expected shader retranslation after the binary change, then
entered the world and was closed normally. systemd reported success / exit status
0 over 4m47s wall time, with a 14.2 GiB memory peak. No unhandled exception or
null-guard warning occurred.

World frames (`draws >= 500`): 15 samples, **71.9 ms median**, **83.4 ms p90**,
**13.9 FPS median**. Run84's comparable world filter had 16 samples at 74.9 ms
median, 89.0 ms p90, and 13.3 FPS median. Scene and workload variance remain;
this supports parity / no large regression, not an optimization win and not an
isolated measurement of the one-VirtualQuery give-back cost.

`NULL_SCAN_SKIPS`, null-chain, null-vtable, small-write, and null-probe warnings
were all absent. Therefore the new recovery was not exercised by the title. Its
correctness evidence is the deterministic RED/GREEN test, exact disassembly, and
two reviews; one clean game run cannot add engagement evidence.

## Residuals and next queue position

- The title's underlying transient-null/publication race remains. The recovery is
  survival behavior, not a producer/consumer repair.
- More than eight independent scans at the same RIP within 60 seconds still hit
  the shared refusal policy. Watch `NULL_SCAN_SKIPS` and the per-site warning on a
  future run that actually engages the shape.
- The query-to-`VirtualProtect` interval remains non-atomic, as recorded in the
  guard review and runbook.
- The unrelated shader test `emit::tests::stub_pipeline_is_created` still fails
  because vkd3d-proton accepts a zero DXIL digest. The two wave64 expectation
  repairs did not address it.
- The strategic queue in `docs/knowledge-base/TODO.md` is unchanged. T001
  (automate the matched-run frame-budget report) is the next queued item; no new
  strategic ticket was added for this correctness work.
