# T017 ledger wiring — the population line, the marks, the joins and the verdict

Branch `leotux-t017-ledger-wiring`, worktree `worktrees/t017-ledger-wiring`, from
master `750ff518`. Wires the per-cell ledger that `leotux-t017-ledger` merged as
logic and tests only (`docs/knowledge-base/t017-ledger-instrument.md`), in that
note's §12 order, so a run can print a ledger and a verdict. The design is
`run-dirs/fleet/run102-instrument-design.md` (closed PASS).

Lane state: **`tests-ready`**. This round is the tests for steps 1-5 and the seams
for step 6, and nothing else. No `cargo`, no Wine, no game: the orchestrator
measures every gate. The crate does not compile at this head — every new name is
absent — which is the RED this round is for (the ledger lane's own shape at
`83c948b0`).

Commit: `cb6a0b24` (`tests-ready`).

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
