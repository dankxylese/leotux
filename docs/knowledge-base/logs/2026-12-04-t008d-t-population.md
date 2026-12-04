# T008d: the journal gate's T population, tests first

Branch `leotux-t008d-t-population`, worktree `worktrees/t008d-t-population`,
from `8a694ca0` (master, after the T017 ledger merge). Scope:
`tests/test_frame_budget.py` + this log. **This round is tests only.** No
parser, no build, no test run: the orchestrator measures the intentional RED and
the controls.

State: `tests-ready`. The four new tests fail at `8a694ca0` for the reasons
predicted below; the production round is a change to `journal_gate` only (see
"What the parser must publish").

## The defect, in one paragraph

run109's `P/T` failed on the population and not on the game.
`frame_budget.py --journal-gate` took `T` (`scripts/frame_budget.py:709`) as
`metric_median(metrics, "card.pieces_compared[per_frame.last30]")`, and that
record's median is over **every** CARD_STATS sample in the window. run109 has 17
such samples: ten from the menu before the world loads, where "pieces compared on
the card" is 0 because the card is not comparing yet, then seven world values of
4,938-47,495. The median of the seventeen is 0, so `p_over_t` is `None` and the
term fails (`P / T: null FAILED (T = 0: the last-30 CARD_STATS median)`). The
world median is 44,698 against `P = 44,563`, so the term would hold at
`P/T ≈ 1.0` (run109's own numbers; the fixtures below use P = 79,700 so the
other terms hold and the verdict isolates `p_t`).

## The rule

**`T` is the median of the last 30 nonzero `card.pieces_compared` samples.**
A zero is not a measurement of the compare rate: it says the card is not
comparing yet (menu, load, a level transition), which is an absent observation,
not an observation of zero. So zeros are dropped *before* the window, and the
window is thirty observations of the quantity rather than thirty lines. The
count discarded is carried as `samples.t_dropped` and printed beside the value:

    t=44698 (nonzero median, 10 zero samples dropped)

If no nonzero sample exists, the gate refuses with exit 2, naming the input, as
it does for any other uncomputable: `T = 0` would make `P/T` null and read as a
STOP of the game's fault, which is exactly the misreading this lane removes.

Why drop-then-window rather than window-then-drop: windowing first leaves the
zeros inside the population the median is taken over, and they still pull it
down whenever the menu is recent. Test 24 is that shape deliberately -- twenty
of the last thirty lines are menu zeros -- and window-then-drop answers 0 there
while the rule answers 1,014.5. The report's own series is untouched: it still
medians every sample it holds, zeros included, and prints the same record
(`card.pieces_compared[per_frame.last30(n=17)]: n=17 median=0`), because this is
one term's population and not the series'. `P`, `F`, `D`, `U`, `M`, `d_p10`, the
three special terms, the other refusals and every other metric are unchanged.

Not pinned: `t_n` (how many nonzero samples formed the median). Adding it to
`samples` would break `test_17`, which requires a one-sample and a thirty-sample
run to report identical `samples`; `t_dropped` is the field both the text line
and a reader need, and it is 0 in both of those runs.

## The tests (22-25, after test_21)

Tests 01-21 are untouched in behaviour: every gate fixture but the three new
ones carries only nonzero CARD_STATS samples, so the recorded GO/STOP verdicts
are what they were (test 25 pins that from the outside).

### test_22_the_menu_zeros_are_not_part_of_t -- (a) and (e)

The run109 shape, `(0,) * 10 + (4938, 21000, 30000, 44698, 45000, 47000, 47495)`
(`RUN109_MENU_ZEROS`, `RUN109_WORLD_T`). Pins: `samples.t == 44698`,
`samples.t_dropped == 10`, `p_t` value `79700 / 44698` and holding, verdict GO,
`failed == []`; the report's series still `n=17, median=0`; and text mode prints
`t=44698`, `nonzero median` and `10 zero samples dropped`.

### test_23_an_all_zero_card_compare_refuses_the_gate -- (b)

Twelve CARD_STATS samples of 0. Exit 2, and the message names
`pieces compared on the card` and says `nonzero` -- the input and what it
lacked.

### test_24_scattered_zeros_are_dropped_before_the_window -- (c)

Thirty world values 1,000..1,029 with thirty menu zeros scattered among them,
twenty of them in the run's tail. Pins `T == 1014.5` (the median of the last 30
nonzero), `t_dropped == 30`, `p_t` holding, GO, and the printed
`30 zero samples dropped`. The window-first reading gives 0 here, and the
whole-trace median gives 1,014.5 only by construction -- the fixture is built so
that the last 30 *lines* are twenty zeros and ten values.

### test_25_the_nonzero_rule_keeps_the_recorded_verdicts -- (d)

The recorded GO fixture (one CARD_STATS sample of 100,000) and the `p_t` STOP
control (400,000) still answer GO / STOP on `p_t` alone, with the same `T`, and
both report `t_dropped == 0`. A rule that moved a bound, or that dropped a
sample it should have kept, fails here.

## Predicted RED at `8a694ca0` (tests only; the orchestrator measures)

    cd /home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/t008d-t-population
    python -I tests/test_frame_budget.py
    python -I tests/test_frame_budget.py -v \
        FrameBudgetTests.test_22_the_menu_zeros_are_not_part_of_t
    python -I tests/test_frame_budget.py -v \
        FrameBudgetTests.test_23_an_all_zero_card_compare_refuses_the_gate
    python -I tests/test_frame_budget.py -v \
        FrameBudgetTests.test_24_scattered_zeros_are_dropped_before_the_window
    python -I tests/test_frame_budget.py -v \
        FrameBudgetTests.test_25_the_nonzero_rule_keeps_the_recorded_verdicts

- **test_01 … test_21: still green.** No fixture they feed changed shape, and
  `journal_trace`'s new `t_series` parameter defaults to `None`, which leaves
  every existing fixture byte-identical (one CARD_STATS line at the end, or one
  every `stats_every` ticks).
- **test_22**: `AssertionError: 0 != 44698` at
  `tests/test_frame_budget.py:2247` -- old `T` is the median of all seventeen
  samples.
- **test_23**: `AssertionError: 0 != 2` at `:2286` -- old gate answers `T = 0`,
  `p_t` null, verdict STOP, exit 0. The new rule must refuse instead.
- **test_24**: `AssertionError: 0 != 1014.5` at `:2314` -- the old record's
  median is over the last 30 lines, which are twenty zeros and ten values.
- **test_25**: `AssertionError: None != 0 : a nonzero-only trace drops nothing`
  at `:2338` -- the gate does not report the dropped count at all; the verdicts
  and `T` above it already agree, which is the point of the control.

## What the parser must publish (production round)

`journal_gate` reads `analysis["report"]["metrics"]`, which holds medians only,
so the gate cannot see the sample list. The production round must pass the raw
`card_pieces` series through `parse_trace`'s return value (e.g.
`"card_pieces": card_pieces`) and read it in `journal_gate`: walk the series
from the end, keep the nonzero values until thirty are held, count the zeros
passed, `T = statistics.median(kept)`; if `kept` is empty, `ReportError` naming
the CARD_STATS input; `samples["t_dropped"]` is the count; the text line prints
it beside `t`. Nothing else in `journal_gate` changes, and `metric_median`
keeps the behaviour its other callers rely on. `parse_trace`'s `report` is
unchanged, so `track_run.py` and tests 01-21 see what they saw.

## Record

- Base `8a694ca0`; branch `leotux-t008d-t-population`; worktree
  `worktrees/t008d-t-population`.
- One file changes: `tests/test_frame_budget.py` (the contract docstring's `T`
  paragraph and refusal list, `RUN109_*` constants, `journal_trace(t_series=...)`,
  tests 22-25).
- tracker/strategy/TODO/closed-paths untouched.
