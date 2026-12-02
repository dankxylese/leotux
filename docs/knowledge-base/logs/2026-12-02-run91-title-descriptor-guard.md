# Run91: title descriptor store crashes in all-view guard recovery

## Measured result

The user reported 3-5 FPS lower and a crash. Journal evidence for
`gta6-leotux-run91-verify.service`, invocation
`65061324d5e44b74ab1ddf87ef09ff49`, records status 5 after 2m3s. The later
`systemctl show` success/status-0 state was collected/reset state and is not the
run result.

The run did engage the required world workload: 20 FPS samples, 12 with at
least 500 draws. Before crashing it had zero generation-verifier disagreements
and zero `watch::lost` warnings for descriptor view, render-target or depth
records. Its rate-1 verifier performed thousands of whole-span and collection
checks per frame, so the observed FPS is not a candidate/control regression
measurement. No timing arm was launched.

Reports are outside Git at `run-dirs/leotux-t017/run91-verify-{audit,budget}.json`;
the journal, launcher log and complete trace are preserved beside them.

## Crash evidence

The new fault is in title code, not run90b's `victory.exe` host store:

```
victory-image-b99f876b74d4a77f.dll+0x4d9f059
write 0x893ffe20: first chance read-only, unhandled report read-write
c5 fc 11 04 31    vmovups %ymm0,(%rcx,%rsi)
```

The destination is offset `0x90fe20` in allocation `0x88af0000`, whose first
record begins `vVIE`; this is the title's descriptor heap. The last mapping
change was 51.792 ms before the fault, with 3,792 changes in the prior second.
The final full-rate verifier line still reported zero disagreements.

The RO-to-RW transition is consistent with the guard opening the faulting view
but refusing an all-view/region give-back. It is not proof that every alias or
every 4 KiB region became writable. Do not resume merely because `writable(at)`
is true: the existing half-open rule is load-bearing.

## Historical classification

This is a recurrence of the older title-guard family, at the sibling descriptor
recording function. Run70/75 were off-lock title-write crashes. Run76 and run83
crashed at `+0x4e9b4e2`; run83's physical-alias census fix repaired the missing
fault-view proof case and run84 closed normally. Run91 is not evidence that the
run83 fix never worked, but it proves the remaining all-view/desync path can
still kill a descriptor store. No prior preserved log contains this exact
`+0x4d9f059` unhandled signature.

T033's host-side `record` fix and T006/T022 remain unconvicted by proximity:
there were no host record losses and no collector disagreements. They stay in
the binary for the discriminating control.

## Next: T034

T034 now blocks T017. First control, requiring a separate green light: same
candidate, same generation and rate-1 verification, only
`VICTORY_PROTECT_OFFLOCK=0`. This tests whether off-lock/desync provenance is
necessary for the crash; one clean run is not proof. If it recurs, capture the
exact refused view/region and its ownership before changing production.

A production fix requires a deterministic RED through the real handler,
preserved foreign/title-owned read-only controls, full serial gate, two
memory-model reviews, then a clean world run with zero unhandled faults,
zero verifier disagreements and zero descriptor record losses. Both read-only
investigation agents failed on provider HTTP 429 before producing findings;
the log audit and classification above were performed directly.
