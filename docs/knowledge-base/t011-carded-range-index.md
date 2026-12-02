# T011 — retaining a range index with the carded copies

Status: implemented at `f541e9d1`, 2026-12-02. Production is `7a1d34cc` and
its `scanned` follow-up `f0c589c4`; `f541e9d1` is tests-only over unchanged
production. No `TODO.md` edit and no runtime measurement yet. Historical line
numbers are of `0981039d` in `victory-7900xtx/`; later sections cite symbols so
they do not drift with the inserted index.

The task: keep each carded copy's `[start, start + len)` with the copy, so
`send_copied` reaches only the copies whose ranges overlap the bytes the CPU
just wrote, instead of upgrading every entry of `CARDED` and rejecting the
non-overlaps one by one.

## 1. The seam today

`shadow::send_copied` (`shadow.rs:1027-1040`) is called for every title copy
whose bytes also exist in a card-side copy (`host.rs:8602`):

```rust
pub(crate) fn send_copied(dst: usize, len: usize) {
    for shadow in carded_copies() {              // every live CARDED entry
        let (start, end) = (shadow.start as usize, (shadow.start + shadow.len) as usize);
        let (from, to) = (dst.max(start), (dst + len).min(end));
        if from >= to { continue; }              // the non-overlaps, rejected one by one
        let busy = shadow.pending ...;           // ranges a submission may still write
        for (a, b) in outside(from, to, busy) {
            shadow.copy(a, b);
        }
    }
}
```

`carded_copies` (`shadow.rs:1077-1079`) locks `CARDED` (`shadow.rs:517`),
upgrades every `Weak<Shadow>`, and returns a `Vec<Arc<Shadow>>`. The scout
counted about 3,450 entries in the title's first scene; run84's related
last-30 submit-lane median was 4.5 ms. `CARD_TOUCHED` (`shadow.rs:519-537`)
was neutral and does not bear on this walk: it changed `card_dirty`, not
`send_copied`.

What the current loop guarantees, and what the index must preserve:

1. **Overlap is strict.** A copy is sent to iff `start < dst + len` and
   `end > dst`; touching at either edge is not overlap.
2. **Every overlapping copy is sent to**, including several copies of the
   same title bytes (`multi-shadow`). One copy is never sent to twice for one
   request, though its span may cross any internal boundary the index uses.
3. **The request is clamped to each copy** before copying, and `pending`
   ranges are subtracted from the clamped span (`outside`, `shadow.rs:1355`).
   A copy whose whole clamped span is pending is visited but copies nothing.
4. **Order is the order the copies were carded.** `CARDED` is appended by
   `carded` (`shadow.rs:541-551`); `carded_copies` returns that order. Copies
   reach disjoint title memory, so order is not known to matter, but the gate
   asks that it not change.
5. **A dead copy is skipped.** `Weak::upgrade` fails after the `Arc` is gone;
   `card_dirty`'s `retain` (`shadow.rs:923-946`) eventually drops such
   entries from `CARDED`.
6. **No lock is held while bytes are copied.** `carded_copies` releases
   `CARDED` before `send_copied` takes `shadow.pending` and calls
   `Shadow::copy`.

## 2. Design

### 2.1 One lock, one list, one index

`CARDED` becomes a struct rather than a bare `Vec`:

```rust
struct Carded {
    list: Vec<Weak<Shadow>>,   // the old CARDED, in carding order
    near: CardedNear,          // the same entries, by title range
}
static CARDED: Mutex<Carded> = Mutex::new(Carded::EMPTY);
```

Every insertion goes through `carded` (`shadow.rs:541`), which already owns
the one place a copy joins the list. It appends to `list` and inserts the
same `Weak` into `near` under **the same lock acquisition**. There is no
window in which a live carded copy is in one and not the other, and no second
mutex whose order against `CARDED` has to be reasoned about.

`carded_copies`, `card_stats`' live count (`shadow.rs:589`), and
`card_dirty`'s `retain` keep reading `list`; `card_dirty`'s retain also calls
`near.prune_dead()` once it has dropped dead list entries. No consumer of
`CARDED` changes meaning.

### 2.2 The index

`CardedNear` is a bucket index, not an interval tree:

```rust
const NEAR: usize = 1 << 20;   // one reach: 1 MiB

struct Entry {
    start: usize,
    end: usize,               // start + len, from Shadow::span()'s (start, len)
    shadow: Weak<Shadow>,
}

struct CardedNear {
    entries: Vec<Entry>,             // index is carding order
    by_reach: BTreeMap<usize, Vec<u32>>,  // NEAR-sized address block -> entry indices
    dead: AtomicUsize,               // entries found dead since the last prune
}
```

`CardedNear::insert(&Arc<Shadow>)` takes `start` and `len` from `Shadow::span()`
and computes `end = start + len`.
A zero-length copy inserts nothing. Otherwise it appends one `Entry` and pushes
its index into every block from `start / NEAR` through `(end - 1) / NEAR`.

`CardedNear::reaching(from, to)` returns the selected copies and the number
of bucket candidates it saw:

1. `from >= to` → empty, scanned 0.
2. Collect the entry indices of the occupied blocks in
   `from / NEAR ..= (to - 1) / NEAR` (the map is ordered, so empty blocks
   are skipped).
3. Sort and dedupe the indices. A copy spanning several blocks is therefore
   offered once; the sort also puts the hits back into carding order, because
   `entries` is append-only between prunes. **The size of this set is
   `scanned`**, taken before the exact filter and before `Weak::upgrade`, so
   it includes entries whose copy is already dead.
4. Keep only the entries whose ranges really overlap the request
   (`entry.start < to && entry.end > from`). A block is coarse: two copies in
   the same block need not touch the request, so this exact test is what makes
   the index a prefilter and not just a bucket lookup.
5. Upgrade each remaining entry, dropping failures (and counting them in
   `dead`). The live ones are `visited`.

The candidate set is bounded by the copies whose ranges touch the requested
blocks, not by `CARDED.len()`. A small title copy touches one block no matter
how many carded copies exist. A large copy touches `len / 1 MiB` blocks and
sees the copies there; it is already doing work proportional to its length.

The block size is the one tuning constant. 1 MiB keeps a 174 MiB heap copy at
175 entries instead of 44,544 at 4 KiB, while a typical few-KiB title copy
still probes one block. The runtime A/B is what decides whether it stays 1
MiB; the tests do not encode the constant.

### 2.3 Selection and sending are separate

Two functions, so that the index never needs the `pending` lock and the
sending step never needs `CARDED`:

```rust
/// The selected copies' sends: each copy's clamped span without its pending ranges.
fn sends(selected: Vec<Arc<Shadow>>, from: usize, to: usize)
    -> Vec<(Arc<Shadow>, Vec<(usize, usize)>)>;

pub(crate) fn carded_near(dst: usize, len: usize)
    -> Vec<(Arc<Shadow>, Vec<(usize, usize)>)> {
    let (selected, scanned) = {
        let mut carded = CARDED.lock()...;
        let (selected, scanned) = carded.near.reaching(dst, dst + len);
        if carded.near.wants_prune() { carded.near.prune_dead(); }
        (selected, scanned)                       // CARDED released here
    };
    let visited = selected.len() as u64;
    let sent = sends(selected, dst, dst + len);
    CARD_NEAR_STATS[0].fetch_add(visited, Ordering::Relaxed);
    CARD_NEAR_STATS[1].fetch_add(sent.len() as u64, Ordering::Relaxed);
    CARD_NEAR_STATS[2].fetch_add(scanned as u64, Ordering::Relaxed);
    sent
}
```

`send_copied` becomes:

```rust
pub(crate) fn send_copied(dst: usize, len: usize) {
    for (shadow, ranges) in carded_near(dst, len) {
        for (a, b) in ranges { shadow.copy(a, b); }
    }
}
```

`sends` reproduces the old body exactly:

```rust
selected.into_iter().filter_map(|shadow| {
    let (start, end) = (shadow.start as usize, (shadow.start + shadow.len) as usize);
    let (lo, hi) = (from.max(start), to.min(end));
    if lo >= hi { return None; }
    let busy = shadow.pending ... filter(|&(a, b)| a < hi && b > lo);
    let ranges = outside(lo, hi, busy);
    (!ranges.is_empty()).then_some((shadow, ranges))
}).collect()
```

A fully pending copy is deliberately **not** in the result: it was visited
(`visited` counts it) and it copied nothing (`copied` does not). That is the
one place the counters differ, and it is what makes them readable.

### 2.4 Counters

```rust
/// Since the last frame line: carded copies the exact filter reached, those
/// among them with bytes to copy (pending taken out), and the bucket
/// candidates before the exact filter.
pub(crate) static CARD_NEAR_STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn card_near_stats() -> [u64; 3] { /* swap all three to 0 */ }
```

`scanned` is the number of deduped bucket candidates, taken before the exact
overlap test and before `Weak::upgrade`; it includes entries whose copy is
dead. `visited` is the live exact overlaps; `copied` is the subset of
`visited` with at least one non-pending span. For an empty request, or one that
touches no occupied bucket, all three are zero. A disjoint request inside an
occupied bucket can instead report `scanned > 0` with `visited = copied = 0`,
which is exactly why the counters distinguish bucket candidates from exact
overlap.

**`visited` cannot see a bucket-only full scan.** A fallback that iterates all
`CARDED` entries and exact-filters them (or a mutation that does so) reports
the same `visited` and `copied` as the index for every request; only `scanned`
distinguishes it, because a full walk scans `CARDED.len()` every time. The
no-missed-update test therefore requires `scanned < all.len()` for at least one
query, not just `visited < all.len()`. (`scanned` may also exceed `visited` on
a normal query: entries in the touched buckets that the exact filter removes,
and dead entries.)

They join the existing card-stats log through `card_near_stats`,
visited/copied/scanned in that order.

Counters are always compiled: three relaxed additions per `send_copied` call,
on the thread that already takes the lock. They are not a diagnostics-only
field, because the A/B needs them in the same build as the control.

### 2.5 Teardown

Entries hold `Weak`. A query skips a failed upgrade and increments `dead`.
That counter is **bucket hits that found a dead entry, not distinct dead
entries**: one stale entry in several overlapping queries adds several. The
threshold is therefore a cheap engagement heuristic, not an exact count of
what pruning would remove. `prune_dead` retains live entries and rebuilds
`by_reach` (indices are positions, so compaction requires the rebuild),
returning how many entries it removed. It is called:

- by `card_dirty` right after its existing `list.retain`, but only when that
  retain actually dropped an entry, so a frequent `card_dirty` does not pay an
  O(entries) rebuild every call;
- by `carded_near` when dead **hits** exceed both 16 and one eighth of
  `entries`, so a run that only calls `send_copied` does not accumulate dead
  blocks. This query-side trigger is deliberately coarse: it can trip on one
  stale entry hit repeatedly, and a trip rebuilds every bucket under `CARDED`.
  The A/B must keep `scanned` and the submitting-thread cost beside it, since
  a bad title workload could otherwise turn a cheap prefilter into periodic
  full rebuilds. No such workload is claimed here; this is a measurement item,
  not a measured saving.

A failed upgrade during a query is safe in either order: the `Arc` is either
still alive at the instant of the upgrade, or it was already gone and the
copy cannot be written anyway. The index never keeps a copy alive.

### 2.6 Test-only hooks

The tests that drive the real seam need the process-global list and counters
clean. A `#[cfg(test)] carded_reset()` clears `list`, `near`, `TOUCHED`, and
drains `CARD_NEAR_STATS`; it is not compiled into any runtime build. Tests
that touch it hold a static mutex and run one at a time, as the sparse-walk
fixtures (`sparse_walk_tests`) already require.

A `#[cfg(test)] CardedNear::insert_expired(start, end)` inserts a
`Weak::new()`: an entry with no strong side. `Shadow::unbacked` deliberately
leaks its `Arc` so the fake COM pointers it holds are never released, so a
test cannot make a real copy's `Weak` expire; the index path it exercises is
the same failed `upgrade`. The teardown test uses this to pin skip-and-prune.

## 3. Why this is correct

For a request `[a, b)` and a live carded copy `s`, `reaching` finds `s` only
if some block of `[a, b)` is a block of `[s.start, s.end)` (coarse, so it can
offer extra entries), and then keeps it only if `s.start < b && s.end > a`
(the exact overlap test). So the returned set is exactly the old `from >= to`
rejection, in the same order (entry index = carding order, and hits are sorted
before the exact filter and upgrade). `sends` then runs the old clamp and
`outside` expression on exactly the old candidate set. Therefore:

- every old send is still made, to the same copy, for the same span, in the
  same order;
- no new send is made;
- `pending` behavior is unchanged, including the fully-pending case;
- dead copies are still skipped, and no live copy is skipped because a dead
  one shared its block (each upgrade is independent).

The only observable differences are under `CARD_NEAR_STATS` and in the work
not done: disjoint copies are no longer upgraded. `scanned` is diagnostic only:
it counts candidates before the exact filter and does not enter selection,
ordering, pending handling or the sends.

## 4. Alternatives considered

- **Range fields with a linear prefilter, no index.** Store `(start, end)` with
  each `CARDED` entry and skip the `Arc` upgrade when the ranges do not
  overlap. This is the smallest diff and would remove the upgrade cost, but
  the strategy's wording is "avoid walking every carded shadow": it still
  makes 3,450 range comparisons per call, 28 times a frame in run84's
  submitting thread. It is the fallback if an A/B shows the upgrades, not the
  walk, are the cost.
- **Sorted by `start`, with a prefix maximum of `end`.** Query is a binary
  search plus a walk back while the prefix maximum exceeds `a`. One long
  early copy (the 174 MiB heap) makes the prefix maximum exceed every `a`,
  so a query near the heap's end walks every entry before it: the exact
  degenerate case the index exists to remove.
- **A centered interval tree or augmented segment tree.** Exact
  `O(log n + k)`, but a tree of `Weak`s with deletion, compaction and a
  rebuild after teardown is more code and more invariants than this walk
  needs. The bucket index has the same complexity for the shapes measured
  (copies are long, requests are short or proportional to the bytes copied).
- **A second mutex for the index.** Smaller diff, but insertion and the
  `card_dirty` prune would have to keep two structures consistent, and a
  concurrent `send_copied` could see a copy in `list` and not yet in the
  index. One struct under the existing lock has neither problem.
- **Exact per-address hash buckets.** More entries for the same coverage and
  no simpler query; a query range would still need to walk every address in
  it.

## 5. The tests

`shadow::carded_near_tests` pins the contract at the seam, not at a model of
it. The original RED was the compiler's, as with T021's counter tests
(`9f2a58a2`); the production commit turned the seven original tests green, and
the follow-ups brought the total to ten. The review follow-ups also made
`visited`'s blind spot explicit:

- `a_query_with_more_than_sixteen_dead_hits_prunes_them` and
  `card_dirty_prunes_the_index_with_its_list` exercise the existing prune
  paths and are GREEN coverage on the current tree; they do not need the
  `scanned` change.
- `scanned_counts_candidates_before_the_exact_filter` is the focused RED for
  `scanned`: it expects the reader's third element to be 2 while
  `card_near_stats` still returns two elements, so it fails at
  `stats.get(2).copied() == Some(2)`.
- The no-missed-update test's final `scan_narrowed` assertion is the
  deterministic guard that the bucket-only/full-scan mutation must fail. Before
  `f0c589c4`, the two-element reader made the test use a `u64::MAX` sentinel for
  the missing scanned value, so that assertion failed at RED. The production
  change supplied the third element; `f541e9d1` then retired the sentinel and
  pinned the actual count directly.

| Test | Gate |
| --- | --- |
| `disjoint_copies_are_not_reached` | disjoint, touching edges, empty request |
| `an_overlapping_request_reaches_every_copy_once` | overlapping, multi-shadow, one copy across blocks |
| `the_order_is_the_order_they_were_carded` | ordering unchanged against descending starts |
| `pending_ranges_are_left_out` | pending subtracted; fully pending copies nothing |
| `teardown_drops_the_dead_and_keeps_the_live` | dead `Weak`, explicit prune, order after prune |
| `disjoint_requests_visit_nothing_and_visited_is_counted_apart_from_copied` | visited/copied counters, disjoint zero, drain |
| `a_query_with_more_than_sixteen_dead_hits_prunes_them` | query-side prune at >16 dead hits; dead hits not visited/copied |
| `card_dirty_prunes_the_index_with_its_list` | the real `card_dirty` list retain takes the stale index entry with it |
| `scanned_counts_candidates_before_the_exact_filter` | scanned > visited when two copies share a bucket and one is exact |
| `no_request_misses_a_copy_the_full_walk_reaches` | no missed update + order + counters + `scanned < all` for at least one query, against `carded_copies` over 64 deterministic queries |

The last test is the oracle: it runs the old full walk (`carded_copies` and
the old clamp/`outside` expression) beside `carded_near` and requires the
same copy ids, the same spans, the same order, and the same accumulated
visited/copied counts for every query. It requires at least one query to reach
fewer copies than the full list **and** at least one to scan fewer entries than
the full list. The second is the one a linear full scan cannot satisfy:
`visited` would still match, because it only counts exact overlaps;
`scanned` would equal `all.len()` on every query.

## 6. Follow-up diff surface (phase 2)

- `CardedNear::reaching` returns `(Vec<Arc<Shadow>>, usize scanned)`, counting
  the deduped hit set before the exact filter and upgrade.
- `carded_near` reads both, keeps `visited`/`copied`, adds `scanned` to
  `CARD_NEAR_STATS` (visited, copied, scanned), and `card_near_stats` returns
  `[u64; 3]`.
- The card log line adds scanned after visited/copied.
- `carded_reset` drains three counters.
- No change to `pending`, `Shadow::copy`, `outside`, the write model, or any
  other `CARDED` consumer's meaning; no change to ordering or lock scope.

## 7. Gates after the production change

1. At `f541e9d1`, focused `carded_near_tests` passed 10/10 and the full serial
   Windows gate passed **552, failed 0, ignored 42**. The production bytes are
   identical to `f0c589c4`; the last commit is tests-only.
2. The two executed mutations discriminate both mechanisms:
   - replacing only the bucket lookup with an all-entry scan, exact filter kept,
     fails three tests: cross-bucket dedup (`scanned` 4 vs 3), zero-scan
     disjointness (`[0,0,2]` vs `[0,0,0]`), and the full-walk narrowing oracle;
   - returning every entry without exact filtering fails five, including exact
     disjointness and candidate counts (`[2,1,2]` vs `[1,1,2]`).
   Both applied patches and logs are preserved under
   `run-dirs/review-gates/t011/`; the restored tree passed focused 10/10 and
   its hashes match `f541e9d1`.
3. Independent reviews passed production at `f0c589c4` and the strengthened
   tests at `f541e9d1`. That is correctness evidence, not a performance result.
4. Upchecked A/B on the 7900 XTX with `VICTORY_FETCH_CHECK=1` and the usual
   relay settings remains: `scanned` and `visited` must be below the carded
   count for disjoint title copies, `copied` must match the old path's sends,
   and the upcheck must report no new mismatches. Keep query-prune rebuild cost
   and the `dead` hit rate in the same window. Only then compare the last-30
   submit-lane median with the matched control; run84's 4.5 ms is context, not
   a matched baseline by itself. The counters decide whether the walk was the
   cost; the A/B decides what it saved.

## 8. Risks

- **Block size.** Too small multiplies entries for the heap; too large makes
  a short request a candidate for every copy in its megabyte. 1 MiB is a
  starting point, not a measured optimum.
- **Dead hits and query prune.** `dead` counts hits, not entries, and a trip
  rebuilds every bucket under `CARDED`. A workload that repeatedly hits one
  stale entry can therefore pay O(entries) rebuilds on the submitting thread.
  The A/B must show the trip rate and the rebuild cost beside `scanned`; no
  saving is claimed for either until it does.
- **Address wrap.** `dst + len` is computed as today; the index inherits the
  same assumption that a title copy does not wrap the address space.
- **Lock hold.** `reaching` runs under `CARDED`, as the old upgrade loop did,
  but now it touches only the hit blocks. Prune rebuilds under the same lock;
  it is O(entries) and must stay amortized, not per call.
