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
174.0 MiB `MEM_MAPPED` allocation T005 and T021 selected. The blame line counts
**29.0 declarations a frame** in run91 (17.6 in run89): the ≥1 MiB declarations
covering the waited-on address it attributes to this heap, which is the only
range of a megabyte or more either run's log names. Each is a window of the copy
whose own length the log does not record: never more than the copy's 2,784
pieces, never less than the 1 MiB the counter's filter admits. Together they are
worth up to **80,736 pieces of declared span a frame (5,291 MB)** — but that is a
**pre-join upper bound, not the compare's cost**: the frame's per-frame CARD_STATS count of compared pieces
(drained every meter tick, printed on the five-second lines) is 45,101 at its largest in any sampled line of run91 (48,578
in run89), and the per-declaration census cannot be divided by it (§1.1). What
shaders actually write there is measured only as a floor: the menu-inclusive
median over all sampled lines is **1.56 MB fetched back a frame** in run91 (3.42
MB in run89), and a store that changes nothing is never fetched.

**Conditional GO for one store class** — untyped
`buffer_store_dword`/`_dwordx2`/`_dwordx3`/`_dwordx4` through a descriptor the
code names — with the class census **and** a per-key compare census as T008's
first step (§7), because nothing in either run sizes the win. Not GO in the same
ticket for typed/format stores, atomics, image stores or raw-address stores.

## 1. The heap, and why it is the hot one

One allocation, ASLR-shifted between runs and identical in length: `0x88af0000 +
0xae00000` in run91, `0x89ac0000 + 0xae00000` in run89/84/88. 182,452,224 bytes
= 174.0 MiB = **2,784 pieces of the compare's 64 KiB**. `MEM_MAPPED` (T005 §1);
its first record begins `vVIE`, so it is the title's descriptor/GPU heap, the
memory the layer elsewhere calls "the big GPU heap" (`shadow.rs:4297-4301`: its
command memory and what shaders write share it). One copy of it is in the card's
memory in both runs: `host copies in the card's memory: 1 copies 174 MB`.

**Heat, as the compare sees it.** `wide_write` (`host.rs:3318`) counts every
declaration of a megabyte or more, keyed by range and by what declared it.
`log_blame` (`host.rs:3392-3420`) prints the entries covering the blamed read
address (the overlap filter is `host.rs:3400-3404`), divided by the frames of
its own ~1 s meter line. Over both runs the only range of a megabyte or more any
blame line names is this heap:

| run | line | range | declared by | rate |
| --- | --- | --- | --- | --- |
| run91 | 06:30:31.9 | `0x88af0000+0xae00000` | a view in a table | **29.0 declarations/frame** |
| run89 | 17:24:21.8 | `0x89ac0000+0xae00000` | a view in a table | **17.6 declarations/frame** |

The range the line names is exactly the copy's span — that range, and only that
range, is the whole copy. So no declaration of this copy can exceed 2,784 pieces,
and the 29 entries covering its waited-on address cannot declare more than
**80,736 pieces, 5,291 MB a frame** (17.6 → 48,998 pieces, 3,211 MB). That is a
ceiling for those attributed entries, not a census of every declaration
overlapping the heap and not a measurement: the counter keys a declaration by
`(address, address + len, pipeline)` and the line prints only the *count* of
those entries, so what the trace holds is "29 declarations of ≥1 MiB covering
the waited-on address in this copy", never the length of any one of them
(`host.rs:3318-3346`). Two measured things keep that ceiling from being the
compare's cost:

1. **Declarations are not ranges.** All of a copy's overlapping declarations in
   one submission are joined into one span before a compare is built
   (`host.rs:5170-5182`), so a plan may hash the copy once for several
   declarations. How many ranges the 29 declarations become is not in any trace.
2. **The per-frame counter contradicts the product.** CARD_STATS drains every
   meter tick and prints on the five-second lines (`host copies in the card's
   memory`, `CARD_STATS[2]`): in run91 its largest value in any sampled line is
   **45,101** (48,578 in run89) and it pins at **41,918–41,922** in run91 and
   **41,843–41,924** in run89. 80,736 is 1.8× that.

So 80,736 pieces / 5,291 MB is an **upper bound on the key's declared span, not
a measurement of what the compare hashes**, and it cannot be divided by a
per-frame total to give a share (§1.1). What it does establish is the object: one
allocation, the only ≥1 MiB range the blame lines name, declared decades of times
a frame in windows of a megabyte or more, against a frame whose entire compare is
on the order of 10⁴ pieces.

Three independent sources say the same thing, and the last of them names the
join that makes a declaration unlike a compare pass:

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
  per-copy merge"*. That message's "as a whole" is the reading §1 withdraws.

**What this heap is not.** It is not the largest *refreshed* allocation. T005 and
T021's numbers (23.8 refreshes/frame, 9.0 ms, 22,008 blocks walked) are the CPU
side of the same 174 MiB and a different cost. Nothing here adds to them; the two
sides share only the address and the piece size.

### 1.1 Why no share can be quoted

`CARD_KINDS` (`card compare by declaration`) and `CARD_STATS[2]` (`host copies in
the card's memory`) are incremented at the *same* two sites with the *same*
quantity (`r.span.pieces`, `host.rs:5459-5460`, `host.rs:5926-5927`), so they
measure one thing. They are drained at different cadences: `card_stats()` is
taken before the five-second gate (`host.rs:10984`) and `card_kinds()` inside it
(`host.rs:11091`), and both are divided by `frames`, which is reset at every
printed line (`host.rs:10868-10882`). Their ratio in one window therefore ranges
from **1.00 to 19.16** across run91's twelve windows with data (median 4.58) and
from **1.15 to 13.21** across run89's nineteen (median 5.09) — not a constant, so
neither can be scaled to the other, and `CARD_KINDS` is wrong as a per-frame
figure by construction: its counter spans five seconds while its divisor is one
printed line's frames.

Four consequences fix this ticket's language:

- the `card compare by declaration` figures (129,052 etc.) are **not** valid
  per-frame rates. No rate is taken from them. §4 quotes their absolute left-out
  line figures only as relative sizes: each is a five-second accumulation divided
  by one line's frames, so it is neither the raw drain nor a valid rate;
- the ratio quoted above is `CARD_KINDS[0] / CARD_STATS[2]`: pieces under
  whole-buffer declarations against pieces compared, not left-out declarations
  against declared ones. T036 formalizes this drained, non-comparable basis;
- the per-frame `CARD_STATS[2]` figure (drained every meter tick, printed on the
  five-second lines) is the compare-total basis, so **the key's share of the
  frame's compare is unmeasured**;
- the repeated sampled pin at 41,918–41,922 in run91 and 41,843–41,924 in run89
  is not interpreted as a capacity ceiling, an accumulation, or the heap's share.

The one form that is true is a bracket. Per frame the key's declarations join
into at least one span; a joined span holds at least one declaration of a
megabyte or more, so it covers **at least 16 pieces** (1 MiB), and at most the
copy's full span, 2,784. The 29 of them cannot declare more than **80,736 pieces,
5,291 MB**, and the largest sampled line of the frame's whole compare is 45,101
pieces (run91).
Nothing in either trace places the key inside that bracket, and the low end is
not 2,784: `whole` is `to >= end` on the *joined* span (`host.rs:5200`), so a
declaration that starts mid-copy and runs to the end is whole-flagged and costs
fewer than 2,784 pieces — which is also why the census's zero bucket is labelled
"whole-buffer" while measuring "reaches the end" (`shadow.rs:558-572`). Sizing
the key inside the bracket is a counter, not an argument — part of T008's first
step (§7).

## 2. What a declaration is, and what the compare does with it

A submission's plan is a list of `CardRange`s (`host.rs:2594-2612`), one per
(copy, span). Before that, a copy's declarations are joined per submission
(`host.rs:5173-5182`), so overlapping views of one copy cost one span. Each range
carries `whole: bool` — `to >= end` on the joined span (`host.rs:5200`), true for
a root view (which has no size at all) and for any span that reaches the copy's
end, wherever it started (§1.1) — and `compared: bool`, true when the copy has a
"before" hash twin and the results buffer has room (`host.rs:5192`).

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
   the heap's declarations cost, per frame, between one dispatch (if they fall in
   one submission) and 29 — neither the number of joined ranges nor the length of
   any of them is in a trace (§1.1).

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
| 8 | `ds_write_*` (LDS), and `buffer_*` with the `lds`/`tfe` bit | no | `ds_write_*` is **lowered**, to the host's LDS (`lower.rs:6031-6300`); a global-data-share access is refused (`if *gds { return Err("GDS") }`, `lower.rs:6043-6045`), and a buffer access with the `lds` or `tfe` bit is refused (`lower.rs:12947-12949`) | n/a — LDS and GDS reach no copy of ours |
| 9 | VGPR spill / scratch stores | no | scratch memory, not title memory | n/a |
| 10 | an instruction the decoder does not name, or a store whose descriptor is fetched, a phi, per-lane or select | anywhere | `stored_views` is `None` (`emit/mod.rs:1045-1050`) ⇒ **every** view the shader names is declared | fail-closed, whole |
| 11 | a title buffer copy done **on** the card (`place::Placed`) | yes | `batch.placed` → `shadow.placed_copy` (`host.rs:6772-6773`): the destination's bytes are known, not compared | exact (bytes known) |
| 12 | the host's own writes: fills, landings, `VICTORY_EXACT_BACK` puts; the title's CPU stores through the guards; kernel/DirectStorage writes | yes | `titlewrite`, `land`, `watch` (`kernel_written`, 0 seen in both runs) | n/a — not shader writes |

Classes 1–3 and 5 are one mechanism in the translator: a MUBUF access names a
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
census says so on every compare line. It engages, and the same census line shows
it — but that line is `CARD_KINDS`, which accumulates across five seconds and
divides by one printed line's frames (§1.1). Its printed left-out figure is
therefore neither the raw drain nor a valid per-frame rate; the following values
are quoted only as relative sizes on that basis. Over windows with
`CARD_KINDS[0] > 0` (run91's twelve, run89's nineteen), the median line's
left-out figure is **175.5 declarations (1,314.7 MB)** in run91 and **198
(1,649.6 MB)** in run89; the largest sampled line is **418 declarations / 4,801
MB** (run91) and **389 / 5,235 MB** (run89).

**What is coarse, and is this ticket's whole subject.** Inside a view the code
*does* store through, the declaration is the view's span. For a root view there
is no size at all, and for a table view the span is the view's own length. Both
set `whole = true` when that span reaches the copy's end (`host.rs:5200`), which
is why the census calls the first bucket "whole-buffer" while it measures
"reaches the end". So a pass that binds a view of the whole heap and stores four
bytes into it declares 2,784 pieces — the ceiling, not a measurement. The
attributed declarations are the 29.0 a frame of the blame line: each is a window of
at least a megabyte, at an offset the trace does not record, so each costs
somewhere between 16 and 2,784 pieces and the 29 together cannot exceed 80,736 —
before the per-submission join, which is what the compare actually pays.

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
   is the same class of error T021 §7.1 forbids for the CPU-side dirty set
   (a note that lands after the asking is picked up by the next refresh, never
   lost to the clear).
6. **The escape hatches stay.** `VICTORY_CARD_COMPARE_NARROW=0` restores the
   older rule, `VICTORY_WRITE_SKIP=0` declares every view of every shader (fixed
   as a dead switch in `4f8860ce`), and `stored_views = None` still declares
   everything. A journal that short-circuits any of those is not conservative.

## 6. Expected compare reduction

Two measured quantities bracket it, and no third one closes the bracket:

| per frame | run91 | run89 | source |
| --- | ---: | ---: | --- |
| declarations of ≥1 MiB covering the heap's waited-on address | 29.0 | 17.6 | blame line (one ~1 s line) |
| declared span of those declarations (ceiling) | **80,736 pieces, 5,291 MB** | **48,998 pieces, 3,211 MB** | 29.0 (17.6) × 2,784 |
| one joined span, if the declarations merge (floor) | ≥ 16 pieces, ≤ 2,784 (174 MiB) | same | the counter's 1 MiB filter; the copy's span |
| pieces the frame's compare actually took | largest sampled line 45,101 (pin 41,918–41,922) | largest sampled line 48,578 (pin 41,843–41,924) | `CARD_STATS[2]`, drained every tick, printed at five seconds |
| bytes **fetched back** for the key, a floor on what was written | 1.56 MB, ≈24 pieces' worth (menu-inclusive median; max 5.00 MB) | 3.42 MB, ≈52 pieces' worth (menu-inclusive median; max 5.41 MB) | `traffic`, per copy |
| distinct pieces fetched for it over a ~5 s window | 124.5 (median), 165 (max) | 126 (median), 158 (max) | same, windows with data |

The `traffic` bytes are medians over every sampled line of the run's log, the
menu windows (where nothing is fetched) included — over the in-world windows
alone they are 3.58 MB (run91, twelve) and 4.45 MB (run89, nineteen). `≈24` and
`≈52` are those bytes divided by 64 KiB, not counts of measured pieces; the
pieces `traffic` actually counted are the last row, whose medians are over the
windows with data because a median that averages in the menu windows is no
window's value.

**No reduction is quotable from these traces.** The `≈24` and `≈52` pieces above
are a *lower bound on what was written*, and the compare cannot end up below the
pieces the shaders really stored — that set is larger than the fetched set,
because a store that leaves the bytes as they were is never fetched and nothing
in either trace counts written-but-identical pieces. So for a key span of S
pieces the compare cannot end up below **≈24 pieces' worth (run91) / ≈52
(run89)**. Where S ≥ 24 (run91) or S ≥ 52 (run89), the pieces a journal removes
are at most S minus that floor; below it, this arithmetic gives no non-negative
removal bound. The upper bound is worth nothing until S is counted, because S is
itself only bracketed, 16 to 80,736. The
*size* of the reduction and its share of the frame are both unmeasured:

- the key cannot compare fewer than the **≈24 pieces' worth of bytes (run91)** /
  **≈52 (run89)** its shaders were found to have changed;
- how much more a journal would still compare, and therefore how much the compare
  falls, is **unmeasured** — it is what T008's per-key census and store-class
  census are for (§7), and no percentage in this note pretends otherwise.

What the bracket does establish is the size of the *object*: between one joined
span and 29 spans each at most the copy's span — 16 to 80,736 pieces of declared
span — against a fetched floor of ~24 pieces' worth of bytes. That is a reason to
measure, not a measured win.

**Cost side.** One mark per store site, in the same list as the store. The number
of shader stores into this heap is unmeasured (only its result volume is, §8.4);
the shape of what does land is measured and is dominated by single dwords —
`landed per frame: 125 pieces, 122 with a new byte; of their 1060 pages of 4 KiB
390 with a new byte (1.5 MB), 0.8 MB in blocks of 32 bytes with one, 0.67 MB put
as dwords` (run91, all copies). The only figure on record for what the compare
costs the card is `5f775e49`'s: **5–10 ms of the card's frame at 41,919 pieces
(2.56 GiB)**, in a lighter trace — and note that its 41,919 is the same order as
run91's CARD_STATS pin, which is corroboration that a frame's compare is on the
order of 10⁴ pieces and not 10⁵. Scaling those milliseconds to run91's workload
is an **extrapolation across workloads**, not a measurement; run91's own card
clock line cannot attribute the compare.

## 7. Verdict

**Conditional GO — one class: untyped `buffer_store_dword`, `_dwordx2`,
`_dwordx3`, `_dwordx4` through a descriptor the code names (root or table
view).**

It is a GO on *mechanism and access*, not on a measured win: the mechanism is
small, the class is already identified by the translator, and the object it would
narrow is the only ≥1 MiB range the blame lines name in either run. It is
**conditional** because neither the class's share of this heap's writes nor the
heap's share of the frame's compare is measured — the two censuses in conditions
1 and 2 come first, and a T008 that skips either cannot show a net gain.

Grounds:

- the class is exactly what `stored_views` already decides, so "can this code
  write this view" is answered today and the journal only refines *where*;
- the byte offset already exists as an SSA value at the store
  (`lower.rs:13005-13100`), so the mark is one extra write of a value the shader
  has, not a new index computation;
- the streaming piece fits the existing barrier and ordering (§5.5), and the
  compare list is already ours;
- the object is the only ≥1 MiB range the blame lines name in either run: 29.0
  attributed declarations a frame, each a window of at most the copy's 2,784
  pieces against a fetched floor
  of ~24 pieces' worth of bytes. How far above that floor the declared span sits
  is unmeasured anywhere in the [16, 80,736]-piece bracket of §6 — which is why
  the per-key census is condition 1.

**Conditions, in order.**

1. **A per-key compare census, before any production change.** `CARD_STATS[2]` is
   not keyed by copy and `CARD_KINDS` is not a per-frame figure (§1.1), so the
   key's pieces per frame — and therefore the size of the win — must be counted:
   one u64 per (copy, frame line) in `card_before`'s plan, printed beside
   `wide_write`'s entry. Without it, "the compare fell" cannot be shown.
2. **A store-class census.** If the passes behind the 29 declarations write
   through typed stores or atomics, this class covers nothing and the compare is
   unchanged. The cheapest census is one line: carry the instruction class in
   `stored_views` (it is already walking those instructions,
   `emit/mod.rs:1004-1017`) and print it beside `wide_write`'s entry. Today's
   entry carries no shader identity at all: a buffer view's declaration is keyed
   with `pipeline = 0` (`draw.rs:4948`), which the counter prints as "a view in a
   table" (`host.rs:3328`) — so adding the class is a change, not a lookup.
3. **Per-stage completeness, not per-shader.** A pipeline is journaled only when
   every stage that stores through the view was instrumented (§5.1).
4. **Fallback measured, not assumed.** The fraction of declarations that fall
   back to whole must be reported per frame; the design must be shown to win at
   the measured rate, as T021 §4.1 required for the CPU-side index. Mapping
   activity is high (895 views/s mapped, 526 unmapped, 70,349 alive in run91),
   so a fallback that fires often is a live possibility.
5. **Equality and no-miss tests before any runtime run**: over random store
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

**T008 is justified only as that conditional ticket**: mechanism chosen, class
restricted, and the two censuses as its first deliverables. It is not justified as
"implement a GPU write journal for one covered store class" with the win already
sized — nothing in either run sizes it, and the review of this report is what
established that.

### The cheapest falsifiable checks, in order

1. **Per-key compare census** — one u64 per (copy, frame line) beside the plan,
   printed per frame. It sizes the win and is what makes any later claim
   falsifiable; without it T008 cannot show a reduction it did not assume.
2. **Class census** — one ordinary approved run with the class carried in
   `stored_views` and printed for the ≥1 MB declarations. Falsifies the GO if
   untyped dword stores are not the dominant class for this heap.
3. **Unit equality** — random store sequences through one view, journaled versus
   whole-span: same fetched pieces, and strictly fewer compared pieces at least
   once.
4. **No-miss on identical bytes** — a store that rewrites the same bytes must
   still be visited (the compare cannot tell it wrote nothing); assert the piece
   is in the journal.
5. **Fallback** — a shader whose `stored_views` is `None`, a class-2 store, and a
   cached pre-instrumentation shader must each produce a whole declaration; the
   compare must then equal today's block for block.
6. **Ordering** — a mark written by a submission's list must be visible to that
   submission's compare, and a mark written after the compare must not be
   cleared by it.
7. **Replay** — the measured bracket (a 16-piece joined span to the 80,736-piece
   ceiling) with the fetched floor (≈24 pieces' worth run91, ≈52 run89), through
   both paths, reporting pieces and ns at each end; it must beat the whole span at
   the measured fallback rate and at the measured key size, not at an assumed
   one.
8. **Runtime A/B is not this ticket's** — T008's text puts net-GPU validation in
   T018, and T017's protocol plus the user's separate green light govern it.

## 8. What cannot be counted, and the smallest counters that would

1. **The key's pieces per frame.** This is the number the whole decision turns
   on and no counter answers it. The two candidates are both unusable (§1.1);
   one u64 per (copy, frame line) taken where `card_before` builds the plan
   (`host.rs:5188-5205`) and printed beside `wide_write`'s entry closes it. It is
   T008's first deliverable, ahead of the journal.
2. **Which instruction class writes this heap.** No counter keys stores by class
   or by view. The one-line extension in §7.2 closes it.
3. **Why the two census figures disagree.** `card compare by declaration`
   (`CARD_KINDS`) and `host copies in the card's memory` (`CARD_STATS[2]`,
   "pieces compared on the card") are incremented at the same two sites with the
   same quantity (`host.rs:5459-5460`, `host.rs:5926-5927`), but they are drained
   at different cadences — `card_stats()` before the five-second gate
   (`host.rs:10984`), `card_kinds()` inside it (`host.rs:11091`) — and both are
   divided by a `frames` count that is reset at every printed line
   (`host.rs:10868-10882`). Their ratio in one window runs 1.00–19.16 in run91
   (median 4.58 over twelve windows) and 1.15–13.21 in run89 (median 5.09 over
   nineteen), so it is not a constant that could be corrected for; CARD_KINDS[0]
   itself is 0 in run91's 8 menu windows and 2,278–346,735 in its 12 windows with
   data. The ratio is `CARD_KINDS[0] / CARD_STATS[2]`: whole-buffer-declared
   pieces against compared pieces. No rate is taken from `CARD_KINDS`; §4 quotes
   its absolute left-out line figures only as relative sizes, each a five-second
   accumulation over one line's frames. T036 formalizes that drained,
   non-comparable basis. The repeated pin at 41,918–41,922 (run91) /
   41,843–41,924 (run89) is not interpreted as a heap share or capacity ceiling.
4. **Pieces actually written.** `traffic` counts what was *fetched* (differed),
   not what was stored; a store that changes nothing is invisible. The fetched
   volume is therefore a floor on the journal's size, and the true written set is
   between that floor (≈24 pieces' worth run91, ≈52 run89) and "as many as the
   span", with nothing measuring where inside.
5. **A per-declaration compare time.** The card's clock line attributes nothing,
   and the compare is inside the same queue as everything else. A counter beside
   the compare list's fence would price it; the 5–10 ms figure in §6 is another
   workload's.
6. **This allocation's share of the fetched pieces.** `traffic` is per copy and
   does separate the heap (124.5 distinct pieces a window with data in run91, 126
   in run89), but the per-frame compare counters are not keyed by range, so how
   much of the frame's compare and of its fetches this heap owns cannot be read.

## 9. Limits

- **The magnitude is bracketed, not measured.** The key's declared span (80,736
  pieces / 5,291 MB a frame in run91) is an upper bound on its compare cost. At
  the other end the only floor the evidence gives is the 1 MiB that admits a
  declaration to the counter (16 pieces); a joined span may cost anywhere between
  that and the copy's full 2,784 pieces, and no counter records the length of any
  one measured declaration. Every statement about the win in this note is
  conditional on T008's per-key census.
- **Two samples, two runs, one line each.** The declaration rate is a count taken
  on one ~1 s line of a drifting quantity (`late_line` runs before the five-second
  gate, and its counter is divided by that line's frames): 29.0 in run91 against
  17.6 in run89, and run89 is the *heavier* workload (7,040 title copies a frame
  against 4,743, 27.6 submissions against 19.8), so the rate does not follow the
  workload. Both rates are per-frame under their own denominator; neither is a
  session average.
- **run91 crashed** (T034's guard bug) 2 m 03 s in. Its compare windows are all
  before the crash and its verifier had zero disagreements, but it is a short
  window of a scene, not a session.
- **No FPS claim and no net-GPU claim.** The reduction is in pieces and card
  reads. Whether it moves a frame depends on the card's bandwidth headroom and on
  what else runs in the same queue — T018's question.
- **The class choice is a bet on the measured shape, not on the class mix.**
  §7.2 is what turns it into a measurement.
- **Nothing here touches the CPU-side cycle** of T005/T021/T006, and the GPU
  journal does not replace it: a shader write still arrives in title memory
  through the fetch and the landing, which the guards and the journal never see.
