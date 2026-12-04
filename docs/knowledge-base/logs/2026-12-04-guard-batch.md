# GUARD_BATCH — a bounded guard batch (`VICTORY_GUARD_BATCH`)

State: **production-ready**. Branch `leotux-guard-batch`, worktree `worktrees/guard-batch`.

**Measured RED at the tests-only head** (`run-dirs/review-gates/guard-batch/red-62416a2e.log`):
30 unresolved-symbol errors and nothing else. Five of them (`Views`,
`one_view_one_shard`, `PAGE_READONLY`, `seams`) were a placement defect of that head, not
missing names: the block sat before the file's last brace, which closed
`whole_span_verifier_tests`, and those are `mod tests`' items. Moved inside `mod tests` in
`fdf99b34`; the names that really are new are `BATCH_GAP_MAX`, `BATCH_CALLS_MAX`, `batched`,
`Batch`, `Guards::covered`, `covered_fault`, `seams::arm_guard_batch`, `seams::arm_batch_cap`.

## Why

The frame's prepare is ~67 ms and ~32 ms of it is guard work: **445 `VirtualProtect` calls
over 827 blocks** (1.86 blocks a call) and **318 fault-opens**, per frame
(`docs/kernel-watch-probe.md:3-5`). Under Wine a protect is ~11x its native price and a
fault-open ~18x (`run-dirs/fleet/bogdy-architecture.md`, L:pr440 linux-wine.md:805-813).
The comparable layer's `VICTORY_GUARD_BATCH` measured 156 → 60 guards a frame. Ours is
absent (grep-verified in the scout). Its contract is the one thing we can change without
touching what is watched: **the same bytes stay watched; only the number of protect calls
changes.**

## What is batched

`apply_runs` (`watch.rs:5521`) is the one place an asking's runs become protect calls. It
already receives the plan — `runs: &[(usize, usize)]`, block spans in address order — and
today turns it into calls through `VICTORY_PROTECT_COALESCE`'s selection (`watch.rs:5620`),
which may join two pieces only across blocks that are read-only by our hand already
(`passed_over`, `watch.rs:5452`) and only up to 8 blocks a span (`MERGE_SPAN_MAX`,
`watch.rs:5480`). That cap is why 445 calls survive: at 1.86 blocks a call there is nothing
left for it to join.

The batch is the same selection with a different policy and a frame budget:

```rust
/// The most protect calls a frame's batched askings may make, all together.
const BATCH_CALLS_MAX: usize = 64;
/// The most blocks a batch's span may cover beyond the ranges it joins: 1 MiB.
const BATCH_GAP_MAX: usize = 16;

pub(crate) struct Batch { pub spans: Vec<(usize, usize)>, pub watched: Vec<(usize, usize)> }

/// `None`: more spans than the allowance, so the asking protects as it does today.
fn batched(ranges: &[(usize, usize)], gap: usize, cap: usize) -> Option<Batch>;
fn guard_batch() -> bool;              // crate::switch::on("VICTORY_GUARD_BATCH")
fn covered_fault(block: usize) -> bool; // the handler's branch, see below
```

- Merge: consecutive ranges join when `next.from - prev.to <= gap`; `spans` is the result,
  `watched` is `ranges` unchanged. So **every range is inside a span** (no under-coverage,
  by construction) and the spans are the only thing the call count is made of.
- Allowance: `spans.len()` is charged against what is left of `BATCH_CALLS_MAX` for the
  frame (spent lazily against `crate::frame::current()`, so no reset hook is needed). Over
  it, `batched` answers `None` and the asking takes today's path — coalesced pieces, or one
  call a run with coalescing off. **The batch can never make a frame's calls more than
  today's.**
- Over-coverage: a span reaches at most `BATCH_GAP_MAX` blocks past a range into blocks no
  range of the plan covers. A block of the span that is no range's **and that no copy has
  taken** (`!clean`) is recorded in a new per-shard set, `Guards::covered` (beside
  `foreign`/`desynced`, `watch.rs:3964`): the span made it read-only, so the `PROTECTED` bit
  stands over it (`watch.rs:5653`), but nothing of it is a copy's — it is the `covers` class
  `guard` already keeps apart (`watch.rs:5100-5110`), and the span's note must **not** clean
  it (only `cover_here`/`seen_elsewhere` may, once every view of the page is read-only). A
  span block that is clean is left exactly as it was: it is some copy's, and the span only
  saved a call over it.
- A fault on a covered block: `covered_fault` gives the write access back **for that block
  alone** (`make_writable(&[block])`, `watch.rs:6198`), notes nothing, and clears the bit
  and the record. The span's ranges keep their bits, their protection and their `clean`
  note: no byte watched before the fault is lost. Giving the whole span back would be the
  cheaper call and is exactly what must not happen — it leaves watched blocks writable with
  nothing of ours over them, the one state `on_write` declines (`watch.rs:7888`).

## Default and bounds, with the reason

**Default: off** (`VICTORY_GUARD_BATCH` set and not `0` turns it on — `crate::switch::on`,
`switch.rs:14`, not `toggled!`). The first measurement arm runs with it off and the second
sets the one variable; a default-on switch makes the off arm a second thing to remember on
the launcher, and this changes the protection *plan*, the one thing in this file that can
silently lose a write. Off until two arms say otherwise.

**Cap 64 calls a frame.** 445 today, 60 upstream with theirs: 64 is the ceiling that fits
the measured shape with headroom, it is ~7x below today, and it is a *ceiling* — the
achieved count is whatever the frame's merge gives. Above what is left of it the frame
protects as today, so the worst case of the switch is today.

**Gap 16 blocks (1 MiB) a join.** Over-coverage trades protects for faults, and under Wine
a fault-open is ~18x a protect: a span may not reach far enough past a range to buy one
call with many faults. 16 blocks is a small piece of a view, bounded per join, and the
blocks it adds are given back on their first write (`covered_fault`) rather than charged.

**What the measurement must read, both arms, or the result is inconclusive:** the
protections line (`{:.0} protections with no shard's lock held`, `lock_waits`,
`watch.rs:649`) and the fault-open count — over-coverage shows up as protects down and
fault-opens up, and the trade is only a win if the protects fall by more than 18x the faults
that appear. Also whether `covered_fault` was taken at all (a trace line, next round).

## Tests (`watch::tests`, crate `victory-gpu`)

All five drive the real asking path (`guard` → `apply_runs` → `set_read_only`) on a mapped
4 MiB section view (`one_view_one_shard`, one piece, one shard) or the pure merge; none
needs a device. The switch and the allowance are armed per test through new `seams`
entries (`arm_guard_batch`, `arm_batch_cap`), the idiom `arm_open_one_view` already uses.

| test | what it pins |
| --- | --- |
| `batch_watches_exactly_the_pages_its_ranges_cover` | (a) two views, blocks 0 and 16 written: batch off → `[(0,1),(16,17)]`, on → `[(0,17)]`; the watch set (`protected ∧ clean`) is the same set both ways, and every range's page is inside a span |
| `batch_joins_only_across_a_gap_of_the_batch_max` | the merge's contract without a view: gap 16 joins, gap 23 does not, every range inside a span, `None` above the cap, bounds pinned at (16, 64) |
| `batch_fault_on_a_covered_block_is_foreign` | (b) a block `guard` puts in `covers` (read-only, `protected`, not clean) between two ranges: the span covers it and does not clean it; `covered_fault` answers true, gives it back alone, and **both ranges of the span are still read-only and clean**; the store then lands |
| `batch_above_the_cap_falls_back_to_the_ranges` | (c) the same plan with the allowance at 1 → today's four calls; at 2 → the batch's two spans; same watch set either way |
| `batch_off_makes_the_calls_it_makes_today` | (d) switch off, blocks 0/12/24/36/48 written: exactly 5 calls, each over its own block |
| `batch_of_nothing_protects_nothing` | (e) nothing written since the copy: no protect call with the switch on |

`batch_of_nothing_protects_nothing` is a regression pin, not a new behaviour: today's early
`return` in `apply_runs` already gives it, and its mutation (a span invented for an empty
plan, reaching `set_read_only`) is the only way to red it.

## Predicted RED at the tests-only head — a build, not an assertion

No test binary existed at `62416a2e`: the names below did not, so the crate failed to
compile and **no assertion was evaluated** (measured: `red-62416a2e.log`, 30
`cannot find …` errors, nothing else). Sites in that commit's `watch.rs`:

| test | first unresolved name (site) |
| --- | --- |
| `batch_watches_exactly_the_pages_its_ranges_cover` | `seams::arm_guard_batch` |
| `batch_joins_only_across_a_gap_of_the_batch_max` | `BATCH_GAP_MAX` (then `batched`, `Batch::spans/.watched`) |
| `batch_fault_on_a_covered_block_is_foreign` | `seams::arm_guard_batch`, `Guards::covered`, `covered_fault` |
| `batch_above_the_cap_falls_back_to_the_ranges` | `seams::arm_batch_cap` |
| `batch_off_makes_the_calls_it_makes_today` | `seams::arm_guard_batch` |
| `batch_of_nothing_protects_nothing` | `seams::arm_guard_batch` |

## Gate failure at 4ce74993, and the accessor decision

The head did not compile: seven `E0308`s, every one a guard-set accessor called with the
wrong argument form (`run-dirs/review-gates/guard-batch/green-4ce74993.log`). `Guards::covered`
was a `BTreeSet<usize>` — the shape of `foreign`/`desynced`, which take `&block` — while
`clean`/`protected`/`absent`/`held`/`aliased` are `Blocks`, a per-block bit, and take `block`
by value. I had written it both ways, in the field, in `theirs`, in `covered_fault` and in the
test.

**Decision: `covered` is a `Blocks`, not a `BTreeSet`.** It is a per-block bit like
`protected`'s — a span sets it over the blocks it covers — not a sparse set of exceptional
blocks like `foreign`/`desynced`. No existing set's signature changed. Every accessor the
batch uses (`contains`, `insert`, `remove`, `range`) is by value now, and `range` still yields
`usize` (the `.copied()` a `BTreeSet` needed went with it).

**The sweep.** Every `contains(` on a guard set in `watch.rs` was re-read after the fix, the
tests included: `clean`/`protected`/`absent`/`held`/`aliased`/`covered` by value,
`foreign`/`desynced` by reference, `protecting`/`opened`/`heat` by `contains_key`. A regex pass
over the whole file finds no by-reference `contains` on a `Blocks` set and no by-value
`contains` on `foreign`/`desynced`. The seven the compiler stopped at were not the limit:
three more `covered.contains(&block)` sites (`covered_fault`, the test's covered filter, the
test's post-fault assertion) and the two `.copied()` range reads sat behind them, and all are
fixed. Lesson for the next set: a new guard set is either a `Blocks` bit (by value) or a
`BTreeSet` of exceptions (by reference), and mixing the two shapes in one round is what cost
this gate.

## Mutations, one per behavioural test (after GREEN; each must kill exactly its test)

Line numbers are this head's `crates/victory-gpu/src/watch.rs` (tests at 15447-15740).
Apply one at a time, run `batch_`, revert.

| # | line | the one-line change | must kill |
| --- | --- | --- | --- |
| 1 | 5587 | in `batched`, `from - *end <= gap` → `false` (no join ever) | `batch_watches_exactly_the_pages_its_ranges_cover` (`on` becomes two calls) |
| 2 | 5587 | `<= gap` → `< gap` (a gap of exactly 16 stops joining) | `batch_joins_only_across_a_gap_of_the_batch_max` (`(0,18)` becomes `(0,1),(17,18)`) |
| 3 | 8071 | in `covered_fault`, `std::slice::from_ref(&block)` → the whole span (pass `from..to`) | `batch_fault_on_a_covered_block_is_foreign` (`protection_of(range)` no longer `PAGE_READONLY`) |
| 4 | 5964 | in the note, `g.covered.insert(block)` → also `g.clean.insert(block)` | `batch_fault_on_a_covered_block_is_foreign` (`!g.clean.contains(block)` false: the span made a non-range block a copy's) |
| 5 | 5542 | in `batch_allowed`, `spent + calls > cap` → `false` (the allowance ignored) | `batch_above_the_cap_falls_back_to_the_ranges` (cap-1 arm makes two calls) |
| 6 | 5496 | in `guard_batch`, `crate::switch::on("VICTORY_GUARD_BATCH")` → `true` (on by default) | `batch_off_makes_the_calls_it_makes_today` (5 calls become 1) |
| 7 | 5684 | `apply_runs`' `if runs.is_empty() && covers.is_empty() { return; }` → no early return, and a one-block span protected for it | `batch_of_nothing_protects_nothing` |
| 8 | 5819 | in the span's validation, `!g.protecting.contains_key(&block)` → `true` (a span may claim another asking's block) | none of the six: it is the one-claim-per-block invariant, which a single-threaded fixture cannot see. A review item, not a mutation. |

(Tests: `watch.rs:15508-15760`. Lines move whenever the file grows by one; they are this
head's.)

Mutations 3 and 4 are the two halves of (b): the give-back must be the block's, and the span
must not clean what is not a range's.

## Production (landed)

Steps 1-3 of the plan are **one commit**, not three: a head that has the covered record but
not its fault path (or the merge without the record) either regresses a cover of a page shown
at two views or leaves a record nothing reads, and every pushed head is meant to be one the
gate can build. What landed:

1. **Switch and merge.** `guard_batch()` (`crate::switch::on`, off unless set and not `0`),
   `BATCH_CALLS_MAX` 64, `BATCH_GAP_MAX` 16, `BATCH_BUDGET` (frame and spend in one atomic),
   `batch_cap()`, `batch_allowed()`, `Batch`, `batched()`. In `apply_runs`: the batch is
   taken when the switch is on, the plan is non-empty, the pieces join into no more spans
   than the allowance has left — and the whole plan is charged or none of it. Otherwise the
   selection above runs unchanged, which is today's path exactly.
2. **Covered blocks.** `Guards::covered`; the claim marks `PROTECTED` for a whole span but
   `g.protected` only for the ranges; the note cleans a range's block, leaves a span block
   that is another asking's (`protected`/`clean`) exactly as it is, records a span block that
   is nobody's and no copy's as `covered` (never cleaning it, superseding any `desynced`
   record), and gives back anything else. Excluded from `passed_over`, from the plan's
   `theirs`, and from `guard`'s runs; cleared where the guards forget a block (open, a
   mapping change, the suite's forget).
3. **The foreign fault.** `covered_fault()`: block-alone give-back, nothing noted, refusal
   recorded as `desynced`; the branch in `on_write` ahead of `titlewrite::store`, gated on
   the switch. `COVERED_FAULTS` counted for the arm.

One test changed with the production: (b)'s block was first built by hand out of the
`covers` state (read-only, `protected`, not clean) — a state this planner reaches only for a
block the title left resting, which no fixture can arm without `VICTORY_GUARD_REST`. The
block is now reached the way the frame reaches one: a title write inside the span's window
(`seams::arm_interleaved_write`), which is what leaves a span block that is nobody's and no
copy's. Same name, same three assertions (the record, the block-alone give-back, both ranges
still read-only), and it now pins the note's `covered` insertion as well as the handler's.
The mutation table below is the one to run.

## The counters the arm reads (both arms, or the result is inconclusive)

- **protections:** the existing line `{:.0} protections with no shard's lock held ({:.0}
  blocks, VICTORY_PROTECT_OFFLOCK)` — `OFF_LOCK[0]`/`OFF_LOCK[1]`, printed by
  `lock_waits(frames)` (`watch.rs:633`). With `VICTORY_PROTECT_OFFLOCK` on (the default) this
  is the frame's protect calls: 445 a frame today.
- **faults:** the new clause on the same line `{:.0} covered faults given back
  (VICTORY_GUARD_BATCH)` — `COVERED_FAULTS` (`watch.rs:671`). These are the faults the
  batch's over-coverage drew; the fault-opens the title's own writes take stay in the
  guards' line, unchanged.

Read them together: a frame whose covered faults exceed an eighteenth of the protects it
saved lost on the trade (a fault-open is 18x a protect under Wine). With the switch unset the
covered-fault count is zero by construction, which is the control.

## The focused command (orchestrator)

```sh
cd /home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/guard-batch/victory-7900xtx
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc \
  -- --test-threads=1 batch_
```

Expected: `6 passed; 0 failed` (the six names above; `batch_` also matches the four fixture
helpers' callers only by test name, so the count is the six tests).

The suite's other plan-shape tests (`a_view_guarded_again_is_protected_in_as_few_calls_as_its_runs`
and the coalescing ones) are **not** batch-aware: they assert today's calls and are correct
only with the switch unset, which is what the gate and the first arm run. Do not export
`VICTORY_GUARD_BATCH` around the full serial gate.

## Production commits (as landed)

1. `guard-batch: the switch, the merge and the frame allowance` — steps 1-3 above.
2. `docs: guard-batch lane log and the measurement's reading` — this file.

Lane rules kept: no cargo, no rustc, no tests, no game, no units; TODO/strategy/closed-paths
untouched.
