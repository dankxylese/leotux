# Guide for coding agents

Read this before changing anything here. [CONTRIBUTING.md](CONTRIBUTING.md) has the rules for every contributor and
[docs/design.md](docs/design.md) the formats and the translator's runtime contract; this file adds what an agent
tends to get wrong.

## What this is

A port template for the Xbox Series build of GTA VI, built on the player's PC from their own copy:
`make_game.py` carves and translates the shaders (RDNA2 → SPIR-V), exports the assets and builds `runtime/`, a PE
loader that maps the game's executable and resolves its imports to shims. Nothing of the game is in the repository.

## Where things are

- The notes under `docs/` record measured formats, indexed by [docs/README.md](docs/README.md); `docs/design.md` is the one quoted most.
- `scripts/` holds the GPU/Wine test runners (`run_gpu_tests.py`, `run_wine_tests.py`), the translator suite runner
  `run_semantic_tests.py`, `check_no_game_data.py` (see the first hard rule below) and PowerShell build helpers.
- `viewer/` is the map viewer: `index.html` plus `serve.py`, a local-only server for the exported world.
- `third_party/` holds the `rpf9-explorer` submodule (`tools/rpf9dump` needs `git submodule update --init`), the vendored `xtaskqueue` the `xgameruntime` shim links and the vendored `bcpack-rs` rANS decoder of the BCPack calibration tools.
- `game/xbox-1.0.2.1.json` is the per-file size and SHA-256 manifest of the Xbox package — hashes only, no game content.
- `tests/semantic/` is the translator regression suite; a new translator rule comes with a small hand-written `.asm` fixture there.

## Hard rules

- **No game data, ever**: no archives, executables, carved files, shaders in any form (DXBC, FSSM, disassembly,
  SPIR-V), textures, audio, or logs and reports that quote them, in commits, issues, pull requests or test
  fixtures. A test that needs a shader builds its input by hand or reads it from the user's work folder.
  `python -I scripts/check_no_game_data.py <path> ...` reads the first bytes of the files you name, so it catches a
  renamed file the extension check in CI misses.
- **No keys, decryption or protection workarounds.** If a format turns out to be encrypted, write that down in
  `docs/design.md` and stop there.
- **Nothing online**: no Xbox Live or Rockstar services or domains.
- **Fix, don't disable**: a shader the translator rejects gets a rule, not a skip list. A new rule goes into the
  contract table in `docs/design.md` with how it was confirmed (a GPU test, a Mesa/LLVM reference, or a count over
  the corpus).

## Claim before you start

- When the current repository has an open issue titled "Coordinating who works on what", claim work there before
  opening a pull request. It moves to a new issue when the thread gets long, so look it up instead of using an old
  number:

  ```sh
  gh issue list -R dankxylese/leotux --state open --search "Coordinating who works on what in:title"
  ```

  If no such issue exists, coordinate directly with the owner. With no `gh` auth, the search link in
  [CONTRIBUTING.md](CONTRIBUTING.md) works in a browser; say so when you cannot read the claims at all rather than
  guessing that a thing is unclaimed.

  Check the coordination tables, when present, and the open pull requests first. If someone has claimed the item or
  has a pull request for it, stop and tell the user instead of writing it a second time.
- Put the current item ID in the pull request, and `Depends on: #N` for every pull request yours builds on.
- Found work you won't do yourself (a bug, a missing method, a stale doc, a follow-up of your own pull request)?
  Post it in the current coordination issue as `finding: <one line>`, followed by where it is (file and line), why
  it matters, and whether it needs game files or particular hardware. With no coordination issue, tell the owner
  and record it in the local engineering queue instead.
- For the D3D12 → Vulkan layer (`runtime/shims/d3d12_*`, `runtime/src/vulkan_*`), also read
  [docs/d3d12_vulkan.md](docs/d3d12_vulkan.md) and the current engineering queue in
  [docs/knowledge-base/TODO.md](docs/knowledge-base/TODO.md). Archived upstream issue and pull-request
  numbers in older notes are evidence citations, not current claims or work assignments.

## Before you guess, look

- The format or behaviour may already be measured in `docs/design.md`. Quote the file and offset a claim comes from,
  or call it a hypothesis.
- Count over the whole corpus, not a sample: a rule that holds for 400 shaders can fail on the other 26 000.

## Test without the game first

None of these need game files. Most run in seconds - the translator suite takes a few minutes (433 files and 5 821
tests in 224 s on 16 cores) and the two builds longer - so run one translator test file while you iterate and the
whole suite once before the pull request:

```powershell
python -m compileall -q make_game.py tools tests
python -I make_game.py --help
python -I scripts/run_semantic_tests.py tests/semantic   # translator suite, one file per core; no LLVM, SPIR-V tools or GPU needed
python -m unittest discover -s tests/semantic -p test_<name>.py   # one translator test file
python -I tests/test_<name>.py                     # standalone standard-library unit test
node --test tests/test_viewer_streaming.cjs        # viewer streaming; needs Node 22+
dotnet build tools/rpf9dump/rpf9dump.csproj -c Release
cmake -S runtime -B runtime/build; cmake --build runtime/build --config RelWithDebInfo
ctest --test-dir runtime/build -C RelWithDebInfo --output-on-failure
```

`gta6rt` and the shims are Windows-only, so Linux and macOS configure the portable subset of the runtime tests. The
runtime tests that need the retail package read `LEONIDA_GAME_DIR` (and `LEONIDA_MOVIE`) and print `SKIP` when
unset; `loader_test` writes small PE images to `%TEMP%\leonida_loader_test`, which antivirus can block.

For pytest-based tests (the test files with `import pytest`, or no `__main__` block: they fail to import under
`python -I`), use a virtual environment and install the pinned dependencies in
[`tests/requirements.txt`](tests/requirements.txt). From the repository root, run `python -m pytest` with the
test file you want to check.

```powershell
python -m pip install -r tests/requirements.txt
python -m pytest tests/test_user_sgpr_census.py
```

With a work folder already built, a translator change is checked on a slice before the full run, and the result is
compared with the run before it:

```powershell
python -I tools/rdna2spirv.py <work>/shaders/dxbc/disasm --out <scratch> --limit 200
python -I tools/rdna2spirv.py <work>/shaders/dxbc/disasm --out <scratch> --shard 0/8   # one of 8 parallel slices
```

Shard runs write `index.part*.json`; merge them into `index.json` with `--merge`. Report translated and
`spirv-val`-valid counts before and after; a change that lowers either is a regression.

## Session Commands

### Checkpoint summaries

- Every checkpoint summary (`/save`, pause/resume, run reports and handoffs) must repeat **every pending game-run test**, not merely link to the runtime queue. Name the ticket/run, exact commit or preserved candidate, its next required gate and any blocker, and state that it still needs the owner's explicit green light. This keeps the runs visible so the owner can approve them without reconstructing the queue.

### /resume
1. Read the 3 most recent session logs in `docs/knowledge-base/logs/`
2. Read `strategy.md` (the native 30 FPS objective, structural programs, milestones, and decision gates)
3. Read `docs/knowledge-base/parallel-development.md` and `docs/knowledge-base/run-performance-tracker.md`
4. Read `docs/knowledge-base/TODO.md` IN FULL (the engineering queue: in-flight, ranked transfers, queued-for-later)
5. Read `docs/knowledge-base/closed-paths.md` (what has been tried and closed with evidence — do not re-litigate these)
6. Read `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-queue/queue.md`; restore every active lane's branch, worktree, queue state and uncommitted diff rather than inferring its state from a branch name
7. Summarize current state and what's left to do
8. Do not read source files as part of this process

### Key files (read as needed; they persist across sessions)

- `docs/knowledge-base/TODO.md` — the engineering queue: in-flight work, ranked fork transfers, queued-for-later items. Update it when items complete or new ones are found.
- `docs/knowledge-base/closed-paths.md` — the closed and isolated performance paths (probes, theory-fleet verdicts, reverts with reasons, the frame's cost structure, the GPU floor). Check before starting any performance work to avoid re-treading a closed path.
- `docs/knowledge-base/logs/` — per-session logs (what was done, decisions, pending items). The most recent 3 are the context for /resume.
- `victory-7900xtx/docs/f-probe.md` — the in-place-memory probe (section imports fail; only private VirtualAlloc works).
- `victory-7900xtx/docs/kernel-watch-probe.md` — the kernel dirty-bit probe (no usable written bit for ordinary title memory; the guards' fault model stays) and the run70/75 coalescing crash analysis.
- `victory-7900xtx/docs/page-ask-probe.md` — the PAGE_ASK assessment (already mine; VirtualQuery is cheaper than QueryWorkingSetEx under Wine).
- Scout/theory reports live in `/home/manse/.hermes/cache/scratch/` (el1xr-scout.md, omega-scout.md, foxhound-scout.md, kport-scout.md, rtx-scout.md, alpha-scout.md, lite-scout.md, theory-*.md, f1-design.md, verify-*.md) — the detailed mechanisms behind the TODO's ranked items.

### /save
1. If pausing, stop all live agents and confirm none are running; record any active game units so no writer can race the snapshot.
2. Create a session log at `docs/knowledge-base/logs/YYYY-MM-DD-description.md`
3. Record: what was done, decisions made, pending items, any changed architectural constraints; every active lane's HEAD, worktree, uncommitted files and next required gate; tracker store paths and runtime approvals still pending.
4. Run the relevant master gates and name every pre-existing failure. If a decision affects how a system works, note which `docs/` file needs updating.
5. **Propose the commit unless the owner explicitly says "without committing".** In that case leave the handoff log uncommitted and do not stage or commit any lane. Otherwise, once the owner agrees, commit and push in the same step.
6. **Push after EVERY commit** (owner, 2026-11-30): this applies to code, docs and WIP commits, not only `/save`. Push the current branch to `origin` immediately after creating each commit; use `git push -u origin HEAD` when it has no upstream, otherwise `git push`. Confirm the push succeeded and report any failure rather than leaving a silent unpushed backlog. Do not force-push or rewrite published history without explicit owner approval.

## Parallel development and verification

For all multi-agent work, follow [docs/knowledge-base/parallel-development.md](docs/knowledge-base/parallel-development.md) and its queue states.

- The orchestrator owns the shared TODO, Wine test execution, builds, game launches, runtime evidence and sequential merges.
- Each ticket has one worktree, branch, owning agent and unique session log. Agents do not edit the shared TODO index.
- Agents stop at the test boundary. The orchestrator measures intentional RED and controls before production, then runs focused GREEN, mutations and the full serial gate.
- Subagents never launch the game or run Windows-target tests, and never invoke cargo while a `gta6*` unit is active.
- Fresh-context verification is mandatory. One verifier is sufficient when it reports no findings or only cosmetic findings. If substantive findings arise, correct them and obtain another independent verifier. Integration requires at least one verdict with no findings or only cosmetic findings; a substantive FAIL returns to the owning lane and is never merged.
- Interacting guard, descriptor, lifecycle or emitted-code changes are reviewed as one combined change, not stacked into one binary as independent experiments.
- The orchestrator coordinates the lanes; it does not personally lead implementation. A high-risk ticket is still delegated to an owning agent and reviewed under the verification policy above, not moved into the orchestrator's hands.
- A lane that fails repeatedly, hits conflicting edits or makes no useful progress is re-briefed and re-dispatched to a replacement owning agent, with its worktree, branch and commits intact. The orchestrator does not absorb the lane into its own hands.
- The orchestrator writes code only for unusually sensitive work that needs the stronger model, or for a small one-file fix with an existing failing test (or one added assertion) and no new public behavior. The session log names the reason for either exception. Both keep the test-first handoff, verifier review and sequential merge: the exception changes who writes, not which gate runs.
- Runtime requests wait in the external queue with exact commit, candidate hash and complete conditions. A queue entry is not launch approval; each launch needs its own explicit owner green light.
- After every run, record it with `scripts/track_run.py` and relay its commit, FPS and correctness report.
- Merges are sequential and require the merged-master gate. Review PASS and runtime KEEP/REVERT are separate verdicts.

## Conventions

- Python tools run with `python -I` and use only the standard library unless a file says otherwise; the exceptions
  are the texture and model tools that import numpy or Pillow: `bc_feature.py`, `amd_swizzle.py`, `tile_probe.py`,
  `swizzle_search.py`, `tex_export.py`, `tex_mode_probe.py`, `calibrated_texture.py`, `world_grid_atlas.py`,
  `tex_headers.py` and `skinned_glb.py` (which fall back to the standard library when numpy is absent).
- A text file a tool writes names its line ending - `open(path, "w", encoding="utf-8", newline="\n")` - so the same
  input gives the same bytes on every platform; `tests/test_text_write_line_endings.py` catches a writer that forgets.
- Keep `make_game.py` working on Windows first: paths through `os.path`, no bash in the build.
- In the pull request, say that it was AI-assisted, what you tested and on which GPU and driver.
