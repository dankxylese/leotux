# run109-t008-census — the census gate's first measurement (STOP; coverage is the finding)

Date: 2026-12-04 (launched 02:13:57Z, stopped ~02:21Z). Owner green light given
for this exact arm. Diagnostics only: no T017 verdict, no FPS or KEEP/REVERT.

## The arm

- Candidate `83a98c9be037d5e7d049d86efbcae521174e42a0` (master),
  `run-dirs/leotux-t017/candidate-victory-83a98c9b.exe`, SHA-256
  `2e3569e622dbeecf11b7cb3260a63010b65ceb3021ed05f7441a7a6dd1c7b448`.
- Conditions `run-dirs/leotux-t017/conditions-census-83a98c9b.txt` (four
  independent verdicts; last PASS WITH NOTES, green-light recommended).
- Nine switches byte-identical to run106's; census default-on; `VICTORY_AB`,
  `NARROW`, `WRITE_SKIP`, `GPU_TIMING`, `LATE_WAIT` absent.
- Unit `gta6-leotux-run109-t008-census.service`, invocation
  `eb24131f90cc4558a442cacdc3093fc6`.

## What ran

- Warm-up loaded 23k cached shaders (~2.5 min), then a normal world run.
- 27-30 census prints (head + copies per tick), 77 card-clock lines, 19
  at-rest looks, 11 fault books, clean title shutdown, 0 unhandled faults.
- **One whole-span disagreement** (withheld answer) at 02:19:07:
  `watch: a refresh's whole-span answer said nothing was written since the copy
  took it, and its own walk disagreed: the clean answer is withheld` — the
  epoch verifier doing its job, fail-closed. The tracker records the run as
  `rejected-correctness` for it; per the arm's validity gate a disagreement
  makes the §5 reading INCONCLUSIVE, not a verdict.

## The gate (diagnostic only, run rejected for correctness)

```
journal gate: STOP (key 0x88af0000+0xae00000)
  D >= 0.60: 0.00019 FAILED
  U <= 0.25: 0.99982 FAILED
  P >= 10*F: 44563 holds;  P >= 1024: 44563 holds
  P / T: null FAILED (T = 0: the last-30 CARD_STATS median)
  M <= P/4: 33656158 > 11140.75 FAILED
  compute share: 1.0 holds (of the 0.02% covered)
  D p10 >= 0.50: 0.0 FAILED
  joined: 25 > 1 holds;  workload: 142 MiB holds;  pixel_only: holds
```

## The finding: class coverage is ~2 %

The gate's own key at one tick:

```
0x88af0000+0xae00000: 34554 pieces, 34 declarations, 34554 compared,
0 picked, 0% covered (cs 7/ps 0), marks<=74394373, stages cs,
pre-join 126 (34686 pieces: dword 131, typed 62, atomic 16, mixed 62, none 358),
fallback 34547 (view 34547, stage 0, class 0, no twin 0)
```

So the classification chain works where it has data — dword/typed/atomic/mixed
appear — but it has data for only ~629 of 34,686 pieces; the remaining 34,057
are `unknown view`, and the fail-closed join reports 0 % covered. `U` is
therefore 99.98 %, `D` 0.02 %.

## Verdict: plumbing — the join, not the cache

The follow-up diagnosis (`run-dirs/fleet/t008-coverage-diagnosis.md`) settles
it. No production path can mint a `NONE`-class view: a zero class only ever
means the declaration named nothing (`stored_views == None` at draw.rs:5006, or
the un-bucketed dynamic index at draw.rs:4015, with both switches off). The
cache round-trips unknowns faithfully and a failed decode is a miss, not a
`None` class set — that mechanism was the wrong half.

The multiplier is the **NONE-absorbing join**: `joined_ranges` assigns one class
per merged span, so `D ≈ p_dword^k` with the measured `k ≈ 3.7–6` and
`p_dword ≈ 0.21`. That reproduces the 2 % exactly, and the early 4.8 % is three
*small* copies with `k = 1` (220 of 243 covered pieces) — not the big key,
which never covers more than 11 pieces of 21,000-47,000.

So the STOP is not "the title's stores are unnameable"; it is "one unclassed
declaration poisons a merged span". The lever is the join's granularity, not the
translator's coverage.

## Two gate-term defects this run exposed (T008d follow-ups)

- **`P/T` fails by population, not arithmetic.** `T` is the median of *all* the
  run's CARD_STATS samples (17 here, 10 of them the menu), not of a world
  window; the world median is 44,698, against `P = 44,563`, so the term would
  hold at `P/T ≈ 1.0`. The fix is a world-scoped population (T008d), and it does
  not change the STOP, which `D`/`U` already carry.
- **Units, before anyone divides these numbers.** The census's 34,554 "pieces"
  are a per-tick multiset of piece-*declarations* over a 174 MB / 2,784-piece
  copy; traffic's "598 different pieces" is a distinct-piece set for its
  interval. The ratio between them means nothing; `P/T` is meaningful only
  because both sides are declaration sums.
- **Coverage is not the key's own.** The early 4.8 % is three small copies with
  one dword declaration each (`k = 1`); the gate's key never exceeds 11 covered
  pieces of 21,000-47,000. The decaying rate is the join meeting more
  unclassified declarations per span, not a uniform failure.
- **`M` is implausible.** 33-74 M marks a frame against a P/4 bar of ~11 k; at
  that scale the marks ceiling is not a usable bound. Check the site ×
  invocation arithmetic before anyone reads M as a verdict.

## Record

- Tracker `run109-t008-census`: rejected-correctness, world mean 0.50 FPS
  (instrument-held), 7 world samples, baseline incomparable.
- The transient unit's journal was collected on exit (empty export); Result =
  success, ExecMainStatus = 0, launcher log intact.
- Books preserved as `run109-census-fault-book.*.bin` (11).

## What this changes

Nothing about H3-family (that arm stands). It says the journal's obstacle is the
**join's granularity**, not the translator: one unclassed declaration per merged
span is enough to drop the span, and a span merges 3.7-6 declarations. Two
follow-ups follow from that, both deterministic (no run required):

1. A **design question for T008/T017** — can the journal key on declaration
   ranges rather than joined spans, or can the join carry a per-piece class, so
   `D` is not `p_dword^k`? The census already prints the pre-join classes, so the
   ceiling is computable from the run109 trace without a new arm.
2. A **T008d patch** for `T`'s population (world-scoped, or a nonzero-median
   rule), so `P/T` stops failing on the menu's zeros.
