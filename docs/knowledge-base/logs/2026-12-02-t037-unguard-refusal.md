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

## Orchestrator measurement

Unprefixed normal diagnostic Windows-target serial environment, pinned 1.98.1
toolchain, `--test-threads=1`, with the success control run first:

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

## Next gate

Advance the lane by merging the exact current T034+T035 integration
`2d5c38752d58f6ace952b23523a9c0e18ff827ae` (full serial gate **547/0/42**),
then implement the minimal per-block refusal recording in `unguard_blocks`.
The success path, aliases and foreign/title-owned protections must not change.
The orchestrator then runs focused GREEN, named negative controls, a targeted
mutation and the full serial gate before two fresh memory-model reviews.
No runtime candidate or game launch is authorized by this lane.
