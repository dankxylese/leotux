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
`Mutex<Option<HashMap<(u64, u64), Span>>>`, drained once a tick, one `Span` per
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

**Cadence.** `line(frames)` takes the frame count of the tick that calls it and
nothing else divides a census counter. The contract, in one sentence: exactly
one occurrence of the literal `cardcensus::line(frames);` in `host.rs`, inside
the `meter_lines` closure where `late_line(frames)` runs on every tick
(`host.rs:10909`), **not** inside `fn late_line`'s body and **not** inside any
five-second block, with zero calls failing and any other argument failing.

`tests::the_drain_is_one_call_at_the_meter_lines_site` applies it to the real
`host.rs`; `tests::the_contract_accepts_the_real_source_with_the_call` runs the
same contract on that source *with the call put where T008c will put it*, so
the RED below is the missing call and not a scanner that cannot read the file;
`tests::the_drain_contract_rejects_what_it_must` is its controls:
one accepted source, then zero calls, a call inside `fn late_line`, a call
inside `if five`, a call outside the meter's closure, `line(frames / 5.0)`,
`line(1.0)`, and two calls — each rejected *for its own reason*, which the
control asserts (an `is_err()` alone could pass because an earlier check fired).
Call sites are found with strings and comments blanked, so a comment that
mentions the call is not a call.
`tests::a_five_second_gate_cannot_hide_a_drain` keeps the five-region detector,
with the real `card_kinds()` drain inside that block as its positive control, so
a scanner that stops seeing the block fails instead of passing quietly.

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

    card census per frame: 2 copies, 31 declarations, 80100 pieces declared (5249.4 MB), 79800 compared (5229.8 MB), 300 fetched whole; journal-covered 97.9% (78400 pieces), fallback 2.1% (1700 pieces: unknown view 1000, unknown stage 0, other class 400, not compared 300); marks at most 353 (compute 353, pixel unbounded 1); the most:
      0x88af0000+0xae00000: 80000 pieces, 30 declarations, 79700 compared, 0 picked, 98% covered (cs 78300/ps 0), marks<=353, stages cs, pre-join 29 (79700 pieces: dword 27, atomic 1, none 1)
      0x10000+0x200000: 100 pieces, 1 declaration, 100 compared, 100 picked, 100% covered (cs 0/ps 100), marks<=0+gfx, stages gfx, pre-join 0 (VICTORY_CARD_CENSUS)

Produced by the harness's `show` test and checked against the module's doc
sample; both copies' halves sum to their `covered`, the head's `78400` is
`78300 + 100`, and the four fallback counts are `80100 − 78400`. The fallback's
pieces are printed because four rounded percentages need not add up to the
rounded whole, and these counts do (the debug assertion in `render` also checks
the sum against `declared − covered`).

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
- At this log's head (`review-gates/t008b/final-harness.log`): **11 passed,
  1 failed, 1 ignored** — the failure is still that contract and nothing else,
  and the acceptance control above passes, which is what says the source and
  the scanner agree once the call is there.
  `rustfmt --check` clean (toolchain 1.98.1, `max_width = 100`).
- Windows target, compiled not run (this revision,
  `review-gates/t008b/no-run-gpu-diag.log`):
  `cargo test --no-run --profile diag --features diagnostics -p victory-gpu
  --lib --locked --target x86_64-pc-windows-msvc` — **Finished `diag` profile**,
  `Executable unittests src/lib.rs
  (target/x86_64-pc-windows-msvc/diag/deps/victory_gpu-4634acdd423abdcf.exe)`.
  Cold rebuild of the test target after the last test change: 2m 00s in the
  saved log (2m 00–02s across runs here). Two `victory-gpu` warnings, both pre-existing
  and in files this lane never touched (`descriptor.rs:2310` unused assignment,
  `host/card_steps.rs:792` dead `forget`), plus one in the `victory-shader`
  dependency (also pre-existing); none from `cardcensus.rs`.
- Clippy 1.98.1 (the pinned toolchain has it; the earlier log's "not installed"
  was the default 1.90): three warnings in this module, all on lines that
  predate this revision — `planned`'s 8 arguments (the pinned §2.3 signature),
  `manual_checked_ops` in `whole_percent`, `collapsible_if` in `five_regions`.
  None is denied by a workspace lint, and none is new.
- The orchestrator's own gates, at `e6d9adbd` and before this revision:
  focused `cargo test -p victory-gpu --lib cardcensus --features diagnostics`
  **8/8 passed**; non-feature full serial **565 passed, 2 failed, 43 ignored**
  with the two established descriptor exposure failures
  (`descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`,
  `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`).

Tests, by name (`cardcensus::tests::…`), 12 in all:

1. `a_tick_divides_by_its_own_frames`
2. `a_five_second_gate_cannot_hide_a_drain`
3. `classes_union_and_never_default_to_dword`
4. `fallback_reasons_partition_declared_pieces`
5. `the_key_is_printed_in_traffic_s_own_form`
6. `marks_ceiling_is_sites_times_invocations`
7. `off_ticks_still_drain`
8. `a_piece_is_in_one_bucket`
9. `a_covered_piece_is_split_by_the_stage_that_declared_it` (new, F2/F3)
10. `the_drain_contract_rejects_what_it_must` (new, F1's controls)
11. `the_drain_is_one_call_at_the_meter_lines_site` (new, F1; RED until T008c)
12. `the_contract_accepts_the_real_source_with_the_call` (new, F1's acceptance
    control on the real source)

## What the orchestrator must run

1. Focused, on the Windows target — the real gate for this module:
   `CARGO_BUILD_JOBS=2 nice -n 19 cargo test -p victory-gpu --lib cardcensus
   --features diagnostics --target x86_64-pc-windows-msvc --profile diag
   --locked`. Expected at this head: **11 passed, 1 failed**, the failure being
   `the_drain_is_one_call_at_the_meter_lines_site` with the message above. That
   is T008c's RED and it is the review condition, not a defect to be excused:
   the diff for this lane must not be merged in a state that lets it pass by
   not existing.
2. Non-feature full serial (`565/2/43` at `e6d9adbd`): expected unchanged. The
   module and its tests are `#[cfg(all(windows, feature = "diagnostics"))]`, so a
   non-diagnostics build compiles neither; this revision adds no test outside
   that `cfg`.
3. After T008c's first hunk (the call at `host.rs:10909`): focused **12/12**.
   The contract is T008c's acceptance gate as much as it is this lane's.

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
5. **The printed format is §2.3's plus seven additive fields**: `picked`, the
   covered split `(cs A/ps B)`, `pre-join N (M pieces: classes)`, an
   `unknown stage` fallback bucket, a `not compared` one, `+gfx` on a copy whose
   marks no ceiling covers, and the fallback's per-bucket pieces. All are
   appended in a fixed order, and the four fallback buckets now sum to the
   fallback share exactly, in counts and in pieces. §2.3's sketch itself cannot
   be printed as written: it has 54 900 covered pieces of 45 101 compared.
   Percentages are of the declared pieces (that is the gate's `D`), counts are
   per frame, and a count divided by a multi-frame tick is printed `{:.0}` so a
   one-frame tick reproduces §2.3's shape exactly.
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
  before the `if !five` at 10990) — one call, on every tick. This is what
  `the_drain_is_one_call_at_the_meter_lines_site` will not let be forgotten or
  misplaced.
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
- **Per-key `U` is only an upper bound today**, for the same reason as drift 3:
  `DYNAMIC_AT` is absent, so a computed descriptor index reads as an unknown
  view. T008c passes the flag; the report must read `U` as `unknown view −
  dynamic index` afterwards.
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
`review-fix -> tests-ready` for the contract itself: F1's test is RED at this
head by construction, because the file it constrains is T008c's. The lane is
therefore not mergeable-green on its own: the merged-master gate and T008c's
first hunk are the same gate for this test.

First real gate: the orchestrator's Windows diagnostics compile (already
`--no-run` clean here) plus the focused run above, then a fresh-context
verifier. No runtime request; nothing here changes the binary's behaviour, so
no run is needed for this lane.

## Orchestrator: the contract test is ignored until T008c (2026-12-03)

Lane rule: a lane merges green; an intentional RED is a proof stage, not an
integration state, and T008c cannot start before T004. The orchestrator
therefore added `#[ignore = "T008c adds the one drain call; RED by
construction until then: no cardcensus::line(frames); in host.rs (measured
2026-12-03)"]` to `the_drain_is_one_call_at_the_meter_lines_site` — a
test-only, one-attribute change (the orchestrator's small-fix exception; no
production or public behaviour). T008c's first hunk is to add the call, run
this test with `--ignored` (it is the intentional RED), then delete the
attribute so the merged gate is 12/12.

Measured at this head in the prefixed gate environment:

- focused `--features diagnostics`: **11 passed, 0 failed, 1 ignored**;
- non-feature full serial: **565 passed, 2 failed, 43 ignored** — the two
  established descriptor exposure failures, no new name.

Both logs under `run-dirs/review-gates/t008b/`.
