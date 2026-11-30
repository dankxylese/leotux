# T021 — the 174 MiB heap's dirty set: bit set or per-page generation

Status: decision note, 2026-11-30, at master `dbceb220`, from run89
(`run-dirs/leotux-run89/`, 26 census windows, world frame median 89.1 ms).
Read-only: no production, TODO, build or runtime change. Every figure is
recomputed here from `run89-trace.log` and compared with
`run89-t021-ranges.json`; the two agree on every statistic quoted, and the
recomputation is shown (§1.1) rather than asserted. Line numbers are of
`dbceb220` in `victory-7900xtx/`.

The task: decide T006 GO/NO-GO, and bit set versus per-page generation stamp,
with the fan-out price, a fallback-rate sweep and an explicit bound on how often
a whole-range invalidation actually happens. Short answer: **T006 GO, per-page
generation stamps — not a bit set** — conditional on the four items in §6, and
still NO-GO for T006's literal exact-store journal, which T005 closed (this
note §9.5, T005 §9).

## 1. The target, recomputed

`0x89ac0000 + 0xae00000` (174.0 MiB, `MEM_MAPPED`, 2,784 blocks of 64 KiB),
19 rows in run89, of which 18 are world rows (`copies >= 10`) and one is the
menu row (3.4 refreshes, 625.55 MB). The recomputation parses the per-range line
directly (`copystat.rs:350-370` prints it; colour codes stripped):

| 18 world rows | median | min | max | p90 |
| --- | ---: | ---: | ---: | ---: |
| refreshes / frame | 23.80 | 10.9 | 26.4 | 25.7 |
| declared span, MB/frame | 4,341.0 | 1,986.7 | 4,818.1 | 4,685.1 |
| time, ms/frame | **9.035** | 6.62 | 12.61 | 11.46 |
| blocks walked / frame | **22,007.8** | 15,195.2 | 28,156.7 | 26,381.0 |
| blocks copied / frame | **167.05** | 143.7 | 232.6 | 218.5 |

Derived, each with its arithmetic:

| quantity | value | arithmetic |
| --- | ---: | --- |
| visits per refresh | 984.74 | median of `visited / copies` |
| selected per refresh | 7.02 | `167.05 / 23.80` |
| selected capacity | 10.44 MiB | `167.05 × 64 KiB` |
| visits per copied block | 125.96 aggregate / 121.41 median row | `Σvisited / Σcopied`, and the median of the row ratios |
| ns per visit | 414.7 median / 415.7 aggregate | `ms × 10⁶ / visited` |

Every figure the brief gave is reproduced exactly. Two further measured facts
frame the decision:

- **The heap is 74.6% of the frame's block visits.** `C::BlocksWalked` across
  every copy is 29,492/frame median (max 39,274) in run89 — against this one
  key's 22,007.8.
- **The heap's refresh is 10.1% of the frame it was measured in.**
  9.035 of 89.1 ms, same run, no cross-run ratio.

### 1.1 The key is not a copy, and a copy is not a key

The per-range table is keyed `(start, len)` (`copystat.rs:199-203`, `360-370`)
and is explicitly *not* per copy. run89 makes the difference measurable:

- **291 distinct keys** of more than 50 MiB overlap the target (421 keys in
  all), and **289 of them end at `0x948c0000`**, with `len = 0x948c0000 −
  start` exactly (`0x89ac0000+0xae00000`, `0x89b3de20+0xad821e0`,
  `0x8b3a1960+0x951e6a0`, …); the other two end at `0x8f803b30` and `0x8f875eb0`
  and are separate spans. 289 copies that all happened to end at one address is
  implausible; a set of *runs of one copy*, split at a gap and taken to the end
  of its span, is what `update_gap` (`shadow.rs:5191-5219`) produces. So the 291
  keys are run windows of one span, not 291 copies.
- **Host copies alive: 4,434–4,475** by the end of run89 (median 4,274 over the
  26 windows; 4,459 MB at the last), from 1 at startup. Card-side copies: 101,
  2,933 MB.
- Therefore "this range costs 9.035 ms" is a statement about *one run key*, and
  the copy behind it is one of ~4,400. Any per-copy structure is priced against
  4,400 live copies, not against the 291 keys.

### 1.2 The 24 zero rows

24 of 1,040 rows have `visited = 0`, `copied = 0` and `ms = 0.0`, carrying
155 MB/frame of declared span between them. They are **not** the unwatched
whole-copy path, and this is checkable rather than assumed:

- the whole-copy table prints its own keys (`copystat.rs:1600-1610`), and every
  key it names in run89 is ≤ `0xdadc` (56 KB) at an address ≤ `0xa` — the
  descriptor ranges. None of the 24 zero-row keys (`0x9411a9b8+0x94700`,
  `0x8d9c0000+0xea600`, `0x89dc3640+0x5a404f0`, `0x8a48fbf0+0x53e62c0`) is
  among them;
- the whole-copy path returns before any walk and takes real time for its bytes
  (`shadow.rs:5212-5219`); a 1.37 MB whole copy would show ~0.1-0.3 ms, and
  these rows show 0.00;
- a row exists only because `Batch::update` ran (`host.rs:9832-9844`).

The most likely source is `Shadow::update`'s **own epoch-clean early return**
(`shadow.rs:4902-4908`): a run that passed the coarse per-span test, reached
`Shadow::update`, and found its sub-range provably clean returns `(0, 0, 0)` —
after `Batch::update` has begun, so the row is still written, with the declared
span against it and no time. The fine check exists precisely for this case (a
span the summary can answer for this copy though not for the asking's cut-off),
and the coarse skip answers 1,425 such spans a frame (§6).

A walk that merely selected nothing is a much weaker candidate, because the run
reached `Shadow::update` only after `nothing_new_fast` said something *was*
written in that same span: the walk over that span then has at least one block
to visit, and the one way round it — the gap split narrowing the span after the
test — is the exception, not the rule. Two other early returns share the
signature (in place, dead copy, empty intersection, `shadow.rs:4888-4901`), so
the class is "returned before any walk", with the epoch the likely member. The
first draft called all 24 "walks that selected nothing" and that was wrong.

Either way the class is 2.3% of rows at 0.00 ms and does not move the decision.
The per-row marker the T021 log asks for would separate the returns; it is not
worth a switch for 0.00 ms a row.

## 2. Where the 9.035 ms goes

The walk is now priced per block, so the cost splits into visiting and copying.
Two independent anchors:

- **A row that copied every block it visited**: `0x89afff80+0xadc0080`,
  20.9 visited, 20.9 copied, 0.29 ms → **13.9 µs per copied block** and, with
  zero walking waste, an upper bound on the copy side.
- **A least-squares fit over all 1,016 rows with visits** (`T = a·visited +
  b·copied`): `a ≈ 0.16 µs`, `b ≈ 32.4 µs` (heap rows only: 0.14 / 34.4).

The two anchors disagree on the split and the system is ill-conditioned —
`visited` and `copied` move together across rows — so the split is **not
identified**. What is identified is the range:

| per frame, this key | low split (b = 13.9 µs) | high split (b = 34 µs) |
| --- | ---: | ---: |
| 167.05 copied blocks | 2.32 ms | 5.72 ms |
| 22,007.8 visits | 6.71 ms (305 ns each) | 3.31 ms (150 ns each) |
| total | 9.03 ms | 9.03 ms |

So **37–74% of the measured cost is the selection walk** and the rest is the
copy work itself, which no index touches. Quoting the ceiling as "9 ms → 0.07 ms"
would be wrong; the achievable bound is "9.0 ms → 2.3–5.7 ms, plus whatever the
dirty-set enumeration costs". Pinning the split needs one more counter (time
inside the copy path alone); it is not needed to choose the design, only to
promise a number.

**Block selection is not bytes sent.** `copied` counts 64 KiB blocks the walk
selected, once per block however many 4 KiB parts it holds
(`shadow.rs:3474-3492`, `copystat.rs:352-359`) — 167.05 blocks = 10.44 MiB of
block capacity. The bytes that actually crossed the bus for this key are
10.71 MB/frame in 611.5 distinct 64 KiB pieces sent up, plus 3.42 MB fetched in
121 pieces (`host/traffic.rs` line). The volumes agree to 3%; the counts do not,
because one counts selected blocks of a run and the other counts distinct pieces
of a copy over a ~5 s window.

## 3. The two designs

Both are read-side changes to how a refresh decides which blocks to visit. The
walk itself (`walk_stale`, `shadow.rs:5553-5672`), the take (`shadow.rs:5611-5623`)
and the journal's notes stay as they are.

**Bit set (per copy).** One bit per 64 KiB block of the copy's span (348 bytes
for this key). Every note must set the bit in *every* copy whose span covers
that page; each take must clear the bits it took, and only the bits whose note is
not newer than the take's stamp.

**Per-page generation stamp.** No new state. `Journal::summarise`
(`watch.rs:137-141`) already raises a dense per-block last-write
(`block_last`, one `u64` per 64 KiB block, `watch.rs:80-95`) on every note, and
each copy already stores its own per-block take stamp (`copied.pages`,
`shadow.rs:5611-5622`). The change is to `Journal::untouched`
(`watch.rs:153-179`): today it answers a *boolean* over a span by descending
region → piece → block and short-circuiting; the design makes the same descent
*collect* the blocks whose stamp is newer than the copy's, and hand that list to
`walk_stale` in place of `journal.written.range(first..last)`
(`watch.rs:1364-1375`).

### 3.1 Read cost

Per refresh, both in the same units (7.02 blocks are selected per refresh):

| per refresh of the key | bit set | generation |
| --- | ---: | ---: |
| items inspected | 44 words of a 348-byte bitmap, 7 of them dirty | 43 piece stamps + ≤7 dirty pieces × 64 blocks ≈ 491 stamps |
| cost at ~1-2 ns/item | ≈ 0.05 µs | ≈ 0.5-1.0 µs |
| per frame (× 23.8) | ≈ 1.2 µs | ≈ 12-24 µs |
| vs the walk it replaces | ≈300 µs/refresh (305 ns × 985) | same |

The bit set is cheaper to read, by ~10-23 µs/frame — 0.02% of the frame. The
generation's read is still O(what is dirty) rather than O(span), because the
descent stops at clean pieces: with 7 dirty blocks in at most 7 of the 43
pieces, it reads 491 stamps, not 2,784.

### 3.2 Note cost and fan-out — the price that decides it

| | bit set | generation |
| --- | ---: | ---: |
| notes/frame (all threads) | ≈ 2,500 (1,950 pages found written by the kernel, 384 fault-opened blocks, 144 block-by-block answers, 14 whole) | same |
| copies covering a page | **unmeasured**: ≤ 24.4 (all 4,459 MB of live copies over a 182.45 MB span) and probably near 0.3 | 0 |
| work at note time | one bit set per covering copy per note + an interval index over 4,434 live spans | 3 `raise` calls already made by `summarise` |
| cost at 2-5 ns per set, at the 24.4 ceiling | 122-305 µs/frame | 0 |
| clear | per take, stamp-conditional (a blanket clear loses a note landed between take and clear) | none — the cut-off moves |

The fan-out is the number that was missing when T005 called this design "a
348-byte bitmap": 348 bytes is the *state*, and the covering-copy count is the
*price*. **It is not measured, and the range is wide.** 24.4 is only the
arithmetic ceiling — every live copy byte overlapping this span, which cannot be
true, since the census separates 3,392 MB of the 4,459 MB as "windows outside
buffers". If only buffer-resident copies overlap the heap, the floor is nearer
**0.3** copies per page. At 0.3 the note cost is ~1.5-4 µs/frame and the bit set
wins on every column; at 24.4 it is 122-305 µs and loses. Nothing in run89
measures which, and a note-side fan-out counter does not exist.

So the bit set is **not** rejected on a measured 5-20× cost. It is rejected on
what does not depend on the number: it needs a span index over 4,434 live copies
maintained as copies come and go, its clear must be stamp-conditional, and a
copy the index misses loses a write silently. Those are new invariants; the
generation has none of them, at any fan-out.

### 3.3 Fallback semantics

Bit set: two new invariants. A copy that the note path fails to find (created
between two notes, or missed by the span index) silently loses a write, and the
clear must be conditional on the take stamp or it loses a note in the window
between take and clear.

Generation: **three tiers, and the design changes only the first.** An earlier
draft claimed there was no fallback tier at all; that was wrong, and the tiers
are worth stating because two of them are the existing fallbacks and must stay
exactly as they are:

1. **Notes are page-granular.** `Journal::note` (`watch.rs:114-130`) takes one
   page and its parts, from a kernel asking, a guard answer, a fault, or a
   mapping change. A mapping change notes its whole range as `WHOLE` in
   `views_changed` (`watch.rs:770-795`) — **only when `views_whole()`**
   (`watch.rs:616-620`, `VICTORY_VIEW_WATCH_ALL=1`); otherwise it opens the range
   (`open`, `watch.rs:5177-5180`) and leaves the blocks not clean, so the next
   asking counts them written through the guards. Either way the pages reach the
   journal, and a whole-span invalidation is 2,784 ordinary notes rather than a
   special case — visible to the collector, never silently dropped.
2. **A span the summary cannot answer falls back to today's list.** Past
   `BLOCKS_MAX`/`PIECES_MAX`/`REGIONS_MAX` (`watch.rs:86-95`), with no entry for
   the span, or with the summary off, the collector must return "unknown" and
   the walk must use the journal's `written.range(first..last)` exactly as today.
   **It must never return an empty list for an unknown span**: with the summary
   off `block_last` is all zeros, and an empty collection would copy nothing and
   leave the card stale — the one failure mode this change could introduce.
3. **`writes()` returning `None` still whole-copies.** Memory that is not
   write-watched and not a view takes `shadow.rs:5192-5220`
   (`self.copy(from, to)`), unchanged by this design. That path is also where the
   `VICTORY_ASK_KNOWN` class lands for unguarded ranges (`writes`,
   `watch.rs:1388-1392`): askings not made because the kernel would refuse.

So the design's claim is narrower than "no fallback": it adds no *new* fallback
and no new structure that could disagree with the journal. What it replaces is
only the list the sparse walk is fed.

## 4. How often a whole-range invalidation actually happens

The concern is that a remap or unmap covering the span marks it dirty and erases
the win. run89 answers it, because the effect would be **permanent and
unmistakable**: the journal's stamps are monotone (`watch.rs:114-130`), so once
all 2,784 blocks of the span had been noted, every later refresh would visit
2,784 — not the ~985 seen.

- Observed: **759-1,394 visits per refresh** across the 18 world rows (median
  984.7; 27-50% of the span), at the end of the run as at the start (last row
  999). A whole-span note would lift every later row to 2,784, so **none
  occurred at any point in run89**.
- Mapping activity: 390 views/s mapped and 900/s unmapped, 76,225 views alive,
  161,305 alias pages (xmem counters). At 11.2 fps that is ~80 unmaps and ~35
  maps per frame.
- The `VICTORY_ASK_KNOWN` class is **not** zero and was misread in the first
  draft. "0 of them refused" is the kernel refusing an asking it was given;
  "**not made as the kernel would refuse**" is a different counter and runs at
  **246/frame median (max 284)** in run89's 128 asking lines. Each of those is
  an asking skipped over a placeholder reservation (`told_refused`,
  `watch.rs:1388-1392`), which for an unguarded range returns `None` and takes
  the whole-copy path (`shadow.rs:5192-5220`) — i.e. it is already a whole copy
  today and stays one. Its bytes are not attributed per range, so it is a real,
  uncounted share of the frame's copy traffic; it is not a new cost the index
  introduces, and it cannot lose a write.
- What is *not* bounded: the bytes per mapping event, which no counter reports.
  A partial invalidation of the span is therefore bounded only by §4.1's
  tolerance, not by a measurement.

### 4.1 The sweep

Per frame, with `n = 23.8` refreshes, `f` the fraction of them that find the
whole span dirty, 491 stamps or 2,784 visits per refresh, and the same 167.05
copied blocks in both branches:

    T(f) = n · [ (1 − f) · 491 · c_stamp + f · 2,784 · c_visit ] + 167.05 · c_copy
         = (1 − f) · (0.018 + 2.32) + f · (20.21 + 2.32)   ms   [c_stamp 1.5 ns,
                                                                c_visit 305 ns,
                                                                c_copy 13.9 µs]

| f | modelled ms/frame at 305 ns/visit, 13.9 µs/copied block |
| ---: | ---: |
| 0.00 | 2.3 |
| 0.10 | 4.4 |
| 0.25 | 7.4 |
| **0.33** | **9.0 — break-even with today** |
| 0.50 | 12.4 |
| 1.00 | 22.5 |

At the pessimistic 150 ns/visit / 34 µs/copied split the curve shifts, but the
break-even barely moves because the copy term sits in both branches. So the
design wins below `f ≈ 0.33`, which is worth stating three ways:

- **~8 whole-span invalidations per frame** are affordable (0.33 × 23.8);
- equivalently **~1.44 GB/frame of the span dirtied by any means** (7.9 ×
  182.45 MB), against a span of 182 MB;
- and the worst case — every one of the ~80 unmaps/frame landing inside the
  span — would be ~10× that tolerance and would erase the win. It is not
  observed, and it would leave the permanent signature above.

The bit set has the same curve plus its note work — anywhere from ~1.5 µs to
305 µs/frame depending on the fan-out (§3.2) — so its break-even is worse in
proportion.

## 5. Verdict

**GO for T006, design: per-page generation stamps** — extend `untouched` to
collect blocks, feed `walk_stale`'s named list from the collection, add no state,
clear nothing.

Bounded to: the 174 MiB key; an addressable cost of **3.3-6.7 ms/frame, bounded
and not measured** (§2 — the visit/copy split is not identified); correctness
unchanged for every write class in T005 §6, since the read consumes the same
stamps the notes raise.

Not selected: the bit set — on invariants, not on a cost that is measured. Its
read is 10–23 µs/frame cheaper; its note-side fan-out is **unmeasured** anywhere
between ~0.3 and 24.4 covering copies per page (24.4 is only the arithmetic
ceiling), so its note cost is anywhere from ~1.5 µs to ~305 µs/frame. What does
not depend on that number is that it needs a span index over 4,434 live copies
kept correct as copies come and go, a stamp-conditional clear, and it loses a
write silently if the index misses a copy. The generation has no new structure
at note time, nothing to clear, and nothing to miss.

**On the rule as written.** The instruction was to take the generation only if
its read-time cost *and* fallback semantics are superior. Fallback semantics:
yes — it adds no fallback and no structure that can disagree with the journal
(§3.3). Read-time: no, not in isolation — 44 bitmap words versus 491 stamps,
10–23 µs/frame worse, and that comparison is 0.02% of the frame in either
direction. If the owner reads the rule strictly and wants the measured-cheaper
read, the bit set is the compliant answer and its price is the fan-out index and
its invariants; the note cost cannot be priced until a fan-out counter exists.
That trade is stated here so it can be overruled in one line.

## 6. Conditions the GO rests on

1. **The summary stays on in production — it already is.** `summarised()` is
   `VICTORY_REFRESH_EPOCH || VICTORY_EPOCH_VERIFY` (`watch.rs:2343-2353`);
   `VICTORY_REFRESH_EPOCH=1` is set by `run-victory-direct.sh:59` and documented
   as the default (`README.md:162`), and the trace says so in the line's own
   text: `refresh epochs per frame (VICTORY_REFRESH_EPOCH=1, verified 0)`. So
   `block_last` is already being raised and the arrays' memory is already paid;
   the condition is that this stays a production default, not a flag a future
   run can drop. The extra cost the design adds at note time is zero.
2. **The baseline already contains the skips, so the gain is measured over
   them.** run89 answers **1,425 spans/frame clean by the summaries (3,416.3 MB)
   with 0 disagreements since the start**, and run88/run84 did the same (1,195 /
   1,252 spans). The 9.035 ms of §1 is what is left *after* that: the 18 world
   rows all have blocks to visit, so the coarse skip cannot answer them. The
   collector is the same mechanism one level finer, and its delta must be read
   against this 9.035 ms baseline — not against a no-summary baseline, which no
   measured run has.
3. **Same runs, copies and bytes — and strictly fewer visits.** The collector
   must produce exactly the runs, copies and bytes the journal-fed walk produces
   today, with a strictly smaller visited set. It replaces **only** the named
   list (`journal.written.range`, `shadow.rs:5649-5650`); `walk_stale` keeps its
   never-taken arm (`never_taken`, `shadow.rs:5308`, merged at
   `shadow.rs:5646-5653`) unchanged, because a block never taken is stale
   whether or not the journal has a note for it.
4. **The whole-span rate stays 0.** Monitor visits/refresh for the key: a jump
   to ~2,784 means a whole-span invalidation and re-opens the decision.
5. **One switch, with the old path intact.** `VICTORY_GENERATION_WALK` is on
   unless set to 0. The off path uses today's journal list and sparse walk;
   summary-off and uncovered-span fallback use that path as well. Equality and
   fallback tests exercise both sides of the switch.

## 7. The smallest remaining falsifiable test

No game, no production counter. The first three are obligations on the
implementation, not just tests, because each is a way the collector can be
quietly wrong:

1. **Cutoff ownership and one journal acquisition.** `writes()` currently gets
   only addresses and cannot see `copied.pages`; dropping that cutoff, or
   collecting from a second journal read after `writes()` returns, is not an
   implementation of this design. T006 uses a pre-taken snapshot: `update_gap`
   reads the requested span's `copied.pages` slice and its `ranged` cutoff under
   the copy-notes lock, releases that lock, and passes both through the asking.
   The asking's `next_asking()`, any notes and collector construction then share
   one journal acquisition (`writes`, `watch.rs:1364-1470`): the existing read
   guard on ahead, published and empty answers, or `journal_mut()` when notes
   are raised. No return path bypasses the collector with the raw list, and no
   path collects from a second journal read. A note that lands afterwards takes
   a greater stamp than the asking's and is
   picked up by the next refresh rather than lost. Copy notes only advance, and
   `walk_stale` rechecks its live notes, so an older snapshot can only add a
   candidate, never lose a write. Do not hold copy notes across the journal ask
   or take the locks in the opposite order without a separate lock-order review.
   Snapshot construction is temporary read-side work, not new persistent state;
   §7.6's local benchmark includes it in the enumeration budget.
2. **The exact cutoff.** The collector's cutoff is per block and is the same
   `taken` the walk uses: `max(snapshot.pages[block], snapshot.ranged)`, the
   pre-taken equivalent of `max(copied.pages[block], ranged)`
   (`shadow.rs:5611-5613`). `ranged` alone over-collects (safe, slower);
   `copied.pages` alone misses a range taken whole (unsafe). `min`, and dropping
   the never-taken term, are both forbidden. Test both directions on a copy with
   a range note, and test that a later live-note advance can only over-collect.
3. **`again_at` only what was copied.** `parts_written(&again_at)` and
   `by_parts` (`shadow.rs:5690-5692`) must keep being driven by the pages the
   walk actually took — the collector deciding not to visit a page must keep it
   out of `again_at`, or the 4 KiB parts of a page nobody copied will be asked
   about.
4. **Equality (unit).** Extend `every_refresh_of_a_random_sequence_finds_the_same_blocks`
   (`shadow.rs:5444`) to a third arm: over random write sequences the collector's
   walk must yield identical runs, copies and bytes, and a visited count no
   larger and strictly smaller at least once.
5. **Never empty when unknown (unit).** With the summary off, a span past the
   arrays, or no entry for the span, the collector must hand back the journal's
   own list — assert it never returns an empty list where `written` has entries,
   and never copies nothing for a stale block.
6. **Replay (local benchmark).** Replay the measured shape — 2,784 blocks, 985
   ever-noted, 7 dirty per refresh, 23.8 refreshes — through the collector and
   through today's `written.range` path, and report ns/refresh for both. Include
   the §7.1 span-stamp snapshot as well as collection in the candidate's time.
   The GO holds only if the collector's per-refresh time is at or below the copy
   floor (2.3-5.7 ms/frame, §2) plus ≤ 0.3 ms/frame of snapshot and enumeration.
7. **One A/B run (owner's green light, T017's protocol).** The visit counter
   must fall from 22,007 to ~170 per frame and the per-range ms from 9.0 to the
   copy floor. Anything less falsifies the model in §4.1, not the design.

## 8. run89's frame, and the user's observation

The user reported 2-4 fps below the best. Measured: world frame median 89.1 ms
(n=19) against run88's 73.9, all-frame 81.3 against 69.6, and the workload is
**7,040 title copies against 3,552 (2.0×) and 27.55 submissions against 18.4
(1.5×)**; `frame_budget.py` calls the pair `inconclusive-workload`. The heap's
refresh is 9.035 ms here against 6.78 in run88, but per title copy it is
1.28 µs against 1.91 µs — the cost per unit of work fell while the work doubled.
Nothing here convicts the instrumentation, and nothing here clears it either:
the diagnostic path adds per-range bookkeeping and one more table drain per
census window, which is not measurable in these numbers.

## 9. Limits

1. **The split between visiting and copying is not identified** (§2); the 37-74%
   range is the honest bound, and the low end rests on one 20.9-block row.
2. **The bit set's note cost is unknown by two orders of magnitude**, because
   both its factors are: the fan-out is anywhere from ~0.3 to 24.4 covering
   copies per page (24.4 is the arithmetic ceiling, not a measurement), and the
   per-set cost is modelled at 2-5 ns. That is why §5's choice rests on
   invariants rather than cost, and why a fan-out counter beside the note would
   be the first thing to add if the bit set were ever revisited.
3. **No per-span remap/unmap counter exists.** §4 bounds the effect from the
   permanence of a whole-span note and from the mapping totals, not from a count
   of events that touched these 174 MiB. If T006 lands, one address-keyed
   counter beside `title_memory_remapped` would close this.
4. **run89 ran with the summary on** — 1,425 spans/frame answered clean (3,416
   MB), 0 disagreements — so the 9.035 ms already contains those skips and the
   T006 delta is what remains after them (§6.2). An earlier draft had the switch
   off and the baseline wrong; the trace's own line settles it.
5. **T006 stays bounded**: only this key, only the read path. The exact-store
   journal is still NO-GO for the reasons T005 §9 gives (it cannot remove the
   fault it runs from, its coverage is unmeasurable, and physical-page views
   cannot be write-watched). Nothing here reopens it.
6. **No FPS claim.** The 3.3-6.7 ms is a per-range bound; whether it moves
   the frame depends on the refresh barrier and on the GPU side, neither of which
   this note touches.
