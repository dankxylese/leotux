# T008c: the card census's declaration and plan plumbing — tests only

Branch `leotux-t008c-declaration-plumbing`, worktree
`worktrees/t008c-declaration-plumbing`, from `3bb4f956` (master, after T008b's
merge). Commits, pushed to `origin`:

- `915ffe07` — the tests and this log, no production change (`tests-ready`).
- the drain commit — production 1: `crate::cardcensus::line(frames);` beside
  `late_line(frames)` at the meter, and the `#[ignore]` deleted with it
  (`production-ready`, commit 1 only).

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

`host.rs:11162` — one statement, in the `meter_lines` closure's own body,
immediately after `late_line(frames);` and before the `if !five` at 11243:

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
one `cardcensus::line(`; not in `fn late_line` (4254-4387); the innermost brace
pair around it is the meter closure's own (11135-11412); outside every
five-region (11130-11132, 11134, and the early-out 11243-11412). Twelve lines
later the five-second lines begin, as before.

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

`tests-ready -> RED-proven -> production-ready` for commit 1. The cards are
measured (each of the nine fails without its production change; four still do),
and the drain call with its attribute deletion is committed on its own, so the
contract now runs rather than being skipped. The lane is **not** mergeable: the
class/stage plumbing and the `planned`/`declaration`/`pending` sites are commits
2-4, and none of them starts before this commit's focused run is in hand.

Next gate: the focused `cardcensus` filter on the Windows target — **14 passed,
4 failed, 0 ignored**. The drain contract runs and passes; the four source cards
fail exactly as they did at `915ffe07`; and
`the_contract_accepts_the_real_source_with_the_call` still passes with the call
in the source and no `#[ignore]` naming this ticket left in the module. The
non-feature full serial is unchanged from `3bb4f956`: the call is
`#[cfg(feature = "diagnostics")]`, so a build without the feature compiles it
out and the module with it.
