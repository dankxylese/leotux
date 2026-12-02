# T039: the epoch premise lapse, and the provenance that names it

Lane state: **runtime-awaiting** (design → seams → tests → implementation →
fixtures → focused GREEN 10/10 → full prefixed serial 564/3/42 → two independent
memory-model reviews PASS). Not merged. The next rate-1 run is correctness-only,
never a timing baseline (§13).

Branch `leotux-t039-epoch-clear-provenance`, worktree
`worktrees/t039-epoch-clear-provenance`, base `2aca0f88` (T034+T035+T010+T037, no
T038). Runtime tree `victory-7900xtx`. Inputs read in full:
`leonida-reviews/t039-run96-epoch-dig.md` and `t039-run96-epoch-verify.md`, the
second superseding the first on site enumeration, fixture shape and lock safety;
trace `run-dirs/leotux-t034/run96-t034-t037-guard-trace.log` (ERROR `15655`, last
epoch line `15836`).

## 1. What the event is

Run96's one whole-span disagreement is `epoch_compare`'s `clean && !walk` branch
and nothing else. At the copy's take the answer is clean: the journal's
summaries are all `<= since` **and** every block of the 64-block span is
`PUBLISHED` (`untouched_in`, `watch.rs:2977-2990`). Between that read and the
walk, one block of the span stopped being published — `published()` is
`light() && PUBLISHED.all(first,last) && !BESIDE.any(first,last)`
(`watch.rs:2798-2804`), one `Acquire` word for the span, so this was a real bit
transition and not a torn read. The walk refused at its first leg
(`watch.rs:1965-1967`); the other three legs are excluded (`verify` §1.2).

The journal never moved: `written` is insert-only (`watch.rs:123`), and
`clean == true` at the take already bounds `written[page] <= since` for every
page of the span, because `summarise` raises the region, piece and block
entries at the same asking as the note. So `page=0x0 written_at=0`
(`first_write_after` = `None`, unrepresentable as a note: askings start at 1)
is a statement about the *premise*, not a note.

**The cause is unattributed, not benign.** There are 20 production
`PUBLISHED.clear` sites (`verify` §2), not the dig's three, and the guard
records that would separate them (`protected`/`clean`/`opened`/`desynced`) are
non-atomic members of `Guards`, readable only under a shard's lock. One of the
candidates is the T035 hazard itself in miniature (a fault-open clears the bit
before the give-back and the note only comes at the next asking), so the honest
label is *caught before stale bytes; cause unattributed*.

The gate stays as it is: zero disagreements, `Shadow::epoch_clean_at`'s
fail-closed return (`shadow.rs:5252-5256`) unchanged, the event still counted in
`EPOCH[4]/[6]`. What is wrong is only the *declaration* — "an answer omitted a
write the journal had" (`watch.rs:2950-2957`, `3074`) does not describe it.

## 2. What the final production behaviour must be (not implemented here)

1. **Capture the words at the existing reads, not a third read.** `published()`
   gets one implementation with an optional capture, preserving its exact order
   and short-circuit (`PUBLISHED` word first, then `BESIDE`). The capture goes
   to a thread-local (the same thread runs `nothing_new_in` → `epoch_compare`),
   so the decision's loads are the report's evidence. `light()` is captured as
   itself rather than pretended. Recommended shape: `Bits::all`/`Bits::any`
   grow siblings that also return the word they failed on
   (`all_word`/`any_word`, `all`/`any` delegating) — same loads, same order,
   same answer; no extra load.
   *A later read must not be used.* By the time `epoch_compare` runs the span
   can be republished by the next asking (`publish`, `watch.rs:2620-2634`), and
   a scan there would sometimes print "nothing was wrong" for a block that
   refused the walk.
2. **A lock-free last-clear marker, written by every clear.** One relaxed store
   per clear at all 20 sites, through one helper `unpublish(block, why)`, into
   `CLEARED[block % CLEARED_SLOTS]` holding `(block, why)` in one word. A slot
   that holds another block's mark is reported `clear=unknown`, never with that
   block's reason (`PUT`'s modulo aliasing is fine for a count, not for an
   attribution). No lock: a clear is legal under held notes; that is why this
   is the substitute for reading `Guards` state at `epoch_compare`, which would
   take a shard lock under the copy's notes mutex — a new edge in the lock
   graph, held across a `VirtualProtect`, for a line of log text.
3. **The existing rare line carries the provenance, additively.** Inside the
   existing gate (`all <= 64 || all.is_power_of_two()`, `watch.rs:3064`), reusing
   the `first_write_after` already computed (no second journal acquisition):
   `class=premise|note`, `block=`, the captured `published_at_walk`/
   `beside_at_walk` words, `unpublished=N`/`beside=M` of the span, and
   `clear=<site>|unknown|none`. The declared meaning of the counter widens to
   "an answer was withheld because the span stopped being provably clean
   between the two reads — a note, or a lapse of the premise (a bit)".
   Untouched: `EPOCH[4]/[6]`, no third decision read, no second counter that
   lets the gate pass with a premise lapse present, no T006 collector change,
   no refresh-decision change, no moving events out of `EPOCH[4]/[6]`.

## 3. What this lane puts in the tree, and why none of it changes behaviour

Three preparatory commits, then the tests. **No marker is stored, no word is
captured, no report is built, no log field is added** at this handoff.

**C1 (this commit) — the design and the site table.**

**C2 — `watch: name every PUBLISHED clear's reason (T039)`.** A `Why` enum and
`unpublish(block, why)`, and the 20 production `PUBLISHED.clear(x)` sites
replaced by `unpublish(x, Why::…)`. `unpublish`'s body is
`PUBLISHED.clear(block)` — the same `SeqCst` `fetch_and` on the same piece,
in the same position in each site's own order, takes no lock, and reads
nothing. The reason is carried and **discarded**: the parameter is `_why`.
This is a rename, not a behaviour: it exists so that "every clear site
records a marker" is a property one grep can check (`PUBLISHED.clear(` must
appear only inside `unpublish` and the tests), and so the implementation's
diff is the one store inside `unpublish` rather than twenty edits.
Why each site gets a distinct reason: 5459 re-clears a block 5436 just
cleared, so a shared reason would let a refused give-back read as an ordinary
one; 2598 and 2629 are `put_beside`'s set-then-clear and `publish`'s
conservative clear, which are different events; the four remap family sites
and the three handler fallbacks are live in this run's configuration
(`VICTORY_PROTECT_OFFLOCK=1`) and must not be lumped together.

**C3 — `watch: T039 test seams and provenance contract, inert`.** Test-only
seams and the read-side contract the tests compile against:

- `arm_window_clear(block, why)` / `arm_window_beside(block)` /
  `window_clear_in_test()` — the clear that lands in the verifier's window,
  made by the production helper `unpublish` (a clear takes no lock, so it is
  legal on the `held: Some` path; unlike `arm_window_note` it is **not**
  guarded by `held.is_none()`, which exists only because a note takes the
  journal's write lock).
- `arm_window_republish(block)` / `window_republish_in_test()` — the next
  asking's `publish` of the block, made between the walk and the comparison.
  This is the seam that makes "the report must not re-read the bits" a test
  rather than a comment.
- `Shadow::epoch_clean_at_held_in_test(from,to,since,took)` — the private
  `epoch_clean_at` with `held: Some(&self.copied)`, the path
  `Shadow::nothing_new` reaches (`shadow.rs:5099`). Without it a seam that
  copied the note's `held.is_none()` guard would never be exercised.
- The read-side contract: `Why`, `CLEARED_SLOTS`, `last_clear(block)` (returns
  `LastClear::None` — nothing stores a mark yet), `Class`, `Word`,
  `LastClear`, `EpochReport`, and `epoch_report_in_test()` reading a
  thread-local `epoch_compare` does not write yet (so it returns `None`).
  The items a production build has no use for carry
  `cfg_attr(not(test), allow(dead_code))`; the attribute goes when the
  capture lands.

**C4 — the tests and the commands.** Nothing else.

At this handoff the tree has: no marker store, no `published()` capture, no
report, no new log field, no counter change, no new lock, no third decision
read, `epoch_clean_at`'s fail-closed return byte-identical, `EPOCH[4]/[6]`
untouched, T006's collector untouched.

## 4. The tests

All in `watch::whole_span_verifier_tests`, serial (process-global `EPOCH`,
`PUBLISHED`, `BESIDE`, the shared 4 MiB fixture address), counters as deltas.
The copy is a real `Shadow::unbacked`, the answer is the real
`Shadow::epoch_clean_at` (`_in_test`, and `_held_in_test`), the reads are the
real `untouched_since` / `nothing_new` / `epoch_compare`, and every window is
made by production code (`unpublish`, `PUBLISHED.set`, `Journal::note`) — no
dropped answer and no mocked outcome.

| # | test | what it pins |
|---|---|---|
| T1 | `a_clear_in_the_window_is_reported_as_a_premise_lapse_at_its_block` | run96 through the real method on the 1-block fixture: `!answer`, `EPOCH[2]/[4]/[6] +1`, `EPOCH[0]/[1]` unchanged, `first_write_after == None`, and the report saying `class=premise`, `block`, `unpublished=[block]`, `clear=By(Why::FaultOpen)` |
| T2 | `a_clear_at_the_thirty_seventh_of_sixty_four_blocks_is_named_as_that_block` | the real span shape: 64 blocks at a word boundary, all published, **no note** beyond the one that grew the summaries, clear at block 37 in the window. `unpublished == [first+37]` exactly, `block == Some(first+37)`, the captured `PUBLISHED` word has bit 37 clear, `beside` was never read (short-circuit). A report that checks the span's first word, its first block, or all-but-one without naming the block fails |
| T3 | `a_landing_beside_in_the_window_is_reported_as_beside_and_not_as_an_unpublished_block` | the `BESIDE` leg: `unpublished == []`, `published == None`, `beside_blocks == [first+37]`, the captured `BESIDE` word carries bit 37, `block == Some(first+37)`. Distinguished from T2 by the leg, not by the signature — the dig's "the same signature is the finding" is what must stop being true |
| T4 | `a_republish_before_the_report_does_not_falsify_the_words_the_walk_read` | the clear in the window, then `PUBLISHED.set` between the walk and the comparison, asserted to have taken (`published(span, span+64*BLOCK)` true before the report is read). The report still says `unpublished=[37]` and `block=37`: it reports the words its decision read, not a later instant's. A report built from a second read fails here and nowhere else |
| T5 | `the_last_clear_marker_names_its_site_or_unknown_but_never_another_blocks` | table-driven over `Why::ALL`: `unpublish(block, why)` → `last_clear(block) == By(why)`, with the site names pairwise distinct; an unmarked block reads `None`; and two blocks that share a slot (`block`, `block + CLEARED_SLOTS`) with the second cleared over the first must read `Unknown` at the first, never the second's reason |
| T6 | the two existing controls, **unchanged** | `a_span_whose_block_is_cleared_before_the_read_is_not_a_disagreement` (clear before the read: both reads agree, `EPOCH[4]/[6]` delta 0) and `a_whole_span_answer_is_shipped_when_both_opinions_agree` (no write in the window: shipped, `EPOCH[0]/[1]` move). They prove the new seam fires only when armed, and that the new reporting path does not turn an agreeing pair into a disagreement |
| T7 | `a_clear_in_the_window_reaches_the_path_that_holds_the_copys_notes` | the `held: Some` path: the clear still lands, the answer is still withheld, and the report names the block and `clear=By(Why::ApplyRuns)`. An implementation that copies `if held.is_none()` around the clear leaves the span published, the walk agrees, and the answer is shipped — this is the only test that can see that |
| T8 | `a_note_in_the_window_is_reported_as_a_note_and_not_a_premise_lapse` | the other class: the existing note seam in the same window, `first_write_after` is `Some`, `class=Note`. Without it a report could label every refusal `premise` and every test above would still pass |

Rejected, deliberately: the one-block free-function fixture (it never calls
`Shadow::epoch_clean_at` and passes with the production ordering broken);
`unguard_blocks` on the fake title address (host-dependent
`VirtualProtect`/`desynced` state on a shared fixture); any `Guards` shard or
journal-*write* lock inside `epoch_compare`; `since = 0` (short-circuits before
any comparison); and `unguard_blocks`'s refusal branch as a fixture.

One correction the tests forced on the design, worth recording: an *ordinary*
landing beside clears `PUBLISHED` as well as setting `BESIDE` (`put_beside`'s
second loop), so it refuses on the `PUBLISHED` leg and is indistinguishable from
any other clear by bits — only the marker separates it (T2's shape with
`clear=beside`). The leg that reads the `BESIDE` word is reached only in the
window between those two loops, or when `publish` sets the bit into a `BESIDE`
that is already there. T3 arms exactly that transient state (bit set, `BESIDE`
set) because it is the only one in which `published()`'s short-circuit gets to
the `BESIDE` word; and its report's `clear` is deliberately not asserted, since
a block whose bit is still set was not cleared by this event.

## 5. The commands, and what RED looks like

From `victory-7900xtx/`, normal diag Windows-target serial environment:

    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_clear_in_the_window_is_reported_as_a_premise_lapse_at_its_block
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_clear_at_the_thirty_seventh_of_sixty_four_blocks_is_named_as_that_block
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_landing_beside_in_the_window_is_reported_as_beside_and_not_as_an_unpublished_block
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_republish_before_the_report_does_not_falsify_the_words_the_walk_read
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::the_last_clear_marker_names_its_site_or_unknown_but_never_another_blocks
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_clear_in_the_window_reaches_the_path_that_holds_the_copys_notes
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_note_in_the_window_is_reported_as_a_note_and_not_a_premise_lapse

Controls (must stay green at this same commit):

    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_span_whose_block_is_cleared_before_the_read_is_not_a_disagreement
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_whole_span_answer_is_shipped_when_both_opinions_agree
    cargo test --profile diag -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc -- --test-threads=1 --exact watch::whole_span_verifier_tests::a_whole_span_answer_is_not_shipped_after_its_second_opinion_disagrees

Predicted RED at this commit, for each of T1–T4, T7, T8: the mechanism
assertions pass (`!answer`, the counters, `first_write_after`) and the test
fails at the report assertion, because `epoch_report_in_test()` returns `None`:

    the verifier made no provenance report for the refusal: epoch_compare neither
    captures the words its decision read nor classifies the lapse (T039)

T5 passes its first assertion (`last_clear` of an unmarked block is
`LastClear::None`, which the inert `last_clear` also answers) and fails at the
first table entry, because no mark is stored:

    the marker names the site that cleared the block: Beside

Both are assertion failures of the feature that is missing — not compile
failures and not setup errors. The test binary installs no tracing subscriber,
so no formatted `epoch_compare` line appears in the RED log; the report is the
evidence, not a log string.

The mechanism half of every one of these tests is expected to pass at this
commit, including T2's `unpublished == [64 + 37]`-shaped refusal and T4's
`published(span, span + 64 * BLOCK)` after the republish: what is red is only
the provenance. If any of `!answer`, the `EPOCH` deltas or `first_write_after`
fails instead, the seam or the fixture is wrong and that is not this ticket's
RED.

## 6. The first RED attempt did not compile (measured)

The orchestrator ran the seven RED cases and the three controls at `8322dfb9`
(logs under `run-dirs/review-gates/t039/`): **all ten exit 101 at compile time
and no test ran**. `watch.rs:14118` and `14136` — T1's `arm_window_clear` and its
`clear=` assertion — named `Why::FaultOpen`, and the enum's variant is
`Why::FaultOpened` (rustc's own suggestion). A tests-only naming mismatch, so
**a setup failure, not RED evidence**: none of the mechanism assertions above
were exercised.

Fixed in `56e774de`, which changes those two test references and nothing else.
The variant is *not* renamed: `FaultOpened` is the site (`open_fault`'s open of
the block for the title's store), and the twenty site names are what the marker
table — and T5 — are built on. No production line and no assertion changed.

What guards against a repeat: a check of every `Why::`, `Class::` and
`LastClear::` token in `watch.rs` against the three enum bodies, and of every
`report.<field>` against `EpochReport`, reports zero unknown names; `rustfmt
--check` parses both files with no error. Neither is a type check — this lane
cannot run one — but both are stronger than reading, and the class of mistake
that got through was exactly a mistyped path.

## 7. Not in this lane

No game launch, no Windows-target test run, no cargo invocation here. No
production provenance: no marker store, no capture, no report, no new field on
the line, no counter split, no third read, no lock. No edit to
`Shadow::epoch_clean_at`'s fail-closed return, to `EPOCH[4]/[6]`, to T006's
collector, or to any refresh decision. The next phase is the one store in
`unpublish`, the capture in `published()`, the report in `epoch_compare`, and
the added fields on the existing line — measured against these tests.

## 8. Commits

| commit | what | behaviour |
|---|---|---|
| `d343a62b` | the design and the site table | none (docs) |
| `b52330cd` | `Why`, `unpublish`, the 20 sites | none: same clear, reason discarded |
| `7e3369ed` | test seams and the inert contract | none: `#[cfg(test)]`, or returns nothing |
| `a98fad40` | T1–T8 (282 added lines, tests only) | none |
| `534a909e` | this section, state `tests-ready` | none (docs) |
| `8881ad27` | the ordering import dropped where no counter is read | none (tests) |
| `e55b6637` | T3 arms the `BESIDE` leg, not an ordinary landing | none (tests) |
| `57b9b5d8` | T3's doc names the state it arms | none (tests) |
| `cb405f32`, `8322dfb9` | lane-record wording only | none (docs) |
| `56e774de` | `Why::FaultOpened`, the variant that exists | none (tests) |
| `cd196ea7` | §6, the measured compile blocker | none (docs) |
| `b5eb4482` | **the implementation**: marker, capture, report, line, declaration | production provenance, no decision changed |
| `0adade46` | §10–§11, state `production-ready` | none (docs) |
| `f16fc711` | T5 forgets its slot before the `None` read | none: `cfg(test)`, one zeroing store |
| `2809fe9b` | §11's audit of T5, §13, the state line | none (docs) |
| `5eb2c898` | T2's word assertion, corrected | none: tests only |
| `86da4dde` | §14, the focused-GREEN evidence — **the reviewed HEAD** | none (docs) |
| `7c0b89c8` | review 2 §12.3: the `class=premise` gloss in three strings and the `EPOCH` doc; `block`'s word scope | none: comments and two literals |
| this commit | §15, the close record | none (docs) |

Measure the branch head; only this log follows `7c0b89c8`.

Files touched, and nothing else: `victory-7900xtx/crates/victory-gpu/src/watch.rs`,
`victory-7900xtx/crates/victory-gpu/src/shadow.rs`, this log. `git diff --check`
clean. `rustfmt --check` at base `2aca0f88` already reported **697** hunks
(433 in `watch.rs`, 264 in `shadow.rs`) — the tree is not rustfmt-clean — and at
this commit **716**: the lane adds 19 of the same kind (long `assert!` lines, as
its neighbours have), and no line of the file was reformatted. None of the
rustfmt output is a parse error, which is the syntax check this lane can make
without cargo.

State: **production-ready**. Orchestrator runs focused GREEN and the full serial
gate next; this lane does not call it GREEN.

## 10. Production (`b5eb4482`)

One commit, `victory-7900xtx/crates/victory-gpu/src/watch.rs` only (224 added,
39 removed). `shadow.rs` is unchanged since the seams; no test line changed.

**The marker.** `unpublish(block, why)` — which every one of the twenty clear
sites already called — now also stores `(block << 8) | why` in one relaxed word
at `CLEARED[block % CLEARED_SLOTS]`, beside the `PUBLISHED.clear` it already
made. `last_clear` reads it back: `None` for a zero slot, `Unknown` when the
block in the word is not the block asked about (or the low byte names no site),
`By(why)` otherwise. One store, no lock, no ordering derived from it and none
needed — the block is in the word, so a stale or overwritten mark can only read
as another block's or as none. `Why::from_u8` searches `Why::ALL` rather than
repeating the discriminants, so a site added to the table is a site the marker
can read.

**The capture.** `published()` keeps what it read: `light()`, then
`PUBLISHED.all_word`, then — only if that answered yes — `BESIDE.any_word`. Same
loads, same order, same short-circuits, same answer. `Bits::all`/`any` now
delegate to the `*_word` siblings, which return the word they refused on, so
there is one load path per predicate and the orderings (`Acquire` for `all`,
`SeqCst` for `any`) are unchanged. The words go to a thread-local
(`READ_WORDS`), which the report takes once.

**The report and the line.** `epoch_report` builds an `EpochReport` from those
words and the `first_write_after` already computed — one journal acquisition,
the one the line always made. `class` is `Note` when that read found a note and
`Premise` when it did not; the failing blocks are decoded from the refused
word; `block` is the single failing block across both legs; `clear` is the
marker at it. The existing line gains `class`, `block`, `blocks`, `unpublished`,
`beside`, `published_at_walk`, `beside_at_walk`, `clear`, and its text now names
both classes instead of claiming the walk "found a write":

    id=1720 span=0xc19802000..0xc19bf6ae0 since=912263 page=0x0 written_at=0
    class=premise block=0xc1980a000 blocks=64 unpublished=1 beside=0
    published_at_walk=0xfffffdffffffffff@0x3066 beside_at_walk=not-read clear=fault_opened

`published_at_walk`/`beside_at_walk` are the captured words (hex, then the word
index); `beside_at_walk=not-read` is the short-circuit said out loud rather than
guessed. The declared meaning is widened where it lives: the `EPOCH` doc and the
epoch line now say *an answer withheld — the journal had a note, or a block
stopped being published*, instead of *an answer omitted a write the journal
had*.

**Unchanged, deliberately.** `EPOCH[4]`/`[6]` (still the same two increments, no
second counter, no reclassification); `Shadow::epoch_clean_at`'s fail-closed
return; `shadow.rs` in every line; T006's collector; every refresh decision; the
two-read window itself (no third decision read). No `Guards` shard lock and no
journal *write* lock is taken anywhere new — the report takes the journal read
it already took and nothing else.

**Compile evidence.** From `victory-7900xtx/`, no unit active, `nice -n 19
CARGO_BUILD_JOBS=2`:

    cargo check -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc --profile diag --features diagnostics
    cargo check -p victory-gpu --lib --locked --target x86_64-pc-windows-msvc --profile diag
    cargo check -p victory-gpu --lib --tests --locked --target x86_64-pc-windows-msvc --profile diag --features diagnostics

All three `Finished` with no error. The third is a `check` of the library's test
target — metadata only: nothing is linked and no test ran (the `.exe` in
`target/…/deps/` is 18:32:55, the gate's own RED binary; my three runs are
18:37–18:41 and wrote only `.rmeta`/`.d`). It is what type-checks the
`#[cfg(test)]` line `epoch_compare` gained and the tests against the real
`last_clear`/`EpochReport`. What is printed is the tree's own warnings
(`descriptor.rs:2310`'s `slot`, `draw.rs`'s unused methods, `victory-shader`'s
`mut`, and the diagnostics-off `totals`/`alone_line`) — none from this lane.

## 11. Caveats the next stage should know

1. **T5's `None` case can go stale in a full serial run.** T5 asserts
   `last_clear(1 << 22) == LastClear::None` before it marks anything. At RED
   `last_clear` answered `None` unconditionally; now the marker is real, and
   every earlier test that unguards real memory writes marks. Block indices are
   `address / 64 KiB` and slots are `block % 8192`, so a block index ≡ 0 (mod
   8192) anywhere earlier in the process lands in the same slot as the fixture
   (slot 0) and the assertion reads `Unknown` instead of `None`. Each marked
   block has a 1/8192 chance; the exact count in the suite is unknown, so the
   order is a few per cent per full serial run. A focused run (`--exact`, one
   test, fresh process) is deterministic and unaffected. **Fixed in
   `f16fc711`** (fixture only): `#[cfg(test)] fn forget_clear(block)` stores
   zero in that one slot and T5 calls it before the read. The assertion is
   unchanged; only the state it reads is now one the test made. The rest of T5
   was audited and needs nothing: the `By(why)` reads in the table, the
   `Unknown` read after the deliberate collision and the `By(EveryView)` read of
   the second block all follow a write this test made to the same slot.
2. **The named clear is the last recorded, not necessarily the window's.** One
   slot per block: a later clear of the *same* block (after the walk, before the
   line) overwrites it. The window is two journal reads wide, and the line says
   `clear=` rather than asserting causation — which is why `class`/`blocks`/
   `unpublished` are reported beside it.
3. **Cost of the capture.** `published()` writes a ~72-byte thread-local on
   every call (~9,681 a frame at verify rate 1, the run96 setting): an estimate
   of ~0.7 MB of stores a frame, not a measurement. `Bits::any`/`all` keep their
   loads and orderings; the delegating caller's extra `Word` local is dead on
   that path. **This is why the next rate-1 run is correctness-only, never a
   timing baseline — §13.**
4. **The loud gate widens in tests only** (`cfg!(test)`), so a test's report does
   not depend on how many the suite has counted; production still prints the
   first 64 and then powers of two.
5. The marker is **ungated by `diagnostics`**: one store a clear (a few hundred
   a frame), so a non-diagnostics run also carries the provenance rather than
   losing it exactly when it is needed.

## 12. The tests, by exact name

    watch::whole_span_verifier_tests::a_clear_in_the_window_is_reported_as_a_premise_lapse_at_its_block
    watch::whole_span_verifier_tests::a_clear_at_the_thirty_seventh_of_sixty_four_blocks_is_named_as_that_block
    watch::whole_span_verifier_tests::a_landing_beside_in_the_window_is_reported_as_beside_and_not_as_an_unpublished_block
    watch::whole_span_verifier_tests::a_republish_before_the_report_does_not_falsify_the_words_the_walk_read
    watch::whole_span_verifier_tests::the_last_clear_marker_names_its_site_or_unknown_but_never_another_blocks
    watch::whole_span_verifier_tests::a_clear_in_the_window_reaches_the_path_that_holds_the_copys_notes
    watch::whole_span_verifier_tests::a_note_in_the_window_is_reported_as_a_note_and_not_a_premise_lapse

Controls, unchanged and expected green at the same commit:

    watch::whole_span_verifier_tests::a_span_whose_block_is_cleared_before_the_read_is_not_a_disagreement
    watch::whole_span_verifier_tests::a_whole_span_answer_is_shipped_when_both_opinions_agree
    watch::whole_span_verifier_tests::a_whole_span_answer_is_not_shipped_after_its_second_opinion_disagrees

## 13. The next rate-1 run is correctness-only — never a timing baseline

The provenance costs the refresh path, by design and by estimate:

- `published()` writes a ~72-byte thread-local on every call — ~9,681 a frame at
  verify rate 1, the run96 setting — which is roughly 0.7 MB of stores a frame;
- `unpublish()` adds one relaxed store a clear (a few hundred a frame,
  ungated by `diagnostics`);
- `epoch_compare` builds the report and its field strings on the rare branch,
  only when the loud gate is open.

None of it is a lock, a barrier or a shared cache line, and none of it changes a
decision — but none of it is free either. So the next `VICTORY_EPOCH_VERIFY_RATE=1`
run exists to read `class=`/`block=`/`clear=` on a premise lapse, which is a
**correctness** observation, and its frame times, per-range milliseconds and
ask counts are **not** a baseline for anything: not against run94 or run96, not
against the next run of the same tree. A timing comparison needs a tree without
T039's capture, or a run with `VICTORY_EPOCH_VERIFY` off, and must say which it
is. Anything else reads this cost as a regression or as noise, and it is neither
— it is the instrument.

State at that point: production-ready + fixture fix; focused GREEN 9/10 at
`2809fe9b`, the tenth a test assertion, corrected in `5eb2c898` (§14).

## 14. The T2 word assertion, corrected (measured)

Focused GREEN at `2809fe9b`: **9 of 10 pass**; the only failure is T2 at
`watch.rs:14386`, and it is the assertion, not the code:

    left:  18446743936270598143 = 0xffffffdfffffffff
    right: 18446744073709551615 = 0xffffffffffffffff

`0xffffffdfffffffff` is `u64::MAX` with exactly bit 37 clear — precisely the word
the production capture is supposed to produce, and the same word the assertion's
own first line pins (`word & (1 << 37) == 0`). The second line was
`word & !(1 << 37) == u64::MAX`, which is arithmetically impossible once bit 37
is clear: masking bit 37 out of a word that already has it clear leaves that
word, which is not `u64::MAX`. The assertion contradicted the line above it. It
never failed at RED because the test panicked earlier, at `epoch_report()` (there
was no report yet), so the arithmetic was never reached.

Corrected in `5eb2c898` to `word == u64::MAX ^ (1 << 37)` — "exactly one bit
clear" stated as equality, which is what the message meant. Production is
untouched, and no other assertion in any test changed. The capture half of the
report is now *evidenced* rather than assumed: the run produced the exact word
run96's span shape should.

State at that point: focused GREEN 9/10 at `2809fe9b`, the tenth a test
assertion, corrected in `5eb2c898`. The gates were then re-run on the corrected
tree and passed — §15. §13 stands: the next rate-1 run is correctness-only,
never a timing baseline.

## 15. Close: the measured gates, the reviews, and runtime-awaiting

State: **runtime-awaiting**. Reviewed HEAD `86da4dde`; the only change after it
is `7c0b89c8`, review 2 §12.3's wording correction (doc comments and two string
literals — see below). **Not merged.**

| gate | result | evidence |
|---|---|---|
| RED, tests-only tree `cd196ea7` | **valid**: seven cases exit 101 for the intended reason, three controls `0` with `1 passed` each | `run-dirs/review-gates/t039/red-*.log`, `red-summary.json` (18:32) |
| focused GREEN, `86da4dde` | **10/10**, each `--exact` in its own process, `1 passed; 0 failed` | `green-*.log`, `green-summary.json` (18:50) |
| full prefixed serial, `86da4dde` | **564 passed, 3 failed, 42 ignored** | `full-86da4dde-serial-prefixed.log` (18:51) |
| conditions | HEAD, production SHA, worktree, both command shapes, drivers, environment, result | `run-dirs/review-gates/t039/conditions-86da4dde.txt` (19:02) |
| review 1 | **PASS** | `leonida-reviews/t039-review1.md` |
| review 2 (final) | **PASS** | `leonida-reviews/t039-review2.md` |

RED, in the reviewers' words: six of the seven panic at `watch.rs:14086` inside
the `epoch_report()` helper, i.e. *after* their mechanism assertions (`!answer`,
the `EPOCH[2]/[4]/[6]` deltas, T1's `first_write_after == None`) had passed, and
T5 at its first table entry (`left: None`, `right: By(Beside)`). No compile
error in any log. Its timestamps (18:32) precede `b5eb4482` (18:40:11), and
nothing between the test commits and it changes code.

The full serial's three failures are exactly the established runner-exposure
baseline — `descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`,
`descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`,
`titlewrite::tests::sites_are_not_written_into_the_source_tree` — in files this
lane does not touch. The declared baseline sentence is
`run-dirs/review-gates/t037/integ-3f03d780-conditions.txt:15-17`: "Expected full
prefixed: 557 passed, 3 failed, 42 ignored; failures must be exactly the three
established runner-exposure baseline names", and
`integ-3f03d780-full-prefixed.log:764` shows that line. `2aca0f88` is `3f03d780`
plus one docs commit, so the code and test set are the same; **564 = 557 + 7**,
and the seven are exactly T1–T5, T7, T8 (609 total against the base's 602).

Review 1's substance survived review 2's independent re-derivation. Two review 1
items do not: its residual 5 (`epoch_clean_at_held_in_test` is not `#[cfg(test)]`)
is void — the method sits inside `#[cfg(test)] impl Shadow` and no production
build carries it — and its baseline citation named
`t037/green-a38f1608-conditions.txt` where the sentence and the 557 figure are in
`t037/integ-3f03d780-conditions.txt`. Review 2 §8 records both; nothing else in
review 1 was contradicted.

### Carried forward to the T034 run

1. **The beside leg is read from the fields, not from `class`.** `class=premise`
   means "no note anywhere", which is true on both legs. A beside-leg refusal
   prints `published_at_walk=none`, `unpublished=0`, `beside>=1`; a
   `PUBLISHED`-leg refusal prints a failing `published_at_walk` and
   `beside_at_walk=not-read`. Read the leg from those.
2. **On that leg `clear=` names an older clear of the same block.** The bit is
   still set, so the named clear predates the block's last publish; it is the
   last clear *recorded* for that block, and it is not that refusal's cause. On
   the `PUBLISHED` leg the named clear is the in-window one in all but two
   bounded cases (the failing store not yet visible to this core; a distant
   block aliasing the slot, which reads `unknown`). A later clear of the same
   block, before the line is written, also overwrites the slot.
3. **`class` and `clear` are formatting evidence only.** No decision, no counter
   and no run criterion reads them: `EPOCH[4]`/`[6]` still increment on
   `clean && !walk` before and independently of the report, the answer is still
   withheld and the ordinary copy still taken. A mislabelled line cannot make a
   disagreeing run pass, and a correct one cannot make a clean run fail. The
   T034 run's criteria — zero disagreements, zero unhandled faults, zero
   descriptor losses — are untouched by this ticket.

### The wording correction after the reviewed HEAD (`7c0b89c8`)

Review 2 §12.3: the strings that glossed `class=premise` as "a block that
stopped being published" now say "stopped being published, or landed beside its
guard and is still published" (`Class`, the loud message, `epoch_line`), and the
same false gloss in the `EPOCH` doc — a fourth occurrence review 2's R1 did not
list — is corrected the same way. `EpochReport.block` now says "exactly one
block of the word it read", not "of the span", and records that a span wider
than one word names the first failing word only (review 2 R4).

That commit is doc comments and two string literals, nothing else: no executable
code, no counter, no test, no assertion (`git diff` 18 added, 11 removed, every
line a `///` or inside the two literals). No gate is claimed for it. The
reviewed mechanism and the measured evidence above are unchanged by it; if the
orchestrator wants a gate naming the new HEAD, it is a re-run of the same two
commands, not a new measurement of anything.

### Named, not done

Review 2 §12.4's two optional mutations — a capture taken from the clean read
(⇒ T2 fails) and `held.is_none()` copied around the clear (⇒ T7 fails) — are
argued from the assertions in review 2 §6 and are not measured. Review 2 §6's
coverage gaps stand open: no span wider than one word, `Why::from_u8`'s `None`
arm unreachable through `unpublish`, `Why::ALL`'s arity not asserted against the
enum. None of them blocks the T034 run.

Next: the T034 diagnostic run, whose `class=`/`block=`/`clear=` fields are what
this lane was built to produce — and whose timings are not a baseline (§13).

