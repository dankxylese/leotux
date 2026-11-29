# run76: all-view guard recovery

## Evidence and scope

run76 ended at `victory-image-b99f876b74d4a77f.dll+0x4e9b4e2` on a title write
to `0x8a1fffe8` that was still read-only. The work stayed in
`victory-7900xtx/crates/victory-gpu/src/watch.rs`. No game run was used as a
test oracle while the guard state was being changed.

The implemented rule is that a title write is resumed only after every view of
its physical page is writable. Copy/kernel opens keep valid partial progress;
the title VEH path fails closed on an incomplete open.

## What landed

- `open_fault` reports an incomplete group before any writable fast path can
  resume the store, and counts only blocks in the caller's requested range.
- `open_every_view` checks every region of aliases it does not hold, including
  mixed-protection 64 KiB blocks.
- Whole-block/run give-backs require one covering region. Mixed-owner and
  physically holed blocks are walked region by region; holes and foreign
  protections are left unchanged.
- Record-only recovery revalidates base-view ownership before using the
  whole-block path. Ordinary negative desynced/title-read-only controls remain
  fail-closed.
- Partial cuts give back through the old full-view census before atomically
  installing the surviving views. Exactly the refused blocks get their
  `desynced` records back; successful cuts leave no stale record.
- A refresh that re-guards between opening and resume is retried as an owned
  block instead of being declined.
- `came_back_with_record` handles refusals during mapping changes. It admits
  the store only through a complete `open_every_view`, never through
  `writable(at)` alone.
- Deterministic cross-shard fixtures use reserved shard regions and
  placeholders, not probabilistic adjacent mappings.

Final code commits on the branch were `3bbcb5e2` and `333d2d18`; master merge
is `d0561ee0`.

## Verification

Branch and merged-master gate, run serially:

```
CARGO_BUILD_JOBS=2 nice -n 19 cargo test --profile diag -p victory-gpu --lib \
  --target x86_64-pc-windows-msvc -- --test-threads=1
```

Merged-master result: **511 passed, 0 failed, 41 ignored** (552 discovered).
This includes the positive two-refusal mapping-change recovery and the negative
permanent-alias-refusal case proving that a mapping change cannot resume a
half-open page.

Release build on merged master:

```
CARGO_BUILD_JOBS=2 nice -n 19 cargo build --release -p victory \
  --target x86_64-pc-windows-msvc
```

Result: success. Existing warnings in unrelated shader/descriptor/draw code
remain unchanged.

Two fresh-context reviews ran sequentially after the final fixes. The first
found the `writable(at)` admission in record-aware recovery and the record-only
ownership gap; both were fixed and pinned by tests. The second
(`deleg_bf4d71c3`) passed with no logic errors.

## Pending

No runtime validation has yet been attempted on this final merged binary. The
next game launch needs its own explicit greenlight. Compare the guard/ask and
changing-protection telemetry as well as the run76 crash signature: the new
region queries are correctness proof on the give-back path, not a claimed
performance win.
