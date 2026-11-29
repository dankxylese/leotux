# Run80–81: bounded guard work and the null-table probe

## Runtime sequence

- Run77 exposed the protection-coalescing regression: about 25 covered blocks per
  protection call and a proportional rise in protection time. Run78 disabled
  coalescing but also skipped warm-up; its early world frames had dozens of host
  pipelines being made, so geometry and early FPS were not steady-state evidence.
- Run79 restored warm-up with coalescing disabled and held the intro at 30 fps.
- Run80 used the guarded fixes in `c6c17e4b`: total merged protection span capped
  at eight blocks, ordinary `PROTECTED` give-backs avoid a region query, and the
  diagnostics give-back counter counts per-block successes. The user reported the
  best performance so far, about +1 fps. On exit, VIctory's own `rep movsb`
  faulted read-only and was then reported read-write while still declined.
- The all-view teardown case was separated into `Regions { all, any }`: a non-held
  alias with no committed title region is gone and is skipped; an owned read-only
  region still declines. A physical-unmap/census-retained regression covers it.
- Run81 felt slower to the user and crashed at title image `+0x6bb93`, reading
  `0x8` in `cmp [rcx],r8d`. This is a different crash from run80.

## Run80 versus run81 performance

A read-only comparison of world windows (draws/frame >= 500) found no established
regression. Run81 had 13.5% more draws and more copy/copy-back work. Its raw frame
time was about +7 ms, but the workload-normalized residual was +2.0 +/- 3.0 ms.
Protection cost per covered block was 53.4 us in run80 versus 53.2 us in run81;
protection time was about 43–45% of the frame in both. The eight-block cap did not
bind in these samples (about 1.6 blocks/call). No performance revert or further
cap tuning is justified by these runs.

## Null-table probe guard

Run81 first skipped the known null-chain load at title `+0x381f0`; 28 ms later it
reached the null-table probe. Disassembly at `0x14006bb80` shows the function
initializes `ax = 0xffff`, scans records of 0x70 bytes, and returns `0xffff` when
not found. Its caller at `0x1400b8ced` explicitly compares `ax` with `-1` and takes
a fallback, so not-found is an intended title path.

`ee94a31b` adds the separate `VICTORY_SKIP_NULL_PROBE` guard and
`NULL_PROBE_SKIPS` accounting. It does not widen the chain-load decoder and does
not skip the compare. It requires an AV read, near-null fault, registered title
image, all 0x25 function bytes through the not-found `ret`, and the exact observed
register state. It returns through the function's own `ret` with `ax = 0xffff`,
leaving the stack untouched. Negative controls and the shared per-site loop
breaker are covered by tests. `9769520b` pins the resume offset to the decoded
branch/ret bytes and checks preservation of the caller's registers.

`df44d8a7` closes the remap review's bit-only recovery gap. A refused regroup can
remove the shard entry before `unguard_blocks` runs; a remap in that interval used
to forget the remaining protection bit without making the page writable. Remap
notifications gather those blocks under their shard locks, clear the bit before
opening to force ownership revalidation, and open every view before dropping the
old census. `9fbd6a0c` preserves only newly created refusal records across that
cleanup, and only for owned regions still read-only. The success regression failed
at the stale-bit assertion; the refusal regression then failed at the erased-record
assertion before its fix and now completes a real handler write. Ordinary copy
opens do not gain a range scan. `aecbb4dd` makes old-record filtering uniform
across segments and evaluates ownership before census cleanup; the extra record
snapshot runs only when a bit-only recovery exists.

The final full GPU run initially hit the previously seen resting-view stress
failure. It passed in isolation and the complete rerun was green, matching the
established handling for that test.

## Gates and artifacts

- `victory-gpu --lib`, serial: 515 passed, 0 failed, 41 ignored.
- `victory-loader --lib`, serial: 79 passed, 0 failed.
- Diagnostics `victory` build: green after the guard and remap fixes.
- Run80 artifacts: `run-dirs/leotux-run80/` in the parent project.
- Run81 artifacts: `run-dirs/leotux-run81/` in the parent project.

The next game run is explicitly held for the user's green light. Runtime survival
of the new probe guard is not yet verified; do not merge or claim completion from
unit tests alone.
