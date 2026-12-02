# T007: one hot heap's GPU UAV-store coverage

## What was done

Read-only census and decision note, no production, TODO, build or runtime change,
no game launched, no cargo. Two documents:

- `docs/knowledge-base/t007-uav-coverage.md` — the report.
- this log.

Evidence: `run-dirs/leotux-t017/run91-verify-{trace,audit,budget}.{log,json}`
(run91, 2 m 03 s, status 5 on the T034 guard crash, 20 census windows, 12 of them
in world) and `run-dirs/leotux-run89/` (run89, closed normally, 26 windows). Line
numbers of master `0981039d` in `victory-7900xtx/`.

## Findings

- **The heap** is `0x88af0000 + 0xae00000` (run91) / `0x89ac0000 + 0xae00000`
  (run89/84/88) — 174.0 MiB, 2,784 pieces of 64 KiB, the same allocation T005 and
  T021 selected, and the title's descriptor/GPU heap (`vVIE`).
- **It is the hot one for the card compare**: the only declaration of a megabyte
  or more any blame line names in either run — *a view in a table*, **29.0 ×/frame**
  in run91 and **17.6 ×/frame** in run89. 29 × 2,784 = **80,736 pieces = 5,291
  MB/frame**, i.e. **62.6 % of the frame's 129,052 whole-buffer compared pieces**
  in the run91 window that contains the sample (5,291 of 8,458 MB); 27.5 % in
  run89's window. Cross-run range 28–63 %.
- **What shaders actually write there**: 1.56 MB/frame median (max 5.00) in
  ~24 pieces; 81.5 distinct 64 KiB pieces over a ~5 s window (max 165). The
  fetched volume is a *floor* on the written set — a store that leaves the bytes
  as they were is never fetched, and nothing counts that.
- **Expected compare reduction**: the key's compare falls ≥99.5 % (at ten times
  the fetched floor), and the frame's whole-buffer compare falls 62.6 % in
  run91's window (8,458 → 3,167 MB) and 27.5 % in run89's. The residue is
  thousands of small (<2 MB) whole-buffer declarations, not this heap.
- **Verdict: GO for one class** — untyped `buffer_store_dword`/`_dwordx2`/
  `_dwordx4` through a descriptor the code names — **conditional on a class
  census as T008's first step**, because *which* instruction class produces this
  heap's writes is measured by nothing in either run. NO-GO in the same ticket for
  typed/format stores, byte/short and atomics, image stores, raw-address stores.
- **T008 is justified** on that verdict, and not as a journal built without the
  census.

## Store-class coverage, briefly

Twelve classes are enumerated in the report. The load-bearing ones: untyped
MUBUF stores and atomics (declared per view via `stored_views`, whole-buffer
within a view — the residual this ticket prices); typed MUBUF
`buffer_store_format_*` (lowered); MTBUF `tbuffer_store_format_*` (**refused** by
the lowering, so such a shader is dropped, not mis-written); image stores (a
separate texture path, invisible to the buffer declaration today either); raw
`global_store_*`/`s_store_*` through `crate::memory`, gated per page by an
`ALLOW_UNORDERED_ACCESS` copy + `watch::writes`; and `stored_views = None` as the
fail-closed floor.

Also recorded: `stored_views` counts MTBUF stores (`emit/mod.rs:1013`) although
the lowering refuses them (`lower.rs:12950`) — that branch is dead, and T008 must
not read it as MTBUF coverage.

## Measurement caveats found

- **Two counters printed in the same census block disagree.** CARD_KINDS
  ("card compare by declaration") reads 129,052 in run91's 06:30:33 window while
  CARD_STATS[2] ("pieces compared on the card") reads 33,587. CARD_STATS[2] also
  pins at 41,843–41,924 in ten windows across the two runs (the compare's results
  capacity) while CARD_KINDS moves from 24,128 to 346,735. The report uses
  CARD_KINDS only, the figure `scripts/frame_budget.py` parses. Which counter is
  wrong is not established here; it should not be rediscovered.
- The declaration rate is a five-second `wide_write` sample of a drifting
  quantity (29.0 in a run with 2.0× the copies of the 17.6 one), so only
  per-window shares are quoted.
- run91 crashed (T034's guard bug) after 2 m 03 s; all compare windows are before
  the crash and its verifier had zero disagreements.

## Not done, by instruction

No emitted-code change, no counter added, no tests run, no build, no runtime A/B.
Runtime net-GPU validation for a journal belongs to T018; the CPU-side cycle of
T005/T021/T006 is untouched, and a GPU journal does not replace it — a shader
write still reaches title memory through the fetch and the landing.

## Pending

- Orchestrator: T007 stays open in `TODO.md` until this report is reviewed; T008
  should be queued with the class census as its first deliverable if the verdict
  is accepted.
