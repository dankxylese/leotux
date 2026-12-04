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

Two readings, not yet distinguished:

1. **Genuine**: most of the title's stores really are through views the
   translator cannot name (raw/typed/atomic aliases, computed descriptors), so
   the dword journal has almost nothing to bite on. That is a STOP for the
   journal plan.
2. **Plumbing**: the shader cache/pipeline-library path returns no
   `stored_views` for most shaders (T008a's decode fallback is `None`), so the
   class is unknown by construction rather than by the shader's content. That
   would be fixable, and the coverage number would move.

The pre-join line shows named classes exist, which favours (2) for at least part
of the gap, but does not settle it.

## Two gate-term defects this run exposed (T008d follow-ups)

- **`P/T` is structurally zero.** `T` is the last-30 median of CARD_STATS
  "pieces compared on the card"; the run has 17 samples, 10 of them the menu's
  zeros, so the median is 0 and the term fails regardless of the game. The seven
  world values are 4,938-47,495 pieces compared on the card. run106
  has the same shape (9/17 nonzero). The term needs a population scoped to the
  world phase (or a nonzero-median rule), not the whole run.
- **Coverage is not flat.** The 31 census prints' `journal-covered` run
  4.8 % -> 1.0 % -> ... -> 0.0 % (max 4.8 %), so the share falls as the scene
  fills — evidence that the join is meeting more unclassified declarations,
  not a uniform cache failure.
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

Nothing about H3-family (that arm stands). It says the census's *coverage* is
the next question, not the journal's economics: at U = 99.98 % the gate cannot
answer §5 either way. The next step is a diagnosis of why 98 % of a key's
pieces carry no class — cache decode vs genuine unnamed stores — before any
re-run or any journal decision.
