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
(`every_accepted_store_name_is_classified` derives its candidate set from
the lowering's own match arms inside `Lower::buffer` — the atomics, the
narrow pair and every `(typed, count)` width — and fails when one of them is
unclassified; the hardcoded list survives only as the reverse check, that a
covered name still has an arm, and now compares by exact membership). That
is deliberate: extracting the table into `store.rs` and calling it from the
lowering would change the emitted code's path with no build here to prove it
unchanged.

**Corrected in `0abf3107`.** The first version of that test iterated the
hardcoded list and could only see an arm *removed* from the lowering; an arm
*added* to it stayed green while `store_class` called the new store `OTHER`.
The review section at the end records the measured added-arm RED.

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
| in `encode`, after `put_views`, `views_words[3] = 0` (view 0's class -> `NONE`) — the recipe in the review section; **Windows target, orchestrator** | `an_entry_carries_the_store_class_and_sites` (`shader_cache.rs:627` under the inserted line, `:626` unmutated): left `class: NONE`, right `class: DWORD`, `at: None` unchanged — measured |
| in `put_views`, the class word written as `0` — **measured here, natively** | `views_round_trip_through_their_words` and `a_views_words_are_slot_descriptor_class_sites`; the section reads `[2, 2, 4294967295, 0, …]` with `at` untouched |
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

## Central gates and independent review: FAIL, corrections pending

Measured on `7a467cc4` / docs `d845933b`:

- Host store tests: **13/13**. Marker, two-view class/sites and cache round-trips
  all pass. FORMAT and MAGIC mutations each went RED with the intended distinct
  assertion; the restored marker/round-trip pair passed 2/2.
- Full prefixed serial: **564 passed, 3 failed, 43 ignored**, exactly the three
  established runner-exposure failures and no new name.
- Semantic suite: two failing files reproduce on unmodified master —
  47 image-atomic failures and one image-store-d16 failure. These are baseline
  failures, not a new T008a regression. The mistaken Linux workspace command
  also fails in pre-existing `victory-loader` Windows-only code and is not a
  valid gate for this tree; it is not counted as evidence either way.

The independent verifier (`run-dirs/fleet/t008a-verifier.md`) found no code
defect in its source reading but FAILed the evidence package:

1. The recorded `views_words[2]` mutation changed the first view's `at`, not its
   class. The log proves `at: Some(0)` versus `at: None` while class stays
   DWORD. Index 3 is the class word. No class-corruption mutation has been
   measured; the table above marks the old row invalid instead of claiming it.
2. `every_accepted_store_name_is_classified` checks the hardcoded names but
   cannot detect a new arm added to `Lower::buffer`. Derive the candidate set
   from the actual quoted match arms, keep the d16 composition check, and prove
   the added-arm case goes RED before accepting the coverage claim.

Required before integration: correct the added-arm coverage test, run the
index-3 class mutation with restore, and obtain another independent verdict.
The branch remains unmerged; T008b/c/d and every runtime/journal step wait.

## Review corrections — `0abf3107`, `e69494e4` (state: review correction ready, unmerged)

Worktree HEAD `e69494e4`, pushed to `origin/leotux-t008-journal-census`, in
two commits: the test correction alone (`0abf3107`, test-only), then a
comment-only pass over `store.rs` (`e69494e4`) for the three comments the
production step had made false. No production expression, constant, signature
or `lower.rs` line changed. `lower.rs` is byte-identical
(`git rev-parse HEAD:…/lower.rs` = `82c88256…`, sha256
`22f7453467261a58fb626b70fc67860750c43b7105477e4b03d0a6a0b9264d9d`) and
`shader_cache.rs` is untouched (sha256
`cfa98f0edab5f24d8f3d08194be69e789f85541c630b548c5a5ea8a85e243d27`), so the
Windows-target test and the emitted code are the ones the verifier read.

`cargo fmt` is **unavailable** here — `cargo fmt --version` →
`error: 'cargo-fmt' is not installed for the toolchain` — and installing one
is out of scope, so the new code was formatted by hand to the file's style.
Style is not gate evidence either way.

### F2 — the coverage test derives its candidates from `Lower::buffer`

`store.rs:340-375` (`lowering_store_arms`) slices the classification region
into the three matches that admit an access and reads their quoted arms:
`name.strip_prefix("buffer_atomic_")` through `Some(_) => return Err(name)`,
the `narrow` match through `let d16`, and `let (typed, count) = match plain`
through `_ => return Err(name)`. Each atomic becomes `buffer_atomic_<op>`,
each narrow arm is taken as written, and each width becomes
`buffer_store_<width>` (the three strip prefixes end in `_`; a width never
does). `store.rs:414-447` then requires every one of those names to classify
and not be `OTHER`, so an arm added to the lowering is judged without anyone
editing `store.rs`.

Three checks remain beside that forward direction:

- the reverse direction (`known_store_arms`, `store.rs:384-401`): every name
  the table covers still has an arm, now by exact membership rather than
  substring, so a lone removed `format_x` arm cannot hide inside
  `format_xyzw`;
- the `_format_d16_` composition: every derived `format_*` arm's d16 spelling
  must classify and carry the same class — the check that found the original
  `format_d16_x` hole;
- the anchors themselves: a missing classification region panics naming the
  string it looked for, instead of passing over an empty set.

**Residual scope (cosmetic, recorded).** `lowering_store_arms` reads only the
three anchored matches inside `lower.rs:12956-13000`. A store admitted by an
arm outside them — an earlier return, a new match, a non-literal pattern —
would not be derived, so the coverage test would not judge it. It fails
closed: an unnamed name is `OTHER`, and `OTHER` is never `covered()`, so the
journal cannot wrongly clear such a store; only the census could miss its
site. Closing it would mean asserting every `buffer_store_`/`buffer_atomic_`
literal in the whole `fn buffer` body is in the derived set, or scanning the
whole body — a test change, not made here.

**Measured added-arm RED.** Inserted into `Lower::buffer` at `lower.rs:12995`,
immediately after the `dwordx4` arm, and nothing else:

    Some("dwordx8") => (false, 8),

    cd victory-7900xtx
    CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-shader --lib \
        store::tests::every_accepted_store_name_is_classified

    test emit::store::tests::every_accepted_store_name_is_classified ... FAILED
    panicked at crates/victory-shader/src/emit/store.rs:420:13:
    assertion `left != right` failed: buffer_store_dwordx8 is accepted and must have a class
      left: OTHER
     right: OTHER
    test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 233 filtered out
    exit 101

Log `run-dirs/review-gates/t008a/added-arm-red.log`. This is exactly the case
the previous test stayed green on: the name appears nowhere in the hardcoded
list, and the only trace of the new arm is in `lower.rs`.

**Restore.** `git checkout -- victory-7900xtx/crates/victory-shader/src/emit/lower.rs`;
then sha256 back to `22f74534…`, `git diff --stat HEAD -- <lower.rs>` empty,
`git status --short` showing only this log, and the same command re-run:
`1 passed; 0 failed` (`added-arm-restored.log`).

### F1 — the class word is index 3, measured natively; the Windows recipe handed over

The old recorded mutation `views_words[2] = 0` moved view 0's `at`
(`u32::MAX` → `0`), not its class: the section is `[count, slot, at, class,
sites]` a view, the order `put_views` writes (`store.rs:178-192`).

Two native measurements, both run in this correction:

1. `a_views_words_are_slot_descriptor_class_sites` (`store.rs:565-…`) pins
   the whole section — `[2, 2, 4294967295, 1, 1, 4, 8, 9, 2]` for a
   DWORD/no-`at` view and a DWORD|ATOMIC/`at`-8 view — and then reads a
   section with index 3 zeroed back as `class: NONE` with `slot`, `at` and
   `sites` where they were. "Index 3 is the class word" is therefore
   measured, not inferred.
2. With `put_views`'s class word written as `0` (`store.rs:188`,
   `u32::from(view.class.bits())` → `0`), the store suite went
   `12 passed; 2 failed`: `views_round_trip_through_their_words`
   (`left: … class: NONE …` for all three views) and
   `a_views_words_are_slot_descriptor_class_sites`
   (`left: [2, 2, 4294967295, 0, 1, 4, 8, 0, 2]` — index 2 still
   `u32::MAX`, indices 3 and 7 zeroed). Restored: sha256 back to
   `53b86591…`, suite `14 passed; 0 failed`. Logs
   `native-class-word-mutation.log`, `native-class-word-restored.log`.

**The index-3 mutation the orchestrator applies and reverts.** The class-word
control in the cache test cannot run on Linux (`shader_cache` is
`#[cfg(windows)]` in `victory-gpu`), so this is a recipe with a predicted
message:

- File: `victory-7900xtx/crates/victory-gpu/src/shader_cache.rs`
- Function: `encode` (`:356`), between the section writer and the loop that
  appends its words (`:424-426`).
- Before:

      let mut views_words = Vec::new();
      store::put_views(&views, &mut views_words);
      for views_word in views_words {

- After — one inserted line, nothing else:

      let mut views_words = Vec::new();
      store::put_views(&views, &mut views_words);
      views_words[3] = 0; // MUTATION: view 0's class word -> NONE
      for views_word in views_words {

- For the test's first view (`slot: 0, at: None, class: DWORD, sites: 2`) the
  section is `[2, 0, 4294967295, 1, 2, 4, 8, 9, 1]`; index 3 is `DWORD` and
  becomes `0`, which is `NONE`.
- Predicted failure: exit 101, panic at
  `crates/victory-gpu/src/shader_cache.rs:627:9` under the inserted line (626
  unmutated), `assertion left == right
  failed`, left `stored_views: Some([StoredView { slot: 0, at: None, class:
  NONE, sites: 2 }, StoredView { slot: 4, at: Some(8), class: DWORD|ATOMIC,
  sites: 1 }])`, right the same with `class: DWORD`. The *only* field that
  differs is `class`: `slot: 0`, `at: None` and `sites: 2` stay put, which is
  what makes this a class control and not the old `at` control.
- Why the test can see the class at all: `HostShader` derives `PartialEq`
  (`victory-shader/src/emit/mod.rs:399`), `StoredView` does too
  (`store.rs:127`), and `:626` compares the whole struct, so `class` is part
  of the comparison rather than a field the assertion skips.
- Restore: delete the inserted line; `git diff --exit-code --
  victory-7900xtx/crates/victory-gpu/src/shader_cache.rs` must print nothing
  (sha256 back to `cfa98f0e…`), then re-run the gate and expect `1 passed`.

### Commands the orchestrator runs for the Windows-target gates

    systemctl --user list-units 'gta6*' --state=active --no-legend   # must print nothing
    cd victory-7900xtx
    # baseline: the two new-format tests on the Windows target
    CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib \
        --target x86_64-pc-windows-msvc \
        an_entry_carries_the_store_class_and_sites the_entry_marker_moves_with_the_store_class
    # the index-3 mutation above, then this alone: RED at :627, left class NONE
    CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib \
        --target x86_64-pc-windows-msvc an_entry_carries_the_store_class_and_sites
    # revert, confirm the file is clean, re-run: 1 passed
    git diff --exit-code -- crates/victory-gpu/src/shader_cache.rs
    # the round-trip control (its shader has stored_views: None)
    CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib \
        --target x86_64-pc-windows-msvc translations_come_back_from_the_cache
    # the native store suite on this tree (measured 14/14 here; re-measure in the gate env)
    CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-shader store

Nothing else moved, so the earlier `FORMAT`/`MAGIC` mutations and their
restores remain the controls for the marker test.

### Native commands run in this correction

| command (from `victory-7900xtx`) | result |
| --- | --- |
| `cargo test -p victory-shader store` at `0abf3107` | **14 passed, 0 failed**, 220 filtered (was 13; + the layout test) |
| `cargo test -p victory-shader --lib store::tests::every_accepted_store_name_is_classified` with the `dwordx8` arm at `e69494e4` | **1 failed**, exit 101, message above |
| the same command after `git checkout -- lower.rs` | **1 passed**, `added-arm-restored.log` |
| `cargo test -p victory-shader store` with `put_views`'s class word at `0` | **12 passed, 2 failed** (the two class-reading tests) |
| `cargo test -p victory-shader store` after that restore | **14 passed, 0 failed** |
| `cargo test -p victory-shader store` at `e69494e4` (comments only) | **14 passed, 0 failed** |

All builds `CARGO_BUILD_JOBS=2 nice -n 19`, after
`systemctl --user list-units 'gta6*' --state=active` printed nothing.

### What this correction did not verify, and why

- The Windows-target test itself: a subagent may not run a Windows-target
  test binary or a Wine test. The index-3 recipe is the hand-over; its
  message is predicted, not measured.
- `cargo test --workspace --locked`: fails in pre-existing Windows-only
  `victory-loader` code on Linux (verifier F3), unchanged here and not a
  valid gate for this tree.
- The full `victory-gpu --lib` suite (610 tests) and the semantic suite:
  orchestrator gates, last measured on `7a467cc4`.
- `emit/mod.rs`'s multi-leaf comment (`:1073-1075`) and the `Views::Known`
  clone in `encode` (`shader_cache.rs:420-423`): recorded cosmetic findings,
  left as they are — the second is a borrow-shape change, and this lane keeps
  its diff to the two findings plus the stale comments in its own file.

State: **review correction ready, unmerged.** Next gate: the index-3
Windows mutation with its restore, the two new-format tests and the
round-trip control on the Windows target, then a second independent verdict.
T008b/c/d and every runtime/journal step still wait.

## Central gates and second verdict — PASS, merged

Windows-target gates at `0f81c2fb`, in the prefixed gate environment
(`run-dirs/review-gates/gate-environment.md`; this is the vkd3d-proton prefix,
not Wine's own `d3d12` pair):

- Index-3 class mutation (`views_words[3] = 0` in `encode`) **killed** the
  target with exactly the predicted difference: panic at
  `shader_cache.rs:627:9`, left `class: NONE` vs right `class: DWORD`,
  `slot`, `at: None` and `sites` unchanged
  (`run-dirs/review-gates/t008a/index3-mutation-windows.log`).
- Restored control: `an_entry_carries_the_store_class_and_sites`,
  `the_entry_marker_moves_with_the_store_class` and
  `translations_come_back_from_the_cache` → **3 passed**
  (`restore-index3-control.log`).
- Full prefixed serial: **565 passed, 2 failed, 43 ignored**, the two
  failures being the established descriptor exposure pair
  (`descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`,
  `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`)
  and no new name (`full-0f81c2-serial-prefixed.log`). The third historical
  exposure failure, `titlewrite::tests::sites_are_not_written_into_the_source_tree`,
  passes in this environment.
- Second independent verdict: **PASS WITH COSMETIC NOTES** — both required
  corrections met; the only residual is this log's citation nits and the
  derivation-scope note above.

Merged into master with the T042 stack's integration rule; the lane's
runtime/journal work (T008b/c/d) still waits and no runtime request follows
from a census.
