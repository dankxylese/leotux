# /save — coordination, scout and T038 handoff, 2026-12-02

## Stop state

- Reviewed production/integration master before this save branch: `421b2449ea923f3c6edc769c46c893af951aa68a`, pushed to `origin/master`.
- Save branch: `save/2026-12-02`. It carries the dashboard migration fix `ec3d7195`, documentation fix `d7f78e80`, and this final handoff commit.
- `delegate_task(action=list)` returned zero live subagents. No active game unit or game/build writer remained at the snapshot.
- No game was launched during this save. Run93 is the only run in this work cycle; it was rejected and is not a benchmark.
- The main working tree remains undisturbed while this save branch is prepared. The 28 modified files below are the previously reviewed changes plus the two residual review-token fixes and this handoff log.

## Work completed

1. Reprioritized the backlog toward structural 30 FPS work. Implementation is now T004, T008 and T009; optional small items return only for a structural dependency, a required correctness gate or no structural lane proceeding.
2. Moved ordinary and high-risk implementation, digging and lane-local documentation to agents. The orchestrator coordinates and retains central builds, Wine tests, game launches, runtime evidence, shared TODO updates and sequential merges. Exceptions are unusually sensitive work or a bounded one-file fix, logged and reviewed like any other change. Final coordination review: PASS.
3. Completed the repository split to `dankxylese/leotux`. Former-upstream issue/PR/commit links are archived text citations, not repointed dead links. The dashboard resolves the real default branch, discovers a D3D- table by title, reports missing sources explicitly, and no longer reads a fixed archived issue. Five workflows now trigger on master.
4. Scouted `lobomfz/VIctory-xmem` at `d04424865976b18bc0eab85f376e8fef1fe71218` (GPL-3.0, techniques only). Final independent review: PASS. T008 now requires per-key/store-class censuses plus pendings, broad-fallback rate and journal atomics. T009 requires destination classes and both GPU and submit-thread measurements; host realization is excluded. No VRAM ticket or Mesa work entered the backlog. The third-party FPS cause remains unattributed.
5. Run93-t011-control was recorded as `rejected-crash`: FETCH_CHECK stopped a four-byte-past-logical-length fetch after 51.220 s, with zero accepted world samples, zero unhandled faults, zero verifier disagreements and zero descriptor-record loss. It is not a timing result. T011's future timing arms now use FETCH_CHECK=0.
6. T038 root-caused, fixed and merged at `421b2449`: the guard used the copy's unrounded length while the fetch used its 16-byte-padded hash extent. The behavior-preserving seam, tests-only RED, minimal production change and two independent reviews are complete. T011 and T016 remain blocked on the separately approved T038 diagnostics run.
7. Final /save review found and corrected migration defects in the dashboard, workflows, TODO dependencies, translations, citations and the static upstream label. Final code and documentation reviews: PASS.

## Measured gates

- T038 focused RED/GREEN: exact run93 unit RED; five controls pass; odd-copy guard RED; aligned control pass. Focused GREEN 8/8.
- T038 branch and merged-master serial gates: both 562 passed, 3 failed, 43 ignored. The only failures are the established runner-exposure baseline:
  - `descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in`
  - `descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`
  - `titlewrite::tests::sites_are_not_written_into_the_source_tree`
- Python gates on the final save branch: preflight 95 pass/1 skip; dashboard 51 pass; i18n 9 pass; tracker 24 pass; frame budget 12 pass; compileall and `git diff --check` pass.
- Live `progress_dashboard.py --github`: PR, D3D-table and coordination sources report `missing` with reasons; CI on master is present. No empty source is reported as `ok`.
- Docs-link suite: six pre-existing problems only (missing RX9070GRE.txt, two scarlight template targets, and three stale anchors across dev-tools.md and the Arabic quickstart). No new missing target was introduced.
- No former-owner literal remains in the save tree. All 39 TODO index rows and physical issue lines match.

## Active lanes and next required gates

### T038 — merged, runtime-awaiting

- Candidate commit `421b2449ea923f3c6edc769c46c893af951aa68a`.
- Candidate `run-dirs/leotux-t038/candidate-victory-421b2449.exe`, SHA-256 `ac4847726c939b02836a2fa9412a143540e303b4b6556cbc083b9b9739d02406`.
- Conditions `run-dirs/leotux-t038/conditions-421b2449.txt`; unit `gta6-leotux-t038-fetch-check.service`.
- Next gate: separately approved diagnostics run with FETCH_CHECK, RELAY_COPY, UPCOPY_CHECK and rate-1 epoch verification. Require at least five world samples, clean exit and zero whole-span, collection, upcopy or descriptor-record failures. Diagnostics only, no FPS verdict.

### T011 — reviewed, unmerged and blocked on T038

- Worktree `worktrees/t011-carded-range-index`, branch `leotux-t011-carded-range-index`, HEAD `dde5b8d9fff53b531b8e2d46aed454d27a587cf2`, clean and pushed.
- Next gates after T038: control then index, each with its own immediate owner approval. Both timing arms use FETCH_CHECK=0; all other matched conditions stay unchanged.
- Conditions `run-dirs/leotux-t011/conditions-dde5b8d9.txt`.

### T035 / T034 / T010 / T017

- T035 candidate `842c52dc`, then T034 candidate `2d5c3875`: merged and runtime-awaiting, no dedicated worktrees. Both are correctness-only with rate-1 verification.
- T017 waits for a reviewed post-T034/T035 structural candidate; no launch was authorized by this save.
- T010 candidate `3a42f6f1`: merged and runtime-awaiting; rescued must be >0 or the result is inconclusive. No timing verdict.
- T016 stays parked on T038. Run93 provisionally observed overlap but cannot close it or price a follow-on mechanism.

### Other retained worktree

`/home/manse/A.Projects/GTA6-Emulation/worktrees/coalesce-reland`, HEAD `ffec76441537be333751c726750b6b9b9e29e2a2`, is clean tests-only history with no new runtime request.

## Runtime order and stores

Runtime evidence follows T035, T034, T017, T038 diagnostics, T011, then T010, with any newly reviewed structural candidate ahead of the smaller arms. Every launch needs its own immediate owner green light and a `track_run.py` record afterward.

- TODO: `docs/knowledge-base/TODO.md`.
- External queue: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`.
- Performance: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/performance.jsonl` and `performance.csv`.
- Scout report/verifier: `leonida-reviews/lobomfz-xmem-scout.md` and `lobomfz-xmem-verifier.md`.
- T038 reviews: `leonida-reviews/t038-verifier1-guard.md` and `t038-verifier2-upcheck.md`.
- Final save reviews: `leonida-reviews/save-2026-12-02-code-review.md` and `save-2026-12-02-docs-review.md`.

## Architectural/documentation changes

The coordination model and structural-first priority are intentional changes and are documented in `AGENTS.md`, `strategy.md` and `docs/knowledge-base/parallel-development.md`. No rendering or memory-model constraint changed beyond T038's guard correction. No new runtime approval was inferred.

## Files uncommitted before this handoff commit

```text
M .github/ISSUE_TEMPLATE/config.yml
 M AGENTS.md
 M CONTRIBUTING.md
 M docs/README.md
 M docs/buffer_formats.md
 M docs/character_models.md
 M docs/character_skeleton.md
 M docs/d3d12_command_objects.md
 M docs/d3d12_vulkan.md
 M docs/descriptor_lookup_ada.md
 M docs/descriptor_lookup_apple.md
 M docs/descriptor_lookup_intel.md
 M docs/design.md
 M docs/first_light.md
 M docs/gameinput.md
 M docs/gbuffer.md
 M docs/gpu_test_results.md
 M docs/knowledge-base/parallel-development.md
 M docs/linux-progress.md
 M docs/material_pass_replay.md
 M docs/models.md
 M docs/pipeline_check.md
 M docs/rsc8_audio.md
 M docs/runtime_imports.md
 M docs/sgd5_render_states.md
 M docs/shader_inputs.md
 M strategy.md
 M tests/test_progress_dashboard.py
```
