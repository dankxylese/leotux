# The P-probe: kernel dirty bits for title memory (`PAGEMAP_SCAN` on ordinary pages)

The layer's write-guards make title memory read-only and catch the write fault, and each
refresh makes the blocks it read read-only again: some 445 `VirtualProtect` calls (827 blocks)
and 318 fault-opens a frame, ~32 ms of a ~72 ms frame. The kernel is said to track a written
bit on **every** page for free, so the question this probe asks is whether `PAGEMAP_SCAN` —
the ioctl Proton's write-watch already uses under Wine (`pagemap.rs`) — answers "was this
ordinary page written since I last asked, and reset it" for memory the runtime never made
`MEM_WRITE_WATCH`: private `VirtualAlloc` memory and a `SEC_COMMIT` section's view, which is
what the title's blocks are.

**Answer: it does not, and the design's premise is not in this kernel.** Two independent
facts, both measured here:

1. **`PAGE_IS_WRITTEN` is never set for ordinary memory.** The kernel documents the category
   as *"the page has been written to from the time it was write protected"* — it is the
   write-watch (`uffd-wp`) state, not the hardware dirty bit. On a private or section page
   that is plainly writable and plainly written, the ioctl reports nothing, before or after a
   store, before or after a reset. Asking with `PM_SCAN_CHECK_WPASYNC` is refused with
   `EPERM` (no page in the range is write-protect-async-enabled), and `PM_SCAN_WP_MATCHING`
   passes over those pages in silence: for ordinary memory there is no page state to write
   protect, so the "reset" has nothing to do.
2. **The one per-page written bit this kernel does report for ordinary memory is
   `PAGE_IS_SOFT_DIRTY`,** and it is free to set (a store costs ~0.7 µs, a kernel
   write-protect fault, no Wine, no userspace round trip) and exact to the 4 KiB page, on
   private memory and on a section's view alike. But its only reset, `clear_refs(4)`, is
   **process-wide**: 5.2 ms for 2 GiB here, and 9.6 ms per GiB when the pages are 4 KiB ones
   (a heap the guards split by 64 KiB protections is). For the title's 10+ GB that is 50-100 ms
   a frame — more than the 32 ms it would replace — and it cannot be asked for one range.

So the guards stay. The `PAGE_IS_WRITTEN` path is not a slower way to the same answer; it is
an answer about a state ordinary memory never enters.

## The probe

`apps/pagemap-probe` (workspace member): the same battery asked two ways — under the
launcher's Wine, where the ioctl can only be made through the native-call bridge, and
natively, where the ioctl is reachable at all. The memory kinds are Wine's own: private
`VirtualAlloc` memory (no `MEM_WRITE_WATCH`) and the view of a `SEC_COMMIT` section; natively,
`MAP_PRIVATE|MAP_ANONYMOUS` and a `memfd` `MAP_SHARED` (the same backing store a section has).

```sh
cd victory-7900xtx
# under the launcher's Wine, as the layer runs (no game is started):
cargo build --profile diag -p pagemap-probe --target x86_64-pc-windows-msvc
WINEPREFIX=/home/manse/A.Projects/GTA6-Emulation/victory-proton-umu/pfx \
WINE_HACK_NATIVE_SYSCALLS=1 VICTORY_LINUX_SYSCALLS=1 \
wine target/x86_64-pc-windows-msvc/diag/pagemap-probe.exe

# natively, which is where the ioctl can be asked on this host:
cargo run --profile diag -p pagemap-probe
```

The bridge check is made in a child process: a `syscall` Wine does not expect takes the
process down, and the parent must live to say so.

## The measurement (kernel 7.3.3-1-cachyos)

### Under the launcher's Wine: the ioctl is not reachable at all

```
native-call bridge: NOT AVAILABLE (no bridge: a native getpid came back as 3221225477
                    (0xc0000005), an NT status, not a process id)
== private VirtualAlloc memory (MEM_COMMIT, no MEM_WRITE_WATCH) at 0x6e0000, 1024 KiB
   1. the ioctl answers for ordinary memory      : NO, errno 25 (ENOTTY)
   ...
== a SEC_COMMIT section's view (the title's kind of memory) at 0x7e0000, 1024 KiB
   1. the ioctl answers for ordinary memory      : NO, errno 25 (ENOTTY)
```

`/usr/bin/wine` 11.21 is the distro build: it has no `WINE_HACK_NATIVE_SYSCALLS` (Proton's
syscall-user-dispatch widening) and no string of that name in its binaries. The stub at
0x7001_0000_0000 runs, and its `syscall` faults (STATUS_ACCESS_VIOLATION comes back in `rax`),
so `victory-gpu`'s `wine::native()` fails its self-test exactly as designed. Two consequences:

- the probes' questions can only be answered natively on this host (below), and
- **the layer's existing `VICTORY_LINUX_SCAN` path is inert under `run-victory-direct.sh`**:
  the launcher sets no `WINE_HACK_NATIVE_SYSCALLS`, so `pagemap::written` returns `None` and
  the hot-block/views kernel askings fall back to Wine's own `GetWriteWatch`. Any measurement
  taken through that launcher that is read as "the kernel's askings" is not one.

### Natively: `PAGE_IS_WRITTEN` on ordinary memory (the design's premise)

```
== private anonymous memory ... at 0x…, 1024 KiB
   1. the ioctl answers for ordinary memory      : YES, 256 page(s) present, 1 region(s)
      what the kernel says of it                 : present, soft-dirty
   2. PAGE_IS_WRITTEN set by a CPU store         : NO, none (before the store: none)
      asked again with no reset                  : none
   3a. reset by PM_SCAN_WP_MATCHING              : taken; written now none
       the same with PM_SCAN_CHECK_WPASYNC        : REFUSED, errno 1 (EPERM)
   3b. reset by read-only then writable again    : taken; written now none
   4. a second store after both resets           : written now none
   5. soft-dirty: reset by clear_refs(4)         : after the reset none, after one store 1 page(s) at page +5
      reset again, one more store                : 1 page(s) at page +6
```

The same eight lines, identical, for a `memfd` `MAP_SHARED` mapping (the section's backing
store) — `file, present, soft-dirty` in line 1's categories, and nothing else differing.

### Natively: what the two written bits cost

```
== the guards' unit: read-only and writable again (two calls)
   64 KiB blocks of private memory (64 pairs)     :  6.2 us per block
   64 KiB blocks of a memfd MAP_SHARED mapping    :  3.3 us per block
   the same 4 MiB in one call each way            :  0.046 ms

== costs, over 2048 MiB of private memory (524288 pages touched)
   one scan of the whole range, 512 pages written since the reset: 0.09 to 13.2 ms, 512 region(s)
   one scan per 64 KiB block (512 of them)          :  4.1 us per block
   clear_refs(4): the soft-dirty reset of everything (524288 pages): 0.15 to 5.2 ms
   a store in a page clean since the reset (1024 of them)  :  0.6-0.7 us each
   the same stores again                        :  0.008 us each
   clear_refs(4) with 4 KiB pages (MADV_NOHUGEPAGE): 9.58 ms per GiB
```

The spread is the page-table level, not noise: the same 2 GiB is walked as 1024
PMDs when khugepaged has collapsed it (0.09 ms to scan, 0.15 ms to reset) and as
524,288 PTEs when it is 4 KiB pages (13 ms, 5.2 ms) — and the fourth line says
which one the guards' memory is. A heap the guards split with 64 KiB
`VirtualProtect` calls cannot stay huge-page backed; Wine's own protection call
splits what is there. So the figure to carry to the title is **9.6 ms a GiB for
the reset**: 50-100 ms for its 10+ GB, every frame, against the 32 ms the
guards' churn costs.

Under Wine (the same 64 KiB `VirtualProtect` pairs, which needs no ioctl):

```
   64 KiB blocks of private memory (64 pairs)     :  4.71 us per block
   64 KiB blocks of a SEC_COMMIT section's view   :  5.19 us per block
```

(Those are a floor, not the guards' number: the probe's Wine process has a handful of
mappings, and Wine's protection calls walk its mapping list — the title's process has
hundreds of thousands, which is where the guards' ~138 µs a call comes from.)

Read together: reading the kernel's written bits is cheap, and for `PAGE_IS_SOFT_DIRTY` a
store is nearly free — but the bits cannot be reset per range, and resetting them
process-wide costs 50-100 ms for the title's memory. `PAGE_IS_WRITTEN` costs nothing because
it never says anything.

## The copy-safety question, answered for the design that would have been built

The guards' protection does double duty: it detects the title's writes *and* it keeps a block
still while a refresh reads it (a block is read-only from the asking that notes it clean
until the fault that opens it, so a copy either reads a block no one can be writing, or one
whose write is already in the journal).

A dirty bit cannot do the second job, and the ordering cannot be made safe with one
process-wide reset:

- **clear → scan → copy** loses every write that lands between a page's copy and the *next*
  frame's clear — for the title, most of a 72 ms frame.
- **scan → copy → clear** loses every write that lands between the scan and the clear on a
  page already scanned (the clear walks the whole range, so that window is milliseconds).
- **scan → copy → scan → copy, then clear** narrows it to the last scan-to-clear window and
  still loses writes there; `clear_refs` is not per-page, so the window cannot be closed.
- **never clear** makes the bit monotone: every page is dirty for good after its first write,
  and the copy reads everything every frame.

Only one write must be lost to be a bug, and the guard model's own one-frame race is not the
same thing: a write that lands after a block is made read-only *faults*, so it is caught in
the same frame or the next, and never silently dropped. A bit that is cleared by a
process-wide walk can drop it. That is the second, independent reason the guards stay.

## What would actually be worth trying (the coalescing: done below; the rest not done here)

The probe's numbers point at a different cost than the one the design assumed: a change of
protection is cheap **per call** and ruinous **per block**. 4 MiB coalesced both ways is
0.046 ms; the same 4 MiB as 64 KiB blocks is 6.2 µs × 64 = 0.4 ms. The guards' 827 blocks a
frame arrive as 445 calls — ~2 blocks a run — so their bill is calls, not bytes, and it is
Wine's mapping-list walk that makes a call 138 µs in the title's process. Coalescing the
cold blocks' runs across a shard (they are scattered by the allocator, not by need) is worth
measuring before any kernel bit is asked for.

### What the granularity was, and what coalescing it gave (`VICTORY_PROTECT_COALESCE`)

Counted from the guards' own frame lines of the last run in `LeoTux-logs/victory-trace.log`
(the 500 frames it ends with, an RX 7900 XTX): **436 blocks made read-only in 345 calls a
frame — 1.26 blocks a call** — with 20 opened in 20 calls (1.00 a call) and 21.3 ms a frame
of changing protections. The protection was effectively per block: the blocks a frame writes
are isolated in the views they lie in, so a "run" of blocks that follow one another is one
block.

What a call may not do is arrive late (the protection is the write detector), so the
coalescing is only between pieces of one `apply_runs` plan: blocks whose pages are read-only
by our hand already are passed over — their protection is what it is before the call and
after it — and a call of several pieces is asked for at the point of the asking that the
pieces' own calls are made at (`watch::protect_coalesce`, on by default; `=0` asks Windows
piece by piece, as before).

It is asked for **with the shard's lock held**, unlike the plan's single pieces, and that is
not an oversight of `VICTORY_PROTECT_OFFLOCK`: the call has to be atomic with the step that
would take back what it made read-only. A merged span is read-only already in its gaps, and a
title write that opened a gap block between an off-lock call and the give-back left the block
read-only with no `PROTECTED` bit and no `protected` entry — a page the fault handler declines
(`open_fault` opens only what is guarded), so the second write to a hot slot took the process
down (run70; run71 with the switch off was clean). Off-lock, that window is the call plus a
lock acquisition wide; under the lock nothing can open a block of the span until the call is
done, so there is nothing to give back and no window to widen.

Measured on one 4 MiB view (64 blocks) with nine scattered blocks written and the guard
asked again (`watch::tests::a_view_guarded_again_is_protected_in_as_few_calls_as_its_runs`,
under Wine, no title): **9 calls over 9 blocks with the switch off, 1 call over the 64 blocks
of the view with it on** (58 µs against 34 µs in the test's small process). A frame's calls
can only fall — a merge spans calls that were already made at the same point — and by how
much is what the new frame line says: `protections per frame, all threads: N VirtualProtect
calls over M blocks (M/N blocks a call), K of the blocks read-only already and passed over in
the calls of C coalesced runs`. The 9-to-1 above is the ceiling for a view whose gaps are all
ours; a frame's are broken where a block between two written ones is a hole, another asking's
to note, or left writable on purpose (hot).

The write to a block the call passes over has a test of its own, with the title's writer on
the gaps while the asking guards the view again and again
(`watch::tests::a_write_to_a_block_a_coalesced_call_passes_over_is_taken`): it is the second
write to a gap block, the one that finds the page read-only again, that the off-lock version
declined.

