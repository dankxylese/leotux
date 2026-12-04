# T017 — the run107 per-cell ledger: contract, seams, and the tests that pin it

Lane: `leotux-t017-ledger`, worktree `worktrees/t017-ledger`, base **master `83a98c9b`**
(the run108-relay0 commit). Owns the instrument **run107** of
`run-dirs/fleet/run102-instrument-design.md` (1 597 lines, closed PASS after four
verdicts) — read as the specification, not as advice. This note is the bridge
between that design and the code: it fixes the pure seams the production round
implements, and it records where the design's citations no longer hold at
`83a98c9b`.

State: **`production-ready`**. Two rounds, both in this branch: the contract and
twelve deterministic regression tests (`83c948b0`, measured RED: 201 unresolved
names, `run-dirs/review-gates/t017-ledger/tests-red-83c948b0.log`), then the
seams themselves (§11). No `cargo`, no Wine, no game in either round: the
orchestrator measures every gate. §6 records the RED as it was measured at the
tests-only head; §11 is what the tree has now.

---

## 1. What the ledger is for, in one paragraph

run102's acceptance could only say *N words differ*: a total over a population
that mixes bytes the card has not received yet, bytes on pieces no refresh ever
took, and bytes the card holds over a CPU side that agrees with title memory
(design §1, §3). It could not say **which cell** diverged, so it could not name a
producer. The ledger scores every word of a look's population exactly once, in
one of nine cells `{CARD-ONLY, CPU-ONLY, NEITHER} × {sent-whole, sent-part,
never-sent}`, and then joins the **anchor look's** cells to the **confirm look's**
and gives every word of the anchor population exactly one *fate*. A FAIL is
`persisted + moved ≥ 1` on that join (design §10). H1 is excluded for the mass by
run106 and H2 by run108 (`RELAY=0`: divergence persisted and grew); the live
hypothesis is H3-family, and the ledger's job is to put the mass in
`CARD-ONLY/sent-whole` **on pieces no flight declared** (H3) or to say it cannot.

The four inputs, per the design and the tree at `83a98c9b`:

| input | where it comes from now |
|---|---|
| the pieces the submission compares | `look()`'s piece list, `host/upcheck.rs:519-537` |
| the flights' declared write ranges | `upcheck::declared` (`:285`), `Shadow::written()` (`shadow.rs:7098`) |
| the sends that carried them | `record()`'s `dirty` list (`upcheck.rs:157-172`), `Card::sent` (`shadow.rs:210`) |
| what the take note says of a page | `Shadow::copy notes`, `copied.pages[card_piece_of(at)]` (`shadow.rs:7197`, `:31-43`) |

The output is one line per join, with its own denominator, its own frame, and
its own `closes` witness (§5).

---

## 2. The contract

Everything below is `pub(crate)` in `host/upcheck.rs` unless the table says
otherwise, and **unconditionally compiled** — the same choice as
`card_dirty_now`, which carries no `#[cfg]` (design §4.6; `upcheck` is declared
`pub(crate) mod upcheck;` at `host.rs:4564`, its `look()` is runtime-gated only).
The test module is `host::upcheck::tests` (`upcheck.rs:662-663`), so every path is
`host::upcheck::tests::…`.

### 2.1 The cell and its attributes (§4.4)

```rust
pub(crate) const MAXSPLIT: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub(crate) enum Cell { CardOnly, CpuOnly, Neither }
#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub(crate) enum SentHow { Whole, Part, Never }
#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub(crate) enum Taken { Taken, NeverTaken }
#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub(crate) enum PendingCause { Dirty, Sent }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Standing { NoCardSide, Pending(PendingCause), Unmapped, Same, TitleMoved, In(Cell) }

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample {
    pub card: u32, pub cpu: u32, pub title: u32, pub title_again: u32,
    pub card_side: bool, pub pending: Option<PendingCause>, pub mapped: bool,
}

pub(crate) fn standing(s: Sample) -> Standing;
pub(crate) fn takenness(take: u64) -> Taken;   // 0 → NeverTaken
```

`Cell::name` → `"CARD-ONLY" | "CPU-ONLY" | "NEITHER"`; `SentHow::name` →
`"sent-whole" | "sent-part" | "never-sent"`; `Taken::name` → `"taken" |
"never-taken"`.

`standing` is §4.4's decision list, first match wins, and the order is the
exhaustiveness proof:

1. `!card_side` → `NoCardSide`
2. `pending` → `Pending(cause)`
3. `!mapped` → `Unmapped`
4. `card == cpu` → `Same` (not diverged, whatever the pass counted)
5. `title == cpu` → `In(CardOnly)`
6. `title == card` → `In(CpuOnly)`
7. `title != title_again` → `TitleMoved` (the guard; only reachable at 7, exactly
   as the design has it — a title write is nobody's lock, §4.4's guard paragraph)
8. otherwise → `In(Neither)`

`sent` and `taken` are **attributes, not tests**: they are carried beside the
call, and the tests assert that no combination of them moves a cell. That is why
the classifier takes a `Sample` and not a word: the axes are orthogonal by
construction, not by convention.

### 2.2 The population and its closure (§4.1)

```rust
#[derive(Clone, Debug)]
pub(crate) struct LookPiece {
    pub len: usize, pub card_side: bool,
    pub dirty: Vec<(usize, usize)>, pub sent: Vec<(usize, usize)>,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Account {
    pub carded: u64, pub compared: u64,
    pub pending_dirty: u64, pub pending_sent: u64, pub part_pending: u64,
    pub no_card_side: u64, pub in_pieces: u64, pub dispatches: u64,
    pub hist: [u64; 6],              // 0,1,2,3,4,5+ pending runs per in-scope piece
}

pub(crate) fn in_scope_runs(piece: (usize, usize), pending: &[(usize, usize)]) -> Option<Vec<(usize, usize)>>;
pub(crate) fn account(pieces: impl IntoIterator<Item = LookPiece>) -> Account;

impl Account {
    pub fn pending(&self) -> u64;            // dirty + sent
    pub fn closes(&self) -> bool;            // compared + pending + part_pending + no_card_side == carded
    pub fn dispatch_reference(&self) -> u64; // 2 × in_pieces — a cost bound, never a gate
    pub fn dispatch_ceiling(&self) -> u64;   // (MAXSPLIT + 1) × in_pieces
}
```

`in_scope_runs` is interval subtraction within one piece and returns `None` when
the piece holds more than `MAXSPLIT` pending runs — the piece is `part_pending`,
excluded whole, and its bytes go to that term and to no other. Four excluded runs
leave five in-scope runs, which is the case the dispatch ceiling is sized for and
the boundary test 2 pins. `hist` is of card-side pieces only: a piece with no
card side is not in scope, it is `no_card_side`.

`closes()` is the arithmetic the design requires V4 to see printed: **every byte
of `carded` lands in exactly one of four terms**, and a split piece's bytes are
counted once (its runs partition it).

### 2.3 `sent_ever` (§4.3)

```rust
pub(crate) fn piece_index(span: (u64, u64), at: usize) -> usize;
    // (span.0 as usize + at) / PIECE − (span.0 as usize / PIECE)

pub(crate) fn pending_ranges(dirty: &[(usize, usize)], sent: &[(usize, usize)]) -> Vec<(usize, usize)>;
    // joined union — `Card::dirty` alone is **not** the pending set

#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub(crate) struct BitSet { .. }
impl BitSet { pub fn set_range(&mut self, r: std::ops::Range<usize>); pub fn get(&self, i: usize) -> bool; pub fn count(&self) -> u64; }

#[derive(Default, Clone)]
pub(crate) struct Known { pub any: BitSet, pub whole: BitSet, pub anchor_any: BitSet, pub anchor_whole: BitSet }

pub(crate) const KNOWN_CAP: usize = 16 << 20;   // copy-pieces: four bitsets, one bit each = 8 MiB

pub(crate) struct Knowns { pub map: BTreeMap<u64, Known>, pub lost: u64, .. }
impl Knowns {
    pub fn new(cap_pieces: usize) -> Knowns;    // `KNOWN_CAP` in production; a test cap by hand
    pub fn mark(&mut self, id: u64, span: (u64, u64), ranges: &[(usize, usize)]);
    pub fn sent(&self, id: u64, piece: usize) -> SentHow;
}
```

`mark` writes the same ranges to both epochs (`any`/`whole` for the
previous→current join, `anchor_any`/`anchor_whole` for the anchor→confirm join)
and runs over the submission's **whole** `dirty` list, before the 128 MB at-send
cap can drop a note (`upcheck.rs:162-172`). A piece a send covered in part is
`sent` but not `sent whole`; the clipped first and last pieces of a copy whose
`start` is not 64 KiB-aligned are marked on `card_piece_of`'s grid, never
`at / PIECE`. When the cap forces a clear, `lost` counts the copy-pieces whose
mark went, and `sent_ever_lost > 0` is INCONCLUSIVE (V4).

`Knowns` is separate from `Card::sent` on purpose: `SentRuns::forget(fetched)`
(`shadow.rs:858-860`, called from `card_dirty` at `:914` and `:950`) prunes
`sent` to sends after the last **global** fetch, so the attribute would silently
shrink between looks.

### 2.4 The ledger (§4.5)

```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub(crate) enum Join { Previous, Anchor }

#[derive(Clone, Copy, Debug)]
pub(crate) struct Before {
    pub id: u64, pub piece: u32, pub word: u32,
    pub cell: Cell, pub sent: SentHow, pub take: u64,   // copied.pages[piece] at the older look
    pub late: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Now {
    pub carded: bool, pub mapped: bool, pub take: u64,
    pub part_pending: bool, pub pending: Option<PendingCause>,
    pub sent: bool,              // a send covered the piece between the looks
    pub standing: Standing,      // this look's classifier for the word
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]     // discriminants ARE the fate order
pub(crate) enum Fate {
    GoneAbsent, Unmapped, LeftNever, LeftPartPending, LeftPending,
    Repaired, TitleMoved, Persisted, Moved, Vanished,
}
pub(crate) const FATES: usize = 10;
pub(crate) fn fate(before: &Before, now: &Now) -> Fate;

#[derive(Clone, Copy, Debug)] pub(crate) struct MapStamp { pub frame: u64, pub words: u64 }
#[derive(Default, Clone)]      pub(crate) struct LookMap { pub frame: u64, pub words: Vec<Before> }

#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub(crate) enum Basis { Own, Drained }

#[derive(Clone, Debug)]
pub(crate) struct Ledger {
    pub join: Join, pub since_frame: u64, pub w1: u64, pub basis: Basis,
    pub fates: [u64; FATES],
    pub persisted_late: u64, pub moved_late: u64,
    pub appeared: u64, pub appeared_late: u64,
    pub anchor_only: u64, pub no_side: u64,
    pub sent_mb: u64, pub sent_ranges: u64,
}

impl Ledger {
    pub fn scored(&self) -> u64;        // Σ fates
    pub fn closes(&self) -> bool;       // basis == Own && scored == w1
    pub fn fail_count(&self) -> u64;    // (persisted − late) + (moved − late)
    pub fn identity_ok(&self) -> bool;  // closes && anchor_only == vanished
    pub fn line(&self) -> String;
}

pub(crate) fn ledger(
    join: Join, map: &LookMap, claimed: MapStamp,
    now: impl Fn(&Before) -> Now,
    now_in_cell: (u64, u64),            // (all copies, late copies) — for `appeared`
) -> Ledger;
```

`fate`, first match wins — the order is the disjointness proof:

1. `!now.carded` **or** `now.standing == NoCardSide` → `GoneAbsent` (see §9 F-b)
2. `!now.mapped` → `Unmapped`
3. `before.take > 0 && now.take == 0` → `LeftNever` (expected 0: the take note
   only ever rises — `shadow.rs:5058`, `:6682`, `:7606`)
4. `now.part_pending` → `LeftPartPending` (no per-word pending test for a piece
   that was never dispatched)
5. `now.pending.is_some()` → `LeftPending` (the cause printed)
6. `now.sent && now.standing == Same` → `Repaired`
7. `now.standing == TitleMoved` → `TitleMoved` (still differs, but no cell)
8. `now.standing == In(c)` and `c == before.cell` → `Persisted`
9. `now.standing == In(c)` and `c != before.cell` → `Moved`
10. otherwise (`Same`, no send) → `Vanished`

`anchor_only` is **not** the fate table read backwards: `ledger()` counts it in
the same pass with its own predicate — *no cell now and no explained exit*
(§4.5's list: not gone, not unmapped, not `left_never`, not part-pending, not
pending, no send, not title-moved) — and `identity_ok()` compares it with
`fates[Vanished]`. That is what makes the equality a check on the implementation
rather than a tautology.

`appeared = now_in_cell.0 − (persisted + moved)`, `appeared_late` likewise with
the late split: appeared is deliberately **outside** `W1`, and printing it as a
derived number keeps the reader from subtracting.

### 2.5 The verdict (§10)

```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub(crate) enum Verdict { Fail, Inconclusive, Pass }

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Terms {
    pub gates_ok: bool,
    pub persisted: u64, pub moved: u64,      // already late-excluded
    pub appeared: u64, pub anchor_only: u64, pub late_cell: u64,
}
pub(crate) fn verdict(t: &Terms) -> Verdict;
```

Order, and nothing else:

1. `!gates_ok` → `Inconclusive` (V1–V7 first: a failed gate is no claim at all,
   a FAIL included — V4's "a `closes no` is INCONCLUSIVE whatever else holds")
2. `persisted + moved ≥ 1` → `Fail`
3. `appeared > 0 || anchor_only > 0 || late_cell > 0` → `Inconclusive`
4. otherwise → `Pass`

FAIL **first** is the third verdict's S2: on run102's own growth (1 678 875 words
in a cell at frame 6743, 12 751 750 at 6758) an `appeared` veto would have made
FAIL unreachable on the run the design is calibrated to.

---

## 3. The T036 rule, applied to the ledger

T036's finding is that a counter drained on a five-second cadence must not be
divided by one second's frames, and — the part that matters here — **a drained
total must not be read as a tick**
(`docs/knowledge-base/logs/2026-12-02-t036-card-kinds-cadence.md`). The ledger is
a drain in exactly that sense: `LookMap` is filled at one look and scored at the
next. So the basis travels **with the data**:

- `LookMap.frame` is the frame the map was filled at, set by the look that filled
  it; the ledger's `since_frame` is read from the map, never from a caller.
- `w1` is `map.words.len()`, never a counter drained elsewhere.
- `claimed: MapStamp` is what the print line or a counter *says* the map holds.
  If it disagrees with the map (`frame` or `words`), `basis == Drained`,
  `closes()` is false, the line prints `closes no`, and §2.5's first gate makes
  the verdict INCONCLUSIVE.

That is the ledger's whole answer to "a five-second drain must not be read as a
tick": the instrument cannot pass on a basis it did not measure, and the
mismatch is printed rather than assumed away. It also carries the design's
`landings_during == 0` requirement for a usable look (§5.3) — a look a landing
ran inside is not a basis either, and production must feed that gate from the
monotonic `LANDINGS` (`host.rs:104`, bumped at `:6118-6119` and `:6573`), not
from `RELAY_STATS[0]`, which is swapped to zero at every frame line.

---

## 4. The print contract the tests parse

The design's full line (§4.5) is long; the tests pin the tokens a gate can
actually key on, so production may lay the rest out as it likes:

```
up-copy ledger at rest, since frame {prev} ({previous|anchor} join): {w1} words in a cell then; …
sum {sum} closes {yes|no}; … anchor-only {anchor_only} (must equal vanished {v}: identity_ok|MISMATCH)
```

Required tokens: `since frame <n> (<join> join)`, `fail-count <n>`,
`closes yes|no`, `identity_ok|MISMATCH`. The population line keeps the design's
§4.1 tokens, of which the closure witness is the one V4 reads:
`closure {a}+{b}+{c}+{d} = {carded} MB closes {yes|no}`.

---

## 5. The fault-book offset and the onset band (§7, V7)

The design derives the book clock from the eight **calibration** books and then
gates the onset by **frame containment**, never by slot arithmetic. That is pure
arithmetic over the books' own records and the trace's onset frame, so it is
tested with no device and no game data — synthetic 40-byte records only
(`faultbook.rs:44-51`, `What::Frame = 0` at `:18`).

```rust
pub(crate) struct Decoded { pub slot: u64, pub records: usize, pub frames: Vec<u64> }
impl Decoded { pub fn first(&self) -> Option<u64>; pub fn last(&self) -> Option<u64>; }

pub(crate) fn decode(slot: u64, bytes: &[u8]) -> Option<Decoded>;
    // 40-byte records; the frame number is in the first `What::Frame` record,
    // NOT record 0 (the watch thread's notes take the lock first, §7);
    // a trailing partial record is ignored; no Frame record → None.

pub(crate) fn derive_offset(books: &[Decoded], trace: &[f64], frame: f64) -> Option<(f64, f64)>;
    // mₙ = trace[first Frame of book n] − slot;  offset = min(m) − one frame;
    // spread = max − min over the books within one frame of the minimum (the
    // "tight" books: a long frame that straddled a slot is not part of the
    // spread, §7's slots 73 and 90).  None unless 8 books and 8 trace times.

pub(crate) enum Onset { Covered { book: usize }, ArmingFrame, Uncovered }
pub(crate) fn onset_frame(onset: u64, books: &[Decoded]) -> Onset;
    // Covered: inside some book's recorded [first, last] — the recorded last,
    // never `arm + 40` (book 12 arms at 6835 and records 6836-6859, §14.1).
    // ArmingFrame: exactly the one frame between two adjacent books.
    // Uncovered: anywhere else.

pub(crate) fn calibration_missing(books: &[Decoded], slots: &[u64]) -> Option<u64>;
    // Some(slots[books.len()]) when fewer than the eight calibration books were
    // written: V7 names the missing slot and is INCONCLUSIVE.
```

`derive_offset` is the estimator that matters: `min(m) − one frame = 14.74 s`,
not `median(m) = 14.786`, which is one frame of arming lag too high. The test
uses run102's eight books' measured `m` values (§7's table) and asserts both the
value and that the naive median is *not* what comes out.

---

## 6. The derived RED per test, in one place

*This section is as measured at the tests-only head `83c948b0`: the lines are
that commit's, the filters have not changed, and the seams' own lines are in
§11. (The attribute enum was named `Sent` then and is `SentHow` now — §11.1.)*

All twelve are build-RED at this commit: the crate does not compile because the
names in §2 do not exist, so `cargo test` prints no test binary and no
`running 1 test` line — which the design's gate rule (§9) already says is a gate
failure, never a pass. What each test then asserts is listed so a stubbed
implementation can be measured against it rather than guessed at.

Commands: the orchestrator's, one per test, from `victory-7900xtx` —

```
CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib <filter> \
  --features diagnostics --target x86_64-pc-windows-msvc --profile diag --locked
```

The gate parses `running 1 test` **and** `1 passed`; a substring filter that
matches more than one path is a gate failure (both ledger tests share the
`the_ledger_` prefix, so the full path is the filter).

| # | full path | line | first missing name(s) | then asserts |
|---|---|---|---|---|
| 1 | `host::upcheck::tests::the_two_axes_cover_every_word_once` | `upcheck.rs:1392` | `standing` (`:1413`), `Sample`, `Cell`, `Standing`, `Sent`, `Taken`, `PendingCause` | 162 cases, the eight bucket counts exactly (16/8/8/4/4 in scope, 80 pending, 40 unmapped, 2 no-side), and no `(sent, taken)` combination moves a cell |
| 2 | `host::upcheck::tests::the_look_line_accounts_for_every_byte` | `:1464` | `in_scope_runs` (`:1476`), `account` (`:1488`), `LookPiece`, `Account` | `compared + pending + part_pending + no_card_side == carded`; a split piece leaves two runs and is compared once; `dispatches 3`, reference 4, ceiling 10, `hist [1,1,0,0,0,1]` |
| 3 | `host::upcheck::tests::sent_ever_sees_ranges_the_cap_dropped` | `:1510` | `piece_index` (`:1516`), `Knowns` (`:1539`), `Sent` | the copy's own grid (`piece_index(0x8000-span, 32768) == 1`); 129 pieces marked / 128 whole on a clipped copy; 2 048 marked on 128 MiB where the at-send cap looked at 1 024; `lost 129` when a small cap clears |
| 4 | `host::upcheck::tests::a_page_never_taken_is_scored_not_skipped` | `:1550` | `takenness` (`:1551`), `Taken`, `standing` (`:1559`) | `pages == 0` is `never-taken` **and** the word is scored `CARD-ONLY`, not put in a validity bucket |
| 5 | `host::upcheck::tests::the_ledger_gives_every_word_one_fate` | `:1570` | `fate` (`:1586`), `Before`, `Now`, `Fate`, `LookMap`, `ledger` (`:1597`) | ten fates, one per shape; each ambiguous shape takes the earlier fate; the ten-word map closes at `W1 = 10`, `fail-count 2`, line says `closes yes` / `identity_ok` |
| 6 | `host::upcheck::tests::the_ledger_refuses_a_drained_basis` | `:1617` | `MapStamp`, `LookMap`, `ledger`, `Join`, `Basis` | the map's own frame and length are the basis; a stamp of 99/5 over a 100/3 map gives `Basis::Drained`, `closes no`, `since frame 100` |
| 7 | `host::upcheck::tests::anchor_only_is_vanished` | `:1646` | `anchor_only`/`identity_ok` fields, `ledger` (`:1651`) | the residual is 6 and `vanished` is 6; drifting one fate by one still closes the sum and prints `MISMATCH` |
| 8 | `host::upcheck::tests::the_verdict_is_fail_first` | `:1673` | `verdict`, `Terms`, `Verdict` | all 32 cases partition; `fail > 0` with `appeared = 12 751 750` is still FAIL; a late-only cell and a failed gate are INCONCLUSIVE |
| 9 | `shadow::relay_tests::pending_is_dirty_union_sent` | `shadow.rs:1530` | `crate::host::upcheck::pending_ranges` (E0432, `:1522`), `Shadow::card_sent_now` / `card_pending_now` (E0599) | `pending` is the union `(0x1000, 0x3000)`; the sent run is covered (`:1545`); a copy with no card side has none |
| 10 | `faultbook::book_tests::the_first_record_of_a_book_is_not_its_first_frame` | `faultbook.rs:167` | `decode` (`:175`), `Decoded` | first/last frame is 1625/1664 from the first `Frame` record, not record 0; 43 records; no Frame → `None`; a cut record is ignored |
| 11 | `faultbook::book_tests::the_offset_comes_from_the_calibration_books` | `:196` | `derive_offset` (`:199`) | `min(m) − 1/30 = 14.7407 ± 0.005`, spread ≤ 0.05, and not the naive median 14.786; fewer than 8 books → `None` |
| 12 | `faultbook::book_tests::the_onset_frame_lies_in_a_book_window` | `:216` | `onset_frame` (`:220`), `Onset`, `calibration_missing` | 1060 → book 1, 1040 → book 0, 1041 → `ArmingFrame`, 900 → `Uncovered`; the 6836-6859 tail covers 6859 and not 6860; 7 calibration books → `Some(150)` |

Test 9's `pending_ranges` is imported at module scope (`shadow.rs:1521`), so the
E0432 fires even before the function bodies are type-checked; tests 1-8's errors
land in `host/upcheck.rs`, tests 10-12's in `faultbook.rs`.

---

## 7. What the design cites, at `83a98c9b`

Every symbol the design names was checked at master. Line numbers moved — the
design was written against `6d79d010`, and `master` has since taken T008c's
census/declaration plumbing (1 129 lines in `host.rs`, 3 232 in `watch.rs`) and
run108's relay-0 result. **The design's mechanisms all still exist**; only the
citations need the current numbers. (`shadow.rs`'s numbers below are of this
branch: the test added at `:1520-1552` shifts everything under it by 32 lines.
`host/upcheck.rs` and `faultbook.rs` are unchanged above their test modules,
which sit at the end of each file.)

| what | design (`6d79d010`) | `83a98c9b` |
|---|---|---|
| `look()`, the whole-piece dirty exclusion, the skipped-dispatch `card_sides()`, the `bytes` sum, `SHOWN`, the title `read_into` | `upcheck.rs:515`, `:526`, `:546`, `:574`, `:587`, `:608` | `:519`, `:530`, `:550`, `:578`, `:591`, `:612` |
| the look's test module | `:658-659` | `:662-663` |
| at-send cap / drain / drop | `:107`, `:162`, `:166-171` | `:107`, `:162`, `:166-172` |
| `record()` / `line()` / `at_rest` | `:157`, `:244`, `:447` | `:157`, `:244`, `:451` |
| `upcheck` module, its two `at_rest` call sites | `host.rs:4409`, `:6488-6490`, `:6494-6501` | `:4564`, `:6732`, `:6740-6743` |
| `torn` line printed only when nonzero | `host.rs:4336-4343` | `:4483-4489` |
| the fetch check is built only with `FETCH_CHECK` | `host.rs:5486` | `:5728` (`torn::on() && fetch…`), `relay_copy()` at `:5561` |
| `LANDINGS` (monotonic, two bumps) | `:100`, `:5877`, `:6331` | `:104`, `:6118-6119`, `:6573` |
| relay settle; `settling` cleared after merge/copy-back; submission lock | `:6199`, `:5781-5790`, `:6403` | `:6441` (`fn relay_wait` `:4176`), `:6023`/`:6030` with `settling` at `:6118-6119`, `:6645` |
| `card_dirty_now` / `card_sides` / `card_piece_of` / `written` / `id()` | `shadow.rs:7043`, `:7049`, `:7095`, `:6996-6998`, `:4128` | `:7176`, `:7182`, `:7228`, `:7129`, `:4173` |
| `piece_at`; `CARDED`; `carded()`; `carded_copies()` | `:3505`, `:539-551`, `:541-551`, `:1077` | `:3550`, `:531`, `:555`, `:1091` |
| `CARDED` is filled only with a card side | `:7978-7980`, `:8300-8302`, `:8196` | `:8124`, `:8341`, `:8447` |
| `merging`; `placed_copy`'s `.write()`; `card_merge_relay` | `:135-139`, `:7012`, `:7274-7287` | `:146`, `:7139`/`:7145`, `:7379` |
| host MB = buffers + window card + window mapped; the HUD's BVH subtraction | `:590-592`, `:447`, `:451-452` | `live_span_bytes` `:590`, `vram_breakdown` `:464`, the subtraction `:466-471` |
| `WINDOW_CARD_BYTES` / `WINDOW_MAPPED_BYTES` / `BY_ADDRESS_CARD_BYTES` | `:619`, `:759`, `:447` | `:735`, `:773`, `:461` |
| `Card::sent` pruning (`SentRuns::forget`) | `:844-845`, `:897-900` | `:858-860`, called at `:914` and `:950` |
| `watch::written_since` and its five `return raw` | `:227`, `:240/245/264/272/294` | `:227`, `:240/245/264/272/294` (unchanged) |
| `epoch_line` (diagnostics-gated) and the `epoch_tests` `journal()` | `:3131-3132`, `:13356/13361` | `:3736-3737`, `:15620/15625` |
| `torn::STATS` (3 today), `Check::new` | `torn.rs:43`, `:95` | `:43`, `:95` (unchanged) |
| fault books: `FRAMES`, slots, `BEGAN`, `note(Frame)` before the arm, close/write, arm | `faultbook.rs:80, 81+89, 85, 93, 95-100, 109-111` | `:80`, `:86-89`, `:85`, `:93`, `:94-100`, `:109-111` |
| 40-byte record; `frame()` at the end of the present | `faultbook.rs:44-51`, `queue.rs:1083/976` | `:42-51`, `:1083/976` |

### 7.1 Where the tree no longer matched the design's *claims* — all three fixed

Three were found; all three are fixed in this branch (§11), and each is recorded
here as it stood so the fix can be checked against the finding:

1. **§9's command set was narrower than the orchestrator's.** The design gave each
   fixture its own command with its own `--features`; the lane's gate always adds
   `--features diagnostics` and `--profile diag`. **Fixed** in the design: §9 now
   carries one normative sentence — every command in its table gains those flags
   and `--locked`, the env prefix unchanged — and this note's §6 lists the twelve
   filters under the lane's exact command. A `#[ignore]` GPU fixture would still
   need its own env vars; that is why this lane authors no GPU fixture (§8).
2. **The design's H1/H2 status text was one arm behind.** §10's table said H2 was
   "open"; run108 (`83a98c9b`, RELAY=0: divergence persisted 1.3 M → 27.1 M words
   over nine qualified looks) contradicts H2 for the mass. **Fixed** in the
   design: the H2 row reads *contradicted for the mass by run108*, the
   cell-to-hypothesis row for `CARD-ONLY/sent-whole` on **declared** pieces no
   longer says "consistent with H2" (it reads *no H label for the mass* —
   H3-through-an-undeclared-view-of-a-declared-buffer, or a merge/landing
   defect), and the paragraph under the table says the same. The
   pre-registration is unchanged — no test depends on the letter, only on the
   cell and the `declared` attribute.
3. **§5.2's grid claim was true in index, false in extent.** The design says the
   take note, the card compare and the upcheck piece "all use `start/PIECE + i`"
   so all three agree on which clipped piece a word is in. At master, `look()`
   enumerated `(0..len).step_by(PIECE)` — the copy's bytes cut at 0/64 KiB, *not*
   the copy's own pieces. For a copy whose `start` is not 64 KiB-aligned the
   **index agreed** (`card_piece_of(k·PIECE) == k`), but the **extent did not**:
   upcheck's piece 0 spanned 64 KiB of the copy, crossing a title-memory piece
   boundary, while `Shadow::piece(0)` clips it there. So a word in the second
   half of upcheck piece 0 carried card piece 1's take note and send bits.
   **Fixed** in `look()`: it now enumerates `shadow.pieces(0, len)` and
   dispatches `shadow.piece(i)`'s `(lo, hi)`, the clipped grid (§11.3). The
   non-aligned pin is `piece_index`'s in test 3; `look()`'s own use of it is
   device-only and is checked by the population closure when that wiring lands.

---

## 8. Decisions this lane takes, and what it refuses

- **F-b, the missing fate.** The design's ten fates have no term for a copy that
  stays in `CARDED` and returns `card_sides() == None`. It is expected zero (all
  three `carded(&shadow)` call sites are inside `if shadow.card.is_some()`,
  `shadow.rs:8124`, `:8341`, `:8447`), but "expected zero" and
  "cannot happen" are different claims and the closure's whole point is to check
  the first. It is folded into `GoneAbsent` — the word left the scored
  population — and printed as a `no-side` sub-count, so the ten-term identity
  stays exactly the design's ten terms. A nonzero `no-side` is already governed
  by V3's `no_card_side ≤ 5 %` of copies; if it ever appears in `gone_absent` it
  is visible rather than silent.
- **One dispatch a copy (§4.7) is not taken.** It is the owner's call (§12.2) and
  it changes the look's cost, not its result; F8 is therefore not authored. The
  split lists of §4.1c are authored (test 2), and they are the cost argument.
- **No GPU fixtures this round.** F1-F4 and C1-C2 need a device and a process of
  their own; the ledger's decision logic is pure, and a pure RED is the
  deterministic one the orchestrator can measure without a card. The print-line
  fixtures (F1, F3) are the production round's, against the line contract in §4.
- **`epoch_line`'s eight counters (Change 6) are out of this lane.** They are the
  collector's denominator, not the ledger's; nothing here depends on them. Test 9
  is the only `shadow.rs` change and it is the pending set, which the look reads.
- **The `carddirty`/`TOUCHED` path is not touched.** `card_dirty` at
  `shadow.rs:893` joins and hands the ranges on; the ledger reads what `record()`
  already receives (`upcheck.rs:160`) and adds no lock, no call site and no
  behaviour. §4.2's "no lock" proof is therefore still the design's, not this
  lane's to re-open.

---

## 9. What production must implement, in order

1. The pure seams of §2 (`standing`, `in_scope_runs`/`account`, `piece_index`/
   `Knowns`, `fate`/`ledger`/`verdict`) and the two `Shadow` accessors
   (`card_sent_now`, `card_pending_now`; `pending_ranges` beside them).
2. `look()` rewritten to dispatch the split runs and fill `Account`; the
   population line with its `closure … closes` witness; `LookMap` filled at the
   end of `look()` and drained at the next.
3. `record()` calling `Knowns::mark` before the cap, and `line()` printing the
   whole/part split and the dropped pieces.
4. The anchor join: the anchor map kept undrained, the confirm look printing both
   ledgers, `anchor_only`/`identity_ok`/`fail-count` on the line.
5. The fault-book decoder and V7's two halves (`decode`, `derive_offset`,
   `onset_frame`, `calibration_missing`).
6. `Terms` filled from the printed numbers and `verdict()` called — the ledger's
   own gate, so the instrument cannot pass on a drained basis.

## 10. Files

| file | change |
|---|---|
| `victory-7900xtx/crates/victory-gpu/src/host/upcheck.rs` | tests 1-8, in `mod tests` |
| `victory-7900xtx/crates/victory-gpu/src/shadow.rs` | test 9, in `mod relay_tests`; the `pending_ranges` import |
| `victory-7900xtx/crates/victory-gpu/src/faultbook.rs` | tests 10-12, in `mod book_tests` |
| `docs/knowledge-base/t017-ledger-instrument.md` | this note |
| `docs/knowledge-base/logs/2026-12-04-t017-ledger.md` | the lane log |

---

## 11. The production round

### 11.1 What is in the tree

| file | what landed |
|---|---|
| `host/upcheck.rs` | `pub(crate) mod instrument` (the whole contract of §2) + `pub(crate) use instrument::*;`, and `look()`'s piece loop rewritten (§11.3) |
| `shadow.rs` | `card_sent_now`, `card_pending_now`, `card_take`, `window_outside_bytes`; `Shadow::piece`/`pieces` widened to `pub(crate)` |
| `faultbook.rs` | `CALIBRATION_BOOKS`, `Decoded`, `decode`, `derive_offset`, `Onset`, `onset_frame`, `calibration_missing` |

The signatures are exactly those the tests call — the tests were not edited. The
seams sit in `instrument` so that one `#[allow(dead_code)]` covers what the print
wiring does not call yet; `pub(crate) use instrument::*;` is what makes the names
`upcheck`'s own, as the design says they are, and keeps `use super::*` in
`host::upcheck::tests` working unchanged.

**Three renames, all on the instrument's side: two direct collisions, one
ambiguous glob.**

- `upcheck`'s note record `Taken` (the `was`/`new` pair of a refresh,
  `upcheck.rs:97`) became `Noted`. `Taken` is now §4.4's attribute enum, which is
  the name the contract and the tests use. *A direct collision: `Taken` was
  defined in `upcheck`.*
- the per-copy `sent` record inside `instrument` is `Marks`, because `upcheck`
  already has a `Known` (the declared ranges and fetched frames of a copy,
  `upcheck.rs:277`). The tests name `Knowns`, not `Marks`, so nothing in the
  contract moved. *A direct collision too.*
- **the attribute enum is `SentHow`, because `host` has a `Sent`** (a
  submission's deferred work, `host.rs:3190`). This one is subtler than the other
  two: `upcheck` says `use super::*` (`upcheck.rs:28`), so `host::Sent` is in
  scope here, and `pub(crate) use instrument::*;` is a second glob — a name two
  globs provide is **ambiguous** (E0659), not shadowed, and every `Sent::Whole`
  in the tests failed to resolve. Local definitions beat glob imports; a
  re-export does not. The sweep is now against the parent's whole namespace
  (§11.6), not just `upcheck`'s own definitions, and `SentHow` is the only name
  the instrument yields.

**`PendingCause::Sent` is a variant of its own enum and is untouched — but the
first attempt at this rename moved its *declaration*.** The variant is a bare
identifier inside `enum PendingCause { Dirty, Sent }`, so a token rename over the
file rewrote it to `SentHow` while every use (`PendingCause::Sent`) was protected:
the enum declared a variant nobody named. Restored at `:759`; the sweep below is
why it cannot happen again. **A type rename must not be a token rename**: a
variant is only ever reached as `Enum::Variant`, and the enum body is not that.

### 11.2 What is deliberately not wired yet

The seams are the instrument's decision logic; the print wiring is the next
round, and nothing here changes the production path (every caller is still
inside `if upcheck::on()`, and only `look()`'s grid is touched):

- the population line, `Account`'s fill and its `closure … closes` print;
- `Knowns` filled from `record()`'s `dirty` list before the at-send cap, and
  `line()`'s whole/part split;
- `LookMap` filled at the end of `look()`, the anchor map, and both ledger
  prints;
- `Terms` filled from the printed numbers and `verdict()` called;
- `faultbook`'s V7 engine called by a harness (it has no caller in the layer:
  V7 runs over the preserved books after the run);
- Change 6's eight collector counters (`watch.rs`), which are not the ledger's.

Until then the new items are reachable from the tests only, so the diagnostics
build reports unused-item warnings for the ones nothing calls (the pattern the
tree already uses elsewhere is `#[cfg_attr(not(test), allow(dead_code))]`; the
`instrument` module carries one `#[allow(dead_code)]`). Warnings are not denied
in this crate (`unused_must_use` aside), so this does not gate anything.

### 11.3 `look()`'s grid, before and after

```rust
// before: the copy's bytes cut at 0 / 64 KiB
for at in (0..len).step_by(PIECE) {
    let n = PIECE.min(len - at);
    if !dirty.iter().any(|&(a, b)| a < at + n && b > at) { pieces.push((shadow.clone(), at, n)); }
}
// after: the copy's own pieces, clipped at both ends when its start is not aligned
for i in shadow.pieces(0, len) {
    let (at, end) = shadow.piece(i);
    let end = end.min(len);
    if at >= end { continue; }
    let n = end - at;
    if !dirty.iter().any(|&(a, b)| a < end && b > at) { pieces.push((shadow.clone(), at, n)); }
}
```

The bytes compared are the same, so the fixtures' word counts (`Some(16)`,
`Some(0)`) are unchanged; what changes is that the piece whose answer is written at
`i * ANSWER` is now the same 64 KiB cell the take note (`copied.pages`) and the
card's compare (`card_piece_of`) name — for a non-aligned copy that is the whole
point of the change. The cut is clamped to `len & !3` so no dispatch reads past
the copy.

### 11.4 The mutation controls

Each is one line, and each is killed by a named assertion. They are for the four
behavioural pins the build-RED could not reach (the grid, the basis, the identity,
the trichotomy, the offset, the fate order).

| test | one-line mutation | killed at |
|---|---|---|
| 3, the piece grid | `upcheck.rs:961`: `(start + at) / PIECE - start / PIECE` → `at / PIECE` | `upcheck.rs:2242` — `piece_index(span, 32768)` is 0, not 1 |
| 5, the fates | `upcheck.rs:1186`: `cell == before.cell` → `cell != before.cell` | `upcheck.rs:2319` — a word still in CARD-ONLY reads `Moved`, not `Persisted` |
| 6, the basis | `upcheck.rs:1337`: `basis: if claimed.frame == map.frame && claimed.words == w1 { Basis::Own } else { Basis::Drained }` → `basis: Basis::Own` | `upcheck.rs:2357` — `drained.basis` is `Own` |
| 7, the identity | `upcheck.rs:1252`: drop `&& self.anchor_only == self.fates[Fate::Vanished as usize]` | `upcheck.rs:2390` — the drifted ledger reports `identity_ok` |
| 8, FAIL first | `upcheck.rs:1376`: `if t.persisted + t.moved > 0` → `if t.persisted + t.moved > 0 && t.appeared == 0` | `upcheck.rs:2426` — the 88 %-appeared case reads INCONCLUSIVE |
| 11, the offset | `faultbook.rs:192`: `Some((min - frame, tight.1 - tight.0))` → `Some((min, tight.1 - tight.0))` | `faultbook.rs:329` — 14.774 is one frame high |

The `min - frame` mutation is the estimator's own correction; a median instead of
a minimum (`let min = m[m.len() / 2];`) is killed by the same assertion.

### 11.5 The namespace and variant sweeps (and why `Sent` was missed)

The first sweep compared the instrument's names with `upcheck`'s own top-level
definitions, and with `host`'s top-level definitions — which is why `Taken` and
`Known` were caught. It missed the path the compiler found because the collision
is **glob against glob**: `upcheck` has `use super::*` (so every name in `host`'s
namespace is in scope) *and* `pub(crate) use instrument::*;`, and a name both
globs provide is ambiguous rather than shadowed. Only `Sent` was in both.

The sweep as re-run, over the instrument's 33 public names:

| namespace searched | collisions |
|---|---|
| `host.rs`'s top-level items (`struct`/`enum`/`fn`/`const`/`static`/`type`/`trait`/`mod`, all visibilities) | `Sent` → `struct Sent`, `host.rs:3190` |
| `host.rs`'s `use` bindings (private ones included, because `use super::*` reaches them) | none |
| `upcheck`'s own top-level items and `use` bindings | none |

Names checked: `Cell`, `SentHow`, `Taken`, `PendingCause`, `Standing`, `Sample`,
`LookPiece`, `Account`, `BitSet`, `Marks`, `Knowns`, `Join`, `Before`, `Now`,
`Fate`, `MapStamp`, `LookMap`, `Basis`, `Ledger`, `Verdict`, `Terms`, `MAXSPLIT`,
`FATES`, `KNOWN_CAP`, `standing`, `takenness`, `in_scope_runs`, `account`,
`piece_index`, `pending_ranges`, `fate`, `ledger`, `verdict`. Every one is unique
in `host`'s and `upcheck`'s namespaces after the three renames. The rule this
leaves: **check the parent's namespace, not just the module's own** — a re-export
into a module that globs its parent is a collision waiting for the next name.

And the second sweep, over **variant names**, after the first rename left
`PendingCause` declaring `SentHow` while four uses said `Sent`: every
`Enum::Variant` in `upcheck.rs` and `faultbook.rs` was checked against its enum's
declaration, and every declared variant checked for a use.

| enum | declared = used |
|---|---|
| `Cell` | CardOnly, CpuOnly, Neither |
| `SentHow` | Whole, Part, Never |
| `Taken` | Taken, NeverTaken |
| `PendingCause` | Dirty, **Sent** |
| `Standing` | NoCardSide, Pending, Unmapped, Same, TitleMoved, In |
| `Join` | Previous, Anchor |
| `Fate` | the ten, in order |
| `Basis` | Own, Drained |
| `Verdict` | Fail, Inconclusive, Pass |
| `Onset` (`faultbook`) | Covered, ArmingFrame, Uncovered |

No use names an undeclared variant and no declaration is unreachable. The rule
this leaves beside the type one: **a type rename is not a token rename** — the
variants inside the enum body are bare identifiers, and only `Type::Variant` is a
use.

### 11.6 The MAXSPLIT boundary, and the fixture that got it wrong

GREEN at `ab301d85` failed one test, `the_look_line_accounts_for_every_byte` at
`upcheck.rs:2209` (`left: Some(4), right: Some(5)`), on the assertion that four
pending runs leave five in-scope runs. **The fixture was wrong; production is
right.** `MAXSPLIT` bounds *pending* runs, and the in-scope count is
`pending + 1` only when no pending run touches either end of the piece: the
fixture's four runs began at offset 0, so the first excluded run was adjacent to
the piece's start and the split was four runs, not five. The fix is the fixture
(`upcheck.rs:2211-2215` now uses four *interior* runs:
`(4096, 8192), (16384, 20480), (24576, 28672), (32768, 36864)`), and the
assertion stays `Some(5)` — it was not weakened. Four runs at the ends of the
piece leave fewer, and `MAXSPLIT + 1` remains an upper bound on the dispatch
ceiling, never an equality.

The design's own parenthetical now says so (§4.1c: "provided none of them
touches a piece's end").

### 11.7 Test lines at this head

The filters are unchanged (§6). The tests moved down by the `instrument` module:
`the_two_axes_cover_every_word_once` `:2118`, `the_look_line_accounts_for_every_byte`
`:2190`, `sent_ever_sees_ranges_the_cap_dropped` `:2236`,
`a_page_never_taken_is_scored_not_skipped` `:2276`,
`the_ledger_gives_every_word_one_fate` `:2296`,
`the_ledger_refuses_a_drained_basis` `:2343`, `anchor_only_is_vanished` `:2372`,
`the_verdict_is_fail_first` `:2399`; `pending_is_dirty_union_sent`
`shadow.rs:1543`; `the_first_record_of_a_book_is_not_its_first_frame`
`faultbook.rs:295`, `the_offset_comes_from_the_calibration_books` `:324`,
`the_onset_frame_lies_in_a_book_window` `:344`.

**Expected shape per module filter — measured at `ab301d85`, not guessed:**

| filter | matched | run | ignored | shape |
|---|---|---|---|---|
| `host::upcheck::tests::the_` | 7 | 5 | 2 | `5 passed, 0 failed, 2 ignored` |
| `shadow::relay_tests::pending_is` | 1 | 1 | 0 | `1 passed` |
| `faultbook::book_tests::the_` | 3 | 3 | 0 | `3 passed` |

The two `#[ignore]` matches under `the_` are **not** the ledger's:
`the_tail_piece_of_an_odd_copy_is_fetched_whole` (`upcheck.rs:1561`) and
`the_check_finds_an_undeclared_write_undone` (`:1597`) — process fixtures that
want `VICTORY_RELAY=2 VICTORY_RELAY_COPY=1` (the second also
`VICTORY_FETCH_CHECK=1`) and a `--test-threads=1` process of their own, as §9's
C1 row says. With `the_` as the filter they are *selected and skipped*, so the
line reads `2 ignored`; a gate that expects `8 passed` there is wrong. The
twelve filters of §6 match one test each and no ignore.