# T017 ledger cells — the per-cell attribution a run107 can read

Branch `leotux-t017-ledger-cells`, worktree `worktrees/t017-ledger-cells`, from
master `f58f2b65` as briefed. (Master has since advanced one **docs-only** commit,
`17134130`, which touches `docs/knowledge-base/TODO.md` — a file this lane is not
allowed to edit, so the branch is based on the briefed head and merges clean.)

Lane state: **`production-ready`**, corrected. The first round wrote **six
deterministic tests and nothing else**; the orchestrator measured the intentional
RED at `309e3a7d` (a build, not an assertion — `cannot find struct … Cells`,
`cannot find value TOP_SPANS`, with the `JoinTally::at` and moved-`tally` errors
behind them). The production round (§5) filled the block those tests name and
wired the two call sites. An independent verdict at `0a1bf304` returned **PASS
WITH NOTES** with two substantive findings — the FAIL matrix's send axis was the
older look's, and the origin wiring had no test that could fail — and §6 is the
correction: a seventh test, the send axis moved onto the join's own epoch, the
span address on the copy's real 64 KiB grid, and the cost figure corrected. No
`cargo`, no rustc, no test binary, no Wine, no game, no systemd unit in any round:
the orchestrator measures every gate.

A second independent verdict, at `eb462590`, returned **PASS WITH NOTES** with two
more substantive findings — the anchor→confirm epoch had no fixture, and §4/§6
claimed a call-site pin test 6 does not give — and a cosmetic gap in the
span-grid fixtures. §7 is that round: two tests, one corrected sentence, **no
production change**.

A third independent verdict, at `2811e348`, returned **PASS WITH NOTES** with one
substantive finding — the anchor epoch's **start** had no witness: a send made
*before* the anchor could leak into the anchor join with every ordinary test
green, because `Knowns::clear_anchor`'s one call in `Look::end` was unpinned —
and two cosmetic notes in this log. §8 is that round: one test, §8, the two
corrected sentences; **no production change**.

The gap this closes is run107 §4's row 3 (`run-dirs/fleet/run107-conditions-rationale.md`):
`host/upcheck.rs` computes §4.4's nine cells (`Before.cell` × `Before.sent`) for
every word of the older look's map and buckets each word into one of §4.5's ten
fates, but `Ledger::line()` prints **only the fate totals**. So a live run says
`fail-count 12,000,000` and cannot say which of the nine cells those words were
in, whether their pieces were ever sent, or which spans they belong to — which is
exactly what run107 needs to name a producer, and why rows 3-6 of the reading
table are unreadable at `f58f2b65`.

Commits, pushed to `origin`:

- `309e3a7d` — the six tests and this log, no production change; `tests-ready`.
- `b1f6f9ac` — docs: the log names its commit.
- `cc7be9b7` — the production round (§5): `Cells9`/`Cells`, `SpanTop`,
  `TOP_SPANS`, `spans_line`, `printed_cells`, the tally's two matrices and its
  `at()`, `finish(&self)`, `LookMap::cells`, `Look::origin`, the two call sites in
  `look()`, the two `LookReport` vectors; `production-ready`.
- `72e26387` — one attribute: `printed`'s `attribution` helper is dead in a
  production build and now carries the module's per-item `cfg_attr`, so the
  non-feature profile stays warning-clean (see §5, "the non-feature build").
- `0a1bf304` — docs: the attribute, and the log's reading of it.
- `eabb56e8` — tests: the seventh test (the send axis is the join's), the
  span-content assertions in test 6, the skewed-copy address in test 4, and the
  coinciding-totals case in test 5; `tests-ready` again, a build RED on `at`'s new
  arity and an assertion RED behind it (§3).
- `32b46714` — **production, this log, and one test fix**: `at()` grows the piece
  and the join's epoch, `word()` files the FAIL set by `(cell now, sent_join)`, the
  span address moves onto the copy's own grid, `pieces_of` counts on absolute
  addresses, the header names both epochs, and test 1's `rows` assertion is
  corrected (`4/4/0`, not `0/4/0` — the row sums are per cell and do not move with
  the axis). **Its subject line names only that test fix** and is too narrow for
  what it carries: the test fix was staged with the production round rather than
  ahead of it. The tree is what this log describes; re-splitting the commit would
  mean a force-push, which this lane will not do without the owner's word.
- `b803fff0` — tests: the anchor→confirm send epoch (the second verdict's F1) and
  the span grid's clip and crossing (F3). **Not a build RED**: no API was missing;
  the two fixtures assert behaviour the production round already has, so they are
  expected GREEN at that head, and their RED is the mutation table's (§3, rows
  16-20).
- `47399a45` — docs: §7, and the corrected call-site sentence (§4, §6 B).
- `016c0a78` — tests: the anchor epoch's **start** (the third verdict's
  finding). Not a build RED either: the fixture asserts behaviour `Look::end`
  already has, so it is expected GREEN at that head, and its RED is mutation row
  21. `tests-ready` again.
- the docs commit after it — this entry, §8, the two corrected sentences (§3),
  and the counts it moves (42 `#[test]`s, 31 ordinary).

---

## 1. What was read

- `AGENTS.md` — the hard rules (no game data, fix don't disable), the test
  boundary (agents stop at the tests; the orchestrator measures RED/GREEN) and
  the publication rule (every commit pushed).
- `docs/knowledge-base/parallel-development.md` — the lane, worktree, branch and
  `tests-ready` → `RED-proven` → `production-ready` states, and "agents do not
  edit the shared TODO index".
- `docs/knowledge-base/logs/2026-12-04-t017-ledger.md` — the ledger's design: the
  nine cells are §4.4's, the ten fates are §4.5's ordered decision list,
  `fail_count()` is `persisted + moved` with the late copies subtracted, and the
  rule the merge round left: *a fixture that fills some of an instrument struct's
  fields ends in `..Default::default()`* (the `E0063` that stopped a gate).
- `docs/knowledge-base/logs/2026-12-04-t017-ledger-wiring.md` — the wiring: one
  walk fills the map and meets both joins as it goes (`JoinTally`, so the join
  cannot become a 1.7 GB dense map one look later), `Look::end` prints the
  population line then each ledger with its verdict **beside** it through
  `printed(&report)`, `gates_ok` defaults off so an unasserted run says
  `Inconclusive`, and the S1 lesson: a behaviour with no witness (a computed
  verdict that nothing printed) is the finding.
- `run-dirs/fleet/run102-instrument-design.md` §4.4 (the ordered decision list,
  the nine scored cells `{CARD-ONLY, CPU-ONLY, NEITHER} × {sent-whole, sent-part,
  never-sent}`, `taken`/`declared` as attributes that never decide a cell, the
  `TITLE-MOVED` guard) and §10 (the acceptance: FAIL is `persisted + moved` on
  the anchor→confirm ledger, **excluding late copies**; `appeared` and
  `vanished` are printed beside it and can never veto; the producer table whose
  rows key on cells).
- `run-dirs/fleet/run107-conditions-rationale.md` §4 — the ten disagreements, of
  which #3 is this lane: "the nine cells … computed and never printed: the ledger
  line prints fates only", and the cost paragraph: the trace can name a
  provenance class and a change between looks, but "cannot score `sent-whole`
  against `sent-part`, and no row of the conditions file's table does".
- The tree at `f58f2b65`: `host/upcheck.rs` in full — `Cell`/`SentHow`/`Taken`
  (:965-1029), `standing` (:1087), `Before`/`Now` (:1524-1546), `Fate`/`fate`
  (:1552-1597), `Run`/`PieceCells`/`LookMap` (:1603-1735), `Ledger`/`line`
  (:1775-1873), `Terms`/`verdict` (:1942-2044), `Population`/`LookReport`/
  `population_line` (:2075-2138), `JoinTally` (:2146-2230), `LedgerS`/`Look`
  (:2335-2685), and `look()`'s planning and dispatch (:618-844).

## 2. What this lane adds, and what it deliberately does not

Two lines per ledger, printed **beside** it, behind the same diagnostics switch
everything in this instrument is behind (`VICTORY_UPCOPY_CHECK=1`, and the whole
path stays inside `if upcheck::on()`):

1. `up-copy cells at rest, since frame {f} ({join} join; cell at this look, send
   since frame {f}): …` — the 3×3 matrix `Cell × SentHow` for the **FAIL set**
   (the cell each failing word stands in **now**, the send of the **join's own
   interval**), the same 3×3 for **`appeared`** (the map's own axis), every
   bucket printed (zeros included), the row and column sums, and both totals
   tied to the ledger's own numbers with a printed `MISMATCH` and a **named
   refusal** when either does not close. The header names both epochs, because
   they are not the same look: the cell is this look's, the send is the
   interval's (§4.4's `sent` "for this join").
2. `up-copy spans at rest, since frame {f} ({join} join): …` — the top
   `TOP_SPANS` (= 8) contiguous spans of failing words, each with absolute
   address (on the title's own 64 KiB grid), length, word count, piece count,
   `Cell`, `SentHow` (the same axis as the cells line) and the copy's start,
   sorted by words descending and ties by address ascending, so two consecutive
   looks can be compared for identity.

**No behaviour, no fate, no gate, no decision.** `Terms::of`, `verdict`, `fate`,
`Ledger::line`, `fail_count`, `identity_ok`, `population_ok` and the population
line are untouched; the two lines are strings built at the end of a look from a
tally that already walked every word, and `printed_cells` prints them between a
ledger's line and its verdict. Test 6 asserts the old print path is recoverable
line for line from the new one.

### The design choices, stated once

**Which fates the FAIL matrix holds: `Persisted` + `Moved`, and no late word.**
That is `Ledger::fail_count()` — `(persisted − persisted_late) + (moved −
moved_late)` — which is §10 line 1's FAIL set and the number the ledger already
prints. Choosing it is what makes the closure check mean something: the matrix is
a **partition** of a printed number, so a bucket dropped, doubled, or swapped has
to show. Every other fate is excluded because it has no cell to be filed under:
`gone_absent`/`unmapped`/`left_never`/`left_part_pending`/`left_pending`/
`repaired`/`title_moved` are words that are not in a cell now, and `vanished` is a
word that left a cell with no explained exit. The late copies' kept words are
excluded because `fail_count` excludes them — a late copy has no anchor words and
§10 says its cells are never decisive — and they are **printed** as
`late excluded {n}`, so the split stays visible rather than silent.

**Which axes each matrix uses.** The FAIL matrix is bucketed by the cell each word
stands in **now** and the send of **the join's own epoch** — §4.4's `sent` "for
this join", which is the axis §10's producer table is read on (`CARD-ONLY/
sent-whole`, `CARD-ONLY/sent-part`, `CARD-ONLY/never-sent`), and the reason the
line's header names both epochs. It counts each word in `JoinTally::word` (one
bucket bump, on the two fates it already computes) and calls the address
arithmetic only for those words. `appeared` is bucketed by the map's own
`(Cell, SentHow)`, because a word that entered a cell between the looks has no
older attributes at all — the creation-path side. It is computed as `now −
kept_now` bucket by bucket: `now` is `LookMap::cells()`; `LookMap` stores `cell`
and `sent` per run, so the count is over runs, not words; `kept_now` is the
persisted + moved words bucketed by (cell now, look-epoch SentHow), which the
tally can do because `Look::piece` already computes the piece's `sent_how` and
hands it to the tally with the piece. Both sets are then subsets of the map's per
bucket, so the difference is exact — and `Cells9::minus` returns an
`under-counted` flag for the case where it is not (a word kept now that the map
does not hold is an instrument fault, not a zero).

Two send attributes reach the tally per piece, and they are not the same value
for the anchor ledger: `sent_how` is the **look** epoch (what the map's runs
carry, and what `kept_now` must use to stay a subset of `now`), while
`sent_join` is the join's — the look epoch for previous→current, the anchor epoch
for anchor→confirm (§4.5: a send made before the anchor is not evidence for that
join). The FAIL matrix and the span rows carry `sent_join`.

**N = 8, a named constant `TOP_SPANS`.** Small enough that one line reads, large
enough for the "same handful of spans" run102/run106/run108/run109 all measured
(the design's own anchor found 365 differing pieces; the tail's spans are a
handful of regions, run107 §5). The cap is on the **printed** rows; the collector
holds `[Option<SpanRow>; TOP_SPANS]` plus the one span still open, so selection is
a fixed-capacity array with no heap and no sort over the population.

**The closure rule.** The line ends `closes yes` only when *both* matrices close:
`fails.total() == ledger.fail_count()` and `appeared.total() == ledger.appeared`,
with no under-count. Otherwise it ends `closes MISMATCH; refuses: <names>`, where
the names are `fails`, `appeared under-count`, `appeared` in that order (the code
checks the under-count before the appeared total), and the matrix that failed
prints its total as `total MISMATCH (matrix {t}, fail-count {fc})` / `… (matrix
{t}, appeared {ap})` — never as an equation that reads like a closing one, even
when the two totals coincide (test 5 pins that case: three words in the map and
four kept leaves `appeared` at 0 on both sides). The refusal is a **property of
the line**, computed by `Cells::refusal()`, not by its caller: the S1 lesson
applied to this print, so a wiring that forgets to check cannot make a
non-closing matrix read like a number.

### The two formats, verbatim

```
up-copy cells at rest, since frame {since} ({join} join; cell at this look, send since frame {since}): fails CARD-ONLY {w}/{p}/{n}, CPU-ONLY {w}/{p}/{n}, NEITHER {w}/{p}/{n} of sent-whole/sent-part/never-sent, rows {C}/{C}/{N} (by cell), columns {w}/{p}/{n} (by send), total {t} = fail-count {fc}; appeared CARD-ONLY {w}/{p}/{n}, CPU-ONLY {w}/{p}/{n}, NEITHER {w}/{p}/{n} of sent-whole/sent-part/never-sent, rows {C}/{C}/{N} (by cell), columns {w}/{p}/{n} (by send), total {t} = appeared {ap}; late excluded {n}; closes yes
```

with the failing form

```
… total MISMATCH (matrix {t}, fail-count {fc}); … ; closes MISMATCH; refuses: fails
```

```
up-copy spans at rest, since frame {since} ({join} join): {shown} of {found} spans of failing words, largest first; 0x{at:x}+{bytes}B {words}w {pieces}pc {CELL}/{sent-whole|sent-part|never-sent} copy 0x{start:x}; …; {unplaced} failing words without an origin
```

Every bucket is printed whether or not it is zero, under the design's own names
(`Cell::name`, `SentHow::name`), and the send axis is named once per matrix
(`of sent-whole/sent-part/never-sent`) so a gate can grep a cell row and a send
name without counting columns.

### The cost, and the worst-case allocation

- **Per word of the older map that fails** (`Persisted`/`Moved`, not late): one
  bucket bump (two array indices and an add) and, for the span builder, two
  comparisons against the open span plus one add — then, on a span that continues,
  `pieces_of`'s two 64-bit divisions (one by the 64 KiB grid of the span's start,
  one of its end). No allocation, no read of title memory (the address is the
  piece's own first word — computed in `at` — plus `word·4`), no second walk.
- **Per kept word** (same words): one bump into `kept_now`. Non-failing words
  cost one extra `if` and nothing else.
- **Per piece per join**: one `at(origin, piece, sent_how, sent_join)` call, whose
  body is two field writes and one division (the piece's first word on the copy's
  grid: `(start / PIECE + piece) * PIECE`, clipped at the copy's start).
- **Per look**: `LookMap::cells()` walks the map's **runs** (a few hundred to a
  few thousand), not its words. One `BTreeMap<u64, u64>` of copy starts per look
  (≤ the carded copies, ~100-1,000 — and `Look::origin` is called once per piece,
  idempotent).
- **Worst-case allocation in the print path**: `SpanTop::rows()` allocates one
  `Vec` of at most `TOP_SPANS + 1` = 9 `SpanRow`s (~50 B each, ~450 B) and sorts
  those nine at print time; the collector itself is two fixed arrays. The two
  strings are ~380 B and ≤ ~600 B. **Nothing per word, nothing per copy, nothing
  that scales with the population.**
- **Wall-clock**: on run108's last look (27.1 M words failing of ~30 M) the whole
  addition is a bucket bump, a span comparison and — on a continuing span — two
  divisions a word: ~1-2 × 10⁸ cycles, a few hundred milliseconds at worst, against
  a look the last three arms measured at 11.3-13.3 s (run107 §5) — well under 2 %.
  Arithmetic, not a measurement: §6 says where it reads. (The first round claimed
  "~6 instructions a word, under 0.5 %" and missed `pieces_of`'s divisions; this is
  the corrected figure.)

## 3. The tests, and the exact gate

One command per test, from `victory-7900xtx`, the orchestrator's:

```
CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib <filter> \
  --features diagnostics --target x86_64-pc-windows-msvc --profile diag --locked
```

| # | filter (full path) | line | what it pins |
|---|---|---|---|
| 1 | `host::upcheck::tests::cells_matrix_closes_to_the_ledgers_own_sets` | `upcheck.rs:5046` | (a) the arithmetic: nine buckets per side, rows/columns/totals, `total 8 = fail-count 8` and `total 2 = appeared 2` on a fixture with three cells, three send attributes, a vanished word and two that appear; `Cells9`'s sums by hand. The FAIL side is the cell **now** with **this interval's** send (`CARD-ONLY 0/4/0, CPU-ONLY 0/0/4`), not the attributes the older look recorded (`CARD-ONLY 4/0/0, CPU-ONLY 0/4/0`) |
| 2 | `host::upcheck::tests::a_failing_word_lands_in_exactly_its_nine_bucket` | `:5114` | (b) one word a bucket: nine words in nine buckets, each `at` exactly 1, rows and columns 3; a `Moved` word filed under the cell it stands in **now** (and not the one it came from); a late word out of the FAIL set and printed `late excluded 1` |
| 3 | `host::upcheck::tests::nine_buckets_print_even_when_empty` | `:5167` | (c) all nine print with zeros, the design's `CARD-ONLY`/`CPU-ONLY`/`NEITHER` and `sent-whole`/`sent-part`/`never-sent`, both matrices' rows/columns/totals, `closes yes` on zero, and the header naming both epochs |
| 4 | `host::upcheck::tests::span_line_is_sorted_capped_and_broken_by_a_gap` | `:5207` | (d) `TOP_SPANS == 8`; ten spans print the top eight, longest first, ties by address ascending; the addresses and the exact span token; a gap starts a second span; **a copy that does not begin on a 64 KiB boundary is addressed on the title's grid (`0x100010000`, not `start + PIECE`)**; an unplaced word is counted, not addressed |
| 5 | `host::upcheck::tests::a_cells_line_that_does_not_close_prints_mismatch_and_refuses` | `:5279` | (e) three named refusals (`fails`, `appeared`, `appeared under-count`), `MISMATCH`, no total that reads like a closing one **even when the two totals coincide**, and never `closes yes` |
| 6 | `host::upcheck::tests::cells_lines_sit_beside_their_ledgers_and_change_no_fate` | `:5338` | (f) the print's shape: population, ledger, cells, spans, verdict per ledger; `printed` recovered from `printed_cells` line for line; the ledger's line, fates and verdict unchanged; two joins → two of each; **the spans line's content — one span, the declared address, no word unplaced — which is what a dropped `Look::origin` registration, or a dropped read of it in `Look::piece`, breaks; the production call sites are run-only (§4)** |
| 7 | `host::upcheck::tests::fails_send_axis_is_the_joins_interval` | `:5408` | (g) the epoch: a word sent part-way in the interval that just closed reads `sent-part` (not the older look's `never-sent`), and the reverse reads `never-sent` (not `sent-whole`); both totals still `= fail-count 4` and close. **Previous→current only**: here `sent_join` *is* `sent_how` (`:3110`), so it pins "not the older look's", not the anchor epoch — test 8 does |
| 8 | `host::upcheck::tests::anchor_join_send_axis_is_the_anchor_epoch` | `:5452` | (h) the anchor epoch: a send after the anchor and before the first accept look is `sent-part` in the **anchor** FAIL matrix at the second accept look, while the previous join beside it reads `never-sent` — `0/4/0` and `0/0/4` on the same four words, both `closes yes`, headers `send since frame 200` / `300` |
| 9 | `host::upcheck::tests::span_grid_clips_the_first_piece_and_counts_a_crossing` | `:5509` | (i) the grid's two edges: piece 0 of a copy at `0x1_0000_1234` addresses at the copy (`+16B 4w 1pc … copy 0x100001234`), and the last word of piece 0 plus the first of piece 1 are one span at `0x10000fffc+8B 2w 2pc`, not one piece |
| 10 | `host::upcheck::tests::anchor_join_send_axis_starts_at_the_anchor` | `:5557` | (j) the epoch's **start**: a whole-piece send made *before* the anchor burst reads `never-sent` in the anchor FAIL matrix at the first look past it — `fails CARD-ONLY 0/0/4` on both lines, `closes yes` on both, the anchor line never `4/0/0`. It is the one assertion that dies when `Knowns::clear_anchor`'s call in `Look::end` (`:3236`) is deleted: the pre-anchor send would print as `sent-whole` there and **both totals would still close**, so no closure check and no other test notices |

None of the ten begins with `the_`, and none contains another gate row's full
path, so the ledger lane's nine-row table (`the_` → 9 matched / 7 run /
2 ignored, four by name, shadow 1, `faultbook::the_` → 3) and the wiring lane's
sixteen runs still mean what they said. All ten are pure: no device, no card, no
process — they drive `Ledgers`/`Look`/`JoinTally` exactly as the wiring tests do.

### Predicted RED — the first round (309e3a7d), as measured

At that head the crate **did not compile**, so every filter read `0 tests` — a
gate failure, never a pass (design §9). Kept here because it is how a
`tests-ready` commit is measured. The errors, in source order:

| where | first error |
|---|---|
| the shared helper `counted` (`:4457`) | `E0599`: no method named `at` found for struct `JoinTally` — `:4460`; then `E0382`: borrow of moved value `tally` at `:4464`, because `finish` still takes `self` (the production round changes it to `&self`, which is the one signature change the six tests require) |
| 1 | `E0599`: no method named `origin` found for struct `Look` — `:4480`; then `E0609`: no field `cells` on `LookReport` — `:4487`, `:4504`, and `E0433`: `Cells9` — `:4523` |
| 2 | `E0599`: no method named `fails` — `:4553`; then `E0599` `kept_now` — `:4575`, `E0433` `Cells` — `:4576` |
| 3 | `E0433`: failed to resolve `Cells9` — `:4590`; then `E0433` `Cells` — `:4591`, `E0425` `rows`/`columns` are values, the line's assertions are unreached |
| 4 | `E0425`: cannot find value `TOP_SPANS` — `:4626`; then `E0599` `found` / `rows` / `unplaced` on `SpanTop`, `E0425` `SpanTop` — `:4659` |
| 5 | `E0433`: failed to resolve `Cells9` — `:4691`; then `E0433` `Cells` — `:4697` |
| 6 | `E0599`: no method named `origin` — `:4735`; then `E0425` `printed_cells` — `:4738` |

Because all six lived in `mod tests` with every existing upcheck test, that
failure stopped the whole module from building: the **twenty-one existing ordinary
tests of `host::upcheck::tests` were RED at that head too** (`0 tests`; the module
then held **38** `#[test]`s — 27 ordinary, the 21 that were there before plus the
six — and 11 `#[ignore]`d process fixtures).

### Predicted RED — the correction round (eabb56e8)

The correction round's tests commit is a **build RED** for one reason only, and
then an **assertion RED** behind it, which is the one that means something:

| where | first error |
|---|---|
| the shared helper `counted` (`:5032`) | `E0061`: `JoinTally::at` now takes four arguments (copy, piece, this look's send, the join's send); the old two-argument form is gone on purpose, so a caller cannot forget the piece and silently address `start + piece·PIECE` |
| 7 (`:5408`) | nothing at the build — it drives `Ledgers`/`Look`/`end()`, which exist at that head. Its assertions are the RED that matters: with the FAIL set bucketed by `before.cell, before.sent` (commit `0a1bf304`'s behaviour) fixture A prints `fails CARD-ONLY 0/0/4` where `0/4/0` is required, and fixture B prints `4/0/0` where `0/0/4` is required |
| 6 (`:5338`) | assertion RED on the spans content: with the origin registration dropped the line reads `0 of 0 spans … 4 failing words without an origin`, and `1 of 1 spans` / `0 failing words without an origin` fails (what this pins is the consumption path, not the production call sites — §4, §7 H) |
| 4 (`:5207`) | assertion RED on the skewed copy: with `start + piece·PIECE` the piece addresses to `0x100011234` (`0x100001234 + 0x10000`) and the token `0x100010000+32B 8w 1pc … copy 0x100001234` does not match |
| 5 (`:5279`) | assertion RED only if the under-count stopped gating the appeared total (it already does — see §6) |

At that head the module held **39 `#[test]`s**, 11 of them `#[ignore]`d: 28
ordinary, the 21 that were there before plus seven. It holds **42** now — 31
ordinary — §5 and §8 are the figures.

### The mutation controls the production round must survive

Each one line; the assertion that kills it is named.

| # | mutation | killed at |
|---|---|---|
| 1 | swap two bucket indices in the FAIL bump | test 2 — the two `at` assertions that name those cells and sends |
| 2 | count late words into the FAIL bump | test 2's late case: `total 0 = fail-count 0` becomes 1 |
| 3 | bucket the FAIL matrix by the **older** look's cell | test 1's `CPU-ONLY 0/0/4` and test 2's `Moved` case (both file under the cell the word stands in now) |
| 4 | take the send axis from the older map (`before.sent`) | test 7 — both fixtures, `sent-part` ↔ `never-sent` |
| 5 | address a span at `start + piece·PIECE + word·4` instead of the piece's own first word | test 4's skewed copy (`0x100010000`, copy `0x100001234`) |
| 6 | drop `Look::origin`'s insert, or `Look::piece`'s read of it | test 6's spans content (`0 unplaced`, `1 of 1 spans`); the two production call sites are run-only (§4) |
| 7 | `appeared` from `now − kept` over *all* in-cell words instead of the persisted+moved subset | test 1's `appeared CARD-ONLY 0/0/2` (copy 7's re-sent words would surface) |
| 8 | refuse only on `fails` | test 5's `appeared` and `appeared under-count` cases |
| 9 | print `closes yes` when only one side closes | test 5's `!line.contains("closes yes")` |
| 10 | print `total {t} = appeared {a}` while refusing an under-count | test 5's coinciding-totals case (`total MISMATCH (matrix 0, appeared 0)`) |
| 11 | drop the `start` from the span address (copy-relative offsets) | test 4's `0x100000000+40B 10w 1pc … copy 0x100000000` |
| 12 | merge spans without the address-contiguity test | test 4's gap case (two spans of two, not one of four) |
| 13 | sort the spans ascending, or by address only | test 4's `[10, 10, 9, 8, …]` and the `at(0) < at(1) < …` order |
| 14 | cap at `TOP_SPANS + 1`, or print all | test 4's `rows.len() == TOP_SPANS` and `!line.contains(0x100080000+)` |
| 15 | put the cells line **into** `printed`, or after the verdict | test 6's indices and `plain == printed(&r2)` |
| 16 | take the anchor join's send from the look epoch (`Join::Anchor => sent_how`) | test 8 — at the second accept look the anchor line's `0/4/0` becomes `0/0/4` |
| 17 | swap `at`'s last two arguments, or the two send buckets in `word` | test 8 — the anchor line reads `0/0/4` **and** stops closing (`kept_now` on the anchor epoch is an `appeared under-count` against a never-sent map); the previous line is unaffected at that look, both its epochs being `never-sent` |
| 18 | file `fails` by `kept_now`'s epoch (`self.sent`) | test 8 — the anchor line `0/4/0` becomes `0/0/4` |
| 19 | drop the `max(start)` clip in `at` | test 9 — piece 0 at `0x1_0000_1234` addresses to `0x1_0000_0000`, and the crossing splits into two one-word spans |
| 20 | count a span's pieces from the copy's start, not the absolute addresses | test 9 — `2pc` becomes `1pc` and the token does not match |
| 21 | drop `Knowns::clear_anchor`'s call in `Look::end` (`:3236`), so a send made **before** the anchor stays in the anchor epoch | test 10 — the anchor line's `fails CARD-ONLY 0/0/4` becomes `4/0/0` (the pre-anchor send, read as evidence), and both totals still close, so only the token assertion dies |

## 4. What could not be pinned without production

- **The call sites — both run-only.** `look()` calls `Look::origin(shadow.id(),
  span.0)` for every copy — the counted loop (`upcheck.rs:774`, where `start` is
  already in hand) **and** the second loop over the pieces the compare did not
  dispatch (`:823`) — and prints `printed_cells(&report)` where `printed(&report)`
  was (`:848`). **Neither `origin` call is pinned by a test, and this log no longer
  says one is.** Test 6 builds a `Look` itself and calls `Look::origin` before
  `piece()` (`:5344`), so its content assertions pin the **consumption** path —
  `origins` → `Look::piece`'s read (`:3093`) → the piece's first word →
  `found()`/`unplaced()` — not the production tap: delete either call at `:774`/
  `:823` and all 31 ordinary tests stay green. The live checklist is the guard on
  the tap: after a look with any failing word, every spans line must read
  `0 failing words without an origin` (§5), which a missing call turns into
  `N failing words without an origin`. The second loop's call is weaker still: a
  piece that was not dispatched is `gone_absent` or `unmapped`, never `persisted`
  or `moved`, so its words never reach the span builder; the call is there so the
  `origins` map is complete whatever a future path does with it.
- **The absolute address against the real grid** — *closed in the correction
  round.* The address is the piece's own first word on the title's 64 KiB grid
  (`piece_at`: piece 0 clipped at the copy's start, piece `p` at `(start / PIECE +
  p) · PIECE`), not `start + piece·PIECE`, which is only the same for a copy that
  begins on a 64 KiB boundary. Test 4 now drives a copy at `0x1_0000_1234` and
  asserts the piece-1 address `0x1_0001_0000` and the token
  `0x100010000+32B 8w 1pc … copy 0x100001234`. The old expression was wrong for
  any unaligned copy and produced a spurious span break at the first piece
  boundary; every carded copy that spans more than one piece is aligned *today*
  (windows on a ≥ 64 KiB grid, tails on `TAIL_STEP` = 256 KiB, `by_address` arenas
  from `VirtualAlloc2` at 64 KiB granularity; the only unaligned carded copies are
  single 4 KiB pages, which have exactly one piece), so no live trace printed a
  wrong number — but the invariant was nobody's and the arithmetic is now right
  without it.
- **The wall-clock cost.** The corrected estimate (under 2 % of a look, §2) is
  arithmetic, not a measurement; the orchestrator's first successful run is where
  it is read (the `look at rest is done` line's `ms`).
- **That a live run's real trace is still readable.** The line lengths are
  bounded by design (~380 B and ~600 B), but "readable" is a judgement on an
  actual trace; run107's reading will be the first. It also cannot be shown
  from a unit that the cells line's numbers *read* as a cell distribution a human
  can act on — only that they are the ledger's.

## 5. The production round

`production-ready`. What the plan named, landed, and the six tests did not move:
the block they name is byte-identical to the `tests-ready` head, checked by
`git show 309e3a7d:…/upcheck.rs` against the working copy. **Two names, as the
tests require, and neither renamed:** `Cells9` is the nine buckets (the matrix,
`Copy`, nine `u64`s) and `Cells<'a>` is one ledger's print of it (`ledger`,
`fails`, `now`, `kept_now`, `late_excluded`, with `appeared`/`refusal`/`line`).
Both names appear in the tests — the matrix as `Cells9`, the print as `Cells` —
and renaming either would break the contract.

### What landed, and where

| item | line | what it is |
|---|---|---|
| `Cells9` | `upcheck.rs:2393` | the nine, `add`/`at`/`total`/`row`/`column`/`minus` (`(difference, under-counted)`) |
| `TOP_SPANS` | `:2461` | 8, the named cap |
| `SpanTop` / `SpanRow` | `:2496` / `:2469` | the fixed-capacity top plus the one open span; `word`/`unplace`/`rows`/`found`/`unplaced` |
| `Cells<'a>` | `:2633` | `appeared()` = `now − kept_now` bucket by bucket, `refusals()`/`refusal()` (named), `line()` |
| `spans_line` | `:2720` | the bounded span line |
| `JoinTally::at` | `:2264` | `(Option<u64> copy, u32 piece, SentHow this look, SentHow this join)` per piece: the piece's own first word (on the copy's grid, one division a piece), the copy's start, the map's send axis and the join's epoch |
| `JoinTally` fields | `:2214`-`:2226` | `fails`, `kept_now`, `spans`, `origin`, `sent`, `sent_join` — print-only, read by nothing else |
| `JoinTally::word` | `:2293`-`:2320` | one `fails` bump, one `kept_now` bump and a span word for a failing word; the fate is computed first and untouched |
| `JoinTally::finish(&self)` | `:2353` | borrows instead of consuming, so the attribution stays readable; **no consuming wrapper** — no caller wanted one, and the fate table is the same one line of code |
| `LookMap::cells` | `:1746` | the map's words by `(cell, send)`, over runs |
| `Look::origin` | `:3043` | a copy's start, declared once a copy |
| `Look::piece` | `:3053`, `:3080`, `:3104`-`:3118` | `sent_how` hoisted (one read, map and print agree), `origin` looked up once, the join's own epoch read per join, `tally.at(...)` per piece per join |
| `Look::end` | `:3155`-`:3201` | `now_cells` once a look, one `Cells` and one `spans_line` per ledger, both pushed into `LookReport::{cells, spans}` |
| `LookReport` | `:2148`-`:2159` | `cells`, `spans`: `Vec<String>`, one a ledger, join order |
| `printed_cells` / `printed` | `:1955` / `:1938` | one ordering: population, then (ledger, cells, spans, verdict) a ledger. `printed` is `printed_cells` minus the two attribution prefixes, so the two cannot drift and the S1 test's output is unchanged |
| `look()` | `:774`, `:823`, `:848` | `look.origin(...)` in **both** loops (the counted pieces and the ones the compare did not dispatch), and `printed_cells(&report)` where `printed(&report)` was |

Nothing else changed: `fate`, `Ledger`, `Terms`, `verdict`, `fail_count`,
`identity_ok`, `population_ok`, `population_line` and `Ledger::line` are
untouched, and the attribute enum and the fate table are the ones that were there.

### The cost argument

The per-word, per-piece and per-look accounting is §2's ("The cost, and the worst
case allocation") — one copy, so the two cannot drift; the correction round
replaced the first round's "~6 instructions a word, under 0.5 %" with the
division-aware figure there.

### The gate this round expects

The ten new filters from §3 — their lines are `upcheck.rs:5046`, `:5114`,
`:5167`, `:5207`, `:5279`, `:5338`, `:5408`, `:5452`, `:5509` and (the tenth,
§8's, added after this round) `:5557` — plus the **twenty-one pre-existing
ordinary tests of `host::upcheck::tests`, unchanged and expected green**: the
ledger lane's eleven, the wiring lane's nine, and
`notes_are_cut_to_whole_words`. The 11 `#[ignore]`d process fixtures are not run.
That is **31 ordinary tests and 11 ignored = 42**: 27 and 11 at the first round,
28 and 11 at the correction round, 30 and 11 at `2811e348`.

The S1 test is the one that proves the print did not change shape: it asserts
`printed` is three lines and `lines[2]` is the verdict, and `printed` gets there
by filtering `printed_cells`.

Two signature changes, both named by the tests: `JoinTally::finish(self)` →
`finish(&self)` (both callers pass a value and need no edit), and
`JoinTally::at(Option<u64>, SentHow)` → `at(Option<u64>, u32, SentHow, SentHow)`
(one caller, `Look::piece`, and the four-argument form is what keeps a caller from
forgetting the piece and addressing the wrong 64 KiB line).

### Where the printed format could differ from the tests

**Nowhere, and that is read back, not claimed.** Both formats were written from
the tests' strings and each assertion was checked against the format string:
`cells_clause` emits `fails CARD-ONLY {w}/{p}/{n}, CPU-ONLY …, NEITHER … of
sent-whole/sent-part/never-sent, rows … (by cell), columns … (by send)`;
`line()` appends `total {t} = fail-count {fc}` or `total MISMATCH (matrix {t},
fail-count {fc})`, the same for `appeared`, then `; late excluded {n}; ` and
`closes yes` or `closes MISMATCH; refuses: {names}`. Test 3's
`matches("rows 0/0/0").count() == 2`, test 5's `total MISMATCH (matrix 2,
fail-count 3)` and `refuses: appeared under-count`, test 4's
`0x100000000+40B 10w 1pc CARD-ONLY/never-sent copy 0x100000000` and the skewed
copy's `0x100010000+32B 8w 1pc CARD-ONLY/never-sent copy 0x100001234`, and the
header `(previous join; cell at this look, send since frame 100):` are the
strings the code produces. What a unit cannot say is whether a **real** ledger's
numbers make those tokens read well — that is run107's reading, not a test's.

### The non-feature build

`host.rs:4564` declares `pub(crate) mod upcheck;` **without** a feature gate, so
this module compiles in the plain profile as well as `--features diagnostics` and
must be warning-clean there. Everything this round added is reached from
production (`look()` → `printed_cells` → the cells and spans lines; `record()` and
`at_rest` unchanged), with three exceptions, each carrying the module's per-item
`#[cfg_attr(not(test), allow(dead_code))]`: `Cells::refusal` (the `line` reads
`refusals()`, the tests read the first), and `printed` plus its `attribution`
helper (`look()` prints `printed_cells`; `printed` survives for the S1 test and
for any reader that wants the ledger/verdict half). A new warning is a gate item,
so this is stated rather than left to the build.

### What only a live run can show

- That `look()` prints one cells line and one spans line **per ledger**, in §5's
  order, with the look's `frame` field: after a look, `grep -c 'up-copy cells'`
  must equal `grep -c 'up-copy ledger'` must equal `grep -c 'up-copy spans'`, and
  no line may read `refuses:`.
- That every spans line has content — `{shown} of {found}` with `shown > 0` and
  **`0 failing words without an origin`** whenever the look has any failing word.
  This is the check the first round's prescription lacked: the count greps above
  pass on a line that reads `0 of 0 spans … N failing words without an origin`, so
  an unwired origin would have slipped through the run gate (test 6 catches a
  dropped registration or read, not a dropped `look()` call — §4 — so the run must
  still confirm it on a real population).
- That every cells line on a real run reads `closes yes`, with the header's two
  epochs matching the ledger's own `since frame`: the FAIL matrix is `fail_count`
  by construction and `kept_now ⊆ now` is a set relation of the same walk, so a
  `MISMATCH` in a trace is an instrument fault and the line names which matrix.
- That the cells line's cell distribution is the one the ledger's `moved cell`
  count allows: a look with `moved` large moves words between rows, and the rows
  must still sum to `fail-count` — a unit checks the sum, not that the rows moved
  the way a real population does.
- The look's `ms`, against §2's arithmetic (the corrected figure, not the first
  round's).

## 6. The correction round — the independent verdict's two substantive findings

A fresh-context verdict at `0a1bf304` returned **PASS WITH NOTES** and raised two
substantive findings. Both are fixed in the branch, tests first (`eabb56e8`) and
then production (the commit that carries this log), and both fixes are pinned by an
assertion rather than by prose.

### A — the FAIL matrix's send axis was the older look's, not the join's

The cells line printed `fails` bucketed by `(before.cell, before.sent)`, i.e. the
cell and the send the **older** look's map recorded. `Knowns::sent` is cleared at
every look, so that attribute was the interval *ending* at the older look, while
the ledger beside it scores the interval that just closed. §4.4 defines `sent` for
the join being scored, and §10's producer table separates `CARD-ONLY/sent-part`
(dig-H2: a send that did not cover the whole piece) from `CARD-ONLY/never-sent`
("no send to refuse" — explicitly not H1/H2). A word a send covered in the
interval that closed, and that still stands in a cell, was therefore printed as
whatever it had been *before* that send: the two rows could swap, and those two
rows are different producers. The first round had pinned the wrong reading in a
test comment ("the fails matrix is the older look's cell, not today's") — a
deliberate choice, but the wrong one for the table the line exists to serve.

**What it took, and why the source was the right place.** `Now` carried only a
`sent` bit, but the piece's own `SentHow` was already in hand in `Look::piece`
(`knowns.sent` for the look epoch, `knowns.anchor` for the anchor epoch), so no
new data had to be plumbed: `JoinTally::at` now takes the piece index, this look's
send attribute (**the map's axis**, which `kept_now` must keep using or the
`appeared` subtraction would stop being a subset of `now`) and **the join's own
epoch**, which the FAIL matrix and the span rows carry. The bucketing itself is
`(cell now, sent_join)`. Nothing else moved: `fate`, `Ledger`, `Terms`, `verdict`,
`fail_count` and the closure arithmetic are the code that was there, and
`fails.total() == fail_count()` still holds because the *total* never depended on
which bucket a word lands in.

The line now also says which epoch is which — the header reads
`(previous join; cell at this look, send since frame {f})` — so a reader cannot
take the send columns for the interval the cell belongs to, or the reverse.

The fallback the brief allowed (label the axis and print `kept_now` instead) was
**not** taken: the data was there, and a label alone would leave the matrix
answering a different question from §10's row. `kept_now` is still computed and
still `appeared`'s subtrahend; it is not printed as a third matrix because that
would put two nine-cell clauses of the same numbers on one line.

### B — the origin wiring had no test that could fail

Test 6 asserted only the spans line's **prefix**, and test 4 drives `tally.at`
directly, so neither exercised `Look::origin`'s registry. Removing either
`look.origin(...)` call left a line that still closed, still counted, and read
`0 of 0 spans … 4 failing words without an origin` — and the live check this log
prescribed (`grep -c 'up-copy spans'` equal to the ledgers', no `refuses:`,
`closes yes`) passes on exactly that line. Test 6 now asserts the content: one
span, the declared address `0x100000000+16B 4w 1pc CARD-ONLY/never-sent copy
0x100000000`, and `0 failing words without an origin`. **That pins the
consumption path, not the call site**: test 6 registers the origin itself
(`:5344`), so deleting either production call (`:774`, `:823`) leaves every
ordinary test green. Both are run-only — §4 says so — and the run check's two
tokens (§5, "What only a live run can show") are the only guard on the tap. The
second loop's call is weaker still for the reason §4 gives.

### C–F — the cosmetic findings, folded

- **C, the span address.** `start + piece·PIECE + word·4` is only right for a copy
  that begins on a 64 KiB boundary. The address is now the piece's own first word
  on the title's grid (`(start / PIECE + piece) · PIECE`, clipped at `start` for
  piece 0), computed once a piece in `at`, and `pieces_of` counts on the absolute
  addresses rather than the copy's start. No live trace was wrong (the alignment
  every carded multi-piece copy has today is recorded in §4), but the expression
  was, and test 4 now drives a copy at `0x1_0000_1234` (test 9 adds its piece 0
  and a span crossing the line — §7 I).
- **D, the cost.** `pieces_of` does two 64-bit divisions on every continuing
  failing word — the first round's "two comparisons plus one add / ~6
  instructions / under 0.5 %" was wrong. §2 now states the divisions and a
  corrected bound (under 2 %), still unmeasured.
- **E, the coinciding totals.** *Not a defect:* `appeared_closes` already requires
  `!under`, so a refused line prints `total MISMATCH (matrix 0, appeared 0)` and
  never `total 0 = appeared 0`. The verdict's reading was wrong on this one, and
  the case is now pinned by an assertion in test 5 so it cannot regress.
- **F, the refusal order.** The code pushes `appeared under-count` before
  `appeared`; §2 now says so. Prose only; no behaviour changed.

---

## 7. The third round — the second verdict's F1 and F2

A second independent verdict at `eb462590` returned **PASS WITH NOTES** with two
substantive findings — both gaps in what the tests pin, not in what the code does
— and one cosmetic. This round adds two tests and corrects one sentence; **no
production code changed**, because the code was already right. The two fixtures
are therefore **expected GREEN at the amended head**, not a build RED: their RED
is the mutation table's (§3, rows 16-20), which is the form a coverage test's
failure takes.

### G — the anchor→confirm epoch had no fixture (F1)

The FAIL matrix files by the join's `SentHow`, and for `Join::Previous` that is
*literally* `sent_how` (`upcheck.rs:3110`) — the two epochs are the same
expression, so **no previous→current fixture can tell them apart**. Test 7
(`:5408`) proves "not the older look's", not "the join's". Every send-bearing
fixture in the suite ended at a previous join: test 1's send-bearing second look
is the anchor look itself and prints one `Previous` ledger (`:5070`), and test 6's
two-join look (`:5386`) and `anchor_join_is_kept_and_labelled` (`:4815`) mark
nothing. A swap of `at`'s last two arguments, `fails` filed by `self.sent`, or
`Join::Anchor => sent_how` all survived all 28 ordinary tests.

`anchor_join_send_axis_is_the_anchor_epoch` (`:5452`) enters the shape the epoch
exists for: copy 7 in a cell → the anchor burst at frame 200 → a half-piece send →
a first accept look at 300 (the send is in both epochs there) → a second accept
look at 400 (the look epoch is cleared, the anchor's is not). At 400 the two
ledgers over the same four words must read `fails CARD-ONLY 0/0/4` (previous,
`send since frame 300`) and `fails CARD-ONLY 0/4/0` (anchor, `send since frame
200`), both `closes yes`; the anchor line must not contain `0/0/4`. Rows 16-18 of
§3 are the mutations that now die on it.

### H — the call-site sentence (F2)

§4 and §6 B said test 6 pins the first `look.origin(...)` call. It does not: test
6 calls `Look::origin` itself (`:5344`) and then `piece()`/`end()`, so deleting
either call at `:774`/`:823` leaves every ordinary test green. Both places are
corrected: test 6 pins the **consumption** path (`origins` → `Look::piece`'s read
→ the piece's first word → `found()`/`unplaced()`), **both production call sites
are run-only**, and the live checklist's `0 failing words without an origin` is
the only guard on the tap. The new content assertions stay — real progress over
the prefix. §3's row 6 and mutation row 6 now say the same thing.

### I — the span grid's two edges (F3, cosmetic)

Every span fixture was one piece, so `at()`'s `.max(start)` clip (`:2267`) was a
no-op in every test and `pieces_of` (`:2482`) never counted more than one. The
clip's live case is exactly the unaligned *single-piece* copy §4 names (a 4 KiB
page): piece 0, which the skewed fixture skipped by driving piece 1.
`span_grid_clips_the_first_piece_and_counts_a_crossing` (`:5509`) drives piece 0
of a copy at `0x1_0000_1234` (address = the copy, `+16B 4w 1pc`) and a span whose
last word of piece 0 and first word of piece 1 meet across `0x1_0001_0000`
(`0x10000fffc+8B 2w 2pc`). Rows 19-20 of §3 are the mutations that now die.

§7 left the module at **41 `#[test]`s**, 11 of them `#[ignore]`d: 30 ordinary.
The focused gate expected there was 30 passed / 0 failed / 11 ignored; the
prefixed full serial 635 + 9 = 644 passed / 2 failed / 43 ignored, the two the
established descriptor-exposure pair. Both figures were the arithmetic of the
suite, and the orchestrator has since measured them: 30 / 0 / 11 and 644 / 2 /
43.

---

## 8. The fourth round — the anchor epoch's start (the third verdict's finding)

The third independent verdict, at `2811e348`, returned **PASS WITH NOTES**: the
two new fixtures pin what they claim (the frame-pinned headers, the mutually
exclusive tokens, and `closes yes` forcing `kept_now` onto the look axis; the
grid fixture right to the word), the call-site sentences are true, the names are
truthful, and the counts match. It raised two cosmetic notes in this log and one
substantive gap — the anchor epoch's **start** had no witness. §8 is that round:
one test, this section, and the two corrected sentences; **no production
change** again.

### J — a send before the anchor could reach the anchor join

`Join::Anchor`'s `sent` is `Knowns::anchor` (`upcheck.rs:3111`), and the only
thing that makes the anchor epoch **begin** at the anchor is `clear_anchor`'s one
call in `Look::end` (`:3236`). Nothing exercised that call: the method's own
clearing is tested at `:4479` (which calls `clear_anchor()` by hand), test 8
sends *after* the burst, and the two sends that pre-date an anchor in the suite
(test 1's, `:5050` and `:5069`) are followed by no further look — test 1's
anchor look is its last. Delete `:3236`
and the suite as it stood could not see it, while a send made before the anchor
would print as evidence for the anchor join. That matrix is the line run107 reads
a producer off, so a `sent-whole`/`sent-part` there that §4.5 says is *not*
evidence is exactly the misnaming this print exists to prevent. No section of
this log claimed the epoch's start was pinned — which is the one thing the gap
had in its favour.

`anchor_join_send_axis_starts_at_the_anchor` (`:5557`) is test 8's mirror. A
whole-piece send → look 100 → the anchor burst at 200 (whose `end` is where the
epoch starts) → the first look past it at 300, answering both joins over the same
four words. Both lines must read `fails CARD-ONLY 0/0/4` — the look epoch has no
send either, `clear_look` having taken the pre-anchor one at 100 — both
`closes yes`, with headers `since frame 200` and `(previous join)` /
`(anchor join)` telling the two apart, and the anchor line must not contain
`fails CARD-ONLY 4/0/0`.

**Which assertion dies when `Knowns::clear_anchor()` is removed from `Look::end`**
(§3, mutation row 21): the anchor line's
`assert!(r.cells[1].contains("fails CARD-ONLY 0/0/4"))` (`:5599`). With the epoch
never started, `knowns.anchor(7, 0)` still answers `Whole`, so the anchor line
prints `fails CARD-ONLY 4/0/0`, and the negative token assertion beside it
(`:5600`) would fail with it — though `:5599` panics first, so `:5600` is never
reached. Nothing else moves: the four words are `persisted`
either way, `fails.total()` is still 4, `appeared` is still 0, and both lines
still print `closes yes` — so no closure check refuses, and no other fixture has
a pre-anchor send plus a look past the anchor to see it. That is why the token is
asserted and not only the total, and why this fixture is the only witness the
call has.

The other branch is already pinned: that a send *after* the anchor reaches the
anchor join is test 8's, and that the anchor's bits survive a look's end is what
its second accept look reads. What no test can do is drive `look()`: the two
`Look::origin` call sites stay run-only (§4), and this fixture, like the other
nine, enters at the `Ledgers`/`Look` seam.

### The counts, and the two corrected sentences

`016c0a78` adds the one test and no production line (58 insertions, all inside
`mod tests`); the docs commit after it carries this section and the two
corrections the verdict asked for:

- **§3's mutation row 17** named the wrong ledger. With `at`'s last two arguments
  swapped at the second accept look it is the **anchor** line that both reads
  `0/0/4` and refuses (`appeared under-count`); the previous line is unaffected
  at that look, both its epochs being `never-sent`. The mutation still dies on
  test 8.
- **§3's two historical counts** were off. At `309e3a7d` the module held **38**
  `#[test]`s (27 ordinary + 11 ignored), not 32 — 32 is the base `f58f2b65` — and
  at `eabb56e8` it held **39** (28 ordinary), not 41.

The module now holds **42 `#[test]`s**, 11 of them `#[ignore]`d: **31 ordinary**
(21 pre-existing + ten). The focused gate expected is **31 passed / 0 failed /
11 ignored**; the prefixed full serial **644 + 1 = 645 passed / 2 failed / 43
ignored**, the same two established descriptor-exposure failures. Both figures
are the arithmetic of the suite, not a measurement — the orchestrator runs them,
as it ran row 21's mutation at this head (30 passed / 1 failed); the earlier rows
are the lane's analysis.
