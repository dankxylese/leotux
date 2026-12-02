# T011: carded range index for `send_copied` — design, red tests, production

Date: 2026-12-02
Base: `0981039d` (`docs: open T034 for run91 title guard crash`)
Branch: `leotux-t011-carded-range-index`
Worktree: `worktrees/t011-carded-range-index`

## Commits

| Commit | What |
| --- | --- |
| `612975d88e882c0540f202ba46cf616f43811a81` | design note and seven tests; no production |
| `7a1d34ccbedb29da8db48d49241a33c707318b77` | production: `Carded`/`CardedNear`, `sends`, `carded_near`, counters; one fixture correction |
| `0539663e6b74e657f0e21059b04e0d2e48392a9b` | initial RED and requested GREEN recorded |
| `85c2272cc4af7738a72b74ceba294f5a67eb2f8e` | initial GREEN, full gate and first mutations recorded |
| `6918ede01d8be669f737bd9fc01237dad12eab89` | review follow-up phase 1: scanned tests, prune-hook coverage, comments/design; no counter change |
| `81b21581e1bf94e921be0e4b7fcf3da7b209f17c` | phase-1 RED recorded |
| `f0c589c40fc5d23789f32632543f12349e27d4de` | production: return and expose deduped `scanned` candidates |
| `f541e9d11befbd9a48a5cf786b79068cc2042a2d` | tests-only: exact scanned edge counts and no sentinel |

All pushed to `origin/leotux-t011-carded-range-index`. No `TODO.md` edit.

## What this session did

First the design and the failing tests for the seam, then the minimal production
change against that design. No build, no Wine run, no game run, no A/B.

- `docs/knowledge-base/t011-carded-range-index.md`: the design note. It
  records the old seam, the six guarantees that loop already made, the bucket
  range index, the `CARDED` struct that keeps list and index under one lock,
  the `reaching`/`sends`/`carded_near` split, the visited/copied counters, the
  teardown/prune rules, and the production diff surface.
- `shadow::carded_near_tests`: seven tests, written against the interface, not
  against a model of it.
- Production in `shadow.rs` and one log line in `host.rs`; see below.

## The design in one paragraph

`CARDED` is `Mutex<Carded>` where `Carded { list, near }`. `near` stores each
carded copy's `[start, start + len)` in 1 MiB buckets (bucket -> entry indices,
entries appended in carding order). `CardedNear::reaching(from, to)` collects
only the occupied buckets the request touches, sorts and dedupes the entry
indices, keeps only exact range overlaps, upgrades the live `Weak`s, and
returns them in carding order. `sends` then applies the old clamp and
`outside(..., pending)` expression to that smaller set; `carded_near` is the
pair plus `CARD_NEAR_STATS[visited, copied]`, and `send_copied` loops over its
result. One lock, no second structure to keep consistent, no lock held while
bytes are copied. Dead entries are skipped on upgrade and pruned by
`card_dirty` after its existing `retain`, or amortized by the query path.

## The RED, as the orchestrator measured it

The design commit was compiled by the orchestrator and failed at exit 101 with
only `E0432` unresolved imports: `CardedNear`, `card_near_stats`,
`carded_near`, `carded_reset`, `sends`.

Log: `/home/manse/A.Projects/GTA6-Emulation/run-dirs/review-gates/t011/red-612975d8.log`.

That is the compiler RED the tests intended; none of the seven was run, because
the interface did not exist. The production commit supplies all five imports (and
the methods the tests call through them).

## The fixture defect found on the way

While checking the production change with a scratch rustc mock of the new
index, `disjoint_requests_visit_nothing_and_visited_is_counted_apart_from_copied`
failed. The cause was the test, not the index: `carded_near` takes `(dst, len)`,
but two calls passed an end-like value as the length.

- gap request: `carded_near(0x20_0000, 0x20_1000)` spans to `0x402000`, which
  reaches the copy at `0x30_0000`; corrected to `(0x20_0000, 0x1000)`.
- overlap request: `carded_near(0x10_8000, 0x31_1000)` spans to `0x419000`;
  corrected to `(0x10_8000, 0x20_9000)` for the intended `0x108000..0x311000`.
- later disjoint request: `(0x80_0000, 0x80_1000)` shortened to
  `(0x80_0000, 0x1000)`.

No assertion, scope or expected value changed; the other five tests are
untouched. The correction is in the production commit so a GREEN run does not
record a false failure. The mock then passed all seven (7/7).

## Verification

Not run, by the brief: no `cargo`, no Wine tests, no game. The crate is
Windows-only, and this checkout is on Linux. The only local execution was a
scratch rustc mock of `CardedNear`, `sends`, `carded_near` and the seven tests
(7/7), which is not a repository gate. Nothing here claims the crate's GREEN.

The requested GREEN is the orchestrator's on the Windows host:

```
cargo test -p victory-gpu carded_near_tests -- --test-threads=1
```

`--test-threads=1` is required for the same reason the sparse-walk fixtures
require it: `CARDED`, `TOUCHED` and the counters are process-global, and the
global tests take `alone()` and reset them. The full gate and the return-all
mutation (make `reaching` return every entry; only the no-missed-update /
narrowing test must fail) are also the orchestrator's.

## Gates from the TODO, and where they stand

| T011 "done when" | Where |
| --- | --- |
| overlapping test | `an_overlapping_request_reaches_every_copy_once` |
| disjoint test | `disjoint_copies_are_not_reached` |
| multi-shadow test | overlap test: `a`, `b`, `c` nest, each once |
| pending-write test | `pending_ranges_are_left_out`, plus the global counter case |
| teardown test | `teardown_drops_the_dead_and_keeps_the_live` |
| no missed update | `no_request_misses_a_copy_the_full_walk_reaches` |
| counters visited vs copied | `CARD_NEAR_STATS`, printed by the card log line |
| upchecked A/B | **not done** — runtime work, outside this brief |

## Invariants the production change keeps

- **Exact overlap.** Buckets are coarse; `reaching` keeps `start < to &&
  end > from` before upgrading. A same-bucket non-overlap is not sent.
- **Ordering.** Entries are append-only in carding order; hits are sorted by
  entry index; pruning compacts without reordering. The parity test compares
  ids and spans in that order.
- **Pending.** Selection is independent of `pending`; `sends` applies the old
  clamp and `outside` expression. A fully pending copy is visited and not
  copied, which is what the counters show.
- **Teardown.** Failed `Weak::upgrade` is skipped and counted; `prune_dead`
  rebuilds buckets only when something was removed, and `card_dirty` calls it
  only when its list actually lost an entry.
- **Locking.** `CARDED` is released before `sends` takes a copy's `pending`
  lock; no lock is held while `Shadow::copy` runs.
- **No duplicate.** A copy spanning several buckets appears once because the
  hit indices are deduped before upgrade.

## Files changed

- `victory-7900xtx/crates/victory-gpu/src/shadow.rs` — index, selection,
  counters, prune, `carded_reset`; tests and the fixture correction.
- `victory-7900xtx/crates/victory-gpu/src/host.rs` — the three near counters in
  the existing card log line.
- `docs/knowledge-base/t011-carded-range-index.md` — design note, now marked
  implemented.
- `docs/knowledge-base/logs/2026-12-02-t011-carded-range-index.md` — this file.

## Next

1. Build and hash the exact reviewed candidate and queue a matched upchecked
   A/B. No launch is approved by this log.
2. Require mechanism engagement and correctness first, then compare the
   submitting-thread cost with the matched control; run84's 4.5 ms is context,
   not a standalone matched baseline.
3. Only after that A/B make the merge/keep/revert decision and update `TODO.md`.

## Orchestrator gates and mutation

Focused GREEN at `7a1d34cc`: **7 passed, 0 failed**. Full serial Windows gate:
**549 passed, 0 failed, 42 ignored**. Logs are in
`run-dirs/review-gates/t011/`.

Two mutation outcomes were distinguished deliberately:

- Replacing only the bucket lookup with an all-entry scan kept the exact
  overlap filter and passed. That mutation removes the coarse CPU shortcut,
  but cannot restore the old behavior of upgrading disjoint copies, so a
  semantic/copied-count failure was not expected.
- Removing exact overlap filtering as well made `reaching` return disjoint
  copies and was caught by the tests (exit 101). The code was restored exactly,
  `git diff --exit-code` was clean, and the focused gate passed again.

Independent review and the runtime A/B remain; this is not a merge or a
performance claim yet.

## Review follow-up, phase 1 (`6918ede0`)

The first all-entry mutation kept the exact filter and passed, which is the
blind spot review found: `visited` counts exact overlaps, so it cannot tell the
bucket index from a full walk that exact-filters. Phase 1 adds tests and
design only; `CARD_NEAR_STATS` still has two elements.

New tests:

- `scanned_counts_candidates_before_the_exact_filter` — two copies in one
  1 MiB bucket, one exact overlap: visited/copied 1, planned scanned 2. RED
  today at `stats.get(2).copied() == Some(2)` (`None`). This is the focused
  RED for scanned.
- `no_request_misses_a_copy_the_full_walk_reaches` — now reads the planned
  third element with a `u64::MAX` sentinel when absent and requires
  `scanned < all.len()` for at least one of its 64 queries. This is the
  assertion the bucket-only/full-scan mutation must fail; with the counter
  absent the sentinel also makes it fail now.
- `a_query_with_more_than_sixteen_dead_hits_prunes_them` — 17 dead hits trip
  `wants_prune`, the index shrinks to the live entry, and the dead hits are
  neither visited nor copied. GREEN on the current tree.
- `card_dirty_prunes_the_index_with_its_list` — a dead list entry plus its
  stale index entry, one real `card_dirty` call: both gone. GREEN on the
  current tree.

Comment/design only: `dead` is bucket hits that found a dead entry, not a count
of distinct dead entries; `wants_prune` says a trip rebuilds every bucket
under `CARDED`, and the design records that rebuild cost and the `dead` hit
rate as A/B items.

Expected phase 1 RED on the Windows host (eight pass, two fail; the two prune
tests are the GREEN coverage):

```
cargo test -p victory-gpu carded_near_tests -- --test-threads=1
cargo test -p victory-gpu scanned_counts_candidates_before_the_exact_filter -- --test-threads=1
cargo test -p victory-gpu no_request_misses_a_copy_the_full_walk_reaches -- --test-threads=1
```

- `scanned_counts...`: `left: None`, `right: Some(2)` at
  `scanned counts both bucket candidates`.
- `no_request_misses...`: final
  `at least one request must scan fewer entries than the full carded list`.
- All others, including both prune tests, pass.

A local scratch rustc mock of the same production/tests reproduced exactly
this: 8 passed, 2 failed, the two failures above. That is not the repository
gate and is not claimed as GREEN.

Phase 2 is implemented at `f0c589c4`: `reaching` returns `(selected, scanned)`,
`CARD_NEAR_STATS` and its reader have three elements, the card log prints
scanned after visited/copied, and `carded_reset` drains all three. Ordering,
pending, lock scope and exact selection are unchanged. `f541e9d1` then removed
the RED-only sentinel and pinned dedup, dead-hit inclusion, empty/drain and
same-bucket non-overlap counts directly. No production bytes changed in that
last commit.

## Phase-2 gates and reviews

- Focused restored GREEN: **10 passed, 0 failed**. Full serial gate at
  `f541e9d1`: **552 passed, 0 failed, 42 ignored**.
- Bucket-only full scan with exact filtering retained: **7 passed, 3 failed** —
  cross-bucket dedup (4 vs 3), zero-scan disjointness (`[0,0,2]` vs `[0,0,0]`),
  and the full-walk narrowing assertion. Return-all without exact filtering:
  **5 passed, 5 failed**, including exact disjointness and candidate counts.
  Applied patches and logs are under `run-dirs/review-gates/t011/`.
- Independent production review passed at `f0c589c4`; fresh review of the
  strengthened tests passed at `f541e9d1`. Both found no blocking correctness
  or security issue and neither approves a performance claim.
- The design note now records the executed mutations rather than the earlier
  plan, and its stale sentinel/line-number wording is retired. Runtime A/B
  remains queued separately and requires its own explicit green light.
