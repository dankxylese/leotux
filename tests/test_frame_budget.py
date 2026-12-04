"""Black-box contract tests for scripts/frame_budget.py (T001 phase 1: RED).

The report tool does not exist yet. These tests are written first and drive the
implementation; every positive test fails at RED with a subprocess return code of
2 (`python -I scripts/frame_budget.py ...` cannot open the file), which is the
intended behavioural failure, not an import or setup error. Negative tests assert
strings that only a real implementation prints, so they fail at RED too instead of
passing vacuously on "can't open file".

CLI contract under test (single source of truth for the implementation)
----------------------------------------------------------------------
  python -I scripts/frame_budget.py TRACE --json
  python -I scripts/frame_budget.py OLD NEW --json
  python -I scripts/frame_budget.py TRACE [--world-draws N] [--require-world]
  python -I scripts/frame_budget.py TRACE --journal-gate
  exit 0  report produced (a STOP verdict is a finding, not an error)
  exit 2  unusable input: no recognized frame or telemetry samples at all, or
          --require-world on a menu-only trace (no sample reaches the draws floor),
          or --journal-gate on a trace whose inputs cannot settle the gate

Single-trace JSON: {"trace": {...}, "metrics": {"<name>[<scope>]": {...}}}
  trace:  {"path", "sha256", "fps_samples", "clock_samples",
           "dropped_before_first_fps"}
  frame metrics carry {"n", "median", "p90", "fps_median"}; every other metric
  carries {"n", "median"}; an empty series is {"n": 0, "median": null, ...} and
  never a fabricated 0.0.
  Metric keys are "<name>[<scope>]". When a trailing window is shorter than the
  window asked for, the label carries the real count: "<name>[<scope>(n=K)]".
  The accessor below accepts either form, so the suffix convention is the only
  punctuation these tests do not pin.

Two-trace JSON: {"reports": {"old": <single-trace object>, "new": ...},
                 "comparison": {"deltas": {...}, "workload": {...},
                                "verdict": "matched-workload" | ...}}
  deltas: one entry per compared metric under the same "<name>[<scope>]" key,
  each {"old", "new", "delta"} where delta = new - old. Only per-frame series
  are compared: a metric whose record says "per_frame": false is omitted from
  deltas and from workload, so a five-second drain can never be read as a
  change or move a verdict.
  workload: {"world_n": {"old", "new"}, then "draws", "submissions",
  "title_copies", "checked_mb", each {"old", "new", "ratio"}}.
  verdict: "matched-workload" only when both sides' world n >= 5 and every ratio
  is within 0.8..1.25 inclusive; otherwise "inconclusive-workload".
  A comparison always reports facts and never claims an improvement (the text
  output must not contain "improvement", "win", "better" or "faster"); there is
  no special exit code for a workload mismatch — both exit 0.

Scopes (exact names):
  frame_ms[all]                            every frame sample, file order
  frame_ms[world.draws>=500]               draws >= --world-draws (default 500)
  gpu_busy_ms[paired.latest_fps.all]       log-order join, see below
  gpu_busy_ms[paired.latest_fps.last20]    last 20 pairs
  submit.<term>[last30]                    writes_under_flights_ms, card_copies_ms,
                                           planning_ms; submitting thread only
  guard.<term>[all_threads.last30]         protect_change_ms, guard_wait_ms,
                                           blocks_readonly
  workload.<term>[last30]                  submissions, title_copies,
                                           title_copies_mb, checked_mb, guard_faults
  compare.<term>[drained.last30]           whole_pieces, whole_mb, precise_pieces,
                                           precise_mb — NOT per frame, see below
  card.pieces_compared[per_frame.last30]   the every-tick CARD_STATS drain, per frame

  compare.<term>[drained.last30]
      The printed totals verbatim, in file order: never rescaled. The record
      carries "per_frame": false and "drain_frame_samples": [K, ...], the
      number of meter lines each drain covered, measured in the trace (0 when
      two drains are adjacent). Its text-mode line must say "not per frame" on
      that line, so a reader cannot take the number for a rate. The series is
      omitted from `deltas` and from `workload`; it never moves a verdict.
      Anything rederived from a historical compare.whole_* value (a share of
      frame time, a percentage, a keep/revert verdict) is not evidence.
  card.pieces_compared[per_frame.last30]
      From the "host copies in the card's memory: ... per frame:
      ... pieces compared on the card, ..." line (CARD_STATS), which the host
      drains on every meter tick but prints only on the five-second line:
      the only per-frame compare basis in the report. "per_frame": true. The
      printed sample is real, but a stall in one of the other four seconds is
      invisible in this series; clock_samples records the full tick coverage.

Cadence (T036, pinned): the host drains CARD_KINDS ("card compare by
declaration") only on its five-second line, and divides that total by the
frames of the last ~1 s meter line. The four numbers on that line are therefore
totals over a measured, variable number of meter lines, divided by one line's
frame count (one line may be a 3-frame stall), so they are not rates and no
fixed divisor -- 5, or 5 s / 1 s, or the run's mean fps -- recovers the
per-frame value. The reference traces under run-dirs/ show 3-5 lines per
completed drain; adjacent drains measure 0. Neither is a hard bound in either
direction.

Card census (T008d, pinned): the host prints "card census per frame: ..." once
per meter interval -- the tick whose own frames divide it -- followed by one
line per copy (at most eight, heaviest by declared pieces), each keyed
"0x..+0x.." in traffic's own form. It is the per-frame view of what the compare
pays for, per key, which the declaration block cannot give (T036).

  card.census.<term>[per_frame.last30]         the frame-wide ("head") line
  card.census.<term>[per_frame.last30.<key>]   one copy's line
      "per_frame": true. Head terms: copies, declarations, declared, compared,
      covered, marks, marks_compute, marks_pixel_unbounded, unknown_view,
      unknown_stage, other_class, not_compared. Copy terms: pieces,
      declarations, compared, picked, covered, covered_compute (cs),
      covered_pixel (ps), marks, marks_unbounded (+gfx prints 1, else 0),
      pre_join, pre_join_pieces, unknown_view, unknown_stage, other_class,
      not_compared. Counts as printed (already divided by the tick's frames);
      nothing is rescaled. Each record carries "tick_samples": [1, ...], the
      meter ticks its sample drained over, measured in the trace.

  The fallback's fourth bucket is printed "not compared" in every trace
  recorded before T008c and "no twin" in the ones after it; both spellings
  parse to the stored term `not_compared`, which names the bucket (a piece the
  compare does not pay for) and not the wording, so an older trace stays
  readable and a label cannot move a number.

  A census line is a sample only when it is one tick's drain, and the trace
  proves that by cadence: the card-clock line prints on every meter tick, so a
  census line with exactly one clock line since the previous census print
  drained exactly one tick. The order does not matter -- the host prints the
  census before its own clock line -- because the count is of the clocks
  *between* prints. Anything else is refused, never divided into shape: the
  first print of a capture has no previous print to fix its divisor and is
  refused (a capture that begins inside a five-second block would otherwise
  read five ticks as one), two prints in one tick cover no tick of their own,
  and two or more clocks is "not one meter tick" (a print moved into the
  five-second block accumulates a multi-tick count and divides it by one
  tick's frames -- T036's bug, inflated by the drain's width). A copy line the
  pattern cannot read refuses its whole print instead of being dropped, so a
  tick cannot answer for a lighter key than it had; and a print whose lines
  disagree with each other (more copies than the head counted, or a copy
  declaring more than the tick's whole) is refused as `inconsistent`.
      trace.census = {"ticks", "accepted",
                      "refused": {"no_divisor_tick", "not_one_tick",
                                  "unreadable_copy", "inconsistent"}, "keys"}
  present only when the trace carries a census line at all, so a trace without
  one reports exactly what it did before. A trace whose every census line is
  refused still reports (exit 0) with an empty series (n 0, median null): the
  refusal is data, and only --journal-gate refuses to answer (exit 2) without
  an accepted sample.

Journal gate (--journal-gate, pinned): answers T008/T007's question from one
run -- would a dword journal undercut the compare? -- over one key, the one with
the most accepted prints in the window (ties to the one seen most recently),
with the terms of run-dirs/fleet/t008-findings.md section 5:

  d         D >= 0.60        the key's covered pieces / its declared pieces
  u         U <= 0.25        (unknown view + unknown stage) / declared
  p_f       P >= 10 * F      P / F
  p_floor   P >= 1024        P
  p_t       P / T >= 0.25    P / T
  m         M <= P / 4       M / (P / 4)
  m_compute compute share of covered >= 0.80 and pixel share <= 0.20
  d_p10     D p10 >= 0.50    10th percentile of the key's per-tick D
  joined    declarations > 1  a copy already joined has nothing to remove
  workload  >= 1 MiB per declaration on some printed copy (else: not the
            workload)
  pixel_only compute share of covered > 0: coverage from pixel stages only is
            what section 5 stops on. `+gfx` (marks unbounded) is reported in
            the record's detail and the samples, never judged by this term --
            it prints when any pixel pending exists at all, and section 5
            permits a pixel share up to 0.20, which m_compute enforces

  The last three are section 5's special STOPs; each is a term like any other,
  so a STOP names it. Bounds are inclusive: D = 0.60 and U = 0.25 hold.
  Every input is read from the window the report prints, so a run longer than
  the window cannot answer from one population and print another: the head
  terms are the last 30 accepted ticks, a key's terms are that key's own last
  30 appearances (a copy that left the top eight for a while has fewer), and T
  and F take their own last 30 samples. `samples.ticks` says how many the
  answered key had.
  T is the one population that drops samples before it windows. A CARD_STATS
  sample of 0 pieces compared on the card is not a measurement of the compare
  rate: it is the menu or a load, where the card is not comparing yet (run109:
  ten such samples before the world and seven world values 4,938-47,495 with a
  median of 44,698 against P = 44,563 -- the all-sample median was 0, so P/T
  failed on the population and never on the game). So T = the median of the
  last 30 **nonzero** samples; the count discarded is carried as
  `samples.t_dropped` and printed beside the value
  (`t=44698 (nonzero median, 10 zero samples dropped)`). A trace in which every
  sample is 0 refuses (exit 2, naming `pieces compared on the card`): no
  nonzero sample exists, and T is not 0. The report's own
  `card.pieces_compared[...]` series is untouched -- it still medians every
  sample it holds, zeros included, and prints the same record -- because this
  is one term's population, not the series'.
  P = median key compared pieces/frame (card.census.compared, the key's scope),
  T = median of the nonzero card.pieces_compared samples, M = the key's marks
  ceiling/frame,
  D = median per-tick covered/declared, d_p10 = sorted[int(0.1*(n-1))] of the
  same per-tick values, and F = the key's fetched pieces/frame from the traffic
  line of the same key ("X MB up in A different pieces, Y MB fetched in B, C of
  them both ways"). Traffic divides bytes by the window's frames but prints the
  piece count over the whole window, so F = Y MB * 1e6 / 65536 (the 64 KiB
  piece the count is in) and B is kept as f_pieces_window. Note what that costs
  on run91: its fetched side is 0.00 MB in 0 pieces, so F is 0 and p_f is
  vacuous there -- it holds at any P, and the report says so beside the number.
  Section 5's "F is about 24 pieces" came from the *up* side of that line, not
  the fetched side; the gate uses the fetched side, as section 5 defines it.
  Every term is reported with its value, its threshold and its text, so a STOP
  names what failed and never collapses to a boolean: "journal_gate":
  {"verdict": "GO" | "STOP", "key", "failed": [...], "samples": {...},
   "terms": {"<id>": {"term", "value", "threshold", "ok"}}}. Verdict GO only
  when every term holds. The gate refuses (exit 2, naming the input) instead of
  defaulting: no accepted census sample, no card.pieces_compared at all, no
  nonzero card.pieces_compared sample (every one says 0 pieces compared on the
  card), no traffic line for the key (the traffic block names only its eight
  heaviest, so the key may not be there), or fetched pieces with 0.00 fetched
  MB (the text then cannot settle the per-frame count).

Statistics (pinned): median = statistics.median; p90 = sorted[int(0.9*(n-1))].

GPU join (pinned): one pass in file order keeping the latest preceding frame
sample; every card-clock row pairs with it, busy_ms = frame_ms*busy_pct/100.
Clock rows before the first frame sample are counted in
trace.dropped_before_first_fps and dropped. No timestamp or block join.

Text mode (no --json) must print, verbatim, one line per metric using the scope
labels above, plus these four definition literals:
  "p90 = sorted[int(0.9*(n-1))]"
  "busy_ms = frame_ms*busy_pct/100"
  "pair = latest preceding FPS"
  "drained = per_frame false: totals over meter lines, never a rate"
and is byte-identical between two runs over the same input.

Fixtures are generated inline from literals; no game log is committed and no
file in the repository is read as a trace.
"""

import json
import os
import re
import statistics
import subprocess
import sys
import tempfile
import unittest

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOL = os.path.join(REPO, "scripts", "frame_budget.py")

WORLD_SCOPE = "world.draws>=500"
PAIRED_ALL = "paired.latest_fps.all"
PAIRED_LAST20 = "paired.latest_fps.last20"
DRAINED_SCOPE = "drained.last30"      # over a 5 s drain of meter lines, not a frame
PER_FRAME_SCOPE = "per_frame.last30"  # the every-tick CARD_STATS drain basis

# The recorded run84 frame samples: (fps, ms/frame, draws/frame). Numbers only,
# taken from the documented baseline so the all/world anchors are pinned.
RUN84_FRAMES = [
    ("30.9", "32.4", 7),
    ("30.0", "33.3", 6),
    ("30.0", "33.3", 6),
    ("30.0", "33.3", 6),
    ("30.5", "32.8", 12),
    ("29.9", "33.5", 12),
    ("6.1", "164.3", 682),
    ("12.7", "78.9", 3811),
    ("16.2", "61.8", 1435),
    ("16.1", "62.1", 2887),
    ("15.3", "65.5", 1582),
    ("12.8", "77.9", 3642),
    ("14.3", "70.1", 3629),
    ("15.3", "65.2", 554),
    ("13.2", "75.6", 3187),
    ("13.0", "77.2", 3503),
    ("13.5", "74.2", 3845),
    ("15.5", "64.3", 666),
    ("9.9", "101.2", 3718),
    ("13.8", "72.2", 2858),
    ("12.4", "80.5", 2911),
    ("11.2", "89.0", 3526),
]

REQUIRED_METRICS = [
    ("frame_ms", "all"),
    ("frame_ms", WORLD_SCOPE),
    ("gpu_busy_ms", PAIRED_ALL),
    ("gpu_busy_ms", PAIRED_LAST20),
    ("submit.writes_under_flights_ms", "last30"),
    ("submit.card_copies_ms", "last30"),
    ("submit.planning_ms", "last30"),
    ("guard.protect_change_ms", "all_threads.last30"),
    ("guard.guard_wait_ms", "all_threads.last30"),
    ("guard.blocks_readonly", "all_threads.last30"),
    ("workload.submissions", "last30"),
    ("workload.title_copies", "last30"),
    ("workload.title_copies_mb", "last30"),
    ("workload.checked_mb", "last30"),
    ("workload.guard_faults", "last30"),
    ("compare.whole_pieces", DRAINED_SCOPE),
    ("compare.whole_mb", DRAINED_SCOPE),
    ("compare.precise_pieces", DRAINED_SCOPE),
    ("compare.precise_mb", DRAINED_SCOPE),
    ("card.pieces_compared", PER_FRAME_SCOPE),
]

REQUIRED_TEXT = [
    "frame_ms[all]",
    "frame_ms[world.draws>=500]",
    "gpu_busy_ms[paired.latest_fps.all]",
    "paired.latest_fps.last20",
    "submit.writes_under_flights_ms[",
    "submit.card_copies_ms[",
    "submit.planning_ms[",
    "guard.protect_change_ms[all_threads",
    "guard.guard_wait_ms[all_threads",
    "guard.blocks_readonly[all_threads",
    "workload.submissions[",
    "workload.title_copies[",
    "workload.checked_mb[",
    "workload.guard_faults[",
    "compare.whole_mb[",
    "compare.precise_mb[",
    "card.pieces_compared[",
    "p90 = sorted[int(0.9*(n-1))]",
    "busy_ms = frame_ms*busy_pct/100",
    "pair = latest preceding FPS",
    "drained = per_frame false: totals over meter lines, never a rate",
]

# ------------------------------------------------------------ card census (T008d)
# The key the census and traffic lines both print, in traffic's own form.
CENSUS_KEY = "0x88af0000+0xae00000"
CENSUS_OTHER_KEY = "0x10000+0x200000"

# The terms each census line prints. The head line totals the tick; a copy line
# is one key's share of it. Names are the report's, not the line's wording.
CENSUS_HEAD_TERMS = (
    "copies",
    "declarations",
    "declared",
    "compared",
    "covered",
    "marks",
    "marks_compute",
    "marks_pixel_unbounded",
    "unknown_view",
    "unknown_stage",
    "other_class",
    "not_compared",
)
CENSUS_COPY_TERMS = (
    "pieces",
    "declarations",
    "compared",
    "picked",
    "covered",
    "covered_compute",
    "covered_pixel",
    "marks",
    "marks_unbounded",
    "pre_join",
    "pre_join_pieces",
    "unknown_view",
    "unknown_stage",
    "other_class",
    "not_compared",
)

# section 5's gate: the term, as it is named in the report. Every one of these
# must appear in "journal_gate"; a term that silently disappeared would let a
# run pass on the ones that are left. The last three are section 5's special
# STOPs -- reasons the numeric terms cannot express, each named in `failed`.
GATE_TERMS = {
    "d": "D >= 0.60",
    "u": "U <= 0.25",
    "p_f": "P >= 10 * F",
    "p_floor": "P >= 1024",
    "p_t": "P / T >= 0.25",
    "m": "M <= P / 4",
    "m_compute": "compute share of covered >= 0.80 and pixel share <= 0.20",
    "d_p10": "D p10 >= 0.50",
    "joined": "declarations > 1 (a joined copy has nothing to remove)",
    "workload": "a printed copy declares >= 1 MiB per declaration",
    "pixel_only": "compute share of covered > 0 (coverage is not pixel-only)",
}

# One tick of the census for the gate's key: 78,400 of 80,000 declared pieces
# covered (D 0.98), 1,000 of them an unknown view (U 0.0125), 79,700 compared
# (P), and 353 compute marks a frame (M). Coherent on its own: the four
# fallback buckets plus the covered pieces are the declared pieces, the covered
# split is the covered count, and 29 joined declarations are 180.8 MB each --
# so the GO shape is also a workload and a copy with something left to join,
# which section 5's special STOPs require.
GATE_TICK = {
    "pieces": 80000,
    "declarations": 29,
    "compared": 79700,
    "covered": 78400,
    "covered_compute": 78300,
    "covered_pixel": 100,
    "unknown_view": 1000,
    "unknown_stage": 0,
    "other_class": 300,
    "not_compared": 300,
    "marks": 353,
    "marks_unbounded": 0,
}
# T: the every-tick CARD_STATS compare, and F: the key's fetched pieces a
# frame -- 0.66 MB of 64 KiB pieces is 10.07, so P is 7,900 times F.
GATE_T_PIECES = 100000
GATE_FETCHED_MB = "0.66"
GATE_FETCHED_PIECES = 10

# run109's T population (T008d): ten CARD_STATS samples from the menu, where
# "pieces compared on the card" is 0 because the card is not comparing yet,
# then seven world values spanning 4,938..47,495 with a median of 44,698. Its
# all-sample median is 0, so P/T is null; the gate's T is the median of the
# nonzero samples, which is 44,698 and holds P/T against P = 79,700.
RUN109_MENU_ZEROS = 10
RUN109_WORLD_T = (4938, 21000, 30000, 44698, 45000, 47000, 47495)
RUN109_T_MEDIAN = 44698


def gate_tick(**overrides):
    """One gate fixture tick, ``GATE_TICK`` with ``overrides`` applied."""
    tick = dict(GATE_TICK)
    tick.update(overrides)
    return tick


def census_key_scope(key):
    """The metric scope a copy's census series is stored under."""
    return PER_FRAME_SCOPE + "." + key


# ---------------------------------------------------------------- fixture text

def _stamp(index):
    return "2026-11-30T07:%02d:%02d.%06dZ" % (33 + index // 60, index % 60,
                                              100000 + index)


def _plain(index, target, message):
    return "%s  INFO %s: %s" % (_stamp(index), target, message)


def _colored(index, target, message):
    return (
        "\x1b[2m%s\x1b[0m \x1b[32m INFO\x1b[0m "
        "\x1b[2m%s\x1b[0m\x1b[2m:\x1b[0m %s"
        % (_stamp(index), target, message)
    )


def frame_line(fps, ms, draws, index=0, color=False):
    message = (
        "%s fps, %s ms/frame (1.0 preparing: copies 0.5 ms 1.0 MB, "
        "textures 0.2 ms 0.5 MB; 0.0 on the GPU; 0.0 copying back 0.0 MB), "
        "%d draws/frame, dropped 0 without a host pipeline (0 being made) "
        "and 0 indirect; heap buffers 0.0 passes 0.0 ms" % (fps, ms, draws)
    )
    return (_colored if color else _plain)(index, "victory_gpu::host", message)


def clock_line(queued, busy_pct, idle_behind, index=0):
    message = (
        "the card's clock per frame: nothing of ours queued %s ms "
        "(the card about %d%% busy by this count), %s ms of that while the "
        "submitting thread was working (the card idle behind us), the rest "
        "while the title had not submitted; the submitting thread stood "
        "waiting for the card 0.0 ms" % (queued, busy_pct, idle_behind)
    )
    return _plain(index, "victory_gpu::host", message)


def submit_line(writes, card_copies, planning, index=0):
    message = (
        "preparing per frame, the submitting thread: 0.1 ms asking the write "
        "watch (0.0 of them finding what to ask), %s putting the title's bytes "
        "under flights' writes, 40.0 in the lists' steps (refreshes 20.0 in 2 "
        "flushes of 1, 0 of them known to copy nothing, 1 on several threads, "
        "0.0 one at a time in 0 before shader writes; copies and fills 0.0, "
        "the refreshes before copies among them), 0.0 snapshots, %s for copies "
        "in the card's memory, 0.1 sending the lists (VICTORY_LIGHT_REFRESH is "
        "on); ahead of these 0.0 waiting for the submission lock, %s planning "
        "steps done on the card, 0.0 waiting for flights, 0.0 the heaps' "
        "records and what is swept; at the end 0.0 waiting for the heaps' "
        "records" % (writes, card_copies, planning)
    )
    return _plain(index, "victory_gpu::host", message)


def guard_line(protect_change, guard_wait, blocks, index=0):
    message = (
        "asking about title memory per frame, all threads: 0 kernel askings "
        "over 0 MB (0.0 ms, 0 pages of 4 KiB found written, 0 askings "
        "refused); 0 questions about holes; view ranges: 7 answered by their "
        "bits, 2 by the guards whole, 3 block by block; %d blocks made "
        "read-only, 0 opened by ourselves; %s ms waiting for the guards, %s ms "
        "changing protections; pages taken for the card: 0.0 MB compared, "
        "0.0 MB of them as they were, 0.0 MB to go up in 0 runs"
        % (blocks, guard_wait, protect_change)
    )
    return _plain(index, "victory_gpu::host", message)


def copystat_line(submissions, title_copies, title_mb, checked_mb, guard_faults,
                  index=0):
    message = (
        "copies per frame: %s submissions; %d title copies %s MB; 5 refreshes "
        "177.3 MB, 0 skipped 0.0 MB; 6 runs 0.0 ms; 0 queries 0.00 ms, moves "
        "1.88 ms, 0.00 MB unmapped; 0 page faults; 3 watches 0.07 ms, %s MB "
        "checked, 170.3 MB unchanged; 0.0 fallbacks; %d guard faults; textures "
        "0.0 MB watched and changed, 2.2 MB hashed, 2.2 MB of them changed, "
        "0.0 changes the guard did not see; 2629 blocks walked, 2629 of them "
        "written" % (submissions, title_copies, title_mb, checked_mb,
                     guard_faults)
    )
    return _plain(index, "victory_gpu::copystat", message)


def compare_line(whole_pieces, whole_mb, precise_pieces, precise_mb, index=0):
    message = (
        "card compare by declaration: per frame %d pieces compared under "
        "whole-buffer declarations (%s MB) and %d under precise spans (%s MB), "
        "of them fetched 331.5 and 52.6; 205 declarations left out as the code "
        "cannot store through the view (0.0 MB, VICTORY_CARD_COMPARE_NARROW=on)"
        % (whole_pieces, whole_mb, precise_pieces, precise_mb)
    )
    return _plain(index, "victory_gpu::host", message)


def card_stats_line(pieces, ranges=120, sent_mb="45.9", fetched=5,
                    fetched_mb="0.3", index=0):
    """CARD_STATS, drained every tick but printed only at five seconds.

    ``card_stats()`` drains on every meter tick and divides by that tick's
    frames, so "pieces compared on the card" is a rate even though this text
    appears only on the five-second line, unlike the CARD_KINDS block above.
    """
    message = (
        "host copies in the card's memory: 1200 copies 3200 MB, their bytes "
        "from before 2900 MB; per frame: %s MB sent up in %d ranges, %d pieces "
        "compared on the card, %d of them fetched (%s MB) with 0.1 more waits "
        "for the card (0.2 ms)" % (sent_mb, ranges, pieces, fetched, fetched_mb)
    )
    return _plain(index, "victory_gpu::host", message)


def card_passes_line(index=0):
    """The every-line CARD_PASSES line: valid per-frame, and not the kinds."""
    return _plain(
        index, "victory_gpu::host",
        "our passes over copies in the card's memory per frame: 0 hash passes "
        "over 0 pieces after ranges were sent up (VICTORY_CARD_REHASH_RUNS=1 "
        "joins them: now off), 2 compare passes",
    )


def census_head(copies, declarations, declared, declared_mb, compared,
                compared_mb, covered_pieces, fallback_pieces, unknown_view,
                unknown_stage, other_class, not_compared, marks, marks_compute,
                marks_unbounded, index=0, label="not compared"):
    """The census head line: one meter tick's totals, per frame.

    Every percentage and every ``MB`` here is what the host already divided by
    the tick's own frames; the parser reads the counts, which are the numbers
    that must add up (the four fallback buckets plus the covered pieces are the
    declared pieces, per frame and per copy).
    """
    declared = max(declared, 1)
    copies_text = "copy" if copies == 1 else "copies"
    declarations_text = "declaration" if declarations == 1 else "declarations"
    message = (
        "card census per frame: %d %s, %d %s, %d pieces declared (%s MB), "
        "%d compared (%s MB); journal-covered %.1f%% (%d pieces), fallback "
        "%.1f%% (%d pieces: unknown view %d, unknown stage %d, other class "
        "%d, %s %d); marks at most %d (compute %d, pixel unbounded "
        "%d); the most:"
        % (copies, copies_text, declarations, declarations_text, declared,
           declared_mb, compared, compared_mb,
           100.0 * covered_pieces / declared, covered_pieces,
           100.0 * fallback_pieces / declared, fallback_pieces, unknown_view,
           unknown_stage, other_class, label, not_compared, marks,
           marks_compute, marks_unbounded)
    )
    return _plain(index, "victory_gpu::cardcensus", message)


def census_copy(key, pieces, declarations, compared, picked, covered,
                covered_compute, covered_pixel, marks, stages, pre_join,
                pre_join_pieces, classes, unknown_view, unknown_stage,
                other_class, not_compared, unbounded=0, marker=False, index=0,
                label="not compared"):
    """One copy's census line, keyed ``0x..+0x..`` as traffic prints it.

    ``classes`` is the pre-join class group (``"dword 27, atomic 1, none 1"``),
    or ``None`` for a copy with no pre-join record, which the host prints as
    ``pre-join 0 (no declarations recorded)``. ``unbounded`` non-zero puts the
    ``+gfx`` that says no marks ceiling covers this copy. ``marker`` appends
    the ``(VICTORY_CARD_CENSUS)`` the last line of the block carries.
    """
    declarations_text = "declaration" if declarations == 1 else "declarations"
    pre = (
        "%d pieces: %s" % (pre_join_pieces, classes)
        if classes is not None else "no declarations recorded"
    )
    message = (
        "  %s: %d pieces, %d %s, %d compared, %d picked, %d%% covered "
        "(cs %d/ps %d), marks<=%d%s, stages %s, pre-join %d (%s), fallback %d "
        "(view %d, stage %d, class %d, %s %d)%s"
        % (key, pieces, declarations, declarations_text, compared, picked,
           (100 * covered + pieces // 2) // pieces if pieces else 0,
           covered_compute, covered_pixel, marks,
           "+gfx" if unbounded else "", stages, pre_join, pre,
           unknown_view + unknown_stage + other_class + not_compared,
           unknown_view, unknown_stage, other_class, label, not_compared,
           " (VICTORY_CARD_CENSUS)" if marker else "")
    )
    return _plain(index, "victory_gpu::cardcensus", message)


def traffic_head(index=0):
    """The traffic block's own head: it names the copies that follow."""
    return _plain(
        index, "victory_gpu::host::traffic",
        "bytes of host copies over the bus per frame: 1.6 MB up (0.0 of "
        "copies nothing was fetched from), 0.0 MB fetched (1.6 of copies "
        "nothing was sent up to), 3 copies; the most:",
    )


def census_block(index, compared, pieces=None, declarations=1,
                 label="not compared"):
    """A head line and its one copy line, consistent enough to parse.

    ``pieces`` defaults to ``compared`` so every bucket adds up; ``declarations``
    is what section 5's special STOPs read.
    """
    pieces = compared if pieces is None else pieces
    lines = [census_head(
        copies=1, declarations=declarations, declared=pieces,
        declared_mb="%.1f" % (pieces * 65536.0 / 1e6),
        compared=compared,
        compared_mb="%.1f" % (compared * 65536.0 / 1e6),
        covered_pieces=compared, fallback_pieces=pieces - compared,
        unknown_view=0, unknown_stage=0, other_class=0,
        not_compared=pieces - compared, marks=0, marks_compute=0,
        marks_unbounded=0, index=index, label=label)]
    lines.append(census_copy(
        CENSUS_KEY, pieces, declarations, compared, 0, compared, compared, 0,
        0, "cs", declarations, pieces, "dword %d" % declarations, 0, 0, 0,
        pieces - compared, marker=True, index=index, label=label))
    return lines


def traffic_copy(key, up_mb, up_pieces, fetched_mb, fetched_pieces, both=0,
                 index=0):
    """One traffic copy line: the same key the census prints.

    ``up_pieces`` and ``fetched_pieces`` are counts over the block's whole
    window, while ``up_mb``/``fetched_mb`` are per frame, which is why the
    gate reads the key's fetched pieces a frame from the bytes.
    """
    return _plain(
        index, "victory_gpu::host::traffic",
        "  %s: %s MB up in %d different pieces, %s MB fetched in %d, %d of "
        "them both ways" % (key, up_mb, up_pieces, fetched_mb, fetched_pieces,
                            both),
    )


DECOYS = [
    _plain(0, "victory_gpu::queue::behind",
           "submissions prepared by a thread of ours, per frame "
           "(VICTORY_ASYNC_SUBMIT): 3.1 in 1.0 presents, 0.9 in the line when "
           "one was added (at most 4); that thread worked 4.2 ms"),
    _plain(1, "victory_gpu::queue",
           "frame presented (since the last line: draws and dispatches, and "
           "those run on the host) frame=1 draws=0 drawn=0 dispatches=0 "
           "dispatched=0"),
    _plain(2, "victory_gpu::host",
           "present times frames=75 median=33.3 p95=45.7 p99=2163.1 "
           "longest=2163 over_50ms=4.0%"),
    _plain(3, "victory_gpu::host",
           "texture refreshes per frame, all threads: 4.0 ms, of them 0.0 ms "
           "waiting for a texture another thread is refreshing"),
]


# ------------------------------------------------- T036 cadence fixture (rates)
#
# One meter line per ~1 s, and the host's five-second line lands after a
# variable number of them. These synthetic windows stay inside the 3-5 range
# measured in the reference traces under run-dirs/; that range is evidence,
# not a host limit.
# Each line compares CARD_WHOLE_PER_FRAME pieces under whole-buffer declarations
# and CARD_PRECISE_PER_FRAME under precise spans -- a rate that does not change
# between the two traces.
CARD_WHOLE_PER_FRAME = 700
CARD_PRECISE_PER_FRAME = 30
# What the every-tick CARD_STATS drain says: both kinds together, per frame.
CARD_STATS_PER_FRAME = CARD_WHOLE_PER_FRAME + CARD_PRECISE_PER_FRAME

# (frames reported by each ~1 s line, 0-based indices of the five-second lines)
# The old trace has a mid-run three-line drain and a four-line drain ending on
# a 3-frame stall: that drain's total is divided by 3 frames against a
# 700-piece rate. Its five windows are [5, 3, 5, 4, 5].
OLD_CADENCE = (
    [14, 14, 15, 13, 10, 15, 14, 5, 14, 16, 15, 13, 14, 15, 14, 15, 3, 14,
     13, 14, 15, 14],
    [4, 7, 12, 16, 21],
)
# Same 700-piece rate, a different measured cadence ([4, 4, 5, 5, 4]), so the
# drained medians differ while the per-frame CARD_STATS rate is identical.
NEW_CADENCE = (
    [15, 14, 14, 15, 13, 14, 15, 14, 14, 15, 16, 14, 14, 15, 15, 14, 14, 15,
     14, 14, 15, 13],
    [3, 7, 12, 17, 21],
)


# -------------------------------------------------------------------- harness

def metric(report, name, scope):
    """Return the metric record for ``name``/``scope``, tolerating the (n=K) suffix."""
    metrics = report["metrics"]
    exact = "%s[%s]" % (name, scope)
    if exact in metrics:
        return metrics[exact]
    prefix = "%s[%s(" % (name, scope)
    for key in metrics:
        if key.startswith(prefix):
            return metrics[key]
    raise AssertionError("missing metric %r; report has %s"
                         % (exact, sorted(metrics)))


def metric_key(report, name, scope):
    exact = "%s[%s]" % (name, scope)
    if exact in report["metrics"]:
        return exact
    prefix = "%s[%s(" % (name, scope)
    for key in report["metrics"]:
        if key.startswith(prefix):
            return key
    raise AssertionError("missing metric %r; report has %s"
                         % (exact, sorted(report["metrics"])))


def p90(values):
    ordered = sorted(values)
    return ordered[int(0.9 * (len(ordered) - 1))]


class FrameBudgetTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    # ------------------------------------------------------------- utilities

    def trace(self, name, lines):
        path = os.path.join(self.tmp, name)
        with open(path, "w", encoding="utf-8", newline="\n") as handle:
            handle.write("\n".join(lines) + "\n")
        return path

    def raw_trace(self, name, text):
        path = os.path.join(self.tmp, name)
        with open(path, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(text)
        return path

    def run_tool(self, *args):
        return subprocess.run(
            [sys.executable, "-I", TOOL] + list(args),
            capture_output=True, text=True, check=False,
        )

    def report(self, *args):
        proc = self.run_tool(*args)
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        return json.loads(proc.stdout)

    def frame_fixture(self, rows, color_first=False):
        return self.trace(
            "frames.log",
            [frame_line(fps, ms, draws, index=i, color=(color_first and i == 0))
             for i, (fps, ms, draws) in enumerate(rows)],
        )

    # -------------------------------------------------------------- 1: frame

    def test_01_frame_scopes_pin_the_recorded_baseline(self):
        path = self.frame_fixture(RUN84_FRAMES, color_first=True)
        report = self.report(path, "--json")

        self.assertEqual(report["trace"]["fps_samples"], len(RUN84_FRAMES))
        self.assertEqual(os.path.basename(report["trace"]["path"]), "frames.log")
        self.assertRegex(report["trace"]["sha256"], r"^[0-9a-f]{64}$")

        ms = [float(row[1]) for row in RUN84_FRAMES]
        fps = [float(row[0]) for row in RUN84_FRAMES]
        every = metric(report, "frame_ms", "all")
        self.assertEqual(every["n"], 22)
        self.assertAlmostEqual(every["median"], statistics.median(ms), places=2)
        self.assertAlmostEqual(every["median"], 67.80, places=2)
        self.assertAlmostEqual(every["p90"], p90(ms), places=2)
        self.assertAlmostEqual(every["p90"], 80.50, places=2)
        self.assertAlmostEqual(every["fps_median"], 14.80, places=2)

        world = metric(report, "frame_ms", WORLD_SCOPE)
        world_ms = [float(r[1]) for r in RUN84_FRAMES if r[2] >= 500]
        self.assertEqual(world["n"], 16)
        self.assertAlmostEqual(world["median"], 74.90, places=2)
        self.assertAlmostEqual(world["p90"], 89.00, places=2)
        self.assertAlmostEqual(world["p90"], p90(world_ms), places=2)
        # 13.35 is the recorded 13.3 fps world median at full precision.
        self.assertAlmostEqual(world["fps_median"], 13.35, places=2)
        self.assertAlmostEqual(world["fps_median"],
                               statistics.median([float(r[0]) for r in RUN84_FRAMES
                                                  if r[2] >= 500]), places=2)
        self.assertLess(world["fps_median"], every["fps_median"])

        raised = self.report(path, "--json", "--world-draws", "3000")
        high = metric(raised, "frame_ms", "world.draws>=3000")
        self.assertEqual(high["n"], 8)
        self.assertIn("world.draws>=3000", metric_key(raised, "frame_ms",
                                                      "world.draws>=3000"))

    # ---------------------------------------------------------------- 2: GPU

    def test_02_gpu_busy_pairs_in_log_order_with_latest_preceding_fps(self):
        path = self.trace("gpu.log", [
            clock_line("9.0", 9, "1.0", index=0),        # before any FPS: dropped
            frame_line("60.0", "60.0", 1000, index=1),
            clock_line("20.0", 55, "10.0", index=2),     # 60.0*55% = 33.00
            clock_line("25.0", 50, "10.0", index=3),     # 60.0*50% = 30.00
            frame_line("80.0", "80.0", 2000, index=4),
            clock_line("30.0", 25, "10.0", index=5),     # 80.0*25% = 20.00
            clock_line("35.0", 10, "10.0", index=6),     # 80.0*10% =  8.00
        ])
        report = self.report(path, "--json")

        self.assertEqual(report["trace"]["clock_samples"], 5)
        self.assertEqual(report["trace"]["dropped_before_first_fps"], 1)

        paired = metric(report, "gpu_busy_ms", PAIRED_ALL)
        self.assertEqual(paired["n"], 4)          # every clock row after the first FPS
        self.assertAlmostEqual(paired["median"], 25.00, places=2)

        recent = metric(report, "gpu_busy_ms", PAIRED_LAST20)
        self.assertEqual(recent["n"], 4)
        self.assertAlmostEqual(recent["median"], 25.00, places=2)
        key = metric_key(report, "gpu_busy_ms", PAIRED_LAST20)
        self.assertIn("(n=4)", key, "a short window must name its real count: %s" % key)

    # ------------------------------------------- 3: submit, guard, workload, compare

    def test_03_submit_guard_workload_compare_terms_and_scopes(self):
        lines = [
            submit_line("1.0", "1.0", "0.25", index=0),
            submit_line("2.0", "4.5", "3.25", index=1),
            submit_line("9.0", "2.0", "1.0", index=2),
            guard_line("10.0", "0.5", 100, index=3),
            guard_line("32.75", "0.7", 625, index=4),
            guard_line("5.0", "0.9", 4500, index=5),
            copystat_line("10.0", 100, "1.0", "1000.0", 10, index=6),
            copystat_line("25.4", 5032, "3.85", "5303.2", 350, index=7),
            copystat_line("30.5", 9000, "5.0", "9000.0", 400, index=8),
            compare_line(10, "100.0", 1, "1.0", index=9),
            compare_line(133436, "8744.9", 76, "5.0", index=10),
            compare_line(200000, "20000.0", 100, "9.0", index=11),
        ]
        report = self.report(self.trace("terms.log", lines), "--json")

        for name, scope, expected in (
            ("submit.writes_under_flights_ms", "last30", 2.00),
            ("submit.card_copies_ms", "last30", 2.00),
            ("submit.planning_ms", "last30", 1.00),
            ("guard.protect_change_ms", "all_threads.last30", 10.00),
            ("guard.guard_wait_ms", "all_threads.last30", 0.70),
            ("guard.blocks_readonly", "all_threads.last30", 625),
            ("workload.submissions", "last30", 25.40),
            ("workload.title_copies", "last30", 5032),
            ("workload.title_copies_mb", "last30", 3.85),
            ("workload.checked_mb", "last30", 5303.20),
            ("workload.guard_faults", "last30", 350),
            ("compare.whole_pieces", DRAINED_SCOPE, 133436),
            ("compare.whole_mb", DRAINED_SCOPE, 8744.90),
            ("compare.precise_pieces", DRAINED_SCOPE, 76),
            ("compare.precise_mb", DRAINED_SCOPE, 5.00),
        ):
            with self.subTest(metric=name):
                record = metric(report, name, scope)
                self.assertEqual(record["n"], 3)
                self.assertAlmostEqual(record["median"], expected, places=2)
                self.assertIn("(n=3)", metric_key(report, name, scope),
                              "a 3-sample window must be labelled last30(n=3)")

        self.assertTrue(any("all_threads" in key for key in report["metrics"]),
                        "guard terms must be labelled all_threads")
        self.assertFalse(any("textures" in key for key in report["metrics"]),
                         "no telemetry series beyond the contracted ones")

    # ------------------------------------------------------- 4: ANSI vs plain

    def test_04_ansi_and_plain_inputs_give_identical_metrics(self):
        rows = [("20.0", "50.0", 3000), ("19.0", "52.0", 3100),
                ("18.0", "55.0", 3200)]
        plain = self.frame_fixture(rows)
        colored_path = self.trace("frames-ansi.log", [
            frame_line(fps, ms, draws, index=i, color=True)
            for i, (fps, ms, draws) in enumerate(rows)
        ])
        plain_report = self.report(plain, "--json")
        ansi_report = self.report(colored_path, "--json")

        self.assertEqual(plain_report["metrics"], ansi_report["metrics"])
        # Different bytes, so different identity; the numbers must not care.
        self.assertNotEqual(plain_report["trace"]["sha256"],
                            ansi_report["trace"]["sha256"])

    # ---------------------------------------------------------- 5: menu / empty

    def test_05_menu_only_and_empty_traces(self):
        menu = self.trace("menu.log", [
            frame_line("30.0", "33.3", 6, index=i) for i in range(3)
        ] + [frame_line("29.9", "33.5", 13, index=3)])

        report = self.report(menu, "--json")
        world = metric(report, "frame_ms", WORLD_SCOPE)
        self.assertEqual(world["n"], 0)
        self.assertIsNone(world["median"])
        self.assertIsNone(world["p90"])
        self.assertIsNone(world["fps_median"])
        self.assertEqual(metric(report, "frame_ms", "all")["n"], 4)

        gated = self.run_tool(menu, "--json", "--require-world")
        self.assertEqual(gated.returncode, 2, gated.stdout)
        message = (gated.stderr or "") + (gated.stdout or "")
        self.assertIn("world.draws>=500", message)
        self.assertIn("13", message, "the refusal must name the observed max draws")
        self.assertNotIn("can't open file", message)

        no_frames = self.trace("other.log", DECOYS[:2])
        empty = self.run_tool(no_frames, "--json")
        self.assertEqual(empty.returncode, 2)
        message = (empty.stderr or "") + (empty.stdout or "")
        self.assertIn("fps", message.lower())
        self.assertNotIn("can't open file", message)

        absent = self.run_tool(os.path.join(self.tmp, "absent.log"), "--json")
        self.assertEqual(absent.returncode, 2)

    # ------------------------------------------------------------ 6: compare

    def _world_trace(self, name, ms_values, draws, submissions, title_copies,
                     checked_mb):
        lines = []
        for i, (ms, draw) in enumerate(zip(ms_values, draws)):
            lines.append(frame_line("14.0", ms, draw, index=i))
        for i, (subs, copies, checked) in enumerate(
                ((submissions - 1.0, title_copies - 100, checked_mb - 500),
                 (submissions, title_copies, checked_mb),
                 (submissions + 1.0, title_copies + 100, checked_mb + 500))):
            lines.append(copystat_line("%.1f" % subs, copies, "3.9",
                                       "%.1f" % checked, 350, index=10 + i))
        # Keep the compare-delta assertion non-vacuous: one drained block and
        # one every-tick CARD_STATS drain on each side, with a real zero delta.
        lines.append(compare_line(133436, "8744.9", 76, "5.0", index=20))
        lines.append(card_stats_line(CARD_STATS_PER_FRAME, index=21))
        return self.trace(name, lines)

    def test_06_comparison_deltas_ratios_and_verdict(self):
        old = self._world_trace(
            "old.log", ["70.0", "71.0", "72.0", "73.0", "74.0", "75.0"],
            [3000, 3010, 3020, 3030, 3040, 3050], 20.0, 1000, 5000.0)
        new = self._world_trace(
            "new.log", ["60.0", "61.0", "62.0", "63.0", "64.0", "65.0"],
            [3000, 3010, 3020, 3030, 3040, 3050], 21.0, 1040, 5200.0)

        report = self.report(old, new, "--json")
        self.assertEqual(set(report["reports"]), {"old", "new"})
        comparison = report["comparison"]

        delta = comparison["deltas"]
        self.assertIn("frame_ms[all]", delta)
        self.assertAlmostEqual(delta["frame_ms[all]"]["old"], 72.50, places=2)
        self.assertAlmostEqual(delta["frame_ms[all]"]["new"], 62.50, places=2)
        self.assertAlmostEqual(delta["frame_ms[all]"]["delta"], -10.00, places=2)
        self.assertIn("frame_ms[world.draws>=500]", delta)
        for name, scope in (("gpu_busy_ms", PAIRED_ALL),
                            ("gpu_busy_ms", PAIRED_LAST20),
                            ("submit.writes_under_flights_ms", "last30"),
                            ("submit.card_copies_ms", "last30"),
                            ("submit.planning_ms", "last30"),
                            ("guard.protect_change_ms", "all_threads.last30"),
                            ("card.pieces_compared", PER_FRAME_SCOPE)):
            with self.subTest(delta=name):
                keys = [key for key in delta if key.startswith("%s[" % name)]
                self.assertTrue(keys, "no delta for %s in %s" % (name, sorted(delta)))
        card_key = next(key for key in delta
                        if key.startswith("card.pieces_compared["))
        self.assertIsNotNone(delta[card_key]["delta"],
                             "CARD_STATS must produce a measured delta, not null")
        self.assertAlmostEqual(delta[card_key]["delta"], 0.0, places=2)
        # A five-second drain is not a change: the series is still reported on
        # each side, never offered for comparison (T036).
        self.assertEqual(
            [key for key in delta if key.startswith("compare.")], [],
            "a drained compare total cannot appear in the delta table")
        self.assertIs(
            metric(report["reports"]["old"], "compare.whole_mb",
                   DRAINED_SCOPE).get("per_frame"), False,
            "each side must still report the drained total, labelled not per frame")

        workload = comparison["workload"]
        self.assertEqual(workload["world_n"]["old"], 6)
        self.assertEqual(workload["world_n"]["new"], 6)
        self.assertAlmostEqual(workload["draws"]["ratio"], 1.00, places=2)
        self.assertAlmostEqual(workload["submissions"]["ratio"], 1.05, places=2)
        self.assertAlmostEqual(workload["title_copies"]["ratio"], 1.04, places=2)
        self.assertAlmostEqual(workload["checked_mb"]["ratio"], 1.04, places=2)
        self.assertEqual(comparison["verdict"], "matched-workload")

        skewed = self._world_trace(
            "skewed.log", ["60.0", "61.0", "62.0", "63.0", "64.0", "65.0"],
            [300, 310, 320, 330, 340, 350], 21.0, 1040, 5200.0)
        mismatched = self.report(old, skewed, "--json")
        self.assertEqual(mismatched["comparison"]["verdict"],
                         "inconclusive-workload")
        text = self.run_tool(old, skewed)
        self.assertEqual(text.returncode, 0)
        self.assertIn("inconclusive-workload", text.stdout)
        for word in ("improvement", " win", "better", "faster"):
            self.assertNotIn(word, text.stdout.lower())

    # ------------------------------------------------- 7: damaged input is safe

    def test_07_truncated_partial_and_decoy_lines_do_not_create_samples(self):
        lines = DECOYS + [
            frame_line("15.0", "65.0", 3000, index=4),
            submit_line("9.0", "4.5", "3.0", index=5),
            compare_line(133436, "8744.9", 76, "5.0", index=6),
            _plain(7, "victory_gpu::host",
                   "the card's clock per frame: nothing of ours queued 40.0 ms, "
                   "39.0 ms of that while the submitting thread was working "
                   "(the card idle behind us), the rest while the title had not "
                   "submitted"),
            _plain(8, "victory_gpu::copystat",
                   "copies per frame: 25.0 submissions; 100 title copies 2.0 MB; "
                   "5 refreshes 177.3 MB, 0 skipped 0.0 MB; 6 runs 0.0 ms; "
                   "0 queries 0.00 ms, moves 1.88 ms, 0.00 MB unmapped; "
                   "0 page faults; 3 watches 0.07 ms; 0.0 fallbacks; 7 guard faults"),
        ]
        # A crash tail: no trailing newline, the number is cut in half.
        path = self.raw_trace("damaged.log", "\n".join(lines) + "\n" +
                              _plain(9, "victory_gpu::host",
                                     "12.4 fps, 72.5 ms/fra"))

        proc = self.run_tool(path, "--json")
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        report = json.loads(proc.stdout)

        self.assertEqual(report["trace"]["fps_samples"], 1,
                         "decoys and the truncated tail are not frame samples")
        self.assertEqual(metric(report, "frame_ms", "all")["n"], 1)
        self.assertEqual(metric(report, "submit.writes_under_flights_ms",
                                "last30")["n"], 1)
        self.assertEqual(metric(report, "compare.whole_mb", DRAINED_SCOPE)["n"], 1)
        if "partial" in report["trace"]:
            self.assertIsInstance(report["trace"]["partial"], int)
            self.assertGreaterEqual(report["trace"]["partial"], 1)

    # ---------------------------------------- 8: determinism and full coverage

    def test_08_text_and_json_are_deterministic_and_complete(self):
        lines = []
        for i, (fps, ms, draws) in enumerate(RUN84_FRAMES):
            lines.append(frame_line(fps, ms, draws, index=i))
        lines.append(clock_line("35.0", 25, "20.0", index=22))
        lines.append(clock_line("40.0", 50, "30.0", index=23))
        lines.append(submit_line("9.0", "4.5", "3.0", index=30))
        lines.append(guard_line("32.75", "0.5", 625, index=31))
        lines.append(copystat_line("25.4", 5032, "3.85", "5303.2", 350, index=32))
        lines.append(compare_line(133436, "8744.9", 76, "5.0", index=33))
        lines.append(card_stats_line(CARD_STATS_PER_FRAME, index=34))
        path = self.trace("full.log", lines)

        first = self.run_tool(path)
        second = self.run_tool(path)
        self.assertEqual(first.returncode, 0, first.stderr or first.stdout)
        self.assertEqual(first.stdout, second.stdout,
                         "text mode must be byte-identical between runs")
        for marker in REQUIRED_TEXT:
            self.assertIn(marker, first.stdout,
                          "text mode must show %r" % marker)

        json_first = self.run_tool(path, "--json")
        json_second = self.run_tool(path, "--json")
        self.assertEqual(json_first.stdout, json_second.stdout,
                         "JSON must be byte-identical between runs")
        report = json.loads(json_first.stdout)
        for name, scope in REQUIRED_METRICS:
            with self.subTest(metric=name):
                record = metric(report, name, scope)
                self.assertIn("n", record)
                self.assertIn("median", record)
        for name in ("frame_ms",):
            for scope in ("all", WORLD_SCOPE):
                record = metric(report, name, scope)
                self.assertIn("p90", record)
                self.assertIn("fps_median", record)
        self.assertEqual(metric(report, "submit.planning_ms", "last30")["n"], 1)
        self.assertIn("last30(n=1)", metric_key(report, "submit.planning_ms",
                                                "last30"))

    # ------------------------------- 9: a five-second drain is not a per-frame rate

    def card_cadence_trace(self, name, meter_frames, drains):
        """A trace whose declaration block drains on the five-second lines.

        Returns ``(path, expected)``; ``expected`` holds what the host would
        print, computed here from the per-frame rate and the measured drain
        windows. That is the independent side: the test never reuses the
        tool's arithmetic to decide whether the tool is right.
        """
        lines = []
        expected = {
            "windows": [], "whole_pieces": [], "whole_mb": [],
            "precise_pieces": [], "precise_mb": [],
        }
        start = 0
        for i, frames in enumerate(meter_frames):
            # The host's every-second meter tick is the card-clock line. Keep
            # the older synthetic FPS-per-tick layout here too; test_11 pins
            # the real layout, where FPS text prints only on drain lines.
            lines.append(clock_line("35.0", 50, "20.0", index=i))
            lines.append(frame_line("%.1f" % frames, "%.1f" % (1000.0 / frames),
                                    3000, index=i))
            if i not in drains:
                continue
            window = meter_frames[start:i + 1]
            start = i + 1
            expected["windows"].append(len(window))
            # CARD_KINDS accumulated one line at a time; the host divides the
            # whole drain by the frames of this one line.
            compared = float(sum(window))
            whole = int(round(CARD_WHOLE_PER_FRAME * compared / frames))
            precise = int(round(CARD_PRECISE_PER_FRAME * compared / frames))
            expected["whole_pieces"].append(whole)
            expected["whole_mb"].append(round(whole * 65536.0 / 1e6, 1))
            expected["precise_pieces"].append(precise)
            expected["precise_mb"].append(round(precise * 65536.0 / 1e6, 1))
            lines.append(compare_line(
                whole, "%.1f" % expected["whole_mb"][-1],
                precise, "%.1f" % expected["precise_mb"][-1], index=i))
            lines.append(card_stats_line(CARD_STATS_PER_FRAME, index=i))
            lines.append(card_passes_line(index=i))
        # The workload gate's own inputs: identical on both sides, so the gate
        # can only move on a series that is not workload.
        for extra in range(3):
            lines.append(copystat_line("20.0", 1000, "3.9", "5000.0", 350,
                                       index=100 + extra))
        return self.trace(name, lines), expected

    def test_09_declaration_compare_drains_are_not_per_frame(self):
        path, expected = self.card_cadence_trace("cadence.log", *OLD_CADENCE)
        report = self.report(path, "--json")

        # The totals are still reported, verbatim and in file order: nothing is
        # thrown away, and nothing is silently divided.
        drained = metric(report, "compare.whole_pieces", DRAINED_SCOPE)
        key = metric_key(report, "compare.whole_pieces", DRAINED_SCOPE)
        self.assertEqual(drained["n"], len(expected["whole_pieces"]))
        self.assertAlmostEqual(drained["median"],
                               statistics.median(expected["whole_pieces"]),
                               places=2)
        self.assertGreater(drained["median"], 2.0 * CARD_WHOLE_PER_FRAME,
                           "the fixture must print a multi-second total")

        # Every number on that line says it is not a rate, and names the drain
        # it came from: the cadence is measured per drain, never assumed to be 5.
        for name in ("whole_pieces", "whole_mb", "precise_pieces", "precise_mb"):
            with self.subTest(term=name):
                record = metric(report, "compare." + name, DRAINED_SCOPE)
                self.assertIs(record.get("per_frame"), False,
                              "compare.%s is a five-second drain, not a rate" % name)
                self.assertEqual(
                    record.get("drain_frame_samples"), expected["windows"],
                    "the record must carry the measured meter lines per drain")

        # ... and the key itself says so, because that is what a reader copying
        # a line out of the text report keeps.
        self.assertIn("drained", key)

        # A fixed 5/1 (or 5 s / 1 s) rescale is not the rate either. The fixture
        # is built so the printed median / 5 misses the true every-tick rate,
        # and the tool must not put such a quotient on any compare/card series.
        rescaled = statistics.median(expected["whole_pieces"]) / 5.0
        self.assertGreater(abs(rescaled - CARD_STATS_PER_FRAME),
                           0.15 * CARD_STATS_PER_FRAME,
                           "the fixture must defeat a fixed five-to-one rescale")
        for metric_name, record in report["metrics"].items():
            if record["median"] is None:
                continue
            if not (metric_name.startswith("compare.")
                    or metric_name.startswith("card.")):
                continue
            self.assertGreater(
                abs(record["median"] - rescaled), 0.5,
                "%s is the drained total divided by five, not a measurement"
                % metric_name)

        # The every-tick CARD_STATS drain is the per-frame basis.
        every = metric(report, "card.pieces_compared", PER_FRAME_SCOPE)
        self.assertEqual(every["n"], len(expected["windows"]))
        self.assertAlmostEqual(every["median"], CARD_STATS_PER_FRAME, places=2)
        self.assertIs(every.get("per_frame"), True)
        self.assertGreater(drained["median"] / every["median"], 2.0,
                           "the fixture must separate the two bases")

        proc = self.run_tool(path)
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        line = next((row for row in proc.stdout.splitlines()
                     if "compare.whole_pieces[" in row), None)
        self.assertIsNotNone(line, "text mode must still print the drained total")
        assert line is not None
        self.assertIn("drained", line)
        self.assertIn("not per frame", line.lower(),
                      "the text line must say it is not a rate: %r" % line)
        self.assertIn("drain(s)", line,
                      "the count is drains, not the meter lines in one drain")
        self.assertIn("meter lines", line)
        self.assertNotIn("line(s)", line,
                         "ambiguous line(s) wording can be read as a rate")

    def test_10_a_drained_compare_total_cannot_decide_a_comparison(self):
        old, old_expected = self.card_cadence_trace("cadence-old.log",
                                                   *OLD_CADENCE)
        new, new_expected = self.card_cadence_trace("cadence-new.log",
                                                   *NEW_CADENCE)

        # The fixture has to be able to expose the mistake: the same per-frame
        # rate on both sides, drained totals more than 10% apart.
        old_raw = statistics.median(old_expected["whole_pieces"])
        new_raw = statistics.median(new_expected["whole_pieces"])
        self.assertGreater(abs(old_raw - new_raw) / new_raw, 0.10,
                           "the two cadences must print different totals")

        result = self.report(old, new, "--json")
        comparison = result["comparison"]
        delta = comparison["deltas"]

        self.assertEqual([key for key in delta if key.startswith("compare.")], [],
                         "a drained total must not be offered as a change")

        every = [key for key in delta if key.startswith("card.pieces_compared[")]
        self.assertTrue(every, "no per-frame compare delta in %s" % sorted(delta))
        self.assertAlmostEqual(delta[every[0]]["delta"], 0.00, places=2,
                               msg="the every-tick rate did not change")

        self.assertEqual(
            set(comparison["workload"]),
            {"world_n", "draws", "submissions", "title_copies", "checked_mb"})
        self.assertEqual(comparison["verdict"], "matched-workload",
                         "a drain cannot move the verdict")

        text = self.run_tool(old, new)
        self.assertEqual(text.returncode, 0, text.stderr or text.stdout)
        self.assertIn("\ndeltas:\n", text.stdout)
        self.assertIn("\nworkload:\n", text.stdout)
        body = text.stdout.split("\ndeltas:\n", 1)[1].split("\nworkload:\n", 1)[0]
        self.assertNotIn("compare.", body,
                         "the delta table must not compare drained totals")

    def test_11_real_meter_layout_counts_clock_ticks_not_fps_text(self):
        """FPS text is printed only at drains; card clock marks every tick."""
        meter_frames = [10] * 5 + [20] * 3 + [5] * 5
        drains = {4, 7, 12}
        lines = []
        for i, frames in enumerate(meter_frames):
            # This line precedes the declaration and FPS text in a real trace.
            lines.append(clock_line("35.0", 50, "20.0", index=i))
            if i not in drains:
                continue
            lines.append(card_stats_line(CARD_STATS_PER_FRAME, index=i))
            lines.append(compare_line(129052, "8457.6", 132, "8.6", index=i))
            lines.append(frame_line("%.1f" % frames, "%.1f" % (1000.0 / frames),
                                    3000, index=i))
        path = self.trace("cadence-real-layout.log", lines)
        report = self.report(path, "--json")

        self.assertEqual(report["trace"]["clock_samples"], len(meter_frames))
        self.assertEqual(report["trace"]["fps_samples"], len(drains))
        drained = metric(report, "compare.whole_pieces", DRAINED_SCOPE)
        self.assertEqual(drained["drain_frame_samples"], [5, 3, 5],
                         "FPS text is not the every-second meter tick")
        every = metric(report, "card.pieces_compared", PER_FRAME_SCOPE)
        self.assertIs(every.get("per_frame"), True)
        self.assertEqual(every["median"], CARD_STATS_PER_FRAME)

    def test_12_trailing_ticks_and_capture_start_stay_outside_the_drain(self):
        # A capture may begin part-way through a drain. The first window reports
        # only ticks present in the capture; ticks after the final drain belong
        # to no completed drain and must not be assigned to the previous one.
        lines = [clock_line("35.0", 50, "20.0", index=i) for i in range(3)]
        lines.append(card_stats_line(CARD_STATS_PER_FRAME, index=3))
        lines.append(compare_line(129052, "8457.6", 132, "8.6", index=3))
        lines.append(frame_line("10.0", "100.0", 3000, index=3))
        lines.extend(clock_line("35.0", 50, "20.0", index=i) for i in (4, 5))
        path = self.trace("cadence-truncated.log", lines)
        report = self.report(path, "--json")

        self.assertEqual(report["trace"]["clock_samples"], 5)
        self.assertEqual(report["trace"]["fps_samples"], 1)
        drained = metric(report, "compare.whole_pieces", DRAINED_SCOPE)
        self.assertEqual(drained["drain_frame_samples"], [3])

    # ------------------------------------------------------- 13: card census

    def test_13_card_census_is_per_tick(self):
        """The census is one tick's drain: stored per frame, and only that.

        The host prints it where it drains -- once per meter interval, divided
        by that interval's own frames -- so every sample is a rate. A print
        that cannot be tied to exactly one meter tick is refused rather than
        rescaled (T036), and the refusal is counted, never guessed.
        """
        ticks = [
            (1000, 900, 800, 100, 353),
            (2000, 1900, 1800, 100, 353),
            (3000, 2900, 2800, 100, 353),
            (4000, 3900, 3800, 100, 353),
        ]

        def tick_lines(i, values, census_first=False):
            """One tick: a clock line and a two-copy census print.

            ``census_first`` is the host's real order -- the census call sits
            beside ``late_line``, a line before ``card_clock_line``.
            """
            pieces, compared, covered, view, marks = values
            declared = pieces + 100
            print_ = [census_head(
                copies=2, declarations=2, declared=declared,
                declared_mb="%.1f" % (declared * 65536.0 / 1e6),
                compared=compared + 100,
                compared_mb="%.1f" % ((compared + 100) * 65536.0 / 1e6),
                covered_pieces=covered + 100,
                fallback_pieces=declared - covered - 100,
                unknown_view=view, unknown_stage=0, other_class=0,
                not_compared=declared - covered - 100 - view,
                marks=marks, marks_compute=marks, marks_unbounded=1,
                index=i)]
            print_.append(census_copy(
                CENSUS_KEY, pieces, 1, compared, 0, covered, covered, 0,
                marks, "cs", 1, pieces, "dword 1",
                view, 0, 0, pieces - covered - view, index=i))
            # The light copy: all of it picked, covered by a pixel stage, and
            # with no pre-join record, which the host closes with an aside.
            print_.append(census_copy(
                CENSUS_OTHER_KEY, 100, 1, 100, 100, 100, 0, 100, 0, "gfx",
                0, 0, None, 0, 0, 0, 0, unbounded=1,
                marker=(i == len(ticks) - 1), index=i))
            clock = [clock_line("33.3", 50, "20.0", index=i)]
            return print_ + clock if census_first else clock + print_

        # A trace with no sample the tool already reads is refused as
        # unreadable before any census line is looked at (parse_trace's own
        # guard: no FPS and no telemetry). One FPS line -- what a real trace
        # carries every five seconds -- is supplied explicitly.
        lines = [frame_line("33.3", "30.0", 3000, index=0)]
        for i, values in enumerate(ticks):
            lines.extend(tick_lines(i, values))
        path = self.trace("census-per-tick.log", lines)
        report = self.report(path, "--json")

        census = report["trace"]["census"]
        self.assertEqual(census["ticks"], 4)
        # The capture's first print is refused: nothing fixes its divisor, and
        # a capture beginning inside a five-second block would otherwise read
        # five ticks as one. The other three are one tick each.
        self.assertEqual(census["accepted"], 3)
        self.assertEqual(census["refused"],
                         {"no_divisor_tick": 1, "not_one_tick": 0,
                          "unreadable_copy": 0, "inconsistent": 0})
        self.assertEqual(census["keys"], [CENSUS_KEY, CENSUS_OTHER_KEY])

        head = metric(report, "card.census.compared", PER_FRAME_SCOPE)
        self.assertIs(head.get("per_frame"), True,
                      "the every-tick census drain is a per-frame basis")
        self.assertEqual(head["n"], 3)
        self.assertEqual(head["median"], 3000)   # 2000, 3000, 4000 accepted
        self.assertEqual(head.get("tick_samples"), [1, 1, 1],
                         "each sample must say the one meter tick it drained")

        key_scope = census_key_scope(CENSUS_KEY)
        single = metric(report, "card.census.compared", key_scope)
        self.assertIs(single.get("per_frame"), True)
        self.assertEqual(single["n"], 3)
        self.assertEqual(single["median"], 2900)   # 1900, 2900, 3900
        self.assertEqual(single.get("tick_samples"), [1, 1, 1])
        self.assertIn(CENSUS_KEY, metric_key(report, "card.census.compared",
                                             key_scope),
                      "a copy's series is stored under its own key")

        # Every printed term, on both lines: a term the line carries and the
        # report drops cannot be gated on later.
        for term in CENSUS_HEAD_TERMS:
            with self.subTest(head_term=term):
                record = metric(report, "card.census." + term, PER_FRAME_SCOPE)
                self.assertEqual(record["n"], 3)
                self.assertIs(record.get("per_frame"), True)
                self.assertEqual(record.get("tick_samples"), [1, 1, 1])
        for term in CENSUS_COPY_TERMS:
            with self.subTest(copy_term=term):
                record = metric(report, "card.census." + term, key_scope)
                self.assertEqual(record["n"], 3)
                self.assertIs(record.get("per_frame"), True)

        self.assertEqual(
            metric(report, "card.census.copies", PER_FRAME_SCOPE)["median"], 2)
        self.assertEqual(
            metric(report, "card.census.marks_pixel_unbounded",
                   PER_FRAME_SCOPE)["median"], 1)
        self.assertEqual(
            metric(report, "card.census.covered_compute", key_scope)["median"],
            2800)
        self.assertEqual(
            metric(report, "card.census.covered_pixel", key_scope)["median"], 0)
        other_scope = census_key_scope(CENSUS_OTHER_KEY)
        self.assertEqual(
            metric(report, "card.census.pre_join", other_scope)["median"], 0,
            "a copy with no pre-join record is a zero, not a missing record")
        self.assertEqual(
            metric(report, "card.census.marks_unbounded", other_scope)["median"],
            1, "+gfx says no marks ceiling covers the copy")
        self.assertEqual(
            metric(report, "card.census.marks_unbounded", key_scope)["median"],
            0)

        text = self.run_tool(path)
        self.assertEqual(text.returncode, 0, text.stderr or text.stdout)
        self.assertIn("card.census.compared[per_frame.last30", text.stdout)
        self.assertIn(CENSUS_KEY, text.stdout)

        # Two prints with no divisor of their own: the capture's first, and a
        # second print in one meter tick. Their numbers never reach the series:
        # the accepted prints are 2000, 3000 and 5000, whose median is 3000.
        # Counting the 999,999 print would make it 4000.
        lines = [frame_line("33.3", "30.0", 3000, index=0),
                 clock_line("33.3", 50, "20.0", index=0)]
        lines.extend(census_block(0, 1000))       # first print: no divisor
        lines.append(clock_line("33.3", 50, "20.0", index=1))
        lines.extend(census_block(1, 2000))
        lines.extend(census_block(1, 999999))     # two prints in one tick
        lines.append(clock_line("33.3", 50, "20.0", index=2))
        lines.extend(census_block(2, 3000))
        lines.append(clock_line("33.3", 50, "20.0", index=3))
        lines.extend(census_block(3, 5000))
        report = self.report(self.trace("census-missing-tick.log", lines),
                             "--json")

        census = report["trace"]["census"]
        self.assertEqual(census["accepted"], 3)
        self.assertEqual(census["refused"],
                         {"no_divisor_tick": 2, "not_one_tick": 0,
                          "unreadable_copy": 0, "inconsistent": 0})
        refused = metric(report, "card.census.compared", PER_FRAME_SCOPE)
        self.assertEqual(refused["n"], 3)
        self.assertEqual(refused["median"], 3000,
                         "a refused print is not counted, divided or guessed")

        # And a trace with no census line reports exactly what it did before:
        # no card.census metric, no census block, no refusal to read.
        plain = self.trace(
            "no-census.log",
            [clock_line("33.3", 50, "20.0", index=i) for i in range(2)]
            + [frame_line("30.0", "33.3", 3000, index=i) for i in range(3)])
        report = self.report(plain, "--json")
        self.assertEqual(
            [key for key in report["metrics"] if key.startswith("card.census.")],
            [], "a trace without a census line must not invent the series")
        self.assertNotIn("census", report["trace"])

        # And no census line may move anything else: the same trace with a
        # census print after each of its clock lines yields every other metric
        # unchanged, the same trace block (bar its hash) and no new trace
        # field on the side that has none. That is what "a census-free trace is
        # byte-identical to before this parser" comes to, measured.
        quiet = [clock_line("33.3", 50, "20.0", index=i) for i in range(2)]
        quiet.append(frame_line("30.0", "33.3", 3000, index=2))
        quiet.append(card_stats_line(CARD_STATS_PER_FRAME, index=2))
        loud = []
        for i in range(2):
            loud.append(clock_line("33.3", 50, "20.0", index=i))
            loud.extend(census_block(i, 2000))
        loud.append(frame_line("30.0", "33.3", 3000, index=2))
        loud.append(card_stats_line(CARD_STATS_PER_FRAME, index=2))
        quiet_report = self.report(self.trace("census-quiet.log", quiet),
                                  "--json")
        loud_report = self.report(self.trace("census-loud.log", loud), "--json")
        self.assertEqual(
            {key: record for key, record in loud_report["metrics"].items()
             if not key.startswith("card.census.")},
            quiet_report["metrics"],
            "a census line must move no other series")
        self.assertEqual(
            sorted(quiet_report["trace"]),
            ["clock_samples", "dropped_before_first_fps", "fps_samples", "path",
             "sha256"],
            "a trace without a census line gets no census field at all")
        quiet_trace = dict(quiet_report["trace"], sha256=None)
        loud_trace = dict(loud_report["trace"], sha256=None)
        quiet_trace.pop("path")
        loud_trace.pop("path")
        self.assertIn("census", loud_trace,
                      "the trace that printed the census carries its block")
        loud_trace.pop("census")
        self.assertEqual(loud_trace, quiet_trace,
                         "the census block is the only trace field it adds")
        quiet_text = self.run_tool(
            self.trace("census-quiet-text.log", quiet))
        self.assertEqual(quiet_text.returncode, 0,
                         quiet_text.stderr or quiet_text.stdout)
        # The *series*, not the word: the report names its own file, so the
        # trace's path spells "census" whatever the parser does.
        self.assertNotIn("card.census.", quiet_text.stdout)
        self.assertNotIn("census per frame", quiet_text.stdout)
        self.assertNotIn("journal gate", quiet_text.stdout)

        # The host prints the census *before* its own clock line (the call sits
        # beside `late_line`, the clock a line later). The rule counts clocks
        # between prints, so that order must give the same block and the same
        # numbers -- a rule that demanded a clock line first would refuse every
        # healthy tick.
        ordered = [frame_line("33.3", "30.0", 3000, index=0)]
        for i, values in enumerate(ticks):
            ordered.extend(tick_lines(i, values, census_first=True))
        ordered_report = self.report(self.trace("census-first.log", ordered),
                                     "--json")
        clock_first = self.report(path, "--json")
        self.assertEqual(ordered_report["trace"]["census"],
                         clock_first["trace"]["census"],
                         "the print order must not move the cadence")
        self.assertEqual(
            {key: record for key, record in ordered_report["metrics"].items()
             if key.startswith("card.census.")},
            {key: record for key, record in clock_first["metrics"].items()
             if key.startswith("card.census.")},
            "the print order must not move a number")

        # A copy line the pattern cannot read: the whole print is refused, so a
        # tick cannot answer for a lighter key than it had. The print's good
        # copy holds 4321 pieces and must not appear anywhere.
        unreadable = census_block(1, 4321)
        unreadable[1] = unreadable[1].replace(" pieces,", " pieces?,", 1)
        lines = [frame_line("33.3", "30.0", 3000, index=0),
                 clock_line("33.3", 50, "20.0", index=0)]
        lines.extend(census_block(0, 1000))       # first print: no divisor
        lines.append(clock_line("33.3", 50, "20.0", index=1))
        lines.extend(unreadable)
        lines.append(clock_line("33.3", 50, "20.0", index=2))
        lines.extend(census_block(2, 3000))
        report = self.report(self.trace("census-unreadable.log", lines),
                             "--json")
        census = report["trace"]["census"]
        self.assertEqual(census["accepted"], 1)
        self.assertEqual(census["refused"],
                         {"no_divisor_tick": 1, "not_one_tick": 0,
                          "unreadable_copy": 1, "inconsistent": 0})
        self.assertEqual(
            metric(report, "card.census.compared", PER_FRAME_SCOPE)["median"],
            3000, "the unreadable print must not be answered for")

        # And a trace whose only telemetry is a refused census print still
        # reports (exit 0, empty series): a refusal is data, and the gate is
        # what refuses to answer.
        lonely = self.trace("census-only.log",
                            [clock_line("33.3", 50, "20.0", index=0)]
                            + census_block(0, 7000))
        report = self.report(lonely, "--json")
        self.assertEqual(
            metric(report, "card.census.compared", PER_FRAME_SCOPE)["n"], 0)
        self.assertEqual(report["trace"]["census"]["accepted"], 0)
        self.assertEqual(self.run_tool(lonely, "--journal-gate").returncode, 2,
                         "the gate refuses an empty census, naming it")

    # ------------------------------------ 14: a drained census cannot pass

    def census_cadence_trace(self, name, meter_frames, drains, every_tick=False):
        """The real meter layout, with the census where the host prints it.

        A card-clock line on every tick, and the census block either on every
        tick (``every_tick``: what T008c must do, beside ``late_line``) or only
        where the five-second block runs. The second shape is what a print
        moved inside ``if five`` -- or put behind an ``if !five { return; }``
        -- produces, and it is T036's bug: a multi-tick accumulation divided by
        one tick's frames.
        """
        lines = []
        for i, frames in enumerate(meter_frames):
            lines.append(clock_line("35.0", 50, "20.0", index=i))
            if not every_tick and i not in drains:
                continue
            lines.append(frame_line("%.1f" % frames, "%.1f" % (1000.0 / frames),
                                    3000, index=i))
            lines.append(census_head(
                copies=1, declarations=1, declared=80000,
                declared_mb="5249.4", compared=79700, compared_mb="5229.8",
                covered_pieces=78400, fallback_pieces=1600, unknown_view=1000,
                unknown_stage=0, other_class=300, not_compared=300,
                marks=353, marks_compute=353, marks_unbounded=0, index=i))
            lines.append(census_copy(
                CENSUS_KEY, 80000, 1, 79700, 0, 78400, 78300, 100, 353, "cs",
                29, 79700, "dword 27, atomic 1, none 1", 1000, 0, 300, 300,
                marker=True, index=i))
            if i in drains:
                lines.append(card_stats_line(CARD_STATS_PER_FRAME, index=i))
                lines.append(compare_line(129052, "8457.6", 132, "8.6",
                                          index=i))
        return self.trace(name, lines)

    def test_14_the_census_cannot_pass_on_a_drained_basis(self):
        """A census print in the five-second block is refused, not averaged in.

        Same bug class as T036: a counter drained inside ``if five`` collects
        several meter ticks and is divided by the frames of one. The census
        line cannot say which it is, so the trace's cadence decides -- the
        print must sit on its own meter tick. Here it sits only on the
        five-second lines, so nothing is accepted, and the gate refuses to
        answer rather than reading an inflated rate. A capture that *begins*
        just before a five-second boundary is the same mistake in disguise, and
        is refused for the same reason: its first print has no previous print
        to fix the divisor.
        """
        meter_frames = [14, 14, 15, 13, 10, 15, 14, 5, 14, 16, 15, 13]
        drains = {4, 9}
        five = self.census_cadence_trace("census-in-five.log", meter_frames,
                                         drains)
        report = self.report(five, "--json")

        census = report["trace"]["census"]
        self.assertEqual(census["ticks"], len(meter_frames))
        self.assertEqual(census["accepted"], 0,
                         "a print covering several meter ticks is not a rate")
        self.assertEqual(census["refused"],
                         {"no_divisor_tick": 1, "not_one_tick": len(drains) - 1,
                          "unreadable_copy": 0, "inconsistent": 0})
        drained = metric(report, "card.census.compared", PER_FRAME_SCOPE)
        self.assertEqual(drained["n"], 0, "drain samples must be zero")
        self.assertIsNone(drained["median"],
                          "an empty series is null, never a fabricated zero")
        self.assertIs(drained.get("per_frame"), True)

        gate = self.run_tool(five, "--journal-gate")
        self.assertEqual(gate.returncode, 2, gate.stderr or gate.stdout)
        message = (gate.stderr or "") + (gate.stdout or "")
        self.assertIn("census", message.lower())
        self.assertIn("refused", message.lower(),
                      "the refusal must say what it refused: %r" % message)

        # The control that says the fixture decides, not the scanner: the same
        # ticks with the print on every tick are accepted, one per tick after
        # the capture's first print, which is always refused.
        every = self.census_cadence_trace("census-every-tick.log",
                                          meter_frames, drains,
                                          every_tick=True)
        report = self.report(every, "--json")
        self.assertEqual(report["trace"]["census"]["accepted"],
                         len(meter_frames) - 1)
        accepted = metric(report, "card.census.compared", PER_FRAME_SCOPE)
        self.assertEqual(accepted["n"], len(meter_frames) - 1)
        self.assertEqual(accepted["median"], 79700)

        # The capture that starts one tick before a five-second boundary. The
        # old rule read its first print's five ticks as one sample, so P was
        # five times the rate the trace measured; the gate then needed only
        # that one sample to answer. Now the first print has no divisor and the
        # second still covers four ticks, so no sample survives.
        lines = [clock_line("35.0", 50, "20.0", index=0)]
        lines.extend(census_block(0, 79700))
        for i in range(1, 5):
            lines.append(clock_line("35.0", 50, "20.0", index=i))
        lines.extend(census_block(5, 79700))
        lines.append(card_stats_line(CARD_STATS_PER_FRAME, index=6))
        lines.append(traffic_head(index=7))
        lines.append(traffic_copy(CENSUS_KEY, "1.55", 2781, GATE_FETCHED_MB,
                                  GATE_FETCHED_PIECES, index=7))
        mid = self.trace("census-mid-capture.log", lines)
        report = self.report(mid, "--json")
        self.assertEqual(report["trace"]["census"]["accepted"], 0,
                         "a capture's first print has no divisor of its own")
        self.assertEqual(report["trace"]["census"]["refused"],
                         {"no_divisor_tick": 1, "not_one_tick": 1,
                          "unreadable_copy": 0, "inconsistent": 0})
        self.assertEqual(self.run_tool(mid, "--journal-gate").returncode, 2,
                         "the gate must not answer from a sound-looking print "
                         "that covers four ticks")

    # ------------------------------------------- 15: the journal gate, named

    def journal_trace(self, name, ticks=None, t_pieces=GATE_T_PIECES,
                      fetched_mb=GATE_FETCHED_MB,
                      fetched_pieces=GATE_FETCHED_PIECES, traffic=True,
                      label="not compared", stats_every=None, t_series=None):
        """A trace carrying the gate's inputs for ``CENSUS_KEY``.

        ``ticks`` is one dict per meter tick of the key's census numbers (see
        ``GATE_TICK``); the traffic block supplies ``F``. ``stats_every`` puts a
        CARD_STATS line on every ``stats_every``-th tick (the host prints one
        every five seconds) and otherwise a single one at the end, which is what
        supplies ``T`` -- and, at thirty samples, the un-suffixed metric key.
        ``t_series`` replaces that with one CARD_STATS line per value, in the
        order given: the menu's zeros then the world's values, which is the
        shape ``T``'s population is read from and what ``stats_every`` cannot
        express.
        """
        if ticks is None:
            ticks = [dict(GATE_TICK) for _ in range(3)]
        lines = []
        for i, tick in enumerate(ticks):
            pieces = tick["pieces"]
            fallback = (tick["unknown_view"] + tick["unknown_stage"]
                        + tick["other_class"] + tick["not_compared"])
            lines.append(clock_line("35.0", 50, "20.0", index=i))
            lines.append(frame_line("15.0", "66.7", 3000, index=i))
            lines.append(census_head(
                copies=1, declarations=tick["declarations"], declared=pieces,
                declared_mb="%.1f" % (pieces * 65536.0 / 1e6),
                compared=tick["compared"],
                compared_mb="%.1f" % (tick["compared"] * 65536.0 / 1e6),
                covered_pieces=tick["covered"], fallback_pieces=fallback,
                unknown_view=tick["unknown_view"],
                unknown_stage=tick["unknown_stage"],
                other_class=tick["other_class"],
                not_compared=tick["not_compared"], marks=tick["marks"],
                marks_compute=tick["marks"],
                marks_unbounded=tick["marks_unbounded"], index=i,
                label=label))
            lines.append(census_copy(
                CENSUS_KEY, pieces, tick["declarations"], tick["compared"], 0,
                tick["covered"], tick["covered_compute"],
                tick["covered_pixel"], tick["marks"], "cs",
                tick["declarations"], pieces,
                "dword %d" % tick["declarations"], tick["unknown_view"],
                tick["unknown_stage"], tick["other_class"],
                tick["not_compared"], unbounded=tick["marks_unbounded"],
                marker=True, index=i, label=label))
            if t_series is None and stats_every and i % stats_every == 0:
                lines.append(card_stats_line(t_pieces, index=100 + i))
        if t_series is not None:
            for offset, pieces in enumerate(t_series):
                lines.append(card_stats_line(pieces, index=200 + offset))
        elif stats_every is None:
            lines.append(card_stats_line(t_pieces, index=90))
        if traffic:
            lines.append(traffic_head(index=91))
            lines.append(traffic_copy(CENSUS_KEY, "1.55", 2781, fetched_mb,
                                      fetched_pieces, index=91))
        return self.trace(name, lines)

    def test_15_the_journal_gate_is_computable(self):
        """One run, one key, every term of section 5 named: GO or STOP.

        The gate exists so a run's journal decision is arithmetic over its own
        trace rather than a judgement: each term is reported with the value
        and the bound it was compared against, a STOP names every term that
        failed and never collapses to a boolean, and an input the text cannot
        settle refuses the question instead of defaulting it.
        """
        path = self.journal_trace("gate-go.log")
        report = self.report(path, "--json", "--journal-gate")
        gate = report["journal_gate"]
        self.assertEqual(gate["verdict"], "GO", gate)
        self.assertEqual(gate["failed"], [])
        self.assertEqual(gate["key"], CENSUS_KEY,
                         "the gate names the one key it answered for")
        self.assertEqual(set(gate["terms"]), set(GATE_TERMS),
                         "every term must be reported, so none passes unseen")
        for term, name in GATE_TERMS.items():
            with self.subTest(term=term):
                record = gate["terms"][term]
                self.assertEqual(record["term"], name)
                self.assertIs(record["ok"], True, record)

        samples = gate["samples"]
        self.assertEqual(samples["p"], 79700)
        self.assertEqual(samples["t"], GATE_T_PIECES)
        self.assertAlmostEqual(samples["f"],
                               float(GATE_FETCHED_MB) * 1e6 / 65536.0,
                               places=2)
        self.assertAlmostEqual(samples["d"], 78400 / 80000.0, places=4)
        self.assertAlmostEqual(samples["u"], 1000 / 80000.0, places=4)
        self.assertEqual(samples["m"], 353)
        self.assertAlmostEqual(samples["d_p10"], 0.98, places=4)
        self.assertEqual(samples["ticks"], 2,
                         "three ticks, and the capture's first print refused")
        self.assertEqual(samples["declarations"], 29)
        self.assertAlmostEqual(samples["per_declaration_mb"],
                               80000 * 65536.0 / 29 / 1e6, places=1)

        text = self.run_tool(path, "--journal-gate")
        self.assertEqual(text.returncode, 0, text.stderr or text.stdout)
        self.assertIn("journal gate: GO", text.stdout)
        for name in GATE_TERMS.values():
            self.assertIn(name, text.stdout,
                          "text mode must print every term it judged")

        # D one step below its floor: STOP, and D is the term named.
        weaker = gate_tick(covered=47000, covered_compute=47000,
                           covered_pixel=0, other_class=0, not_compared=32000)
        path = self.journal_trace("gate-d.log", [weaker] * 3)
        gate = self.report(path, "--json", "--journal-gate")["journal_gate"]
        self.assertEqual(gate["verdict"], "STOP")
        self.assertEqual(gate["failed"], ["d"],
                         "only D moved; a term that fails on its own must be "
                         "the only one named")
        self.assertIs(gate["terms"]["d"]["ok"], False)
        self.assertAlmostEqual(gate["terms"]["d"]["value"], 47000 / 80000.0,
                               places=4)
        self.assertAlmostEqual(gate["terms"]["d"]["threshold"], 0.60, places=4)
        self.assertLess(gate["terms"]["d"]["value"],
                        gate["terms"]["d"]["threshold"])
        text = self.run_tool(path, "--journal-gate")
        self.assertEqual(text.returncode, 0,
                         "a STOP is a finding, not a usage error")
        self.assertIn("journal gate: STOP", text.stdout)
        self.assertIn("D >= 0.60", text.stdout,
                      "the STOP must name the term, not just the verdict")

        # Section 5's bounds are inclusive: D at exactly 0.60 holds and U at
        # exactly 0.25 holds. A `>` where the text says `>=` would pass every
        # fixture above and fail here.
        edge = gate_tick(covered=48000, covered_compute=48000,
                         covered_pixel=0, other_class=0, not_compared=31000)
        gate = self.report(self.journal_trace("gate-d-edge.log", [edge] * 3),
                           "--json", "--journal-gate")["journal_gate"]
        self.assertEqual(gate["verdict"], "GO", gate)
        self.assertAlmostEqual(gate["terms"]["d"]["value"], 0.60, places=4)
        self.assertIs(gate["terms"]["d"]["ok"], True,
                      "D = 0.60 is on the bound, and the bound is inclusive")

        edge = gate_tick(covered=58000, covered_compute=58000,
                         covered_pixel=0, unknown_view=20000, other_class=1900,
                         not_compared=100)
        gate = self.report(self.journal_trace("gate-u-edge.log", [edge] * 3),
                           "--json", "--journal-gate")["journal_gate"]
        self.assertEqual(gate["verdict"], "GO", gate)
        self.assertAlmostEqual(gate["terms"]["u"]["value"], 0.25, places=4)
        self.assertIs(gate["terms"]["u"]["ok"], True,
                      "U = 0.25 is on the bound, and the bound is inclusive")

        # Every other term, as its own control: one trace each, failing that
        # term and nothing else. A term that silently disappeared, or that can
        # never fail, would leave the run passing on the terms that remain.
        controls = (
            ("u", [gate_tick(covered=54000, covered_compute=54000,
                             covered_pixel=0, unknown_view=24000,
                             other_class=1700, not_compared=300)] * 3,
             GATE_T_PIECES, GATE_FETCHED_MB, GATE_FETCHED_PIECES),
            # 600 MB of 64 KiB pieces a frame is 9,155: P is under ten times F.
            ("p_f", None, GATE_T_PIECES, "600.00", 9000),
            ("p_floor", [gate_tick(pieces=1000, compared=900, covered=900,
                                   covered_compute=900, covered_pixel=0,
                                   unknown_view=100, other_class=0,
                                   not_compared=0, marks=200)] * 3,
             3000, GATE_FETCHED_MB, GATE_FETCHED_PIECES),
            ("p_t", None, 400000, GATE_FETCHED_MB, GATE_FETCHED_PIECES),
            ("m", [gate_tick(marks=25000)] * 3, GATE_T_PIECES,
             GATE_FETCHED_MB, GATE_FETCHED_PIECES),
            ("m_compute", [gate_tick(covered_compute=40000,
                                     covered_pixel=38400)] * 3,
             GATE_T_PIECES, GATE_FETCHED_MB, GATE_FETCHED_PIECES),
            # Nine ticks at 0.98 and one at 0.45: the median holds, the tenth
            # percentile does not.
            ("d_p10", [dict(GATE_TICK),
                       gate_tick(covered=36000, covered_compute=36000,
                                 covered_pixel=0, other_class=43000,
                                 not_compared=0)]
             + [dict(GATE_TICK) for _ in range(8)],
             GATE_T_PIECES, GATE_FETCHED_MB, GATE_FETCHED_PIECES),
            # Section 5's special STOPs, one trace each: a copy already joined
            # (declarations 1), a workload whose declarations are all under a
            # MiB (200 declarations of 0.66 MB), and coverage from pixel stages
            # only with no marks ceiling.
            ("joined", [gate_tick(declarations=1)] * 3, GATE_T_PIECES,
             GATE_FETCHED_MB, GATE_FETCHED_PIECES),
            ("workload", [gate_tick(pieces=2000, declarations=200,
                                    compared=1900, covered=1900,
                                    covered_compute=1900, covered_pixel=0,
                                    unknown_view=100, other_class=0,
                                    not_compared=0, marks=100)] * 3,
             5000, GATE_FETCHED_MB, GATE_FETCHED_PIECES),
            ("pixel_only", [gate_tick(covered_compute=0, covered_pixel=78400,
                                      marks_unbounded=1)] * 3,
             GATE_T_PIECES, GATE_FETCHED_MB, GATE_FETCHED_PIECES),
        )
        for term, ticks, t_pieces, fetched_mb, fetched_pieces in controls:
            with self.subTest(term=term):
                path = self.journal_trace("gate-%s.log" % term, ticks,
                                          t_pieces=t_pieces,
                                          fetched_mb=fetched_mb,
                                          fetched_pieces=fetched_pieces)
                gate = self.report(path, "--json", "--journal-gate")["journal_gate"]
                self.assertEqual(gate["verdict"], "STOP", gate)
                # pixel_only names the same fact as m_compute from the other
                # side (no compute-declared coverage), so both are named; every
                # other control fails on its own term and nothing else.
                expected = (["m_compute", "pixel_only"]
                            if term == "pixel_only" else [term])
                self.assertEqual(gate["failed"], expected,
                                 "%s must be named, not %s"
                                 % (expected, gate["failed"]))
                self.assertIs(gate["terms"][term]["ok"], False,
                              gate["terms"][term])

        # Inputs the text cannot settle are refused, never defaulted: a key
        # traffic did not name is not F = 0, and fetched pieces with no bytes
        # is not a count the bytes can carry.
        without = self.journal_trace("gate-no-traffic.log", traffic=False)
        proc = self.run_tool(without, "--journal-gate")
        self.assertEqual(proc.returncode, 2, proc.stderr or proc.stdout)
        self.assertIn("traffic",
                      ((proc.stderr or "") + (proc.stdout or "")).lower())

        contradicting = self.journal_trace("gate-fetch.log", fetched_mb="0.00",
                                           fetched_pieces=10)
        proc = self.run_tool(contradicting, "--journal-gate")
        self.assertEqual(proc.returncode, 2, proc.stderr or proc.stdout)
        self.assertIn("fetched",
                      ((proc.stderr or "") + (proc.stdout or "")).lower())

        # Opt-in: without the flag the report is what it was (track_run.py
        # reads parse_trace's metrics and must not see a new verdict).
        plain = self.run_tool(contradicting, "--json")
        self.assertEqual(plain.returncode, 0, plain.stderr or plain.stdout)
        self.assertNotIn("journal_gate", json.loads(plain.stdout))
        self.assertEqual(
            [key for key in json.loads(plain.stdout)["metrics"]
             if "journal" in key], [])

    # ------------------------------- 16: the fallback's label is not its name

    def test_16_a_fallback_label_is_not_the_series_name(self):
        """T008c renames the fourth fallback label; the bucket is the same one.

        Before T008c the line says "not compared", after it "no twin", for the
        piece the compare does not pay for -- fetched whole, or with no
        "before" side to compare against. The stored term is `not_compared`
        because it names the bucket and not the wording, so a trace recorded
        under either spelling must parse to the same series and answer the
        same gate: an older trace stays readable, and a label cannot move a
        number.
        """
        before = self.journal_trace("census-label-old.log",
                                    label="not compared")
        after = self.journal_trace("census-label-new.log", label="no twin")
        old_report = self.report(before, "--json")
        new_report = self.report(after, "--json")

        head = metric(old_report, "card.census.not_compared", PER_FRAME_SCOPE)
        self.assertEqual(head["median"], GATE_TICK["not_compared"],
                         "the old spelling must still carry the bucket")
        self.assertEqual(
            metric(new_report, "card.census.not_compared", PER_FRAME_SCOPE),
            head, "the new spelling must land on the same stored term")
        key_scope = census_key_scope(CENSUS_KEY)
        self.assertEqual(
            metric(new_report, "card.census.not_compared", key_scope),
            metric(old_report, "card.census.not_compared", key_scope))
        self.assertEqual(new_report["metrics"], old_report["metrics"],
                         "a label is not a number: every series must match")
        self.assertEqual(new_report["trace"]["census"],
                         old_report["trace"]["census"])

        old_gate = self.report(before, "--json", "--journal-gate")
        new_gate = self.report(after, "--json", "--journal-gate")
        self.assertEqual(new_gate["journal_gate"], old_gate["journal_gate"],
                         "a label cannot move the journal gate")
        self.assertEqual(old_gate["journal_gate"]["verdict"], "GO")
        # The wording must not reach the report's own lines either.
        old_text = self.run_tool(before).stdout.splitlines()
        new_text = self.run_tool(after).stdout.splitlines()
        self.assertEqual([line for line in old_text if "not_compared" in line],
                         [line for line in new_text if "not_compared" in line],
                         "both spellings must print the same series lines")
        self.assertTrue([line for line in new_text if "not_compared" in line],
                        "the bucket must be on the report at all")

    # --------------------------------- 17: a short series still resolves

    def test_17_a_short_series_still_resolves(self):
        """The (n=K) suffix is a label, not a different key.

        Every series is stored as `<name>[<scope>]`, and when the window holds
        fewer samples than asked for, `scoped_key` puts the count *inside* the
        brackets: `<name>[<scope>(n=1)]`. A gate input read through that label
        must resolve for a one-sample series exactly as it does for a full
        window -- a synthetic trace is short by construction, a production
        trace is not, so a resolver that only works at length 30 would be green
        here and dead in a run.
        """
        short = self.journal_trace("gate-two-ticks.log",
                                   [dict(GATE_TICK) for _ in range(2)])
        full = self.journal_trace("gate-thirty-one-ticks.log",
                                  [dict(GATE_TICK) for _ in range(31)],
                                  stats_every=1)
        short_report = self.report(short, "--json", "--journal-gate")
        full_report = self.report(full, "--json", "--journal-gate")

        self.assertIn("(n=1)", metric_key(short_report, "card.pieces_compared",
                                          PER_FRAME_SCOPE),
                      "the short fixture must exercise the suffixed key")
        self.assertIn("(n=1)", metric_key(short_report, "card.census.compared",
                                          PER_FRAME_SCOPE))
        self.assertEqual(metric_key(full_report, "card.pieces_compared",
                                    PER_FRAME_SCOPE),
                         "card.pieces_compared[per_frame.last30]",
                         "thirty samples take the un-suffixed branch")
        self.assertEqual(metric_key(full_report, "card.census.compared",
                                    PER_FRAME_SCOPE),
                         "card.census.compared[per_frame.last30]")
        self.assertEqual(metric_key(full_report, "card.census.compared",
                                    census_key_scope(CENSUS_KEY)),
                         "card.census.compared[per_frame.last30.%s]"
                         % CENSUS_KEY)

        short_gate = short_report["journal_gate"]
        full_gate = full_report["journal_gate"]
        self.assertEqual(short_gate["verdict"], "GO")
        self.assertEqual(short_gate["samples"]["ticks"], 1)
        self.assertEqual(full_gate["samples"]["ticks"], 30)
        self.assertEqual(
            {key: value for key, value in full_gate["samples"].items()
             if key != "ticks"},
            {key: value for key, value in short_gate["samples"].items()
             if key != "ticks"},
            "one sample must resolve to the same numbers as thirty")
        self.assertEqual(full_gate["terms"], short_gate["terms"])
        self.assertEqual(short_gate["samples"]["t"], GATE_T_PIECES,
                         "T must be found under the (n=1) label")

    # ------------------------------- 18: the window the report prints

    def test_18_the_gate_reads_the_window_the_report_prints(self):
        """P and T are one population, and p10 is not the minimum.

        The report prints `per_frame.last30`, so on a run longer than thirty
        ticks the gate's P must be the number printed above it. A gate that
        averaged the whole run would answer 55000 here while the line said
        10000 -- and would pass P/T on a run whose last thirty ticks fail it.
        The second half pins the p10 formula at a length where `min()` is a
        different number.
        """
        early = gate_tick(pieces=120000, compared=100000, covered=117600,
                          covered_compute=117500, covered_pixel=100,
                          unknown_view=1000, other_class=300, not_compared=1100)
        late = gate_tick(pieces=20000, compared=10000, covered=18600,
                         covered_compute=18500, covered_pixel=100,
                         unknown_view=1000, other_class=300, not_compared=100)
        path = self.journal_trace("gate-window.log",
                                  [early] * 30 + [late] * 31, stats_every=1)
        report = self.report(path, "--json", "--journal-gate")

        printed = metric(report, "card.census.compared", PER_FRAME_SCOPE)
        self.assertEqual(printed["n"], 30, "the printed series is the window")
        self.assertEqual(printed["median"], 10000)
        gate = report["journal_gate"]
        self.assertEqual(gate["samples"]["p"], printed["median"],
                         "the gate's P is the number printed above it")
        self.assertEqual(gate["samples"]["t"], GATE_T_PIECES)
        self.assertEqual(gate["failed"], ["p_t"],
                         "P/T is 0.10 on the window and 0.55 on the whole run")
        self.assertAlmostEqual(gate["terms"]["p_t"]["value"], 0.10, places=4)

        # p10 at n=11 is sorted[int(0.1*10)] -- the second-lowest. One low
        # tick must not be read as the tenth percentile; that would be min().
        low = gate_tick(covered=36000, covered_compute=36000, covered_pixel=0,
                        other_class=43000, not_compared=0)
        # The low tick sits after the refused first print, so it is inside the
        # accepted window: one low among eleven, not eleven highs.
        path = self.journal_trace("gate-p10.log",
                                  [dict(GATE_TICK)] + [low]
                                  + [dict(GATE_TICK) for _ in range(10)])
        gate = self.report(path, "--json", "--journal-gate")["journal_gate"]
        self.assertEqual(gate["samples"]["ticks"], 11)
        self.assertAlmostEqual(gate["samples"]["d_p10"], 0.98, places=4,
                               msg="min() would say 0.45 here")
        self.assertIs(gate["terms"]["d_p10"]["ok"], True)
        self.assertEqual(gate["verdict"], "GO", gate)

    # ---------------------- 19/20: what a pixel share does, and does not, do

    def test_19_a_pixel_share_does_not_stop_a_compute_covered_key(self):
        """`+gfx` is reported, not judged: section 5 permits a pixel share.

        The host prints `+gfx` when *any* pixel-stage pending mark exists
        (cardcensus prints it from `pending.unbounded`), so a key at 99.5%
        compute-covered with a trace of pixel coverage carries it. Section 5
        stops only when the covered share is pixel *only*; the 80/20 split is
        `m_compute`'s job. Reading the flag as a condition would stop a run
        section 5 passes, which is the one direction this gate must not err in
        ... but it must not err in either: a STOP on a permitted run wastes the
        mechanism's only gate.
        """
        tick = gate_tick(declarations=30, pieces=80000, covered=78400,
                         covered_compute=78000, covered_pixel=400,
                         marks_unbounded=1)
        report = self.report(self.journal_trace("gate-gfx.log", [tick] * 3),
                             "--json", "--journal-gate")
        gate = report["journal_gate"]
        self.assertEqual(gate["verdict"], "GO", gate)
        self.assertEqual(gate["failed"], [])
        self.assertAlmostEqual(gate["terms"]["pixel_only"]["value"],
                               78000 / 78400.0, places=4)
        self.assertIs(gate["terms"]["pixel_only"]["ok"], True,
                      "99.5% compute-covered is not pixel-only")
        self.assertAlmostEqual(gate["samples"]["pixel_share"],
                               400 / 78400.0, places=4)
        self.assertEqual(gate["samples"]["marks_unbounded"], 1,
                         "the flag is a sample, not a condition")
        text = self.run_tool(self.journal_trace("gate-gfx-text.log",
                                               [tick] * 3), "--journal-gate")
        self.assertIn("journal gate: GO", text.stdout)
        self.assertIn("marks unbounded 1", text.stdout,
                      "text mode must state the flag it read")

    def test_20_pixel_only_coverage_stops_the_gate(self):
        """Coverage from pixel stages only: section 5's third special STOP."""
        tick = gate_tick(covered_compute=0, covered_pixel=78400)
        gate = self.report(self.journal_trace("gate-pixel-only.log",
                                              [tick] * 3),
                           "--json", "--journal-gate")["journal_gate"]
        self.assertEqual(gate["verdict"], "STOP")
        self.assertEqual(gate["failed"], ["m_compute", "pixel_only"],
                         "no compute-declared coverage: both name it")
        self.assertEqual(gate["terms"]["pixel_only"]["value"], 0.0)
        self.assertIs(gate["terms"]["pixel_only"]["ok"], False)
        text = self.run_tool(self.journal_trace("gate-pixel-only-text.log",
                                                [tick] * 3), "--journal-gate")
        self.assertIn("journal gate: STOP", text.stdout)
        self.assertIn("compute share of covered > 0", text.stdout,
                      "the STOP must name the term")

    # ------------------- 21: a print is read only when its lines agree

    def test_21_the_census_lines_must_agree_and_name_a_copy(self):
        """One tick's lines must describe one tick, and a print must name a key.

        A head that counts one copy and is followed by two, or a copy declaring
        more than the tick's whole, is a print this parser does not understand:
        it is refused as `inconsistent` rather than standing in for a sounder
        sample. A head with no copy line is accepted -- nothing disagrees with
        it -- but it names no key, so the gate refuses to answer.
        """
        def head_line(index, declared, compared, copies=1):
            return census_head(
                copies=copies, declarations=1, declared=declared,
                declared_mb="%.1f" % (declared * 65536.0 / 1e6),
                compared=compared,
                compared_mb="%.1f" % (compared * 65536.0 / 1e6),
                covered_pieces=compared, fallback_pieces=declared - compared,
                unknown_view=0, unknown_stage=0, other_class=0,
                not_compared=declared - compared, marks=0, marks_compute=0,
                marks_unbounded=0, index=index)

        def copy_line(index, pieces, key=CENSUS_KEY):
            return census_copy(key, pieces, 1, pieces, 0, pieces, pieces, 0, 0,
                               "cs", 1, pieces, "dword 1", 0, 0, 0, 0,
                               index=index)

        def trace_with_bad_print(name, bad):
            """A refused first print, the bad print, then a sound one."""
            lines = [frame_line("33.3", "30.0", 3000, index=0),
                     clock_line("33.3", 50, "20.0", index=0)]
            lines.extend(census_block(0, 1000))     # first print: no divisor
            lines.append(clock_line("33.3", 50, "20.0", index=1))
            lines.extend(bad)
            lines.append(clock_line("33.3", 50, "20.0", index=2))
            lines.extend(census_block(2, 3000))     # sound
            return self.trace(name, lines)

        # (a) a head that counted one copy, followed by two copy lines.
        both = [head_line(1, 2000, 2000),
                copy_line(1, 1000),
                copy_line(1, 1000, key=CENSUS_OTHER_KEY)]
        report = self.report(trace_with_bad_print("census-two-copies.log",
                                                  both), "--json")
        census = report["trace"]["census"]
        self.assertEqual(census["accepted"], 1)
        self.assertEqual(census["refused"],
                         {"no_divisor_tick": 1, "not_one_tick": 0,
                          "unreadable_copy": 0, "inconsistent": 1})
        self.assertEqual(census["keys"], [CENSUS_KEY],
                         "no key may be read from the refused print")
        self.assertEqual(
            metric(report, "card.census.compared", PER_FRAME_SCOPE)["median"],
            3000, "the refused print's numbers must not be answered for")

        # (b) a copy declaring more pieces than the tick's whole.
        oversized = [head_line(1, 1000, 800), copy_line(1, 2000)]
        report = self.report(trace_with_bad_print("census-big-copy.log",
                                                  oversized), "--json")
        census = report["trace"]["census"]
        self.assertEqual(census["accepted"], 1)
        self.assertEqual(census["refused"]["inconsistent"], 1)
        self.assertEqual(
            metric(report, "card.census.compared", PER_FRAME_SCOPE)["median"],
            3000)

        # (c) a head with no copy line: accepted, but it names no key, so the
        # gate refuses to answer rather than answering for nothing.
        lines = [clock_line("33.3", 50, "20.0", index=0)]
        lines.extend(census_block(0, 1000))         # first print: no divisor
        lines.append(clock_line("33.3", 50, "20.0", index=1))
        lines.append(head_line(1, 1000, 800))
        lines.append(card_stats_line(CARD_STATS_PER_FRAME, index=2))
        path = self.trace("census-head-only.log", lines)
        report = self.report(path, "--json")
        self.assertEqual(report["trace"]["census"]["accepted"], 1)
        self.assertEqual(report["trace"]["census"]["keys"], [])
        gate = self.run_tool(path, "--journal-gate")
        self.assertEqual(gate.returncode, 2, gate.stderr or gate.stdout)
        self.assertIn("no copy",
                      ((gate.stderr or "") + (gate.stdout or "")).lower(),
                      "the refusal must say what it could not find")

    # --------------------- 22-25: T's population is the nonzero samples

    def test_22_the_menu_zeros_are_not_part_of_t(self):
        """run109's shape: ten zeros, then seven world values, and P/T holds.

        `T` is the denominator of `P/T`, and a CARD_STATS sample that says 0
        pieces compared on the card is not a measurement of the compare rate:
        it is the menu (or a load), where the card is not comparing yet.
        run109's seventeen samples were ten such zeros and seven world values
        of 4,938-47,495; an all-sample median gave T = 0, so P/T was null and
        failed whatever the game did. The gate reads the last 30 *nonzero*
        samples as its population, so T is the world's median here and `p_t`
        holds. The report's own series is not re-populated: it still medians
        all seventeen, zeros included, which is the line the text report
        prints and what track_run.py reads. The count discarded is carried in
        the gate's samples and printed beside the value, so a STOP can be
        traced to the window T was taken from and the zeros left out of it.
        """
        series = (0,) * RUN109_MENU_ZEROS + RUN109_WORLD_T
        path = self.journal_trace("gate-t-run109.log", t_series=series)
        report = self.report(path, "--json", "--journal-gate")

        gate = report["journal_gate"]
        samples = gate["samples"]
        self.assertEqual(samples["t"], RUN109_T_MEDIAN,
                         "T is the world values' median, not the zeros'")
        self.assertEqual(samples["t_dropped"], RUN109_MENU_ZEROS,
                         "every zero sample is dropped, and counted")
        self.assertAlmostEqual(gate["terms"]["p_t"]["value"],
                               79700 / float(RUN109_T_MEDIAN), places=6)
        self.assertIs(gate["terms"]["p_t"]["ok"], True, gate["terms"]["p_t"])
        self.assertEqual(gate["verdict"], "GO", gate)
        self.assertEqual(gate["failed"], [], gate)

        # The series is not the term's population: seventeen samples, a zero
        # median, exactly what it was before this rule.
        series_record = metric(report, "card.pieces_compared", PER_FRAME_SCOPE)
        self.assertEqual(series_record["n"], len(series))
        self.assertEqual(series_record["median"], 0,
                         "the report's series still medians the zeros in")

        text = self.run_tool(path, "--journal-gate")
        self.assertEqual(text.returncode, 0, text.stderr or text.stdout)
        self.assertIn("t=%d" % RUN109_T_MEDIAN, text.stdout,
                      "the printed T is the value the term judged")
        self.assertIn("nonzero median", text.stdout,
                      "the line must say the population is the nonzero "
                      "samples")
        self.assertIn("%d zero samples dropped" % RUN109_MENU_ZEROS,
                      text.stdout,
                      "the line must name the samples it discarded")

    def test_23_an_all_zero_card_compare_refuses_the_gate(self):
        """Every sample says 0 pieces compared: T has no population, exit 2.

        The zero rule must not become a zero default. A trace whose every
        CARD_STATS sample is 0 -- a menu-only capture, or a card that never
        compared -- has no nonzero sample to median, and T = 0 would make P/T
        null: a STOP that reads like the game's fault. The gate refuses
        instead, naming the input, as it does for any other uncomputable.
        """
        path = self.journal_trace("gate-t-all-zero.log", t_series=[0] * 12)
        proc = self.run_tool(path, "--journal-gate")
        self.assertEqual(proc.returncode, 2, proc.stderr or proc.stdout)
        message = (proc.stderr or "") + (proc.stdout or "")
        self.assertIn("pieces compared on the card", message,
                      "the refusal must name the line it could not read: %r"
                      % message)
        self.assertIn("nonzero", message.lower(),
                      "the refusal must say what it needed: %r" % message)

    def test_24_scattered_zeros_are_dropped_before_the_window(self):
        """Zeros anywhere in the trace are not samples of the compare rate.

        Thirty world values (1,000..1,029) with thirty menu zeros scattered
        among them, the last twenty in the run's tail. T is the median of the
        last 30 *nonzero* samples -- 1,000..1,029, so 1,014.5 -- and not of the
        last 30 lines, which are twenty zeros and the values 1,020..1,029 and
        median 0. The window is thirty observations of the quantity, so a menu
        that eats the tail of the run cannot pull the denominator down; a rule
        that windowed first and dropped after would answer 0 here and leave
        run109's defect in place for any menu-heavy tail.
        """
        series = [1000 + i for i in range(10)]    # 1,000..1,009, world
        for i in range(10):                       # 1,010..1,019, one zero each
            series.extend((0, 1010 + i))
        for i in range(10):                       # 1,020..1,029, two zeros
            series.extend((0, 0, 1020 + i))
        path = self.journal_trace("gate-t-scattered.log", t_series=series)
        gate = self.report(path, "--json", "--journal-gate")["journal_gate"]
        samples = gate["samples"]
        self.assertEqual(samples["t"], 1014.5,
                         "the last 30 nonzero samples are 1,000..1,029")
        self.assertEqual(samples["t_dropped"], 30,
                         "every zero the window passes is dropped and counted")
        self.assertIs(gate["terms"]["p_t"]["ok"], True, gate["terms"]["p_t"])
        self.assertEqual(gate["verdict"], "GO", gate)
        text = self.run_tool(path, "--journal-gate")
        self.assertIn("30 zero samples dropped", text.stdout,
                      "the printed line names the count for this window")

    def test_25_the_nonzero_rule_keeps_the_recorded_verdicts(self):
        """The GO fixture and the P/T control answer what they answered.

        The rule is a population change, not a bound change: a trace with no
        zeros in it -- every gate fixture in this file but 22-24 -- must give
        the same T and the same verdict as before. The GO fixture still holds,
        the 400,000-sample control still stops on `p_t` alone, and both report
        that they dropped nothing.
        """
        path = self.journal_trace("gate-t-go-control.log")
        gate = self.report(path, "--json", "--journal-gate")["journal_gate"]
        self.assertEqual(gate["verdict"], "GO", gate)
        self.assertEqual(gate["failed"], [], gate)
        self.assertEqual(gate["samples"]["t"], GATE_T_PIECES)
        self.assertEqual(gate["samples"].get("t_dropped"), 0,
                         "a nonzero-only trace drops nothing")

        path = self.journal_trace("gate-t-pt-control.log", t_pieces=400000)
        gate = self.report(path, "--json", "--journal-gate")["journal_gate"]
        self.assertEqual(gate["verdict"], "STOP", gate)
        self.assertEqual(gate["failed"], ["p_t"], gate)
        self.assertEqual(gate["samples"]["t"], 400000)
        self.assertEqual(gate["samples"].get("t_dropped"), 0)


if __name__ == "__main__":
    unittest.main()
