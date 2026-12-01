# TODO tracker

The governing plan is `strategy.md`: native, full-Series-X 30 FPS requires both
CPU and GPU structural work. Correctness fixes and supporting optimizations are
tracked separately from strategic progress.

The pre-strategy and historical queue is preserved in
`TODO-pre-strategy-2026-11-30.md`. An old item returns here only as an atomic,
still-relevant ticket; its former position carries no priority.

## Queue

Open tickets currently selected for implementation, one ID per entry:

- T017
- T007
- T010
- T020
- T004
- T011
- T012
- T013
- T009
- T015

Remove a ticket from this list when it closes. Tickets present only in the
index are deferred or waiting on a dependency/runtime approval.

## Index

Priority is importance to the native 30 FPS strategy, with correctness
prerequisites rated by their need for a trustworthy run. Difficulty estimates
one focused implementation session, 1 easiest and 10 hardest. The line is the
issue's physical starting line in this file, not its priority.

| ID | Title | Priority (/10) | Difficulty (/10) | Issue line |
| --- | --- | ---: | ---: | ---: |
| T000 | Document the native 30 FPS strategy and run84 baseline | 10 | 2 | 77 |
| T001 | Automate the matched-run frame-budget report | 9 | 3 | 85 |
| T002 | Attribute GPU time to title and layer operations | 10 | 6 | 94 |
| T003 | Map submit-thread wait edges on one refresh path | 10 | 4 | 103 |
| T004 | Prototype fine-grained readiness for that refresh path | 10 | 7 | 113 |
| T005 | Census one hot allocation's CPU write/guard cycle | 10 | 3 | 124 |
| T006 | Implement an allocation-local dirty-block view | 10 | 8 | 134 |
| T007 | Identify one hot heap's GPU UAV-store coverage | 10 | 4 | 155 |
| T008 | Implement a GPU write journal for one covered store class | 10 | 8 | 164 |
| T009 | Batch one dominant tiny-fill shape | 8 | 5 | 175 |
| T010 | Rescue CBVs whose host address is not 256-byte aligned | 8 | 2 | 184 |
| T011 | Range-index CARDED for send_copied | 7 | 3 | 193 |
| T012 | Remove the diagnostics-only duplicate card plan | 6 | 2 | 202 |
| T013 | Instrument masked-upload eligibility | 7 | 3 | 211 |
| T014 | Benchmark AVX2 merge_piece against the scalar loop | 4 | 2 | 220 |
| T015 | Prove placed-UAV address provenance and binding | 7 | 3 | 229 |
| T016 | Probe cross-queue fetch/write overlap with FETCH_CHECK | 7 | 2 | 238 |
| T017 | A/B the first structural CPU candidate | 9 | 2 | 247 |
| T018 | A/B the first GPU write-journal candidate | 10 | 2 | 258 |
| T019 | Fail closed on remapped and page-written journal overflow | 8 | 3 | 270 |
| T020 | Widen GLC coherence and store-proven UAV inference | 7 | 5 | 282 |
| T021 | Measure per-range block visits and price the dirty-index delta | 10 | 3 | 293 |
| T022 | Verify generation collector skips at runtime | 10 | 3 | 307 |

## Ticket rules

- One issue is scoped to one focused session. If the work grows, finish the
  current session's deliverable or leave it open and create a new atomic issue;
  do not keep extending the original scope.
- `[ ]` is open and `[x]` is closed. Do not use a third state.
- Queue membership selects work; physical issue position does not.
- Update the index and its starting line whenever an issue is added, removed,
  renamed, or moved. Verify IDs, queue membership, and line numbers before
  committing.
- A runtime A/B requires the user's separate green light immediately before
  launch. An implementation ticket being closed is not launch approval.

## Issues

## [x] T000 — Document the native 30 FPS strategy and run84 baseline

Session outcome: established the two-wall CPU/GPU analysis, plain-language
shared-memory explanation, 20/25/30 FPS milestones, and decision gates.

Evidence: root `strategy.md`; run84 closed normally with exit status 0 at the
established stopping point. Closed by commits e20525c and b1d6c1b.

## [x] T001 — Automate the matched-run frame-budget report

Session outcome: add a small parser/report for median and p90 frame time,
workload controls, submit-side terms, paired GPU-busy milliseconds, protection
cost, and compare coverage from a named trace.

Done when: it reproduces the recorded run84 values and emits a compact report
suitable for every A/B log without hand calculations.

## [x] T002 — Attribute GPU time to title and layer operations

Session outcome: add timestamp accounting separating title command lists, card
compares, fills, copies/uploads, and other layer-owned work.

Done when: deterministic checks/builds pass and each operation has an
identifiable GPU-time counter. No FPS claim from the instrumentation itself;
T018 or a later baseline run consumes the measurements.

## [x] T003 — Map submit-thread wait edges on one refresh path

Session outcome: select the largest measurable refresh wait and document the
exact functions, buffer generations, and dependency edges from producer to the
submission that waits.

Done when: a short design note names the smallest safe readiness unit and the
wait that can be removed without allowing stale reads. No production behavior
changes in this ticket.

## [ ] T004 — Prototype fine-grained readiness for that refresh path

Depends on: T003.

Session outcome: implement range/resource-level readiness for the selected
path instead of waiting for its entire refresh group.

Done when: tests cover independent ranges, true read-after-write dependencies,
failure/refusal paths, mapping changes, and resource destruction; no missed or
stale write is possible. Runtime keep/revert evidence belongs to T017.

## [x] T005 — Census one hot allocation's CPU write/guard cycle

Session outcome: choose one allocation from measured protection heat and count
its writes, fault opens, re-protections, refreshes, and eligible exact-store
coverage.

Done when: the report gives a go/no-go for an allocation-local dirty journal,
including uncovered write classes and the complete fallback. Do not change
tracking behavior in this ticket.

## [x] T006 — Implement an allocation-local dirty-block view

Depends on: T005 and T021; both returned the bounded generation-stamp GO.

Session outcome: implement the 174 MiB key's generation-stamped dirty-since-copy
read view over the existing journal, guards unchanged. Snapshot the requested
span's copy stamps before one journal asking; unknown/absent summaries and
`VICTORY_GENERATION_WALK=0` use the existing journal list and walk.

Done when: tests pin the exact `max(page, ranged)` cutoff, never-taken and
hot/open coverage, `again_at` only for copied pages, conservative snapshot aging,
summary-off/uncovered fallback, and a third random-refresh arm with identical
runs/copies/bytes and strictly fewer visits at least once. A local replay
includes snapshot and enumeration cost and beats the existing walk within the
report's 0.3 ms/frame enumeration budget. Runtime A/B belongs to T017.

Evidence: 8811dd32. Full serial gate 591 passed, 1 known census failure, 42
ignored; diagnostics-off focused 12/12. Replay is 1.17x cheaper collection at
43.5 us/frame, not an FPS claim. Three independent reviews passed; all findings
were resolved. T017 awaits the user's separate runtime green light.

## [ ] T007 — Identify one hot heap's GPU UAV-store coverage

Session outcome: select one hot heap and enumerate every shader/UAV store class
that can write it, current declaration coverage, and required conservative
fallbacks.

Done when: a report gives expected compare reduction and a go/no-go for one
covered store class. No emitted-code change in this ticket.

## [ ] T008 — Implement a GPU write journal for one covered store class

Depends on: T007 returning GO, and is not queued before then.

Session outcome: instrument one store class to mark dirty pieces and restrict
comparison to journaled regions with conservative fallback for all others.

Done when: scalar/result equivalence and fallback tests pass, translator/cache
versioning is handled, and instrumentation cost is measurable. Runtime net-GPU
validation belongs to T018.

## [ ] T009 — Batch one dominant tiny-fill shape

Session outcome: choose the most frequent compatible fill shape and batch its
operations per submission without changing bytes or ordering.

Done when: tests cover layout and ordering, command-count counters demonstrate
engagement, and an upchecked runtime A/B can compare GPU time. Do not batch
unrelated fill families in the same ticket.

## [ ] T010 — Rescue CBVs whose host address is not 256-byte aligned

Session outcome: use an exact aligned host copy instead of returning a null CBV
when `shadow.gpu(address) % 256 != 0`.

Done when: a deterministic descriptor test proves an aligned, non-null view
with the correct bytes; rescued/still-null counters show engagement; copy cost
is bounded. Run84 hit the existing warning once at `0xdce38cbb0`.

## [ ] T011 — Range-index CARDED for send_copied

Session outcome: retain range information with carded shadows and prefilter
`send_copied` to overlapping copies instead of upgrading every entry first.

Done when: overlapping, disjoint, multi-shadow, pending-write, and teardown
tests prove no missed update, with counters for visited versus copied shadows.
Follow with an upchecked A/B; run84's related last-30 median was 4.5 ms.

## [ ] T012 — Remove the diagnostics-only duplicate card plan

Session outcome: avoid or reuse the second `plan()` currently used only for
`port_rt::BY_ORDER` accounting.

Done when: duplicate-call count/time is measured, diagnostic meaning is
preserved or explicitly retired, and tests/builds pass. Run84's 3.25 ms whole
planning median is not the expected saving.

## [ ] T013 — Instrument masked-upload eligibility

Session outcome: count word runs, bytes, and engagements for title words under
in-flight writes, without adding the masked GPU pass.

Done when: a run report can decide whether eligible volume justifies a separate
implementation ticket. Run84's related last-30 submit-side median was 9.75 ms;
this is not a forecast of savings.

## [ ] T014 — Benchmark AVX2 merge_piece against the scalar loop

Session outcome: add scalar-equivalence coverage and a local AVX2/scalar
microbenchmark with cached feature detection.

Done when: outputs are bit-identical over lengths/offsets and the report says
whether real merged-byte volume justifies an implementation/runtime ticket.
Deferred until higher-priority structural work is underway.

## [ ] T015 — Prove placed-UAV address provenance and binding

Session outcome: trace why null placed-UAV records carry `address=0x0` and
whether those views are bound to meaningful title resources.

Done when: the address owner and binding path are named, with enough evidence
to accept or reject mirroring. Do not create an ALLOW_UNORDERED_ACCESS host
texture until that proof exists.

## [ ] T016 — Probe cross-queue fetch/write overlap with FETCH_CHECK

Session outcome: in a separately approved run, enable the existing
`VICTORY_FETCH_CHECK=1` and record mid-flight catches and their cost.

Done when: a report says whether the overlap is observed. Zero catches leaves
fetchguard unported; nonzero catches earn a new implementation ticket with a
fence/wait-cost design.

## [ ] T017 — A/B the first structural CPU candidate

Depends on: T004 or T006, plus the user's runtime green light. Not queued
before a reviewed candidate exists.

Session outcome: run matched control/candidate conditions with upcheck and
preserve full logs, workload controls, median/p90, and mechanism counters.

Done when: a keep/revert decision names the actual critical-path change. Green
unit tests alone cannot close this ticket.

## [ ] T018 — A/B the first GPU write-journal candidate

Depends on: T008, T002 attribution, and the user's runtime green light. Not
queued before a reviewed candidate exists.

Session outcome: measure compare coverage, journal overhead, title/layer GPU
time, frame distribution, and correctness under matched conditions.

Done when: a keep/revert decision proves net GPU savings and no missed store.
If title GPU time alone remains above 33.3 ms after layer reduction, record
that boundary in `strategy.md` rather than claiming a CPU-side solution.

## [x] T019 — Fail closed on remapped and page-written journal overflow

Session outcome: preserve every placed texture update when either bounded range
journal overflows, with independent full-slot rescans instead of dropped ranges.

Done when: both producers keep `1 << 15` and their existing counters; consumers
preserve join/retain/due semantics, page-written rescans remain gated by
`page_writes` bit 2, and focused plus full tests pass.

Evidence: bc77c0ab and 1440b7b8; focused 46/46; integrated 578/1/41 with only
the baseline census failure; independent review passed.

## [ ] T020 — Widen GLC coherence and store-proven UAV inference

Session outcome: port only the two sound parts of klbf-lab's shader change:
mark actual UAV accesses globally coherent when GLC requires it and infer UAV
when a store/atomic proves the descriptor is written. Keep `used_kind` authority.

Done when: deterministic translator tests cover heap-picked/store cases and
table SRV negatives, the cache version bumps, and no glc-only read promotion,
images, Smem or root descriptors occur. GPU/debug-layer acceptance is required
before any broader glc-only promotion.

## [x] T021 — Measure per-range block visits and price the dirty-index delta

Session outcome: add diagnostics for per-(address,len) visited/copied blocks,
then price the dirty view against `block_last`/`untouched`, including per-note
fan-out and the whole-run fallback rate.

Done when: a report selects a bit set or per-page generation stamp and gives
T006 a GO/NO-GO. No tracking behavior changes in this ticket. Runtime counter
engagement requires the user's separate green light immediately before launch.

Evidence: run89 and `t021-dirty-index-decision.md` select per-page generation
stamps and give T006 a bounded GO. The final review's cutoff-ownership,
lock-order, fallback, equality-test and benchmark corrections are folded in.

## [x] T022 — Verify generation collector skips at runtime

Depends on: T006.

Session outcome: add a sampled runtime verifier for the per-block generation
collector. With `VICTORY_EPOCH_VERIFY=1` and rate 1, every skipped dirty page
must be checked against the journal's raw list and any disagreement must return
the raw list fail closed with a visible counter.

Done when: deterministic tests prove a dropped dirty page is caught and falls
back, ordinary collector behavior is unchanged with verification off, and an
independent review passes. Runtime engagement and the A/B verdict belong to
T017.

Evidence: 2b966063. Focused fault/control tests pass; full gate 592 passed, 1
known census failure, 42 ignored; two independent reviews passed. Rate 1 is a
correctness-only pass whose per-range time includes verification. T017's timed
candidate and control both run without `VICTORY_EPOCH_VERIFY`.
