# T036: the declaration compare block is a five-second drain, not a rate

The host's `Meter::frame` makes the frame-rate line when a second has passed
(`host.rs:10853`, `10990`-region) and sets `five = self.logged.elapsed() >= 5 s`
(`host.rs:10878`). Every per-frame number on the five-second block is that
line's `frames` divided into counters — correct only for counters drained on the
same line. `CARD_KINDS` is not one of them: `card_kinds()` (`shadow.rs:570`)
swaps all six counters to zero at `host.rs:11091`, inside the `five` block, and
`per_kind(i) = kinds[i] / frames` (`host.rs:11094`) divides a five-second
accumulation by one second's frames. So "card compare by declaration: per frame
129,052 pieces (8,457.6 MB)" is a total over a measured, variable number of
meter lines divided by the frames of the last of them. It is not a rate and no
divisor recovers one: the drain covers a variable number of lines (a 5 s check
on its own clock), and the denominator is one line, which can be a stalled
second. Completed drains in the reference traces under `run-dirs/` cover 3–5
lines; adjacent drains cover 0. Neither is a hard bound in either direction.

Two neighbouring card counters are sound and stay: `card_stats()`
(`shadow.rs:584`) is called at `host.rs:10984`, before the `if !five` gate, so
it drains every meter line and its `per frame:` figures (`host.rs:11073`) are
genuine rates — printed, however, only on the five-second line. `CARD_PASSES`
(`host.rs:10925`) likewise drains and prints every second. That is where the
run91 every-line 33,587 pieces comes from, and why the 80,736-piece heap share
T007 derived from the declaration block could not be a per-frame quantity.

`scripts/frame_budget.py` had no way to know: `COMPARE_RE` matched the line,
`compare.whole_*`/`precise_*` became ordinary `last30` medians, they appeared in
the text report beside real per-frame medians and in the two-trace delta table.
Nothing in the output said the four numbers had a different basis.

## The regression, at the test boundary

`tests/test_frame_budget.py` gained two tests and the contract text they enforce.

- `test_09_declaration_compare_drains_are_not_per_frame` builds one meter line
  per ~1 s and puts the declaration and `CARD_STATS` lines on a measured drain
  cadence, windows `[5, 3, 5, 4, 5]`, with a mid-run three-line drain and a
  four-line drain landing on a 3-frame stall. The every-line rate is 700 whole
  + 30 precise pieces a frame (`730` on the `CARD_STATS` line); the drain prints
  `[4620, 4760, 3600, 10967, 3500]`, median `4620`. Dividing that by five gives
  `924`, 27% off the `CARD_STATS` rate, so the test both requires the median of
  the raw totals, un-rescaled, and rejects any fixed 5/1 (or 5 s / 1 s)
  quotient on a `compare.`/`card.` series.
- `test_10_a_drained_compare_total_cannot_decide_a_comparison` runs two traces
  with the same per-frame rate and different cadences (`[4, 4, 5, 5, 4]`,
  drained medians `4620` vs `3015`, 53% apart) and requires the drained series
  to be absent from `deltas` and `workload`, the every-line
  `card.pieces_compared` delta to be zero, and the verdict to stay
  `matched-workload`.

The test prints the arithmetic it expects from the rate and the windows, so it
never re-uses the tool's own numbers to judge the tool.

## What the parser fix must do

1. `compare.<term>` keeps its four series and its raw values, in file order,
   under scope `drained.last30`, each record carrying `"per_frame": false` and
   `drain_frame_samples` (meter lines per drain, measured; `0` for adjacent
   drains). Its text line says "not per frame". Never rescaled.
2. `card.pieces_compared[per_frame.last30]` is parsed from the `CARD_STATS`
   line (`host copies in the card's memory: ... per frame: ... pieces compared
   on the card, ...`), `"per_frame": true`: the only per-frame compare basis.
3. `comparison_report` drops every record whose `per_frame` is false from both
   `deltas` and `workload`; the verdict inputs are unchanged, so draws,
   submissions, title-copy and checked-MB gates behave exactly as before.
4. Nothing in Rust changes. T036 is measurement-only: the separate findings
   that `card_stats()` throws away four of every five drains and that
   `CARD_PASSES` divides by one line's frames are recorded here for whoever
   wants the whole five seconds, not fixed in this ticket.

Because the series is now labelled, `compare.whole_*` values from earlier
reports (run84…run92) cannot support a percentage share of frame time or a
KEEP/REVERT verdict; they are totals over an unknown number of meter lines.
Run91's declaration block has to be rederived from `CARD_STATS` or left to
T008's class census.

## Implemented, parser only

`scripts/frame_budget.py` now carries both bases and says which is which.

- `CARD_COPIES_RE` reads the `CARD_STATS` line into `card.pieces_compared`, the
  only series flagged `"per_frame": true`.
- The declaration block's four series keep their raw values under
  `drained.last30`, each record carrying `"per_frame": false` and
  `"drain_frame_samples"`, the meter lines counted between declaration lines
  (0 when two are adjacent, so a synthetic trace without meter lines still
  reports).
- Text mode appends `basis=drained over N drain(s), each 5,3,5,4,5 meter lines,
  not per frame` to those lines (the counts are the input's measured windows)
  and states the definition among the trailing literals.
- `comparison_report` compares only records `comparable()` accepts: a
  `per_frame` false record is skipped in `deltas`, and the workload terms read
  through `comparable_median()` so a drained term can never enter the verdict.
  Draws, submissions, title-copy, checked-MB and the verdict bounds are
  unchanged.
- No rescaling anywhere, and no Rust change: the host still prints the same
  bytes, and its `card_stats()`/`CARD_PASSES` behaviour is untouched.

A manual probe — the regex against the host's literal line, and `parse_trace`
plus `comparison_report` on a hand-written three-line trace — shows the
drained total verbatim (`2100` pieces over `[3]` meter lines), `per_frame`
false, `card.pieces_compared` 730 per frame, no `compare.` key in the delta
table, and the workload gate unmoved. No test suite was run in this step; the
GREEN and real-trace passes belong to the orchestrator.

## Red, then resume

    python -I tests/test_frame_budget.py                       # all ten tests
    python -I tests/test_frame_budget.py -v FrameBudgetTests.test_09_declaration_compare_drains_are_not_per_frame
    python -m compileall -q tests/test_frame_budget.py
    python -I tests/test_ci_registration.py                    # the file is still selected

RED was confirmed at `f52f8c84` (`python -I tests/test_frame_budget.py`, exit 1,
`run-dirs/review-gates/t036-red-f52f8c84.log`): failures in `03` (four
subtests), `06` (two), `07`, `08`, `09` and `10`, with `01`, `02`, `04` and `05`
passing — six failures, every one of them the cadence. `TODO.md` is still
untouched; closing T036 needs the orchestrator's GREEN, a real trace whose
declaration block is reported as drained, and T007's report moved onto the
`card.pieces_compared` basis or left to T008's census.

## Real validation overturned the first tick measurement

The first ten-test GREEN used FPS text as the meter-tick source. That worked on
the synthetic layout but not on the real traces: `Meter::frame` prints FPS text
only inside the five-second block, while `card_clock_line` prints on every
meter tick. Run91 therefore reported `[0,1,1,...]` instead of its real drain
windows.

Test `11` added the real layout: clock text every tick, declaration and FPS text
only at drains. At `c7cab908` it produced the intended RED `[0,1,1]` against
`[7,5,5]`, with the other ten tests still green. Production `08006bb7` counts
card-clock ticks instead. An independent census of raw clock lines between
declaration lines reproduced every output window.

The final integrated gate at `5c4519e4` is **12 frame-budget, 24 tracker and 14
CI-registration tests passing**, with compileall and diff checks clean. Run91
has 20 drains over 96 ticks, median five and two three-tick drains; run92 has 23
completed drains over 112 ticks, median five, with two trailing ticks correctly
left out. Their comparison contains no `compare.*` delta or workload term and
retains the genuine per-frame `card.pieces_compared` delta.

Independent review passed at `58c4c9d4`. Its decidable follow-ups are folded in:
CARD_STATS is described as drained every tick but printed only at five seconds;
three-tick drains are allowed; all four trailing literals are pinned; drain
wording distinguishes drains from meter lines; test 06 has a real, non-null
CARD_STATS delta; and test 12 pins truncated capture/trailing-tick behavior.
The synthetic cadence fixtures remain as arithmetic controls alongside test 11.
Per-record `drain_frame_samples` arrays remain unchanged for output compatibility;
deduplicating that JSON is outside this ticket.

The next fresh review at `57b0a83` failed on the cleanup's own contract, not the
parser: the fourth definition literal was still absent from `REQUIRED_TEXT`, and
`3..7` was pinned as a host cadence range despite adjacent-drain zeroes and only
3–5 appearing in the reference traces (run91/run92) and the other single-process
captures under `run-dirs/`. The literal is now in `REQUIRED_TEXT`;
deleting it from `text_report` makes test 08 fail on that exact string
(`run-dirs/review-gates/t036/mutation-remove-drained-literal.log`). The contract
now states measured cadence without a hard bound in either direction, and both
synthetic fixtures stay within the observed 3–5 range. Tests 09 and 11 include a mid-run
three-line drain; test 11 now expects `[5,3,5]`. The earlier `[7,5,5]` RED above
is retained only as the historical record of commit `c7cab908`.

The contract also states the remaining CARD_STATS visibility limit: its rate is
real, but it prints on only one second in five, so a stall in another second is
invisible in that series. The closing gate is 12 frame-budget, 24 tracker and 14
CI-registration tests passing, compileall and diff checks clean. Run91, run92 and
their comparison reproduce the `5c4519e4` JSON/text evidence byte-for-byte; only
tests and documentation changed in this closure. Final independent review at
`05d7e143` passed with no blocking findings; its four wording/provenance nits
are folded into this close commit without another re-review, as that review
explicitly allowed.
