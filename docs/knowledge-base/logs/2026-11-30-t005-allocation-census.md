# T005: one-allocation write/guard census

T005 is closed as a read-only census. No production tracking changed and no new
run was launched for it. The full report is
`docs/knowledge-base/t005-allocation-census.md`.

The selected range is one 174 MiB MEM_MAPPED range key
(`0x88af0000+0xae00000` in run88; `0x89ac0000+0xae00000` in run84). Its measured
refresh cost is 6.43 ms/frame in run84 and 6.78 ms/frame in run88, over about
23.4 refreshes and 4,264 MB of declared span to copy 9.38 MB per frame. The
(address,len) key does not prove that only one host copy covers the range.

The first independent review rejected the draft's full-scan arithmetic. The
final report uses the actual sparse-walk counters: 20,541 block visits/frame in
run88 and 25,781 in run84 for all copies, with per-range-key visits still
unmeasured. It distinguishes start-region accounting artifacts, five-second
working-set unions, frame totals and per-range evidence rather than assigning
them to this allocation incorrectly. The focused re-review then passed.

The verdict is deliberately narrow:

- NO-GO for an exact-store journal replacing the guard cycle. Store decoding
  starts at the fault, physical-page views are not kernel-write-watchable, and
  the kernel dirty-bit route is closed.
- Directional GO only for an iterable dirty view over the existing journal,
  guards unchanged, with whole-run fail-closed fallback. Hot/open blocks must
  force a visit or dirty the run, and clearing must be conditional on the take
  epoch so a note landing between take and clear cannot be lost.

T021 was added as the next queue item. It will add per-(address,len)
visited/copied-block diagnostics and price a bit set versus a per-page
generation stamp against existing `block_last`/`untouched`, including per-note
fan-out across live copies and a fallback-rate sweep. T006 is renamed to an
allocation-local dirty-block view but remains unqueued until T021 returns GO.
Runtime engagement for T021 requires a fresh user green light; no FPS or saving
is forecast from the census.
