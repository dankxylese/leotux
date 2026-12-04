# run108-t017-relay0 — RELAY=0 discriminator (H3 vs H2)

Date: 2026-12-04 (launched 00:05:19Z, stopped 00:08:56Z). Owner green light
given for this exact arm. Diagnostics only: no T017 verdict, no FPS or
KEEP/REVERT claim.

## The arm

- Candidate `6d79d010b7d4db2333c6aaa7a244f2ed3c258bf0`,
  `run-dirs/leotux-t017/candidate-victory-6d79d010.exe`, SHA-256
  `c4ea54156d45eba86b12784f59a7f51422b4650e9ecbb83c26d5c13700a4a249`
  (re-hashed before launch, unchanged).
- Conditions `run-dirs/leotux-t017/conditions-relay0.txt` (four independent
  verdicts; last PASS WITH NOTES, cosmetic-only).
- One behavioural factor against run106: `VICTORY_RELAY=2 -> 0`. The other eight
  switches are run106's, written explicitly. `VICTORY_LATE_WAIT` absent.
- Unit `gta6-leotux-run108-relay0.service`, invocation
  `45702007e4ab460cba4cf55c3b8fbfca`.

## Gates

- Switch took, pre-registered: zero `the relay per frame` lines, zero
  `submissions sent ahead` lines, zero `fetched pieces checked` lines.
- Scene reached: 96 new "host copy is in the card's memory" lines between the
  last sub-10-copy look (00:06:23) and the first qualified look (00:06:27);
  onset frame 1481.
- Population: 9 qualified looks (102-104 copies, 1018-1028 MB), 00:06:27 ->
  00:08:41 = onset + 134 s.
- Correctness: valid-world-run; clean title shutdown; zero unhandled faults;
  zero whole-span/collection disagreements since the start; zero
  descriptor-record loss warnings; trace flag verified 1; nonzero collection
  verification (1197.0 over 5566.1 MB).
- Tracker: `run108-t017-relay0` recorded in `run-dirs/performance.jsonl`.
  Mean FPS 0.22 / median 0.20 — instrument-held (see below). Baseline run106
  refused as `inconclusive-workload`; no FPS delta claimed.

## The reading (pre-registered table, row 2)

Diverged words over the nine qualified looks, all 16 spans:

```
1,314,076 -> 12,154,226 -> 15,587,860 -> 16,846,279 -> 20,343,677 ->
22,712,386 -> 25,143,097 -> 25,630,739 -> 27,115,879
```

The five reference spans print at looks 3-9 (seven consecutive); the five-span
subtotal grows 6,151,714 -> 12,053,789 with no look falling.

Row 2 (persistence) is met: five reference spans at consecutive qualified
looks, the series not falling, the last total 20.6x the first, the last
>= 1,000,000 words, and nine looks counted from onset inclusive with the last
at +134 s (floor 80 s).

**=> consistent with H3-family** (H3 as `design:1146-1159` defines it, or the
creation-path row beside it — indistinguishable without the declaration
census). **H2 is contradicted for the mass**: the mass does not need the
relay's send/merge class. T006 is not acquitted; the at-send ledger is context
only (its summary ends "0 of them put an older value over 0 words the card had
written", and its classifier is void here because no relay means no
declared/fetched).

## Performance (why this arm is slow, and why that is not a regression)

`VICTORY_RELAY=0` removes the pipelined relay: every submission takes the
waited path (prepare, send, wait for the card, copy back) before the next one
is looked at. Measured here: GPU busy median 4% over 87 card-clock samples
(max 35%), because the card idles behind the CPU; the title ran at 29.9-30.5 FPS
between looks.

The sub-1-FPS samples in the tracker are the at-rest looks themselves: each
holds the submission lock ~12 s and prints 0.1-0.3 FPS (nine such samples among
the world samples). That is instrument cost, not rendering. The 100%-GPU runs
were different configurations (relay on, no rate-1 verification), and the
tracker refuses the comparison here for exactly that reason.

## Deviations and notes

- The six fault books were written at 00:06:06, :12, :18, 00:06:57, 00:07:31 and
  00:08:06 (records 1,089 / 4,422 / 6,512 / 223,396 / 241,716 / 301,618),
  preserved as `run108-relay0-fault-book.*`. The printed line reports record
  counts, not frame ranges, so containment of onset frame 1481 is **not
  claimed**; the books are INCONCLUSIVE for that question and the reading does
  not use them.
- The transient unit's journal was collected away on exit (two lines: the start
  command and the resource line). `systemctl show` gives Result=success,
  ExecMainStatus=0; the launcher log is the run's own record.
- The conditions' five reference spans are run102/run106's addresses; they were
  re-created at the same addresses in this run, which is why the row could be
  evaluated.

## What this changes

- H2 is no longer a live explanation for the mass; H3-family is. The next
  instrument is run107's per-cell ledger (design closed PASS), which can name
  the producer; the declaration census (T008b/c/d) is merged on master but this
  candidate predates it.
- Run103/104 stay held; T038/T011/T010 stay behind T017. No KEEP/REVERT.
