# The census mask: per-copy `dword-only / declared`, tests first

Branch `leotux-census-mask`, worktree `worktrees/census-mask`, from `a607ce8d`
(master, run109's STOP and the join's granularity). One file,
`victory-7900xtx/crates/victory-gpu/src/cardcensus.rs`. Nothing else is touched:
no `host.rs`, no `draw.rs`, no translator, no `TODO.md`, no `strategy.md`, no
`closed-paths.md`.

Lane state: **`tests-ready`**. The state machine is `todo!()`
(`cardcensus.rs:537`), the printer and the cap are real, and the six tests are
RED by construction. No `cargo`, no `rustc`, no test binary, no game, no
systemd unit was run: the orchestrator compiles and runs every gate.

## Why this pair, and what it replaces

`run-dirs/fleet/journal-granularity.md` proved the gate's `D` (0.0002) is the
product of two terms, and that the binding one is the translator's naming rate,
not the join's granularity. Its §8 asks for one confirming instrument: a
per-copy piece mask, `dword-only / declared`, which is the safe (per-piece)
share in the gate's own unit. §8's verdict table is the whole reason this lane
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

- `B` = the copy's own 64 KiB pieces that **any** declaration touched, counted
  once each. It is at most `len / 64 KiB`, the copy's piece count.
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

`Mask` (`cardcensus.rs:303`) holds two bits a piece, packed four to a byte —
`len.div_ceil(64 KiB)` cells, allocated once per copy by the first declaration
that touches it, empty otherwise (`bits: Vec<u8>`).

| | value |
|---|---|
| per piece | 2 bits |
| per copy | `ceil(len / 64 KiB) / 4` bytes |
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
over bytes nothing measured, and the refusal is named rather than guessed. Two
refusal reasons exist: `Refused::Cap` (above) and `Refused::Beyond` (a
declaration whose extent is not inside the copy, which would index a grid that
is not the copy's; that path is production's, and is pinned by no test this
round beyond the type existing).

### The entry point

```rust
pub(crate) fn mask(span: (u64, u64), from: u64, to: u64, class: StoreClass, stage: Stage)
```

`from`/`to` are byte offsets from the copy's start; `to <= from` touches
nothing. It is a **separate call from `declaration()`**, deliberately: T008b's
test `the_pre_join_side_is_declared_before_the_join` pins `declaration` at four
arguments and §"must not change the T008b tests' expectations" holds, so the
extent arrives on a second call rather than in a changed signature. In
production the two are made side by side, once per declaration before the join
(extents are only knowable there — after the join the plan has merged them).

`mask()` is `todo!()` at this head: this round is the tests, the printer and the
bound, not the state machine.

## The six tests

All in `cardcensus::tests`, and each fails at its own first `mask(...)` call —
the panic is `todo!("the per-copy piece mask: the production round")` at
`cardcensus.rs:537`, and rustc reports the caller's line:

| # | test (`cardcensus::tests::…`) | first call | what it pins |
|---|---|---|---|
| a | `a_dword_declaration_over_a_copy_gives_dword_only_equal_to_declared` | `cardcensus.rs:2463` | one dword declaration over a 2-piece copy → `2 / 2`, the pair's fixed place between marks and stages, and the head's `2 / 2` |
| b | `a_typed_declaration_clears_the_dword_piece_it_touches` | `:2488` | dword then typed over half the piece → `0 / 1`: the piece is the unit |
| c | `a_dword_after_a_typed_declaration_still_leaves_the_piece_other` | `:2503` | typed→dword and dword→typed both `0 / 1`: one-way, order-independent |
| d | `two_dword_declarations_over_an_overlapping_piece_count_it_once` | `:2520` | two overlapping dword declarations over 3 pieces → `3 / 3`, each piece once |
| e | `the_copy_line_prints_the_pair_and_the_head_aggregates_it` | `:2533` | two copies at `drained(3.0)` → copies `1 / 2` and `2 / 2`, head `3 / 4`; **not** divided by frames |
| f | `a_copy_above_the_mask_cap_prints_the_named_unknown` | `:2558` | 8 193-piece copy → `dword-only ? / 8193 declared (mask refused: copy 8193 pieces over the 8192-piece cap)`, no `dword-only 0`, head `?` with `(mask refused on 1 copy)` |

Predicted shapes, per test, at this head: **1 failed, 0 passed** each; the whole
module **18 passed, 6 failed, 0 ignored** (24 tests; the 18 pre-existing are
untouched by an assertion-breaking change — the printer only appends a group,
and every existing assertion on these lines is `contains` or an anchor that
sits after the insertion point). At `todo!()` the failure message is the panic,
not an assertion, so the numbers in (a)-(f) are unverified until production —
this round pins *what* they must be, not that they already are.

## The exact focused gate

```
cargo test -p victory-gpu --lib cardcensus --features diagnostics \
  --target x86_64-pc-windows-msvc --profile diag --locked
```

from a shell whose cwd is `victory-7900xtx/` (the pinned 1.98.1 toolchain puts
the Windows std in scope there; see `2026-12-03-t008b-cardcensus.md`). Expected
at this head: **18 passed, 6 failed**, the six names above.

`rustfmt --check --edition 2024` on the file reports the same 8 diffs master
does (all pre-existing, in the T008b/T008c test block); this lane adds none, in
either direction. Under the pinned 1.98.1 rustfmt and the default one.

## The production commits, planned

1. **`census-mask: the mask's state machine`** — `mask()` real: the grid from
   `span`, lazy `bits` sized `pieces_of(span)`, the two refusals, and the
   one-way transitions with the two counters moved as states change. No printer
   change (it is already the shape the tests pin). GREEN for all six; 18
   pre-existing unchanged.
2. **`census-mask: the log names the numbers`** — this log's measured section
   filled from the orchestrator's run.
3. *(separate lane, needs a `host.rs` hunk)* **`host: the declaration's extent
   reaches the census`** — the pre-join call site passes `from`/`to` of the
   declaration's extent beside `declaration()`. Not taken here: `host.rs` is
   T008c/T008d's file, and this round may not touch it. Until it lands, the
   pair prints `0 / 0` in a live run — the instrument exists, the extents do
   not reach it.

## Open questions carried

- **`N declared` after a refusal is a bound, not a measurement** (the copy's
  piece count). It is printed with `?` for the numerator and the reason names
  the refusal, so no share can be read from it; the doc says so. If a later
  round wants a real denominator it must allocate a coarser one-bit mask.
- **Unknown-stage dwords count against the piece**, matching `why()`'s veto.
  That is the conservative direction and the one the journal would need; if the
  gate ever wants dword-share-with-unknown-stage separately, it is a second
  mask, not a change to this one.
- **The declaration's extent must be exact** for the pair to be exact: a
  caller that clamps or rounds it moves pieces between `A` and `B`, and the
  mask cannot tell. The wiring commit's test should pin `to - from` against the
  declaration's own length.
