# T034: the off-lock refused give-back — regression tests (tests-only lane)

Lane state: **tests-ready** (test-first; production untouched, `tests-ready -> RED-proven`
is the orchestrator's gate).

Worktree `/home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/t034-guard-refusal`,
branch `leotux-t034-guard-refusal`, based on `master d8a6a266`. Runtime tree
`victory-7900xtx`. One vertical slice of the design in
`/home/manse/.hermes/cache/scratch/t034-guard-dig.md` §5 RED-B and
`docs/knowledge-base/logs/2026-12-02-t034-guard-diagnostic-design.md`.

## The defect this pins

`on_write`'s off-lock rescue (`watch.rs:7188-7203`) gives a block back that a
protection call claimed (`PROTECTED` set) and whose shard entry is gone. The bit
goes with the give-back attempt whether it came back or not (`writable_one`,
5540). On success the branch resumes. **On failure it falls through with no
record**: the fallback below (`7214`) needs `Guards::desynced` or `g.opened`
provenance that does not exist, so the store is declined at 7252-7258 and the
block is left read-only, unowned and unrecorded — the next store is declined the
same way with nothing to know it by. `title_memory_changed` recovers the same
bit-only state and *does* record a refusal (`open_every_view`); the rescue is the
one path that does not.

## What was added (tests only)

`victory-7900xtx/crates/victory-gpu/src/watch.rs`, in `mod tests`, after
`a_failed_give_back_declines_instead_of_faulting_again`:

- `a_refused_give_back_in_the_off_lock_branch_records_the_block` — the RED.
- `the_off_lock_branch_opening_a_block_leaves_no_record_behind` — the
  success-path negative control.

No production line changed; no existing assertion altered; no diagnostic added;
the foreign / title-owned read-only controls (`a_write_to_a_page_the_title_made_
inaccessible_is_still_declined`, `a_write_to_a_read_only_page_that_is_no_view_is_
still_declined`, `a_page_the_title_made_read_only_after_an_old_open_is_still_
declined`, `a_foreign_block_is_not_taken_even_after_the_window_opened_it`) are
untouched and are the orchestrator's to re-measure.

### The fixture, and the one step it cannot take

The bit is a **real plan's**: `one_view_one_shard(BLOCK)` + `Views::take` +
`guard(view, view + BLOCK)` claims the block and asks for its protection with the
shard's lock given back, so `PROTECTED` is set and the page is `PAGE_READONLY`.
The shard entry is then dropped the way production drops it before its own
give-back (`unguard_blocks` 5347-5348, `Held`'s end 4008-4009) — the state
`title_memory_changed` calls `bit_only` ("a refused regroup can drop the shard
entry before `unguard_blocks` gives the block back; `Held::drop` has a similar
interval", 6901-6902). Nothing else is put there by hand.

`window_left_read_only()` was **not** usable as the base, and this is the one
limitation of the slice: its refused give-back has already cleared the bit
(5540) and left a `desynced` record (its own assertions at 10081 and 10095, and
`a_failed_give_back_declines_instead_of_faulting_again` at 10137 shows that state
takes the fallback at 7226, not the rescue at 7194). Driving the rescue from that
fixture would mean putting the bit back and deleting the record — undoing the
fixture rather than using it. So the test completes the bit-only state with the
two entry removals production performs, and asserts the rescue's premises before
the store (`PROTECTED` set, no `protected`/`clean` entry, no `desynced` record,
`protection_of(at) == PAGE_READONLY`), so a setup that misses the branch fails
there and not in the invariant.

**Missing seam (for the fix's lane, not this one):** nothing in `seams::` or in
the production paths leaves a bit-only block *for a fault* deterministically — the
entry removal and the bit clear are adjacent under the shard's lock in every path
that produces one. A seam that leaves `PROTECTED` set with no shard entry and the
page read-only through a refused regroup/`Held` drop (the state, not the bit, put
there by a test) would make this slice production-driven end to end. It is not
needed for the assertion: the branch's contract is the same whichever way the
state is reached.

### How the test proves it reached the rescue

- With `PROTECTED` set, the fallback's own branch cannot run (`!PROTECTED.any`,
  7214) and no other give-back is asked for a block with no shard entry. So
  `!PROTECTED.all(block)` after the store proves a give-back was attempted at
  7194 — the rescue is the branch the store met.
- `DecliningProbe` (the last handler) counts the declines and opens the page
  itself, so a decline is reported instead of killing the process. Because of
  that, `writable(at)` cannot be the whole of the "taken" arm: the invariant is
  written `declined == 0 || recorded`, where `declined == 0` is only reachable
  through the rescue's `make_writable` returning true, and `writable(at)` is then
  asserted inside that arm.
- The control drives the same state with the give-back allowed: the store is
  taken (`declined == 0`), the page is writable, and no bit, entry or record is
  left — so the RED's failure is the refused give-back, not the setup.

## Predicted RED (to be measured by the orchestrator, serial)

`a_refused_give_back_in_the_off_lock_branch_records_the_block` **fails** on
today's `d8a6a266` at the invariant:

```
assert!(declined == 0 || recorded,
  "the rescue's give-back at {at:#x} was refused and the block was left with neither its write
   access nor a `desynced` record: the store was declined, and so is every store after it,
   with nothing to know it by");
```

with `declined == 1`, `PROTECTED` cleared, no shard entry and no `desynced`
record. It passes the premise assertions before the store (bit set, no entry, no
record, `PAGE_READONLY`), so it fails in the handler, not in setup.
`the_off_lock_branch_opening_a_block_leaves_no_record_behind` is predicted
**GREEN** today and must stay green after the fix.

## Commands

Build-check done in this lane (Linux, pinned toolchain, no test executed):

```
cd victory-7900xtx
TC=$HOME/.rustup/toolchains/1.98.1-x86_64-unknown-linux-gnu/bin
CARGO_BUILD_JOBS=2 nice -n 19 env RUSTC=$TC/rustc $TC/cargo check -p victory-gpu \
  --target x86_64-pc-windows-msvc --tests
# Finished `dev` profile, exit 0 (warnings all pre-existing)
```

(The system `cargo` is Arch's 1.99.1 and has no `x86_64-pc-windows-msvc` std —
`error[E0463]: can't find crate for core`. The pinned 1.98.1 binaries must be
used; there is no rustup shim on PATH.)

Focused, serial, Windows target (`--test-threads=1`, as the suite requires for
the process-global bits, the seams and the probe):

```
cd victory-7900xtx
cargo test --profile diag -p victory-gpu --lib --target x86_64-pc-windows-msvc -- \
  --test-threads=1 a_refused_give_back_in_the_off_lock_branch_records_the_block
cargo test --profile diag -p victory-gpu --lib --target x86_64-pc-windows-msvc -- \
  --test-threads=1 the_off_lock_branch_opening_a_block_leaves_no_record_behind
```

Controls to re-measure with the same flags (unchanged by this lane):

```
a_failed_give_back_declines_instead_of_faulting_again
a_write_to_a_view_page_the_window_left_read_only_is_taken
a_give_back_refused_during_a_mapping_change_is_recovered
a_write_to_a_page_the_title_made_inaccessible_is_still_declined
a_write_to_a_read_only_page_that_is_no_view_is_still_declined
a_page_the_title_made_read_only_after_an_old_open_is_still_declined
a_foreign_block_is_not_taken_even_after_the_window_opened_it
```

Both new tests skip loudly (`eprintln!` and return) if run with
`VICTORY_PROTECT_OFFLOCK=0`, the switch that makes the rescue unreachable; the
run of record uses the default.

## What the fix must satisfy (unchanged from the design log)

A refused give-back at 7194 must leave `Guards::desynced` for the block (the
branch's missing `else`), so the store after it is the handler's again; the
success arm must keep leaving no record; every negative control above must stay
green; the fallback's gates must not be widened. No runtime candidate or launch
is implied by this lane.
