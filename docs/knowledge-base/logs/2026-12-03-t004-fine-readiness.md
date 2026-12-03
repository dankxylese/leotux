# T004 — fine-grained readiness for the refresh-ahead wait: tests-ready (mutation gate)

State: **`tests-ready`** — `production-ready` at `2ea9f51d`, returned here twice by
measurement: the central mutation gate's catch-unwind mutation was not killed (the
test that should pin it was corrected), and the second-use test's assertion about
bytes was given up twice — first for its span (Finding 5, `f6a9517e`), then for a
reason that did not hold (Finding 6, `699e04a5` and `45faae8c`): the fixture had
never entered the copy's address space, so the flush short-circuited before it
judged a byte, and the reason recorded for dropping the assertion was about a
question the code never asked (Finding 7, `f9e6f2f9`). The assertion is back, and
every plan-bed run now names its copy (`f843cbb9`). The GREEN, the mutations, their
controls and the full serial gate are the orchestrator's to measure. History:
tests RED-proven centrally at `1fa401fa`, production implemented at `2ea9f51d`;
this lane has run no Windows test binary, no Wine and no game (owner's hold) —
compile checks only.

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

## Central gates at `48f544fc` — the mutation is killed, and two fixtures were not

Measured by the orchestrator on the Windows target (logs in
`run-dirs/review-gates/t004/`):

- **Corrected panic test GREEN**, 1/1 (`corrected-panic-green.log`).
- **The catch-unwind mutation now kills it.** Removing the per-run
  `catch_unwind` in `Plan::slot_runs` with its `if ran.is_err()` block: exit
  101 after 120.05 s, `thread 'victory-wide-2' panicked at plan.rs:486: a run of
  the plan panicked at the test's gate`, and the waiter failed with `the waiter
  was not woken by the failed plan: Timeout`
  (`corrected-panic-mutation-catch-unwind.log`). Restored, the control was GREEN
  again (`corrected-panic-restore-control.log`). The RED is the one predicted in
  the section above, including its shape: the deadline, not a deadlock.
- **Full prefixed serial: 567 passed, 4 failed, 43 ignored**
  (`full-48f544fc-serial-prefixed.log`). The two established runner-exposure
  failures are there (descriptor host views beside the heap,
  `descriptor/host.rs:6392`; descriptor fresh-table half views,
  `descriptor.rs:2246`), plus **two new** ones, both at `watch.rs:9918`,
  `no 4194304-byte view in one shard`:
  `watch::tests::a_merged_call_is_split_by_a_block_shown_at_another_view` and
  `watch::tests::a_view_guarded_again_is_protected_in_as_few_calls_as_its_runs`.
  Both are GREEN when run focused (`watch-pair-focused.log`), and with the new
  panic test skipped the same serial gate is **568 passed, 2 failed, 43
  ignored** (`full-48f544fc-skip-panic.log`) — only the two established
  failures. So the third failure is a fixture's, triggered by the new test's
  presence in the suite, not a regression of the corrected test's behaviour.

### Diagnosis: confirmed, with the mechanism corrected

The two failing fixtures ask `one_view_one_shard(BLOCKS * BLOCK)` for a **4 MiB**
view and need its 64 blocks in one shard's 64 MiB region
(`SHARD_REGION_BLOCKS = (64 << 20) / BLOCK`, `watch.rs:3820`). A 4 MiB view is
one region's only from a **4 MiB-aligned** start (the region is sixteen pieces),
and neither the old helper nor the OS promised that:

- A null-base `MapViewOfFile` under this Wine lands where
  `NtMapViewOfSection` puts a size with no base: `map_reserved_area` at the low
  end of a reservation if one fits, otherwise `map_anon_area` — a host
  `mmap(NULL)` trimmed **up to the 64 KiB granularity**
  (`dlls/ntdll/unix/virtual.c`, `granularity_mask = 0xffff`). The start is
  therefore granularity-aligned and arbitrary modulo the piece.
- The retry loop mapped the same 4 MiB view again after unmapping it, and the
  request is `size + granularity + 1` — one granularity more than the block it
  gave back — so the freed block cannot be reused: the placement is a fresh
  search of an address space the failure just restored to what it was, which is
  **the same start, every attempt**. So the retry could never move a start that
  was already off the piece; it only ever hoped the draw was not a straddle.
- T004's new test maps a 2 MiB title view (`title(2 * PAGE)`) before those
  fixtures run, and a size that is not a piece's multiple moves every later
  start off the piece. The straddle window of a granularity-aligned start is the
  view's size less one granularity — 63 of a region's 1024 granularity slots for
  a 4 MiB view (about one draw in sixteen), one slot in 1024 for a two-block
  view — and because the retry cannot change the draw, that one draw is the
  fixture's fate. Both failing fixtures draw the same start (same size, same
  freed block), which is why one unlucky draw took both and neither one alone
  fails focused.

Corrected: it is first-fit placement, not a moving cursor — the observable ("the
retry returns the start it gave back, and the new test moved it") is the same,
but the fix cannot rely on a cursor's arithmetic. `two_views_of_one_page` was
**not** among the failures (a 2-block view straddles one draw in 1024 even off
the piece) but had the identical retry shape and the identical blind spot: with
the start off the piece its own retry could not move it either, so it was left
one unlucky placement away from the same panic. It is fixed with the others.

## The fix (test-only: both helpers are inside `#[cfg(test)] mod tests`)

Commits `769af684` (the test) and `df2b8671` (the fix), both pushed.

- **`watch.rs::one_view_at_piece(bytes)`** — new. Reserves a placeholder of
  `2 * PIECE` with `VirtualAlloc2(MEM_RESERVE | MEM_RESERVE_PLACEHOLDER)` at a
  null base, computes `at = hole.div_ceil(PIECE) * PIECE`, gives the ranges
  either side back with `VirtualFree(MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER)`
  and releases the placeholders those cuts leave, then maps the section **into**
  the kept piece with
  `MapViewOfFile3(…, at, …, bytes, MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE)`
  and registers it as `one_view` does (`forget_test_range`,
  `title_memory_view`). `None` only where the reservation itself fails.
- **`one_view_one_shard(bytes)`** — asserts `bytes <= PIECE` and
  `PIECE % bytes == 0` (every fixture size divides a piece: `BLOCK`, `2 * BLOCK`,
  `16 * BLOCK`, `64 * BLOCK`), keeps `seams::disarm()`, keeps the bounded eight
  attempts (now for the reservation), keeps a `debug_assert` of the shard
  property, and panics `no {bytes}-byte view at a {PIECE}-byte-aligned start`.
- **`two_views_of_one_page()`** — `one` from `one_view_at_piece(2 * BLOCK)`, `two`
  still a null-base view of the section's second block; same bounded attempts,
  same registration, `debug_assert` of the one-region property, panic
  `no two-block view at a {PIECE}-byte-aligned start`.

**Why a placeholder and not the filler the brief sketched.** The brief's shape —
map a filler of `GRANULARITY - probe % GRANULARITY` and then the real view — was
the first plan; the allocator's code says it cannot be relied on. A filler only
moves the target if the target is placed *after* it, and a null-base view is
placed at the low end of a reservation or by a host `mmap` **below** the filler,
not adjacent to it, so "the filler ends where the target begins" is not a
contract. The property wanted is a *chosen* start, and the piece-aligned
placeholder gives that directly: a view of a piece or less from a piece-aligned
start is in one region by construction, whatever the allocator did around it.
Every primitive used (`VirtualAlloc2` placeholder, the `MEM_PRESERVE_PLACEHOLDER`
cut, `MapViewOfFile3(MEM_REPLACE_PLACEHOLDER)`, `UnmapViewOfFile` on the result)
is already exercised by `two_views_in_different_shards`, which passes under this
Wine, so no new OS behaviour is assumed.

Follow-up commits `6188df5e` and `36409f6c` (comments only, no line of code).
The two comments that described the failing shape said a retry "asks for the
block it has just given back". The placement is a fresh search — the request is
one granularity larger than the freed block, so it cannot be reused — and they
now say what the allocator does: a retry is placed in the address space the
failed attempt has just restored, which is why the same start comes back. A
self-review also tightened the start note: a view is one region's from a start
as aligned as its own size (a 128 KiB view from a 128 KiB-aligned start would
do), and a piece-aligned start is what serves every size this suite asks for.
Rebuilt after each edit: `Finished diag profile in 1m 23s` and `1m 18s`, 6
warnings, the same executable path.

No production line changes: `Plan`, `Batch`, `beside`, `watch`'s guards and
`shadow` are byte-for-byte as at `48f544fc`; every edit is in the test module.

## The regression test, and its predicted RED

`watch::tests::a_view_is_one_shard_however_the_address_space_is_shifted`
(committed alone as `769af684`). Eight rounds; each maps a view of three blocks,
four, … ten blocks — never a piece's multiple — keeps it mapped (so the start a
null-base view would get is moved by an offset that is not the piece's), then
asks both fixtures for a view and asserts:

1. `view % PIECE == 0` — the start the region divides by;
2. `shard_of(first) == shard_of(first + PIECE / BLOCK - 1)` — the blocks one
   region's (the old helper's only assertion, and the one that is not enough);
3. the same two for `two_views_of_one_page`'s first view.

**Predicted RED under the old helpers.** The assertion that fails is the
alignment, and it fails as an assertion rather than as the old helper's panic
wherever the fixture's start is off the piece but its view does not straddle:
`assertion left == right failed: a 4 MiB view at 0x… after a 196608-byte shift:
its start is not one piece's`, `left` the start modulo the piece, `right: 0`;
where the start also straddles, the old helper panics first with
`no 4194304-byte view in one shard` at `watch.rs:9918` after its eight attempts.
Both are RED. It is not formally deterministic, and this is the honest measure:
one start in sixty-four is a piece's, so a round passes only on that one start,
and the eight rounds each shift afresh — the run should fail in its first round.
Under the fix the test is GREEN by construction (`view == at`, a multiple of the
piece), so it is a property test, not a placement lottery.

## Build check run here

`CARGO_BUILD_JOBS=2 nice -n 19 cargo test --no-run --profile diag -p victory-gpu
--lib --locked --target x86_64-pc-windows-msvc` → `Finished diag profile in
1m 22s`, `victory-gpu (lib test) generated 6 warnings` (the same six as at
`2ea9f51d`), `Executable … target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-8c29ef6a6745f80e.exe`.
The test-only commit was built the same way before the fix was committed
(`Finished … in 0.21s` incremental, 6 warnings). Nothing was executed: no
Windows test binary, no Wine, no game. `cargo fmt --check` still cannot gate
(the tree is not rustfmt-clean at `48f544fc`, and the pinned toolchain has no
rustfmt component installed here); `git diff --check` is clean.

## Commands for the orchestrator (Windows target, from `victory-7900xtx/`)

```
# 1. the two fixtures that failed the full gate, focused (expect 2 passed)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact \
  watch::tests::a_merged_call_is_split_by_a_block_shown_at_another_view \
  watch::tests::a_view_guarded_again_is_protected_in_as_few_calls_as_its_runs
# 2. the new test (expect 1 passed) — and, for the record, its RED at 769af684
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact watch::tests::a_view_is_one_shard_however_the_address_space_is_shifted
# 3. the fixtures that map views and must stay GREEN (one sample of each shape)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact watch::tests::a_write_through_an_alias_not_in_the_guard_set_is_opened \
  watch::tests::a_desync_on_a_page_shown_twice_is_opened_at_every_view \
  watch::tests::a_write_to_a_block_a_call_passes_over_is_taken
# 4. the full prefixed serial gate
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1
```

Expected at `36409f6c` (code identical to `df2b8671`): step 1 **2 passed**; step
2 **1 passed**; step 3 **3 passed**; step 4 **570 passed, 2 failed, 43
ignored** — the two established descriptor runner-exposure failures and nothing
else (568 at `full-48f544fc-skip-panic.log` plus the corrected panic test and the
one new fixture test). *Corrected 2026-12-03: this read 569 and named one test of
the two; the measured 570 at `8ff0c96e` is the count, and the off-by-one is
recorded in the review section below.*

Lane state: **`production-ready`** — production is as measured at `2ea9f51d`
(the panic test's correction is test-only, and the mutation is now killed); the
red full gate was two view-placement fixtures, corrected in test code at
`df2b8671`. The focused GREEN, the full serial gate, the switch control and the
independent verifier verdict are the orchestrator's. No runtime candidate, no
merge and no FPS claim follows from these deterministic results. The shared
`docs/knowledge-base/TODO.md`, `strategy.md` and `closed-paths.md` were not
edited.

## The placement fix broke the aliasing: a placeholder view does not alias a plain one

Measured by the orchestrator at `36409f6c`, with a temporary protect probe
(reverted before this lane resumed): `watch::tests::a_write_through_an_alias_not_in_the_guard_set_is_opened`
fails **both focused alone and in the full suite**, and it passed at `48f544fc`.
The probe, after `guard(other, other + BLOCK)`:

```
whole = 0x1800000 (piece-aligned, the placeholder view)
view  = 0x1810000 (= whole + BLOCK, the aliased page)
other = 0x1480000 (a plain MapViewOfFile of the same block)
prot(whole) = 0x4 PAGE_READWRITE
prot(view)  = 0x4 PAGE_READWRITE
prot(other) = 0x2 PAGE_READONLY
```

So the guard protected the plain view and its cover **did not reach**
`whole + BLOCK`: under this Wine a view placed with
`MapViewOfFile3(MEM_REPLACE_PLACEHOLDER)` and a separate `MapViewOfFile` view of
the same section are **not the same page for guard/protection purposes**. That
is the rule this suite keeps from now on:

> **A placeholder-placed view does not alias a plain view of one section under
> this Wine.** A fixture that needs one physical page at two addresses maps both
> views plainly (null base), and takes whatever start the allocator gives it. A
> chosen start and the two-address aliasing cannot both be had from one helper.

(The probe says what the guards saw, not which layer refused it. Note for the
next reader: the title-memory census groups views by `(section, offset)`, so the
alias is not *lost* in our own bookkeeping — the block is named as shown
elsewhere and the protection still did not arrive. Do not "fix" the census on
the strength of this entry; the measured fact is the protection.)

`two_views_of_one_page` was the defect: `df2b8671` gave it
`one_view_at_piece(2 * BLOCK)` for its first view and a plain view for its
second, and every fixture built on that pair stopped having one page.

### The fix, in two commits

`111a43d4` (tests only) then `07abbfd6` (the helper). Test-first: the alias
fixture was already RED and measured; the test commit removes what contradicted
the fix, and the helper commit is the fix.

- **`111a43d4`** — `two_views_of_one_page_one_region`, new and test-only: a plain
  nine-block view, and a pair of its blocks chosen from the address the view got
  (a nine-block draw crosses one region boundary at most once, so a pair of its
  blocks is inside one region whatever the draw), with the pair's second block
  mapped plainly at an address of its own and registered at its own offset. The
  start is not chosen; the *pair* is. `a_merged_call_does_not_cross_a_block_shown_at_another_view`
  asks for it (it was the one user that needed one asking's plan, and a plain
  two-block view leaves the piece and the gap two shards' seven draws in eight —
  the widened call would then never be considered and the fixture would pass
  without the alias check having been asked anything).
  `a_view_is_one_shard_however_the_address_space_is_shifted` now tests
  `one_view_one_shard` alone: the piece-aligned start and the one-region draw
  under a shifted cursor. Its `two_views_of_one_page` round is gone — no
  assertion about a placement that helper no longer promises.
- **`07abbfd6`** — `two_views_of_one_page` maps both views plainly again (the
  combination measured to alias at `48f544fc`), the retry loop goes (nothing can
  fail on placement any more), and the shard `debug_assert` with it. It promises
  the page at two addresses and **nothing** about where its blocks lie.

`one_view_at_piece` and `one_view_one_shard` are unchanged: the piece-aligned
placement is now asked for only where the one-shard property is used.

### What each helper now guarantees

| helper | guarantees | does not promise |
| --- | --- | --- |
| `one_view(bytes)` | one plain null-base view, registered | the start, the region |
| `one_view_at_piece(bytes)` | a view at a `PIECE`-aligned start, `bytes <= PIECE` | anything about a second address |
| `one_view_one_shard(bytes)` | that, with `bytes` a divisor of `PIECE`, so the blocks are one region's (one shard's) | a second view of any page |
| `two_views_of_one_page()` | one section, two plain views: block 1 at two addresses | the start, the region, one asking's plan |
| `two_views_of_one_page_one_region()` | the same aliasing, with a chosen pair of blocks inside one region (one asking's plan) | the view's start; the other seven blocks are unguarded |

### Every user of `two_views_of_one_page`, and its shard dependence

`a_merged_call_does_not_cross_a_block_shown_at_another_view` was the only user
that relied on the one-shard property (a guard call spanning both of `one`'s
blocks and expecting one plan, which the widened-call seam requires); it now
asks `two_views_of_one_page_one_region`. The other four ask one block at a time
and need the aliasing only:

| test | calls over the views | one shard needed? |
| --- | --- | --- |
| `an_open_counts_its_own_range_not_the_aliases_it_opens_too` | `guard(one + BLOCK, one + 2 * BLOCK)`, `guard(two, two + BLOCK)`, `open(…)` — one block each | no: needs the aliasing (the open counts the caller's block, not the alias) |
| `an_all_view_open_skips_an_alias_with_no_committed_title_region` | `guard(view, view + BLOCK)`, `open_every_view(view / BLOCK)` — block 0 only | no |
| `a_write_through_an_alias_not_in_the_guard_set_is_opened` | `guard(other, other + BLOCK)`, `open_fault(view, view + 1, …)` — one block each | no: this is the aliasing test, and the page is `whole + BLOCK` vs `other` |
| `an_all_view_open_asks_every_region_of_a_view_it_does_not_hold` | `open_every_view(one / BLOCK + 1)`, `VirtualProtect` on `two` | no: needs the alias for the walk of the page |
| `a_merged_call_does_not_cross_a_block_shown_at_another_view` | `guard(one, one + 2 * BLOCK)` — **two blocks, one plan** | **yes** → `two_views_of_one_page_one_region` |

### Build check run here

`CARGO_BUILD_JOBS=2 nice -n 19 cargo test --no-run --profile diag -p victory-gpu
--lib --locked --target x86_64-pc-windows-msvc` → `Finished diag profile in
1m 04s` after the test commit and `1m 11s` after the fix, `victory-gpu (lib test)
generated 6 warnings` (the same six as at `2ea9f51d`), `Executable …
target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-8c29ef6a6745f80e.exe`.
Nothing was executed: no Windows test binary, no Wine, no game. `git diff
--check` is clean; `cargo fmt --check` still cannot gate (see above).

### Commands for the orchestrator (Windows target, from `victory-7900xtx/`)

```
# 1. the alias test this lane was returned for (expect 1 passed)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact watch::tests::a_write_through_an_alias_not_in_the_guard_set_is_opened
# 2. the pair that was RED at 48f544fc (expect 2 passed)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact \
  watch::tests::a_merged_call_is_split_by_a_block_shown_at_another_view \
  watch::tests::a_view_guarded_again_is_protected_in_as_few_calls_as_its_runs
# 3. the narrowed regression test (expect 1 passed)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact watch::tests::a_view_is_one_shard_however_the_address_space_is_shifted
# 4. every other user of the two helpers, and the rest of the alias family (expect 4 passed)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact \
  watch::tests::an_open_counts_its_own_range_not_the_aliases_it_opens_too \
  watch::tests::an_all_view_open_skips_an_alias_with_no_committed_title_region \
  watch::tests::an_all_view_open_asks_every_region_of_a_view_it_does_not_hold \
  watch::tests::a_merged_call_does_not_cross_a_block_shown_at_another_view
# 5. the full prefixed serial gate
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1
```

Expected at `07abbfd6`: steps 1–4 as annotated; step 5 **569 passed, 2 failed,
43 ignored** — the two established descriptor runner-exposure failures
(`descriptor/host.rs:6392`, `descriptor.rs:2246`) and nothing else. The test
count is unchanged from `36409f6c`: no test was added or removed, and no
production line differs from `48f544fc`.

Lane state: **`production-ready`** — the failure the lane was returned for was a
test helper's, corrected in test code only (`111a43d4`, `07abbfd6`). The focused
GREEN, the full serial gate, the switch control and the independent verifier
verdict remain the orchestrator's. No runtime candidate, no merge and no FPS
claim follows from these deterministic results. The shared
`docs/knowledge-base/TODO.md`, `strategy.md` and `closed-paths.md` were not
edited.

## Orchestrator fix: the helper must not disarm the seams (measured)

`two_views_of_one_page` mapped its first view through `one_view`, which calls
`seams::disarm()`; callers arm a seam before they call the helper, so
`a_write_through_an_alias_not_in_the_guard_set_is_opened` failed with "the
configured view mode was not preserved" (left false, right true). The
orchestrator restored the helper's own non-disarming mapping — a fresh section,
both views via plain `MapViewOfFile`, exactly the shape that aliased at
`48f544fc` — as a test-only one-function fix (the small-fix exception; no
production line, no public behaviour). The aliasing rule stands: a placeholder
view does not alias a plain view under this Wine.

## Central gates at 8ff0c96e (measured)

- The eight view fixtures that share the helpers — the alias test, the two
  split/guarded pair, the shifted-address regression, and the four remaining
  users — **8 passed, 0 failed** (reproduced twice: `alias-fix-focused-8b.log`
  and `-8c.log` under `run-dirs/review-gates/t004/`).
- Full prefixed serial: **570 passed, 2 failed, 43 ignored**; the two failures
  are the established descriptor exposure pair
  (`descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`,
  `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`)
  and no new name appears (`full-8ff0c96e-serial-prefixed.log`).
- Earlier in the lane, at `2ea9f51d`/`48f544fc`: the six discriminating tests
  and nine controls 15/15; epoch, prefix-join, flush-resolution and resolve-all
  mutations each RED with their intended assertion; the corrected panic test
  killed the catch-unwind mutation with the 120 s deadline; the switch control
  6/6.

No runtime candidate, integration or FPS claim follows from these deterministic
results; runtime keep/revert remains T017's.

## Review findings: the second point of use re-applied a stale claim

An independent verifier returned one substantive finding on the production stage,
two cheap test gaps, a coverage gap and cosmetic items. The substantive one is
fixed here; all of it was deterministic-review work — **nothing was executed**:
no Windows test binary, no Wine, no game, no build beyond the compile check
recorded at the end.

### Finding 1 (substantive): `drop_claimed` at a second use, after the copy moved

`Batch::resolve` (`host.rs`, then 10264–10270) dropped the runs a claim covered
whenever `Plan::resolve` answered `Claimed`, and `Plan::resolve` (`plan.rs`,
284–288) returns the **recorded** first answer without re-deciding. So a run
queued **after** the copy's first use was suppressed by a claim made before it:

- the plan's slot recorded the copy's `pending_epoch` when the plan was made;
- the first use joined the slot, claimed it, and dropped the runs the plan's
  runs covered — correct, those bytes are the plan's;
- a flight then landed on a range the copy had declared: `copy_back_done`
  (`shadow.rs`, 4672–4690) clears the declaration and bumps `pending_epoch`, but
  it does not touch the copy's bytes — the copy still holds what it held before
  the landing;
- the walk queued a refresh for a span inside the claim, and the second use
  resolved `Claimed` again (the recorded answer) and dropped it.

The copy then reads the landed range **stale, silently**: no counter, no panic,
and the plan is `Done`, so every diagnostic says the copy is current. The epoch
was checked on the first resolve only (`plan.rs`, 311), which contradicts R2's
contract — a point of use that finds the copy moved claims nothing. The inline
path has the guard by construction: `flush_one` drops the copy's `ahead` memo at
its first use (`host.rs`, "What is in front of all the steps was, up to here"),
so nothing queued after it can be answered from the earlier spread. The plan's
claim had no equivalent.

**The fix** (`2a273cb9`): `Batch::resolve` applies `drop_claimed` only while
`shadow.pending_epoch() == slot.pending_epoch()` (`host.rs:10287`). The plan's
*answer* still stands — a second use is answered `Claimed` as the first was — but
what the answer entitles the caller to drop is re-checked at every use, and a use
that finds the copy moved keeps its own run.

**The test**, committed alone first (`60302a1f`):
`host::refresh_tests::a_second_use_after_a_landing_keeps_its_own_refresh`
(`host.rs:13399`). One copy, one plan, a declared range before the plan; the
first use claims and drops the run; a `copy_back_done` moves the epoch and leaves
the landing's bytes in title memory; the second use queues a run inside the claim
and resolves. Asserts, in order: the epoch moved; the second answer is the
recorded `Claimed`; the queued run **survives**; the copy does not yet hold the
landing; and after `batch.flush()` the copy holds the landed bytes, which no run
of the plan ever took. (The fixture's span lay outside the run at first —
Finding 5; corrected in `f6a9517e`. The byte assertion that last step made was
then measured unreachable in the gate environment and replaced — Finding 6,
`699e04a5` and `45faae8c`.)

**Predicted RED without the guard** — remove the
`&& shadow.pending_epoch() == slot.pending_epoch()` condition:

```
thread 'host::refresh_tests::a_second_use_after_a_landing_keeps_its_own_refresh' panicked at
crates/victory-gpu/src/host.rs:…:
a run queued after the copy's first use was dropped: the landing moved the copy's
declared set, so the claim no longer describes its bytes and the second use's own
refresh must stay
```

With that assertion taken out as well (a cross-check, not a gate), the byte
assertion is the one that fails:
`the second use's refresh did not run: the copy still holds what the landing replaced`.
With the guard the test is GREEN: the run survives and the flush copies the
landing's bytes.

### Finding 2: the independence test did not discriminate parallelism

`independent_copies_of_one_plan_do_not_wait_for_each_other` listed the fast copy
first, so a plan that did its slots one after the other also passed it. The held
copy is now listed first (`9848e57c`): a sequential plan stops at it and the fast
copy's run never starts, so the `within(…)` on `done_runs(fast) == 1` fails. No
other line of the test changed.

### Finding 3 (coverage): who calls `void_and_join`

`Plan::void_and_join` now has a deterministic test,
`host::refresh_tests::a_void_joins_the_run_it_cannot_cancel` (`9848e57c`): a run
held at the gate, a `void_and_join` on another thread that must **not** come back
while that run is in the air (300 ms), then — after the release — the run done
and the state `Voided`; and a plan nobody began, voided at once, whose later
`run()` does nothing.

**Still unproven, exactly:** the two callers of it through `Host::submit`.
`Batch::title_written`'s void-after-flush (`host.rs`, `fn title_written`) and
`submit`'s `again` path (the `void_and_join_plan()` before `batch.again(textures)`
and the inline redo after it) need a live `Host`, its lists and a device; there is
no deterministic test of them in this bed, and none was added. What is covered is
the operation (`Run`ing plan waits and ends `Voided`; `Queued` plan is voided
without running) and, by the six discriminating tests, the resolve side. A
regression that, say, dropped the `void_and_join_plan()` before `again` would not
be caught here; the plan's epoch at each point of use is what keeps that
survivable, and that is a design argument, not a measurement.

### Finding 4: the `writing` epoch bump had no witness

Only `copy_back_done`'s bump was pinned; removing `writing`'s (`shadow.rs`,
4367/4393) — the **unsound** direction, which refuses claims that should stand —
passed every test in the bed. `shadow::epoch_tests::the_epoch_moves_for_a_new_range_and_not_for_a_held_one`
(`shadow.rs:8895`, with the doc and the `#[allow(dead_code)]` on `pending_epoch`
cleaned up) now asserts four facts: declaring a range the set does not hold moves
the epoch; declaring one it holds again does not; a done-with range the copy never
held does not move it; a range that leaves the set does.

### Cosmetic `5`: the two plan counters

- `plan_count(3, 1)` was called in **both** `Plan::run`'s outer catch and
  `Plan::slot_runs`'s per-run catch, so a plan of two panicking slots counted two
  failures. It is now counted once, in `run`'s tail, whenever the plan ends
  `Failed` — one a plan, however many of its runs panicked.
- `plan_count(4, 1)` ("joined at a point of use") was called by every first
  resolution, `resolve_all`'s and `resolve_planned`'s included. It moved to
  `flush_one`, the one real point of use; the net's joins stay `plan_count(5, 1)`.
  `plan_count`'s doc now says both.

Both are `#[cfg(feature = "diagnostics")]` numbers; no behaviour depends on them.

### Cosmetic `6`: the plan queue's doc

`beside::Planned`'s doc said the count is "outstanding from the spawn until its
worker has run it — including the one popped and running"; `serve_plan`
decrements on pop. Corrected (`a46c4173`): `there` counts what is **in** the queue
(for `spin`), and the outstanding plan — the running one included — is `LAST`'s
state, which is what `spawn_plan`'s backpressure reads.

### Cosmetic `7`: a helper that disarmed what its caller armed

`two_views_of_one_page_one_region` (`watch.rs:10082`) mapped its first view
through `one_view`, which calls `seams::disarm()` — the trap the orchestrator had
already removed from `two_views_of_one_page`. Its user arms a seam only after it
today, so it passed, but the helper must not depend on that. It now maps both
views plainly itself (`a46c4173`), with the aliasing rule unchanged: both are
plain null-base views, and the pair of blocks, not the start, is what is chosen.

### Cosmetic `8`: the log's count, and the stale allowance

- The predicted full-serial count at `36409f6c` read **569**; the measured 570 at
  `8ff0c96e` (same code) is right — 568 from `full-48f544fc-skip-panic.log` plus
  the corrected panic test and the new placement test, one each. The prediction
  above is corrected and annotated.
- `Shadow::pending_epoch` kept `#[allow(dead_code)]` and the doc "nothing in
  production reads it until T004's production stage does", long after both readers
  landed. Both are gone (`bf271efd`).

### Finding 5 (blocking, measured at `1dc34212`): the second-use fixture's byte assertion was unsatisfiable

The orchestrator ran the test on the Windows target in the prefixed gate
environment and it panicked at `host.rs:13448` with `the second use's refresh did
not run: the copy still holds what the landing replaced` — left all zeros, right
the landed bytes. The three other new tests passed.

**The diagnosis is confirmed, and the guard is not at fault.** `Shadow::update`
clips every ask to the span asked for (`shadow.rs`, `asks` and `update`), and both
runs in the fixture ask for `[0, PAGE)`: the plan's `Runs(vec![(0, PAGE)])` and
the second use's `batch.add(&copy, 0, PAGE)`. The landing was written at
`FROM = PAGE + 512` — outside that span, and (`PAGE` being 64 KiB in this module) in
the copy's **second** page. Nothing a refresh of the claim's span does can copy a
byte outside it, so the last assertion could not pass under any behaviour of the
guard: it was a fixture defect, not a missing check. The guard's own witness — the
run-stays-queued assertion — never fired, which is exactly what the measured
failure shows.

The other hazard the brief raised does not apply, and nothing was added for it:
the refresh does see the landing. `title(len, false)` is `MEM_WRITE_WATCH`
(`host.rs`, `fn title`), so `update_gap`'s ask (`shadow.rs:5470`, `writes_taken`)
has the test's direct write reported by the kernel; and a copy whose journal
cannot answer for the span falls to `NOT_WATCHED` and copies it whole
(`shadow.rs:5498-5505`). Either way, a refresh of `[0, PAGE)` takes title
memory's bytes there. No journal note, no seam and no `Host` was needed: the test
still drives `Plan` and `Batch` directly.

**The correction** (`f6a9517e` — the test alone, no production change):
`FROM = PAGE / 4` (16 KiB) with `N = 1024`, so the landed range
`[16 KiB, 17 KiB)` lies strictly inside the `[0, PAGE)` the plan's run and the
second use's refresh both name. A `const` assertion holds it there —
`assert!(FROM + N <= PAGE)` — so a later edit cannot move the landing back out of
the span under test and silently restore the unsatisfiable shape. The copy is also
read **before** the flush and asserted not to hold the landing
(`the copy already holds the landing: the flush below would prove nothing`), so
the assertion after the flush is the refresh's work and not bytes the copy already
had. The declaration, the epoch assertion, the "recorded `Claimed` stands"
assertion and the run-stays-queued assertion are unchanged.

**The guard-removal RED, re-predicted.** Drop
`&& shadow.pending_epoch() == slot.pending_epoch()` from `Batch::resolve`'s `if
let`, nothing else:

```
thread 'host::refresh_tests::a_second_use_after_a_landing_keeps_its_own_refresh' panicked at
crates/victory-gpu/src/host.rs:13444:
a run queued after the copy's first use was dropped: the landing moved the copy's
declared set, so the claim no longer describes its bytes and the second use's own
refresh must stay
```

First order is unchanged in kind and text: that assertion is the guard's own, and
it is reached before the copy is touched. What changes is the **second-order**
check (that assertion removed as well): the byte assertion at `host.rs:13466` now
genuinely fails — `the second use's refresh did not run: the copy still holds what
the landing replaced`, left zeros — where before this fix that same failure was
the fixture's and proved nothing. With the guard restored the run survives and the
flush copies the landing: step 1 GREEN again.

*Both of those last two sentences were wrong about the bytes, and the next
measurement showed it — Finding 6. That assertion is gone.*

### Finding 6 (blocking, measured at `630915a1`): the byte assertion was unreachable — the landing ends the page's write

*(The reason recorded below is wrong, and the next verifier's reading of the code
plus the orchestrator's measurements showed it: the flush never asked the journal
about any page's write — it never got that far. The fixture's spans were outside the
copy, `asks` clamped them to nothing, and `nothing_new_fast` answered `true` on its
first line. See Finding 7, which restores the assertion this finding gave up. What
stands here is the measurement — the test failed at the byte assertion at
`630915a1` — and the account of what `crate::land` does; what falls is the
explanation of why a refresh could not copy the landing.)*

The orchestrator ran the corrected test at `630915a1` in the prefixed gate
environment. It passed the run-stays-queued assertion and then failed the byte
assertion (`host.rs:13466`, `the second use's refresh did not run: the copy still
holds what the landing replaced`), left all zeros. A probe that added
`copy.writing(region + FROM, N)` after `copy_back_done` failed the same way.

**Why no fixture reaches it.** `copy_back_done` is the end of a flight, not the
landing: it clears the range from the copy's declared set and bumps the epoch, and
it copies nothing. The fixture writes the landed bytes into title memory directly
and calls nothing that notes a landing there — `crate::land`'s merge is what calls
`watch::landing` for a range it puts in, and it is what gives a copy in the card's
memory the same bytes (`land.rs`, `taken`). So the copy is left stale with
`pending` empty and no write of the span in the journal, and the flush's light
path (`Batch::flush_all`, `Shadow::nothing_new_fast` then `Shadow::nothing_new`)
is right to answer that `[0, PAGE)` has nothing new and to drop the run before any
`Shadow::update` runs. Re-declaring the range dirty (`copy.writing`) cannot help
either: `Shadow::update` leaves a declared range alone by design (T003 §5, fact 3),
so the copy kept zeros both ways. A fixture that wanted the bytes copied would have
to manufacture a journal state — a write noted, with the copy already given the
bytes — that the runtime never has in that shape.

**What replaced it** (`699e04a5`, the test alone; `45faae8c`, the seam). The
finding does not claim that the flush copies bytes; it claims that a claim
re-applied at a second use **drops the second use's own run**. That is now
witnessed twice, in this order:

1. the run stays queued — unchanged, the guard's own witness (`host.rs:13474`);
2. the flush **takes** that run and judges it. `Shadow::judge_run` counts, per copy,
   the queued runs a flush takes out of its batch: each run `Batch::flush_all`'s
   light path decides clean or keeps (`host.rs:10432`), each run handed to a
   thread as a job (`Batch::jobs`, `host.rs:10533`), and each run `Batch::flush_one`
   judges before shaders get the copy (`host.rs:9925`). `Shadow::judged_runs`
   reads it. Both methods and the field are `#[cfg(test)]`: no shipped build
   counts anything and no production path is touched.

The test asserts `judged_runs()` is 0 before `batch.flush()` and not 0 after it
(`host.rs:13486` and `13502`): the run the second use queued was in the batch the
flush judged — consumed, not merely absent. A batch emptied by anything else
(nothing queued, a claim's drop, a future early return in `flush`) looks the same
to the queue assertion; it does not to this one. The queue assertion is not
weakened, and the pre-flush read of the copy stays, still asserted not to hold the
landing.

**The guard-removal RED, re-predicted a second time.** Drop
`&& shadow.pending_epoch() == slot.pending_epoch()` from `Batch::resolve`'s `if
let`, nothing else:

```
thread 'host::refresh_tests::a_second_use_after_a_landing_keeps_its_own_refresh' panicked at
crates/victory-gpu/src/host.rs:13474:
a run queued after the copy's first use was dropped: the landing moved the copy's
declared set, so the claim no longer describes its bytes and the second use's own
refresh must stay
```

First order unchanged in kind and text (the line moved from 13444 with the doc
comment). **Second order** — that assertion removed as well, so a mutant reaches
the flush:

```
thread 'host::refresh_tests::a_second_use_after_a_landing_keeps_its_own_refresh' panicked at
crates/victory-gpu/src/host.rs:13502:
the second use's run was not in the batch the flush judged: it was dropped before
the flush saw it
```

Where Finding 5's cross-check was a byte assertion that could not pass however the
code behaved, this one is reached and is the mutant's own doing: a re-applied claim
empties the run, the flush has nothing to judge, and the count stays 0. With the
guard restored the run is judged and the test is GREEN.

**Still unproven, exactly.** The corrected test's GREEN in the gate environment and
both mutations are the orchestrator's to measure; this lane ran a compile check
only. The witness says the flush **took** the run, not what it did with it (clean
or copied) — in this fixture the answer is legitimately "clean". That a copy ends
holding a landing's bytes in production is `crate::land`'s merge and the guards'
landing notes, not this test, and nothing here measures that.

### Finding 7 (substantive, second verifier; the orchestrator's measurements confirm): the second-use fixture never left the copy's address space

Every span in the fixture was an **offset**, and `Runs` holds **title addresses**.

`Runs` (`host.rs:9108`) is a list of `(from, to)` ranges of a copy's *title* memory,
and both ends of every ask are clamped to the copy: `asks` (`shadow.rs:5358`)
intersects `[address, address + len)` with `[self.start, self.start + self.len)` and
answers `None` when nothing is left, and `update` (`shadow.rs:5166`) clamps the same
way. The copy starts at `region`, a `VirtualAlloc` address far above zero, so
`(0, PAGE)` intersected with it is empty. `nothing_new_fast` (`shadow.rs:5319`)
answers `true` from the `else` arm of its first statement, the `let … else` that
asks `Shadow::asks` — so the flush **dropped the run without looking at the copy**,
and the `judged_runs` seam counted exactly that: it is incremented before the
question is asked (`Batch::flush_all`, `host.rs:10432`), so it recorded a run taken,
judged, and dropped on an answer about no bytes at all. That is what Finding 6
mistook for "the landing ends the page's write": nothing ever asked the journal
anything.

**Finding 6's probe failed for the same reason.** `copy.writing(region + FROM, N)`
after `copy_back_done` only adds a declared range; the run's span was still
`(0, PAGE)`, so `asks` still answered `None` and the run was still dropped before any
`update`. The probe changed the fixture's declared set, not its address space.

**The correction** (`f9e6f2f9`, the test alone; no production change). The plan's
run and both of the submission's `add`s are the copy's own span,
`run = (region, region + PAGE)` (`host.rs:13485`, `13498`, `13516`); the landing
stays at `region + PAGE / 4` (`FROM = PAGE / 4`, `N = 1024`) and the `const`
assertion holds it inside the run. The byte assertion is **restored** after the
flush (`host.rs:13549`): the copy holds the landed bytes, and the pre-flush read
(`host.rs:13529`) still asserts it did not before. The `judged_runs` witness stays
(`host.rs:13559`) as a second witness, not the only one.

**Why it can pass now, from the code.** The copy is `Shadow::unbacked`
(`shadow.rs:7365`), which leaves `watched` at 0 — neither `1` nor `GUARDED`. Both
`nothing_new_fast` (`shadow.rs:5323`) and `nothing_new` (`shadow.rs:5264`) test that
first and answer `false`; neither consults the journal, so no landing note is needed.
`Shadow::update` then clamps to `[region, region + PAGE)`, finds no declared range
(`copy_back_done` cleared it, `shadow.rs:4704`) and `update_gap` (`shadow.rs:5502`)
copies every page of it: the copy holds a note for none, so `walk_stale`'s
`taken == 0` (`shadow.rs:6607`) is true of all of them — whether `writes_taken`
answers from the write watch or falls to `NOT_WATCHED` and copies the span whole
(`shadow.rs:5528`). That is the shape the runtime has for memory that is not
write-watched, which `Shadow::asks`' own doc says is copied whole at every refresh.
`copy_back_done` copies nothing and the fixture writes no landing note, so the bytes
are the refresh's work.

**What the fixture still is not.** The unwatched-copy shape, not the watched one: in
the watcher's shape `crate::land` puts the landing's bytes into the copy itself
(`land.rs`, `taken`) and the flush is right to answer "nothing new". The finding
this test drives is the claim's **re-application**, and both shapes drop the second
use's run the same way; what the byte assertion adds is that in a shape where only a
refresh can carry the bytes, the drop is visible as stale bytes and not only as a
missing run.

**The REDs, re-predicted.** Drop `&& shadow.pending_epoch() == slot.pending_epoch()`
from `Batch::resolve`'s `if let` (`host.rs:10291`), nothing else:

```
thread 'host::refresh_tests::a_second_use_after_a_landing_keeps_its_own_refresh' panicked at
crates/victory-gpu/src/host.rs:13520:
a run queued after the copy's first use was dropped: the landing moved the copy's
declared set, so the claim no longer describes its bytes and the second use's own
refresh must stay
```

That assertion removed as well, so a mutant reaches the flush:

```
thread 'host::refresh_tests::a_second_use_after_a_landing_keeps_its_own_refresh' panicked at
crates/victory-gpu/src/host.rs:13549:
the copy does not hold the landing after the flush: the second use's run was not
refreshed, and with it queued in the copy's own span nothing else can have put the
landing's bytes in the copy
```

In the second order nothing refreshes: the re-applied claim's `drop_claimed` empties
the copy's `Runs`, `flush` still reaches `flush_all` (its `refreshes` is not empty —
one entry, no runs) and `jobs()` hands the threads nothing, so the copy keeps its
zeros and the restored assertion fires before the `judged_runs` one. With the guard
restored the run survives, the flush copies the span and both witnesses pass.

**Still unproven, exactly.** The GREEN and both orders are the orchestrator's to
measure; this lane compiled and reasoned, and ran nothing. Two things in the account
above are read from code and not measured: that `writes_taken` takes the
write-watch path rather than `NOT_WATCHED` for this span (either way the span is
copied, which is why the assertion holds both ways), and that no other test in the
binary leaves a journal note over the fixture's pages — the copies are owned by this
test, `WATCH` state is process-wide, and a note from another test's title memory
could only make the flush *more* likely to copy, not less.

### The audit: every other plan-bed fixture, and the two the brief's list did not name

The same slip — spans that are offsets, not the copy's title addresses — was in the
whole plan bed. Each is fixed at the span and given one line of doc saying what the
span is and whether the claim is about bytes; **no assertion text and no claim was
changed**. Two adjacent tests carry the same defect and are fixed with them.

| test | span before | now | what the claim is, and why the span mattered |
| --- | --- | --- | --- |
| `a_use_joins_the_whole_slot_of_its_copy` (`host.rs:13312`) | `(0, PAGE)`, `(FAR, FAR + PAGE)` | `(region, region + PAGE)`, `(region + FAR, region + FAR + PAGE)` | the join (whole slot, not a prefix) and R3. State only — but the runs copied nothing, so the plan's work and the `overlap::most() <= 1` check were watching no-ops |
| `a_departure_refuses_the_claim_and_a_plain_update_repairs_the_bytes` (`13376`) | `(0, LEN)` twice | `(region, region + LEN)`, `(region2, region2 + LEN)` | bytes, but the asserted bytes are the **plain update's**. The run's part is the epoch and the refusal: at `(0, LEN)` it "left the declared range alone" vacuously, not by §5 fact 3 |
| `a_flush_resolves_planned_copies_before_it_reads_the_journal` (`13580`) | `(0, 2 * PAGE)`, `add(&copy, 0, 2 * PAGE)` | `(region, region + 2 * PAGE)`, `add(&copy, region, ...)` | **the ordering hazard itself.** The hazard is a resolution's `update` asking the journal's write lock inside the read guard; at `(0, …)` the update returned at its clamp and the wrong order could not hang — the test could not have failed for the reason it exists |
| `a_panicking_run_fails_its_slot_and_wakes_the_waiters` (`13628`) | `(0, PAGE)` twice | the copies' own spans | plan state and the waiters; the gate panics before any `update`, so the span changes nothing the test claims |
| `resolve_all_joins_every_copy_no_point_of_use_reached` (`13696`) | `(0, PAGE)` twice | the copies' own spans | the net's count and the plan's state |
| `a_void_joins_the_run_it_cannot_cancel` (`13724`) | `(0, PAGE)` twice | the copies' own spans | the void's join and the plan's state |
| `independent_copies_of_one_plan_do_not_wait_for_each_other` (`13265`) — not in the brief's list | `(0, PAGE)` twice | `(fast, fast + PAGE)`, `(slow, slow + PAGE)` | independence of the slots; the runs were no-ops, so the held/fast comparison ran no work |
| `the_runs_of_one_copy_are_one_job_of_the_flush` (`12617`) — not plan-bed, found by the audit | `(0, BIG)`, `(BIG + 3 * PAGE, …)`, and `add(shadow, 0, len)` for the other three copies | the copies' own spans | **liveness.** With every run outside its copy the flush had nothing to do and came back, so the run27 re-entry it exists to catch could not happen, and `take_parts`' megabyte path was never taken. This is the test's first real exercise |
| `a_flush_hands_one_job_a_copy` (`12567`) | offsets, unchanged | unchanged | the claim is `Batch::jobs`'s grouping, and `jobs` never clamps a span; its `Runs` are shape, and real addresses would churn the expected vectors for nothing. Recorded, not changed |

**Unproven, and worth saying to the orchestrator:** these fixtures are now doing work
they were not doing before — real copies of up to a megabyte in
`the_runs_of_one_copy_are_one_job_of_the_flush`, a real journal ask inside the
flush-ordering test — and none of it is measured here. A new failure in them in the
next gate is this change's, not a flake; a *hang* in
`the_runs_of_one_copy_are_one_job_of_the_flush` would be run27's bug rather than a
regression in the fixture.

## What the orchestrator runs (Windows target, from `victory-7900xtx/`)

```
# 1. the second-use fixture (expect 1 passed)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact host::refresh_tests::a_second_use_after_a_landing_keeps_its_own_refresh
# 2. the mutation: in crates/victory-gpu/src/host.rs, Batch::resolve (`host.rs:10291`),
#    drop the `&& shadow.pending_epoch() == slot.pending_epoch()` of the `if let`,
#    nothing else → expect Finding 7's first RED (the run-stays-queued assertion,
#    `host.rs:13520`); restore → 1 GREEN again (control)
#    (cross-check, not a gate: with that assertion removed as well, the restored byte
#    assertion fails — `host.rs:13549`, `the copy does not hold the landing after the
#    flush`, with `judged_runs` still 0 behind it; the seam is `#[cfg(test)]` only)
# 2b. the audit's fixtures, whose runs now name their copies (expect 8 passed; no
#     claim or assertion text changed, only the spans):
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact \
  host::refresh_tests::a_use_joins_the_whole_slot_of_its_copy \
  host::refresh_tests::a_departure_refuses_the_claim_and_a_plain_update_repairs_the_bytes \
  host::refresh_tests::a_flush_resolves_planned_copies_before_it_reads_the_journal \
  host::refresh_tests::a_panicking_run_fails_its_slot_and_wakes_the_waiters \
  host::refresh_tests::resolve_all_joins_every_copy_no_point_of_use_reached \
  host::refresh_tests::a_void_joins_the_run_it_cannot_cancel \
  host::refresh_tests::independent_copies_of_one_plan_do_not_wait_for_each_other \
  host::refresh_tests::the_runs_of_one_copy_are_one_job_of_the_flush
#    (the last one is the 240 s deadline probe: it is now doing the work it exists to
#    watch — a *hang* there is run27's bug, not a fixture regression)
# 3. the other two new tests (expect 2 passed)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact \
  host::refresh_tests::independent_copies_of_one_plan_do_not_wait_for_each_other \
  host::refresh_tests::a_void_joins_the_run_it_cannot_cancel
# 4. the epoch rule both ways (expect 1 passed)
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- \
  --test-threads=1 --exact shadow::epoch_tests::the_epoch_moves_for_a_new_range_and_not_for_a_held_one
#    and its mutation: bump without the `pending.contains(&range)` early return in
#    Shadow::writing → expect "re-declaring a range the set holds moved the epoch"
# 5. the six discriminating tests and the nine controls of the RED table (§Tests
#    above), unchanged
# 6. the eight view fixtures of the `8ff0c96e` gate, unchanged (the helper edit of
#    cosmetic 7 is in one of them)
# 7. the full prefixed serial gate
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1
```

Expected: steps 1, 3, 4 as annotated; step 7 **573 passed, 2 failed, 43
ignored** — 570 at `8ff0c96e` plus the three tests added here, with the two
established descriptor runner-exposure failures and nothing else. The switch
control (`VICTORY_REFRESH_AHEAD=0 VICTORY_REFRESH_FRONT=1`) is still 6/6 for the
six discriminating tests; the three new ones never read the switch — they drive
`Plan` and `Shadow` directly — so they pass under either setting.

## Build check run here

`CARGO_BUILD_JOBS=1 nice -n 19 cargo test --no-run --profile diag -p victory-gpu
--lib --locked --target x86_64-pc-windows-msvc` → `Finished diag profile in 1m
30s`, `victory-gpu (lib test) generated 6 warnings` (the same six as at
`8ff0c96e`; `pending_epoch` losing its allowance adds none), and the same
executable path, `target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-8c29ef6a6745f80e.exe`.
Nothing was executed. `cargo fmt --check` still cannot gate (the tree is not
rustfmt-clean, and the pinned toolchain has no rustfmt component here); `git diff
--check` is clean.

Run again over the fixture correction (`f6a9517e`, same target and flags):
`Finished diag profile` in 1m 30s, `victory-gpu (lib test) generated 6 warnings`
(the same six), and the same executable path,
`target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-8c29ef6a6745f80e.exe` — the
`const` assertion and the pre-flush read add no warning and no new symbol.
Nothing was executed: no Windows test binary, no Wine, no game.

Run a third and fourth time over Finding 6, `CARGO_BUILD_JOBS=1 nice -n 19`, the
same target and flags: over the test's correction (`699e04a5`) and over the seam
(`45faae8c`) — `Finished diag profile` in **1m 28s** each,
`victory-gpu (lib test) generated 6 warnings` (the same six: `card_steps.rs`
`forget`, `list.rs` `totals`, `watch.rs` `alone_line`, `texback.rs`
`landed_counts`, `descriptor.rs` `slot`, and the `plan_work` dead function), and
the same executable path,
`target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-8c29ef6a6745f80e.exe`. The
`#[cfg(test)]` field, the two methods and the three counts add no warning and
change no symbol of a shipped build; `git diff --check` is clean. Nothing was
executed: no Windows test binary, no Wine, no game.

Run again over Finding 7's fixture correction (`f9e6f2f9`) and over the audit's
spans (`f843cbb9`), same target and flags. Two invocations **failed before compiling
this crate**: `error[E0463]: can't find crate for 'core' … could not compile
'windows-link' (lib)` — the toolchain the shim resolved had no msvc `rust-std` in
place. The identical command without `nice -n 19` then completed: `Finished 'diag'
profile` in **1m 47s** over the audit (an earlier clean run covered the fixture
correction), `victory-gpu (lib test) generated 6 warnings` (the same six:
`card_steps.rs` `forget`, `list.rs` `totals`, `watch.rs` `alone_line`, `texback.rs`
`landed_counts`, `descriptor.rs` `slot`, and the `plan_work` dead function), and the
same executable path,
`target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-8c29ef6a6745f80e.exe`, written
after both edits. `git diff --check` is clean. Nothing was executed: no Windows test
binary, no Wine, no game. (Every E0463 run had `nice -n 19` and every clean one did
not; that correlation is the whole of what was observed, and no mechanism is claimed
for it — the toolchain on this box does have
`lib/rustlib/x86_64-pc-windows-msvc/lib/libcore-*.rlib`, twice over.)

Lane state: **`tests-ready`**, returned three times by measurement with all findings
closed. The focused GREEN, the two mutations, the switch control, the full serial
gate and a fresh independent verdict are the orchestrator's. What the first
measurement found — the second-use fixture's span outside the run it refreshes — was
corrected at `f6a9517e`; what the second found — its byte assertion unreachable —
was answered at `699e04a5` (assertion dropped) and `45faae8c` (a `#[cfg(test)]`
count of the runs a flush judges), on a reason that **did not hold**: the fixture's
spans were offsets, not the copy's title addresses, so the flush short-circuited in
`Shadow::asks` and never asked the journal anything (Finding 7 above, `f9e6f2f9`). The
assertion is restored, the run and both `add`s are the copy's own span, and every
other plan-bed fixture — plus two beside them, one of which was a vacuous liveness
probe — now names its copy (`f843cbb9`). The guard-removal RED is re-predicted for
the fourth time. The G/Y of the corrected test and of the audited eight is still the
orchestrator's to measure. No runtime candidate, no merge and no FPS claim follows
from these deterministic results.
The shared `docs/knowledge-base/TODO.md`, `strategy.md` and `closed-paths.md` were
not edited.

## Central gates at 38b8cc92 (measured)

- Four focused tests GREEN: `a_second_use_after_a_landing_keeps_its_own_refresh`,
  `independent_copies_of_one_plan_do_not_wait_for_each_other`,
  `a_void_joins_the_run_it_cannot_cancel`,
  `shadow::epoch_tests::the_epoch_moves_for_a_new_range_and_not_for_a_held_one`.
- Mutation: dropping `&& shadow.pending_epoch() == slot.pending_epoch()` from
  `Batch::resolve` kills the corrected test at `host.rs:13473` with "a run queued
  after the copy's first use was dropped: the landing moved the copy's declared
  set, so the claim no longer describes its bytes and the second use's own
  refresh must stay"; restored control GREEN.
- The byte assertion's unreachability was measured twice before it was dropped:
  at `630915a1` the test failed at `host.rs:13466` with the copy still zero, and a
  probe that added `copy.writing(region + FROM, N)` after `copy_back_done` failed
  the same way — the landing ends the page's write, so the flush's light path is
  right to call the span clean. The `judge_run` witness proves the queued run was
  consumed instead. *(The measurement stands; the explanation does not — the spans
  were `(0, PAGE)`, outside the copy, and the flush never asked the journal
  anything. Finding 7.)*
- Full prefixed serial: **573 passed, 2 failed, 43 ignored**; the two failures are
  the established descriptor exposure pair and no new name appears
  (`run-dirs/review-gates/t004/full-38b8cc92-serial-prefixed.log`).

The first verdict's substantive finding is closed; a second independent verdict
and the merged-master gate follow.

## The bed-realism audit is reverted (orchestrator, measured)

The second verdict's address-space finding was fixed for the second-use test
(`f9e6f2f9`), and the audit commit `f843cbb9` then put the other plan-bed tests
into their copies' spans too. At HEAD that made the full serial red with a new
name: `shadow::sparse_walk_tests::a_refresh_through_the_journal_visits_only_blocks_written_since_the_take`,
which passes alone and fails in suite order at `watch.rs`'s armed-asks check:
"the note at page 300 of the span ... its block's summary says 0 and the note
28". The bed's now-real refreshes leave journal notes that the later sparse
walk's armed spans cover without a summary.

Three fixes were measured and none cleared it: clearing journal notes at
`forget_test_range` (allocation), a probe making `summarised()` default true
under `cfg(test)`, and a `forget_notes` helper called on the sparse test's armed
span before arming. The collision's exact writer was not identified before the
session's stop. `f843cbb9` is therefore reverted (`cc8e9edd`) to keep the lane
green and the substantive guard fix mergeable; the bed realism is a follow-up:
put the plan-bed tests in their copies' spans AND resolve the cross-test journal
note collision (a test-only isolation fix in the watch helpers), then re-run the
full serial and the ordering test that becomes meaningful with real spans.

The revert is test-only; no production line changes. The lane's gate at
`cc8e9edd` is the full serial (expected 573/2/43).

## Third verdict's cosmetics (orchestrator)

- C1: the flush-ordering fixture's doc now says its spans are outside the copy,
  so the deadline arms the journal hazard without exercising it until the
  bed-realism follow-up; the resolve call site stays pinned.
- C2: `pending_epoch`'s doc no longer says production does not read it
  (`Plan::of` and `Batch::resolve` do).
- C3: `mod plan;`'s stale `#[allow(dead_code)]` removed; the warning set is
  unchanged (the same six) and the full serial is 573/2/43.
- C4: the writing-side epoch-bump mutation is now measured: removing the bump
  in `writing`'s uncarded path kills
  `shadow::epoch_tests::the_epoch_moves_for_a_new_range_and_not_for_a_held_one`
  at `shadow.rs:8946` with "declaring a range did not move the epoch"
  (`run-dirs/review-gates/t004/epoch-writing-mutation2.log`). The first attempt
  removed the carded branch's bump, which the test does not exercise — recorded
  so the mutation note names the right site.
