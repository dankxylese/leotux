# 2026-11-29 — the coalescing crashes, the revert, and the handler-fallback plan

## The good run (run74, the best so far)

73.2 ms median / p90 84.2 / stdev 8.7 = 13.7 fps, the tightest spread yet. The bundle: the rollback baseline + planesame (a CPU-written linear plane read once a frame) + wcskip (the WC predicate fix) + the translator guard-at-join fix + GUARD_SPIN + the earlier work (sparse walk, the off-lock protections, the fast-light paths). With coalescing, askings, and the declaration narrowing all OFF for the crash isolation.

## The coalescing crashes (run70, run72, run75)

- run70 (coalescing on): a title write to a read-only page (0x8b0d0000) the open path declined. The off-lock merge protected a span; a title write to a gap block between the call and the give-back faulted with no guard bit.
- The coalesce-fix (merged calls atomic under the shard lock) did NOT close it: run75 crashed the same way, because the window exists for ALL off-lock protections, not just merges.
- run71 (COALESCE=0) worked; run74 (COALESCE=0 + PAGE_ASKINGS=0 + NARROW=0) is the best run.
- Both the coalescing and the coalesce-fix are now REVERTED (f523f413, c1db54ad).

## The real fix (next session)

The off-lock protection model has an inherent race: between a protection call and its give-back, a title write to a just-protected block faults on a read-only page with no guard bit, and open_fault only opens blocks in g.protected = declined = the crash. The correct general fix: a handler-level fallback — a title write to a read-only DATA page in a tracked view opens it even without the bit. That makes the whole off-lock model robust (and lets the coalescing be re-landed for its ~6-8 ms). Detailed in TODO.md ("Next session: the off-lock protection race's real fix").

## Other outcomes this stretch

- **hashcut** (the declaration narrowing, merged): correct but yields ~0 for this workload (the heap's stages genuinely store through it). The real GPU hash fix is the write-journal (option B).
- **planesame + askings** (merged, verified): small wins, no crashes.
- **wcskip** (merged): the WC-leave predicate hardened to one reservation (the hole fix).
- **pageask** (merged): the PAGE_ASK assessment — already mine, and inverted under Wine (VirtualQuery is CHEAPER than QueryWorkingSetEx here).
- **GUARD_SPIN** (merged): spin before blocking on the shard lock.
- **The translator guard-at-join fix** (merged): the transmissive-shader black-squares class, with a RED-verified regression test.
- **The OOM incident**: concurrent Wine test processes + the game killed the host. New rule: testing is the orchestrator's domain; agents only read/edit/build-check/commit.
- **Scouts**: El1xr (the biggest yield: PAGE_ASK, SKIP_WC_BACK, the guards' structural set), Omega (GUARD_SPIN, the translator fix, the launcher UX), KPort (2 correctness audits queued), foxhound (planesame, askings), Alpha (the A/B harness), VIctory-RTX (4 correctness fixes + warm --library queued).

## The current state

Master = run74's bundle, stable, 73.2 ms / 13.7 fps. All docs current (closed-paths.md, TODO.md). The next session starts with the handler fallback, then re-lands the coalescing, then the El1xr structural set and the write-journal for the GPU hash.
