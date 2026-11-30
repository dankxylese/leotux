# Run88: T002 engagement and T019 stability smoke

## Conditions and outcome

Run88 used the diagnostics build of master 0a921c66, normal Series X settings,
warm-up, and `VICTORY_GPU_ATTRIB=1`. T003 remained on its separate design branch.
The user completed the usual stopping point and reported that the run was okay,
with best-class average performance but a wider spread.

The title closed through its window. systemd reported `Result=success` and
`ExecMainStatus=0`. There were no device-removed, unhandled-exception, access-
violation, hang or wedged-device signatures. The one `refresh goes wide with its
own page notes held` error is the existing once-per-run guard also present in
runs 84, 85, 86 and 87.

Artifacts and generated budget reports are outside Git in
`run-dirs/leotux-run88/`.

## Frame distribution and comparability

World scope (`draws >= 500`):

| run | samples | median | p90 |
| --- | ---: | ---: | ---: |
| 84 | 16 | 74.9 ms | 89.0 ms |
| 87 | 15 | 71.9 ms | 83.4 ms |
| 88 | 15 | 73.9 ms | 92.9 ms |

Run88's median is between the two controls; its tail is 3.9 ms above run84 and
9.5 ms above run87. This supports the user's wider-spread observation.

Both comparisons are `inconclusive-workload`. Against run84/run87 respectively,
run88's submissions ratios are 0.724/0.763, title-copy ratios 0.706/0.670,
checked-MB ratios 0.913/0.927 and draw ratios 0.940/0.877. Therefore this is not
a performance regression, improvement, keep or revert verdict. Attribution was
enabled and no matched control ran with that instrumentation.

## T002 runtime engagement

All 135 attribution reports were read. In the last 30 reports:

| operation | median ms/frame | maximum ms/frame |
| --- | ---: | ---: |
| title lists | 28.250 | 39.840 |
| compares | 4.965 | 5.290 |
| preludes (copies/uploads) | 0.975 | 5.910 |
| steps/fills | 0.355 | 0.470 |
| other lists | 0.000 | 0.000 |

Every report had zero refused submissions, zero unread samples and zero flights
dropped with unread probes. This verifies real counter engagement and completes
T002's runtime smoke, without making an FPS claim from the instrumentation.

`between submissions` had a 48.625 ms median, but it explicitly includes idle
time and work on queues outside the measured roles. It is not a GPU-cost figure
and must not be added to the operation totals. Title windows reaching 39.840 ms
show variability in one large component, but this report does not assign the
frame tail's cause.

## T019 coverage

No remapped-range or page-written-range overflow recovery message occurred. The
journal-overflow path was not exercised at runtime. Its deterministic tests and
this normal-run stability smoke stand; there is no runtime engagement or visual
recovery claim.

## Saved reports

- `run88-budget.json`
- `run84-run88-budget.json`
- `run87-run88-budget.json`

Next performance comparisons need matched workload and, ideally, in-process
on/off attribution phases or a separate uninstrumented control under the same
conditions. T003 remains a design-only ticket until its independent re-review
passes.
