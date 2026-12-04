# Session 2026-12-03/04 — T008 merges, two runtime arms, the ledger, and the journal verdict

## What was done

**Merged into master.**
- `1b1e2b13` — T008c: card-census declaration/plan plumbing (drain at the meter,
  `planned` beside both plan pushes, `declaration`, `pending`, class+stage through
  `Step::GpuWrite`/`Declared`). Four verdicts, three substantive fail-open rounds:
  class-blind dedupe key, `StoreClass::NONE` as the OR identity, `picked::with`
  swallowing an unclassed range. Each fixed and pinned by a mutation-killed test.
- `5a55f662` — T008d: the census parser and the §5 journal gate
  (`card.census.*`, `trace.census` with four refusal reasons, `--journal-gate`,
  eleven terms including the three special STOPs; both fallback labels).
- `3ac76b32` — T017's per-cell ledger, logic and tests only (15 tests, 14 mutations).
- `a607ce8d` — T008d's T population: the nonzero CARD_STATS median, zeros counted
  and named, all-zero refuses with exit 2.

**Runtime arms.**
- **run108-t017-relay0** (`6d79d010`, RELAY=0): valid world run, 9 qualified looks,
  divergence 1.31M → 27.12M words with the relay off. **H2 contradicted for the
  mass; H3-family survives.** No T017/FPS claim.
- **run109-t008-census** (`83a98c9b`): valid world run, one withheld whole-span
  answer (so `rejected-correctness`), 31 census prints, 20 looks. The gate STOPs
  (D 0.0002, U 0.9998) — and the diagnosis shows why: the NONE-absorbing join,
  `D ≈ p_dword^k` (k 3.7-6, p 0.21); not the translator alone, not the cache.

**Analysis.**
- `run-dirs/fleet/journal-granularity.md`: declaration-level dword share 0.232
  (2.6x short of 0.60, and an upper bound); the conservative per-piece share is
  ≈0.000 because a classless declaration overlaps the same pieces. **The journal
  is deferred on translator coverage, not on the join.**
- `bogdy-architecture.md` / `bogdy-performance-comparison.md`: the comparable
  layer is ~1.4x faster at matched draws with verification off, not 10x; its two
  biggest wins are the verification shortcuts we refuse; GUARD_BATCH is the one
  transferable idea.

**In flight (unmerged, pushed).**
- `leotux-guard-batch` @ `81506f5f`: compiles, 7 of the `batch_` tests pass, three
  fail on block 0 — the lane is deciding whether the test is over-strict (the
  design allows over-coverage) or the gap arithmetic is off by one. Two
  uncommitted files in the worktree while it decides.
- `leotux-census-mask` @ `5d9a252e`: the per-copy `dword-only / declared` mask,
  GREEN (24 tests). Two properties are unpinned — the `Stage::Unknown` veto and
  the non-aligned grid — and must be tested before merge.

## Decisions

- H3-family is the standing hypothesis for the divergence; H2 is out for the mass.
- The journal is deferred until translator coverage can be measured against 0.60;
  the confirming measurement is the per-copy piece mask, then the translator's
  `stored_views == None` stages.
- T's population is the nonzero CARD_STATS samples: a zero means "the card is not
  comparing yet", an absent observation, not a measurement of zero.
- The ledger merges as a logic-only instrument; its wiring round must fill
  `in_cell`/`in_cell_late` where the `LookMap` is filled, refuse a zero-word
  ledger, build `Terms` only through `of`, label the anchor join, and read the
  epoch before `clear_look`.

## Gates at this save

- Python: frame_budget 25, tracker 24, i18n 9, CI-registration 14 — OK;
  compileall clean.
- Rust: merged-master serial **614 passed / 2 failed / 43 ignored** at `3ac76b32`
  (the two established descriptor-exposure failures), no new name.
- Every worktree clean except `guard-batch` (2 files, the lane is editing); every
  branch head equals its origin.

## Pending items

- GUARD_BATCH: resolve the three block-0 failures, re-gate, run the seven
  mutations, verify, merge.
- Census mask: add the veto and non-aligned-grid tests, then the verifier, then
  merge; then the host lane passing `from`/`to` beside `declaration()` (without
  it a live run prints `0 / 0`).
- Ledger wiring (#4) — held until GUARD_BATCH clears `host.rs`/`watch.rs`.
- The T008d wording nits the verifier left (t_dropped "in the window", no `t_n`,
  the lane log's old-output quote).

## Pending game-run tests (each needs the owner's explicit green light)

- **run107 instrument arm** — not built and not queued: the ledger is merged but
  unwired; needs the wiring round, then conditions on a built candidate.
- **run103-t017-candidate / run104-t017-control** — candidate `6d79d010`, SHA
  `c4ea5415…a4a249`, conditions `conditions-6d79d010.txt`. Held; their value is
  lower now that H2 is contradicted, and they still need a reviewed correction.
- **T038** — `421b2449`, conditions `conditions-421b2449.txt`; behind T017.
- **T011** — control `c5694f53`, index `dde5b8d9`, `conditions-dde5b8d9.txt`;
  behind T038.
- **T010** — `3a42f6f1`, `conditions-3a42f6f1.txt`; behind T038/T011.
- **A census re-run** after the mask + host wiring: a new candidate, new
  conditions, its own green light.
- **A GUARD_BATCH measurement arm** after its merge: one switch, read protections
  and covered faults together (a fault costs ~18 protects under Wine).

## Changed architectural constraints

None in production beyond the merged tickets. The census now prints in any
diagnostics build from `83a98c9b` on; the §5 gate is a report tool, not a runtime
behaviour.

## claude/ files

None needs updating for this work: no `claude/` file describes the GPU runtime's
switches (`grep -rln "VICTORY_RELAY|guard" claude/` is empty), and no emitted
shader or production semantic changed. When GUARD_BATCH lands, the guard
description belongs in the runtime notes, not in `claude/`.
