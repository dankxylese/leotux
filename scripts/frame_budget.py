#!/usr/bin/env python3
"""Report comparable frame-budget metrics from VIctory trace logs.

Two bases, never mixed. Per-frame series come from counters the host drains on
the same meter line it divides by ("every second"); the declaration compare
block ("card compare by declaration") is drained on the five-second line and
divided by one second's frames, so it is reported as raw totals under
`drained.last30`, marked `"per_frame": false`, and kept out of comparisons.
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

    for line in text.splitlines():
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

    telemetry_samples = sum(
        len(values)
        for family in (submit, guard, workload, compare)
        for values in family.values()
    ) + len(card_pieces)
    if not frames and not telemetry_samples:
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
    return {
        "report": report,
        "frames": frames,
        "world": world,
        "world_scope": world_scope,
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
    return parser


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    if len(args.traces) not in (1, 2):
        parser.error("expected one trace or an old/new trace pair")
    if args.world_draws < 0:
        parser.error("--world-draws must be non-negative")

    try:
        analyses = [parse_trace(path, args.world_draws) for path in args.traces]
        check_world(analyses, args.require_world)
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
