# T010 review RED coverage, and the fix for B1/B2

Two parts, in separate commits: the deterministic RED the review asked for with
its measured result (tests only), then the production fix for B1 and B2. Branch
`leotux-t010-cbv-alignment`, worktree
`/home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/t010-cbv-alignment`,
HEAD before the tests commits `cbc77dc4`.

The review (`t010-review.md`, follow-up section) overturned PASS to **FAIL** on
two blockers that the four landed tests structurally cannot reach, plus F1:

- **B1** — `shadow::exact_made` returns a copy it already holds at
  `(address, len)` *before* its `if fill` (`shadow.rs:8153-8157`), so
  `exact_filled` is plain `exact` for a key another view made. A copy seeded by
  `view_home` → `exact` (fill = false) is therefore handed to `make_twinned`,
  and the CBV published over it shows a fresh buffer's bytes, not the title's,
  until a list refreshes it.
- **B2** — the fill reads `len.next_multiple_of(256)` from the title
  (`shadow.rs:8174`) while `len` is the justified range
  `min(constant_bytes(size), shadow.left(address)) & !3` (`host.rs:4827`).
  When `left < constant_bytes(size)` the fill runs up to 255 bytes past the
  copy's own extent: it copies adjacent title bytes into bytes `SizeInBytes`
  declares, and a guard page there fails the whole read, losing the legitimate
  prefix too. The four landed tests all view memory outside any buffer object,
  so `find` makes a 4 MiB LOOSE window and `left` is never small: the clamp
  cannot fire in them.
- **F1** — the review claimed `constant_bytes` caps at 64 KiB and *then* rounds
  up, so 65535 becomes 65792 and a rescued CBV can declare `SizeInBytes` past
  D3D12's 65536. **The arithmetic was wrong**: 65535 → 65536 (65536 = 256×256),
  so the rounding never passes the cap. No production change follows from it;
  the test stays as an immediate-GREEN guard.
- **F4** — `a_changed_constant_…` drove `buffer_copy` + `refresh` by hand but
  its name claimed "as a draw's is". Renamed and documented as the unit proxy
  of the pair `draw`'s `readable` (`draw.rs:4937`) and the heap sweep
  (`draw.rs:1170`) call; those seams need a recording list / a heap pass and
  are not driven here.

## What was added

`descriptor/host.rs`, in `mod cbv_alignment_tests`:

- `a_copy_another_view_made_is_filled_before_the_constant_is_shown_through_it`
  (B1) seeds the key the make path asks for
  (`min(constant_bytes(64), left) & !3` = 256) with plain
  `crate::shadow::exact`, drives `make(&View::Constant(address, 64), …)`, and
  reads back with **no** refresh. The fixture rewrites its own 16 bytes to a
  pattern its memory did not hold before, so a copy some earlier test filled at
  the same address (the allocator may hand one over under `--test-threads=1`)
  cannot be mistaken for the title's current bytes. A guard asserts the
  descriptor names the seeded copy's buffer, so a make path that stopped taking
  the cache hit fails loudly as a fixture drift instead of passing.
- `an_unaligned_constant_in_a_registered_buffer_reads_only_its_own_bytes`
  (B2c) registers a real title buffer (`crate::shadow::register`) whose span
  ends 96 bytes after the CBV, so `left = 96` — the case a LOOSE window cannot
  express. The shader reads the view's last legitimate dword (byte 92) and the
  first dword of the 256-rounded padding (byte 96); the tail must be zero.
  Registration is released by a `Drop` guard, so an expected failure leaves no
  span for the next test's `find` to answer with.
- `a_constant_at_the_hosts_cap_is_never_declared_past_it` (F1) makes
  `View::Constant(address, 65535)`, asserts the copy is no wider than 65536
  (`bytes.next_multiple_of(256) <= 65536` holds exactly when `bytes <= 65536`),
  and reads the slot's own `SizeInBytes` back through
  `HostHeap::descriptor_bytes` where the host's view heap is CPU-readable.
- `a_changed_constant_reaches_the_copy_the_slot_shows_when_the_copy_is_refreshed`
  — the F4 rename and doc fix; assertions unchanged.

`shadow.rs`, new `mod exact_fill_tests` (needs the host GPU; fails, not skips,
without it):

- `an_exact_copy_pads_the_256_rounding_with_zeros` (B2a): `exact_filled(address,
  96)` with mapped, non-zero title bytes just past 96; `[96, 256)` must be
  zeros.
- `a_fill_across_a_guard_page_keeps_the_prefix_it_can_read` (B2b): a private
  `VirtualAlloc` reservation whose third page is reserved but never committed,
  with the view's 96 bytes ending exactly at that page. The prefix must be the
  title's and `[96, 256)` zeros. The reservation is freed by a `Drop` guard.
  Measured green (see below): an immediate-GREEN safety guard, not RED.

## Measured at `8e64b470` / `44cd879d` (the lane's WINEPREFIX and DLL overrides)

CBV module: 4 passed, 3 failed at `8e64b470`; at `44cd879d`, 5 passed, 2
failed. Exact-fill module: 1 passed, 1 failed.

| test | result |
|---|---|
| `a_copy_another_view_made_is_filled_before_the_constant_is_shown_through_it` | **valid RED**, `host.rs:7870`: `read` = `[0, 0, 0, 0]`, title = `[195887104, …]` — the descriptor shows the unfilled copy `exact` seeded |
| `an_unaligned_constant_in_a_registered_buffer_reads_only_its_own_bytes` | **valid RED**, `host.rs:7917`: the padding dword reads `2779054172`, not `0` |
| `an_exact_copy_pads_the_256_rounding_with_zeros` | **valid RED**, `shadow.rs:8465`: `[96, 256)` holds the title's PATTERN dwords, not zeros |
| `a_constant_at_the_hosts_cap_is_never_declared_past_it` | **GREEN at `44cd879d`, and the review's arithmetic was wrong**: `65535.next_multiple_of(256)` is 65536, not 65792 (65536 is 256×256). `constant_bytes` rounds to the cap, never past it, so `SizeInBytes <= 65536` for every size at or below it. Nothing in `constant_bytes` or the cap changes; the test is an immediate-GREEN guard that fails only if a future change rounds past the cap |
| `a_fill_across_a_guard_page_keeps_the_prefix_it_can_read` | **GREEN**: prefix preserved and `[96, 256)` zero on the real read path. The review's whole-read-failure hypothesis is disproven here — the safe copy writes the bytes before the fault. Kept as a guard; not forced to fail |
| the four tests already on the branch | green (one renamed for F4) |

Three valid REDs are measured (B1, B2a, B2c); F1 and B2b are immediate-GREEN
guards. The default-prefix run reported beside the first one was setup-only and
invalid — its result is not evidence either way.

## Decisions

- The B1 seed uses the key the *production* expression asks for
  (`constant_bytes(64)` = 256), not the 64 of the view's declared size; a seed
  at `(address, 64)` is a different cache entry and would silently pass. The
  test asserts the rounded number rather than recomputing it silently.
- F1 stays as an immediate-GREEN guard: the justified length the descriptor is
  built from (`bytes <= 64 << 10`, exactly equivalent to
  `SizeInBytes <= 65536`) is asserted before any descriptor non-null/readback
  assertion. The slot's size word is checked after it where the host's view
  heap holds a D3D12 descriptor; where the word is zero the test prints and
  does not assert on it (a zero there is this host's heap layout, not a
  refused view).
- F5 (padding semantics) is pinned by B2a and B2c; no separate test was added.
- F2's fix choice (`read_there` vs zero-then-fill) and F6/F7 are out of scope
  here, as instructed.

## The fix (B1 and B2), `shadow.rs` only

`shadow::exact_made` and a small helper, `fill_copy(shadow, address, len)` —
nothing else in production:

- **B1, fill a kept copy.** The `map.get_mut(&(address, len))` hit arm now
  fills the existing copy when `fill` is set, before returning it. The copy may
  have been made by `exact` (a buffer view off its copy's elements,
  `view_home`), which does not fill; a descriptor over it would show a fresh
  buffer's bytes until a list refreshed it. This also closes the stale half the
  review recorded as F3 for re-made slots.
- **B2, the justified window and zeros.** Both the hit and the miss path call
  the same helper, which reads **only** `len` bytes from title memory into the
  copy's mapping and then zeroes `[len, len.next_multiple_of(256))` there. The
  rounded tail is never read from title memory: it is in no view the title
  declared, so it is a neighbour's bytes at best and a page that is not there
  at worst (the review's B2: a whole-range `ReadProcessMemory` failure took the
  legitimate prefix with it). `read_into` is still the read, and its `bool` is
  still not consulted — filling a prefix that a page fault cut short is F2's
  subject, not this fix's.
- The helper takes `Shadow::merging.write()`. **Corrected**: that is *not* the
  lock a refresh writes the copy's mapping under — `Shadow::update`/`copy` and
  `take_fine` take no lock, and `merging` is held only by the landings
  (`land_card`, `land_back`: read) and by `merge_under_writes`/`placed_copy`
  (write), i.e. by the writers that also carry what shaders wrote. What makes a
  fill safe against those is the lock; what it is safe against on a refresher's
  side is that a refresh writes only the ranges `Shadow::update` leaves free.
  The hit-path fill now asks that exclusion itself (`Shadow::busy_in`) and does
  not fill a copy whose range a submission may be writing, so the tear this
  sentence claimed away was real for `pending`/`card_owned` copies and is now
  closed by the gate, not by the lock (see
  `2026-12-02-t010-pending-hit-fill.md`).
- Unchanged, deliberately: the cache key `(address, len)`, `Shadow::new`'s `len`
  (so `refresh` still clamps to the view's own range and never touches the
  padding), the `len.next_multiple_of(256)` allocation, the `Kept`/COM lifetime,
  `exact`'s fill-free behaviour for buffer views, `buffer_copy`,
  `constant_bytes`, the `port_cbv` counters, and F6/F7.
- Docs corrected: `exact_filled` no longer says a kept copy is returned as it
  is, and no longer says the rounded tail is the title's bytes (it said the read
  "zeros what is not mapped", which `read_into` does not do).

Build-checked only, no tests run here: `cargo check -p victory-gpu --target
x86_64-pc-windows-msvc` for the lib and for `--tests` under the pinned 1.98.1
toolchain, exit 0 with no new warnings (three pre-existing dead-code warnings in
`draw.rs`/`list.rs`/`watch.rs`, five in the test build, none in the new code).

## Orchestrator GREEN, full gate and mutations

At production `4a5a2271`, the focused host-backed gate is **7/7 CBV tests and
2/2 exact-fill tests passing**. B1 shows the rewritten title bytes with no
refresh; both padding tests read zeros; the F1 cap and uncommitted-tail guards
stay green. The restored-tree focused gate passes again after the mutations.

The full prefixed serial gate is **548 passed, 3 failed, 42 ignored** (593
total). The three failures are exactly the recorded runner-exposure baseline:
`views_are_made_beside_the_heap_and_copied_in`,
`a_fresh_table_holds_the_half_views_past_its_range_starts`, and
`sites_are_not_written_into_the_source_tree`. No new failure appears; this is a
baseline comparison, not a claim that the prefixed full suite is green.

Two independent mutations at `4a5a2271` fail at the intended assertions:

1. Removing only the cache-hit `fill_copy` makes B1 read `[0, 0, 0, 0]` instead
   of the title's rewritten dwords (`mutation1-4a5a2271-no-fill-on-hit.log`).
2. Reading the rounded tail and removing its zeroing makes both B2a and B2c
   read the title's neighbours again
   (`mutation2-4a5a2271-rounded-tail-{shadow,cbv}.log`).

The original file hash was restored and verified after each mutation. The final
gate is two fresh descriptor-lifecycle reviews of the exact branch HEAD; no game
launch or runtime performance claim has been made.

## Residual coverage after the PASS: hit + padding (S6) and pending writes (S2)

Tests only, at `cd6c891d` (production `4a5a2271`); no production line changes
and the seven tests already in `cbv_alignment_tests` are untouched. The fresh
descriptor-lifecycle review passed at this HEAD and left two suggestions that
are test gaps here: S6 (no single test covers a cache *hit* whose 256-rounded
padding must be zeroed on a short source) and S2 (the hit fill writes a copy
without the `pending`/`card_owned` exclusion `Shadow::update` makes).

Added to `descriptor/host.rs`, `mod cbv_alignment_tests`:

- `a_kept_copy_of_a_short_buffer_is_filled_and_padded_when_the_make_hits_it`
  (S6). Registers a real title buffer whose span ends 96 bytes past the view
  (`left = 96`, asserted), seeds the exact key the make path asks for with
  plain `crate::shadow::exact(address, 96)` — `min(constant_bytes(96), left) &
  !3`, asserted `== 96` — writes a foreign pattern over all 256 bytes of the
  kept copy's mapping (`write_head`) and asserts it is there, then drives
  `make(&View::Constant(address, 96))`. The descriptor must name that same
  buffer (asserted), its first 96 bytes must be the title's, and `[96, 256)`
  must be zeros — on the CPU and through the slot on the device (dwords 23 and
  24). Closing S6 means a hit that returned the copy as it was, or filled it
  without zeroing the rounded tail, fails here.
- `a_kept_copy_with_writes_pending_keeps_them_when_the_make_hits_it` (S2). Same
  registered shape at a different offset; the title's bytes at the address are
  first rewritten to `0x0bad_0000+i` (so a fill is distinguishable by value),
  the copy is made with plain `exact`, the range is declared shader-written
  through the production call `Shadow::writing(address, 96)` (what a submission
  does after its range's refresh), the fixture asserts
  `writes_pending_in(...)` is now true, and the shader's result
  (`0x600d_0000+i`) is left in the copy's mapping. `make` must leave those
  bytes: a whole-copy fill would put the title's older bytes over what shaders
  wrote, which is exactly what `Shadow::update` refuses to do for `pending` and
  `card_owned` ranges. Read on the CPU and then through the slot.

Both use the module's `Registered` RAII guard (span taken out on every exit) and
`write_head`, whose mapping is released before it returns; `Title` owns its
memory. The `EXACT` map has no clear API: each test uses its own `(address,
len)` key (offsets `0x310` and `0x210`, `len` 96 — distinct from B1's `0x110`/256
and B2c's `0x110`/96), so a kept copy from another test cannot stand in for the
one these seed, and the fixture asserts its own state before the claim under
test.

### Predicted at `cd6c891d`

| test | predicted | fails at |
|---|---|---|
| `a_kept_copy_of_a_short_buffer_is_filled_and_padded_when_the_make_hits_it` | **GREEN** — `4a5a2271` fills a hit and zeroes the tail; this pins the combination S6 says was untested | would fail at `head[..96]` (unfilled hit) or `head[96..]` (tail not zeroed) |
| `a_kept_copy_with_writes_pending_keeps_them_when_the_make_hits_it` | **RED** — `fill_copy` (`shadow.rs:8150`) has no `pending`/`card_owned` exclusion | `assert_eq!(head, written)` — the copy holds the title's `0x0bad_0000+i` instead of the shader's `0x600d_0000+i`; the device read repeats it |

The S2 test is the one that must be RED; if it comes back green, the fixture did
not reach the hit path and the `as_raw(&kept) == as_raw(&seeded.buffer)`
assertion above the claim is the line to read first.

### Fixture correction before RED

The first orchestrator run failed both tests in setup, not at the target
assertions: `head_of` takes bytes, but the two patterns were generated with one
entry per dword rather than one per byte. The pattern counts were corrected to
64 dwords for a 256-byte mapping and 24 for a 96-byte mapping; the `head_of`
lengths stay 256 and 96 bytes. No production line changed and those failures
are not counted as RED evidence. The corrected pair must be rerun.

### Register (recorded, not fixed here)

- **F2** — `read_into`'s `bool` is still dropped by `fill_copy`
  (`shadow.rs:8163`): a wholly failed read leaves `[0, len)` as it was at a
  make. Out of scope for this fix; recorded so it is not lost (review S7). No
  test asserts it here and no production line is touched.
- **S1/S3/S4/S5** — the review's other non-blocking suggestions (fill cost on
  every hit under the `EXACT` mutex, no `is_dead()` check, `copied`/`taken`
  bookkeeping bypassed, `debug_assert` on the fill width) stay as review notes;
  nothing here depends on them.

### Commands

No test was run for this commit (a Windows-target gate and the game are not run
from this lane). Build-checked from Linux with the pinned toolchain and the xwin
SDK:

```
PATH=$HOME/.cargo/bin:$PATH CARGO_BUILD_JOBS=2 nice -n 19 cargo check \
  -p victory-gpu --tests --target x86_64-pc-windows-msvc --offline   # from victory-7900xtx
```

clean, with only the five pre-existing test-build warnings. The gate that
measures the predictions (the lane's WINEPREFIX and DLL overrides as recorded
above):

```
CARGO_BUILD_JOBS=2 nice -n 19 cargo test --profile diag -p victory-gpu --lib \
  --target x86_64-pc-windows-msvc -- --test-threads=1 --exact \
  descriptor::host::cbv_alignment_tests::a_kept_copy_with_writes_pending_keeps_them_when_the_make_hits_it
CARGO_BUILD_JOBS=2 nice -n 19 cargo test --profile diag -p victory-gpu --lib \
  --target x86_64-pc-windows-msvc -- --test-threads=1 cbv_alignment_tests
```
