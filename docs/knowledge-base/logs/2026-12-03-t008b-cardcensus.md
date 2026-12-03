# T008b: the card census's counters, its key and its one line

Branch `leotux-t008b-cardcensus`, worktree `worktrees/t008b-cardcensus`, from
`d845933b` (T008a's lane head). Commits, all pushed to `origin`:

- `d82dec1d` — the tests, with the counters unimplemented (`todo!()`).
- `2069bdfd` — the counters, the key and the printer.
- `210a6659` — `crate::toggled!`, the switch by its crate path.
- `79007599` — the pre-join pieces on the line, and the line's real sample.
- this log.

One new file, `victory-7900xtx/crates/victory-gpu/src/cardcensus.rs`, and one
line in `lib.rs` (`#[cfg(all(windows, feature = "diagnostics"))] mod
cardcensus;`). `host.rs`, `draw.rs`, `shadow.rs`, the translator, the cache and
the scripts are untouched: no caller, no declaration change, no emitted-code
change. Nothing was run against the game, and no Windows-target or Wine test
was run.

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

**Cadence.** `line(frames)` takes the frame count of the tick that calls it and
nothing else divides a census counter. `tests::a_five_second_gate_cannot_hide_a
_drain` reads `host.rs` with a small scanner (strings, chars and comments
blanked, braces matched) and fails if any `cardcensus::` symbol sits inside a
`five` block — including the `if !five { return; }` region, which is the shape
the five-gated lines actually have. Its positive control is the known drain
inside that block (`card_kinds()`, the T036 cadence this census answers for), so
a scanner that stops seeing the block fails instead of passing quietly. It also
pins `cardcensus::line(` to at most one call and to `fn late_line`'s body.

**Kill switch.** `crate::toggled!("VICTORY_CARD_CENSUS")` — on unless `0`,
`VICTORY_AB`-flippable in a diagnostics build. Off, `line` still drains and
drops the map; nothing grows. Bound: at most `SPANS` (4096) copies in one tick,
and the map is dropped every tick either way.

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
source was compiled natively on Linux **as its own crate** in the scratch
directory (`~/.hermes/cache/scratch/t008b-harness`, not committed): a
`#[path]` include of the same file, `victory-shader` as a path dependency, and
`tracing`, with `toggled!`'s non-diagnostics arm as the only stand-in. The
module has no other crate dependency, which is what makes that possible.

- RED, at `d82dec1d` (`review-gates/t008b/red-tests-only.log`): **1 passed,
  8 failed** — every counter test panics at its own first call
  (`not yet implemented: T008b`). The one that passes is the `host.rs` guard,
  which has nothing to find yet.
- GREEN, at `79007599` (`review-gates/t008b/green-harness.log`): **8 passed,
  0 failed, 1 ignored** in 0.03 s. `rustfmt --check` clean; `cargo clippy` is
  not installed for this toolchain, so no clippy run.
- The ignored test prints the sample line (`sample-line.log`).

Tests, by name (`cardcensus::tests::…`):

1. `a_tick_divides_by_its_own_frames`
2. `a_five_second_gate_cannot_hide_a_drain`
3. `classes_union_and_never_default_to_dword`
4. `fallback_reasons_partition_declared_pieces`
5. `the_key_is_printed_in_traffic_s_own_form`
6. `marks_ceiling_is_sites_times_invocations`
7. `off_ticks_still_drain` (the kill switch's bound)
8. `a_piece_is_in_one_bucket` (the bucket decision on its own)

## The line

    card census per frame: 2 copies, 31 declarations, 80100 pieces declared (5249.4 MB), 79800 compared (5229.8 MB), 300 fetched whole; journal-covered 97.9% (78400 pieces), fallback 2.1% (unknown view 1.2%, unknown stage 0.0%, other class 0.5%, not compared 0.4%); marks at most 353 (compute 353, pixel unbounded 1); the most:
      0x88af0000+0xae00000: 80000 pieces, 30 declarations, 79700 compared, 0 picked, 98% covered, marks<=353, stages cs, pre-join 29 (79700 pieces: dword 27, atomic 1, none 1)
      0x10000+0x200000: 100 pieces, 1 declaration, 100 compared, 100 picked, 100% covered, marks<=0+gfx, stages gfx, pre-join 0 (VICTORY_CARD_CENSUS)

The key is `shadow.span()` as `{start:#x}+{len:#x}` — `traffic`'s own form, so
`F` (the key's fetched pieces per frame) joins offline with no new counter.

## Drift from the findings, disclosed

1. **`#[cfg(all(windows, feature = "diagnostics"))]`, not plain
   `diagnostics`.** `toggled!` and `ab` are `#[cfg(windows)]`; a
   `#[cfg(feature = "diagnostics")]` module would fail to compile on any
   non-Windows target. Every other diagnostics module here is gated the same
   way (`copystat`, `faultbook`, `popwatch`), so the module compiles out of production
   exactly as before.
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
5. **The printed format is §2.3's plus five additive fields**: `picked`,
   `pre-join N (M pieces: classes)`, an `unknown stage` fallback bucket, a
   `not compared` one, and `+gfx` on a copy whose marks no ceiling covers. All
   are appended in a fixed order, and the four fallback buckets now sum to the
   fallback share. §2.3's sketch itself cannot be printed as written: it has
   54 900 covered pieces of 45 101 compared. Percentages are of the declared
   pieces (that is the gate's `D`), counts are per frame, and a count divided
   by a multi-frame tick is printed `{:.0}` so a one-frame tick reproduces
   §2.3's shape exactly.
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
  `draw.rs` or in `shadow.rs`.
- `victory/` is the stale second tree: not touched.
- `TODO.md`, `strategy.md`, `closed-paths.md`: not edited.

## What T008c must plumb for any of this to be live

- `planned` from `card_before`'s build loop, once per joined `CardRange`, with
  the span, 1, its pieces, `compared`, `covered`, `PICKED`, the joined
  `StoreClass` and the declaring stage.
- `pending` from `State::dispatch` (`sites × x*y*z*threads`) and `State::drew`
  (`sites`, `None`), with the sites accumulated in `bind`.
- `declaration` per pre-join declaration, and `crate::cardcensus::line(frames)`
  next to `late_line(frames)` — one call, on every tick.
- The `DYNAMIC_AT` / `NO_TWIN` flags, and `pipeline` instead of `0` for table
  views, if the reason buckets are to be finer than `unknown view`/`not
  compared`.
- Nothing else: the class itself needs no further plumbing (T008a carried it).

Until then the module counts nothing and prints nothing, and the crate's
behaviour is unchanged — which is what the `diagnostics` gate and the absent
call sites are for.

## State

`tests-ready -> RED-proven -> production-ready -> GREEN` (lane-internal, on the
Linux harness). Not `GREEN` for the crate: the first real gate is the
orchestrator's Windows diagnostics compile plus
`cargo test -p victory-gpu --lib cardcensus`, then review. No runtime request;
nothing here changes the binary's behaviour, so no run is needed for this lane.
