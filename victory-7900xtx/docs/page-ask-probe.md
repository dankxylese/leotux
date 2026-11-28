# The page-ask probe: `QueryWorkingSetEx` for one page against `VirtualQuery`'s walk

El1xr answers its write faults with `K32QueryWorkingSetEx` for the one page the fault is at
(`watch/page_ask.rs`), and records what that was worth there: ~3,000 write faults a frame,
**12.8 ms/frame in the handler and 8,800 `VirtualQuery`/frame** (11.9 ms) before,
15.5-17.3 → 2.8-3.3 ms of title fault time after. The mechanism is a substitution: both calls
answer "what is the protection of the page at `at`", and only `VirtualQuery` has to walk to the
end of the run of alike pages around it to also report the run's length.

Whether that is worth anything here is a question about **the run length at the page a fault
asks about**, because the walk is bounded by the run. This probe measures both calls in the
shapes the guards' own faults leave behind, at run lengths from one page to a gigabyte, and
prints where they cross over.

**Answer: it does not transfer. My guarded fault path asks Windows nothing about what is there
(it is one `VirtualProtect`), and the queries that remain per fault are asked at one-page runs —
where `VirtualQuery` is the cheaper of the two.** The decision record is
`../../docs/knowledge-base/logs/2026-11-28-page-ask.md`.

## The probe

`apps/pageask-probe` (workspace member). Windows only — the two calls are Win32's — so it is
built for the Windows target and run under Wine; on Linux the crate says so and does nothing.

```sh
cd victory-7900xtx
cargo build --profile diag -p pageask-probe --target x86_64-pc-windows-msvc
WINEPREFIX=<a scratch prefix> wine target/x86_64-pc-windows-msvc/diag/pageask-probe.exe
```

It allocates and touches, so every page it asks about is in the working set:

1. 256 MiB private, the middle 64 MiB `PAGE_READONLY` — a long uniform run;
2. every other 64 KiB block read-only — a lone block, the shape of a guarded page, because
   `watch.rs`'s `BLOCK` is `PAGE`: the run around a guarded 4 KiB page is itself;
3. 64 MiB committed and never touched — outside the working set, the case the page ask must
   fall back on;
4. a 512 MiB pagefile-backed `SEC_COMMIT` view, which is what title memory is under Wine
   (`victory-hle` xmem takes `SEC_COMMIT` on `on_wine()`);
5. a 2 GiB private allocation with runs of alike protection of each size, asked at the run's
   start (the worst case for the walk);
6. one `VirtualProtect` of one 4 KiB page, read-only then writable, for scale.

Best of five rounds, 2,000 asks a round, `diag` build (release numbers are ~1.5-2x lower in
absolute terms and the same in shape).

## The numbers (Wine 11.21, RDNA4 host, one thread)

The shapes:

| shape | `VirtualQuery` | `K32QueryWorkingSetEx` |
|---|---|---|
| page in a lone 64 KiB read-only block (what a guarded page is) | **1178 ns** | 2734 ns |
| page in a 64 MiB read-only run, private | 2227 ns | 2640 ns |
| page in the read-write part of the same allocation (128 MiB run) | 4007 ns | 2587 ns |
| page in a 64 MiB read-only run, `SEC_COMMIT` view | 2195 ns | 2704 ns |
| page in the view's read-write part | 7520 ns | 2673 ns |
| committed, never touched (outside the working set) | 2773 ns | 2656 ns, `None` → fallback |
| one `VirtualProtect`, 4 KiB page (the pair) | — | 9318 ns, ~4.7 µs a call |

The run walk against run length, asked at the run's start:

| run of alike pages | `VirtualQuery` | `K32QueryWorkingSetEx` |
|---|---|---|
| 4 KiB (one guarded page) | 1229 ns | 2780 ns |
| 64 KiB | 1190 ns | 2645 ns |
| 1 MiB | 1269 ns | 2482 ns |
| 4 MiB | 1392 ns | 2758 ns |
| 64 MiB | 3231 ns | 2822 ns |
| 1 GiB | 32751 ns | 1991 ns |

Agreement over 128 pages of the section view, read-only and read-write: **128 agree, 0
disagree, 0 outside the working set**. The page ask is a correct substitute here — every page
the guards would ask about is resident, and its `Win32Protection` is the `VirtualQuery`
protection (Wine fills it from the same `vprot` byte, `get_win32_prot`). The one case it cannot
answer, a committed page never touched (or trimmed), it says so with `Valid` clear, which is
the fallback El1xr's nine lines already have.

## Why the walk is cheap here and dear on Windows

Under Wine `NtQueryVirtualMemory(MemoryBasicInformation)` walks the run through
`get_committed_size(view, base, ~0, ...)`
(`wine-patches/src/wine-11.21/dlls/ntdll/unix/virtual.c:5328`), a word-at-a-time scan of the
compact `vprot` byte table (`get_vprot_range_size`, `:859`) — 33 µs for a 1 GiB run, 1.2 µs for
one page. `get_working_set_ex` (`:5607`) is a per-page rbtree lookup plus one
`/proc/self/pagemap` `pread` (`fill_working_set_info`, `:5557`): a flat ~2.7 µs, one syscall,
whatever the address. On Windows the same walk is a page-table walk; my own note has one
`VirtualQuery` costing 8.8 ms in the title's 1.1 GB block
(`crates/victory-gpu/src/texture.rs:1740-1748`). So the El1xr numbers are a native-Windows story
about runs of hundreds of megabytes; Wine's are not, and this tree's fault path does not ask at
those runs anyway.
