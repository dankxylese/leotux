# GUARD_BATCH cleanup — the verifier's four non-blocking items

State: **verifier-reviewed, PASS WITH NOTES (no substantive findings)** — the tests head
`792f6744` and the production head `c4b77088` were measured by the orchestrator (`batch_`:
17 passed, 0 failed, 1 ignored; full serial **636/2/43**, the two named pre-existing
failures), and the fresh-context verdict's four cosmetic items are folded in at the commit
after `c4b77088` — tests and docs only, no production change. Branch
`leotux-guard-batch-cleanup`, worktree `worktrees/guard-batch-cleanup`, based on master
`f58f2b65` (the merge `6477fe88` and the lane's head `7db851a4` are both in it).

The feature is `VICTORY_GUARD_BATCH`, default **off** (`crate::switch::on`,
`crates/victory-gpu/src/watch.rs:5491`). Nothing here changes the batch's policy, cap,
gap, span rule, covered-block handling, the decline decision or the default.

## The four items, and where each stands

| # | item | kind | standing |
| --- | --- | --- | --- |
| 1 | prime `guard_batch()`'s `OnceLock` in `install()` | production hygiene | **applied** (production commit) |
| 2 | build the `views` Vec only when the batch is on | production hygiene | **applied** (production commit) |
| 3 | `Gate::EveryViewRefused`'s doc describes the covered-block give-back refusal | docs | **applied** (tests/docs commit) |
| 4 | a block `held` alone: no span, both ranges keep their own calls | test | **applied** (tests/docs commit) |

Commits: `792f6744` the held-alone test, the gate doc and this log; then `4c4f9cc8`
`watch: guard-batch cleanup — the switch is primed and the views are not built when off`
(items 1-2); then `c4b77088`, the log's production-hash fix; then the commit after it — the
fresh-context verdict's four cosmetic items (the held-alone test's positive control and
`clean ∧ protected` premise, the gate doc's justification, and this log's numbers and
latch semantics), tests and docs only. Items 1 and 2 are production changes in `watch.rs`
and were kept out of the tests-only commit, as the handoff requires; they were committed
after the orchestrator measured the tests head GREEN.

### 1. Prime the switch in `install()` — unobservable, no test

`install()` is called by `guard` before any block is guarded (`watch.rs:5033`), and it already
reads the journal's range there for the same reason: the environment is an allocation and a
lock, and the write handler may hold any of ours. The `OnceLock` in `guard_batch()` makes
every read after the first one atomic load, but the **first** fault of a process can still be
the one that pays for the environment read — the merge review's finding, left half-fixed.
The handler is registered under `install()`'s `ONCE`, so this line runs on each asking and
costs what the journal's line above it costs: one atomic load once the cell is set.

Applied edit, in `install()` beside the journal's line:

```rust
pub(crate) fn install() {
    // (The watch journal's block, read here and not in the handler: a
    // faulting thread may hold any lock, and this reads the environment and
    // logs once.)
    let _ = watched_range();
    // (The batch's switch, read here and not on the first fault: the same
    // rule, and after this the handler's read is one atomic load
    // ([`guard_batch`]).)
    let _ = guard_batch();
```

Keeping the `cfg(test)` seam: `guard_batch()`'s seam branch returns before the `OnceLock`,
so a test that armed `arm_guard_batch` is unaffected, and a test run that calls `guard`
(and so `install`) with no seam armed initialises the cell from the environment — which is
the value the off-test pins. `batch_off_makes_the_calls_it_makes_today` keeps passing
unchanged: it asserts `guard_batch() == crate::switch::on("VICTORY_GUARD_BATCH")` and
`!guard_batch()`, and priming only moves *where* the same value is read.

**Unobservable, so no test.** The change adds one read of the environment at install time and
removes one from the first fault. It changes no protection, no call, no order, no decision:
the value the cell holds is the value `crate::switch::on` answers, and once latched it cannot
change within a process. The one semantic that does move: the latch point is the **first
`install()`** — which a remap or `safecopy::on` can reach during startup — not the first
asking, so a `SetEnvironmentVariable` of
`VICTORY_GUARD_BATCH` after that point is ignored where the old code would still have read
it. Nothing in the tree sets it at runtime (`set_var` appears only in `victory-shader`'s
oracle tests), so no behaviour changes. A black-box test cannot tell
"read at install" from "read at the first fault" — only the cost of the first fault differs,
which is not a behaviour a test can see. The evidence that nothing moved is the whole
`batch_` filter (17 passed, 1 ignored — the four pre-existing tests and the twelve of the
lane's included) and the full serial gate with the switch unset (**635/2/43** at this lane's
base `f58f2b65`, the two named pre-existing failures; **636/2/43** measured at the head,
the +1 being the new held-alone test).

### 2. Gate the `views` Vec on the switch — unobservable, no test

`apply_runs` built the survey's view runs into a `Vec` before the batch was consulted
(`watch.rs:5847-5854` before this commit), and the Vec is consumed by exactly one call: the
`span_callable` sweep inside the batch's `if`. With the switch off it was built and dropped
for nothing — an allocation and an iteration per asking, on the path the first measurement
arm runs. It is now built inside the batch's `if` (`watch.rs:5860`).

Applied edit, replacing the current `views` build and the one `if`:

```rust
        // (The batch, where it is on and the frame has the calls for its plan:
        // the pieces joined over the blocks between them whatever is there —
        // that is the cut in calls — and one call a span, the whole plan taken
        // from the frame's allowance or not at all ([`batched`],
        // [`batch_allowed`]). A plan above what is left of the allowance, or one
        // whose span cannot be one call, takes the path above, exactly, which is
        // today's.)
        if guard_batch() && !pieces.is_empty() {
            // (The runs the survey found to be committed view memory, in address
            // order: a batched span may only be made inside one of them, so that
            // no call of the batch's reaches over a hole, a placeholder with
            // nothing in it, another's memory, or a view's end
            // ([`span_callable`]). Only the batch reads it.)
            let mut views: Vec<(usize, usize)> = Vec::new();
            for said in &surveyed {
                views.extend_from_slice(&said.view);
            }
            if let Some(joined) = batched(&pieces, BATCH_GAP_MAX, batch_cap())
                && joined.spans.iter().all(|&(from, to)| span_callable(&views, &g, from, to))
                && batch_allowed(joined.spans.len())
            {
                spans.clone_from(&joined.spans);
                batch = Some(joined);
            }
        }
```

**Unobservable, so no test, and byte-for-byte the same sequence.** The conditions are
consulted in the same order (`guard_batch`, `!pieces.is_empty()`, `batched`,
`span_callable`, `batch_allowed`), and the Vec is built only after the switch has answered
true — so with the switch off: no allocation, no iteration, the same `spans`, the same
claims, the same `plan`, the same protect calls in the same order, the same note. Nothing
downstream of the `if` reads `views` (grep over the function: its only occurrence is the
`span_callable` call). A test could only observe the allocation, which is not behaviour; the
evidence is the `batch_` filter and the full serial gate as above, plus the batch's own
`on` arms (`batch_watches_exactly…`, `batch_above_the_cap…`) which exercise the restructured
path unchanged.

### 3. `Gate::EveryViewRefused`'s doc — done

The variant is now also the return site of the covered block's refused give-back
(`on_write`, `watch.rs:8258`), where there is no `open_every_view` and no open: the doc said
only "a give-back of the open was refused and `open_every_view` could not open every view of
the page", which is the older half. It now names both the open's give-back and the
covered block's one-block give-back (`covered_fault`'s `Cover::Refused`), and says what the
code does there: no other way is tried for that block — it is no copy's, and the paths below
would charge the write to one — so the store is declined rather than fallen through. It
does not claim the block has no other view (the handler never asks `open_every_view` for a
covered block). The name and the handler's decision are unchanged.

### 4. The `held`-alone test — done, and it is a **regression pin, no RED**

Two places, one rule:

- `watch::tests::batch_a_held_block_alone_is_no_span_and_both_ranges_keep_their_calls`
  (new): drives the real asking path on the 4 MiB view. The whole view is guarded once (every
  block a copy's, clean and read-only), one gap block is then noted `held` **alone** — not
  `absent`, not `foreign`, no claim, and still `clean ∧ protected` so that `held` is the one
  state refusing the span — blocks 0 and 16 are written, and the asking is made with the
  switch on (`assert!(guard_batch())` right after the seam is armed: an armed switch that
  never took is a failure by name, not a pass on the switch-off plan). The span `0..17` is
  refused, so the plan is two calls, each over its own range (`[(0,1),(16,17)]` by offset),
  both range blocks read-only and still `protected ∧ clean`, nothing recorded `covered`, and
  the held block untouched.
- `watch::tests::batch_a_span_never_reaches_over_a_hole_or_anothers_memory`: a `held` block
  with nothing absent beside it is added to the predicate sweep (`!span_callable`), between
  the claim case and the end, with the doc saying each refusal is shown with the state it
  names alone.

**No RED, and here is why.** `span_callable` already consults `g.held.contains(block)`
(`watch.rs:5605`), so the tests-only head compiles and passes: this is the refused-span rule
pinned, not a bug found. The state is a guard state and not a survey answer — the test sets
`g.held` directly on a block the whole-view guard left a copy's — because **no path today
clears `absent` while leaving `held`**: `survey` pushes a held block's run into `absent` as
well, and every site that removes `absent` also removes `held` (`title_memory_allocated`,
`guard`'s `came` walk with `held` filtered out of `unsure`, `covers`' regroup, the free and
change walks). That invariant is exactly why the clause is worth pinning: the rule does not
rest on it (the lane made `absent`/`held` explicit for this reason at `dcf47c18`), and the
test is what fails the day the clause is dropped or the invariant changes under it.

**The mutation that must kill it** (row 13, beside the lane log's rows 8-10 which are the
same function): in `span_callable`, drop `|| g.held.contains(block)` from the exclusion —
`watch.rs:5604-5611`. Both must fail: the new test (`batch_offsets` becomes `[(0,17)]`, one
span call, and `batch_covered` stays empty because the gap is a copy's — so the *calls*
assertion is the one that dies), and the hole test's new `"a span over a block that is only
held"` assertion (`span_callable` answers true).

## The focused command

```sh
cd /home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/guard-batch-cleanup/victory-7900xtx
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc \
  -- --test-threads=1 batch_
```

Expected at this head: **17 passed; 0 failed; 1 ignored** — the twelve of the merged lane
plus the new `batch_a_held_block_alone_is_no_span_and_both_ranges_keep_their_calls`, the four
pre-existing tests the substring also selects (`host::pending::notes_batch_into_the_highest_value`,
`indirect::tests::batch_tables`, `indirect::tests::warp_batch_charges_every_execution`,
`indirect::tests::warp_batch_clamps_as_the_clamp_of_one_does`), and the ignored
`indirect::tests::batch_costs`. Do not export `VICTORY_GUARD_BATCH` around the full gate.

## Why the switch-off path is observably identical — same calls, same order, same set

Both production edits are on the path the first measurement arm runs, and neither may move
anything it can see. The argument, by the three things a run can observe:

- **Same calls.** With `VICTORY_GUARD_BATCH` unset, `guard_batch()` answers false at the first
  condition of the batch's `if`, so `batched` is never called, no span replaces a piece, no
  allowance is spent (`batch_allowed` is behind the same `&&`), and `plan` is `spans`, which
  is the coalesced pieces exactly as before the batch existed. The `views` Vec (item 2) feeds
  only `span_callable`, which is inside the same `if`; unbuilt, it can change no call. Item 1
  changes *when* a `bool` is read, not its value: `OnceLock::get_or_init` answers the same
  `crate::switch::on("VICTORY_GUARD_BATCH")` whether primed by `install()` or by the first
  fault, and the switch is read once in either ordering.
- **Same order.** The order of the batch's conditions is unchanged
  (`guard_batch` → `!pieces.is_empty()` → `batched` → `span_callable` → `batch_allowed`);
  with the switch off the first answers false and the rest are not evaluated, before and
  after. The claims (`protecting`), the `protected`/`clean` notes, `covers` and the
  off-lock calls run in the code order untouched — the edited `if` sits between the
  coalescing selection above it and the claim loop below it, and neither moved.
- **Same set.** Nothing is added to or removed from any guard set: a `None` `batch` takes
  the `None` arm wherever the code reads it (the `protected` insert, the note's per-block
  classification), and the switch-off branch itself touches no set at all.

The two edits are therefore hygiene in the strict sense — one environment read moved to
install, one allocation skipped when the switch is off — and the evidence that they moved
nothing is the `batch_` filter and the full serial gate, run at this head by the
orchestrator.

## What is left

The orchestrator's rerun of the `batch_` filter (expected `17 passed; 0 failed; 1 ignored`,
unchanged: the held-alone test was amended, not added) and of the full serial gate with
`VICTORY_GUARD_BATCH` unset — **635/2/43** at this lane's base `f58f2b65` and **636/2/43** at
the head, the +1 the new test, the two named pre-existing failures not this lane's. No new
test and no new mutation row for items 1-2, which are unobservable by construction and whose
argument is above; the held-alone test's mutation (row 13, `span_callable`'s `held` clause) is
still to be run by the orchestrator — this lane is read-only and could not execute it.

Lane rules kept: no cargo, no rustc, no test binary, no Wine, no game, no units; TODO,
strategy and closed-paths untouched.
