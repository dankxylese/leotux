# T034: guard refusal evidence and diagnostic design

Read-only investigation completed. No production fix is justified yet: the
preserved run91 evidence narrows the refusal class but cannot select one
mechanism. The detailed scratch report is
`/home/manse/.hermes/cache/scratch/t034-guard-dig.md`; its load-bearing findings
are preserved here.

## What the evidence establishes

- The guards' VEH runs before the crash reporter. A first-chance read-only
  report therefore describes the page when the guards declined, not proof that
  they opened it. The later read-write report can be a later transition or
  mapping. Exactly one first-chance dispatch means there was no successful
  resume followed by another fault of the same store.
- The faulting 64 KiB block was not one Windows region. Give-back therefore
  required the per-region ownership walk in `regions_of`/`owned_region`, not
  `writable_one`'s one-region fast path.
- The useful handler exits at watch.rs:7119, :7248 and :7252 are silent. No
  fault-book window opened during the 123 s run, and no decline record exists.
- `regions_of` can skip an unowned committed region while preserving `all=true`.
  That is valid only if the region genuinely imposes no give-back. A decline
  needs the actual region map to distinguish a home page, foreign/title-owned
  protection, stale ownership proof and an alias that remains read-only.
- The off-lock branch at watch.rs:7188-7203 has a concrete refuse-and-forget
  candidate: if `make_writable` refuses, `writable_one` has already cleared
  PROTECTED, but this branch records no `desynced` state for the fallback.
  Run92's non-recurrence with OFFLOCK=0 is one sample, not proof of this path.

## Ranked hypotheses, not fixes

1. A host-home 4 KiB region overlaps the guarded block. Guarding accepts the
   block, while `home_stays_writable` makes that region permanently unownable
   to give-back. A region dump plus the home range decides this.
2. The off-lock refuse-and-forget hole above. A deterministic fixture must show
   whether a refused give-back leaves no recoverable record.
3. A committed region has PAGE_GUARD, NOACCESS, EXECUTE or another protection
   the guards must not change, so every-region give-back correctly refuses.
4. Mapping/regroup activity leaves stale ownership proof: base owner or the
   section census no longer covers the faulting region.
5. A genuine alias remains read-only, so all-view coherence correctly refuses.
   The decline's `elsewhere` state decides this from the other hypotheses.
6. A false-success half-open resume is excluded for run91 by the single
   first-chance dispatch, but remains a useful mutation target.

## Next diagnostic work

- Add a decline record at each silent exit with an exit ID and the relevant
  protected/clean/held/foreign/alias/desync/bit/in-flight state.
- Dump every VirtualQuery region of the block at the decline: bounds, state,
  type, protection, allocation base, base owner, view/home ownership and census
  coverage. Include `elsewhere` and each alias's guard state.
- Record the last opener and call site so the later read-write transition can
  be attributed rather than inferred. Enable the fault book from time zero (or
  use a rolling buffer) for any separately approved future diagnostic run.
- First deterministic guard test: a refused off-lock give-back must either
  restore writability or leave exact desynced provenance; a later write must
  not be declined for lack of that record. Existing foreign, title-owned and
  split-protection negative controls must remain green.
- Do not widen any title-store skip, weaken all-view coherence, or claim run91
  root cause before the region/state evidence exists. No runtime candidate or
  launch is authorized by this design.
