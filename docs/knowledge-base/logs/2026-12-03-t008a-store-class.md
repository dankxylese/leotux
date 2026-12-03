# T008a: the store class, as a seam with its contract pinned

Branch `leotux-t008-journal-census`, worktree `worktrees/t008-journal-census`,
from `6d79d010`. Commits `38ec7f6b` (the seam) and `c01d7999` (the tests), both
pushed to `origin`. Nothing was built or run: `cargo`, `rustc`, Wine and the
game were all held because Run101/Run102 were the owners' (Run102,
`gta6-leotux-run102-t017-verify.service`, active throughout), and this stage
forbids them anyway. No `host.rs`, `shadow.rs`, `draw.rs`, `scripts`, `TODO`,
`cardcensus`, declaration or journal code was touched.

## What exists now

`victory-7900xtx/crates/victory-shader/src/emit/store.rs` (new,
`pub mod store` from `emit/mod.rs`), all of it unread by production:

- `StoreClass` — a u8 set: `NONE`, `DWORD`, `NARROW`, `TYPED`, `ATOMIC`,
  `OTHER`; `or`, `holds`, `covered`, `bits`, `from_bits` (refuses bits it does
  not name), a `Debug` that prints the union. `DWORD` is not the zero value:
  `NONE` is, so nothing can default into the one class the journal may cover.
- `store_class(name)` — the lowering's table, with `format_class` handling the
  `_format_d16_` spelling the lowering strips before its own match. A store
  the table does not name is `OTHER`, never `DWORD`; a load is `None`.
- `StoredView { slot, at, class, sites }` and `merge_views` — one entry per
  `(slot, at)`, classes unioned and sites summed *before* any dedup.
- `put_views` / `take_views` — the four words a view will take in a cache
  entry (slot, dword, class, sites) and `Views::{Unknown, Known}`, with a
  reader that refuses a section it cannot read whole instead of defaulting a
  class. The two-word `0x4c00_0003` shape is refused by construction: it runs
  out of words before the count is met.

`lower.rs` is untouched; the class table is tied to it by a test instead
(`every_accepted_store_name_is_classified` re-reads `lower.rs` between
`let store = name.starts_with("buffer_store_")` and the address operand that
follows the `(typed, count)` match, and fails if an arm is missing or a
covered arm is gone). That is deliberate: extracting the table into
`store.rs` and calling it from the lowering would change the emitted code's
path with no build here to prove it unchanged.

## The contract, pinned

`shader_cache::tests::the_entry_marker_moves_with_the_store_class` is **RED by
design** and is the gate for the production step:

    FORMAT == 0x4c00_0004      (today 0x4c00_0003)
    MAGIC  == b"VSL4"          (today b"VSL3")

`FORMAT` is part of `build()`, hence of the cache key; `MAGIC` is the entry's
own first four bytes, hence the refusal an old entry meets. Both must move
with the entry's words: the key alone cannot protect an entry read through
another key, and the marker alone would leave the old key serving entries the
new decode cannot read.

Green tests in `store`: every accepted store name classified; only the dword
family covered; unknown store `OTHER`; MTBUF classified but refused (with the
refusal guard pinned by text); merge before dedup with saturation; both word
shapes round-trip; the old section refused; the default class `NONE`.

One real defect was caught by the coverage test before either commit: the
first `store_class` handled `format_x` but not `format_d16_x`, because the
lowering strips the `d16` before matching and a name-based table sees the raw
spelling. `format_class` strips it; the coverage test is what found it, which
is the argument for keeping the composed-name list rather than a handful of
examples.

## Focused commands (only after the active-unit hold is clear)

    systemctl --user list-units 'gta6*' --state=active --no-legend   # must print nothing
    cargo test -p victory-shader store            # store's eight tests, any host
    cargo test -p victory-shader store::tests::every_accepted_store_name_is_classified
    cargo test -p victory-gpu --lib the_entry_marker_moves_with_the_store_class   # RED expected

`shader_cache` is `#[cfg(windows)]` in `victory-gpu`, so the RED test runs on
the Windows target (the tree's `x86_64-pc-windows-msvc` build), not on a plain
Linux `cargo test -p victory-gpu`.

## Unchanged controls

- `TRANSLATOR_VERSION` (`0x4c00_0006`-series): untouched. The seam changes no
  translation.
- `shader_cache::FORMAT` and `MAGIC`: untouched.
- `HostShader.stored_views`: still `Option<Vec<(u8, Option<u32>)>>`.
- `encode`/`decode`: untouched; the bytes an entry holds today are the bytes it
  held before these commits.
- `lower.rs`, `store`'s own emitted code path: untouched. Nothing imports
  `emit::store` outside its tests, so the SPIR-V cannot move.
- `docs/design.md`, `TODO.md`, `strategy.md`: untouched.

## Next step's minimal production diff (after the RED is measured)

1. `emit/mod.rs`: `stored_views: Option<Vec<store::StoredView>>`; `stored_views()`
   builds `StoredView` and returns `merge_views(out)` instead of sort+dedup.
2. `shader_cache.rs`: `FORMAT = 0x4c00_0004`, `MAGIC = b"VSL4"`, and the last
   block of `encode`/`decode` replaced by `store::put_views`/`store::take_views`
   (`Views` → `Option<Vec<StoredView>>` at the struct boundary).
3. `pipeline.rs`: `Translated.stored` follows the field's type (no logic).
4. `draw.rs`: `may_write` reads the struct (slot, at) — the eight-dword window
   and `narrow_declarations` are unchanged; the class it ignores until the
   census lands.
5. That is the whole step: no declaration site, no plan, no counter.

Risk to watch at that step: `stored_views()`'s `sort_unstable(); dedup()`
becomes `merge_views`, so a shader with two stores through one descriptor now
emits one entry with `sites = 2` — intended, and the tests above are what pin
it.

## Production step — `7a467cc4` (pushed; `7a467cc4` is the lane HEAD for this step)

The RED the orchestrator measured at tests-only `c01d7999` / docs HEAD
`6dacc1db`: store's 13 tests passed (the eight new ones among them) and
`shader_cache::tests::the_entry_marker_moves_with_the_store_class` exited 101
on the first assertion — `FORMAT` left `1275068419` (`0x4c000003`), right
`1275068420` (`0x4c000004`) — so `MAGIC` was never reached. Logs:
`run-dirs/review-gates/t008a/store.log`, `red-format.log`.

What `7a467cc4` changes, and nothing else:

- `emit/mod.rs`: `HostShader::stored_views` is
  `Option<Vec<store::StoredView>>`; `stored_views()` computes the class once
  per store instruction (`store::store_class(name)`, `OTHER` if unnamed) with
  `sites: 1`, and ends in `store::merge_views(out)` where it ended in
  `sort_unstable(); dedup()`.
- `shader_cache.rs`: `FORMAT = 0x4c00_0004`, `MAGIC = b"VSL4"`; `encode`
  writes the section through `store::put_views`, `decode` reads the entry's
  remainder as words through `store::take_views` and refuses a section that is
  not whole (`!rest.len().is_multiple_of(4)`, a `None` from `take_views`, or
  words left over).
- `pipeline.rs`: `Translated::stored` follows the field's type.
- `draw.rs`: `may_write` and the two `stored:` parameters take
  `Option<&[StoredView]>`; the predicate is character-for-character the old
  one (`v.slot == slot && v.at.is_none_or(|at| at.abs_diff(dwords) < 8)`), the
  class is never read.
- `shader_cache::tests::an_entry_carries_the_store_class_and_sites`, added
  here because it cannot fail before the section existed.

No `TRANSLATOR_VERSION` bump: the DXIL and the binding scheme are unchanged;
the cache key moves with `FORMAT`, so every shader is retranslated once.

## Expected GREEN (not measured here; no build in this stage)

    systemctl --user list-units 'gta6*' --state=active --no-legend   # must print nothing
    cargo test -p victory-shader store              # 13, the eight unchanged
    cargo test -p victory-gpu --lib --target x86_64-pc-windows-msvc \
        the_entry_marker_moves_with_the_store_class an_entry_carries_the_store_class_and_sites
    cargo test -p victory-gpu --lib --target x86_64-pc-windows-msvc translations_come_back_from_the_cache
    cargo test --workspace --locked                 # the CI gate's shape

`translations_come_back_from_the_cache` is the round-trip control: it writes
and reads an entry through the new section (its shader has `stored_views:
None`, so the `u32::MAX` shape is what it exercises).

## Mutation controls (each must kill exactly the test named)

| mutation | must fail |
| --- | --- |
| `FORMAT` back to `0x4c00_0003` | `the_entry_marker_moves_with_the_store_class` |
| `MAGIC` back to `b"VSL3"` | the same test, second assertion (the round-trip test still passes: it writes and reads with the same marker) |
| in `encode`, after `put_views`, `views_words[2] = 0` (class dropped) | `an_entry_carries_the_store_class_and_sites` only — the marker test cannot see it |
| in `store::format_class`, `"dwordx4"` accepted as `TYPED` | `the_dword_family_is_the_only_covered_class` |
| in `decode`, `Views::Known(views) => Some(views)` replaced by `=> Some(Vec::new())` | `an_entry_carries_the_store_class_and_sites` |
| in `stored_views()`, `a.dynamic.is_none().then_some(dwords)` → `Some(dwords)` | no unit test; see the declaration control below |

## Declaration control (no counter moved, and this is why)

The `(slot, dword)` set `stored_views()` produces is unchanged: the two push
sites carry the same expressions (`rp.slot`,
`a.dynamic.is_none().then_some(dwords)`, `Some(0)` for `Source::Built`), and
`merge_views` sorts by `(slot, at)` and collapses equal pairs — the same order
and the same membership `sort_unstable`/`dedup` gave. `may_write` is the same
predicate on the same fields, `narrow_declarations` and `write_skip` are
untouched, and `CARD_KINDS[4]/[5]` (`draw.rs:4953`) therefore counts what it
counted. A review can confirm this from `git diff 7a467cc4^ 7a467cc4` alone:
the only changed expressions are the tuple→struct literal and the final merge.

Emitted code: `lower.rs` is untouched and nothing in the lowering reads
`emit::store`; `cargo test --workspace` plus the semantic suite
(`python -I scripts/run_semantic_tests.py tests/semantic`, which compares
`spirv-val`-valid output) are the controls, and no test's expected output is
edited here.

## Drift and open items

- `decode`'s `HostShader` literal was re-indented (it was an 8-space block);
  whitespace only.
- A store whose descriptor the code picks among several leaves counts one
  site at each view it may name, so `sites` errs high. That is the safe
  direction for a mark-cost ceiling and is stated in `stored_views()`.
- Sites are a static count per instruction, not per execution; the census's
  ceiling multiplies by invocations later, in `cardcensus`, not here.
- The full retranslation the `FORMAT` bump forces is one-time and expected;
  it is not a regression to be timed.
