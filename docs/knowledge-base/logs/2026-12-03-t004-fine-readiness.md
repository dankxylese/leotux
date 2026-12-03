# T004 — fine-grained readiness for the refresh-ahead wait: tests-ready (mutation gate)

State: **`tests-ready`** — `production-ready` at `2ea9f51d`, returned here by the
central mutation gate: the catch-unwind mutation was not killed, the test that
should pin it has been corrected (see the last three sections), and the GREEN,
the mutation, its control and the full serial gate are the orchestrator's to
measure again. History: tests RED-proven centrally at `1fa401fa`, production
implemented at `2ea9f51d`; no stage of this lane ran a build, a Wine test or the
game (owner's hold).

Lane: branch `leotux-t004-fine-readiness`, worktree
`/home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/t004-fine-readiness`,
base master `6d79d010b7d4db2333c6aaa7a244f2ed3c258bf0`. Running findings (design
drift, anchors, open questions) are kept outside Git at
`/home/manse/A.Projects/GTA6-Emulation/run-dirs/fleet/t004-findings.md`.

## What was done

1. **T003 re-verified against master, not against its own line numbers.**
   The design note was written at `0a921c6`; 152 commits have landed since. Its
   design maps onto current master unchanged, and only its line numbers moved:
   `host.rs` anchors are exact (`6389`, `6422`, `6534`, `6603`, `6611`, `6644`,
   `6693`, `6694`, `9025`, `9735`, `9754`, `9783`, `9832`, `10052`, `10166`),
   `host/beside.rs` is byte-for-byte the same file (`serve` 100, `Begun::end`
   178), `shadow.rs` drifted by +128 (`PREPARED`, `wide`, `wide_each`,
   `Drop`), +222 (`writing`), +248 (`update`), +1026 (`walk_stale`), +1033
   (`take_parts`), and `watch.rs` by +260 to +462 (`JOURNAL` 546, `writes`
   1826, `ask_once` 1567). The load-bearing facts were re-checked by content —
   memo-before-work in `refresh_ahead` (10074–10093), exact `Runs::add_exact`
   (9073), `flush_all`'s read guard ending before any update (10185–10213),
   `update`'s `busy` taken from the live `pending` (5109–5119),
   `stale_under_writes` reading the live set only (4767–4783), `writing`'s two
   `pending` pushes (4340, 4365) with its early return for a held range (4333),
   and `wide`'s decrement-after-`job()` panic hazard (2053–2060). Evidence and
   the full anchor table: the findings file.

2. **The seam, committed on its own (`833aeb99`).** `host/plan.rs` holds
   `Plan`/`Slot`/`PlanState`/`Resolved` — the types, fields and signatures
   T003 §11.1 names, a debug assertion that a plan holds one slot a copy (§7),
   and `todo!` bodies for the four operations that would change a copy (`run`,
   `resolve`, `resolve_all`, `void_and_join`). Nothing outside `#[cfg(test)]`
   makes a `Plan` or calls one, no submission reads `Batch.plan`, and the file
   is `#[allow(dead_code)]`. Two facts the design needs were added where they
   belong and are read by nothing in production: `Shadow.pending_epoch`
   (bumped under `pending`'s lock, **only when the declared set actually
   changes**) and a `cfg(test)` in-flight count of `Shadow::update`s of one copy
   (T003 §12's R3 measure, `shadow::overlap`). A `cfg(test)` gate module lets a
   test hold one run of one copy — T003 §12's "one artificially slow" copy and
   its panicking run.

   *Why a seam at all:* the six discriminating tests name `Plan`, `Slot`, the
   epoch, `resolve`/`resolve_all` and a per-run rendezvous. Without them the
   tests cannot be written; with a bed that re-implemented the mechanism they
   would prove nothing about production. This is the minimum that lets the
   tests be read, and it is behaviour-free by construction.

3. **Six regression tests, in the existing bed** (`mod refresh_tests`,
   `host.rs:12197`), never a second bed (T003 §12). Commit: this one.

## Tests, commands, predicted RED

Run under the lane's usual Windows target, from `victory-7900xtx/`:

```
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact <name>
```

| test (`host::refresh_tests::…`) | predicted failure today |
| --- | --- |
| `independent_copies_of_one_plan_do_not_wait_for_each_other` | `Plan::run` panics `todo!` ("T004 production: run the plan's slots over wide_each…"); the plan thread ends, and the assertion is *"the plan never reached the gate: does `Plan::run` consult `gate::at` before each run, and did it end first?"* |
| `a_use_joins_the_whole_slot_of_its_copy` | same `todo!` panic; *"the plan never reached its second run's gate"* |
| `a_departure_refuses_the_claim_and_a_plain_update_repairs_the_bytes` | `Plan::run` panics `todo!` at the plan's first run; the epoch facts before it already hold (`pending_epoch` moved, `stale_under_writes` false), so once `run` exists the assertion that must fail next is `plan.resolve(..) == Refused` — *"a claim survived a departure from the copy's declared set"* |
| `a_flush_resolves_planned_copies_before_it_reads_the_journal` | the flush returns (it resolves nothing today) and then fails *"the flush left the plan's copies unresolved"*. This is the intended RED shape: an implementation that resolved *inside* `flush_all`'s journal read guard would instead never return, and the deadline message names it. |
| `a_panicking_run_fails_its_slot_and_wakes_the_waiters` | `Plan::run` panics before the gate; the waiter's `resolve` panics too, so the message is *"the waiter was not woken by the failed plan: Disconnected"* |
| `resolve_all_joins_every_copy_no_point_of_use_reached` | `Plan::run` panics `todo!` at once; once `run` exists, `resolve_all` panics `todo!` — *"T004 production: join the slots no point of use reached, and count them…"* |

No test is expected GREEN. Each fails with its own name and message; none can
hang: the two gate tests stop waiting the moment the plan thread ends, and
every other wait has a deadline whose message names the wrong-order failure it
would catch.

## Controls that must stay GREEN (unchanged by this lane)

Same command shape, `--exact` each:

- `host::refresh_tests::refreshed_ranges_hold_title_memory` — the bed's own
  random title/shader/copy interleaving.
- `host::refresh_tests::landings_title_writes_and_light_refreshes_at_once` —
  landings, merges, sends and light refreshes at once; the `cfg(test)` overlap
  count must stay at 1 through it.
- `host::refresh_tests::the_runs_of_one_copy_are_one_job_of_the_flush` —
  run27's freeze on a copy's second run.
- `host::refresh_tests::a_flush_hands_one_job_a_copy`
- `host::refresh_tests::unchanged_ranges_are_known` — the notes' "nothing new".
- `host::beside::tests::work_begun_is_done_at_its_end_whoever_did_it`,
  `host::beside::tests::a_panic_of_the_work_comes_out_at_its_end` — the kept
  thread's contract that the plan worker will not use.
- `host::batch::title_writes_make_textures_due_again`,
  `host::batch::a_texture_is_checked_once_per_submission` — `Batch::default()`
  with the new field.
- Whole suite: `cargo test --profile diag -p victory-gpu --lib --locked
  --target x86_64-pc-windows-msvc -- --test-threads=1`.

The only production-path edits in these two commits are additive and read by
nothing: `Runs` becomes `pub(crate)` (the seam's signature names it), `Batch`
gains `plan` (default `None`), `Shadow` gains `pending_epoch` (two increments
under locks already held) and the `cfg(test)` overlap count.

## Design findings for the production stage

1. **The epoch must move only when the declared set changes.** `writing`
   returns early for a range already declared (4332–4335) and the title
   declares the same ranges thousands of times a frame; an epoch bumped per
   declaration would refuse nearly every claim and the design would collapse
   into the plain path. `copy_back_done` bumps only when a range actually left
   (with the relay, another submission may still hold it). The seam's
   `Shadow::pending_epoch` already does exactly this; the production stage must
   not "improve" it into an unconditional bump.
2. **`Plan::run` must consult `gate::at` before each run** (test builds only).
   The gate tests check for it explicitly and fail with a message that names
   the omission rather than hanging.
3. **The journal order is already right in `flush_all`/`flush_one`** — the
   read guard is a block that ends before any `update`. The production change
   must put the resolution *before* that block, never inside it, and
   `last_ahead` must stay off the plan path (§11.3).
4. **A failed slot is `Refused`, not `Claimed`**, and the net counts it as
   joined: R6's "everything else is a refusal or a completion".
5. **`resolve_all` must not re-join a resolved slot** (the test asserts the
   second call returns 0), which is what lets its count be the diagnostic §11.5
   asks for.

## Proposed minimal production file set (next stage)

| file | what the production stage adds |
| --- | --- |
| `crates/victory-gpu/src/host/plan.rs` | `Plan::run` (slots over `wide_each`, per-run `catch_unwind`, watermark store, wake), `resolve` (whole-slot join, epoch gate), `resolve_all`, `void_and_join`; the `cfg(test)` gate call |
| `crates/victory-gpu/src/host.rs` | `Batch::refresh_ahead_plan` (planning half of `refresh_ahead`), `Batch::resolve`/`resolve_all`, resolution in `flush_one`/`flush` before the journal read guard, `submit` wiring at 6603–6669 (delete the `6641–6658` barrier, `again` after void+join), `BESIDE[8]` split and the §11.5 counters |
| `crates/victory-gpu/src/host/beside.rs` | the `victory-plan` kept worker, `spawn_plan`, queue depth 1 and the backpressure assert (a popped plan still counts as outstanding) |
| `crates/victory-gpu/src/shadow.rs` | none expected: the epoch and the `cfg(test)` overlap count are already here |

`watch.rs`, `list/*`, `queue/*`, `descriptor/*` need no change.

## Pending for the orchestrator

- Measure the intentional RED under Wine with the commands above and report the
  six names and messages; then resume this lane for production.
- No runtime candidate, no launch, no kernel/guard work: all of that is out of
  scope (T017's).
- The shared `docs/knowledge-base/TODO.md` was not edited.

## Production (same lane, second stage)

Implemented in `host/plan.rs`, `host.rs` and `host/beside.rs` only;
`shadow.rs`, `watch.rs`, `list/*`, `queue/*` and `descriptor/*` are untouched
(the epoch and the `cfg(test)` overlap count landed with the tests). Built and
run: **nothing** (owner's hold). Verified by review and by a parse check
(`rustfmt --emit stdout`, which does not build):

- `Plan::run` — `Running`, one `wide_each` number a slot, each slot's runs in
  order, per-run `catch_unwind` around the gate call and `Batch::update`, a
  release store of `done` and a wake of every waiter after each run; the
  `PREPARING` thread-time corrected to wall time as `refresh_ahead` does; then
  `Done`, or `Failed` (which stops the other slots' later runs).
- `Plan::resolve` — the **whole** slot is joined first (a `Queued` plan is run
  where it is joined, §9), then `pending_epoch` decides `Claimed`/`Refused`; the
  answer is recorded once, so a second use cannot re-join or re-decide.
- `Plan::resolve_all` — joins and counts the slots no point of use reached.
- `Plan::void_and_join` — `Voided` only when nothing of any slot is in the air;
  a failed plan stays `Failed`.
- `Batch::refresh_ahead_plan` — the planning half of `refresh_ahead`
  (`written_spans` + `by_copy`), touching no copy and writing no memo.
- `Batch::resolve` — at every point of use: resolve, drop the runs a claim
  covers (`Runs::drop_claimed`, `Runs::holds`), and **fail loudly** on a failed
  plan (a copy whose notes may have been raised for bytes it did not take cannot
  be repaired by a plain update — §5 fact 2).
- `Batch::resolve_planned` — before `flush_all` takes the journal's read guard,
  never inside it (§10 R1's journal row).
- `Batch::resolve_all` + `Host::submit`'s net — joins what the walk did not
  reach; `debug_assert_eq!(netted, 0)`.
- `Batch::title_written` — voids and joins the plan (R4), after the flush, before
  the caller's write.
- `Batch::add` — `last_ahead` is not consulted while a plan is live (§11.3).
- `Host::submit` — the plan branch replaces `beside::begin(ahead_of_steps)` on
  the `ahead_of_writes() && !refresh_front()` path; the `6641–6658` barrier
  (`refreshing.end()`) is gone from that path (the `Begun` path keeps it
  unchanged for `refresh_front`); `again` voids and joins before it redoes the
  spread; the inline pass runs only with no live plan and never for a
  nothing-due plan.
- `host/beside.rs` — the `victory-plan` kept worker (`serve_plan`, its own queue
  and condvar, its own fast-core pin), `spawn_plan` running inline when the
  thread could not be made (§9), and backpressure by the **state** of the
  previous plan (a `Weak`, so no copy is kept alive): queued or running → a
  `debug_assert` and `fail` in release.
- `§11.5` counters, in `BESIDE`'s new tail (indices 11–19, read by the frame
  line's "the plan ahead of the steps" clause): copies planned, claimed,
  refused, failed; joined at a use and by the net; waits and their nanoseconds;
  runs still to do at a first join. Occupancy is `BESIDE[3]`/`[4]`, so
  `BESIDE[8]` on this path is the **snapshot wait alone** — the split T003 §11.5
  asks for, without editing `watch.rs`.

### Design drift from T003, with the reason

1. **"the plan's panic resumes on the submitting thread"** (§9) is implemented
   as `fail(..)` at the point of use instead of a re-raised panic: the process
   ends through the runtime's own failure path (the same effect, with the
   device's removal reason attached), and the plan-level contract stays
   `Failed` + `Refused` for the copy, which is what the RED-proven `T5` asserts.
2. **Backpressure** (§11.1) asks for "no plan outstanding, including the one
   popped". A plain outstanding counter races the worker's tail — the submission
   can return from `resolve_all` while the worker is between its last run and its
   decrement — so the check is the previous plan's *state* through a `Weak`:
   `Queued`/`Running` fails, `Done`/`Failed`/`Voided` (or gone) passes. Same
   invariant, no false trip, and no copy kept alive by the check itself.
3. **`again` keeps the `done_with` trigger on the plan path too** (§11.2 step 6):
   a departure while the plan ran voids and joins before the inline redo. The
   epoch is what makes it safe; the redo keeps its old meaning and cost.
4. **A plan with nothing due** (`refresh_ahead_plan` → `None`) is still "the plan
   path taken": no inline pass (as with a `Begun` that did nothing), tracked by a
   `planned` flag rather than by `batch.plan.is_some()`.

### Gates the orchestrator runs (no GREEN is claimed here)

Focused, per test (Windows target, from `victory-7900xtx/`):

```
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact host::refresh_tests::independent_copies_of_one_plan_do_not_wait_for_each_other
… the other five `host::refresh_tests::` names of the RED table above
… the nine controls of the RED run (refreshed_ranges_hold_title_memory,
  landings_title_writes_and_light_refreshes_at_once,
  the_runs_of_one_copy_are_one_job_of_the_flush, a_flush_hands_one_job_a_copy,
  unchanged_ranges_are_known, host::beside::tests::*,
  host::batch::a_texture_is_checked_once_per_submission,
  host::batch::title_writes_make_textures_due_again)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1   # whole serial gate
```

Mutation / negative controls (each must be GREEN before, RED after):

- `Plan::resolve` returning `Claimed` without the epoch comparison → `a_departure_refuses_the_claim_and_a_plain_update_repairs_the_bytes` fails on "a claim survived a departure".
- `join` returning after the first run instead of the whole slot → `a_use_joins_the_whole_slot_of_its_copy` fails ("came back while the second was in the air").
- Removing `Batch::resolve_planned` from `flush()` → `a_flush_resolves_planned_copies_before_it_reads_the_journal` fails ("the flush left the plan's copies unresolved"); moving it inside `flush_all`'s read guard hangs the same test (deadline message).
- Removing the per-run `catch_unwind` → `a_panicking_run_fails_its_slot_and_wakes_the_waiters` hangs the plan thread and trips its 120 s deadline.
- Removing `resolve_all` → `resolve_all_joins_every_copy_no_point_of_use_reached` fails at the first count.
- `VICTORY_REFRESH_AHEAD=0` (and `VICTORY_REFRESH_FRONT=1`) → the plan path is not taken; all six still pass (they drive the plan directly), which is the control that the tests do not depend on the switch.

A diagnostics run with the plan path engaged should show, in the frame line: a
non-zero "copies planned", "claimed" near it, "refused" small (a declared range
left), "the net joined 0", and `BESIDE[8]` reduced to the snapshot wait.

### Pending for the orchestrator (production stage)

- Run the focused GREEN, the mutations and the full serial gate; report every
  name that moves. Investigate a `debug_assert` on
  "a plan outlived the walk" as a real gap in the plan/walk correspondence, not
  as noise.
- A failed plan now ends the process through `fail(..)`: if any run in the suite
  can make a slot panic outside its guard, that is a hang or an abort to triage,
  not a flaky test.
- Runtime keep/revert remains T017's, on the user's separate green light.
- The shared `docs/knowledge-base/TODO.md` was not edited.

## Central production gates at `2ea9f51d`

The first GREEN build found two worker-capture errors and one old-refresh borrow
error. The orchestrator replaced the raw-plan-pointer capture with an Arc and
moved plan void/settle after the old refresh join, committing and pushing
`2ea9f51d`. `cargo fmt --check` could not run because the pinned toolchain has
no rustfmt component; no component was installed. `git diff --check` passes.

Measured after those fixes:

- All six discriminating tests and all nine unchanged controls pass (15/15).
- Full prefixed serial: **568 passed, 3 failed, 43 ignored**, with exactly the
  established runner-exposure failures: descriptor host views beside the heap,
  descriptor fresh-table half views, and titlewrite sites in the source tree.
- Epoch removal, prefix-join and flush-resolution mutations each went RED with
  the intended assertion. The interrupted flush mutation was restored and its
  control passed again. Logs: `run-dirs/review-gates/t004/`.

Still pending: catch-unwind and resolve_all mutations, the switch control, and
an independent verdict. No runtime candidate, integration or FPS claim follows
from these deterministic results.

## Central gates at `2ea9f51d`, second pass — the catch-unwind test was not pinning its guard

Measured by the orchestrator at `2ea9f51d`; logs in `run-dirs/review-gates/t004/`:

- **Switch control 6/6** — all six discriminating tests pass with
  `VICTORY_REFRESH_AHEAD=0 VICTORY_REFRESH_FRONT=1` (the plan path not taken), so
  none of them depends on the switch.
- **`resolve_all` removed → killed.** `resolve_all_joins_every_copy_no_point_of_use_reached`
  went RED with `assertion left == right failed: the net did not count the copy
  no point of use reached`, `left: 0`, `right: 1` at `host.rs:13431`; restored,
  its control was GREEN again.
- **Per-run `catch_unwind` removed → NOT killed.** The mutation took away the
  `std::panic::catch_unwind` in `Plan::slot_runs` (`plan.rs:251`) together with
  its `if ran.is_err()` block, and
  `a_panicking_run_fails_its_slot_and_wakes_the_waiters` **stayed GREEN**
  (`1 passed`, `finished in 0.00s`).

Why it survived, from the code: the test built a plan of **one** slot.
`shadow::wide_each(n = 1, ..)` computes `threads = (wide_active() + 1).min(1) = 1`,
and `shadow::wide` runs fewer than two jobs **inline on its caller**
(`if jobs.len() < 2 { for job in jobs { job(); } return; }`). The panic therefore
unwound on the plan's own thread into `Plan::run`'s **outer** `catch_unwind`
(`plan.rs:219`), which publishes `Failed` and wakes every waiter by itself. The
per-run guard was never asked to do anything, so the RED table's row for this
test described a shape the test did not have.

## The test correction (tests and the `#[cfg(test)]` gate only)

`host.rs::refresh_tests::a_panicking_run_fails_its_slot_and_wakes_the_waiters`
now builds a plan of **two** slots — the panicking copy and a second copy with
its own ordinary run — so `wide_each(2, ..)` makes two jobs and `wide` takes the
pooled path (`jobs.len() >= 2`); a panic there never gives its number back to
`wide`'s outstanding count, and only the per-run guard stops the joiner from
waiting for ever.

**Why not the plain two-slot shape the brief sketched.** Two slots do reach
`wide`'s pooled path, but they do not make the panic a pool thread's: `wide`'s
caller is one of its workers (it drains its own queue right after the push, and
`VICTORY_WIDE_SPIN` is 0 by default, so the kept threads are still waking from
the condvar). Whichever slot the caller fetches, its panic unwinds into
`Plan::run`'s outer `catch_unwind` again — a coin flip that leaves the mutation
alive on the runs it wins, which is the same hole one slot wide. So the test
pins the thread instead of hoping for it:

1. Both runs are armed at the gate (`Hold::Panic`), so neither panics on its own.
2. The plan's thread says which `ThreadId` it is before it starts, and the test
   waits (`within`) until **both** gates are reached. Two jobs and two parked
   runs mean two distinct threads — a parked thread cannot fetch another slot —
   and one of them is the plan's.
3. `Held::reached_by()` says which run the plan's own thread holds. The other
   run is a kept thread's, and that is the one let go — panicking — first.
4. The waiter is spawned only now, so it joins a running plan (never one it
   would have to run itself, `join`'s `Queued` branch), and the deadline
   assertion is unchanged: `the waiter was not woken by the failed plan: …`,
   `Resolved::Refused`, `PlanState::Failed`.
5. The plan's own held run is let go only after the waiter has been answered, so
   the outer catch can never be the thing that publishes `Failed`: with the
   guard the waiter is woken by the panic the guard caught; without it nothing
   publishes at all.
   (If the plan's thread takes neither job — possible, since it drains a queue
   two workers may already have emptied — both runs are kept threads' and the
   first is the one that fails; the test is correct either way and does not
   depend on the race going one way.)

The only new wait is the bed's own `within` poll (50 ms, 600 tries) for the two
gates to be reached — the helper `independent_copies_of_one_plan_do_not_wait_for_each_other`
already uses, not a sleep standing in for a condition. Every wait on the property
itself keeps its 120 s deadline, and the assertions are the same three as
before.

**Measured on Linux, before committing it** (`wide`, `wide_each`, the workers'
queue and the gate copied verbatim from the two files into a standalone
simulation at `~/.hermes/cache/scratch/t004-wide-sim.rs`, outside Git — the
Windows binary itself is the orchestrator's to run):

- The sketch (2 slots, the failing slot armed, nothing else): of 60 runs the
  failing run landed on the plan's own thread **37** times and on a kept thread
  23 — the coin flip above, and 62% of mutation runs would have left the guard
  unexercised.
- This test's construct, 200 runs: the plan's thread held slot 0 160 times, slot
  1 25 times, neither 15 (`neither` is the fallback the test tolerates). The
  per-run guard caught **400** panics (two a run, as expected), the outer catch
  **0**, and the plan was `Failed` before the held run was let go every time.
- The same construct with the per-run guard removed, one run in its own
  process: after the kept thread's run panicked the plan stayed `Running`
  (state 1, never `Failed`/`Done`), the plan's thread never came back, and
  letting its own held run go afterwards did not free it — the joiner that a
  waiter would be is waiting for ever. That is exactly the RED the 120 s
  deadline turns into a failure.

Test-harness changes, both in `host/plan.rs`'s `#[cfg(test)] mod gate`, no
production line touched:

- `Hold::Panic` now **parks** at the gate and panics when `Held::release` lets it
  go — the enum's own doc already said "when the test lets it go"; a run that
  panicked at reach could not be steered. `Hold::Block` is unchanged.
- `Armed.by` / `Held::reached_by()`: which thread is standing at the gate.

Both are compiled only into test builds; `Plan::run`, `Plan::slot_runs` and every
other production line are byte-for-byte as at `2ea9f51d`. `cargo fmt --check`
still cannot be used as a gate here: `rustfmt 1.9.0` is installed for the pinned
toolchain but the tree is not rustfmt-clean (the same diffs appear in untouched
files at `2ea9f51d`), so the new code follows the surrounding style instead.

## Predicted RED of the corrected test under the same mutation

Remove the per-run `catch_unwind` and its `if ran.is_err()` block from
`Plan::slot_runs` (nothing else): the kept thread's `slot_runs` panics out of its
`wide` job, whose wrapper never reaches its `left` decrement; the plan's own run
is still held, so nothing publishes `Failed`, and the waiter's
`Plan::resolve` → `join` waits on `ended` for ever. The test's own 120 s deadline
trips and it fails with

```
thread 'test: a waiter of a failed plan' … panicked at crates/victory-gpu/src/host.rs:…:
the waiter was not woken by the failed plan: Timeout
```

preceded by the kept thread's own hook line,
`thread 'victory-wide-N' … panicked at crates/victory-gpu/src/host/plan.rs:…: a
run of the plan panicked at the test's gate`. The run takes about two minutes to
go RED — that is the deadline doing its job, not a deadlocked gate: nothing in
the test waits without one. With the guard present the same test is GREEN in
about a millisecond, because the waiter is answered by the panic the guard
caught on the kept thread.

## Commands for the orchestrator (Windows target, from `victory-7900xtx/`)

```
# 1. GREEN on the corrected test
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact host::refresh_tests::a_panicking_run_fails_its_slot_and_wakes_the_waiters
# 2. the same mutation as at 2ea9f51d (drop the per-run catch_unwind + if ran.is_err())
#    → expect the RED text above after ~120 s
# 3. restore → command 1 GREEN again (control)
# 4. the full prefixed serial gate
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1
```

Compile check run here (no execution of the Windows binary, no Wine, no game):
`CARGO_BUILD_JOBS=2 nice -n 19 cargo test --no-run --profile diag -p victory-gpu
--lib --locked --target x86_64-pc-windows-msvc` → `Finished diag profile in
1m 12s`, `victory-gpu (lib test) generated 6 warnings` (the same six as at
`2ea9f51d`), `Executable … target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-8c29ef6a6745f80e.exe`.

Lane state after this correction: **`tests-ready`** — the mutation gate returned
the lane here (`parallel-development.md`: a failed gate returns to the prior
state). Step 4's expected counts are unchanged from `2ea9f51d` (568 passed, 3
failed, 43 ignored, the three established runner-exposure failures); no
production change is proposed and none is needed.
