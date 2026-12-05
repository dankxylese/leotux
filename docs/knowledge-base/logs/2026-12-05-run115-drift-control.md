# run115 — the drift control: run84's commit, rebuilt today

2026-12-05. Owner green light for this exact arm; run launched 01:00Z, closed by the owner
at run84's stopping point (2m0s wall, 12.8G peak, status 0).

## What it was for

run84 (72dce458, 2026-11-30) is the strategy's working baseline: world median 74.9 ms over
16 samples. The current build reads 98.7 (run114) and 97.4 (run110) at its own window. Before
this run the records could not say whether the ~24 ms was code or environment: the pair fails
the tracker's workload gate (copies 1.75x, checked MB 1.27x) and both traces put the gap in
the copy/compare path, not the guard cycle. The drift control is the old commit on today's
box with its own switches (EPOCH_VERIFY=0, RATE=0, nothing else) and its own stopping point.

## Candidate

72dce458 rebuilt in a fresh worktree (`worktrees/run115-run84-repro`), `--profile diag
--features diagnostics`, exit 0 in 2m15s; 16,845,312 B, SHA-256 `3d697c55…eb2326`. Launched
as `run-dirs/leotux-run115/victory.exe` — byte-identical, run84's exe name so the vkd3d
pipeline-cache key is the one run84 itself used. Build record:
`run-dirs/leotux-run115/build-conditions-72dce458.txt`. Conditions:
`run-dirs/leotux-run115/conditions-run115-run84-repro.txt` (parse `(0, None)`).

The launcher is byte-identical between 72dce458 and master (`git diff` empty), so its
defaults are run84's defaults. Coalescing was already default-on at run84's commit
(`watch.rs:4165`, `toggled!("VICTORY_PROTECT_COALESCE")`), so it cannot be the cause of a
gap between the two — the earlier shortlist that put it first was wrong.

## Result — valid-world-run, clean

Clean title shutdown, status 0, 0 unhandled faults, 0 disagreements, 0 descriptor-loss
warnings. 23 host samples, 15 world. Copies 41.1 MB/frame, 591 blocks read-only, 21 opened.
World mean 11.907 fps / median 12.4; frame mean 86.5 / **median 80.8** / p90 102.4 ms.
Recorded as `run115-run84-repro` in `run-dirs/performance.jsonl`.

## The comparison the tracker's own gate makes

Against run84: **`matched-workload`, reasons []** — draws 0.99, submissions 0.88, title copies
0.92, checked MB 1.02 — **median +5.9 ms, mean FPS −9.84 %**.

So the drift is ~6 ms (8 % of the frame), not ~24. The pre-registered (i) band was ±5 ms; the
measurement lands just outside it, in (iii): the remainder is not environment.

    run        n    med ms   copies ms / MB (ms/MB)   residual   prot ms
    run84     16     74.9    22.7 / 36.9 (0.62)         43.0      30.6
    run115    15     80.8    28.8 / 41.1 (0.70)         44.1      34.7
    run110    14     97.4    29.9 / 41.0 (0.73)         53.9      35.5
    run114    27     98.7    32.0 / 41.2 (0.78)         59.5      40.0

## Reading

1. **The ~24 ms gap is ours, ~17 ms of it.** run115 80.8 against run110 97.4 and run114 98.7
   at the same copies MB and the same stops. run110 is the clean timing arm (rate 0, no
   fault book); run114 carried the book and is not quotable for timing.
2. **Not the guard.** Protections 30.6 → 34.7 → 35.5: +4 ms with the heavier scene, then
   flat. The residual (prepare minus copies and textures) takes the growth: 43.0 → 44.1 →
   53.9. Copies moved ~1 ms at matched MB; copy-back 19.5 → 22.5.
3. **The frame-account edges localise it.** present → first list call: 2.1 (run84) → 2.1
   (run115) → **6.3** (run110) → 6.6 (run114). Last submission → present: 12.9 → 15.4 (old
   build today) → 19.6 / 20.4. So ~4.2 ms was added after the present and before the first
   list call, and ~4.2 ms between the last submission and the present; both are layer work
   that is neither translation nor submission.
4. **Consequence for the plan.** A ~17 ms per-frame regression is now the largest single
   lever — larger than the write journal (closed), the fill merge (closed) and the
   coalescing candidate (~5 ms). The strategy's baseline is sound: run84's commit still
   reads 80.8 on today's box.

## Next, not authorized

Bisect 72dce458..abf29d75 against the two frame-account edges, one run per build, each with
its own green light: T004 readiness `31a3999f`, T006 generation collection `8811dd32` (has
`VICTORY_GENERATION_WALK`, so one arm prices it without a build), T008c declaration plumbing
`1b1e2b13`, and the T035/T039–T042 wiring. Read the two edges and the residual, not the whole
frame, so a scene difference cannot pose as a commit.

## Limits

- One sample per build point; the +5.9 ms rests on the tracker's matched-workload gate and
  15-16 samples per arm, and the copy composition differs (41.1 against 36.9 MB at the same
  copy count), which is scene, not code.
- No fault book and no verification in either arm: per-frame correctness counters are
  structurally zero here and are not read as health.
