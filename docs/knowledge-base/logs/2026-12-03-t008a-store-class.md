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
