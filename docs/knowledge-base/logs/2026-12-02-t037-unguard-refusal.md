# T037: refused unguard give-backs — measured RED

Lane state: **review — production GREEN and full serial gate passed**. Branch `leotux-t037-unguard-refusal`,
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

## Production

`df64708815d4b4ebdc3af4f809b1f9172a0bbb60` (`guards: record a refused unguard
give-back per block (T037)`), pushed to `origin/leotux-t037-unguard-refusal`:
`watch.rs` only, 31 added and 2 removed lines, tests unchanged.

Root cause: `unguard_blocks` strips `protected`, `clean` and `PUBLISHED`, calls
`make_writable(&group)` and discards its answer. A refused give-back leaves a
block read-only with no entry, no `PROTECTED` bit and no `desynced` record, and
all three ways `on_write` could take it miss — `open_fault` opens only
`protected` blocks, the off-lock rescue needs the bit, the fallback needs the
record — so the store is declined with `EXCEPTION_CONTINUE_SEARCH`.

The fix is inside `unguard_blocks` only, so `views_mapped` (6291),
`title_memory_regrouped`'s refused set (6882) and `Held::drop`'s cross-shard
blocks (4103) all inherit it: when the give-back answers false, each block of
the group is asked (`regions_writable`, 5668) — the same re-ask `open_fault`
already makes for the same decision (6044-6062) — and only a block that is not
writable now has `clean` and `PUBLISHED` cleared again and is inserted in
`Guards::desynced`. A block that did come back is never recorded (a record there
is one the fallback would take a writable block by, and the success control's
negative); a block whose regions could not be looked at is recorded, because
`Regions` answers not-writable for an unknown walk. Nothing of `desynced_block`
was widened, no title-store skip was added, and `make_writable*`, the success
path, aliases and title/foreign read-only refusals are unchanged.

Grouped and partial: the aggregate is one bool for the group and cannot become
per-block records. A false answer after a refused run may still have given
several blocks back (the per-block retry in `make_writable_with`), so the
records are made from each block's own state, never from the group's answer.

## Build check on the production commit

```sh
CARGO_BUILD_JOBS=2 nice -n 19 cargo check --tests -p victory-gpu --locked --target x86_64-pc-windows-msvc --profile diag
```

exited 0 in 6.89 s with the same 5 pre-existing dead-code/assignment warnings and
no error, run from `victory-7900xtx` after confirming no active `gta6*` unit and
no running `cargo`/`rustc` (another lane's `-p victory --bins` build was
finishing, and was waited for). No test binary, Wine run or game launch was made
for it, so it is not GREEN evidence.

## Next gate

Focused GREEN on `df647088` in the environment and command shape of the RED,
with the success control and both of T034's tests: the refusal test must pass
with the record present and the control must stay **1/1** with no record. Then
the named negative controls, a mutation that removes the new
`if !make_writable(&group)` branch (the refusal test must go RED at the same
10459 assertion while the control stays green), the full serial gate (547/0/42
plus this ticket's pair), and two fresh memory-model reviews. The exact command
shapes, mutation and residual risks are in
`/home/manse/.hermes/cache/scratch/t037-production-findings.md`. No runtime
candidate or game launch is authorized by this lane.

## Orchestrator GREEN, mutation and full gate

At production HEAD `a38f160815417c47cfaffbd7f9bc8a1ca1e1582b`, the focused
unprefixed diagnostic serial gate passed all **14/14** selected cases
(`run-dirs/review-gates/t037/green-a38f1608-focused.log`): the new refusal and
success pair, T034's off-lock pair, the existing fallback/remap/partial-run
controls, and every named title-owned/foreign negative control. In particular,
the refused unguard now leaves fallback-eligible provenance, successful
give-backs leave none, partial-run answers still open only blocks that came
back, and no title/foreign read-only refusal was widened.

A disposable detached tree reverted only `df647088`, leaving every test intact.
The success control passed and the refusal test reproduced the exact original
RED at `watch.rs:10459` (`mutation-control-success.log` and
`mutation-red-without-unguard-record.log`). The disposable tree was removed.
The exact production branch then passed the new pair **2/2** again
(`post-mutation-green-a38f1608.log`) and the full normal diagnostic serial gate
passed **549 passed, 0 failed, 42 ignored** (`full-a38f1608-serial.log`). No
production or test edit occurred after that gate.

Two fresh sequential memory-model reviews **PASSED** at
`e5e72da4ee59df78b057637b072d4d6d506fb555`
(`/home/manse/.hermes/cache/scratch/t037-review1-e5e72da4.md` and
`t037-review2-e5e72da4.md`). Both verified the actual production and control
bodies, partial/group semantics, unchanged fallback admission and the measured
mutation. They separately identified pre-existing `set_read_only`/`writable_one`
ownership-acceptance asymmetries; T037 neither calls nor widens those paths.
Those observations, the absent-record hardening idea and the missing dedicated
partial-unguard fixture remain follow-up scope, not this lane's regressions.

T037 merged with T034+T035+T010 master at
`3f03d7809da0fd1f20c967ec9831cefb02ffa5af`. The new pair passed **2/2** on that
exact merge (`integ-3f03d780-focused.log`). The full unprefixed suite reported
**549 passed, 11 failed, 42 ignored** (`integ-3f03d780-full-unprefixed.log`),
where all eleven are T010's host-backed tests refusing the absent D3D12 device.
The full prefixed suite reported **557 passed, 3 failed, 42 ignored**
(`integ-3f03d780-full-prefixed.log`), with exactly the three established
runner-exposure failures and no new named failure. Conditions are preserved in
`integ-3f03d780-conditions.txt`.

The final composed review **PASSED** at exact HEAD `2aca0f88` with no blocking
or security finding
(`/home/manse/.hermes/cache/scratch/t037-integrated-review-2aca0f88.md`). It
verified T034/T035/T010 merge survival, all-view and foreign/title-owned
protections, partial-success handling and both full-suite environments. Master
was fast-forwarded to that exact reviewed tree, and T037 is **merged and closed**
in `TODO.md`. Its own done contract needs no runtime request; T034, T035, T010
and T011's queued runtime requirements remain separate. No game was launched.
