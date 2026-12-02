# T034: the off-lock refused give-back — test, measured RED, minimal fix

Lane state: **production-ready** — `RED-proven` at `21e0d59d` (orchestrator's
measurement, logs below), production committed on this branch, the orchestrator's
focused GREEN and full serial gate are the next gate. The queue states are
`tests-ready -> RED-proven -> production-ready -> GREEN`; a failed gate returns
here, not forward.

Worktree `/home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/t034-guard-refusal`,
branch `leotux-t034-guard-refusal`, based on `master d8a6a266`. Runtime tree
`victory-7900xtx`. One vertical slice of the design in
`/home/manse/.hermes/cache/scratch/t034-guard-dig.md` §5 RED-B and
`docs/knowledge-base/logs/2026-12-02-t034-guard-diagnostic-design.md`.

## The defect this pins

`on_write`'s off-lock rescue (`watch.rs:7188-7203`) gives a block back that a
protection call claimed (`PROTECTED` set) and whose shard entry is gone. The bit
goes with the give-back attempt whether it came back or not (`writable_one`,
5540). On success the branch resumes. **On failure it falls through with no
record**: the fallback below (`7214`) needs `Guards::desynced` or `g.opened`
provenance that does not exist, so the store is declined at 7252-7258 and the
block is left read-only, unowned and unrecorded — the next store is declined the
same way with nothing to know it by. `title_memory_changed` recovers the same
bit-only state and *does* record a refusal (`open_every_view`); the rescue is the
one path that does not.

## What was added (tests)

`victory-7900xtx/crates/victory-gpu/src/watch.rs`, in `mod tests`, after
`a_failed_give_back_declines_instead_of_faulting_again`:

- `a_refused_give_back_in_the_off_lock_branch_records_the_block` — the RED.
- `the_off_lock_branch_opening_a_block_leaves_no_record_behind` — the
  success-path negative control.

No existing assertion altered; no diagnostic added; the foreign / title-owned
read-only controls (`a_write_to_a_page_the_title_made_
inaccessible_is_still_declined`, `a_write_to_a_read_only_page_that_is_no_view_is_
still_declined`, `a_page_the_title_made_read_only_after_an_old_open_is_still_
declined`, `a_foreign_block_is_not_taken_even_after_the_window_opened_it`) are
untouched and are the orchestrator's to re-measure.

### The fixture, and the one step it cannot take

The bit is a **real plan's**: `one_view_one_shard(BLOCK)` + `Views::take` +
`guard(view, view + BLOCK)` claims the block and asks for its protection with the
shard's lock given back, so `PROTECTED` is set and the page is `PAGE_READONLY`.
The shard entry is then dropped the way production drops it before its own
give-back (`unguard_blocks` 5347-5348, `Held`'s end 4008-4009) — the state
`title_memory_changed` calls `bit_only` ("a refused regroup can drop the shard
entry before `unguard_blocks` gives the block back; `Held::drop` has a similar
interval", 6901-6902). Nothing else is put there by hand.

`window_left_read_only()` was **not** usable as the base, and this is the one
limitation of the slice: its refused give-back has already cleared the bit
(5540) and left a `desynced` record (its own assertions at 10081 and 10095, and
`a_failed_give_back_declines_instead_of_faulting_again` at 10137 shows that state
takes the fallback at 7226, not the rescue at 7194). Driving the rescue from that
fixture would mean putting the bit back and deleting the record — undoing the
fixture rather than using it. So the test completes the bit-only state with the
two entry removals production performs, and asserts the rescue's premises before
the store (`PROTECTED` set, no `protected`/`clean` entry, no `desynced` record,
`protection_of(at) == PAGE_READONLY`), so a setup that misses the branch fails
there and not in the invariant.

**Missing seam (for the fix's lane, not this one):** nothing in `seams::` or in
the production paths leaves a bit-only block *for a fault* deterministically — the
entry removal and the bit clear are adjacent under the shard's lock in every path
that produces one. A seam that leaves `PROTECTED` set with no shard entry and the
page read-only through a refused regroup/`Held` drop (the state, not the bit, put
there by a test) would make this slice production-driven end to end. It is not
needed for the assertion: the branch's contract is the same whichever way the
state is reached.

### How the test proves it reached the rescue

- With `PROTECTED` set, the fallback's own branch cannot run (`!PROTECTED.any`,
  7214) and no other give-back is asked for a block with no shard entry. So
  `!PROTECTED.all(block)` after the store proves a give-back was attempted at
  7194 — the rescue is the branch the store met.
- `DecliningProbe` (the last handler) counts the declines and opens the page
  itself, so a decline is reported instead of killing the process. Because of
  that, `writable(at)` cannot be the whole of the "taken" arm: the invariant is
  written `declined == 0 || recorded`, where `declined == 0` is only reachable
  through the rescue's `make_writable` returning true, and `writable(at)` is then
  asserted inside that arm.
- The control drives the same state with the give-back allowed: the store is
  taken (`declined == 0`), the page is writable, and no bit, entry or record is
  left — so the RED's failure is the refused give-back, not the setup.

## Measured RED (orchestrator, serial, Windows target)

At `21e0d59d` (tests only), with the pinned toolchain and `--test-threads=1`:

- `a_refused_give_back_in_the_off_lock_branch_records_the_block` **failed**,
  exit 101, at `watch.rs:10239` — the invariant below — with `declined == 1`,
  `PROTECTED` cleared, no shard entry and no `desynced` record. The premise
  assertions before the store passed, so the failure is inside the handler.
  Evidence: `run-dirs/review-gates/t034/red-21e0d59d-offlock-refusal.log`.
- `the_off_lock_branch_opening_a_block_leaves_no_record_behind` **passed**.
  Evidence: `run-dirs/review-gates/t034/control-21e0d59d-offlock-success.log`.

```
assert!(declined == 0 || recorded,
  "the rescue's give-back at {at:#x} was refused and the block was left with neither its write
   access nor a `desynced` record: the store was declined, and so is every store after it,
   with nothing to know it by");
```

## The production change (this commit)

One branch, one file: `on_write`'s off-lock rescue, `watch.rs:7188-7219`. When
`make_writable(&[block])` refuses, the branch now records the block instead of
falling through with nothing:

```rust
                // ... the success arm is unchanged ...
                g.clean.remove(block);
                PUBLISHED.clear(block);
                g.desynced.insert(block);
```

Why those three statements and no more:

- `g.desynced.insert(block)` is the exact provenance: the page is read-only
  still, the bit went with the attempt (`writable_one`, 5540), there is no shard
  entry, and the off-lock window is a page shown once's — precisely
  `desynced_block`'s gates. It is the same record `title_memory_changed` keeps
  for a bit-only block whose recovery refused, and the record `apply_runs` keeps
  for a refused post-call give-back.
- `g.clean.remove(block)` and `PUBLISHED.clear(block)` are what the success arm
  does and what every other refused give-back does (`open_fault` 5905-5909,
  `open_every_view` 7372-7377): a block left read-only must not be clean, and
  nothing of its page is published for a copy to trust.
- Nothing else changes: the success arm still clears the bit and resumes; the
  fallback's gates are not widened (`desynced_block` still demands no
  protected/clean/absent/held/foreign entry, no `IN_FLIGHT`, not the journal's,
  not aliased, `elsewhere` empty); no title-store skip; no diagnostics; no other
  file.

The record is also an improvement inside the same fault: the fallback at 7214
can now take the block, so a give-back that refuses once and comes back on the
second ask resumes the store instead of declining it, and a give-back that
refuses both times leaves the record for the store after it.

## Commands

Build-check done in this lane (Linux, pinned toolchain, no test executed):

```
cd victory-7900xtx
TC=$HOME/.rustup/toolchains/1.98.1-x86_64-unknown-linux-gnu/bin
CARGO_BUILD_JOBS=2 nice -n 19 env RUSTC=$TC/rustc $TC/cargo check -p victory-gpu \
  --target x86_64-pc-windows-msvc --tests
# Finished `dev` profile, exit 0 (warnings all pre-existing)
```

(The system `cargo` is Arch's 1.99.1 and has no `x86_64-pc-windows-msvc` std —
`error[E0463]: can't find crate for core`. The pinned 1.98.1 binaries must be
used; there is no rustup shim on PATH.)

Focused, serial, Windows target (`--test-threads=1`, as the suite requires for
the process-global bits, the seams and the probe):

```
cd victory-7900xtx
cargo test --profile diag -p victory-gpu --lib --target x86_64-pc-windows-msvc -- \
  --test-threads=1 a_refused_give_back_in_the_off_lock_branch_records_the_block
cargo test --profile diag -p victory-gpu --lib --target x86_64-pc-windows-msvc -- \
  --test-threads=1 the_off_lock_branch_opening_a_block_leaves_no_record_behind
```

Controls to re-measure with the same flags (unchanged by this lane):

```
a_failed_give_back_declines_instead_of_faulting_again
a_write_to_a_view_page_the_window_left_read_only_is_taken
a_give_back_refused_during_a_mapping_change_is_recovered
a_write_to_a_page_the_title_made_inaccessible_is_still_declined
a_write_to_a_read_only_page_that_is_no_view_is_still_declined
a_page_the_title_made_read_only_after_an_old_open_is_still_declined
a_foreign_block_is_not_taken_even_after_the_window_opened_it
```

Both new tests skip loudly (`eprintln!` and return) if run with
`VICTORY_PROTECT_OFFLOCK=0`, the switch that makes the rescue unreachable; the
run of record uses the default.

## What the orchestrator's GREEN must show

- `a_refused_give_back_in_the_off_lock_branch_records_the_block` — GREEN: the
  refused give-back leaves `Guards::desynced` for the block, so `declined == 1`
  is accepted by the invariant on the record arm, and the store after it is the
  handler's again.
- `the_off_lock_branch_opening_a_block_leaves_no_record_behind` — still GREEN:
  the success arm is unchanged, so no record, bit or entry is left.
- The controls listed above unchanged and GREEN, in particular the
  foreign/title-owned read-only declines and
  `a_failed_give_back_declines_instead_of_faulting_again` (the fallback state,
  which this change does not touch), plus the full serial suite.
- Mutation worth running: drop the `g.desynced.insert(block)` and confirm the two
  new tests are the ones that fail (`declined == 0 || recorded` on the first,
  nothing on the second), so the record is what the RED measures.

No runtime candidate or launch is implied by this lane; T033's `record` and the
T006/T022 collector are untouched.

## Orchestrator GREEN and mutation

The production state passed both new tests and all seven named controls. The full
normal diag serial gate passed **544, ignored 42, failed 0** (586 total), with no
Wine prefix or native-DLL override inherited from T010. Dropping only
`g.desynced.insert(block)` reproduced the original refusal assertion, while the
success-path negative control stayed green. The original `watch.rs` hash was
restored and verified, and the refusal test passed again. Logs are under
`run-dirs/review-gates/t034/`.

The remaining gate is fresh-context review of the exact committed production
HEAD. T034's broader run91 guard-refusal diagnosis is not closed by this one
slice, and no runtime run is approved.

## Final integration and review

Current master was advanced to exact integration
`2d5c38752d58f6ace952b23523a9c0e18ff827ae`, containing T034 and T035's final
reviewed state. Its unprefixed normal diagnostic serial gate passed
**547/0/42** (`run-dirs/review-gates/t034/integ-2d5c3875-full-serial.log`), and
a fresh combined memory-model review **PASSED** that exact HEAD with no
blocking or security finding (`/home/manse/.hermes/cache/scratch/t034-t035-final-
review-2d5c3875.md`). The review confirmed that fallback admission and every
foreign/title-owned negative control remained unchanged.

The line references earlier in this log belong to the original T034 branch;
at the composed HEAD the off-lock rescue is `watch.rs:7268-7299`, the
`writable_one` bit clear is 5617-5620 and the new assertions are 10322-10340.
Symbol names, rather than the old line numbers, are the stable references.

Nonblocking residual coverage remains as the review recorded it: the test proves
record creation, while existing handler tests cover fallback admission; a
one-refusal-then-clean follow-up could pin consumption in one fixture. A record
made for an unusual non-read-only refusal is fail-closed and inert, not an
admission path. These do not replace runtime evidence.

T034 is **runtime-awaiting**, not closed. Candidate
`run-dirs/leotux-t034/candidate-victory-2d5c3875.exe` (SHA-256
`7750adc9be85e26bf8d385609120622269e234c78c3912cc8b0d8666c7afc0d7`) is queued
behind the standalone T035 correctness run with off-lock protection and rate-1
verification. No game has been launched and no FPS verdict is allowed.
