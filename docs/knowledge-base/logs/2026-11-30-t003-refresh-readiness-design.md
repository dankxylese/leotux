# T003: refresh wait edges and readiness design

T003 is closed as a design-only ticket. No production code changed and no game
was launched for it. Run88 tested the already-merged T002/T019 work, not this
branch.

The selected path is `Batch::refresh_ahead` -> `Shadow::update`, currently waited
as one whole spread at `refreshing.end()` before the deferred steps. Run84's
shared counter gives a 24.5 ms median upper bound for that barrier; it also
contains the snapshot spread, so T004 must split it before claiming a saving.

The design in `docs/knowledge-base/t003-refresh-readiness.md` specifies:

- per-run publication as a monotone watermark, but whole-copy consumption: no
  caller may update, declare, snapshot or submit a copy until its whole plan
  slot has joined;
- a dedicated long-lived `victory-plan` worker, separate from the snapshot
  worker, so the old barrier is not merely moved to `snapping.end()`;
- a per-copy `pending_epoch`; any movement refuses the claim and the ordinary
  plain `Shadow::update` recomputes the live declared set and brings in landed
  title bytes, rather than validating against a set that has already forgotten
  the departure;
- resolution before `flush_all` takes `watch::read()`, one `Shadow::update` per
  copy process-wide, void only when paired with a join, and fail-closed worker
  and panic handling;
- deterministic independent-range, departure, mapping-change, destruction,
  journal-order, worker-death and snapshot-overlap tests, plus counters for
  occupancy, remaining work, claims and refusals.

Independent review rejected three successive drafts for real ownership,
stale-read, double-update and queue-serialization defects. The fourth passed at
5675438e. Its remaining precision notes were folded into the design during
integration: voiding does not cancel running work, a popped plan remains
outstanding, the whole worker body needs a failure guard, dead-copy epochs may
move, and nested refresh spreads rely on one-update-per-copy rather than an
incorrect claim that no job blocks.

There is no performance forecast. The 24.5 ms upper bound, plan occupancy,
remaining work at first use and refusal rates require the specified T004
counters. T004 is now unblocked; T005 is next in the existing queue order.
