# Session 2026-12-04 (fourth save) — the crash found, fixed, and the first clean run

Session start 15:35 UTC; this save written 00:45 UTC on 2026-12-05. Earlier
halves: `2026-12-04-save-session.md`, `-2.md`, `-3.md`.

## Headline

The in-world crash that killed three runs was **ours, in the guard's bookkeeping**,
not a title bug: a page left read-only by our hand with no bit, entry or record —
the one state the handler declines. It is fixed in two rounds (`2e7cc13e`,
`7aeb15ad`), and **run114 is the first run in the series to reach the stopping
point clean** (`valid-world-run`, 0 unhandled faults, 0 disagreements, 0
descriptor losses, all eleven fault books armed).

## Merged since save-3

- **`1cec3abf` — the anchor claim** (`leotux-t017-anchor-claim`): the ledger's
  anchor is claimed at the first look at or after the population burst with a
  nonzero in-cell count, not at the jump look. Six tests, three mutations lethal.
  It repaired the judged-join gate that made run107 INCONCLUSIVE, and run107b
  confirmed it live: the judged `(anchor join)` read `since frame 1434`,
  `w1 = 497,718`, `Fail`, with the fail mass `99.97 % CARD-ONLY / never-sent` and
  `appeared` 19.3 M — the H3-shaped reading, on the judged join at last.
- **`2e7cc13e` — T043's guard fix** (`leotux-t043-guard-giveback`): the give-back
  must prove the page (`regions_writable`) before it clears the `desynced` record,
  at four sites; `VICTORY_GUARD_DELTA_DOOR` (default off) opens an owned
  read-only block and re-checks `writable(at)` after the open; `regions_at=` in
  the terminal record. 8 tests, both controls lethal.
- **`7aeb15ad` — T043's fifth site** (`leotux-t043-run111-sites`): run111's record
  proved the clear was `open_fault`'s **`all` branch** (`:7019`), which the first
  fix's conjunct (`:7054`) never reached. Now `on_write` records a block whose
  open answered but whose page is not writable; the all-view repair's caller and
  retry ask the page; the fallback proves the block; the off-lock rescue asks the
  page. 4 tests, three mutations lethal, two `&&` checks declared unpinned.
- **Docs:** T043 and T044 split (the guard family vs the title's null container
  read); `closed-paths.md` and `strategy.md` record the journal's closure.

## Closed by measurement this session

- **The GPU write journal (T008 / strategy C1).** The wired census reads
  `journal-covered 0.0-4.6 %` on in-world frames, fallback 95-100 % *unknown
  view*; 8,292 of 209,779 declared pieces dword-only (4.0 %). The plan's biggest
  GPU lever is off the table with evidence.
- **`VICTORY_CARD_TOUCHED` as a compare lever.** The compare plan is
  declaration-driven (`host.rs:5405-5448`); the switch only changes how
  `card_dirty` collects the copy list, both branches returning the same copies.
  The arm was authored and **blocked, not run** — a counter that cannot move
  decides nothing.

## Runs

- **run107b (`rejected-crash`)** — the anchor claim worked (judged join non-empty,
  the H3-shaped mass); the title then crashed 18 s past the last look at
  `+0x47dc1` (a null container read — T044).
- **run110 (`rejected-crash`)** — the in-band coalescing A/B: the merge joins
  (blocks 222→289, off-lock calls 152→125), protection time 41.0→36.0 ms and
  fps 12.15→12.75 on the one workload-valid boundary; **MIXED, not P1** (the
  call *share* did not fall 25 %). Then the write crash at `+0x4d9f1a8` — the
  first Δ record (`desynced=false`, `regions=false/true`).
- **run111 (`rejected-crash`, early)** — the four proven sites held; the crash at
  `+0x18849c` was a **fifth site** (`0x89c6`, whole-block read-only,
  `opened=1 writable=false`), and `regions_at=` named the region: the
  instrumentation worked.
- **run114 (`valid-world-run`, clean)** — the fifth-site fix holds: 11/11 books,
  one `guards declined` and it is `gate=not-write at=0x18` (a null read, T044).
  Frame times (27 samples): mean 105.5 / median 98.7 / p90 133.1 / sd 21.2.
  Against run110: 102.5 / 97.4 / **152.9 / sd 33.0** → **better pacing, no fps
  gain** (the owner's read, confirmed). Confound: run114 ran coalescing ON
  throughout and the fix; run110 alternated phases with the unfixed guard.

## Open (and the honest limits)

- **T043's edges**: two `&&` checks are declared unpinned (the repair's retry,
  gated by `moved`; the rescue's page check), and `came_back`'s
  `opened != 0 || writable(at)` (`:7567`) is still an open-as-proof resume — the
  done-when ("every resume path proves the page") stays open because of it.
- **The door stays off**; `run113-t043-door` is queued as the net.
- **The coalescing control** (`run112`, off-lock and coalescing both off) was
  never run; the ~5 ms is a candidate, not a keep.
- **T044** is the title's null container read — a probe-shaped row plus a test.
- **30 FPS position**: run84's baseline was median 74.9 ms; the current build is
  ~98.7 ms on a different workload span. The gap is a flag for a matched A/B, not
  a measured regression. The pacing gain and the coalescing's ~5 ms are the only
  moves towards the budget this session.
- **Process lessons** (each cost a cycle): three mutation rows were wrong because
  the row was never executed against the line it named — a row is a claim until
  the orchestrator runs it; a test section was appended to the wrong module (find
  the harness type's module first); the fault book's clock starts at the first
  Present (4.7-14.9 s behind the trace) and a book cut by the crash is never
  written; and a population gate compared the copies' MB with the compared bytes
  (a units error no run could pass), caught before launch.

## Pending game-run tests (each needs the owner's explicit green light)

- **run113-t043-door** — candidate `2e7cc13e`, door on, book at 40-72 s; the net.
- **run112-t043-control** — off-lock and coalescing both off; isolates the trigger.
- **run107b re-run** (a `run107c`) — the census-line build with the anchor rule on
  a clean binary, if the cells reading is wanted again.
- **census re-run** — the mask is wired; a fresh candidate prints a real
  `dword-only A / B`, and would re-confirm the journal's STOP.
- **GUARD_BATCH measurement arm** — two arms (unset / `=1`); wins only if protects
  fall by more than ~18x the faults added.
- **run103/run104** — `6d79d010`, SHA `c4ea5415…a4a249`, `conditions-6d79d010.txt`;
  held, lower value after H2 is contradicted.
- **T038** — `421b2449`, SHA `ac484772…`, `conditions-421b2449.txt`; behind T017.
- **T011** — control `c5694f53`, index `dde5b8d9`, `conditions-dde5b8d9.txt`.
- **T010** — `3a42f6f1`, SHA `6545ed09…`, `conditions-3a42f6f1.txt`.

## Lanes at this save

Every worktree clean, every branch head equal to its origin; master = origin at
`d08270d6` plus this save's commit; no `gta6*` unit active; no live agent. The
lane branches are merged and kept.

## claude/ files

None: no `claude/` file covers the GPU runtime's switches or the guard's
records.
