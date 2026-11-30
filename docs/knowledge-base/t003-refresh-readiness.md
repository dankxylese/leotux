# T003 — wait edges on one refresh path, and its smallest safe readiness unit

Status: design note, 2026-11-30, at master `0a921c6`. No production behaviour is
changed by this ticket and no game was launched for it. Every line number below
is of that commit in `victory-7900xtx/`; every millisecond figure is read or
recomputed from the existing run84 trace (`run-dirs/leotux-run84/`,
`run84-trace.log`, 110 frame lines) and is not a new measurement. No runtime
data is committed here.

This note selects **one** path — the refreshes a submission does *ahead of its
steps on a thread beside the submitting one*, and the barrier the submitting
thread stands at until that whole spread is done — and specifies exactly how
that barrier is removed. It names the functions, the state generations, the
dependency edges, the smallest unit at which readiness can be published, the
execution surface, the control-flow and ownership change that consumes it, and
the rule that keeps a plan outliving the old barrier from leaving a copy stale.
T004 implements that unit; nothing else here is in scope for T004.

## 1. The selected path

`VICTORY_REFRESH_AHEAD` (default on; `host.rs:9190`) with
`VICTORY_REFRESH_BESIDE` (default on; `host.rs:3598`), `VICTORY_ASK_ONCE`
(default on; `watch.rs:1187`, so the submission's asking is made beside the
planning at `host.rs:6422`) and `VICTORY_LIGHT_REFRESH` on, which is how run84
ran. On this path:

- `Host::submit` (`host.rs:6389`), under the submission lock, picks out the
  copies whose ranges this submission's shaders are about to write
  (`Batch::refresh_ahead`, `host.rs:10049`, over `written_spans`,
  `host.rs:9597`);
- a thread of ours refreshes those ranges (`Batch::ahead_of_steps`,
  `host.rs:9735`, which on this path is `Batch::refresh_ahead`, `host.rs:10049`,
  run through `wide_each`, `shadow.rs:1986`) while the submitting thread does
  the rest of its pre-step work. Today that thread is the shared kept thread
  `victory-beside` (`host/beside.rs:100`), which also serves the submission's
  asking and, later, the snapshots; §11.1 moves this work to a worker of its
  own;
- the submitting thread then stands at `refreshing.end()` (`host.rs:6644`)
  until **all** of it is done, and only then walks the lists' steps
  (`HostList::run_deferred`, `host.rs:8559`) and gives the copies to shaders
  and to the card.

Measured on that path, in run84's frame line (the term is
`the submitting thread was X ms at the ends of the last two kinds`,
`BESIDE[8]`, `host.rs:8827`/`6651`):

| counter (run84, 110 frame lines, recomputed) | median | p90 | last-30 median | max |
| --- | ---: | ---: | ---: | ---: |
| submit thread at `refreshing.end()` (shares the counter with the snapshot spread, §2) | 24.5 ms | 35.2 | 31.8 | 56.4 |
| the beside thread's refreshes-ahead work itself (30.6 spreads a frame) | 24.6 ms | 34.3 | 30.6 | — |

The wait and the work are the same number: essentially none of the refresh work
is overlapped away, it is added to the frame end to end. That is why this is the
largest refresh wait on the submitting thread and the one T003 selects.

This note does **not** compare it with the heap-views pass waited for at a
list's close (`HostList::take_coming`, `host.rs:7471` → `aside::Coming::wait`,
`host/aside.rs:26`): that is a wait for *discovering* which refreshes belong in
a list, its producer streams into a vector that must be spliced into the list's
steps at a recorded place (a list-local stream, not a copy-local one), and this
note has not audited that counter's engagement in run84, so it cites no figure
for it. The snapshot spread shares `BESIDE[8]`; its work is 3.0 ms median over
13.3 spreads a frame, small enough that its wait hides inside the refresh
barrier's, and T004 leaves it as it is.

klbf-lab's writer-preferring byte-range mapping lock stays rejected: it adds a
lock over title memory, its remap/remap order can strand a later writer behind a
finished earlier one, and this path has a measured current wait rather than a
speculated one. This note adds **no** lock over title memory and no writer
serializer; it narrows an existing consumer wait and nothing more.

## 2. What the wait actually covers

Two values share `BESIDE[8]`: the refreshes' `refreshing.end()` (`host.rs:6644`)
and the snapshots' `snapping.end()` (`host.rs:6764`). The beside refresh work is
~8× the snapshot work per frame (24.6 ms against 3.0 ms), so the refresh barrier
is the dominant part; the counter does not split them. That split is the first
thing T004 must instrument (§11.5), because it is the only remaining ambiguity
in the size of what it is attacking.

`refreshing.end()` is `Begun::end` (`host/beside.rs:178`): it runs the work
itself if the kept thread has not begun it, and otherwise waits on the cell's
`Condvar` until the whole closure returns. The closure is
`Batch::ahead_of_steps` (`host.rs:9735`) — on this path `Batch::refresh_ahead`
(`host.rs:10049`) — and the work ends in `wide_each` (`shadow.rs:1986`), while
`wide()` (`shadow.rs:1910`) returns only when every number handed out has
completed — so **the smallest unit at which anything is observable today is the
whole spread.** Below that there is nothing to read: no per-copy flag, no
partial result, and the memo that the steps walk will consult (`Batch::ahead`)
is filled in before any byte moves.

## 3. Function and state trace, producer to waiter

```
 TITLE THREAD               SUBMITTING THREAD                                plan worker / victory-beside / wide pool
     │
     │ HostList::defer_refresh(C,a,l)  → Deferred.copies: Step::Refresh        (host.rs:8161)
     │ HostList::defer_gpu_write(C,a,l)→ Deferred.copies: Step::GpuWrite
     ▼
 HostList::close()  (host.rs:7433)
     └─ take_coming() (host.rs:7471) → aside::Coming::wait (host/aside.rs:26)   (not this path)
     ▼
 Host::submit (host.rs:6389)                       [submission lock; one submission preparing at a time]
     ├─ shadow::preparing(n) (shadow.rs:1273)                      PREPARED := n
     ├─ watch::ask_once(ranges) (watch.rs:1198), on victory-beside at 6422   journal.kept, journal.ahead := asking N
     ├─ Batch::refresh_ahead (host.rs:10049)
     │     plan = [(Arc<Shadow>, Runs)]   one per copy, runs sorted and disjoint (Runs::tidy, host.rs:9103)
     │     ahead.add_exact(...) (host.rs:9073)                     MEMO WRITTEN BEFORE ANY WORK
     │     beside::begin(|refreshing| batch.ahead_of_steps(...))    (host.rs:6603, host/beside.rs:157)
     │                                        ────────────────►  wide_each (shadow.rs:1986)
     │                                                             per copy: Shadow::update(C, [from,to))
     │                                                                (host.rs:9832 → shadow.rs:4837)
     ├─ stale_under_flights(runs) (host.rs:3627)                    reads Shadow.pending, Shadow.copied
     │                                                              (host.rs:6611)
     ├─ refreshing.end() (host.rs:6644)  ◄──────── WAIT #1 ───────  barrier: the whole plan
     │        BESIDE[8] (host.rs:6651)                              Begun::end (host/beside.rs:178)
     ▼
 run_deferred, per list (host.rs:8559)
     ├─ Step::Refresh  → Batch::add (host.rs:9754)      ahead.holds(span)? skip : refreshes[]
     ├─ Step::GpuWrite → Batch::flush_one (host.rs:9783) + Shadow::writing → snapshot note
     ├─ Step::Copy | Run | Placed → Batch::title_written (host.rs:9857) → flush(); ahead.clear()
     └─ batch.flush() (host.rs:10145) → flush_all (host.rs:10163) → wide_each → Shadow::update
     ▼
 ExecuteCommandLists (host.rs:6848)          ← the copy must hold the title's bytes here
 take_snapshots (shadow.rs:2031)             ← and here: the "before" image the compare uses
```

The producer for the copy bytes is `Shadow::update` (`shadow.rs:4837`): it asks
the write watch for the pages written since the copy last took them
(`watch::writes`, `watch.rs:1364`), copies the gaps around declared ranges
(`walk_stale`, `shadow.rs:5454`; `take_parts`, `shadow.rs:5636`), and raises the
copy's notes. Everything the submitting thread later trusts about the copy —
`copied.pages`, `copied.ranges`, `took`, the bytes — is written inside that one
call, per copy, under that copy's notes lock.

## 4. Generations

| generation | where | what it dates |
| --- | --- | --- |
| `Shadow.id` | `shadow.rs:158` | one number per copy ever made; addresses are reused, ids are not |
| `copied.pages[page] = N` | `shadow.rs:34` | asking N after which that 4 KiB page was last taken; raised only, never lowered |
| `copied.ranges` + `took` | `shadow.rs:42`, `shadow.rs:99` | the last few and longest ranges taken whole, and a counter that invalidates summary answers |
| `ranged_seq` / `ranged[2]` | `shadow.rs:104` | seqlock mirror of the two hottest range notes (`VICTORY_QUICK_ASK`) |
| journal `written[page] = N`, `ahead = [first,last]`, `kept` | `watch.rs:1364`, `watch.rs:1198` | the writing asking of a page, and the submission's one asking: `ask_once` sets `kept` and `ahead` (`watch.rs:1276`–`1277`), `ask_ahead` returns while it stands (`watch.rs:973`), `ask_once_end` (`watch.rs:1281`) clears it |
| `Shadow.pending` + `Flights` | `shadow.rs:115`, `shadow.rs:1297` | ranges flights in the air may write, with the submission that declared each; `stale_under_writes` (`shadow.rs:4521`) is what reads them |
| `DONE_WITH[0]`/`[1]` | `shadow.rs:2014` (static), `shadow.rs:4427`, `shadow.rs:4437` (the two adds) | begun / over counts of declared ranges leaving a copy; the `again` bracket (§10, R2) |
| `PREPARED` | `shadow.rs:1269` | the submission being prepared |
| `Batch.ahead`, `Batch.front` | `host.rs:9173`, `host.rs:9181` | **this submission's memo**, inline path only: which runs are "already refreshed ahead" |
| slot watermark (proposed) | — | runs of one copy completed in the plan, monotone |
| `pending_epoch` (proposed) | — | per copy, bumped under `pending`'s lock in `writing` (`shadow.rs:4099`) and in `copy_back_done` (`shadow.rs:4427`–`4437`): "the copy's declared set changed" |

The last two rows do not exist. The watermark says how far a copy has got; the
epoch is the per-copy fact that tells a point of use whether the run it is about
to claim still describes the copy it ran on (§10, R2).

## 5. Why the barrier is load-bearing (not just conservative)

`Batch::add` (`host.rs:9754`) answers "already refreshed ahead" from
`Runs::holds` (`host.rs:9062`), and `Runs::add_exact` (`host.rs:9073`) is
deliberately exact — it never joins across a gap, and at its 32-run cap it
forgets the *smallest* run, because a memo that understates costs a redundant
refresh and one that overstates skips a needed one. Three facts make dropping
the barrier unsafe as it stands:

1. **The memo precedes the work.** `refresh_ahead` writes `self.ahead` for every
   planned run, then starts the spread (`host.rs:10071`–`10085`). Between those
   two lines the memo is a promise, not a fact.
2. **The notes are raised before the bytes move.** `walk_stale` marks
   `copied.pages[page] = now` inside the walk, and the bytes are copied after
   the notes' lock is dropped, in `take_later`→`take_parts`
   (`shadow.rs:4913`, `shadow.rs:5636`). The source says so itself: "the
   pages are noted as taken, as they are below before a byte of them is"
   (`shadow.rs:5595`).
3. **The consumer reads the notes and the bytes.** `Shadow::writing`
   (`shadow.rs:4099`) takes the `before` snapshot out of the copy for the
   compare that follows the flight, and the card reads the copy when the list
   runs. A consumer that arrives in the window of (2) sees "taken at now, bytes
   not there" and then either snapshots or submits a copy that lacks the title's
   bytes in the gap. That is a lost title write, not a slow frame.

So the requirement is precise: **no quantum of work on a copy may still be in
flight when that copy is refreshed, declared, snapshotted or given to the card**
(§10, R1). The barrier enforces that for everything at once; the design keeps
the requirement and moves its enforcement to each copy's point of use.

One dependency the barrier does *not* carry is worth stating because it looks
like one: `stale_under_flights` (`host.rs:3627`) legitimately runs *beside* the
refresh. `Shadow::update` only walks and notes the gaps around declared ranges;
a page that holds a declared range in part is never noted, and a page wholly
inside a gap cannot be inside a declared range. So `stale_under_writes`
(`shadow.rs:4521`) reading `copied` while a refresh of the same copy runs cannot
be told "not stale" about a page the title wrote in a declared range. That
argument is what `refresh_beside`'s comment (`host.rs:3578`) encodes, and it is
unchanged by this design — with one obligation: a per-run readiness scheme must
not move the noting of *declared* pages into the refresh path (§11.4).

## 6. The smallest safe readiness unit

**One planned run of one host copy** — a `(copy, [from, to))` pair from the
plan — **published when `Shadow::update` has returned for it.**

Why not smaller: a run is the unit `Shadow::update` publishes. Splitting it
would mean splitting the notes' protocol (`walk_stale`'s page marking, the
`ranged` entry, `took`), which is the thing that makes the copy's freshness
answerable at all.

Why not larger: a run is also the finest thing a caller can need, and copies are
independent (§7), so a per-copy *publication* would leave the
constants-ring/result-tail case (one copy, runs far apart: `Runs`' doc,
`host.rs:9011`) unable to say which part is ready. The per-copy unit is what
exists today.

Publication is per run (one release-store of the copy's watermark after each
run), but **consumption is per copy and per copy only** (§10, R1): a point of use
joins the copy's whole slot, because a caller that updated only "the rest of the
runs it needs" while the plan still held another run of the same copy would put
two `Shadow::update`s on one copy — the run27 shape. The watermark is therefore
a publication and a diagnostic, not a licence to consume a prefix.

The consumption predicate stays `Runs::holds(span)`: a step whose span lies
across a gap is still refreshed rather than skipped.

## 7. Independent ranges

- **Across copies: independent.** Each copy has its own buffer, own notes, own
  `Arc<Shadow>`; `flush_all` hands one job per copy (`Batch::jobs`,
  `host.rs:10280`), and the reason is a deadlock in run27, not a preference: a
  copy's page notes are not re-entrant on one thread (`runs-hang.md`, the
  deadlock note the source cites; `shadow.rs:5467`). Two copies' runs may
  therefore run, complete and publish in any order.
- **Within a copy: ordered.** `Runs` are sorted, disjoint, never dropped
  (`Runs::tidy`, `host.rs:9103`), and executed in that order in **one** job.
  Nothing of a copy runs twice at once, which is what lets a watermark be the
  publication and what forbids consuming a prefix.
- **Shared, and unchanged:** the write-watch journal is one lock (`JOURNAL`,
  `watch.rs:286`); the submission's asking is one `ask_once` (`watch.rs:1198`)
  made before the plan (`host.rs:6422`), and `ask_ahead` returns at
  `watch.rs:973` only while that asking stands — `ask_once_end` (`watch.rs:1281`,
  called at `host.rs:6694` after the walk's flush) clears `kept` and `ahead`, so
  later flushes ask the kernel again. The wide pool and the guards' shard locks
  are shared with the title's threads.

**At most one `Shadow::update` per copy at a time**, across everything: the
plan's one job per copy; a caller's update only after the copy's whole slot is
joined (R1), never a prefix; the inline second pass after `again` only after
void+join; the ordinary `flush` likewise. This is what keeps the run27 hazard
out of the design as well as out of the pool.

## 8. Mapping, remap, destruction

- **Lifetime under a job.** The plan holds `Arc<Shadow>` for every copy until it
  is dropped, so `let_go_idle` (`shadow.rs:3674`) cannot evict a copy under a
  refresh — it requires `Arc::strong_count == 1` — and `Shadow::drop`
  (`shadow.rs:3296`) cannot run while a job is in flight. T004 must keep the
  plan owning the `Arc`s and must not borrow list references into the work
  (today's closure borrows `runs` and `own`; that borrow is exactly what forces
  `Begun::drop` to wait for a running job, `host/beside.rs:196`, and it is the
  first thing §11.1 removes).
- **Title mapping changes.** `title_memory_remapped` (`watch.rs:5953`) and
  `title_memory_unmapping` (`watch.rs:5965`) each take a `Remapping` guard — the
  write side of `MAPPING` (`watch.rs:5652`, `watch.rs:5656`) — and give write
  access back / drop guarded blocks for the changed range; a refresh that cannot
  ask the kernel falls to the guards, and one that finds memory not write-watched
  copies the range whole (`update_gap`, `shadow.rs:5134`; the whole-range copy at
  `shadow.rs:5159`). None of that changes here. What T004 must not do is add a
  lock that makes a refresh hold title memory against the runtime's remapping:
  that is the shape already rejected (§1).
- **Title memory released (`mark_dead`, `shadow.rs:3923`).** `Shadow::update`
  returns 0 immediately for a dead copy (`shadow.rs:4846`): there is nothing to
  bring up to date, and copying from a freed range would put zeros over bytes
  the card reads. For readiness a dead copy is a **completed and claimable**
  one: its runs are no-ops, `update` reads nothing, and there is nothing to
  repair. A flight may still have declared a range when the title released the
  memory, so `pending_epoch` may still move; the conservative refusal is
  harmless because the ordinary `update` also returns 0 for a dead copy. A copy
  marked dead *during* a plan is the same: its remaining runs complete as
  no-ops; a later refresh of the new view uses a different copy.
- **In-place copies** (`place.is_some()`) refresh nothing (`shadow.rs:4840`) and
  are likewise completed and claimable.
- **Second copy of the same title bytes.** A window copy and a buffer copy over
  the same memory are different `Shadow`s with different notes; neither writes
  title memory, so they do not invalidate each other. Only a `Step::Copy`, a
  `Step::Run` or a placed copy of ours does (§10, R4).

## 9. Failure and refusal paths

| situation | today | required after T004 |
| --- | --- | --- |
| worker not started / spawn failed | `begin` runs the work inline before returning (`host/beside.rs:167`–`172`) | `spawn_plan` runs `plan.run()` inline and publishes `Done` before returning; zero waits |
| another plan still outstanding when one is spawned | — | impossible by construction (submission lock + `resolve_all`); a `debug_assert` and, in release, `fail(..)`: a second plan would be a second `update` of one copy (§11.1) |
| a `Shadow::update` panics on a wide worker | **not contained**: `wide`'s per-job wrapper decrements the outstanding count *after* `job()` (`shadow.rs:1925`–`1932`), so a panic on a pool worker skips the decrement and the joining thread waits at `shadow.rs:1952`–`1955` for ever; only a panic on the beside thread itself reaches `Cell::run`'s `catch_unwind` (`host/beside.rs:44`–`60`) | per-number `catch_unwind` inside `Plan::run`: the slot is published `Failed`, every waiter is woken, the submission calls `fail(..)` and the plan's panic resumes on the submitting thread. This guard is a **prerequisite**: without it the current code hangs |
| the `victory-plan` worker dies outside a number's guard | the current `wide` panic leaves the joiner waiting | an outer `catch_unwind` around the whole `Plan::run` publishes `Failed` and wakes every waiter; a dead worker is restarted or the submission `fail`s. A popped plan is still outstanding and must never be treated as an empty queue |
| plan abandoned while running (unwinding) | — | allowed only because the paths that abandon are the paths that end in `fail(..) -> !` (`host.rs:1141`): the process is gone before any other thread refreshes those copies. No non-fatal path may drop a plan without joining it (§11.2 step 9) |
| copy/span not in the plan | `Batch::add` misses `ahead` and queues it in `refreshes`; the next `flush`/`flush_one` refreshes it (`host.rs:9770`, `host.rs:9788`) | unchanged |
| copy in the plan, its slot joined, `pending_epoch` unchanged | impossible today (the barrier) | claim what `Runs::holds` covers; any span the plan never covered stays in `refreshes` and is updated now — it cannot overlap a plan run, the slot is joined |
| copy in the plan, its slot joined, `pending_epoch` changed | the submission-wide `done_with` bracket fires `again` only if the departure fell inside `[6596, 6614]` (`host.rs:6596`, `6614`; verdict at `6659`–`6670`) | **refuse the whole slot's claim and refresh it plainly**: the run's skipped ranges are exactly the ones that moved, and a plain `Shadow::update` recomputes `busy` from the live set (§10, R2) |
| a range still declared at the point of use | `stale_under_flights` at `6611` decides merge or settle; `Shadow::writing` declares the walk's own ranges | unchanged: a refused claim is finished by the ordinary path, and a still-declared range keeps its existing treatment |
| a settle would be needed while the plan is live | — | a point of use never settles: it refuses the claim and refreshes plainly (§10, R2). The only settle inside the plan's life is the `!stale.is_empty()` branch (`6617`–`6618`), which voids and joins first because a settle lands title memory no in-flight asking can see |
| a texture refresh under a remapping | `VICTORY_TEXTURE_NO_WAIT` leaves it for the next refresh (`texture.rs:471`) | **not** a model for copies: a texture a frame late is a picture a frame late; a copy a frame late is the card reading old title bytes. Explicitly refused |

## 10. Safety argument

Claim: after T004, whenever a step treats `[a, a+l)` of copy `C` as refreshed —
and whenever the submission gives `C` to shaders, to a snapshot or to the card —
`C` at `[a, a+l)` holds, for every byte, the value of title memory at that address
as left by every title write recorded in the submission's steps before that
step.

**R1 — the universal obligation (one rule, every site).** *Before any of: a
`Shadow::update` of `C`, a `Shadow::writing`/declaration of `C`, a snapshot taken
from `C`, or `C`'s bytes being read by the card, **no run of `C` remains in the
plan** — the copy's whole slot is joined, not merely the runs the caller needs —
and its claim is then resolved.* Resolution is: join the slot; R2; claim the
runs `Runs::holds` covers and leave the rest of the copy in `refreshes` for the
caller to `update`. "Joined" means every run of that copy has finished or
failed. A voided plan counts only when the void was paired with a whole-plan
join: voiding cannot cancel work already running. Either way nothing of that
copy is in the air when the caller's `update` starts. The watermark covering
the caller's span is **not** enough: the plan's next run of the same copy would
then run beside the caller's `update`, which is run27's shape again.

| site | what it does under R1 |
| --- | --- |
| `Batch::add` (`host.rs:9754`) | a `Step::Refresh` is not a use: it queues the span in `refreshes` **as today** and notes (copy, span) against the slot. No work, no claim acted on, and no span exists only in the slot — a claim that is later refused still leaves its span queued. |
| `Batch::flush_one` (`host.rs:9783`) | the use of `C`: resolves `C` (join its slot → R2), then drops from `refreshes` the spans the claim covers (`Runs::holds`) and `update`s the rest — **before** `Shadow::writing` and the snapshot. |
| `Batch::flush` → `flush_all` (`host.rs:10145`, `10163`) | resolve **every** copy in `refreshes` first, then drop the claimed spans, then `update` the rest. See the journal ordering below. |
| `flush_all`'s journal guard (`host.rs:10183`–`10193`) | the pre-pass holds `watch::read()` across `nothing_new_fast`, while a resolution's `update`→`writes` needs `journal_mut()` (`watch.rs:304`, taken at `watch.rs:1457`). `JOURNAL` is one `RwLock` (`watch.rs:286`), not re-entrant: a thread that held the read guard and then resolved would wait for a write lock its own process can never grant. **Resolve before taking the read guard**, and let the read-guard pass only drop spans — never `update`, never resolve. |
| `last_ahead` (`host.rs:9757`–`9762`) | not consulted on the plan path: its hit test cannot include the slot state, so a hit could skip an unresolved run. It stays for the inline path only. |
| the inline second pass after `again` (`host.rs:6669`) | allowed only after the first plan is voided **and joined** (§11.2 step 6): otherwise two `update`s of one copy run at once. |
| the card | guaranteed transitively: everything before `ExecuteCommandLists` (`host.rs:6848`) went through `add`/`flush`/`flush_one`, so every planned copy this submission uses is resolved; the end-of-walk `resolve_all` (§11.2 step 9) is the net, and its count of unresolved slots must be 0. |

**R2 — a departure is repaired, not validated.** The existing `done_with`
bracket closes at `host.rs:6614` — before the refresh ends — and its verdict is
computed at `6659`–`6670`, before the steps. A run that publishes after `6644`
(which is the whole point) can complete *after* a declared range left its copy,
having found that range declared and left it alone. **The window is real.** What
makes it safe is not a test of the live set, because by then the live set is the
wrong witness:

- a range leaves `pending` in `copy_back_done` (`shadow.rs:4427`), *after* the
  landing wrote its bytes into title memory;
- so `writes_pending_in` (`shadow.rs:4503`) and `stale_under_writes`
  (`shadow.rs:4521`) both answer **false** for that range — they look at the
  live set, where it is gone;
- and a settle cannot repair it either: a settle waits for flights and lands
  their bytes, it does not read title memory into a host copy.

The rule, therefore, is a repair: each slot records the copy's `pending_epoch` at
plan time (§4). At resolution, after the slot is joined:

1. **epoch unchanged** — the declared set the run saw was the live set and has
   not moved since; the claim stands, and the run copied every byte outside the
   declared ranges. Claim what `Runs::holds` covers.
2. **epoch changed** — claim nothing of that slot. Its spans stay in
   `refreshes`, and the caller's ordinary **plain `Shadow::update`** is the
   repair: `update` computes `busy` from the live `pending` set at that
   moment (`shadow.rs:4861`–`4871`), the departed range is no longer in it, and
   the span becomes a gap, so the title's bytes — the landed ones — are copied
   in. No merge, no settle, no test of the live set is asked to bless the
   claim.
3. a range that is *still* declared at that moment is not this rule's business:
   `update` skips it, exactly as the ordinary path does, and
   `stale_under_flights` at `6611` (merge or settle) already owns the
   title-wrote-inside-a-declaration question. A settle from a point of use is
   allowed only after voiding and joining the whole plan (`Host::settle` lands
   title memory that no in-flight asking can see); in the current flow the only
   such settle before `resolve_all` is the `6617`–`6618` branch, which §11.2
   step 4 joins. (`WHY_SYNC` and the sweep settle run before the plan exists;
   `WHY_MOST` at `6732` runs after `resolve_all`.)

`writing` bumps the epoch for this submission's own declarations too, so a copy
used more than once may conservatively refuse its claim. Those later spans were
never inside the plan window; the refusal costs no additional plan pass.

So the epoch is a *cheap detector of "this run no longer describes this copy"*,
and the response is always the same: drop the claim, refresh plainly. The
`done_with` bracket and `again` stay as a cheap *early* redo of the whole spread;
they are no longer what makes the design safe.

**R3 — no two `update`s of one copy.** One job per copy in the plan; a caller's
update only after that copy's whole slot is joined; the inline second pass only
after void+join; the ordinary `flush` likewise. (§7.)

**R4 — title writes void every claim.** `Batch::title_written` (`host.rs:9857`)
flushes, then clears `ahead`; the plan is voided at the same instant, and
`Deferred::title_written` (`host.rs:2740`) keeps doing so for a list's own copies
and fills. `refresh_ahead` already stops the plan at the first such step
(`host.rs:10062`, `break 'steps`), so plan and window are coextensive. The one
conditional case is `Step::Placed`: `title_written()` is called only when the
step is `free` (`host.rs:8629`–`8634`), which is exactly when `Placed::prepare`
writes title memory — with `!free` it returns before the destination copy
(`host/place.rs:99`–`101`) and writes only the list's upload memory. Claims
therefore survive only where no title write happened, and T004 must keep the
clear *before* the write. `refresh_ahead` breaks at any `Placed`, so no claim
refers to a span a `Placed` step could overwrite.

**R5 — the beside-beside edge stays disjoint.** The refresh must keep walking
only the gaps around declared ranges, and must keep not noting pages inside
them, so that `stale_under_writes` may still run concurrently (§5). A test must
interleave the two on one copy and assert that no page the title wrote inside a
declared range is ever answered "not stale".

**R6 — everything else is a refusal or a completion.** Missing slot, failed
plan, a copy that went dead or in place: each has exactly one answer in §9 —
completed, claimed, refreshed by the caller, or the submission fails loudly.
There is no path on which a consumer proceeds with a run it did not see
resolved, and no path on which two updates of one copy are in flight.

Given R1–R6 the claim holds: every read of `C` is preceded by its slot being
joined (R1); a joined slot is either claimed — its declared set unchanged, so
what the run skipped is still declared and owned by `stale_under_flights`/the
declaration order — or refused, in which case a plain `update` copies title
memory as it is now (R2); title writes void claims (R4); no two updates of a
copy overlap (R3); and the journal lock is never held across a resolution (R1's
table). The failure modes that remain are the ones that exist today: a crash or
a `fail`, never a stale read.

## 11. The implementation surface, exactly

### 11.1 Ownership and execution surface

Today `refreshing: Option<Begun<'_, Duration>>` (`host.rs:6534`) borrows
`&mut batch`, `runs` and `own` through a lifetime transmute
(`host/beside.rs:157`–`161`), which is why `Begun::end` must be reached
(`host.rs:6644`) or `Begun::drop` must wait for a running job
(`host/beside.rs:196`). Keeping that type means keeping one of the two; both are
the barrier. Both go, on this path only:

```rust
// host.rs, near Batch
struct Plan {
    slots: Vec<Slot>,                 // one per copy, in `by_copy` order
    state: Mutex<PlanState>,          // Queued | Running | Done | Failed | Voided
    done: std::sync::Condvar,
}
struct Slot {
    shadow: std::sync::Arc<crate::shadow::Shadow>,
    runs: Runs,
    done: std::sync::atomic::AtomicU32,   // runs completed, monotone (release-store)
    pending_epoch: u32,                   // the copy's, at plan time (§10, R2)
}
```

- `Batch::plan: Option<Arc<Plan>>` (a new field beside `Batch`'s) is the
  submission's handle; the worker holds a second `Arc` for the length of its
  run, and nothing borrows.
- `Batch::refresh_ahead_plan(...) -> Option<Arc<Plan>>` is `refresh_ahead`'s
  planning half: same `written_spans` + `by_copy`, but it fills the plan's slots
  instead of `self.ahead`, and it never touches a copy.
- **Execution surface: a worker of its own, not the kept thread.** A second
  long-lived thread `victory-plan` in `host/beside.rs`, with its own
  `Mutex<VecDeque<Arc<Plan>>>` + `Condvar` and its own spin (the `KEPT` pattern
  at `host/beside.rs:71`–`119`, not a thread per submission). `spawn_plan` pushes
  and returns; the worker pops and calls `Plan::run`, which sets `Running`, calls
  `wide_each` over the slots (per number: runs in order, per-run `catch_unwind`,
  watermark store, notify), then publishes `Done`/`Failed`. An outer
  `catch_unwind` covers the whole `Plan::run` as well, publishing `Failed` and
  waking waiters if its own bookkeeping panics; the dead worker is restarted or
  the submission `fail`s rather than accepting another plan. `began`/`ended`
  timings move here, so `BESIDE[3]`/`[4]` keep their meaning.
  - Why not `KEPT`: `KEPT` serves the asking and, later, the snapshots
    (`host.rs:6710` → `snapping.end()` at `6764`). One thread serving both
    queues the snapshot job behind the plan closure, so `snapping.end()` would
    absorb whatever the plan had left and the `6644` barrier would simply move
    to `6764`.
  - Ordering: `KEPT` and `victory-plan` never wait on each other; the only
    shared state is the wide pool and the per-copy locks. Both call `wide_each`
    /`wide`, each with its own outstanding counter (`shadow.rs:1910`,
    `1952`–`1955`). A plan number can nest `take_parts`' spread; that is safe
    because R1/R3 permit only one `update` per copy and the parts take no notes
    lock, not because the plan never blocks. Per-number `catch_unwind` keeps a
    plan job from killing a drainer, so plan and snapshots may overlap.
  - Why overlap cannot violate the per-copy rules: a copy is snapshotted only
    after it was declared at a `Step::GpuWrite`, and `flush_one` joins that
    copy's slot before `Shadow::writing` notes it (`host.rs:8675`–`8690`), so at
    `take_noted` time no run of a snapshotted copy is in flight. The plan's
    remaining work at that moment is on other copies.
  - Backpressure: queue depth 1 and one plan outstanding, including the plan
    the worker has popped and is running. `Host::submit` holds the submission
    lock and `resolve_all` joins before it returns, so a second plan cannot be
    spawned while the first is outstanding. `spawn_plan` asserts that no plan is
    outstanding—not merely that the queue is empty—and calls `fail(..)` in
    release if one is (a second plan would be a second `update` of one copy).
  - If the thread could not be spawned, `spawn_plan` runs `plan.run()` inline,
    as `begin` does today.
- **Consequences.** No borrow of `Batch`, the lists or `own`; no lifetime
  transmute; `Plan` has no `Drop` work and cannot cancel anything. A plan
  dropped by an unwinding path is abandoned — and that is allowed only because
  those paths end in `fail(..) -> !` (`host.rs:1141`); the process is gone
  before another thread can refresh those copies. `Begun` stays for the two
  pieces that do borrow (`ask_beside` at `host.rs:6422`, the snapshots at
  `6710`).

### 11.2 Control flow in `Host::submit`, line by line

1. `6603`–`6607`: `let plan = batch.refresh_ahead_plan(runs, &parts, own);`
   (an `Option<Arc<Plan>>`, `None` when nothing is due), then
   `batch.plan = plan.clone(); beside::spawn_plan(plan);`. The local is used
   only to spawn: **`batch.plan` is the handle for the rest of the submission**,
   and steps 4–6 go through `batch`. `done_with[0]` (`6596`) unchanged.
2. `6611`: `stale_under_flights(runs)` unchanged.
3. `6614`: `done_with[1]` unchanged — it keeps the *early* `again` trigger and
   its diagnostic meaning, and stops being the correctness rule (§10, R2).
4. `6615`–`6626` (the `!stale.is_empty()` branch): `refreshing.take().end()` at
   `6617`–`6618` becomes `batch.void_and_join_plan();`. One of the two joins, and
   required for a reason beyond the copies: the branch may settle, and a settle
   lands title memory that no in-flight asking can see (§10, R2 case 3).
5. **Delete `6641`–`6658`** — `beside_done` and `refreshing.end()` at `6644` go.
   `BESIDE[8]` (`6651`) becomes the sum of per-copy waits, recorded in
   `Plan::slot_waited`.
6. `6659`–`6670`: the `again` verdict is computed as today
   (`done_with[1] != done_with[0]`, or `stale_settled`); when it is `Some`,
   `batch.void_and_join_plan()` runs **before** `batch.again(textures)`
   (`6666`) and `batch.ahead_of_steps(...)` (`6669`). Both are the paths that
   already waited in the old code (`6618`, `6644`), and both are rare
   (`BESIDE[5]` = 1.4 a frame median in run84).
7. `6668`: `if beside_done.is_none() || again.is_some()` becomes
   `if batch.plan.is_none() || again.is_some()` — a submission that was not
   behind flights (no plan) keeps today's inline pass, and so does one whose
   plan `again` voided. The inline pass never runs beside a live plan.
8. Inside the walk: `Batch::add` queues the span exactly as today and notes it
   against the slot; `flush_one` and `flush` resolve the copy (join its slot →
   R2) and drop from `refreshes` only what the claim covers
   (`Batch::resolve(copy) -> Resolved { Claimed, Refused, Absent }`).
9. Immediately before `batch.flush()` (`6693`): `batch.resolve_all()` — joins
   any slot the walk did not reach and counts it. By construction every planned
   copy has its `GpuWrite` before the `break 'steps` (`host.rs:10062`) and the
   walk reaches it or an earlier `title_written`, so this should not wait; the
   counter must be 0 and T004 asserts it. It exists so that **no plan outlives
   its submission**: a plan still running when the next submission starts would
   be a second `update` of the same copy.

What is *not* changed: `stale_under_flights` and `settle_stale`, the snapshot
spread, `Batch::flush`'s body (only the resolution in front of it), the
`done_with`/`again` rule, and the aside path.

### 11.3 What happens to the memo, `last_ahead`, the inline pass and `Placed`

- **`Batch.ahead` / `front`** (`host.rs:9173`, `9181`) stay exactly as they are
  for the **inline** path (`refresh_ahead` called from `Batch::ahead_of_steps`
  after `again`, and `refresh_front`). The plan path leaves `ahead` empty and
  consults only the slots; `flush_one`'s `ahead.remove` (`host.rs:9788`) is then
  a no-op, not a claim. "Never wider than the work" (§5) is therefore a property
  of the inline path only; the plan path cannot overstate because a slot only
  advances when `update` returns, and a claim is only made after the slot is
  joined.
- **`last_ahead`** (`host.rs:9757`–`9762`): kept for the inline path, not
  consulted on the plan path (§10, R1). One hash lookup more per `Step::Refresh`,
  against the 6,468 refresh steps a frame run84 reports.
- **The second inline pass** (`6669`): unchanged in what it does, but reachable
  only after void+join (step 6).
- **`Step::Placed`**: conditional clearing is correct as it stands and must stay
  conditional (§10, R4); the plan is voided inside `Batch::title_written`, which
  is the same call, so a `Placed` that writes title memory voids claims and one
  that does not, does not.

### 11.4 Must not change

`refresh_front`/`refresh_spans` (the `VICTORY_REFRESH_FRONT` path), the snapshot
spread, `stale_under_flights`' note reads, `Shadow::update`, `walk_stale`,
`take_parts` (in particular: pages inside declared ranges must keep not being
noted), the guards, the journal, `ask_once`'s single asking, and the aside path.

### 11.5 Diagnostics T004 must add

Split `BESIDE[8]` into the refresh wait and the snapshot wait (`host.rs:6651`,
`6764`). Per plan: slots planned, claimed, refused (epoch changed), failed;
slots joined at a point of use versus at `resolve_all`; per-copy waits (count and
ns); **occupancy** — ns the `victory-plan` worker is running a plan per frame —
and **remaining work at the first join** (runs still to do when a caller first
resolves a copy), which is the overlap the design actually recovers. Keep the
plan's own `began`/`ended` so `BESIDE[3]`/`[4]` keep their meaning, and count
`resolve_all`'s unresolved slots (must be 0).

## 12. Tests T004 must add

The existing bed is `mod refresh_tests` (`host.rs:12194`): real write-watched
memory, view memory with holes, 4,400 copies and a 174 MB heap, and
`refreshed_ranges_hold_title_memory` (`host.rs:12405`) already randomises title
writes, shader writes and overlapping copies and asserts a refreshed range
holds what title memory holds. Extend it; do not start a second bed.

- **Independent ranges:** two copies, one artificially slow; a submission that
  uses the fast one must complete without waiting for the slow one, and a second
  use that needs the slow one must wait only for it.
- **Whole-slot join (R1):** with a copy of two far-apart runs, a use that needs
  only the first must still wait for the second to finish, and the caller's
  `update` must not start while any run of that copy is in flight (the
  `cfg(test)` in-flight counter must never exceed 1).
- **True read-after-write:** a title write inside a planned run between plan and
  use is copied before the use; a `Step::Copy` before the use voids the claims
  and the ordinary flush refreshes from the new bytes.
- **R2, the departure repaired, not validated:** declare a range, let the plan's
  run skip it, then land the flight (bump `pending_epoch`, and have the landing
  write different bytes into title memory) *before* the point of use. The claim
  must be refused and the plain `update` must bring the landed bytes into the
  copy — a byte-level check, and an assertion that no settle was needed and no
  merge was attempted. The same case with the epoch unchanged must claim, to
  prove the fast path does not over-refuse.
- **R1 at every site, and the journal order:** `flush_one` resolves before
  `writing`; `flush_all` resolves before it takes `watch::read()`
  (`host.rs:10183`) — a test that resolves from a thread while another holds the
  read guard must show no deadlock and no blocked writer; `last_ahead` is not
  used on the plan path; `resolve_all` reports 0 unresolved on a normal
  submission; nothing planned-but-unresolved reaches `ExecuteCommandLists`.
- **No two updates of one copy:** the inline `again` pass joins before it starts;
  a refused slot's plain update happens after the join; the in-flight counter
  never exceeds 1 per copy.
- **Plan worker and snapshots overlap:** force a slow plan on a copy that is not
  declared yet, and snapshot another copy; `snapping.end()` must not include the
  plan's time, and the snapshotted copy's bytes must be untouched by the plan.
  Then force a plan still running when the walk ends and assert `resolve_all`
  reports it (a test-only switch), which is the case the counter must catch.
- **Refusal paths:** panicking run → slot `Failed`, all waiters woken,
  submission `fail`s and does not hang (this test currently hangs, §9); missing
  slot → inline refresh; no worker thread → inline, zero waits; in-place copy →
  completed and claimed. Kill the worker outside a number's guard: the outer
  guard publishes `Failed`, wakes waiters, and restart/fail prevents another
  plan from being accepted. The backpressure test must include a popped,
  currently running plan, not just one waiting in the queue.
- **Mapping change during a run:** `title_memory_unmapping`/`title_memory_remapped`
  over a planned copy's memory while its slot runs. The run must complete as a
  no-op for a copy that went dead and the slot must still be claimable; a later
  refresh of the new view must not read the old copy. Include a view copy whose
  pages are swapped between plan and use.
- **Destruction:** a plan alive while `let_go_idle` runs does not lose its copies
  (`Arc::strong_count`); a plan whose work panicked leaves no waiter; the worker
  queue is empty at the end of every submission.
- **R5 interleave:** a refresh of a copy and `stale_under_flights` on the same
  copy, interleaved, never answer "not stale" for a page the title wrote inside
  a declared range.

## 13. Evidence and what it does not say

Read from `run-dirs/leotux-run84/run84-trace.log` (existing, outside the
repository, not regenerated): the two rows of §1's table (recomputed over its 110
frame lines), the same line's `28.1 ms of refreshes ahead of the steps for 30.6`
and `3.0 ms of snapshots for 13.3`, `the submitting thread was 28.3 ms at the
ends of the last two kinds`, and `that thread began 72.7 of its 74.8 pieces of
work itself` — i.e. the inline fallback engaged about twice a frame and is rare
but live.

**Gaps that remain, in the order they block T004:**

1. `BESIDE[8]` does not separate the refreshes' barrier from the snapshots'. The
   refresh barrier's true size is therefore bounded above by 24.5 ms median, not
   known. First counter to add.
2. There is no counter for how many copies a plan holds, nor for how much of the
   submitting thread's work falls between the plan and the first use of each
   planned copy — the overlap the design can recover. It is unmeasured, so this
   note makes **no** saving forecast; the only honest bounds are "≤ the 24.5 ms
   the barrier costs" and "the refresh work itself stays".
3. No counter says how often a planned copy's use is reached before its slot is
   joined (the wait a per-copy design still pays), nor how often
   `pending_epoch` moves and a claim must be refused. `again` (`3.4` re-dos in
   the last run84 frame) is related and is not it.
4. Nothing measures whether the plan's work can be overlapped at all in practice:
   the walk's length between the plan and each copy's first use, and the plan's
   occupancy, are both unknown. §11.5 adds both counters before any claim of a
   gain.
