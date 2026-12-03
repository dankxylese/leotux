# T008d: the census report's parser and the journal gate, tests first

Branch `leotux-t008d-census-report`, worktree
`worktrees/t008d-census-report`, from `3bb4f956` (master, after T008a/T008b's
merge). Scope: `scripts/frame_budget.py` + `tests/test_frame_budget.py` only.
**This round is tests only.** No parser, no build, no test run: the orchestrator
measures the intentional RED and the controls.

State: `tests-ready`.

Numbering: `run-dirs/fleet/t008-findings.md` §4 calls these report tests 12-14;
`tests/test_frame_budget.py` already ends at `test_12`, so the file's own
convention makes them **13, 14 and 15**, and that is what they are named.

## What the three tests pin

Contract first, in the file's docstring (it is the implementation's single
source of truth): a "Card census (T008d)" section and a
"Journal gate (--journal-gate)" section, plus the CLI block's new form and its
second refusal path.

**`card.census.<term>[per_frame.last30]`** is the head line's series and
**`card.census.<term>[per_frame.last30.<key>]`** a copy's, both with
`"per_frame": true` and `"tick_samples"`: the meter ticks each sample drained
over. Head terms: copies, declarations, declared, compared, covered, marks,
marks_compute, marks_pixel_unbounded, unknown_view, unknown_stage,
other_class, not_compared. Copy terms: the same counting names plus pieces,
picked, covered_compute (`cs`), covered_pixel (`ps`), marks_unbounded (`+gfx`
prints 1), pre_join and pre_join_pieces.

**The tick rule, and why it is a rule about cadence.** The census line carries
no divisor: `line(frames)` divides by the interval's frames and prints the
quotient. What the trace *does* carry is the card-clock line, on every meter
tick. So a census print is accepted only when exactly one clock line separates
it from the previous census print -- which is what a per-tick drain looks like
whether the call lands before or after `card_clock_line` in the closure (T008c
puts it beside `late_line`, `host.rs:11160`; `card_clock_line` is at 11162, so
the census prints *first*, and a rule that demanded a clock line before each
print would refuse every tick). Two clock lines or more is T036's bug class: a
print that collected several ticks and divided by one tick's frames. Zero is a
print with no tick of its own. Both are refused, counted, and dropped:

    trace.census = {"ticks", "accepted",
                    "refused": {"no_divisor_tick", "not_one_tick"}, "keys"}

present only when the trace carries a census line, so a trace without one
reports byte-identically to today (tests 01-12, and `track_run.py`, are
untouched by construction).

**`--journal-gate`** computes §5's terms over one key -- the first copy line,
the heaviest by declared pieces -- and reports each with its value and its
bound: `d`, `u`, `p_f`, `p_floor`, `p_t`, `m`, `m_compute`, `d_p10`. Verdict
`GO` only when every term holds; otherwise `STOP` with `failed` listing each
term that did not, so a STOP can never collapse to a boolean. `P` = median key
compared pieces/frame, `T` = median `card.pieces_compared`, `M` = the key's
marks ceiling/frame, `D` = median per-tick covered/declared, `d_p10` =
`sorted[int(0.1*(n-1))]` of those per-tick values, `F` = the key's fetched
pieces a frame from the traffic line of the same key (see the ambiguity below).

**No fabrication on a missing input.** The gate exits 2, naming the input, when
there is no accepted census sample, no `card.pieces_compared`, no traffic line
for the key, or fetched pieces printed with `0.00` fetched MB. Without the flag
the report is exactly what it was: `journal_gate` is absent, which is also what
`track_run.py` reads.

### test_13_card_census_is_per_tick

Three ticks, a clock line before each, two copies per tick (one heavy key, one
light key with `+gfx` and `pre-join 0 (no declarations recorded)`). Pins: the
`trace.census` block (3 ticks, 3 accepted, 0 refused, keys in first-seen
order); the head series' median, `per_frame` and `tick_samples == [1, 1, 1]`;
the key series under `per_frame.last30.<key>`; and **every** term of both term
lists present, so a term the line prints and the report drops cannot later be
gated on. Then the refusal: four prints over three ticks, the second of the two
in tick 1 with its own value of 999,999 -- `accepted` 3,
`refused.no_divisor_tick` 1, and the median **3000**, which is 1000/3000/5000
and not the 4000 a series that counted the refused print would have. Last, a
trace with no census line: no `card.census.*` metric and no `census` block.

### test_14_the_census_cannot_pass_on_a_drained_basis

`census_cadence_trace` is the layout the existing five-second tests use: a card
clock on every tick, and the census block only where the five-second block
runs (12 ticks, drains at 4 and 9). That is what a print moved inside `if five`
-- or put behind an `if !five { return; }` -- produces. Pins: 12 ticks,
`accepted` 0, `refused.not_one_tick` 2, the series present with `n` 0 and
`median` null (an empty series is null, never a zero), report exit 0, and
`--journal-gate` exit 2 with a message naming the census refusal. The control
in the same test is the same 12 ticks with a print on **every** tick: 12
accepted, `n` 12, median 79700 -- so the fixture, not the scanner, decides.

### test_15_the_journal_gate_is_computable

`journal_trace` builds one trace from per-tick numbers, a CARD_STATS line for
`T` and a traffic block for `F`. The GO fixture (78,400 of 80,000 pieces
covered, 1,000 unknown view, 79,700 compared, 353 compute marks, T 100,000,
F 10.07) pins: verdict GO, `failed` empty, the key named, the term set exactly
`GATE_TERMS`, every term's text and `ok`, and the samples `p`/`t`/`f`/`d`/`u`/
`m`/`d_p10`. Then the D flip (47,000 covered): STOP, `failed == ["d"]`, the
value 0.5875 against the 0.60 bound, and the text naming `D >= 0.60` -- with
exit 0, because a STOP is a finding and not a usage error. Then seven STOP
controls, one per remaining term, each asserting `failed == [term]` so a term
that cannot fail, or that drags another with it, is caught:

| term | fixture | why it fails |
|---|---|---|
| `u` | 24,000 of 80,000 unknown view | U 0.30 > 0.25 |
| `p_f` | 600.00 MB fetched | F 9,155, P under ten times it |
| `p_floor` | 1,000 pieces, 900 compared | P 900 < 1024 |
| `p_t` | CARD_STATS 400,000 | P/T 0.199 |
| `m` | 25,000 marks | M > 79,700/4 |
| `m_compute` | covered split 40,000/38,400 | compute share 0.51, pixel 0.49 |
| `d_p10` | nine ticks at 0.98, one at 0.45 | median holds, p10 0.45 < 0.50 |

Last, the refusals (no traffic block; `0.00 MB fetched in 10`) and the opt-in
property: the same trace without `--journal-gate` exits 0 and carries no
`journal_gate` key.

The arithmetic of all eight fixtures was checked independently of the tests
(both sides of every term, and the partition `covered + view + stage + class +
not compared == declared` per tick): GO, and exactly one failing term per
control. The fixture builders were also checked against the recorded line:
with the sample's own numbers they reproduce `2026-12-03-t008b-cardcensus.md`
§The line character for character, head and both copies, which is what makes
the RED below unambiguous rather than a guess about the printer.

## Predicted RED at `d75d4370` (tests only; measured result below)

    cd /home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/t008d-census-report
    python -I tests/test_frame_budget.py
    python -I tests/test_frame_budget.py -v \
        FrameBudgetTests.test_13_card_census_is_per_tick
    python -I tests/test_frame_budget.py -v \
        FrameBudgetTests.test_14_the_census_cannot_pass_on_a_drained_basis
    python -I tests/test_frame_budget.py -v \
        FrameBudgetTests.test_15_the_journal_gate_is_computable

- **test_01 … test_12: still green.** Nothing they feed changed shape.
- **test_13**: `KeyError: 'census'` at `tests/test_frame_budget.py:1265`
  (`census = report["trace"]["census"]`). The trace parses (exit 0), the census
  lines are simply unknown text, so the report has no block: a behavioural
  failure, not an import or a setup error.
- **test_14**: `KeyError: 'census'` at
  `tests/test_frame_budget.py:1430`. Same reason; the fixture's other lines are
  the ones tests 09-11 already exercise.
- **test_15**: `AssertionError: unrecognized arguments: --journal-gate` from
  `FrameBudgetTests.report`, `tests/test_frame_budget.py:683` (its
  `assertEqual(proc.returncode, 0, ...)`), raised by the call at line 1515.
  argparse exits 2 before any report is printed.

## Measured RED at `d75d4370` (orchestrator, `review-gates/t008d/red-tests-only.log`)

`python -I tests/test_frame_budget.py`: **Ran 15 tests, FAILED (failures=2,
errors=1)**; 01-12 green.

- `test_14`: as predicted, `KeyError: 'census'` at `:1430`.
- `test_15`: as predicted, argparse `unrecognized arguments: --journal-gate`
  (exit 2) at `:683`.
- `test_13`: **not evidence -- a setup failure.** The trace itself was refused:
  `frame_budget.py: error: <tmp>/census-per-tick.log contains no complete FPS or
  telemetry samples` (exit 2), from `parse_trace`'s guard at
  `scripts/frame_budget.py:209-210` (`if not frames and not telemetry_samples`).
  The fixture carried one card-clock line and one census block per tick and
  nothing else, and `telemetry_samples` counts only the submit, guard, workload
  and compare families plus `card_pieces`: the census is not among them yet,
  which is exactly what the test exists to show -- so the trace died before a
  census line was read.

Lesson, recorded for the next fixture written here: **a fixture whose only
lines are the series under test cannot demonstrate a missing parser.** The tool
refuses a trace it can read nothing from, and a refusal to read is not a
refusal of the new series. Every fixture must carry at least one sample the
current parser already knows (`test_14`'s and `test_15`'s do: FPS, CARD_STATS
and compare lines), so that the failure lands on the read the test is about.

## Fixed at this commit (tests only): one FPS line in each of test 13's fixtures

Two lines added, nothing else changed:

- the per-tick fixture (3 ticks) starts with
  `frame_line("33.3", "30.0", 3000, index=0)`;
- the refusal fixture starts with the same line, before its first clock line.

One FPS sample is the whole requirement of the guard (`frames` non-empty; a real
trace prints that text every five seconds, so one is also the honest shape). The
census arithmetic is untouched: ticks are counted from card-clock lines only, so
`ticks`, `accepted`, the refusals and every median are what they were, and
`test_14`/`test_15` are unchanged.

Predicted RED now:

- **test_13**: `KeyError: 'census'` at `tests/test_frame_budget.py:1270`
  (`census = report["trace"]["census"]`) -- the trace parses (exit 0), the
  census lines are unknown text, and the report has no block.
- **test_14**: `KeyError: 'census'` at `:1438`.
- **test_15**: `AssertionError: unrecognized arguments: --journal-gate` from
  `FrameBudgetTests.report` at `:683`, called from `:1523`.

## Ambiguities in the printed format, and what the tests pin instead

1. **`F` is not printed in the unit §5 asks for.** The traffic copy line
   (`host/traffic.rs:65`) prints bytes per frame -- `line()` divides bytes by
   the window's frames -- but the piece count is a total over the whole window
   (`m.pieces[way].len()`, undivided). So "the key's fetched pieces a frame" is
   not on any line. The tests pin `F = fetched MB * 1e6 / 65536` (the 64 KiB
   piece both modules count) and keep the printed count as
   `f_pieces_window`. That is also how §5's own "F ≈ 24 pieces (run91)" was
   obtained -- and note it was obtained from the *up* side: run91 prints
   `0.00 MB fetched in 0`, so its F is 0, not 24. §5's parenthetical and its
   trace do not agree; the gate uses the fetched side, as §5 defines it.
2. **The census line prints neither its frames nor its tick.** "One tick's
   drain" is only provable from cadence against the card-clock line. That is
   what test 14 is for, and why the refusal is a count in `trace.census` and
   not a silent drop.
3. **The census line is printed only when the tick's map was non-empty**
   (T008b §2.5: menu seconds are silent, the map is still drained and dropped).
   A menu second therefore leaves a legitimate two-tick gap, and the first
   print after it is refused like any other multi-tick print. Conservative by
   one sample per gap, never wrong about the ones it keeps -- the alternative
   (accept the first print after a gap) is exactly the shape a five-second
   print has, and the two are indistinguishable in the text.
4. **`D p10`'s population.** §5 says "median and 10th percentile: `D` p10 ≥
   0.50 (no scene collapse)", and T008b's carry list notes §5's p10 was meant
   "over the printed copies" because the line names its top eight by declared
   pieces. A p10 over eight copies is not a p10 over a run. The tests pin it as
   the 10th percentile over **ticks** of the gate key's `D`, which is what "no
   scene collapse" measures; with one heavy copy (the usual case, and every
   fixture here) the two populations are the same eight-ish numbers either way,
   and the gate names the key it answered for so the reading is never in doubt.
5. **Rounded percentages, exact pieces.** The head prints `{:.1}%` and a copy
   prints a whole percent, while every count is exact (one rounding per count,
   T008b). The gate reads pieces and never the percent.
6. **`marks at most {:.0}`** is a `ceil` of a per-frame value, and the copy's
   `marks<={:.0}` likewise: `M` is the only gate input that is a derived
   ceiling rather than a count, so it is read from the line and not
   recomputed.
7. **The traffic block names only its eight heaviest by bytes moved**, so the
   census key may not appear in it. Then `F` has no source and the gate
   refuses; it must not read the absence as zero (pinned by the no-traffic
   control).

## Next gate

The orchestrator runs the four commands above and confirms 12 green, 3 red,
each red at the line named. Only then the production round: the census and
traffic regexes, the tick accounting, `trace.census`, the `card.census.*`
series, and `--journal-gate` with its nine terms and three refusals. Nothing in
`victory-7900xtx/`, `host.rs`, the translator or `track_run.py` changes: this
ticket parses what the runtime prints.
