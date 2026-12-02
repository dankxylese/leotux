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

Revised three times. The first revision answered the independent review of
`79eccf4d`, which found the headline magnitude unreproducible: the first version
multiplied the blame line's declaration rate by the heap's piece count and
divided by the `card compare by declaration` total, which is not a per-frame
figure. The second answered a fresh review of that revision, which found three
claims it had left standing that the evidence does not support — "each
declaration is the whole copy", a 2,784-piece floor on a joined span, and a
per-frame reading of §4's drained census — plus a five-second cadence
attributed to the declaration rate. The orchestrator took over the third after
the fresh review of `df4da654`: it removes the false fifteen-frame accumulation
and "one to a few spans" reading, names the actual `CARD_KINDS[0] /
CARD_STATS[2]` ratio, and labels §4's absolute values as relative line figures,
not drains or rates. The review's nine non-blocking precision fixes are folded
in as well.

## Findings

- **The heap** is `0x88af0000 + 0xae00000` (run91) / `0x89ac0000 + 0xae00000`
  (run89/84/88) — 174.0 MiB, 2,784 pieces of 64 KiB, the same allocation T005 and
  T021 selected, and the title's descriptor/GPU heap (`vVIE`).
- **It is the only range of a megabyte or more** any blame line names in either
  run. Its attributed declarations — *a view in a table* — number **29.0/frame**
  in run91 and **17.6** in run89. Those
  are the ≥1 MiB declarations covering the waited-on address the blame line
  attributes to the heap, not a census of every declaration overlapping it. Each
  is a window at an offset the trace does not record: never more than the copy's
  2,784 pieces, and no trace holds any one declaration's length.
- **The magnitude is bracketed, not measured.** 29.0 × 2,784 = 80,736 pieces
  (5,291 MB) is a *pre-join upper bound* on the key's declared span. At the other
  end the only floor the evidence gives is the 1 MiB that admits a declaration to
  the counter (16 pieces); a joined span can cost anything up to the copy's full
  2,784, since `whole` is `to >= end` on the joined span and a span may start
  mid-copy. The frame's per-frame CARD_STATS count of compared pieces (drained
every meter tick, printed on the five-second lines) is 45,101 at its
  largest in any sampled line of run91 (48,578 in run89), and the product exceeds
  that — which is itself the proof that the bound cannot be read as a measurement.
- **No share of the frame is quotable.** CARD_KINDS (drained inside the
  five-second gate) and CARD_STATS[2] (drained every meter tick, printed on the
five-second lines) have the same
  increments but different drain cadences and a frame count reset per line. Their
  ratio, `CARD_KINDS[0] / CARD_STATS[2]` (whole-buffer-declared pieces against
  compared pieces), runs 1.00–19.16 (run91, median 4.58 over the twelve windows
  with CARD_KINDS[0] > 0) and 1.15–13.21 (run89, median 5.09 over the nineteen
  such windows). CARD_KINDS is wrong as a
  per-frame rate by construction, since its counter spans five seconds and its
  divisor is one line. The repeated pin at 41,918–41,922 in run91 and
  41,843–41,924 in run89 is not interpreted as an accumulation, heap share or
  capacity ceiling. T036 formalizes the drained, non-comparable basis.
- **What shaders write there is known only as a floor.** `traffic` counts bytes
  *fetched back* (differed), and a store that leaves the bytes unchanged is never
  fetched: the menu-inclusive median over all sampled lines is 1.56 MB a frame in
  run91 (3.42 MB in run89), against 3.58 MB over run91's twelve in-world windows
  and 4.45 over run89's nineteen. The ≈24 / ≈52 "pieces" are the menu-inclusive
  medians' bytes ÷ 64 KiB, not counts of measured pieces. Distinct fetched pieces
  per ~5 s window: 124.5 (median over run91's twelve windows with data, max 165)
  and 126 (over run89's nineteen, max 158).
- **Verdict: conditional GO for one class** — untyped `buffer_store_dword`,
  `_dwordx2`, `_dwordx3`, `_dwordx4` through a descriptor the code names. It is a
  GO on mechanism and access, **not on a measured win**: the per-key compare census
  and the store-class census come first. NO-GO in the same ticket for typed/format
  stores, byte/short and atomics, image stores, raw-address stores.
- **T008 is justified only as that conditional ticket**, with the per-key compare
  census ahead of the journal.

## Store-class coverage, briefly

Twelve classes are enumerated in the report. The load-bearing ones: untyped
MUBUF stores and atomics (declared per view via `stored_views`, the whole of the
view's own span — the residual this ticket prices); typed MUBUF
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
  printed line, so CARD_KINDS is wrong as a per-frame rate by construction. No
  rate is taken from it. §4 quotes its absolute left-out line figures only as
  relative sizes — each a five-second accumulation over one line's frames, neither
  the raw drain nor a valid rate. The quoted ratio is `CARD_KINDS[0] /
  CARD_STATS[2]`, whole-buffer-declared pieces against compared pieces.
- The per-frame `CARD_STATS[2]` figure (drained every meter tick, printed on the
  five-second lines) is the only per-frame compare-total candidate. Its repeated sampled pin at 41,918–41,922 in run91 and
  41,843–41,924 in run89 is reported without treating it as a capacity limit or
  the heap's share.
- The declaration rate is a `wide_write` count taken on **one ~1 s line**: `log_blame`
  runs in the per-second closure before the five-second gate and divides by that
  line's frames. 29.0 in run91 against 17.6 in run89, and run89 is the *heavier*
  workload (7,040 title copies a frame against 4,743), so it is a per-frame rate
  under its own denominator, not a session average.
- run91 crashed (T034's guard bug) after 2 m 03 s; all compare windows are before
  the crash and its verifier had zero disagreements.

## Not done, by instruction

No emitted-code change, no counter added, no tests run, no build, no runtime A/B.
Runtime net-GPU validation for a journal belongs to T018; the CPU-side cycle of
T005/T021/T006 is untouched, and a GPU journal does not replace it — a shader
write still reaches title memory through the fetch and the landing.

## Review and close

- Fresh independent review at `a8cb631` passed with no blocking findings and
  re-derived every load-bearing figure. Its five remaining wording nits are
  folded into this close commit: CARD_STATS' drain/print cadence, the blame-
  line scope, the non-negative removal-bound condition, the data-window
  predicate, and the "attributed" qualifier. T007 is ready to merge and close;
  T008 stays conditional on its two censuses.
