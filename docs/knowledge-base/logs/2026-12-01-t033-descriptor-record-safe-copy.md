# T033: descriptor record stores on guarded heaps

## Run90b audit and correction

T017's replacement correctness run did not reach a valid scene. Its 602 FPS
samples all stayed below 500 draws (maximum 13), and the 174 MiB target was
almost idle compared with run89. The rate-1 verifier engaged with zero
disagreements, but that is not correctness evidence for the required world
workload.

The earlier status-0 statement was a systemd-run start acknowledgement, not a
run result. Journal evidence for the same invocation records a first-chance
write AV at `victory.exe+0x7cf825`, then the unhandled report and exit status
5 after 51m33s. No clean candidate or control timing arm was launched.

Reports and the frame-budget output are outside Git at
`run-dirs/leotux-t017/run90b-verify-{audit,budget}.json`. The gta6btw skill now
requires journal evidence before recording any run's exit status.

## Root cause

Disassembly proves the fault is `descriptor::record` writing `[vVIE, i,
generation] into a title descriptor heap slot. The destination is watch-tracked
and read-only at first chance. This is the remaining caller-side case of
run82's raw-host-write family: `copy_simple` had been converted to
`titlewrite::put`, but `record`, `create_rtv` and `create_dsv` still used raw
stores. T006/T022 are not implicated.

## Fix

At e28bb75b, Windows view and target/depth records go through the existing
registered `titlewrite::put`. A view record is mirrored only after a complete
write; every refusal goes through `watch::lost`. DSV now writes one DSV-tagged
record rather than calling RTV and then overwriting the tag. Non-Windows keeps
the original store behavior. No guard, journal, host-heap or titlewrite change
was needed.

The focused fixture was corrected after its first writable control exposed a
post-release heap dereference; that setup failure was excluded from RED. At
e2a49526, all three writable controls passed and each read-only case
independently exited 5 at the intended production store. After the fix, all
six tests pass both with the registered copy and `VICTORY_SAFE_COPY=0`.

## Timeline gate compatibility

The new test layout exposed a separate Wine dbghelp failure: the original
28,219-byte timeline test function, with 7,720 inline-site records, no longer
resolved to a name. The tests-only tree reproduced it while master passed, so
T033 production was not the cause. A clean rebuild did not help. At e31df3d3,
small `#[inline(never)]` wait helpers keep the captured-stack symbol assertion
mandatory without relying on that oversized function record. The isolated test
then passed.

## Gates and reviews

Full serial Windows/diagnostics gate at e31df3d3: 598 passed, 42 ignored, and
only the pre-existing `census::tests::guarded_pages_count_each_touch_once_and_let_it_go_on`
failure, whose `(0,1,1,0)` versus `(1,1,1,0)` assertion also reproduces alone.
Two fresh-context verification passes followed. Their notes are incorporated:
T017 must count unhandled faults and descriptor `watch::lost` warnings, since
the focused fixtures prove the untracked read-only path while the tracked
half-open path is established by code inspection and the run82 precedent.

Final review commit: 74e954d2. T033 closes as a correctness fix, not an FPS
claim. The two timed arms must use the same binary and unchanged conditions.

## Merged result

Master fast-forwarded through c5694f53 with no merge conflict. Its first full
serial rerun had the known census failure plus one timing-sensitive watch
stress assertion (`142433` not after `142436`). That watch test passed alone,
then passed 10/10 isolated repetitions with all three engagement assertions
held; the next merged full serial rerun returned to 598 passed, 42 ignored and
only census failed. Keep the watch failure visible if it recurs, but the two
full-suite comparisons and isolated controls do not implicate T033.

Fresh candidate:
`run-dirs/leotux-t017/candidate-victory-c5694f53.exe`, SHA-256
`7e00e02d4f94ed3c018df763045166542fb181629bcf712e2185d95ad57ea395`.
The build log and new environment/conditions records are outside Git alongside
it. Planned runs are run91-verify (correctness only), run92-candidate and
run93-control. No run was launched after T033; each requires the user's new
explicit green light.
