# T011: carded range index for `send_copied` — design and red tests

Date: 2026-12-02
Base: `0981039d` (`docs: open T034 for run91 title guard crash`)
Branch: `leotux-t011-carded-range-index`
Worktree: `worktrees/t011-carded-range-index`

## What this session did

Design only, plus the failing tests for the seam. No production code, no
`TODO.md` edit, no build, no Wine run, no game run.

- Wrote `docs/knowledge-base/t011-carded-range-index.md`: the design note.
  It records the current seam (`shadow::send_copied`, `shadow.rs:1027-1040`),
  the six guarantees that loop already makes, the bucket range index, the
  `CARDED` struct that keeps the list and index under one lock, the
  `reaching`/`sends`/`carded_near` split, the visited/copied counters, the
  teardown/prune rules, and the production diff surface. Line numbers there
  are of `0981039d`.
- Added `shadow::carded_near_tests` in
  `victory-7900xtx/crates/victory-gpu/src/shadow.rs`. Seven tests, written
  against the intended interface, not against a model of it.

## The design in one paragraph

`CARDED` becomes `Mutex<Carded>` where `Carded { list, near }`. `near` stores
each carded copy's `[start, start + len)` in 1 MiB buckets (bucket → entry
indices, entries appended in carding order). `CardedNear::reaching(from, to)`
collects only the buckets the request touches, sorts and dedupes the entry
indices, upgrades the live `Weak`s, and returns them in carding order.
`sends` then applies the old clamp and `outside(..., pending)` expression to
that smaller set; `carded_near` is the pair plus `CARD_NEAR_STATS[visited,
copied]`, and `send_copied` becomes a loop over its result. One lock, no
second structure to keep consistent, no lock held while bytes are copied.
Dead entries are skipped on upgrade and pruned by `card_dirty` after its
existing `retain`, or amortized by the query path.

## Tests and the RED

Seven tests in `carded_near_tests`:

| Test | Gate |
| --- | --- |
| `disjoint_copies_are_not_reached` | disjoint ranges, touching edges, empty request |
| `an_overlapping_request_reaches_every_copy_once` | overlap, nesting, one copy across blocks, no duplicate |
| `the_order_is_the_order_they_were_carded` | carding order against descending starts |
| `pending_ranges_are_left_out` | pending subtracted; fully pending sends nothing |
| `teardown_drops_the_dead_and_keeps_the_live` | dead `Arc`, prune, live order after prune |
| `disjoint_requests_visit_nothing_and_visited_is_counted_apart_from_copied` | counters: zero on disjoint, visited vs copied, drain |
| `no_request_misses_a_copy_the_full_walk_reaches` | oracle against `carded_copies` over 64 deterministic queries, order + spans + counters, and at least one query narrower than the full list |

The RED is the compiler's, as with T021's counter tests (`9f2a58a2`): the
interface does not exist on this tree. Missing names the tests import or
call: `CardedNear`, `CardedNear::{insert, insert_expired, reaching,
prune_dead, len}`, `sends`, `carded_near`, `card_near_stats`, `carded_reset`.
The tests are not `#[ignore]`d; they are meant to turn green with the
production change and nothing else.

The teardown test inserts `Weak::new()` through `insert_expired` rather than
dropping a real `Arc`: `Shadow::unbacked` leaks its `Arc` on purpose so the
fake COM pointers it holds are never released. The index sees the same failed
`upgrade` either way, and the production change carries the same
`#[cfg(test)]` hook.

The last test uses the current full walk as its oracle: `carded_copies()` plus
the same clamp and `outside` expression as `send_copied` today. It requires
identical copy ids, spans, order and accumulated counters on every query, so a
range index that misses a copy, duplicates one, reorders them, or neglects
`pending` fails it. It also requires `visited < all.len()` for at least one
query, so an index that simply returns every entry cannot pass.

The seed and query sequence were checked offline: of 64 queries, 40 reach no
copy and 24 reach a strict subset, so the `narrowed` assertion is satisfied
deterministically and the disjoint counter test is not vacuous.

## Verification

Not run, by the brief: no `cargo`, no Wine tests, no game. The crate is
Windows-only, and this checkout is on Linux. Nothing here claims a test
result. The first run of these tests will be the production ticket's gate on
the Windows host:

```
cargo test -p victory-gpu carded_near_tests -- --test-threads=1
```

`--test-threads=1` is required for the same reason the sparse-walk fixtures
require it: `CARDED`, `TOUCHED` and the counters are process-global, and the
global tests take `alone()` and reset them.

## Gates from the TODO, and where they stand

| T011 "done when" | This session |
| --- | --- |
| overlapping test | `an_overlapping_request_reaches_every_copy_once` |
| disjoint test | `disjoint_copies_are_not_reached` |
| multi-shadow test | same overlap test: `a`, `b`, `c` nest, each once |
| pending-write test | `pending_ranges_are_left_out`, plus the global counter case |
| teardown test | `teardown_drops_the_dead_and_keeps_the_live` |
| no missed update | `no_request_misses_a_copy_the_full_walk_reaches` |
| counters visited vs copied | `CARD_NEAR_STATS`, pinned by the two counter tests |
| upchecked A/B | **not done** — production and runtime work, outside this brief |

## Next

1. Implement the diff in §6 of the design note; run the seven tests on the
   Windows host.
2. Deliberately break `reaching` (return every entry) once and confirm only
   the no-missed-update/narrowing test fails; restore.
3. Upchecked A/B on the 7900 XTX with the usual relay settings; compare
   `visited` with the carded count and `copied` with the old path's sends,
   then the last-30 submit-lane median with run84's 4.5 ms.
4. Only then update `TODO.md` — this session leaves it untouched, as briefed.

## Files

- `docs/knowledge-base/t011-carded-range-index.md` (new)
- `victory-7900xtx/crates/victory-gpu/src/shadow.rs` (tests only, after
  `outside`)
- `docs/knowledge-base/logs/2026-12-02-t011-carded-range-index.md` (this file)
