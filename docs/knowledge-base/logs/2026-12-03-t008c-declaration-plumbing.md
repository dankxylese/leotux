# T008c: the card census's declaration and plan plumbing — tests only

Branch `leotux-t008c-declaration-plumbing`, worktree
`worktrees/t008c-declaration-plumbing`, from `3bb4f956` (master, after T008b's
merge). Commits, pushed to `origin`:

- `915ffe07` — the tests and this log, no production change (`tests-ready`).
- `62a282e6` — production 1: `crate::cardcensus::line(frames);` beside
  `late_line(frames)` at the meter, and the `#[ignore]` deleted with it.
  Measured at that head: **14 passed, 4 failed, 0 ignored**
  (`run-dirs/review-gates/t008c/gate-62a282e6.log`).
- `a1384616` — production 2: `declares()`, and the store class and declaring
  stage carried to the joined range.
- `fc75fddf` — production 3: `declaration` per pre-join range, `planned` beside
  both pushes (and the trailing-comma fix in the tests' argument splitter).
- `5714520c` — production 4: `State::sites` in `bind`, `pending` from
  `dispatch` and `drew`.
- `ff4f618c`, `f349f808`, `76a56553`, `bf606f62` — the callers of
  `gpu_writes` outside `draw.rs` (the compile break commit 2 left in four
  submodules), the imports to match, the log's line numbers, and the ranges'
  readers.
- `62840a23` — the ten call sites the first compile found
  (`draw/texback_test.rs`, `host/card_steps.rs`, `host/upcheck.rs`, and
  `u64::from(span.pieces)` at the two plan sites).
- `6feb63c6` — the fixture file's imports in one sorted group.
- `935785df` — the census-key card's own over-strict rule (one `planned`
  call), rewritten to the invariant that matters.
- `98f7823f`, `209837bd` — the verifier's S1 (the list's dedupe key now carries
  the class and the stage), C1-C6, and two host tests that drive the seam; then
  the monotonicity correction the second verdict asked for.
- `86639ea1` — V1: `StoreClass::NONE` absorbing in the join, the
  identical-extent test in both orders, the `D` consequence in the module doc
  and here, and N1-N5.
- this commit — V2: `picked::with` tests the whole range, not the extent, so a
  picked look is added beside a classed declaration instead of vanishing; the
  non-feature warnings silenced; the measured serial and the latent `NONE`
  identities recorded. `production-ready`, awaiting the verdict gate.

The tests commit touches one file, `victory-7900xtx/crates/victory-gpu/src/
cardcensus.rs`; the drain commit adds `host.rs` and takes no hunk in `draw.rs` or
`shadow.rs`. `TODO.md` is untouched. Nothing was built, run or launched in
either commit: no cargo, no Windows target, no Wine, no game unit — the
orchestrator measures every gate.

## What this round is

T008b landed the counters with nothing calling them. Its acceptance contract for
this ticket is its log's §"What T008c must plumb for any of this to be live" and
§"T008c contract: what this lane carries forward unfixed". This commit writes
the cards for that contract — five new tests plus four existing ones whose
expected line changes — and nothing else. The call sites themselves are the next
round, so the RED measured here is "no caller", which is the only evidence that
the cards constrain anything.

## The design the production round implements

1. **The class travels to the joined range.** `may_write`'s predicate becomes
   `declares(stored, slot, dwords) -> Option<StoreClass>` (union over the same
   eight-dword window, so `may_write` stays its `.is_some()` and the declaration
   set is unchanged); `Step::GpuWrite` gains the class, `Declared` becomes a
   struct with it, and the submission join at `host.rs:5180-5199` OR-unions it
   into `CardRange`. An unknown view arrives as `StoreClass::NONE` — never a
   default — so the piece lands in `unknown view` and not `other class`.
2. **`CardRange` also carries the declaring `Stage`** (compute / graphics /
   unknown), which is what the covered split and the `unknown stage` veto need.
3. **`declaration(span, class, stage, pieces)` once per pre-join range**, in the
   per-copy block of `card_before`, before the merge.
4. **`planned(...)` once per joined `CardRange`, beside the push**, in both
   loops that push one (the declared ranges and the looked ones).
5. **`pending(span, sites, invocations)`** from `State::dispatch` (`Some`, the
   dispatch's threads) and `State::drew` (`None`), with `State::sites`
   accumulated in `bind` from T008a's `StoredView::sites`.
6. **`crate::cardcensus::line(frames);`** in the `meter_lines` closure beside
   `late_line(frames)`, and the `#[ignore = "T008c …"]` on
   `the_drain_is_one_call_at_the_meter_lines_site` deleted **in the same
   commit**: `the_contract_accepts_the_real_source_with_the_call` fails if the
   call exists while the attribute stays.

### The one behaviour change: `not compared` becomes `no twin`

`why()` maps the plan's `compared == false` to `Why::Whole`, printed `not
compared`, and that is outside `U` — but the plan's only two reasons not to
compare a range are `twin` false (no "before" side) and `room` false (no space
in the compare's results). Neither means "fetched whole by choice": both mean
the piece cannot be named, which is exactly what `U` counts. So the bucket's
printed name becomes `no twin` and `U = view + stage + no twin`. It is the same
`Why` variant in the same slot (`Why::Whole`, whose doc now says what it holds),
so the partition property and every count are unchanged — only the label and
the prose are. No signature changes: `declaration` still takes four arguments
and `planned` eight (see "not pinned", below, for the one flag that would need
a ninth).

## The tests (18, one ignored)

New, in `cardcensus::tests`:

1. `a_piece_the_compare_never_ran_for_is_no_twin` — a `compared = false` range
   is `no twin` and counted with `U`, and a compared-but-uncovered piece is
   `other class`, never `no twin`.
2. `the_plan_counts_every_joined_range_with_its_own_class_and_stage` — one
   `cardcensus::planned(` per `CardRange`, in the block that pushes it (so
   nothing plans a subset), keyed `shadow.span()`, `1` range, `span.pieces`,
   the class and stage as values (no `Class::`/`StoreClass::`/`Stage::`
   literal, so an unknown view cannot be defaulted), coverage from the class,
   and `compared`/`picked` equal to what the push gives its own range.
3. `the_pre_join_side_is_declared_before_the_join` — one
   `cardcensus::declaration(`, in `card_before`, inside a loop over the
   declared ranges and not the loop that builds the joined ones (the join's
   loop is the one that calls `shadow.card_span(`).
4. `a_draw_and_a_dispatch_each_count_their_pendings_once` — exactly two
   `cardcensus::pending(` in `draw.rs`, one in `fn dispatch` with `Some(…)` and
   one in `fn drew` with `None`, both keyed by the copy's `.span()` and handing
   `sites`; and `fn bind` accumulates them.
5. `the_census_key_is_the_span_traffic_records` — `key()` is `traffic`'s
   `{start:#x}+{len:#x}`, every `traffic::moved(` in `host.rs` records
   `shadow.span()`, and the census's `planned`/`declaration` are keyed the same
   way. (The two `traffic::moved` sites already pass `shadow.span()`; that half
   is a guard, and it is why the join is right rather than only possible.)

Updated: `a_multi_frame_tick_s_parts_add_up_to_its_whole`,
`classes_union_and_never_default_to_dword`,
`fallback_reasons_partition_declared_pieces` and
`the_key_is_printed_in_traffic_s_own_form` now expect `no twin` where the line
said `not compared`; T008b's other nine are untouched, including the drain
contract and its acceptance control (the machinery the ignore trap needs).

## Predicted RED at this commit

Focused, Windows target, `cardcensus` filter: **8 passed, 9 failed, 1 ignored**
(the ignored one is the drain contract, unchanged).

| test | fires | says |
| --- | --- | --- |
| `a_multi_frame_tick_s_parts_add_up_to_its_whole` | `assert!(head.contains("… no twin 0)"))` | the head prints `not compared 0` |
| `classes_union_and_never_default_to_dword` | same, `no twin 0` | `not compared 0` |
| `fallback_reasons_partition_declared_pieces` | same, `no twin 5` | `not compared 5` |
| `the_key_is_printed_in_traffic_s_own_form` | `ends_with(… no twin 0 …)` | `not compared 0` |
| `a_piece_the_compare_never_ran_for_is_no_twin` | `!head.contains("not compared")` | the label |
| `the_plan_counts_every_joined_range_with_its_own_class_and_stage` | `!inside.is_empty()` | `no cardcensus::planned( in card_before` |
| `the_pre_join_side_is_declared_before_the_join` | `call_in(…)` panics | `no cardcensus::declaration( in it` |
| `a_draw_and_a_dispatch_each_count_their_pendings_once` | `calls(DRAW,"pending").len() == 2` | 0 calls |
| `the_census_key_is_the_span_traffic_records` | `call.unwrap_or_else(…)` | `no cardcensus::planned( in it` |

Every one is an assertion or a `panic!` from a checker, not a compile error: the
tests use only the API that exists at `3bb4f956`.

## Measured at `915ffe07` — and the protocol deviation

The orchestrator's focused run on the Windows target
(`run-dirs/review-gates/t008c/red-tests-only.log`) reported **13 passed, 4
failed, 1 ignored**. The four are the source cards, each failing for its stated
reason: `the_plan_counts_every_joined_range_with_its_own_class_and_stage`
(host.rs: no `cardcensus::planned(`),
`the_pre_join_side_is_declared_before_the_join` (no
`cardcensus::declaration(`), `a_draw_and_a_dispatch_each_count_their_pendings_once`
(0 calls, 2 expected), `the_census_key_is_the_span_traffic_records` (no
`planned(`).

**Deviation, disclosed.** The five label REDs above were not red because the
tests commit also carried the production label change — the two format strings
in `render` (then lines 483 and 559) that print `no twin` where the line said
`not compared`, plus the prose that goes with them. That is a production change,
and the protocol is tests alone in the tests commit: the label belonged in a
production commit, and this one should have been unreachable until then. It is
not a weakening of the pin — the four `no twin` expectations and
`a_piece_the_compare_never_ran_for_is_no_twin` do constrain the label — but it
is the wrong commit, and any later review of this lane should read it as such.

The missing RED was measured as a mutation control: with only those two source
lines reverted to `not compared`, the same focused run is **8 passed, 9 failed,
1 ignored** — exactly the prediction above
(`run-dirs/review-gates/t008c/mutation-label-reverted.log`). The worktree was
restored afterwards and is clean. So each of the nine cards is known to fail
without its production change, which is what the tests-only commit was for.

## Production 1: the drain call (done)

`host.rs:11282` (every line number in this log is the head of this round — the
commit that carries it) — one statement, in the `meter_lines` closure's own body
(11255-11532), immediately after `late_line(frames);` and before the `if !five`
at 11363:

```rust
            late_line(frames);
            #[cfg(feature = "diagnostics")]
            crate::cardcensus::line(frames);
            crate::queue::behind_line(frames);
```

The `#[cfg(feature = "diagnostics")]` is not decoration: the module is
`#[cfg(all(windows, feature = "diagnostics"))]`, so an ungated call would break
the non-features build. It is the shape the closure already uses for
`spans::line` and `attrib::line`. The drain contract reads the call's own line
(trimmed) as `crate::cardcensus::line(frames);`, which is the form
`the_contract_accepts_the_real_source_with_the_call` put there.

The `#[ignore = "T008c …"]` on
`the_drain_is_one_call_at_the_meter_lines_site` is deleted in the same commit,
so the contract now runs instead of being skipped. Checked by hand against the
source text before committing (no compiler): one `cardcensus::line(frames);`,
one `cardcensus::line(`; not in `fn late_line` (4291-4424); the innermost brace
pair around it is the meter closure's own (11255-11532); outside every
five-region (11250-11252, 11254, and the early-out 11363-11532). Twelve lines
later the five-second lines begin, as before.

## Production 2-4: the class, the plan and the pendings

**2 (`a1384616`).** `may_write`'s predicate becomes `declares()`, which returns
the class instead of a bool: the union of the store classes of the views the
translation names, `None` when the translation names its stores and this view is
not one of them, and `Some(StoreClass::NONE)` when it cannot tell. Every call
site passes what `may_write` returned as `true` (a view declared because
`VICTORY_WRITE_SKIP=0` or because the shader stores nothing has no class of its
own). `Step::GpuWrite`, `Declared` and `CardRange` carry the class and the
stage; `Shadow::gpu_writes` takes and forwards both; the join unions the class
over overlapping declarations and drops the stage to `None` when two of them
disagree — an unnameable range, which is the conservative answer, never a guess.
`picked::with` gives a range found written through a view nobody declared
`NONE`/`None`.

**3 (`fc75fddf`).** `cardcensus::declaration` once per pre-join declaration, in
a loop over the copy's declared ranges, with the span each would take as the
compare takes it (`CardSpan`, computed once before the loop so the loop the
scanner looks for is the pre-join one). `cardcensus::planned` beside both
`CardRange` pushes: the declared ranges pass the joined class and stage,
`compared`, `covered = compared && class.covered()` and `picked: false`; the
looked ranges pass `NONE`, `Unknown`, `class.covered()` and `true`, and say so —
nothing declared them.

**4 (this commit).** `State::sites` sums T008a's `StoredView::sites` over the
stages `bind` binds, and `State::stage` was set there in 2; `State::dispatch`
passes `Some(groups × group size, saturating)` and `State::drew` passes `None`,
per copy, from `HostList::take_declared` — a per-list set of the copies the
command declared through, drained by each command and at the start of `bind` so
a dropped command leaves none behind.

**The encoding, and why it is not a census type.** `StoreClass` (T008a) and
`Option<bool>` (`Some(true)` compute, `Some(false)` pixel, `None` unnameable)
are what a build without the feature can hold: no `cardcensus` item is
reachable outside a `#[cfg(feature = "diagnostics")]` line, so the module, its
`Stage` and its call sites compile out exactly as T008b left them.
`State::sites` and `Deferred::declared` are `cfg`-gated fields (`#[derive(Default)]`
takes them with the feature, as `State::user` already does). `CardRange` needed
no field at all: the census reads the class and the stage from the locals beside
the push, and the two fields this round first added were dropped at the first
verdict (C1, below) — they had no reader, and a build without the feature would
have carried them dead.

**The one test-side edit.** `arguments()` counted the trailing comma a
rustfmt-shaped multi-line call carries as an empty argument (9 where the call
takes 8). It now drops empty trailing arguments, so `planned(...)` written over
several lines has its eight. No pin changed — the arity assertions are still 8
and 4, and the drain's own scanner never used the helper.

**The callers a grep missed.** Changing `gpu_writes`'s signature in 2 left
eleven calls in `host/card_steps.rs` (2), `host/upcheck.rs` (9),
`host/place.rs` (1) and `memory.rs` (1) — thirteen in all — on the old arity.
They are writers no view named (a card-side copy, a placed copy, a page brought
up to date), so they now pass `StoreClass::NONE, None`: nothing says a dword
journal would cover them, which is the census's `unknown view`. `host.rs`
re-exports the class (`pub(crate) use`) so its submodules reach it through
`use super::*`, and the two whose calls stand in a nested `mod tests` import it
by name as well, so nothing rests on a glob chain; `memory.rs` names the path
once. The lane's history is
compile-clean from this commit, not from 2: no compiler ran here to catch it,
and the first focused gate will be the first to see the whole tree.

**And the ranges' readers.** The same arity change broke the places that read
a `Declared`'s ranges as `(address, end)` pairs: `joinable`, `relay_hand_back`,
`hand_back` (twice), the in-flight `join_ranges` feeds, and the four
`Shadow::copy_back_done` calls, which take `&[(usize, usize)]` for the landing
path. They now map to the ends (`ends()`, one small helper) or destructure with
`..`; `copy_back_done`'s own signature is unchanged, because what it keys is
the range, not what wrote it.

**What it does not bound.** A stage whose stores the translator could not name
contributes no sites, so that command's ceiling is a *floor*; a dispatch whose
shader states no group size counts one thread a group; a looked range is
`NONE`/`None` by construction and a picked-written one likewise (and, since the
third verdict, it is added beside a classed declaration of the same extent
rather than merged into it), so both land in `unknown view` — the *extent*
does, not only the range. The line's `marks at most` is therefore an upper bound
only where every bound stage named its stores.

## Gate at `bf606f62`: ten call sites, fixed

The Windows compile failed with ten errors, all of them call sites the arity
changes reached and the repair passes above missed — not the scanners' work:

- `draw/texback_test.rs:86, 95, 113, 165` — `readable` takes five arguments
  now; the fixtures passed four, with `true` where the class belongs. Each gets
  `Some(StoreClass::NONE)` there (a view declared with no class: these are
  textures, and `readable`'s class only reaches `gpu_writes` for buffers) and
  `None` for the stage, which these fixtures do not have. The fourth argument
  is not shuffled into the fifth: `true` meant "declared", and `Some(NONE)` is
  what "declared, no class" is now.
- `host/card_steps.rs:148` and `host/upcheck.rs:333` — `|&(from, to, ..)|` /
  `|&(a, b, ..)|`: the range element grew two fields.
- `host/upcheck.rs:334` — **the decision**: map to the pair at the call site
  (`ranges.iter().map(|&(a, b, ..)| (a, b))`) rather than widen `join_ranges`.
  `join_ranges` is production: its other callers hand it plain pairs and its
  output feeds `touches` and the `Line::written` that every refresh asks; the
  upcheck asks which refreshes read what a flight writes, and never reads a
  class. Widening it would carry a census field through the refresh path for
  no reader, which is the opposite of what this ticket is for.
- `host/upcheck.rs:393` — `Step::GpuWrite(_, at, len, ..)`.
- `host.rs:5280` and `5329` — `u64::from(span.pieces)`: `CardSpan::pieces` is a
  `u32` and `planned` takes `u64`. **`planned`'s signature is not changed** —
  the module's arity is the contract the tests pin.

The second sweep (`gpu_writes`, `Step::GpuWrite`, `join_ranges`, `readable`,
`defer_gpu_write`, `take_declared`, `declares`, `copy_back_done`,
`picked::with`) was run over every `.rs` in the crate, with each call's
arguments counted: all 15 `gpu_writes` calls are 5, all six `readable` calls in
`draw.rs` and the four fixtures are 5, every `join_ranges` is 2, every
`Step::GpuWrite` pattern is five-wide or `..`, and `readable(` in
`indirect.rs`/`replay/hook.rs`/`texture.rs` are other functions of that name.

## Gate at `6feb63c6`: it compiles, and one card was too strict

The Windows build compiled and the filter ran: **17 passed, 1 failed, 0
ignored** (`run-dirs/review-gates/t008c/gate-6feb63c6.log`). Everything the
repairs touched is green — the four source-shape cards, the drain contract, the
label cards.

The failure was `the_census_key_is_the_span_traffic_records`, which asked
`call_in` for **one** `planned` call and so found two. That was the card's
mistake, not the source's: the design is one call per joined range, which is one
in each of `card_before`'s two push loops (`host.rs:5277` in the declared
ranges' loop, `host.rs:5326` in the looked ones). Neither call moves. The card
now pins the invariant that actually matters:

- every `cardcensus::planned(` in `host.rs` passes `shadow.span()` as its first
  argument — read per call, the way the other scanners read a call;
- the number of `planned` calls equals the number of `plan.ranges.push(` sites
  in the file — a push is read structurally, and counted file-wide, so a third
  push, inside `card_before` or not, is a failure rather than a silently
  uncounted range;
- each call's innermost block is one of those pushes' blocks, so a call that
  counts something the plan never makes fails too.

The traffic side is unchanged: two `traffic::moved(` sites, both on
`shadow.span()`, and traffic's own `{start:#x}+{len:#x}`.

## Verdict at `935785df`: S1, and the six cosmetic items

**S1, fixed.** `HostList::defer_gpu_write` deduped on the extent alone
(`(copy, address, len)` in `gpu_written`), and `declare_once()` is on by
default, so inside one list segment the first declaration of an extent won: a
second one through another view or class never became a `Step::GpuWrite`, and
the join OR-unioned a subset — `DWORD` first and `ATOMIC` later left the class
`DWORD`, `covered` true, and pieces no journal writes counted as covered. The
key now carries the class's bits and the stage (`new_step`, `stage_of`), the
same encoding `declared_writes` uses, so an identical redeclaration still
collapses and a different class is its own step. The claim in
`declared_writes`' comment is true at both layers now.

The stage in the key has a second effect, and it is the same direction: one
extent declared by a compute command and by a pixel one is now two steps, and
the join drops the stage to `None` — `unknown stage`, not covered — where the
old key let whichever came first name it. A copy whose ranges are written from
both kinds of stage loses `D` for them, and `U` picks the pieces up.

That is true of the *stage* and of any class with bits. It was **not** true of
`StoreClass::NONE`, whose bits are `0` — and the next verdict found it (V1,
below): the key change could raise the claim when the unclassed declaration
came second. The absorbing rule in `joined_ranges` restores the monotonicity;
what follows records it.

Two host tests drive the seam without a card:

- `host::tests::one_extent_through_two_classes_is_two_steps` — `new_step` on a
  `Deferred::default()`: the same declaration twice is one step, another class
  is its own, an unnameable stage and the pixel stage are each their own.
  **Before the fix this fails at the `ATOMIC` assertion** (the old key returned
  `false`), which is the regression this item is about; the seam is
  `defer_gpu_write`'s dedupe, reached through the key function it now calls.
- `host::tests::a_range_s_class_is_the_union_of_its_declarations` — the join
  itself, as a function (`joined_ranges`): one extent through `DWORD` and
  `ATOMIC` is one range whose class is the union and whose `covered` is false;
  the same class twice stays covered; two stages that disagree leave it
  unnameable. This one pins the union — the half S1 left untested — but it does
  not fail before the fix, because it hands the join both declarations
  directly. `classes_union_and_never_default_to_dword` still exercises
  `planned`, not the join.

**C1, done by dropping the fields.** `CardRange::class` and `::compute` had no
reader: the census call stands beside the push, where the same two values are
locals, so the fields could not be "read where the split and the veto are
decided" — they were a second copy of the answer. Removed, with their
`cfg_attr(allow(dead_code))`; the diagnostics gate's "fields are never read"
warning is gone with them, and the log no longer claims a use they did not have.

**C2, documented.** `no twin` holds both of the plan's reasons — no "before"
side and no room in the results — because `card_before` decides with one bool
(`compared = twin && room`); separating them needs a flag `planned` has no
argument for, which is the same wall `dynamic index` hits. The module doc now
says so, and that `U` counting both is the conservative direction.

**C3, sample corrected.** A looked range is planned `NONE`/`Unknown`, so it is
not covered; the doc's sample line showed it as `100% covered (cs 0/ps 100)`.
It now reads `0% covered (cs 0/ps 0), stages ?, fallback 100 (view 100, …)`,
and the head's totals follow (`78300` covered, 97.8%, fallback 1800, view 1100).

**C4, recorded and flagged.** An indirect dispatch binds (so it declares and
sets `sites`) but never calls `pending`: its counts are the argument buffer's
and are known only when the card runs it, and nothing takes the sites before the
next `bind` discards them. That makes `M` a floor for those copies. The module
doc's new paragraph lists it with the other two floors (a draw's invocations, a
stage whose stores are unnamed), and this note is the flag for T008d's reader.

**C5, recorded.** `ends()` allocates one `Vec` of a copy's declared ranges per
copy per submission on the landing path, where the old code moved the existing
one. It cannot be a move: `hand_back`/`relay_hand_back` take `&[Declared]` and
`Shadow::copy_back_done` wants `&[(usize, usize)]`, so the pair list has to be
built. It sits on a path that already clones the ranges and builds the joined
ones, so the cost is one more allocation among them, not a new order of cost.

**C6, loosened.** The cards read structure now, not spellings: a push is any
`plan.ranges.push(` (the plan is a `Vec<CardRange>`, so a push of a name is a
range as much as a literal), counted **file-wide** so a third push outside
`card_before` is caught; the pre-join card asks that the declaration's loop
pushes no range rather than naming `shadow.card_span`; and the pendings card
reads `sites` from blanked code, so the word in a comment no longer satisfies
it. Each still fails on a real omission — a push without a `planned`, a
`planned` off its push's block, a declaration in the join's loop, a `bind` that
sums nothing.

## Second verdict at `209837bd`: V1, the union's identity

**V1, fixed.** `StoreClass::NONE` is `0` — the identity of the `or` the join
used — so `NONE | DWORD = DWORD`. An extent declared once by a classed view and
once by one whose class the translation could not name joined to `DWORD`,
`covered` was true, and pieces nothing named were booked as journal-covered.
Before S1's key change the extent dedupe usually hid it (the first step won, so
`NONE` stayed `NONE`); with both steps kept the order decided, and `NONE`
second *raised* the claim — so 8b's "can only lower claimed coverage" was
wrong for `NONE`, and the corrected paragraph above says so.

`joined_ranges` keeps `NONE` absorbing now: a union that holds it is `NONE`,
either order, and the extent is `unknown view`, not covered.

**The test.** `host::tests::a_range_s_class_is_the_union_of_its_declarations`
gains the identical-extent case, in both orders — `(DWORD, NONE)` and
`(NONE, DWORD)` on `0x1000..0x2000`, expecting one range, class `NONE`, not
covered. **Before the fix both fail at the class**: `last.2.or(class)` gave
`DWORD` whichever side held `NONE`, so the "unclassed declaration keeps the
extent unclassed" assertion fires in both orders.

**The consequence, and it is the fail-closed one.** An extent the class cannot
name is now `unknown view` however else it was declared, and one declared from
both a compute and a pixel command is `unknown stage`. Between the key change
and this fix, `D` drops for the placed and planned-copy extents — the
`NONE`/`None` steps from `readable`'s heap, selected, listed and sampled sites
and from `execute_indirect`, `card_steps`, `place` and `memory` — for a reason
that is not the dword share: those declarations are now seen at all. T008d's
gate must read the first run's `D` against that, and the module doc says the
same (`draw.rs`'s `declares` doc now says the absorb is about the extent, not
the declaration).

**N1-N5.** "The The" removed; the closing state's claim about the two
`CardRange` fields replaced with what the tree carries (C1); the census-key
card's bullets now describe the file-wide, structural push count (C6); the
identical-extent case added (N4); the `D` consequence recorded in the module doc
and here (N5).

## Third verdict at `86639ea1`: V2, one layer earlier

**V2, fixed.** `picked::with` merged a range found written through an unnamed
view into the copy's declared ranges and skipped it if the *extent* was already
there — so a picked look over a whole-buffer dword declaration of the same
64 KiB vanished, the join kept `DWORD`/`Some(true)`, and `covered` was true for
bytes nothing named (reachable with `VICTORY_PICKED_WRITES=2`). The merge now
tests the whole range — extent, class and stage — through `add_range`, so the
picked entry is added beside the classed one and the join's absorbing `NONE`
(V1) makes the extent `unknown view`. An identical picked range still collapses.

**The test.** `picked::tests::a_picked_range_is_never_swallowed_by_a_classed_one`
drives `add_range`, the merge `with` delegates to (a `Range` needs an
`Arc<Shadow>`, so `with` itself cannot be driven without a card; `add_range` is
the same seam `new_step` is for `defer_gpu_write`). Both orders: classed first,
and the picked look first. **Before the fix the first assertion fails** — the
extent-only predicate kept `[classed]` and dropped the picked range; the
second order passed even then, which is the asymmetry the item is about.

**Two-order result after the fix:** `[classed, picked]` and `[picked, classed]`
respectively; the join gives one `NONE` range either way (the host join test's
both-orders case asserts the *symmetric* result, not the order).

**Latent, recorded.** `merge_views` (`victory-shader/src/emit/store.rs`) and
`declares`'s `.reduce(StoreClass::or)` (`draw.rs`) also treat `NONE` as the
identity of `or`. No producer yields a `NONE` stored view today (an unnamed
store is `OTHER`, and the cache's format bump leaves no pre-class entry), so
neither can be reached with `NONE` in hand — but if one ever is, it is the same
shape as V1 and needs the same absorbing rule at that layer.

## Not pinned, and why

- **`DYNAMIC_AT`.** A computed descriptor index needs a flag argument `planned`
  has no slot for; a ninth argument would make these tests uncompilable before
  the production round, so it is carried forward with this ticket's next round
  (or a follow-up): one `flags: u8`-style argument on `planned`/`declaration`,
  a sixth `Why` bucket printed `dynamic index`, and every argument count in
  `the_plan_counts_every_joined_range_with_its_own_class_and_stage` moving from
  8 to 9 in the same commit. Today a dynamic index reads as whatever its class
  says, and §2.3's term has no count.
- **The `covered` argument's expression.** The card requires that coverage come
  from the class (`args[4]` must mention `covered` or `class`, never a bare
  literal) but not which of `class.covered()` / a `covered` local it is: the
  plan's own answer is not settled until `declares()` exists.
- **The dispatch's arithmetic.** The site is pinned to `Some(…)` and `sites`;
  `sites × x*y*z*threads`, saturating, is pinned where it belongs — in
  `marks_ceiling_is_sites_times_invocations` (T008b) — and the product's shape
  at `draw.rs` is left to review: it can be computed in a `let` beside the call,
  where no text contract can see it without over-fitting.
- **`shadow::gpu_writes`'s signature.** The class must travel beside the
  declared range to `Step::GpuWrite`; that hunk is pinned only indirectly (the
  plan must hand `planned` a class, which it cannot do unless the class
  travelled).

## p10 and which copies it is over

The line names `TOP` (8) copies, the heaviest by declared pieces, so a p10 read
off it is a p10 **over the printed copies**, not over the frame. The census
reports per-copy counts and the median/p10 must say which population it is
taken over; a frame-wide figure needs T008d's per-copy extraction from the
journal, not this line. No number here reinterprets the population.

## Measured and assumed

Nothing was run. What is *measured* from the source text (and confirmed by
running the same scanners over the real files in a scratch Python port, not
committed):

- `card_before` is `host.rs:4976-5281`; it pushes `CardRange` twice, at 5200
  (the declared loop, block 5195-5212) and 5220 (the looked ranges, inside an
  `if let`, block 5219-5230) — which is why the card is "beside the push" and
  not "in the loop's body": the looked range only exists inside that `if let`.
- `traffic::moved` is called twice, at `host.rs:5093` and `5500`, both with
  `shadow.span()`.
- `draw.rs` has no `cardcensus::pending(`, no `sites` in `fn bind`, and
  `fn dispatch`/`fn drew`/`fn bind` are at 3115-3211 / 4333-4342 / 1829-2114.
- A simulated call shape (declaration in a pre-join loop, one `planned` beside
  each push) passes every rule of cards 2 and 3, so GREEN is reachable — but the
  Rust itself has never been compiled, and the first real gate is the
  orchestrator's focused run.

## The production commits, in order

1. `host.rs`: the drain call in the meter closure **and** the `#[ignore]`
   deleted (the drain contract's own gate). **Done — this commit.**
2. `draw.rs` + `shadow.rs` + `host.rs`: `declares()` and the class on
   `Step::GpuWrite`/`Declared`/`CardRange`, plus the stage.
3. `host.rs`: `declaration` and `planned` at the two sites.
4. `draw.rs`: `State::sites` in `bind` and the two `pending` calls.
5. `cardcensus.rs`: `why()`'s `no twin` (the label the four updated tests and
   card 1 already expect) — may fold into 1 or 3, it is a one-line change plus
   the doc.

T008b's "first hunk is 13/13" no longer holds as a property of one hunk: the
focused filter is 18 tests from this commit, and 18/18 needs 1-5.

## State

`tests-ready -> RED-proven -> production-ready` — commits 1-4 are in, each
pushed, and the round waits on one gate. `GREEN` is the orchestrator's word, not
this lane's: nothing here was built, so the only compile evidence is the
reasoning in this note and the source contracts the tests apply.

Next gate: the focused `cardcensus` filter on the Windows target — **18 passed,
0 failed, 0 ignored** (17/1 at `6feb63c6`, the one failure being the census-key
card's rule, now rewritten to count the calls against the pushes). What each of
the four previously-failing cards finds:

- `the_plan_counts_every_joined_range_with_its_own_class_and_stage` —
  `host.rs:5370` (beside the declared ranges' push at 5380) and `host.rs:5415`
  (beside the looked ranges' push at 5403), 8 arguments each, in each push's
  own block;
- `the_pre_join_side_is_declared_before_the_join` — `host.rs:5343`, in the zip
  loop at 5336-5344, which pushes no range;
- `a_draw_and_a_dispatch_each_count_their_pendings_once` —
  `draw.rs:3261` (`fn dispatch`, `Some(invocations)`) and `draw.rs:4414`
  (`fn drew`, `None`), with `bind` summing the sites;
- `the_census_key_is_the_span_traffic_records` — `planned` and `declaration`
  keyed `shadow.span()`, and traffic's two sites (`host.rs:5242`, `5696`)
  unchanged on the same span.

(The line numbers in this section are the head of this commit; the drain is at
`host.rs:11371` in the closure at 11344-11621, before the `if !five` at 11452,
and `fn late_line` is 4367-4500.)

**The non-feature build, measured.** Every `cardcensus` reference is inside a
`#[cfg(feature = "diagnostics")]` statement or block; `State::sites` and
`Deferred::declared` are `cfg`-gated fields (both types derive `Default`, as
`State::user` already relies on); and `Step::GpuWrite`/`Declared` carry a
`StoreClass` (T008a's) and an `Option<bool>` **functionally, in every build** —
`new_step` keys the list's dedupe on them, and that key is what keeps a second
declaration of one extent through another class a step of its own. The
orchestrator's full serial at `86639ea1` measured **601 passed, 2 failed, 43
ignored** (the two established descriptor exposure failures), in the T008c gate
logs under `run-dirs/review-gates/t008c/`; the three unused-variable warnings
the `cfg`-gated `class`/`compute` bindings produced there (`host.rs` around the
join and the looked loop) are silenced with the crate's own
`#[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]`, so the
non-feature build's warnings are the pre-existing three again.

## Integration (orchestrator, 2026-12-03)

Merged into master at `1b1e2b13` (`merge: T008c's card census declaration/plan
plumbing into master`), after four independent verdicts: FAIL (class-blind
dedupe), FAIL (`StoreClass::NONE` as the OR identity), FAIL (`picked::with`
swallowing an unclassed range), PASS WITH NOTES (no reachable fail-open, three
cosmetic notes). Each substantive round was corrected and re-gated, and each fix
is pinned by a test the orchestrator killed by mutation:

- class-aware dedupe key -> `host::tests::one_extent_through_two_classes_is_two_steps`
  fails at `host.rs:1403` when the key's class+stage are zeroed
  (`run-dirs/review-gates/t008c/mutation-stepkey.log`);
- `NONE` absorbing in the join -> `host::tests::a_range_s_class_is_the_union_of_its_declarations`
  fails at `host.rs:1462` ("left: DWORD") with `last.2.or(class)` restored
  (`mutation-none-absorb.log`);
- `picked::add_range` comparing the whole tuple -> `picked::tests::a_picked_range_is_never_swallowed_by_a_classed_one`
  fails with "the picked range was swallowed" with the extent-only predicate
  restored (`mutation-picked-extent.log`).

Merged-master gate: prefixed full serial **602 passed, 2 failed, 43 ignored**,
the two established descriptor exposure failures and no new name
(`run-dirs/review-gates/t008c/merged-master-1b1e2b13.log`). Focused cardcensus
18/0/0; the two host seam tests and the picked test 1/0/0 each. No
`victory-shader` file is in the diff, so the emitted code is unchanged; the
non-diagnostics build gains only the wider `Step::GpuWrite` and the extra
idempotent step walk. T008d (the parser and the §5 gate) merged separately at
`5a55f662` and reads both fallback labels. The gate run itself (run107) is not
built or queued, and no journal production is authorized before it passes.
