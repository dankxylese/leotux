# Run82: host descriptor copies must be safe copies

## Crash and classification

Run82 did not fire the null-table probe guard. Two title threads concurrently
faulted in our own `victory.exe` `rep movsb`, both copying 0x20 bytes from
`0x8901de60` to `0x899e9fc0`. The destination was read-only at first chance and
read-write in the unhandled report. Wine resolved the caller as
`victory_gpu::descriptor::copy_simple` (`descriptor.rs:1898`) through
`apps/victory/src/memcpy.rs:98`.

This is the same host-copy family as run80, not run81's title null-table probe.

## Root cause

`titlewrite::put` used raw `std::ptr::copy` whenever `VICTORY_COPY_BESIDE` was
off (the default). That copy is not a registered `safecopy` site. A guarded
destination therefore entered the VEH as though it were a title store, including
all-view fail-closed handling, and a partially opened copy could become an
unhandled exception in our own process.

## Fix and regression

`6a77e389` changes the default non-overlapping host-copy path to the existing
registered `safecopy::copy`. `put` now returns whether all bytes were copied, and
`copy_simple` mirrors descriptors only on complete success. Overlapping ranges
keep `memmove` semantics; the forward safe-copy assembly is not used for them.
`d60cdd6c` closes the review's residual paths: exact range-overlap detection,
safe temporary-buffer memmove for true overlaps, a WriteProcessMemory fallback
when safe-copy is disabled, no raw-write exception for the title-import
copy-beside switch, failure reporting through `watch::lost`, and the Windows-only
mirror cfg gate. Same-page disjoint read-only and true-overlap content are covered
by the regression, which also passes with `VICTORY_SAFE_COPY=0`.

The regression first ran against the raw path with a read-only destination and a
different 32-byte source. It reproduced the actual process crash (Wine exit 5 in
`titlewrite::put`). With the safe-copy path it returns false without a crash;
after the destination is made writable it returns true and copies every byte.

The optional same-record comparison still requires readable ranges, as documented.
A multi-page copy that fails after a writable prefix can leave that prefix in title
memory; the observed 32-byte single-page crash could not partially write this way.

## Gates and remaining validation

- `victory-gpu --lib`, serial: 516 passed, 0 failed, 41 ignored.
- The focused regression also passed with `VICTORY_SAFE_COPY=0`.
- MSVC check and diagnostics `victory` build: green.
- Run82 artifacts: `run-dirs/leotux-run82/` in the parent project.

Both independent reviews passed, including the overlap/fallback follow-up. Runtime
validation is still required. No subsequent run is launched without the user's
explicit green light.
