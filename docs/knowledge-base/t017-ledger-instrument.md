# T017 — the run107 per-cell ledger: contract, seams, and the tests that pin it

Lane: `leotux-t017-ledger`, worktree `worktrees/t017-ledger`, base **master `83a98c9b`**
(the run108-relay0 commit). Owns the instrument **run107** of
`run-dirs/fleet/run102-instrument-design.md` (1 597 lines, closed PASS after four
verdicts) — read as the specification, not as advice. This note is the bridge
between that design and the code: it fixes the pure seams the production round
implements, and it records where the design's citations no longer hold at
`83a98c9b`.

State: **`production-ready`**. Three rounds, all in this branch: the contract and
twelve deterministic regression tests (`83c948b0`, measured RED: 201 unresolved
names, `run-dirs/review-gates/t017-ledger/tests-red-83c948b0.log`), then the
seams themselves (§11), then the verifier's nine (§12), and then the merge
round's three findings and seven cosmetics (§13). No `cargo`, no Wine, no game in
any round: the orchestrator measures every gate. §6 records the RED as it was
measured at the tests-only head; §11 is what the tree has now; §13 is what the
last round changed about *what `Terms` is built from*.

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
The test module is `host::upcheck::tests`, so every path is
`host::upcheck::tests::…`.

Every item carries `#[cfg_attr(not(test), allow(dead_code))]`: "this exists for
the wiring, which is the next round". A production build is therefore quiet
about the seams and still warns about anything nobody declared.

### 2.1 The cell and its attributes (§4.4)

```rust
pub(crate) const MAXSPLIT: usize = 4;

enum Cell  { CardOnly, CpuOnly, Neither }          // + name()
enum SentHow { Whole, Part, Never }                // + name(); `SentHow`, not `Sent` (§11.1)
enum Taken { Taken, NeverTaken }                    // + name()
enum PendingCause { Dirty, Sent }                   // + name()
enum Standing { NoCardSide, Pending(PendingCause), Unmapped, Same, TitleMoved, In(Cell) }

struct Sample { card: u32, cpu: u32, title: u32, title_again: u32, card_side: bool, pending: Option<PendingCause>, mapped: bool }
fn standing(s: Sample) -> Standing;
fn takenness(take: u64) -> Taken;
```

`standing` is §4.4's decision list, first match wins: no card side → pending →
unmapped → `card == cpu` (`Same`) → `title == cpu` (`CARD-ONLY`) → `title == card`
(`CPU-ONLY`) → the two title reads disagree (`TitleMoved`) → `Neither`. `sent` and
`taken` are attributes, never tests: no combination of them moves a cell (test 1
asserts it over all 162 cases).

### 2.2 The population and its closure (§4.1)

```rust
struct LookPiece { len: usize, card_side: bool, skipped: bool, dirty: Vec<(usize, usize)>, sent: Vec<(usize, usize)> }

struct Account {
    carded: u64,
    compared: u64,          // dispatched bytes only
    dispatch_skipped: u64,  // a piece whose card_sides() was None at the dispatch
    skipped_pieces: u64,
    pending_dirty: u64, pending_sent: u64, part_pending: u64, no_card_side: u64,
    in_pieces: u64, dispatches: u64,
    hist: [u64; 6],         // 0..4, 5+ pending runs per card-side piece
}

impl Account {
    fn pending(&self) -> u64;             // dirty + sent
    fn closes(&self) -> bool;             // the design's four-term witness
    fn balances(&self) -> bool;           // the same with `dispatch_skipped` as a fifth term
    fn dispatch_reference(&self) -> u64;  // 2 × in_pieces — a cost bound, never a gate
    fn dispatch_ceiling(&self) -> u64;    // (MAXSPLIT + 1) × in_pieces — an upper bound
}

fn in_scope_runs(piece: (usize, usize), pending: &[(usize, usize)]) -> Option<Vec<(usize, usize)>>;
fn account(pieces: impl IntoIterator<Item = LookPiece>) -> Account;
```

`closes()` is §4.1c's printed identity: `compared + pending + part_pending +
no_card_side == carded`. A **skipped dispatch is in none of those four**, so it
breaks the witness — that is the gate — and `dispatch_skipped`/`skipped_pieces`
are the diagnosis. `balances()` adds it as a fifth term and holds for any input,
which is what proves nothing was dropped twice or not at all (`compared` never
claims a byte nobody dispatched).

The split gate is evaluated **first**: a piece with more than `MAXSPLIT` pending
runs is `part_pending` whatever else it is, so a *skipped* piece of that shape is
counted in `part_pending` (and `hist[5]`) and in neither `dispatch_skipped` nor
`skipped_pieces`. Its bytes are still in exactly one term, `balances()` still
holds, and the histogram — not the skip count — is where that piece shows. That
is a deliberate consequence of the order, not an omission, and `account()` says
so at the branch.

`in_scope_runs` subtracts the pending union from the piece and returns `None`
when more than `MAXSPLIT` pending runs remain (excluded whole, `part_pending`).
The excluded bytes are split by cause **at the byte**: the dirty share is the
intersection with the joined dirty list, so a run that is half dirty is half
`pending_dirty`, half `pending_sent` (C2).

### 2.3 `sent_ever`, and its two epochs (§4.3, §4.5)

```rust
fn piece_index(span: (u64, u64), at: usize) -> usize;      // the copy's own grid, not at/PIECE
fn pending_ranges(dirty: &[(usize, usize)], sent: &[(usize, usize)]) -> Vec<(usize, usize)>;

struct BitSet { .. }                 // set_range/get/count
struct Marks { any, whole, anchor_any, anchor_whole: BitSet }
const KNOWN_CAP: usize = 16 << 20;   // copy-pieces: four bitsets, 8 MiB

struct Knowns { map: BTreeMap<u64, Marks>, lost: u64, cap: usize }
impl Knowns {
    fn new(cap: usize) -> Knowns;  fn default() -> Knowns;   // KNOWN_CAP
    fn mark(&mut self, id: u64, span: (u64, u64), ranges: &[(usize, usize)]);  // both epochs
    fn sent(&self, id: u64, piece: usize) -> SentHow;        // the look epoch
    fn anchor(&self, id: u64, piece: usize) -> SentHow;      // the anchor epoch
    fn clear_look(&mut self);      // after a look's join has read that epoch
    fn clear_anchor(&mut self);    // when the anchor look completes
    fn prune(&mut self, live: impl Fn(u64) -> bool);         // follows CARDED
}
```

The epochs are windows, not totals: `clear_look` **after** each look's join has
read the look epoch (clear it first and the join reads an empty window, so every
send disappears and every repair reads as a landing) and `clear_anchor` when the
anchor completes. That is what makes §4.5's
`repaired`/`vanished` split honest — a word a **landing** repaired between the
looks has no send in the window and is `vanished`; a cumulative bit would file it
`repaired` and turn the landing's INCONCLUSIVE into a PASS (test 14).

### 2.4 The ledger (§4.5)

```rust
struct Before { id: u64, piece: u32, word: u32, cell: Cell, sent: SentHow, take: u64, late: bool }
struct Now { carded: bool, mapped: bool, take: u64, part_pending: bool, pending: Option<PendingCause>, sent: bool, standing: Standing }
enum Fate { GoneAbsent, Unmapped, LeftNever, LeftPartPending, LeftPending, Repaired, TitleMoved, Persisted, Moved, Vanished }
const FATES: usize = 10;
fn fate(before: &Before, now: &Now) -> Fate;

struct Run { word: u32, words: u32, cell: Cell, sent: SentHow, take: u64, late: bool }
struct PieceCells { id: u64, piece: u32, runs: Vec<Run> }
struct LookMap { frame: u64, pieces: Vec<PieceCells>, words: u64 }
impl LookMap { fn add(&mut self, before: Before); fn len(&self) -> u64; fn is_empty(&self) -> bool;
               fn iter(&self) -> impl Iterator<Item = Before> + '_; fn runs(&self) -> usize; }

struct MapStamp { frame: u64, words: u64 }
enum Basis { Own, Drained }
struct LookFacts { in_cell: u64, in_cell_late: u64, sent_mb: u64, sent_ranges: u64, pending_words: u64 }

struct Ledger { join, since_frame, w1, basis, fates: [u64; FATES], persisted_late, moved_late,
                appeared, appeared_late, in_cell_late, anchor_only, no_side, population_ok,
                sent_mb, sent_ranges, pending_words }
impl Ledger { fn scored(&self)->u64; fn closes(&self)->bool; fn fail_count(&self)->u64;
              fn identity_ok(&self)->bool; fn line(&self)->String; }

fn ledger(join: Join, map: &LookMap, claimed: MapStamp, now: impl Fn(&Before) -> Now, facts: LookFacts) -> Ledger;
```

**`LookMap` is compact, not dense.** `Before` is 40 bytes a word, so a dense
previous map at run102's last look (42 663 936 words) is ~1.7 GB against a game
already near 12 GB RSS. The map stores `Run`s: words of a piece that share a
cell, the send attribute, the take note and the late bit. A run is 24 bytes and
covers every word the cell holds, so the anchor's 365 differing pieces are a few
hundred runs (tens of KiB) and the last look's 2 604 pieces are a few hundred
KiB. `add()` coalesces as words arrive in piece-then-word order, which is how
`look()` enumerates a copy; `iter()` expands them back, so the join itself is
still O(W1) but its memory is not.

`fate` is §4.5's list, first match wins (ten terms, order = disjointness). The
`no_side` fold of §8 is a sub-count of `gone_absent` and is given to the verdict.

`appeared = in_cell − (persisted + moved)`, and it is only a number if the look
counted at least what the join kept: `population_ok` is `in_cell ≥ kept`,
`in_cell_late ≥ kept_late` and `in_cell_late ≤ in_cell`. Without it an
under-count saturates to `appeared 0` and buys a PASS (test 15).

### 2.5 The verdict (§10)

```rust
enum Verdict { Fail, Inconclusive, Pass }
struct Terms {
    gates_ok: bool,
    persisted: u64, moved: u64,          // late-excluded, built by Terms::of
    appeared: u64, anchor_only: u64, late_cell: u64,   // late_cell = the ledger's in_cell_late
    persisted_late: u64, moved_late: u64, late_split_ok: bool,   // carried, and its reading (V4)
    basis: Basis, closes: bool, identity_ok: bool, population_ok: bool,
    no_side: u64, sent_ever_lost: u64,
}
impl Terms { fn of(ledger: &Ledger, gates_ok: bool, knowns: &Knowns) -> Terms; }
fn verdict(t: &Terms) -> Verdict;
```

`Terms::of` is the only way the wiring should build it: every ledger fact is
taken from the ledger, and `sent_ever_lost` from the `Knowns` the marks were
made in, so a caller cannot forget the T036 basis, the identity, the population,
the late split or the no-side count. The **only** argument that is still the
caller's word is `gates_ok` — V1-V7 pass is decided by a harness, not by a look.
`verdict` then refuses **itself**:

1. `!gates_ok` → INCONCLUSIVE;
2. `basis != Own || !closes || !identity_ok || !population_ok || !late_split_ok` → INCONCLUSIVE;
3. `sent_ever_lost > 0 || no_side > 0` → INCONCLUSIVE;
4. `persisted + moved ≥ 1` → FAIL;
5. `appeared > 0 || anchor_only > 0 || late_cell > 0` → INCONCLUSIVE;
6. otherwise → PASS.

Line 2 is the T036 guard **in the instrument**, not in the caller (S1): a
`Basis::Drained` ledger cannot reach a PASS even if a caller passes
`gates_ok: true`. Test 13 asserts that through `verdict` itself, for the drained
basis, a broken identity, a lost mark, a no-side word and an under-counted
population — and, since S-A, for an anchor ledger carrying late words.

Two of those terms were caller parameters until S-A, which is the same hole with
other names. A wiring that passes `late_cell: 0` and `sent_ever_lost: 0` was able
to reach PASS on a ledger whose late split was nonzero (the late exclusion
empties the FAIL set, so `persisted + moved` reads 0). The lost count matters in
the same way and is the sharper case: the cap's lost marks zero every `sent` bit,
so a word a send repaired is filed `vanished` — with its residual beside it, so
`identity_ok` still holds. A ledger whose words have left the population is then
PASS-clean with nothing to show the loss; a ledger with repairs in it refuses on
the residual, but for the wrong reason (a layer that vanished, not an instrument
that lost its marks). Both are now read: the split from the ledger, the lost
count from `&Knowns`. `late_split_ok` is **join-scoped** —
V4 requires the zero on the anchor join, where a late copy has no anchor words at
all, and the split's attributable form is the previous→current ledger, so it is
not a fault there. `late_cell` is the ledger's own `in_cell_late`, so no caller
can omit a late cell either.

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
mismatch is printed rather than assumed away. Since the verifier's S1 it is the
**verdict** that refuses, not the caller: `Terms::of` copies `basis`, `closes`,
`identity_ok`, `population_ok`, `no_side` and `sent_ever_lost` out of the ledger,
and `verdict` returns INCONCLUSIVE on any of them before it looks at
`persisted`/`moved` (§2.5). A run cannot reach PASS by a caller passing
`gates_ok: true` past a drained map. It also carries the design's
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

The seams sit in `instrument`, and each item carries its own
`#[cfg_attr(not(test), allow(dead_code))]` — "this exists for the wiring, which is
the next round" — so the diagnostics build is quiet about the seams and still
warns about anything nobody declared. (C5 removed the one module-level
`#[allow(dead_code)]` that used to hide exactly that; there is no module-level
allow in `upcheck.rs` today, and nothing here may add one.) `pub(crate) use
instrument::*;` is what makes the names `upcheck`'s own, as the design says they
are, and keeps `use super::*` in `host::upcheck::tests` working unchanged.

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
tree already uses elsewhere is `#[cfg_attr(not(test), allow(dead_code))]`, one
per item — the `instrument` module carries no blanket `#[allow(dead_code)]`, C5
took it out). `shadow.rs`'s two new accessors are the same case and carry the
same attribute: `card_take` is `look()`'s `Before.take` and `window_outside_bytes`
is the population print's `windows outside this population` term, and neither has
a caller until the wiring lands. Warnings are not denied in this crate
(`unused_must_use` aside), so this does not gate anything.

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

Each is one line, and each is killed by a named assertion. They are for the
behavioural pins the build-RED could not reach (the grid, the basis, the
identity, the trichotomy, the offset, the fate order). **The eleven measured
controls — these six plus `s1basis`, `s8pop`, `epochs`, `skipped` and `slotmap` —
are in `run-dirs/review-gates/t017-ledger/mutations2.log`**, each with `EXIT=101`
(one test killed, nothing else); that log is the record, this table is the summary.

| test | one-line mutation | killed at |
|---|---|---|
| 3, the piece grid | `upcheck.rs:1038`: `(start + at) / PIECE - start / PIECE` → `at / PIECE` | `upcheck.rs:2674` — `piece_index(span, 32768)` is 0, not 1 |
| 5, the fates | `upcheck.rs:1333`: `cell == before.cell` → `cell != before.cell` | `upcheck.rs:2744` — the `Persisted` case reads `Moved` in the order loop |
| 6, the basis | `upcheck.rs:1649`: `basis: if … { Basis::Own } else { Basis::Drained }` → `basis: Basis::Own` | `upcheck.rs:2825` — `drained.basis` is `Own` |
| 7, the identity | `upcheck.rs:1555`: drop `&& self.anchor_only == self.fates[Fate::Vanished as usize]` | `upcheck.rs:2858` — the drifted ledger reports `identity_ok` |
| 8, FAIL first | `upcheck.rs:1768`: `if t.persisted + t.moved > 0` → `… && t.appeared == 0` | `upcheck.rs:2898` — the 88 %-appeared case reads INCONCLUSIVE |
| 11, the offset | `faultbook.rs:195`: `Some((min - frame, …))` → `Some((min, …))` | `faultbook.rs:346` — 14.774 is one frame high |

The `min - frame` mutation is the estimator's own correction; a median instead of
a minimum (`let min = m[m.len() / 2];`) is killed by the same assertion.

**This round's three pins are new and their gate has not been run** (the lane
runs no cargo; the orchestrator measures). Their mutations, with the line each is
expected to be killed at in this head:

| pin | one-line mutation | expected kill |
|---|---|---|
| S-B, `LookMap`'s coalescer | `upcheck.rs:1394`: delete `&& run.cell == before.cell` (or any one of the five) | `upcheck.rs:2794` — the word whose only change is that attribute reads one run, not two |
| S-A, the anchor late split | `upcheck.rs:1740`: `… \|\| persisted_late + moved_late == 0` → `true` | `upcheck.rs:2979` — the anchor ledger's split reads `ok` |
| S-A, the lost count | `upcheck.rs:1746`: `sent_ever_lost: knowns.lost` → `sent_ever_lost: 0` | `upcheck.rs:2960` — the PASS-clean ledger PASSes with marks lost |

Each of the three is the *instrument* refusing a shape its caller used to be able
to declare clean, so a control that survives is worth more attention than one
that kills: it would mean the fixture, not the gate, is what refuses.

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
| `Onset` (`faultbook`) | Covered, ArmingFrame, Gap, Uncovered |

No use names an undeclared variant and no declaration is unreachable. The rule
this leaves beside the type one: **a type rename is not a token rename** — the
variants inside the enum body are bare identifiers, and only `Type::Variant` is a
use.

### 11.6 The MAXSPLIT boundary, and the fixture that got it wrong

GREEN at `ab301d85` failed one test, `the_look_line_accounts_for_every_byte` at
`upcheck.rs:2209` (then; `:2545` is the test now) (`left: Some(4), right: Some(5)`), on the assertion that four
pending runs leave five in-scope runs. **The fixture was wrong; production is
right.** `MAXSPLIT` bounds *pending* runs, and the in-scope count is
`pending + 1` only when no pending run touches either end of the piece: the
fixture's four runs began at offset 0, so the first excluded run was adjacent to
the piece's start and the split was four runs, not five. The fix is the fixture
(`upcheck.rs:2575-2579` now uses four *interior* runs:
`(4096, 8192), (16384, 20480), (24576, 28672), (32768, 36864)`), and the
assertion stays `Some(5)` — it was not weakened. Four runs at the ends of the
piece leave fewer, and `MAXSPLIT + 1` remains an upper bound on the dispatch
ceiling, never an equality.

The design's own parenthetical now says so (§4.1c: "provided none of them
touches a piece's end").

### 11.7 Test lines and shapes at this head

The filters' *names* are unchanged; three new ones were added (S1, S4, S8 →
§12), so there are **fifteen** ordinary tests in the lane, not twelve.

`host::upcheck::tests`: `the_two_axes_cover_every_word_once` `:2523`,
`the_look_line_accounts_for_every_byte` `:2594`,
`sent_ever_sees_ranges_the_cap_dropped` `:2668`,
`a_page_never_taken_is_scored_not_skipped` `:2708`,
`the_ledger_gives_every_word_one_fate` `:2728`,
`the_ledger_refuses_a_drained_basis` `:2810`,
`anchor_only_is_vanished` `:2839`, `the_verdict_is_fail_first` `:2867`,
`the_verdict_refuses_what_the_ledger_knows` `:2924`,
`the_anchor_epoch_is_not_the_look_epoch` `:3005`,
`appeared_cannot_be_bought_by_an_under_count` `:3043`.
`shadow::relay_tests::pending_is_dirty_union_sent` `shadow.rs:1545`
(`:1543` plus the two-line attribute `card_take` took above it).
`faultbook::book_tests`: `the_first_record_of_a_book_is_not_its_first_frame`
`:312`, `the_offset_comes_from_the_calibration_books` `:341`,
`the_onset_frame_lies_in_a_book_window` `:369`.

The earlier figures in this section were the `5a06f84d` head's; the three
findings of the merge round moved the ledger's tests again (`upcheck.rs` only —
`shadow.rs` moved by its two annotations, `faultbook.rs` not at all).

**How the fifteen were measured, and why composition is the honest word
(C-e).** Two green logs exist and **neither ran all fifteen**:
`green-b9aced7f.log` ran `the_` (7 + 2 ignored), then `sent_ever_sees…`,
`a_page_never_taken…` and `anchor_only_is_vanished` by name, shadow 1 and
faultbook 3 — and one faultbook test failed, so it is 13 of 15 with
`appeared_cannot…` not run; `green-5a06f84d.log` ran `the_`, then
`appeared_cannot…`, `the_verdict_refuses…` and `the_anchor_epoch…` by name (two
of those three already inside `the_`), shadow 1 and faultbook 3 — 13 of 15, with
`sent_ever_sees…` and `a_page_never_taken…` not run. The by-name lists are the
gap in both: the four tests that do **not** start with `the_` are
`sent_ever_sees_ranges_the_cap_dropped`, `a_page_never_taken_is_scored_not_skipped`,
`anchor_only_is_vanished` and `appeared_cannot_be_bought_by_an_under_count`, and
each log ran three of them.

Between the two, all fifteen have been measured green: `upcheck.rs` and
`shadow.rs` are byte-identical at `b9aced7f` and `5a06f84d` (`git diff --stat
b9aced7f 5a06f84d` touches `faultbook.rs` and the two docs only), so the ten
upcheck tests and the one shadow test that `b9aced7f` ran stand for `5a06f84d`,
whose own run adds the missing `appeared_cannot…` and the three faultbook tests.
**The gate to run is the seven-row table below** — `the_`, the four by name,
shadow, `faultbook::the_` — which is what makes the composition unnecessary; the
merge round's edits then need their own run, because the fifteen's *lines* and
two of their fixtures changed.

| filter | matched | run | ignored | shape |
|---|---|---|---|---|
| `host::upcheck::tests::the_` | 9 | 7 | 2 | `7 passed, 0 failed, 2 ignored` |
| `host::upcheck::tests::sent_ever_sees_ranges_the_cap_dropped` | 1 | 1 | 0 | `1 passed` |
| `host::upcheck::tests::a_page_never_taken_is_scored_not_skipped` | 1 | 1 | 0 | `1 passed` |
| `host::upcheck::tests::anchor_only_is_vanished` | 1 | 1 | 0 | `1 passed` |
| `host::upcheck::tests::appeared_cannot_be_bought_by_an_under_count` | 1 | 1 | 0 | `1 passed` |
| `shadow::relay_tests::pending_is_dirty_union_sent` | 1 | 1 | 0 | `1 passed` |
| `faultbook::book_tests::the_` | 3 | 3 | 0 | `3 passed` |

Seven runs, fifteen ordinary tests. The fourth by-name test matters: it does not
begin with `the_`, so a gate that runs `the_` plus three by name leaves S8
untested and reads green by absence.

The two `#[ignore]` matches under `the_` are **not** the lane's:
`the_tail_piece_of_an_odd_copy_is_fetched_whole` and
`the_check_finds_an_undeclared_write_undone` — process fixtures that want
`VICTORY_RELAY=2 VICTORY_RELAY_COPY=1` (the second also `VICTORY_FETCH_CHECK=1`)
and `--test-threads=1`, per design §9's C1 row. `the_` selects and skips them, so
the line reads `2 ignored`; the fifteen per-test filters of §6 each match one
test and no ignore.

---

## 12. The verifier's nine, and the cosmetics

PASS WITH NOTES at `965eda60`; this round closes every note. The lane stays in
the branch until a verifier sees it clean.

| # | what was wrong | what changed | pinned by |
|---|---|---|---|
| **S1** | `verdict` could not see the basis, the identity or `sent_ever_lost`: a `Basis::Drained` ledger reached PASS unless the caller ANDed it in — so "cannot pass on a drained basis" was false | `Terms` carries `basis`/`closes`/`identity_ok`/`population_ok`/`no_side`/`sent_ever_lost`, built by `Terms::of(&Ledger, …)`; `verdict` returns INCONCLUSIVE on each, before FAIL | test 13 `the_verdict_refuses_what_the_ledger_knows` |
| **S2** | `Ledger.no_side` was computed and never read: a nonzero F-b count was filed `gone_absent` and PASS-compatible | printed as `(N without a card side)` after `gone with their copies`; `verdict` refuses `no_side > 0` | tests 5, 13 |
| **S3** | `Account` could not represent a skipped dispatch: `compared` counted every card-side piece even where `card_sides()` was `None` | `LookPiece.skipped`, `Account.dispatch_skipped`/`skipped_pieces`, `compared` excludes them, `balances()` as the five-term invariant; a nonzero skipped byte breaks `closes()` by design | test 2 |
| **S4** | `Knowns` had no lifecycle: no prune to `CARDED`, no look-epoch clear, `anchor_*` written and never read | `clear_look`, `clear_anchor`, `anchor()`, `prune()`, `Default` from `KNOWN_CAP`; the anchor epoch is the window after the anchor look | test 14 `the_anchor_epoch_is_not_the_look_epoch` (vanished vs repaired) |
| **S5** | `calibration_missing` named the slot after the last book, not the missing one | by presence: the first calibration slot with no book of that `slot` | test 12 (hole at 75) |
| **S6** | `derive_offset` accepted more than eight books and took `min` over all of them | exactly `CALIBRATION_BOOKS` (8) and one trace time each, else `None` | test 11 (nine rejected) |
| **S8** | `appeared` saturated: an under-counted `in_cell` printed `appeared 0` and bought PASS; the late split was unbounded | `LookFacts.in_cell`/`in_cell_late`, `Ledger.population_ok` (`in_cell ≥ kept`, `in_cell_late ≥ kept_late`, `in_cell_late ≤ in_cell`), printed `population ok|MISMATCH`, refused by `verdict` | test 15 `appeared_cannot_be_bought_by_an_under_count` |
| **S9** | `Vec<Before>` was 40 B a word: ~1.7 GB at M3's last look, against a game already near 12 GB RSS | `LookMap` stores `Run`s (24 B, one cell's words): the anchor's 365 pieces are a few hundred runs, the last look's 2 604 pieces a few hundred KiB; `add()` coalesces, `iter()` expands | test 5 builds the map word by word and joins it |
| **C1** | `onset_frame` called every gap between books `ArmingFrame` | `Onset::Gap` for a gap wider than one frame, with the diagnosis corrected: a multi-frame gap is **not** a lost book (calibration slots are 10 s apart against a 1.3 s book), and a missing book is `calibration_missing`'s answer from the **slot map**. `ArmingFrame` is exactly one frame — the tiling's own hole | test 12 |
| **C2** | the dirty/sent split of a joined run counted a half-dirty run wholly dirty | the split is the intersection with the joined dirty list, at the byte | test 2 (the half-dirty piece: 4 096 dirty + 4 096 sent) |
| **C3** | test 6 mismatched frame and words together | frame-different/words-equal, frame-equal/words-different and both, each `Drained` | test 6 |
| **C4** | test 2 asserted `pending_sent` 0 everywhere | a sent-only piece — and, since C2, the half-dirty one | test 2 |
| **C5** | the module-level `#[allow(dead_code)]` hid incompleteness | per-item `#[cfg_attr(not(test), allow(dead_code))]`; `KNOWN_CAP`, `no_side`, `sent_mb`/`sent_ranges`, `pending_words`, the anchor epoch and `population_ok` are all read now | the build |
| **C6** | `line()` omitted `pd_words` | `left scope for pending ({pd} now pending)` | test 5 |
| **C9** | docs: log header "tests only", §3.4's cut, the commit list, a killed-at line | all four corrected in the log | — |
| **C10** | design §4.1a said the pass is "byte-identical" | amended: the bytes compared are the same, the piece cut is the copy's own (§5.2), so a piece-count diff against run102 reads the grid | design §4.1a |
| **C5b** | `line()` did not print the `repaired by … MB … ranges` clause | printed from `LookFacts` | test 5 |

### C1, decided: a gap is the tiling's, a lost book is the slot map's

GREEN at `b9aced7f` failed `the_onset_frame_lies_in_a_book_window`
(`left: Hole, right: ArmingFrame`), and both sides were wrong:

- **The fixture.** Its books were `1001-1040` and `1050-1089` — nine frames
  apart. That was a typo for `1042`, i.e. the one-frame gap the assertion was
  about; as written it never was a one-frame gap.
- **The rule's words.** `Hole` said "a book that was never written", and frame
  distance cannot say that: the calibration slots are 10 s apart against a 1.3 s
  book, so two books that are both present leave ~260 uncovered frames with
  nothing missing. Arming is serialized on the *slot clock*, not on the previous
  book.

So the variant is `Gap` — "in the frame span between two adjacent recorded
books, more than the arming frame's one" — and a missing book is
`calibration_missing`'s answer, from the slot map. The classification is
unchanged (`first == last + 2` → `ArmingFrame`, else `Gap`); what changed is
what it claims. The fixtures now show both: a one-frame pair reads
`ArmingFrame`, and the **calibration** pair (slots 60 and 70, nothing missing,
~260 frames apart) reads `Gap`.

### What the wiring order now is

1. **The population line first.** `look()` must fill `Account` (split dispatch,
   `part_pending`, `dispatch_skipped`) and print `closure … closes` **before**
   anything reads a ledger: the ledger's `W1` and `appeared` are both counts of
   a population, and a ledger over a population whose closure is not printed is
   the failure this instrument exists to avoid. V2's `compared / carded` comes
   from the same fill.
2. Then `record()` → `Knowns::mark` (before the cap, both epochs) and `line()`'s
   whole/part split.
3. Then `LookMap` at the end of `look()`, and the anchor map kept undrained with
   `clear_anchor` at the anchor. `clear_look` runs **after** that look's join
   has read the look epoch — not "at every look" and never before the join: the
   join's `Now.sent` is the window the epoch holds, so clearing first would read
   an empty window, file every repair as `vanished`, and pass on it. The order in
   one look is: read the epoch (the join) → `clear_look`.
4. Then the two ledger prints, `Terms::of(ledger, gates_ok, &knowns)` and
   `verdict` — the `Knowns` is the one `record()` marked, not a fresh one.
5. Then V7's engine over the preserved books (`decode`/`derive_offset`/
   `onset_frame`/`calibration_missing`).
6. Change 6's eight collector counters last — they are the collector's
   denominator, not the ledger's.

---

## 13. The merge round: three findings, and the cosmetics

Three substantive findings and seven cosmetics were raised on `5a06f84d` before
the merge. All ten are closed here, and each substantive one is pinned by an
assertion in a test that already existed (no sixteenth test — the count stays
fifteen, and the gate table of §11.7 is unchanged).

| # | what was wrong | what changed | pinned by |
|---|---|---|---|
| **S-A** | `Terms::of` subtracted `persisted_late`/`moved_late` and never carried them, and both `late_cell` and `sent_ever_lost` were the caller's word. V4 requires a nonzero late split on the anchor ledger to be an instrument fault; `Knowns.lost` already held the lost count. A wiring passing `late_cell: 0, sent_ever_lost: 0` could reach PASS on either fault. | `Ledger.in_cell_late` carries the look's late-cell count; `Terms` carries `persisted_late`, `moved_late` and `late_split_ok`; `Terms::of(ledger, gates_ok, knowns)` reads all three (the lost count from `Knowns.lost`); `verdict` refuses `!late_split_ok` with the other instrument witnesses. `late_split_ok` is join-scoped: a fault on the anchor, the attributable form on the previous join. | test 13 — the late-split ledger (FAIL set empty, `fail_count() == 0`) and the lost-mark `Knowns`, both through `verdict`; plus the split alone with the late cell cleared |
| **S-B** | `LookMap`'s coalescing branch was never executed: every fixture added one word per piece, and `runs()` had no caller. | the coalescer is pinned: three contiguous words of one piece are one run, and each of the five attributes starts its own run — one assertion per attribute, so a dropped clause names itself | test 5 |
| **S-C** | test 15 proved the population gate against FAIL, not PASS: both words were `Persisted`, so a mutated gate read FAIL and the assertion held for the wrong reason. | the under-count is shown on the previous→current ledger with two late words, where `kept` is 2, the FAIL set is empty, `appeared` saturates to 0 and every other term is PASS-clean — the population witness is the only one left. Asserted as a tuple, so the claim is checked rather than asserted in prose. | test 15 |

The reason S-A is the one that matters: it is the same failure class as S1 — a
gate that lives in the caller. `verdict` refuses on what the *instrument* knows;
until this round, three of those facts were still the caller's to understate.

| # | cosmetic | what changed |
|---|---|---|
| **C-a** | the note and the log still said the module carries one `#[allow(dead_code)]`, which C5 removed | §11.1 and §11.2 say per-item `cfg_attr`, and say the module-level allow must not come back |
| **C-b** | `window_outside_bytes` and `card_take` were dead and unannotated | each carries `#[cfg_attr(not(test), allow(dead_code))]` and its doc names the caller it waits for (`shadow.rs:601`, `:7219`) |
| **C-c** | §11.4's killed-at column was three heads stale | re-measured at this head: fates `:2744`, FAIL-first `:2898`, offset `faultbook.rs:346` (the whole table is re-derived, source lines included), and the eleven measured controls are named as living in `run-dirs/review-gates/t017-ledger/mutations2.log` |
| **C-d** | §11.7's line numbers were stale | re-derived from this head; the faultbook three were stale by six as well, so the whole block is now the tree's |
| **C-e** | nothing said how fifteen tests became "measured" when each green log ran thirteen | §11.7 states the composition with `b9aced7f` (`upcheck.rs` and `shadow.rs` byte-identical between the heads) and names the two by-name gaps, then says the composition is only a record — the seven-row gate is what must run |
| **C-g** | a skipped piece with more than `MAXSPLIT` pending runs lands in `part_pending` and is counted in neither `dispatch_skipped` nor `skipped_pieces`, and nothing said so | `Account.dispatch_skipped`'s doc, `account()`'s doc and §2.2 say it: the split gate is evaluated first, the bytes are in exactly one term, and `hist[5]` is where that piece shows |
| **C-i** | §12 step 3 said `clear_look` runs "at every look" | it runs **after** that look's join has read the look epoch; clearing first empties the window the join is about to read, files every repair as `vanished`, and passes on it. Said in §2.3 and in the wiring order |

Nothing in this round changes the design or the contract's names; it changes what
`Terms` is built from, and adds the assertions that make the two caller-supplied
facts impossible to understate. The gate at this head has **not** been run: the
lane runs no cargo, and §11.4's three new controls are expectations, labelled as
such until the orchestrator measures them.

**The gate's first pass did find one thing, and it is the rule this section
leaves:** at `c164c1bf` the crate did not compile — `E0063: missing fields
pending_words, sent_mb and sent_ranges in initializer of LookFacts`, test 15's
third fixture written as `LookFacts { in_cell: 0, in_cell_late: 1 }` with no
`..Default::default()`. The instrument's structs are wider than any one test
means (`LookFacts` 5 fields, `Terms` 15, `Ledger` 16), so **a fixture that fills
some of them ends in `..Default::default()`** and never enumerates the fields it
does not care about. The fix and the scripted sweep of all eleven literals of
the four types this round touched (none other short) are in the log, §8.

---

## 14. The wiring round: the seams the sequence needs

Lane `leotux-t017-ledger-wiring` (`worktrees/t017-ledger-wiring`, from master
`750ff518`), log
[`2026-12-04-t017-ledger-wiring.md`](logs/2026-12-04-t017-ledger-wiring.md).
State: **`production-ready`** — nine tests, then the seams and the wiring.
**§11.2's "what is deliberately not wired yet" is superseded by this section**: the
population line, `record()`'s marking, the maps and both prints, `Terms`/`verdict`
and the V7 harness call are in the tree; Change 6's `watch.rs` counters and
estimator 2 remain out.

§9 and §12 are the order; this section is what the order needs that §2 did not
have. Two of its items are *sequence*, which §2's pure seams cannot express:

- **`JoinTally`** — the decision list of `ledger()`, met word by word, because the
  join must be answered as the pass walks the pieces: this look's answers for the
  previous map's words cannot be kept (that is S9's 1.7 GB one look later).
  `ledger()` is re-expressed through it, so the streamed join and the tested one
  are one implementation, and a word met twice fails `closes()`.
- **`Ledgers` / `Look`** — the state across looks (the previous map, the anchor's,
  the anchor's ids, the `Knowns`, the at-send totals) and the look driven on it:
  `begin` decides the anchor (§5.1: the first look whose copies exceed the last
  look's by `ANCHOR_JUMP`), `piece` fills the population and meets the older
  maps, `end` prints the population line, then each ledger, then builds `Terms`
  with the same `Knowns`, then `clear_look` — **after** the joins, never before.

The ingress is `Looked` (a piece: id, piece, len, card side, mapped, skipped,
piece-relative pending ranges, take) plus the piece's word reads; `Now.sent`,
`Before.sent`, `card_side`, `mapped` and `pending` are filled from those, never
from a caller's `Sample`, so no caller can declare a repair or a scope. The three
printers are `population_line` (V2's `compared/carded` and the closure),
`send_line` (§4.3's whole/part split, the cap's drop, the full list's mark) and
the existing `Ledger::line`; the harness's V7 call is `faultbook::v7`, composing
`calibration_missing` → `derive_offset` → `onset_frame` rather than deriving a
second estimator.

**One contract change, §5's step:** `Terms` gains `w1` (from the ledger) and
`verdict` refuses `w1 == 0` with the other instrument witnesses, before FAIL — a
ledger that scored no words is not a PASS. `gates_ok` is still the only
caller-supplied term: `VICTORY_UPCOPY_GATES=1` is the arm's word, default off.

**And the verdict is printed.** `Look::end` builds each join's `Terms` and
`verdict`; `printed(&report)` is the lines, in order — the population line, then
each ledger's with its verdict's beside it — and `look()` prints those with the
look's `frame` field. The line prints with **every** ledger; `gates_ok` decides
what it may say, never whether it says anything — so an unasserted run reads
`Inconclusive` (which is the point), `VICTORY_UPCOPY_GATES=1` lets it read
`Pass`/`Fail`, and a quiet join (`W1 == 0`) reads `Inconclusive` even with the
gates on. `the_verdict_line_is_printed_beside_its_ledger` pins the six texts and
the print's shape (one verdict a ledger, gates off and on); the call site needs a
`Host`, and its evidence is the first live run.

### What landed

| item | what it does |
|---|---|
| `Looked`, `Ledgers`, `Look<'a>` | the population's ingress and the state across looks: `begin` decides the anchor, `piece` fills the account/map/facts and meets both joins, `end` prints and closes the look |
| `LookReport`, `Population`, `population_line` | the population line first (V2's `compared/carded`, `closure … closes`, `balances`, `hist`), then one line per join |
| `JoinTally` | §4.5's decision list, streamed; `ledger()` is now this, driven over a whole map |
| `Dirty`, `Marked`, `mark_sent` | the whole dirty list, marked before the cap, pruned to `CARDED` |
| `SendTally`, `send_line` | §4.3's at-send line: whole/part, the cap's drop, the full list's mark |
| `verdict_line` | `up-copy verdict: {verdict:?} ({join} join)` |
| `printed` | the lines a look prints, in order: population, then each ledger with its verdict beside it — one verdict a ledger; `look()` prints these with the look's `frame` |
| `ANCHOR_JUMP` | 90 copies (design §5.1) |
| `faultbook::{V7, v7}` | V7's harness answer, composing the three seams (`Covered` / `Missing` / `Uncalibrated` / `NotCovered`) |

Three things the tests pinned that the production round had to state in code:

- **`look()`'s dispatch is now the split** (`in_scope_runs`, one dispatch a run):
  a piece with one pending byte is compared in parts instead of dropped whole.
  That is the design's §4.1a and the only behaviour change on the diagnostics
  path; `Account::closes` is its witness and `population_line` prints it.
- **The pass reads every word of a dispatched piece** (card, CPU side, and two
  reads of title memory for the guard), 64 MiB of card bytes at a time; that is
  the cost the design prices, and the reason the join is met during the pass.
- **`gates_ok`** is `VICTORY_UPCOPY_GATES=1`, default off: an arm that has not
  asserted V1-V7 gets INCONCLUSIVE, never a PASS.

The one test-side correction: `marks_are_made…` and `lost_marks_are_never_reset`
now use the clipped `0x8000` span for their 8 MiB sends (129 pieces, as test 3
pins), not `(0, 8 MiB)` (128). The fixture was wrong; nothing in the marking
moved.

### The verifier's round

PASS WITH NOTES at `a779b62d`; S1 (the verdict was computed and never printed) and
seven notes are closed — the line above is S1, and N1-N7 are in the log's §7.2.
Two of the notes changed behaviour rather than prose: a word with no reading is
`unmapped` and no longer `vanished` (N1), and a ninth book is `Uncalibrated` and
no longer an onset fault (N4). N2 is stated, not changed: an abandoned look is
coherent because the epoch is cleared only by a completed look.
