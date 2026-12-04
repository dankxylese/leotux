# T017 ledger wiring — the population line, the marks, the joins and the verdict

Branch `leotux-t017-ledger-wiring`, worktree `worktrees/t017-ledger-wiring`, from
master `750ff518`. Wires the per-cell ledger that `leotux-t017-ledger` merged as
logic and tests only (`docs/knowledge-base/t017-ledger-instrument.md`), in that
note's §12 order, so a run can print a ledger and a verdict. The design is
`run-dirs/fleet/run102-instrument-design.md` (closed PASS).

Lane state: **`production-ready`**. The tests round wrote the nine tests and
nothing else; the production round (§6) filled the seams and wired `look()`,
`record()` and `faultbook`. No `cargo`, no Wine, no game in either round: the
orchestrator measured the RED at `d4215a62` (39 unresolved symbols, nothing else,
`run-dirs/review-gates/t017-ledger-wiring/red-d4215a62.log`) and measures every
gate after this one.

Commits, pushed to `origin`:

- `cb6a0b24` — the nine tests, `tests-ready`.
- `d4215a62` — this log and note §14 (docs only).
- `a779b62d` — the wiring: `JoinTally`, `Ledgers`/`Look`, `Looked`, the three
  printers, `Terms.w1`'s refusal, `record()`'s marking and `line()`'s print,
  `look()`'s split dispatch and its pass, `faultbook::v7`; `production-ready`.
- `1a8c99e1` — the verifier's round (§7): the verdict line prints, and N1-N7;
  still `production-ready`.
- the merge-head commit (§7.5) — one test pins the verdict line's text and the
  print's shape; `production-ready`, merge head.

---

## 1. What was read

- `docs/knowledge-base/t017-ledger-instrument.md`, all of it — §2 (the contract),
  §4 (the print tokens a gate may key on), §5 (V7's two halves), §11 (what the
  seams are and the three renames), §12 ("what the wiring order now is") and §13
  (`Terms::of`'s three findings).
- `docs/knowledge-base/logs/2026-12-04-t017-ledger.md` — the lane log, §8 (the
  merge round's S-A/S-B/S-C) and the gate's one compile error, whose rule this
  round inherits: **a fixture that fills some of an instrument struct's fields
  ends in `..Default::default()`**.
- `run-dirs/fleet/run102-instrument-design.md` §4.1-§4.6 (§4.1c the split, §4.3
  `mark_sent` and the at-send line, §4.5 the two joins and the print, §4.6 the
  no-lock proof), §5.1 (the anchor rule), §5.3 (the confirm look), §7 (V7) and
  §10 (the verdict).
- The tree at `750ff518`: `host/upcheck.rs` in full (`look()`, `record()`,
  `line()`, `at_rest`, the `instrument` module and its eleven tests),
  `faultbook.rs` (the V7 seams and `book_tests`), `shadow.rs`'s `card_take` /
  `card_dirty_now` / `card_sent_now` / `card_pending_now` / `pieces`/`piece`,
  `CARDED`/`carded_copies`, and `host.rs`'s two `upcheck::at_rest` call sites
  (`:6732`, `:6742`) and the `upcheck::record` one (`:5225`).

## 2. What this round decided about the shape of the wiring

The seams merged by the ledger lane are the *logic*: `standing`, `account`,
`Knowns`, `ledger`, `Terms::of`, `verdict`. What they are not is a **sequence**,
and the sequence is where every hazard in note §12 lives. Two facts force the
shape:

1. **The join cannot be a closure over "what stands there now" after the look.**
   A dense map of this look's answers for the words of the previous map is
   40 B a word, which is the S9 problem one look later (the previous map's 2 604
   pieces, 16 Ki words each). So the join has to be met **as the pass walks the
   pieces**, which is also what "the population and the ledger are the same
   enumeration" means. That is `JoinTally`: the decision list of `ledger()`,
   streamed, with `ledger()` itself re-expressed through it so the two cannot
   drift (pinned by `streamed_join_is_the_ledger_the_seams_pin`).
2. **The look's own terms must not be the caller's word.** `Now.sent` is the
   epoch's, read from the `Knowns` the marks were made in; `Before.sent`,
   `card_side`, `mapped` and `pending` are the piece's, filled from the `Looked`
   the look read, not from the `Sample` a caller handed in. Every field a caller
   could lie about is a gate in the caller — the S1/S-A failure class — so the
   wiring's ingress takes the reads and the piece's record and nothing else.

The new surface, all in `host::upcheck::instrument` (flat re-exported, per-item
`#[cfg_attr(not(test), allow(dead_code))]` as the contract's items are):

| item | what it is |
|---|---|
| `Looked` | one piece of the population: id, piece, `len`, `card_side`, `mapped`, `skipped`, piece-relative `dirty`/`sent`, `take` |
| `Ledgers` / `Look<'a>` | the state across looks (the previous map, the anchor's, the anchor's ids, the `Knowns`, the at-send totals) and the look being driven on it |
| `LookReport` / `Population` | what a look prints: the population line, the ledger lines in order, and one `(Join, Verdict)` per line |
| `population_line` | the closure line: `copies`, `compared/carded` (V2's numerator), `closure a+b+c+d = carded closes …` |
| `Dirty`, `mark_sent`, `Marked` | `record()`'s marking, from the whole dirty list, pruned to `CARDED` |
| `SendTally`, `send_line` | the at-send line: the whole/part split, the cap's drop, the full list's mark |
| `JoinTally` | the streamed join (§2 above) |
| `ANCHOR_JUMP` | the anchor rule's 90 copies (design §5.1) |
| `Terms.w1` | the ledger's own `w1`, so `verdict` can refuse a zero-word ledger |
| `faultbook::{v7, V7}` | V7's harness call over the preserved books |

### The order inside one look, and why

```
Ledgers::begin(frame, copies)   // is this the anchor? (first, and copies ≥ last + ANCHOR_JUMP)
  Look::late(id)                // a copy first printed after the anchor
  Look::piece(looked, words)    // the account, the map, the facts, and every older map's
                                //   words in this piece, met with this piece's own terms
Look::end(gates_ok) -> LookReport
  population line
  per join: Tally::finish -> Ledger::line, Terms::of(&ledger, gates_ok, &knowns), verdict
  knowns.clear_look()           // AFTER the joins read the epoch
  if the anchor: keep this map, record its ids, knowns.clear_anchor()
  prev = this map; the at-send totals reset
```

`clear_look` runs in `end`, never in `begin`: a clear ahead of the joins empties
the window they are about to read, files every repair as `vanished` and **passes**
on it (`a_look_fills_the_map_and_the_next_joins_it` fails on that mutation).
`clear_anchor` runs at the anchor's `end`, so a send before the anchor is not
evidence for the anchor join.

### `gates_ok`

The one argument of `Terms::of` that a look cannot know: V1-V7 pass is the arm's
result, not the instrument's. Production's intent, to be decided by the
orchestrator at wiring time: a `VICTORY_UPCOPY_GATES` flag the arm sets, default
**off** — so a run whose gates were never asserted prints INCONCLUSIVE on every
ledger rather than a PASS nobody earned. `faultbook::v7` is what the harness calls
to earn it. This round only drives the parameter both ways.

## 3. The tests, and the exact gate

One command per test, from `victory-7900xtx`, the orchestrator's:

```
CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib <filter> \
  --features diagnostics --target x86_64-pc-windows-msvc --profile diag --locked
```

| # | filter (full path) | line | what it pins |
|---|---|---|---|
| 1 | `host::upcheck::tests::population_line_accounts_for_every_byte_it_prints` | `upcheck.rs:3127` | one pass: `Account` (split, `part_pending`, `dispatch_skipped`, `no_card_side`, `hist`), `in_cell == map.len()`, the late sub-count, the closure line's tokens and V2's `compared/carded` |
| 2 | `host::upcheck::tests::send_line_splits_whole_from_part` | `:3197` | the at-send line's `whole`/`part`, the cap's dropped pieces and MB, the full list's `marked` pieces and words |
| 3 | `host::upcheck::tests::marks_are_made_from_the_whole_dirty_list_before_the_cap` | `:3227` | 2048 pieces marked where the cap looks at 1024; idempotent; pruned to `CARDED`; `lost` counted through `Ledgers::sent` |
| 4 | `host::upcheck::tests::streamed_join_is_the_ledger_the_seams_pin` | `:3262` | `JoinTally` word by word == `ledger()`; a word met twice → `closes no` |
| 5 | `host::upcheck::tests::a_look_fills_the_map_and_the_next_joins_it` | `:3302` | map at the look's end, join at the next; `gone_absent` still closes; `repaired` and its MB/ranges; a repair is a PASS |
| 6 | `host::upcheck::tests::anchor_join_is_kept_and_labelled` | `:3344` | the anchor rule; the kept map (two frames on two lines); `(anchor join)`; the late split emptying the FAIL set; the late cell refusing |
| 7 | `host::upcheck::tests::a_zero_word_ledger_does_not_pass` | `:3410` | `Terms{w1: 0}` INCONCLUSIVE at the seam and through a quiet run whose only other terms are clean |
| 8 | `host::upcheck::tests::lost_marks_are_never_reset` | `:3440` | the cumulative `Knowns.lost` is what refuses a PASS-clean join; never reset by a look |
| 9 | `faultbook::book_tests::v7_names_the_book_the_onset_lies_in` | `faultbook.rs:419` | `v7` composes `calibration_missing` → `derive_offset` → `onset_frame`; 7 books name 150; a gap and an outsider are not coverage |

None of the nine begins with `the_`, and none contains another gate row's path,
so the ledger lane's seven-row table (`the_` → 9 matched / 7 run / 2 ignored, the
four by name, shadow 1, `faultbook::the_` → 3) still means what it said.

### Predicted RED, per test

At this head the crate does not compile: the six seams and the three production
items do not exist. So every filter reads `0 tests` — a gate failure, never a pass
(design §9) — and the first error per test is:

| # | first error | at |
|---|---|---|
| 1 | `E0425`/`E0433`: `Ledgers` | `upcheck.rs:3128` (`Ledgers::new()`), then `Looked` `:3108`, `Look::piece` `:3134`, `Population` `:3155`, `population_line` `:3167`, `ANCHOR_JUMP` `:3132` |
| 2 | `E0425`: `SendTally` | `:3198`, then `send_line` `:3212` |
| 3 | `E0425`: `mark_sent` | `:3230`, then `Dirty` `:3114`, `Ledgers::with_cap` `:3250`, `Knowns::lost` read through `knowns()` `:3252` |
| 4 | `E0425`: `JoinTally` | `:3276` |
| 5 | `E0425`: `Ledgers` | `:3303`, then `.begin`/`.piece`/`.end` (inherent methods, `E0599`) `:3304`, `:3305`, `:3307` |
| 6 | `E0425`: `Ledgers` | `:3345`, then `ANCHOR_JUMP` `:3352`, `.late` `:3354` |
| 7 | `E0560`: no field `w1` on `Terms` | `upcheck.rs:2878` (the `terms()` helper of `the_verdict_is_fail_first`) and `:3412` (`Terms { gates_ok: true, ..Default::default() }` reads `none.w1`) |
| 8 | `E0599`: no method `with_cap` | `:3441` |
| 9 | `E0425`: `v7` | `faultbook.rs:421`, then `V7` `:421` |

Test 7's row is the one that is not a missing name: `Terms.w1` is the one contract
change this round makes (note §14), and the two `Terms` literals that spell their
fields — test 8's `terms()` helper and the `Default` case — are where it shows. The
other `Terms` literals are functional updates (`..terms(…)`, `..Default::default()`)
and need no edit, which is the rule the ledger lane's merge round left.

Because test 8's helper is in the same module, its `E0560` stops the whole
`host::upcheck::tests` module from building — the fifteen existing tests are RED at
this head too. That is expected: a `tests-ready` commit is measured by the
*names*, and the assertions are measured once the seams land.

## 4. The seams the production round fills

1. **`instrument` gains** `Looked`, `Population`, `LookReport`, `Ledgers`, `Look`,
   `JoinTally`, `Dirty`, `Marked`, `SendTally`, `ANCHOR_JUMP`, and the three
   printers; `Terms` gains `w1`.
2. **`ledger()` is re-expressed through `JoinTally`** (new → word per word →
   `finish`), so the streamed join and the tested one are one decision list.
3. **`verdict()`** refuses `t.w1 == 0` with the other instrument witnesses, before
   FAIL (a zero-word ledger has no FAIL to weigh).
4. **`look()`** builds a `Look`, feeds every piece (including wholly-dirty,
   excluded-whole, skipped and no-card-side ones), reads every word of a
   dispatched piece twice for the title guard, and calls `end`.
5. **`record()`** builds the `Dirty` list from the submission's whole dirty list
   and calls `Ledgers::sent` **before** the at-send cap and before its
   `if all.is_empty() { return None }`; `line()` prints through `send_line`.
6. **`at_rest`** owns the `Ledgers` (a static beside `STALE`/`NOTED`), and prints
   `LookReport.lines` in order.
7. **`faultbook`** gains `V7`/`v7`; the harness calls it over the preserved books
   and turns its `ok()` into the run's gate word. Estimator 2 stays unauthored.

Every one of these stays inside `if upcheck::on()`: no new `at_rest` entry point,
no change to the at-send path when upcheck is off (the `Ledgers::sent` call sits
under the existing `if upcheck::on()` at `host.rs:5224`), and a per-item
`cfg_attr(not(test), allow(dead_code))` on each new item.

### The mutation controls this round expects

| test | one line | expected kill |
|---|---|---|
| 1 | `in_cell += 1` without `map.add` | `report.map_words == p.in_cell` (`:3166`) |
| 5 | `clear_look()` moved into `begin` | the `repaired by …` assertion (`:3332`) |
| 6 | the anchor tally labelled `Join::Previous` | `(anchor join)` on `lines[2]` (`:3380`) and `verdict.late_split_ok` |
| 7 | `\|\| t.w1 == 0` dropped from `verdict` | `:3413` and `:3428` — the quiet join PASSes |
| 8 | `sent_ever_lost: knowns.lost` → `0` (or a fresh `Knowns` per look) | `:3462` — the lost-mark join PASSes |
| 9 | `v7` derives its own offset instead of `derive_offset`'s | `:429` — the equality with the seam's answer |

These are expectations, not measurements: this lane runs no cargo.

## 5. What this round did not do

- No production: the crate does not compile, by design.
- No estimator 2 (design §7's second derivation): the surviving one is
  `derive_offset`'s, and `v7` composes it rather than repeating it.
- Change 6's eight `watch.rs` collector counters stay out — they are the
  collector's denominator, not the ledger's.
- No GPU fixture and no process fixture: every new test is pure, as the ledger's
  tests are.

---

## 6. The production round

`production-ready`. What note §14 said would land, landed: the tests are the spec
and nothing in them moved except two fixtures' spans (§6.1).

### 6.1 One test correction, and why it is the fixture

`marks_are_made_from_the_whole_dirty_list_before_the_cap` and
`lost_marks_are_never_reset` wrote their 8 MiB sends at span `(0, 8 MiB)`, an
exact multiple of 64 KiB, and expected `lost == 129`. 8 MiB at offset 0 is
**128** pieces; the 129 belongs to the clipped span the ledger lane's test 3 uses
(`(0x8000, 0x8000 + 8 MiB)` — a copy that does not begin on a 64 KiB boundary
has a clipped first and last piece). The fixture was wrong, not the marking: it
now uses the same `0x8000` span, and 129 is what `Knowns::mark` counts there.
Stated because it is the one edit to a `tests-ready` head.

### 6.2 What changed in production, in note §12's order

1. **`look()`'s dispatch is the split** (§4.1c). Every piece of every carded copy
   is enumerated on the copy's own grid; its pending set (`dirty ∪ sent`) is cut
   out with `in_scope_runs`, and the compare dispatches **one run at a time**. A
   piece with more than `MAXSPLIT` pending runs is excluded whole
   (`part_pending`); a piece whose `card_sides()` is `None` at the dispatch is
   `dispatch_skipped`. That is the one behaviour change in the diagnostics path:
   a piece with one dirty byte is now compared in parts instead of dropped
   whole — the design's "the exclusion is exact within the piece", and what
   `Account::closes` is the witness for.
2. **The ledger's pass is the same walk.** The dispatched pieces' card bytes come
   back 64 MiB at a time (a window, not the population), and each piece is
   classified word by word with its CPU side and **two** reads of title memory
   (the `TITLE-MOVED` guard). `Look::piece` fills the account, `LookFacts`
   (`in_cell`, `in_cell_late`, `pending_words`) and the new map, and meets both
   older maps' words for that piece in the same call. `ledger()` is now
   `JoinTally::new` + `word` per word + `finish`, so the streamed join and the
   tested one are one implementation.
3. **`Look::end`** prints the population line, then the previous ledger, then the
   anchor's (`Join::Anchor`, the anchor's frame, the kept map), builds each
   `Terms::of(&ledger, gates_ok, &knowns)` and prints `/` refuses with `verdict`,
   and only then `clear_look()`; `clear_anchor()` at the anchor. It also sweeps
   the older maps for the words this look did not answer — a copy that left is
   `gone_absent`, a piece without a card side is `gone_absent` + `no_side`, a
   skipped dispatch is `unmapped` — so a shrinking population still closes.
4. **`record()`** marks the submission's whole dirty list before the cap and
   before its early return, pruned to `CARDED` (the live ids are read from
   `carded_copies()` once, outside the lock), counts the sends' bytes and ranges
   for the `repaired by …` clause, and hands the cap's cost to the line
   (`dropped`, `dropped_bytes`, `noted_bytes`, `marked`, `marked_words`).
   `line()` prints through `send_line`, and `read()` tags each answer `whole` or
   `part` from the marks (the words, not the pieces, as §4.3 words it).
5. **`faultbook::v7`** composes `calibration_missing` → `derive_offset` →
   `onset_frame` and answers `Covered { offset, spread, book }` / `Missing(slot)` /
   `NotCovered(onset)`; `ok()` is the harness's half of `gates_ok`.
6. **`gates_ok()`** is `VICTORY_UPCOPY_GATES=1` — the arm's word, read once,
   **default off**. Every ledger's **verdict line** prints beside it
   (`up-copy verdict: {verdict:?} ({join} join)`, with the `frame` field), so an
   unasserted run reads `Inconclusive` — it says so rather than saying nothing
   (S1, §7.1).
7. **`Terms.w1`** (note §14): `verdict` refuses `w1 == 0` after the other
   instrument witnesses and before FAIL.
8. `LookMap` gained `pieces()` and `piece_runs(id, piece)`; `Sample` is unchanged.

Everything stays inside `if upcheck::on()`: the two `at_rest` call sites and the
one `record` call site are the ones that were there, `Knowns::mark` only runs
when the check is on, and no `at_rest` entry was added. The ledger's state is one
static `Mutex<Option<Ledgers>>` made on first use; `lost` is never reset.

### 6.3 The gate's expected shape

**24 ordinary tests** in the lane: 19 in `host::upcheck::tests` (11 before + 8
new), 1 in `shadow::relay_tests`, 4 in `faultbook::book_tests` (3 before + `v7`).
Nine runs:

| filter | matched | run | ignored | shape |
|---|---|---|---|---|
| `host::upcheck::tests::the_` | 9 | 7 | 2 | 7 passed, 0 failed, 2 ignored — unchanged: no new test begins with `the_` |
| `host::upcheck::tests::sent_ever_sees_ranges_the_cap_dropped` | 1 | 1 | 0 | 1 passed |
| `host::upcheck::tests::a_page_never_taken_is_scored_not_skipped` | 1 | 1 | 0 | 1 passed |
| `host::upcheck::tests::anchor_only_is_vanished` | 1 | 1 | 0 | 1 passed |
| `host::upcheck::tests::appeared_cannot_be_bought_by_an_under_count` | 1 | 1 | 0 | 1 passed |
| `shadow::relay_tests::pending_is_dirty_union_sent` | 1 | 1 | 0 | 1 passed |
| `faultbook::book_tests::the_` | 3 | 3 | 0 | 3 passed |
| `host::upcheck::tests::` **the eight new, each by its full path** (§3's table) | 1 each | 1 each | 0 | 8 × 1 passed |
| `faultbook::book_tests::v7_names_the_book_the_onset_lies_in` | 1 | 1 | 0 | 1 passed |

Fifteen runs in all. `host::upcheck::tests::` is a prefix of every upcheck test,
so a filter that is not a full path matches more than one and is a gate failure
(note §11.7's rule) — the eight new filters are full paths for that reason.

### 6.4 The mutation controls, one behavioural pin each

One line each, killed by a named assertion; the orchestrator measures them.

| pin | one line | expected kill |
|---|---|---|
| population identity | `Look::piece`: count `in_cell += 1` without `self.map.add(...)` | `population_line_accounts_for_every_byte_it_prints` — `report.map_words == p.in_cell` |
| population closure | `account()`'s `compared` term: count a skipped piece's bytes as `compared` | same test, the skipped fixture's `!closes()` / `dispatch_skipped` |
| send split | `send_line`: `s.whole` ↔ `s.part` | `send_line_splits_whole_from_part` |
| mark before the cap | `record()`: move the `LEDGERS…sent(...)` block below `if all.is_empty() { return None }` | `marks_are_made_from_the_whole_dirty_list_before_the_cap`'s second `mark_sent` (and, at a run, the at-send line's `marked`) |
| mark's whole list | `mark_sent`: mark `send.ranges` after `b.min(MOST)` | same test — 2048 → 1024 pieces |
| streamed join | `JoinTally::word` counting one fate twice, or `finish` taking `w1` from the words met | `streamed_join_is_the_ledger_the_seams_pin` (`fates`/`line` equality; `!closes`) |
| map at the look's end | `Look::end`: `self.ledgers.prev` left as it was | `a_look_fills_the_map_and_the_next_joins_it` (no second line / the wrong `since frame`) |
| epoch cleared after the join | `Look::begin`: `knowns.clear_look()` | same test — `repaired` becomes `vanished` |
| anchor label | `Look::end`: build the anchor tally with `Join::Previous` | `anchor_join_is_kept_and_labelled` — `(anchor join)` on `lines[2]`, and `late_split_ok` |
| anchor kept | `Look::end`: drain the anchor with `prev` | same test, look 4's `8 words in a cell then` on the anchor line |
| zero-word refusal | `verdict`: drop `if t.w1 == 0` | `a_zero_word_ledger_does_not_pass` — the quiet join PASSes |
| lost never reset | `Look::end`: `self.ledgers.knowns = Knowns::new(cap)` | `lost_marks_are_never_reset` — the evicted-marks join PASSes |
| v7 containment | `v7`: `onset_frame` → the first book always | `v7_names_the_book_the_onset_lies_in` — book 5, and the `NotCovered` cases |
| v7 estimator | `v7`: derive `median(m)` instead of `derive_offset`'s `min(m) − frame` | same test — the equality with the seam's answer |

Two of these are the wiring's own hazards rather than the instrument's — the
epoch order and the kept anchor map — and they are the ones a run would pay for.

### 6.5 What was not measured

No `cargo` here. The two dependency-free halves were **type-checked** in a
scratch harness (the `instrument` module plus the nine tests, compiled as a test
binary; the faultbook `V7` half the same way) so that a borrow or arity error did
not reach the gate; the harness was **not run** — the numbers are the
orchestrator's to measure. `look()` and `record()` are the parts no scratch can
cover: their types come from `Host`, `Shadow` and `windows`, and they are checked
by the gate's compile and by the run.

---

## 7. The verifier's round: PASS WITH NOTES, and the one substantive

Verdict at `a779b62d`: **PASS WITH NOTES, merge**. Ordering, the single-walk
joins, `record()`'s placement, `gates_ok`'s fail-closed default, the zero-word
refusal and the `on()` containment were verified; the zero-word control killed its
test. Seven notes, one of them substantive, and all seven are closed here.

### 7.1 S1 — the verdict was computed and thrown away

`Look::end` built `verdicts.push((join, verdict(&Terms::of(…))))` and no run ever
printed it: `look()` printed `report.lines` only, and `Verdict` had no reader
outside the tests. So §14's and §6.2's claim that an unasserted run "prints
INCONCLUSIVE" was false — it printed nothing, and `VICTORY_UPCOPY_GATES` was
inert.

Closed by printing, not by plumbing: `verdict_line(join, verdict)` is the one
token, and `look()` prints it **beside** each ledger line, with the `frame` field
every other upcheck line carries:

```
up-copy population at rest, frame 7021: 102 copies (0 late); compared …  closes yes; …
up-copy ledger at rest, since frame 7005 (previous join): … fails … closes yes; …
up-copy verdict: Fail (previous join)                 ← frame = 7021
up-copy ledger at rest, since frame 6990 (anchor join): … closes yes; …
up-copy verdict: Inconclusive (anchor join)           ← frame = 7021
```

The line prints with **every** ledger; `gates_ok` decides what the verdict may
say, never whether it says anything. That is the point the note was making: an
unwired run must *say* `Inconclusive`, and only `VICTORY_UPCOPY_GATES=1` lets a
run say `Pass` or `Fail`. The token is `Pass`/`Fail`/`Inconclusive` (`{:?}`, the
verifier's example), and `{join} join` is `previous`/`anchor` — the same words the
ledger lines use, so a gate can pair each ledger with its verdict by eye or by
`since frame`.

### 7.2 The small ones

| # | what was wrong | what changed |
|---|---|---|
| **N1** | the no-reading arm set `mapped: l.mapped` over the `lost_unmapped()` template, so a word with no reading in a mapped, non-part piece fell through to `Vanished` (with `anchor_only` in lockstep) — the one place a word could be scored without being read | the arm splits: a piece excluded whole is `mapped: true, part_pending: true` (fate `left_part_pending`, the exclusion is its words' fate); any other word with no reading is `lost_unmapped()` — `mapped: false` → `Fate::Unmapped`, never `Vanished` |
| **N2** | `?` inside the `LEDGERS` block abandons the look without `end()`, so `clear_look` never runs | stated at the `?`s and here: it is coherent, not merely safe — `begin` changes nothing, the epoch is cleared only by a **completed** look, and the next join's interval is the previous completed look's frame, so the window still matches the interval it is read against. The aborted look prints nothing, having measured nothing |
| **N3** | `Marked.pieces` summed a cumulative `any.count()` once a send, so a copy listed twice in one dirty list over-counted the line | the marks are made first, then the pieces are counted once a **copy** (a `BTreeSet` of ids); display-only, and now exact |
| **N4** | `v7` with more than eight books returned `NotCovered(Uncovered)`, relabelling a calendar fault as an onset fault | `V7::Uncalibrated { books, trace }`: `derive_offset` refuses a superset (S6), and V7 now says so. Pinned in `v7_names_the_book_the_onset_lies_in` with a ninth book |
| **N5** | `V7`, `ok` and `v7` carried no per-item `cfg_attr` | each carries `#[cfg_attr(not(test), allow(dead_code))]`, as the rest of the instrument does |
| **N6** | the verdict print must carry the frame every other upcheck line carries | `tracing::info!(frame, …)`, as `line()` and `look()`'s summary do |
| **N7** | nothing said `LEDGERS` is held across the look's two submits and the copy-backs | said on the static: a `record()` on another thread (there is none — both are on the submission thread) would **stall** for the look, not deadlock; nothing takes this lock and then the submission lock |

### 7.3 The re-gate's expected shape

At `1a8c99e1` no test was added, so the counts were §6.3's, and the diagnostics
suite was the predicted **709 passed, 3 failed** — the two descriptor failures and
the pre-existing `host::stamps` failure (not this lane's, not touched). The gate
that followed found exactly that, and one thing more: `grep -c 'up-copy verdict'`
over the log was **0**, because the line is printed by `look()` and no test
reaches a `Host`. §7.5 closes that.

What is new to look for is a **line**, not a count, and it is checked in two
cases and one shape of output:

- **gates off** (default): every ledger is followed by
  `up-copy verdict: Inconclusive (<join> join)` with the frame field — the
  unasserted run says so.
- **gates on** (`VICTORY_UPCOPY_GATES=1`): the same lines read `Fail` where
  `persisted + moved` outside late copies is nonzero, and `Pass` only when the
  join has words and nothing refuses it. On a quiet run (`W1 == 0`) it still
  reads `Inconclusive` — the zero-word refusal, not a PASS.
- The population line still comes first and the ledger/verdict pairs are printed
  in join order (previous, then anchor).

The formatter and the gating were type-checked in the scratch harness with the
rest of `instrument`; neither harness was run.

### 7.4 What the mutation list still owes

§6.4's controls are unchanged, and the two that the S1 work makes measurable at a
run are the verdict's own: `gates_ok` hard-wired `true` must make an unasserted
run print `Pass`/`Fail` (killed by the no-gates run above), and `verdict_line`
printing only with `gates_ok` must leave the no-gates run silent (killed by the
same). Both are run-level; the unit controls stand.

### 7.5 The merge head: the verdict line is pinned

The gate at `1a8c99e1` passed on every count and failed on one absence: the
verdict line that S1 added is printed only by `look()`, so deleting
`verdict_line`, or returning an empty string from it, would have left every test
green. That is the same shape as the finding it fixed — a behaviour with no
witness.

Two halves, one test (`the_verdict_line_is_printed_beside_its_ledger`):

1. **The string, all six pairs.** `verdict_line` for `Previous`/`Anchor` ×
   `Pass`/`Fail`/`Inconclusive` asserts the exact text, join word and verdict
   word: `up-copy verdict: {Pass|Fail|Inconclusive} ({previous|anchor} join)`.
2. **The print's shape, through the seam.** `look()`'s printing was two loops
   over `report.lines` and `report.verdicts`; it is now one call to
   `printed(&report)` — the population line first, then each ledger's line with
   its verdict's **beside** it, one verdict a ledger. That is pure, and the test
   drives `Ledgers` for two looks (as every other wiring test does) and asserts:
   three lines for one ledger; `lines[1]` the `(previous join)` ledger;
   `lines[2] == "up-copy verdict: Inconclusive (previous join)"` with the gates
   **off**; the count of `up-copy verdict:` lines equal to `verdicts.len()`; and
   the same print with the gates **on** reading
   `up-copy verdict: Fail (previous join)` on a join whose four words persisted.

The assertion, verbatim:

```rust
assert_eq!(lines[2], "up-copy verdict: Inconclusive (previous join)", "the gates are off: it says so");
assert_eq!(
    lines.iter().filter(|line| line.starts_with("up-copy verdict:")).count(),
    gated_off.verdicts.len(),
    "one verdict a ledger"
);
...
assert_eq!(printed(&gated_on)[2], "up-copy verdict: Fail (previous join)");
```

**What is still not unit-pinned, and is recorded as such:** the *call site* — that
`look()` prints `printed(&report)` with the `frame` field — needs a `Host`, so it
is verified by the compile (the call exists and is the only consumer) and by the
first live run, where `grep -c 'up-copy verdict'` must be nonzero and one verdict
line must follow each ledger line. That is the one behaviour whose evidence is a
run, and the log says so rather than implying the unit tests cover it.

Shape at this head: **25 ordinary tests** (20 in `host::upcheck::tests`, 1
shadow, 4 faultbook), **sixteen runs** — §6.3's fifteen plus
`host::upcheck::tests::the_verdict_line_is_printed_beside_its_ledger`. The
diagnostics suite is **710 passed / 3 failed**: the previous 709 plus this one,
the three failures unchanged (two descriptors, `host::stamps`).
