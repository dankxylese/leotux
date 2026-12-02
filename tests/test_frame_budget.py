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
  exit 0  report produced
  exit 2  unusable input: no recognized frame or telemetry samples at all, or
          --require-world on a menu-only trace (no sample reaches the draws floor)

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


if __name__ == "__main__":
    unittest.main()
