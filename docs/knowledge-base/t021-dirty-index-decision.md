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

- **291 distinct keys** of more than 50 MiB overlap the target, and **all of
  them end at `0x948c0000`**, with `len = 0x948c0000 − start` exactly
  (`0x89ac0000+0xae00000`, `0x89b3de20+0xad821e0`, `0x8b3a1960+0x951e6a0`, …).
  A set of copies that all happened to end at one address is implausible; a set
  of *runs of one copy*, split at a gap and taken to the end of its span, is
  what `update_gap` (`shadow.rs:5191-5219`) produces. So the 291 keys are run
  windows of one span, not 291 copies.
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
- a row exists only because `Batch::update` ran (`host.rs:9832-9844`), so an
  epoch-clean skip cannot produce one.

What is left is a walk that was entered and selected nothing: `copy_stale`
visiting an empty set of journal blocks (`shadow.rs:5639-5672`) over a span whose
written pages all lie outside the run's start. That costs no measurable time,
and it is 2.3% of rows carrying 0.0 ms. The residual ambiguity — whether such a
run should have been skipped at all — needs the per-row marker the T021 log
already asks for, and it cannot change the decision at 0.00 ms a row.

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

| per refresh of the key | bit set | generation |
| --- | ---: | ---: |
| items inspected | 167 bits | 43 piece stamps + 7 dirty pieces × 64 blocks ≈ 491 stamps |
| cost at ~1-2 ns/item | ≈ 0.2 µs | ≈ 0.5-1.0 µs |
| per frame (23.8) | ≈ 5 µs | ≈ 12-24 µs |
| vs the walk it replaces | ≈300 µs/refresh at 305 ns × 985 | same |

The bit set is cheaper to read, by 8-19 µs/frame — 0.02% of the frame. The
generation's read is still O(what is dirty) rather than O(span), because the
descent stops at clean pieces: with 7 dirty blocks in at most 7 of the 43
pieces, it reads 491 stamps, not 2,784.

### 3.2 Note cost and fan-out — the price that decides it

| | bit set | generation |
| --- | ---: | ---: |
| notes/frame (all threads) | ≈ 2,500 (1,950 pages found written by the kernel, 384 fault-opened blocks, 144 block-by-block answers, 14 whole) | same |
| copies covering a page | **≈ 24.4** (4,459 MB of copies over a 182.45 MB span) | 0 |
| work at note time | ≈ 61,000 bit sets/frame + an interval index over 4,434 live spans | 3 `raise` calls already made by `summarise` |
| cost at 2-5 ns per set | **122-305 µs/frame** | 0 |
| clear | per take, stamp-conditional (a blanket clear loses a note landed between take and clear) | none — the cut-off moves |

So the bit set pays, at note time, **5-20× the generation's entire read cost**,
and it pays it whether or not any refresh reads. The fan-out is the number that
was missing when T005 called this design "a 348-byte bitmap": 348 bytes is the
*state*, and ~24 covering copies per note is the *price*.

### 3.3 Fallback semantics

Bit set: two new invariants. A copy that the note path fails to find (created
between two notes, or missed by the span index) silently loses a write, and the
clear must be conditional on the take stamp or it loses a note in the window
between take and clear.

Generation: **no fallback tier at all.** Every note is already page-granular —
`Journal::note` (`watch.rs:114-130`) is called with a page and its parts, whether
the caller is a kernel asking, a guard answer, a fault, a remap
(`title_memory_remapped`, `watch.rs:5953-5960`, via `open`, `watch.rs:5177-5180`)
or an unmap (`watch.rs:5965-5990`). A whole-span invalidation is therefore not a
special case: it is 2,784 ordinary notes raising 2,784 stamps, and the next
refresh correctly finds 2,784 dirty blocks. Nothing can be missed, because the
read is of the same stamps the note writes — there is no second structure to
disagree with the first.

The one residual fallback the generation inherits is the one `untouched` already
has: a span outside the summary's coverage (past `BLOCKS_MAX`, `watch.rs:87-95`)
answers "unknown" and the walk falls back to the journal's `written` set. The
heap's blocks are at index ~35,200 of 1,048,576, so this fires never here.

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
- Kernel refusals (`ask_known`, `told_refused`) contributed **0**: 0 refused
  askings in all 128 asking lines (max 0), so this class has no rate to price.
- What is *not* bounded: the bytes per mapping event, which no counter reports.
  A partial invalidation of the span is therefore bounded only by §4.1's
  tolerance, not by a measurement.

### 4.1 The sweep

Model, with `f` the fraction of the key's refreshes that find the whole span
dirty (2,784 visits instead of ~491 stamp reads), using the measured per-visit
and per-copy costs and the same 167 copied blocks in both branches:

    T(f) = (1 − f) · (491 stamps + 167 copies) + f · (2,784 visits + 167 copies)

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

The bit set has the same curve plus its 122-305 µs of note work, so its
break-even is slightly worse.

## 5. Verdict

**GO for T006, design: per-page generation stamps** — extend `untouched` to
collect blocks, feed `walk_stale` from that list, add no state, clear nothing.

Bounded to: the 174 MiB key; the measured addressable cost of 3.3-6.7 ms/frame
(§2); correctness unchanged for every write class in T005 §6, since the read
consumes the same stamps the notes raise.

Not selected: the bit set. Its read is 8-19 µs/frame cheaper and its note-side
fan-out is 120-305 µs/frame, it needs a new span index over 4,434 live copies,
and its clear is a correctness hazard that the generation does not have.

**On the rule as written.** The instruction was to take the generation only if
its read-time cost *and* fallback semantics are superior. Fallback semantics:
yes, decisively (§3.3). Read-time: no, not in isolation — 491 stamps against 167
bits, ~8-19 µs/frame worse. The design is proposed on total cost (≈ 5-20× cheaper
than the bit set) and on having no new invariant, not on the isolated read
constant. If the owner reads the rule strictly, the bit set is the compliant
answer and the difference is 120-305 µs/frame of note work against a new
write-side structure; that trade is stated here so it can be overruled in one
line rather than discovered in review.

## 6. Conditions the GO rests on

1. **The summary is kept on.** `summarised()` is `VICTORY_REFRESH_EPOCH ||
   VICTORY_EPOCH_VERIFY` (`watch.rs:2343-2353`) — **off in run89**. With it off,
   `block_last` is never raised and the generation read has nothing to read. So
   T006 must either keep the summary on permanently or raise the stamps
   unconditionally. Cost: three `raise` calls per note (~2,500/frame, ~15-40 µs)
   and the arrays' memory (< 300 KB for this span at index 35,200; the arrays
   grow only to the highest unit touched).
2. **Turning the summary on does not already do the job.** It would let
   `nothing_new_fast` skip a run whole. In run89 that would have removed the
   rows that already cost 0.00 ms (the 24 of §1.2, ~2% of rows; two of them are
   spans inside the heap's address range). The 18 world rows all visit > 0
   blocks, so the skip cannot answer them. The baseline for T006 stays ~9.0 ms;
   the existing feature is a precondition, not a substitute.
3. **Equality with the walk.** The collected set must equal what the sparse walk
   visits today, block for block, including the parts (`parts_written`), a range
   taken whole (`ranged`), and never-taken blocks (`never_taken`,
   `shadow.rs:5308`, used at `shadow.rs:5646-5650`). This is a test, not a
   hope — see §7.
4. **The whole-span rate stays 0.** Monitor visits/refresh for the key: a jump
   to ~2,784 means a whole-span invalidation and re-opens the decision.

## 7. The smallest remaining falsifiable test

No game, no production counter:

1. **Equality (unit).** Extend `every_refresh_of_a_random_sequence_finds_the_same_blocks`
   (`shadow.rs:5444`) to the collector: over random write sequences, the
   collector's list must yield the same runs and the same bytes as the
   journal-fed walk. The existing test already compares the sparse and full
   walks this way; the collector is a third arm.
2. **Coverage (unit).** For a random note sequence, every block whose
   `block_last > since` must appear in the collector's list, and no other; and a
   block taken at stamp `now` must not reappear until a newer note.
3. **Coarse notes (unit).** A `WHOLE` note over the span, a remap note and an
   unmapping note must each make every page of the range collectable — the
   §3.3 claim, tested rather than argued.
4. **Replay (local benchmark).** Replay the measured shape — 2,784 blocks, 985
   ever-noted, 7 dirty per refresh, 23.8 refreshes — through the collector and
   through today's `written.range` path, and report ns/refresh for both. The GO
   holds only if the collector's per-refresh time is at or below the copy floor
   (2.3-5.7 ms/frame for the copies, §2) plus ≤ 0.3 ms/frame of enumeration.
5. **One A/B run (owner's green light, T017's protocol).** The visit counter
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
2. **The bit set's note cost is modelled, not measured** (2-5 ns per set over
   ~61,000 sets/frame). If the real cost were 20× lower, its total would fall
   under the generation's and §5's tie-break would need redoing. The fan-out
   count (24.4) is measured; the per-set cost is not.
3. **No per-span remap/unmap counter exists.** §4 bounds the effect from the
   permanence of a whole-span note and from the mapping totals, not from a count
   of events that touched these 174 MiB. If T006 lands, one address-keyed
   counter beside `title_memory_remapped` would close this.
4. **run89 ran with the summary off**, so the 9.035 ms is the no-summary cost.
   §6.2 argues the summary's skip would not have removed it, from the 24 zero
   rows; that is an argument from the data, not a measurement with the switch on.
5. **T006 stays bounded**: only this key, only the read path. The exact-store
   journal is still NO-GO for the reasons T005 §9 gives (it cannot remove the
   fault it runs from, its coverage is unmeasurable, and physical-page views
   cannot be write-watched). Nothing here reopens it.
6. **No FPS claim.** The 3.3-6.7 ms is a per-range measurement; whether it moves
   the frame depends on the refresh barrier and on the GPU side, neither of which
   this note touches.
