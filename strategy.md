# Native 30 FPS strategy

Status: planning baseline, 2026-11-30. This is the high-level engineering
strategy. `docs/knowledge-base/TODO.md` remains the detailed implementation
queue, and `docs/knowledge-base/closed-paths.md` records approaches already
measured and closed.

## Objective

Reach a stable native 30 FPS with full Series X rendering on the AMD Radeon RX
7800 XT used by this project.

Frame generation, DLSS/FSR frame interpolation, a lower console profile, and
static resolution or texture reductions do not count as reaching this target.
They may be separate user options, but must not be used to make the native
rendering result look better than it is.

Correctness and stability remain prerequisites. A faster run that loses title
writes, renders stale resources, or crashes is not a performance result.

## Current position

Run84 was a clean stability validation of the protected-alias recovery work:
the user reached the normal stopping point and closed the game, with exit
status 0 and no unhandled exception. Performance was approximately best-run
parity, not a material improvement.

The run84 trace gives this working baseline:

- 74.9 ms median frame time and 89.0 ms p90 in the world samples (draws >= 500; 67.8 ms and
  80.5 ms across all samples, a figure the long pre-world phase flatters);
- 14.8 FPS median, with later samples around 12 FPS;
- 34.7 ms median GPU-busy time, rising to 41.5 ms in the later paired samples;
- last-30-sample submit-side medians of 9.75 ms putting title bytes under
  flights' writes, 4.5 ms for copies in the card's memory, and 3.25 ms planning
  card steps;
- roughly 32-42 ms per frame in the guard system's protection-changing
  accounting in the final sampled frames.

These values have different scopes and must not simply be added together. In
particular, all-thread guard accounting is not automatically serial frame
time. The paired frame-time and GPU-busy values establish the hard constraint:
even an infinitely fast CPU would not produce stable 30 FPS in the heavier
samples while GPU-busy time exceeds 33.3 ms.

The 30 FPS target therefore requires about 42 ms removed from the world median frame
and about 56 ms from its p90, plus a reduction in GPU work. This is not
a one-patch or one-subsystem problem.

**Drift control, 2026-12-05.** run84's commit (`72dce458`) was rebuilt and run again on
today's box with its own switches and stopping point: world median **80.8 ms**, and the
tracker's gate answers `matched-workload` against run84's own record (+5.9 ms, mean FPS
−9.84 %). The machine has drifted by about 6 ms, so this baseline stands and needs no
re-basing. The current build's 98.7 ms therefore carries about **17 ms of per-frame layer
work added between `72dce458` and `abf29d75`**, and it sits outside the submission — at the
frame's start (present → first list call 2.1 → 6.3 ms) and its end (last submission →
present 15.4 → 19.6 ms) — not in the guard cycle. Recovering it (T045) is the largest single
lever now available, ahead of any new structural A/B.

## Strategic verdict

The recent scout queue contains useful correctness work and incremental
performance work, but it is not by itself a credible path to 30 FPS.

Even completely eliminating the measured 4.5 ms card-copy term, 3.25 ms card
planning term, and 9.75 ms writes-under-flights term would leave a frame near
50 ms before accounting for interaction effects, and would not reduce the GPU
floor. Those savings are upper bounds, not forecasts.

The main effort must move to two structural programs:

1. the serial title-memory tracking and refresh pipeline;
2. actual GPU-work reduction, led by precise GPU write detection rather than
   whole-buffer comparison.

Small patches remain worthwhile when cheap and independently verified, but
must be time-boxed and treated as supporting work rather than the strategy.

## The problem in plain terms

A useful way to describe the current problem is that the Xbox CPU and GPU share
one pool of memory, while the PC has system RAM and separate graphics-card
memory. The title continues behaving as though data is available coherently to
both processors. Our layer must reconcile title memory, CPU-side host copies,
and GPU resources without changing the title's own engine.

That model is broadly correct, and so is the relay-race analogy for genuine
dependencies: the title writes data, the GPU consumes it, the title may read a
result, and later work depends on that result. Additional threads can hash,
detile, copy, and prepare resources, but they cannot execute those dependent
steps out of order. The run84 frame-time range of roughly 68-80 ms and 12-15
FPS is exactly the regime this explanation describes.

The exact block and byte counts are scene-dependent, and not every resource is
duplicated in the same way. The important point is the discovery, movement,
and ordering work around the copies, not a fixed figure such as 10,000 blocks
or 100 MB in every frame.

### Two qualifications to the simple explanation

First, "the graphics card is not the bottleneck" is only a description of the
present 70-80 ms frame, not of the 30 FPS target. The submitting thread
currently paces many frames and leaves the card idle behind it. But run84 also
measured about 35 ms of GPU-busy time in its median paired sample and 41.5 ms
in later samples. Once CPU time falls toward 33.3 ms, the GPU is already a
second wall. Resolution reduction therefore does little now, while perfect CPU
optimization alone would still not establish stable native 30 FPS.

Second, not every wait is an unavoidable title dependency. The title's real
read-after-write chain is fixed, but our implementation adds coarser waits:
whole refresh groups, broad heap-record operations, protection cycles over
large regions, and whole-declaration comparisons. Those are implementation
choices that can be redesigned without reordering the title's actual work.

### Our answer in the same terms

Think of RAM and VRAM as two warehouses whose contents must agree. Too much of
the current process consists of searching large parts of a warehouse for
changes, moving the resulting parcels, and making a dispatcher wait for a whole
delivery round before using the few parcels it needs.

Our answer is not to send the next frame's runners onto the track before the
current frame is safe. It is to remove unnecessary relay legs inside the
current frame:

1. **Keep a ledger instead of searching the warehouse.** CPU-side allocation
   policies or exact store instrumentation record changes where practical,
   with complete guard coverage retained as fallback. On the GPU, a write
   journal records UAV stores so comparison can visit changed regions rather
   than whole declared buffers.
2. **Give each delivery its own ticket.** A submission waits for the particular
   ranges it consumes rather than for unrelated entries in a whole refresh
   group. Independent work proceeds, while every genuine title dependency
   stays in order.
3. **Use fewer GPU resources on our own bookkeeping.** Compare fewer unchanged
   bytes, batch tiny fills, and remove unnecessary layer-owned commands. Then
   measure the title's own GPU floor independently.

This is not making relay runners overtake one another. It is removing
unnecessary checkpoints and preventing every runner from waiting for everybody
else's parcel.

### Why next-frame speculation is not the first answer

Overlapping frames does not reduce the work itself and does not solve a GPU
floor above 33.3 ms. Starting the next frame before the current one's required
results are available also introduces exactly the stale-data and ordering
risks the current architecture already has to control.

Cross-frame scheduling may be evaluated after the current frame's avoidable
discovery, comparison, copying, and waiting are gone. It is not a substitute
for those reductions.

The simple shared-memory explanation therefore tells us why we are at 12-15
FPS, but not why speculative next-frame execution is the only remaining path.
Our immediate path is less discovery, less comparison and copying, and waiting
only on genuine dependencies. If the title's own GPU work still exceeds 33.3
ms after our layer's overhead is removed, that is a separate hardware/fidelity
boundary that must be stated plainly.

## Program A: measurement and attribution

A common measurement layer is required before expensive restructuring.

### Fixed comparison conditions

- Use the same prologue/benchmark scene and route for A/B decisions.
- Keep warm-up, caches, launcher settings, output mode, and build profile
  matched. Do not compare a warm run with pipeline creation against a warm
  control.
- Report frame-time distributions, not a single FPS impression: median, p90,
  and the scene's workload controls such as draws, submissions, copies, and
  bytes examined.
- Preserve the trace, journal, binary/commit identity, and launch environment
  for every result.

### Attribute CPU and GPU cost separately

- Keep the submitting thread's critical-path terms distinct from helper-thread
  totals. Do not add overlapping all-thread timings into a fictitious frame
  total.
- Add or refine GPU timestamp attribution for title command lists, card
  compares, fills, copies/uploads, and other layer-owned work.
- Track GPU-busy milliseconds as well as busy percentage. Busy percentage is
  confounded by CPU-induced changes in frame time.
- Every optimization must move its own mechanism counter as well as FPS. For
  example, a compare reduction must reduce pieces or bytes actually compared;
  a guard optimization must reduce protection calls, covered blocks, or time.

A result with unchanged mechanism counters and materially different workload
is inconclusive, not a win or a regression.

## Program B: remove the serial memory/refresh bottleneck

This is the main CPU program.

### B1. Fine-grained refresh dependencies

Move from broad refresh completion toward dependencies on the exact ranges a
submission consumes.

- Identify every point where the submitting thread waits for an entire flush,
  refresh group, heap record pass, or beside worker.
- Represent readiness at the smallest practical submission/range granularity.
- Pipeline refresh production and consumption across submissions while keeping
  bounded queues and explicit ownership of each buffer generation.
- Preserve ordering with title writes, GPU flights, mapping changes, and
  resource destruction. No stale-read fast path is acceptable.

The goal is to remove waiting from the submitting thread, not merely move the
same serial work between named threads.

### B2. Reduce protection-cycle dependence

The fault -> open -> copy -> re-protect cycle remains a fundamental cost.
Coalescing and faster fault recovery improve its implementation but do not
remove the underlying traffic.

Develop per-allocation tracking policies based on measured behavior:

- Known high-churn structures are candidates for complete exact store
  instrumentation or another allocation-local dirty journal.
- Retain guard/write-watch coverage as the correctness fallback for writes not
  covered by such a journal.
- Use allocation heat and write frequency to choose policy; do not apply a new
  mechanism uniformly merely because it helps one heap.
- Prove that no title CPU write can bypass the tracking mechanism before
  leaving pages writable.

This is a prototype program, not a foregone design. A candidate that cannot
prove complete write coverage or costs more than the guard cycle must stop at
the prototype.

### B3. Supporting CPU optimizations

The following fit inside this program but do not replace B1/B2:

- range-indexed `send_copied`, to avoid walking every carded shadow;
- removal of the diagnostics-only duplicate card plan;
- masked uploads for eligible title words under in-flight writes, after
  counting eligible runs and bytes;
- AVX2 merge only after scalar-equivalence tests and a local benchmark show a
  worthwhile real-call volume.

## Program C: reduce actual GPU work

The GPU floor must be reduced in parallel with the CPU work.

### C1. Prototype a real GPU write journal

**Closed by measurement (2026-12-04)**: the wired census reads
`journal-covered 0.0-4.6 %` on the in-world frames of run107b, with the
fallback dominated by *unknown view* — see `closed-paths.md`. No prototype is
built; the remaining GPU levers are the layer's own compare/fill commands below
and the title's floor.

Whole-buffer declarations dominate the card-compare set. In sampled run84
lines they covered roughly 10-14 GB per frame, versus approximately 5-8 MB in
precise spans. These are declaration-coverage figures, not a claim that every
named byte was physically read, but they show why declaration narrowing alone
could not solve the problem: the title genuinely stores through broad views.

Prototype on one hot heap:

- instrument UAV stores to mark dirty pieces at a useful granularity;
- compare only journaled regions instead of the whole declaration;
- preserve conservative fallback for shaders, views, aliasing, and access forms
  the journal does not cover;
- measure both saved compare work and the journal's own shader/GPU cost;
- bump the translator/cache version when emitted code changes and run the full
  correctness gates before a runtime A/B.

Expand only if the prototype gives byte-correct results and a net GPU-time
reduction. A write journal that misses stores or costs more than the compare
it saves is a failed experiment.

### C2. Batch tiny fills and remove unnecessary GPU commands

The trace contains hundreds of small card fills per frame. Batch compatible
fills per submission and audit barrier/dispatch sequences introduced by the
layer. Measure command count and GPU time, not only submission-side CPU time.

### C3. Re-evaluate the title's own floor

After layer-owned compare/fill/copy overhead is reduced, measure the title's
remaining GPU time independently.

If the title alone remains above 33.3 ms in the target scene, full-Series-X
native 30 FPS is not physically available on this GPU without further title
rendering optimization. The next options are then explicit: optimize shader or
barrier/dispatch structure, accept a fidelity/resolution tradeoff outside this
target, use different hardware, or use frame interpolation as a separate
feature. Do not claim a CPU-side solution to a GPU-floor result.

## Milestones and exit criteria

### Milestone 1: 20 FPS / 50 ms

Primary mechanism: CPU critical-path restructuring plus verified supporting
optimizations.

Exit evidence in the fixed scene:

- median frame time at or below 50 ms with no worse p90 trend;
- lower submit-side waiting, not only higher helper-thread activity;
- no regression in write detection, geometry, stability, or the full unit
  gates.

### Milestone 2: 25 FPS / 40 ms

Primary mechanism: the serial refresh path is substantially removed and the
first real GPU compare/fill reductions are active.

Exit evidence:

- median at or below 40 ms and GPU-busy time below 40 ms;
- measured reduction in actual compare coverage or GPU command cost;
- matched-workload A/B with correctness verification enabled.

### Milestone 3: stable 30 FPS / 33.3 ms

Primary mechanism: CPU and GPU critical paths both fit the budget.

Exit evidence:

- median and p90 frame time at or below 33.3 ms in the agreed benchmark scene,
  or an explicitly documented and accepted stability threshold;
- GPU-busy time below 33.3 ms, including the layer's own work;
- a complete clean run to the established stopping point, with no unhandled
  exception and no rendering regression;
- independent review and the full deterministic gates for the landed changes.

## Decision gates and stop conditions

- Stop a memory-model prototype if it cannot demonstrate complete write
  coverage, or if matched measurements do not produce a material critical-path
  reduction. Do not replace it with a collection of unrelated micro-patches
  and call that equivalent progress.
- Stop the GPU write journal if its instrumentation overhead exceeds its
  measured compare saving or any store class cannot be covered safely.
- Revert or hold any supporting optimization whose own benefit counter stays
  at zero, regardless of green unit tests.
- Do not stack multiple memory-model or lifecycle changes into one runtime
  experiment. Their failures and performance effects cannot be attributed.
- If layer overhead is removed and title GPU time still exceeds the target,
  record that hardware/fidelity boundary instead of spending more CPU run
  slots.

## Placement of the current scout items

- CBV 256-byte alignment rescue: correctness; no expected FPS contribution.
- Placed-UAV mirroring: correctness probe only until zero addresses and real
  binding/ownership are understood.
- Fetchguard: stability probe through `VICTORY_FETCH_CHECK`; not an FPS item.
- Range-indexed `send_copied`: small, low-risk supporting CPU optimization.
- Plan-once: diagnostics-build supporting optimization; the entire planning
  term is not the expected saving.
- Masked uploads: potentially meaningful CPU work, but instrument eligibility
  before accepting its GPU/flight-ordering complexity.
- AVX2 merge: microbenchmark candidate, not a strategic lever without measured
  call volume.
- 8 GB VRAM profiles, Wave32/NVIDIA work, DLSS/frame generation, static mip
  dropping, and adaptive resolution: outside this native 30 FPS target.

## Parallel execution pipeline

Independent TODO tickets proceed in separate worktrees with test-first
orchestrator gates, dedicated verification and queued runtime evidence. The
orchestrator coordinates rather than leading implementation: subagents own the
implementation, investigation and lane-local documentation, fresh-context
verifiers review every change. One clean or cosmetic-only verdict is sufficient;
substantive findings require correction and another independent verifier before
integration. The orchestrator owns every Wine test, game
launch, shared-tracker update and sequential merge. It writes code itself only for
unusually sensitive work that needs the stronger model, or for a small one-file
fix with an existing failing test (or one added assertion) and no new public
behavior. The session log names the reason for either exception, and the same
test-first handoff and review apply. See
`docs/knowledge-base/parallel-development.md` for the lane states, handoff
protocol and external runtime queue. This parallelizes preparation and review,
not interacting runtime experiments or correctness proofs.

## Backlog priority: structural work before optional small wins

Owner decision, 2026-12-02: prioritize the dependency-weighted path to the next
frame-time milestone, not the cheapest available ticket. Runtime evidence starts
with the T035 and T034 correctness gates, then T017's matched structural CPU A/B.
T011 and T010 retain their existing requests but yield to any reviewed structural
runtime candidate; neither gets expanded into another supporting-work campaign.

While those runs await approval, implementation effort goes to T004 (fine-grained
readiness), T008 (the GPU write journal, beginning with its mandatory censuses),
and T009 (one dominant tiny-fill shape). Their preparation may proceed in
parallel, but interacting changes still receive a combined review and separate
runtime experiments.

T012, T013, T015 and T020 move out of the selected queue. They return when new
evidence shows that one blocks a structural ticket, when a correctness gate
requires it, or when no structural lane can proceed. A small ticket being easy,
already understood, or likely to pass review is not by itself a reason to choose
it over available structural work. T011 is the exception for one already-built
A/B because its implementation is finished; it still does not precede T017.

## Operating rule

Correctness work, supporting optimization, and structural 30 FPS work must be
reported as separate categories. A clean run, a small CPU saving, or a new fork
port must not be described as strategic progress unless it moves the measured
CPU or GPU budget toward the next milestone.
