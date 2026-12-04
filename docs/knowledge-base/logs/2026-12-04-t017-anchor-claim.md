# T017 anchor claim — the claim follows the burst to the first look with cells

Branch `leotux-t017-anchor-claim`, worktree `worktrees/t017-anchor-claim`, from
master `fb0be62a` as briefed (the ledger cells merge `a38160ea` and its docs).

Lane state: **`production-ready`**. The first round was **six tests and this
log**, no production line; the orchestrator measured the intentional RED at
`05653487` exactly as predicted — **32 passed / 5 failed / 11 ignored**, the five
deferral tests failing, `a_burst_look_with_cells_is_claimed_at_the_burst` green,
and the 31 pre-existing ordinary tests green. The second round is the rule
itself (§7), a four-hunk production change and no test line. No `cargo`, no
rustc, no test binary, no Wine, no game, no systemd unit was run here.

Commits, pushed to `origin`:

- `05653487` — the six tests and this log, no production change; `tests-ready`,
  RED measured `32 / 5 / 11`.
- the production commit after it — `upcheck: the anchor is claimed at the first
  look after the burst with cells`; `production-ready` (§7).

---

## 1. The failure this lane answers

run107 (`5ca9e567`, queue.md's COMPLETE entry, `run-dirs/leotux-t017/conditions-run107-ledger.txt`)
was a clean run — 0 unhandled faults, 0 whole-span/collection disagreements, 0
descriptor-record losses, 8 qualified looks of 102-103 copies, and the ledger
engaged completely (23 ledgers = 23 cells = 23 spans = 23 verdicts, no
`refuses:`, every cells line `closes yes`, every spans line `0 failing words
without an origin`) — and still **INCONCLUSIVE by its own judged-join gate**.

`Ledgers::begin` (`upcheck.rs:2910`) sets `anchor` on the first look whose copies
exceed the look before it by `ANCHOR_JUMP` (= 90, `:2842`), and `Look::end`
claimed it there (`:3233-3239`). In run107 the jump is frame 990, the population
1 -> 102 copies — and that look's cells are empty: `0 words in a cell of
267273327 read`. The divergence appears at the next look, frame 1020,
12,689,121 words. So the anchor map held no in-cell word at all, every
`(anchor join)` ledger read `w1 = 0`, `verdict()` refused it on its own zero-word
term (`:2079-2083`) and printed `Inconclusive` at all eight post-anchor looks,
while the previous join carried a clean seven-look Fail.

That is an instrument fault, not a layer result: the judged join could never
score the burst, because the burst necessarily precedes the divergence in this
scene.

## 2. The rule, as small as it can be made

**The burst is still detected where it is; the claim is deferred to the first
look after it whose in-cell count is nonzero.**

- `Look::begin` gains one line: `self.anchor_due |= anchor;` (the burst arms the
  claim). The burst rule itself is unchanged: `anchor = self.anchor.is_none() && copies >=
  self.last_copies + ANCHOR_JUMP` (`:2910`), and `Look::anchor()`/`LookReport.anchor`
  still mean "this look is the burst".
- `Look::end` no longer claims at the burst look itself when that look has no
  cells. It records that a claim is **due** — one new `bool` on `Ledgers`
  (`anchor_due`, beside `anchor_ids` at `:2854`) — and the claim
  (`knowns.clear_anchor()`, `anchor_ids = ids`, `anchor = Some(map.clone())`,
  the block at `:3233-3239`) is made at the end of the first later look with
  `in_cell > 0`, then `anchor_due` is cleared. `anchor.is_some()` is the second
  guard, so a claim cannot happen twice.
- **A burst look that already has cells is claimed at the burst**, in the same
  statement as today: `due` is `self.anchor || anchor_due`, and the claim is
  `due && in_cell > 0 && anchor.is_none()`. Nothing about the run107 shape is
  special-cased; the empty look simply is not a claim.
- If the run ends with no nonzero look after the burst, **no anchor is claimed**.
  The `(anchor join)` ledger is absent from every look and the arm is
  INCONCLUSIVE — the honest outcome, not a zero-word ledger refusing.
- Everything downstream reads the claim look: `since frame` is its frame (the
  header of both the ledger and the cells line), `w1`/`basis` its map,
  `anchor_ids` its population (the late bound), and `knowns.clear_anchor()` at
  its end means the anchor epoch starts there — a send made before it, including
  one between burst and claim, is not evidence for that join (§4.5).
- Nothing else moves: `previous`, the fates, `w1` of any existing ledger, the
  verdicts, the populations, `fail_count`, the cells/spans print. The one
  behavioural consequence by construction is that `Look::late` is false at every
  look before the claim (there is no anchor population yet) — which is what
  "nothing is late before the anchor" already said literally.

**Why the existing suite cannot see this change.** Every burst fixture in
`host::upcheck::tests` drives its burst look with words in a cell
(`:4603` 4 words, `:4823` 8, `:5070` 10, `:5380`/`:5386`/`:5459`/`:5569` 4), so the
claim is made at the burst there and today's behaviour is preserved — by the
rule, not by a special case. The six tests below are the only witness of the
deferral, which is why the mutation table (§4) is the real gate on the
production round.

## 3. The six tests, and the exact gate

One command per test, from `victory-7900xtx`, the orchestrator's:

```
CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib <filter> \
  --features diagnostics --target x86_64-pc-windows-msvc --profile diag --locked
```

| # | filter (full path) | line | what it pins |
|---|---|---|---|
| 1 | `host::upcheck::tests::a_burst_look_with_no_cells_claims_no_anchor` | `upcheck.rs:5648` | a burst look of `0 words in a cell of 4 read` (run107's frame 990) claims nothing: the look after it prints the population and **one** ledger (the previous join), one cells line, one spans line, no `(anchor join)`, and nothing is late |
| 2 | `host::upcheck::tests::claim_is_the_first_look_after_the_burst_with_cells` | `:5692` | the first look with cells (frame 300, four in-cell words) claims at its **end** — it answers the previous join only — and the next look (400) prints an `(anchor join)` ledger whose header and cells line read `since frame 300` (the burst was 200), whose `w1` is `4 words in a cell then`, `fail-count 4`, and a gated `Fail`; the look at 500 keeps frame 300 |
| 3 | `host::upcheck::tests::a_burst_look_with_cells_is_claimed_at_the_burst` | `:5757` | a burst look whose in-cell count is already 4 is claimed **at the burst**: the very next look answers both joins, `since frame 200 (anchor join)`, `4 words in a cell then`, both `Fail`. Today's shape, and the mutation "defer even when the burst has cells" is what it kills |
| 4 | `host::upcheck::tests::anchor_epoch_starts_at_the_claim` | `:5792` | the epoch starts at the claim: a whole-piece send made **between** the burst and the claim is `never-sent` in the anchor line at the look after the claim (`fails CARD-ONLY 0/0/4`, not `4/0/0`, `closes yes`) and `knowns.anchor(7, 0)` is `Never` once the claim look's end has run |
| 5 | `host::upcheck::tests::a_second_jump_after_the_claim_does_not_re_claim` | `:5843` | claimed once: a second `ANCHOR_JUMP` jump at 400 (eight words in a cell) is not a second anchor (`!begin(400, …).anchor()`), the anchor's `since frame` stays 300 and its map stays the claim look's — at 500 the previous join reads `8 words in a cell then` and the anchor join `4` |
| 6 | `host::upcheck::tests::late_bound_is_the_claim_looks_population` | `:5889` | the late bound follows the claim: copy 8 first printed **between** burst and claim is not late and the population line reads `2 copies (0 late)`; after the claim it is (`2 copies (1 late)`), the anchor join's own words carry `(0 in late copies)` and still Fail |

All six are pure: no device, no card, no process — they drive `Ledgers`/`Look`
exactly as the wiring and cells fixtures do, through the bed's existing seams
(`looked`, `dirty`, `card_only`, `alike`, `sample`, `origin`, `sent`, `begin`,
`piece`, `end`) and two local helpers, `empty_piece` (four words read, none in a
cell) and `celled_piece` (four words, all in a cell). None begins with `the_` — the prefix
the ledger lane's nine-row table counts (its `the_` filter read 9 matched / 7 run
/ 2 ignored at that head and goes on doing so) — and none contains another gate
row's full path, so the earlier lanes' counts and the wiring lane's sixteen runs
still mean what they said.

The module now holds **48 `#[test]`s**, 11 of them `#[ignore]`d: **37 ordinary**
(31 before + these six). Focused gate expected after the production round:
**37 passed / 0 failed / 11 ignored**; the full serial gate is the orchestrator's.

### Predicted RED at `fb0be62a` (this commit's head)

Assertion RED, not a build RED: no symbol the tests name is missing (they use
`Ledgers`, `Look`, `Join`, `Verdict`, `SentHow`, `ANCHOR_JUMP` and the bed's
helpers, all present at `fb0be62a`; `ledgers.anchor` is *not* named — it is
private to `instrument`, so test 1 reads "the anchor is unset" through the
observable `begin` builds an anchor tally exactly when `older(.., Anchor)` is
`Some`). Each line is the **first** failing assertion in that test; the ones
behind it are named in the note.

(Line numbers are the tests head `05653487`; at the shipped head they are 22
higher. The messages are exact.)

| # | where | the message, and what the head prints instead |
|---|---|---|
| 1 | `upcheck.rs:5673` | `the population and one ledger: [...]` — the head prints **3** lines at the look after the empty burst: the previous ledger **and** an `(anchor join)` ledger over the burst's empty map |
| 2 | `:5710` (message `:5713`) | `the claim is made at the look's end, not before it: [(Previous, …), (Anchor, Inconclusive)]` — the head claims at the burst, so the claim look at 300 already answers an anchor join (and, behind it, `:5733` would read `since frame 200` and `:5734` `0 words in a cell then`) |
| 3 | — | **expected GREEN at this head**: the fixture asserts the burst-with-cells shape the head already has. Its RED is mutation row 6 |
| 4 | `:5812` (message `:5815`) | `the claim look's end starts the anchor epoch: …` — at the head the anchor was claimed at the empty burst, so `knowns.anchor(7, 0)` is still `Whole` after the claim look's end (the send made between burst and claim stayed in the anchor epoch) |
| 5 | `:5869` | `assert!(r.lines[2].contains("since frame 300 (anchor join)"))` — the head's anchor is the burst's map: `since frame 200`, `0 words in a cell then` (behind it `:5880`/`:5881`) |
| 6 | `:5900` | `nothing is late before the claim` — the head claimed at the burst, so copy 8, first printed between burst and claim, is `late` there (and `:5907` would read `2 copies (1 late)` for that look) |

## 4. The mutation controls the production round must survive

| # | mutation | dies at |
|---|---|---|
| 1 | the deferral removed (the claim is made at the burst look, as at `fb0be62a`) | tests 1, 2, 4, 5, 6 |
| 2 | the burst look claims **and** `anchor_due` is also set, so a later look re-claims over it (`anchor.is_none()` dropped from the claim) | tests 1, 2, 5 |
| 3 | the claim made at the first later look **without** the `in_cell > 0` test (measured by the orchestrator: it claims at the burst and fails the same five as row 1) | tests 1, 2, 4, 5, 6 |
| 4 | `knowns.clear_anchor()` dropped at the claim (measured: also kills `anchor_join_send_axis_starts_at_the_anchor`) | tests 4 and 10 — the anchor line reads `fails CARD-ONLY 4/0/0`, and both totals still close, so only the token says so |
| 5 | `anchor_ids = ids` taken from the burst's ids instead of the claim look's (analytic; this fixture's burst and claim populations are both `{7}`, so it needs a fixture where they differ to bite) | test 6 (with such a fixture) — copy 8, first printed between the two, would be `late` before the claim |
| 6 | the claim deferred even when the burst look has cells (`due` from `anchor_due` alone, never `self.anchor`) | test 3 — the look after the burst has no anchor join |
| 7 | `anchor_due` never cleared (analytic; **it is not a control**: `anchor.is_none()` in the claim already blocks a second claim, so clearing the flag is redundant) | nothing |
| 8 | the claim taken from the current look instead of the one that went due (claim at the burst's **next** nonzero look even when the burst itself had cells) | test 3 |

Rows 1 and 3 are measured (the orchestrator ran them); the rest are analytic.
Row 2 is "remember the burst and never stop re-deriving it", row 8 "always wait
one look"; row 7 documents a redundant flag clear rather than a control.

## 5. What the six cannot pin, and what only the orchestrator measures

- **The production call site is `Look::end` itself.** The tests enter at the
  `Ledgers`/`Look` seam, as every fixture in this bed does; `look()` is run-only
  across the whole instrument. A deferral wired anywhere other than `Look::end`
  is invisible to the suite — the live check is run107's own shape: a candidate
  whose `(anchor join)` line at the first look after the *claim* reads
  `w1 > 0` (the conditions' `judged anchor w1 > 0` gate) and `closes yes`.
- **The wall-clock cost** is one `bool` write a look; no measurement needed.
- **That a deferred claim is what the run needs** is arithmetic from run107's
  own trace (frame 990 empty, frame 1020 nonzero), not a test's claim: the six
  pin the rule, run107's successor is what shows the judged join scores the
  burst.

## 6. The decisions this round had to make

- **Where the "due" state lives.** A `bool` on `Ledgers` (`anchor_due`), not on
  `Look`: the burst look ends before the claim can happen, and `anchor.is_some()`
  stays the one source of truth for "an anchor exists". `LookReport.anchor`
  keeps meaning "this look is the burst" — it is read by nothing in `look()`, so
  nothing downstream changes shape.
- **The burst-with-cells case is the same statement, not a branch.** As landed,
  `begin` folds the burst into the flag (`anchor_due |= anchor`) and `end` claims
  on `anchor_due && in_cell > 0 && anchor.is_none()` — the same rule as the
  round-one sketch's `due = self.anchor || anchor_due`, with the burst's part of
  it already recorded by the time the look ends. Test 3 exists so this cannot be
  "simplified" into "always wait one look".
- **`in_cell > 0`, not `map_words > 0`.** They are the same number by
  construction (`population_line_accounts_for_every_byte_it_prints` asserts it),
  and `in_cell` is the name the brief and run107's reading use.
- **No accessor was added for the tests.** `Ledgers::anchor` is private to
  `instrument`, so test 1 witnesses "still unset" through the absent
  `(anchor join)` ledger and the empty late bound rather than through a
  test-only getter — a `#[cfg(test)]` door into production state is a production
  change and would have made this round something other than tests alone.
- **The late bound before the claim is empty.** Intended: nothing is late
  against an anchor that does not exist, and a copy printed before the claim is
  not in the anchor map at all. Test 6 pins both halves.

## 7. The production round

`production-ready`. Five hunks (the doc-comment hunk included), one `bool`, and
no other production line moved:

| item | line | what it is |
|---|---|---|
| `Ledgers::anchor_due` | `upcheck.rs:2860` | the flag: the burst was seen and no anchor has been claimed from it yet |
| `Ledgers::with_cap` | `:2882` | `anchor_due: false` |
| `Ledgers::begin` | `:2924` | `self.anchor_due |= anchor;` — the burst **arms** the claim and re-arms it every look while `anchor` is still `None`, as the brief asks; once `self.anchor` is `Some`, `anchor` is false forever, so it is a one-shot flag |
| `Look::end` | `:3256` | `if self.ledgers.anchor_due && self.in_cell > 0 && self.ledgers.anchor.is_none() {` → `knowns.clear_anchor()`, `anchor_ids = self.ids`, `anchor = Some(self.map.clone())`, `anchor_due = false`; otherwise the flag stays set |

What did **not** move: `Look::begin`'s burst detection and `Look::anchor()` /
`LookReport.anchor` (still "this look is the burst"), the two joins, `fate`, the
fate table, `w1`, `basis`, `Terms`, `verdict`, `fail_count`, the population line,
the cells and spans print, and the late-copy semantics — `anchor_ids` are the
claim look's ids *by construction*, because the claim is the only place they are
assigned. One printed count does move: the late count, because the bound is the
claim look's population rather than the burst's. In run107 that turns the
population lines at frames 1020-1211 from `(1 late)` to `(0 late)` (those copies
have no in-cell words, so no ledger number moves with it). A run whose every look after the burst reads `0 words in a cell` claims
no anchor: no `(anchor join)` ledger prints and the arm is INCONCLUSIVE, not a
zero-word refusal.

**The run107 evidence it answers, once more in the code's own terms.** `Ledgers::begin`
(:2910) detected the jump at frame 990 (population 1 -> 102 copies) and the old
`end` claimed there; that look's cells were empty — `0 words in a cell of
267273327 read` — so `w1 = 0` on every anchor ledger and `verdict()` refused it
on its zero-word term (:2079-2083), seven looks running, while the previous join
carried a six-look `Fail` (frames 1050-1211; 1020's previous join is
`Inconclusive` too — nothing stood in a cell at 990). Under this rule the anchor is claimed at frame 1020,
whose cells hold 12,689,121 words: the `(anchor join)` line at frame 1050 reads
`since frame 1020`, `w1 = 12,689,121 > 0` and — gated — a Fail or Pass the arm
can read, which is the conditions' `judged anchor w1 > 0` gate met on the shape
it was written for.

**The gate this round expects.** The six new filters (§3) at **37 passed / 0
failed / 11 ignored**, with the 31 pre-existing ordinary tests unchanged green —
they are unaffected by construction, every burst fixture in the bed driving its
burst look with words in a cell (§2, "Why the existing suite cannot see this
change"). The full serial gate is the orchestrator's.

## 8. Files

- `victory-7900xtx/crates/victory-gpu/src/host/upcheck.rs` — round one: six
  `#[test]`s and two helpers, appended to `mod tests`, no production line (§3);
  round two: the four hunks above (§7).
- `docs/knowledge-base/logs/2026-12-04-t017-anchor-claim.md` — this log.

No `TODO.md`, `strategy.md`, `closed-paths.md` or `run-dirs/` file was edited.
