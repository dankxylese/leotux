# T007 — one hot heap's GPU UAV-store coverage

Status: read-only census and design note, 2026-12-02, at master `0981039d`. No
production code, counter, test, TODO entry or runtime change is made by this
ticket, and no game was launched for it. Every figure below is read from traces
that are already preserved outside Git:

- **run91** — `run-dirs/leotux-t017/run91-verify-{trace,audit,budget}.{log,json}`.
  2 m 03 s, status 5, the T034 title-guard crash (not this ticket's subject).
  Its 12 in-world census windows are before the crash and are what the compare
  figures come from. World frames: 86.8 ms median, 11.5 fps.
- **run89** — `run-dirs/leotux-run89/`. Closed normally, 26 census windows, the
  run T021 measured. World frames: 89.1 ms median.

Line numbers are of `0981039d` in `victory-7900xtx/`.

**Short answer.** The hot heap is `0x88af0000 + 0xae00000` (run91), the same
174.0 MiB `MEM_MAPPED` allocation T005 and T021 selected. It is declared written
**as a whole, 29.0 times a frame** in run91 (17.6 in run89) — the only
declaration of a megabyte or more either run's log names — and that is **80,736
of the frame's 129,052 whole-buffer compared pieces: 62.6 % of the frame's card
compare in the window that contains the sample** (5,291 of 8,458 MB); 27.5 % in
run89's window. Shaders are measured to write about **1.6 MB a frame** of it.
**GO for one store class** — untyped `buffer_store_dword`/`_dwordx2`/`_dwordx4`
through a descriptor the code names — **conditional on a one-line class census
as T008's first step** (§7). Not GO in the same ticket for typed/format stores,
atomics, image stores or raw-address stores.

## 1. The heap, and why it is the hot one

One allocation, ASLR-shifted between runs and identical in length: `0x88af0000 +
0xae00000` in run91, `0x89ac0000 + 0xae00000` in run89/84/88. 182,452,224 bytes
= 174.0 MiB = **2,784 pieces of the compare's 64 KiB**. `MEM_MAPPED` (T005 §1);
its first record begins `vVIE`, so it is the title's descriptor/GPU heap, the
memory the layer elsewhere calls "the big GPU heap" (`shadow.rs:4297-4301`: its
command memory and what shaders write share it). One copy of it is in the card's
memory in both runs: `host copies in the card's memory: 1 copies 174 MB`.

**Heat, as the compare sees it.** `wide_write` (`host.rs:3318`) counts every
declaration of a megabyte or more, keyed by range and by what declared it, and
`log_blame` (`host.rs:3392-3412`) prints it divided by the window's frames. Over
both runs the only range of a megabyte or more any blame line names is this heap:

| run | line | declared | by | window's whole-buffer compare |
| --- | --- | --- | --- | --- |
| run91 | 06:30:31.9 | `0x88af0000+0xae00000` | a view in a table, **29.0 ×/frame** | 129,052 pieces, 8,457.6 MB (06:30:33.9, 2.1 s later) |
| run89 | 17:24:21.8 | `0x89ac0000+0xae00000` | a view in a table, **17.6 ×/frame** | 178,333 pieces, 11,687.3 MB (17:24:19.7, 2.1 s earlier) |

29.0 × 2,784 = **80,736 pieces = 5,291 MB/frame** — 62.6 % of the pieces and of
the MB in the run91 window; 17.6 × 2,784 = 48,998 pieces = 3,211 MB — 27.5 % in
run89's. Both are single samples of a drifting rate (`wide_write`'s table is
drained every five seconds), so the honest range across two runs is **28–63 % of
the frame's whole-buffer compare for one allocation**. The sampled run91 window is
not an outlier among world windows — the median of the 12 windows with any compare
at all is 129,828 pieces, and 80,736 is 62.2 % of that — but a share cannot be
carried across all 20 windows, because the 20-window median `frame_budget.py`
prints (70,956) also counts 8 menu windows at 0. The per-window share is the only
form that is true.

Three independent sources agree on the same conclusion, and none of them is this
census:

- `shadow.rs:4185-4192` (why a snapshot is grown rather than re-copied): *"the
  world declares overlapping views of its 174 MB heap dozens of times, from
  different offsets"*;
- `host.rs:4648-4653` (the CPU-side compare, which already joins overlapping
  declarations per submission): *"the world declares dozens of views of its 174 MB
  heap that overlap almost entirely, and comparing every one whole was gigabytes
  a frame (0.3-0.5 s) for the few MB shaders wrote"*;
- the commit that introduced the per-view narrowing (`5f775e49`): *"the only
  declared range of a megabyte or more the log names is the title's 174 MB heap
  (0xAE00000, 2,784 pieces), declared as a whole 29-37 times a frame before the
  per-copy merge"*.

**What this heap is not.** It is not the largest *refreshed* allocation. T005 and
T021's numbers (23.8 refreshes/frame, 9.0 ms, 22,008 blocks walked) are the CPU
side of the same 174 MiB and a different cost. Nothing here adds to them; the two
sides share only the address and the piece size.

## 2. What a declaration is, and what the compare does with it

A submission's plan is a list of `CardRange`s (`host.rs:2594-2612`), one per
(copy, span). Before that, a copy's declarations are joined per submission
(`host.rs:5173-5182`), so overlapping views of one copy cost one span. Each range
carries `whole: bool` — `to >= end` (`host.rs:5200`), true for a root view (which
has no size at all) and for a view of the whole buffer — and `compared: bool`,
true when the copy has a "before" hash twin and the results buffer has room
(`host.rs:5192`).

After the submission's lists run, a compare list hashes every 64 KiB piece of
every compared range on the card and writes one dword per piece
(`host.rs:5231-5250`; the list opens with a **global UAV barrier**,
`host.rs:5239-5247`). Pieces flagged differing are fetched back in one copy and
merged into title memory (`host.rs:5886-6025`, `shadow.rs:4297-4306`). Two
consequences fix this whole ticket:

1. **The compare is the only thing that sees a GPU write.** A piece nobody
   compares is never fetched, and title memory keeps its older bytes — the
   failure is silent (T005 §6 class 10 records exactly this: the card's
   compare/snapshot path is what covers GPU UAV stores into the allocation).
2. **The compare's unit is the piece, and its input is the declared span.** The
   cost of a declaration is its span's pieces, whatever the shaders inside it
   wrote — one `card_pass` dispatch per compared range (`host.rs:5251-5259`),
   reading the range's bytes and writing one result dword per piece; the hashes
   it compares against are 16 bytes a piece (`shadow.rs:597-602`). Declarations
   of one copy are joined inside a submission but not across submissions, so
   the heap's 29 declarations cost 29 dispatches over 174 MB each.

`CARD_KINDS` (`shadow.rs:558-572`) is the census: [0] pieces compared under
declarations that reach the end of their copy, [1] under spans that end inside
it, [2]/[3] the fetched pieces under those, [4]/[5] declarations left out
because the code cannot store through the view. Everything below uses [0]–[5].

## 3. Every store class that can write it

"Covered today" means: what makes the layer believe a write may have happened
there and therefore hash/land that memory. Nothing in this table is changed by
this ticket.

| # | class | reaches this heap? | seen today by | covered as |
| --- | --- | --- | --- | --- |
| 1 | `buffer_store_dword`, `_dwordx2`, `_dwordx3`, `_dwordx4` (MUBUF, untyped) | yes, through a table or root view | the view is in `stored_views` (`emit/mod.rs:996-1056`), the draw declares it (`draw.rs:4931-4963`) | exact per view, **whole-buffer** per view |
| 2 | `buffer_store_byte` / `_short` (MUBUF, untyped, below a dword) | yes | same view; the lowering performs it as two dword atomics on the holding dwords (`lower.rs:13134-13240`) | same as 1; the write is an atomic on the card |
| 3 | `buffer_store_format_*` including `_d16_` (typed MUBUF) | yes | same view; the format of a MUBUF access is not carried in the descriptor it names (`fields.rs:344`), so the typed store is lowered like any other | same as 1 |
| 4 | `tbuffer_store_format_*` (MTBUF) | **no** | refused: `lower.rs:12950` admits a format-carrying access only when it is a `tbuffer_load_format_*`, and an instruction with a side effect that fails to lower refuses the whole shader (`lower.rs:6541`) — such a list is dropped, not mis-written | n/a |
| 5 | `buffer_atomic_*` — add/and/or/xor/smin/smax/umin/umax/swap/cmpswap | yes | same view | same as 1 |
| 6 | `image_store`, `image_atomic_*` into a texture whose bytes lie in this allocation | only if a texture view's memory is a page of it | the *texture* path (`resource::host_copy`, `texture::upload_from`), not the buffer's | **not covered by the buffer declaration at all** — today either |
| 7 | `global_store_*` / `global_atomic_*` and `s_store_*`, raw 40-bit address (`SLOT_MEMORY`) | yes, gated | `Lower::memory_flat` (`lower.rs:4095-4180`) when the address traces to `MEMORY`; a `global_store_*` whose address comes from a root parameter, or a `flat_store_*` without the `global_` prefix, is refused (`lower.rs:2564-2569`, `lower.rs:6534`). `crate::memory` (`memory.rs:1-60`) places a page only if `watch::writes` accepts it and the copy's resource has `ALLOW_UNORDERED_ACCESS` (`memory.rs:298-330`); pages of buffers whose results come back are declared per page (`memory.rs:776-793`) | per page, through `gpu_writes` on that page |
| 8 | `ds_write_*`, LDS/GDS, and `buffer_*` with the `lds`/`tfe` bit | no | the lowering refuses the access (`lower.rs:12953-12957`) | n/a |
| 9 | VGPR spill / scratch stores | no | scratch memory, not title memory | n/a |
| 10 | an instruction the decoder does not name, or a store whose descriptor is fetched, a phi, per-lane or select | anywhere | `stored_views` is `None` (`emit/mod.rs:1045-1050`) ⇒ **every** view the shader names is declared | fail-closed, whole |
| 11 | a title buffer copy done **on** the card (`place::Placed`) | yes | `batch.placed` → `shadow.placed_copy` (`host.rs:6772-6773`): the destination's bytes are known, not compared | exact (bytes known) |
| 12 | the host's own writes: fills, landings, `VICTORY_EXACT_BACK` puts; the title's CPU stores through the guards; kernel/DirectStorage writes | yes | `titlewrite`, `land`, `watch` (`kernel_written`, 0 seen in both runs) | n/a — not shader writes |

Classes 1–5 are one mechanism in the translator: a MUBUF access names a
descriptor, `resource::Resources::descriptors` records the site, and
`stored_views` turns those sites into `(root parameter, table dword offset)`
pairs — or into `None` when it cannot. Class 6 is a different object graph;
class 7 is a different address space; class 10 is the fail-closed floor.

One inconsistency worth recording, because a journal would build on
`stored_views`: it counts MTBUF stores as views the code stores through
(`emit/mod.rs:1013`), but the lowering refuses those very instructions
(`lower.rs:12950`), so no program that reaches `stored_views` can contain one.
That branch is dead today. It is harmless (it can only add a declaration on a
program that cannot exist), but T008 must not read it as evidence that MTBUF
stores are handled.

## 4. Current declaration coverage

**What is exact.** Which *views* a shader's code can store through. A view the
code cannot store through is not declared, and its pieces are not hashed:
`VICTORY_CARD_COMPARE_NARROW` is on by default (`draw.rs:4901-4908`) and the
census says so on every compare line. It engages: run91's 20 windows give a
median **87 declarations/frame left out (2.7 MB), max 418 (4,801 MB)**; run89
156.5 (1,056 MB), max 389 (5,235 MB).

**What is coarse, and is this ticket's whole subject.** Inside a view the code
*does* store through, the declaration is the view's span. For a root view there
is no size at all, and for a table view of the whole buffer the span is the
buffer. Both set `whole = true`. So a pass that binds a whole-heap UAV view and
stores four bytes into it costs 2,784 hashed pieces, and the world does that
29 times a frame.

**What is deliberately generous.** `may_write` (`draw.rs:4910-4929`) treats a
descriptor within eight dwords of a named one as stored through, because the
tracer names a store's descriptor by the dword the load starts at. That can only
add declarations.

**Where the declaration is not the whole story.** Class 6 (an image store into a
texture that happens to lie in this allocation) is invisible to the buffer's
declaration today. No evidence in either trace shows such an alias inside this
allocation, and no counter would — this is stated so that a journal is not
mistaken for a fix for it.

## 5. The fallback a journal must keep

A per-store journal changes one thing: which pieces of a declared range are
hashed. Every rule below is a way to be silently wrong, and each must hold:

1. **A view the code's stores are not all instrumented for stays whole.** The
   unit is the *stage*: a submission's range is journaled only if every stage
   whose code stores through that view was translated with the instrumentation.
   A shader from the disk cache written before it, a shader whose `stored_views`
   is `None`, or a pipeline whose compute stage has a class outside the
   instrumented set ⇒ declare the whole range, as today.
2. **Any class not instrumented forces a whole declaration for the view it could
   write**, not only for the store site — the compare cannot tell which piece,
   and one missed piece is a lost write (§2, point 1). Class 2's byte/short stores are
   dword atomics in the lowering; a mark for "dword store" that assumed the
   written bytes were the value's would be wrong for them.
3. **A store whose offset is not an SSA value the journal can name goes whole.**
   The lowering computes `off` in every arm of `Lower::buffer`
   (`lower.rs:13005-13100`), including the strided and `soffset` forms, so the
   value exists — but an indexed access through a root view by address is
   refused outright (`lower.rs:13113-13117`) and must fall back.
4. **The journal is per submission, not per frame.** A frame-wide union
   over-collects (safe, less win). Under-collecting is not available: the compare
   of submission *n* must know the pieces submission *n* wrote, because the fetch
   and the landing are timed by that flight.
5. **A mark that arrives late must not be dropped.** The compare list opens with
   a global UAV barrier (`host.rs:5239-5247`) and runs after the submission's
   lists, so a marks buffer written by those lists is ordered before it; the
   clear of the marks the compare consumed must be inside the same list, after
   the reads, or a piece marked between the compare and the clear is lost. This
   is the same class of error T021 §7.2 forbids for the CPU-side dirty set.
6. **The escape hatches stay.** `VICTORY_CARD_COMPARE_NARROW=0` restores the
   older rule, `VICTORY_WRITE_SKIP=0` declares every view of every shader (fixed
   as a dead switch in `4f8860ce`), and `stored_views = None` still declares
   everything. A journal that short-circuits any of those is not conservative.

## 6. Expected compare reduction

One key, both runs, in the pieces and MB the census prints. The cost being
removed is 29 compare dispatches a frame, each reading the heap's 174 MB:

| | run91 | run89 |
| --- | ---: | ---: |
| declarations of the heap per frame | 29.0 | 17.6 |
| pieces hashed for it per frame | **80,736** | **48,998** |
| MB hashed for it per frame | **5,291** | **3,211** |
| its share of the window's whole-buffer compare | **62.6 %** | **27.5 %** |
| what shaders actually wrote (measured floor, fetched) | 1.56 MB/frame in ~24 pieces (median; max 5.00 MB) | not separated by key |
| distinct pieces fetched over a ~5 s window | 81.5 (median), 165 (max) | — |

The floor is a floor: a store that leaves the bytes as they were is not fetched,
so the pieces *written* exceed the pieces *differed*. Nothing in either trace
counts written-but-identical pieces. Even so, the bound is wide enough to be
decisive: at **ten times** the fetched floor — 240 pieces, 15.7 MB — the key's
compare falls by **99.7 %**, and the frame's whole-buffer compare falls from
8,458 MB to 3,167 MB (−62.6 %) in run91's window and from 11,687 MB to 8,476 MB
(−27.5 %) in run89's.

What is left is not this heap: it is thousands of small whole-buffer
declarations. The largest per-(start,len) compare keys printed in run91 are
0.65–1.84 MB/frame each (the descriptor ranges and 640 KB copies), and the
counters name 523 distinct compared ranges in one window. A journal for this
class would cover those too, one view at a time, but no census sizes their
written fraction.

**Cost side.** One mark per store site, in the same list as the store. The number
of shader stores into this heap is unmeasured (only its result volume is, §8.3);
the shape of what does land is measured and is dominated by single dwords —
`landed per frame: 125 pieces, 122 with a new byte; of their 1060 pages of 4 KiB
390 with a new byte (1.5 MB), 0.8 MB in blocks of 32 bytes with one, 0.67 MB put
as dwords` (run91, all copies). The only figure on record for what the compare
costs the card is `5f775e49`'s: **5–10 ms of the card's frame at 41,919 pieces
(2.56 GiB)**, in a lighter trace. Scaling that to run91's 8,458 MB window is
about 15–31 ms/frame and is an **extrapolation across workloads**, not a measurement;
run91's own card clock line cannot attribute the compare.

## 7. Verdict

**GO — one class: untyped `buffer_store_dword`, `_dwordx2`, `_dwordx3`,
`_dwordx4` through a descriptor the code names (root or table view).**

Grounds:

- the class is exactly what `stored_views` already decides, so "can this code
  write this view" is answered today and the journal only refines *where*;
- the byte offset already exists as an SSA value at the store
  (`lower.rs:13005-13100`), so the mark is one extra write of a value the shader
  has, not a new index computation;
- the streamed piece of the comparison fits the existing barrier and ordering
  (§5.5), and the compare list is already ours;
- the measured object is large: 5.3 GB/frame of card reads for one allocation,
  62.6 % of the frame's whole-buffer compare in the window that contains the
  sample, and the written volume is two to three orders of magnitude smaller.

**Conditions, in order.**

1. **The class's share of the heap's actual writes is unmeasured, and must be
   counted before anything else is built.** If the 29 declaring shaders write
   through typed stores or atomics, this class covers nothing and the compare is
   unchanged. The cheapest census is one line: carry the instruction class in
   `stored_views` (it is already walking those instructions,
   `emit/mod.rs:1004-1017`) and print it beside `wide_write`'s entry. This is
   T008's first step, and a T008 that skips it cannot show engagement.
2. **Per-stage completeness, not per-shader.** A pipeline is journaled only when
   every stage that stores through the view was instrumented (§5.1).
3. **Fallback measured, not assumed.** The fraction of declarations that fall
   back to whole must be reported per frame; the design must be shown to win at
   the measured rate, as T021 §4.1 required for the CPU-side index. Mapping
   activity is high (895 views/s mapped, 526 unmapped, 70,349 alive in run91),
   so a fallback that fires often is a live possibility.
4. **Equality and no-miss tests before any runtime run**: over random store
   sequences the journaled compare must fetch the same pieces as the whole-span
   compare, and a piece stored with the bytes unchanged must still be visited.

**NO-GO, in this ticket, for the other classes:**

- **typed `buffer_store_format_*` / `_d16_` stores (class 3)** — the same view, but
  the written byte count depends on the format and the half-view path
  (`emit/halves.rs`) already rewrites views; more decode surface per byte of win,
  and this is where an off-by-a-format turns into a lost write. MTBUF stores
  (class 4) are not a candidate at all: the lowering refuses them.
- **`buffer_store_byte`/`_short` and `buffer_atomic_*`** — these are read-modify-
  write on a dword (class 2 is *lowered as two dword atomics*), so a mark that
  names the value's own bytes would be wrong; they must stay whole until the
  journal has an atomic-aware mark.
- **image stores (class 6)** — a different graph; not this mechanism.
- **raw-address stores (class 7)** — already gated per page by `memory.rs` and
  declared per page; a store-side journal would have to reproduce that gate.

**T008 is justified** on this verdict, with condition 1 as its first deliverable.
It is not justified as "implement a GPU write journal" without the class census:
the mechanism is cheap and the object is large, but which instruction class
produces the heap's writes is the one thing neither run measures.

### The cheapest falsifiable checks, in order

1. **Class census** — one ordinary approved run with the class carried in
   `stored_views` and printed for the ≥1 MB declarations. Falsifies the GO if
   untyped dword stores are not the dominant class for this heap.
2. **Unit equality** — random store sequences through one view, journaled versus
   whole-span: same fetched pieces, and strictly fewer compared pieces at least
   once.
3. **No-miss on identical bytes** — a store that rewrites the same bytes must
   still be visited (the compare cannot tell it wrote nothing); assert the piece
   is in the journal.
4. **Fallback** — a shader whose `stored_views` is `None`, a class-2 store, and a
   cached pre-instrumentation shader must each produce a whole declaration; the
   compare must then equal today's block for block.
5. **Ordering** — a mark written by a submission's list must be visible to that
   submission's compare, and a mark written after the compare must not be
   cleared by it.
6. **Replay** — 29 declarations × 2,784 pieces with the measured 24–81 dirty
   pieces, through both paths, reporting pieces and ns; it must beat the whole
   span at the measured fallback rate.
7. **Runtime A/B is not this ticket's** — T008's text puts net-GPU validation in
   T018, and T017's protocol plus the user's separate green light govern it.

## 8. What cannot be counted, and the smallest counters that would

1. **Which instruction class writes this heap.** No counter keys stores by class
   or by view. The one-line extension in §7.1 closes it.
2. **Two census figures printed side by side disagree.** `card compare by
   declaration` (CARD_KINDS) and the neighbouring `host copies in the card's
   memory` line (CARD_STATS[2], "pieces compared on the card") are not the same
   quantity, as their doc comments claim. In run91's 06:30:33 window they read
   129,052 and 33,587. The CARD_STATS figure also pins at 41,843–41,924 in ten
   windows across the two runs (three in run91, seven in run89) — the compare's
   results capacity — while CARD_KINDS moves freely from 24,128 to 346,735. This
   note uses CARD_KINDS only — the figure `scripts/frame_budget.py:45-51` parses
   and the one the switch's own commit documents. Which counter is wrong and why
   is not established here; it does not move the decision, but it should not be
   discovered again by the next ticket.
3. **Pieces actually written.** `traffic` counts what was *fetched* (differed),
   not what was stored; a store that changes nothing is invisible. The fetched
   volume is therefore a floor on the journal's size, and the true written set is
   between 24 and "as many as today", unmeasured inside that.
4. **A per-declaration compare time.** The card's clock line attributes nothing,
   and the compare is inside the same queue as everything else. A counter beside
   the compare list's fence would price it; the 5–10 ms figure in §6 is another
   workload's.
5. **This allocation's share of the fetched pieces.** `traffic` is per copy and
   does separate the heap (81.5 pieces/window), but CARD_KINDS[2]/[3] is not
   keyed by range, so "174.7 pieces fetched under whole declarations" cannot be
   split between this heap and the rest.

## 9. Limits

- **Two samples, two runs, five seconds each.** The declaration rate is a
  five-second count of a drifting quantity: 29.0 in run91 against 17.6 in run89,
  and run89 is the *heavier* workload (7,040 title copies a frame against 4,743,
  27.6 submissions against 19.8), so the rate does not follow the workload. The
  share of the frame's compare is quoted per window; 28–63 % is the honest
  cross-run bound.
- **run91 crashed** (T034's guard bug) 2 m 03 s in. Its compare windows are all
  before the crash and its verifier had zero disagreements, but it is a short
  window of a scene, not a session.
- **No FPS claim and no net-GPU claim.** The reduction is in pieces and card
  reads. Whether it moves a frame depends on the card's bandwidth headroom and on
  what else runs in the same queue — T018's question.
- **The class choice is a bet on the measured shape, not on the class mix.**
  §7.1 is what turns it into a measurement.
- **Nothing here touches the CPU-side cycle** of T005/T021/T006, and the GPU
  journal does not replace it: a shader write still arrives in title memory
  through the fetch and the landing, which the guards and the journal never see.
