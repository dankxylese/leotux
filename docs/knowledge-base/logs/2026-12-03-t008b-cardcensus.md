# T008b: the card census's counters, its key and its one line

Branch `leotux-t008b-cardcensus`, worktree `worktrees/t008b-cardcensus`, from
`d845933b` (T008a's lane head). Commits, all pushed to `origin`:

- `d82dec1d` — the tests, with the counters unimplemented (`todo!()`).
- `2069bdfd` — the counters, the key and the printer.
- `210a6659` — `crate::toggled!`, the switch by its crate path.
- `79007599` — the pre-join pieces on the line, and the line's real sample.
- `8dbae554` — **F1**: the drain contract is one call at the meter, and it must
  exist (tests only; RED against `host.rs`, which is T008c's).
- `43e2f35b` — **F2/F3**: the covered pieces' compute/pixel split, and no cover
  through an unknown stage.
- `dddb353d` — the fallback's counts, `MAX_SPANS`, and the switch's cost.
- `8b43fad3` — the drain's doc says what the switch costs.
- `218a643d` — **F1**: the contract's acceptance control on the real source.
- `6a070f7e` — **F1**: each control names the reason it must be refused for.
- `e4456897` — the log names where `late()` answers zero, not the line it is called on.
- `f41837b4` — the orchestrator's `#[ignore]` on the T008c contract (test-only).
- `53cce246` — **second verdict**: the tests ask for the per-copy fallback, the
  ignore trap and the nested-block refusal (RED: 3 of 12 failing).
- `9d21f8fe` — the copy line carries its own fallback, every total is the sum
  of its printed parts, `Why::Whole` is named once, and the marker no longer
  stands where a class group would (GREEN).
- this log.

One new file, `victory-7900xtx/crates/victory-gpu/src/cardcensus.rs`, and one
line in `lib.rs` (`#[cfg(all(windows, feature = "diagnostics"))] mod
cardcensus;`). `host.rs`, `draw.rs`, `shadow.rs`, the translator, the cache and
the scripts are untouched: no caller, no declaration change, no emitted-code
change. Nothing was run against the game, and no Windows-target or Wine test
binary was run — the Windows target was only compiled (`--no-run`, §Measured).

## What it is

A pure module: `std`, `tracing`, and one type from the lane before it
(`victory_shader::emit::store::StoreClass` — `victory-gpu` depends on
`victory-shader` with `features = ["host"]`, so the class is T008a's, not a
second enum). One process-wide
`Mutex<Option<HashMap<(u64, u64), Span>>>`, drained once a tick (the meter
interval of §Cadence, below), one `Span` per
copy holding its three sides:

- `planned(span, ranges, pieces, compared, covered, picked, class, stage)` —
  once per joined `CardRange`: post-join declarations (`ranges`), declared
  pieces, the pieces the compare pays for, the covered ones, the picked ones,
  and one `Why` bucket per declared piece.
- `pending(span, sites, invocations)` — once per draw or dispatch: `sites ×
  invocations` in `u64`, saturating; `None` (a draw) is counted as one
  unbounded pending and left out of the ceiling.
- `declaration(span, class, pipeline_stage, pieces)` — once per declaration
  before the join: the count, the pieces, the class histogram and the stage.
- `line(frames)` — the only drain and the only printer.

**The buckets partition.** `Why::{Covered, Whole, UnknownView, UnknownStage,
Other}` is decided in one function, so a declared piece is in exactly one
bucket and the four fallback buckets plus the covered share are the declared
pieces. `covered` is masked by `StoreClass::covered`: a caller can ask for
coverage, not claim it, so a `DWORD|ATOMIC` view is never covered however it is
reported. `NONE` (no class) is the low value of `StoreClass` and reads as
`UnknownView`, never as dword.

**Coverage fails closed on the stage too (F3).** `why()` returns `Covered` only
for `covered && class.covered() && stage != Stage::Unknown`: a range declared
by a stage whose stores the translator could not name has no nameable writer, so
nothing may say the journal would cover it (T007 §5.1) and the piece falls to
`unknown stage`. The path is unreachable today (§2.2's `UNKNOWN_STAGE` flag is
T008c's), which is why it is defence in depth rather than a fix for a live
miscount — but it is the information the call already holds, and leaving it
open would have let T008c's own flag turn a piece covered and unknown at once.

**The covered split (F2, decided here).** §5's `M ≤ P/4` carries "compute-
declared share of covered pieces ≥ 0.80 and pixel share ≤ 0.20"; the line could
not supply it. `planned()` is handed the declaring stage per range, but `Copy`
kept only a `Stage` bitmask, where `+gfx` is all-or-nothing over a copy, and the
stage is gone after the join. So `Copy` keeps `covered_by_stage: [u64; 2]`
(compute, pixel), incremented for a covered piece under the stage that declared
it, and every copy prints it as counts — `98% covered (cs 78300/ps 0)`. The two
halves sum to `covered` because only a `Why::Covered` piece is counted in them
and F3's veto keeps `Stage::Unknown` out. No signature changes: `stage` was
already a parameter.

**Cadence.** `line(frames)` takes the frame count of the meter interval that
calls it and nothing else divides a census counter. The closure is not entered
per frame: `Meter::line_due` holds the meter's lines until a second of frames
has elapsed (`host.rs`), and that interval — a second of frames — is what this
module calls a tick. The contract, in one sentence: exactly one occurrence of
the literal `cardcensus::line(frames);` in `host.rs`, in the `meter_lines`
closure's own body where `late_line(frames)` is made once per interval
(`host.rs:10909`) — not in a block nested inside that closure, since a block
can be conditional or skipped — **not** inside `fn late_line`'s body and
**not** inside any five-second block (nor after an `if !five { return; }`),
with zero calls failing and any other argument failing.

`tests::the_drain_is_one_call_at_the_meter_lines_site` applies it to the real
`host.rs`; `tests::the_contract_accepts_the_real_source_with_the_call` runs the
same contract on that source *with the call put where T008c will put it*, so
the RED below is the missing call and not a scanner that cannot read the file;
`tests::the_drain_contract_rejects_what_it_must` is its controls:
one accepted source, then zero calls, a call inside `fn late_line`, a call
inside `if five`, a call after an `if !five { return; }` early-out, a call
outside the meter's closure, a call in a nested block of that closure (a loop,
and an `if five` whose brace is on the next line — the shape the five-region
scanner cannot see), a commented-out call, a call inside a string literal,
`line(frames / 5.0)`, `line(1.0)`, and two calls — each rejected *for its own
reason*, which the control asserts (an `is_err()` alone could pass because an
earlier check fired). Call sites are found with strings and comments blanked,
so a comment that mentions the call is not a call and a line about the drain is
not the drain.
`tests::a_five_second_gate_cannot_hide_a_drain` keeps the five-region detector,
with the real `card_kinds()` drain inside that block as its positive control, so
a scanner that stops seeing the block fails instead of passing quietly. The
five-region scan and the innermost-brace-pair rule are both kept: the first
names a five-second drain for what it is, the second catches the same block
when its brace is not on the `if five` line.

**The ignore trap (second verdict).** `the_drain_is_one_call_at_the_meter_lines_site`
carries the orchestrator's `#[ignore]` because `host.rs` is T008c's. A merged
tree where T008c added the call and kept the attribute reports **1 ignored** and
passes, which is the contract switched off rather than satisfied.
`the_contract_accepts_the_real_source_with_the_call` therefore asserts, whenever
`host.rs` holds the call, that `cardcensus.rs` no longer contains the
`#[ignore = "T008c` prefix: the attribute extinguishes itself the moment the
call exists, and the ignore reason says so. The needle is built with `concat!`
so the check cannot find itself in its own text.

Why the call is not `late_line`'s: its first statement is `if !late() {
return; }`, and `late_stage()` (`host.rs:2806-2817`) answers `0` — so `late()`
is false — whenever `VICTORY_GPU_TIMING` is set or `VICTORY_LATE_WAIT` is `0`.
A drain there is silent exactly under the switches a gate run sets, while the
counters go on counting: a run-cumulative total divided by one tick's frames.

**Kill switch.** `crate::toggled!("VICTORY_CARD_CENSUS")` — on unless `0`,
`VICTORY_AB`-flippable in a diagnostics build. Off, the line and its sort are
skipped and nothing else: every declaration and pending still takes the map's
lock and still counts, and the map is still drained and dropped every tick, so
nothing accumulates. Bound: at most `MAX_SPANS` (4096) copies in one tick.

## The line

    card census per frame: 2 copies, 31 declarations, 80100 pieces declared (5249.4 MB), 79800 compared (5229.8 MB); journal-covered 97.9% (78400 pieces), fallback 2.1% (1700 pieces: unknown view 1000, unknown stage 0, other class 400, not compared 300); marks at most 353 (compute 353, pixel unbounded 1); the most:
      0x88af0000+0xae00000: 80000 pieces, 30 declarations, 79700 compared, 0 picked, 98% covered (cs 78300/ps 0), marks<=353, stages cs, pre-join 29 (79700 pieces: dword 27, atomic 1, none 1), fallback 1700 (view 1000, stage 0, class 400, not compared 300)
      0x10000+0x200000: 100 pieces, 1 declaration, 100 compared, 100 picked, 100% covered (cs 0/ps 100), marks<=0+gfx, stages gfx, pre-join 0 (no declarations recorded), fallback 0 (view 0, stage 0, class 0, not compared 0) (VICTORY_CARD_CENSUS)

Produced by the harness's `show` test and checked against the module's doc
sample; both copies' halves sum to their `covered`, the head's `78400` is
`78300 + 100`, the four fallback counts are `80100 − 78400`, and the first
copy's four are `80000 − 78300`, which is the head's 1700 split by key. The
fallback's pieces are printed because four rounded percentages need not add up
to the rounded whole, and these counts do (the debug assertion in `render` also
checks the sum against `declared − covered`, per frame and per copy).

**Per-key `U` (second verdict).** §5's `U` is a key's share of pieces that
cannot be named, and the copy line only carried `stages` and the covered split,
so `U` had to be read frame-wide off the head. The copy line now ends with its
own four fallback counts — `fallback 1700 (view 1000, stage 0, class 400, not
compared 300)` — so `U = view + stage` over that key's pieces is readable
directly, and `view` is the conservative figure until T008c's `DYNAMIC_AT`
exists (see the carry list). The four still add up to the copy's fallback.

**One name per number.** §2.3 prints `Why::Whole` twice — `0 fetched whole` in
the compare group and `not compared` in the fallback. They are one count, and
the second name is the better one: the bucket also holds the `NO_TWIN` pieces
that were never fetched. The line prints it once, in the fallback, on both
lines; `P − C` remains derivable from the same line for anyone who wants the
compare's share.

**Rounding.** Every count is divided by the interval's frames once and printed
as an integer, and every total is the sum of the counts printed beside it. So
each line's partition adds up at any frame count: before, each bucket was
rounded independently and a 3-frame interval printed `fallback 1 pieces (… 0,
0, 0, 0)`. Across lines the totals can differ by a piece or two (a key's count
is rounded per key, the frame's once); at one frame per interval nothing is
rounded. The rates stay exact and of the declared pieces.

**The marker.** When a copy had no pre-join record, the line ended `pre-join 0`
and the block's `(VICTORY_CARD_CENSUS)` marker sat exactly where the class
parenthetical would have been. The group is now always closed — `pre-join 0
(no declarations recorded)` — so the marker can only ever follow one.

The key is `shadow.span()` as `{start:#x}+{len:#x}` — `traffic`'s own form, so
`F` (the key's fetched pieces per frame) joins offline with no new counter.

## Measured

    systemctl --user list-units 'gta6*' --state=active --no-legend   # nothing, before every cargo run

`cargo test -p victory-gpu --lib cardcensus` cannot run on this host: the
`victory-gpu` lib does not build for Linux, at this branch's base and on
`master`. The four errors, unchanged by this lane and in files it never
touched:

    crates/victory-gpu/src/pipeline.rs:827  error[E0432]: unresolved import `make`
    crates/victory-gpu/src/list.rs:2109     error[E0433]: cannot find `texture` in the crate root
    crates/victory-gpu/src/list.rs:2115     error[E0433]: cannot find `host` in the crate root
    crates/victory-gpu/src/resource.rs:644  error[E0425]: cannot find function `host_resource`

Each is a windows-gated item (`pipeline/make`, `texture`, `host`,
`host_resource`) referenced from a module that is not gated, so the crate has
never built on Linux. `git show master:...` has the same four references. Log:
`run-dirs/review-gates/t008b/linux-gate-failure.log` (`EXIT=101`, `lib test`).

Per the brief, that is a STOP rather than a licence to run a Windows-target or
Wine test, and none was run. To get real evidence for the module itself, its
source is compiled natively on Linux **as its own crate** in the scratch
directory (`~/.hermes/cache/scratch/t008b-harness`, not committed): a
`#[path]` include of the same file, `victory-shader` as a path dependency, and
`tracing`, with `toggled!`'s non-diagnostics arm as the only stand-in. That
harness was re-used for this revision and still reproduces the module exactly
(it includes the file by path, so it cannot drift); its `show` test produced the
sample above.

- RED, at `d82dec1d` (`review-gates/t008b/red-tests-only.log`): **1 passed,
  8 failed** — every counter test panics at its own first call
  (`not yet implemented: T008b`).
- GREEN, at `79007599` (`review-gates/t008b/green-harness.log`): **8 passed,
  0 failed, 1 ignored**.
- **The F1 contract is RED at this lane's head, on purpose**: at `8dbae554`
  (`review-gates/t008b/f1-red-contract.log`) **9 passed, 1 failed**, the failure
  being `the_drain_is_one_call_at_the_meter_lines_site` with
  `host.rs: no `cardcensus::line(frames);` in host.rs: the census would count
  and never drain, or T008c's call site was dropped`. `host.rs` is T008c's and
  may not be edited here, so the contract can only go green with T008c's call —
  and `calls.len() <= 1`'s allowance of zero is exactly what the verdict
  rejected.
- At this log's head before the second verdict (`review-gates/t008b/final-harness.log`):
  **11 passed, 1 failed, 1 ignored** — the failure is still that contract and
  nothing else, and the acceptance control above passes, which is what says the
  source and the scanner agree once the call is there.
  `rustfmt --check` clean (toolchain 1.98.1, `max_width = 100`).
- **Round two (the second verdict's findings), RED first**: at `53cce246`
  (`review-gates/t008b/round2-red-tests-first.log`) **9 passed, 3 failed, 2
  ignored** — the three format additions, each failing on its own assertion and
  not on a compile: the copy's `fallback …` group absent, the marker standing
  where the class group would be, and `fallback 1 pieces (… 0, 0, 0, 0)` at 3
  frames. The eleven that pass include the whole drain contract, so the new
  `Gate::EarlyOut` reason, the innermost-brace-pair rule and the ignore trap are
  green before the printer changes.
- GREEN at `9d21f8fe` (this head), harness: **12 passed, 0 failed, 2 ignored**
  (the T008c contract, and the harness's own `show`). `rustfmt --check` clean
  (1.98.1). **13 tests in the module**: 12 pass here, and the thirteenth is the
  contract, ignored until T008c.
- Windows target, compiled not run: the same command as before
  (`cargo test --no-run --profile diag --features diagnostics -p victory-gpu
  --lib --locked --target x86_64-pc-windows-msvc`) at `9d21f8fe` — **Finished
  `diag` profile**, `Executable unittests src/lib.rs
  (target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-4634acdd423abdcf.exe)`,
  the same artifact hash as before, warning replay only on the second run
  (0.22 s). Two `victory-gpu` warnings, both pre-existing and in files this lane
  never touched (`descriptor.rs:2310` unused assignment, `host/card_steps.rs:792`
  dead `forget`), plus one in the `victory-shader` dependency (also
  pre-existing); none from `cardcensus.rs`.
  A re-run after `touch` (content unchanged) was **stopped at the
  orchestrator's instruction: the host went short of memory with swap full**, so
  no further build was started this session. The killed run's log is
  `review-gates/t008b/round2-no-run-aborted-memory.log` (`EXIT=143`, no
  `Finished` line) and is **not** evidence; the successful `Finished` above, on
  the same bytes, is. The orchestrator re-runs the compile as part of its gates.
  Note that a cargo run started from a background shell here resolves the
  default toolchain and fails with `can't find crate for core` — the Windows std
  is only in 1.98.1, which `victory-7900xtx/rust-toolchain.toml` selects; run it
  in a shell whose cwd is `victory-7900xtx/`.
- Clippy 1.98.1 (the pinned toolchain has it; the earlier log's "not installed"
  was the default 1.90): three warnings in this module, all on lines that
  predate this revision — `planned`'s 8 arguments (the pinned §2.3 signature),
  `manual_checked_ops` in `whole_percent`, `collapsible_if` in `five_regions`.
  None is denied by a workspace lint, and none is new. Not re-run this revision
  (no build was allowed after the first one finished).
- The orchestrator's own gates, at `e6d9adbd` and before this revision:
  focused `cargo test -p victory-gpu --lib cardcensus --features diagnostics`
  **8/8 passed**; non-feature full serial **565 passed, 2 failed, 43 ignored**
  with the two established descriptor exposure failures
  (`descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`,
  `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`).

Tests, by name (`cardcensus::tests::…`), 13 in all:

1. `a_tick_divides_by_its_own_frames`
2. `a_multi_frame_tick_s_parts_add_up_to_its_whole` (new, second verdict)
3. `a_five_second_gate_cannot_hide_a_drain`
4. `classes_union_and_never_default_to_dword`
5. `fallback_reasons_partition_declared_pieces` (wants the copy's own group)
6. `the_key_is_printed_in_traffic_s_own_form` (wants the marker separated)
7. `marks_ceiling_is_sites_times_invocations`
8. `off_ticks_still_drain`
9. `a_piece_is_in_one_bucket`
10. `a_covered_piece_is_split_by_the_stage_that_declared_it` (F2/F3)
11. `the_drain_contract_rejects_what_it_must` (F1's controls, +5 shapes)
12. `the_drain_is_one_call_at_the_meter_lines_site` (F1; `#[ignore]` until T008c)
13. `the_contract_accepts_the_real_source_with_the_call` (F1's acceptance control
    on the real source, and the ignore trap)

## What the orchestrator must run

1. Focused, on the Windows target — the real gate for this module:
   `CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib cardcensus
   --features diagnostics --target x86_64-pc-windows-msvc --profile diag
   --locked`, **from a shell whose cwd is `victory-7900xtx/`** (the toolchain
   file there is what puts the Windows std in scope). Expected at this head:
   **12 passed, 0 failed, 1 ignored** — 1 ignored being
   `the_drain_is_one_call_at_the_meter_lines_site`, which is T008c's to
   un-ignore, and which `the_contract_accepts_the_real_source_with_the_call`
   now fails on if the call arrives while the attribute stays.
2. Non-feature full serial (`565/2/43` at `e6d9adbd`): expected unchanged. The
   module and its tests are `#[cfg(all(windows, feature = "diagnostics"))]`, so a
   non-diagnostics build compiles neither; this revision adds no test outside
   that `cfg`.
3. After T008c's first hunk (the call at `host.rs:10909`, and the `#[ignore]`
   deleted in the same commit): focused **13/13**. The contract is T008c's
   acceptance gate as much as it is this lane's.
4. **Not built this session, on the orchestrator's instruction** (host memory,
   swap full): the `--no-run` compile was last finished at `9d21f8fe` and the
   artifact is unchanged since, but the re-run after `touch` was killed. Treat
   1 and 2 as unmeasured here and run them one at a time.

## Drift from the findings, disclosed

1. **`#[cfg(all(windows, feature = "diagnostics"))]`, not plain
   `diagnostics`.** `toggled!` and `ab` are `#[cfg(windows)]`; a
   `#[cfg(feature = "diagnostics")]` module would fail to compile on any
   non-Windows target. Every other diagnostics module here is gated the same
   way (`copystat`, `faultbook`, `popwatch`), so the module compiles out of
   production exactly as before.
2. **The Linux gate is not measurable in-crate** (§Measured). The module's
   tests are green natively, but as their own crate, not as
   `cargo test -p victory-gpu --lib cardcensus`. The first real gate is the
   orchestrator's Windows diagnostics build. A `victory-gpu` Linux test path is
   a separate ticket (four one-line `cfg` gates would do it) and is not taken
   here.
3. **`dynamic index` is not a bucket.** The pinned signature carries no
   `DYNAMIC_AT` flag (T008c's, §2.2), and `planned` cannot invent one, so a view
   with a computed descriptor index reads as `UnknownView` until then. §2.3's
   `dynamic index 0.6%` term is therefore absent; the `unknown view` share is
   the honest upper bound.
4. **`declaration()` keeps the class histogram, not a reason histogram.** Its
   parameters are a class and a stage; the reasons need `compared`/`covered`,
   which only `planned()` has. So the pre-join side is the class histogram and
   the reason partition is `planned()`'s. The printed pre-join group carries the
   pre-join pieces as well, so the join's effect is visible (29 declarations,
   79 700 pieces before the join, 80 000 after, in the sample).
5. **The printed format is §2.3's plus eight additive fields**: `picked`, the
   covered split `(cs A/ps B)`, `pre-join N (M pieces: classes)`, the per-key
   `fallback N (view A, stage B, class C, not compared D)`, an `unknown stage`
   fallback bucket, a `not compared` one, `+gfx` on a copy whose marks no
   ceiling covers, and the fallback's per-bucket pieces. All are appended in a
   fixed order, and the four fallback buckets sum to the fallback share
   exactly, in counts and in pieces. Two of §2.3's own fields move rather than
   being added: it prints `Why::Whole` both as `fetched whole` and as
   `not compared`, and this line prints it once (`not compared`, which is also
   true of the no-twin pieces); and a multi-frame count is one rounding per
   printed count, with each total the sum of the printed parts, not a separate
   rounding of the sum. §2.3's sketch itself cannot be printed as written: it
   has 54 900 covered pieces of 45 101 compared. Percentages are of the
   declared pieces (that is the gate's `D`); counts are per frame, and at a
   one-frame interval no count is rounded at all, so §2.3's shape is reproduced
   exactly.
6. **`ranges`** is read as "joined declarations this call stands for" (1 per
   `CardRange`), not as a count of pieces.
7. **A defect the compile found before a Windows build could**: the switch was
   written `toggled!` — which resolves only textually, and `switch` is declared
   after this module in `lib.rs`, so it was `cannot find macro` there. Every
   other call site in the crate writes `crate::toggled!`; `210a6659` does too.
   Reproduced in a one-file probe.

## Collisions

- `victory-7900xtx/crates/victory-gpu/src/host.rs` is **T008c's** and stays
  untouched here; T008c lands after T004. This lane takes no hunk in it, in
  `draw.rs` or in `shadow.rs`. The F1 contract test is the only thing in this
  branch that reads `host.rs`, and it reads it as text.
- `victory/` is the stale second tree: not touched.
- `TODO.md`, `strategy.md`, `closed-paths.md`: not edited.

## What T008c must plumb for any of this to be live

- `planned` from `card_before`'s build loop, once per joined `CardRange`, with
  the span, 1, its pieces, `compared`, `covered`, `PICKED`, the joined
  `StoreClass` and the declaring stage — the stage per range, which is what the
  covered split needs and why `Copy` can compute it.
- `pending` from `State::dispatch` (`sites × x*y*z*threads`) and `State::drew`
  (`sites`, `None`), with the sites accumulated in `bind`.
- `declaration` per pre-join declaration, and `crate::cardcensus::line(frames);`
  in the `meter_lines` closure beside `late_line(frames)` (`host.rs:10909`,
  before the `if !five` at 10990) — one call, in that closure's own body, made
  once per meter interval (a second of frames). This is what
  `the_drain_is_one_call_at_the_meter_lines_site` will not let be forgotten or
  misplaced — **and the same commit deletes the `#[ignore]` on it**, because
  `the_contract_accepts_the_real_source_with_the_call` now fails if the call
  exists while the attribute does.
- The `DYNAMIC_AT` / `NO_TWIN` flags, and `pipeline` instead of `0` for table
  views, if the reason buckets are to be finer than `unknown view`/`not
  compared`.
- Nothing else: the class itself needs no further plumbing (T008a carried it).

### T008c contract: what this lane carries forward unfixed

- **`U` must not be under-reportable.** Two inputs can make a piece that is
  really unknown read as something else:
  - an unknown *declaring view* must arrive as class `NONE` (never a default),
    so it lands in `unknown view` and not in `other class`;
  - `NO_TWIN` and no-results-room must arrive as `compared = false` **and** be
    distinguishable, because today `compared = false` is `not compared`, which
    is outside `U`. §2.3's `NO_TWIN` flag is the fix; until it is passed,
    `U` is a lower bound in that direction and the `not compared` bucket is
    where the honesty sits.
- **Per-key `U` is only an upper bound today, and `dynamic index` is neither a
  bucket nor a count.** `DYNAMIC_AT` is absent (drift 3), so a computed
  descriptor index reads as an unknown view — the copy line's `view A` is the
  conservative figure, and `U = view + stage` over that key's pieces is what the
  gate can read **today**. T008c passes the flag, and **only then** is
  `U = unknown view − dynamic index` executable: until then the subtraction has
  no number to subtract, because no bucket and no counter record the dynamic
  index separately. The gate must not wait for it — it reads `unknown view` as
  `U`, which can only over-report — and the report must switch to the
  subtraction only once a `dynamic index` count is on the line. If the gate
  wants the finer figure, this module needs a sixth `Why` bucket and a call-site
  flag, which is T008c's to add (it is a signature change, not a print change).
- **The traffic key join.** The census prints `shadow.span()` as
  `traffic` prints it, which makes the join *possible*; what makes it *right* is
  `traffic::moved(..., shadow.span(), ...)` at the real call sites, so the two
  lines count the same span. Pin both sides in the key test: the census's form
  and traffic's record of the same span (today the test only pins the format
  string in `host/traffic.rs`).
- **§5's p10 is over the printed copies**, because the line names the top
  `TOP` (8) by declared pieces and nothing else. A p10 over eight copies is not
  a p10 over the frame; the gate must say which population it means, or T008c /
  T008d extracts the per-copy records from the journal instead of the line.
- **The kill switch costs what it costs.** Off still pays one lock and one map
  entry per declaration, pending and pre-join declaration per tick; the switch
  saves the line and its sort. If that lock is measurable at run time, gate the
  call sites on the switch at the call site (T008c's decision, and it changes
  behaviour only when off).

## State

`tests-ready -> RED-proven -> production-ready -> GREEN` (lane-internal, on the
Linux harness, for everything except F1's contract) and
`review-fix -> tests-ready` for the contract itself: F1's test is ignored at this
head by the orchestrator's exception, because the file it constrains is T008c's.
The lane is therefore not mergeable-green on its own: the merged-master gate and
T008c's first hunk are the same gate for this test — and the ignore trap above
is what stops the two from being satisfied separately.

First real gate: the orchestrator's Windows diagnostics compile (`--no-run`
clean at `9d21f8fe`; the re-run was stopped for host memory, see §Measured) plus
the focused run above, then a fresh-context verifier. No runtime request; nothing
here changes the binary's behaviour, so no run is needed for this lane.

## Orchestrator: the contract test is ignored until T008c (2026-12-03)

Lane rule: a lane merges green; an intentional RED is a proof stage, not an
integration state, and T008c cannot start before T004. The orchestrator
therefore added `#[ignore = "T008c adds the one drain call; RED by
construction until then: no cardcensus::line(frames); in host.rs (measured
2026-12-03)"]` to `the_drain_is_one_call_at_the_meter_lines_site` — a
test-only, one-attribute change (the orchestrator's small-fix exception; no
production or public behaviour). T008c's first hunk is to add the call, run
this test with `--ignored` (it is the intentional RED), then delete the
attribute so the merged gate is 13/13. **The attribute can no longer be left
behind**: `the_contract_accepts_the_real_source_with_the_call` asserts its
absence as soon as the call is in `host.rs`, so forgetting it is a failure
rather than a silent `1 ignored`.

Measured at this head in the prefixed gate environment (the previous head, before
the second verdict's two commits — 12/0/1 and 565/2/43 — is what the orchestrator
last ran; this head's numbers are the harness's, above, and the orchestrator's
own runs are to be repeated):

- focused `--features diagnostics`: **12 passed, 0 failed, 1 ignored** expected
  (was 11/0/1 before `a_multi_frame_tick_s_parts_add_up_to_its_whole`); **not
  re-run here — no build was allowed after the first finished**;
- non-feature full serial: **565 passed, 2 failed, 43 ignored** expected
  unchanged (the two established descriptor exposure failures, no new name).

Both logs under `run-dirs/review-gates/t008b/`.

## Central gates at 1d53de4e (orchestrator, measured)

- Focused `--features diagnostics`: **12 passed, 0 failed, 1 ignored** (the
  ignored one is the drain contract that T008c's call un-ignores and the
  self-extinguishing assertion protects).
- Non-feature full serial: **563 passed, 4 failed, 43 ignored**, the two
  established descriptor exposure failures plus the two watch view-placement
  fixtures (`a_merged_call_is_split_by_a_block_shown_at_another_view`,
  `a_view_guarded_again_is_protected_in_as_few_calls_as_its_runs`, both
  `no 4194304-byte view in one shard`). The same pair fails in the T008a
  worktree's older base under a fresh build and passes focused: it is the known
  allocator-placement instability T004's `one_view_at_piece` fixes, not this
  lane.
- Proof this lane cannot be the cause: the non-feature test binary the gate runs
  (`victory_gpu-8c29ef6a6745f80e.exe`) contains **zero** occurrences of the
  string `card census per frame`; the diagnostics binary
  (`victory_gpu-4634acdd423abdcf.exe`) contains three. The module is compiled
  out of the gated binary (`cfg(all(windows, feature = "diagnostics"))`).
- Merge order: T008b merges after T004, whose helper fix removes the
  placement pair; the merged-master gate is the lane's integration gate.
