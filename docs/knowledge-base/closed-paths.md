# Closed and isolated performance paths

What has been tried, measured, and closed — so it is not re-litigated. Each entry: the claim, the verdict, the evidence. Newest understanding first. The frame's current cost structure is at the end.

## Probes that closed a door with evidence

- **The GPU write journal (T008 / strategy C1)**: CLOSED by the census, now that
  the mask is wired. On run107b (candidate `abf29d75`, 2026-12-04) the per-copy
  `dword-only A / B declared` pair prints for real: summed over one frame's 288
  copies, **8,292 of 209,779 declared pieces are dword-only = 4.0 %**, and the
  per-frame summary reads **`journal-covered 0.0-4.6 %`** with the fallback
  95-100 % dominated by *unknown view* (47,337 of 47,342 pieces in the heavier
  frames; two frames read 0.0 %). A journal over this store class would skip at
  most a twentieth of the compare and usually none, so the prototype's gate —
  the covered class must dominate — cannot be met. run109's frame-level `D =
  0.0002` and the earlier declaration-level 0.232 pointed the same way; the
  wired mask settles it. Evidence: `run-dirs/leotux-t017/run107b-ledger-trace.log`
  (`card census per frame`, 18:22:40-18:23:15), TODO T008.
- **T009 adjacent tiny-fill merge**: CLOSED as a strategic NO-GO before implementation.
  Run84's 74 in-world blocks have a median 3,162 card fills/frame, dominated by
  480 B (53.3%), 656 B (21.3%) and 32 B (11.4%). A `To::Slot` destination is a
  CBV and must stay 256-byte aligned, so every non-final member of an adjacent
  one-read run must have a 256-multiple length. Only 18 fills/frame (0.7%) meet
  that necessary condition before source adjacency is considered, bounding the
  saving at <=18 commands/frame and an estimated <=0.05-0.12 ms, below run spread.
  `To::Buffer` is ~2/frame and already-CPU fills are separately batched. The old
  2,622-commands and 0.8-2 ms figures are not per-command attribution. No merge
  and no census run is justified; `To::Copy` remains T028's separate population.
  Evidence: `run-dirs/fleet/t009-findings.md` and run84's measured histogram.
- **In-place title memory through sections (the F-probe)**: CLOSED. `OpenExistingHeapFromFileMapping` on a SEC_COMMIT section opens a heap under Wine but the GPU reads zeros and its writes never reach the view — vkd3d-proton's `vkd3d_import_host_memory` fails (RADV refuses memfd/tmpfs/page-cache pages; only anonymous private memory imports). Only `OpenExistingHeapFromAddress1` on private VirtualAlloc works (coherent both ways, the submission fence the only boundary). Evidence: `victory-7900xtx/docs/f-probe.md` (apps/seccommit-probe).
- **Kernel dirty-bit write detection (#2, PAGEMAP_SCAN for all title memory)**: CLOSED. `PAGE_IS_WRITTEN` is uffd-wp state, not a hardware dirty bit — ordinary memory never enters it. `PAGE_IS_SOFT_DIRTY` is exact to 4 KiB but its only reset (clear_refs(4)) is process-wide and costs ~50-100 ms/frame for the title's 10+ GB, and no ordering is lossless. The guards' fault+protect model stays. Evidence: `victory-7900xtx/docs/kernel-watch-probe.md` (apps/pagemap-probe).
- **PAGE_ASK (El1xr's per-page fault answer)**: CLOSED — ALREADY OURS, and a pessimisation under Wine. Their 12.8 ms/frame of `VirtualQuery` in the write-fault handler is a question my open path stopped asking when VirtualQuery-per-block was rejected (`victory-7900xtx/crates/victory-gpu/src/watch.rs:4424-4440`): a guarded fault is one `VirtualProtect` and no query. The residual queries (page not ours: opened by another thread, the `PROTECT_OFFLOCK` window, `came_back`, read faults) run at a length of one page, because `BLOCK = PAGE` (`watch.rs:1443`) — and there `QueryWorkingSetEx` measures 2734 ns against `VirtualQuery`'s 1178 ns under Wine 11.21 (crossover ~8-64 MiB of uniform run; 1 GiB 32.7 µs → 2.0 µs). No switch added. Evidence: `logs/2026-11-28-page-ask.md`, `victory-7900xtx/docs/page-ask-probe.md` (`apps/pageask-probe`).

## Theory-validation fleet (2026-11-28, reports in scratch/theory-*.md)

- **Relay copy-back waits (~20 ms)**: CLOSED. The wait is one blocking fence wait per landing (~1.1 ms), GPU-bound; nothing in the title waits for a landing, so a zero-latency relay would not shorten a frame. 0 ms available.
- **Descriptor heap pass redundancy**: CLOSED as proposed. Already incremental at four levels (dirty bitmap, per-slot locks, per-part caches, round-robin). The 53.4 ms figure is a contention-spike bucket, not per-frame cost. Remaining: the blind 1/16 round-robin sweep ≈ 2-4 ms of wall, not 40.
- **Present/submission pacing**: NO-GO. Downstream of the recording's CPU cost: the submitting thread's busy time is 0.93x the frame; the card idles ~40 ms while that thread works. Deeper submission cannot help.
- **Wine mapping count**: CLOSED. VirtualProtect never walks the views; the rbtree wineserver (already in use) fixed the MapView/Unmap list walk. The count is the title's own 64 KiB page table (~72k views alive), not reducible. ≤1 ms.
- **Hook/counter overhead**: NO-GO as a lever. The noted trampolines are 5.4% of layer CPU (~2% process), zero samples on the title's own threads; the busiest single title thread is opus audio decode (61% busy). Deleting the counters is hygiene worth 0-3 ms, below noise.
- **F1 (the THIN list-call journal)**: ALREADY OURS. `list/thin.rs` (the same mechanism from the borntofrag34 lineage) is on in every run (VICTORY_THIN=1, 14 workers). The fork's only deltas: DXR ops (unused) + a ~1 ms non-refresh index. ~0 ms left.

## Reverted changes (what not to retry naively)

- **fill-shadow (fills give bytes to host copies)**: REVERTED. The per-fill global shadow-table lookup cost 30x the fill (4.5 -> 134 ms across 19,645 fills/frame) and bought 0.00 MB (the copies already held every byte). Verification report: scratch/verify-fillshadow.md.
- **Third-state compare (sub-block AVX2 compare before copying)**: correct but too expensive (refreshes 22.2 -> 97 ms/frame); opt-in only (VICTORY_SUBBLOCK_COMPARE, default off).
- **#205 RAM trims / upload pool without VRAM GC**: decommit/recommit churn (+4-9 ms); the upload pool adds two global mutexes with no consumer when GC is off (default follows gc::on()). RESOURCE_SLOTS reverse index caused a 53.8 s/frame futex convoy — gated off unless GC on.
- **The born merge (139 commits)**: the +10 ms regression source (spread across many small additions, no single culprit). Rolled back with the mirror picks; parked at master-before-rollback for selective mining.
- **WINE_MAP=1**: 10-13 GB/frame of false copies (mmap write tracking). Permanently 0.
- **VICTORY_TEXTURE_MAX (mip cap)**: muddy-texture regression. Permanently 0.
- **series-s profile**: broken on this title/stack (boot deadlock). series-x only.
- **Guard-hot deferral (#1 as scoped)**: already implemented — the guards have a hot/cold economy (hot blocks stay open and use the kernel's write tracking; cold blocks are protected because re-reading them at 73 flushes/frame costs more). The 827 re-protections are the economically chosen behavior; naive deferral would lose writes in the open window.
- **Naive protection coalescing (leotux-coalesce + coalesce-fix)**: CLOSED in its original form after two crashes (run70, run75), and superseded by the reviewed re-land in merge 21b2742b. Lock-held merging alone could not close the off-lock race. The replacement uses exact IN_FLIGHT/desynced handler provenance, claims every block of each merged span, excludes aliases, clears PUBLISHED on give-back, records refused give-backs, and opens an aliased page at every view or refuses the store. Master passes 497/0/41 under serial Wine and both kill switches were checked. The earlier ~6-8 ms estimate is NOT a new measurement: prologue A/B and keep/revert verdict are still pending; see TODO.md.
- **hashcut declaration narrowing**: correct but yields ~0 for this workload (the heap's declaring stages genuinely store through the heap view; the 174 MB heap is hashed 15x/frame regardless). Kept (VICTORY_CARD_COMPARE_NARROW default on) as it's correct and the counter is useful; the real hash fix is the write-journal (option B).

## The current frame's cost structure (run66/68, ~72-82 ms, GPU ~43% busy)

- **The wall is the single submit thread** (~70-76 ms): 44.2 ms of deferred steps (22.1 ms waiting for the beside refresher) + 8.4 ms writes under flights + 4.3 ms card work + 5-6 ms heap-record waits.
- Translation (32k list calls at 13.3 µs = 429 ms across 14 workers) is parallel, NOT the wall.
- The beside refresher's remaining cost is the guards' protection churn (~32 ms: ~445 VirtualProtect calls at ~138 µs; 827 blocks re-protected + 318 fault-opens).
- The copies themselves are small (~37 MB/frame actually read); the 20 GB "refreshed" figure is declared span length, not reads.
- The card is NOT the bound (43% busy); the GPU-only floor question is being measured (theory-gpufloor).

## The GPU floor (theory-gpufloor, 2026-11-28)

- **30 fps is NOT reachable with the current GPU work**: the card's busy time alone is 40.6 ms/frame at the in-world median (per-session 35.8-47.7), so a perfect CPU yields ~24.6 fps (21-28). The title's rendering alone (after stripping the layer's ~7.5 ms) is ~33 ms = the 30 fps boundary with zero CPU headroom.
- **The layer's own GPU work is 6-13 ms/frame (~7.5)**: (1) CARD_COMPARE hashes 5-10 ms — 2.56 GiB read+hashed EVERY frame whether changed or not (VICTORY_CARD_TOUCHED=1 compares only changed copies, a live switch); (2) card fills 0.8-2 ms (2,622 tiny fills as separate GPU commands — join per submission); (3) copies/uploads ~1 ms. Detiling is CPU, not GPU.
- To reach 30 fps: cut the layer's GPU overhead (the hashes first) AND the CPU serial path. The GPU floor is a hard constraint, not noise.

## Open levers (as of 2026-11-28)

- **VICTORY_CARD_TOUCHED as a compare lever**: CLOSED by inspection (2026-12-04,
  at `abf29d75`). The compare plan is built from the submission's **declared**
  ranges (`host.rs:5405-5448`, `plan.ranges.push`), never from `card_dirty`; the
  switch only changes how `card_dirty` collects the **copy** list
  (`shadow.rs:906-944`), and both branches return the same copies with the same
  joined dirty ranges. It therefore cannot cut the 5-10 ms compare hash — the
  sentence that claimed it could was a conflation of the compare with the copy
  list. The arm was authored (`conditions-run108-card-touched.txt`) and **not
  run**: a run whose mechanism counter cannot move cannot decide anything. The
  compare's cost is the price of writing through declarations we cannot see
  (the run107b divergence is card-only and never sent), so cutting it needs the
  producer named, not a switch.
- **VICTORY_PROTECT_COALESCE (merged 21b2742b)**: the A/B is still the open
  lever, not this file's — `toggled!` makes it in-band flippable; see TODO.
- Joining `To::Slot` card fills is closed by T009's 0.7% alignment ceiling above;
  `To::Copy` joining remains T028's separate, unmeasured population.
- Protection-call coalescing is merged (21b2742b) with the handler fallback and full unit/review gates; prologue A/B and its keep/revert verdict are the next run slot.
- The heap pass's bounded items (~5-7 ms): the retire-driven mark replacing the blind 1/16 sweep (~2-4 ms), the run coalescing in sync_heaps (~1-1.5 ms), the keep/locks de-contending (~5-8 ms).
- The heap-record waits at the lists' close (~5-6 ms + 31.5 ms contention spikes).
