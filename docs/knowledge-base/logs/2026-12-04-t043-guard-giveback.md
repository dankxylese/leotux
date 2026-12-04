# T043 — the give-back must prove the page, and the Δ-without-record door

Lane state: **tests-ready.** The six tests, the two test seams and the inert
contract of the door's switch and counter are in; no decision of the handler is
changed. Worktree `worktrees/t043-guard-giveback`, branch
`leotux-t043-guard-giveback`, base `e773b679` (master). Nothing is merged.
**This lane ran no `cargo`, no `rustc`, no test binary, no Wine and no game** —
the RED is the orchestrator's to measure, and the compiled evidence below is
what a reader must check first.

## 1. The defect (from the completed triage — not re-derived here)

run110 crashed writing a 32-byte descriptor record into the carded 174 MB buffer
(`0x88af0000`) at `0x88d633a0` (`page 0x88d63000`, block `0x88d6`, `+0x3a0`). The
handler's own terminal record (`run-dirs/leotux-t017/run110-protect-coalesce-trace.log:15425`)
reads:

    gate=tail … writable=false bit=false … regions=false/true … marks={known=true
    protected=false clean=false absent=false held=false desynced=false covered=false
    foreign=false left-alone=false aliased=false} … offlock=none fallback=none

— a page read-only by our hand, owned, and with **no bit, entry or record**: the
one state the handler declines with no way back (`watch.rs:8444-8455`,
`:6065-6072`). Block `0x88d6` is **multi-region** (the mapped region starts three
pages into the 64 KiB block), and the best-fit cause is a give-back whose single
answer was trusted while one region of the block stayed read-only:

* `regions_of`'s `all && any` does not clear `all` for a region it will not touch
  — `owned_region` (`:6631-6638` in master's numbering) gates the walk, and
  `_ => all = false` applies only to an *owned* region;
* so `writable_regions` can answer "back" for a block one of whose regions it
  never looked at, `writable_one` has already taken the `PROTECTED` bit with the
  call (`:6585`), and the caller then clears the record —
  `if make_writable(&[block]) { g.desynced.remove(&block) }` (`:6096-6097`, the
  same shape at `:7033-7035` and `:9197`).

The off-lock protection window (`VICTORY_PROTECT_OFFLOCK`, on in that run) is the
likely trigger; coalescing is ruled out (the crash came 13 s into the OFF phase)
and remap/despawn are ruled out by the mapping log.

## 2. The three parts (one integrated change)

1. **The give-back proves the page before it clears the record** (default on: it
   only tightens fail-closed). At the three `desynced.remove` sites the removal is
   conditioned on the region walk saying writable (`regions_writable(block)` /
   `writable(at)`) *in addition to* `make_writable`'s answer — the pattern
   `unguard_blocks` already uses (`:6385-6398`, "Which blocks came back is asked
   of the blocks, never taken from the give-back's one answer"). A block that does
   not prove stays `desynced`: recoverable, with evidence.
2. **One tail door for Δ-without-record** — switch `VICTORY_GUARD_DELTA_DOOR`,
   **default OFF**. Before `terminal_decline` (`:8539`), a block that is
   read-only (a read-only test on the page), owned by the region walk
   (`regions … any`), and with no bit, entry, `covered`, claim or `elsewhere`
   state is opened through the existing all-view open (`open_every_view`,
   `:9158-9210`, which opens the fault's own block and refuses if a give-back
   fails) and the store continues; each such resumption is counted
   (`DOOR_RESUMED`) and the count printed beside the terminal record. Everything
   else declines exactly as today: foreign, left alone, `home_stays_writable`,
   `PAGE_NOACCESS`, a page read-only for a reason that is not ours.
3. **The terminal record names the block's regions**: `regions_at=`, one
   `base+size/protect/allocation` a region, at most three, `,more` for a fourth —
   so the record answers the question it cannot today: which region stayed
   read-only, and who owns it. `base` is the region's start, `size` its bytes
   *inside the block* (a region that begins before the block or ends after it is
   the part of it the block holds), `protect` the `VirtualQuery` protection and
   `allocation` its `AllocationBase`, all `{:#x}`. Test 6 builds the words from
   the fixture's own `VirtualQuery` walk, so the format is pinned independently
   of the print.

**The prefix name `regions_at` is this lane's** (the brief named the fields, not
the word); the tests pin it, so a production implementer reads it here. **The
print is taken where the record is taken** — `Terminal.regions_at: RegionsAt`,
filled by `terminal_at`'s walk, never read off the live protection when the line
is printed: a record says what the decision saw, as every other field does. A
record built by hand (a test's literal) is `unread`.

## 3. The tests

All in `watch::tests` (`watch.rs:16395-16813`, after the guard-batch tests), one thread
(`--test-threads=1`), each with `seams::armed()` held.

| # | test | fixture | what it must show | state |
|---|---|---|---|---|
| 1 | `a_give_back_that_gave_back_one_region_and_not_the_other_keeps_the_record` | `run110_shape()`: one view block guarded/clean, `VirtualProtect` over its tail half leaves it two regions, the record of an open that raced a call set, the bit/entry/clean of the landing cleared; the give-back armed to skip the *start's* region (`seams::arm_region_skipped`) | `open_every_view` answers "back" for the block, the skipped region is `PAGE_READONLY` still, and `desynced` **stays set**; `open_every_view` returns `false`; then the landing reproduced again (`set_read_only` over the block) and the next write at `+0x3a0` is taken by the **existing fallback**, ending `PAGE_READWRITE`, with the record given up by that open | **RED** |
| 2 | `the_block_a_give_back_did_not_prove_is_not_declined_as_run110s_was` | the same fixture, one give-back | the store must not be declined with nothing of the guards' saying why; with the proof removed the failure message *is* run110's line (`gate=tail … desynced=false … regions=false/true`) | **RED** |
| 3 | `the_door_off_declines_the_delta_at_the_tail_and_names_the_blocks_regions` | `delta_without_record(&[1])`: guarded block split at page 1, every mark cleared — a Δ without a record, three regions, the write at page 0 (`+0x3a0`) | the store still declines once at `gate=tail` (`regions_any && !regions_all`), the counter does not move, and the line carries `regions_at=` for the block's three regions | **RED** (at the print) |
| 4 | `the_door_on_resumes_the_delta_and_counts_it_once` | the same Δ, door armed on *after* the fixture | the store is resumed (`declined == 0`), the page is `PAGE_READWRITE`, `DOOR_RESUMED` moves by exactly 1, no terminal record, the block is not `foreign`/`left_alone` and is out of `protected` | **RED** |
| 5 | `the_door_refuses_a_page_that_is_not_ours` | `PrivateBlock::take()`: 64 KiB of private memory (no view, no allocation of the title's) made `PAGE_READONLY`, door armed on | the store declines once, one record, counter unmoved — the door's negative | GREEN (control) |
| 6 | `a_terminal_record_names_the_blocks_regions_one_to_three` | Δ with three regions, then Δ with four (`&[1, 3]`) | the line carries the print built from the fixture's own `VirtualQuery` walk: three regions whole, a fourth ending the list with `,more` | **RED** (at the print) |
| 7 | `the_door_does_not_resume_a_page_that_is_not_the_walks` | a `PrivateBlock` split: pages 0..8 registered with the census (the walk's, as far as it can tell) and writable, pages 8..16 read-only and no view's; the write at page 8; door on, its resumptions capped at one for the block | the door's predicate admits the block (`regions any`) and `open_every_view` answers "every view came back" while the page is read-only still: the store must decline once, the counter must not move, and the block must keep the `desynced` that says so | **RED** at `1292c8fc` |
| 8 | `the_off_lock_rescue_keeps_the_record_when_the_give_back_does_not_prove_the_page` | the window's state (guard, split into a read-only start region and a given-back tail, the entry removed, the bit still set), the give-back armed to skip the start region | the rescue must not resume a page its give-back did not prove: the store declines once, the record reads `offlock=refused`, and the block keeps `desynced` | **RED** at `1292c8fc` |
| 5b | `the_door_refuses_a_page_that_is_not_ours` (two assertions added) | as above | no `desynced` on the record and none on the shard: the ownership clause keeps the door from even attempting `open_every_view` on a block nothing of the walk's owns | GREEN (a mutation pin, see §11) |

### 3.1 Predicted RED, exactly

| # | first failing assertion | how it reads today |
|---|---|---|
| 1 | `assert!(recorded, "the give-back answered `back` … and the record … was cleared on that one answer …")` | `open_every_view` returns `true` and `g.desynced.remove(&each)` runs (`:9197`) — `recorded=false` |
| 2 | `assert!(record.is_none() \|\| record.is_some_and(\|t\| t.marks.desynced), "… reproduced run110's record — {line}")` | the message carries `gate=tail at=0x… off=0x3a0 loops=3 opened=0 refused=false writable=false bit=false in-flight=false regions=false/true … marks={… desynced=false …}` — run110's line, block and offset aside |
| 3 | `assert!(line.contains(&want), "the record must name each region … `regions_at=…`")` | the decline is `gate=tail` as today, and the line has `regions=false/true` and no `regions_at=` |
| 4 | `assert_eq!(declined, 0, "the door did not open the Δ …")` | `declined=1`: the door's call site does not exist yet (`left: 1, right: 0`) |
| 5 | — | GREEN before and after: the private block is not the walk's (`regions any` false), so the door's predicate refuses it |
| 6 | `assert!(line.contains(&want), "the record must name the block's regions …")` | as 3 |

Every fixture assertion (the premises: no bit, no entry, no record, read-only,
`regions=false/true`, no alias, no claim) comes **before** the record is read, so
a fixture defect fails at the premise and not at the capture.

## 4. The mutation table — what each test is sensitive to

| mutation | test that must fail | why |
|---|---|---|
| **proof removed**: the three sites clear on `make_writable`'s answer alone (today's code) | 1, 2 | the give-back answered "back" for a block one of whose regions it never looked at; the record goes and the next store is declined — run110 |
| **the proof asks the wrong walk**: `regions_writable` replaced by `make_writable`'s answer re-read | 1, 2 | same state, same two failures |
| **print removed** (`regions_at=` absent from `Terminal::line`) | 3, 6 | the record cannot say which region stayed read-only |
| **print unbounded** (no `,more` past three) | 6 | the fourth-region half of the test |
| **door predicates dropped — `regions any`** | 5 | **corrected by the verifier:** dropping it alone did *not* fail test 5 — `open_every_view` on the private block still answers false (`base_owner` none, `regions any` false), so the door fell through to the decline and every assertion held. What the clause actually prevents is the open *being attempted*: it records a `desynced` for a block nothing of the guards' owns. Test 5 now asserts the record and the shard carry no `desynced`, so the mutation does fail it |
| **door predicates dropped — the read-only-page test, or the no-bit/entry/covered/claim clauses** | **not pinned** | each needs a fixture that is *almost* the door's state (writable page, a bit, a claim) and a store that must be declined; the fixtures here do not make them. Stated, not hidden |
| **door counter not incremented** | 4 | `assert_eq!(door_resumed_in_test(), before + 1, …)` |
| **door resumes without `open_every_view`'s refusal** (the door opens on `make_writable` alone) | 1's second half | the fallback's give-back is what the second half needs; a door that opens without it leaves the store faulting |

## 5. The seams (test-only, and why each exists)

| seam | where it is read | what it stands for |
|---|---|---|
| `seams::arm_region_skipped(page)` / `region_skipped(at)` | `regions_of`, **give walk only**, one-shot (`#[cfg(test)]` statement) | the census losing a view's region between the guard and the give-back: the walk reads the region as not ours *at the give-back*, and the walk that asks whether the block came back (the proof) sees it as it is. Without this asymmetry the defect cannot be made: a region that is a protection split of one view is either RO on both sides (one region) or RW where we look |
| `seams::arm_delta_door(on)` / `delta_door_in_test()` | `delta_door()` | the door's two sides in one process: `toggled!` is a `OnceLock` and reads the environment once |
| `door_resumed_in_test()` | `DOOR_RESUMED` | test 4's count; production reads the same atomic to print it beside the record |

Both are in the module's established style (`give_back_fails`,
`arm_partial_give_back`, `arm_open_one_view`), `#[cfg(test)]` throughout with two
`#[cfg(test)]` statements in production bodies, and `seams::Armed` clears them
however a test ends.

## 6. Caveats, honestly

1. **The two halves of test 1 are two states of one block, and the fixture says
   so.** The give-back that lies needs the block split with the skipped region
   read-only; the fallback that resumes needs the block read-only by our hand at
   *every* region (that is `read_only_block`'s walk). The test puts the second
   state back with `set_read_only` over the block — the call's landing, which is
   the order run110's own record implies. Between them the record is what carries
   the block; nothing else of the guards' is put by hand except the record itself.
2. **The record `desynced` is inserted directly in `run110_shape`**, not made by
   a second thread's store (`open`'s `fault == Some(block) && IN_FLIGHT`, which
   `window_left_read_only` drives for real). The fixture is of the *give-back's
   answer*, not of the fault that wrote the record; the doc comment says so and
   the state it makes is the window's (RO, no bit, no entry, one record).
3. **run110's exact region ownership is not claimed.** The record says
   `regions=false/true` but not which region was whose; the fixture is the shape
   the triage names (multi-region, a region three pages in, read-only, owned).
   The new per-region print is exactly what a run will settle, which is why it is
   part 3 and why test 2 pins only the two fields the ticket names (`gate=tail`,
   `desynced=false`).
4. **`VICTORY_PROTECT_FALLBACK=0` makes test 1's second half vacuous.** It prints
   `VICTORY_PROTECT_FALLBACK=0: …` and returns after the first half's assertions
   — the established pattern. Test 4's door is armed per test, so no environment
   switch makes it silent.
5. **`Terminal` gained no field.** The print is a `line()` concern (`regions_at=`),
   so the contract literal in `a_terminal_record_names_its_gate_and_carries_its_state`
   is untouched and no other test's expected line changes.
6. **No compile evidence.** `cargo`/`rustc` are barred this lane. The additions
   are: one `#[cfg(test)]` statement in `regions_of`, one switch/counter pair
   (`delta_door`, `DOOR_RESUMED`, `door_resumed_in_test`), two seam pairs, a
   `PrivateBlock` fixture and six tests. A compile failure is the orchestrator's
   first signal, and it is mine to fix, not a property of the tests.
7. **The theory the tests encode is the triage's, not mine.** They are RED
   against a proof that does not exist; the GREEN and the control are what will
   say the proof is the right one.

## 7. The focused command

From `victory-7900xtx/`, the serial diag Windows-target environment T039–T042
used (`PATH` first: the tree pins `1.98.1`, and the system `cargo` has no
`x86_64-pc-windows-msvc` `core`):

    for t in a_give_back_that_gave_back_one_region_and_not_the_other_keeps_the_record \
             the_block_a_give_back_did_not_prove_is_not_declined_as_run110s_was \
             the_door_off_declines_the_delta_at_the_tail_and_names_the_blocks_regions \
             the_door_on_resumes_the_delta_and_counts_it_once \
             the_door_refuses_a_page_that_is_not_ours \
             a_terminal_record_names_the_blocks_regions_one_to_three ; do
      PATH="$HOME/.cargo/bin:$PATH" cargo test --profile diag -p victory-gpu --lib --locked \
        --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::tests::$t || echo "FAILED $t"
    done

one test:

    PATH="$HOME/.cargo/bin:$PATH" cargo test --profile diag -p victory-gpu --lib --locked \
      --target x86_64-pc-windows-msvc -- --test-threads=1 --exact \
      watch::tests::a_give_back_that_gave_back_one_region_and_not_the_other_keeps_the_record

## 8. Controls that must stay green, unchanged

None of these is edited, and none may change verdict when the proof and the door
land:

* `watch::tests::a_refused_give_back_in_the_handlers_open_is_recorded_and_the_store_retried`
* `watch::tests::a_give_back_refused_over_a_run_records_every_block_it_left_read_only`
* `watch::tests::a_give_back_that_came_back_for_part_of_a_run_opens_only_what_came_back`
* `watch::tests::a_terminal_record_names_its_gate_and_carries_its_state`
* `watch::tests::an_unbookmarked_read_only_view_decline_leaves_one_terminal_record`
* `watch::tests::an_all_view_open_skips_an_alias_with_no_committed_title_region`
* `watch::tests::a_write_to_a_read_only_page_that_is_no_view_is_still_declined`
* `watch::tests::a_taken_write_leaves_no_terminal_record`
* the whole serial gate at its established baseline, with **only** the five REDs
  named above.

## 9. The run that will confirm it

* `run111-t043-guard` — off-lock on, coalescing **off** (the crash was in the OFF
  phase), fault book at 96–118 s, and `VICTORY_GUARD_DELTA_DOOR=1` for the second
  half of it: the record must either not be taken (the door resumed the store,
  `DOOR_RESUMED` counting up) or name the region that stayed read-only and whose
  it is (`regions_at=`).
* `run112-t043-control` — off-lock and coalescing both off, door off: the
  control that isolates the trigger. If the crash does not come back with the
  proof in and the door out, the proof is the fix; if it comes back, the record
  now says which region, which is the next lane's first fact.

## 10. Production (the `watch:` commit)

**The give-back proves the page at three sites, default on, no switch.** Each
site now needs the walk's agreement in addition to the give-back's answer:

| site | before | now |
|---|---|---|
| `apply_runs`'s give-back of the blocks a call passed over (`:6096`) | `if make_writable(&[block])` | `if make_writable(&[block]) && regions_writable(block)` |
| `open_fault`'s per-block record after a refused group (`:7033`) | `if regions_writable(block)` | `if reached.contains(&block) && regions_writable(block)` — `reached` is the give-back's *per-block* answer, collected through `make_writable_with`'s `note` (the group's bool is never trusted for a block) |
| `open_every_view`'s per-view record (`:9451`) | `if make_writable_recorded(&[each])` | `if make_writable_recorded(&[each]) && regions_writable(each)`; a block that does not prove keeps `desynced` and makes the open answer `false` |
| the off-lock rescue (`:8456`) — added in `6a879e6f`, the window the triage names as run110's likely trigger | `if make_writable(&[block])` | `if make_writable(&[block]) && regions_writable(block)`; a give-back that did not prove the page records `desynced` and reads `offlock=refused` |

A block that does not prove stays `desynced`: recoverable, with evidence.

**The Δ door.** `VICTORY_GUARD_DELTA_DOOR=1` on, unset/`0` off — **off**. Read by
`delta_door()`; the predicate is `delta_without_record(at, block)`, and its
answer is not the last word: `open_every_view` must come back **and**
`writable(at)` must hold after it (a block whose region at the faulting page is
not the walk's is given back around, not at, that page). A block opened and not
proved is recorded (`desynced`) and the store declines; the door's resumptions
are capped per block in tests (`door_may_open`, `seams::arm_door_once`) so a
fixture that shows this fails instead of waiting. The predicate is:

* the page at `at` is `MEM_COMMIT`, `PAGE_READONLY` exactly (not `PAGE_NOACCESS`,
  not a `PAGE_GUARD`, not a write-copy, not code — `MEM_IMAGE`), and not
  `home_stays_writable` (the host heap's own);
* no bit (`PROTECTED`), no claim (`IN_FLIGHT`);
* `marks_of(block)` reads `known` and every mark false — `protected`, `clean`,
  `absent`, `held`, `covered`, `foreign`, `left_alone`, `aliased` (a `desynced`
  record is *not* refused: after T043's part 1 that record is exactly run110's
  state, and the door is what opens it);
* `elsewhere(block)` empty (one view of the page);
* the walk owns a region of the block: `regions_of(block, false).any`.

If all of that holds and `open_every_view(block)` comes back true, the store is
resumed and `DOOR_RESUMED` counts one; if the open refuses, the store declines
exactly as today, its views recorded. It sits at the tail's last arm, after
`came_back`, immediately before `terminal_decline` (`:8572`), so no gate or
decision above it moves.

**The record.** `Terminal` gains `regions_at: RegionsAt` (Copy: up to three
`RegionFact { base, size, protect, allocation }`, a `more` flag and an `unread`
flag), filled by `RegionsAt::of(block)` in `terminal_at`; `line()` prints
`regions_at=<words>` after `regions={}/{}`, and `door=<DOOR_RESUMED>` after it.
The counter is process-wide and monotone: a decline after a door that fired is
not the same run as one before it.

**The off-lock rescue is the fourth site, and it is in `6a879e6f`.** The
verifier read the earlier deferral correctly and the log's reason was wrong: the
rescue's condition needs the bit, and the bit is exactly what a successful
give-back clears — the window *is* where a give-back's answer decides whether a
block read-only by our hand keeps its record, which is the triage's likely
trigger. It has the same conjunct now, and test 8 pins it.

**One site of the same shape is still out**: the `desynced` fallback's one-view
give-back (`:8511-8516`), which clears on `make_writable`'s answer alone. No
fixture reaches it with a give-back that lies (it needs `read_only_block`, whose
walk sees the same regions `regions_writable` does), so it is unpinned like
`:6100`/`:7054` — the fix is the same conjunct, and it is the next lane's.

**Two test-side lines moved, and why (the assertions are unchanged):**

1. test 3 (`the_door_off_…_names_the_blocks_regions`) asked `regions_at_want`
   *after* the write; by then `DecliningProbe` had opened the page the decline
   was of, so the walk it built was of a different state than the record's. The
   query moved above the store, which is where test 6 already had it. Without
   this, test 3 could only pass against a record that re-read the live
   protection at print time — which is the one thing the record must not do.
2. the two hand-built `Terminal` literals gain `regions_at: RegionsAt::default()`
   (`unread`), as T042's literals gained its three fields.

Nothing else in the tests changed.

## 11. Mutations the orchestrator must run

| mutation | expected |
|---|---|
| **proof removed at `open_every_view` (`:9196`)** — `make_writable_recorded` alone | tests 1 and 2 fail (the record goes, the next store declines: run110) |
| **proof removed at `apply_runs` (`:6100`)** — `make_writable` alone | **not pinned** (no test drives a call whose passed-over block has a region the walk skips); the whole suite's verdict must be the same as the arm — stated, not hidden |
| **proof removed at `open_fault` (`:7054`)** — `regions_writable` alone, `reached` dropped | **not pinned** either, for the same reason; this is the site whose `reached` fact a future fixture should pin |
| **proof removed at the off-lock rescue (`:8456`)** — `make_writable` alone | test 8 fails: the store faults again (the page is still read-only), the second pass declines with `offlock=none` and no `desynced` |
| **the door's post-open `writable(at)` dropped** (resume on `open_every_view`'s answer) | test 7 fails — and would *loop* without its cap: the door resumes a page it did not open, the store faults again, the door resumes again. With the cap (`seams::arm_door_once`) it is one resume, and the counter assertion fails |
| **the door's record on a failed open dropped** (`desynced` insert after `writable(at)`) | test 7 fails at `record.marks.desynced` |
| **print removed** (`regions_at=` out of the line) | tests 3 and 6 fail |
| **print unbounded** (no `,more` past three) | test 6's second half fails |
| **door predicate dropped — `regions any`** | test 5 fails at `!record.marks.desynced`: the door attempts `open_every_view` on a block nothing of the walk's owns, and the open records a `desynced` on its way out (corrected — see §4) |
| **door predicate dropped — the page test** (any committed page) | not pinned by a fixture: a writable page cannot fault, so the clause is a guard against the door firing on a page another fault path left; the switch keeps it off in a run |
| **door predicate dropped — the bit/claim/clean/absent/held/covered/foreign/left-alone/aliased clauses** | not pinned one by one; test 5 pins the ownership clause only. Stated, not claimed |
| **door's open not refusing** (resume on the predicate alone, without `open_every_view`'s answer) | test 7 fails: with `writable(at)` still false after the (skipped) open, the page check is what refuses — and with both dropped the store would fault for ever |
| **counter not incremented** | test 4 fails at `before + 1` |
| **switch default flipped** (`=1` off by default) | the whole suite turning the door on would change `a_write_to_a_read_only_page_that_is_no_view_is_still_declined`'s fixture only if that page were the walk's; it is not. The door's own side is test 4 — flipping the default must not change any test's verdict, and if it does, a fixture is firing on state it does not own |

## 12. Expected results

* the eight exact filters: **8 passed, 0 failed** — the six of the tests-first
  round (five RED then), plus `the_door_does_not_resume_a_page_that_is_not_the_walks`
  and `the_off_lock_rescue_keeps_the_record_when_the_give_back_does_not_prove_the_page`
  (both RED at `cf73fad2`, the tests-only commit), and
  `the_door_refuses_a_page_that_is_not_ours` green throughout;
* the whole serial gate: the count unchanged from the RED run of `1292c8fc` plus
  the two tests `cf73fad2` adds (`160` `#[test]` in `watch.rs`, `800` in the
  crate's lib by `grep -c '#[test]'`), failures `0`;
* controls listed in §4 of the first round stay green.

## 13. Commits and files

| commit | what |
|---|---|
| `ce3c5f51` | the six tests, `PrivateBlock`, the `regions_at_want` helper, the two seam pairs, `delta_door`/`DOOR_RESUMED`/`door_resumed_in_test` (inert: nothing calls the switch yet), one `#[cfg(test)]` statement in `regions_of` — appended at the file's end, which is `mod whole_span_verifier_tests`, so the gate failed `E0425: cannot find type Views` before any test ran |
| `6fe16542` | the section moved whole into `watch::tests` (`:16395-16813`): the harness (`Views`, `one_view_one_shard`, `guarded`, `DecliningProbe`, `forget_terminal`, `PrivateBlock`) is that module's, and nothing is duplicated. The rule, for the next round: a test section is appended **before `mod tests`'s closing brace**, not at the end of the file — the file's last module is not `mod tests` |
| `1292c8fc` | the production: the first three proven give-backs, the door and its counter, `RegionsAt` in the record, and the two test-side lines §10 names |
| `cf73fad2` | the verifier's notes as tests: test 7 (the door's page after the open), test 8 (the off-lock rescue's proof), test 5's two `desynced` assertions, and the door's per-block resume cap (`seams::arm_door_once` / `door_may_resume`) |
| `6a879e6f` | the production those pin: `writable(at)` after the open (and the record a failed open leaves), the off-lock rescue's `regions_writable`, `door_may_open`, and `GiveBack::Refused`'s word |
| `c99ad41b` | this log's first round |

`victory-7900xtx/crates/victory-gpu/src/watch.rs`,
`docs/knowledge-base/logs/2026-12-04-t043-guard-giveback.md`.
