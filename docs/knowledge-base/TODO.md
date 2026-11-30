# TODO tracker — LeoTux engineering queue

Benchmark scene: THE PROLOGUE (renders real world content; 1-to-1 A/B comparable).
All fps claims reference prologue runs on the 7800 XT. Optimize the prologue first;
the open world comes after.

## Current queue (2026-11-28, post-rollback; the closed paths are in closed-paths.md)

## Six-fork scout actions (2026-11-30)

Source and filtered-out paths: `logs/2026-11-30-six-fork-scout.md` (commit d5b4aff).
All comparisons were rechecked against the ACTIVE `victory-7900xtx` renderer and run84.

- [ ] CBV 256-byte alignment rescue: use an exact aligned host copy instead of a null CBV when `shadow.gpu(address) % 256 != 0`. Run84 hit the existing warning once at `0xdce38cbb0`. Add a deterministic aligned/non-null/bytes-correct descriptor test and rescued/still-null counters; bound copy cost if this is not rare. SMALL CORRECTNESS, first implementation candidate.
- [ ] Range-index CARDED for `send_copied` (VIctory-reloaded `VICTORY_CARD_NEAR` pattern): stop upgrading every carded shadow before rejecting non-overlaps. Run84 last-30 related submit-lane median: 4.5 ms. Pin overlapping/disjoint/multi-shadow/pending-write behavior and no missed update, then upchecked runtime A/B. CARD_TOUCHED's neutral result does not close this distinct walk.
- [ ] Card plan-once: remove or reuse the diagnostics-only second `plan()` used for `port_rt::BY_ORDER`. Run84 last-30 whole-stage median: 3.25 ms, NOT the expected saving. Count/time actual duplicate calls first and preserve the diagnostic's meaning; diagnostics-build A/B only.
- [ ] Masked-upload eligibility instrumentation: count word runs, bytes, and engagements for title words under in-flight writes before considering VIctory-reloaded's `masked.rs` + card pass. Run84 last-30 submit-lane median: 9.75 ms. NO PORT until the eligible volume justifies the medium-risk guard/flight ordering work.
- [ ] AVX2 `merge_piece`: port the scalar-equivalence test and microbenchmark 32-byte-chunk merging against our scalar loop; cache feature detection outside the hot loop. Runtime work only if the local benchmark and actual merged-byte volume justify it.
- [ ] Fetch/write overlap probe: run the existing `VICTORY_FETCH_CHECK=1` in a separately approved run and read mid-flight catch counts. Do not port victory-amd `fetchguard` on zero/local-no-evidence; if nonzero, review its fence/wait cost before implementation.
- [ ] Placed-UAV provenance probe: identify why run84's null placed-UAV records carry `address=0x0` and whether the views are bound to meaningful resources. Do not blind-port NVIctory mirroring until address ownership and binding are proved.

## Current work: the off-lock protection race's real fix, then coalescing

TEST DEBT CLEARED (2026-11-29):
- [x] The four safecopy PAGE_GUARD tests: the VEH now restores PAGE_GUARD on EXCEPTION_GUARD_PAGE before a safecopy failing exit, preserving the page's other protection bits. Wine trace confirmed exception code 0x80000001; all four copies still fail as required and the page stays guarded.
- [x] watch::many_askers_tests::holes_are_known_until_the_runtime_tells
- [x] watch::many_askers_tests::no_mapping_is_lost_between_askers
- [x] watch::tests::what_is_left_alone_is_no_known_hole
      (fixtures now make the same title_memory_placeholder notification as the runtime; the direct hole assertion accepts the production told_hole_end Wine fallback, and each fixture cuts its ARENAS registration on cleanup. No production write-watch change was needed.)
- [x] titlewrite::tests::sites_are_not_written_into_the_source_tree: NOT REPRODUCED at 274ebe58 in a clean external worktree; the current .victory-root policy passes without a change.

Gate: before 465 passed / 7 failed / 41 ignored; after 472 passed / 0 failed / 41 ignored, serial under Wine. Two independent fault-path reviews passed. `git diff --check` and check_no_game_data pass. Workspace-wide cargo fmt has extensive pre-existing divergence and was not applied.

HANDLER FALLBACK + PROTECTION COALESCING — MERGED 2026-11-29 (merge 21b2742b), runtime A/B pending:
- [x] The VEH fallback uses exact IN_FLIGHT/desynced provenance, not the age of an old open: a committed, whole-64-KiB, non-image view block left exactly PAGE_READONLY by the off-lock window is reopened; foreign/held/absent/kernel/journal/left-alone and title-owned read-only pages stay declined. Failed give-backs are recorded and never resumed; an aliased page is opened at every view under one ViewsStep, or the store is refused. title_memory_freed also clears a desynced-only record so it cannot authorise a later page at the recycled address.
- [x] Coalescing is re-landed (VICTORY_PROTECT_COALESCE, default on; =0 keeps one call per piece). Every block of the actual merged call span, gaps included, is claimed before the shard lock is released, so IN_FLIGHT cannot be cleared by another asking. Gap selection excludes aliases and live claims; post-call give-back clears clean/PUBLISHED and records any refusal. R2's lock-held merge remains only as historical defence-in-depth context, not as the crash fix.
- [ ] Prologue A/B against run74 (73.2 ms median / 13.7 fps / p90 84.2 / stdev 8.7), with a keep/revert verdict. No game run or fps claim has been made for this re-land. First performance suspects if it regresses: per-gap alias-census lookups under the shard lock and per-block give-back on an aborted span.
- [ ] Residual ownership test (unproven, no runtime report): apply_runs' absent/foreign paths can leave desynced behind after an untold decommit/remap. The attempted placeholder fixture never reached its clean precondition and was withdrawn rather than weakening the test; add a survey-absent seam before changing those paths.

Gate on master: 497 passed / 0 failed / 41 ignored, serial under Wine. Coalescing=0 passes the old nine-call control; fallback=0 makes the real-window positive test RED again. Two full memory-model reviews passed, the stale-free follow-up was reviewed and fixed, and final fixture cleanup passed review. `git diff --check` and check_no_game_data pass. No runtime benchmark has been run.

MERGED SINCE THE LAST LOG (run74 = the best measured run, 73.2 ms / 13.7 fps / stdev 8.7): planesame (verified + follow-ups), askings (verified), hashcut (the declaration narrowing, ~0 for this workload but correct), wcskip (the predicate fix), pageask (the assessment), GUARD_SPIN, the translator guard-at-join fix, and the handler fallback + coalescing re-land (unit/review verified, prologue A/B pending).

SCOUTING: El1xr (the aggregation; the CPU-prepare 25-26 ms vs my 70; the batch 4+5 items: CARD_BLOCK_REUSE, HEAP_WARM, TABLE_NULL_ONCE, BAKE_INPUTS).

## Omega ranked transfers (scratch/omega-scout.md, 2026-11-28)

DONE: GUARD_SPIN (merged); the translator guard-at-join fix (in flight); WATER WAVE64 confirmed INERT (native wave64).
- [ ] VICTORY_PORT_JOURNAL=1: the file is already in my tree (port_journal.rs, 224 lines, identical) — enable + A/B (their submit-thread waits ~6 -> 0.3 ms).
- [ ] VICTORY_INDIRECT_REST=0 A/B in a high-draw scene (the outdoor-flicker class; their default is now off, mine on).
- [ ] Per-pixel reflection cap (ambient.rs): 2x2 bilinear over the light cells + saturation allowance + optional ceiling, replacing my single global cap (the daytime indoor glare). ~80-120 lines.
- [ ] VICTORY_HELPER_PRIORITY: my helper threads at lowered priority (nice/SCHED_IDLE) so the title's threads win when all cores are busy. ~10 lines, measure.
- [ ] The texture-slot-generation pattern: carry the descriptor key with a texture upload and re-validate slot_still_at(handle,key) before publishing (the wrong/stale-texture + device-loss class). Pattern, not a cherry-pick; med cost.
- [ ] The launcher: presets.conf + --preset in run-victory-direct.sh (0.5 d), then a zenity/GTK front end (0.5-1.5 d) — the preset/game-dir picking UX. UX only, zero fps.
- [ ] The reflection-tiling + water-light wave-size classes: INERT for me (native wave64); revisit only if forced to 32 lanes (the list is in the scout).

## VIctory-RTX transfers (scratch/rtx-scout.md, 2026-11-28)

- [ ] 4 new texture/shader correctness fixes (~2-3 h, tests included): BC7 rotation only in modes 4/5 (bcpack.rs:747 — wrong BC7 colours), division fixup ordering (zero/inf before a NaN quotient, lower.rs v_div_fixup_f32), scalar bounds kept with vector loads (lower.rs:7411 `if count > 1 && wide_loads`), halves lane-bit (console_lane/lane_bit must test exchange OR halves, not exchange only).
- [ ] warm --used --library (~200 lines, ~1 day): the first play run LOADS pipelines instead of compiling (my warm-up only populates the driver/Mesa cache; the first run still makes every pipeline). known::{use_library,save_library,library_counts,make_all} + warm::into_library + the flag. Measure made/loaded first.
- [ ] make.rs left_out() default flip (~10 lines): skip CS_RaytracingResolve + CS_ScreenProbes_ActivateRays while the RT builder is off — ~1,000 fewer pipeline translations on RT-off runs.
- [ ] The banding METHOD (not the fix): a library-bypass guard as a bisect for the RTV-format lead; the +suffix name namespace; determinism-first device state. The fixed-sampler-order fault itself is NVIDIA-only (no driver-global table under vkd3d-proton).
- [ ] bitcode/sync.rs barrier proof (746 lines + IR adaptation, 2-4 d): QUEUE for whenever RT work resumes (it makes builder-on survivable on RADV — a stuck barrier = a GPU reset).
- SKIP: the RT builder itself (already mine; rays still miss for a submission-latency reason rt9 also didn't fix); the RT memory rework (a different model); DLSS (NVIDIA-only).

QUEUED FOR LATER:
- [ ] Anchored A/B benchmark harness (from PROJECT_ALPHA): frames.csv + a world anchor + scripted keys + save slots. Makes every A/B reliable instead of fighting ±6 ms of scene noise. ~1 day, no runtime risk. HIGH VALUE for the measurement problem.
- [ ] KPort audit 1: the landing-before-notify fence contract (a settled fence must not expose stale GPU writes; host/heat.rs hold/take_all + the upcheck oracle). Touches my publish-race class. ~1 day, unit-testable.
- [ ] KPort audit 2: the host-heap identity/generation on descriptor release (VIctory-NVIDIA 47747d6): a latent cross-heap free in the 16,384-shard release_many/DynamicBits freelist. ~half a day.
- [ ] foxhound residue: the put_changed fallback still uses dword_runs (3-6 lines, 0.1-0.3 ms, only when SAFE_COPY=0); the VICTORY_TEXTURE_NO_WAIT=1 flip (0-2 ms, already written).
- [ ] The heap pass's bounded items (~5-7 ms): the retire-driven mark (2-4 ms), the sync_heaps run coalescing (1-1.5 ms), the keep/locks de-contending (5-8 ms).
- [ ] The hook-counter hygiene (the counted stub only when a capture is armed; 1-2 ms, not worth a run slot on its own).
- [ ] R1 (the F1 residual): memoise a draw's descriptor binding keyed by (pipeline, handles, heap generation, list.moved) — 4-8 ms, needs hit/miss counters + a fixed-scene A/B. Prerequisite: a per-kind calls/ns accumulator in translate.

## El1xr ranked transfers (scratch/el1xr-scout.md, 2026-11-28; ms-per-day ranked)

PORT FIRST:
- [x] PAGE_ASK (watch/page_ask.rs): CLOSED 2026-11-28 — already mine, and inverted under Wine. My guarded fault path asks Windows nothing about what is there (one `VirtualProtect`; `watch.rs:4424-4440` is the rejected VirtualQuery-per-block experiment), and `BLOCK = PAGE` (`watch.rs:1443`) makes the alike-run of a faulting page itself — where `VirtualQuery` (1178 ns) is half `QueryWorkingSetEx` (2734 ns) under Wine 11.21 (measured in `apps/pageask-probe`; crossover ~8-64 MiB of uniform run). No switch added. Evidence: `logs/2026-11-28-page-ask.md`, `victory-7900xtx/docs/page-ask-probe.md`. Reopen only if protection runs (leotux-coalesce) put faults inside long uniform runs, or on a native-Windows host.
- [x] SKIP_WC_BACK + SKIP_WC_KEEP=1 MiB (wc_skip.rs): ALREADY OURS as `VICTORY_WC_NO_BACK` (Belobug#477), on in every run since runs 130/131 (-4 ms, read-back 49 -> 20 ms); no port needed. What the comparison did change: the predicate is now "one write-combining reservation" (their `all_wc_in`) instead of "both ends write-combined", so a range that crosses a non-write-combining hole between two reservations is fetched again; `VICTORY_SKIP_WC_BACK` is accepted as the family's name. Differences kept on purpose: the kept threshold is 64 KiB (`VICTORY_WC_NO_BACK_MIN_KB`) where theirs is 1 MiB, and a range is only left when the copy is in the card's memory and write-watched (theirs leaves it regardless). Correctness rests on the title's own `PAGE_WRITECOMBINE` declaration, not on size; `VICTORY_WC_CENSUS=1` counts what the title actually touches of those ranges (a read there is the falsifier).
- [ ] FLICKER_CATCH (diagnostic): per-present luminance tiles + a per-frame counter ring + `table null:` with cause= and PNGs — the instrument that found their race; port early, it pays for the rest.

PORT TOGETHER (the guards' structural set):
- [ ] PORT_GUARD (watch.rs:660): 5-8 ms of fault/walk waiting, 1-2 wk, medium — claims-based guards.
- [ ] FAULT_UNLOCKED + GUARD_CLAIM_NARROW (watch/fault_unlocked.rs): 3-5 ms, 1-2 wk, medium-high — faults opened beside a closing walk.
- [ ] GUARD_4K +_JOIN/_RUNS (watch/guard4k.rs): 3-6 ms + copy bytes, 1-2 wk — a fault opens 1 of 4 KiB, not the 64 KiB block (63% of refreshed bytes were whole-block).
- [ ] WIDE_REFRESH + WIDE_WAKE_ONE + WAIT_SPIN=50: 4-8 ms of the 22.1 ms refresher wait, 1-2 wk.
- [ ] HOST_ALONE + ASK_ONCE + ASK_QUIET=8: 3-6 ms, 1 wk — one GetWriteWatch per submission, quiet blocks once a frame.
- [ ] HEAP_PASS_DIRTY + HEAP_SCAN_EVERY (heap_pass.rs): 4-8 ms of the 23% heap share, 1 wk — marked-only pass, a 256-pass safety net.
- [ ] TEXTURE_HASH_BEHIND (texture/hash_behind.rs): 1.8 ms measured, 1 wk — the every-8-frames blind re-hash moves to two threads.
- [ ] PARALLEL_REFRESH (tex_check.rs): 2-4 ms steady, 9.5x on checks, 1 wk.

PORT LATER / HOLD:
- [ ] CARD_BLOCK_REUSE + the block pool: +2.4 fps, -1.5 GB, 2-4 wk, HIGH — my card.rs commits per buffer, so this is a new pool, not a patch.
- [ ] SEND_THREAD + CARD_RECORD_SEND: 1.5-2.5 ms, 1-2 wk — ExecuteCommandLists off the frame thread (their four ordering rules are the spec).
- [ ] BAKE_INPUTS + BAKE_WORLD_OWN: black faces 0-3/run -> 0, 1 wk, medium — the bake shader ABI (my publish-race class).
- [ ] HEAP_WARM (one hitch 1048->614 ms, 3-5 d); RAW_CHECK=2 (the 8-9 s stall if I have it, 1-2 d).
- [ ] JOIN_COPIES (2-4 ms, 1 wk); RESET_ASIDE (1.0 ms); RESULT_RING (0.5 ms).
- HOLD: PORT_CBV + TABLE_CBV_FAST (22k scratch copies, 2-3 wk, shader ABI risk); TABLE_FAST_ALLOC alone; DIRTY_4K+WATCH_4K (2 wk, high).
- STUDY: LATE_WAIT=2 merge-under-writes (their run 92 shed 172 of 200 ms of settle waits — a flight-model rewrite).
- NOT TRANSFERABLE: TABLE_NULL_ONCE (no TABLE_DEFER in my tree — port flicker_catch instead); all NVIDIA wave32/DLSS/Streamline items.

THE GPU FLOOR CONSTRAINT (from theory-gpufloor): 30 fps needs BOTH the CPU serial path AND the layer's GPU overhead cut. The card's busy time is 40.6 ms/frame; the layer adds ~7.5 ms (the hashes 5-10 ms, the fills 1-2 ms). hashcut targets the biggest GPU item.

## Pull from Slaktarn700/SlaktarnVI (scout report 2026-11-27; patches extracted in scratch/slaktarn-scout/patches/)

Parallel effort (~10 commits behind our avatarmanz base, zero PR #440 content;
144/291 files byte-identical). Ranked pull list:

- [ ] 1. VICTORY_CARD_STEPS_LEARN (host/card_steps.rs `mod late` + texture.rs wiring,
      1169+/45-): reads fills back after landing, learns late-written pages; fixes
      skinned characters/boats flung off, random-colour shirts. Their A/B: 88 vs
      94-95 ms/frame, on by default there. CONFLICTS: same file as our 5b9babf/377e9a1
      bounds guard — take the `mod late` block + its landed() call only.
- [ ] 2. Descriptor raw-twin fix (VICTORY_TWIN_EXACT/move_raw, descriptor/host.rs,
      ~790+/85-): raw twins at the view's own dword; fixes trees/palms dropping for
      single frames under RADV, "faces/arms/clothes in coloured squares" (avatarmanz#437
      lineage). CONFLICTS medium-high: 542d441 touched the same raw-view/twin code;
      orthogonal, switch-gated.
- [ ] 3. Bink tick clock (tick_clock.rs + 2-line hooks, 141+/31-): QPC for
      Bink2Scarlett.dll returns the tick's start; kills 30fps video judder
      (3,1,2,3,1,2 ticks -> 2). Trivial conflicts.
- [ ] 4. fastmem (apps/victory/src/fastmem.rs, 394+/2-): own memcmp ahead of Wine
      ucrtbase's scalar one (hottest submit-thread code). No conflicts; A/B measure.
- [ ] 5. Guarded dump (guarded.rs + crash.rs, 319+/24-): VEH-guarded RtlVirtualUnwind
      so a Wine stack dump cannot kill the process. Complements our crash.rs.
- [ ] 6. log-threads (14 lines): thread names on log lines; how they found five
      dxil-spirv worker overflows. Clean.
- [ ] 7. rootstring.rs (465+/5-): serialize the root signature from the HLSL RS string
      — insurance for vkd3d E_FAIL we do NOT currently hit. Take only if our vkd3d
      regresses.
- [ ] 8. VICTORY_UNKNOWN_PIPELINE_DIR diagnostics (~130+): pipelines never made.

SKIP (with reasons): their wineserver patch (we build our own rbtree vs 11.21;
theirs is Proton-protocol), valhalla.py/s70.sh launcher stack (we have
run-victory-direct.sh + warm-up.sh), 64 MiB worker stack (ours 256 MiB),
VICTORY_LOOK_GUARDS (documented regression, superseded by CARD_STEPS_LEARN),
VICTORY_PORT_PRIVATE / xmem.rs +1134 (head-on conflict with our PORT_HOME+wine_map
path — not additive), RECLAIM_DYNAMIC half of their descriptor work (~600 lines;
our sizing/bookkeeping already matches), PIPELINE_WAIT_MS=2 advice, FSR4 framegen
(RDNA4-only; we're RDNA3), their Proton run scripts, cosmetic scrubs.
Nuget shader compiler: NO ACTION — our prefix's d3dcompiler_47.dll is Microsoft's
real compiler (sha256-verified vs winetricks' payload, forced native); their claim
covers only Wine's builtin. dxil.dll unneeded at runtime (vkd3d carries dxil-spirv).

## Scout pull lists (2026-11-28, reports in scratch: xavi-rdna-scout.md, vice-tay-scout.md)

- [x] X1. THIN_THREADS=14: run34 A/B neutral; kept as default (owner call, denser scenes).
- [x] X2. PADDING MASK merged (VICTORY_SHAPE_PADDING_MASK default on; hash-keyed shape index; tests). NOTE: it is also upstream now (born's line, re-authored) — skip the duplicate subject in the born merge.
- [x] X3. Xavi batches 1+2 merged (AVX2 take, BufferSweep, strides, DynamicBits, VP coalesce, null templates, Batch caches). FOLLOW-UP: wire HostHeap::release_many at its 3 call sites (descriptor.rs + 2 in draw.rs) — the packed scan is in, the 12k-locks->1 batched hold is not wired yet.
- [ ] X4. Vice-Tay tier A/B remaining: 1f69d67 (ticket allocations, shadow table lock), 369f940 (due texture slots one traversal), 3e3fd57 (head blend-shape queued before first dispatch). DONE: 4f2f58f + 3c83a33 (vtports, translator bump 0x4c00_0003 — one full re-translation next run).
- [x] X5. L1 merged (VICTORY_MAPPED_BATCH default on: fence wait once per submission; ~28,600 waits/run -> per-submission barriers; textures/pool blocks keep inline waits).
- Born upstream pull (139 commits since 542d441, the living line since avatarmanz's repo was deleted 2026-11-27): merge agent next round. Hot items: WINDOWS_BAR_MB=4096 (A/B in run35 env), CARD_TOUCHED=1, own memcpy under Wine (30x), skip-clean-shards, fxceless 1506/1507 (one shared translator bump with vtports), UI_PLANE_720 (2x UI at 1080p). Skip: the 14 WC duplicates, the padding-mask duplicate subject, 29 in-range duplicate subjects (apply by subject, never as a range).
- [ ] S0 read probe (lazy-stage-a-spec.md): PAGE_NOACCESS sample of merged/WC blocks, count reads, unprotect — verifies WC card_owns ranges are never CPU-read (~2 ms/frame sampled; correctness, not speed). Lazy A/B/C killed by the numbers (waste 2-4 ms vs fault cost 7-40x).
- [ ] Sub-block THIRD STATE (subblock-precision.md): guard-answered blocks COMPARED not blindly copied (~22.7 MB of 40.9 MB blind copy, -3..-6 ms) + parts snapshot per flush (~1,000 journal read locks/frame) + 3 counters. shadow.rs/watch.rs — sequence after the born merge.
- [ ] Perf round-2 L1: chunked dirty-page reads in Shadow::take (shadow.rs:5005-5045, 0.7 us/page -> 64-256 KiB chunks, -6..-10 ms) + L2 guard-lock-off-VirtualProtect (-4..-7).
- SKIP (recorded): Xavi PORT_BUFFERS/INPLACE=2 (opposite memory model to our guards; their own community A/B ~1-3 ms), Vice-Tay Nvidia families (DLSS/frame-gen, NVIDIA memory profiles, heap-identity), paired-lane wave64 (their own #378 shows 32-lane regressions), 83ba8e2 (needs ASK_SPREAD we lack), their Tk launcher/DS4 items, Xavi headline 20.8 (their own 37-min README: 15.35 median declining — best case, not steady state).
- Vice-Tay's Linux change = the rbtree wineserver: WE ALREADY HAVE IT (nothing to pull).
- Banding lead (when we hit it): pipeline library x RTV-format mismatch, VICTORY_RTV_FORMAT_LOG=1 to check.

## Mirror sweep yield (pr-mirror-sweep.md, 305 PR heads; M1-M4+M7 merged 2026-11-28)

- [x] M1-M4, M7 merged: PAGEMAP_SCAN (VICTORY_LINUX_SCAN default on under Wine), translator v2 + SCALAR_SPLITS + RDNA2 oracle (translator 0x4c00_0006), rootstring (fallback-only), #334/#81/#410/#476 (VICTORY_PRESSURE_TRIM default on).
- [ ] M5. #205 host RAM footprint (VM decommit + ram_trim.rs + trims; heavy rebase, land after #72; measure RSS on a matched run).
- [ ] M6. #72 opt-in 90/85% LRU VRAM GC + upload pool + retry-on-evict (off by default).
- [ ] #405's dropped one-line VICTORY_SCALAR_SPLITS entry in victory-gpu/src/shader_cache.rs (cache-key hygiene if the switch is toggled without a rebuild; not needed after the 0x4c00_0006 bump).
- [ ] #338 follow-up: the other built-in signatures still lift theirs from the blob (indirect.rs's other 9 ladders, tiles.rs, resource.rs, host/rtbench.rs, indirect/bench.rs, descriptor/host.rs) — convert if vkd3d E_FAILs ever show there.
- Regression (born merge, run36): guard-mutex serialization amplification; land_before_remap=0 fixed (launcher default). Guards-v3 (sharded default) is the structural fix, in flight.

## Perf levers from our own telemetry (perf-levers.md 2026-11-27; prologue ~75-100 ms/frame, GPU ~0-10 ms)

- [ ] P1. Relay fetch-ahead: fetch landing N while merging N-1; join pieces across
      64 KiB blocks (host.rs:5014 relay_card_back blocking SetEventOnCompletion;
      26.7 of 48.6 ms copy-back). ~12-16 ms/frame.
- [ ] P2. Guards sharding: one global guards mutex held across VirtualProtect
      (watch.rs:2387; 13.6 ms protections + 17 ms lock-waits/frame). Shard by the
      64 MiB region index; lock for set-lookups only; coalesce protections.
      ~6-10 ms/frame.
- [x] P3. PORT_HOME decouple (DONE 2026-11-27, wine_map::available() split):
      PORT_HOME=1 A/B in run20b. ~15 ms if it holds.
- [x] P4. Cheap switches: VICTORY_WIDE_MORE=1 + VICTORY_TAKE_FINE=1 (in runs 20a/b;
      no visible change at the 5s-line granularity — re-evaluate with same-scene A/B).
- [ ] P5. Lazy read-fault copy-back (structural): ~16.6 MB/frame fetched and never
      CPU-read = pure waste; fault-triggered fetch is the documented ceiling-remover.
- [ ] From PR #440 thread: #446 "clear stale constant-buffer descriptors" (stabilises
      PORT_CONSTANTS on other cards); VICTORY_WC_NO_BACK=1 (Belobug#477, shader writes
      stay write-combined on-card; ~5 ms/frame on their submitting thread — our
      copy-back is 33-54 ms, so this is the next big switch to try after the A/Bs);
      VICTORY_PC_FSR=1 + FSR4.x acceptance (future sharpness option).

## Later digs

- [ ] RT/BVH tree format (the console's ray-tracing structures): document the layout
      by measurement (captures via the layer's own replay/poke + the BVH builder's
      fault-bounds knowledge from the merge) so the RT path (dark scenes, phone,
      ambient-RT) runs on standard DXR trees. Big, not started; the merge already
      carries avatarmanz's BVH-fault bounds groundwork.

## Diagnostics / quality of life

- [ ] LeoTux-old cherry-picks (cherry-pick-inventory.md): 44-row null-ref skip family
      (B, M), debug-register watchpoint + title-write ledger (C, M/M), read-path
      ledger (A, S), 3 small diagnostics (C, S each).
- [ ] DS4: udev rule installed; verify in a run (wine enumerates hidraw pads at start).
- [ ] Guard live validation: 0 skips so far (the race is rare); keep counting.
