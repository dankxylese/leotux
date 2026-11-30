# Six-fork scout: verified candidates for the active AMD tree

Scope: ByBogdy/victory-bogdy, NVIctory, MoisesVI, VIctory-reloaded,
RAZDA4A-XEN, and victory-amd. Every retained comparison was rechecked against
`victory-7900xtx`, the renderer run84 actually used. An initial comparison
against the inactive `victory/` renderer was discarded in full.

This was a read-only scout. No production code, build, test, or game run was
performed for it. Self-reported FPS is not treated as evidence.

## Local evidence from run84

The existing trace provides the priorities:

- one `constant buffer not 256-byte aligned on the host` warning, at
  `0xdce38cbb0`;
- recurring `placed unordered texture view not mirrored` warnings, with the
  sampled records carrying `address=0x0`;
- last-30-sample medians: 9.75 ms putting title bytes under flights' writes,
  4.5 ms for copies in the card's memory, and 3.25 ms planning card steps.
  The planning figure is the whole stage, not a promised saving from removing
  its duplicate plan.

## Ranked candidates

### 1. Rescue CBVs whose host address is not 256-byte aligned

NVIctory uses an exact aligned host copy when `shadow.gpu(address) % 256 != 0`
instead of returning a null CBV.[7] Our active descriptor builder still warns
and returns `None`; run84 reached that branch once.

This is vendor-neutral correctness: PC D3D12 requires the 256-byte alignment
that the console does not. The change is small and our `shadow::exact` already
exists. Gate it with a deterministic descriptor test proving an aligned,
non-null view with the correct bytes, plus rescued/still-null counters. Bound
copy cost if the runtime counter shows this is more than a rare rescue.

### 2. Range-index CARDED for `send_copied`

VIctory-reloaded keeps range information with carded shadows and prefilters
`send_copied` to overlapping copies.[8] Our active `send_copied` upgrades every
entry returned by `carded_copies()` and then rejects non-overlaps one by one;
the file documents roughly 3,450 entries in the first scene. Run84's related
submit-lane cost was 4.5 ms median in the last 30 samples.

This is the best small native-FPS candidate. It does not change the write
model, but needs overlap, multi-shadow, pending-write, and no-missed-update
tests, plus an upchecked runtime A/B. Our earlier CARD_TOUCHED neutral result
does not close this path: that experiment targeted `card_dirty`, not this
`send_copied` walk.

### 3. Remove the diagnostics-only duplicate card plan

Our `take_steps` can call `plan()` a second time only to decide whether to
increment `port_rt::BY_ORDER`. VIctory-reloaded carries a plan-once variant.[14]
Run84's whole planning stage cost 3.25 ms median in the last 30 samples, but
only the subset with placed work and ordered planning can pay the duplicate.

Reuse the first result or otherwise avoid the second plan without losing the
diagnostic's meaning. This is diagnostics-build performance, not a claim about
a release without that instrumentation. Measure the actual second-plan count
and time before claiming a fraction of the 3.25 ms.

### 4. Instrument masked uploads before considering the larger port

VIctory-reloaded's masked upload path stores title words under in-flight
writes through a card pass.[13] The corresponding active submit-lane term was
9.75 ms median in run84's last 30 samples, the largest of these candidates.

The size makes it worth measuring, not blindly porting: first count word runs,
bytes, and how often the path engages. It needs a new module, GPU pass, and
strict guard-lock/flight ordering. A medium-risk port follows only if those
counters show enough eligible work.

### 5. Microbenchmark AVX2 `merge_piece`

NVIctory has a 32-byte-chunk AVX2 merge with scalar-equivalence tests.[9] Our
active merge is still the scalar byte loop. The transform should be
bit-identical, so this is deterministic and reversible, but its value depends
on how many bytes this call site actually merges. Keep feature detection out
of the hot loop and require a local microbenchmark before a runtime slot.

### 6. Probe cross-queue fetch/write overlap before porting fetchguard

victory-amd's fetchguard diverts or orders copy-queue fetches against
drawing-queue writes of the same card copies.[12] Our validated launcher uses
`VICTORY_RELAY=2` and `VICTORY_RELAY_COPY=1`; the active tree has torn-fetch
detection/retry but no file with this guard's name.

The next step is the existing `VICTORY_FETCH_CHECK=1` probe in an approved run,
not an immediate port. Non-zero mid-flight catches justify a detailed ordering
review; zero over a full run leaves the hazard unobserved. Any guard must avoid
introducing a fence wait that costs more than the demonstrated problem.

### 7. Do not blind-port placed-UAV mirroring

NVIctory mirrors placed UAV texture views by adding ALLOW_UNORDERED_ACCESS.[7]
Our null warnings are real, but sampled run84 records have address zero. First
identify the address source and prove these views are bound with a meaningful
resource. Otherwise the same patch can create a host texture unrelated to the
intended title memory.

## Rejected or deferred paths

- victory-amd's initially nominated texback, WC_NO_BACK, batched indirect
  clamps, descriptor slot locks/DynamicBits, and port_descriptors are all
  already present in the active tree; several active implementations are
  larger and carry additional Wine fixes.[6]
- ByBogdy yielded no verified renderer delta against the active tree. Its
  adaptive-resolution controller is a product/fidelity policy, not an AMD
  renderer fix.[1]
- RAZDA4A-XEN's inspected tree contains binaries and support files but no
  Rust/C/C++/HLSL source, so its WAVE.json mechanisms cannot be code-reviewed
  or ported responsibly.[11]
- MoisesVI's real-budget bug is not constructible here: the active tree has no
  matching `VICTORY_VRAM_BUDGET_MB` cap and already reserves card-copy room.[10]
  Its 8 GB profile, DLSS/FG, static large-texture mip-drop, and RT aliasing are
  hardware or fidelity tradeoffs, not candidates for this 16 GB full-fidelity
  setup.[3]
- NVIctory's Wave32 work is dead code on our native Wave64 host; its monotonic
  clock dilation changes title timing, and its RTGI fault-drain path is not
  exercised by the current configuration.[2]
- Texture-admission pressure fallbacks, ownerless-view caps, RTV-format
  variants, and ClearUnorderedAccessView support remain probe-only. Each needs
  local refusal/growth/mismatch/call evidence before earning a change.

## Recommended order

Implement and gate the CBV rescue first because it is small and addresses an
observed correctness warning. Then prototype range-indexed `send_copied` with
correctness tests and a measured A/B. Evaluate plan-once from actual duplicate
counts, and instrument masked-upload eligibility in parallel. Keep fetchguard
and placed-UAV work at the probe stage.

## Sources

[1] https://github.com/ByBogdy/victory-bogdy — ByBogdy/victory-bogdy
[2] https://github.com/n-romanovich/NVIctory — n-romanovich/NVIctory
[3] https://github.com/moisessalescarvalho123456-create/MoisesVI — MoisesVI
[6] https://github.com/eikkapine/victory-amd — eikkapine/victory-amd
[7] https://github.com/n-romanovich/NVIctory/commit/52a9f7b3c7d1c4a85196ce46af572de800e4f28f — NVIctory descriptor alignment/UAV commit
[8] https://github.com/Biskwit/VIctory-reloaded/commit/18d69b1d59bf423a26a049e94c95de5623a6bc5e — VIctory-reloaded range-indexed CARDED commit
[9] https://github.com/n-romanovich/NVIctory/commit/1ec6102bc4f64edcfb99a72ebc0fdbb210978353 — NVIctory AVX2 merge commit
[10] https://github.com/moisessalescarvalho123456-create/MoisesVI/commit/3fd746565ff772371e77b22481aefe2af25de4d9 — MoisesVI real-budget gate commit
[11] https://github.com/crossducking/RAZDA4A-XEN/tree/02110f19d79b23f5890cfe6b3d92537de772cc7c — RAZDA4A-XEN inspected tree
[12] https://github.com/eikkapine/victory-amd/blob/2cf103c10a7ec983f980a07faacfeb90f34eca26/crates/victory-gpu/src/host/fetchguard.rs — victory-amd fetchguard
[13] https://github.com/Biskwit/VIctory-reloaded/blob/16e72c298ac0484ddc1871fb71714b1120ddf9f1/crates/victory-gpu/src/masked.rs — VIctory-reloaded masked uploads
[14] https://github.com/Biskwit/VIctory-reloaded/blob/16e72c298ac0484ddc1871fb71714b1120ddf9f1/crates/victory-gpu/src/host/card_steps.rs — VIctory-reloaded plan-once implementation
