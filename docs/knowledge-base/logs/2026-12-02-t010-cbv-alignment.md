# T010: rescue constant buffer views off the host's 256 bytes

Tests only. No production change is in this branch: this session lands the
failing regression tests and the minimal design, and stops at the test
boundary so the orchestrator can run RED before the fix is written.

Test commit `758fe3e2` (this log is the commit after it). Branch
`leotux-t010-cbv-alignment`, worktree
`/home/manse/A.Projects/GTA6-Emulation/LeoTux/worktrees/t010-cbv-alignment`.

## The path the null comes from

`victory-7900xtx/crates/victory-gpu/src/descriptor/host.rs`

- `make_twinned` → `View::Constant(address, size)` (`:4797`) finds the shadow
  of the title's bytes (`crate::shadow::find`), takes `gpu =
  shadow.gpu(address)`, and then:

  ```rust
  if gpu % 256 != 0 {
      once!(address = …, "constant buffer not 256-byte aligned on the host");
      return None;            // the caller leaves the slot a null CBV
  }
  ```

  (`:4806`-`:4812`). `None` reaches `HostHeap::make_at` (`:3088`), which makes
  `null_for`/`null_make(Null::Cbv, …)` instead, so every shader read through
  that slot is zeros. Run84 logged the warning once, at `0xdce38cbb0`.

- The aligned case is `D3D12_CONSTANT_BUFFER_VIEW_DESC { BufferLocation: gpu,
  SizeInBytes: constant_bytes(size) }` (`:4813`), `constant_bytes` capping at
  64 KiB (`:4720`).

- `make_twinned` is **not** on the per-draw table path for tables that hold a
  constant buffer: `draw.rs:4067` copies those bytes into the list's scratch
  at submission (`list.defer_constants` + `constant_at`), and `make_listed`
  refuses to cache a constant (`:3121`). What reaches `make_twinned` with
  `View::Constant` is the **mirror** of the title's own shader-visible heap —
  `HostHeap::mirror` (`:3556`) makes the slot at `:3710`, and the
  texture-flip/remade passes at `:2510` and `:2728` — i.e. exactly the slots
  shaders pick by index, which is what run84's single warning at
  `0xdce38cbb0` was.

- Renderer port 5 (`VICTORY_PORT_CBV=1`, off by default) has two more CBV
  builders: `constant_twinned` (`:4729`, the raw twin beside a null CBV when
  off 256) and `constant_raw_at` (`:3393`, same rule inline). Both only ever
  place a CBV beside a raw twin that translated shaders read instead, and
  neither has the shadow (`data` pointer) at hand. Out of scope here; see
  "Not in scope" below.

## What the tests pin, and what the minimal fix is

The shape copied from the buffer-view rescue that already exists for views
off their copy's elements (`view_home`, `off_elements`, `:1507`/`:1533`):
ask `crate::shadow::exact(address, bytes)` (`shadow.rs:8124`) for a copy that
starts **at the view's own address** in a host buffer of its own, which is
64 KiB-aligned, hence 256.

1. **`make_twinned`, `View::Constant`, unaligned.** Keep the existing
   `find`/`offset` guard. Where `gpu % 256 != 0`:

   ```rust
   let bytes = u64::from(constant_bytes(size)).min(shadow.left(address)) & !3;
   if bytes != 0
       && let Some(copy) = crate::shadow::exact_filled(address, bytes)
   {
       let desc = D3D12_CONSTANT_BUFFER_VIEW_DESC {
           BufferLocation: copy.gpu(address),               // the copy's start: 256-aligned
           SizeInBytes: bytes.next_multiple_of(256) as u32, // the copy's own allocation
       };
       …CreateConstantBufferView(desc, at)…
       crate::port_cbv::rescued();                         // counter
       return Some(Some(copy.buffer_clone()));             // Kept keeps the resource alive
   }
   once!(…); crate::port_cbv::still_null(); return None;
   ```

   `exact_filled` is `shadow::exact` (`shadow.rs:8124`) with the bytes put in
   at creation — the same `shared_buffer`, `Shadow::new`, registry and cache,
   plus `crate::host::read_into(address as *const u8, …)` over the copy's own
   mapping, which is where `data` is already in scope (`shadow.rs:8151`). No
   new accessor on `Shadow` is needed, `exact` stays as it is for buffer
   views, and the copy is exact: it starts at the view's address and holds the
   title's bytes as they are now.

   The copy is made **eagerly** from title memory at make time, so a mirror
   slot is readable by the very next draw whether or not any pass has looked
   at it yet. `Kept` is `Option<ID3D12Resource>` (`:4235`), a COM clone, so the
   copy's buffer outlives the `Arc<Shadow>` even when `shadow::exact`'s cache
   evicts the entry.

2. **`buffer_copy` (`:4198`) answers for a rescued constant.** Today it is
   `buffer_range(view)?` + `view_home`, and `buffer_range` has no
   `View::Constant` arm, so a constant slot's copy is never brought up to date
   after the descriptor exists. Add:

   ```rust
   View::Constant(address, size) => {
       let shadow = crate::shadow::find(*address, u64::from(*size))?;
       (shadow.gpu(*address) % 256 != 0).then(|| {
           let bytes = u64::from(constant_bytes(*size)).min(shadow.left(*address)) & !3;
           crate::shadow::exact(*address, bytes).map(|copy| (copy, *address, bytes))
       })?
   }
   ```

   That is the seam `draw.rs` (`heap_buffer_pass`’s `look`, `:1162`) already
   uses for every other buffer view, so a rescued slot is refreshed by the same
   pass with no new machinery, and shaders that read it by index see the
   title's newest bytes.

3. **Counters** in `port_cbv` (`port_cbv.rs:52`, the existing `STATS` array):
   `rescued` and `still_null`, both reported on the frame line, so a run says
   whether the class engages and how often it could not be rescued. Nothing
   else changes.

Cost: one `BTreeMap` lookup per unaligned CBV make (the `exact` cache), one
fill of at most 64 KiB on each non-busy make, whether the entry was already
cached or not, and nothing at all on the aligned path. A hit with pending or
card-owned shader writes is returned untouched. `shadow::exact` already caps
its cache (`MANY = 256`, idle entries dropped) and rejects asks over 64 MiB,
and the count is `min(constant_bytes(size), shadow.left(address))`, so a
rescued view can never fill more than the 64 KiB a shader can index nor more
than the shadow holds.

## Tests (this commit)

`victory-7900xtx/crates/victory-gpu/src/descriptor/host.rs`, new
`#[cfg(test)] mod cbv_alignment_tests` at the end of the file. Each test
builds the view with the real `make`, binds the heap to a compute root
signature (`DescriptorTable(CBV(b0))`, `DescriptorTable(UAV(u0))`) and reads
the view back **on the device**, comparing dwords. The title memory is a page
of the test's own: `crate::shadow::find` copies memory outside any buffer
object from the address itself, so no title is needed. Precedent for that
trick: `an_oversized_constant_buffer_view_leaves_the_device_alive`.

| Test | What it pins | Today |
| --- | --- | --- |
| `an_unaligned_constant_is_viewed_through_an_aligned_copy_of_its_bytes` | CBV at page+0x110 (16-aligned, not 256): a descriptor must be made, on a copy that begins with the title's bytes | **fails**: no descriptor at all; the slot keeps the null view and the program reads zeros |
| `an_aligned_constant_is_viewed_where_the_copy_holds_it` | the same view at page+0x100: made on the copy the slot shows, bytes right | passes (control) |
| `a_changed_constant_shows_through_the_copy_the_unaligned_slot_shows` | the title refills the same 64 bytes behind the same descriptor; `buffer_copy` names the copy the slot shows and a list refreshes it; the second draw reads the new bytes | **fails**: no descriptor, and `buffer_copy` answers nothing for a constant |
| `a_large_unaligned_constant_is_copied_no_wider_than_a_shader_can_index` | 128 KiB asked for at page+0x110: the view is the 64 KiB a shader can index, its last dword is the title's, device alive | **fails**: no descriptor |

Each test asserts three things, in this order:

1. **A descriptor at all** — `make` returns `Some`, on a buffer that is not the
   shadow's and starts on 256 bytes (`copied`). This is the direct
   descriptor/CBV-location claim; under renderer port 5 the same view is a
   *null* CBV, so this is also what fails there.
2. **The descriptor's bytes** — the buffer the descriptor names begins with
   the title's 16 bytes, read on the CPU (`head_of`; the layer's copies are
   `shared_buffer`, mapped on both sides). A constant buffer view can only
   begin on 256 bytes, so a buffer that begins with the view's bytes is a view
   of exactly them, whatever offset the implementation chose.
3. **What a shader reads** — the compute read-back, unchanged and not
   weakened, with a **sentinel** dword the program writes past the ones it
   reads, so a read-back that shows zeros or the pattern means the program ran.

### Why the first RED was vacuous, and what changed

The first version of these tests began with

```rust
let Some(host) = host() else { eprintln!(…); return };
if crate::port_cbv::on() { eprintln!(…); return }
```

and both are silent passes. The gate's RED ran them under Wine, hit
`dxgi_factory_EnumAdapterByGpuPreference` **twice** (the one `host()` attempt),
and finished 4 passed in **0.12 s** — no `HostHeap`, no `D3DCompile`, no
dispatch. Every test returned before the builder: either `host()` was `None`
(then only a `tracing::warn!` is logged, which a test binary never prints) or
`VICTORY_PORT_CBV=1` was in the environment.

That is now impossible to repeat:

- `fixture()` **panics** instead of returning: `"no host D3D12 device was
  made, … This test needs the host GPU; where host() fails it must fail here
  rather than pass without looking"`.
- The read-back asserts its own **sentinel**, so a program that never ran is a
  failure rather than an answer.
- Each test prints one diagnostic line — the renderer-port state, the title
  address, the host copy's address and its remainder past 256, whether a
  descriptor was made, and the dwords read. libtest shows captured output for a
  failing test, so the RED log names the path it was on. (The port is not
  asserted: with `VICTORY_PORT_CBV=1` the same views fail here anyway — the
  port's `constant_twinned` puts a *null* CBV where the copy belongs — and the
  line says which mode the run was in.)

Predicted RED (`cargo test --profile diag -p victory-gpu --lib --target
x86_64-pc-windows-msvc -- --test-threads=1 cbv_alignment_tests`), where
`host()` succeeds and the port is off — 3 failed, 1 passed:

```
---- descriptor::host::cbv_alignment_tests::an_unaligned_constant_is_viewed_through_an_aligned_copy_of_its_bytes ----
unaligned: the title's bytes at 0x7f…110, the host copy at 0x7f…110 (0x10 past 256); descriptor made: false; the program read [0, 0, 0, 0]
panicked at …: the constant buffer at 0x7f…110 was refused (its host address is 0x10 past 256): the slot
keeps the null view made before it, and the program read [0, 0, 0, 0] where the title has [2779054148,
2779054149, 2779054150, 2779054151]
```

The `a_changed_…` and 128 KiB tests fail the same way; the aligned control is
green in the same run (its read-back proves the harness reads a CBV).

If the log instead shows `no host D3D12 device was made`, the RED has no
evidence to give: the gate ran the suite where `host()` fails, which every
other device test in this crate tolerates by returning. That is a statement
about the gate, not about T010, and it needs a runner whose D3D12 device is up
(the title's own environment) rather than a change to these tests.

Nothing in the module returns quietly: it needs `host()` to succeed, and with
`VICTORY_PORT_CBV=1` it fails on the port's null CBV instead of the default
path's refusal.

The whole binary still builds: this commit only adds tests and uses production
items that already exist (`make`, `Null`, `null_make`, `buffer_copy`,
`shadow::find`), and `cargo check --tests` for the target is clean.

## Commands

```
# RED (this tree) and GREEN (after the fix), filtered to the new module:
CARGO_BUILD_JOBS=2 nice -n 19 cargo test --profile diag -p victory-gpu --lib \
  --target x86_64-pc-windows-msvc -- --test-threads=1 cbv_alignment_tests

# one test:
… -- --test-threads=1 --exact \
  descriptor::host::cbv_alignment_tests::an_unaligned_constant_is_viewed_through_an_aligned_copy_of_its_bytes

# full gate, serial, as every previous ticket:
CARGO_BUILD_JOBS=2 nice -n 19 cargo test --profile diag -p victory-gpu --lib \
  --target x86_64-pc-windows-msvc -- --test-threads=1
```

Compile-checked from Linux with the xwin SDK (not a test run):
`cargo check -p victory-gpu --tests --target x86_64-pc-windows-msvc
--offline` — clean.

Nothing in the module returns quietly: it needs `host()` to succeed and
`VICTORY_PORT_CBV` to be unset, and it says which of the two is missing when
they are.

## Not in scope (recorded, not done)

- **Renderer port 5's two CBV builders** (`constant_twinned`, `constant_raw_at`)
  keep their null CBV off 256 bytes. The CBV there is beside a raw twin that
  translated shaders read, and neither function has the shadow's bytes; a
  rescue there would need the `Arc<Shadow>` passed in. Worth doing only if a
  port-5 run is wanted for this ticket.
- **Per-frame freshness of a rescued mirror slot** depends on the slot being
  looked at: `heap_buffer_pass` walks the slots whose records changed (plus a
  round of all of them). A title that rewrites a constant's *bytes* behind an
  unchanged descriptor appears in no list; that is the same staleness every
  host copy has, and it is why the eager copy at make time matters.
- A/B and counters engagement in a run: needs the fix and a separate green
  light to launch.

## Orchestrator fixture validation and valid RED

The first rerun after `45eccc39` proved that the default test prefix cannot
make a D3D12 device (`red-45eccc39.log`, four setup failures). Using the
title's own Wine prefix and native DXVK/vkd3d overrides reached the device but
then failed in `D3DCompile`. Two test-only HLSL defects caused that:

- `out` is a reserved HLSL keyword; the UAV variable is now `output`.
- `uint v[N]` has a 16-byte stride per array element. It made the aligned
  control read every fourth title dword and made the 128 KiB case exceed the
  64 KiB shader limit. `uint4 v[ceil(N/4)]`, indexed by dword/vector component,
  preserves the title's contiguous byte layout and the real 64 KiB bound.

The corrected fixture under the title's prefix produced the intended RED:
**3 failed, 1 passed** (`run-dirs/review-gates/t010/red-45eccc39-fixture-uint4.log`).
The three unaligned cases report `descriptor made: false` and zero-filled CBV
reads; the aligned control passes with the title's four dwords and the shader
sentinel. This is valid RED, not a host or fixture failure.

Required test environment for every later T010 gate:

```
WINEPREFIX=/home/manse/A.Projects/GTA6-Emulation/victory-proton-umu/pfx
WINEDLLOVERRIDES='d3dcompiler_47=n;d3d12=n;d3d12core=n;dxgi=n'
WINEDEBUG=-all MESA_VK_DEVICE_SELECT=1002:747e DRI_PRIME=1
VKD3D_CONFIG=ignore_shared_fence
MESA_SHADER_CACHE_DIR=/home/manse/A.Projects/GTA6-Emulation/mesa-cache
```

No production line changed during these fixture corrections.

## Production fix (landed after RED)

Three files, one behaviour: a constant buffer view off the host's 256 bytes
shows an exact 256-aligned copy of its own bytes instead of a null slot.

1. **`crate::shadow::exact_filled`** (`shadow.rs`, next to `exact`): `exact`
   is now the shared body with a `fill` flag. `exact_filled(address, len)`
   reads the title memory `[address, address + len)` into the copy's own
   mapping as the copy is made (`crate::host::read_into`, whose success/failure
   result is the separately registered F2 issue), so the descriptor is readable
   by the next draw before any list has run. A copy already kept is filled
   unless its range has pending or card-owned shader writes; such a busy copy
   is returned untouched so its flight's copy-back can publish the shader
   bytes. The cache, the 256-entry cap, the (start, bytes) key and the COM
   reference that keeps a copy a descriptor shows (`references(&buffer) > 1`)
   are `exact`'s, unchanged.

2. **`make_twinned`, `View::Constant`, unaligned** (`descriptor/host.rs`):
   where the arm returned `None` and warned, it now asks for
   `bytes = min(constant_bytes(size), shadow.left(address)) & !3` (≤ 64 KiB,
   the most a shader can index), gets `exact_filled(address, bytes)`, and
   makes the CBV at `copy.gpu(address)` — the copy's start, 64 KiB-aligned —
   with `SizeInBytes = bytes.next_multiple_of(256)`, the copy's own
   allocation. The twin slot (a constant's raw twin is the same view) gets the
   same descriptor. `Kept` holds the copy's buffer, so the slot keeps it alive.
   The warn-and-null path stays for the one case left: no copy could be had
   (no device, or `bytes == 0`), and it counts itself.

3. **`buffer_copy`** (`descriptor/host.rs`) answers for a rescued constant:
   the copy the slot shows and the title range it holds (`address`, `bytes`),
   so `heap_buffer_pass`'s `look` (and `readable`) bring it up to date with
   the same machinery as every other buffer view — a title that refills a ring
   position behind an unchanged descriptor is read as it is now. Aligned
   constants still answer nothing here; their path is unchanged.

4. **Counters and the line** (`port_cbv.rs`): `rescued(bytes)` and
   `still_null()`, and `log` prints, per frame and only when either moved:

   ```
   constant buffer views off the host's 256 bytes per frame: N rescued with
   an exact aligned copy (M KB of view bytes), K left null
   ```

   before its port-5 clause and whether the port is on or off, because this is
   the default path's number. The byte count is the views' justified ranges,
   not actual copy operations or the 256-rounded allocation.

Cost: one `exact` cache lookup per unaligned make, and a fill of at most
64 KiB on each non-busy make, including a cache hit. A hit with pending or
card-owned shader writes skips the fill. Nothing on the aligned path;
renderer port 5 untouched (`constant_twinned`, `constant_raw_at`, and the
`on()` branch are as they were).

Expected GREEN with the same four tests and the environment above: **4
passed, 0 failed** — the three unaligned cases now report
`descriptor made: true`, a copy that is not the shadow's, its first 16 bytes
equal to the title's, and the device reading those bytes; the aligned control
reports `descriptor made: true` on the `shadow.buffer` it showed before.

## Orchestrator GREEN and baseline comparison

Focused host-backed GREEN at `97ad002a`: **4 passed, 0 failed**. Every
unaligned case reports `descriptor made: true` and reads the expected title
bytes on the device, including the last indexable dword of the 128 KiB request;
the aligned control remains correct (`green-97ad002a.log`).

The full prefixed gate was compared with the pre-production test-only tree,
not treated as a standalone green number:

- base `63785927`: 540 passed, 6 failed, 42 ignored;
- production `97ad002a`: 543 passed, 3 failed, 42 ignored.

The production fixed the three intended CBV failures and introduced no new
failure. The remaining three are identical on the test-only baseline:
`views_are_made_beside_the_heap_and_copied_in`,
`a_fresh_table_holds_the_half_views_past_its_range_starts`, and the
source-tree titlewrite check. Each also fails alone on that baseline under the
same prefixed runner. This is runner exposure outside T010, not evidence of a
production regression; the named baseline and logs are preserved for review.

Independent verification and a runtime request remain before merge.
