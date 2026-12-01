# Four-fork scout, candidate registration and documentation save

## Scout artifacts

Full read-only scouts of ReTerryDavis/ReVIctory, eikkapine/victory-amd,
readmet3xt-lab/foxhound and Zetsukae/Northstar-AMD are complete, followed by an
independent cross-repo verification. Reports live outside Git at:

- `fork-reviews/reports/reterrydavis-revictory.md`
- `fork-reviews/reports/eikkapine-victory-amd.md`
- `fork-reviews/reports/readmet3xt-foxhound.md`
- `fork-reviews/reports/zetsukae-northstar-amd.md`
- `fork-reviews/reports/cross-repo-synthesis.md`
- `fork-reviews/reports/scout-summary.md`

The important corrections are recorded there: ReVIctory's 25-30 FPS is
cap-limited and hardware/scene-consistent, not a hidden 2x mechanism;
eikkapine's fleet aggregate is unsourced; Foxhound's 33.3 ms table is pre.3
cap-saturated data; Northstar's reports are mostly GPU-side and not fully
auditable. Section splitting, PLANE_PIN, FAULT_ASK, SUBMIT_SPLIT and
CBV_DIRECT do not become new local tickets.

## Tickets registered

All ten ranked candidates were added to `docs/knowledge-base/TODO.md` as
T023-T032, with atomic outcomes, proof requirements and dependencies:

1. T023: Series X card-copy threshold A/B.
2. T024: use `no_pending()` in `send_copied`.
3. T025: bounded bury-aside worker.
4. T026: residual guard-batching probe after coalescing/T004.
5. T027: GPU-only aliasing-pool census.
6. T028: adjacent card-step copy joining.
7. T029: cross-queue borrow-wait counters.
8. T030: live/idle card-copy census.
9. T031: never-made placed texture view probe.
10. T032: deterministic DSP convolution.

They are indexed but not queued yet: every candidate depends on T017 finishing
so its binary and timed arms stay uncontaminated. T023 additionally needs a
fresh runtime green light, and T026 waits for the protection-coalescing verdict
and T004's design. Existing queue order is otherwise unchanged.

## Current runtime state

T022's generation-skip verifier was merged on master at 6bbef4c6. Its merged
full gate measured 592 passed, 1 known pre-existing census failure, 42 ignored.
Two independent verifier passes completed.

T017's first correctness run, run90, ended with an X11 `BadRRCrtc` error and
was rejected for the verdict: one world FPS sample and no target 174 MiB range.
The verifier engaged with zero disagreements but not over the required scene.
Run90b used fresh display authorization and exited with status 0. Its telemetry
has not been parsed yet; run91 clean candidate and run92 clean control remain
pending. Their binary and environment must not change between arms.

## Save checks

This is a documentation-only tree: TODO registration and session logs, with no
production source changes. Under `/save` rules no test suite or fresh-context
code-review fan-out was run for this save. The previously untracked run89
session save is included in the documentation set. The untracked `worktrees/`
directory is not a commit candidate.

Next: parse run90b, complete the two clean T017 timing arms, then activate the
ranked tickets in dependency order with separate runtime green lights where
required.

## Post-save correction: run90b

The systemd-run start acknowledgement was not the run's exit result. Journal
evidence for invocation 9155cd67aedc45c6a5914f44e0a17b32 records a
`victory.exe+0x7cf825` write access violation and status 5 after 51m33s, not
status 0. The trace has 602 FPS samples but none with at least 500 draws, so
run90b is rejected for T017. Its verifier's zero disagreements covered a
front-end/loading scene, not the required world workload. See
`2026-12-01-t033-descriptor-record-safe-copy.md`.
