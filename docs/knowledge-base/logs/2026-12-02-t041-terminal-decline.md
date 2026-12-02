# T041 — the terminal record of a write the guards decline: contract and tests

Lane state: **production landed** — contract, tests, and the five call sites with the
unconditional line. Nothing is merged; the two decline tests were RED at `d32ec02c` and by
their assertions read green from `32b2c28d` (this lane ran no `cargo test`). Worktree `worktrees/t041-terminal-decline`, branch
`leotux-t041-terminal-decline`, base `86de421b` (the run99 candidate), issue
`docs/knowledge-base/TODO.md` at master `8d77c5b`. Nothing is merged. This lane ran no
`cargo test`: the RED and the contract test's first failure were **measured by the
orchestrator** at `d32ec02c` (§5.1), and the measured failure's cause was a defect in the
contract's own arithmetic (§5.2), fixed in `4bd0037b` without touching an assertion.

Inputs read in full: the T041 issue at `8d77c5b` (its own §"T041" at the end of `TODO.md`),
`leonida-reviews/run99-guard-crash-dig.md` (§5 the protection author, §6 the three gates,
§7 what the fifteen recoveries prove, §8 the next gate), `watch.rs`'s handler
(`on_write`, `open_fault`, `open_every_view`, `desynced_block`, `regions_of`, `apply_runs`),
its test machinery (`DecliningProbe`, `assert_declined`, `window_left_read_only`, `seams`),
and `faultbook.rs`.

## 1. What the ticket is

run99's fatal store was declined by `watch::on_write` and the run left no evidence of *which*
of its `EXCEPTION_CONTINUE_SEARCH` returns declined it: a `Fault` record is written only
inside `if opened != 0`, i.e. only for a store the guards **took**, so a decline writes
nothing at all (`watch.rs:7855-7887`, dig §6). The fault book's window is a second reason
(run99's last record is 2.5 s before the fatal, and `_AT=60` counts from the first *frame*,
`faultbook.rs:80,109`), but the first is structural: **a decline is unrecordable, window or
no window.**

T041 is the instrument: one record per declined write, taken at the return, naming the gate
and the state the decision saw, independent of the fault-book window, taking no new guard or
journal lock and changing no decision. Diagnostics only.

## 2. What this lane puts in the tree

Three commits, in the order the ticket requires: the inert contract, then the tests, then
this log.

| commit | what | behaviour |
|---|---|---|
| `0113e507` | `Gate`, `Marks`, `Terminal`, `terminal_at`, `keep_terminal` and the thread's slot — **inert**, no call site | none: no record is written, no decision reads it |
| `71200cb9` | the contract test, two decline tests (RED) and one taken-write control | none: tests only |
| `d32ec02c` | this log, before measurement | none |
| `4bd0037b` | **the contract's page/offset arithmetic**, after the measured failure of §5.2 | none: `Terminal::line` only, no call site |
| `2b632166` | this log's measured outcome (§5.1-§5.2) | none |
| `32b2c28d` | **production**: `terminal_decline`, the five call sites, the loop's pass and last-open state | one `warn!` a decline; no decision, counter or protection touched |
| this commit | §8, the production section | none |

Every commit is on `origin/leotux-t041-terminal-decline`.

## 3. The design, as landed (§3 is the contract; §3.1 is what the call sites must keep)

### 3.1 The gates: the return sites, not the theories

`Gate` names the five places `on_write` returns `EXCEPTION_CONTINUE_SEARCH`, at the lines
they stand at in `86de421b`:

| gate | line | when | `id()` |
|---|---|---|---|
| `NotWrite` | 7762 | not a write AV — a read, or a type the handler does not take | `not-write` |
| `UnderLock` | 7778 | a fault on a thread that holds a shard's lock (nothing is opened there: waiting would be waiting for itself) | `under-lock` |
| `EveryViewRefused` | 7833 | a give-back of the open was refused **and** `open_every_view` could not open every view | `every-view-refused` |
| `FallbackRefused` | 7978 | the `desynced` fallback's all-view open could not open every view | `fallback-refused` |
| `Tail` | 7988 | the last look opened nothing and `came_back` found no mapping change to wait for | `tail` |

Two corrections to the dig's vocabulary, both deliberate:

* **"Broke on an unwritable page" is not a gate.** The `break` at `7842-7854` does not
  return; it falls through the off-lock and `desynced` fallbacks to the tail. So the dig's
  third hypothesis is `Tail` with `loops < 3` **and** `opened > 0` — a state, not a site.
  (No test drives it: see §6.)
* **There is no "ours-exit" gate.** `fail(exit)` for one of our own safe copies returns
  `EXCEPTION_CONTINUE_EXECUTION`, not a decline; a record of it would be a record of a store
  that went on.

The dig's three candidates therefore map onto **(gate, state)** as: *unbookmarked fault* →
`Tail` with `marks.known`, `!marks.desynced`, `!refused`; *refused give-back* →
`EveryViewRefused` with `refused`; *given back but not at the fault's address* → `Tail` with
`opened > 0` and `!writable`. The gate answers "which return"; the fields answer "which
cause". That division is the whole point of the record: run99's three candidates cannot be
told apart by a gate id alone, and no single field of it is sufficient.

### 3.2 The fields

`Terminal` (`watch.rs:8111`): `at`, `block`, `gate`, `loops`, `opened`, `refused`,
`writable`, `bit`, `in_flight`, `marks`, `regions_all`, `regions_any`, `elsewhere`,
`changes`, `thread`. `Marks` (`8085`): `known`, `protected`, `clean`, `absent`, `held`,
`desynced`, `foreign`, `left_alone`, `aliased`.

Four readings that are easy to get wrong, and are documented on the types:

1. **`regions_all` / `regions_any`** are `regions_of(block, false)`'s two answers with
   nothing given back (`6351-6410`): `any` is "the block has a committed region of ours at
   all"; `all` is "every one of them is writable now". A block of the guards' that is
   read-only reads **`any = true, all = false`**; a block with nothing of ours in it reads
   `any = false`. So `any` is the run99 "was the walk's block ours" question and `all` is
   "did the walk believe it had given it back".
2. **`loops`** is the ordinal (1-based) of the retry loop's pass the decline was decided on,
   and 3 when all three passes ran and opened nothing; it is 0 for the two gates before the
   loop. It is what separates the dig's `break` case (`loops < 3`, `opened > 0`) from an
   exhausted loop (`loops = 3`, `opened = 0`).
3. **`marks.known = false`** is not "nothing of the guards'": it is "the shard's lock was
   held elsewhere (or poisoned) and the record would not wait for it". A record with
   `known = false` is itself a finding — the decline was decided while another thread was in
   that shard.
4. **`elsewhere`** is the census's count of the block's pages shown at a second address
   (`inplace::shown_elsewhere`); with `VICTORY_VIEW_GUARD=0` it is always 0, because the
   guard does not consult the census at all.

### 3.3 The constraints the record holds (and the call sites must keep)

* **No guard lock.** `marks_of` uses `GUARDS[shard].try_lock()` and answers
  `Marks::default()` (`known = false`) when it is held (`8176-8190`). The record can be
  taken on a thread that holds the shard — which is exactly the `UnderLock` gate — without
  waiting on itself. It also does not build a `Held`: `Held::drop` drains `OPENED_HELD` and
  can give blocks back, which a record must never do.
* **No journal lock.** Nothing of the journal is read. (`journal_qword` is the handler's, and
  it is read before the open, not here.)
* **The census's read lock, once.** `elsewhere()` takes the view table's read lock. That is
  not a guard lock and not a journal lock, and it is where the handler already reads on a
  fault: `open_fault`'s alias census calls `inplace::pages_of` on the same path
  (`6508-6520`). One read, at a process-ending event, and `shown_elsewhere` returns before
  touching the map when no page is shown twice.
* **No decision.** No protection is changed, no counter incremented, no bit, no entry, no
  journal note, no return value. `terminal_at` returns the record and keeps it for the
  thread; the call site decides nothing with it.
* **No window.** The slot is the thread's, filled the first time a decline is recorded and
  counted after; nothing gates it on `VICTORY_FAULT_BOOK`, on the frame, or on the elapsed
  time. A decline ends the process, so at most one record is ever printed.
* **No allocation beyond the record.** No `Vec` is built for the line until the line is
  printed (next commit), and the record itself is a `Copy` struct of 15 words.

### 3.4 What is deliberately *not* in the contract

No env switch (the ticket says unconditional, and a switch would make the next run's
diagnostic a configuration again); no `tracing` call (that is the next commit's, so this one
is inert byte for byte in behaviour); no change to `Fault`/`Site`/`Taken` semantics — in
particular `Taken` is still noted at `apply_runs`' entry, before its call, and still records
a plan rather than a success (`5524-5530`, dig §4).

## 4. The tests

Four tests at the end of `watch::tests` (`13683-13901`), all on states the suite already
builds. No fixture is invented, and neither rejected shape is used: a two-view placeholder
cannot be guarded at all (`11566-11592`, and run97's review §4.1), and a guard-then-split
fixture cannot reach its precondition (the remap gives the kept pages fresh
`PAGE_READWRITE`).

### 4.1 `a_terminal_record_names_its_gate_and_carries_its_state` — the contract, GREEN from `4bd0037b`

One word a gate; a record built by hand (`at = 0x89fcffe8`, run99's address, so the line's
`page`/`off` arithmetic is checked against a real one); then every field the line must carry,
and `Marks::default().known == false`. It fails if a field is dropped from the line or two
gates come to share a word. It touches no fault and no handler.

It did its job before it went green: at `d32ec02c` it failed at `13750` on the `page` field,
and the failure was a defect in the contract, not a loosened expectation (§5.2). The
assertion is unchanged by the fix.

### 4.2 `every_view_refused_decline_leaves_one_terminal_record` — **RED**, gate `EveryViewRefused`

A guarded view (`one_view_one_shard`, `guard`), every give-back of the block refused
(`seams::arm_failed_give_back_always`), then a store at `view + 16` with a `DecliningProbe`
armed. The handler's open is refused and its all-view repair is refused, so the store ends at
`7833`. This is the run99 candidate the dig called "a give-back that was asked for and did
not come back".

Intended values, and why they are exact: `gate = EveryViewRefused`; `loops = 1` (the refusal
returns inside the loop's first pass); `opened = 0` (nothing came back — `make_writable_with`
returns false before any call); `refused = true`; `writable = false`, `bit = false` (the
seam's refusal clears `PROTECTED` as `writable_one` does), `in_flight = false`; `marks.known`
true, `protected` false (the open took the entry out), `clean` false, `desynced` true (the
refusal's record); `regions_any` true and `regions_all` false.

### 4.3 `an_unbookmarked_read_only_view_decline_leaves_one_terminal_record` — **RED**, gate `Tail`

A tracking view's page made read-only with `set_read_only` and nothing else: no bit, no
entry, no record — the dig's "unbookmarked fault", which is what run99's page looked like if
its guard bookkeeping had been dropped. It is declined, **correctly** (a page read-only with
no open before it is not the guards' to take; the same state's existing test says so). The
record's job here is to name *which* refusal it was, not to make the refusal a bug.

Intended values: `gate = Tail`; `loops = 3` (all three passes ran and `open_fault` opened
nothing: `mine` empty and the unbookmarked-fault alias proof finds no other protected view,
`6508-6544`); `opened = 0`, `refused = false`; `writable`, `bit`, `in_flight` false; every
`Marks` membership false with `known` true; `regions_any` true, `regions_all` false;
`elsewhere = 0` (one view of those bytes).

### 4.4 `a_taken_write_leaves_no_terminal_record` — the control, GREEN at every commit

`window_left_read_only()`'s state with its give-back coming back: the fallback opens the
block, the store goes on, `probe.declined() == 0`, and `terminals_in_test() == 0` with
`terminal_in_test() == None`. A record here would mean the record is "one a store", not "one
a decline", and the two RED tests would prove nothing.

## 5. The commands, and what the RED looks like

From `victory-7900xtx/`, the serial diag Windows-target environment T039/T040 used — with
`PATH="$HOME/.cargo/bin:$PATH"`, because the tree pins `1.98.1` in `rust-toolchain.toml`
and the system `cargo 1.99.1` has no `x86_64-pc-windows-msvc` `core`:

    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::tests::every_view_refused_decline_leaves_one_terminal_record
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::tests::an_unbookmarked_read_only_view_decline_leaves_one_terminal_record
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::tests::a_terminal_record_names_its_gate_and_carries_its_state
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::tests::a_taken_write_leaves_no_terminal_record

Predicted for 4.2, at `watch.rs:13787`, one assertion failure and no compile error:

    assertion `left == right` failed: a write the guards declined must leave one terminal
    record naming the gate it declined at (T041)
      left: None
     right: Some(EveryViewRefused)

Predicted for 4.3, at `watch.rs:13842` — the same shape, `right: Some(Tail)`. Everything
before those assertions in both tests is expected to pass: the probe's `declined() == 1` and
the read-back are the existing GREEN behaviour of
`a_failed_give_back_declines_instead_of_faulting_again` and
`a_write_to_a_view_page_read_only_with_no_open_before_it_is_still_declined`, and the
premises (`set_read_only`, `!PROTECTED.all`, no entry, no record) are asserted before the
store so a fixture defect fails at the premise, not at the record.

Predicted GREEN and unchanged (none of them edited):

* `watch::tests::a_terminal_record_names_its_gate_and_carries_its_state`
* `watch::tests::a_taken_write_leaves_no_terminal_record`
* `watch::tests::a_failed_give_back_declines_instead_of_faulting_again`
* `watch::tests::a_write_to_a_view_page_the_window_left_read_only_is_taken`
* `watch::tests::a_write_to_a_view_page_read_only_with_no_open_before_it_is_still_declined`
* `watch::tests::a_write_to_a_read_only_page_that_is_no_view_is_still_declined`
* `watch::tests::a_page_the_title_made_read_only_after_an_old_open_is_still_declined`
* `watch::tests::a_write_is_declined_on_a_thread_that_holds_the_guards`
* `watch::tests::a_block_a_protection_is_asking_for_is_opened`
* `watch::tests::a_refused_give_back_in_the_off_lock_branch_records_the_block`
* `watch::tests::a_refused_give_back_in_the_unguard_records_the_block`
* `watch::tests::the_off_lock_branch_opening_a_block_leaves_no_record_behind`
* the full serial gate at its established baseline (nothing but the two new REDs).

### 5.1 Measured at `d32ec02c` (the orchestrator)

* Both intended REDs are **exact**: `every_view_refused_decline_leaves_one_terminal_record`
  at `watch.rs:13787`, `left: None`, `right: Some(EveryViewRefused)`;
  `an_unbookmarked_read_only_view_decline_leaves_one_terminal_record` at `:13842`,
  `left: None`, `right: Some(Tail)`. No compile error, no fixture failure — every premise
  assertion before them passed.
* The eleven other controls are green.
* `a_terminal_record_names_its_gate_and_carries_its_state` **failed** at `13750`: the line
  said `page=0x89fc0000` and `off=0xffe8` where the assertion expects `page=0x89fcf000`.
  That is the contract's own arithmetic, not a RED of this ticket.

### 5.2 The cause, and the fix (`4bd0037b`)

`PAGE` in this file is `64 << 10` (`watch.rs:64`) — the 64 KiB block, which `BLOCK` aliases
(`2039`) — so `at & !(PAGE - 1)` masked run99's store to its **block**, `0x89fc0000`, and
`off` was computed as the offset in the block, `0xffe8`. The record carries the block in its
own field; `page` and `off` are the 4 KiB page the address is in, which the file names
`KERNEL_PAGE` (`watch.rs:66`, `4096`). Fixed to `page = at & !(KERNEL_PAGE - 1)` and
`off = at & (KERNEL_PAGE - 1)`, with the trap named in a comment at the mask: run99's store
is `page + 0xfe8`, `block + 0xffe8`.

The assertion is not loosened — it still requires `page=0x89fcf000` and `off=0xfe8`, the
values a record of that store must carry. The change is 7 insertions and 7 deletions in
`watch.rs`, net zero lines, so the two RED sites are still `:13787` and `:13842`. No call
site, no decision, no other field touched.

## 6. Compile evidence, and the warnings, honestly

Command (twice, once per source commit), `CARGO_BUILD_JOBS=2 nice -n 19`, no `gta6*` unit
active:

    cargo check -p victory-gpu --lib --tests --locked --target x86_64-pc-windows-msvc --profile diag --features diagnostics

* At `0113e507` (contract only): `Finished diag profile [optimized + debuginfo] target(s) in
  36.43s`, exit 0. The **lib** build has one warning and it is the tree's own (`draw.rs`);
  none from `watch.rs`, because `#[cfg_attr(not(test), allow(dead_code))]` covers the
  contract. The **lib-test** build names eleven of the contract's items unused — expected:
  the tests that use them are the next commit.
* At `71200cb9` (tests): `Finished … in 14.22s`, exit 0, and the lib-test build is down to
  three from `watch.rs`: `marks_of` (8176), `terminal_at` (8203), `keep_terminal` (8238).
  Those three are exactly the ones only a **call site** can use, so they are unused until the
  production commit; the tests use everything else. The lib build is still the tree's one.
* At `4bd0037b` (the arithmetic fix): `Finished … in 15.39s`, exit 0, the same three
  `watch.rs` items unused in the lib-test build and the lib build still the tree's one.
* `rustfmt --check --edition 2024` on `watch.rs` parses (0 errors); the tree is not
  rustfmt-clean and stays as it was (the pre-existing hunks are unchanged in kind and count).

Not run, deliberately: `cargo test` (this lane's boundary), the game, Wine, the container
suite. `git diff --check` clean on both commits.

## 7. Caveats the next stage must know

1. **The call sites are five, and each one must pass the loop's pass.** `NotWrite` and
   `UnderLock` pass `loops = 0` and `opened = 0`; `EveryViewRefused` passes the pass the
   loop was in (`1` here) with `opened`/`refused` from `open_fault`; `FallbackRefused` and
   `Tail` pass `3` when the loop ran out. A call site that passes a constant would make the
   dig's `break` case indistinguishable from an exhausted loop, and 4.2's `loops = 1` would
   fail — which is the test doing its job. (Landed so: §8's table.)
2. **Take the record at the return, not at the decision.** On the tail path `came_back` runs
   *before* the return and can itself open the block (in which case there is no decline and
   no record); what the record reads is therefore the state at the return. `opened` and
   `refused` are the loop's last open's, not `came_back`'s attempt — a reader must not take
   `opened = 0` for "nothing ever tried".
3. **`UnderLock` records with `marks.known = false`** by construction (the thread holds the
   shard it would have to try). That is the honest reading and it is worth keeping: a
   `under-lock` line that said `known = true` would mean the record took a lock the handler
   may not take.
4. **`FallbackRefused` has no test, and cannot have one with the current seams.** The site
   is reached through `desynced_alias_block`, which needs `g.aliased` or a second view of the
   page — the two-view fixture the ticket forbids and whose protection precondition cannot
   hold. The variant stays so that a run which reaches it names it, and so the reviewer can
   see the gap rather than a `_ =>` arm.
5. **`NotWrite` is not driven either.** A read fault on a guard-protected page does not happen
   (read-only refuses writes, not reads); the gate is for the non-AV codes and for a read
   whose mapping wait refused. Left in for completeness of the return list.
6. **The record is not printed yet**, so a run with this tree behaves exactly as `86de421b`
   did. The next commit adds the `tracing::warn!` at the five returns and the record's line;
   it must not change a single decision to do it.
7. **`Marks::default()` is `known = false`, not `false` memberships.** Any future consumer
   that treats a default `Marks` as "nothing of the guards'" would misread a `under-lock`
   record. The tests assert both halves of that distinction (§4.1, §4.3).
8. **`PAGE` is 64 KiB here and `KERNEL_PAGE` is 4 KiB.** The record's `block` is the guard's
   64 KiB block, its `page` and `off` the 4 KiB page — and the dig's region observations are
   about the 4 KiB runs inside a block. Anyone reading the line against a crash log should
   check which one a number is before drawing a conclusion from its alignment; §5.2 is what
   the other way round cost this lane.

## 8. Production (`32b2c28d`)

`terminal_decline` (`watch.rs:8251`) is `terminal_at`, the line printed, and the handler's
answer — `EXCEPTION_CONTINUE_SEARCH` — so every call site is `return terminal_decline(…)`
and the decision around it is byte for byte what it was. Five sites, one per return:

| site | line | gate | loops | opened / refused |
|---|---|---|---|---|
| not a write AV | 7765 | `NotWrite` | 0 | 0 / false |
| this thread holds a shard | 7782 | `UnderLock` | 0 | 0 / false |
| refused give-back, all-view repair failed | 7846 | `EveryViewRefused` | the loop's pass | that pass's `opened`, `refused` |
| the `desynced` fallback's all-view repair failed | 7991 | `FallbackRefused` | the pass the loop ended on | the last open's |
| the tail, after `came_back` | 8003 | `Tail` | the pass the loop ended on (3 when it ran out) | the last open's |

Three details of the accounting, because the record is only worth what they are:

* **The pass.** `passes` is a `u8` beside the loop, incremented at its top: 3 when all three
  passed and opened nothing, the pass it `break`ed on otherwise. That is what makes the dig's
  "handed back but not at the fault's address" (`Tail`, `loops < 3`, `opened > 0`)
  distinguishable from an exhausted loop (`Tail`, `loops = 3`, `opened = 0`) — the two states
  that end at the same return and that run99's region shape cannot separate.
* **`opened` / `refused` after the loop.** The loop's own tuple is scoped to the pass, so the
  last pass's two answers are kept in `opened_last` / `refused_last` for the two sites after
  it. Nothing reads them to choose; the freeze is the record's.
* **`Tail` after `came_back`.** The record is taken in the `None` arm *after* `came_back`'s
  answer, so `opened = 0` there means "the loop's last open brought nothing back", not
  "nothing was tried": `came_back`'s own attempt is not that count and, when it succeeds, the
  arm is not reached at all.

`UnderLock` reads none of the shards' sets: `terminal_at` answers `Marks::default()` for that
gate instead of trying, so `marks.known` is false **by construction**. The gate exists for a
thread inside the guards, where nothing may be read of them — and a `try_lock` that happened
to succeed from a *different* shard would say something the record cannot act on and the next
reader would over-read. That record does read the census (for `elsewhere` and the region
walk) while the thread holds a shard, which is the order `passed_over` already takes under the
same lock in `apply_runs`; no new lock order is introduced, and nothing waits.

Nothing else moved. The three resume returns are untouched (7807, 7848, 7970 — a resume is no
decline and records nothing); `open_fault`, `open_every_view`, `came_back`,
`came_back_with_record` and `journal_write` keep their order and their answers; no protection,
counter, refresh or journal state is written; the shard is only ever `try_lock`ed and no
`Held` is made; nothing of `crate::faultbook` is read or written, so the record is
independent of its window and of `VICTORY_FAULT_BOOK*`; and no store is skipped
(`titlewrite::store` is where it was, on the guarded path only). The inert phase's ten
`#[cfg_attr(not(test), allow(dead_code))]` attributes are gone, since every item is used now.
`install`'s `use` list lost `EXCEPTION_CONTINUE_SEARCH`: the helper is the one place that
names it.

**One consequence, by design.** The handler cannot know whether the process will survive a
decline, so a decline the title's own handler then answers (`skip_null_faults`, a store
through a small pointer) prints too — `gate=tail`, `at` small, `marks` all false, the walk's
`regions_any` false. Nothing is deduplicated or rate-limited: the line before the end is the
one that was fatal, and a filter that hid an earlier one could hide it too. A run's log is
read for the last `gate=` line.

### 8.1 What the tests read now

Unchanged assertions, and the values production must produce (§4.2, §4.3):

* `every_view_refused_decline_leaves_one_terminal_record` (`assert_eq!` at `watch.rs:13814`):
  `Some(Gate::EveryViewRefused)`, one record, `loops = 1`, `opened = 0`, `refused = true`,
  `!writable`, `!bit`, `!in_flight`, `marks.known`, `!protected`, `!clean`, `desynced`,
  `regions_any && !regions_all`.
* `an_unbookmarked_read_only_view_decline_leaves_one_terminal_record` (`:13869`):
  `Some(Gate::Tail)`, one record, `loops = 3`, `opened = 0`, `refused = false`, `!writable`,
  `!bit`, `!in_flight`, every `Marks` membership false with `known`, `regions_any &&
  !regions_all`, `elsewhere = 0`.
* `a_taken_write_leaves_no_terminal_record` and the contract test: unchanged, green.

Not run here: the RED-to-GREEN transition is the orchestrator's measurement, as before.

### 8.2 Compile evidence

    cargo check -p victory-gpu --lib --tests --locked --target x86_64-pc-windows-msvc --profile diag --features diagnostics

at `32b2c28d`: `Finished` in 13.15 s, exit 0. The lib build has the tree's one warning
(`draw.rs`), the lib-test build two (`host/card_steps.rs`'s `forget` and the same `draw`
one) — **none from `watch.rs`**, and none of the contract's items is unused any more.

## 9. Not in this lane

No switch (the record is unconditional), no new guard or journal counter, no change to
`Fault`/`Taken` or to any resume, protection, refresh or journal decision, no fault-book
window change, no store skip, no fixture for a gate the existing seams cannot build, and no
assertion on the record of `UnderLock` or `FallbackRefused`: `a_write_is_declined_on_a_thread_that_holds_the_guards`
already reaches `under-lock` and now leaves a record with `marks.known = false`, but nothing
checks it — a one-line addition there would pin the rule, and it is not this commit's (the
brief forbids editing the RED tests, and that test is a control). `NotWrite` has no in-process
rescue that a test could use (`DecliningProbe` answers write faults only, so a read decline
would end the test process), and `FallbackRefused` needs an aliased page (§7.4-§7.5). No game,
Wine, `cargo test` or container run, no FPS claim, and no edit to the shared `TODO.md`.

## 10. Files touched

`victory-7900xtx/crates/victory-gpu/src/watch.rs` only: the contract (`Gate`/`Marks`/`Terminal`
and the helpers), the five call sites in `on_write` (`7765-8003`) and the tests, all as of
`32b2c28d`; and this log. Nothing else.
