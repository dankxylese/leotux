# 2026-11-28 (evening) — the theory fleet, the scouts, and the ranked levers

After the rollback (run40's tree + keepers) and run64-68 (baseline restored, sparse walk in, fill-shadow reverted), a theory-validation fleet + fork scouts mapped the remaining levers. This log: what was implemented, what was documented, what is tracked, what was ruled out.

## Implemented and merged

- **Sparse walk** (leotux-sparsewalk): copy_stale walks the journal's written list instead of every 64 KiB block (66,406 -> 580 blocks/frame on the heap). Verified: the copy result is identical to the full scan; VICTORY_SPARSE_WALK default on.
- **Protection coalescing** (leotux-coalesce): same-apply protections joined across clean gaps (VICTORY_PROTECT_COALESCE). Was per-block (1.26 blocks/call); now joins runs. Verified adversarially (the protect-later invariant holds; the give-back covers the in-flight window; the test gates on off_lock; the counters count only successful calls).
- **GUARD_SPIN**: spin up to 200 us before sleeping on a shard's lock (VICTORY_GUARD_SPIN default on). From Omega: their title write-fault waits 30.3 -> 10.6 ms/frame.
- **Off-lock protections** (leotux-guardlock): VirtualProtect off the shard lock for unaliased blocks (VICTORY_PROTECT_OFFLOCK).
- **sendown bounds guards** + the F-probe/seccommit docs + the fast-land LAND_JOB knob + the fast-light refresh fast paths (nothing_new, TLS FOUND cache, seqlock mirror, is_dead).
- **fill-shadow REVERTED**: the per-fill global table lookup cost 30x the fill (4.5 -> 134 ms across 19,645 fills/frame) and bought 0.00 MB. Verification: scratch/verify-fillshadow.md.

## Ruled out (evidence-closed, full list in closed-paths.md)

- Section-import in-place memory (the F-probe): RADV refuses memfd/section pages; only private VirtualAlloc works.
- Kernel dirty-bit write detection (#2): PAGE_IS_WRITTEN is uffd-wp state, not a dirty bit; soft-dirty's reset is process-wide and too expensive. The guards' fault model stays.
- CARD_TOUCHED=1 (run69): does NOT cut the GPU hash (the compare covers all declared pieces regardless); the switch only reduces the CPU asking. No frame effect.
- Relay cadence/fetch-ahead: the wait is a blocking fence, GPU-bound, off the critical path. 0 ms.
- Heap-pass dirty tracking: already incremental at 4 levels; ~2-4 ms max from the 1/16 sweep replacement.
- Present pacing: downstream of recording CPU (the submitting thread's busy = 0.93x the frame).
- Wine mapping count: VirtualProtect doesn't walk views (rbtree wineserver already handles map/unmap); the count is the title's own page table.
- Hook/counter overhead: ~2% of process CPU, zero on the title's threads; the busiest title thread is audio decode.
- F1 (the THIN journal): ALREADY OURS since the borntofrag34 merge (14 workers); ~0 ms left. The remaining cost is the per-call translation work (13.3 us/call) + the submit thread's deferred steps (44 ms).
- Water Wave64 (Omega): INERT — my RDNA2 runs native wave64; the wave32 lowering is their NVIDIA-only problem.
- KPort's resource-description candidate: ALREADY MY PADDING MASK (mine extends it further).

## The GPU floor (theory-gpufloor)

30 fps is NOT reachable with the current GPU work: the card's busy time alone is 40.6 ms/frame (~24.6 fps with a perfect CPU). The layer adds ~7.5 ms of GPU work: CARD_COMPARE hashes 5-10 ms (2.56 GiB/frame hashed whether changed or not, ~0.24% found changed), card fills 1-2 ms. Reaching 30 fps needs BOTH the CPU serial path AND the layer's GPU overhead cut. hashcut targets the hash volume (the whole-buffer root-view declarations lead).

## Scouts' ranked yields (all in TODO.md)

- **El1xr** (the aggregation, the biggest yield): PAGE_ASK (8-12 ms), SKIP_WC_BACK (5-7 ms), GUARD_4K (3-6 ms), PORT_GUARD+FAULT_UNLOCKED (5-8+3-5 ms), WIDE_REFRESH+WAKE_ONE (4-8 ms), HEAP_PASS_DIRTY (4-8 ms), FLICKER_CATCH (the diagnostic). Their CPU prepare is 15.7-21.2 ms vs my ~70.
- **Omega**: GUARD_SPIN (done), PORT_JOURNAL (enable, already mine), the translator guard-at-join fix (in flight), INDIRECT_REST=0 A/B, the reflection local cap, the launcher preset UX, the texture-slot-generation pattern.
- **foxhound**: page-scoped askings (in flight), the plane no-wait switch, PLANE_SAME (in flight).
- **Alpha**: the anchored A/B harness (frames.csv + world anchor + scripted keys — the measurement-reliability fix).
- **KPort**: two correctness audits (the landing-before-notify fence contract; the host-heap identity on release).
- **VIctory-RTX**: scouting (the RT builder on the card, the colour-banding fix, the pipeline cache).

## Documentation added

- docs/knowledge-base/closed-paths.md: the closed/isolated paths with evidence (the probes, the fleet verdicts, the reverts, the frame's cost structure, the GPU floor).
- docs/knowledge-base/TODO.md: the current queue (in-flight, scouting, queued-for-later) + the El1xr/Omega ranked transfer lists.
- victory-7900xtx/docs/f-probe.md + kernel-watch-probe.md: the two evidence-closed probes.
- This session's earlier log: 2026-11-28-born-regression-and-rollback.md.

## Tracking now

In flight: planesame, askings, hashcut, pageask, wcskip, the translator guard fix, the RTX scout. Each implementation gets a verification agent after it (the standing rule). Next run bundles the new work on the user's greenlight.
