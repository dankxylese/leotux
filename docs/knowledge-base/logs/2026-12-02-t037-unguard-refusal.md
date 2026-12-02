# T037: refused unguard give-backs — measured RED

Lane state: **RED-proven, tests only**. Branch `leotux-t037-unguard-refusal`,
worktree `worktrees/t037-unguard-refusal`. Runtime tree `victory-7900xtx`.
The preserved tests were based on the reviewed T034+T035 integration
`1aa47ca89432d80e425c9d67328ef861a82ebf29`; no production line changed for this
measurement.

## Tests

`victory-7900xtx/crates/victory-gpu/src/watch.rs` adds two tests through the real
`views_mapped` unguard path:

- `a_refused_give_back_in_the_unguard_records_the_block` arms the existing
  failed-give-back seam, requires a real store decline, and requires fallback-
  eligible `desynced` provenance.
- `the_unguard_giving_a_block_back_leaves_no_record_behind` is the success
  control: writability is restored, the store proceeds, and no record remains.

The tests-only `watch.rs` SHA-256 was
`f1bd34c3142e89cde4fc99ed85d130e8a622a44fe32460e204b82aa6d7682f9e`.
`git diff --check` passed and no staged change existed.

## Commit

The tests and the first version of this log are
`41ca69b0c2d6aa2f3822eb1e67985068daea6132` (`tests: pin refused unguard
give-back (T037)`), pushed to `origin/leotux-t037-unguard-refusal`: 121 added
lines in `watch.rs` (blob
`f1bd34c3142e89cde4fc99ed85d130e8a622a44fe32460e204b82aa6d7682f9e`, the
preserved tests-only file) and this log, no production line. The lane then
merged the T034+T035 integration at `d040d222`; the command block, this record
and the build check are `2ebb6435`.

## Orchestrator measurement

Unprefixed normal diagnostic Windows-target serial environment, pinned 1.98.1
toolchain, `--test-threads=1`, with the success control run first, from
`victory-7900xtx/`:

```sh
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::tests::the_unguard_giving_a_block_back_leaves_no_record_behind
cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::tests::a_refused_give_back_in_the_unguard_records_the_block
```

At the tests-only handoff these outcomes were predictions only; the gate below
measured them, so nothing here is an unmeasured claim.

- Control: **1 passed, 0 failed**; 590 filtered out. Evidence:
  `run-dirs/review-gates/t037/control-unguard-success-preproduction.log`.
- Refusal: **valid RED**, exit 101 at `watch.rs:10454`: the give-back was
  refused, the store was declined, and no `desynced` provenance existed for the
  fallback. Evidence:
  `run-dirs/review-gates/t037/red-unguard-refusal-preproduction.log`.
- Conditions and environment:
  `run-dirs/review-gates/t037/preproduction-conditions.txt`.

The first invocation from the repository root found no `Cargo.toml` and no log
directory; it ran no test and is not evidence. The corrected invocation ran from
`victory-7900xtx` and produced the results above.

## Build check

On the merged lane head `d040d222`:

```sh
cargo check --tests -p victory-gpu --locked --target x86_64-pc-windows-msvc --profile diag
```

exited 0 in 15.76 s with the 5 pre-existing dead-code/assignment warnings and no
error, run with `CARGO_BUILD_JOBS=2 nice -n 19` after confirming no active
`gta6*` unit and no `cargo`/`rustc` process. No test, Wine run or game launch
was made for it.

## Pre-production audit hardening

A fresh read-only fixture audit returned **READY** with no blockers
(`/home/manse/.hermes/cache/scratch/t037-pre-red-audit.md`). Before production,
its two relevant caveats were closed: the refusal test now asserts that
`PROTECTED` is gone, so T034's off-lock rescue cannot supply the record on the
test's behalf, and the `writable_one` line citation was corrected. The other
caveats remain explicit scope: this test proves provenance, T034's tests cover
handler consumption, the fix must live in `unguard_blocks` so all its callers
benefit, and the single-block seam is an all-refused rather than partial model.

The hardened tests were measured again in the same environment: the success
control passed **1/1** (`control-hardened-unguard-success.log`) and the refusal
test remained valid RED at `watch.rs:10459` with the same missing-provenance
assertion (`red-hardened-unguard-refusal.log`). The new `PROTECTED` premise
passed before that target assertion.

## Next gate

The T034+T035 integration
`2d5c38752d58f6ace952b23523a9c0e18ff827ae` (full serial gate **547/0/42**) is
merged into this lane at `d040d222`, and `unguard_blocks` there still discards
`make_writable`'s answer, so the lane's production step is the minimal
per-block refusal recording in `unguard_blocks`.
The success path, aliases and foreign/title-owned protections must not change.
The orchestrator then runs focused GREEN, named negative controls, a targeted
mutation and the full serial gate before two fresh memory-model reviews.
No runtime candidate or game launch is authorized by this lane.
