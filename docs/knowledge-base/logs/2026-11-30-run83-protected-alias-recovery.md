# Run83: protected aliases must prove a fault view's guard

## Runtime evidence

Run83 had the best first half reported so far. A scene change produced a large
frame-time spike, recovery, and then an immediate crash at the original title
write site `victory-image-b99f876b74d4a77f.dll+0x4e9b4e2`, writing
`0x8a4bffe8` while read-only. The last mapping change was 26.6 ms before the
fault. The null-probe guard did not fire. The new host descriptor path reported
one `watch::lost("descriptor copy")` without crashing, so the run82 failure did
not recur.

This is the original run76 title-guard family, not a host memcpy or null-deref
crash. The scene-change performance spike is a separate workload question; the
crash gate is the read-only title store.

## Missing state and fix

The default is `VICTORY_OPEN_ONE_VIEW=1`: ordinary faults open only the view
being written. A view made read-only through a protected physical alias can
lack its own `PROTECTED` bit, shard entry, desynchronization record, and
`aliased` bookkeeping. The old candidate set then contained nothing, and the
title's write was declined as if the title itself had made the page read-only.

`6ab6f809` uses the physical-page census for title faults whose own block is
not protected. A protected alias proves that the page is guarded and admits the
fault view to the give-back. One-view mode opens only that view; all-view mode
keeps its existing behavior. Kernel/copy opens are unchanged, and no protected
alias means no new open, preserving the title-owned and foreign read-only
negative controls.

A `desynced` record on the fault block excludes this shortcut and leaves the
fault to the established all-view recovery path. The first full gate caught two
all-view regressions without that exclusion; both are green after it.

Review then required proper alias serialization. `d89b849f` hoists the census
before step selection, takes `ViewsStep` whenever the fault page has aliases,
and reuses that census throughout the open. One-view proof requires a protected
shard ENTRY, not the bit set before a protection call. Candidate/proof groups
share one shard pass, and the in-range fault counts as opened for journaling
and metrics. The regression now runs in both configured view modes.

## Regression and gates

The regression removes the fault view's entry, bit, journal, and alias
bookkeeping while leaving its real protection read-only and another physical
alias protected. Before the fix the fault is not noted or opened. After it:

- the in-range fault's open count is one;
- the fault is noted and its view becomes writable;
- the protected alias remains read-only in one-view mode and is opened in
  all-view mode.

Negative controls cover title-owned read-only pages, no-view memory, two-view
refusal, open-count semantics, kernel memory, foreign sections, and the
ordinary no-query give-back.

- `victory-gpu --lib`, serial: 517 passed, 0 failed, 41 ignored.
- Diagnostics `victory` build: green.
- Run83 artifacts: `run-dirs/leotux-run83/` in the parent project.

Independent re-review passed `d89b849f` with no blockers. Its remaining
hardening suggestions are in `72dce458`: no panic-shaped `expect`, no global
step for a census containing only the fault view, and no double open/count if a
future caller supplies a multi-segment fault range. The full gate and
diagnostics build were rerun after those changes.

Run84 validated `72dce458` in gameplay. It reached the same point where the
user ends the other stable runs and was then closed normally: unit result
`success`, exit status 0, no unhandled exception, and no descriptor-copy loss.
The user judged performance at the best-run level, perhaps more stable, with no
major improvement. Treat this as a correctness/stability fix at performance
parity, not a new performance win. Artifacts and the saved unit journal are in
`run-dirs/leotux-run84/`.
