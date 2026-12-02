"""Black-box contract tests for scripts/track_run.py. No game logs are committed.

CLI contract under test
-----------------------
  python -I scripts/track_run.py --run R --unit U --repo P --commit C \\
      --trace T --journal J --launcher-log L --conditions X --store S --csv V \\
      [--candidate B] [--baseline R0] [--world-draws N] [--allow-retrace]
  python -I scripts/track_run.py --store S --csv V --rebuild-csv
  exit 0  a record was appended and the table regenerated, or the table rebuilt
  exit 2  unusable input: unreadable file, a trace with no recognised sample, a
          store at another schema version, a conditions file that names no
          switch or is ambiguous for this run, a trace whose `verified` flag
          contradicts the conditions, a duplicate run or an already-recorded
          trace, an unrecorded baseline

A record is schema_version 2 and every value in it derives from the run's own
files; the tool refuses to record rather than default a switch, a rate or a
statistic. `result` is one of valid-world-run, rejected-crash,
rejected-unclean-exit, rejected-correctness, rejected-no-world. A comparison
carries an independent `reasons` list, and its FPS delta is null unless
`reasons` is empty and the verdict is `matched-workload`.
"""

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest


REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOL = os.path.join(REPO, "scripts", "track_run.py")

SHUTDOWN = (
    "2026-12-02T06:47:31.504122Z INFO victory_hle::modules::lifecycle: "
    "title suspended; ending the title"
)


def frame(fps, ms, draws):
    return (
        "2026-12-02T06:47:00.000000Z INFO victory_gpu::host: "
        f"{fps} fps, {ms} ms/frame (1.0 preparing: copies 0.5 ms 1.0 MB, "
        "textures 0.2 ms 0.5 MB; 0.0 on the GPU; 0.0 copying back 0.0 MB), "
        f"{draws} draws/frame, dropped 0 without a host pipeline (0 being made) "
        "and 0 indirect; heap buffers 0.0 passes 0.0 ms"
    )


def copystat():
    return (
        "2026-12-02T06:47:01.000000Z INFO victory_gpu::copystat: "
        "copies per frame: 20.0 submissions; 1000 title copies 4.0 MB; "
        "5 refreshes 177.3 MB, 0 skipped 0.0 MB; 6 runs 0.0 ms; "
        "0 queries 0.00 ms, moves 1.88 ms, 0.00 MB unmapped; 0 page faults; "
        "3 watches 0.07 ms, 5000.0 MB checked, 170.3 MB unchanged; "
        "0.0 fallbacks; 350 guard faults; textures 0.0 MB watched and changed"
    )


def verified_line(value):
    return (
        "2026-12-02T06:47:01.500000Z  INFO victory_gpu::copystat:   "
        "refresh epochs per frame (VICTORY_REFRESH_EPOCH=1, verified %d): "
        "0 spans answered clean (0.0 MB), 0.0 whole-span verifications over 0.0 MB; "
        "disagreements 0.0 a frame, 0 since the start "
        "(an answer omitted a write the journal had)" % value
    )


def disagreement_line(count):
    return (
        "2026-12-02T06:47:02.000000Z INFO victory_gpu::copystat: "
        "refresh epochs per frame: disagreements 1.0 a frame, "
        "%d since the start (an answer omitted a write the journal had)" % count
    )


def loss_line(what="descriptor record"):
    return (
        "2026-12-02T06:47:02.500000Z WARN victory_gpu::watch: n=1 what=\"%s\" "
        "at=0x88af0090 len=12 there=false title memory not written" % what
    )


class TrackRunTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = self._tmp.name
        self.commit = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=REPO, text=True
        ).strip()

    def tearDown(self):
        self._tmp.cleanup()

    def write(self, name, content):
        path = os.path.join(self.tmp, name)
        if isinstance(content, bytes):
            with open(path, "wb") as handle:
                handle.write(content)
        else:
            with open(path, "w", encoding="utf-8", newline="\n") as handle:
                handle.write(content)
        return path

    def rows(self, store):
        if not os.path.exists(store):
            return []
        with open(store, encoding="utf-8") as handle:
            return [json.loads(line) for line in handle if line.strip()]

    def row_for(self, store, name):
        return next(row for row in self.rows(store) if row["run"] == name)

    def csv_text(self, path):
        with open(path, encoding="utf-8") as handle:
            return handle.read()

    def invoke(
        self,
        name,
        store,
        csv_path,
        fps=10.0,
        baseline=None,
        disagreements=0,
        world=True,
        conditions=None,
        world_floor=None,
        allow_retrace=False,
        clean_shutdown=True,
        journal_status=0,
        journal_text=None,
        failed=False,
        unhandled=False,
        verified=None,
        verification_rate=0,
        losses=0,
        trace=None,
    ):
        if trace is None:
            lines = [
                frame(
                    str(fps),
                    "%.3f" % (1000.0 / fps),
                    (1000 + index) if world else (10 + index),
                )
                for index in range(5)
            ]
            lines.extend(copystat() for _ in range(3))
            if verified is not None:
                lines.append(verified_line(verified))
            if disagreements:
                lines.append(disagreement_line(disagreements))
            lines.extend(loss_line() for _ in range(losses))
            if clean_shutdown:
                lines.append(SHUTDOWN)
            trace = self.write(name + ".log", "\n".join(lines) + "\n")
        if journal_text is None:
            journal_lines = ["2026-12-02T06:45:22+00:00 host systemd[1]: Started unit."]
            if journal_status is not None:
                journal_lines.append(
                    "2026-12-02T06:47:34+00:00 host systemd[1]: unit: Main process "
                    "exited, code=exited, status=%d/SUCCESS" % journal_status
                )
            if failed:
                journal_lines.append(
                    "2026-12-02T06:47:35+00:00 host systemd[1]: unit: "
                    "Failed with result 'exit-code'."
                )
            journal_text = "\n".join(journal_lines) + "\n"
        journal = self.write(name + ".journal", journal_text)
        launcher_text = "ordinary launcher output\n"
        if unhandled:
            launcher_text += (
                "VIctory: unhandled exception 0xc0000005 at victory+0x1 "
                "(write 0x0: read-write)\n"
            )
        launcher = self.write(name + "-launcher.log", launcher_text)
        if conditions is None:
            conditions = (
                "  run: VICTORY_GENERATION_WALK=1 VICTORY_EPOCH_VERIFY=%s "
                "VICTORY_EPOCH_VERIFY_RATE=%d\n"
                % ("1" if verification_rate else "0", verification_rate)
            )
        conditions_path = self.write(name + ".conditions", conditions)
        arguments = [
            sys.executable, "-I", TOOL,
            "--run", name,
            "--unit", "gta6-" + name + ".service",
            "--repo", REPO,
            "--commit", "HEAD",
            "--trace", trace,
            "--journal", journal,
            "--launcher-log", launcher,
            "--conditions", conditions_path,
            "--store", store,
            "--csv", csv_path,
        ]
        if baseline:
            arguments.extend(["--baseline", baseline])
        if world_floor is not None:
            arguments.extend(["--world-draws", str(world_floor)])
        if allow_retrace:
            arguments.append("--allow-retrace")
        return subprocess.run(arguments, capture_output=True, text=True, check=False)

    def test_record_computes_mean_world_fps_and_appends_jsonl_and_csv(self):
        trace = self.write("run.log", "\n".join([
            frame("30.0", "33.3", 10),
            frame("30.0", "33.3", 10),
            frame("10.0", "100.0", 600),
            frame("12.0", "83.3", 700),
            frame("14.0", "71.4", 800),
            frame("16.0", "62.5", 900),
            frame("18.0", "55.6", 1000),
            SHUTDOWN,
        ]) + "\n")
        journal = self.write("run.journal", "\n".join([
            "2026-12-02T06:45:22+00:00 host systemd[1]: Started unit.",
            "2026-12-02T06:47:34+00:00 host systemd[1]: unit: Main process exited, "
            "code=exited, status=0/SUCCESS",
        ]) + "\n")
        launcher = self.write("run-launcher.log", "ordinary launcher output\n")
        conditions = self.write(
            "conditions.txt", "VICTORY_EPOCH_VERIFY=0\nVICTORY_EPOCH_VERIFY_RATE=0\n"
        )
        candidate = self.write("candidate.exe", b"test candidate bytes\x00\xff")
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")

        proc = subprocess.run([
            sys.executable, "-I", TOOL,
            "--run", "synthetic-world",
            "--unit", "gta6-synthetic.service",
            "--repo", REPO,
            "--commit", "HEAD",
            "--trace", trace,
            "--journal", journal,
            "--launcher-log", launcher,
            "--conditions", conditions,
            "--candidate", candidate,
            "--store", store,
            "--csv", csv_path,
        ], capture_output=True, text=True, check=False)

        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        self.assertIn("world mean FPS: 14.000", proc.stdout)
        self.assertIn("samples 5 of draws>=500", proc.stdout)
        self.assertIn(self.commit, proc.stdout)
        self.assertIn("clean shutdown yes", proc.stdout)
        rows = self.rows(store)
        self.assertEqual(len(rows), 1)
        row = rows[0]
        self.assertEqual(row["schema_version"], 2)
        self.assertEqual(row["run"], "synthetic-world")
        self.assertEqual(row["unit"], "gta6-synthetic.service")
        self.assertEqual(row["code_commit"], self.commit)
        self.assertEqual(row["world_draws"], 500)
        self.assertEqual(row["world_scope"], "world.draws>=500")
        self.assertEqual(row["exit"]["status"], 0)
        self.assertTrue(row["exit"]["clean_shutdown"])
        self.assertEqual(row["exit"]["unhandled_faults"], 0)
        self.assertEqual(row["exit"]["started_at"], "2026-12-02T06:45:22+00:00")
        self.assertEqual(row["exit"]["finished_at"], "2026-12-02T06:47:34+00:00")
        self.assertAlmostEqual(row["exit"]["wall_seconds"], 132.0)
        self.assertEqual(row["verification"]["rate"], 0)
        self.assertIsNone(row["verification"]["trace_verified"])
        self.assertEqual(row["verification"]["disagreements"], 0)
        self.assertEqual(row["verification"]["descriptor_record_loss_warnings"], 0)
        self.assertEqual(row["performance"]["world"]["n"], 5)
        self.assertAlmostEqual(row["performance"]["world"]["fps_mean"], 14.0)
        self.assertAlmostEqual(row["performance"]["world"]["fps_median"], 14.0)
        self.assertAlmostEqual(row["performance"]["world"]["frame_ms_mean"], 74.56)
        self.assertAlmostEqual(row["performance"]["world"]["frame_ms_p90"], 83.3)
        self.assertEqual(row["result"], "valid-world-run")
        with open(trace, "rb") as handle:
            trace_bytes = handle.read()
        self.assertEqual(row["trace"]["sha256"], hashlib.sha256(trace_bytes).hexdigest())
        self.assertEqual(
            row["candidate"]["sha256"], hashlib.sha256(b"test candidate bytes\x00\xff").hexdigest()
        )
        table = self.csv_text(csv_path)
        self.assertIn("descriptor_record_loss_warnings", table)
        self.assertIn("clean_shutdown", table)
        self.assertIn("synthetic-world", table)
        self.assertIn(self.commit, table)
        self.assertIn("14.0", table)

    def test_baseline_delta_uses_matched_workload_and_duplicate_is_rejected(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        baseline = self.invoke("baseline", store, csv_path, 10.0)
        self.assertEqual(baseline.returncode, 0, baseline.stderr or baseline.stdout)
        candidate = self.invoke("candidate", store, csv_path, 12.0, baseline="baseline")
        self.assertEqual(candidate.returncode, 0, candidate.stderr or candidate.stdout)
        self.assertIn("baseline mean FPS delta: +2.000", candidate.stdout)
        self.assertIn("matched-workload", candidate.stdout)
        rows = self.rows(store)
        self.assertEqual(len(rows), 2)
        comparison = rows[1]["comparison"]
        self.assertEqual(comparison["baseline"], "baseline")
        self.assertEqual(comparison["reasons"], [])
        self.assertEqual(comparison["verdict"], "matched-workload")
        self.assertAlmostEqual(comparison["fps_mean_delta"], 2.0)
        self.assertAlmostEqual(comparison["fps_mean_delta_percent"], 20.0)
        self.assertEqual(comparison["baseline_verification_rate"], 0)
        self.assertEqual(comparison["baseline_world_draws"], 500)

        duplicate = self.invoke("candidate", store, csv_path, 12.0, baseline="baseline")
        self.assertEqual(duplicate.returncode, 2)
        self.assertIn("already recorded", duplicate.stderr)
        self.assertEqual(len(self.rows(store)), 2)

    def test_correctness_failure_blocks_matched_baseline_verdict(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        baseline = self.invoke("baseline", store, csv_path, 10.0)
        self.assertEqual(baseline.returncode, 0, baseline.stderr or baseline.stdout)
        broken = self.invoke(
            "broken", store, csv_path, 12.0, baseline="baseline", disagreements=1
        )
        self.assertEqual(broken.returncode, 0, broken.stderr or broken.stdout)
        row = self.row_for(store, "broken")
        self.assertEqual(row["result"], "rejected-correctness")
        comparison = row["comparison"]
        self.assertEqual(comparison["verdict"], "incomparable")
        self.assertEqual(comparison["reasons"], ["current-rejected-correctness"])
        self.assertIsNone(comparison["fps_mean_delta"])
        self.assertIsNone(comparison["fps_mean_delta_percent"])
        self.assertIsNone(comparison["frame_ms_median_delta"])
        self.assertAlmostEqual(comparison["workload_ratios"]["draws_median"], 1.0)
        self.assertIn("no mean FPS delta claimed", broken.stdout)
        self.assertNotIn("baseline mean FPS delta", broken.stdout)

    def test_menu_only_run_is_recorded_with_null_world_stats(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        baseline = self.invoke("baseline", store, csv_path, 10.0)
        self.assertEqual(baseline.returncode, 0, baseline.stderr or baseline.stdout)
        menu = self.invoke("menu", store, csv_path, 30.0, baseline="baseline", world=False)
        self.assertEqual(menu.returncode, 0, menu.stderr or menu.stdout)
        self.assertIn("world mean FPS: n/a", menu.stdout)
        self.assertIn("incomparable", menu.stdout)
        row = self.row_for(store, "menu")
        self.assertEqual(row["result"], "rejected-no-world")
        self.assertEqual(row["performance"]["world"]["n"], 0)
        self.assertIsNone(row["performance"]["world"]["fps_mean"])
        self.assertEqual(row["comparison"]["verdict"], "incomparable")
        self.assertEqual(row["comparison"]["reasons"][0], "current-rejected-no-world")
        self.assertIn("insufficient-world-samples", row["comparison"]["reasons"])
        self.assertIsNone(row["comparison"]["fps_mean_delta"])

    def test_real_condition_layout_sets_verification_rate_and_blocks_comparison(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        baseline = self.invoke("baseline", store, csv_path, 10.0)
        self.assertEqual(baseline.returncode, 0, baseline.stderr or baseline.stdout)
        verified = self.invoke(
            "verified",
            store,
            csv_path,
            12.0,
            baseline="baseline",
            conditions="  run: VICTORY_GENERATION_WALK=1 VICTORY_EPOCH_VERIFY=1 "
            "VICTORY_EPOCH_VERIFY_RATE=1\n",
            verified=1,
        )
        self.assertEqual(verified.returncode, 0, verified.stderr or verified.stdout)
        row = self.row_for(store, "verified")
        self.assertEqual(row["verification"]["rate"], 1)
        self.assertTrue(row["verification"]["trace_verified"])
        self.assertEqual(row["comparison"]["verdict"], "incomparable")
        self.assertEqual(row["comparison"]["reasons"], ["verification-mismatch"])
        self.assertIsNone(row["comparison"]["fps_mean_delta"])
        self.assertIn("verification-mismatch", verified.stdout)

    def test_multi_arm_conditions_choose_the_runs_own_arm(self):
        brief = (
            "T017 arms after T033\n"
            "\n"
            "  run91-verify: VICTORY_GENERATION_WALK=1 VICTORY_EPOCH_VERIFY=1 "
            "VICTORY_EPOCH_VERIFY_RATE=1\n"
            "    Correctness only; frame timing is discarded.\n"
            "  run92-candidate: VICTORY_GENERATION_WALK=1 VICTORY_EPOCH_VERIFY=0\n"
            "    Clean candidate timing.\n"
        )
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        unchecked = self.invoke(
            "run92-candidate", store, csv_path, conditions=brief, verified=0
        )
        self.assertEqual(unchecked.returncode, 0, unchecked.stderr or unchecked.stdout)
        checked = self.invoke(
            "run91-verify", store, csv_path, conditions=brief, verified=1
        )
        self.assertEqual(checked.returncode, 0, checked.stderr or checked.stdout)
        unverified_row = self.row_for(store, "run92-candidate")
        verified_row = self.row_for(store, "run91-verify")
        self.assertEqual(unverified_row["verification"]["rate"], 0)
        self.assertEqual(unverified_row["verification"]["conditions_arm"], "run92-candidate")
        self.assertEqual(verified_row["verification"]["rate"], 1)
        self.assertEqual(verified_row["verification"]["conditions_arm"], "run91-verify")

    def test_ambiguous_conditions_are_refused_unless_they_agree(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        ambiguous = self.invoke(
            "ambiguous",
            store,
            csv_path,
            conditions="VICTORY_EPOCH_VERIFY=1\nVICTORY_EPOCH_VERIFY_RATE=1\n"
            "\n"
            "VICTORY_EPOCH_VERIFY=0\n",
        )
        self.assertEqual(ambiguous.returncode, 2)
        self.assertIn("ambiguous", ambiguous.stderr)
        self.assertEqual(self.rows(store), [])

        agreeing = self.invoke(
            "agreeing",
            store,
            csv_path,
            conditions="VICTORY_EPOCH_VERIFY=1\nVICTORY_EPOCH_VERIFY_RATE=2\n"
            "\n"
            "VICTORY_EPOCH_VERIFY=1\nVICTORY_EPOCH_VERIFY_RATE=2\n",
        )
        self.assertEqual(agreeing.returncode, 0, agreeing.stderr or agreeing.stdout)
        self.assertEqual(self.row_for(store, "agreeing")["verification"]["rate"], 2)

    def test_verify_rate_follows_the_runtime_precedence(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        cases = [
            ("switch-off-beats-rate", "VICTORY_EPOCH_VERIFY=0\nVICTORY_EPOCH_VERIFY_RATE=1\n", 0),
            ("rate-zero-means-default", "VICTORY_EPOCH_VERIFY=1\nVICTORY_EPOCH_VERIFY_RATE=0\n", 256),
            ("switch-on-without-rate", "VICTORY_EPOCH_VERIFY=1\n", 256),
            ("rate-without-switch", "VICTORY_EPOCH_VERIFY_RATE=1\n", 0),
            ("plain-rate", "VICTORY_EPOCH_VERIFY=1\nVICTORY_EPOCH_VERIFY_RATE=7\n", 7),
        ]
        for index, (name, conditions, expected) in enumerate(cases):
            proc = self.invoke(name, store, csv_path, 10.0 + index, conditions=conditions)
            self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
            self.assertEqual(
                self.row_for(store, name)["verification"]["rate"], expected, name
            )

    def test_conditions_without_a_switch_are_refused(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke(
            "no-switches", store, csv_path, conditions="A note about the run.\n"
        )
        self.assertEqual(proc.returncode, 2)
        self.assertIn("names neither", proc.stderr)
        self.assertEqual(self.rows(store), [])

    def test_trace_verified_flag_must_agree_with_conditions(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        silent_trace = self.invoke(
            "claims-verifier-off",
            store,
            csv_path,
            conditions="VICTORY_EPOCH_VERIFY=1\nVICTORY_EPOCH_VERIFY_RATE=1\n",
            verified=0,
        )
        self.assertEqual(silent_trace.returncode, 2)
        self.assertIn("verified 0", silent_trace.stderr)
        self.assertEqual(self.rows(store), [])

        hidden_verifier = self.invoke(
            "claims-verifier-on",
            store,
            csv_path,
            conditions="VICTORY_EPOCH_VERIFY=0\n",
            verified=1,
        )
        self.assertEqual(hidden_verifier.returncode, 2)
        self.assertIn("verifier running", hidden_verifier.stderr)
        self.assertEqual(self.rows(store), [])

        agreeing = self.invoke(
            "agrees",
            store,
            csv_path,
            conditions="VICTORY_EPOCH_VERIFY=1\nVICTORY_EPOCH_VERIFY_RATE=1\n",
            verified=1,
        )
        self.assertEqual(agreeing.returncode, 0, agreeing.stderr or agreeing.stdout)
        self.assertTrue(self.row_for(store, "agrees")["verification"]["trace_verified"])

    def test_descriptor_record_loss_warning_rejects_the_run(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke("lossy", store, csv_path, losses=2)
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        row = self.row_for(store, "lossy")
        self.assertEqual(row["result"], "rejected-correctness")
        self.assertEqual(row["verification"]["descriptor_record_loss_warnings"], 2)
        self.assertIn("descriptor record loss warnings 2", proc.stdout)
        self.assertIn("descriptor_record_loss_warnings", self.csv_text(csv_path))

    def test_crash_status_rejects_the_run(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke(
            "crashed", store, csv_path, journal_status=5, failed=True, clean_shutdown=False
        )
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        row = self.row_for(store, "crashed")
        self.assertEqual(row["result"], "rejected-crash")
        self.assertEqual(row["exit"]["status"], 5)
        self.assertEqual(row["exit"]["result"], "failed")
        self.assertFalse(row["exit"]["clean_shutdown"])

    def test_unhandled_fault_rejects_the_run(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke("faulted", store, csv_path, unhandled=True)
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        row = self.row_for(store, "faulted")
        self.assertEqual(row["result"], "rejected-crash")
        self.assertEqual(row["exit"]["unhandled_faults"], 1)
        self.assertFalse(row["exit"]["clean_shutdown"])

    def test_missing_clean_shutdown_rejects_the_run(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke("unclean", store, csv_path, clean_shutdown=False)
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        row = self.row_for(store, "unclean")
        self.assertEqual(row["result"], "rejected-unclean-exit")
        self.assertFalse(row["exit"]["clean_shutdown"])
        self.assertIn("clean shutdown no", proc.stdout)
        self.assertIn("rejected-unclean-exit", self.csv_text(csv_path))

    def test_journal_without_a_start_line_records_no_wall_time(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke(
            "excerpt",
            store,
            csv_path,
            journal_text="2026-12-02T06:47:34+00:00 host systemd[1]: unit: "
            "Main process exited, code=exited, status=0/SUCCESS\n",
        )
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        row = self.row_for(store, "excerpt")
        self.assertEqual(row["exit"]["status"], 0)
        self.assertIsNone(row["exit"]["started_at"])
        self.assertIsNone(row["exit"]["wall_seconds"])
        self.assertEqual(row["exit"]["finished_at"], "2026-12-02T06:47:34+00:00")
        self.assertEqual(row["result"], "valid-world-run")
        self.assertIn("no wall time recorded", proc.stdout)

    def test_world_threshold_mismatch_withholds_the_delta(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        baseline = self.invoke("baseline", store, csv_path, 10.0)
        self.assertEqual(baseline.returncode, 0, baseline.stderr or baseline.stdout)
        moved = self.invoke(
            "moved", store, csv_path, 12.0, baseline="baseline", world_floor=800
        )
        self.assertEqual(moved.returncode, 0, moved.stderr or moved.stdout)
        row = self.row_for(store, "moved")
        self.assertEqual(row["world_draws"], 800)
        self.assertEqual(row["world_scope"], "world.draws>=800")
        self.assertEqual(row["comparison"]["reasons"], ["world-threshold-mismatch"])
        self.assertEqual(row["comparison"]["verdict"], "incomparable")
        self.assertIsNone(row["comparison"]["fps_mean_delta"])

    def test_duplicate_trace_is_refused_unless_allowed(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        first = self.invoke("alpha", store, csv_path, 10.0)
        self.assertEqual(first.returncode, 0, first.stderr or first.stdout)
        shared = os.path.join(self.tmp, "alpha.log")
        duplicate = self.invoke("beta", store, csv_path, 11.0, trace=shared)
        self.assertEqual(duplicate.returncode, 2)
        self.assertIn("already recorded as run alpha", duplicate.stderr)
        self.assertEqual(len(self.rows(store)), 1)
        allowed = self.invoke("beta", store, csv_path, 11.0, trace=shared, allow_retrace=True)
        self.assertEqual(allowed.returncode, 0, allowed.stderr or allowed.stdout)
        rows = self.rows(store)
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[0]["trace"]["sha256"], rows[1]["trace"]["sha256"])

    def test_rebuild_csv_restores_every_row(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        for name, fps in (("first", 10.0), ("second", 12.0)):
            proc = self.invoke(name, store, csv_path, fps)
            self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        with open(store, "rb") as handle:
            store_before = handle.read()
        os.remove(csv_path)
        rebuild = subprocess.run(
            [sys.executable, "-I", TOOL, "--store", store, "--csv", csv_path, "--rebuild-csv"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(rebuild.returncode, 0, rebuild.stderr or rebuild.stdout)
        self.assertIn("rebuilt", rebuild.stdout)
        table = self.csv_text(csv_path)
        self.assertIn("first", table)
        self.assertIn("second", table)
        with open(store, "rb") as handle:
            self.assertEqual(handle.read(), store_before)

    def test_unusable_trace_exits_two_without_recording(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        empty = self.write("empty.log", "\n")
        proc = self.invoke("empty", store, csv_path, trace=empty)
        self.assertEqual(proc.returncode, 2)
        self.assertIn("no complete FPS or telemetry samples", proc.stderr)
        self.assertNotIn("Traceback", proc.stderr)
        self.assertFalse(os.path.exists(store))
        self.assertFalse(os.path.exists(csv_path))

    def test_another_schema_version_refuses_to_be_read(self):
        store = self.write("performance.jsonl", json.dumps({
            "schema_version": 1,
            "run": "run84",
            "trace": {"sha256": "0" * 64},
        }) + "\n")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke("new-run", store, csv_path)
        self.assertEqual(proc.returncode, 2)
        self.assertIn("schema_version", proc.stderr)
        self.assertIn("migrate", proc.stderr)
        self.assertEqual(len(self.rows(store)), 1)
        rebuild = subprocess.run(
            [sys.executable, "-I", TOOL, "--store", store, "--csv", csv_path, "--rebuild-csv"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(rebuild.returncode, 2)
        self.assertIn("schema_version", rebuild.stderr)

    def test_unrecorded_baseline_is_refused(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke("orphan", store, csv_path, baseline="missing")
        self.assertEqual(proc.returncode, 2)
        self.assertIn("baseline run missing is not recorded", proc.stderr)
        self.assertEqual(self.rows(store), [])

    def test_verifier_off_summary_says_trace_agrees_with_conditions(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        proc = self.invoke("off", store, csv_path, verified=0, verification_rate=0)
        self.assertEqual(proc.returncode, 0, proc.stderr or proc.stdout)
        self.assertIn("trace agrees with the conditions", proc.stdout)
        self.assertNotIn("confirms the verifier ran", proc.stdout)

    def test_rejection_and_rate_mismatch_are_independent_reasons(self):
        store = os.path.join(self.tmp, "performance.jsonl")
        csv_path = os.path.join(self.tmp, "performance.csv")
        baseline = self.invoke("baseline", store, csv_path, 10.0)
        self.assertEqual(baseline.returncode, 0, baseline.stderr or baseline.stdout)
        broken = self.invoke(
            "broken", store, csv_path, 12.0, baseline="baseline",
            disagreements=1, verification_rate=1, verified=1,
        )
        self.assertEqual(broken.returncode, 0, broken.stderr or broken.stdout)
        comparison = self.row_for(store, "broken")["comparison"]
        self.assertEqual(
            comparison["reasons"], ["current-rejected-correctness", "verification-mismatch"]
        )
        self.assertEqual(comparison["verdict"], "incomparable")
        self.assertIsNone(comparison["fps_mean_delta"])
        self.assertIsNone(comparison["fps_mean_delta_percent"])
        self.assertIsNone(comparison["frame_ms_median_delta"])

    def test_malformed_store_rows_exit_two_without_traceback(self):
        empty = self.write("empty-object.jsonl", "{}\n")
        csv_path = os.path.join(self.tmp, "performance.csv")
        for name, store in (("empty object", empty),):
            with self.subTest(case=name):
                proc = subprocess.run(
                    [sys.executable, "-I", TOOL, "--store", store, "--csv", csv_path, "--rebuild-csv"],
                    capture_output=True, text=True, check=False,
                )
                self.assertEqual(proc.returncode, 2)
                self.assertNotIn("Traceback", proc.stderr)
                self.assertIn("track_run.py: error:", proc.stderr)

        store = os.path.join(self.tmp, "nested.jsonl")
        made = self.invoke("made", store, csv_path)
        self.assertEqual(made.returncode, 0, made.stderr or made.stdout)
        row = self.rows(store)[0]
        row["performance"] = {}
        self.write("nested.jsonl", json.dumps(row) + "\n")
        proc = subprocess.run(
            [sys.executable, "-I", TOOL, "--store", store, "--csv", csv_path, "--rebuild-csv"],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(proc.returncode, 2)
        self.assertNotIn("Traceback", proc.stderr)
        self.assertIn("track_run.py: error:", proc.stderr)


if __name__ == "__main__":
    unittest.main()
