# T005 — one hot allocation's CPU write/guard cycle

Status: read-only census and design note, 2026-11-30, at master `84b52a14`.
Revised after review of `9141cc51`: the block-visit derivation (§5), the
sibling-region claim (§2.1), the switch provenance (§4, §7) and the save framing
(§1, §9) were wrong and are retracted in §10. No production behaviour, counter
or test is changed by this ticket, and no game was launched for it. Every figure
below is read from the existing traces (`run-dirs/leotux-run84/`,
`run-dirs/leotux-run88/`) or recomputed from them. Line numbers are of
`84b52a14` in `victory-7900xtx/`. No runtime data is committed here.

This note selects **one** allocation on measured heat — ranked by **time**, not
by fault count — and counts its writes, fault opens, re-protections, refreshes
and exact-store coverage as far as the traces can. Where they cannot, it says so
and names the smallest counter that would, rather than estimating a number. It
ends with a **directional** GO/NO-GO for T006, bounded to that allocation and
explicitly not frozen (§9).

## 1. The selected allocation

One range key: **`0x88af0000 + 0xae00000`** in run88 (`0x89ac0000 + 0xae00000`
in run84 — the address is ASLR, the length is the identity). 182,452,224 bytes =
174.0 MiB = 2,784 blocks of the guards' 64 KiB = 44,544 pages of 4 KiB.
`VirtualQuery` reports `MEM_MAPPED` (`memory 0x40000`) — a section view, which is
why it is guarded at all: physical-page views cannot be write-watched, so this
memory's writes are seen by the fault handler and the journal, never by the
kernel's dirty bits (`watch.rs:9-14`, the module's "physical-page views"
paragraph).

**What the key proves, and what it does not.** `copystat::range` is fed from
`Batch::update` with one copy's run (`host.rs:9842`), and its key is
`(address, len)`: the table proves that one copy's run over this whole span is
refreshed whole, and it *cannot* distinguish one copy from two that refreshed the
identical span, whose entries would merge. The early census shows one host copy
of 174 MB (`host copies of title memory: 1 alive 174 MB`) and one copy in the
card's memory (`host copies in the card's memory: 1 copies 174 MB`); by the end
of the same run the card holds 103 copies totalling ~2.9 GB. "One copy" is
therefore an inference from the early line plus the single key, **not a proof**,
and nothing below depends on it.

| per frame, this range (median of its census rows) | run84 (n=16) | run88 (n=15) |
| --- | ---: | ---: |
| refreshes of the whole 174 MiB run | 23.8 | 23.4 |
| declared span of those refreshes | 4343 MB | 4264 MB |
| bytes copied (changed) | 9.46 MB | 9.38 MB |
| time in `Batch::update` | **6.43 ms** (max 8.26) | **6.78 ms** (max 7.92) |

The next heaviest range in either run is **1.21 ms** (run84) and **0.59 ms**
(run88) — 4 MiB copies. This one range is 5–11× the next.

No saving is forecast in this note, and no share of any frame-level or
cross-run figure is attributed to it. What is measured is the 6.4–6.8 ms this
one range costs; what a narrower walk would return is bounded by that and by
nothing smaller that has been measured (§5, §9).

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

Two bookkeeping facts decide what that table may be used for, and both are in
the code:

1. **Rows are ranked by walked bytes, not by time** (`copystat.rs:1689` sorts on
   `bytes`). "The heaviest" in the log means "walks most", so the time column has
   to be re-ranked by hand. Ranked by time, this allocation is first in both
   runs.
2. **A span's time and copied bytes are counted once, in the region it starts
   in; only its walked bytes are cut at the region ends** (`copystat.rs:395-411`).
   The 174 MiB span crosses three regions (`0x88000000`, `0x8c000000`,
   `0x90000000`), so those three rows carry 1,311 + 1,588 + 1,409 MB of walked
   bytes from **one** call, with 7.60 + 0.00 + 0.00 ms. The zeroes are this
   attribution artifact and nothing else: they do **not** say the sibling
   regions' refreshes were skipped, and an earlier revision of this note wrongly
   read them that way (§10.2).
3. A range key is `(address, len)` (§1), so two copies refreshing the identical
   span are one row.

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

The 0.6 ms figure is **not** usable as a forecast at today's refresh count:
0.6 ms × 23.4 would be 14 ms, more than twice the 6.78 ms the whole `update`
costs. Either fewer `guard()` calls are made per refresh than refreshes happen
(the `published` bit path, `watch.rs:2326`, answers some with no call at all) or
the call is cheaper than run 58's; the traces cannot say which. The
`walk_stale()` figure is a full-scan-era count for that heap
(66,406 = 23.85 × 2,784), not corroboration of today's sparse-walk totals —
§5 says what the live number is and why it cannot be read per range key.

### 2.3 The shards agree, which is corroboration and not attribution

The guards' state is sharded by a hash of the 64 MiB region (`watch.rs:3213`,
`watch.rs:3222`). The three regions this allocation spans hash to shards **0, 5
and 1**. Those are, in that order, the three shards with the most guard-lock
blocked time in every late run88 census:

| shard | blocked ms/frame | waits/frame |
| --- | ---: | ---: |
| 0 | 30.40 | 150 |
| 5 | 3.58 | 209 |
| 1 | 1.80 | 91 |
| all 8 | 36.37 | — |

98% of the frame's guard-lock blocked time sits on the three shards this one
allocation spans, and a guard lock is held only while a block's state changes
(`watch.rs:3450`, `apply_runs` at `watch.rs:4253`, `set_read_only` at
`watch.rs:4108`). That is strong support for the selection. It is **not**
attribution: 156 regions share 8 shards, so other memory contributes to those
shards too. §8 names the counter that would turn this into a number.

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
                                                     visits journal.written ∩ span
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
3. **the walk** — the refresh visiting the journal's blocks in the declared run
   to ask, per block, whether the copy's stamp is older than the journal's
   (`walk_stale`). §5 is what the walk actually visits.

## 4. Census: what is measured, by whom, and whether it engaged

Scopes matter here. The frame's counters are all-threads; the allocation's are
one copy's runs. They must not be added.

| quantity | value (run88) | writer in the code | engaged? |
| --- | ---: | --- | --- |
| **this range** | | | |
| refreshes of the run / frame | 23.4 (med), 26.8 (peak) | `copystat::range` (`host.rs:9842`) | yes |
| declared span of those refreshes | 4,264 MB | same | yes |
| bytes copied / frame | 9.38 MB | `copystat::region` (`host.rs:9844`) | yes |
| time / frame | 6.78 ms (max 7.92) | same | yes |
| **walk, all copies** | | | |
| blocks visited / frame | **20,541** (max 35,217; run84 25,781 / 35,707) | `C::BlocksWalked` (`shadow.rs:5430`) | yes |
| blocks named written / frame | = visited in 45/49 windows, never >1.5% apart | `walk_stale`'s `named` (`shadow.rs:5497`) | yes |
| **guard cycle, all threads** | | | |
| write faults | 324 | `open_fault`, counted per frame | yes |
| blocks made read-only | 559 | `set_read_only` (`watch.rs:4108`) | yes |
| protection-change ms | 33.2 | `set_read_only`/`make_writable` | yes |
| guard-lock blocked ms | 29.5–40.3 over six late censuses | `Guards::lock` (`watch.rs:3450`) | yes |
| `guard()` time, all ranges | 29.5 med, 41.4 in the last census | `writes`→`guard` (`copystat::C::GuardUs`) | yes |
| kernel askings / MB | 244 / 1,765 | `kernel_written` (`watch.rs:531`) | yes |
| blocks hot / turned hot | 27 / 25.6 | `hot_written` (`watch.rs:668`), `hot_frames` (`watch.rs:2811`) | yes |
| told as written for being hot | 3 | same | yes |
| **opt-in mechanisms, off by project default** | | | |
| stores done beside the guards | 0 | `titlewrite::store` (`titlewrite.rs:393`) | **no** — `stores_on()` reads `VICTORY_STORE_BESIDE`, unset (`titlewrite.rs:73-79`) |
| copies done beside the guards | 0 | `titlewrite::copied` (`titlewrite.rs:138`) | **no** — `copies_on()` reads `VICTORY_COPY_BESIDE`, unset (`titlewrite.rs:65-71`) |
| pieces asked early | 0 | `ask_early` (`watch.rs:1116`) | **no** — `VICTORY_ASK_EARLY` unset ⇒ `early()` is `None` (`watch.rs:1068-1076`) |
| process page faults | 0 | `page_faults()` (`copystat.rs:1335`) | **no** — 0 in every line of both runs, which a process touching 4.4 GB cannot have; the struct reads back zero under Wine, so this is a dead counter, not a quiet one |

The provenance of those zeros matters, because the log line does not carry it:
`copystat.rs:1436-1438` prints the strings `(VICTORY_COPY_BESIDE=1)` and
`(VICTORY_STORE_BESIDE=1)` **unconditionally**, as a description of what the
switch would do, so their appearance in a trace says nothing about its state.
The evidence is the opt-in default in `copies_on`/`stores_on` and the project
decision recorded at `victory-7900xtx/docs/linux-wine.md:1065-1068`: a fork
measured −3.2 ms/frame with both on, and here two runs each way measured nothing
(31.8/31.6 with, 31.5/31.8 without, the store alone 31.7/31.8, runs 223–228).
They were left off, and no run since has turned them on.

`324`, `559`, `33.2` and `0.0` are the last-30 values `scripts/frame_budget.py`
emits (`scripts/frame_budget.py:33-38`). The visit and region figures are window
figures, not per-frame samples: both are reset and printed by the same census
line (27 windows in run88, 22 in run84, ~5 s apart), so a visit count and a
copied volume from the same window may be paired — and only those.

**Not attributable at all.** Fault opens, re-protections and their time have no
per-address key. This allocation's share of the 324 faults and 33.2 ms cannot be
read from any run: the fault counter is a frame total, the shard split is a
lock-wait split, and `faultbook.rs` (per-block records, 40 bytes each, written to
a file outside the repo) needs `VICTORY_FAULT_BOOK` and was off in both runs.
The same is true of the walk: `C::BlocksWalked` is one total for every copy in
the frame, and there is no per-copy column (§8).

## 5. What the walk actually visits, and why the old ratios were wrong

The default walk is **sparse**: `walk_stale` visits the union of the journal's
blocks in the range and the blocks never taken (`shadow.rs:5539-5572`), not
every block of the range. The full scan is the disabled mode
(`VICTORY_SPARSE_WALK=0`, `shadow.rs:5573-5585`). So `refreshes × 2,784` — 65,146
for run88 — is an upper bound the default mode never reaches, and an earlier
revision of this note used it as a measurement. That is retracted (§10.1).

What the traces do carry is one total for all copies per frame: **20,541 blocks
visited** (median, max 35,217) in run88 and 25,781 (max 35,707) in run84. In
45 of the 49 windows the number named written equals the number visited; the
other four differ by less than 1.5%, with visited always larger. That is what
the sparse walk produces in the steady state: once every block of
a copy has been taken, `never_taken` is empty (`shadow.rs:5246`,
`shadow.rs:5546-5550`) and the visited set is exactly `journal.written ∩ span`
(`shadow.rs:5497`, `shadow.rs:5552`).

Two consequences, both load-bearing for T006 and both absent from the first
revision:

1. **The journal's `written` map is monotone.** A page's stamp is raised, never
   removed (`watch.rs:114-130`), so the sparse walk's visited set is "every block
   ever written in this span", not "every block written since this copy took it".
   It cannot shrink as copies take blocks; only `nothing_new_fast`
   (`shadow.rs:4995`) can skip a run whole.
2. **This copy's share of the 20,541 is not measured.** If all of it were this
   copy's, each of its 23.4 walks would visit ≈878 blocks (median) and ≈1,505 at
   the frame with the most visits — 31% and 54% of the 2,784-block span. That is
   an upper-bound attribution, not a count.

Re-derived direction, with the arithmetic shown:

| per frame | run84 | run88 | how |
| --- | ---: | ---: | --- |
| declared span, this range | 4,343 MB | 4,264 MB | `copystat::range` |
| copied, this range | 9.46 MB | 9.38 MB | `copystat::region` |
| span : copied | 459 : 1 | 455 : 1 | **declaration** ratio — not visits |
| blocks visited, all copies (median window) | 25,781 (max 35,707) | 20,541 (max 35,217) | `C::BlocksWalked` |
| copied, all regions (median window) | 31.3 MB | 28.8 MB | region header, `copystat.rs:1693-1701` |
| visited : copied-block-equivalents | 54 : 1 | 47 : 1 | copied ÷ 64 KiB against the visits |
| the same pair, last window of each run | 61 : 1 | 64 : 1 | 33,966 / 560 and 33,557 / 523 |
| ns per visited block | ≥180 ns | ≥193 ns | 6.43 / 35,707 and 6.78 / 35,217 |

So the direction is **tens of visited blocks per changed block**: the windows
give 47–64 : 1. The global copied-byte fraction is about 1.8–2.1%; the per-copy
fraction is unsettled, provably not the retracted 0.22%, and cannot be below
about 0.7% even if every visit were attributed to this copy. The cost per
visited block is **at least ~190 ns**, and ~330 ns if the whole frame's visits
were this copy's; the old 97–104 ns came from dividing by blocks the walk does
not visit and is retracted.

What survives from the earlier reading, correctly scoped: the *declared span* is
455× the copied bytes, and 99.78% of that span is unchanged. That is a statement
about the declaration, not about the walk. It is why a narrower unit — not a
faster walk — is the lever, and it is the only claim about this allocation that
does not need the per-range-key visit count.

## 6. Every write class, and the complete fallback

For a dirty journal to be *complete* on this allocation, every one of these must
end in a note the journal (and any index over it) sees. Each already exists at
`84b52a14`; T006 does not get to invent a shorter list.

| # | write class | what sees it today | covered by an allocation index? |
| --- | --- | --- | --- |
| 1 | title's single store into a read-only block | `on_write` (`watch.rs:6419`) → `open_fault` (`watch.rs:5211`) → `note` | yes, at 64 KiB |
| 2 | store wider than one block (SIMD, `rep stos`) | `store()` declines (`titlewrite.rs:413`), block opened | yes, all touched blocks |
| 3 | title's `memcpy`/`memmove`/`memset` | `titlewrite::copied` (`titlewrite.rs:138`) / `set` (`titlewrite.rs:157`) **only with `VICTORY_COPY_BESIDE=1`**; otherwise store-by-store faults | yes, but by fault, not by the copy hook |
| 4 | store into a block left open (hot or resting) | **not seen at the store**; `hot_written` (`watch.rs:668`) is asked only when `guard()` visits the block (`watch.rs:3862`) | **only if the block is visited** — see the precondition below |
| 5 | write through another view of the same physical page | `ViewsStep` (`watch.rs:3318`) + `open_fault` tell every view; `alias_noted` (`watch.rs:2051`), `views_changed` (`watch.rs:771`) | yes, but the index must key on the *page*, not the view address |
| 6 | our own writes: refreshes, landings, descriptor mirrors | `wrote` (`watch.rs:1292`), `landed_beside` (`watch.rs:3635`), `writing` (`watch.rs:5420`) | yes |
| 7 | the kernel's writes for the title (CPU copies, DirectStorage) | `kernel_written` (`watch.rs:531`); counted as "writes behind the guards" (0 seen) | only as a whole-range note — must fail closed |
| 8 | mapping / unmapping changes | `title_memory_remapped` (`watch.rs:5953`), `title_memory_unmapping` (`watch.rs:5965`) open the range | only as a whole-range note — must fail closed |
| 9 | placeholder reservations where the kernel refuses | `ask_known` (`watch.rs:1608`), `told_refused` (`watch.rs:1730`) | only as a whole-range note — must fail closed |
| 10 | GPU UAV stores into the memory | *not a CPU write*; the card's compare/snapshot path covers it (T007/T008) | out of scope, unchanged |

The complete fallback is three rules, not a new mechanism:

- **The guards stay exactly as they are.** No page of this allocation is left
  writable. Classes 1–5 keep paying their faults; the journal gains no new write
  path to be wrong about.
- **A hot or open block forces its own visit, or the run goes dirty.** Class 4 is
  the one that breaks a naive index: `hot_written` and `stays_hot` are consulted
  inside `guard()`'s loop over the blocks it was asked about
  (`watch.rs:3853-3880`), and a block left open is *told as written* precisely
  because that loop reaches it. An index that skipped such a block would never
  ask, the block would stay open, and the write would stay invisible until some
  other asking happened to cover it. The index must carry "open or hot" as a
  reason to visit, or mark the whole run dirty while any block in it is open.
- **Any state the index cannot key precisely marks the whole run dirty** —
  classes 7, 8, 9, any note whose `parts` is `WHOLE` over a span wider than one
  block, and any block with no stamp yet (`copied.untaken`,
  `shadow.rs:5546-5550`).

One correctness rule belongs to the implementation: **a bit may only be cleared
against the stamp the copy actually took.** The walk's test is
`taken == 0 || write > taken` (`shadow.rs:5511-5513`), and the take writes `now`
into the copy's note (`shadow.rs:5522`). A blanket clear after a take would drop
a note that landed between the take and the clear, so the clear must be "clear
the bits whose recorded write is ≤ the stamp this take wrote", never "clear the
range".

Note the consequence for T006's literal wording: the journal cannot *replace*
the guard cycle on this memory. The kernel write-watch — the one mechanism that
could see a store without a fault — does not cover physical-page views, which is
why the guards exist here at all (`watch.rs:9-11`), and `closed-paths.md:8`
records the kernel dirty-bit route as closed on this host.

## 7. Exact-store coverage: what exists, why it is off, and what it would buy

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
  (`learn`, `titlewrite.rs:297`), a correctness win and not a reduction in
  faults.

Eligible coverage for the 174 MiB allocation is **unmeasured**. The three
counters that would answer it (`DONE[3]` stores done, `DONE[4]` not understood,
`DONE[5]` blocks opened for too many, `titlewrite.rs:32-37`) are zero because the
switch was never on, and `LEARNED` (`titlewrite.rs:291`) and `SITES`
(`titlewrite.rs:277`) are populated only while it is. The only measured price of
turning both hooks on is the fork's −3.2 ms/frame, which did **not** reproduce
here (`victory-7900xtx/docs/linux-wine.md:1065-1068`) — so the mechanism's own
cost is, on this project's evidence, unmeasured in both directions too.

What the source says about the *shape* of the writes: *"what faults is, by the
time spent in it, for a third the title's `memcpy`, and for most of the rest
single stores into objects that lie in memory some buffer's copy covers: a flag,
a reference count, the link of a free list"* (`titlewrite.rs:8-13`, run
faults-1) — another heap's profile from an older run, a reason to expect
single-store dominance, not a measurement of it.

## 8. What cannot be counted, and the smallest counters that would count it

Four quantities T005 asks about are not in any recorded run:

1. **fault opens belonging to this allocation.** Only the frame total (324).
2. **re-protections belonging to it.** Only the frame total (559 blocks, 33.2 ms)
   and a lock-wait split by shard.
3. **eligible exact-store coverage for it.** Only a switched-off mechanism.
4. **blocks this copy's refreshes visit.** Only the all-copies total (§5).

The first three take **one diagnostic counter**, keyed the way
`copystat::region` is already keyed (`at >> 26`):

- in `open_fault` (`watch.rs:5211`) and `set_read_only` (`watch.rs:4108`) /
  `make_writable` (`watch.rs:4809`): `(faults, read-only blocks, give-back
  blocks, µs)` per 64 MiB region;
- in `Journal::note` (`watch.rs:114`): pages and parts noted per region — the
  *writes* count, taken from the tracking path that is already complete;
- one added line in the per-frame report, next to the region table
  (`copystat.rs:1693`).

The fourth is **a column, not a new mechanism**, and it is the one T006 needs
first. `C::BlocksWalked` is added in `copy_stale` (`shadow.rs:5430`), one frame
below `Batch::update`, which calls `copystat::range` with the copy's identity in
hand (`host.rs:9842`). Carrying "blocks visited" and "blocks copied" up to those
two `copystat` calls gives a per-range-key visit count at the same place the
per-range-key time already lives. Without it, every statement about this
allocation's walk is an upper bound (§5).

That is ~40 lines in the existing patterns, gated on `feature = "diagnostics"`
and on nothing else: no behaviour change, no new tracking. It is T021's first
deliverable, before T006's scope is fixed.

For the eligibility question there is a smaller one already built:
`titlewrite::busiest()` (`titlewrite.rs:376`) prints the 16 busiest faulting
store sites with "stayed/changed" counts — but only with the store switch on.

## 9. Verdict for T006

**Directional GO only; the scope is not frozen.** The direction is that the
largest measured per-range refresh cost in both runs (6.43–6.78 ms/frame) is
spent on a range whose walk visits tens of blocks per changed one, over a visit
set that cannot shrink as copies take blocks — and a per-copy dirty set would
change both properties. Whether T006 should be that change is **not decided
here**, for two reasons this census establishes:

1. **The per-range-key visit count that sizes the win is unmeasured** (§5, §8). The
   20,541 is all copies; this copy's share could be most of it or a fraction.
2. **The delta over the machinery that already exists is not priced.** The
   journal already keeps an exact per-block last write (`block_last`, raised in
   `Journal::summarise`, `watch.rs:132-152`) and already answers "was anything
   written in this span since `since`" through `untouched` → `untouched_since`
   (`watch.rs:153-179`, `watch.rs:2401-2419`), which `nothing_new_fast`
   (`shadow.rs:4995-5027`) uses to skip a run whole. What is missing is not the
   information but its *shape*:

   | today | with a per-copy dirty set |
   | --- | --- |
   | `untouched` is a boolean per span: "skip the run" or "walk it" | an iterable set of blocks dirty since *this copy's* stamp |
   | a walk visits `journal.written ∩ span` — every block ever written there — after a `written.range(first..last)` materialisation per refresh (`watch.rs:1364-1375`) | a walk visits only blocks whose stamp is newer than the copy's take |
   | the set cannot shrink; only a whole run can be skipped | the set empties as the copy takes blocks |
   | cost is one range query over the span however few blocks are dirty | cost is proportional to the dirty blocks, plus one clear |

   The design is therefore a *view* over `block_last`, not a second journal: the
   same note raises the block's stamp and sets the bit, and the bitmap adds only
   iteration order and a per-copy cut-off. That delta — not "a journal" — is what
   T006 would implement, test and benchmark, and it is the thing an
   independently verified verdict needs in front of it.

**NO-GO for T006's literal scope** — an exact-store journal that *replaces* the
guard cycle, with guard/write-watch as the fallback for uncovered writes — for
this allocation, on three independent grounds, unchanged by this revision:

1. it cannot remove the fault it depends on (§7): `store()` runs from the
   handler, so the exception is still paid, and only the protection call is
   saved — the half already implemented, measured at −3.2 ms on another fork and
   at nothing here, and left off;
2. its coverage is unmeasurable here (§8): the switches are off in every run and
   no per-address store census exists, so "no CPU write can bypass" cannot be
   shown, only asserted;
3. the memory cannot be write-watched (§1, §6): physical-page views are exactly
   the case the kernel's dirty bits do not cover, so there is no second path to
   fall back on if the store decoder misses a write.

### The cheapest falsifiable verification

No game, and no counter added to production, in this order:

1. **Size it first** — land the per-range-key visit column (§8), read it in one
   ordinary approved run, and only then commit to a number of blocks saved. The
   benchmark below is the second gate, not the first.
2. **Equality** — extend `every_refresh_of_a_random_sequence_finds_the_same_blocks`
   (`shadow.rs:5382`) to the index walk: over a random write sequence, the runs
   and the copied bytes must equal the full walk's, and `blocks` must be strictly
   fewer at least once (the test already asserts this for the sparse walk).
3. **No miss** — for a random note sequence, assert the index ⊇ the set of blocks
   `journal.written` reports in the run, and that a bit cleared against a take
   stamp is never a bit whose note is newer than that stamp (§6).
4. **Hot and open blocks** — a copy over a span with one hot block must visit it
   or go dirty; assert a write to the hot block is found by the next refresh with
   the index on.
5. **Fail-closed, at a swept rate** — a `WHOLE`-part note, a mapping-change note
   and an `ask_known` refusal covering more than one block must each set the
   whole bitmap, and the index walk must then equal the full walk block for
   block. The benchmark must **sweep the fallback rate from 0 to 1**: mapping
   activity is high in this run (≈1,100 views mapped and ≈900 unmapped a second,
   71k alive), so a fallback that fires on most refreshes is a live possibility,
   not a corner case, and the break-even rate is a number T006 needs. No step of
   this design may assume the fallback never fires.
6. **Benchmark, locally** — replay the per-copy shape once step 1 has measured it
   (walks of a 2,784-block span with the measured ever-written and dirty sets),
   through the current sparse walk and the index walk, reporting visits and ns at
   each fallback rate. Falsified if the visits do not fall on the measured shape,
   or if the index walk is not cheaper at the measured fallback rate.

Runtime A/B is T017's, and needs the user's separate green light; nothing here
implies it.

## 10. Evidence, what it does not say, and what this revision retracts

**What it says.** One 174 MiB `MEM_MAPPED` range, refreshed 23.4×/frame over its
whole declared span, costs 6.78 ms/frame (run88) and 6.43 (run84) — first by time
in both runs, 5–11× the next range, on the three shards that carry 98% of the
frame's guard-lock blocked time, and the same heap the source's own `guard()` and
`walk_stale()` notes name. Its declared span is 455× the bytes it copies. The
frame's walk visits 20,541 blocks in run88 (25,781 in run84) across every copy,
at a floor of ~190 ns each. The guard cycle is 324 faults, 559 blocks made
read-only, 33.2 ms of protection change and 36–40 ms of guard-lock blocked time,
all threads; none of it is attributable to this allocation.

**Retracted from `9141cc51`.**

1. `65,146` block visits and `108 : 1`, `0.22%`, `97–104 ns` — derived from
   `refreshes × 2,784`, a full-scan count the default sparse walk never reaches
   (`shadow.rs:5539-5585`). Replaced by the measured all-copies 20,541 and the
   derived 47–64 : 1 and ≥190 ns (§5).
2. "The sibling regions show 0.00 ms because the summary answered them without a
   walk" — false: their time is counted in the span's start region
   (`copystat.rs:395-411`). No such mechanism claim survives.
3. "`VICTORY_STORE_BESIDE`/`COPY_BESIDE` unset, per the trace label" — the label
   is printed unconditionally (`copystat.rs:1436-1438`). The switches are off by
   opt-in default and by the decision at `linux-wine.md:1065-1068`.
4. `602`/`610` "distinct written blocks per frame" — the traffic counter unions
   the pieces of a **~5 s window** (27 lines in run88, one every ~5.1 s) and
   divides by the window's frames, so it is an upper bound on a single frame's
   set, not a per-frame working set. It is not used as a write count here.
5. "One copy, not a family of them" — the early census says one 174 MB copy, the
   final one says 103 card copies, and the range key cannot tell one copy from
   several over the same span (§1).
6. `41.4 ms` for `guard()` — that is the last census; the median over the 27
   censuses is 29.5 ms (§4).
7. "26–28% of the refresh barrier T003 measured" — a cross-run ratio against
   T003's run84 counter, which is itself an upper bound shared with the snapshot
   spread. No share of that barrier is claimed here.
8. "The card-side copy of the same 174 MB receives 12.2–14.6 MB/frame" — that
   line totals all 103 card copies, not this one.

**What it still does not say.**

1. This allocation's fault opens, re-protections, their time and its block visits
   are unknown (§8). The shard correspondence is not attribution.
2. Exact-store eligibility for it is unknown; the counters are opt-in and off,
   and the only profile in the source (`titlewrite.rs:8-13`) is another heap's
   and another run's.
3. No saving is forecast. The 6.43–6.78 ms bounds what any walk change can
   return. The per-note fan-out across thousands of live copies is the dominant
   delta term, not a rounding item; it, the per-refresh fixed cost and the
   fallback rate are unmeasured, and §9 makes the first a precondition rather
   than an assumption.
4. `closed-paths.md:38` already warns that the 20 GB "refreshed" figure is
   declared span length, not reads — this note does not re-litigate that, it
   prices one allocation's share of it.
5. `closed-paths.md:37` records "~445 VirtualProtect calls at ~138 µs" and
   "~32 ms" in the same sentence for run66/68; 445 × 138 µs is 61 ms, so one of
   the two figures is stale or derived. This note uses only the counters the
   report parser reads (`scripts/frame_budget.py:33-44`) and does not reuse the
   138 µs.
