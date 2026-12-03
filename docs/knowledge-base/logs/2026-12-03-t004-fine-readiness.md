# T004 — fine-grained readiness for the refresh-ahead wait: production-ready

State: **`production-ready`** (`docs/knowledge-base/parallel-development.md`):
tests RED-proven centrally at `1fa401fa`, production implemented (this commit),
**GREEN not run here** — this stage built nothing and ran nothing by the owner's
hold (no cargo, no build, no Wine test, no game launch; Run101 was active as
`gta6-leotux-run101-t042-attempts.service`). The gates the orchestrator runs are
listed at the end.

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
