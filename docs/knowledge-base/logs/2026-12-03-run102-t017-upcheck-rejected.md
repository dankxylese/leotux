# Run102: T017 correctness arm rejected by upcheck

## Candidate and generic result

Run102-t017-verify used the pre-greenlit, twice-reviewed candidate
`6d79d010b7d4db2333c6aaa7a244f2ed3c258bf0`, preserved as
`run-dirs/leotux-t017/candidate-victory-6d79d010.exe`, SHA-256
`c4ea54156d45eba86b12784f59a7f51422b4650e9ecbb83c26d5c13700a4a249`.
Conditions: `run-dirs/leotux-t017/conditions-6d79d010.txt`. Unit:
`gta6-leotux-run102-t017-verify.service`; invocation
`e8896d9d252f46fbbab96169dfa303de`.

The candidate omits T039-T042 and is production-identical to reviewed base
80e4674d. Generation walk, refresh epochs, rate-1 verification, off-lock
protection and UPCOPY_CHECK were active; FETCH_CHECK was off. Eight fault books
were preserved as `run102-fault-book.0.bin` through `.7.bin`.

The generic tracker records valid-world-run with seven world samples, clean
shutdown, zero unhandled faults, zero whole-span or collection disagreements and
zero descriptor-record loss warnings. systemctl reports status 0 and
Result=success after 5min 58.427s wall. Records: `run-dirs/performance.jsonl`
and `performance.csv`. The tracker does not count upcheck mismatches, so this
label is not the T017 acceptance verdict.

## Required upcheck gate: REJECTED

The run's required upcheck audit rejects correctness. There are 31 nonzero
upcheck lines. The first is at 14:33:25.981167Z (frame 6743):

- 2816 pieces (170320 KB) sent again in 52 buffers; 9 put an older value over
  4399 words the card had written.
- At 14:33:26.102542Z, the rest check reports 102 copies / 1019 MB with
  1,678,875 words in 365 pieces differing from the CPU side.

Later lines reach 714318 older words and 29,393,925 differing words in 2604
pieces. Earlier thousands of frames had zero older words and zero stale copies.
`watch::lost` and `epoch_compare` remain absent. The owner observed 0-4 FPS and
hanging; the diagnostic median is 0.300 FPS and mean 1.143 FPS. This is not a
T006 timing result. Upcheck performed large rest checks and re-uploads, but no
cause is assigned from that observation alone.

Run103 and run104 are HELD. There is no KEEP/REVERT or FPS claim and no later
runtime launch until the failure is root-caused. Two read-only investigation
reports: `leonida-reviews/run102-upcheck-semantics.md` and
`leonida-reviews/run102-generation-dig.md`.

The existing deterministic fixture
`host::upcheck::tests::a_result_caught_in_between_is_put_right` was then run
centrally with `VICTORY_UPCOPY_CHECK=1` and FETCH_CHECK off versus on. Off
exited 101: 12 of 12 results were wrong in title memory, with pieces
checked/suspect/put right `[0,0,0]`. On passed: 0 of 12 wrong, with
`[24,12,12]`. Logs: `run-dirs/review-gates/run102/caught-between-fetch-{0,1}.log`.
This convicts a mid-flight fetch/landing class rather than T006's collector.
Upcheck's remaining blind spots and the at-rest counter's direction limits are
still explicit; no source fix is authorized by the fixture alone.

Run105-t017-fetchcheck was then REJECTED by independent review. Run102 used
stage 2 with RELAY_COPY unset, so the torn check was never constructed; the
proposed RELAY=1 and RELAY_COPY=1 would change configuration and create then
repair a different mechanism. The flat zero-upcheck gate and fault-book windows
were invalid too. Its conditions file is marked DO NOT LAUNCH. Review:
`run-dirs/fleet/run105-review.md`. The producer remains unidentified and T006
is acquitted only in the observed population. A new stratified instrument and
population design, another review and a separate owner green light are needed.

## Pending game-run tests

Every corrected/new candidate and every later arm needs its own explicit owner
green light immediately before launch, unless separately pre-authorized.

- **T017 run103-t017-candidate / run104-t017-control:** same preserved candidate
  `6d79d010` and SHA above; conditions `conditions-6d79d010.txt`. Both are
  blocked by run102's upcheck rejection. Run103 would use generation on and
  run104 generation off, both with verification/upcheck/FETCH_CHECK off. Their
  next gate is root cause plus a corrected/reviewed correctness arm; each later
  launch needs fresh approval.
- **T038:** candidate `421b2449ea923f3c6edc769c46c893af951aa68a`,
  `run-dirs/leotux-t038/candidate-victory-421b2449.exe`, SHA-256
  `ac4847726c939b02836a2fa9412a143540e303b4b6556cbc083b9b9739d02406`;
  conditions `run-dirs/leotux-t038/conditions-421b2449.txt`. Needs clean world
  engagement, zero faults/upcopy/whole-span/collection/descriptor failures and
  non-zero FETCH_CHECK engagement. Diagnostics only; blocked by T017 and needs
  explicit approval when free.
- **T011 control:** `c5694f53ae721ecf907328215cf6819c1bfd5978`,
  `run-dirs/leotux-t017/candidate-victory-c5694f53.exe`, SHA-256
  `7e00e02d4f94ed3c018df763045166542fb181629bcf712e2185d95ad57ea395`.
  **T011 index:** `dde5b8d9fff53b531b8e2d46aed454d27a587cf2`,
  `run-dirs/leotux-t011/candidate-victory-dde5b8d9.exe`, SHA-256
  `9e087f3accaf55dc93b84ec246f2659400774b449fadb13372dbd644ac584c28`.
  Conditions `run-dirs/leotux-t011/conditions-dde5b8d9.txt`. Both use generation
  walk on, epoch verification off and FETCH_CHECK=0. Run control then index after
  T038; require clean world engagement, zero faults/upcheck
  mismatches/descriptor losses, mechanism engagement and copied parity before
  matched timing. Each arm needs its own green light.
- **T010:** candidate `3a42f6f11b73ea1b843d7100414145a8d56a4699`,
  `run-dirs/leotux-t010/candidate-victory-3a42f6f1.exe`, SHA-256
  `6545ed099525afa243610a97ab6e74fc7e00d02ca53d11af3bccb8a212c83030`;
  conditions `run-dirs/leotux-t010/conditions-3a42f6f1.txt`. Needs clean world
  engagement, zero faults/disagreements/descriptor losses and rescued > 0. Zero
  rescued is inconclusive. Blocked behind T038/T011; explicit approval required.
