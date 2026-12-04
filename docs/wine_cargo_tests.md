# The `victory-7900xtx` suite under Wine: the prefixed gate

The crate's Windows-target tests (the D3D12 guard, descriptor and host-copy tests) run on Linux: the
test binary is a PE, and the kernel's PE binfmt handler executes it under Wine, so cargo needs no
runner. What the run needs is a **device**, and the prefix decides whether one exists.

Measured 2026-12-04 on merged master (`f58f2b65`) and the lanes above it:

| prefix | `d3d12core.dll` | device | full serial |
|---|---|---|---|
| none, or `leonida-wine` | 49,424 B — Wine 11.21's own | not made | 627 passed, **11 failed**, 43 ignored |
| `victory-proton/pfx` | ~5.9 MB — vkd3d-proton | made | 635 passed, **2 failed**, 43 ignored |
| `victory-proton-umu/pfx` | ~5.9 MB — vkd3d-proton | made | CBV tests fail at `CreateRootSignature` (`E_FAIL`), plus source-tree exposure failures |

The 11 of the unprefixed run are the recorded T010 no-device set
(`descriptor::host::cbv_alignment_tests::*` and `shadow::exact_fill_tests::*`, each panicking
"no host D3D12 device was made"). That is not a regression, and it cannot clear a device test. The two
of the prefixed run are the established runner-exposure pair:
`descriptor::host::tests::views_are_made_beside_the_heap_and_copied_in` and
`descriptor::tests::a_fresh_table_holds_the_half_views_past_its_range_starts`. Anything else is new.

Working command, from `victory-7900xtx/`:

```sh
WINEPREFIX=/home/manse/A.Projects/GTA6-Emulation/victory-proton/pfx \
WINEDLLOVERRIDES='d3d12,d3d12core=n' WINEDEBUG=-all \
MESA_VK_DEVICE_SELECT=1002:747e DRI_PRIME=1 VKD3D_CONFIG=ignore_shared_fence \
MESA_SHADER_CACHE_DIR=/home/manse/A.Projects/GTA6-Emulation/mesa-cache \
CARGO_BUILD_JOBS=2 nice -n 19 cargo test --profile diag -p victory-gpu --lib --locked \
  --target x86_64-pc-windows-msvc -- --test-threads=1
```

The device-selection variables matter: without `MESA_VK_DEVICE_SELECT` the prefix can be given the
wrong adapter. `WINEDLLOVERRIDES` prefers the prefix's native vkd3d-proton pair over Wine's builtin.

A focused gate is the same command with a filter, and a `--features diagnostics` module (the card
census, the ledger) is compiled out of the default build — its tests run only with the feature on:

```sh
cargo test -p victory-gpu --lib cardcensus --features diagnostics \
  --target x86_64-pc-windows-msvc --profile diag --locked
```

Do not judge a lane by the unprefixed run alone: it moves with the device, not with the diff. Record
the prefix and the exact counts with every gate, as `run-dirs/review-gates/gate-environment.md` does
(outside Git).
