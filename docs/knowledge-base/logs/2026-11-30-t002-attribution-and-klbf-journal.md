# T002 attribution and klbf journal recovery

## T002: GPU-time attribution

The new `victory-attrib` crate plans and accounts timestamp probes around the real
command lists. `VICTORY_GPU_ATTRIB=1`, available only with `diagnostics`, reports
ms/frame for title lists, preludes (copies/uploads), card steps/fills, compares,
and other layer work. It preserves the real list order and ExecuteCommandLists
cuts, adds no queue waits, and does not claim an FPS result.

`VICTORY_CARD_SPANS` and `VICTORY_GPU_TIMING` are refused rather than mixed with
attribution. Submissions without usable marks, including CardSteps' all-in-one
list, remain unmeasured. Standalone copy queues, upload-ahead, fetch and present
are named as unmeasured but do not yet feed interval counters.

The 512-probe pool is held until results are read. A fence alone never releases
a slot: pending reads retain the token and do not touch the mapping; failed reads
leave slots permanently owned rather than permitting an early re-stamp. The
first independent review found and verified the fix for contained-span arithmetic
underflow. A second independent review covered D3D12 query creation, submission
ordering, sync/late targets, relay/settle reads, lock order and the off path. Both
passed the final code; review comments were then corrected without code changes.

Evidence: d14e00e6 is the reviewed branch tip, integrated with current master at
5b7a82ab. Pure planner/accounting: 30/30 plus clippy. Windows workspace
all-features check passed. Combined renderer suite: 578 passed, 1 failed, 41
ignored; the only failure was the pre-existing census guarded-page test. Earlier
T002-only runs also saw the known timeline-report failure. No game was launched
for this instrumentation ticket, so GPU engagement and any FPS effect remain
unmeasured by design. The switch and its limitations are documented in
`victory-7900xtx/docs/linux-wine.md`.

## T019: remapped/page-written journal overflow

klbf-lab exposed two bounded journals whose full condition silently discarded
ranges. The port keeps both `1 << 15` capacities and all join, retain and due
rules. A full remapped journal causes one next-round rescan of every placed
texture. A full page-written journal causes a one-shot rescan only when page
writes are actually enabled (`page_writes` bit 2). The two flags are independent;
no capacity increase or stale-result renaming was accepted.

Evidence: bc77c0ab plus the inherited test-debt repair 1440b7b8. Focused
descriptor tests: 46/46. Combined full renderer gate: 578/1/41 as above.
Independent review passed. b76a4fe8 separately restored four inherited
`readable()` test calls that already failed on master before the port.

## Other klbf-lab dispositions

The dedicated scout and three source verifiers examined klbf-lab at b05f94f8:

- The writer-preferring byte-range mapping lock is not ported. Its remap/remap
  ordering can strand later writers behind a completed earlier writer, and the
  current run84 control has zero remaining guarded-CBV waits. Reconsider only
  after T003/T004 identifies a measured path and supplies a writer serializer.
- T020 carries only the safe GLC coherence and store-proven UAV inference pieces.
  Blanket glc-only promotion, images/Smem/root descriptors, and used-kind
  coalescing are excluded pending translator/GPU evidence.
- The AOT title-shader-pack prebuild is deferred as a structural experiment, not
  a demonstrated small win.

Scout/verifier reports remain outside Git under `leonida-work/`; the complete
candidate clone is `leonida-work/klbf-lab`.

## Next

T003 is next: map one measured refresh path's producer/buffer/submission wait
edges and name its smallest safe readiness unit. It is a design-only ticket with
no production behavior change and no game launch.
