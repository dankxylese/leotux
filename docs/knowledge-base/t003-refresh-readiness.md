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
control-flow and ownership change that consumes it, and the revalidation that
keeps a late-publishing run from escaping the existing `again` rule. T004
implements that unit; nothing else here is in scope for T004.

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
- a thread of ours (`victory-beside`, `host/beside.rs:100`) refreshes those
  ranges (`Batch::ahead_of_steps`, `host.rs:9735`, which on this path is
  `Batch::refresh_ahead`, `host.rs:10049`, run through `wide_each`,
  `shadow.rs:1986`) while the submitting thread does the rest of its pre-step
  work;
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
 TITLE THREAD                    SUBMITTING THREAD                                   victory-beside / wide pool
     │
     │ HostList::defer_refresh(C,a,l)  → Deferred.copies: Step::Refresh        (host.rs:8161)
     │ HostList::defer_gpu_write(C,a,l)→ Deferred.copies: Step::GpuWrite
     ▼
 HostList::close()  (host.rs:7433)
     └─ take_coming() (host.rs:7471) → aside::Coming::wait (host/aside.rs:26)   (not this path)
     ▼
 Host::submit (host.rs:6389)                       [submission lock; one submission preparing at a time]
     ├─ shadow::preparing(n) (shadow.rs:1273)                      PREPARED := n
     ├─ watch::ask_once(ranges) (watch.rs:1198), beside at 6422      journal.kept, journal.ahead := asking N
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
| journal `written[page] = N`, `ahead = [first,last]` | `watch.rs:1364`, `watch.rs:1198` | the writing asking of a page, and the submission-wide asking (`ask_once`) window |
| `Shadow.pending` + `Flights` | `shadow.rs:115`, `shadow.rs:1297` | ranges flights in the air may write, with the submission that declared each; `stale_under_writes` (`shadow.rs:4521`) is what reads them |
| `DONE_WITH[0]`/`[1]` | `shadow.rs:2014`, `shadow.rs:4423` | begun / over counts of declared ranges leaving a copy; the `again` bracket (§10, R2) |
| `PREPARED` | `shadow.rs:1269` | the submission being prepared |
| `Batch.ahead`, `Batch.front` | `host.rs:9173`, `host.rs:9181` | **this submission's memo**, inline path only: which runs are "already refreshed ahead" |
| slot watermark (proposed) | — | `(plan = submission number, slot = run index)`: readiness of one planned run |
| `pending_epoch` (proposed) | — | per copy, bumped under `pending`'s lock in `writing` (`shadow.rs:4099`) and `copy_back_done` (`shadow.rs:4423`): "the copy's declared set changed" |

The last two rows do not exist. The watermark is the only new readiness state;
`pending_epoch` is the per-copy fact the point-of-use revalidation of §10 needs
and the submission-wide `DONE_WITH` bracket cannot give it.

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

So the requirement is precise: **a planned run may be claimed as done only after
`Shadow::update` has returned for it, and a copy may be given to shaders, to a
snapshot, or to the card only after every planned run of it that the submission
uses is resolved** (§10, R1). The barrier enforces both at once, for everything.
The design keeps both and moves the second one to the point of use.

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

Why not larger: the consumer only ever asks whether *one run* holds the span it
needs (`Runs::holds`, `host.rs:9062`), and copies are independent (§7). A
per-copy unit would leave the constants-ring/result-tail case (one copy, runs
far apart: `Runs`' doc, `host.rs:9011`) waiting for a run it does not use; a
per-spread unit is what exists today.

Because the runs of one copy are executed in order on one worker (§7), the
per-copy state collapses to a monotone watermark: `done[c] = k` means runs
`0..k` of copy `c` are done. Publication is one release-store of `k`; the fast
path is one acquire-load and an integer compare. No lock, no allocation per
copy, no per-copy condvar. A single `Mutex<PlanState>` + `Condvar` per plan
carries the waits (rare: only a copy whose use arrives before its run).

The consumption predicate is unchanged: `Runs::holds(span)` still decides
whether a span is covered, so a step whose span lies across a gap is still
refreshed rather than skipped.

## 7. Independent ranges

- **Across copies: independent.** Each copy has its own buffer, own notes, own
  `Arc<Shadow>`; `flush_all` hands one job per copy (`Batch::jobs`,
  `host.rs:10280`), and the reason is a deadlock in run27, not a preference: a
  copy's page notes are not re-entrant on one thread (`runs-hang.md`, the
  deadlock note the source cites; `shadow.rs:5467`). Two copies' runs may
  therefore run, complete and publish in any order.
- **Within a copy: ordered but publishable separately.** `Runs` are sorted,
  disjoint, never dropped (`Runs::tidy`, `host.rs:9103`), executed in that order
  in one job. Each run's `update` raises only its own pages' notes, so run `k`
  can be published before run `k+1` starts; that is what makes a watermark, and
  not a bitmap, sufficient.
- **Shared, and unchanged:** the write-watch journal is one lock
  (`watch::journal`), the asking for the submission is one `ask_once`
  (`watch.rs:1198`) made before the plan (`host.rs:6422`; on this path
  `ask_ahead` returns at `watch.rs:973` because the journal is `kept`), the
  kept-thread pool is shared, and the guards' shard locks are shared with the
  title's threads.

**At most one `Shadow::update` per copy at a time**, across everything: the
plan's one job per copy (first bullet), the inline second pass after `again`
(§11.2 step 6, which joins first), and the ordinary `flush`/`flush_one`
(§10, R1, which resolves the plan's slot for that copy before it updates). This
is what keeps the run27 hazard out of the design as well as out of the pool.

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
  the card reads. For readiness that is a **completed** run, not an unknown one;
  a plan that published "unknown" here would make the consumer wait or settle
  for a copy that will never be refreshed. A copy marked dead *during* the plan
  is completed the same way, and no claim on it survives: `is_dead` is re-read
  at the point of use (R2), so a run published after the memory went is never
  acted on.
- **In-place copies** (`place.is_some()`) refresh nothing (`shadow.rs:4840`) and
  are likewise completed.
- **Second copy of the same title bytes.** A window copy and a buffer copy over
  the same memory are different `Shadow`s with different notes; neither writes
  title memory, so they do not invalidate each other. Only a `Step::Copy`, a
  `Step::Run` or a placed copy of ours does (§10, R4).

## 9. Failure and refusal paths

| situation | today | required after T004 |
| --- | --- | --- |
| kept thread not started / spawn failed | `begin` runs the work inline before returning (`host/beside.rs:167`–`172`) | the plan runs inline in `spawn` and is `Done` before it returns; zero waits |
| a `Shadow::update` panics on a wide worker | **not contained**: `wide`'s per-job wrapper decrements the outstanding count *after* `job()` (`shadow.rs:1925`–`1932`), so a panic on a pool worker skips the decrement and the joining thread waits at `shadow.rs:1952`–`1955` for ever; only a panic on the beside thread itself reaches `Cell::run`'s `catch_unwind` (`host/beside.rs:44`–`60`) | per-number `catch_unwind` inside the plan's own closure: the slot is published `Failed`, every waiter is woken, the submission calls `fail(..)` (fail closed) and the plan's panic resumes on the submitting thread. This guard is a **prerequisite**: without it the current code hangs |
| plan abandoned while running (early return, unwinding) | — | allowed and harmless *only* because nothing is lent: the worker finishes into its own copies and publishes nothing. No path may abandon a plan and then touch its copies (§11.2 step 9) |
| copy/span not in the plan | `Batch::add` misses `ahead` and queues it in `refreshes`; the next `flush`/`flush_one` refreshes it (`host.rs:9770`, `host.rs:9788`) | unchanged |
| copy in the plan, its run done, nothing changed | impossible today (the barrier) | claim it: skip the runs `Runs::holds` covers |
| copy in the plan, its run done, a declared range left the copy or the title wrote inside one | the submission-wide `done_with` bracket fires `again` only if the departure fell inside `[6596, 6614]` (`host.rs:6596`, `6614`; verdict at `6659`–`6670`) | per-copy revalidation at the point of use (§10, R2): the claim is **voided** and that copy takes the existing merge-or-settle path (`settle_stale`, `host.rs:6356`), never a plain `update` over a declared range |
| flights settled after the plan began (`stale` non-empty) | plan ends at `6617`–`6618` before `settle_stale` | unchanged: void and join the plan there, then settle |
| a texture refresh under a remapping | `VICTORY_TEXTURE_NO_WAIT` leaves it for the next refresh (`texture.rs:471`) | **not** a model for copies: a texture a frame late is a picture a frame late; a copy a frame late is the card reading old title bytes. Explicitly refused |

## 10. Safety argument

Claim: after T004, whenever a step treats `[a, a+l)` of copy `C` as refreshed —
and whenever the submission gives `C` to shaders, to a snapshot or to the card —
`C` at `[a, a+l)` holds, for every byte, the value of title memory at that address
as left by every title write recorded in the submission's steps before that
step.

**R1 — the universal obligation (one rule, every site).** *Before any of:
`Shadow::update(C, …)`, `Shadow::writing(C, …)`/a declaration on `C`, a snapshot
of `C`, or `C`'s bytes going to the card, the plan's claim on `C` is resolved.*
"Resolved" means exactly one of: (a) the slot's watermark covers the runs the
caller needs **and** R2 revalidated `C`, or (b) the claim is voided and the
caller refreshes `C` itself (or routes it to `settle_stale`). The sites, and what
each does:

| site | what it does under R1 |
| --- | --- |
| `Batch::add` (`host.rs:9754`) | a `Step::Refresh` is not a use: it queues the span in `refreshes` **as today** and notes (copy, span) against the slot. No work, no claim acted on, and no span exists only in the slot — so a claim that is later voided still leaves its span queued. |
| `Batch::flush_one` (`host.rs:9783`) | the use of `C`: resolves the slot for `C` (wait its watermark → R2); then drops from `refreshes` exactly the spans the claim covers (`Runs::holds`) and `update`s the rest — **before** `Shadow::writing` and the snapshot. It resolves here, not later: this call is immediately followed by the declaration. |
| `Batch::flush` → `flush_all` (`host.rs:10145`, `10163`) | for each copy in `refreshes`, resolve its slot first (wait → R2); then drop the spans the claim covers and `update` the rest. A voided slot's spans are still in `refreshes`, so they are refreshed here. |
| `last_ahead` (`host.rs:9757`–`9762`) | not consulted on the plan path: its hit test cannot include the watermark, so a hit could skip an unresolved run. It stays for the inline path only. |
| the inline second pass after `again` (`host.rs:6669`) | allowed only after the first plan is voided **and joined** (§11.2 step 6): otherwise two `update`s of one copy run at once. |
| the card | guaranteed transitively: everything before `ExecuteCommandLists` (`host.rs:6848`) went through `add`/`flush`/`flush_one`, so every planned copy this submission uses is resolved; the end-of-walk `resolve_all` (§11.2 step 9) is the net, and its count of unresolved slots must be 0. |

**R2 — per-copy revalidation at the point of use (this replaces, not
supplements, the global bracket as the correctness rule).** The existing
`done_with` bracket closes at `host.rs:6614` — before the refresh ends — and its
verdict is computed at `6659`–`6670`, before the steps. A run that publishes
after `6644` (which is the whole point) can therefore complete *after* a
declared range left its copy, with the run having found that range declared and
left it alone: the copy's bytes there are stale, `again` has already been
decided, and nothing redoes them. **The window is real, not hypothetical**, and
it is exactly the window the barrier used to cover by covering everything.

So each slot records, at plan time, the copy's `pending_epoch` (§4). At the
point of use, after the slot's watermark is reached:

1. if `pending_epoch` is unchanged, the copy's declared set did not move during
   the run: the claim stands;
2. if it changed (or the copy is `dead`, or `watch::asked` cannot answer for the
   spans — `stale_under_writes` already returns true there), revalidate exactly
   as the submission does today: `writes_pending_in` over the slot's runs, then
   `stale_under_writes` (`shadow.rs:4521`). If it answers "not stale", the claim
   stands — but only for the spans that answer; the rest are owed;
3. if it answers stale, the claim is **voided** and the copy is finished by the
   same rule the submission uses — `settle_stale` (`host.rs:6356`), which already
   takes exactly this shape (`&mut submitted`, `runs`,
   `stale: Vec<(Arc<Shadow>, usize, usize)>`, `ranges`), so the point of use
   passes one entry. Two outcomes, and they are not interchangeable:
   `merge_under_writes` writes **only that copy** (and its snapshot), so it is
   safe beside the other slots; a **settle** waits for the card and lands the
   flights' title memory, which no in-flight refresh's asking can see. So a
   settle **voids and joins the whole plan first**; the copies it had not
   finished lose their claim, and their spans — queued in `refreshes` by
   `Batch::add` — are refreshed by the ordinary flush. A plain `update` is never
   used for a stale span: it would leave the declared ranges' title bytes out.
4. the same rule binds every `Host::settle` in the submission: a settle lands
   title memory, so the plan is voided and joined before it. In the current flow
   the only settle before `resolve_all` is the `!stale.is_empty()` branch
   (`6617`–`6618`), which is where §11.2 step 4 puts the join; the `WHY_SYNC`
   and sweep settles run before the plan exists, and `WHY_MOST` (`6732`) runs
   after `resolve_all`.

R2 is O(1) in the common case (one atomic compare) and exact in the rare one
(the same test the submission already makes). The `done_with` bracket and
`again` are kept as a cheap *early* redo of the whole spread, but they are no
longer what makes the design safe; a departure after `6614` is caught per copy.

**R3 — no two `update`s of one copy.** One job per copy in the plan; a copy's
inline refresh only after its slot is resolved (R1/R2); the inline second pass
only after void+join; the ordinary `flush` refreshes a copy only after its slot
is resolved. This is also what keeps the run27 wide-pool deadlock out (§7).

**R4 — title writes void every claim.** `Batch::title_written` (`host.rs:9857`)
flushes, then clears `ahead`; the plan is voided at the same instant, and
`Deferred::title_written` (`host.rs:2740`) keeps doing so for a list's own copies
and fills. `refresh_ahead` already stops the plan at the first such step
(`host.rs:10062`, `break 'steps`), so plan and window are coextensive. The one
conditional case is `Step::Placed`: `title_written()` is called only when the
step is `free` (`host.rs:8657`), which is exactly when `Placed::prepare` writes
title memory — with `!free` it returns before the destination copy
(`host/place.rs:99`–`101`) and writes only the list's upload memory. Claims
therefore survive only where no title write happened, and T004 must keep the
clear *before* the write. Note `refresh_ahead` breaks at any `Placed`, so no
claim refers to a span a `Placed` step could overwrite.

**R5 — the beside-beside edge stays disjoint.** The refresh must keep walking
only the gaps around declared ranges, and must keep not noting pages inside
them, so that `stale_under_writes` may still run concurrently (§5). A test must
interleave the two on one copy and assert that no page the title wrote inside a
declared range is ever answered "not stale".

**R6 — everything else is a refusal.** Missing slot, failed plan, dead copy,
in-place copy, unanswerable journal: each has exactly one answer in §9, and each
answer either completes the run or fails the submission loudly. There is no path
on which a consumer proceeds with a run it did not see resolved.

Given R1–R6 the claim holds: every read of `C` is preceded by a resolution of
its claim (R1); a resolution is either a completed run whose declared set did not
move, or a completed run revalidated against the journal (R2), or a refresh the
caller performed itself; title writes void the claims (R4); and only one
`update` of a copy is ever in flight (R3). The failure modes that remain are the
ones that exist today: a crash or a `fail`, never a stale read.

## 11. The implementation surface, exactly

### 11.1 Ownership: what replaces `refreshing`

Today `refreshing: Option<Begun<'_, Duration>>` (`host.rs:6534`) borrows
`&mut batch`, `runs` and `own` through a lifetime transmute
(`host/beside.rs:157`–`161`), which is why `Begun::end` must be reached
(`host.rs:6644`) or `Begun::drop` must wait for a running job
(`host/beside.rs:196`). Keeping that type means keeping one of the two; both are
the barrier. It is replaced, on this path only:

```rust
// host.rs, near Batch
struct Plan {
    slots: Vec<Slot>,                 // one per copy, in `by_copy` order
    state: Mutex<PlanState>,          // Queued | Running | Done | Failed | Voided | Abandoned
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
- `beside::spawn(work: impl FnOnce() + Send + 'static)` is a new ~10-line entry
  point beside `begin` (`host/beside.rs:157`): it pushes a `'static` job on the
  kept thread's queue (`KEPT`, `host/beside.rs:71`) with **no completion cell**.
  `Plan::run` is that job: it sets `Running`, calls `wide_each` over the slots
  (per number: runs in order, per-run `catch_unwind`, watermark store, notify),
  then publishes `Done`/`Failed`. `began`/`ended` timings move here, so
  `BESIDE[3]`/`[4]` keep their meaning.
- **Consequences.** No borrow of `Batch`, the lists or `own`; no lifetime
  transmute; `Plan` has no `Drop` work and cannot cancel anything. A plan
  dropped while running is simply abandoned: its worker holds its own `Arc`,
  finishes into copies it owns (a refresh is safe on its own), publishes into a
  state nobody reads, and no borrow can dangle. `Begun` stays for the two pieces
  that do borrow (`ask_beside` at `host.rs:6422`, the snapshots at `6710`).

### 11.2 Control flow in `Host::submit`, line by line

1. `6603`–`6607`: `let plan = batch.refresh_ahead_plan(runs, &parts, own);`
   (an `Option<Arc<Plan>>`, `None` when nothing is due), then
   `batch.plan = plan.clone(); beside::spawn(plan);`. The local is used only to
   spawn: **`batch.plan` is the handle for the rest of the submission**, and
   steps 4–6 go through `batch`, not through a second local. `done_with[0]`
   (`6596`) unchanged.
2. `6611`: `stale_under_flights(runs)` unchanged.
3. `6614`: `done_with[1]` unchanged — it keeps the *early* `again` trigger and
   its diagnostic meaning, and stops being the correctness rule (§10, R2).
4. `6615`–`6626` (the `!stale.is_empty()` branch): `refreshing.take().end()` at
   `6617`–`6618` becomes `batch.void_and_join_plan();`. This is one of
   the two joins, and it is required for a reason beyond the copies: the branch
   may settle the flights, and a settle lands title memory that no in-flight
   refresh's asking can see (§10, R2 case 4). The branch already paid the old
   barrier here.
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
   against the slot; `flush_one` and `flush` resolve the slot and drop from
   `refreshes` only what the claim covers (R1; the per-copy wait and R2 live in
   one helper, `Batch::resolve(copy) -> Resolved { Claimed, Refused, Absent }`).
9. Immediately before `batch.flush()` (`6694`): `batch.resolve_all()` — joins
   any slot the walk did not reach and counts it. By construction every planned
   copy has its `GpuWrite` before the `break 'steps` (`host.rs:10062`) and the
   walk reaches it or an earlier `title_written`, so this should not wait; the
   counter must be 0 and T004 asserts it. It exists so that **no plan outlives
   its submission**: a plan still running when the next submission starts would
   be a second `update` of the same copy (R3).

What is *not* changed: `stale_under_flights` and `settle_stale`, the snapshot
spread, `Batch::flush`'s body (only the resolution in front of it), the
`done_with`/`again` rule, and the aside path.

### 11.3 What happens to the memo, `last_ahead`, the inline pass and `Placed`

- **`Batch.ahead` / `front`** (`host.rs:9173`, `9181`) stay exactly as they are
  for the **inline** path (`refresh_ahead` called from `Batch::ahead_of_steps`
  after `again`, and `refresh_front`). The plan path leaves `ahead` empty and
  consults only the slots; `flush_one`'s `ahead.remove` (`host.rs:9788`) is then
  a no-op, not a claim. "Never wider than the work" (§5) is
  therefore a property of the inline path only, which is unchanged; the plan
  path cannot overstate because a slot only advances when `update` returns.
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
`6764`); per-plan counters for slots planned, slots claimed, slots voided by R2,
per-copy waits (count and ns), inline completions, unresolved at `resolve_all`
(must be 0), and `Failed`; and the plan's own `began`/`ended` so `BESIDE[3]`/`[4]`
keep their meaning.

## 12. Tests T004 must add

The existing bed is `mod refresh_tests` (`host.rs:12194`): real write-watched
memory, view memory with holes, 4,400 copies and a 174 MB heap, and
`refreshed_ranges_hold_title_memory` (`host.rs:12405`) already randomises title
writes, shader writes and overlapping copies and asserts a refreshed range
holds what title memory holds. Extend it; do not start a second bed.

- **Independent ranges:** two copies, one artificially slow; a submission that
  uses the fast one must complete without waiting for the slow one, and a second
  use that needs the slow one must wait only for it.
- **Per-run watermark:** with a copy of two far-apart runs, a span in the first
  is claimable while the second is still refreshing; a span in the gap is never
  claimable.
- **True read-after-write:** a title write inside a planned run between plan and
  use is copied before the use; a `Step::Copy` before the use voids the claims
  and the ordinary flush refreshes from the new bytes.
- **R2, the late departure:** make a declared range leave its copy *after*
  `done_with[1]` is read and after the verdict at `6659`–`6670` (i.e. between
  plan and the point of use, with the run publishing last). The copy must not be
  claimed: the point of use must void it and settle/merge, and a byte-level
  check must show the title's bytes are in the copy. Run the same case with the
  epoch unchanged to prove the fast path does not over-refuse.
- **R1 at every site:** `flush_one` resolves before `writing` (assert the copy is
  current when the snapshot is taken); `flush` resolves before its `update`;
  `last_ahead` is not used on the plan path; `resolve_all` reports 0 unresolved
  on a normal submission; a card-path test asserts nothing planned-but-unresolved
  can reach `ExecuteCommandLists`.
- **No two updates of one copy:** with a slow run, the inline `again` pass must
  join before it starts; assert at most one `update` in flight per copy (a
  `cfg(test)` counter in `Shadow::update`).
- **Refusal paths:** panicking run → slot `Failed`, all waiters woken, submission
  `fail`s and does not hang (this test currently hangs, §9); missing slot →
  inline refresh; no kept thread → inline, zero waits; in-place copy → completes.
- **Mapping change during a run:** `title_memory_unmapping`/`title_memory_remapped`
  over a planned copy's memory while its slot runs. The run must complete as a
  no-op for a copy that went dead, no claim may be acted on afterwards, and a
  later refresh of the new view must not read the old copy. Include a view copy
  whose pages are swapped between plan and use.
- **Destruction:** a plan alive while `let_go_idle` runs does not lose its copies
  (`Arc::strong_count`); a plan abandoned mid-run leaves nothing a later
  submission can double-update (the next `resolve_all`/`flush` refreshes after
  the worker finished); dropping a plan whose work panicked leaves no waiter.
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
   planned copy. That is exactly the overlap a per-run design can recover, and it
   is unmeasured, so this note makes **no** saving forecast; the only honest
   bounds are "≤ the 24.5 ms the barrier costs" and "the refresh work itself
   stays".
3. No counter says how often a planned copy's use is reached before its run is
   done (the wait a per-run design still pays), nor how often R2 voids a claim.
   `again` (`3.4` re-dos in the last run84 frame) is the only related number and
   is not it.
4. Whether `Step::Placed` and `Step::Copy`/`Run` between a plan and its use are
   common enough to void claims often is not measured. `refresh_ahead` stops at
   the first one, so a plan is at most one window long, but the distribution of
   windows per submission is unknown.
