# T042 — the give-back attempts at the tail: contract, tests, and the RED each is for

Lane state: **tests-ready** — the inert contract, the deterministic tests, and this log.
No capture is implemented: `Terminal.came` is `Tail::NotRun` on every record, so the seven tail
tests fail by assertion, not by a missing type. Worktree
`worktrees/t042-decline-attempts`, branch `leotux-t042-decline-attempts`, base `803450d9` (the
run100 candidate). Nothing is merged. **This lane ran no `cargo test`, no Wine, no game**; the
RED is the orchestrator's to measure.

Inputs read: `leonida-reviews/run100-guard-decline-dig.md` §0, §2, §10 (the capture, its fields,
its print, and what it deliberately cannot settle); the T041 lane log and its production section
(the five gates, the record's constraints, the established diag/Windows commands); `watch.rs`'s
`came_back`, `again_after_change`, `open`/`open_fault`, `on_write`'s tail, `Marks`/`Terminal`,
and the test machinery (`seams`, `DecliningProbe`, `window_left_read_only`, `one_view`,
`set_read_only`).

## 1. What the ticket is

At `gate=tail` the dispatch's last act is `came_back(at, true)` (`watch.rs:8005`), which makes
**one to five** opens (`:7143`, then `again_after_change`'s four, `:7057`) and keeps none of
their answers: `open` returns `open_fault`'s `here` and drops `refused_any` (`:6474`), so which
attempt held the block's entry, which one was refused, and which one found the refusal's
`desynced` record are all lost. run100's record therefore says `gate=tail` and nothing about the
antecedent (dig §0, §5-§6). The two post-loop give-backs — the off-lock rescue (`:7921`) and the
`desynced` fallback (`:7969`) — throw their answers away the same way (`:6254` clears the bit
whatever Windows said).

T042 is observation only: record each attempt as the decision made it, in fields the record can
carry, and decide nothing.

## 2. The design (as contracted)

`watch.rs`, beside `Terminal`, all inert in `8a7773fa`:

| type | is | holds |
|---|---|---|
| `Attempt` | one `open` of `came_back`'s, `at..at+1`, one block | `entry` (`g.protected`), `desynced` (`g.desynced`), `opened` (`open_fault`'s `here`, 0 or 1), `refused` (`refused_any`, which `open` discards) |
| `Snapshot` | the last attempt's read | `Marks`, plus `watched` and `in_flight` — the two predicates `desynced_block` reads that `Marks` lacks |
| `ATTEMPTS` | `5` | 1 + `again_after_change`'s four |
| `Ended` | why the wait stopped | `NoChange` (`:7059`) or `Four` (`:7067`) |
| `Tail` | what `came_back` answered | `NotRun` (a gate before it), `NotOpened` (`CHANGING`, `:7130`: no read, so no marks), `Opened { made, ended, attempts, marks_at }` |
| `GiveBack` | one post-loop give-back | `None`, `Back`, `Refused` — `Terminal.offlock` and `.fallback` |

`Terminal` gains `came`, `offlock`, `fallback`; its line gains
`came_back=<made>/5 ended=<…> attempts=[k:refused entry=1 desynced=0]… came_opened=0,0 marks_at=k{…}
offlock=none fallback=none`, or `came_back=n/a(gate)` / `came_back=not-opened(changing)`.

The constraints the production commit must keep (they are what the tests' expected values are):

* **Read under the shard lock `open_fault` already holds, before `clean`/`protected` are
  removed and before a refusal records `desynced`** (`:6543-6553` vs `:6569-6578`, `:6619`,
  `:6664`). So a slot is what the attempt **found**: the attempt that refuses shows
  `entry=1, refused` with `clean=true, desynced=false` still in its snapshot, and the record it
  makes appears in the **next** attempt's read (tests 3a/3b). The block the capture is of is
  `at / BLOCK`, not `open_fault`'s `fault` argument: `came_back` calls `open(at, at + 1)`, whose
  `fault` is `None`, and the one-block range fixes the block — so the capture is defined only for
  that range and needs no new argument to know which block it is of.
* **Fixed size, no allocation, no new lock, no wait, no state, no counter, no protection, no
  refresh, no resume decision.** The buffer is one `Tail` in `on_write`'s frame, filled in place
  and copied into `Terminal` (which is `Copy`); the copy is what outlives the frame, through
  `keep_terminal`.
* **Only the tail pays.** 8005 is the sole `came_back(at, true)`; 7762 is the read path and
  never opens. `open`'s signature does not change (it forwards `None`), so none of its call
  sites change; `open_fault` gains one `Option<&mut Seen>` and the fixture call sites inside
  `mod tests` (the dig's §10.2 list: the four `open` callers and the two `open_fault` ones) pass
  `None`. `came_back` gains the out-parameter and both of its call sites are edited.
* **No print for `Back`.** A `Back` resumes the store, so only `None`/`Refused` reach a record;
  the word exists so a capture that ever printed `back` shows as the defect it is.

**One-view, this run.** `open_one_view()` is on unless `VICTORY_OPEN_ONE_VIEW=0`, so
`open == mine` and `refused` is the block's own give-back. Under alias mode `refused_any` can be
an **alias's** refusal with `entry=0`, which must not be read as the block's. No test drives that
shape (a two-view placeholder cannot be guarded, T041 §4): instead the one-view tests pin the
entailment that holds in this run — an attempt that refused has `entry=1` (test 3a/3b) — and the
log states the reading rule the dig gives (§10.4).

## 3. The tests (all at the end of `watch::tests`, `watch.rs:14175-14707`)

Seven drive a real tail decline through `on_write`; three are controls.

| # | test | fixture | what it must show | state |
|---|---|---|---|---|
| 1 | `a_tail_decline_with_no_change_records_the_one_attempt_it_made` | `one_view` + `set_read_only`, no bit/entry/record, no change armed | `Opened{made:1, ended:NoChange}`, `attempts[0] = Attempt::default()` (`entry=0 desynced=0 opened=0 refused=0`), `marks_at = {known}` and nothing else, `offlock=fallback=None` | **RED** |
| 2 | `a_tail_decline_after_four_changes_records_five_attempts_and_why_it_stopped` | same, one finished change between every two attempts | `made:5`, `ended:Four`, all five slots default, `marks_at` unchanged, and no bit/entry/record written by the reading | **RED** |
| 3a | `a_reguard_between_attempts_is_the_attempt_that_holds_the_entry_and_refuses` | same, then a change + `guard()` (a refresh re-guards the block) + one refused give-back | `made:2`, `ended:NoChange`, `attempts[1] = {entry:1, desynced:0, refused:1}`; `marks_at` = `protected+clean`, `desynced=false` (pre-open); `record.marks` after = `!protected !clean desynced` | **RED** |
| 3b | `the_refusal_of_one_attempt_is_the_record_the_next_attempt_reads` | 3a, then a second change and no re-guard | `made:3`; `attempts[2] = {entry:0, desynced:1}` — the refusal took the entry and its record is what the next read finds | **RED** |
| 4 | `a_record_the_fallback_skips_is_read_by_the_attempt_and_nothing_is_asked` (E2) | `window_left_read_only` (`desynced` made by a refused call's give-back) + the journal's block armed (`watched`), which `desynced_block` refuses | `made:1`, `ended:NoChange`, `attempts[0] = {entry:0, desynced:1}`, `marks_at = {desynced, watched}`, `offlock=fallback=None` | **RED** |
| 5 | `both_post_loop_give_backs_refused_are_named_beside_the_attempts` (E5) | the off-lock fixture (bit set, shard entry dropped, page read-only) + two refused give-backs | `offlock=Refused`, `fallback=Refused`; `made:1`, `attempts[0] = {entry:0, desynced:1}` | **RED** |
| 6 | `a_tail_decline_on_the_thread_changing_the_mapping_reads_no_attempt` | the unbookmarked page, with `title_memory_remapping()` held by the faulting thread | `came == Tail::NotOpened` (no read, no marks) | **RED** |
| 7 | `a_decline_before_the_tail_carries_no_capture` | every-view-refused fixture | `came == Tail::NotRun`, `offlock=fallback=None` | GREEN (control) |
| 8 | `a_write_the_fallback_takes_leaves_no_tail_capture` | `window_left_read_only`, fallback opens | no record at all, `terminals_in_test() == 0` | GREEN (control) |
| 9 | `a_tail_capture_names_its_attempts_and_what_each_saw` | none — a `Tail` built by hand | the line's words (`came_back=2/5`, `ended=no-change`, `attempts=[1:none …][2:refused entry=1 …]`, `came_opened=0,0`, `marks_at=2{…watched=true…}`, `offlock=none fallback=none`), `Ended`'s two words, `n/a(gate)`, `not-opened(changing)` | GREEN (control) |

Every fixture assertion (the premises: no bit, no entry, no record, read-only, `desynced`
present, the re-guard took) comes **before** the record is read, so a fixture defect fails at the
premise and not at the capture.

### 3.1 Predicted RED, exactly

`Terminal.came` is `Tail::NotRun` until the call site lands, so each of the seven fails at its
first capture assertion and at nothing before it:

| test | line | failure |
|---|---|---|
| 1 | `watch.rs:14274` | `assertion failed: matches!(record.came, Tail::Opened { .. }): a tail decline must carry the attempts `came_back` made (T042); got NotRun` |
| 2 | `:14335` | same, `got NotRun` |
| 3a | `:14406` | same |
| 3b | `:14478` | same |
| 4 | `:14530` | same |
| 5 | `:14596` | `assertion `left == right` failed: both post-loop give-backs were tried and refused (T042): the sites the attempts cannot name` — `left: (None, None)`, `right: (Refused, Refused)` |
| 6 | `:14643` | `assertion `left == right` failed: a thread inside a change of mapping is not made to wait for it, and its attempt is not read (T042)` — `left: NotRun`, `right: NotOpened` |

## 4. The commands

From `victory-7900xtx/`, the serial diag Windows-target environment T039/T040/T041 used, with
`PATH="$HOME/.cargo/bin:$PATH"` (the tree pins `1.98.1`; the system `cargo 1.99.1` has no
`x86_64-pc-windows-msvc` `core`):

    for t in a_tail_decline_with_no_change_records_the_one_attempt_it_made \
             a_tail_decline_after_four_changes_records_five_attempts_and_why_it_stopped \
             a_reguard_between_attempts_is_the_attempt_that_holds_the_entry_and_refuses \
             the_refusal_of_one_attempt_is_the_record_the_next_attempt_reads \
             a_record_the_fallback_skips_is_read_by_the_attempt_and_nothing_is_asked \
             both_post_loop_give_backs_refused_are_named_beside_the_attempts \
             a_tail_decline_on_the_thread_changing_the_mapping_reads_no_attempt \
             a_tail_capture_names_its_attempts_and_what_each_saw \
             a_decline_before_the_tail_carries_no_capture \
             a_write_the_fallback_takes_leaves_no_tail_capture ; do
      cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc \
        -- --test-threads=1 --exact watch::tests::$t || echo "FAILED $t"
    done

or one test:

    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::tests::a_tail_decline_with_no_change_records_the_one_attempt_it_made

`--test-threads=1` is required: `DecliningProbe` serializes itself but the guard statics are
process-wide and the fixtures hold global state.

## 5. Controls that must stay green, unchanged

None of these is edited, and none may change verdict when the capture lands:

* `watch::tests::a_terminal_record_names_its_gate_and_carries_its_state` — its `Terminal`
  literal gained the three new fields (`came: Tail::default()`, `offlock/fallback: GiveBack::None`)
  in the contract commit; **every assertion in it is unchanged**, and it is the check that the
  line still names every T041 field.
* `watch::tests::a_taken_write_leaves_no_terminal_record`
* `watch::tests::every_view_refused_decline_leaves_one_terminal_record`
* `watch::tests::an_unbookmarked_read_only_view_decline_leaves_one_terminal_record`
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
* the whole serial gate at its established baseline, with **only** the seven named REDs.

## 6. Caveats

1. **One test-only seam.** A deterministic multi-attempt fixture needs a change of mapping
   between two attempts, and nothing on a single test thread makes one. `seams::between_attempts`
   (a closure run at the top of each of `again_after_change`'s four tries) and
   `seams::note_change` (a finished change's two `CHANGES` increments, so the count stays even)
   are that, `#[cfg(test)]`, in the module's established style (`seams::give_back_fails` is
   called from `make_writable_with` the same way). Nothing is armed in a run and the line
   compiles out; the only edit to a production function is that one `#[cfg(test)]` call.
   `seams::Armed` clears it however a test ends.
2. **`ended=four-tries` is this lane's word.** The dig names `no-change` only; `Four` had to be
   called something. The contract test pins it, so a production implementer reads it here.
3. **Nothing inside the seam closure may assert.** It runs inside `on_write`, an
   `extern "system"` function: a panic there aborts the process instead of failing the test. The
   re-guard's answer is recorded in an `Rc<Cell<bool>>` and asserted after the store, before the
   record is read.
4. **`E5` needs both switches on.** It returns early with a printed note if
   `VICTORY_PROTECT_OFFLOCK` or `VICTORY_PROTECT_FALLBACK` is `0` — the established pattern of
   `a_refused_give_back_in_the_off_lock_branch_records_the_block`. A run with either off makes
   this test a silent pass, which is not evidence.
5. **E2 is driven by the journal's block, not by a fabricated set.** `desynced_block` refuses
   `watched` blocks (`:8531`), so `seams::arm_watched(gap)` skips the fallback with the state
   `window_left_read_only` really made. That is one of the dig's E2 shapes ("a
   `desynced_block`/`desynced_alias_block` clause false"); the "record predates the dispatch"
   reading of the same row is *not* distinguishable and is not claimed.
6. **Test 1 and 2 assert the whole snapshot.** Their premises pin `held`, `absent`, `foreign`,
   `aliased` and `left_alone` false before the store, so a fixture that drifts fails at the
   premise with a named message rather than at the snapshot.
7. **Alias mode is not driven** (no guardable two-view fixture). Under
   `VICTORY_OPEN_ONE_VIEW=0` an `entry=0` + `refused` attempt is an alias's refusal; the one-view
   tests pin `entry=1` whenever an attempt refused, which is the entailment this run's reads rely
   on.
8. **Compile evidence, honestly.** `cargo check -p victory-gpu --lib --tests --locked --target
   x86_64-pc-windows-msvc --profile diag --features diagnostics` finished clean at both commits
   (`CARGO_BUILD_JOBS=2 nice -n 19`, no `gta6*` unit active): one `victory-shader` `unused_mut`,
   one `draw.rs` dead-code warning, and the lib-test `host/card_steps.rs::forget` — all
   pre-existing, **none from `watch.rs`**. Not run, deliberately: `cargo test`, Wine, the game,
   the container suite.
9. **The theory the tests encode is run100's, not mine.** They are RED against a capture that does
   not exist; that they are RED proves nothing about the capture's correctness — the GREEN and the
   two controls are what will.

## 7. Not in this lane

No capture, no call site, no print change beyond the contract's own line, no new lock, wait,
state, counter, protection, refresh or resume decision, no `Seen` plumbing (that struct is the
production commit's, since no test reads it), no alias-mode fixture, no test under Wine, no game
launch, no edit to the shared `TODO.md`.

## 8. Commits and files

| commit | what |
|---|---|
| `8a7773fa` | the inert contract: `Attempt`, `Snapshot`, `ATTEMPTS`, `Ended`, `Tail`, `GiveBack`, `Terminal.came/offlock/fallback`, the line's words; `terminal_at` defaults them; T041's contract literal gains the three fields |
| `ba3f739a` | the seam and the ten tests |
| this commit | this log |

Both are on `origin/leotux-t042-decline-attempts`. `victory-7900xtx/crates/victory-gpu/src/watch.rs`
and this log only.

## 9. Orchestrator RED and small format-fix exception

The central serial Wine run at `38764044` measured all seven intended REDs, but the
hand-built line control also failed: `Tail::summary` wrapped the per-attempt brackets in
an outer pair, producing `attempts=[[...]]` instead of the reviewed `attempts=[...]`.
Two other controls passed. Evidence: `run-dirs/review-gates/t042/red-ba3f739a.log`.

The orchestrator used the small one-file exception in AGENTS.md: two line edits to the
inert formatter only, against that existing failing test and with no new public behavior.
This avoided an agent round trip for a measured formatting defect; it is not the capture
implementation. The same ten-test serial rerun then measured exactly seven intended REDs
and all three controls GREEN. Evidence: `run-dirs/review-gates/t042/red2-format-fix.log`.
The exception and its test result are committed separately before production resumes.

## 10. Production (`4049283f`)

The minimal capture, on top of `2baf0b9b` (the single-bracket format fix is untouched —
`Tail::summary` is not edited by this commit). `watch.rs` only.

### 10.1 Where it stands

| site | line | what it does now |
|---|---|---|
| `open_seen` | `6482` | one line: `open_fault(…, Some(seen))`; the only caller that asks for a capture |
| `open` | `6474` | unchanged signature; forwards `None`, so none of its ten call sites changed |
| `open_fault` | `6522` | gains `mut seen: Option<&mut Seen>`; `captured = at / BLOCK` |
| the locked read | `6567-6585` | inside the `Guards::lock(shard)` block, right after `mine`, and **before** `told`/`clean`/`protected` are touched: `entry = mine.contains(&captured)`, `desynced = g.desynced.contains`, and the full `Snapshot { marks: Marks::of(&g, captured), watched: watched(captured), in_flight: IN_FLIGHT.any(..) }` |
| the outcomes | `6748-6752` | after the loop: `opened = u8::from(here != 0)`, `refused = refused_any` — the two answers `open` drops |
| `came_back` | `7179` | `tail: Option<&mut Tail>`; `CHANGING` writes `NotOpened` before returning; otherwise a fixed `[Attempt; ATTEMPTS]`, a running `made`, one reused `Seen`, the last `Snapshot`, and `Opened { made, ended, attempts, marks_at }` written only when the answer is `false` |
| `on_write` | `7883` | `let mut came = Tail::default(); offlock/fallback = GiveBack::None` beside `passes`; the tail arm passes `Some(&mut came)` |
| off-lock branch | `8046` | `offlock = GiveBack::Refused` on the refusal path (`Back` is not assigned: a resumed store leaves no record — dead store, see §10.3) |
| fallback branch | `8085` | `fallback = GiveBack::Refused` on the one-view refusal path; the `if one_view && make_writable(..)` is split into `if one_view { if make_writable(..) { … return } fallback = Refused }` — same order, same calls |
| records | `8544`, `8597` | `terminal_at`/`terminal_decline` take the three values and copy them in; non-tail records use `Tail::NotRun` and their current locals (defaults `None`/`None`; `fallback-refused` can carry an off-lock refusal) |
| `Marks::of` | `8507` | the field list `marks_of` had, as an associated fn so the capture can read it under a lock it already holds; `marks_of` is now `Marks::of(&g, block)` with `known` unchanged |

### 10.2 What each test must read now (predicted, not claimed)

| test | predicted |
|---|---|
| 1 no change | `made=1`, `ended=NoChange`, `attempts[0]=default`, `marks_at` all-false with `known`, `offlock=fallback=None` |
| 2 four changes | `made=5`, `ended=Four`, five default slots, same `marks_at` |
| 3a re-guard | `made=2`, `attempts[1]={entry:1,desynced:0,opened:0,refused:1}`, `marks_at` `protected+clean` `desynced=false`, `record.marks` `desynced` and no entry |
| 3b after a refusal | `made=3`, `attempts[2]={entry:0,desynced:1,opened:0,refused:0}`, `marks_at` `desynced` |
| 4 E2 | `made=1`, `attempts[0]={entry:0,desynced:1}`, `marks_at` `desynced+watched`, both post-loop words `None` |
| 5 E5 | `offlock=Refused`, `fallback=Refused`, `made=1`, `attempts[0]={entry:0,desynced:1}` |
| 6 CHANGING | `came=NotOpened` |
| 7 control (every-view) | `came=NotRun`, both words `None` |
| 8 control (taken) | no record |
| 9 contract | unchanged (the format fix and `summary` are untouched) |

The lane runs none of them: focused GREEN, mutation controls and the full serial gate are
the orchestrator's.

### 10.3 Caveats

1. **`GiveBack::Back` is never assigned.** In both branches the success path resumes the
   store and returns before any record exists, so assigning `Back` was a dead store the
   compiler named. The variant stays as the *print's* vocabulary: a record that ever says
   `back` is the capture being wrong, which is what the dig asks it to say. Nothing
   constructs it (`#[allow(dead_code)]` on the enum covers both builds).
2. **`fallback-refused` prints `fallback=none`.** That return is the all-view repair's
   refusal; the `fallback` word is the one-view give-back's (7969 in the dig), which that
   path never asks. The gate names the repair; the word does not lie about a call that was
   not made. Called out here because a reader of a run may expect `refused`.
3. **`Ended` is derived, not reported.** `again_after_change` keeps its signature and its
   test seam; `came_back` reads `made == ATTEMPTS` as `Four`. That is exact on a record:
   the only way to make five attempts is to spend the wait's four, and any attempt that
   came back returns `true` before a record is written. Documented at the line.
4. **`watched(captured)` is read under the shard lock**, as `Guards::rests`/`guard`'s plan
   already read it there; the value is the seam or `VICTORY_WATCH_RANGE`, not guard state,
   and `install()` warms the `OnceLock` before any fault.
5. **The tests' header comment was corrected** (it said the capture was inert). That is the
   only edit inside `mod tests`: `git diff -U0` shows no `assert`/`#[test]` line touched.
6. **`Seen` is private and not part of the contract** — no test names it; the contract the
   tests bind to is `Tail`/`Attempt`/`Snapshot`/`GiveBack`, unchanged.
7. **Compile evidence.** `cargo check -p victory-gpu --lib --tests --locked --target
   x86_64-pc-windows-msvc --profile diag --features diagnostics` at `4049283f`:
   `Finished diag profile … in 12.80s`, exit 0; the only warnings are the tree's own
   (`victory-shader` `unused_mut`, `descriptor.rs` `slot`, `draw.rs` `HeapRanges`,
   `host/card_steps.rs::forget`) — **none from `watch.rs`**, and none of the contract's
   items is unused any more. `git diff --check` clean. Not run: `cargo test`, Wine, the
   game, the container suite.

### 10.4 The next gate

Focused GREEN for the ten tests at `4049283f`, then the mutation controls (the two that
matter: drop the `entry` read and `refused` read; make the snapshot post-open and `3a`'s
`marks_at` must fail), then the full serial suite at its baseline.

## 11. Commits, updated

| commit | what |
|---|---|
| `8a7773fa` | the inert contract |
| `ba3f739a` | the seam and the ten tests (seven RED) |
| `73b3f9f1`, `38764044` | this log's design/tests sections |
| `2baf0b9b` | the orchestrator's single-bracket format fix, and §9 |
| `4049283f` | **production**: the capture, as §10 |
| `cddae4c2` | §10-§11: production design and caveats |
| `368248e5` | §12: central GREEN, mutations and full serial |
| `d6dde159` | the asymmetric assertion and its swap-mutation coverage |
| `df8c945e` | the final prefixed serial evidence |

All on `origin/leotux-t042-decline-attempts`. Files changed by the production commit:
`victory-7900xtx/crates/victory-gpu/src/watch.rs` only.

## 12. Central GREEN, mutations, and full serial

Focused GREEN at production `4049283f`: **10/10**. Every intended RED now passes;
all three controls remain green (`run-dirs/review-gates/t042/focused-4049283f.log`).

Four detached production mutations each failed their target test and were then reverted:

- dropped `entry` capture: `a_reguard_between_attempts…` exits 101
  (`review-gates/t042/mutate-drop-entry.log`);
- dropped `refused` capture: same test exits 101 (`mutate-drop-refused.log`);
- snapshot overwritten **after** the open: same test exits 101 on the exact pre-open
  `protected+clean`/`desynced=false` assertion (`mutate-post-open-snapshot-valid.log`).
  The earlier `mutate-post-open-snapshot.log` was a compile failure, not a measured kill,
  and is superseded by this compiling mutation;
- swapped `offlock`/`fallback` assignment sites: the existing
  `a_failed_give_back_declines_instead_of_faulting_again` exits 101
  (`mutate-swap-post-loop-sites.log`). Its new `(None, Refused)` assertion closes the
  site-attribution gap and passes on the unmutated tree (`asymmetric-fallback-green.log`).

The orchestrator used the same small-fix exception for the two added assertions in
`a_failed_give_back_declines_instead_of_faulting_again`: an existing real-path test, no
new public behavior, and a swap mutation proving the new assertion discriminates. The
first post-open mutation's compile failure was not counted as evidence; the valid
compiling mutation above replaces it.

Every mutation was reverted. The only follow-up code change is that asymmetric test
assertion; production behavior is unchanged.

The first full serial invocation used the unprefixed environment and reported
**578/11/43**: the eleven are the established host-backed CBV/exact-fill no-device
failures, not a T042 regression (`full-cddae4c2-serial.log`). The required prefixed
environment is the title's Wine prefix with native DXVK/vkd3d overrides. Under it the
same HEAD reported **586 passed, 3 failed, 43 ignored**, with exactly the established
runner-exposure failures and no new name (`full-cddae4c2-serial-prefixed.log`):

- `descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`;
- `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`;
- `titlewrite::tests::sites_are_not_written_into_the_source_tree`.

State: **GREEN, awaiting fresh memory-model verification**. No runtime candidate has
been built or launched.

Follow-up `d6dde159` (the asymmetric assertion and this evidence) also passes the full
prefixed serial gate at **586/3/43**, with exactly the same three established failures
(`full-d6dde159-serial-prefixed.log`).

## 13. Review complete

The independent memory-model review at `368248e5` returned PASS. Its two evidence findings
were corrected and independently re-reviewed at `df8c945e`, which also returned PASS:
production is unchanged, the compiling post-open mutation is a real kill, the asymmetric
assertion discriminates a site swap, and the full serial baseline holds.

Non-blocking review notes are preserved: mutation logs would be more self-verifying with
commit headers and diff excerpts (the existing logs are left unmodified); the strengthened
fallback test requires `VICTORY_PROTECT_FALLBACK` on (the run default); the mutation count
and this commit table are corrected in this commit. T042 is review-complete and unmerged.
Next: build and preserve a T034 diagnostic candidate, then request the owner's separate
runtime green light.
