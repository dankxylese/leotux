#!/usr/bin/env python3
"""Report comparable frame-budget metrics from VIctory trace logs.

Two bases, never mixed. Per-frame series come from counters the host drains on
the same meter line it divides by ("every second"); the declaration compare
block ("card compare by declaration") is drained on the five-second line and
divided by one second's frames, so it is reported as raw totals under
`drained.last30`, marked `"per_frame": false`, and kept out of comparisons.

The card census ("card census per frame: ...") is the third source and the only
per-key, per-frame view of what the compare pays for. A census print is one
meter tick's drain, and the trace proves it by cadence -- one card-clock line
between consecutive prints -- so it is stored as `card.census.*` with
`"per_frame": true`. A print that is not one tick's drain is refused and
counted, never rescaled (T036): the capture's first print has no previous print
to fix its divisor, two prints in one tick cover no tick of their own, and two
or more clocks means a print moved into the five-second block. A copy line the
pattern cannot read refuses its whole print rather than making the tick look
lighter than it was.

`--journal-gate` turns those lines into run-dirs/fleet/t008-findings.md section
5's GO/STOP: its eight numeric terms and its three special STOPs (a copy
already joined, a workload with no declaration of a MiB, coverage from pixel
stages only), all read from the window the report prints, each named in
`failed`. T -- the denominator of `P/T` -- is the median of the last thirty
*nonzero* `card.pieces_compared` samples: a 0 there is the card not comparing
yet (menu, load), an absent observation rather than an observation of zero, and
its count is printed beside the value. It is opt-in because it answers a
question about one run and one key, and it refuses (exit 2) rather than
defaulting an input the text cannot settle.
"""

import argparse
import hashlib
import json
import os
import re
import statistics
import sys


NUMBER = r"[0-9]+(?:\.[0-9]+)?"
ANSI_RE = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]")
FRAME_RE = re.compile(
    r"(?P<fps>" + NUMBER + r") fps, (?P<ms>" + NUMBER + r") ms/frame \(.*\), "
    r"(?P<draws>[0-9]+) draws/frame, dropped [0-9]+ without a host pipeline "
    r"\([0-9]+ being made\) and [0-9]+ indirect; heap buffers "
)
CLOCK_RE = re.compile(
    r"the card's clock per frame: nothing of ours queued " + NUMBER +
    r" ms \(the card about (?P<busy>" + NUMBER + r")% busy by this count\), " +
    NUMBER + r" ms of that while the submitting thread was working \(the card "
    r"idle behind us\), the rest while the title had not submitted; the "
    r"submitting thread stood waiting for the card " + NUMBER + r" ms"
)
SUBMIT_RE = re.compile(
    r"preparing per frame, the submitting thread: .*? (?P<writes>" + NUMBER +
    r") putting the title's bytes under flights' writes, .*? (?P<card>" + NUMBER +
    r") for copies in the card's memory, .*? (?P<planning>" + NUMBER +
    r") planning steps done on the card,"
)
GUARD_RE = re.compile(
    r"asking about title memory per frame, all threads: .*? "
    r"(?P<blocks>[0-9]+) blocks made read-only, .*? (?P<wait>" + NUMBER +
    r") ms waiting for the guards, (?P<protect>" + NUMBER +
    r") ms changing protections; pages taken for the card:"
)
COPYSTAT_RE = re.compile(
    r"copies per frame: (?P<submissions>" + NUMBER +
    r") submissions; (?P<title_copies>[0-9]+) title copies (?P<title_mb>" +
    NUMBER + r") MB; .*? (?P<checked>" + NUMBER + r") MB checked, .*? "
    r"(?P<faults>[0-9]+) guard faults;"
)
COMPARE_RE = re.compile(
    r"card compare by declaration: per frame (?P<whole_pieces>[0-9]+) pieces "
    r"compared under whole-buffer declarations \((?P<whole_mb>" + NUMBER +
    r") MB\) and (?P<precise_pieces>[0-9]+) under precise spans "
    r"\((?P<precise_mb>" + NUMBER + r") MB\), of them fetched " + NUMBER +
    r" and " + NUMBER + r";"
)
# CARD_STATS drains on each meter tick and divides by that tick's frames, so
# "pieces compared on the card" is a rate; its text prints only at five seconds.
CARD_COPIES_RE = re.compile(
    r"host copies in the card's memory: [0-9]+ copies [0-9]+ MB, their bytes "
    r"from before [0-9]+ MB; per frame: " + NUMBER + r" MB sent up in "
    r"[0-9]+ ranges, (?P<pieces>[0-9]+) pieces compared on the card, "
    r"[0-9]+ of them fetched \(" + NUMBER + r" MB\)"
)
# The bucket the compare does not pay for is printed "not compared" in every
# trace recorded before T008c and "no twin" in the ones after it: the label is
# presentation and the bucket is the same one, so both spellings parse to the
# same stored term and an older trace stays readable.
FALLBACK_LABELS = r"(?:not compared|no twin)"
# The card census: one head line per meter tick, then one line per copy (the
# heaviest by declared pieces). Every count is already divided by the tick's
# own frames; the MB and the percentages are read only as a consistency check.
CENSUS_HEAD_RE = re.compile(
    r"card census per frame: (?P<copies>[0-9]+) cop(?:y|ies), "
    r"(?P<declarations>[0-9]+) declarations?, "
    r"(?P<declared>[0-9]+) pieces declared \((?P<declared_mb>" + NUMBER +
    r") MB\), (?P<compared>[0-9]+) compared \((?P<compared_mb>" + NUMBER +
    r") MB\); journal-covered " + NUMBER + r"% \((?P<covered>[0-9]+) "
    r"pieces\), fallback " + NUMBER + r"% \((?P<fallback_pieces>[0-9]+) "
    r"pieces: unknown view (?P<unknown_view>[0-9]+), unknown stage "
    r"(?P<unknown_stage>[0-9]+), other class (?P<other_class>[0-9]+), " +
    FALLBACK_LABELS + r" (?P<not_compared>[0-9]+)\); marks at most "
    r"(?P<marks>[0-9]+) \(compute (?P<marks_compute>[0-9]+), pixel unbounded "
    r"(?P<marks_unbounded>[0-9]+)\); the most:"
)
CENSUS_COPY_RE = re.compile(
    r"(?P<key>0x[0-9a-f]+\+0x[0-9a-f]+): (?P<pieces>[0-9]+) pieces, "
    r"(?P<declarations>[0-9]+) declarations?, (?P<compared>[0-9]+) compared, "
    r"(?P<picked>[0-9]+) picked, [0-9]+% covered \(cs (?P<covered_compute>"
    r"[0-9]+)/ps (?P<covered_pixel>[0-9]+)\), marks<=(?P<marks>[0-9]+)"
    r"(?P<unbounded>\+gfx)?, stages (?P<stages>[a-z?|]+), pre-join "
    r"(?P<pre_join>[0-9]+) \((?P<pre_join_group>[^)]*)\), fallback "
    r"(?P<fallback>[0-9]+) \(view (?P<unknown_view>[0-9]+), stage "
    r"(?P<unknown_stage>[0-9]+), class (?P<other_class>[0-9]+), " +
    FALLBACK_LABELS + r" (?P<not_compared>[0-9]+)\)"
)
# The pre-join group is "79700 pieces: dword 27, atomic 1" or, for a copy with
# no record, "no declarations recorded".
PRE_JOIN_PIECES_RE = re.compile(r"(?P<pieces>[0-9]+) pieces:")
# What a copy line looks like even when CENSUS_COPY_RE cannot read it: a copy
# the pattern drops silently would make the tick look like less work than it
# is, so the print it belongs to is refused instead.
CENSUS_COPY_MAYBE_RE = re.compile(
    r"0x[0-9a-f]+\+0x[0-9a-f]+: [^:]*\bcovered \(cs "
)
# The same key in traffic's line: bytes are per frame, the piece counts are
# over the block's whole window, which is why F is read from the bytes.
TRAFFIC_COPY_RE = re.compile(
    r"(?P<key>0x[0-9a-f]+\+0x[0-9a-f]+): " + NUMBER + r" MB up in "
    r"(?P<up_pieces>[0-9]+) different pieces, (?P<fetched_mb>" + NUMBER +
    r") MB fetched in (?P<fetched_pieces>[0-9]+), " + NUMBER +
    r" of them both ways"
)

# A series the host prints with "per frame:" only because it divides by one
# line's frames, while the counter behind it drained over several.
DRAINED_SCOPE = "drained.last30"
PER_FRAME_SCOPE = "per_frame.last30"

SUBMIT_TERMS = (
    "writes_under_flights_ms",
    "card_copies_ms",
    "planning_ms",
)
GUARD_TERMS = (
    "protect_change_ms",
    "guard_wait_ms",
    "blocks_readonly",
)
WORKLOAD_TERMS = (
    "submissions",
    "title_copies",
    "title_copies_mb",
    "checked_mb",
    "guard_faults",
)
COMPARE_TERMS = (
    "whole_pieces",
    "whole_mb",
    "precise_pieces",
    "precise_mb",
)
# The census's terms, in the order the report stores them: the head line totals
# the tick, a copy line is one key's share of it.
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
# The journal gate's terms, by id and as the report names them.
GATE_TERMS = (
    ("d", "D >= 0.60"),
    ("u", "U <= 0.25"),
    ("p_f", "P >= 10 * F"),
    ("p_floor", "P >= 1024"),
    ("p_t", "P / T >= 0.25"),
    ("m", "M <= P / 4"),
    ("m_compute", "compute share of covered >= 0.80 and pixel share <= 0.20"),
    ("d_p10", "D p10 >= 0.50"),
    # Section 5's special STOPs: each is a reason the numeric terms cannot
    # express, and each names itself in `failed` like any other term.
    ("joined", "declarations > 1 (a joined copy has nothing to remove)"),
    ("workload", "a printed copy declares >= 1 MiB per declaration"),
    ("pixel_only", "compute share of covered > 0 (coverage is not "
                   "pixel-only)"),
)
# The window every gate input is read from, the same one the report prints
# (`per_frame.last30`): one population, so a run longer than the window cannot
# answer from one population and print another.
CENSUS_WINDOW = 30
# The piece both `traffic` and the census count in: 64 KiB. Traffic divides
# bytes by frames and prints its piece count over the whole window, so a key's
# fetched pieces a frame is its fetched MB a frame over this.
GATE_PIECE_BYTES = 65536.0


class ReportError(Exception):
    """An input cannot produce the requested report."""


def scoped_key(name, scope, count, window=None):
    if window is not None and count < window:
        scope += "(n=%d)" % count
    return "%s[%s]" % (name, scope)


def summary(values, window=None, fps_values=None):
    selected = values[-window:] if window is not None else values
    record = {
        "n": len(selected),
        "median": statistics.median(selected) if selected else None,
    }
    if fps_values is not None:
        selected_fps = fps_values[-window:] if window is not None else fps_values
        ordered = sorted(selected)
        record["p90"] = (
            ordered[int(0.9 * (len(ordered) - 1))] if ordered else None
        )
        record["fps_median"] = (
            statistics.median(selected_fps) if selected_fps else None
        )
    return record


# The head line's one term whose report name is not its group name: the line
# says "pixel unbounded", the report calls it `marks_pixel_unbounded` (which is
# the name the tests pin), so the accessor translates instead of the tuple.
CENSUS_HEAD_GROUPS = {"marks_pixel_unbounded": "marks_unbounded"}


def census_head_values(match):
    """The head line's terms, keyed as the report stores them."""
    return {
        term: int(match.group(CENSUS_HEAD_GROUPS.get(term, term)))
        for term in CENSUS_HEAD_TERMS
    }


def census_copy_values(match):
    """One copy's terms, keyed as the report stores them.

    The line prints no covered count, only the two halves of it -- which the
    printer guarantees sum to it, because a covered piece is counted under the
    stage that declared it and nothing else is counted covered -- so `covered`
    is their sum here rather than a number read off the line.
    """
    covered_compute = int(match.group("covered_compute"))
    covered_pixel = int(match.group("covered_pixel"))
    pre_join = PRE_JOIN_PIECES_RE.search(match.group("pre_join_group"))
    return {
        "key": match.group("key"),
        "pieces": int(match.group("pieces")),
        "declarations": int(match.group("declarations")),
        "compared": int(match.group("compared")),
        "picked": int(match.group("picked")),
        "covered": covered_compute + covered_pixel,
        "covered_compute": covered_compute,
        "covered_pixel": covered_pixel,
        "marks": int(match.group("marks")),
        "marks_unbounded": 1 if match.group("unbounded") else 0,
        "pre_join": int(match.group("pre_join")),
        "pre_join_pieces": int(pre_join.group("pieces")) if pre_join else 0,
        "unknown_view": int(match.group("unknown_view")),
        "unknown_stage": int(match.group("unknown_stage")),
        "other_class": int(match.group("other_class")),
        "not_compared": int(match.group("not_compared")),
    }


def parse_trace(path, world_draws):
    try:
        with open(path, "rb") as handle:
            raw = handle.read()
    except OSError as exc:
        raise ReportError("cannot read %s: %s" % (path, exc)) from exc

    text = ANSI_RE.sub("", raw.decode("utf-8", errors="replace"))
    frames = []
    gpu_values = []
    clock_samples = 0
    dropped_before_first_fps = 0
    latest_frame_ms = None
    submit = {term: [] for term in SUBMIT_TERMS}
    guard = {term: [] for term in GUARD_TERMS}
    workload = {term: [] for term in WORKLOAD_TERMS}
    compare = {term: [] for term in COMPARE_TERMS}
    # Meter ticks since the previous declaration line. The card-clock line is
    # printed on every tick; the FPS text is printed only on the five-second
    # declaration drain and therefore cannot measure the drain's cadence.
    drain_frame_samples = []
    meter_lines_since_drain = 0
    card_pieces = []
    # The census: one print per meter tick in the healthy case, so a print is a
    # sample only when exactly one card-clock line separates it from the
    # previous print. `ticks_since_census` counts those lines, starting at None
    # because the first print of a capture has no previous print: nothing fixes
    # its divisor, and a capture that begins inside a five-second block would
    # otherwise be read as one tick's drain when it is five.
    census_prints = []
    meter_ticks = 0
    ticks_since_census = None
    last_census_print = None
    # Per key, the traffic block's (fetched MB a frame, fetched pieces over the
    # block's window): the gate's only source for F.
    traffic = {}

    for line in text.splitlines():
        match = CENSUS_HEAD_RE.search(line)
        if match:
            census_prints.append({
                "span": ticks_since_census,
                "head": census_head_values(match),
                "copies": [],
                "broken": False,
            })
            ticks_since_census = 0
            last_census_print = census_prints[-1]
            continue
        match = CENSUS_COPY_RE.search(line)
        if match:
            entry = census_copy_values(match)
            previous = census_prints[-1] if census_prints else None
            if (previous is not None and last_census_print is previous
                    and previous["head"] is not None):
                previous["copies"].append(entry)
            else:
                # A copy line with no head line of its own: no print, so no
                # tick either. Refused for that reason, like a print with none.
                census_prints.append({"span": 0, "head": None,
                                      "copies": [entry], "broken": False})
            last_census_print = census_prints[-1]
            continue
        match = FRAME_RE.search(line)
        if match:
            frame_ms = float(match.group("ms"))
            frames.append({
                "fps": float(match.group("fps")),
                "ms": frame_ms,
                "draws": int(match.group("draws")),
            })
            latest_frame_ms = frame_ms
            continue
        match = CLOCK_RE.search(line)
        if match:
            meter_lines_since_drain += 1
            # The card clock prints on every meter tick: the census's divisor.
            # Before the first census print there is no divisor to count from,
            # so the count stays None rather than starting at 1.
            meter_ticks += 1
            if ticks_since_census is not None:
                ticks_since_census += 1
            clock_samples += 1
            if latest_frame_ms is None:
                dropped_before_first_fps += 1
            else:
                gpu_values.append(latest_frame_ms * float(match.group("busy")) / 100.0)
            continue
        match = SUBMIT_RE.search(line)
        if match:
            submit["writes_under_flights_ms"].append(float(match.group("writes")))
            submit["card_copies_ms"].append(float(match.group("card")))
            submit["planning_ms"].append(float(match.group("planning")))
            continue
        match = GUARD_RE.search(line)
        if match:
            guard["protect_change_ms"].append(float(match.group("protect")))
            guard["guard_wait_ms"].append(float(match.group("wait")))
            guard["blocks_readonly"].append(int(match.group("blocks")))
            continue
        match = COPYSTAT_RE.search(line)
        if match:
            workload["submissions"].append(float(match.group("submissions")))
            workload["title_copies"].append(int(match.group("title_copies")))
            workload["title_copies_mb"].append(float(match.group("title_mb")))
            workload["checked_mb"].append(float(match.group("checked")))
            workload["guard_faults"].append(int(match.group("faults")))
            continue
        match = COMPARE_RE.search(line)
        if match:
            compare["whole_pieces"].append(int(match.group("whole_pieces")))
            compare["whole_mb"].append(float(match.group("whole_mb")))
            compare["precise_pieces"].append(int(match.group("precise_pieces")))
            compare["precise_mb"].append(float(match.group("precise_mb")))
            drain_frame_samples.append(meter_lines_since_drain)
            meter_lines_since_drain = 0
            continue
        match = CARD_COPIES_RE.search(line)
        if match:
            card_pieces.append(int(match.group("pieces")))
            continue
        match = TRAFFIC_COPY_RE.search(line)
        if match:
            traffic.setdefault(match.group("key"), []).append(
                (float(match.group("fetched_mb")),
                 int(match.group("fetched_pieces")))
            )
            continue
        if CENSUS_COPY_MAYBE_RE.search(line):
            # A copy line the pattern cannot read. The whole print is refused
            # rather than dropped: a copy silently missing from a tick would
            # make that tick look like less work than it is, and the gate would
            # answer for a lighter key.
            previous = census_prints[-1] if census_prints else None
            if (previous is not None and last_census_print is previous
                    and previous["head"] is not None):
                previous["broken"] = True
            else:
                census_prints.append({"span": None, "head": None,
                                      "copies": [], "broken": True})
            last_census_print = census_prints[-1]
            continue

    # The census's prints, kept or refused on the cadence they were printed at.
    # One meter tick is a sample; anything else has no sound divisor and is
    # counted, never divided into shape (T036's class of mistake).
    census_head_series = {term: [] for term in CENSUS_HEAD_TERMS}
    census_copy_series = {}
    census_keys = []
    census_last_seen = {}
    census_accepted = 0
    census_refused = {"no_divisor_tick": 0, "not_one_tick": 0,
                      "unreadable_copy": 0, "inconsistent": 0}
    for print_ in census_prints:
        if print_["broken"]:
            census_refused["unreadable_copy"] += 1
            continue
        span = print_["span"]
        if span != 1:
            # None: the capture's first print, with no previous print to fix its
            # divisor. 0: two prints in one tick. 2 or more: a print that
            # drained several ticks and is divided by one tick's frames.
            reason = ("no_divisor_tick" if span is None or span == 0
                      else "not_one_tick")
            census_refused[reason] += 1
            continue
        head = print_["head"]
        if (len(print_["copies"]) > head["copies"]
                or any(entry["pieces"] > head["declared"]
                       for entry in print_["copies"])):
            # The two lines must agree: more copy lines than the head counted,
            # or a copy declaring more than the tick's whole, is a print this
            # parser does not understand. It is refused rather than standing in
            # for a sounder sample.
            census_refused["inconsistent"] += 1
            continue
        census_accepted += 1
        for term, value in print_["head"].items():
            census_head_series[term].append(value)
        for entry in print_["copies"]:
            key = entry["key"]
            if key not in census_copy_series:
                census_copy_series[key] = {t: [] for t in CENSUS_COPY_TERMS}
                census_keys.append(key)
            for term in CENSUS_COPY_TERMS:
                census_copy_series[key][term].append(entry[term])
            census_last_seen[key] = census_accepted

    # The window the report prints and the gate reads: one population, so a run
    # longer than thirty ticks cannot answer from all of them and print thirty.
    census_window = {"head": {}, "copies": {}, "keys": [], "last": {}}
    for term in CENSUS_HEAD_TERMS:
        census_window["head"][term] = census_head_series[term][-CENSUS_WINDOW:]
    for key in census_keys:
        series = census_copy_series[key]
        census_window["copies"][key] = {
            term: series[term][-CENSUS_WINDOW:] for term in CENSUS_COPY_TERMS
        }
        census_window["keys"].append(key)
        census_window["last"][key] = census_last_seen[key]

    telemetry_samples = sum(
        len(values)
        for family in (submit, guard, workload, compare)
        for values in family.values()
    ) + len(card_pieces) + census_accepted
    if not frames and not telemetry_samples and not census_prints:
        raise ReportError("%s contains no complete FPS or telemetry samples" % path)

    world_scope = "world.draws>=%d" % world_draws
    world = [frame for frame in frames if frame["draws"] >= world_draws]
    metrics = {}
    metrics["frame_ms[all]"] = summary(
        [frame["ms"] for frame in frames],
        fps_values=[frame["fps"] for frame in frames],
    )
    metrics[scoped_key("frame_ms", world_scope, len(world))] = summary(
        [frame["ms"] for frame in world],
        fps_values=[frame["fps"] for frame in world],
    )

    metrics["gpu_busy_ms[paired.latest_fps.all]"] = summary(gpu_values)
    metrics[scoped_key(
        "gpu_busy_ms", "paired.latest_fps.last20", len(gpu_values), 20
    )] = summary(gpu_values, window=20)

    for name, scope, values, window in (
        *((("submit." + term), "last30", submit[term], 30)
          for term in SUBMIT_TERMS),
        *((("guard." + term), "all_threads.last30", guard[term], 30)
          for term in GUARD_TERMS),
        *((("workload." + term), "last30", workload[term], 30)
          for term in WORKLOAD_TERMS),
    ):
        selected = values[-window:]
        metrics[scoped_key(name, scope, len(selected), window)] = summary(
            values, window=window
        )

    # Drained over several meter lines and divided by one: raw totals, said so.
    for term in COMPARE_TERMS:
        selected = compare[term][-30:]
        record = summary(compare[term], window=30)
        record["per_frame"] = False
        record["drain_frame_samples"] = list(drain_frame_samples[-30:])
        key = scoped_key("compare." + term, DRAINED_SCOPE, len(selected), 30)
        metrics[key] = record

    # The every-tick drain (printed only at five seconds): the per-frame basis.
    selected = card_pieces[-30:]
    record = summary(card_pieces, window=30)
    record["per_frame"] = True
    metrics[scoped_key("card.pieces_compared", PER_FRAME_SCOPE,
                       len(selected), 30)] = record

    # The census: the head line's terms under `per_frame.last30`, each copy's
    # under `per_frame.last30.<key>`. Present when the trace printed one, even
    # with nothing accepted, so a refused census reads as an empty series (n 0,
    # median null) instead of a missing one.
    if census_prints:
        for term in CENSUS_HEAD_TERMS:
            values = census_head_series[term]
            record = summary(values, window=30)
            record["per_frame"] = True
            # Every accepted print is one meter tick's drain, so each sample's
            # span is 1; the list says so beside the number rather than leaving
            # a reader to assume it (T036).
            record["tick_samples"] = [1] * len(values[-30:])
            metrics[scoped_key("card.census." + term, PER_FRAME_SCOPE,
                               len(values[-30:]), 30)] = record
        for key in census_keys:
            scope = PER_FRAME_SCOPE + "." + key
            for term in CENSUS_COPY_TERMS:
                values = census_copy_series[key][term]
                record = summary(values, window=30)
                record["per_frame"] = True
                record["tick_samples"] = [1] * len(values[-30:])
                metrics[scoped_key("card.census." + term, scope,
                                   len(values[-30:]), 30)] = record

    report = {
        "trace": {
            "path": os.path.abspath(path),
            "sha256": hashlib.sha256(raw).hexdigest(),
            "fps_samples": len(frames),
            "clock_samples": clock_samples,
            "dropped_before_first_fps": dropped_before_first_fps,
        },
        "metrics": metrics,
    }
    # Only a trace that printed a census line gets the block: one that did not
    # reports exactly what it did before this parser existed.
    if census_prints:
        report["trace"]["census"] = {
            "ticks": meter_ticks,
            "accepted": census_accepted,
            "refused": census_refused,
            "keys": census_keys,
        }
    return {
        "report": report,
        "frames": frames,
        "world": world,
        "world_scope": world_scope,
        "census": {
            "ticks": meter_ticks,
            "accepted": census_accepted,
            "refused": census_refused,
            "keys": census_keys,
            "head": census_head_series,
            "copies": census_copy_series,
            "window": census_window,
        },
        "traffic": traffic,
        # The CARD_STATS samples themselves, in file order, and therefore their
        # count: the `card.pieces_compared` metric above holds only the printed
        # window's median, and a gate input that must drop a kind of sample
        # before it windows (T, the zeros of a menu) cannot be read from a
        # median.
        "card_pieces": card_pieces,
    }


def number_text(value):
    if value is None:
        return "null"
    return str(value)


def record_basis(record):
    """Why a series is not a rate, for the text report; None when it is one."""
    if record.get("per_frame") is not False:
        return None
    samples = record.get("drain_frame_samples") or []
    if samples:
        return "basis=drained over %d drain(s), each %s meter lines, not per frame" % (
            len(samples), ",".join(str(count) for count in samples)
        )
    return "basis=drained, not per frame"


def low_percentile(values, fraction=0.1):
    """sorted[int(fraction*(n-1))]: the low twin of the report's p90."""
    ordered = sorted(values)
    return ordered[int(fraction * (len(ordered) - 1))] if ordered else None


def nonzero_window(values, window):
    """The last `window` nonzero samples, and how many zeros were passed.

    A zero in `card.pieces_compared` is not a measurement of the compare rate:
    the host drains CARD_STATS on every meter tick, and "pieces compared on the
    card" is 0 while the card is not comparing yet -- the menu, a load, a level
    transition. That is an absent observation, not an observation of zero, so
    it is dropped *before* the window is taken: the window is the last `window`
    observations of the quantity, not the last `window` lines. Dropping after
    windowing would leave the zeros inside the population the median is taken
    over, which is run109's defect in a smaller form (ten menu zeros of
    seventeen samples made T 0 and P/T null).
    """
    kept = []
    dropped = 0
    for value in reversed(values):
        if not value:
            dropped += 1
            continue
        kept.append(value)
        if len(kept) == window:
            break
    kept.reverse()
    return kept, dropped


def gate_term(name, value, threshold, ok, detail=None):
    record = {"term": name, "value": value, "threshold": threshold,
              "ok": bool(ok)}
    if detail is not None:
        # What the term read besides its value, so a STOP traces to the numbers
        # it judged rather than to one of them.
        record["detail"] = detail
    return record


def journal_gate(analysis):
    """Section 5's journal decision, from one run's own printed lines.

    Every input is read from the window the report prints, so a run longer than
    the window cannot answer from one population and print another: the head
    terms are the last `CENSUS_WINDOW` accepted ticks, a key's terms are that
    key's own last `CENSUS_WINDOW` appearances (a copy that left the top eight
    for a while has fewer), F takes its own last `CENSUS_WINDOW` traffic
    samples, and T takes the last `CENSUS_WINDOW` *nonzero* CARD_STATS samples
    -- zeros dropped before the window and counted (`samples.t_dropped`),
    because a 0 there is the card not comparing yet and an absent observation
    of the compare rate must not enter the median that divides P. The gate
    answers for the key with the most of those appearances,
    ties to the one seen most recently. Every input is named where it comes
    from, so a STOP can be traced to a number rather than to a judgement, and
    an input the text cannot settle raises ReportError (exit 2) instead of
    being defaulted into a pass. Section 5's three special STOPs are terms like
    any other, so each names itself in `failed`.
    """
    census = analysis["census"]
    refused = census["refused"]
    if not census["accepted"]:
        raise ReportError(
            "no accepted card census samples: %d refused (no divisor tick %d, "
            "not one meter tick %d, unreadable copy %d, inconsistent %d); a "
            "census print must be one meter tick's drain, and this trace has "
            "no such sample"
            % (refused["no_divisor_tick"] + refused["not_one_tick"]
               + refused["unreadable_copy"] + refused["inconsistent"],
               refused["no_divisor_tick"], refused["not_one_tick"],
               refused["unreadable_copy"], refused["inconsistent"])
        )
    window = census["window"]
    if not window["keys"]:
        raise ReportError(
            "the accepted card census samples name no copy: the gate is read "
            "from a copy line, and this trace printed none"
        )
    # The key with the most accepted prints in the window -- a key that dropped
    # out of the top eight early must not answer for a window it is barely in --
    # ties to the one seen most recently (it describes the run's later state),
    # and only then to the first seen, which is the heaviest of the first tick.
    key = max(window["keys"],
              key=lambda name: (len(window["copies"][name]["pieces"]),
                                window["last"][name]))
    copies = window["copies"][key]

    # T's population is the last CENSUS_WINDOW *nonzero* CARD_STATS samples. A
    # sample of 0 says the card is not comparing yet (the menu, a load), which
    # is an absent observation and not an observation of zero, so it is dropped
    # before the window is taken and counted. The `card.pieces_compared` metric
    # is untouched -- it still medians every sample it holds, zeros included,
    # and prints the same record -- because this is one term's population.
    compared = analysis["card_pieces"]
    if not compared:
        raise ReportError(
            "no card.pieces_compared samples: T is read from the CARD_STATS "
            "line (\"host copies in the card's memory: ... per frame: ... "
            "pieces compared on the card\"), and this trace printed none"
        )
    t_values, t_dropped = nonzero_window(compared, CENSUS_WINDOW)
    if not t_values:
        raise ReportError(
            "every card.pieces_compared sample says 0 pieces compared on the "
            "card: %d CARD_STATS samples, none of them nonzero, so T -- the "
            "median of the last %d nonzero samples -- has no population. The "
            "card was not comparing anywhere in this trace, and T is not 0"
            % (len(compared), CENSUS_WINDOW)
        )
    t_value = statistics.median(t_values)
    records = analysis["traffic"].get(key)
    if not records:
        raise ReportError(
            "no traffic line for %s: the traffic block names only its eight "
            "heaviest copies, so the key's fetched pieces a frame (F) cannot "
            "be read from this trace" % key
        )
    for fetched_mb, fetched_pieces in records[-CENSUS_WINDOW:]:
        if fetched_pieces > 0 and fetched_mb <= 0.0:
            raise ReportError(
                "the traffic line for %s prints %d fetched pieces with 0.00 MB "
                "fetched: the pieces a frame cannot be settled from the text"
                % (key, fetched_pieces)
            )
    # Traffic divides bytes by the window's frames, so its MB is a rate; its
    # piece count is over the whole window. A piece is 64 KiB either way.
    f = statistics.median([mb * 1e6 / GATE_PIECE_BYTES
                           for mb, _ in records[-CENSUS_WINDOW:]])

    pieces = copies["pieces"]
    covered = copies["covered"]
    declared = sum(pieces)
    covered_all = sum(covered)
    per_tick_d = [c / n if n else 0.0 for c, n in zip(covered, pieces)]
    p = statistics.median(copies["compared"])
    d = statistics.median(per_tick_d)
    d_p10 = low_percentile(per_tick_d)
    u = (
        (sum(copies["unknown_view"]) + sum(copies["unknown_stage"])) / declared
        if declared else 0.0
    )
    m = statistics.median(copies["marks"])
    compute_share = (
        sum(copies["covered_compute"]) / covered_all if covered_all else 0.0
    )
    pixel_share = (
        sum(copies["covered_pixel"]) / covered_all if covered_all else 0.0
    )
    p_over_t = (p / t_value) if t_value else None
    # Section 5's special STOPs, each from data the numeric terms never read.
    declarations = statistics.median(copies["declarations"])
    marks_unbounded = max(copies["marks_unbounded"])
    per_declaration_mb = 0.0
    for series in window["copies"].values():
        for pieces_declared, count in zip(series["pieces"],
                                          series["declarations"]):
            if count:
                per_declaration_mb = max(
                    per_declaration_mb,
                    pieces_declared * GATE_PIECE_BYTES / count / 1e6)

    terms = {}
    for term_id, name in GATE_TERMS:
        if term_id == "d":
            record = gate_term(name, d, 0.60, d >= 0.60)
        elif term_id == "u":
            record = gate_term(name, u, 0.25, u <= 0.25)
        elif term_id == "p_f":
            record = gate_term(name, p, 10.0 * f, p >= 10.0 * f)
        elif term_id == "p_floor":
            record = gate_term(name, p, 1024.0, p >= 1024.0)
        elif term_id == "p_t":
            record = gate_term(name, p_over_t, 0.25,
                               p_over_t is not None and p_over_t >= 0.25)
        elif term_id == "m":
            record = gate_term(name, m, p / 4.0, m <= p / 4.0)
        elif term_id == "m_compute":
            record = gate_term(name, compute_share, 0.80,
                               compute_share >= 0.80 and pixel_share <= 0.20)
        elif term_id == "d_p10":
            record = gate_term(name, d_p10, 0.50,
                               d_p10 is not None and d_p10 >= 0.50)
        elif term_id == "joined":
            record = gate_term(name, declarations, 1.0, declarations > 1)
        elif term_id == "workload":
            record = gate_term(name, per_declaration_mb, 1.0,
                               per_declaration_mb >= 1.0)
        elif term_id == "pixel_only":
            # The share alone, as section 5 states it: coverage from pixel
            # stages only. `+gfx` is not this term's business -- it prints when
            # any pixel pending exists at all, and section 5 permits a pixel
            # share up to 0.20, which `m_compute` enforces -- so it is reported
            # as a sample and stated in this record's detail, not judged here.
            record = gate_term(
                name, compute_share, 0.0, compute_share > 0.0,
                "compute share %.4f, pixel share %.4f, marks unbounded %d"
                % (compute_share, pixel_share, marks_unbounded))
        else:
            raise ReportError(
                "the gate has no rule for term %r: the term table and its rules "
                "have drifted apart" % term_id)
        terms[term_id] = record

    failed = [term_id for term_id, _ in GATE_TERMS if not terms[term_id]["ok"]]
    return {
        "verdict": "STOP" if failed else "GO",
        "key": key,
        "failed": failed,
        "samples": {
            "p": p,
            "t": t_value,
            # The zeros T's window passed over: the menu/load samples that are
            # absent observations of the compare rate, not zeros of it. Text
            # mode prints this beside `t` so a reader can see the population.
            "t_dropped": t_dropped,
            "f": f,
            "f_pieces_window": statistics.median(
                [n for _, n in records[-CENSUS_WINDOW:]]),
            "d": d,
            "d_p10": d_p10,
            "u": u,
            "m": m,
            "compute_share": compute_share,
            "pixel_share": pixel_share,
            "ticks": len(pieces),
            "declarations": declarations,
            "per_declaration_mb": per_declaration_mb,
            "marks_unbounded": marks_unbounded,
        },
        "terms": terms,
    }


def journal_gate_text(gate):
    lines = ["journal gate: %s (key %s)" % (gate["verdict"], gate["key"])]
    for record in gate["terms"].values():
        line = (
            "  %s: value=%s threshold=%s %s"
            % (record["term"], number_text(record["value"]),
               number_text(record["threshold"]),
               "holds" if record["ok"] else "FAILED")
        )
        if record.get("detail"):
            line += " (" + record["detail"] + ")"
        lines.append(line)
    samples = gate["samples"]
    lines.append(
        "  samples: ticks=%s p=%s t=%s (nonzero median, %d zero samples "
        "dropped) f=%s d=%s d_p10=%s u=%s m=%s"
        % (number_text(samples["ticks"]), number_text(samples["p"]),
           number_text(samples["t"]), samples["t_dropped"],
           number_text(samples["f"]), number_text(samples["d"]),
           number_text(samples["d_p10"]), number_text(samples["u"]),
           number_text(samples["m"])))
    lines.append("  failed: " + (", ".join(gate["failed"]) or "none"))
    lines.append(
        "  the head window is the last %d accepted ticks; a key's window is its "
        "own last %d appearances; T is the last %d nonzero CARD_STATS samples "
        "(a 0 there is the card not comparing yet: menu or load, an absent "
        "observation dropped before the window), F its own last %d samples"
        % (CENSUS_WINDOW, CENSUS_WINDOW, CENSUS_WINDOW, CENSUS_WINDOW))
    lines.append(
        "  the gate answers for the key with the most of those appearances, "
        "ties to the one seen most recently; `ticks` is what it saw")
    lines.append(
        "  F = the traffic line's fetched MB a frame over the 64 KiB piece")
    lines.append(
        "  F = 0 (no fetched piece on this key) makes p_f vacuous: it holds at "
        "any P, so read P and P/T beside it")
    return lines


def text_report(report):
    trace = report["trace"]
    lines = [
        "trace: " + trace["path"],
        "sha256: " + trace["sha256"],
        "fps_samples: %d" % trace["fps_samples"],
        "clock_samples: %d" % trace["clock_samples"],
        "dropped_before_first_fps: %d" % trace["dropped_before_first_fps"],
    ]
    for key, record in report["metrics"].items():
        fields = ["n=%d" % record["n"], "median=" + number_text(record["median"])]
        if "p90" in record:
            fields.append("p90=" + number_text(record["p90"]))
            fields.append("fps_median=" + number_text(record["fps_median"]))
        basis = record_basis(record)
        if basis:
            fields.append(basis)
        lines.append(key + ": " + " ".join(fields))
    if "journal_gate" in report:
        lines.extend(journal_gate_text(report["journal_gate"]))
    lines.extend((
        "p90 = sorted[int(0.9*(n-1))]",
        "busy_ms = frame_ms*busy_pct/100",
        "pair = latest preceding FPS",
        "drained = per_frame false: totals over meter lines, never a rate",
    ))
    return "\n".join(lines) + "\n"


def canonical_metric_key(key):
    return re.sub(r"\(n=[0-9]+\)\]$", "]", key)


def comparable(record):
    """Whether a metric record has a per-frame basis, so may be compared."""
    return record is not None and record.get("per_frame") is not False


def comparable_median(record):
    """The median of a record that may be compared; None when it may not."""
    if record is None or record.get("per_frame") is False:
        return None
    return record["median"]


def comparison_report(old_analysis, new_analysis):
    old_report = old_analysis["report"]
    new_report = new_analysis["report"]
    old_metrics = {
        canonical_metric_key(key): value
        for key, value in old_report["metrics"].items()
    }
    new_metrics = {
        canonical_metric_key(key): value
        for key, value in new_report["metrics"].items()
    }

    deltas = {}
    for key, old_record in old_metrics.items():
        new_record = new_metrics.get(key)
        if new_record is None:
            continue
        # A drain is not a change: without a per-frame basis there is nothing
        # to subtract, so it stays out of the delta table (T036).
        if not (comparable(old_record) and comparable(new_record)):
            continue
        old_value = old_record["median"]
        new_value = new_record["median"]
        deltas[key] = {
            "old": old_value,
            "new": new_value,
            "delta": (
                new_value - old_value
                if old_value is not None and new_value is not None else None
            ),
        }

    world_n = {
        "old": len(old_analysis["world"]),
        "new": len(new_analysis["world"]),
    }
    workload: dict = {"world_n": world_n}
    workload_values = {
        "draws": (
            statistics.median(
                [frame["draws"] for frame in old_analysis["world"]]
            ) if old_analysis["world"] else None,
            statistics.median(
                [frame["draws"] for frame in new_analysis["world"]]
            ) if new_analysis["world"] else None,
        )
    }
    for term in ("submissions", "title_copies", "checked_mb"):
        key = "workload.%s[last30]" % term
        workload_values[term] = (
            comparable_median(old_metrics.get(key)),
            comparable_median(new_metrics.get(key)),
        )

    ratios = []
    for term, (old_value, new_value) in workload_values.items():
        ratio = (
            new_value / old_value
            if old_value is not None and new_value is not None and old_value != 0
            else None
        )
        ratios.append(ratio)
        workload[term] = {"old": old_value, "new": new_value, "ratio": ratio}

    matched = (
        world_n["old"] >= 5 and world_n["new"] >= 5
        and all(ratio is not None and 0.8 <= ratio <= 1.25 for ratio in ratios)
    )
    return {
        "reports": {"old": old_report, "new": new_report},
        "comparison": {
            "deltas": deltas,
            "workload": workload,
            "verdict": "matched-workload" if matched else "inconclusive-workload",
        },
    }


def comparison_text(result):
    lines = []
    for side in ("old", "new"):
        lines.append(side + ":")
        lines.extend(
            "  " + line
            for line in text_report(result["reports"][side]).splitlines()
        )
    comparison = result["comparison"]
    lines.append("deltas:")
    for key, record in comparison["deltas"].items():
        lines.append(
            "  %s: old=%s new=%s delta=%s"
            % (key, number_text(record["old"]), number_text(record["new"]),
               number_text(record["delta"]))
        )
    lines.append("workload:")
    for term, record in comparison["workload"].items():
        fields = ["old=" + number_text(record["old"]),
                  "new=" + number_text(record["new"])]
        if "ratio" in record:
            fields.append("ratio=" + number_text(record["ratio"]))
        lines.append("  %s: %s" % (term, " ".join(fields)))
    lines.append("verdict: " + comparison["verdict"])
    return "\n".join(lines) + "\n"


def check_world(analyses, require_world):
    if not require_world:
        return
    for analysis in analyses:
        if analysis["world"]:
            continue
        maximum = max((frame["draws"] for frame in analysis["frames"]), default=0)
        raise ReportError(
            "%s has no samples in %s; observed max draws %d"
            % (analysis["report"]["trace"]["path"], analysis["world_scope"], maximum)
        )


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("traces", nargs="+", metavar="TRACE")
    parser.add_argument("--json", action="store_true", dest="json_output")
    parser.add_argument("--world-draws", type=int, default=500, metavar="N")
    parser.add_argument("--require-world", action="store_true")
    parser.add_argument(
        "--journal-gate", action="store_true", dest="journal_gate",
        help="one trace: section 5's journal GO/STOP for the heaviest copy, "
             "term by term; refuses (exit 2) on an input it cannot read",
    )
    return parser


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    if len(args.traces) not in (1, 2):
        parser.error("expected one trace or an old/new trace pair")
    if args.journal_gate and len(args.traces) != 1:
        parser.error("--journal-gate answers for one run: pass one trace")
    if args.world_draws < 0:
        parser.error("--world-draws must be non-negative")

    try:
        analyses = [parse_trace(path, args.world_draws) for path in args.traces]
        check_world(analyses, args.require_world)
        if args.journal_gate:
            analyses[0]["report"]["journal_gate"] = journal_gate(analyses[0])
        if len(analyses) == 2:
            result = comparison_report(analyses[0], analyses[1])
            plain_output = comparison_text(result)
        else:
            result = analyses[0]["report"]
            plain_output = text_report(result)
        output = (
            json.dumps(result, indent=2, sort_keys=True) + "\n"
            if args.json_output else plain_output
        )
    except ReportError as exc:
        print("frame_budget.py: error: %s" % exc, file=sys.stderr)
        return 2

    sys.stdout.write(output)
    return 0


if __name__ == "__main__":
    sys.exit(main())
