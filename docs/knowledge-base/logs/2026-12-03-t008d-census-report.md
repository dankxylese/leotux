# T008d: the census report's parser and the journal gate, tests first

Branch `leotux-t008d-census-report`, worktree
`worktrees/t008d-census-report`, from `3bb4f956` (master, after T008a/T008b's
merge). Scope: `scripts/frame_budget.py` + `tests/test_frame_budget.py` only.
**This round is tests only.** No parser, no build, no test run: the orchestrator
measures the intentional RED and the controls.

State: `production-ready` -- the parser and its tests are committed; the gates
measured green at `e998b61b` (20 tests) and the closing round is unmeasured.
`GREEN` on this head once the orchestrator has run the gate; the contract the
shipped code implements is summarised under "Final state" at the end.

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

*(Superseded: the shipped shape has four refusal reasons -- `no_divisor_tick`,
`not_one_tick`, `unreadable_copy`, `inconsistent`. See "Final state" at the end
of this log.)*

present only when the trace carries a census line, so a trace without one
reports byte-identically to today (tests 01-12, and `track_run.py`, are
untouched by construction).

**`--journal-gate`** computes §5's terms over one key -- *(superseded: the key
is the one with the most accepted prints in the window, ties to the one seen
most recently; see "Final state")*, and reports each with its value and its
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
`accepted` 0, `refused.not_one_tick` 2 *(superseded: with the capture's first
print always refused, the test now pins `no_divisor_tick` 1 and
`not_one_tick` `len(drains) - 1` = 1; see "Final state")*, the series present
with `n` 0 and `median` null (an empty series is null, never a zero), report
exit 0, and `--journal-gate` exit 2 with a message naming the census refusal.
The control in the same test is the same 12 ticks with a print on **every**
tick: 12 accepted, `n` 12, median 79700 *(superseded: 11 accepted, `n` 11 --
the first print of a capture has no divisor; median 79700 unchanged)* -- so the
fixture, not the scanner, decides.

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

---

# Production round: the parser, `production-ready`

RED was confirmed twice by the orchestrator: at `d75d4370` (2 failures, 1
error, of which test 13 was the setup failure recorded above) and at
`a7102520` (1 failure + 2 errors, all three the intended ones --
`review-gates/t008d/red-tests-only-corrected.log`).

Two files change: `scripts/frame_budget.py` (the parser and the gate) and
`tests/test_frame_budget.py` (one control added to test 13, in this commit
because it can only be measured once a census line parses at all -- see "A
census line moves nothing else" below). No Rust, no runtime counter, no
`track_run.py`: `parse_trace` returns two extra keys (`census`, `traffic`) and
`track_run.py` reads `report`, `frames`, `world` and `world_scope`, all still
there.

## What was added, in the file's own terms

- `CENSUS_HEAD_RE`, `CENSUS_COPY_RE`, `PRE_JOIN_PIECES_RE`, `TRAFFIC_COPY_RE`.
  Both copy patterns are unanchored because the tracing prefix precedes the two
  leading spaces of the message; the key plus its unit word (`pieces,` /
  `MB up in`) is what keeps them apart.
- `census_head_values` / `census_copy_values`: the line's terms, keyed as the
  report stores them.
- In `parse_trace`: the head starts a print (`span` = clock lines since the
  previous print), a copy line joins the print printed on the line before it,
  and a copy with no head becomes a print of `span` 0; the card-clock branch
  counts `meter_ticks` and `ticks_since_census`. After the loop, each print is
  accepted iff `span == 1`, else counted (`no_divisor_tick` / `not_one_tick`)
  and dropped.
- The series: `card.census.<term>[per_frame.last30]` for the head and
  `card.census.<term>[per_frame.last30.<key>]` for each copy, `per_frame` true,
  `tick_samples` `[1] * n`, present whenever the trace printed a census line
  (so a fully refused census is an empty series, not a missing one).
- `trace.census` = `{ticks, accepted, refused{...}, keys}`, added only when a
  census line was printed.
- `low_percentile`, `metric_median`, `gate_term`, `journal_gate`,
  `journal_gate_text`, and `--journal-gate` (one trace; two is a usage error).

## A census line moves nothing else

The orchestrator asked for the byte-identity claim to be measured rather than
asserted. Test 13 now builds the same trace twice -- two clock lines, one FPS
line, one CARD_STATS line -- and inserts a census print after each clock line
in the second. It then requires: every non-`card.census.` metric equal between
the two; the census-free trace's `trace` key set exactly
`{path, sha256, fps_samples, clock_samples, dropped_before_first_fps}`; the two
trace blocks equal once `path`, `sha256` and the census block are set aside;
and the census-free text report to contain neither `census` nor
`journal gate`. That is the measurable form of "a census-free trace reports
exactly what it did before": the fields it does not print cannot appear, and a
census line cannot move a number it is not part of.

## Decisions the tests did not pin (all recorded here, none of them a test edit)

1. **A copy's `covered` is `cs + ps`.** The copy line prints no covered count,
   only the split, and `cardcensus` guarantees the halves sum to it (a covered
   piece is counted under the stage that declared it and nothing else is
   counted). The head line's `covered` is read directly. Every fixture's
   `cs + ps` equals the `covered` it was built from, so the derived value and
   the intended one coincide everywhere the tests look.
2. **Which aggregates are medians and which are pooled.** P, T and M are
   medians of their series; D is the median of the per-tick `covered/declared`
   and d_p10 is `sorted[int(0.1*(n-1))]` of the same values (the contract text
   pins both); U, the compute share and the pixel share are **pooled** over the
   accepted ticks (`sum / sum`) because §5 asks what share of the key's pieces
   cannot be named, not what a typical tick looks like; F is the median over
   the traffic blocks of `fetched MB * 1e6 / 65536`.
3. **The gate's key is the first key in first-seen order among accepted
   prints** -- *(superseded: the key is the one with the most accepted prints
   in the window, ties to the one seen most recently, and only then to the first
   seen; see "Final state")*.
4. **`keys` lists keys from accepted prints only**, so a fully refused census
   reports `keys: []` beside `accepted: 0` rather than naming copies it never
   used.
5. **An orphan copy line is `no_divisor_tick`.** A copy with no head line
   printed before it has no print and no tick, which is that reason and not a
   parse failure.
6. **A census line counts as telemetry for the "no samples" guard**, so a trace
   carrying only census lines parses (exit 0) instead of being refused as
   unreadable. The gate still refuses it when T or traffic is missing.
7. **`p_t` reports `value: null` when T is 0** -- the ratio does not exist, and
   the term fails rather than passing on an infinite one.
8. **Census lines are not scoped to world draws.** They carry no draws count,
   so every accepted tick counts; the world scope still decides `frame_ms` and
   the workload gate exactly as before.

## The gate, and what to expect

    python -I tests/test_frame_budget.py        # 16 tests

Expected: **Ran 16 tests, OK**. The GO fixture's report carries
`journal_gate` = `{"verdict": "GO", "key": "0x88af0000+0xae00000",
"failed": [], "samples": {"p": 79700, "t": 100000, "f": 10.0708…,
"f_pieces_window": 10, "d": 0.98, "d_p10": 0.98, "u": 0.0125, "m": 353,
"compute_share": 0.99872, "pixel_share": 0.00128}, "terms": {…}}` with all
eight terms `ok`. Flipping D to 0.5875 gives `"verdict": "STOP"`,
`"failed": ["d"]`, and text mode prints `journal gate: STOP (key …)` with
`D >= 0.60: value=0.5875 threshold=0.6 FAILED`. Each of the seven other
controls stops on its own term and nothing else; the three refusal fixtures
exit 2 naming `census`, `traffic` and `fetched` respectively, and the same
trace without `--journal-gate` exits 0 with no `journal_gate` key.

Naming note: the brief described the copy series as `card.census.<term>.<key>`;
the tests and the implementation put the key in the **scope**,
`card.census.<term>[per_frame.last30.<key>]`, which is the file's existing
`<name>[<scope>]` convention and what `metric()` and every other series use.
The difference is punctuation only; the tests are the contract, so the scope
form is what shipped.

Not measured here: nothing was run. The four wiring risks a reader should
expect the gate to settle are the census regex against the recorded sample (the
fixture builders reproduce it character for character), the `covered = cs + ps`
derivation, the gate's aggregation choices, and the leakage control.

## Gate result at `c0c77102`: three failures, one production defect

`python -I tests/test_frame_budget.py` gave **Ran 15 tests, FAILED
(failures=3)** (`review-gates/t008d/green-test_frame_budget.log`); the other
three gate files passed (track_run 24 OK, i18n 9 OK, ci_registration 14 OK).
All three failed the same way, and not on an assertion:

    File "scripts/frame_budget.py", line 298, in parse_trace
        "head": census_head_values(match),
    File "scripts/frame_budget.py", line 224, in census_head_values
        return {term: int(match.group(term)) for term in CENSUS_HEAD_TERMS}
    IndexError: no such group

`CENSUS_HEAD_TERMS` names the report term `marks_pixel_unbounded`; the regex's
group for that number is `marks_unbounded`, because the line says "pixel
unbounded". The generic accessor assumed one name for both, and it was the only
mismatch between the tuple and the groups. Fixed in the accessor, as briefed,
with a one-entry translation table -- the term tuple and the report key are
untouched, because `marks_pixel_unbounded` is what the tests pin and it is the
clearer of the two names (a copy's `marks_unbounded` is the `+gfx` flag, a
different number):

    CENSUS_HEAD_GROUPS = {"marks_pixel_unbounded": "marks_unbounded"}

    def census_head_values(match):
        return {term: int(match.group(CENSUS_HEAD_GROUPS.get(term, term)))
                for term in CENSUS_HEAD_TERMS}

Lesson: a term table shared by a regex and a report is only as good as the
guarantee that each term is also a group; nothing asserted that the two lists
agreed, and the guard that did catch it was the accessor raising. The three
tests did their job -- they failed as one crash instead of three silent zeros.

## T008c's label change, accepted before it merges

T008c renames the fourth fallback label from `not compared` to `no twin` (the
change that makes a NO_TWIN piece countable as `U` rather than an ordinary
skip). Both census patterns now accept either spelling through one constant:

    FALLBACK_LABELS = r"(?:not compared|no twin)"

so a trace recorded before T008c and one recorded after both parse, and only
the wording moved. The stored term stays **`not_compared`**: it names the
bucket (`Why::Whole` -- a piece the compare does not pay for, fetched whole or
with no "before" side) and not the line's wording. Renaming it would move every
`card.census.not_compared[...]` key and every reader of the report for a
presentation change, and T008b's own note argues for one name per number, not
one name per edition. A third wording would need one more alternative in
`FALLBACK_LABELS` and nothing else; the acceptance is exact, not fuzzy, so an
unknown label fails loudly instead of being guessed into the bucket.

New test, `test_16_a_fallback_label_is_not_the_series_name`: the gate fixture
built twice, once with each spelling, asserting the bucket's series (head and
copy), the whole metric set, the `trace.census` block and the `journal_gate`
answer are identical, and that the old spelling still carries its 300 pieces.
A label change that dropped, merged or double-counted the bucket fails it, and
so does one that renames the stored term.

Expected at that head: `python -I tests/test_frame_budget.py` -> **Ran 16
tests, OK**. Measured: 3 failures -- the resolver bug below, not the label.

## Gate result at `26a34c4e`: one resolver bug, one test that looked too wide

`python -I tests/test_frame_budget.py` -> **Ran 16 tests, FAILED (failures=3)**
(`review-gates/t008d/green-26a34c4e.log`); test_13, test_15 and test_16. The
other three gate files stayed at 24 / 9 / 14. The accessor fix measured clean;
the label work was never reached, which is why it had no verdict of its own.

**1. `metric_median` could not find a short series (production).**
`scoped_key` puts the count *inside* the brackets --
`card.pieces_compared[per_frame.last30(n=1)]` -- and the resolver searched for
a prefix built from the whole name, `...[per_frame.last30](`, with the bracket
in the middle of it. That can never match, so every lookup of a series shorter
than its window returned `None`: test_15 and test_16 died at T with "no
card.pieces_compared samples" while the trace plainly carried the line, and U,
D, p10 and every census term would have gone the same way. Fixed in the
resolver, not at the call site:

    def metric_median(metrics, name):
        exact = metrics.get(name)
        if exact is not None:
            return exact["median"]
        stem = name[:-1] if name.endswith("]") else name
        for key, record in metrics.items():
            if key.startswith(stem + "(") and key.endswith("]"):
                return record["median"]
        return None

The `endswith("]")` keeps the match to whole keys rather than to a name that
merely shares a prefix.

**The shape that hid it**: every fixture in this file is short (1-3 samples) and
every production run is long (30+), so the *suffix* branch was the only branch
the tests exercised, and the exact branch was the only one production would have
taken. Both were wrong in opposite directions, and the gate caught the pair.
`test_17_a_short_series_still_resolves` pins it from the short side for good: a
one-tick fixture and a three-tick one must produce identical `samples` and
`terms`, `T` must be found under the `(n=1)` label, and the label assertions
require the fixture to actually carry `(n=1)`. A resolver that needs 30 samples
fails it, and so does one that only handles a full window.

**2. test_13 asserted the word, not the series (test).** `assertNotIn("census",
quiet_text.stdout)` matched the trace's own path (`.../census-quiet-text.log`)
that the report prints on its first line. It now asserts the absence of
`card.census.` and of `census per frame` -- the series and the line -- and of
`journal gate`, with a comment saying why the path is not the thing to look
for. The report is unchanged: it is right to name its input.

**3. test_16, re-checked rather than assumed.** It was blocked by (1) and never
reached its label assertions. It now also requires both spellings to print the
same `not_compared` lines in text mode, so a rename that leaked into the report's
own wording fails as well as one that moved a number.

Expected now: `python -I tests/test_frame_budget.py` -> **Ran 17 tests, OK**
(the sixteen above plus `test_17_a_short_series_still_resolves`).

## Fresh-context verdict at `e21d0b7e`: FAIL, three substantive

All three could make the gate say GO where section 5 says STOP, which is the
only failure mode this ticket cannot ship with. Fixed here, with the three
special STOPs implemented rather than the claims weakened.

### S1 -- section 5's special STOPs were not implemented

`journal_gate` checked the eight numeric terms and never read a copy's
`declarations` or `marks_unbounded`, both of which it already parsed. Three
terms are now part of `GATE_TERMS`, each a term like any other -- `{term,
value, threshold, ok}`, its id in `failed` -- so a special STOP names itself as
plainly as a numeric one (`journal_gate: STOP ... / failed: joined`):

- **`joined`** -- "declarations > 1 (a joined copy has nothing to remove)":
  `value` is the key's median `declarations` over the window, `ok` is `> 1`.
  A copy already joined has nothing for a journal to remove.
- **`workload`** -- "a printed copy declares >= 1 MiB per declaration": `value`
  is the largest `pieces * 65536 / declarations` over every copy in the window,
  `ok` is `>= 1.0` MiB. Nothing that big on any copy means the run is not the
  workload.
- **`pixel_only`** -- "covered pieces are not pixel-only (pixel marks are
  unbounded)": `value` is the compute share of the key's covered pieces, `ok` is
  `> 0` **and** the key's `marks_unbounded` is 0. Coverage from pixel stages
  with no marks ceiling removes pieces whose cost cannot be bounded.

The GO fixture was dishonest under (i): it declared one declaration. `GATE_TICK`
now carries `declarations: 29`, which is 180.8 MB a declaration -- a copy with
something left to join and a workload that passes (ii) -- and the copy/head
fixtures print it. Three controls, one per special case: `declarations=1`;
200 declarations of 0.65 MB with P and T scaled so nothing else fails; and a
key covered entirely by a pixel stage with `+gfx`. `pixel_only` names the same
fact as `m_compute` from the other side (no compute-declared coverage), so that
control asserts both ids and says why; the other two fail alone.

### S2 -- a capture's first print could be accepted as one tick

`ticks_since_census` started at 0, so a capture beginning one tick before a
five-second boundary had a first print whose "span" was 1: a five-tick drain
read as one sample, P inflated five-fold, and the gate needed only that one
sample to answer. The counter now starts at `None` and the first print is
refused as `no_divisor_tick` (nothing fixes its divisor; the healthy every-tick
case loses exactly that one print and keeps its rate). The exact fixture is in
test 14: a clock, a five-second block, four clocks, another print -- accepted 0,
gate exit 2.

### S3 -- P, M, D and U came from every tick while T came from the last 30

The report prints `per_frame.last30`; the gate averaged every accepted tick. On
a run longer than thirty ticks the gate's P and the P printed above it were
different numbers, and P and T were different populations. `parse_trace` now
publishes the window it prints (`census["window"]`: the last 30 accepted ticks,
per head term and per copy term), and every gate input -- P, D, d_p10, U, M,
the compute and pixel shares, declarations, the per-declaration size and the
window itself -- is read from it; T and F take their own last 30 samples. A gate
that averaged all sixty ticks would answer 55000 where the line says 10000.

### The cosmetics

- **C1** the fixtures print the clock before the census, while the host prints
  the census first. test 13 builds the same ticks both ways and requires the
  same block and the same numbers; the rule counts the clocks *between* prints,
  which is why order does not matter.
- **C2** `metric_median`'s un-suffixed branch -- the one every production run
  takes -- had no fixture. test 17 now runs 31 ticks with a CARD_STATS line on
  each, so both the census and T series have exactly thirty samples and are
  stored without `(n=K)`; it asserts the exact keys and that the answer matches
  the one-sample run.
- **C3** `d_p10` was only tested at a length where the formula equals `min()`.
  test 18 puts one low tick among eleven accepted: the formula says 0.98
  (`sorted[int(0.1*10)]`), `min()` would say 0.45 and stop a run that section 5
  passes.
- **C4** no fixture sat exactly on a bound. test 15 now pins D = 0.60 and
  U = 0.25 as GO -- the text says `>=` and `<=`, so a stray `>` fails.
- **C5** a copy line the pattern could not read was dropped uncounted.
  `CENSUS_COPY_MAYBE_RE` catches a line shaped like a copy but unreadable, and
  the whole print is refused (`unreadable_copy`) rather than answering for a
  lighter key: a copy missing from a tick would make that tick look like less
  work than it was. test 13 corrupts one number and requires the print's good
  copy to appear nowhere.
- **C6** an all-refused census with no other telemetry hit the "no complete FPS
  or telemetry samples" guard and exited 2, contradicting the docstring's "still
  reports". The guard now also requires that no census line was printed at all,
  so the refusal is reportable data (exit 0, empty series) and only
  `--journal-gate` refuses it, naming the census. test 13 pins both.
- **C7** the F provenance sentence claimed section 5's "about 24 pieces" as its
  source; that 24 came from the *up* side (1.55 MB / 64 KiB) and run91's fetched
  side is `0.00 MB in 0`. The contract now says so, and the gate's text prints
  the consequence: F = 0 makes `p_f` vacuous, so P and P/T must be read beside
  it.
- **C8** `track_run.py` copies `report["trace"]` into a schema-2 record, so a
  census trace adds `trace.census` without a version bump. Recorded as a
  decision, not a change: the tracker is untouched, `validate_record` checks
  required keys and tolerates extras, and a consumer that wants the block reads
  it by name. A schema-3 bump would be a separate ticket if the block ever
  becomes load-bearing for the store.
- **C9** `marks_unbounded` now has a consumer (S1 iii). `pre_join_pieces` still
  has none in the gate: it is stored because the copy line prints it and the
  report is a faithful reading of the line, and nothing in section 5 reads it.
- **C10** no change: the copy series' punctuation is documented and consistent.

Expected now: `python -I tests/test_frame_budget.py` -> **Ran 18 tests, OK**
(the seventeen above plus `test_18_the_gate_reads_the_window_the_report_prints`).

## Second verdict at `7a5e9d5f`: PASS WITH NOTES

S1, S2 and S3 closed in the dangerous direction; each special case was probed
and the verifier could not build an input that returns GO where section 5 says
STOP. One defect survived, in the safe direction -- a STOP on a run section 5
permits, which spends the mechanism's only gate on a false alarm -- plus seven
notes and a logging nit.

### N1 -- `pixel_only` judged `+gfx`, which section 5 permits

The term was `compute_share > 0 and marks_unbounded == 0`. `+gfx` prints when
*any* pixel-stage pending mark exists (`cardcensus.rs:513`, from
`pending.unbounded`), so a key at 99.5% compute-covered with a trace of pixel
coverage stopped: `pixel_only`, with all eight numeric terms holding, while
`m_compute`'s own bound (pixel share <= 0.20) passed. The measured case was
`cs 78000 / ps 400` with `marks<=353+gfx`, STOP; without `+gfx`, GO.

The term is now the share alone -- `compute_share > 0`, which is exactly
"coverage from pixel stages only", section 5's words -- and `marks_unbounded`
is reported as a sample and stated in the term's detail, never judged:

    elif term_id == "pixel_only":
        record = gate_term(
            name, compute_share, 0.0, compute_share > 0.0,
            "compute share %.4f, pixel share %.4f, marks unbounded %d"
            % (compute_share, pixel_share, marks_unbounded))

`m_compute` keeps the 80/20 split, which is the term section 5 gives that job
to. Two new tests: `test_19_a_pixel_share_does_not_stop_a_compute_covered_key`
(99.5% compute, `+gfx` present -> GO, and the text states the flag it read) and
`test_20_pixel_only_coverage_stops_the_gate` (`cs 0 / ps 78400` -> STOP
`m_compute, pixel_only`). **N6**: the old control set `covered_compute=0`
alongside `marks_unbounded=1`, so deleting the clause passed all 18 tests --
test 19 is the fixture that can see the deletion, and it is the only one that
puts a compute-covered key beside `+gfx`.

### N2 -- the record now states what it read

`pixel_only` printed `value=0.9949 threshold=0.0 FAILED` in both the GO and the
STOP run, and `marks_unbounded` appeared nowhere in text mode. `gate_term` now
takes an optional `detail`, and `journal_gate_text` prints it in parentheses
beside the value, so a STOP traces to the numbers judged:

    compute share of covered > 0 (coverage is not pixel-only): value=0.9949
    threshold=0.0 holds (compute share 0.9949, pixel share 0.0051, marks unbounded 1)

*(Superseded twice: the `+gfx` clause this example justified was removed in the
next round, and `number_text` prints the full float -- `value=0.9948979591836735`
-- not four places. See "Final state".)*

### N3 -- the key, and how many ticks it saw

`window["keys"][0]` was the first key ever accepted, whose window series could
be short while the run moved on. The gate now takes the key with the most
accepted prints in the window, and text mode prints `ticks=` in the samples line
and says which key the answer is for. *(Corrected in the closing round: ties go
to the key seen most recently, not to the first seen -- see "Final state".)*

### N4 -- `f_pieces_window` from the same window

It medianed every traffic record while `F` used the window. Both now read
`records[-CENSUS_WINDOW:]`.

### N5 -- the head/copy cross-check

A print's lines must agree: more copy lines than the head counted, or a copy
declaring more than the tick's whole, is a print this parser does not
understand. It is refused as `inconsistent` -- a fourth refusal reason, named in
`trace.census.refused` and in the gate's own refusal -- rather than standing in
for a sounder sample. Both are checked before the print is accepted.

### N7 -- an unknown term id fails closed

The `else:` made any future id behave as `pixel_only`. It is now
`elif term_id == "pixel_only"`, and an id with no rule raises `ReportError`
(exit 2, naming the id) instead of inheriting a term's rule.

### N8 -- gates are recorded by head

Every gate log under `run-dirs/review-gates/t008d/` and the head it measured:

| log | head | result |
|---|---|---|
| `red-tests-only.log` | `d75d4370` | 15 tests: 2 failures + 1 error; test 13 was a setup failure (fixture had no sample the parser read) |
| `red-tests-only-corrected.log` | `a7102520` | 15 tests: 1 failure + 2 errors, the intended RED |
| `green-test_frame_budget.log` | `c0c77102` | 15 tests: 3 failures, `IndexError: no such group` in the head accessor |
| `green-26a34c4e.log` | `26a34c4e` | 16 tests: 3 failures, the `(n=K)` resolver and test 13's word-wide assertion |
| `green-e21d0b7e.log` | `e21d0b7e` | 17 tests: **OK** (the gate was green here; the S1-S3 findings came from a review of the same head, not from this run) |
| `green-7a5e9d5f.log` | `7a5e9d5f` | 18 tests: **OK** (green; N1-N8 came from a review of the same head) |
| `green-e998b61b.log` | `e998b61b` | 20 tests: **OK** (green; the six closing notes came from a review of the same head) |
| `green-test_track_run.log` | -- | 24 tests: OK |
| `green-test_i18n_index.log` | -- | 9 tests: OK |
| `green-test_ci_registration.log` | -- | 14 tests: OK |
| `green-<this head>.log` | this head | not yet run; expected **21 tests, OK** |

The three per-file logs carry no head either, and their files do not change with
this ticket, so they are head-independent within the lane. A review verdict and
a gate are separate documents: a green gate at a head says the tests pass, not
that the design is accepted, which is why `e21d0b7e`, `7a5e9d5f` and
`e998b61b` each read green here and then drew findings from a review.

Convention from here: a gate log is named `green-<head>.log` / `red-<head>.log`
so the file and the commit it measured cannot separate.

Expected now: `python -I tests/test_frame_budget.py` -> **Ran 21 tests, OK**
(the twenty above plus `test_21_the_census_lines_must_agree_and_name_a_copy`).

## Final state

The contract the shipped `scripts/frame_budget.py` implements, where any earlier
section of this log disagrees with it:

- **Refusals.** `trace.census.refused` has four reasons and only these:
  `no_divisor_tick` (the capture's first print, or two prints in one tick),
  `not_one_tick` (two or more meter ticks between prints), `unreadable_copy` (a
  copy line the pattern cannot read -- its whole print is refused) and
  `inconsistent` (more copy lines than the head counted, or a copy declaring
  more than the tick's whole). A refused print is counted and dropped, never
  rescaled.
- **The window.** The head terms are the last 30 accepted ticks. A key's terms
  are that key's **own** last 30 appearances, which can be fewer: a copy that
  left the top eight for part of the run has a shorter series, and its window
  is the tail of its own appearances, not the run's last 30 ticks. T and F take
  their own last 30 samples. A run longer than the window therefore answers and
  prints from one population per series, which is what section 5 needs; the
  head's population and a key's population need not be the same ticks, and the
  text says so.
- **The key.** The one with the most accepted prints in its own window; ties go
  to the one seen **most recently** (it describes the run's later state), and
  only then to the first seen (the heaviest of the first tick). `samples.ticks`
  prints how many the answered key had, and text mode states the rule.
- **The terms.** Eight numeric (`d`, `u`, `p_f`, `p_floor`, `p_t`, `m`,
  `m_compute`, `d_p10`) and three special STOPs (`joined`, `workload`,
  `pixel_only`). Bounds are inclusive. `pixel_only` judges the compute share
  alone -- `> 0` -- and reports `marks_unbounded` and the pixel share as a
  sample and a detail; `+gfx` is not a condition, because section 5 permits a
  pixel share up to 0.20 and `m_compute` enforces exactly that.
- **Failures closed.** An unknown term id raises instead of inheriting a rule;
  every gate input resolves through the `(n=K)` label or its absence; text mode
  prints `ticks`, every term with its value and bound, the detail of a term that
  reads more than one number, and the `F = 0` caveat.

## Integration (orchestrator, 2026-12-03)

Merged into master at `5a55f662` (`merge: T008d's census report and journal gate
into master`), after three verdicts: FAIL (the §5 special STOPs were missing and
the lane's own GO fixture was `declarations == 1`; a capture's first print could
be accepted with no divisor; P/M/D/U spanned the whole run while T was last-30),
PASS WITH NOTES (those closed in the dangerous direction; `pixel_only`
over-refused on a trace of pixel coverage), PASS WITH NOTES (cosmetic only). The
substantive corrections and the cosmetic pass are each their own commit; the
last was `c706754f`.

Measured at the merged head: `python -I tests/test_frame_budget.py` → 21 tests
OK; `test_track_run` 24, `test_i18n_index` 9, `test_ci_registration` 14 OK;
`python -m compileall` clean. No Rust file is in the diff, so the victory-gpu
serial is unaffected by this merge; T008c's merged-master serial (602/2/43) is
the standing baseline. The gate reads both fallback labels (`not compared` and
T008c's `no twin`), so the two tickets can merge in either order. The gate's
first real run (run107) is not built or queued.
