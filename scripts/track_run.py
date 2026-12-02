#!/usr/bin/env python3
"""Record one VIctory run's identity, telemetry and correctness gates.

Schema version 2. Every number and every flag comes from the run's own trace,
journal, conditions and launcher log; where the inputs cannot settle a question
the tool refuses to record instead of guessing. See
docs/knowledge-base/run-performance-tracker.md for the record schema, the gates,
the comparison reasons and the v1 -> v2 migration.
"""

import argparse
import csv
import datetime
import hashlib
import json
import os
import re
import statistics
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from frame_budget import ReportError, parse_trace  # noqa: E402


SCHEMA_VERSION = 2
DEFAULT_WORLD_DRAWS = 500
DEFAULT_VERIFY_RATE = 256
MIN_WORLD_SAMPLES = 5
WORKLOAD_BAND = (0.8, 1.25)
WORKLOAD_TERMS = (
    "draws_median",
    "submissions_median",
    "title_copies_median",
    "checked_mb_median",
)
VERIFY_SWITCHES = ("VICTORY_EPOCH_VERIFY", "VICTORY_EPOCH_VERIFY_RATE")
# The `what` values `watch::lost` is called with for the three descriptor record
# classes the run briefs count. Other loss classes (`descriptor copy`, shader
# writes, host copies) are not counted here, so the field is named for exactly
# what it counts.
DESCRIPTOR_LOSS_CLASSES = (
    "descriptor record",
    "descriptor render target record",
    "descriptor depth record",
)
SHUTDOWN_MARK = "title suspended; ending the title"
REQUIRED_KEYS = (
    "schema_version",
    "run",
    "unit",
    "code_commit",
    "world_draws",
    "world_scope",
    "trace",
    "exit",
    "verification",
    "performance",
    "workload",
    "result",
    "comparison",
)

CSV_FIELDS = [
    "run",
    "code_commit",
    "result",
    "exit_status",
    "exit_result",
    "clean_shutdown",
    "unhandled_faults",
    "run_started_at",
    "run_finished_at",
    "wall_seconds",
    "world_draws",
    "world_samples",
    "world_fps_mean",
    "world_fps_median",
    "world_frame_ms_mean",
    "world_frame_ms_median",
    "world_frame_ms_p90",
    "verification_rate",
    "verification_trace_confirmed",
    "disagreements",
    "descriptor_record_loss_warnings",
    "trace_sha256",
    "baseline_run",
    "baseline_verification_rate",
    "baseline_world_draws",
    "baseline_fps_mean_delta",
    "comparison_verdict",
    "comparison_reasons",
]

ASSIGNMENT_RE = re.compile(r"(?P<name>VICTORY_[A-Z0-9_]+)=(?P<value>[^\s,;]+)")
TIMESTAMP_RE = re.compile(
    r"^(?P<stamp>[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}"
    r"(?:\.[0-9]+)?(?:Z|[+-][0-9]{2}:[0-9]{2}))\s"
)
VERIFIED_RE = re.compile(
    r"\(\s*VICTORY_REFRESH_EPOCH=[01],\s*verified ([0-9]+)\s*\)"
)

REQUIRED_WHEN_RECORDING = (
    ("run", "--run"),
    ("unit", "--unit"),
    ("repo", "--repo"),
    ("commit", "--commit"),
    ("trace", "--trace"),
    ("journal", "--journal"),
    ("launcher_log", "--launcher-log"),
    ("conditions", "--conditions"),
)


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def read_text(path, what):
    try:
        with open(path, encoding="utf-8", errors="replace") as handle:
            return handle.read()
    except OSError as exc:
        raise ValueError("cannot read %s %s: %s" % (what, path, exc)) from exc


def full_commit(repo, revision):
    proc = subprocess.run(
        ["git", "rev-parse", "--verify", revision + "^{commit}"],
        cwd=repo,
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise ValueError("cannot resolve commit %s: %s" % (revision, proc.stderr.strip()))
    return proc.stdout.strip()


def assignment_blocks(text):
    """Consecutive lines carrying VICTORY_* assignments, with the label above them.

    A conditions file may record several arms ("run91-verify: ..." on one line,
    a sentence, then "run92-candidate: ..."), or one labelled block of bare
    assignments ("Unchanged:" followed by three lines). Each block is one arm's
    switches; a blank line or a line of prose ends a block.
    """
    blocks = []
    current = None
    for index, line in enumerate(text.splitlines(), 1):
        matches = list(ASSIGNMENT_RE.finditer(line))
        if not matches:
            current = None
            continue
        label = line[: matches[0].start()].strip().rstrip(":").strip() or None
        if (
            current is None
            or (label is not None and current["label"] is not None and label != current["label"])
        ):
            current = {"label": label, "line": index, "values": {}}
            blocks.append(current)
        elif current["label"] is None:
            current["label"] = label
        for match in matches:
            current["values"].setdefault(match.group("name"), set()).add(match.group("value"))
    return blocks


def arm_label_matches(label, run):
    """Whether a block's label names this run (whole token: run92 is not run92-candidate)."""
    if not label or not run:
        return False
    pattern = r"(?<![A-Za-z0-9._-])%s(?![A-Za-z0-9._-])" % re.escape(run)
    return re.search(pattern, label, re.IGNORECASE) is not None


def block_switches(block):
    values = {}
    for name in VERIFY_SWITCHES:
        found = block["values"].get(name, set())
        if len(found) > 1:
            raise ValueError(
                "conditions line %d sets %s to more than one value (%s)"
                % (block["line"], name, ", ".join(sorted(found)))
            )
        values[name] = next(iter(found)) if found else None
    return values


def effective_verify_rate(values):
    """The rate the runtime would use, mirroring `watch::verifying`/`watch::verify_rate`.

    `VICTORY_EPOCH_VERIFY` is a switch, on unless absent or `0` (`switch::on`).
    When it is off the rate is never consulted, so 0. When it is on, the rate
    counts only if greater than zero and otherwise falls back to 256.
    """
    verify = values["VICTORY_EPOCH_VERIFY"]
    if verify is None or verify == "0":
        return 0
    rate = values["VICTORY_EPOCH_VERIFY_RATE"]
    if rate is None:
        return DEFAULT_VERIFY_RATE
    try:
        count = int(rate)
    except ValueError:
        return DEFAULT_VERIFY_RATE
    return count if count > 0 else DEFAULT_VERIFY_RATE


def conditions_verification(path, run):
    """(rate, arm) for this run, or a refusal when the file cannot settle it."""
    text = read_text(path, "conditions")
    blocks = [
        block
        for block in assignment_blocks(text)
        if set(block["values"]) & set(VERIFY_SWITCHES)
    ]
    if not blocks:
        raise ValueError(
            "conditions %s names neither %s nor %s; pass the file that records this run's switches"
            % (path, VERIFY_SWITCHES[0], VERIFY_SWITCHES[1])
        )
    named = [block for block in blocks if arm_label_matches(block["label"], run)]
    pool = named or blocks
    rates = {}
    for block in pool:
        rates.setdefault(effective_verify_rate(block_switches(block)), []).append(
            block["label"] or ("line %d" % block["line"])
        )
    if len(rates) > 1:
        raise ValueError(
            "conditions %s is ambiguous for run %s: %s; pass a file that holds only this run's switches"
            % (
                path,
                run,
                ", ".join(
                    "rate %d from %s" % (rate, " / ".join(labels))
                    for rate, labels in sorted(rates.items(), key=lambda item: item[1][0])
                ),
            )
        )
    rate = next(iter(rates))
    arm = pool[0]["label"] if len(blocks) > 1 else None
    return rate, arm


def trace_verification_flags(text):
    return {int(value) for value in VERIFIED_RE.findall(text)}


def cross_check_verification(rate, flags, trace):
    """Confirm the conditions' rate against the trace's own `verified N` flag.

    True when the trace agrees, None when it carries no such field (older
    binaries). A contradiction is refused: the rate decides whether two runs are
    comparable at all, so a wrong one silently licenses a wrong delta.
    """
    if not flags:
        return None
    ran = max(flags) > 0
    if rate == 0 and ran:
        raise ValueError(
            "%s reports the verifier running (verified %d) but its conditions put %s off"
            % (trace, max(flags), VERIFY_SWITCHES[0])
        )
    if rate > 0 and not ran:
        raise ValueError(
            "%s reports verified 0 in every sample but its conditions put %s at rate %d"
            % (trace, VERIFY_SWITCHES[0], rate)
        )
    return True


def journal_times(text):
    """The journal's own start and finish stamps; nothing invented when absent."""
    stamps = []
    started = None
    for line in text.splitlines():
        match = TIMESTAMP_RE.match(line)
        if not match:
            continue
        try:
            stamp = datetime.datetime.fromisoformat(match.group("stamp"))
        except ValueError:
            continue
        stamps.append((match.group("stamp"), stamp))
        if started is None and "Started " in line:
            started = (match.group("stamp"), stamp)
    finished = stamps[-1] if stamps else None
    if started is None or finished is None or finished[1] < started[1]:
        return {
            "started_at": started[0] if started else None,
            "finished_at": finished[0] if finished else None,
            "wall_seconds": None,
        }
    return {
        "started_at": started[0],
        "finished_at": finished[0],
        "wall_seconds": (finished[1] - started[1]).total_seconds(),
    }


def run_gates(trace_text, journal_text, launcher_text, journal_path):
    statuses = [int(value) for value in re.findall(r"status=([0-9]+)(?:/|\s)", journal_text)]
    failed = "Failed with result" in journal_text
    unhandled = len(re.findall(r"VIctory: unhandled exception", launcher_text))
    clean_shutdown = (
        SHUTDOWN_MARK in trace_text
        and not failed
        and unhandled == 0
        and (not statuses or statuses[-1] == 0)
    )
    disagreements = [
        int(value)
        for value in re.findall(
            r"disagreements\s+[0-9.]+\s+a frame,\s*([0-9]+)\s+since the start", trace_text
        )
    ]
    lost = sum(
        "title memory not written" in line
        and any(name in line for name in DESCRIPTOR_LOSS_CLASSES)
        for line in trace_text.splitlines()
    )
    exit_record = {
        "status": statuses[-1] if statuses else None,
        "result": "failed" if failed else ("success" if statuses and statuses[-1] == 0 else "no-failure-record"),
        "unhandled_faults": unhandled,
        "clean_shutdown": clean_shutdown,
        "journal": os.path.abspath(journal_path),
    }
    exit_record.update(journal_times(journal_text))
    return exit_record, (max(disagreements) if disagreements else 0), lost


def classify(exit_record, disagreements, lost, world_n):
    if (
        exit_record["status"] not in (None, 0)
        or exit_record["result"] == "failed"
        or exit_record["unhandled_faults"]
    ):
        return "rejected-crash"
    if not exit_record["clean_shutdown"]:
        return "rejected-unclean-exit"
    if disagreements or lost:
        return "rejected-correctness"
    if world_n == 0:
        return "rejected-no-world"
    return "valid-world-run"


def frame_stats(frames, metric):
    return {
        "n": len(frames),
        "fps_mean": statistics.fmean(frame["fps"] for frame in frames) if frames else None,
        "fps_median": metric["fps_median"],
        "frame_ms_mean": statistics.fmean(frame["ms"] for frame in frames) if frames else None,
        "frame_ms_median": metric["median"],
        "frame_ms_p90": metric["p90"],
    }


def workload_stats(analysis):
    metrics = analysis["report"]["metrics"]
    world = analysis["world"]

    def median_at(name, scope):
        prefix = "%s[%s" % (name, scope)
        for key, record in metrics.items():
            if key.startswith(prefix):
                return record["median"]
        return None

    return {
        "draws_median": statistics.median(frame["draws"] for frame in world) if world else None,
        "submissions_median": median_at("workload.submissions", "last30"),
        "title_copies_median": median_at("workload.title_copies", "last30"),
        "checked_mb_median": median_at("workload.checked_mb", "last30"),
    }


def validate_record(record, where):
    if record["schema_version"] != SCHEMA_VERSION:
        raise ValueError(
            "%s (run %s) has schema_version %r; this tool writes and reads %d only; "
            "migrate it with the mapping in docs/knowledge-base/run-performance-tracker.md"
            % (where, record.get("run"), record["schema_version"], SCHEMA_VERSION)
        )
    missing = [key for key in REQUIRED_KEYS if key not in record]
    if missing:
        raise ValueError(
            "%s (run %r) is missing %s" % (where, record.get("run"), ", ".join(missing))
        )


def read_store(path):
    if not os.path.exists(path):
        return []
    records = []
    with open(path, encoding="utf-8") as handle:
        for number, line in enumerate(handle, 1):
            if not line.strip():
                continue
            try:
                record = json.loads(line)
            except ValueError as exc:
                raise ValueError("%s line %d is not JSON: %s" % (path, number, exc)) from exc
            if not isinstance(record, dict):
                raise ValueError("%s line %d is not a JSON object" % (path, number))
            validate_record(record, "%s line %d" % (path, number))
            records.append(record)
    return records


def flag_text(value):
    if value is None:
        return None
    return "yes" if value else "no"


def rounded(value, digits=3):
    return round(value, digits) if value is not None else None


def csv_row(record):
    world = record["performance"]["world"]
    comparison = record.get("comparison") or {}
    verification = record["verification"]
    exit_record = record["exit"]
    reasons = comparison.get("reasons") or []
    return {
        "run": record["run"],
        "code_commit": record["code_commit"],
        "result": record["result"],
        "exit_status": exit_record["status"],
        "exit_result": exit_record["result"],
        "clean_shutdown": flag_text(exit_record["clean_shutdown"]),
        "unhandled_faults": exit_record["unhandled_faults"],
        "run_started_at": exit_record.get("started_at"),
        "run_finished_at": exit_record.get("finished_at"),
        "wall_seconds": rounded(exit_record.get("wall_seconds")),
        "world_draws": record["world_draws"],
        "world_samples": world["n"],
        "world_fps_mean": rounded(world["fps_mean"]),
        "world_fps_median": rounded(world["fps_median"]),
        "world_frame_ms_mean": rounded(world["frame_ms_mean"]),
        "world_frame_ms_median": rounded(world["frame_ms_median"]),
        "world_frame_ms_p90": rounded(world["frame_ms_p90"]),
        "verification_rate": verification["rate"],
        "verification_trace_confirmed": flag_text(verification["trace_verified"]),
        "disagreements": verification["disagreements"],
        "descriptor_record_loss_warnings": verification["descriptor_record_loss_warnings"],
        "trace_sha256": record["trace"]["sha256"],
        "baseline_run": comparison.get("baseline"),
        "baseline_verification_rate": comparison.get("baseline_verification_rate"),
        "baseline_world_draws": comparison.get("baseline_world_draws"),
        "baseline_fps_mean_delta": rounded(comparison.get("fps_mean_delta")),
        "comparison_verdict": comparison.get("verdict"),
        "comparison_reasons": ";".join(reasons) or None,
    }


def write_csv(path, records):
    directory = os.path.dirname(os.path.abspath(path))
    os.makedirs(directory, exist_ok=True)
    temporary = path + ".tmp"
    with open(temporary, "w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=CSV_FIELDS)
        writer.writeheader()
        for record in records:
            writer.writerow(csv_row(record))
    os.replace(temporary, path)


def build_record(args):
    trace_text = read_text(args.trace, "trace")
    journal_text = read_text(args.journal, "journal")
    launcher_text = read_text(args.launcher_log, "launcher log")
    analysis = parse_trace(args.trace, args.world_draws)
    report = analysis["report"]
    world_key = "frame_ms[%s]" % analysis["world_scope"]
    exit_record, disagreements, lost = run_gates(
        trace_text, journal_text, launcher_text, args.journal
    )
    world_n = len(analysis["world"])
    result = classify(exit_record, disagreements, lost, world_n)
    rate, arm = conditions_verification(args.conditions, args.run)
    confirmed = cross_check_verification(
        rate, trace_verification_flags(trace_text), args.trace
    )
    candidate = None
    if args.candidate:
        candidate = {"path": os.path.abspath(args.candidate), "sha256": sha256(args.candidate)}
    return {
        "schema_version": SCHEMA_VERSION,
        "run": args.run,
        "unit": args.unit,
        "recorded_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "code_commit": full_commit(args.repo, args.commit),
        "candidate": candidate,
        "world_draws": args.world_draws,
        "world_scope": analysis["world_scope"],
        "trace": report["trace"],
        "exit": exit_record,
        "verification": {
            "rate": rate,
            "conditions_arm": arm,
            "trace_verified": confirmed,
            "disagreements": disagreements,
            "descriptor_record_loss_warnings": lost,
        },
        "performance": {
            "all": frame_stats(analysis["frames"], report["metrics"]["frame_ms[all]"]),
            "world": frame_stats(analysis["world"], report["metrics"][world_key]),
        },
        "workload": workload_stats(analysis),
        "result": result,
        "comparison": None,
        "conditions": os.path.abspath(args.conditions),
    }


def compare_records(record, baseline):
    """Independent reasons, and a delta only when no reason survives.

    Each gate is evaluated on its own so a rejected run cannot hide a
    verification or workload mismatch, and the reverse. Any reason at all
    withholds the FPS delta: a number printed next to a reason is a number that
    gets quoted without it.
    """
    current_world = record["performance"]["world"]
    baseline_world = baseline["performance"]["world"]
    reasons = []
    if record["result"] != "valid-world-run":
        reasons.append("current-" + record["result"])
    if baseline["result"] != "valid-world-run":
        reasons.append("baseline-" + baseline["result"])
    if record["verification"]["rate"] != baseline["verification"]["rate"]:
        reasons.append("verification-mismatch")
    if record["world_draws"] != baseline["world_draws"]:
        reasons.append("world-threshold-mismatch")
    if current_world["n"] < MIN_WORLD_SAMPLES or baseline_world["n"] < MIN_WORLD_SAMPLES:
        reasons.append("insufficient-world-samples")
    ratios = {}
    for name in WORKLOAD_TERMS:
        old = baseline["workload"][name]
        new = record["workload"][name]
        ratios[name] = new / old if old not in (None, 0) and new is not None else None
    low, high = WORKLOAD_BAND
    if any(value is None or not low <= value <= high for value in ratios.values()):
        reasons.append("workload-mismatch")

    structural = [
        reason
        for reason in reasons
        if not reason.startswith(("workload-", "insufficient-"))
    ]
    if not reasons:
        verdict = "matched-workload"
    elif structural:
        verdict = "incomparable"
    else:
        verdict = "inconclusive-workload"

    matched = verdict == "matched-workload"
    delta = (
        current_world["fps_mean"] - baseline_world["fps_mean"]
        if matched
        and current_world["fps_mean"] is not None
        and baseline_world["fps_mean"] is not None
        else None
    )
    percent = (
        delta / baseline_world["fps_mean"] * 100.0
        if delta is not None and baseline_world["fps_mean"]
        else None
    )
    return {
        "baseline": baseline["run"],
        "baseline_commit": baseline["code_commit"],
        "baseline_verification_rate": baseline["verification"]["rate"],
        "baseline_world_draws": baseline["world_draws"],
        "current_verification_rate": record["verification"]["rate"],
        "current_world_draws": record["world_draws"],
        "reasons": reasons,
        "verdict": verdict,
        "fps_mean_delta": delta,
        "fps_mean_delta_percent": percent,
        "frame_ms_median_delta": (
            current_world["frame_ms_median"] - baseline_world["frame_ms_median"]
            if matched
            and current_world["frame_ms_median"] is not None
            and baseline_world["frame_ms_median"] is not None
            else None
        ),
        "workload_ratios": ratios,
    }


def number(value, spec=".3f"):
    return format(value, spec) if value is not None else "n/a"


def text_summary(record, store, csv_path):
    world = record["performance"]["world"]
    verification = record["verification"]
    exit_record = record["exit"]
    arm = verification["conditions_arm"]
    evidence = {
        True: "trace agrees with the conditions",
        None: "trace carries no verified flag to confirm it",
    }.get(verification["trace_verified"], "trace contradicts the conditions")
    lines = [
        "run: " + record["run"],
        "commit: " + record["code_commit"],
        "result: %s; exit status %s (%s); clean shutdown %s; unhandled faults %d; "
        "verifier disagreements %d; descriptor record loss warnings %d"
        % (
            record["result"],
            exit_record["status"],
            exit_record["result"],
            flag_text(exit_record["clean_shutdown"]),
            exit_record["unhandled_faults"],
            verification["disagreements"],
            verification["descriptor_record_loss_warnings"],
        ),
    ]
    if exit_record.get("started_at") and exit_record.get("wall_seconds") is not None:
        lines.append(
            "journal: started %s, finished %s, %s s"
            % (
                exit_record["started_at"],
                exit_record["finished_at"],
                number(exit_record["wall_seconds"], ".1f"),
            )
        )
    else:
        lines.append(
            "journal: started %s, finished %s; no wall time recorded"
            % (
                exit_record.get("started_at") or "n/a",
                exit_record.get("finished_at") or "n/a",
            )
        )
    lines.extend((
        "world mean FPS: %s; median FPS: %s; frame ms mean %s median %s p90 %s; "
        "samples %d of draws>=%d"
        % (
            number(world["fps_mean"]),
            number(world["fps_median"]),
            number(world["frame_ms_mean"]),
            number(world["frame_ms_median"]),
            number(world["frame_ms_p90"]),
            world["n"],
            record["world_draws"],
        ),
        "verification: rate %d%s; %s"
        % (verification["rate"], " (conditions arm %s)" % arm if arm else "", evidence),
    ))
    comparison = record.get("comparison")
    if comparison:
        if comparison["verdict"] == "matched-workload":
            lines.append(
                "baseline: %s (%s); baseline mean FPS delta: %s (%s); verdict: %s"
                % (
                    comparison["baseline"],
                    comparison["baseline_commit"],
                    number(comparison["fps_mean_delta"], "+.3f"),
                    "%+.1f%%" % comparison["fps_mean_delta_percent"]
                    if comparison["fps_mean_delta_percent"] is not None
                    else "n/a",
                    comparison["verdict"],
                )
            )
        else:
            lines.append(
                "baseline: %s (%s); verdict: %s; no mean FPS delta claimed (%s)"
                % (
                    comparison["baseline"],
                    comparison["baseline_commit"],
                    comparison["verdict"],
                    ", ".join(comparison["reasons"]) or "no reason given",
                )
            )
    lines.extend(("store: " + store, "csv: " + csv_path))
    return "\n".join(lines) + "\n"


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", help="run name; the store's key")
    parser.add_argument("--unit", help="systemd unit the run started as")
    parser.add_argument("--repo", help="repository the run's code commit lives in")
    parser.add_argument("--commit", help="commit the run's code was built from")
    parser.add_argument("--trace", help="the run's VIctory trace log")
    parser.add_argument("--journal", help="the unit's exported journal")
    parser.add_argument("--launcher-log", dest="launcher_log", help="the launcher's output log")
    parser.add_argument("--conditions", help="the file recording the run's VICTORY_* switches")
    parser.add_argument("--candidate", help="the candidate binary, hashed into the record")
    parser.add_argument("--baseline", help="an earlier recorded run to compare against")
    parser.add_argument("--store", required=True, help="the append-only JSONL store")
    parser.add_argument(
        "--csv", required=True, dest="csv_path", help="the table regenerated from the store"
    )
    parser.add_argument("--world-draws", type=int, default=DEFAULT_WORLD_DRAWS)
    parser.add_argument(
        "--allow-retrace",
        action="store_true",
        dest="allow_retrace",
        help="record a trace already recorded under another name (deliberate re-record only)",
    )
    parser.add_argument(
        "--rebuild-csv",
        action="store_true",
        dest="rebuild_csv",
        help="do not record: regenerate the table from the store (repair after a failed write)",
    )
    return parser


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.world_draws < 0:
        parser.error("--world-draws must be non-negative")
    if args.rebuild_csv:
        try:
            records = read_store(args.store)
            write_csv(args.csv_path, records)
        except (OSError, ValueError, KeyError) as exc:
            print("track_run.py: error: malformed store or input: %s" % exc, file=sys.stderr)
            return 2
        sys.stdout.write(
            "rebuilt %s from %d records in %s\n" % (args.csv_path, len(records), args.store)
        )
        return 0
    for attribute, flag in REQUIRED_WHEN_RECORDING:
        if not getattr(args, attribute):
            parser.error("%s is required to record a run" % flag)

    appended = False
    try:
        record = build_record(args)
        records = read_store(args.store)
        for existing in records:
            if existing["run"] == args.run:
                raise ValueError(
                    "run %s is already recorded; the store is append-only "
                    "(--rebuild-csv regenerates the table only, and --allow-retrace "
                    "re-records a trace, never a second record of the same run name)"
                    % args.run
                )
            if existing["trace"]["sha256"] == record["trace"]["sha256"] and not args.allow_retrace:
                raise ValueError(
                    "this trace is already recorded as run %s (same trace sha256); "
                    "pass --allow-retrace only if the re-record is deliberate"
                    % existing["run"]
                )
        if args.baseline:
            baseline = next(
                (existing for existing in records if existing["run"] == args.baseline), None
            )
            if baseline is None:
                raise ValueError("baseline run %s is not recorded" % args.baseline)
            record["comparison"] = compare_records(record, baseline)
        os.makedirs(os.path.dirname(os.path.abspath(args.store)), exist_ok=True)
        with open(args.store, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(record, sort_keys=True) + "\n")
            handle.flush()
            os.fsync(handle.fileno())
        appended = True
        records.append(record)
        write_csv(args.csv_path, records)
    except (OSError, ValueError, ReportError, KeyError) as exc:
        message = "track_run.py: error: %s" % exc
        if appended:
            message += (
                "\ntrack_run.py: the record is already in %s; regenerate the table with"
                " --rebuild-csv --store %s --csv %s"
                % (args.store, args.store, args.csv_path)
            )
        print(message, file=sys.stderr)
        return 2
    sys.stdout.write(text_summary(record, args.store, args.csv_path))
    return 0


if __name__ == "__main__":
    sys.exit(main())
