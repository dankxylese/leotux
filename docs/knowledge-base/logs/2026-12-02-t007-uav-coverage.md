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

Revised after the independent review of `79eccf4d`, which found the headline
magnitude unreproducible: the first version multiplied the blame line's
declaration rate by the heap's piece count and divided by the
`card compare by declaration` total, which is not a per-frame figure. §1.1 of the
report now says why, and nothing in it divides the two.

## Findings

- **The heap** is `0x88af0000 + 0xae00000` (run91) / `0x89ac0000 + 0xae00000`
  (run89/84/88) — 174.0 MiB, 2,784 pieces of 64 KiB, the same allocation T005 and
  T021 selected, and the title's descriptor/GPU heap (`vVIE`).
- **It is the only declaration of a megabyte or more** any blame line names in
  either run — *a view in a table*, **29.0 declarations/frame** in run91 and
  **17.6** in run89. Each declaration is the whole copy.
- **The magnitude is bracketed, not measured.** 29.0 × 2,784 = 80,736 pieces
  (5,291 MB) is a *pre-join upper bound* on the key's declared span; the floor is
  one span (2,784 pieces, 174 MB). The frame's every-line count of compared
  pieces never exceeds 45,101 (run91) / 48,578 (run89), and the product exceeds
  that — which is itself the proof that the bound cannot be read as a measurement.
- **No share of the frame is quotable.** CARD_KINDS (drained inside the
  five-second gate) and CARD_STATS[2] (drained every line) have the same
  increments but different drain cadences and a frame count reset per line; their
  ratio in one window runs 1.00–19.16 (run91, median 4.58 over twelve windows) and
  1.15–13.21 (run89, median 5.09 over nineteen). Neither is a per-frame total to
  divide by; the pin at 41,843–41,924 is within 0.4 % of 15 × 2,784 = 41,760, a
  cadence shape of the same kind and not a capacity ceiling.
- **What shaders actually write there**: 1.56 MB/frame (median) in ~24 pieces in
  run91; 3.42 MB/frame in ~52 pieces in run89; distinct fetched pieces per ~5 s
  window 81.5 (run91) and 121 (run89). A store that leaves the bytes unchanged is
  never fetched, so these are floors.
- **Verdict: conditional GO for one class** — untyped `buffer_store_dword`,
  `_dwordx2`, `_dwordx3`, `_dwordx4` through a descriptor the code names. It is a
  GO on mechanism and access, **not on a measured win**: the per-key compare census
  and the store-class census come first. NO-GO in the same ticket for typed/format
  stores, byte/short and atomics, image stores, raw-address stores.
- **T008 is justified only as that conditional ticket**, with the per-key compare
  census ahead of the journal.

## Store-class coverage, briefly

Twelve classes are enumerated in the report. The load-bearing ones: untyped
MUBUF stores and atomics (declared per view via `stored_views`, whole-buffer
within a view — the residual this ticket prices); typed MUBUF
`buffer_store_format_*` (lowered); MTBUF `tbuffer_store_format_*` (**refused** by
the lowering, so such a shader is dropped, not mis-written); image stores (a
separate texture path, invisible to the buffer declaration today either);
`ds_write_*` (lowered to the host's LDS, reaching no copy of ours, with GDS
refused); raw `global_store_*`/`s_store_*` through `crate::memory`, gated per page
by an `ALLOW_UNORDERED_ACCESS` copy + `watch::writes`; and `stored_views = None`
as the fail-closed floor.

Also recorded: `stored_views` counts MTBUF stores (`emit/mod.rs:1013`) although
the lowering refuses them (`lower.rs:12950`) — that branch is dead, and T008 must
not read it as MTBUF coverage.

## Measurement caveats found

- The `card compare by declaration` line is **not** pieces per frame: its counter
  accumulates for five seconds while the divisor is the frames since the last
  printed line. Only ratios inside one line are quoted from it.
- The every-line `CARD_STATS[2]` figure is the only per-frame total candidate, and
  it pins at 41,843–41,924 (within 0.4 % of 15 × 2,784) — the same cadence shape,
  not a capacity limit.
- The declaration rate is a five-second `wide_write` sample of a drifting
  quantity: 29.0 in run91 against 17.6 in run89, and run89 is the *heavier*
  workload (7,040 title copies a frame against 4,743), so it is a per-frame rate,
  not a session average.
- run91 crashed (T034's guard bug) after 2 m 03 s; all compare windows are before
  the crash and its verifier had zero disagreements.

## Not done, by instruction

No emitted-code change, no counter added, no tests run, no build, no runtime A/B.
Runtime net-GPU validation for a journal belongs to T018; the CPU-side cycle of
T005/T021/T006 is untouched, and a GPU journal does not replace it — a shader
write still reaches title memory through the fetch and the landing.

## Pending

- Orchestrator: T007 stays open in `TODO.md` until this revision is re-reviewed;
  T008 stays conditional on its two censuses.
