# Closed and isolated performance paths

What has been tried, measured, and closed — so it is not re-litigated. Each entry: the claim, the verdict, the evidence. Newest understanding first. The frame's current cost structure is at the end.

## Probes that closed a door with evidence

- **In-place title memory through sections (the F-probe)**: CLOSED. `OpenExistingHeapFromFileMapping` on a SEC_COMMIT section opens a heap under Wine but the GPU reads zeros and its writes never reach the view — vkd3d-proton's `vkd3d_import_host_memory` fails (RADV refuses memfd/tmpfs/page-cache pages; only anonymous private memory imports). Only `OpenExistingHeapFromAddress1` on private VirtualAlloc works (coherent both ways, the submission fence the only boundary). Evidence: `victory-7900xtx/docs/f-probe.md` (apps/seccommit-probe).
- **Kernel dirty-bit write detection (#2, PAGEMAP_SCAN for all title memory)**: CLOSED. `PAGE_IS_WRITTEN` is uffd-wp state, not a hardware dirty bit — ordinary memory never enters it. `PAGE_IS_SOFT_DIRTY` is exact to 4 KiB but its only reset (clear_refs(4)) is process-wide and costs ~50-100 ms/frame for the title's 10+ GB, and no ordering is lossless. The guards' fault+protect model stays. Evidence: `victory-7900xtx/docs/kernel-watch-probe.md` (apps/pagemap-probe).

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

## The current frame's cost structure (run66/68, ~72-82 ms, GPU ~43% busy)

- **The wall is the single submit thread** (~70-76 ms): 44.2 ms of deferred steps (22.1 ms waiting for the beside refresher) + 8.4 ms writes under flights + 4.3 ms card work + 5-6 ms heap-record waits.
- Translation (32k list calls at 13.3 µs = 429 ms across 14 workers) is parallel, NOT the wall.
- The beside refresher's remaining cost is the guards' protection churn (~32 ms: ~445 VirtualProtect calls at ~138 µs; 827 blocks re-protected + 318 fault-opens).
- The copies themselves are small (~37 MB/frame actually read); the 20 GB "refreshed" figure is declared span length, not reads.
- The card is NOT the bound (43% busy); the GPU-only floor question is being measured (theory-gpufloor).

## Open levers (as of 2026-11-28)

- Protection-call coalescing (in flight: leotux-coalesce) — fewer VirtualProtect calls at the same atomic points, no deferral.
- The heap-record waits at the lists' close (~5-6 ms + 31.5 ms contention spikes).
- The GPU's layer-overhead share (the card compares, detiling, fills) vs the title's rendering — the 30 fps reachability answer.
