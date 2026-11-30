# T003 — wait edges on one refresh path, and its smallest safe readiness unit

Status: design note, 2026-11-30, at master `0a921c6`. No production behaviour is
changed by this ticket and no game was launched for it. Every line number below
is of that commit in `victory-7900xtx/`; every millisecond figure is read or
recomputed from the existing run84 trace (`run-dirs/leotux-run84/`,
`run84-trace.log`, 110 frame lines) and is not a new measurement. No runtime
data is committed here.

This note selects **one** path — the refreshes a submission does *ahead of its
steps on a thread beside the submitting one*, and the barrier the submitting
thread stands at until that whole spread is done. It names the exact functions,
the state generations, the dependency edges, and the smallest unit at which
readiness can be published without allowing a stale read. T004 implements that
unit; nothing else in this note is in scope for T004.

## 1. The selected path

`VICTORY_REFRESH_AHEAD` (default on; `host.rs:9190`) with
`VICTORY_REFRESH_BESIDE` (default on; `host.rs:3598`) and `VICTORY_LIGHT_REFRESH`
on, which is how run84 ran. On this path:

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

| counter (run84, 110 frame lines) | median | p90 | last-30 median | max |
| --- | ---: | ---: | ---: | ---: |
| submit thread at `refreshing.end()` (+ the snapshot spread, §2) | 24.5 ms | 35.2 | 31.8 | 56.4 |
| the beside thread's refreshes-ahead work itself (30.6 spreads a frame) | 24.6 ms | 34.3 | 30.6 | — |
| the aside list-close wait, for comparison (`aside::WAITED`, `host/aside.rs:24`) | 11.2 ms | 16.4 | 12.1 | 137.6 |

The wait and the work are the same number: essentially none of the refresh work
is overlapped away, it is added to the frame end to end. That is why this is the
largest refresh wait on the submitting thread and the one T003 selects.

**Not selected, deliberately.** (a) The heap-views pass waited for at a list's
close (`HostList::take_coming`, `host.rs:7471` → `aside::Coming::wait`,
`host/aside.rs:26`; 11.2 ms median) is a wait for *discovering* which refreshes
belong in the list, not for refresh content; its producer streams into a vector
that must be spliced into the list's steps at a recorded place, which is a
different design (a list-local stream, not a copy-local one). (b) The snapshot
spread (`BESIDE[8]` shares its counter; work 3.0 ms median over 13.3 spreads a
frame) is small enough that its wait hides inside the refresh barrier's; T004
leaves it as it is. (c) klbf-lab's writer-preferring
byte-range mapping lock stays rejected: it adds a lock over title memory, its
remap/remap order can strand a later writer behind a finished earlier one, and
this path has a measured current wait rather than a speculated one. This note
adds **no** lock over title memory and no writer serializer; it narrows an
existing consumer wait and nothing more.

## 2. What the wait actually covers

Two values share `BESIDE[8]`: the refreshes' `refreshing.end()` (`host.rs:6644`)
and the snapshots' `snapping.end()` (`host.rs:6764`). The beside refresh work is
8× the snapshot work per frame (24.6 ms against 3.0 ms), so the refresh barrier
is the dominant part; the counter does not split them. That split is the first
thing T004 must instrument (§11), because it is the only remaining ambiguity in
the size of what it is attacking.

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
     └─ take_coming() (host.rs:7471) → aside::Coming::wait (host/aside.rs:26)   WAIT #0  (this path? no)
     ▼
 Host::submit (host.rs:6389)                       [submission lock; one submission preparing at a time]
     ├─ shadow::preparing(n) (shadow.rs:1273)                      PREPARED := n
     ├─ watch::ask_ahead(ranges) (watch.rs:968)                    journal.ahead := asking N   (synchronous)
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
| `Shadow.id` | `shadow.rs:79` (`id`) | one number per copy ever made; addresses are reused, ids are not |
| `copied.pages[page] = N` | `shadow.rs:31` | asking N after which that 4 KiB page was last taken; raised only, never lowered |
| `copied.ranges` + `took` | `shadow.rs:31`, `shadow.rs:99` | the last few and longest ranges taken whole, and a counter that invalidates summary answers |
| `ranged_seq` / `ranged[2]` | `shadow.rs:104` | seqlock mirror of the two hottest range notes (`VICTORY_QUICK_ASK`) |
| journal `written[page] = N`, `ahead = [first,last]` | `watch.rs:1364`, `watch.rs:968` | the writing asking of a page, and the submission-wide asking window |
| `Shadow.pending` + `Flights` | `shadow.rs:4521`, `shadow.rs:1297` | ranges in flight may write, with the submission that declared each |
| `DONE_WITH[0]`/`[1]` | `shadow.rs:2014`, `shadow.rs:4423` | begun / over counts of declared ranges leaving a copy; the `again` rule (§9) |
| `PREPARED` | `shadow.rs:1269` | the submission being prepared |
| `Batch.ahead`, `Batch.front` | `host.rs:9173`, `host.rs:9181` | **this submission's memo**: which runs are "already refreshed ahead" |
| plan slot (proposed) | — | `(plan = submission number, slot = run index)`: readiness of one planned run |

The last row does not exist. It is the only new state this design proposes, and
it exists because `Batch.ahead` is the wrong shape for readiness: it is a memo
of *intent*, filled before the work runs, consulted by a consumer that is only
safe because a barrier stands between the two.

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
uses is done.** The barrier enforces both at once, for everything. The design
keeps both and moves the second one to the point of use.

One dependency the barrier does *not* carry is worth stating because it looks
like one: `stale_under_flights` (`host.rs:3627`) legitimately runs *beside* the
refresh. `Shadow::update` only walks and notes the gaps around declared ranges;
a page that holds a declared range in part is never noted, and a page wholly
inside a gap cannot be inside a declared range. So `stale_under_writes`
(`shadow.rs:4521`) reading `copied` while a refresh of the same copy runs cannot
be told "not stale" about a page the title wrote in a declared range. That
argument is what `refresh_beside`'s comment (`host.rs:3578`) encodes, and it is
unchanged by this design — with one obligation: a per-run readiness scheme must
not move the noting of *declared* pages into the refresh path (§11, T004 must
not do that).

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

Because the runs of one copy are executed in order on one worker (see §7), the
per-copy state collapses to a monotone watermark: `done[c] = k` means runs
`0..k` of copy `c` are done. Publication is one release-store of `k`; the fast
path is one acquire-load and an integer compare. No lock, no allocation per
copy, no per-copy condvar.

The consumption predicate is unchanged: `Runs::holds(span)` still decides
whether a span is covered, so a step whose span lies across a gap is still
refreshed rather than skipped.

## 7. Independent ranges

- **Across copies: independent.** Each copy has its own buffer, own notes, own
  `Arc<Shadow>`; `flush_all` hands one job per copy (`Batch::jobs`,
  `host.rs:10280`), and the reason is a deadlock in run27, not a preference: a
  copy's page notes are not re-entrant on one thread (`runs-hang.md`, the deadlock note the source
  cites; `shadow.rs:5467`). Two copies' runs may therefore run, complete and publish in
  any order.
- **Within a copy: ordered but publishable separately.** `Runs` are sorted,
  disjoint, never dropped (`Runs::tidy`, `host.rs:9103`), executed in that order
  in one job. Each run's `update` raises only its own pages' notes, so run `k`
  can be published before run `k+1` starts; that is what makes a watermark, and
  not a bitmap, sufficient.
- **Shared, and unchanged:** the write-watch journal is one lock
  (`watch::journal`), the asking is made once for the whole plan before any job
  (`ask_ahead`, `watch.rs:968`), the kept-thread pool is shared, and the guards'
  shard locks are shared with the title's threads.

Two consequences T004 must respect: the plan's ranges must not need a second
ask after they have been published (the asking is the plan's, made before it);
and a copy that appears twice in one plan must be one slot with more runs, never
two jobs (the run27 deadlock).

## 8. Mapping, remap, destruction

- **Lifetime under a job.** The plan holds `Arc<Shadow>` for every copy until it
  is dropped, so `let_go_idle` (`shadow.rs:3674`) cannot evict a copy under a
  refresh — it requires `Arc::strong_count == 1` — and `Shadow::drop`
  (`shadow.rs:3296`) cannot run while a job is in flight. This is the same pin
  `Batch` provides today; T004 must keep the plan owning the `Arc`s and must not
  borrow list references into the work (today's closure borrows `runs` and
  `own`; that borrow is exactly what forces `Begun::drop` to wait for a running
  job, `host/beside.rs:196`).
- **Title mapping changes.** `title_memory_remapped` (`watch.rs:5953`) and
  `title_memory_unmapping` (`watch.rs:5965`) take the `MAPPING` write lock
  (`Remapping`, `watch.rs:5656`) and give write access back / drop guarded
  blocks for the changed range; a refresh that cannot ask the kernel falls to
  the guards, and one that finds memory not write-watched copies the range
  whole (`update_gap`, `shadow.rs:5134`; the whole-range copy at
  `shadow.rs:5159`). None of that changes here. What T004 must not do is add a
  lock that makes a refresh hold title memory against the runtime's remapping:
  that is the shape already rejected (§1c).
- **Title memory released (`mark_dead`, `shadow.rs:3923`).** `Shadow::update`
  returns 0 immediately for a dead copy (`shadow.rs:4846`): there is nothing to
  bring up to date, and copying from a freed range would put zeros over bytes
  the card reads. For readiness that is a **completed** run, not an unknown one;
  a plan that published "unknown" here would make the consumer wait or settle
  for a copy that will never be refreshed.
- **In-place copies** (`place.is_some()`) refresh nothing (`shadow.rs:4840`) and
  are likewise completed.
- **Second copy of the same title bytes.** A window copy and a buffer copy over
  the same memory are different `Shadow`s with different notes; neither writes
  title memory, so they do not invalidate each other. Only a `Step::Copy`, a
  `Step::Run` or a placed copy of ours does, and that is (§10, O4).

## 9. Failure and refusal paths

| situation | today | required after T004 |
| --- | --- | --- |
| kept thread not started / spawn failed | `begin` runs the work inline before returning (`host/beside.rs:167`–`172`) | all slots published done before the first consumer reads them; zero waits |
| work panics | `Cell::run` catches, `end()` resumes the panic on the submitting thread (`host/beside.rs:184`) | plan publishes **failed**; a consumer that needs a failed run calls `fail(..)` (fail closed, as today's panic does) and still resumes the panic at the plan's `end()` |
| copy/span not in the plan | `Batch::add` misses `ahead` and queues it in `refreshes`; the next `flush`/`flush_one` refreshes it (`host.rs:9770`, `host.rs:9788`) | unchanged |
| copy in the plan but its run not done | impossible: the barrier | resolve the obligation: wait on the plan's watermark for that copy, then claim it. **Not** an inline re-refresh (§5, facts 2–3) and **not** "leave it for the next refresh" |
| declared range left its copy during the spread | `done_with[0] != done_with[1]` → the refreshes are done again (`host.rs:6596`, `host.rs:6660`) | unchanged: the same counters must still bracket the plan, and the re-do must still clear the plan's claims |
| flights settled instead of merged | `settle_stale` (`host.rs:6356`) | unchanged |
| a texture refresh under a remapping | `VICTORY_TEXTURE_NO_WAIT` leaves it for the next refresh (`texture.rs:471`) | **not** a model for copies: a texture a frame late is a picture a frame late; a copy a frame late is the card reading old title bytes. Explicitly refused |

## 10. Safety argument

Claim: after T004, whenever a step treats `[a, a+l)` of copy `C` as refreshed —
and whenever the submission gives `C` to shaders, to a snapshot or to the card —
`C` at `[a, a+l)` holds, for every byte, the value of title memory at that address
as left by every title write recorded in the submission's steps before that
step.

Obligations, each with its code anchor:

- **O1 — no claim without completion.** The skip test is
  `Runs::holds(span) && done[copy] > run_index(span)`; `done` is published by a
  release-store after `Shadow::update` returned. A run in flight is never
  skipped. (`Batch::add`, `host.rs:9754`; `Runs::holds`, `host.rs:9062`.)
- **O2 — no consumption mid-update.** `Batch::flush_one` (`host.rs:9783`) and
  `Batch::flush`→`flush_all` (`host.rs:10163`) resolve owed runs before they
  return, so `Shadow::writing`'s snapshot (`shadow.rs:4099`) and the card's read
  (`ExecuteCommandLists`, `host.rs:6848`) both happen after the bytes are in.
- **O3 — the memo is never wider than the work.** `add_exact`'s exactness
  (`host.rs:9073`) is kept; the watermark is per run, so a span across a gap
  still misses.
- **O4 — title writes void every claim.** `Batch::title_written`
  (`host.rs:9857`) flushes, then clears `ahead`; the plan's claims must be
  cleared at the same instant, and `Deferred::title_written` (`host.rs:2740`)
  keeps doing so for a list's own copies and fills. `refresh_ahead` already
  stops the plan at the first such step (`host.rs:10062`, `break 'steps`), so
  plan and window are coextensive by construction.
- **O5 — the beside-beside edge stays disjoint.** The refresh must keep walking
  only the gaps around declared ranges, and must keep not noting pages inside
  them, so that `stale_under_writes` may still run concurrently (§5). A test
  must interleave the two on one copy and assert that no page the title wrote
  inside a declared range is ever answered "not stale".
- **O6 — everything else is a refusal.** Missing slot, failed plan, dead copy,
  in-place copy: each has exactly one answer in §9, and each answer either
  completes the run or fails the submission loudly. There is no path on which a
  consumer proceeds with a run it did not see complete.

Given O1–O6 the claim holds: the only way the card or a snapshot can read `C` is
through O2, which is gated on O1; the only way a step can skip its refresh is
O1/O3; and any title write between the plan and the use voids the claims (O4),
after which the ordinary `flush` path refreshes from current memory. The failure
modes that remain are the ones that exist today: a crash or a `fail`, never a
stale read.

## 11. What T004 may change (bounded surface)

1. `host/beside.rs`: a plan type — owned `Vec<(Arc<Shadow>, Runs)>`, one
   `AtomicU32` watermark per copy, one `Mutex<()>`/`Condvar`, one `failed` flag,
   `Done`/`Failed` publication. `begin`/`end` keep their signatures; the closure
   gains nothing borrowed from `Batch` or from the lists.
2. `Batch::refresh_ahead` (`host.rs:10049`): build the plan and hand it to
   `beside::begin`; stop writing `self.ahead` before the work.
3. `Batch`: hold the plan handle for the submission; `add` (`host.rs:9754`) and
   `flush_one` (`host.rs:9783`) consult the watermark and record an *owed*
   (copy, run) instead of skipping or re-copying; `flush`/`flush_all` resolve
   owed entries.
4. `Batch::title_written` (`host.rs:9857`) and `Batch::again` (`host.rs:9745`):
   clear the plan's claims exactly where they clear `ahead`.
5. `Host::submit`'s diagnostics: split `BESIDE[8]` into the refreshes' wait and
   the snapshots' wait (`host.rs:6651`, `6764`), and add per-plan counters —
   runs completed, obligation waits (count and ns), inline completions,
   `failed`.

**Must not change:** `refresh_front`/`refresh_spans` (the `VICTORY_REFRESH_FRONT`
path), the snapshot spread, `stale_under_flights`' note reads, `Shadow::update`,
`walk_stale`, `take_parts`, the guards, the journal, `ask_ahead`'s single
asking, the `done_with`/`again` rule, and the aside path.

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
  use is copied before the use (O1/O4); a `Step::Copy` before the use clears the
  claims and the ordinary flush refreshes from the new bytes.
- **No consumption mid-update:** an artificial pause between `walk_stale`'s page
  marking and `take_parts` must not let a `flush_one`/snapshot read the copy;
  the consumer must wait (or the plan must be marked not-done).
- **Refusal paths:** panicking plan → failed, loud, no skip; missing slot →
  inline refresh; no kept thread → inline, zero waits; `mark_dead` during the
  spread → run completes, no wait, no copy from freed memory; in-place copy →
  completes.
- **Destruction:** a plan alive while `let_go_idle` runs does not lose its
  copies; dropping a failed plan leaves nothing running (`wide_each` is a
  barrier, so this is a check, not a hope).

## 13. Evidence and what it does not say

Read from `run-dirs/leotux-run84/run84-trace.log` (existing, outside the
repository, not regenerated):
the four rows of §1's table (recomputed over its 110 frame lines), the same
line's `28.1 ms of refreshes ahead of the steps for 30.6` and `3.0 ms of
snapshots for 13.3`, and `that thread began 72.7 of its 74.8 pieces of work
itself` — i.e. the inline fallback engaged about twice a frame and is rare but
live.

**Gaps that remain, in the order they block T004:**

1. `BESIDE[8]` does not separate the refreshes' barrier from the snapshots'. The
   refresh barrier's true size is therefore bounded above by 24.5 ms median, not
   known. First counter to add.
2. There is no counter for how many copies a plan holds, nor for how much of the
   submitting thread's work falls between `refreshing.end()` and the first use
   of each planned copy. That is exactly the overlap a per-run design can
   recover, and it is unmeasured, so this note makes **no** saving forecast; the
   only honest bounds are "≤ the 24.5 ms the barrier costs" and "the refresh
   work itself stays".
3. No counter says how often a planned copy's use is reached before its work is
   done (the wait a per-run design still pays). `again` (`3.4` re-dos in the
   last run84 frame) is the only related number and is not it.
4. Run84's last-30 submit-side medians (`strategy.md`) do not separate this path
   from the aside path; the two are distinct counters
   (`BESIDE[8]` and `aside::WAITED`) but neither is in the T001 report yet.
