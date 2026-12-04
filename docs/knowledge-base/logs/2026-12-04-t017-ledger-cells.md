# T017 ledger cells — the per-cell attribution a run107 can read

Branch `leotux-t017-ledger-cells`, worktree `worktrees/t017-ledger-cells`, from
master `f58f2b65` as briefed. (Master has since advanced one **docs-only** commit,
`17134130`, which touches `docs/knowledge-base/TODO.md` — a file this lane is not
allowed to edit, so the branch is based on the briefed head and merges clean.)

Lane state: **`production-ready`**. The first round wrote **six deterministic
tests and nothing else**; the orchestrator measured the intentional RED at
`309e3a7d` (a build, not an assertion — `cannot find struct … Cells`, `cannot find
value TOP_SPANS`, with the `JoinTally::at` and moved-`tally` errors behind them).
The production round (§5) filled the block those tests name and wired the two call
sites. No `cargo`, no rustc, no test binary, no Wine, no game, no systemd unit in
either round: the orchestrator measures every gate.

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

1. `up-copy cells at rest, since frame {f} ({join} join): …` — the 3×3 matrix
   `Cell × SentHow` for the **FAIL set**, the same 3×3 for **`appeared`**, every
   bucket printed (zeros included), the row and column sums, and both totals
   tied to the ledger's own numbers with a printed `MISMATCH` and a **named
   refusal** when either does not close.
2. `up-copy spans at rest, since frame {f} ({join} join): …` — the top
   `TOP_SPANS` (= 8) contiguous spans of failing words, each with absolute
   address, length, word count, piece count, `Cell`, `SentHow` and the copy's
   start, sorted by words descending and ties by address ascending, so two
   consecutive looks can be compared for identity.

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

**Which axes each matrix uses.** The FAIL matrix is bucketed by the **older**
look's `(Cell, SentHow)` — the only cell those words ever had, and the one the
producer table's rows are named on (`CARD-ONLY/sent-whole`, `CARD-ONLY/sent-part`,
`CARD-ONLY/never-sent`). It counts each word in `JoinTally::word` (one bucket
bump, on the two fates it already computes) and calls the address arithmetic only
for those words. `appeared` is bucketed by **this** look's `(Cell, SentHow)`,
because a word that entered a cell between the looks has no older attributes at
all — the creation-path side. It is computed as `now − kept_now` bucket by bucket:
`now` is `LookMap::cells()`; `LookMap` stores `cell` and `sent` per run, so the
count is over runs, not words; `kept_now` is the persisted + moved words bucketed
by (cell now, look-epoch SentHow), which the tally can do because `Look::piece`
already computes the piece's `sent_how` and hands it to the tally with the piece.
Both sets are then subsets of the map's per bucket, so the difference is exact —
and `Cells9::minus` returns an `under-counted` flag for the case where it is not
(a word kept now that the map does not hold is an instrument fault, not a zero).

**N = 8, a named constant `TOP_SPANS`.** Small enough that one line reads, large
enough for the "same handful of spans" run102/run106/run108/run109 all measured
(the design's own anchor found 365 differing pieces; the tail's spans are a
handful of regions, run107 §5). The cap is on the **printed** rows; the collector
holds `[Option<SpanRow>; TOP_SPANS]` plus the one span still open, so selection is
a fixed-capacity array with no heap and no sort over the population.

**The closure rule.** The line ends `closes yes` only when *both* matrices close:
`fails.total() == ledger.fail_count()` and `appeared.total() == ledger.appeared`,
with no under-count. Otherwise it ends `closes MISMATCH; refuses: <names>`, where
the names are `fails`, `appeared`, or `appeared under-count` in that order, and
the matrix that failed prints its total as `total MISMATCH (matrix {t}, fail-count
{fc})` / `… (matrix {t}, appeared {ap})` — never as an equation that reads like a
closing one. The refusal is a **property of the line**, computed by
`Cells::refusal()`, not by its caller: the S1 lesson applied to this print, so a
wiring that forgets to check cannot make a non-closing matrix read like a number.

### The two formats, verbatim

```
up-copy cells at rest, since frame {since} ({join} join): fails CARD-ONLY {w}/{p}/{n}, CPU-ONLY {w}/{p}/{n}, NEITHER {w}/{p}/{n} of sent-whole/sent-part/never-sent, rows {C}/{C}/{N} (by cell), columns {w}/{p}/{n} (by send), total {t} = fail-count {fc}; appeared CARD-ONLY {w}/{p}/{n}, CPU-ONLY {w}/{p}/{n}, NEITHER {w}/{p}/{n} of sent-whole/sent-part/never-sent, rows {C}/{C}/{N} (by cell), columns {w}/{p}/{n} (by send), total {t} = appeared {ap}; late excluded {n}; closes yes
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
  comparisons against the open span plus one add. No allocation, no read of title
  memory (the address is `start + piece·64 KiB + word·4` from what the tally was
  told), no second walk.
- **Per kept word** (same words): one bump into `kept_now`. Non-failing words
  cost one extra `if` and nothing else.
- **Per piece per join**: one `at(start, sent_how)` call.
- **Per look**: `LookMap::cells()` walks the map's **runs** (a few hundred to a
  few thousand), not its words. One `BTreeMap<u64, u64>` of copy starts per look
  (≤ the carded copies, ~100-1,000 — and `Look::origin` is called once per piece,
  idempotent).
- **Worst-case allocation in the print path**: `SpanTop::rows()` allocates one
  `Vec` of at most `TOP_SPANS + 1` = 9 `SpanRow`s (~50 B each, ~450 B) and sorts
  those nine at print time; the collector itself is two fixed arrays. The two
  strings are ~300 B and ≤ ~600 B. **Nothing per word, nothing per copy, nothing
  that scales with the population.**
- **Wall-clock**: on run108's last look (27.1 M words failing of ~30 M) the whole
  addition is ~27 M × ~6 instructions ≈ tens of milliseconds against a look the
  last three arms measured at 11.3-13.3 s (run107 §5) — under 0.5 %.

## 3. The tests, and the exact gate

One command per test, from `victory-7900xtx`, the orchestrator's:

```
CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib <filter> \
  --features diagnostics --target x86_64-pc-windows-msvc --profile diag --locked
```

| # | filter (full path) | line | what it pins |
|---|---|---|---|
| 1 | `host::upcheck::tests::cells_matrix_closes_to_the_ledgers_own_sets` | `upcheck.rs:4474` | (a) the arithmetic: nine buckets per side, rows/columns/totals, `total 8 = fail-count 8` and `total 2 = appeared 2` on a fixture with three cells, three send attributes, a vanished word and two that appear; `Cells9`'s sums by hand |
| 2 | `host::upcheck::tests::a_failing_word_lands_in_exactly_its_nine_bucket` | `:4537` | (b) one word a bucket: nine words in nine buckets, each `at` exactly 1, rows and columns 3; a `Moved` word filed under the cell it came **from**; a late word out of the FAIL set and printed `late excluded 1` |
| 3 | `host::upcheck::tests::nine_buckets_print_even_when_empty` | `:4587` | (c) all nine print with zeros, the design's `CARD-ONLY`/`CPU-ONLY`/`NEITHER` and `sent-whole`/`sent-part`/`never-sent`, both matrices' rows/columns/totals, `closes yes` on zero |
| 4 | `host::upcheck::tests::span_line_is_sorted_capped_and_broken_by_a_gap` | `:4624` | (d) `TOP_SPANS == 8`; ten spans print the top eight, longest first, ties by address ascending; the addresses and the exact span token; a gap starts a second span; an unplaced word is counted, not addressed |
| 5 | `host::upcheck::tests::a_cells_line_that_does_not_close_prints_mismatch_and_refuses` | `:4681` | (e) three named refusals (`fails`, `appeared`, `appeared under-count`), `MISMATCH`, no total that reads like a closing one, and never `closes yes` |
| 6 | `host::upcheck::tests::cells_lines_sit_beside_their_ledgers_and_change_no_fate` | `:4729` | (f) the print's shape: population, ledger, cells, spans, verdict per ledger; `printed` recovered from `printed_cells` line for line; the ledger's line, fates and verdict unchanged; two joins → two of each |

None of the six begins with `the_`, and none contains another gate row's full
path, so the ledger lane's seven-row table (`the_` → 9 matched / 7 run /
2 ignored, four by name, shadow 1, `faultbook::the_` → 3) and the wiring lane's
sixteen runs still mean what they said. All six are pure: no device, no card, no
process — they drive `LedgerS`/`Look`/`JoinTally` exactly as the wiring tests do.

### Predicted RED, per test

At this head the crate **does not compile**, so every filter reads `0 tests` —
a gate failure, never a pass (design §9). The errors, in source order:

| where | first error |
|---|---|
| the shared helper `counted` (`:4457`) | `E0599`: no method named `at` found for struct `JoinTally` — `:4460`; then `E0382`: borrow of moved value `tally` at `:4464`, because `finish` still takes `self` (the production round changes it to `&self`, which is the one signature change the six tests require) |
| 1 | `E0599`: no method named `origin` found for struct `Look` — `:4480`; then `E0609`: no field `cells` on `LookReport` — `:4487`, `:4504`, and `E0433`: `Cells9` — `:4523` |
| 2 | `E0599`: no method named `fails` — `:4553`; then `E0599` `kept_now` — `:4575`, `E0433` `Cells` — `:4576` |
| 3 | `E0433`: failed to resolve `Cells9` — `:4590`; then `E0433` `Cells` — `:4591`, `E0425` `rows`/`columns` are values, the line's assertions are unreached |
| 4 | `E0425`: cannot find value `TOP_SPANS` — `:4626`; then `E0599` `found` / `rows` / `unplaced` on `SpanTop`, `E0425` `SpanTop` — `:4659` |
| 5 | `E0433`: failed to resolve `Cells9` — `:4691`; then `E0433` `Cells` — `:4697` |
| 6 | `E0599`: no method named `origin` — `:4735`; then `E0425` `printed_cells` — `:4738` |

Because all six live in `mod tests` with every existing upcheck test, the same
failure stops the whole module from building: the **twenty-one existing ordinary
tests of `host::upcheck::tests` are RED at this head too** (`0 tests`; the module
holds 32 `#[test]`s, 11 of them the `#[ignore]`d process fixtures). That is
expected and is how a `tests-ready` commit is measured — by its names, not its
assertions.

### The mutation controls the production round must survive

Each one line; the assertion that kills it is named.

| # | mutation | killed at |
|---|---|---|
| 1 | swap two bucket indices in the FAIL bump | test 2 — the two `at` assertions that name those cells and sends |
| 2 | count late words into the FAIL bump | test 2's late case: `total 0 = fail-count 0` becomes 1 |
| 3 | bucket the FAIL matrix by the **now** cell | test 1's `CPU-ONLY 0/4/0` and test 2's `Moved` case (both file under the older cell) |
| 4 | `appeared` from `now − kept` over *all* in-cell words instead of the persisted+moved subset | test 1's `appeared CARD-ONLY 0/0/2` (copy 7's re-sent words would surface) |
| 5 | refuse only on `fails` | test 5's `appeared` and `appeared under-count` cases |
| 6 | print `closes yes` when only one side closes | test 5's `!line.contains("closes yes")` |
| 7 | drop the `start` from the span address (copy-relative offsets) | test 4's `0x100000000+40B 10w 1pc … copy 0x100000000` |
| 8 | merge spans without the address-contiguity test | test 4's gap case (two spans of two, not one of four) |
| 9 | sort the spans ascending, or by address only | test 4's `[10, 10, 9, 8, …]` and the `at(0) < at(1) < …` order |
| 10 | cap at `TOP_SPANS + 1`, or print all | test 4's `rows.len() == TOP_SPANS` and `!line.contains(0x100080000+)` |
| 11 | put the cells line **into** `printed`, or after the verdict | test 6's indices and `plain == printed(&r2)` |

## 4. What could not be pinned without production

- **The call sites.** `look()` must call `Look::origin(shadow.id(), span.0)` for
  every copy — in the counted loop (`upcheck.rs:770`, where `start` is already in
  hand) **and** in the second loop over the pieces the compare did not dispatch
  (`:818-833`), so no copy is left without an origin; and `printed(&report)` in
  `look()` (`:842`) must become `printed_cells(&report)`. Both are compile-checked
  (the names exist and have exactly one caller) and observable only in a run:
  after a live look, `grep -c 'up-copy cells'` must equal
  `grep -c 'up-copy ledger'` and `grep -c 'up-copy spans'` must equal it too, no
  line may read `refuses:`, and every `up-copy cells` line must read `closes yes`
  unless the instrument itself is faulty. That is the one behaviour whose evidence
  is a run, and this log says so rather than implying the unit tests cover it.
- **The absolute address against the real grid.** The tests pin
  `start + piece·PIECE + word·4` on an aligned copy. A copy whose start is not
  64 KiB aligned has a clipped first piece, and the address is still
  `start + piece·PIECE + word·4` because that is the copy's own grid (§4.3's
  `piece_index`); the arithmetic is the same expression, but no unit drives an
  unaligned copy through `Look::origin` — the production round did not add one,
  because the fixture would pin `pieces_of`'s division rather than the wiring, and
  the address is one expression. Still a gap a verifier may close cheaply.
- **The wall-clock cost.** The log's estimate (under 0.5 % of a look) is
  arithmetic, not a measurement; the orchestrator's first successful run is where
  it is read (the `look at rest is done` line's `ms`).
- **That a live run's real trace is still readable.** The line lengths are
  bounded by design (~300 B and ~600 B), but "readable" is a judgement on an
  actual trace; run107's reading will be the first.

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
| `Cells9` | `upcheck.rs:2370` | the nine, `add`/`at`/`total`/`row`/`column`/`minus` (`(difference, under-counted)`) |
| `TOP_SPANS` | `:2438` | 8, the named cap |
| `SpanTop` / `SpanRow` | `:2473` / `:2446` | the fixed-capacity top plus the one open span; `word`/`unplace`/`rows`/`found`/`unplaced` |
| `Cells<'a>` | `:2609` | `appeared()` = `now − kept_now` bucket by bucket, `refusals()`/`refusal()` (named), `line()` |
| `spans_line` | `:2694` | the bounded span line |
| `JoinTally::at` | `:2248` | `(Option<u64> start, SentHow)` per piece — the piece's origin and this look's send attribute |
| `JoinTally` fields | `:2212`-`:2221` | `fails`, `kept_now`, `spans`, `start`, `sent` — print-only, read by nothing else |
| `JoinTally::word` | `:2291`-`:2303` | one `fails` bump, one `kept_now` bump and a span word for a failing word; the fate is computed first and untouched |
| `JoinTally::finish(&self)` | `:2330` | borrows instead of consuming, so the attribution stays readable; **no consuming wrapper** — no caller wanted one, and the fate table is the same one line of code |
| `LookMap::cells` | `:1746` | the map's words by `(cell, send)`, over runs |
| `Look::origin` | `:3016` | a copy's start, declared once a copy |
| `Look::piece` | `:3039`, `:3066`, `:3085` | `sent_how` hoisted (one read, map and print agree), `origin` looked up once, `tally.at(...)` per piece per join |
| `Look::end` | `:3145`-`:3191` | `now_cells` once a look, one `Cells` and one `spans_line` per ledger, both pushed into `LookReport::{cells, spans}` |
| `LookReport` | `:2119`-`:2120` | `cells`, `spans`: `Vec<String>`, one a ledger, join order |
| `printed_cells` / `printed` | `:1954` / `:1938` | one ordering: population, then (ledger, cells, spans, verdict) a ledger. `printed` is `printed_cells` minus the two attribution prefixes, so the two cannot drift and the S1 test's output is unchanged |
| `look()` | `:774`, `:823`, `:848` | `look.origin(...)` in **both** loops (the counted pieces and the ones the compare did not dispatch), and `printed_cells(&report)` where `printed(&report)` was |

Nothing else changed: `fate`, `Ledger`, `Terms`, `verdict`, `fail_count`,
`identity_ok`, `population_ok`, `population_line` and `Ledger::line` are
untouched, and the attribute enum and the fate table are the ones that were there.

### The cost argument

- **A failing word** (`Persisted`/`Moved`, not late): one `Cells9` index-add, one
  `kept_now` index-add and, for the span builder, a few comparisons against the
  open span. No allocation, no title read, no second walk.
- **A word in no cell, or one that left scope**: one small branch on
  `(fate, now.standing)` and nothing else.
- **A piece per join**: one `at()` (two field writes) and one `BTreeMap` lookup.
- **A look**: `LookMap::cells()` walks the map's **runs** (a few hundred to a few
  thousand), once; the `origins` map holds one `(id, start)` a copy (~100-1,000);
  the two `LookReport` vectors hold one `String` a join.
- **The print path**: `SpanTop::rows()` allocates one `Vec` of at most
  `TOP_SPANS + 1` = 9 rows (~50 B each) and sorts those nine; the two strings are
  ~300 B and ≤ ~600 B. Nothing scales with the population.
- **Wall clock**: on run108's last look (27.1 M failing words of ~30 M) that is
  ~6 instructions a word — under 0.5 % of a look the last three arms measured at
  11.3-13.3 s (run107 §5). Arithmetic, not a measurement: §6 says where it reads.

### The gate this round expects

The six new filters from §3 — their lines are now `upcheck.rs:5000`, `:5063`,
`:5113`, `:5150`, `:5207`, `:5255`, because §5's block sits above them (the RED
table in §3 quotes the `tests-ready` head's lines) — plus the **twenty-one
pre-existing ordinary tests of `host::upcheck::tests`, unchanged and expected
green**: the ledger lane's eleven, the wiring lane's nine, and
`notes_are_cut_to_whole_words`. The 11 `#[ignore]`d process fixtures are not run.

The S1 test is the one that proves the print did not change shape: it asserts
`printed` is three lines and `lines[2]` is the verdict, and `printed` gets there
by filtering `printed_cells`.

The one signature change is `JoinTally::finish(self)` → `finish(&self)`: both
callers (`ledger()` at `:1897`, `Look::end` at `:3179`) pass a value and need no
edit, and the six tests' `counted` helper is what named it.

### Where the printed format could differ from the tests

**Nowhere, and that is read back, not claimed.** Both formats were written from
the tests' strings and each assertion was checked against the format string:
`cells_clause` emits `fails CARD-ONLY {w}/{p}/{n}, CPU-ONLY …, NEITHER … of
sent-whole/sent-part/never-sent, rows … (by cell), columns … (by send)`;
`line()` appends `total {t} = fail-count {fc}` or `total MISMATCH (matrix {t},
fail-count {fc})`, the same for `appeared`, then `; late excluded {n}; ` and
`closes yes` or `closes MISMATCH; refuses: {names}`. Test 3's
`matches("rows 0/0/0").count() == 2`, test 5's `total MISMATCH (matrix 2,
fail-count 3)` and `refuses: appeared under-count`, and test 4's
`0x100000000+40B 10w 1pc CARD-ONLY/never-sent copy 0x100000000` are the strings
the code produces. What a unit cannot say is whether a **real** ledger's numbers
make those tokens read well — that is run107's reading, not a test's.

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
- That every cells line on a real run reads `closes yes`. It should: the FAIL
  matrix is `fail_count` by construction, and `kept_now ⊆ now` is a set relation
  of the same walk. A `MISMATCH` in a trace is an instrument fault, and the line
  names which matrix.
- The look's `ms`, against §5's arithmetic.
