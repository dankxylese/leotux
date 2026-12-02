# T035: the whole-span verifier's window, as a deterministic RED

## Why this lane exists

Run92's only disagreement is the whole-span verifier's, not the collector's:

    victory_gpu::watch: a refresh's whole-span answer said nothing was written
    since the copy took it, and walking its pages found a write
    id=1 span=0x8b586980..0x8b586c00 since=112269 page=0x8b580000 written_at=112541

That is `epoch_compare`'s `clean && !walk` branch. No `journal collection left
out` line exists in run92 or any preserved artifact, so T035's premise — "the
generation collector omitted one dirty page" — is not what run92 recorded. What
it recorded is a verifier window: `Shadow::epoch_clean_at` computes its answer
with one journal read, then takes a second opinion with a second journal read,
and then ships the first answer anyway (`shadow.rs:5229-5234`), even after its
own second opinion has just called the span written. For the whole-span path
there is no `written_since`-style fallback; the stale answer is taken.

The mechanism (see `/home/manse/.hermes/cache/scratch/t035-generation-dig.md`)
splits into a title write noted in the window, or a `PUBLISHED` bit falling
without a new note. Production must not ship a clean answer after its own second
opinion disagrees, whatever that race is finally classified as. This lane adds
only the test that states that, and the test-only seams it needs.

## What changed (tests and `#[cfg(test)]` seams only)

`victory-7900xtx/crates/victory-gpu/src/watch.rs`

- `armed_epoch()` / `ArmedEpoch` / `EPOCH_IN_TEST`: `epoch()` answers from a
  thread-local when a test arms it. The switch is one `OnceLock` for the suite,
  read from `VICTORY_REFRESH_EPOCH`, so a single test cannot set it through the
  environment. This is the state a run has, not a different behaviour. Cleared
  on drop.
- `arm_window_note(page, at)` / `ArmedWindow` / `window_note_in_test()`: the
  note `Shadow::epoch_clean_at` makes between its two reads. It is made by
  `Journal::note`, the journal's own writer, under the journal's own lock — the
  window, not a dropped answer (`DROPPED_IN_TEST`) and not a mocked outcome.
  Cleared on drop, and consumed by the one call it arms.
- Three tests, plus a fixture (`published_span()`): a 64 KiB block at a 4 MiB
  title address (the summaries reach only below 64 GiB, so a heap or a mapped
  view of this process cannot be used), its block's `PUBLISHED` bit set as
  `publish` would leave it, and the journal quiet at the copy's take. The copy is a real `Shadow`
  (`Shadow::unbacked`), the answer is the real `Shadow::epoch_clean_at`, the
  reads are the real `untouched_since`/`nothing_new`/`epoch_compare`.

`victory-7900xtx/crates/victory-gpu/src/shadow.rs`

- `#[cfg(test)] crate::watch::window_note_in_test();` at the top of
  `epoch_clean_at`'s sampled branch — after the answer is computed, before the
  second opinion's journal read. Compiled out of every non-test build.
- `Shadow::epoch_clean_at_in_test(from, to, since, took)`: the private
  `epoch_clean_at` with `held: None` (the caller's notes not held), so the test
  drives the exact method the refresh uses.

At the tests-only stage, no collector behaviour, counter, guard, journal or
lock order changed: the two production-side additions were both `#[cfg(test)]`.
The later measured-GREEN follow-up adds the non-test withheld-answer return
described below. The armed note is restricted to `held: None`, so a future
held-notes fixture cannot take the journal in the forbidden order.

## Tests

    watch::whole_span_verifier_tests::a_whole_span_answer_is_not_shipped_after_its_second_opinion_disagrees
    watch::whole_span_verifier_tests::a_span_whose_block_is_cleared_before_the_read_is_not_a_disagreement
    watch::whole_span_verifier_tests::a_whole_span_answer_is_shipped_when_both_opinions_agree

The first arranges clean = true (journal quiet at `since`, block published),
makes one note in the window, and asserts the refresh's answer is **not** clean.
It also asserts the whole-span verifier compared the span once (`EPOCH[2]`),
that the collection verifier did not (`EPOCH[8]`/`EPOCH[9]` unchanged), and
that the withheld answer is not counted as answered (`EPOCH[0]`/`EPOCH[1]`
unchanged) — the separation run92's single counter cannot show. It does not pin
whether the disagreement is counted or classified as a window: that is the
fix's decision, and the mandate is the withheld answer. The unanswered-counter
assertions are review-coverage guards, not additional RED evidence.

The control clears the block's `PUBLISHED` bit before the clean read — what a
fault, a guard take or `publish`'s conservative clear does — with the journal
still quiet at `since`. Both reads then agree (not clean), nothing is counted,
and the answer is not clean: a verifier that counted unconditionally fails here.
The positive guard ships clean when both reads agree, so an unconditional refusal
fails there instead.

## Command

    cd victory-7900xtx
    cargo test -p victory-gpu --lib --all-features --locked -- --test-threads=1 a_whole_span_answer_is_not_shipped
    cargo test -p victory-gpu --lib --all-features --locked -- --test-threads=1 a_span_whose_block_is_cleared

`--test-threads=1` is the gate's own setting and is required here: the journal,
its summaries and `PUBLISHED` are process-global, while the test's arms are the
thread's (`watch.rs`'s fixtures say the same).

## Predicted RED (not run in this lane)

The first command builds and runs the one test; it fails at

    the refresh answered clean though its own second opinion found the span written:
    the copy is skipped and the span stays stale on the card for a refresh

before the counter assertions run. The test binary installs no tracing
subscriber, so the RED log has no formatted `epoch_compare` line; the intended
answer-assertion panic is the evidence, not a missing mechanism. No `journal
collection left out` line is printed. The second command passes: the control's
two answers agree.

Green is the fix withholds the answer (`clean && !walk`) and the span falls
through to `writes_taken` / the walk, which copies the page; whether the
classification stops counting the window is a separate, owner-reviewed decision.

## State

- Branch `leotux-t035-epoch-verifier`, worktree
  `worktrees/t035-epoch-verifier`, based on master `c11047e1`.
- Tests-only commit `efed5248`; the orchestrator ran the gates. No game launch
  and no runtime performance claim.

## Measured RED, production, GREEN

At `efed5248`, the focused whole-span test failed at the intended answer
assertion: `epoch_clean_at` returned clean after its own second opinion found
the span written (`red-efed5248-whole-span.log`). The cleared-before-read
control passed. This is the real method and journal writer, not a predicted or
mocked RED.

Production then changed only `Shadow::epoch_clean_at`: after `epoch_compare`, a
`clean && !walk` result returns false, so the caller falls through to its walk.
The collector, counters, guards, note/journal locks and their order are
unchanged. The focused pair then passed 2/2.

The normal diag serial gate passed **544, ignored 42, failed 0** (586 total).
The additional all-features serial run was not green: the pre-existing
`census::tests::guarded_pages_count_each_touch_once_and_let_it_go_on` assertion
failed, and the shared-state suite later aborted in
`watch::tests::a_block_the_host_has_unmapped_in_part_is_given_back_by_its_regions`
at `inplace.rs:471`. Both reproduce at pre-test master `6c0d7c4f` and at the
T035 tests-only tree with the production return removed. The census test fails
alone; the unmapped test passes alone. They are baseline-known all-features
failures, not T035 regressions and not a clean all-features gate. The
all-features run aborts before the alphabetically later
`watch::whole_span_verifier_tests`, so those tests are covered by the diag gate,
not by that aborted run. Logs are under `run-dirs/review-gates/t035/`.

The first fresh memory-model review passed at `cf24f441`. Its follow-ups are
folded in before the required second review: a positive agreeing-read guard,
the `held: None` lock-order restriction, the corrected fixture/RED wording and
the fail-closed consequence in the existing error text. The disagreement count
stays; no separate withheld counter or optional `dirty_remember` change is
added. A runtime candidate must enable both `VICTORY_REFRESH_EPOCH=1` and
`VICTORY_EPOCH_VERIFY=1`: without the former no clean answer is shipped, and
without the latter there is no second opinion. Queueing it is not launch
approval.

The follow-up focused gate passed **3/3**. The first follow-up full diag run
also recorded an unrelated T034 lost-write observation in
`watch::many_askers_tests::no_write_to_resting_views_is_lost_between_askers`:
`635339 is not after 635348` at `watch.rs:12766`, a write through view `6e4d`
answered from a resting block's bits with no journal note. It is not T035 and
is not dismissed as a flake: it belongs to T034's lost-write register. The
test passed three isolated runs and the complete rerun passed **545, ignored
42, failed 0** (587 total); both outcomes are preserved.

The integration merge `28a4d499` and the close text landed before the required
second review. That review examined `53e58ca6`, not `cbd5f931`; its verdict was
**FAIL**, not PASS. It found no defect in the production fail-closed mechanism,
but rejected the false two-PASS record, the merge ahead of its verdict, and the
`held: None` comment that named the acquisition order backwards. The earlier
statement here that a second review passed at `cbd5f931` was therefore wrong.

The merge is preserved under the no-rewrite rule and corrected forward. The
comment now distinguishes the fixture's journal WRITE, which must finish before
the notes guard, from the later journal READ under that guard; it does not
claim a blanket journal-before-notes rule. The diagnostic says that the
ordinary copy is taken rather than claiming the collector's raw-list fallback,
and the disagreement fixture also pins `EPOCH[0]/[1]` unchanged for a withheld
answer. The corrected focused gate passed **3/3** and the normal diag
serial gate passed **545, ignored 42, failed 0**; their logs are
`green-review2-correction-focused.log` and
`green-review2-correction-full-diag.log`. An earlier accidental host-target
command failed at Windows-only imports before running a test and is not counted
as a result. The follow-up review at `5acf19ba` again cleared the mechanism,
tests and evidence, but failed the one remaining documentation finding: that
correction still called journal-before-notes the required rule. This second
wording correction names the WRITE/READ distinction above and changes no
production behavior. A fresh re-review is required; T035 does not yet have two
passing memory-model reviews and remains open for that and its runtime gate.
A withheld span can be compared twice in one flush
(`nothing_new`, then `update`), so `EPOCH[2]/[3]` count asks rather than unique
spans; that is a bounded cost and counter-semantics observation, not a
correctness change in this ticket.

The final re-review at `9bbeee1e` **PASSED** with no blocking or security
findings. It confirmed the WRITE/READ lock wording, all four clean/walk cases,
all caller fallthroughs, the unanswered counters and the test-only `held: None`
seam. This is the second successful memory-model review, after `cf24f441`; the
merge `28a4d499` preceded it, and the intermediate `53e58ca6` and `5acf19ba`
verdicts remain recorded as FAILs above. Exact-commit gates for `9bbeee1e`
passed **3/3** and **545/0/42**; see `green-9bbeee1e-conditions.txt`,
`green-9bbeee1e-focused.log` and `green-9bbeee1e-full-diag.log`. T035 is now
runtime-awaiting, not closed: the separately approved world-scene run still
requires both epoch switches and zero faults, disagreements and record losses.
