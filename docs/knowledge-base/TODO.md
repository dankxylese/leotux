# TODO tracker

The governing plan is `strategy.md`: native, full-Series-X 30 FPS requires both
CPU and GPU structural work. Correctness fixes and supporting optimizations are
tracked separately from strategic progress.

The pre-strategy and historical queue is preserved in
`TODO-pre-strategy-2026-11-30.md`. An old item returns here only as an atomic,
still-relevant ticket; its former position carries no priority.

## Selected work

Runtime evidence follows correctness dependencies and candidate readiness; structural candidates precede T011/T010:

- T034
- T017
- T038 (diagnostics), then T011 (one already-built A/B; no new supporting work)
- T010 (counter engagement only)

Implementation, in priority order:

- T042
- T040
- T039
- T004
- T008
- T009

Remove a ticket when it closes. Index-only tickets are deferred or waiting.
T012, T013, T015 and T020 return only for a structural dependency, a required
correctness gate, or no structural lane proceeding; small wins never displace big ones.

## Index

Priority is importance to the native 30 FPS strategy, with correctness
prerequisites rated by their need for a trustworthy run. Difficulty estimates
one focused implementation session, 1 easiest and 10 hardest. The line is the
issue's physical starting line in this file, not its priority.

| ID | Title | Priority (/10) | Difficulty (/10) | Issue line |
| --- | --- | ---: | ---: | ---: |
| T000 | Document the native 30 FPS strategy and run84 baseline | 10 | 2 | 101 |
| T001 | Automate the matched-run frame-budget report | 9 | 3 | 109 |
| T002 | Attribute GPU time to title and layer operations | 10 | 6 | 118 |
| T003 | Map submit-thread wait edges on one refresh path | 10 | 4 | 127 |
| T004 | Prototype fine-grained readiness for that refresh path | 10 | 7 | 137 |
| T005 | Census one hot allocation's CPU write/guard cycle | 10 | 3 | 148 |
| T006 | Implement an allocation-local dirty-block view | 10 | 8 | 158 |
| T007 | Identify one hot heap's GPU UAV-store coverage | 10 | 4 | 179 |
| T008 | Implement a GPU write journal for one covered store class | 10 | 8 | 195 |
| T009 | Batch one dominant tiny-fill shape | 8 | 5 | 210 |
| T010 | Rescue CBVs whose host address is not 256-byte aligned | 8 | 2 | 219 |
| T011 | Range-index CARDED for send_copied | 7 | 3 | 236 |
| T012 | Remove the diagnostics-only duplicate card plan | 6 | 2 | 248 |
| T013 | Instrument masked-upload eligibility | 7 | 3 | 257 |
| T014 | Benchmark AVX2 merge_piece against the scalar loop | 4 | 2 | 266 |
| T015 | Prove placed-UAV address provenance and binding | 7 | 3 | 275 |
| T016 | Probe cross-queue fetch/write overlap with FETCH_CHECK | 7 | 2 | 284 |
| T033 | Make descriptor API record stores safe on guarded heaps | 10 | 3 | 295 |
| T034 | Close title descriptor-store all-view guard refusal | 10 | 6 | 323 |
| T037 | Record refused unguard_blocks give-backs per block | 9 | 4 | 417 |
| T035 | Make whole-span epoch verification fail closed on runtime disagreement | 10 | 6 | 442 |
| T036 | Stop reporting 5-second CARD_KINDS totals as per-frame | 9 | 3 | 488 |
| T017 | A/B the first structural CPU candidate | 9 | 2 | 520 |
| T018 | A/B the first GPU write-journal candidate | 10 | 2 | 536 |
| T019 | Fail closed on remapped and page-written journal overflow | 8 | 3 | 548 |
| T020 | Widen GLC coherence and store-proven UAV inference | 7 | 5 | 560 |
| T021 | Measure per-range block visits and price the dirty-index delta | 10 | 3 | 571 |
| T022 | Verify generation collector skips at runtime | 10 | 3 | 585 |
| T023 | A/B the Series X card-copy threshold | 9 | 2 | 604 |
| T024 | Skip empty pending locks in send_copied | 9 | 2 | 614 |
| T025 | Move retired-object destruction off the landing thread | 8 | 5 | 625 |
| T026 | Probe residual guard batching after coalescing | 9 | 4 | 635 |
| T027 | Census the GPU-only aliasing pool | 8 | 3 | 645 |
| T028 | Join adjacent card-step copies | 8 | 6 | 656 |
| T029 | Instrument cross-queue borrow waits | 8 | 2 | 667 |
| T030 | Census live and idle card-copy coverage | 8 | 3 | 677 |
| T031 | Probe never-made placed texture views | 7 | 3 | 687 |
| T032 | Implement DSP convolution | 6 | 5 | 698 |
| T038 | Bound the relay fetch guard by the copy's hashed extent | 10 | 4 | 708 |
| T039 | Attribute whole-span premise lapses with lock-free provenance | 10 | 5 | 733 |
| T040 | Measure the whole-span note window | 10 | 3 | 769 |
| T041 | Record terminal write-fault decline provenance | 10 | 5 | 808 |
| T042 | Capture terminal write-fault give-back attempts | 10 | 5 | 847 |

## Ticket rules

- One issue is scoped to one focused session. If the work grows, finish the
  current session's deliverable or leave it open and create a new atomic issue;
  do not keep extending the original scope.
- `[ ]` is open and `[x]` is closed. Do not use a third state.
- Selected-work membership selects work; physical issue position does not.
- Update the index and its starting line whenever an issue is added, removed,
  renamed, or moved. Verify IDs, selected-work membership, and line numbers before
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

## [x] T007 — Identify one hot heap's GPU UAV-store coverage

Session outcome: select one hot heap and enumerate every shader/UAV store class
that can write it, current declaration coverage, and required conservative
fallbacks.

Done when: a report gives expected compare reduction and a go/no-go for one
covered store class. No emitted-code change in this ticket.

Evidence: `a8cb631` passed independent review; close wording `101400b`. The
report gives a conditional GO for untyped `buffer_store_dword`/`_dwordx2`/
`_dwordx3`/`_dwordx4` only, with no quotable compare reduction or frame share.
T008 must complete the per-key compare and store-class censuses first. Typed/
format, byte/short and atomics, image stores and raw-address stores are NO-GO
in this ticket. Documentation-only; no runtime or emitted-code change.

## [ ] T008 — Implement a GPU write journal for one covered store class

Depends on: T007's GO. Selected for mandatory censuses only; no journal production before they pass.

Entry gate from T007: complete per-key compare/store-class censuses, pendings
per dispatch, broad-fallback rate and journal atomics. If untyped dword stores
do not dominate or the journal resolves to broad, stop with a negative verdict.

Session outcome: instrument one store class to mark dirty pieces and restrict
comparison to journaled regions with conservative fallback for all others.

Done when: scalar/result equivalence and fallback tests pass, translator/cache
versioning is handled, and instrumentation cost is measurable. Runtime net-GPU
validation belongs to T018.

## [ ] T009 — Batch one dominant tiny-fill shape

Session outcome: classify To::Slot, To::Buffer and already-CPU fills, then merge
one dominant adjacent card-read range per submission without changing bytes/order.
Host realization is excluded: our host fills are already batched.
Done when: tests cover layout/ordering, destination and command counters engage,
and an upchecked A/B measures both GPU time and submit-thread time. Do not batch
unrelated fill families or use the reverted fill-shadow path.

## [ ] T010 — Rescue CBVs whose host address is not 256-byte aligned

Session outcome: use an exact aligned host copy instead of returning a null CBV
when `shadow.gpu(address) % 256 != 0`.

Done when: a deterministic descriptor test proves an aligned, non-null view
with the correct bytes; rescued/still-null counters show engagement; copy cost
is bounded. Run84 hit the existing warning once at `0xdce38cbb0`.

Deterministic evidence: integration `3a42f6f1` passed focused 9/9 CBV and 2/2
exact-fill gates; full prefixed gate 555/3/42 has exactly the three established
runner-exposure failures. Two descriptor-lifecycle reviews passed at `1378e928`
and the final integrated review passed at `3a42f6f1`. T010 is merged and
runtime-awaiting, not closed: `run-dirs/leotux-t010/conditions-3a42f6f1.txt`
requires world engagement, clean correctness counters and rescued > 0. Zero
rescued is inconclusive; no timing verdict is allowed.

## [ ] T011 — Range-index CARDED for send_copied

Session outcome: retain range information with carded shadows and prefilter
`send_copied` to overlapping copies instead of upgrading every entry first.

Done when: overlapping, disjoint, multi-shadow, pending-write, and teardown
tests prove no missed update, with counters for visited versus copied shadows.
Follow with an upchecked A/B; run84's related last-30 median was 4.5 ms.

Depends on: T038. Both timing arms run with FETCH_CHECK off, because the check
changes fetch volume and landing cost.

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

Depends on: T038. Stays parked until the T038 diagnostics run passes.

## [x] T033 — Make descriptor API record stores safe on guarded heaps

Blocks: T017.

Session outcome: `record` (the vVIE store run90b died in at
`victory.exe+0x7cf825`), `create_rtv` and `create_dsv` write their descriptor
records through `titlewrite::put` on Windows instead of a raw host store;
mirror a record only when it was written whole; report a failed write through
`watch::lost`; and give DSV no second raw store after a failed first write.

Scope: the three entry points and their caller-side mirror/report. The
registered safe copy, its `VICTORY_SAFE_COPY=0` `WriteProcessMemory` fallback
and their read-only and overlap tests already exist in `titlewrite`. The
guards, the journal and the host heaps do not change. `copy_simple` already
takes this shape (run82) and is the pattern for the rest.

Done when: focused read-only failure and writable success controls pass for
`record`, `create_rtv` and `create_dsv`; a failed write mirrors nothing and
publishes no slot; the same controls pass with `VICTORY_SAFE_COPY=0`; the full
serial gate reports only the known pre-existing census guarded-page failure;
independent reviews pass. T017 then takes its corrective run on the new binary.

Evidence: e28bb75b (production), e31df3d3 (full serial 598/1/42 with only the
known census failure), 74e954d2 (review notes). All six focused tests pass in
both safe-copy modes; all three raw-store RED cases were measured separately.
Two independent verification passes. T017 carries the tracked half-open runtime
evidence requirement: zero unhandled faults and descriptor `watch::lost` count.

## [ ] T034 — Close title descriptor-store all-view guard refusal

Blocks: T017. Merged with T035 in the integ-t034-t035 worktree; no active production writer.

Session outcome: reproduce run91's title-side descriptor store fault at the
real watch handler, identify the exact refused view/region and its guard
provenance, then repair that state without weakening title-owned read-only
negative controls or resuming a half-open physical page.

Evidence: run91 (candidate c5694f53) reached 12 world samples with zero
verifier disagreements and zero descriptor `watch::lost` warnings, then exited
5 at title image `+0x4d9f059` (`vmovups %ymm0,(%rcx,%rsi)`) writing
`0x893ffe20`. First chance was read-only and the unhandled report read-write.
The destination allocation begins with `vVIE`; off-lock protections were active.
Run76/run83 hit the sibling descriptor store `+0x4e9b4e2`; run83's protected-
alias fix and run84's clean run do not cover this remaining all-view/desync path.

Additional register from the T035 follow-up gate: `no_write_to_resting_views_is_lost_between_askers`
reported `635339 is not after 635348` at `watch.rs:12766`, a write through view
`6e4d` answered from a resting block's bits with no journal note. This is the
T034 lost-write class, not T035 and not a flake; it passed three isolated runs
and the full rerun, and needs the same provenance diagnostics.

First control, with a fresh green light: the same binary and rate-1 verification,
but `VICTORY_PROTECT_OFFLOCK=0`. A clean run alone does not prove the mechanism;
a recurring crash acquits that switch of being sufficient. If the fault recurs,
capture the refused view/region before changing production behavior.

Done when: a deterministic RED drives the real handler; the fix preserves all-
view coherence and foreign/title-owned protections; the full serial gate and
two memory-model reviews pass; and a world-scene run has zero unhandled faults,
zero verifier disagreements and zero descriptor record losses. No generic title
store skip. Do not broaden into T033 or the generation collector unless evidence
convicts a specific interaction. The first off-lock slice is not a class close:
T037 covers `unguard_blocks`' discarded give-back answer separately.

Deterministic evidence: current-master integration `2d5c3875` passed 547/0/42
and a fresh combined memory-model review at that exact HEAD. T034 is merged but
remains open. Run95-t034-guard reached nine world samples with zero verifier
disagreements or descriptor losses, then exited 5 on an unhandled title-image
`+0x1d9f06` write to read-only view address `0x8e619308`. The first `regions_of`
partial-success theory and its foreign-section RED were independently rejected:
the fault region is owned by its allocation clause, and run95 also predates T037's
unguard-provenance fix. No new production patch was made. Corrected candidate
`2aca0f88` (T034+T035+T010+T037, no T038) had the final composed review and a
fresh focused 2/2. Run96-t034-t037-guard then closed normally with 15 world
samples, zero unhandled faults and zero descriptor losses, but one whole-span
disagreement; T035's fail-closed path withheld the clean answer and took the
ordinary copy. T039 was then built and passed two memory-model reviews. Run97
reached ten world samples with zero epoch disagreements or descriptor losses,
but exited 5 at title-image `+0x35a4a82` on a 32-byte store to `0x8e646f58`.
Independent pause review established a guard-side decline, not a layer defect or
its gate; it rejected the proposed two-view fixture as setup-invalid. No source
change is justified yet. The next approved T034 candidate needs the existing
fault book at 545/550/555 seconds to identify the protection author and path;
do not relaunch `98b821b1`. T034's implementation is merged on master but the
ticket remains open for runtime evidence; T039 remains open and unmerged.

Run98-t034-t039-faultbook used the new, independently reviewed candidate
`31641b2f` (master `80e4674d` plus T039; rejected binaries were not reused).
It reached 14 world samples with a clean title shutdown, zero unhandled faults
and zero descriptor losses, but one whole-span disagreement rejects the gate.
The exact event is span `0x8b5eae00..0x8b5eb0e8`, since 31784, page
`0x8b5e0000`, written_at 31807, class=note. T039 therefore identified a journal
note in the two-read window, not a premise lapse. The 545/550/555-second fault
book never armed in the 156-second run, leaving that diagnostic gap open.
Recorded as rejected-correctness in the external performance store; all timing
is non-comparative. Root-cause the note before another candidate. Do not start
T017/T038/T011/T010 until a corrected candidate has a clean T034 gate.

Run99-t034-t040-window used the explicitly greenlit, reviewed `86de421b`
candidate with T040. It exited 5 after 81.801 seconds and three world samples
at title-image `+0x18849c`, writing `0x89fcffe8`; first chance was read-only
and the later report read-write. There were zero whole-span/collection
disagreements and zero descriptor losses, so T040 had no note event to measure.
The run is rejected-crash and gives no timing verdict. Its 235,784-record fault
book proves 15 earlier same-site Fault/Site/Taken sequences on block `0x89fc`,
with no Alias/Open/Ours records: ordinary recovery worked repeatedly, but the
fatal post-capture decline remains unattributed. Root-cause that transition;
do not relaunch `86de421b` or start the dependent queue.

Run100-t034-t041-decline used the explicitly greenlit, reviewed `803450d9`
candidate. It exited 5 after 122.350 seconds and nine world samples at title-
image `+0x325bd6c`, writing `0x89fef028`; first chance was read-only and the
later report read-write. One earlier class=note whole-span disagreement also
rejects correctness: page `0x8b520000`, written_at 96018, read_at 96017,
window=1. Descriptor-record losses were zero and off-lock telemetry engaged.
T041 preserved gate=tail on block `0x89fe`, loops=3, opened=0, refused=false,
writable=false, bit=false, in-flight=false, regions=false/true, elsewhere=0,
with all guard marks false. Six fault books are preserved. The tracker records
rejected-crash; all timing is non-comparative. Root-cause the tail transition
and note producer before another candidate; do not relaunch `803450d9` or start
the dependent queue.

## [x] T037 — Record refused unguard_blocks give-backs per block

Depends on: T034's off-lock provenance pattern. T034's first review named this
as a separate atomic issue, not a reason to widen that slice.

Session outcome: `unguard_blocks` currently strips protected/clean/PUBLISHED,
calls `make_writable` and discards its answer. Make refusal leave exact per-block
`desynced` provenance without changing its success path, aliases or foreign/
title-owned protections. Cover the regroup/Held-drop state through the real
handler so the missing end-to-end seam is closed where practical.

Done when: a deterministic RED proves a refused give-back no longer leaves a
read-only, entry-less, bit-less and record-less block; success leaves no record;
the full serial gate and two memory-model reviews pass. T034's runtime arm
remains separate evidence; do not call the guard-refusal class closed while this
producer stays silent.

Evidence: production `df647088`; focused 14/14, discriminating mutation and
restored pair 2/2; branch full serial 549/0/42. Two memory-model reviews passed
at `e5e72da4`. Final integration `2aca0f88` passed the composed review, focused
2/2 and full prefixed 557/3/42 with exactly the three established runner-
exposure failures; full unprefixed 549/11/42 has only T010's explicit no-device
failures. T037 is merged and closed with no separate runtime request. The
pre-existing guard-ownership observations are recorded in its lane log.

## [x] T035 — Make whole-span epoch verification fail closed on runtime disagreement

Blocks: T017. Merged with T034; no active production writer. Its runtime arm passed before T034's.

Session outcome: diagnose run92's actual whole-span epoch disagreement, make
its second opinion fail closed rather than returning the clean answer it just
contradicted, and separate whole-span from collection disagreement accounting.
Do not change T006's collector unless a collection-specific error is observed.

Evidence: run92-offlock0 (candidate c5694f53) closed without an unhandled fault
or descriptor-record loss and reached 16 world samples, but the rate-1 verifier
recorded one disagreement. The trace's exact ERROR at 06:46:20.519698Z is
`epoch_compare`: span `0x8b586980..0x8b586c00`, page `0x8b580000`, since
112269, written at 112541. The cumulative counter changed from zero at
06:46:20.468607Z to one at 06:46:25.647642Z. No
`journal collection left out a page` error exists, while collection verification
remained active. The whole-span path has no raw-list fallback: after
`clean && !walk`, `Shadow::epoch_clean_at` can still return the clean answer and
skip the copy. The leading hypothesis is a clean/second-opinion TOCTOU, with a
published-only transition as the alternative; neither is yet root-caused.

First step: a deterministic RED through the real `Shadow::epoch_clean_at` seam
that forces a genuine clean answer followed by a disagreeing second opinion,
with an early-transition control. Capture the summary/published/taken state
needed to distinguish those mechanisms and split the shared counters. Do not
claim a collector miss or change collection behavior from this evidence.

Done when: a disagreeing second opinion cannot return clean; whole-span and
collection disagreements are separately attributable; focused and full serial
gates plus two memory-model reviews pass; and a clean world run has zero
disagreements of either class, zero unhandled faults and zero descriptor-record
losses. The collection verifier's raw-list fallback remains present for every
T017 arm.

Deterministic evidence: integration `28a4d499` preceded the second PASS and
is preserved; real-method RED, focused 3/3 and exact-HEAD gate 545/0/42.
Successful reviews: `cf24f441` and `9bbeee1e`; the second PASS followed the
recorded `53e58ca6`/`5acf19ba` evidence/wording FAILs and forward corrections.
Runtime evidence: run94-t035-epoch, candidate 842c52dc, valid-world-run with 16
world samples, clean title shutdown, zero unhandled faults, zero whole-span or
collection disagreements and zero descriptor losses. Generation walk, refresh
epochs and rate-1 verification were confirmed engaged. The user observed 4-5 FPS
below best on average; neither that observation nor the stored telemetry is a
timing verdict under rate-1 verification. Recorded in the external performance
store; T035 is closed.

## [x] T036 — Stop reporting 5-second CARD_KINDS totals as per-frame

Session outcome: remove the false per-frame precision from `frame_budget.py`
and its comparisons, replace it with the every-line CARD_STATS/CARD_PASSES
basis where available, and prevent T007/T008 from sizing a declaration from
incompatible drain windows.

Evidence: independent T007 review (deleg_c5e11a49) found `card_kinds()` is
drained only on the five-second host line while `frames` resets on the roughly
one-second meter line. Run91's 129,052 pieces / 8,457.6 MB is therefore not a
per-frame value. The every-line counter in the neighbouring block is 33,587
pieces (about 2.15 GB), and the claimed 80,736-piece heap contribution exceeds
it. The run91 minimum of the other series is 2,278, not 24,128.

Scope: synthetic cadence regression first; no rescaling by an assumed 5/1
ratio. Suppress or clearly label the incompatible metric and exclude it from
workload comparisons. Preserve valid every-line counters and document that
historical `compare.whole_*` values cannot support a percentage or KEEP/REVERT
verdict. Do not change production counters in this measurement ticket.

Done when: the old inflation is RED on a synthetic five-second/one-second
fixture; corrected output cannot call the drained value per-frame; existing
frame-budget and tracker tests pass; independent review passes; T007's report
uses only the corrected basis or leaves T008 sizing to its class census.

Evidence: integrated close `7651148b`; parser production `6bc70dbe` and meter-
tick fix `08006bb7`. Final gates: 12 frame-budget, 24 tracker and 14 CI-
registration tests pass; all four run91/run92 reports are byte-identical to the
reviewed references. Independent reviews passed at `58c4c9d4` and `05d7e143`.
Drained `compare.*` values are excluded from deltas/workload; the genuine
per-frame compare basis is `card.pieces_compared`.

## [ ] T017 — A/B the first structural CPU candidate

Depends on: T004 or T006, T033, T034 and T035 (descriptor stores, title guard
recovery and the generation collector sound), plus the user's runtime green
light. Runtime evidence waits for a reviewed post-T034/T035 candidate.

Session outcome: run matched control/candidate conditions with upcheck and
preserve full logs, workload controls, median/p90, and mechanism counters.

Done when: a keep/revert decision names the actual critical-path change. Green
unit tests alone cannot close this ticket. The T033 corrective run must have
zero unhandled faults and must count any `watch::lost` warnings for
`descriptor record`, `descriptor render target record` and `descriptor depth
record`: dropped records are a correctness failure to triage before timing,
not a clean generation-walk result.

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

## [ ] T023 — A/B the Series X card-copy threshold
Depends on: T017 and a fresh runtime green light. Indexed only before both.

Session outcome: compare the current 16 GiB tier's 4 MiB card-copy line with
`VICTORY_CARD_BUFFERS_MIN_KB=64`, with no other change, at one save and stopping
point. Read the submit copy-back term and paired GPU busy, not FPS alone.

Done when: a matched report gives keep/revert and states whether GPU cost rose
more than the submit term fell. The local 1080p win is not a Series X result.

## [ ] T024 — Skip empty pending locks in send_copied
Depends on: T017; runtime measurement needs a separate green light.

Session outcome: use the existing `no_pending()` fast path before the
`pending` lock in `send_copied`, with fast/slow engagement counters. This is a
call-site change, not a new pending-state mechanism.

Done when: tests prove the empty fast path and that every declared range still
takes the slow path, with mutation coverage and a matched report of the 4.5 ms
copies-in-card-memory term. T011's range index remains separate.

## [ ] T025 — Move retired-object destruction off the landing thread
Depends on: T017; runtime measurement needs a separate green light.

Session outcome: implement a bounded, default-off `VICTORY_BURY_ASIDE` worker
for retired objects, preserving retirement order and the existing BURY_LAG
telemetry. Keep the negative high-priority/unbounded configurations closed.

Done when: deterministic lifecycle tests pass, VRAM/queue bounds are explicit,
and a scene-start A/B reports landing-thread stalls and frames over 60 ms.

## [ ] T026 — Probe residual guard batching after coalescing
Depends on: T017, the protection-coalescing verdict and T004's design. Indexed
only before all three; this ticket is a probe, not a guard-model port.

Session outcome: measure current guards/frame, guard-lock wait share and
re-protections, then map Foxhound's `guard_ahead` onto the current journal.

Done when: a report decides whether residual work justifies an implementation
ticket or the path is already covered. No new guard switch in this ticket.

## [ ] T027 — Census the GPU-only aliasing pool
Depends on: T017.

Session outcome: identify the render-target aliasing pool by its protection,
kind and flags, then measure its MiB and share of guard sets, write-watch asks
and up-copies without changing behavior.

Done when: the report establishes whether CPU reads exist and whether the pool
is material (at least 5% of guard traffic). Only then scope GPU-only handling;
otherwise close the path.

## [ ] T028 — Join adjacent card-step copies
Depends on: T017; implementation follows a count showing the class is material.

Session outcome: first count joinable card-step copies, then implement
`VICTORY_CARD_STEPS_JOIN` for adjacent places with a default-off switch and
unchanged 256-byte CBV-slot alignment.

Done when: tests cover ordering, alignment and T021's counters, and a matched
A/B reports copies/frame, commands/frame and submit time. No join when the
measured class is absent.

## [ ] T029 — Instrument cross-queue borrow waits
Depends on: T017.

Session outcome: add only the two counters: passes ended by an unmet memory-
value wait, and of those, waits another queue's already-lined entry can write,
including entries between them.

Done when: a report gives frequency and distance. Below one/frame closes the
path; 4-6 earns a separately reviewed JOIN_BORROW implementation ticket.

## [ ] T030 — Census live and idle card-copy coverage
Depends on: T017.

Session outcome: implement read-only card-copy coverage, 10 s/60 s idle aging
and texture-pool fill census behind a switch, without reclaiming anything.

Done when: a full-run report distinguishes live from cold card memory and
supports or rejects a separate idle-release ticket. No VRAM-budget or frame
claim from the count alone.

## [ ] T031 — Probe never-made placed texture views
Depends on: T017; coordinate with, but do not duplicate, T015's placed-UAV
provenance work.

Session outcome: count bounded, read-only placed texture view slots with
`made == 0`, excluding deliberately unmade buffer views and using the existing
mirror path.

Done when: the count decides whether Northstar's bounded heap audit is needed.
Zero closes; non-zero requires a correctness fixture before any remake path.

## [ ] T032 — Implement DSP convolution
Depends on: T017 only to keep its binary and A/B environment unchanged.

Session outcome: port the tested partitioned DSP convolver and title IR-layout
validation, replacing the current silent return with deterministic processing.

Done when: direct-convolution and title-layout tests pass on this tree, invalid
layouts fail explicitly, and a phone-call/reverb smoke reports stream block
counts and refusals. This is audio work, not a frame-time candidate.

## [ ] T038 — Bound the relay fetch guard by the copy's hashed extent

Blocks: T011 and T016. Merged at 421b2449 after two independent PASS reviews
and merged serial 562/3/43; runtime-awaiting with preserved candidate/conditions.

Session outcome: the relay guard bounds a hashed fetch by the copy's unrounded
length, although the tail extent is raised to the 16-byte compare step. Extract
the existing wrong predicate unchanged, prove the run93 RED through that production
seam, then change only its bound to `card_hash_size()`.

Evidence: run93-t011-control, candidate c5694f53, failed closed on a four-byte
padding extent inside a 64 KiB-rounded card allocation. Independent root-cause
verification confirmed no out-of-bounds read and no pad-byte merge. The guard,
extent construction and merge are unchanged on current master.

Done when: the behavior-preserving extraction is separate; tests alone fail on
the old predicate and pass after its one-expression fix; run103, len+16,
by_address and residue-sweep controls hold; a separate ignored upcheck fixture
uses ODD=(4<<20)-4 with a write at ODD-256 and proves the padded bytes are never
merged, while the existing aligned fixture remains the control; two independent
reviews pass. A later separately approved diagnostics run uses FETCH_CHECK,
RELAY_COPY and UPCOPY_CHECK with rate-1 epoch verification, reaches at least five
world samples, and has a clean exit with zero disagreements or descriptor losses.
No FPS verdict from that diagnostics run. T011 timing arms keep FETCH_CHECK off.

## [ ] T039 — Attribute whole-span premise lapses with lock-free provenance

Blocks: T034 and T017. Runtime diagnostics only; no refresh-decision change.

Session outcome: run96 proved a clean summary can be followed by a refusing walk
with no journal note (`page=0x0`, `written_at=0`). Capture the PUBLISHED/BESIDE
words at the existing reads and record a lock-free last-clear path marker at
every clear, so the next disagreement names its class, exact block and clearing
path. No Guards or journal-write lock may be taken under the copy's notes lock;
a marker collision answers unknown, never a false attribution.

Done when: any behavior-preserving seam is separate from the failing tests; the
real epoch path pins a note-free clear in a 64-block span at a nonzero block,
the BESIDE variant, republish-before-report, marker provenance and collision,
and the existing clear-before-read/no-window controls; intentional RED is
measured before implementation; focused and full serial gates plus two memory-
model reviews pass. The epoch counter and fail-closed return stay unchanged,
the declared meaning is widened additively, and no premise lapse is relabelled
as acceptable. A later T034 run uses the same rate-1 correctness conditions and
reports class/block/clear on any recurrence. Runtime evidence belongs to T034;
no FPS verdict and no T006 collector change without collection-specific evidence.

Runtime evidence: run97-t034-t039-guard reached ten world samples with zero
whole-span or collection disagreements and zero descriptor losses, then exited 5
at title-image `+0x35a4a82`. There was no premise-lapse to classify and no
evidence of T039 involvement in the crash. T039 remains unmerged; its next
runtime use is subordinate to T034's fault-book investigation, not a timing arm.

Run98-t034-t039-faultbook, composed at `31641b2f`, reached 14 world samples and
closed cleanly with no unhandled fault or descriptor loss. Its one whole-span
disagreement was class=note (`page=0x8b5e0000`, `written_at=31807`), not a
premise lapse: the journal had a note in the two-read window, with no failing
PUBLISHED/BESIDE block to attribute. This rejects T034 and gives no timing
verdict. The next investigation is the note's producer and timing, not a change
to T039's fail-closed or capture behavior.

## [ ] T040 — Measure the whole-span note window

Blocks: T034 and T017. Diagnostics only; no refresh-decision or gate change.

Depends on: T039 and run98's class=note evidence. The read-only root-cause report
is `leonida-reviews/run98-epoch-note-dig.md`: the note was minted by another
thread between the clean summary and the second journal read, and T035 correctly
withheld the clean answer. Its producer remains unknown; no verifier weakening
or single-snapshot semantic change is in scope.

Session outcome: add deterministic tests proving (1) a note the clean read
already saw is not a disagreement and (2) a note in a one-block window is
class=note with no PUBLISHED/BESIDE block attribution. Capture the asking counter
once, immediately after the clean answer, and report `read_at=` and
`window=written_at-read_at` on the existing rare line. One relaxed atomic load,
no lock and no change to the fail-closed return, counters or refresh decisions.

Done when: the behavior-preserving test seams are separate; intentional RED is
measured before the `read_at`/`window` implementation; focused and full serial
gates pass with only the established baseline failures; a fresh verifier returns
no substantive findings (substantive findings require correction and another
independent verifier); and the next T034 run reports the window on any note-class
recurrence. Producer attribution remains separate; no FPS verdict.

Deterministic evidence: inert contract `1104ca90`, tests `0d692312` and
`ac96053e`; intended RED measured at `ca10105d` (None vs Some(2)) and
`88f989f8` (None vs Some(3)). Production `4fc9ace2` passed focused 13/13 and
full prefixed serial 572/3/43 with exactly the established baseline. Fresh
review at `86de421b` passed with cosmetic documentation notes only. Run99 had
zero note-class disagreements but crashed before five world samples, so its
runtime reporting gate remained unexercised.

Run100 exercised T040's reporting on a class=note whole-span disagreement:
span `0x8b525900..0x8b525920`, page `0x8b520000`, written_at 96018,
read_at 96017, window=1. The reader lost the journal hand-off on the very next
asking. This is diagnostic evidence only; the run separately crashed and the
note producer remains under investigation. Do not treat the measurement as a
T034 pass or weaken the verifier.

## [x] T041 — Record terminal write-fault decline provenance

Blocks: T034 and T017. Diagnostics only; no resume-decision or protection change.

Depends on: run99's evidence in `leonida-reviews/run99-guard-crash-dig.md`.
The guards made the page read-only and successfully recovered the same block 15
times, but the fatal post-capture gate is unattributed: unbookmarked fault,
refused give-back, or a give-back that did not cover the fault address. Successful
fault-book records cannot distinguish them.

Session outcome: record one unconditional terminal diagnostic at each
`EXCEPTION_CONTINUE_SEARCH` in `watch::on_write`, independent of the fault book's
40-frame window. Name the gate and preserve the fault block/page, PROTECTED bit,
guard-set memberships, IN_FLIGHT, writable answer, region-walk all/any result,
alias/elsewhere count, opened/refused and mapping-change state. Take no new guard
or journal lock and change no resume, counter, protection or refresh decision.
No title-store skip and no two-view or guard-then-split fixture with an invalid
protection precondition.

Done when: an inert diagnostic contract is separate from tests; existing
DecliningProbe and give-back seams drive two constructible decline states and
prove exactly one record with the correct gate id; intentional RED is measured
before implementation; focused and full serial gates pass with only the
established failures; a fresh verifier finds no substantive issue (substantive
findings require correction and another independent verifier); and the next T034
run preserves the terminal record on any recurrence. No FPS verdict.

Runtime evidence: run100-t034-t041-decline preserved exactly one terminal record
on the fatal write to `0x89fef028`: gate=tail, block `0x89fe`, page
`0x89fef000`, off `0x28`, loops=3, opened=0, refused=false, writable=false,
bit=false, in-flight=false, regions=false/true, elsewhere=0, changes=197314,
thread=776, and every listed guard mark false. The instrumentation contract
engaged as designed. This names the terminal gate but does not acquit or convict
a production mechanism by itself; root-cause analysis is in flight and the run
is rejected on both the unhandled fault and a separate class=note disagreement.
The root-cause report and bounded capture design are
`leonida-reviews/run100-guard-decline-dig.md`; its final fresh verdict is PASS
with cosmetic-only notes. T041 is closed; T042 owns that next diagnostic.

## [ ] T042 — Capture terminal write-fault give-back attempts

Blocks: T034 and T017. Diagnostics only; no guard, protection, refresh, counter
or resume-decision change. Depends on T041 and run100's evidence.

Session outcome: record all one-to-five `came_back` open attempts with ordinal,
pre-open entry/desynced and opened/refused outcomes, the last attempt's Marks,
watched and IN_FLIGHT, the off-lock/fallback answers, the ended reason, and the
CHANGING/no-open case. Capture is fixed-size and allocation-free, reads only
under the shard lock the open already holds, and preserves every existing
decision and non-tail path. Do not retry `marks_of` or duplicate guard state.

Done when: an inert diagnostic contract is separate from tests; intentional RED
is measured through the real decline path before implementation; tests cover a
refused re-guarded entry, later re-guards, E5 and E2, alias-mode entry=0, one
and five attempts, CHANGING, pre-open clean/desynced timing, non-tail paths and
fixture call sites; focused and full serial gates pass with only the
established failures; and a fresh verifier returns no substantive finding
(substantive findings require correction and another independent verifier).
The next T034 candidate needs this evidence, composed review and a separate
explicit owner green light. No FPS verdict.

Lane: `worktrees/t042-decline-attempts`, branch
`leotux-t042-decline-attempts`, base `803450d9`. State: review-complete and
unmerged at `2a9d99c`; build/preserve a T034 diagnostic candidate next, then
request separate runtime approval. Independent memory-model PASS and final
incremental PASS. Focused 10/10, four discriminating mutations killed, full
prefixed serial 586/3/43 with exactly the established baseline
(`run-dirs/review-gates/t042/`). Reviewed design:
`leonida-reviews/run100-guard-decline-dig.md` §10.
