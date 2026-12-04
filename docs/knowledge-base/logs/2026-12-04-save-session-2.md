# Session 2026-12-04 (later) — the mask, the batched guard, and the wired ledger

Second save of the session; the first is `2026-12-04-save-session.md`. This one
covers what landed after it.

## Merged since the first save

- **`750ff518` — census mask.** The per-copy `dword-only A / B declared` pair in
  the diagnostics census: 2 bits a piece, lazy, 8,192-piece cap with named
  refusals (`Cap`, `Beyond`, `Alloc`), one-way states (undeclared → dword-only
  iff exactly `StoreClass::DWORD` through a non-`Unknown` stage → other). 27
  tests in the feature build, five lethal mutation controls. It is **§8 (b)**,
  the conservative distinct-piece share — not the gate's `D`, whose denominator
  is the per-frame joined-piece sum; `B` is compared to the copy's grid
  (`pieces_of` of the key), never to the `N pieces` field beside it. **Unwired on
  the host side**: nothing passes a declaration's `from`/`to` yet, so a live run
  prints `0 / 0` by construction.
- **`6477fe88` — GUARD_BATCH** (`VICTORY_GUARD_BATCH`, default off). Bounded
  page-granular batching: cap 64 calls a frame spent lazily against the frame
  counter, 1 MiB join gap, spans admitted only when every block is in one of the
  asking's surveyed view runs or already a copy's — holes, absent, held, another
  asking's claim, aliased and foreign memory refused; a refused span re-protects
  each of its ranges; over-covered blocks are foreign and given back. 16 tests,
  twelve lethal controls, one claim retired with a reason (the empty-plan fast
  path is not observable).
- **`fcf62742` — the ledger is wired.** Population line, `mark_sent` over the
  whole dirty list before the 128 MB cap, `LookMap` and both joins met in one
  walk, ledger lines with an `up-copy verdict:` line beside each, `clear_look`
  after the joins, `faultbook::v7`, `Terms.w1` and the zero-word refusal. Gates
  off prints `Inconclusive`; `VICTORY_UPCOPY_GATES=1` is what allows `Pass`/`Fail`.
  25 ordinary tests in the feature build; the zero-word control lethal; the
  verdict-line test pins all six join×verdict strings and one verdict per ledger.

## Decisions this half

- **The journal stays deferred** on translator coverage (0.232 vs 0.60), not on
  the join; the mask is the instrument that will say whether coverage can move.
- **GUARD_BATCH ships off.** The switch changes the protection *plan*, the one
  thing here that can lose a write; the arm's reading is protections down versus
  write-faults and covered-faults up, and it only pays if protects fall by more
  than ~18x the faults added.
- **A ledger verdict requires the gates flag.** An unwired or unasserted run can
  only print `Inconclusive`; nothing in the wiring can produce `Pass` by default.

## Gates at this save

- Python: frame_budget 25, tracker 24, i18n 9, CI-registration 14 — OK;
  compileall clean.
- Rust, non-feature serial at `fcf62742`: **635 passed / 2 failed / 43 ignored**
  (the two established descriptor failures).
- Rust, diagnostics-feature serial: **710 passed / 3 failed / 43 ignored** — the
  two descriptor failures and `host::stamps::tests::a_submissions_times_are_the_pcs`,
  which reproduces identically on a branch that never touches the ledger and
  passes in isolation: a pre-existing order-dependence in the feature build, not
  ours, not fixed here.
- Every worktree clean; every branch head equals its origin.

## Pending items

- **The census mask's host wiring** — pass a declaration's `from`/`to` (the
  copy-relative `CardSpan`) beside `declaration()`, skipping `None` spans; until
  then the pair is `0 / 0`.
- **GUARD_BATCH cleanup** (not blocking): prime `guard_batch()` in `install()` so
  the first fault skips the env read, gate the `views` Vec on the switch, fix
  `EveryViewRefused`'s doc, add a `held`-alone test case.
- **`host::stamps` in the feature build** — a pre-existing order-dependence; not
  ours, worth its own ticket.
- **T008d wording nits** from its verifier: `t_dropped` "in the window", no
  `t_n`, the lane log's old-output quote.

## Pending game-run tests (each needs the owner's explicit green light)

- **GUARD_BATCH measurement arm** — needs a diagnostics build of current master,
  conditions with two arms (switch unset / `=1`), and the trade stated: read the
  protections line, the per-frame write faults and `COVERED_FAULTS` together.
- **run107 (ledger attribution)** — needs a build of current master with
  `VICTORY_UPCOPY_GATES=1`, conditions for the population/ledger/verdict lines,
  and the same scene/population gates; it is the instrument that names the H3
  producer.
- **A census re-run** after the mask's host wiring — a new candidate and new
  conditions; today it would print `0 / 0`.
- **run103-t017-candidate / run104-t017-control** — `6d79d010`,
  `c4ea5415…a4a249`, `conditions-6d79d010.txt`. Held; lower value now that H2 is
  contradicted.
- **T038** — `421b2449`, `conditions-421b2449.txt`; behind T017.
- **T011** — control `c5694f53`, index `dde5b8d9`, `conditions-dde5b8d9.txt`;
  behind T038.
- **T010** — `3a42f6f1`, `conditions-3a42f6f1.txt`; behind T038/T011.

## Changed architectural constraints

None new. The runtime now carries, behind `upcheck::on()` and
`--features diagnostics`: the census mask, the bounded guard batch (switch off),
and the wired ledger with its verdict line. No emitted shader changed; the
non-diagnostics build's only delta is the wider `Step::GpuWrite` and the batch's
inert branch.

## claude/ files

None to update: no `claude/` file covers the GPU runtime's switches, and nothing
here changes a documented system's behaviour in a way it describes.
