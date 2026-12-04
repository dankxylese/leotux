# GUARD_BATCH — a bounded guard batch (`VICTORY_GUARD_BATCH`), tests only

State: **tests-ready**. Branch `leotux-guard-batch`, worktree `worktrees/guard-batch`,
first commit off `master` 8a694ca0. No production code: this round names the API and pins
it; the orchestrator compiles and runs.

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

## Predicted RED — and it is a build, not an assertion

No test binary exists at this head: the names below do not, so the crate fails to compile
and **no assertion is evaluated**. That is the expected shape of a tests-only commit
(`leotux-test-gates`); classify the errors: every one must be `cannot find …`, and a type
error inside a test would be a test defect instead.

| test | first unresolved name (site in this commit) |
| --- | --- |
| `batch_watches_exactly_the_pages_its_ranges_cover` | `watch::seams::arm_guard_batch` |
| `batch_joins_only_across_a_gap_of_the_batch_max` | `watch::BATCH_GAP_MAX` (then `batched`, `Batch::spans/.watched`) |
| `batch_fault_on_a_covered_block_is_foreign` | `watch::seams::arm_guard_batch`, then `Guards::covered`, `covered_fault` |
| `batch_above_the_cap_falls_back_to_the_ranges` | `watch::seams::arm_batch_cap` |
| `batch_off_makes_the_calls_it_makes_today` | `watch::seams::arm_guard_batch` |
| `batch_of_nothing_protects_nothing` | `watch::seams::arm_guard_batch` |
| (helper, all four view tests) | `Guards::covered` in `forget_guard_state` (this commit adds the clear) |

## Single-line mutations, one per behavioural test (to kill after GREEN)

1. (a) in the merge's match arm, drop the join guard (`if *end <= from && to - *start <= BATCH_GAP_MAX && …`
   → `if false`): the on-arm makes two calls; `assert_eq!(on, &vec![(0, 17)])` red.
2. (a2) `next.0.saturating_sub(prev.1) <= gap` → `< gap`: the 16-block gap stops joining and
   `assert!(batched(&ranges, 16, 64).is_some())` red.
3. (b) in `covered_fault`, give back the whole span instead of the block (`make_writable(&[from, to])`
   over the span): `assert_eq!(protection_of(range * BLOCK), PAGE_READONLY)` red — the
   coverage invariant, and the reason the block-alone give-back is not an optimisation.
   The other half of (b) is killed in `apply_runs`' note: clean every block of the span
   (`clean.insert` outside the `watched` test) → `!g.clean.contains(&block)` red, and with
   it every block of a page shown at another view is taken for a copy's without a cover.
4. (c) in the allowance test, ignore the cap (`spent + spans.len() <= cap` → `true`): the
   cap-of-1 arm makes two calls; `assert_eq!(one, ...)` red.
5. (d) `guard_batch()` → `true` (a default left on): the off arm makes one call; the count
   assertion red at 5 vs 1.
6. (e) `apply_runs`' empty-plan `return` removed *and* a one-block span protected: the
   take_calls assertion red.

## Production commits planned (next round, once the RED is relayed)

1. `guard-batch: the switch, the merge and the allowance` — `guard_batch()`,
   `BATCH_CALLS_MAX`, `BATCH_GAP_MAX`, `Batch`, `batched`, `BATCHED_SPENT` + lazy frame
   spend, and the selection in `apply_runs` (the batch when on and the plan fits, today's
   selection otherwise). Tests (a), (a2), (c), (d), (e) green.
2. `guard-batch: the covered blocks` — `Guards::covered`, the note in `apply_runs` (span
   blocks outside the ranges), the exclusion from `passed_over`/`theirs` so no asking takes
   a covered block for watched, and the clear in `forget_guard_state`. Test (a) stays green.
3. `guard-batch: a covered block's fault is foreign` — `covered_fault` and its branch in
   `on_write` ahead of `titlewrite::store` (`watch.rs:7863`), plus the trace count for the
   measurement arm. Test (b) green.
4. `docs: guard-batch lane log and the measurement's reading` — this log, and the arm's
   pre-registered reading (protects, fault-opens, `covered_fault` taken).

Lane rules kept: no cargo, no rustc, no tests, no game, no units; TODO/strategy/closed-paths
untouched.

## The focused command (orchestrator)

```sh
cd /home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/guard-batch/victory-7900xtx
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc \
  -- --test-threads=1 batch_
```

`batch_` is a substring filter over the six names above; the expected shape once GREEN is
`6 passed; 0 failed`. `--exact` takes the full paths, `watch::tests::batch_…`.
