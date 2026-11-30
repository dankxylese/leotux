# T005 — one hot allocation's CPU write/guard cycle

Status: read-only census and design note, 2026-11-30, at master `84b52a14`. No
production behaviour, counter or test is changed by this ticket, and no game was
launched for it. Every figure below is either read from the existing traces
(`run-dirs/leotux-run84/`, `run-dirs/leotux-run88/`) or recomputed from them;
none is a new measurement. Line numbers are of `84b52a14` in
`victory-7900xtx/`. No runtime data is committed here.

This note selects **one** allocation on measured heat — ranked by **time**, not
by fault count — and counts its writes, fault opens, re-protections, refreshes
and exact-store coverage as far as the traces can. Where they cannot, it says so
and names the smallest counter that would, rather than estimating a number. It
ends with a GO/NO-GO for T006 **bounded to that allocation**.

## 1. The selected allocation

One host copy of one bound title view: **`0x88af0000 + 0xae00000`** in run88
(`0x89ac0000 + 0xae00000` in run84 — the address is ASLR, the length is the
identity). 182,452,224 bytes = 174.0 MiB = 2,784 blocks of the guards' 64 KiB =
44,544 pages of 4 KiB. `VirtualQuery` reports `MEM_MAPPED` (`memory 0x40000`) —
a section view, which is why it is guarded at all: physical-page views cannot be
write-watched, so this memory's writes are seen by the fault handler and the
journal, never by the kernel's dirty bits (`watch.rs:9-14`, the module's
"physical-page views" paragraph).

One copy, by both counters that enumerate them: `host copies in the card's
memory: 1 copies 174 MB, their bytes from before 0 MB` (run88) and `host copies
of title memory: 1 alive 174 MB` (early in the same run). The source already calls it
"the big heap's 182 MB copies" (`shadow.rs:5421-5424`, `watch.rs:75-79`,
`copystat.rs:365-366`).

| per frame, one range (median of its census rows) | run84 (n=16) | run88 (n=15) |
| --- | ---: | ---: |
| refreshes of the whole 174 MiB run | 23.8 | 23.4 |
| bytes walked (declared span) | 4343 MB | 4264 MB |
| bytes actually copied (changed) | 9.46 MB | 9.38 MB |
| time in `Batch::update` | **6.43 ms** (max 8.26) | **6.78 ms** (max 7.92) |
| block visits (refreshes × 2,784) | 66,259 | 65,146 |
| blocks whose bytes went up | 610 | 602 |
| title bytes sent up / fetched back | 10.05 / 2.93 MB | 8.95 / 1.14 MB |

The next heaviest range in either run is **1.21 ms** (run84) and **0.59 ms**
(run88) — 4 MiB copies. This one allocation is 5–11× the next, and it is
25–48% of everything the layer refreshed in the frame (4,343 of a 16,316 MB
median refreshed in run84; 4,264 of 8,822 MB in run88 — two different windows,
so read the share as "a quarter to a half", not to the last digit).

Its cost lands where T003 measured the frame's largest refresh wait: the
submit-side refresh barrier was 24.5 ms median in run84 (`t003-refresh-readiness.md`
§1), and this one copy is **6.4–6.8 ms of it, 26–28%**.

## 2. How it was ranked, and how far that ranking can be trusted

T005 asks for the allocation ranked by *protection* heat. No counter in the layer
attributes protection time — fault opens, re-protections, the microseconds they
take — to an address: the frames carry them as all-thread totals and as a split
by shard (§4). What *is* keyed by address is the refresh cycle the guards feed.
The selection below is therefore "the most measured time in the guard-driven
refresh cycle", corroborated by the two source measurements that do name this
heap (§2.2) and by the shard split (§2.3); §8 names the counter that would make
it "the most protection time" directly.

### 2.1 The only per-allocation time the traces carry

`Batch::update` (`host.rs:9832`) times every refresh of every run and feeds two
diagnostic tables (`host.rs:9842`, `host.rs:9844`, `copystat::range` at
`copystat.rs:351`, `copystat::region` at `copystat.rs:390`). They are the only
timed counters in the layer keyed by title address — `traffic` is keyed the same
way but measures bytes, not time — and they are what "protection heat" can be
ranked by today:

| region census, median over its rows | run84 | run88 |
| --- | ---: | ---: |
| `0x88000000` time | 5.78 ms | 4.92 ms |
| second region by time | 2.62 ms (`0xc20000000`) | 2.75 ms (`0xc8c000000`) |
| `0x88000000` walked / copied | 745 / 9.46 MB | 546 / 9.38 MB |

Two bookkeeping facts about that table decide what it may be used for, and both
are in the code:

1. **Time and copied bytes are counted once, in the region the span *starts*
   in** (`copystat.rs:391-411`), while the walked bytes are cut at region ends.
   The 174 MiB span crosses three regions (`0x88000000`, `0x8c000000`,
   `0x90000000`); those three walk 1,311 + 1,588 + 1,409 MB in the last run88
   census, and report 7.60 + 0.00 + 0.00 ms. The zeroes are the artifact, not a
   finding: one allocation's walk is split over three rows while all of its time
   sits on the first.
2. **Rows are ranked by walked bytes, not by time** (`copystat.rs:1689`
   sorts on `bytes`). The ranking happens to agree here — the top three by bytes
   are the three the allocation spans — but "the heaviest" in the log means
   "walks most", so the time column has to be re-ranked by hand. Ranked by time,
   this allocation is first in both runs.

### 2.2 Two independent counters that name the same heap

Neither is new; both are in the source at `84b52a14` and were measured before
this ticket:

- `guard()` (`watch.rs:3720`): *"a guarded view is one long run of read-only
  pages: 0.6 ms for the title's 174 MB heap, 16 times a frame, and most of the
  68 ms a frame of 'guards' (run 58)"* (`watch.rs:3722-3729`). The `guard()` call
  is the Windows page-table question plus the re-protection of the range.
- `walk_stale()` (`shadow.rs:5454`): *"a frame walked 66,406 blocks of the big
  heap's 182 MB copies and copied 580 of them, 17.5 ms of its 31 ms of copies"*
  (`shadow.rs:5421-5424`).

The second number is a direct corroboration of this census: run84 and run88 walk
**66,259** and **65,146** blocks of this copy per frame — the same 66k, now from
the live counters. The first one is *not* corroborated at today's refresh count:
0.6 ms × 23.4 would be 14 ms, more than twice the 6.78 ms the whole `update`
costs. Either fewer `guard()` calls are made per refresh now (the `published`
bit path, `watch.rs:2326`, answers some refreshes with no call at all) or the
call is cheaper than run 58's; the traces cannot say which, and this note does
not use the 0.6 ms figure as a forecast.

### 2.3 The shards agree, which is corroboration and not attribution

The guards' state is sharded by a hash of the 64 MiB region (`watch.rs:3213`,
`watch.rs:3222`). The three regions this allocation spans hash to shards **0, 5 and 1**.
Those are, in that order, the three shards with the most guard-lock blocked time
in every late run88 census:

| shard | blocked ms/frame | waits/frame |
| --- | ---: | ---: |
| 0 | 30.40 | 150 |
| 5 | 3.58 | 209 |
| 1 | 1.80 | 91 |
| all 8 | 36.37 | — |

98% of the frame's guard-lock blocked time sits on the three shards this one
allocation spans, and a guard lock is held only while a block's state changes
(`watch.rs:3450`, `apply_runs` at `watch.rs:4253`, `set_read_only` at
`watch.rs:4108`). That is
strong support for the selection. It is **not** attribution: 156 regions share 8
shards, so other memory contributes to those shards too. §8 names the counter
that would turn this into a number.

## 3. The cycle as it exists

```
TITLE THREAD                    GUARDS (watch.rs)                          REFRESHER (Batch::update)
  store into a guarded block
    │ EXCEPTION_ACCESS_VIOLATION
    ▼
  on_write (6419)  ──►  open_fault (5211)
                            │ every view of the page: PUBLISHED.clear, clean.remove
                            │ make_writable (4809)  → 1 VirtualProtect per run
                            │ returns the blocks it opened
    │ store goes on
    ▼
  (next asking)                        ◄── writes(start,end) (1364)
                                                │ 1. submission's ask_once memo
                                                │ 2. PUBLISHED bits → journal only
                                                │ 3. kernel MSS ask (not for views)
                                                │ 4. guard(start,end) (3720)
                                                │      → set_read_only (4108)
                                                │      → journal.note (114)
                                                ▼
                                          Shadow::update (shadow.rs:4837)
                                                └─ copy_stale (5425) → walk_stale (5454)
                                                     per block: copied.pages[] vs journal stamp
                                                     → take_parts (5636) copies the runs
```

Everything this allocation pays is on that path, in one of three places:

1. **the fault** — one exception dispatch per write that lands in a block we
   have made read-only (`on_write`), then `open_fault` re-protects and tells the
   journal. Under Wine this is "tens of microseconds of a title thread"
   (`watch.rs:2786-2790`).
2. **the re-protection** — making blocks read-only again at the next asking
   (`guard` → `set_read_only`), plus the give-back in `open_fault`. A change of
   protection is *"cheap per call and ruinous per block: 4 MiB coalesced is 0.046
   ms, 64 KiB blocks are 6.2 µs each"* (`watch.rs:4147-4152`).
3. **the walk** — the refresh visiting every block of the declared run to ask
   whether the journal has anything newer than the copy's stamp for it
   (`walk_stale`).

## 4. Census: what is measured, by whom, and whether it engaged

Scopes matter here. The frame's counters are all-threads; the allocation's are
one copy on one refresher. They must not be added.

| quantity | value (run88) | writer in the code | engaged? |
| --- | ---: | --- | --- |
| **this allocation** | | | |
| refreshes of the run / frame | 23.4 (med), 26.8 (peak) | `copystat::range` (`host.rs:9842`) | yes |
| declared bytes walked / frame | 4,264 MB | same | yes |
| bytes copied / frame | 9.38 MB | `copystat::region` (`host.rs:9844`) | yes |
| time / frame | 6.78 ms (max 7.92) | same | yes |
| blocks whose bytes went up | 602 distinct | `traffic::moved` (`host/traffic.rs:24`) | yes |
| bytes up / fetched | 8.95 / 1.14 MB | same | yes |
| **guard cycle, all threads** | | | |
| write faults | 324 | `open_fault`, counted per frame | yes |
| blocks made read-only | 559 | `set_read_only` (`watch.rs:4108`) | yes |
| protection-change ms | 33.2 | `set_read_only`/`make_writable` | yes |
| guard-lock blocked ms | 36.4–40.3 | `Guards::lock` (`watch.rs:3450`) | yes |
| `guard()` time, all ranges | 41.4 | `writes`→`guard` (`copystat::C::GuardUs`) | yes |
| kernel askings / MB | 244 / 1,765 | `kernel_written` (`watch.rs:531`) | yes |
| blocks hot / turned hot | 27 / 25.6 | `hot_written` (`watch.rs:668`), `hot_frames` (`watch.rs:2811`) | yes |
| told as written for being hot | 3 | same | yes |
| **structurally zero in every recorded run** | | | |
| stores done beside the guards | 0 | `titlewrite::store` (`titlewrite.rs:393`) | **no** — `VICTORY_STORE_BESIDE` unset (`titlewrite.rs:78`) |
| copies done beside the guards | 0 | `titlewrite::copied` (`titlewrite.rs:138`) | **no** — `VICTORY_COPY_BESIDE` unset (`titlewrite.rs:70`) |
| pieces asked early | 0 | `ask_early` (`watch.rs:1116`) | **no** — `VICTORY_ASK_EARLY` unset ⇒ `early()` is `None` (`watch.rs:1068-1076`) |
| process page faults | 0 | `page_faults()` (`copystat.rs:1335`) | **no** — 0 in every line of both runs, which a process touching 4.4 GB cannot have; under Wine the struct reads back zero, so this is a dead counter, not a quiet one |

`324`, `559`, `33.2` and `0.0` are the last-30 values that tool emits
(`scripts/frame_budget.py:33-38`); the rest are medians over every line of their
counter, and `23.4` is per census window (n=15), not per frame line.

The last block is the important one for T006: "0 stores beside the guards" is
not evidence that nothing is eligible, only that the mechanism was never switched
on. Any use of those two counters as a coverage measure would be reading a
declared-but-silent counter as a zero measurement.

**Not attributable at all.** Fault opens, re-protections and their time have no
per-address key. This allocation's share of the 324 faults and 33.2 ms cannot be
read from any run: the fault counter is a frame total, the shard split is a
lock-wait split, and `faultbook.rs` (per-block records, 40 bytes each, written to
a file outside the repo) needs `VICTORY_FAULT_BOOK` and was off in both runs.

## 5. Declared span against actual bytes

This is the number the whole ticket turns on, and it is measured on both sides:

| per frame | run84 | run88 |
| --- | ---: | ---: |
| walked (declared) | 4,343 MB | 4,264 MB |
| copied (changed) | 9.46 MB | 9.38 MB |
| walked : copied | **459 : 1** | **455 : 1** |
| block visits | 66,259 | 65,146 |
| blocks with new bytes | 610 | 602 |
| block visits : changed blocks | 109 : 1 | 108 : 1 |
| per-block visit cost (derived: ms ÷ visits) | 97 ns | 104 ns |

So 99.78% of the declared span is walked to be found unchanged. The copy itself
touches at most 0.22% of the bytes the walk enumerates, so no bandwidth argument
is needed to see where the time goes — the walk enumerates ~108 blocks for every
one that changed.

The walk is not naive: `VICTORY_SPARSE_WALK` restricts it to "the blocks a range
can hold anything in" (`shadow.rs:5236-5238`, `shadow.rs:5421-5424`), and `nothing_new_fast`
(`shadow.rs:4995`) skips a run entirely when the journal's region and piece
summaries say nothing was written. That is why the two sibling 64 MiB regions
show 1,588 and 1,409 MB walked in 0.00 ms — those refreshes were answered by the
summary and never walked.

It stops paying here for a reason that is structural, not a bug: the summaries
are 64 MiB → 4 MiB → 64 KiB (`watch.rs:73-79`), and this allocation is 174 MiB,
i.e. **43 pieces**. Roughly 600 blocks are written per frame, spread across the
envelope, so almost every 4 MiB piece has "had a write" and the descent covers
almost every one of its 64 blocks. Piece-level summary cannot separate 26 dirty
blocks from 2,784 when the dirt is scattered over the whole allocation — which is
exactly what `watch.rs:75-79` says in the source: *"the 182 MB envelope that
lies in it … asking its 2,912 blocks one by one cost more than the walk the
answer saves"*.

## 6. Every write class, and the complete fallback

For a dirty journal to be *complete* on this allocation, every one of these must
end in a note the journal (and any index over it) sees. Each already exists at
`84b52a14`; T006 does not get to invent a shorter list.

| # | write class | what sees it today | covered by an allocation index? |
| --- | --- | --- | --- |
| 1 | title's single store into a read-only block | `on_write` (`watch.rs:6419`) → `open_fault` (`watch.rs:5211`) → `note` | yes, at 64 KiB |
| 2 | store wider than one block (SIMD, `rep stos`) | `store()` declines (`titlewrite.rs:413`), block opened | yes, all touched blocks |
| 3 | title's `memcpy`/`memmove`/`memset` | `titlewrite::copied` (`titlewrite.rs:138`) / `set` (`titlewrite.rs:157`) **only with `VICTORY_COPY_BESIDE=1`**; otherwise store-by-store faults | yes, but by fault, not by the copy hook |
| 4 | store into a block left open (hot or resting) | not seen individually; `hot_written` (`watch.rs:668`) tells it written at every asking | yes, at asking time — coarser, and only while the block is asked about |
| 5 | write through another view of the same physical page | `ViewsStep` (`watch.rs:3318`) + `open_fault` tell every view; `alias_noted` (`watch.rs:2051`), `views_changed` (`watch.rs:771`) | yes, but the index must key on the *page*, not the view address |
| 6 | our own writes: refreshes, landings, descriptor mirrors | `wrote` (`watch.rs:1292`), `landed_beside` (`watch.rs:3635`), `writing` (`watch.rs:5420`) | yes |
| 7 | the kernel's writes for the title (CPU copies, DirectStorage) | `kernel_written` (`watch.rs:531`); counted as "writes behind the guards" (0 seen) | only as a whole-range note — must fail closed |
| 8 | mapping / unmapping changes | `title_memory_remapped` (`watch.rs:5953`), `title_memory_unmapping` (`watch.rs:5965`) open the range | only as a whole-range note — must fail closed |
| 9 | placeholder reservations where the kernel refuses | `ask_known` (`watch.rs:1608`), `told_refused` (`watch.rs:1730`) | only as a whole-range note — must fail closed |
| 10 | GPU UAV stores into the memory | *not a CPU write*; the card's compare/snapshot path covers it (T007/T008) | out of scope, unchanged |

The complete fallback is therefore two rules, not a new mechanism:

- **The guards stay exactly as they are.** No page of this allocation is left
  writable. Classes 1–5 keep paying their faults; the journal gains no new write
  path to be wrong about.
- **Any state the index cannot key precisely marks the whole run dirty** —
  classes 7, 8, 9, and any note whose `parts` is `WHOLE` over a span wider than
  one block. That is today's behaviour (a full walk), so the worst case of the
  index is the current cost, never a missed write.

Note the consequence for T006's literal wording: the journal cannot *replace*
the guard cycle on this memory. The kernel write-watch — the one mechanism that
could see a store without a fault — does not cover physical-page views, which is
why the guards exist here at all (`watch.rs:9-11`), and `closed-paths.md:8`
records the kernel dirty-bit route as closed on this host.

## 7. Exact-store coverage: what exists, and why it is not a census

`titlewrite::store` (`titlewrite.rs:393`) is the exact-store mechanism: a fault
arrives, the instruction is decoded, and the store is performed through our own
view of the page and told as written (`put_beside`, `watch.rs:2103`), leaving the
block read-only. Because the block is never given write access, there is no
re-protection — but **the fault is still paid**: `store()` is called *from* the
handler. So the most an exact-store journal removes is the protection call, not
the exception.

Its limits are explicit in the code and they bound eligibility for this
allocation:

- a decoded store must lie inside one 64 KiB block (`titlewrite.rs:413`);
- a block takes `MOST = 32` stores beside the guard, a store counting `A_STORE =
  8` (`titlewrite.rs:121-122`), after which it is opened as before;
- a store site whose blocks mostly fill up is banned by `sparse()`
  (`titlewrite.rs:284-287`) — "code that fills a block would fault at every
  store";
- a store that leaves the bytes as they were is skipped and learned
  (`learn`, `titlewrite.rs:297`), which is a correctness win and not a
  reduction in faults.

Eligible coverage for the 174 MiB allocation is **unmeasured**. The three
counters that would answer it (`DONE[3]` stores done, `DONE[4]` not understood,
`DONE[5]` blocks opened for too many, `titlewrite.rs:32-37`) are zero because the
switch was never on, and `LEARNED` (`titlewrite.rs:291`) and `SITES`
(`titlewrite.rs:277`), the per-site table, are populated only while it is. What the source does say
about the *shape* of the writes is worth recording: *"what faults is, by the time
spent in it, for a third the title's `memcpy`, and for most of the rest single
stores into objects that lie in memory some buffer's copy covers: a flag, a
reference count, the link of a free list"* (`titlewrite.rs:8-13`, run faults-1).
That is one heap's profile from an older run, not this allocation's, and it is
the reason to expect single-store dominance — not a measurement of it.

## 8. What cannot be counted, and the smallest counter that would count it

Three of the five quantities T005 asks for are not in any recorded run:

1. **fault opens belonging to this allocation.** Only the frame total (324).
2. **re-protections belonging to it.** Only the frame total (559 blocks, 33.2 ms)
   and a lock-wait split by shard.
3. **eligible exact-store coverage for it.** Only a switched-off mechanism.

The smallest thing that converts all three into numbers is **one diagnostic
counter, keyed the way `copystat::region` is already keyed (`at >> 26`)**:

- in `open_fault` (`watch.rs:5211`) and `set_read_only` (`watch.rs:4108`) /
  `make_writable` (`watch.rs:4809`): `(faults, read-only blocks, give-back blocks, µs)` per
  64 MiB region;
- in `Journal::note` (`watch.rs:114`): pages and parts noted per region — the
  *writes* count, taken from the tracking path that is already complete;
- one added line in the per-frame report, next to the region table
  (`copystat.rs:1693`).

That is ~40 lines in one file's existing pattern, gated on
`feature = "diagnostics"` and on nothing else: no behaviour change, no new
tracking, and it would let the next census rank by protection time directly
instead of by inference (§2.3). It is the first thing T006's implementation
session should read, and it is cheap enough to land before it.

For the eligibility question there is a second, smaller one already built:
`titlewrite::busiest()` (`titlewrite.rs:376`) prints the 16 busiest faulting
store sites with "stayed/changed" counts — but only with the store switch on.

## 9. Verdict for T006

**GO — narrowed to this allocation and to a dirty-block index that narrows the
refresh walk.** The guards are not touched, no page is left writable, and the
journal is a consumer-side structure over notes that already exist. Bound: the
measured 6.43–6.78 ms/frame this copy spends in `Batch::update`, of which
99.78% of the walked bytes are unchanged; the realistic target is most of that
6.5 ms, and nothing in this census supports a claim beyond it.

**NO-GO for T006's literal scope** — an exact-store journal that *replaces* the
guard cycle, with guard/write-watch as the fallback for uncovered writes — for
this allocation, on three independent grounds:

1. it cannot remove the fault it depends on (§7): `store()` runs from the
   handler, so the exception is still paid, and only the protection call is
   saved — which is the half already implemented and switched off;
2. its coverage is unmeasurable here (§8): the switches are off in every run and
   no per-address store census exists, so "no CPU write can bypass" cannot be
   shown, only asserted;
3. the memory cannot be write-watched (§1, §6): physical-page views are exactly
   the case the kernel's dirty bits do not cover, so there is no second path to
   fall back on if the store decoder misses a write.

The index that *is* GO is small and its invariant is checkable in the existing
bed: `CopyNotes` already holds a `u64` stamp per block of the copy
(`shadow.rs:31-42`), so a **348-byte bitmap per copy** (2,784 bits) covers this
allocation; it is set from the same note points as the journal, cleared by the
same take, and any note that cannot be keyed to a block sets the whole bitmap.

### The cheapest falsifiable verification

No game, no counter added to production:

1. **Equality** — extend `every_refresh_of_a_random_sequence_finds_the_same_blocks`
   (`shadow.rs:5382`) to the index walk: over a random write sequence, the runs
   and the copied bytes must equal the full walk's, and `blocks` must be strictly
   fewer at least once (the test already asserts this for the sparse walk).
2. **No miss** — for a random note sequence, assert the index ⊇ the set of blocks
   `journal.written` reports in the run. This is the "no write bypasses tracking"
   obligation moved to where it is decidable.
3. **Fail-closed** — a `WHOLE`-part note or a mapping-change note covering more
   than one block must set the whole bitmap; assert the index walk then equals
   the full walk block for block.
4. **Benchmark, locally** — replay the run88 shape (23.4 walks of 2,784 blocks
   with 26 dirty) through both walks. Falsified if it removes less than 3 ms of
   the 6.78 ms, or if any of 1–3 fails.

Runtime A/B is T017's, and needs the user's separate green light; nothing here
implies it.

## 10. Evidence, and what it does not say

**What it says.** One 174 MiB `MEM_MAPPED` host copy, refreshed 23.4×/frame over
its whole declared run, walks 4.26 GB/frame to copy 9.38 MB/frame at 6.78 ms —
first by time in both runs, 5–11× the next range, 26–28% of the refresh barrier
T003 measured, on the three shards that carry 98% of the frame's guard-lock
blocked time, and the same heap the source's own `guard()` and `walk_stale()`
notes name. The frame's guard cycle is 324 faults, 559 blocks made read-only,
33.2 ms of protection change and 36–40 ms of guard-lock blocked time, all
threads; none of it is attributable to this allocation from the traces.

**What it does not say.**

1. This allocation's fault opens, re-protections and their time are unknown
   (§8). The shard correspondence is not attribution.
2. Exact-store eligibility for it is unknown; the counters are switched off, and
   the one profile in the source (`titlewrite.rs:8-13`) is another heap's and
   another run's.
3. The 0.6 ms-per-`guard()` figure (`watch.rs:3722-3729`) does not reconcile
   with this allocation's 23.4 refreshes and 6.78 ms; it is quoted as provenance
   for the selection, not used as a forecast.
4. **No saving is forecast.** The 6.43–6.78 ms is an upper bound on what a walk
   index can return; the index's own per-note cost and the copies' per-refresh
   fixed cost are unmeasured. `closed-paths.md:38` already warns that the 20 GB
   "refreshed" figure is declared span length, not reads — this note does not
   re-litigate that, it prices one allocation's share of it.
5. `closed-paths.md:37` records "~445 VirtualProtect calls at ~138 µs" and
   "~32 ms" in the same sentence for run66/68; 445 × 138 µs is 61 ms, so one of
   the two figures is stale or derived. This note uses only the counters the
   report parser reads (`scripts/frame_budget.py:33-44`) and does not reuse the
   138 µs.
6. The card-side copy of the same 174 MB receives 12.2–14.6 MB/frame
   (`host copies in the card's memory … per frame`). A walk index does not touch
   that, and this note makes no claim about it.
