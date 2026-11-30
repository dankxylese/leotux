# Run84 validation, fork triage, and the native 30 FPS strategy

## Runtime correctness work

Run83 ended in the original title-write guard family at
`victory-image-b99f876b74d4a77f.dll+0x4e9b4e2`, writing `0x8a4bffe8` while
read-only. This was not a recurrence of run82's host descriptor memcpy.

The resulting protected-alias recovery landed in three stages:

- `6ab6f809`: a title fault view with no guard bookkeeping of its own can use
  a protected physical alias as proof that the page is guarded. Kernel/copy
  opens, title-owned read-only memory, and foreign memory keep their refusal
  behavior.
- `d89b849f`: independent review rejected the first version because alias
  discovery was outside `ViewsStep` and could race `cover_here`. The revision
  hoists and reuses the census under the required step, requires a protected
  shard ENTRY rather than the pre-call bit, removes an unnecessary sibling
  record scan, and counts the recovered in-range fault correctly.
- `72dce458`: applies the approved review's remaining hardening: no
  panic-shaped `expect`, no global step for a single-view census, and no latent
  multi-segment double open/count.

The final independent re-review passed with no blockers. The complete serial
GPU gate measured 517 passed, 0 failed, 41 ignored; the diagnostics `victory`
build was green.

Run84 used that build with warm-up enabled. The user reached the same stopping
point as the other stable runs and closed the game normally. The unit ended
`Result=success`, `ExecMainStatus=0`, with no unhandled exception and no
host-descriptor-copy loss. This validates the crash fix in gameplay. The user
judged performance at the best-run level, perhaps more stable, with no major
improvement. Record it as correctness/stability at performance parity, not a
performance win. Evidence is preserved in `run-dirs/leotux-run84/`.

## Six-fork scout

Scouted ByBogdy/victory-bogdy, NVIctory, MoisesVI, VIctory-reloaded,
RAZDA4A-XEN, and victory-amd against the active `victory-7900xtx` renderer.
One initial scout mistakenly compared against inactive `victory/`; that report
was rejected in full and rerun against the active tree before any conclusion
was accepted.

The verified scout report is
`2026-11-30-six-fork-scout.md` (`d5b4aff`). Main conclusions:

- Best small correctness candidate: rescue a CBV whose host address is not
  256-byte aligned. Run84 reached the existing null-CBV warning once.
- Best small native-performance candidate: range-index `send_copied`; the
  related run84 last-30 submit-side median was 4.5 ms.
- Plan-once is diagnostics-only supporting work; the whole 3.25 ms planning
  median is not the expected saving.
- Masked uploads address a larger 9.75 ms term but need eligibility counters
  before accepting their GPU/flight-ordering complexity.
- AVX2 merge needs equivalence and microbenchmark evidence first.
- Fetchguard and placed-UAV mirroring remain probes, not blind ports. Sampled
  placed-UAV warnings carry address zero.
- ByBogdy yielded no new renderer delta; RAZDA4A's inspected tree has no
  source; MoisesVI's main mechanisms are 8 GB/NVIDIA/fidelity tradeoffs;
  several apparent AMD deltas were already present in the active tree.

## Native 30 FPS strategy

Created root `strategy.md` (`e20525c`) and extended it with the plain-language
shared-memory discussion (`b1d6c1b`). `AGENTS.md` now includes it in `/resume`.

The strategy's central verdict is that the recent queue was harvesting useful
incremental improvements, not yet executing a credible 30 FPS plan.

Run84's parsed world samples measured:

- 67.8 ms median frame time and 80.5 ms p90;
- 14.8 FPS median, with later samples around 12 FPS;
- 34.7 ms median paired GPU-busy time and 41.5 ms in later samples.

Consequently, native 30 FPS needs both:

1. CPU structural work: fine-grained refresh readiness and allocation-specific
   dirty tracking that can reduce dependence on fault/open/re-protect cycles
   without losing title writes.
2. GPU structural work: a real UAV write journal prototype, tiny-fill batching,
   and timestamp attribution between title and layer work. If title GPU time
   alone remains above 33.3 ms after layer overhead is reduced, full-Series-X
   native 30 FPS is a hardware/fidelity boundary, not a CPU problem.

The document explicitly rejects using DLSS/frame generation, lower profiles,
static mip dropping, or adaptive resolution to claim the native target.
Cross-frame speculation is not the first answer: it does not reduce work or
solve the GPU floor. First remove discovery, comparison, copying, and coarse
waiting inside the current frame.

## Atomic TODO and queue

Reorganized `docs/knowledge-base/TODO.md` (`f13a4bb`) into:

- one queue of 12 open ticket IDs selected for implementation;
- an index of 19 issues with ID, title, priority /10, difficulty /10, and exact
  issue starting line;
- one-session issues with only `[ ]` and `[x]` states and explicit completion
  criteria.

The former 204-line queue is preserved in
`TODO-pre-strategy-2026-11-30.md`. Historical items return only as atomic,
revalidated tickets.

The first strategic tickets are T001 (repeatable frame-budget report), T002
(title/layer GPU attribution), T003 (submit wait-edge map), T005 (hot CPU
allocation census), and T007 (GPU UAV-store coverage census). T004 and the
small supporting fixes follow. T006/T008 wait for their census GO decisions;
T016-T018 require separate runtime approval. Index IDs, line numbers, queue
membership, scores, and completion criteria were programmatically validated.

## Workflow decision

The owner established a push-after-every-commit rule. `AGENTS.md` and the
`gta6btw-emulation` skill now require every code, documentation, or WIP commit
to be pushed immediately to `origin`, setting the upstream when necessary and
reporting failures. No force-push without explicit approval (`06aa3fc`). The
current branch tracks `origin/leotux-run80-guard-performance`.

## Pending work

Implement the queued atomic tickets in strategy order, keeping correctness and
supporting optimization separate from structural progress. Do not launch a
runtime A/B without the user's fresh green light. The next run's purpose must
be named by the ticket it closes.

No production code was changed after run84. This `/save` adds documentation
only, so it does not rerun the code test/review gates; the measured gates for
the run84 code are recorded above.
