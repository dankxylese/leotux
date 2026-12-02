# T010 review RED coverage: the two blocking findings, and F1

Tests only. No production behaviour is changed in this commit: it lands the
deterministic RED the fresh review asked for and stops at the orchestrator's
test boundary so the fix can be written against measured failures. Branch
`leotux-t010-cbv-alignment`, worktree
`/home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/t010-cbv-alignment`,
HEAD before this commit `cbc77dc4`.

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
- **F1** — `constant_bytes` caps at 64 KiB and *then* rounds up, so 65535
  becomes 65792 and a rescued CBV can declare `SizeInBytes` past D3D12's 65536.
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

## Measured at `8e64b470` (the lane's WINEPREFIX and DLL overrides)

CBV module: 4 passed, 3 failed. Exact-fill module: 1 passed, 1 failed.

| test | result |
|---|---|
| `a_copy_another_view_made_is_filled_before_the_constant_is_shown_through_it` | **valid RED**, `host.rs:7870`: `read` = `[0, 0, 0, 0]`, title = `[195887104, …]` — the descriptor shows the unfilled copy `exact` seeded |
| `an_unaligned_constant_in_a_registered_buffer_reads_only_its_own_bytes` | **valid RED**, `host.rs:7917`: the padding dword reads `2779054172`, not `0` |
| `an_exact_copy_pads_the_256_rounding_with_zeros` | **valid RED**, `shadow.rs:8465`: `[96, 256)` holds the title's PATTERN dwords, not zeros |
| `a_constant_at_the_hosts_cap_is_never_declared_past_it` | **not a valid RED as committed**: it failed early at the slot's word-8 non-null assertion (`0`), which is a heap-layout fact on this host, not F1. Reordered in the follow-up commit so `assert!(bytes <= 64 << 10)` (65792 on this tree) is evaluated first; the descriptor size word is checked after it only when the host's heap holds a D3D12 descriptor there |
| `a_fill_across_a_guard_page_keeps_the_prefix_it_can_read` | **GREEN**: prefix preserved and `[96, 256)` zero on the real read path. The review's whole-read-failure hypothesis is disproven here — the safe copy writes the bytes before the fault. Kept as a guard; not forced to fail |
| the four tests already on the branch | green (one renamed for F4) |

Four valid REDs are the target across B1/B2 plus F1's reordered cap assertion
(three measured B1/B2 REDs above, F1 as the fourth on the rerun).
The default-prefix run reported beside this one was setup-only and invalid —
its result is not evidence either way.

## Decisions

- The B1 seed uses the key the *production* expression asks for
  (`constant_bytes(64)` = 256), not the 64 of the view's declared size; a seed
  at `(address, 64)` is a different cache entry and would silently pass. The
  test asserts the rounded number rather than recomputing it silently.
- F1's primary assertion is the justified length the descriptor is built from
  (`bytes <= 64 << 10`, exactly equivalent to `SizeInBytes <= 65536`), placed
  before any descriptor non-null/readback assertion. The slot's size word is
  checked after it where the host's view heap holds a D3D12 descriptor; where
  the word is zero the test prints and does not assert on it (a zero there is
  this host's heap layout, not a refused view).
- F5 (padding semantics) is pinned by B2a and B2c; no separate test was added.
- F2's fix choice (`read_there` vs zero-then-fill) and F6/F7 are out of scope
  here, as instructed.

## Pending

- The orchestrator reruns the lane's prefixed gate on this follow-up commit:
  expected 4 red (B1, B2a, B2c and F1's cap assertion) beside the 4 existing
  greens and the guard's green. No production fix is in this branch.
- After the fix (fill on a hit, fill `len` then zero `[len, filled)`, clamp the
  rounding at 65536) all nine should pass; the doc claim in `shadow.rs:8176`
  ("zeros what is not mapped") still needs correcting with the fix.
