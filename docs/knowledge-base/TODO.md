# TODO tracker

The governing plan is `strategy.md`: native, full-Series-X 30 FPS requires both
CPU and GPU structural work. Correctness fixes and supporting optimizations are
tracked separately from strategic progress.

The pre-strategy and historical queue is preserved in
`TODO-pre-strategy-2026-11-30.md`. An old item returns here only as an atomic,
still-relevant ticket; its former position carries no priority.

## Selected work

Runtime evidence follows correctness dependencies and candidate readiness; structural candidates precede T011/T010:

- T045 (the per-frame regression bisect; its arms are runs, each with its own green light)
- T017
- T038 (diagnostics), then T011 (one already-built A/B; no new supporting work)
- T010 (counter engagement only)

Implementation, in priority order:

- T040
- T039
- T008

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
| T000 | Document the native 30 FPS strategy and run84 baseline | 10 | 2 | 103 |
| T001 | Automate the matched-run frame-budget report | 9 | 3 | 111 |
| T002 | Attribute GPU time to title and layer operations | 10 | 6 | 120 |
| T003 | Map submit-thread wait edges on one refresh path | 10 | 4 | 129 |
| T004 | Prototype fine-grained readiness for that refresh path | 10 | 7 | 139 |
| T005 | Census one hot allocation's CPU write/guard cycle | 10 | 3 | 178 |
| T006 | Implement an allocation-local dirty-block view | 10 | 8 | 188 |
| T007 | Identify one hot heap's GPU UAV-store coverage | 10 | 4 | 209 |
| T008 | Implement a GPU write journal for one covered store class | 10 | 8 | 225 |
| T009 | Batch one dominant tiny-fill shape | 8 | 5 | 282 |
| T010 | Rescue CBVs whose host address is not 256-byte aligned | 8 | 2 | 299 |
| T011 | Range-index CARDED for send_copied | 7 | 3 | 324 |
| T012 | Remove the diagnostics-only duplicate card plan | 6 | 2 | 379 |
| T013 | Instrument masked-upload eligibility | 7 | 3 | 388 |
| T014 | Benchmark AVX2 merge_piece against the scalar loop | 4 | 2 | 397 |
| T015 | Prove placed-UAV address provenance and binding | 7 | 3 | 406 |
| T016 | Probe cross-queue fetch/write overlap with FETCH_CHECK | 7 | 2 | 415 |
| T033 | Make descriptor API record stores safe on guarded heaps | 10 | 3 | 426 |
| T034 | Close title descriptor-store all-view guard refusal | 10 | 6 | 454 |
| T037 | Record refused unguard_blocks give-backs per block | 9 | 4 | 560 |
| T035 | Make whole-span epoch verification fail closed on runtime disagreement | 10 | 6 | 585 |
| T036 | Stop reporting 5-second CARD_KINDS totals as per-frame | 9 | 3 | 631 |
| T017 | A/B the first structural CPU candidate | 9 | 2 | 663 |
| T018 | A/B the first GPU write-journal candidate | 10 | 2 | 897 |
| T019 | Fail closed on remapped and page-written journal overflow | 8 | 3 | 987 |
| T020 | Widen GLC coherence and store-proven UAV inference | 7 | 5 | 999 |
| T021 | Measure per-range block visits and price the dirty-index delta | 10 | 3 | 1010 |
| T022 | Verify generation collector skips at runtime | 10 | 3 | 1024 |
| T023 | A/B the Series X card-copy threshold | 9 | 2 | 1043 |
| T024 | Skip empty pending locks in send_copied | 9 | 2 | 1053 |
| T025 | Move retired-object destruction off the landing thread | 8 | 5 | 1064 |
| T026 | Probe residual guard batching after coalescing | 9 | 4 | 1074 |
| T027 | Census the GPU-only aliasing pool | 8 | 3 | 1084 |
| T028 | Join adjacent card-step copies | 8 | 6 | 1095 |
| T029 | Instrument cross-queue borrow waits | 8 | 2 | 1106 |
| T030 | Census live and idle card-copy coverage | 8 | 3 | 1116 |
| T031 | Probe never-made placed texture views | 7 | 3 | 1126 |
| T032 | Implement DSP convolution | 6 | 5 | 1137 |
| T038 | Bound the relay fetch guard by the copy's hashed extent | 10 | 4 | 1147 |
| T039 | Attribute whole-span premise lapses with lock-free provenance | 10 | 5 | 1179 |
| T040 | Measure the whole-span note window | 10 | 3 | 1216 |
| T041 | Record terminal write-fault decline provenance | 10 | 5 | 1258 |
| T042 | Capture terminal write-fault give-back attempts | 10 | 5 | 1297 |
| T043 | The guard's unbookmarked read-only block (the in-world write crash) | 10 | 6 | 909 |
| T044 | The title's null container read (the run107b crash) | 8 | 3 | 970 |
| T045 | Recover the per-frame regression since 72dce458 (~17 ms) — named: the T010 merge (20.6 ms) | 10 | 4 | 1345 |
| T047 | Make T010's CBV rescue affordable (20.6 ms/frame) | 10 | 5 | 1458 |
| T046 | A read-only store fault on a page our own check calls writable | 9 | 4 | 1434 |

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

## [x] T004 — Prototype fine-grained readiness for that refresh path

Depends on: T003.

Session outcome: implement range/resource-level readiness for the selected
path instead of waiting for its entire refresh group.

Done when: tests cover independent ranges, true read-after-write dependencies,
failure/refusal paths, mapping changes, and resource destruction; no missed or
stale write is possible. Runtime keep/revert evidence belongs to T017.

Lane: `worktrees/t004-fine-readiness`, branch `leotux-t004-fine-readiness`.
State: GREEN, review pending at `2ea9f51d`; inert seam `833aeb99`, tests
`1fa401fa`, production `f27093ed`, orchestrator Arc/lifetime build fixes
`2ea9f51d`, all pushed. All six discriminating tests and all nine controls pass;
full serial 568/3/43 has exactly the established runner-exposure failures.
Epoch, prefix-join and flush-resolution mutations were killed, with the restored
flush control green (`run-dirs/review-gates/t004/`). The catch-unwind and
`resolve_all` mutations and the switch control were measured later, in the lane
log's mutation sections and `run-dirs/review-gates/t004/`. No runtime candidate
or benefit is claimed. Design and commands: `run-dirs/fleet/t004-findings.md`.

Update 2026-12-03 (evening): HEAD `94f1edfd`. Two review rounds closed: the
plan's claim now re-checks `pending_epoch` at every later use (`2a273cb9`), and
the second-use fixture's runs are in the copy's own span with its byte assertion
restored (`f9e6f2f9`). Measured: four focused tests GREEN, both mutation orders
kill the corrected test (the queue assertion, then the byte assertion), full
serial 573/2/43 with only the descriptor exposure pair. The bed-realism audit
that put the other plan-bed tests into their copies' spans (`f843cbb9`) was
reverted (`cc8e9edd`): with real spans the bed's journal notes collide with the
sparse walk's armed-asks check (a test-isolation defect; three remediations
measured, none cleared it). **Follow-up (not yet a ticket):** redo the bed
realism together with the journal-note isolation fix, then the ordering test
becomes meaningful. Third verdict: cosmetic only, folded in at `8dfe3c5a`.
T004 merged at `31a3999f`; merged-master serial **599/2/43**, only the two
established descriptor exposure failures. Closed 2026-12-04 — the bed-realism
follow-up is the one item it leaves behind, and runtime keep/revert belongs to
T017.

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

Census design: `run-dirs/fleet/t008-findings.md`. Split into T008a translator/
cache class metadata (no host.rs), T008b pure cardcensus, T008c declaration/plan
plumbing after T004, and T008d report parsing. **T008a is merged at `95f6f660`**:
its first review FAILed the evidence package, the corrections added an arm-derived
coverage test and a measured index-3 class control, and the second independent
verdict passed with cosmetic notes. Merged-master gate: full prefixed serial
**589 passed, 2 failed, 43 ignored**, only the two established descriptor
exposure failures. Native store suite 14/14; added-arm RED measured with
`buffer_store_dwordx8`; the Windows index-3 mutation killed its target
(`run-dirs/review-gates/t008a/`). **T008b** is in `worktrees/t008b-cardcensus`,
branch `leotux-t008b-cardcensus` (base `845933b`): the pure `cardcensus.rs`
module, cfg-gated to `all(windows, diagnostics)`, no host.rs call sites. Its
first verdict FAILed only the guard contract (it pinned the drain inside the
switch-gated `late_line` and allowed zero calls); the correction requires
exactly one literal `cardcensus::line(frames);` at the meter call site, outside
`fn late_line` and every five-second block, plus a per-stage covered split so
the M term is computable. Focused tests 8/8 with `--features diagnostics`; the
non-feature full serial is 565/2/43. **T008c** (host.rs/draw.rs/shadow.rs) waits
for T004 and carries the verdict's F2-F5 items. No journal production or
emitted-SPIR-V change is authorized. The D/U/P/T/F/M gate must pass in a later
separately approved diagnostics run before any journal code; arbitrary compare
savings are not assumed.

Integration 2026-12-03: **T008c is merged at `1b1e2b13`** (declaration/plan
plumbing: `planned` beside both plan pushes, `declaration` per pre-join
declaration, `pending` from `State::dispatch`/`drew`, class+stage through
`Step::GpuWrite`/`Declared`/`CardRange`, and the meter drain with the T008b
`#[ignore]` deleted). Four verdicts; the three substantive ones were fail-open
layers of one class chain, each fixed and pinned by a test killed by mutation:
the list's dedupe key is class+stage-aware, `StoreClass::NONE` is absorbing in
the join (not its OR identity), and `picked::with` adds a picked range beside a
classed one instead of swallowing it. **T008d is merged at `5a55f662`**
(`scripts/frame_budget.py` parses `card.census.*` and `trace.census` with four
refusal reasons, and `--journal-gate` answers §5 with eleven terms including
the three special STOPs; it accepts both fallback labels). Merged-master gate
602/2/43, the two established descriptor failures; frame_budget 21, tracker 24,
i18n 9, CI-registration 14. The D/U/P/T/F/M arm (run107) is still not built or
queued, and no journal production is authorized until it passes. Note for that
run: the class-aware join makes extents that also carry an unclassed
(looked/picked) declaration read `unknown view`, so the first run's `D` will
sit below what the old plumbing implied for placed and planned-copy extents.

## [x] T009 — Batch one dominant tiny-fill shape

Closed as a measured NO-GO on 2026-12-03; no production change or runtime run.
The read-only census/design is `run-dirs/fleet/t009-findings.md`. Run84's 74
in-world blocks have a median 3,162 card fills/frame: 480 B 53.3%, 656 B 21.3%
and 32 B 11.4%. To::Slot CBV destinations require 256-byte alignment, so only
non-final members whose lengths are multiples of 256 can share one adjacent
read. Those lengths are just 18 fills/frame (0.7%) before requiring source
adjacency, capping the proposed merge at <=18 commands/frame and an estimated
<=0.05-0.12 ms, below run-to-run spread. To::Buffer is ~2 fills/frame; already-CPU
fills are separately batched and excluded. To::Copy remains T028's distinct
population. The old 2,622-commands and 0.8-2 ms figures are estimates, not
per-command attribution. Do not implement the merge or revive fill-shadow; the
closed-path entry records the alignment ceiling. T009's classification work is
complete and its merge arm needs no census run because the measured histogram
already supplies a hard upper bound below the strategic stop threshold.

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

Runtime result 2026-12-05 (`run117-t010-cbv`, clean, rate 1, 22 world samples): **the mechanism
engages** — `constant buffer views off the host's 256 bytes per frame: 466-579 rescued with an exact
aligned copy (237-288 KB of view bytes), 0.1-0.4 left null`; verifier `verified 1`, disagreements 0
since the start, descriptor-record losses 0, clean shutdown, no unhandled fault. **Still open:** the
0.1-0.4 views a frame left null are the target-class residual the conditions say to triage before
closing — they are a follow-up, not a failure of the arm. No timing claim: verification at rate 1
makes this run's 96.9 ms median unquotable.

## [ ] T011 — Range-index CARDED for send_copied

Session outcome: retain range information with carded shadows and prefilter
`send_copied` to overlapping copies instead of upgrading every entry first.

Done when: overlapping, disjoint, multi-shadow, pending-write, and teardown
tests prove no missed update, with counters for visited versus copied shadows.
Follow with an upchecked A/B; run84's related last-30 median was 4.5 ms.

Depends on: T038. Both timing arms run with FETCH_CHECK off, because the check
changes fetch volume and landing cost.

Runtime result 2026-12-05 (both arms on the 11.23 stack, `RBTREE=0`): **matched-workload, +96.9 % mean
fps, median 160.65 → 78.75 ms** (`run120-t011-index` against `run119-t011-control`, ratios draws 0.99,
submissions 1.02, copies 0.82, checked MB 0.91). The decomposition puts the difference in prepare
residual 97.1 → 44.6 ms, copies 50.1 → 25.5 ms (0.65 → 0.61 ms/MB), copy-back 55.7 → 19.6, and the
frame-start edge **present → first list call 32.9 → 2.0 ms**. The new `scanned` counter prints on 31
per-frame lines in the index arm and on none in the control (the instrument postdates the base).
Caveat that decides the merge: this pair prices the **branch against its own base** (`c5694f53`,
12-01), and that base is slower than master's 12-04 build on the same stack (run116, median 89.8 ms),
so the +97 % is not the branch's net contribution on master. Before merging, build master + the
branch and run it as its own matched arm against run116's configuration.

Master pair, 2026-12-05 (`run121-control` 7aeb15ad vs `run121-arm` 4f69149c, 32 in-world samples each,
fresh exe stems, identical switches): **INCONCLUSIVE by the pair's own gate.** The arm logged one
`descriptor record` loss (`title memory not written … what="descriptor record" at=0x1ae6e0 len=12`,
15:32:39), against zero in the control and zero in every other run today, so the tracker records it
`rejected-correctness` and `compare_records` answers `incomparable` (`current-rejected-correctness`).
Context only, and the file forbids reading a row from it: the windows are flat — control 97.0 ms /
residual 61.4 / copies 23.6 ms (0.60 ms/MB) vs arm 97.2 / 62.1 / 25.6 (0.63), draws ratio 0.95 — so
the base pair's +82 ms does **not** reproduce on master at this window's resolution (±12 ms = 2 SE at
32 samples). The loss needs one repeat before it is read: one event is a signal, not a verdict; a
recurrence makes the branch unmergeable as it stands. Attribution limit unchanged: T011's `scanned`
counter reads 0/0/0 on all 43 lines of the arm, so no win or loss here can be pinned to the index path.

Repeat, 2026-12-05 (`run122-t011-arm-repeat`, 4f69149c, clean, 33 samples, fresh stem): **no
descriptor loss recurred** (0 counted; the one `descriptor copy` line is not one of the classes), so
the pair's gate is met and it reads **row (b), flat** — control 97.0 ms / residual 61.4 vs arm
99.5 / 64.8 over 32 samples each (Δ +2.5 ms, inside the ±12 ms bar; draws 0.95). So the branch is
**not measurably additive on master**, and its own base-pair +82 ms does not reproduce there. The
Merge is now a judgement with no measured gain to buy, and one unreproduced descriptor-loss event on
the record: on this evidence it is not worth taking. `best-run` (dde5b8d9) still carries the fast,
pre-crash-fix point.

**Correction, 2026-12-05 18:49 — the +96.9 % pair is WITHDRAWN. Its control does not reproduce.**
Re-running the control itself (`c5694f53`, same binary SHA `7e00e02d…`, same switches, fresh stem —
`run125-t011-base`) reads **82.5 ms over 19 in-world samples** (mean 85.5, p90 98.6), against
run119's 160.65 over 24. Two runs of the same binary differ by 2×, so `run119` was an outlier and the
"+96.9 % matched-workload" figure is not a measurement of T011: against the reproduced base the
branch's `run120` 78.75 is ~4 ms, inside this scene's noise. What survives is the master pair —
master + T011 flat (Δ +2.5 ms at 32 samples) — and the attribution limit (`scanned` 0/0/0). The
branch is not worth merging on any measured gain; the earlier claim is withdrawn, not softened.
`run125` also crashed (`ucrtbase.dll+0x171b9`, write to a read-only page) and logged one
descriptor-record loss — the pre-T043 guard hole, as expected on a 12-01 build.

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

## [x] T034 — Close title descriptor-store all-view guard refusal

Closed by Run101's clean world-scene evidence; merged with T035 in the integ-t034-t035 worktree; no active production writer.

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

Run101-t034-t042-attempts used the explicitly greenlit, reviewed `2a9d99c0`
candidate (Run100's composition plus T042). It closed normally with 15 world
samples, zero unhandled faults, zero whole-span or collection disagreements and
zero descriptor-record losses. Off-lock telemetry engaged and seven fault books
were preserved. No tail decline occurred, so T042's attempt capture was not
exercised. The tracker records valid-world-run; systemctl reports status 0 and
Result=success. The collected journal has no Main-process-exited line, so the
tracker stores status null and no wall time rather than inventing either. Rate-1
verification and the owner's ~4-FPS-below-best observation are not timing
verdicts. This satisfies T034's clean correctness gate and unblocks preparation
of the post-T034 T017 three-arm candidate; T038/T011/T010 remain behind T017.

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

Run101 cleared T034 on 2026-12-03. Post-T034 candidate `6d79d010` was built and
preserved as `run-dirs/leotux-t017/candidate-victory-6d79d010.exe`, SHA-256
`c4ea54156d45eba86b12784f59a7f51422b4650e9ecbb83c26d5c13700a4a249`.
Conditions: `run-dirs/leotux-t017/conditions-6d79d010.txt`. The same binary is
queued for run102-t017-verify (generation on, rate-1 correctness plus upcheck
and fault books), then run103-t017-candidate (generation on, verification off),
then run104-t017-control (generation off, verification off). This binary omits
T039-T042, so run102 re-earns T034/T033 and any disagreement is unattributed.
The owner pre-greenlit these three arms on 2026-12-03; evaluate each before the
next. The first fresh review PASSed the code composition but FAILed the launch
conditions (arm parsing, explicit REFRESH_EPOCH, upcheck/fault-book gates).
Those conditions are corrected and full-token tracker parsing now resolves
1/0/0. The second independent review PASSed with no substantive findings
(`run-dirs/fleet/t017-candidate-review2.md`). Run102 exited cleanly with seven
world samples, zero unhandled faults, zero whole-span/collection disagreements
and zero descriptor losses, but its required upcheck gate rejects correctness:
31 nonzero lines begin at frame 6743 with older values over card-written words
and at-rest CPU/GPU divergence. The generic tracker records valid-world-run
because it does not count upcheck mismatches; that label is not the T017 gate
verdict. The owner's 0-4 FPS/hanging observation and the rate-1/upcheck median
0.300 FPS are not a T006 timing result. Run103/104 are held pending the two
read-only root-cause digs (`leonida-reviews/run102-upcheck-semantics.md` and
`run102-generation-dig.md`). The existing caught-between fixture then failed
with FETCH_CHECK=0 (12/12 wrong in title memory; [0,0,0]) and passed with
FETCH_CHECK=1 (0/12 wrong; [24,12,12]), convicting a mid-flight fetch/landing
class, but not run102's path (`run-dirs/review-gates/run102/`). Run102 used
stage 2 with RELAY_COPY unset, so the torn check was never constructed. The
run105 review FAILed the proposed diagnostic: RELAY=1 and RELAY_COPY=1 would
change the configuration and create then repair a different mechanism, while a
flat zero-upcheck gate would be invalid and the fault books missed the onset.
Its conditions file is marked DO NOT LAUNCH. The producer remains unidentified;
T006 is acquitted only in the observed population. Next: written instrument/
population design with stratified acceptance, then a new reviewed arm and a
separate owner green light. No other runtime arm starts.

Run106-t017-fetch1 (2026-12-03) settled the leading hypothesis. The same
candidate and settings as run102 ran with the one behavioural change
`VICTORY_FETCH_CHECK=1`; the check was active (77-88 fetched pieces checked per
frame, 8-13 suspects per frame) and the at-rest divergence persisted and grew
over eight population-qualified looks (3.14M -> 28.39M words, the same five
spans in all eight), with 613 older-word send lines and 168 reads under a
flight (run102: 132). Reading: the mid-flight fetch/landing class is real but is
**not** run102's mass — H1 is not the explanation, T006 is not convicted, and
the relay/up-copy hypotheses (H2/H3) remain. No T017 verdict; the 0.5 FPS is the
checker's ~12 s at-rest look holding the submission lock. Record:
performance.jsonl `run106-t017-fetch1-run2` and the queue's COMPLETE section.
The launcher's defaults (`RELAY=2`, `RELAY_COPY=1`) were in force for run102, so
run105-review's "RELAY_COPY unset" is corrected in the record. The next
one-factor discriminator is `VICTORY_RELAY=0` on the same binary: its
conditions are written and reviewed (`run-dirs/leotux-t017/conditions-relay0.txt`,
four verdicts, the last PASS WITH NOTES with cosmetic notes only) and it is
queued as run108-t017-relay0 awaiting the owner's explicit green light.

**run108-t017-relay0 ran (2026-12-04 00:05Z) and is valid-world-run**: the switch
took (zero relay / sent-ahead / fetch-check lines), the scene was reached (96
card lines between the last sub-10-copy look and the first qualified one, onset
frame 1481), and nine population-qualified looks (102-104 copies, 1018-1028 MB)
followed to onset+134 s. With the relay's send/merge class structurally absent
the divergence **persisted and grew** 1,314,077 -> 29,374,698 words (the trace's
own summary line over the nine qualified looks; an earlier quote of 1,314,076 ->
27,115,879 was the sum of the 16 printed detail blocks, a floor) (16 spans per
look; the five reference spans at seven consecutive looks, 6.15M -> 12.05M
words). The pre-registered persistence row is met (last 22.4x the first, last
>= 1M, nine looks from onset with the last at +134 s) => **consistent with
H3-family; H2 is contradicted for the mass**. No T017 verdict, no FPS or
KEEP/REVERT; the tracker refuses an FPS comparison as `inconclusive-workload`.
The arm is slow by construction: every submission takes the waited path, the
GPU is idle behind the CPU (median 4% busy), and the only sub-1-FPS samples are
the at-rest looks themselves (each holds the submission lock ~12 s). Next
instrument is run107's per-cell ledger, which can name the producer; the census
that would have helped is merged but this binary predates it.

**run109-t008-census (2026-12-04) and the ledger.** The census arm ran on master
`83a98c9b` and the gate STOPs (D 0.0002, U 0.9998). The cause is not the
translator and not the cache: no production path can mint a classless view, and
the multiplier is the NONE-absorbing join — `D ≈ p_dword^k` with k 3.7-6 and
p_dword 0.21, which reproduces the 2 % exactly. The lever is the join's
granularity (declaration ranges vs joined spans), not coverage, and the ceiling
is computable from run109's own pre-join lines. `P/T` also fails by population
(T is the median over all 17 CARD_STATS samples, 10 of them menu zeros; the
world median is 44,698), a T008d patch. Records:
`docs/knowledge-base/logs/2026-12-04-run109-census-stop-coverage.md` and
`run-dirs/fleet/t008-coverage-diagnosis.md`.
**T017's per-cell ledger is merged as logic-only at `3ac76b32`** (15 tests, 14
mutation controls all lethal; merged-master serial 614/2/43, the two established
descriptor failures). It is not wired: the wiring round must populate
`LookFacts.in_cell`/`in_cell_late` in the pass that fills the `LookMap`, refuse a
zero-word ledger (`w1 > 0`), build `Terms` only via `Terms::of`, label the anchor
`Join::Anchor`, and read the epoch before `clear_look`.

**Journal decision (2026-12-04): deferred, not stopped.**
`run-dirs/fleet/journal-granularity.md` computes what §5's `D` would be if the
journal keyed on declaration ranges. The declaration-level dword share is
**0.232** — 2.6x short of 0.60, and an upper bound; the conservative per-piece
share, after removing pieces any classless declaration also touches, is
**≈0.000**. One key has exactly one dword and one classless declaration over the
identical 576-piece copy: 0.50 by the raw share, 0.00 conservatively. Keying on
declarations therefore cannot pass either; the lever is the translator's
coverage — a stage whose stores cannot be named declares *every* view it binds
as NONE, poisoning everything it touches. Order of work: (1) a per-copy piece
mask (`dword-only / declared`) printed by the census, which measures the
conservative share in the gate's own unit; (2) the translator coverage work;
(3) only then reconsider the journal (declaration-keyed needs p >= 0.60,
span-keyed needs p >= 0.914 at k 5.7).

**The mask is merged at `750ff518`** (`census-mask`): the per-copy
`dword-only A / B declared` pair — §8 (b), the conservative distinct-piece
share, NOT the gate's `D` (whose denominator is the per-frame joined-piece
sum). 27 tests in the diagnostics feature, five mutation controls lethal. Read
`B` against the copy's grid (`pieces_of` of the key), never against the
`N pieces` field beside it, which is the joined-range sum. The non-feature
serial is unchanged because the module is compiled out of it.

**The mask is wired at `8081fd3c`** (`leotux-t008-mask-wiring`, from
`f58f2b65`): `card_before`'s pre-join loop passes each declaration's own
`[start, end)` as offsets from the copy's start, under a pure
`cardcensus::in_copy(from, to, span)` whose arithmetic is pinned numerically on
13 boundary rows (a whole-copy declaration is taken, including a copy ending
mid-piece; zero-length is legal; one byte outside is not). Focused
`cardcensus --features diagnostics` **34 passed** (27 + 7); prefixed serial
636/2/43, the two descriptor failures, module compiled out of the default
build. Two verdicts: the first PASS WITH NOTES with one substantive finding
(the guard's operators were unpinned — `<=`→`<` survived every test), the
second PASS WITH NOTES, cosmetic only, on the corrected head. The text contract
still reads presence, not composition: a reversed `in_copy` argument order
passes it and fails closed (`mask` never called → `0 / 0`, which is why a live
`0 / 0` now means "no declaration reached the mask for this copy", not
"unwired"). A census re-run on a build of master is now the arm that reads the
conservative share for real; it needs a new candidate, conditions and the
owner's green light.

**GUARD_BATCH is merged at `6477fe88`** (switch `VICTORY_GUARD_BATCH`, default
off). Bounded page-granular batching: cap 64 calls a frame spent lazily against
the frame counter, a 1 MiB join gap, and a span admitted only when every block
is in one of the asking's surveyed view runs or is already a copy's — holes,
absent, held, another asking's claim, aliased and foreign memory are refused.
Over-covered blocks are classified foreign and given back; a refused span
re-protects each of its ranges. 16 tests, twelve lethal mutation controls, one
claim retired with a reason; merged-master serial 626/2/43. A measurement arm
must read the protections line and the write-fault and covered-fault counters
together — the trade only wins if protects fall by more than ~18x the added
faults.

**GUARD_BATCH cleanup is merged at `909227bb`** (`leotux-guard-batch-cleanup`,
from `f58f2b65`): `guard_batch()` primed in `install()` so even the first fault
skips the environment read (the latch point moves to install; nothing in the
tree sets the variable after it), the `views` Vec built only inside the switch's
block, `Gate::EveryViewRefused`'s doc naming both refusal sites, and a held-alone
span case with a positive control (`assert!(guard_batch())` and the gap block
pinned `clean ∧ protected`). 17 `batch_` tests green, one ignored; prefixed full
serial 636/2/43 (+1 the new test, the same two descriptor failures); merged-master
the same. Fresh verdict PASS WITH NOTES, cosmetics folded in at `eafb8c22`. The
held-clause mutation (drop `|| g.held.contains(block)` from `span_callable`) is
lethal to the new test when run exactly — run the full `batch_` filter under that
mutation and it does not finish (it hangs), so the row belongs to the exact test.
Still switch-off; the arm above is its only runtime use.

**The ledger is wired at `fcf62742`** (`leotux-t017-ledger-wiring`): the population
line, `mark_sent` over the whole dirty list before the at-send cap, `LookMap` +
both joins met in one walk, the two ledger lines with an `up-copy verdict:` line
beside each (gates off prints `Inconclusive`), `clear_look` after the joins, and
`faultbook::v7`. 25 ordinary tests in the feature build, the zero-word control
lethal; diagnostics serial 710/3 (the two descriptor failures plus the
pre-existing `host::stamps` order-dependence in the feature build) and the
non-feature serial 635/2/43. `VICTORY_UPCOPY_GATES=1` is what lets a verdict be
`Pass`/`Fail`; unset, every verdict is `Inconclusive`. The call site that prints
`printed()` is verified by compile and the first live run, not by a test. The instrument/population design is
`run-dirs/fleet/run102-instrument-design.md`.

**The ledger's cells are merged at `a38160ea`** (`leotux-t017-ledger-cells`, from
`f58f2b65`): print-only per-ledger attribution — a `up-copy cells at rest` line
with the 3x3 Cell×SentHow matrix for the FAIL set (`Persisted + Moved`, late
copies excluded and counted) and for `appeared`, row/column/total sums, closure
against `fail_count()` and `appeared` (`closes yes`, else `total MISMATCH` +
named refusals), and a bounded `up-copy spans` line (top 8 by words, address,
bytes, pieces, cell/sent, copy start, `unplaced`); header names the epoch
(`({join} join; cell at this look, send since frame {f})`) and the FAIL set is
bucketed by the JOIN's `SentHow`, `kept_now` by the look's, so `appeared`'s
subtraction still holds. **42 tests / 31 ordinary**, 11 ignored; prefixed
merged-master serial **646/2/43**, the two descriptor failures. Four verdicts:
the first two each raised substantive findings (older-look send epoch; origin
untested), the third found the anchor epoch's start unwitnessed (fixed by a
pre-anchor-send fixture, `clear_anchor()` removal kills it), the fourth
cosmetic-only. Two limits stand: both `look.origin` call sites are run-only
(the live check is `0 failing words without an origin`), and the lines carry no
declared/written axis — `written()` still comes from the capped `known()`
sample, so an H3 row reads "consistent with". The run107 conditions are written
(`run-dirs/leotux-t017/conditions-run107-ledger.txt`) and refuse a build without
the lines; the `f58f2b65` candidate is therefore superseded — a fresh build of
master is the arm's candidate.

**run107 is recorded and INCONCLUSIVE by its own judged-join gate** (2026-12-04,
candidate `5ca9e567`, SHA `950a9699…318c6a`, unit `gta6-leotux-run107-ledger`).
The run is clean: unit success / exit 0, clean shutdown, 0 unhandled faults, 0
whole-span/collection disagreements, 0 descriptor-record losses, off-lock
telemetry 23-146 protections with guards waits, `verified 1` with nonzero
collection verifications, 100 scene-burst lines, 8 qualified looks (102-103
copies, 1069-1074 MB) to onset+114 s, and the ledger engaged completely (23
ledgers = 23 cells = 23 spans = 23 verdicts, no `refuses:`, every cells line
`closes yes`, every spans line `0 failing words without an origin`). But the
anchor was claimed at frame 990 — the look where the population jumps 1 → 102
copies — and that look's cells are empty (the divergence appears at frame 1020,
12.69M words). So every `(anchor join)` ledger reads `w1 = 0` and `verdict()`
refuses it: `Inconclusive` on all seven anchor-join ledgers. The previous join is
the only `Fail` (frames 1050-1211), and its matrix is `CARD-ONLY 0/0/N` in every
look — sent-whole 0, sent-part 0, **never-sent** N — totals 12,635,712 →
21,933,179 words over six Fails (1050-1211; 1020 is Inconclusive too), with appeared 1.06M → 2.80M → 4.77M → 0.45M → 0.76M → 0.58M a
look. Read as a diagnostic (not the arm's verdict): the card holds values the
CPU side never had, no send covers the pieces in any interval, and the mass
grows look to look — dynamic, never-sent, a writer on copies we never sent for
(H3-shaped), not the send class and not a static creation fill. Next step:
claim the anchor one look after the population jump (the first look whose
in-cell count is nonzero), with tests and the usual verdicts, then a fresh
candidate and arm; do not re-label this trace under amended conditions.
Performance was the instrument, not the build: world mean 0.5 fps / median 0.45
(the rate-1 at-rest looks hold the submission lock ~12 s); between looks the
trace reads 30 fps / 33.3 ms.

## [ ] T018 — A/B the first GPU write-journal candidate

Depends on: T008, T002 attribution, and the user's runtime green light. Not
queued before a reviewed candidate exists.

Session outcome: measure compare coverage, journal overhead, title/layer GPU
time, frame distribution, and correctness under matched conditions.

Done when: a keep/revert decision proves net GPU savings and no missed store.
If title GPU time alone remains above 33.3 ms after layer reduction, record
that boundary in `strategy.md` rather than claiming a CPU-side solution.

## [ ] T043 — The guard's unbookmarked read-only block (the in-world write crash)

Family: a page read-only by our hand with **no bit, entry or record** — the one
state the handler declines with no way back (`watch.rs:8444-8455`, `6065-6072`).

Where: run110, 20:03:35.784, a 32-byte descriptor-record store
(`vmovups %ymm0,(%r9,%rsi,1)`) at `0x88d633a0` into the carded 174 MB buffer
`0x88af0000` (page `0x88d63000`, block `0x88d6`, +0x3a0). The handler's terminal
record (`trace:15425`) reads `gate=tail … writable=false … desynced=false
marks={known=true protected=false …} regions=false/true`: read-only, owned, and
nothing of the guards' saying so. Block `0x88d6` is **multi-region** (the mapped
region starts three pages in), and the cause is a give-back's single answer
trusted while one region stayed read-only (`regions_of`'s `all && any`,
`owned_region :6631-6638`), after which `desynced` was cleared on its strength
(`:6096-6097`, `:7033-7035`, `:9197`). Off-lock protection is the likely
trigger; coalescing is ruled out (crash 13 s into the OFF phase) and
remap/despawn are ruled out by the mapping log.

Fix **merged at `2e7cc13e`** (lane `leotux-t043-guard-giveback`, four verdicts
clean): (1) the give-back must prove the page before it clears the record, at
four sites — `apply_runs`, `open_fault`, the all-view open, and the off-lock
rescue (which the triage named as the likely trigger) — default on, fail-closed;
(2) `VICTORY_GUARD_DELTA_DOOR` (default off) opens the owned read-only block
through the existing all-view open and **re-checks `writable(at)` after it**, the
one resume path that did not; (3) `regions_at=` in the terminal record gives the
per-region `base+size/protect/allocation`. 8 tests pin the four sites, the door's
two sides and the record; gates 8/0 focused, merged-master 660/2/43. The door
stays off until the confirming run. Confirming run `run111-t043-guard` (candidate
`2e7cc13e`, fault book at 96-118 s, door off) and the control
`run112-t043-control` (off-lock and coalescing both off).

Evidence: `run110-protect-coalesce.log:209-240`, `trace:15425`, the two triage
reports of 2026-12-04.

Update 2026-12-04: the fix is merged (`2e7cc13e`) and **run111 crashed early**
(66 s, before the world) at `victory-image+0x18849c`, writing `0x89c6ffe8` in the
same 174 MB copy, with the same Δ state (`gate=tail … opened=1 writable=false …
regions=false/true regions_at=0x89c60000+0x10000/0x2/0x88af0000 … desynced=false`).
The lane's audit then put the clear precisely: `open_fault`'s **`all` branch**
(`:7019`), which the conjunct T043 added at `:7054` never reaches — the fix was on
the wrong branch of the same function. **The fifth-site fix is merged at
`7aeb15ad`**: `on_write` records a block the open did not prove
(`opened != 0 && !writable(at)`), the all-view repair's caller and retry ask the
page, the fallback proves the block, and the off-lock rescue asks the page; 664/2/43
with four new pins, three of them killed by executed mutations and two `&&` checks
declared unpinned (the repair's retry, gated by `moved`; the rescue's page check).
The door stays off. **`run114-t043-sites` is CLEAN (2026-12-05, candidate
`7aeb15ad`)**: `valid-world-run`, clean shutdown, 0 unhandled faults, 0
disagreements, 0 descriptor losses; all eleven fault books armed (survived >1.5x
past run111's 50.5 s crash); one `guards declined` record and it is
`gate=not-write at=0x18` — a null read, the T044 family. No write Δ. Frame times
(27 samples): mean 105.5 / median 98.7 / p90 133.1 / sd 21.2, against run110's
102.5 / 97.4 / **152.9 / sd 33.0** — better pacing, no fps gain, with the
coalescing-on-everywhere confound stated. `run113-t043-door` stays queued as the
net; the two unpinned `&&` checks and `came_back`'s open-as-proof path remain the
open edges of T043.

Done when: the record survives a partially refused give-back (test), every resume
path proves the page after opening it, the confirming run holds (or every Δ is
recorded and taken), and a control run isolates the trigger.

## [ ] T044 — The title's null container read (the run107b crash)

Family: a **null object read**, not a guard page. `+0x47dc1`, inside a 0xa1-byte
function `find(container /*rcx*/, key /*edx*/, out /*r8*/)`:
`cmpl $0,0x1c(rcx)` then an open-addressed u32 table at `[rcx+0x18]`/`[rcx+0x20]`
with `0xffffffff` empties; `rcx = 0`, so the container is null. It is a memory
`cmp`, so no existing skip row covers it (not a load/call/store, not
`PROBE_FUNCTION`); the cover would be a new whole-function **probe** row that
answers "not found" (`al=0`), with a test — a behaviour choice, not a mechanical
skip.

Evidence: `run107b-ledger.log:303-330`, the 2026-12-04 triage's instruction
decoding, tracker record `run107b-t017-ledger`.

Done when: the caller that passes null is named and either the probe row with its
test covers it or the layer supplies the container.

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

Runtime result 2026-12-05 (`run118-t038-fetch-check`, clean, 9 world samples, rate 1): **the fetch
guard engages** — `45952 pieces compared on the card, 85 of them fetched (5.4 MB)` per frame, 35
per-frame fetch lines, with the catches: `fetched pieces checked per frame (VICTORY_FETCH_CHECK): 70.2-82.5, of which 8.0-10.2 were not what their flight ended with`. The conditions' `zero upcopy disagreements` gate is **void by construction**:
128 of 275 at-rest up-copy reports carry mass (the T017-family disagreement run102 found), so no run
at this configuration could meet it — recorded as void, not as a failure of the arm. No timing claim
(rate 1 plus the at-rest check: median 3481.9 ms).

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

T034 diagnostic; no refresh-decision change. Run101 cleared T034 and this no longer blocks T017.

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
evidence of T039 involvement in the crash. T039 merged with the T042 stack at
`6353cd00`; its next runtime use is subordinate to T034's fault-book
investigation, not a timing arm.

Run98-t034-t039-faultbook, composed at `31641b2f`, reached 14 world samples and
closed cleanly with no unhandled fault or descriptor loss. Its one whole-span
disagreement was class=note (`page=0x8b5e0000`, `written_at=31807`), not a
premise lapse: the journal had a note in the two-read window, with no failing
PUBLISHED/BESIDE block to attribute. This rejects T034 and gives no timing
verdict. The next investigation is the note's producer and timing, not a change
to T039's fail-closed or capture behavior.

## [ ] T040 — Measure the whole-span note window

T034 diagnostic; no refresh-decision or gate change. Run101 cleared T034 and this no longer blocks T017.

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

T040 merged with the T039-T042 stack at `6353cd00`; it remains open only for its
runtime reporting gate on a future note-class recurrence.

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

## [x] T042 — Capture terminal write-fault give-back attempts

T034 diagnostic; no guard, protection, refresh, counter or resume-decision change.
Run101 cleared T034 and this no longer blocks T017. Depends on T041 and run100's evidence.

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
`leotux-t042-decline-attempts`, base `803450d9`. State: merged at `6353cd00`
(merge of the reviewed T039-T042 stack into master; T039, T040 and T041 merged
with it). Independent memory-model PASS and final incremental PASS. Focused
10/10, four discriminating mutations killed, full prefixed serial 586/3/43 with
exactly the established baseline (`run-dirs/review-gates/t042/`). Reviewed
design: `leonida-reviews/run100-guard-decline-dig.md` §10. No further runtime
request; the ticket's own runtime evidence is run101.

Merged-master gate at `6353cd00`: full prefixed serial **587 passed, 2 failed,
43 ignored** — the two descriptor exposure failures recur
(`descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`,
`descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`),
the titlewrite source-tree exposure did not recur in the reproduced prefixed
environment, and no new name appears. The unprefixed environment gives
**578/11/43**, exactly the recorded T010 no-device set. Logs:
`run-dirs/review-gates/t042/merge-6353cd00-full-serial-prefixed.log` and
`...-wineprefix.log` (the latter is the no-device run).

Runtime evidence: run101-t034-t042-attempts, explicitly greenlit at `2a9d99c0`,
was a valid-world-run with 15 world samples, clean shutdown, zero unhandled
faults, zero whole-span/collection disagreements and zero descriptor losses.
Seven fault books were preserved. No tail decline occurred, so the new attempt
capture was not exercised; the run is not evidence for a root-cause attribution.
T034's correctness gate passed. Rate-1 telemetry gives no FPS verdict.

## [x] T045 — Recover the per-frame regression since 72dce458 (~17 ms) — named: the T010 merge (20.6 ms)

Session outcome: name the commit family that added ~17 ms of per-frame layer work outside the
submission between `72dce458` and `abf29d75`, and either restore the term or price it in the
strategy. No guard, protection, refresh, counter or resume-decision change is implied; the
bisect reads traces and adds no behaviour.

Evidence: run115 (`72dce458` rebuilt 2026-12-05) is `matched-workload` against run84 — median
+5.9 ms, mean FPS −9.84 % — so the environment is not the cause. run115 80.8 against run110
97.4 (rate 0, no fault book) and run114 98.7 at the same copies MB and the same stops. The
delta is prepare residual 44.1 → 53.9, copy-back 19.5 → 22.5, copies 28.8 → 29.9 (0.70 → 0.73
ms/MB), protections 34.7 → 35.5 (flat). The frame-account edges name where: present → first
list call 2.1 → 6.3 ms, last submission → present 12.9 → 15.4 (old build today) → 19.6 ms.
Log: `docs/knowledge-base/logs/2026-12-05-run115-drift-control.md`.

First arms, each with its own explicit owner green light: the current build with
`VICTORY_GENERATION_WALK=0` (prices T006 `8811dd32` with no new build); builds at T004
`31a3999f`, T008c `1b1e2b13` and `6353cd00` (the T039–T042 stack), same conditions and the same
stopping point.

Update 2026-12-05: **arm 1 is authored, reviewed and queued** as `run116-t045-walk-ab`, and the
first arm's shape changed from a walk-off run compared across builds to an **in-band A/B**: the
switch is `toggled!` (`watch.rs:1766`), so `VICTORY_AB=15,VICTORY_GENERATION_WALK` flips the
collector off/on every 15 s inside one process and one scene — the ticket's own "no arm's scene
difference can pose as a commit" is then structural, not a workload gate. One run, candidate
`7aeb15ad` (run114's binary, SHA `fc3f791e…5ba0`), rate 0, no book, stop at the first 16 in-world
samples (~3m40 of title play on that exe name's cold vkd3d library), conditions
`run-dirs/leotux-t045/conditions-run116-t045-walk-ab.txt`, rationale
`run-dirs/fleet/run116-conditions-rationale.md`, queue `run-dirs/review-queue/queue.md`. Two
findings the file now carries: `collecting()` = `generation_walk() && summarised()`, so
`VICTORY_REFRESH_EPOCH=1` is a gate (without it both phases are identical and the arm is a no-op);
and the edge-2 copies-ms figure is a required reported diagnostic, deliberately **not** a gate,
because copy volume is downstream of the switch being flipped. Reads on two per-edge verdicts
(toward / worse / flat / mixed) with rows (a)–(e) a total, exclusive partition. Five independent
verdicts; the last is PASS WITH NOTES (cosmetic only). Awaiting the owner's green light; a queue
entry is not approval.

Result 2026-12-05 (`run116-t045-walk-ab`, clean, 21 in-world samples, **row (e)**): the walk is not
the ~17 ms. Pairs (8,9) draws 0.829 and (11,12) 0.944 give OFF−ON edge 1 −1.35 / −2.60 ms and
edge 2 −1.65 / +2.70 ms — edge 1 mixed, edge 2 mixed, and the same including the third usable pair
(13,14). Edge 1 does move toward by ≤ 2.6 ms: T006 is a small cost at the start of the frame, below
the pre-registered 2 ms bar in every pair and below the measured 3.0/4.3 ms phase scatter. The bisect
is ordered (T004 `31a3999f`, then T008c `1b1e2b13`, then `6353cd00`), all on wine 11.23 — the box's
wine was upgraded 11.21 → 11.23 at 11:54Z and the rbtree server was retired (11.23's stock server
carries the fix; the arm ran `RBTREE=0`), so run116's absolute numbers are not comparable with
run84/run110/run115. Log: `docs/knowledge-base/logs/2026-12-05-run116-walk-ab.md`.

Done when: the commit family is named and the term is either restored on master (with the same
windowed comparison — the first 16 world samples plus the two frame-account edges) or priced
into the strategy as a known per-frame cost, and no arm's scene difference can pose as a commit
(matched-workload, or the window stated with the reading).

**Bisect result, 2026-12-05 (master line, wine 11.23, 32-sample windows, `RBTREE=0`).** Seven builds
were run; four produced a window, three crashed before one. The reproducible points:

    commit     date    window   state
    c5694f53   12-01    82.5    fast end (19 samples — crash-limited; run119's 160.65 on the same
                                binary is the one wild reading and is not used)
    6d79d010   12-03   104.0    master one merge before the T042/T039-41 stack
    95f6f660   12-03   108.1    T008a store-class metadata (T004's parent)
    31a3999f   12-03    97.4    T004 fine readiness — recovers ~11 ms
    7aeb15ad   12-04    97.0 / 97.5   master, twice: reproducible to 0.5 ms

    no window: 72dce458 (crashed in load), 6353cd00 (crashed at +0x18849c after one sample),
    2d5c3875 (crashed in load at +0x545a986)

So the ~22 ms of growth lies **between 12-01 and `6d79d010`**, across the nine merges in that span
(T036, T007 UAV-store, T035 whole-span, T034 off-lock, T010 CBV, T037, T038 relay bound, plus the
integration merges); the T042/T039-41 stack adds ~4 ms and T004 gives 11 back. The term is
prepare-side bookkeeping, not copying: from the fast point to `6d79d010` the residual goes 42.7 → 63.3,
copies stay flat (27.7 → 26.1 ms), copy-back 19.4 → 23.0, and both frame-account edges grow
(2.2 → 7.8, 14.3 → 20.4).

**NAMED, 2026-12-05 20:40Z — it is the T010 merge, and the test was an in-tree revert.** One tree,
one change: `462386c9` (T010 in) reads **103.1 ms**; the same tree with its T010 merge reverted
(`bac2a97e`, nothing else) reads **82.5 ms** over 33 samples, clean, 0 losses, and the CBV line absent
from the trace. **T010's constant-buffer-view rescue costs 20.6 ms per frame.** The decomposition says
where: the prepare residual goes 67.1 → 46.5 (the whole delta) while copies ms stay flat (27.5 → 27.1),
so the cost is the rescue's per-view bookkeeping — ~466-579 views a frame, ~35 us each — not the copied
bytes. The bisect's own failures are part of the record (72dce458, 6353cd00, 2d5c3875 crashed before a
window; 28a4d499 gate-failed once and crashed once), and the surviving-half route is what reached the
answer. Follow-up opened as T047. The earlier note stands:
so the span cannot be halved cheaply — each further point is a build plus a full run, with a ~50 %
crash rate on pre-T043 builds. The ticket's done-when allows the term to be priced; it is: **a ~15 ms
per-frame cost against the 11-30 state, spread across the 12-01..12-03 correctness merges, with T004
already recovering 11**. What would name a family: build each bisect point with T043's guard fix
carried onto it so the runs survive, or measure the title's own CPU time per frame instead of
wall-clock medians, which this scene's variance makes fragile.

## [ ] T046 — A read-only store fault on a page our own check calls writable (run113's crash)

Session outcome: the handler's `writable(at)` and the title's faulting access must agree — either
the give-back proves the page for **every view of the block**, or the terminal record prints the
view the fault came through (base and protection), so a disagreement is visible at the fault rather
than inferred afterwards. No guard-policy change, no new instrument on the hot path: the record's
own fields carry it.

Evidence (run113, `2e7cc13e`, door ON, 2026-12-05): two unhandled faults 2.6 s after the world
onset, threads 480 and 484, both `write … read-only` in the launcher dump at `0x670f804`
(`+0xc4b94e`) and `0x670b768`. The handler's records say `block=0x670 writable=true opened=0
door=0 desynced=false bit=false in-flight=false regions=true/true
regions_at=0x6700000+0x10000/0x4/0x5510000 came_back=1/5 loops=3 ended=no-change` — the page reads
writable to us while the store faulted read-only, and the block is in **two regions**. The fault
book (book 6, frames 1715-1754) shows our own `Taken` for `0x670` at frame ~1715, then the two
`Fault` records with `Site a=0x6f911d7ab94e`, and **no `Open` for the block in any of the nine
books** — so no all-view open was attempted. `elsewhere=0` says the view map did not know the
second view (T043 §11's census-reach limit). Log:
`docs/knowledge-base/logs/2026-12-05-run113-t043-door.md`.

Done when: a test pins the two-view case (one view given back, the other still read-only) and the
run that reproduces this state either resumes it or prints the refusing view's base and protection;
and a run at the same scene passes the block without an unhandled fault.

## [ ] T047 — Make T010's CBV rescue affordable (20.6 ms/frame)

Session outcome: the constant-buffer-view rescue (`port_cbv.rs`, `descriptor/host.rs`, `shadow.rs`)
costs **20.6 ms a frame** in the reference scene for 466-579 rescued views — about 35 us a view — and
that cost must come down to a few ms without losing the rescue (a null CBV is a rendering fault).

Evidence (T045's bisect, 2026-12-05): `run131` (`462386c9`, T010 in) 103.1 ms against `run137`
(`bac2a97e`, the same tree with T010's merge reverted and nothing else) 82.5 ms; both 32-33 in-world
samples, clean, zero losses, identical switches, fresh exe stems. The reverted trace has no CBV line;
the arm prints `466-579 rescued with an exact aligned copy (237-288 KB), 0.1-0.4 left null`.
Decomposition: prepare residual 67.1 → 46.5 (the whole delta), copies ms flat (27.5 → 27.1), copies MB
flat — so the cost is **per-view bookkeeping**, not the copied bytes: the scan that finds unaligned
views, the copy's own bookkeeping, and the shadow/descriptor updates that follow it.

Done when: a deterministic counter separates the scan from the copy, the per-view cost is bounded (a
cached path, or no work at all for views never read), and a run at the same scene recovers >= 15 of
the 20.6 ms with the rescue still firing (rescued > 0, still-null unchanged, descriptor losses zero).
