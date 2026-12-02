# T010: the hit fill leaves a copy a submission's shaders may be writing

Follow-up to the descriptor-lifecycle review of `cd6c891d`
(`t010-review2-cd6c891d.md`), which failed the branch on B1: `fill_copy` writes
the whole `[address, address + len)` of a copy from title memory, and the cache
hit arm added in `4a5a2271` does that to a copy another view made — which may be
the copy a submission's shaders are writing.

## The measured RED

`descriptor::host::cbv_alignment_tests::a_kept_copy_with_writes_pending_keeps_them_when_the_make_hits_it`
at `4d344d2d`, one test, serial:

```
panicked at crates/victory-gpu/src/descriptor/host.rs:8164:9:
assertion `left == right` failed: the make put the title's older bytes
([195887104, …]) over what a shader wrote into the copy ([1611464704, …])
while its writes were pending; `Shadow::update` leaves such ranges alone for this reason
test result: FAILED. 0 passed; 1 failed; … (red-4d344d2d-pending-hit-pattern-fixed.log)
```

`0x0bad_0000` is the title's pattern, `0x600d_0000` the shader's: the make
overwrote the shader's dwords with title memory's. The S6 padding control (a hit
with no pending writes) is GREEN on the same tree
(`control-4d344d2d-hit-padding-pattern-fixed.log`, `1 passed`), so the hit path
still filled and zeroed its tail when it was allowed to.

## Why it matters, and why the lock did not cover it

`Shadow::writing`'s contract is that "until then no refresh copies title memory
over it", and `Shadow::update` enforces it by refreshing only the gaps around
the ranges a flight may be writing. `fill_copy` asked nothing: on a hit it wrote
all of `[address, address + len)` whatever the copy's `pending` held. That is

- a CPU write into the mapping of a resource a live submission is writing (the
  only writer `copy_back` assumes is the submitting thread);
- the shader's write gone from what `copy_back` compares, so nothing of it
  reaches title memory (a silent lost update), and where the title moved on, the
  fill's older bytes are what the compare then pushes into title memory.

Reachable because the CBV make asks the same `(address, len)` key a buffer view
off its copy's elements made (`view_home` → `exact`), so the two share the
`Arc`; a UAV declaration (`draw.rs` `readable` → `gpu_writes`) marks that same
copy's range pending; and pending ranges stay open across the next frame's
recording (the relay is on by default, and every submission's GPU execution is
inside the window).

The lock `fill_copy` takes (`merging.write`) was never the refresher's: `copy`
and `take_fine` take none, and `merging` is held only by `land_card`/`land_back`
(read) and `merge_under_writes`/`placed_copy` (write). The previous log said
otherwise; that sentence is corrected in
`2026-12-02-t010-review-red-coverage.md`.

## The fix (this commit)

`shadow.rs`, three places and one comment:

- **`Shadow::busy_in(from, to)`** — the exclusion `Shadow::update` already makes,
  asked as a predicate: `writes_pending_in` (the existing accessor, with its
  `no_pending` hint), or — where the write watch cannot say which pages the CPU
  wrote — the ranges the card keeps (`card_owned`, `VICTORY_WC_NO_BACK`). It does
  not invent a state model; it is `update`'s `busy` set as a yes/no.
- **The hit arm** (`exact_made`) fills only when `!busy_in(address, address+len)`
  and otherwise returns the kept copy untouched: the descriptor shows what the
  shaders wrote, and that flight's copy back publishes it.
- **`fill_copy`** states what its lock actually excludes, and why the remaining
  fill cannot meet a submission's bytes; the `debug_assert` on `filled ==
  shadow.width()` is an `assert_eq!` (the `unsafe` writes `filled` bytes).

Unchanged, deliberately: the first-time miss path (a fresh copy has nothing
pending), plain `exact()`, the refresh writers, the cache key, `Shadow::new`'s
`len`, the `next_multiple_of(256)` allocation, the bounds and the padding (the
tail lies in no declared range, is written only by a fill, and a fill zeroes it —
so skipping a fill leaves it zeros), the `Kept`/COM lifetime, `constant_bytes`,
and F2 (`read_into`'s `bool` is still not consulted here).

## Docs and counters

- `exact_filled`, `fill_copy` and the `cbv_alignment_tests` module doc no longer
  say a kept copy is always filled, or that the copy is "made once".
- `port_cbv`: `rescued(bytes)` was described and printed as "bytes copied"; it
  counts every rescued view whether the copy was made or handed back kept, and
  the number is the view's justified range, not the 256-rounded window. The
  frame line now says "KB of view bytes" and the doc says what it counts. (A
  copy handed back and filled is still counted once.)
- The false locking sentence in `2026-12-02-t010-review-red-coverage.md` is
  corrected in place.

## Limits

No test, Wine or game run from this lane; the RED and control above are the
orchestrator's measurements on the tests-only tree, taken as reported. The
focused GREEN at this commit, the full gate, the mutations and a fresh
descriptor review are the orchestrator's next step.

Build-checked from Linux, pinned 1.98.1 toolchain, xwin SDK, no `gta6*` unit
active:

```
cd victory-7900xtx
PATH=$HOME/.cargo/bin:$PATH CARGO_BUILD_JOBS=2 nice -n 19 cargo check \
  -p victory-gpu --target x86_64-pc-windows-msvc --offline            # exit 0, 3 warnings, all pre-existing
PATH=$HOME/.cargo/bin:$PATH CARGO_BUILD_JOBS=2 nice -n 19 cargo check \
  -p victory-gpu --tests --target x86_64-pc-windows-msvc --offline    # exit 0, 5 warnings, all pre-existing
```

## Still open (not this commit)

- The production refresh seams (`draw.rs` `readable`, the heap sweep) are still
  not driven by a test, and the neighbour's-bytes case for the hit fill is only
  covered by S6's short-buffer form.
- A fill can still meet a plain refresh on a range that is not busy: both read
  title memory, so what can remain is a mix of two title snapshots for a range
  the title rewrites inside that window — the console's own read-while-running,
  and not shader bytes. Recorded rather than closed; closing it means taking
  `merging` in `copy`/`take_fine`, which is a refresh change and out of scope
  here.

## Measured correction gates

At `37f64714`, the focused serial gate passed **9/9**: the former pending-write
RED and the short-buffer padding control both pass with the other seven CBV
cases (`green-37f64714-cbv-alignment.log`). The full prefixed serial gate
reported **550 passed, 3 failed, 42 ignored** (595 total). Its three failures
are exactly the established runner-exposure baseline —
`views_are_made_beside_the_heap_and_copied_in`,
`a_fresh_table_holds_the_half_views_past_its_range_starts`, and
`sites_are_not_written_into_the_source_tree` — with no new failure
(`full-37f64714-prefixed.log`). This is a baseline comparison, not a claim that
the prefixed full suite is green.

A detached mutation restored only the unconditional hit `fill_copy`, leaving
all tests untouched. It reproduced the same title-over-shader assertion at
`host.rs:8166`; the other **8** CBV tests stayed green
(`mutation-37f64714-without-busy-exclusion.log`). Exact commands and the
prefixed environment are in `green-37f64714-conditions.txt`. The disposable
worktree was removed; the branch itself was not mutated. No game was launched
and no runtime performance claim is made. A fresh descriptor-lifecycle review
is next.

## Reviews and current-master integration

Two fresh descriptor-lifecycle reviews **PASSED** at
`1378e9289a7559603051b518dd9dc2daa56de214`
(`/home/manse/.hermes/cache/scratch/t010-final-review1-37f64714.md` and
`t010-final-review2-1378e928.md`). The first reviewed the identical production
and test tree at `37f64714` and reported the docs-only HEAD advance; the second
independently pinned its verdict to `1378e928` and the true merge-base
`0981039d`. Neither found a blocking logic or security issue. Their residual
notes stay scoped: F2, per-make fill cost under `EXACT`, test-cache hardening,
and the defensive card-owned case are not presented as new runtime wins.

T010 merged cleanly with current master at
`462386c919f82bb7e7f2737ea9340c9e79de9731`. On that exact merge the real-D3D12
focused gates passed **9/9** CBV tests and **2/2** exact-fill tests
(`integ-462386c9-cbv.log`, `integ-462386c9-exact-fill.log`). The full prefixed
serial gate reported **555 passed, 3 failed, 42 ignored**
(`integ-462386c9-full-prefixed.log`), with exactly the established three
runner-exposure failures and no new named failure. The unprefixed full run
reported **547 passed, 11 failed, 42 ignored**; all eleven failures are the
new host-backed tests deliberately refusing to run without a D3D12 device
(`integ-462386c9-full-serial.log`). It is environment evidence, not a clean
unprefixed gate and not a production regression.

The original design log's first-make cost and copied-byte wording was corrected
to the release behavior: every non-busy make can fill, a busy hit skips, and
the counter reports justified view bytes rather than actual copy operations.
The final integrated review **PASSED** at exact HEAD `3a42f6f1` with no
blocking or security finding
(`/home/manse/.hermes/cache/scratch/t010-integrated-review-3a42f6f1.md`). It
verified T034/T035 merge survival, the composed lock/lifetime rules, and both
full-suite environments rather than inheriting the branch verdicts. Master was
fast-forwarded to that exact reviewed tree.

T010 is **runtime-awaiting**, not closed. Candidate
`run-dirs/leotux-t010/candidate-victory-3a42f6f1.exe` has SHA-256
`6545ed099525afa243610a97ab6e74fc7e00d02ca53d11af3bccb8a212c83030`; its build
log and complete conditions are under `run-dirs/leotux-t010/`. The queued run
follows T035 and T034 with off-lock protection and rate-1 verification. It
requires world engagement, clean exit, zero faults/disagreements/descriptor
losses, and rescued > 0. Zero rescued is inconclusive, not a pass. No game has
been launched and no timing claim is made.
