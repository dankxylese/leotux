# Session 2026-12-04 (third save) — the three instruments merged, run107 queued

Third save of the day; `2026-12-04-save-session.md` and `-2.md` cover the earlier
halves. This one records the afternoon: three lanes opened, corrected under
verification and merged, the run107 candidate built, and the arm queued.

## Merged to master (pushed; master = origin throughout)

- **`909227bb` — GUARD_BATCH cleanup** (`leotux-guard-batch-cleanup`, from
  `f58f2b65`): `guard_batch()` primed in `install()` (the latch point moves to
  install; nothing in the tree sets the variable after it), the `views` Vec built
  only inside the switch's block, `Gate::EveryViewRefused`'s doc naming both
  refusal sites, and a held-alone span case with a positive control. Gates:
  `batch_` 17 passed / 1 ignored; prefixed serial 636/2/43; merged-master the same.
  Fresh verdict PASS WITH NOTES, cosmetics folded at `eafb8c22`. The mutation
  (drop `|| g.held.contains(block)`) kills the new test when run exactly, but the
  full `batch_` filter under it does not finish — the row belongs to the exact
  test.
- **`8081fd3c` — T008 census-mask wiring** (`leotux-t008-mask-wiring`, from
  `f58f2b65`): `card_before` passes each pre-join declaration's own `[start, end)`
  as offsets from the copy's start, under a pure `cardcensus::in_copy(from, to,
  span)` whose arithmetic is pinned numerically on 13 boundary rows. Focused 34
  passed; prefixed serial 636/2/43 (module compiled out); merged-master the same.
  Two verdicts: the first PASS WITH NOTES with one substantive finding (the
  guard's operators were unpinned — `<=`→`<` survived every test, and either drop
  is the whole-copy declaration), the second PASS WITH NOTES cosmetic-only on the
  corrected head. `0 / 0` on a live run now means "no declaration reached the
  mask for this copy", not "unwired".
- **`a38160ea` — the ledger's cells** (`leotux-t017-ledger-cells`, from
  `f58f2b65`): print-only per-ledger attribution — the 3x3 Cell×SentHow matrices
  for fails and appeared with closure (`closes yes` / `total MISMATCH` + named
  refusals), a bounded top-8 span line, and the epoch in the header
  (`({join} join; cell at this look, send since frame {f})`). 42 tests / 31
  ordinary / 11 ignored; prefixed merged-master serial **646/2/43**. Four
  verdicts; the substantive ones were: the send axis was the older look's (fixed
  at the source — the FAIL set buckets by the JOIN's `SentHow`, `kept_now` by the
  look's); `clear_anchor()` had no witness (mirror fixture added, its removal
  kills the new test); both `look.origin` call sites are run-only.

## Gates and environment

- Prefixed gate recipe re-established: `victory-proton/pfx` with
  `WINEDLLOVERRIDES='d3d12,d3d12core=n'`, `MESA_VK_DEVICE_SELECT=1002:747e`,
  `DRI_PRIME=1`, `VKD3D_CONFIG=ignore_shared_fence`, the mesa cache. Written into
  the repo at `docs/wine_cargo_tests.md` (indexed from `docs/README.md`,
  `d49ace7c`) because the only prior copy was outside Git; `victory-proton-umu`
  fails the CBV tests at `CreateRootSignature`, `leonida-wine` never makes a
  device. Unprefixed runs record T010's 11-failure no-device set and can clear no
  device test.
- **T004 is closed** (`17134130`): three verdicts, merged at `31a3999f`,
  merged-master 599/2/43; the bed-realism follow-up is the one item it leaves.

## run107 — queued, awaiting the owner's green light

- Candidate: master `5ca9e567`, `run-dirs/leotux-t017/candidate-victory-5ca9e567.exe`,
  **SHA-256 `950a96994feab767b5763bb7ac5340ebdc50dbcb0c53b75fe5ef355b7c318c6a`**,
  17,152,512 bytes, diagnostics build (`build-5ca9e567.log`,
  `build-conditions-5ca9e567.txt`). It supersedes `f58f2b65` / `cc48225f`, which
  prints no cells line.
- Conditions `run-dirs/leotux-t017/conditions-run107-ledger.txt` (816 lines),
  rationale `run-dirs/fleet/run107-conditions-rationale.md`; tracker parse measured
  `(1, None)`. The arm's deltas: vs run106 `FETCH_CHECK` 1→0 + `UPCOPY_GATES=1`
  (new); vs run108 `RELAY` 0→2 + `FETCH_CHECK` 1→0.
- Reviews: first FAIL (a zero-word refusal that would reject a healthy run; a
  non-total reading table; run108's series being the 16-detail sum), all corrected;
  second PASS WITH NOTES, cosmetics folded by the orchestrator.
- Also corrected in the queue and TODO: run108's divergence is the trace's own
  summary, `1,314,077 → 29,374,698` (22.4×), not the 16-span detail sum
  `27,115,879` (`8b7ae19b`).
- **Not launched.** The owner was asked for the explicit green light and did not
  answer in the window; the queue entry stands and a queue entry is not approval.

## Pending game-run tests (each needs the owner's explicit green light)

- **run107-t017-ledger** — candidate `5ca9e567`, SHA `950a9699…318c6a`,
  `conditions-run107-ledger.txt`. Next gate: the owner's green light, then the
  conditions' own validity/gates. No blocker.
- **GUARD_BATCH measurement arm** — needs a diagnostics build of current master,
  two arms (switch unset / `=1`), reading the protections line, per-frame write
  faults and `COVERED_FAULTS` together; the trade wins only if protects fall by
  more than ~18x the added faults. Green light needed.
- **Census re-run** — master now prints a real `dword-only A / B declared` (§8(b),
  never the gate's D); needs a fresh candidate and conditions; green light needed.
- **run103-t017-candidate / run104-t017-control** — `6d79d010`, SHA
  `c4ea5415…a4a249`, `conditions-6d79d010.txt`; held, lower value now that H2 is
  contradicted.
- **T038** — `421b2449`, SHA `ac484772…`, `conditions-421b2449.txt`; behind T017.
- **T011** — control `c5694f53`, index `dde5b8d9`, `conditions-dde5b8d9.txt`;
  behind T038.
- **T010** — `3a42f6f1`, SHA `6545ed09…`, `conditions-3a42f6f1.txt`; behind
  T038/T011.

## Open follow-ups (no runtime request)

- GUARD_BATCH: the arm above; the feature stays switch-off until two arms say
  otherwise.
- `host::stamps` order-dependence in the diagnostics feature build — a
  pre-existing failure, worth its own ticket.
- T004's bed realism plus the cross-test journal-note isolation fix (reverted at
  `cc8e9edd`).
- T039/T040/T034 stay open only for future runtime reporting; T034's correctness
  gate is cleared by run101.

## Lanes at this save

Every worktree clean, every branch head equal to its origin; no `gta6*` unit
active, no live agent. The three lane branches are merged and kept.

## claude/ files

None: no `claude/` file covers the GPU runtime's switches or the ledger.
