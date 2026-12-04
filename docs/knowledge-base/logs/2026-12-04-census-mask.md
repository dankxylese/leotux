# The census mask: per-copy `dword-only / declared`, tests first

Branch `leotux-census-mask`, worktree `worktrees/census-mask`, from `a607ce8d`
(master, run109's STOP and the join's granularity). One file,
`victory-7900xtx/crates/victory-gpu/src/cardcensus.rs`. Nothing else is touched:
no `host.rs`, no `draw.rs`, no translator, no `TODO.md`, no `strategy.md`, no
`closed-paths.md`.

Lane state: **`merge-ready`**. The verdict on `650c6392` is **PASS WITH NOTES,
merge recommended**: the state machine, the grid arithmetic (replicated over
200k random spans by the gate), the one-way transitions, the memory bound, the
refusals and the additive diff all verified; four doc-only findings (the pair
misnamed as the gate's unit, a caveat comparing `B` with the wrong field, the
unwired `0 / 0` not stated, and two bound-vs-count notes) fixed in the commit
after it with no behaviour change. Expected at this head is **27 passed,
0 failed, 0 ignored**: the production round's 24 — measured green by the
orchestrator at `5d9a252e`, log `run-dirs/review-gates/census-mask/green-5d9a252e.log`
— and the three below. The first attempt at them gated **26 of 27** at
`d5403ea3`: test (h)'s expected denominator was wrong, not the code, and the
correction is recorded under "The gate at `d5403ea3`". The first RED was measured
at `ce368f42` (orchestrator: **18
passed, 6 failed**, the six new tests panicking at `cardcensus.rs:537`
`todo!("the per-copy piece mask: the production round")`; log
`run-dirs/review-gates/census-mask/red-ce368f42.log`). The state machine, the
allocation and the three refusals landed in the round after it. No `cargo`, no
`rustc`, no test binary, no game, no systemd unit was run: the orchestrator
compiles and runs every gate.

## Why this pair, and what it replaces

`run-dirs/fleet/journal-granularity.md` proved the gate's `D` (0.0002) is the
product of two terms, and that the binding one is the translator's naming rate,
not the join's granularity. Its §8 asks for one confirming instrument: a
per-copy piece mask, `dword-only / declared` — **§8 (b)**, the safe piece-level
share. It is not the gate's `D` and is not in `D`'s unit: `D` divides by the
head's per-frame sum of joined-range pieces, while `B` counts the distinct
pieces at least one declaration named, pre-join and per copy, so the same copy
can print 34 686 `pieces declared` at the head and carry `B ≤ 2 784`. The pair's
share is therefore systematically the larger of the two — the conservative one
for the journal question. §8's verdict table is the whole reason this lane
exists — **only `dword-only / declared ≥ 0.60` justifies any journal work**, and
the analysis's model puts the safe share far below the declaration-level 0.232
because classless declarations sit on the same bytes as the dword ones (§5.2,
§5.3).

The pre-join class histogram cannot answer it: it counts *declarations*, and a
piece declared five times is one piece. That is the missing quantity, and it is
what this mask measures.

## What was added

### The pair

`dword-only A / B declared`, printed on every copy line between the marks
ceiling and the stages, and on the head after the marks group:

```
... marks at most 353 (compute 353, pixel unbounded 1); dword-only 78300 / 80000 declared; the most:
  0x88af0000+0xae00000: 80000 pieces, ..., marks<=353, dword-only 78300 / 80000 declared, stages cs, pre-join 29 (...)
```

- `B` = the pieces **at least one declaration named**, counted once each — the
  set a journal could cover, and the pair's denominator (the printed token stays
  `declared`; the field is the *named* set). **Not** the copy's piece count: a
  copy of 80 000 pieces with one piece named prints `1 / 1`, not `1 / 80000`.
  The copy's grid (`pieces_of(start + len)`, from the key the line prints;
  `len / 64 KiB` only for an aligned copy) is only the bound from above — and
  the line's `N pieces` field is neither: it is `Copy::pieces`, the tick's
  per-frame joined-range sum, which can exceed the grid.
- **This is §8 (b), not the gate's `D`.** `B` is a pre-join, per-copy count of
  distinct pieces; `D`'s denominator is the head's per-frame sum of joined-range
  pieces. The same copy can print 34 686 `pieces declared` and carry
  `B ≤ 2 784`, so the pair's share is systematically the larger of the two, and
  it is never to be quoted as `D`'s unit.
- `A` = of those, the pieces every declaration touching them called exactly
  `StoreClass::DWORD` **through a stage that is not `Stage::Unknown`** — the
  same veto `why()` puts on coverage, so the mask cannot be less conservative
  than the gate it feeds.
- **Three states, one-way**: not declared → dword-only → other. A later
  non-dword, union, narrow, typed, atomic, `NONE`, or unknown-stage declaration
  clears a piece, and nothing clears it back. A piece is the unit: one typed
  byte in the middle of a 64 KiB piece makes the whole piece `other` — that is
  the §5.2 "one unclassed declaration poisons the same bytes" mechanism, at the
  gate's resolution.
- **Not divided by the interval's frames**, unlike every count beside it. These
  are a set of the copy's pieces, not a rate: a copy does not grow with the
  frame rate. The test at `drained(3.0)` pins it (`the_copy_line_prints_the_pair_and_the_head_aggregates_it`).
- The head aggregates the same two numbers over the tick's copies. A refused
  copy contributes its piece bound to `N` and nothing to `A`, so the head prints
  `?` too with `(mask refused on N copies)` — a total over masks that were never
  allocated is not a number.

Nothing existing moved: `covered`, `why()`, the fallback partition, the
per-key groups, the drain contract and the pre-join group are byte-for-byte
what they were; the pair is one more group in a fixed place, and the two
`contains`/`ends_with` assertions that anchor the copy line's tail
(`the_key_is_printed_in_traffic_s_own_form`, `fallback_reasons_partition_declared_pieces`)
still pass because the insertion is upstream of their anchors.

### The mask, and its bound

`Mask` holds two bits a piece, packed four to a byte, one cell per piece of the
**copy's own grid** — the bytes cut at multiples of 64 KiB of title memory and
clipped to the copy, so piece 0 holds offset 0 whatever the copy's alignment.
That is `host::upcheck::piece_index`'s arithmetic and `shadow::pieces_of`'s
count, not `len / 64 KiB`: for a copy that does not begin on a boundary those
differ at the first and last pieces (T017 F10). `pieces_of(span)` is the same
expression, and `mask()` indexes the same grid.

| | value |
|---|---|
| per piece | 2 bits |
| per copy | `ceil(pieces / 4)` bytes, `pieces` = the clipped grid's count |
| gate key, run109 (2 784 pieces) | **696 B** |
| observed copies (under ~1 000 pieces) | ≤ 250 B |
| cap (`MASK_PIECES`) | **8 192 pieces** = 2 KiB of mask, a 512 MiB copy |
| one tick's worst case | `MAX_SPANS` (4 096) × 2 KiB = **8 MiB**, and only for copies a declaration named |

The cap is nearly three times the widest copy run109 printed, so nothing
observed can trip it; a copy above it **allocates nothing** and the line prints

```
dword-only ? / 9000 declared (mask refused: copy 9000 pieces over the 8192-piece cap)
```

`N` is the copy's piece count — the most it could have declared — not a share
over bytes nothing measured, and the refusal is named rather than guessed.
Three refusal reasons exist, all fail-closed and all printed:
`Refused::Cap` (above), `Refused::Beyond` (a declaration whose extent is not
inside the copy, or a reversed one — it would index a grid that is not the
copy's), and `Refused::Alloc` (the `try_reserve_exact` itself failed; the mask
is refused, not retried, and the pair is a printed `?`). The first refusal a
copy takes stands for the tick.

### The entry point and the transition

```rust
pub(crate) fn mask(span: (u64, u64), from: u64, to: u64, class: StoreClass, stage: Stage)
```

`from`/`to` are byte offsets from the copy's start. It is a **separate call
from `declaration()`**, deliberately: T008b's test
`the_pre_join_side_is_declared_before_the_join` pins `declaration` at four
arguments and §"must not change the T008b tests' expectations" holds, so the
extent arrives on a second call rather than in a changed signature. In
production the two are made side by side, once per declaration before the join
(extents are only knowable there — after the join the plan has merged them).

The state machine, in full:

| state before | `wanted` = dword-only | `wanted` = other |
|---|---|---|
| undeclared | dword-only, `declared += 1`, `dword_only += 1` | other, `declared += 1` |
| dword-only | unchanged | other, `dword_only -= 1` |
| other | unchanged (final) | unchanged (final) |

`wanted` is dword-only iff `class.covered()` (exactly `StoreClass::DWORD`) and
`stage != Stage::Unknown` — the same pair of conditions `why()` requires before
it will call a piece covered, so the mask can never be more optimistic than the
gate it feeds. Nothing moves a piece back: a later dword declaration cannot
re-declare a piece another declaration already made other, which is the whole
reason the pair is the safe share. `to == from` touches no piece.

## The six tests

All in `cardcensus::tests`. At `ce368f42` each failed at its own first
`mask(...)` call — the panic was `todo!("the per-copy piece mask: the production
round")` at `cardcensus.rs:537`, and rustc reported the caller's line:

| # | test (`cardcensus::tests::…`) | first call | what it pins |
|---|---|---|---|
| a | `a_dword_declaration_over_a_copy_gives_dword_only_equal_to_declared` | `cardcensus.rs:2463` | one dword declaration over a 2-piece copy → `2 / 2`, the pair's fixed place between marks and stages, and the head's `2 / 2` |
| b | `a_typed_declaration_clears_the_dword_piece_it_touches` | `:2488` | dword then typed over half the piece → `0 / 1`: the piece is the unit |
| c | `a_dword_after_a_typed_declaration_still_leaves_the_piece_other` | `:2503` | typed→dword and dword→typed both `0 / 1`: one-way, order-independent |
| d | `two_dword_declarations_over_an_overlapping_piece_count_it_once` | `:2520` | two overlapping dword declarations over 3 pieces → `3 / 3`, each piece once |
| e | `the_copy_line_prints_the_pair_and_the_head_aggregates_it` | `:2533` | two copies at `drained(3.0)` → copies `1 / 2` and `2 / 2`, head `3 / 4`; **not** divided by frames |
| f | `a_copy_above_the_mask_cap_prints_the_named_unknown` | `:2558` | 8 193-piece copy → `dword-only ? / 8193 declared (mask refused: copy 8193 pieces over the 8192-piece cap)`, no `dword-only 0`, head `?` with `(mask refused on 1 copy)` |

Measured shapes at `ce368f42`: **1 failed, 0 passed** each; the whole module
**18 passed, 6 failed, 0 ignored** (24 tests). The eighteen were expected to
survive untouched and did — the printer only appends a group, and every
existing assertion on these lines is `contains` or an anchor that sits after
the insertion point. Each of the six now has to go green on the numbers in the
table; the RED proved the names, not the numbers.

## The exact focused gate

```
cargo test -p victory-gpu --lib cardcensus --features diagnostics \
  --target x86_64-pc-windows-msvc --profile diag --locked
```

from a shell whose cwd is `victory-7900xtx/` (the pinned 1.98.1 toolchain puts
the Windows std in scope there; see `2026-12-03-t008b-cardcensus.md`). Expected
at this head: **27 passed, 0 failed, 0 ignored**.

`rustfmt --check --edition 2024` on the file reports the same 8 diffs master
does (all pre-existing, in the T008b/T008c test block); this lane adds none, in
either direction. Under the pinned 1.98.1 rustfmt and the default one.

## The production round

`mask()` is real at this head. What landed, against the four points of the
brief:

1. **The grid** from the span, in `pieces_of(span)` — the compare's cut, clipped
   to the copy, `piece_index`'s arithmetic — two bits a piece, allocated by the
   first declaration that touches the copy, `MASK_PIECES = 8192` with the
   refusals named (`Cap`, `Beyond`, `Alloc`). Allocation is
   `try_reserve_exact` + `resize`, so a failure is a printed `?`, not a panic.
2. **The one-way transitions**, per the table above; the two counters move with
   the state, so no popcount is needed and `declared` counts a piece once.
3. **The printer** unchanged from the tests round: copy line between marks and
   stages, head aggregate, `?` plus `(mask refused on N copies)`, never divided
   by frames.
4. Nothing else touched — `covered`, `why()`, the partition, the drain contract,
   the pre-join group and every existing assertion are as they were.

**A live run prints `0 / 0` until the host passes the extent.** `mask()` has no
caller: `host.rs` is T008c/T008d's file and this lane takes no hunk in it, so
the pair is `0 / 0` on every copy of a real run — the instrument exists, the
declarations' `from`/`to` do not reach it. The mask's first real numbers come
after the separate wiring lane adds `cardcensus::mask(span, from, to, class,
stage)` beside `declaration()` in the pre-join loop. Read the pair as
"unwired", not as "no dword-only pieces", until then.

### The mutations to run (one at a time, expected GREEN first)

| # | mutation (`cardcensus.rs`) | killed by |
|---|---|---|
| 1 | `pieces > MASK_PIECES as u64` → `false` (never refuse the cap) | `a_copy_above_the_mask_cap_prints_the_named_unknown` — allocates, prints `1 / 8193` |
| 2 | the `state == DWORD_ONLY && wanted == OTHER` arm dropped (a dword piece is never cleared) | `a_typed_declaration_clears_the_dword_piece_it_touches` — reads `1 / 1` |
| 3 | the `if state == OTHER { continue }` guard dropped (an other piece can be re-declared) | `a_dword_after_a_typed_declaration_still_leaves_the_piece_other` — `TYPED_FIRST` reads `1 / 2` |
| 4 | `declared += 1` moved out of the undeclared branch (once per piece *visit*) | `two_dword_declarations_over_an_overlapping_piece_count_it_once` — reads `3 / 4` |
| 5 | `last = (start + to - 1) / PIECE` → `(start + to) / PIECE` | `a_dword_declaration_over_a_copy_gives_dword_only_equal_to_declared` — the short piece's neighbour is read, `3 / 3` |
| 6 | `first = (start + from) / PIECE - base` → `0` (every declaration starts at the copy) | `the_copy_line_prints_the_pair_and_the_head_aggregates_it` — `FIRST` reads `0 / 1` |
| 7 | the copy printer's `printed()` run through `shown()` (divided by `frames`) | `the_copy_line_prints_the_pair_and_the_head_aggregates_it` — `FIRST` reads `0 / 1` and the head `1 / 1` at 3 frames |
| 8 | the head's `mask_refused > 0` branch → `false` | `a_copy_above_the_mask_cap_prints_the_named_unknown` — the head reads `0 / 0` instead of `? / 8193` |
| 9 | the pair's `{mask_text}` moved after `stages` | `a_dword_declaration_over_a_copy_gives_dword_only_equal_to_declared` — the placement assertion |
| 10 | `class.covered() && stage != Stage::Unknown` → `class.covered()` in `mask`'s `wanted` (the stage veto dropped) | `a_dword_declaration_through_an_unknown_stage_leaves_the_piece_other` — `ALONE` reads `1 / 1` (fails at `cardcensus.rs:2720`) |
| 11 | `pieces_of` → `(len / PIECE_BYTES)` (the unclipped count) | `a_copy_off_the_grid_is_cut_where_the_compare_cuts_it` — `pieces_of(0x18000, 0x20000)` reads 2 (fails at `:2737`) |
| 12 | `class.covered()` → `class.bits() & StoreClass::DWORD.bits() != 0` (any class holding the dword bit) | `a_dword_union_is_other_not_dword_only` — `ALONE` reads `1 / 1` (fails at `:2823`) |

#2 and #4 are the two halves of "a share, not a count of declarations": one
stops a piece from escaping a later non-dword declaration, the other stops a
piece being counted once per declaration that touches it. Either alone leaves
`A / B` readable as a number and wrong as the gate's share.

### Unpinned at the production round, and now pinned

- **The `Stage::Unknown` veto was not pinned** by any of the six: a mutation
  dropping `&& stage != Stage::Unknown` survived the whole module. It is the
  same veto `why()` applies, so the code had it but nothing read it. Pinned
  now by `a_dword_declaration_through_an_unknown_stage_leaves_the_piece_other`
  (mutation #10): one piece, `DWORD`/`Unknown` alone and `DWORD`/`Compute` then
  `DWORD`/`Unknown`, both `0 / 1`.
- **The clipped grid was not pinned** either: every one of those fixtures
  started on a 64 KiB boundary, where the clipped grid and `len / 64 KiB`
  agree. Pinned now by `a_copy_off_the_grid_is_cut_where_the_compare_cuts_it`
  (mutation #11): `pieces_of(0x18000, 0x20000) == 3` against `len / 64 KiB`'s
  2, a whole-copy declaration reading `3 / 3` over it, and `[0xf000, 0x16000)`
  on a copy cut from `0x38000` reading `1 / 1`, then `2 / 2` once the first
  piece is declared too — a declaration whose last byte lands mid-piece marks
  that piece and no other, and the denominator is the declared set.
- **A union holding DWORD was pinned on `why()`'s side only**
  (`a_piece_is_in_one_bucket`, `classes_union_and_never_default_to_dword`); the
  mask's own `wanted` was not. Pinned now by `a_dword_union_is_other_not_dword_only`
  (mutation #12): `DWORD|ATOMIC` alone and after a dword declaration, both
  `0 / 1` — the transition is exactly `StoreClass::DWORD`, never a class that
  merely holds its bit.
- **`Refused::Beyond` and `Refused::Alloc`** still have no test; both are
  reachable only by a caller bug or by OOM, and both print a named `?`.
  Deliberate: a fixture for OOM is not worth a test, and `Beyond`'s print is one
  line.

## The three tests added after the green round

Same file, same fixtures (a `const SPAN` and one or two `mask(...)` calls), same
assertion vocabulary (`copy_line`, `mask_pair`): the pieces are read off the copy
line the drain prints, not off the mask's fields. Each is one `#[test]` in
`cardcensus::tests`, added at the end of the mask block. Nothing in production
changed: no test found a defect, and the numbers below are arithmetic on the
fixtures — the mask's `base`/`first`/`last` and `pieces_of` evaluated by hand,
not a run.

| # | test (`cardcensus::tests::…`) | first `mask(...)` | fixture → pair | pins |
|---|---|---|---|---|
| g | `a_dword_declaration_through_an_unknown_stage_leaves_the_piece_other` | `cardcensus.rs:2713` | `(0x810000, 0x10000)` one piece, `DWORD`/`Unknown`; `(0x910000, 0x10000)`, `DWORD`/`Compute` then `DWORD`/`Unknown` → **`0 / 1`** both | the veto has two jobs: it must not make a piece dword-only, and it must clear one a nameable stage already made dword-only |
| h | `a_copy_off_the_grid_is_cut_where_the_compare_cuts_it` | `:2745` | `(0x18000, 0x20000)`: `pieces_of` = **3** (not `len / 64 KiB`'s 2), whole-copy declaration → **`3 / 3`**; `(0x38000, 0x18000)`: `pieces_of` = 2, declaration over `[0xf000, 0x16000)` → **`1 / 1`** (the first piece was never named), then a second tick re-declaring the tail plus `[0, 0x8000)` → **`2 / 2`** | piece 0 holds the copy's offset 0 whatever its alignment; the last piece is clipped to the copy, half outside it; a declaration whose last byte lands mid-piece marks that piece and no other; and the pair's denominator is the **declared set**, moving with what is declared and not with the copy |
| i | `a_dword_union_is_other_not_dword_only` | `:2804` | `(0xa10000, 0x10000)`, `DWORD\|ATOMIC` alone; `(0xb10000, 0x10000)`, `DWORD` then `DWORD\|ATOMIC` → **`0 / 1`** both | `undeclared → dword-only` is reached by exactly `StoreClass::DWORD`; a class that merely holds the dword bit is `other`, in either order |

Predicted RED, one mutation at a time (#10–#12 above). The mask is real at this
head, so no test panics inside its first `mask(...)` any more; each reaches its
mask calls and fails at the assertion that names the number:

- **#10**, the stage veto dropped: `ALONE` prints `1 / 1`, `mask_pair` differs
  from `Some(("0", "1"))` — test **g**, `cardcensus.rs:2720`.
- **#11**, `pieces_of` → `len / PIECE_BYTES`: the fixture's own assert reads 2 —
  test **h**, `:2737` (then `MID`'s at `:2754` reads 1; and even with both gone
  the tie at `:2762` reads the mask's 3 declared pieces against `pieces_of`'s 2,
  because the grid the mask indexes is not the count it allocates by).
- **#12**, any class holding the dword bit treated as covered: `ALONE` prints
  `1 / 1` — test **i**, `:2823`.

At HEAD, with no mutation, all three are green: `3 / 3` is what a whole-copy
dword declaration over a 3-piece clipped grid must print, `2 / 2` is both of a
two-piece copy's pieces named and dword-only, `1 / 1` is one named piece of two,
and `0 / 1` is one declared-but-other piece.

### The gate at `d5403ea3`: 26 of 27, and the failure was the expectation

`a_copy_off_the_grid_is_cut_where_the_compare_cuts_it` failed at HEAD, and the
test was on the wrong side of it. For the `0x38000+0x18000` copy,
`mask(MID, 0xf000, 0x16000, …)` touches only the second piece — absolute
`0x47000..0x4e000` lies inside the piece at `0x40000` — so the honest pair is
`1 / 1`. The `2` was written from `pieces_of(MID)`, the copy's grid, but the
printed denominator is the pieces a declaration **named**: the set a journal
could cover. In test (a) the two numbers coincide only because the declaration
covers the whole copy, and the first version of test (h) generalized that
coincidence into a rule. Corrected with no production change and no production
defect: the case now reads `1 / 1` (the comment says the first piece was never
declared), a second tick re-declaring the tail and adding `mask(MID, 0, 0x8000, …)` makes
the same copy read `2 / 2` (a tick's mask is that tick's declarations, so the
tail is declared again — the drain dropped it) — which is what pins the
denominator as the declared set and not the grid — and `pieces_of(MID) == 2` stays as the grid assertion that distinguishes
the clipped cut from `len / 64 KiB`. The whole-copy case still reads `3 / 3`.

The definition is now one line in the module doc (`B` is the pieces at least one
declaration named; `1 / 1`, not `1 / 80000`, for a copy of 80 000 pieces with one
declared) and one in `mask()`'s contract note (`declared` counts named pieces,
never the copy's piece count, which only bounds it).

**Against §8's share.** `run-dirs/fleet/journal-granularity.md` is not in this
worktree (`run-dirs/` lives with the orchestrator), so its §8 wording could not
be re-read here. What the pair measures is settled by the code: it is §8 (b),
the distinct pieces at least one declaration named as the denominator (`A /
named`), not the gate's `D`, whose denominator is the head's per-frame sum of
joined-range pieces. On the same copy the head can print 34 686 `pieces
declared` while `B ≤ 2 784`, so the pair's share is the systematically larger
of the two — the conservative one for the journal question, and the one that
must not be read as `D`. Read `B` against the copy's own grid — `pieces_of` of
the printed key — and not against the line's `N pieces` field, which is
`Copy::pieces`, the tick's per-frame joined-range sum: it can exceed the grid
and is not the grid. A copy with a handful of pieces named can show a high
`A / B` over very little of itself.

## The commits

- `7d57e151` — the pair, the printer, the cap, the six tests (state machine
  `todo!()`, `tests-ready`).
- `ce368f42` — the lane log (RED measured by the orchestrator at this head).
- `3a9b9471` — this round: `mask()` and `pieces_of` real, `Refused::Alloc`, the
  state constants, the docs (`production-ready`).
- `5d9a252e` — this log's production section, the mutation list and the
  unpinned list (green: 24 passed, measured by the orchestrator).
- `9a7b2aea` — tests g–i, their section, and mutation rows #10–#12
  (`tests-ready`, expected 27); the commit after it corrects this line's own
  hash, which an amend had changed.
- `d5403ea3` — that correction. The gate ran here: **26 of 27**, test (h)'s
  expected denominator wrong.
- `650c6392` — test (h) reads `1 / 1` then `2 / 2` over MID, and the
  denominator's definition goes into the module doc and `mask()`'s contract
  note; the gate section above, the line numbers, and the §8 note. No
  production change. Verdict: **PASS WITH NOTES, merge recommended**.
- the commit after `650c6392` — the verdict's four doc-only findings: the pair
  is §8 (b) and not the gate's `D` (module doc, the `Copy::mask` field doc, the
  test-block preamble, `mask()`'s note and the log's three places), the small-`B`
  caveat compares `B` with the key's grid and names `Copy::pieces` for what it
  is, the unwired `0 / 0` line joins "What is not here yet", and the two
  bound-vs-count comments (`Refused::Cap`'s invariant, the head's `? / N`).
  Comments and prose only: `git diff` over the file in this commit touches no
  code line. `merge-ready`.

`docs/knowledge-base/TODO.md:718` still calls the pair "the gate's own unit".
That file is the register, not this lane's to edit: the owner's line should read
§8 (b) / the named piece-level share, and this note is the flag.

## Open questions carried

- **`N declared` after a refusal is a bound, not a measurement** (the copy's
  piece count). It is printed with `?` for the numerator and the reason names
  the refusal, so no share can be read from it; the doc says so. If a later
  round wants a real denominator it must allocate a coarser one-bit mask.
- **Unknown-stage dwords count against the piece**, matching `why()`'s veto.
  That is the conservative direction and the one the journal would need; if the
  gate ever wants dword-share-with-unknown-stage separately, it is a second
  mask, not a change to this one (the veto itself is now pinned by test (g)).
- **The pair's denominator is the named set, so a small `B` is not a safe
  copy.** A copy of 80 000 pieces with 100 named and all 100 dword-only reads
  `100 / 100`. Compare `B` with the copy's grid — `pieces_of(start + len)` from
  the key the line prints, `len / 64 KiB` only when aligned — and **not** with
  the line's `N pieces` field, which is `Copy::pieces`: the tick's per-frame sum
  of joined-range pieces, which can exceed the grid and is not the grid. `B` is
  bounded by that grid; the module doc and `mask()` say so in one line each.
- **The pair is §8 (b), not the gate's `D`.** `B` is the distinct pieces at
  least one declaration named, pre-join and per copy; `D`'s denominator is the
  head's per-frame sum of joined-range pieces. Same copy, 34 686 `pieces
  declared` at the head and `B ≤ 2 784` in the pair: the pair's share is
  systematically the larger of the two. Never quote it as `D`'s unit.
- **Unwired until the host passes the extent.** Nothing calls `mask` with a
  declaration's `from`/`to` yet, so every copy line and the head print `0 / 0`;
  that is unwired and not a measured zero, and the module doc says so where it
  lists what is not here.
- **The refusals' denominators are bounds.** `Cap` leaves `declared`/
  `dword_only` at zero by an invariant (decided before any piece is counted, and
  a span's piece count cannot change between calls) — commented at the arm;
  `Beyond` can arrive after counting and clears them. The head's `? / N` adds a
  refused copy's grid bound to measured copies' distinct counts under the word
  `declared`, which is why it prints `?` and names the refusal — commented at
  the print.
- **The declaration's extent must be exact** for the pair to be exact: a
  caller that clamps or rounds it moves pieces between `A` and `B`, and the
  mask cannot tell. The wiring commit's test should pin `to - from` against the
  declaration's own length.
