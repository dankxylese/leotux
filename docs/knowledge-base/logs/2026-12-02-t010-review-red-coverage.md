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
- The helper takes `Shadow::merging.write()`, the lock a refresh writes the
  copy's mapping under, so a fill on a key some submission is refreshing cannot
  tear that write.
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
