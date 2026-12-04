//! Diagnostics: the card census (T008) — what the compare of a copy's pieces
//! costs, and what a write journal for untyped dword stores would take out of
//! it, per copy.
//!
//! The compare hashes the 64 KiB pieces of a copy that a draw or dispatch
//! declared, and the gate that decides whether a journal is worth building
//! (`run-dirs/fleet/t008-findings.md` §5) is read per copy, a frame at a time:
//! how many pieces the plan declares, how many of those the compare pays for,
//! how many a dword journal would cover, what the fallback is made of, and
//! what one atomic mark per store site would cost. Nothing here is keyed by
//! anything but the copy (`shadow.span()`), printed `{start:#x}+{len:#x}` — the
//! key `traffic` prints, so the fetched pieces it counts join offline.
//!
//! Three sides of the same copy are counted, and they are deliberately
//! separate calls because they are known at different places:
//!
//! - [`planned`], once per joined `CardRange` in the plan's build loop: the
//!   post-join declarations, the pieces they declare, the pieces the compare
//!   pays for (compared against the pieces fetched whole), the pieces a dword
//!   journal covers, and the pieces the picked look declared.
//! - [`pending`], once per draw or dispatch: the store sites the shader
//!   executes, times its invocations, which is the journal's marks ceiling. A
//!   draw's invocations are rasterization-dependent, so it reports `None` and
//!   is counted but left out of the ceiling.
//! - [`declaration`], once per declaration before the join: the count the plan
//!   cannot see, with its store class and the pipeline's stage, so a copy's
//!   "29 declarations" can be read against what they were made of.
//!
//! Cadence (T036's rule, §2.4): [`line`] is the only drain and the only
//! printer, called once per meter interval — the meter's lines are made when a
//! second of frames has elapsed (`Meter::line_due`, `host.rs`), not once a
//! frame, and this module calls one such interval a tick — with that
//! interval's own frame count. Nothing else divides a census counter, and no
//! counter is drained inside a five-second block. Three tests read `host.rs`
//! and hold that:
//!
//! - `tests::the_drain_is_one_call_at_the_meter_lines_site` — exactly one
//!   `cardcensus::line(frames);`, in the meter's closure beside
//!   `late_line(frames)`, in that closure's own body rather than a block
//!   inside it, and so made once per meter interval; not in `fn late_line`,
//!   which returns early under `VICTORY_GPU_TIMING` and `VICTORY_LATE_WAIT=0`
//!   and would leave the counters counting with no drain; not inside a
//!   five-second block. Zero calls fail: a census without a drain is not a
//!   census.
//! - `tests::the_contract_accepts_the_real_source_with_the_call` — the same
//!   contract on `host.rs` with the call put where it stands, so what stands
//!   between the source and green is the call and not a scanner that cannot
//!   read the file. It also fails if the call is in `host.rs` while an
//!   `#[ignore]` naming this ticket is on the test above: the attribute has to
//!   go with the call, or the merged gate reports one ignored test and passes.
//!   The attribute is gone: the call stands beside `late_line(frames)`.
//! - `tests::a_five_second_gate_cannot_hide_a_drain` — the five-region
//!   detector, with the real `card_kinds()` drain as its positive control.
//!
//! `VICTORY_CARD_CENSUS` (`0` turns it off; `VICTORY_AB` flips it while the
//! title runs) is the kill switch. Off, the line and its sort are skipped and
//! nothing else: every declaration and every pending still takes the map's
//! lock and still counts, and the map is still drained and dropped each tick.
//! The switch saves the print, not the cost of the call sites — bounded either
//! way. The module is a `diagnostics` build's, so a production build compiles
//! none of it, call sites included.
//!
//! Printing, one line per interval and only when the map held something:
//!
//! ```text
//! card census per frame: 2 copies, 31 declarations, 80100 pieces declared (5249.4 MB), 79800 compared (5229.8 MB); journal-covered 97.8% (78300 pieces), fallback 2.2% (1800 pieces: unknown view 1100, unknown stage 0, other class 400, no twin 300); marks at most 353 (compute 353, pixel unbounded 1); dword-only 78300 / 80000 declared; the most:
//!   0x88af0000+0xae00000: 80000 pieces, 30 declarations, 79700 compared, 0 picked, 98% covered (cs 78300/ps 0), marks<=353, dword-only 78300 / 80000 declared, stages cs, pre-join 29 (79700 pieces: dword 27, atomic 1, none 1), fallback 1700 (view 1000, stage 0, class 400, no twin 300)
//!   0x10000+0x200000: 100 pieces, 1 declaration, 100 compared, 100 picked, 0% covered (cs 0/ps 0), marks<=0+gfx, dword-only 0 / 0 declared, stages ?, pre-join 0 (no declarations recorded), fallback 100 (view 100, stage 0, class 0, no twin 0) (VICTORY_CARD_CENSUS)
//! ```
//!
//! `covered (cs A/ps B)` is the covered pieces split by the stage that
//! declared them: §5's `M` is the compute share of the covered pieces (a
//! pixel stage's marks are the rasterizer's, so a copy covered mostly by pixel
//! has no computable ceiling), and it cannot be recovered from anything else on
//! the line.
//!
//! `fallback N (view A, stage B, class C, no twin D)` is the same partition
//! per key, because §5's `U` is read per copy and not over the frame: `A`, `B`
//! and `D` are the three ways a piece cannot be named — an unknown view, an
//! unknown stage, and a compare that never ran — so a key's `U` is
//! `(A + B + D) / its pieces`, and `C` is what makes the four add up to `N`.
//! (`dynamic index`, §2.3's fourth way, has no bucket yet: it needs a flag
//! [`planned`] has no argument for, so it is carried to the round that changes
//! that signature.)
//!
//! `no twin` is both of the plan's reasons at once — no "before" side to compare
//! against, and no room left in the compare's results — because the plan decides
//! with one bool (`compared`), and the two cannot be told apart without a flag
//! [`planned`] has no argument for. `U` counts both, which is the conservative
//! direction; the line does not pretend to separate them.
//!
//! `dword-only A / B declared` is §8 (b): the conservative, piece-level share
//! of the journal question, over the pieces **named** — the token the line
//! prints is `declared`, but the field is the distinct pieces at least one
//! declaration named, counted once: the set a journal could cover. It is not
//! §5's gate `D`, and this module does not call it the gate's unit: `D`'s
//! denominator is the head's per-frame sum of joined-range pieces, while `B` is
//! a pre-join, per-copy set of distinct pieces, so the same copy can print
//! 34 686 `pieces declared` at the head and carry `B ≤ 2 784` in its pair. The
//! pair's share is therefore systematically the larger of the two — and it is
//! the one §8 says decides whether any journal work follows: §5.3's model puts
//! the safe (per-piece) share far below the declaration-level 0.232 the same
//! run printed, and only a measured pair can say where it really sits. `B` is
//! never the copy's piece count either: a copy of 80 000 pieces with one piece
//! declared prints `1 / 1`, not `1 / 80000`. [`mask`] holds the per-copy grid
//! that makes the pair: a piece is not declared, then dword-only, then other
//! for good — a later non-dword, union, or unnameable declaration (a
//! `Stage::Unknown` one included, which is what [`why`] does to coverage)
//! clears a piece, and nothing clears it back. The pre-join class counts cannot
//! stand in for this: they count declarations, not the pieces those
//! declarations touch, and a piece declared five times is one piece.
//!
//! Neither number is divided by the interval's frames, unlike every count
//! beside it: they are a set of the copy's pieces, and a copy does not grow
//! with the frame rate. `B` is at most the copy's own grid — its bytes cut at
//! multiples of 64 KiB of title memory and clipped to the copy (`pieces_of` of
//! the key the line prints), the same cut `host::upcheck::piece_index` and
//! `shadow::pieces_of` use, which is `len / 64 KiB` only for an aligned copy.
//! Read `B` against that grid, never against the `N pieces` field beside it:
//! that field is the tick's per-frame sum of joined-range pieces
//! (`Copy::pieces`), which can exceed the grid, so a copy with a few pieces
//! named can show a high share over very little of itself — `100 / 100` on a
//! copy of 80 000 pieces. The mask costs two bits a piece,
//! four to a byte — 696 B for the widest copy run109 printed (2 784 pieces),
//! 2 KiB at [`MASK_PIECES`], the cap — allocated once per copy by the first
//! declaration that touches it. A copy wider than the cap allocates nothing,
//! and its line prints `dword-only ? / N declared` with the refusal named, `N`
//! being the copy's piece count rather than a share over bytes nothing
//! measured. One tick holds at most [`MAX_SPANS`] copies, so its masks are at
//! most 8 MiB in all.
//!
//! Against §2.3's sketch this adds the fields the counters really have —
//! `picked`, the covered split, the pre-join count with what it declared and of
//! what classes, the per-key fallback with its four counts, an `unknown stage`
//! fallback bucket, a `no twin` one, `+gfx` on a copy whose marks no
//! ceiling covers, and the per-copy `dword-only A / B declared` pair — so the
//! four fallback buckets and the covered share
//! partition the declared pieces exactly. The fallback's pieces are printed,
//! not only its rate: four rounded percentages need not add up to the rounded
//! whole, and the counts do. §2.3 prints the `Why::Whole` number twice, once as
//! `fetched whole` and once in the fallback; this line names it once, `no
//! twin`, because the plan's only two reasons to leave a range out of the
//! compare are a missing "before" side and a full results room: nothing is
//! fetched whole by choice, and those pieces are unknown rather than skipped.
//!
//! The rates are of the declared pieces and are exact; the counts are per
//! frame, each rounded once and every total the sum of the counts printed
//! beside it, so a partition adds up on the line even when the interval held
//! more than one frame. Across lines the totals can still differ by a piece or
//! two for the same reason (a per-key count is rounded per key, the frame's is
//! rounded once); at one frame per interval nothing is rounded at all.
//!
//! What is not here yet: `dynamic index` (a view whose descriptor is picked by
//! a computed index), which needs a flag [`planned`] has no argument for — it
//! reads as whatever its class says, and §2.3's term has no count. The stage a
//! table view declares with is `draw.rs`'s, carried to the joined range.
//! Not wired either: nothing on the host side calls [`mask`] with a
//! declaration's `from`/`to` yet, so until the host passes them beside
//! [`declaration`] every copy line and the head print `0 / 0`. That is
//! **unwired**, not a measured zero — the pair means nothing until the first
//! run prints one over a copy with declarations on it.
//!
//! What the plumbing does to `D` itself, in the fail-closed direction and
//! visible on the first run: an extent declared once by a classed view and once
//! by one the translation could not name is `unknown view` — the join keeps
//! `StoreClass::NONE` absorbing, since `or`'s identity would otherwise let the
//! classed declaration speak for bytes nothing named — and an extent declared
//! from both a compute command and a pixel one is `unknown stage`. Both entered
//! the counts only when the list's dedupe started keying on the class and the
//! stage, so `D` drops for the placed and planned-copy extents this ticket
//! begins to see, for a reason that is not the dword share at all. §5's gate
//! must read the first run's numbers with that in mind.
//!
//! What `marks` does not cover, and so what makes it a floor rather than a
//! ceiling for the copies it touches: a draw's invocations (the rasterizer's),
//! an indirect dispatch's (the argument buffer's, known only when the card runs
//! it — `draw.rs` binds one and calls no [`pending`] for it, so its sites are
//! dropped at the next `bind`), and a stage whose stores the translator could
//! not name (it contributes no sites). §5's `M` is an upper bound only where
//! every command that declared through the copy could be counted.

#![allow(
    dead_code,
    reason = "T008c calls these from the plan, the declaration path and the \
              per-draw pendings (host.rs, draw.rs); this module landed its \
              counters with their tests first"
)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Mutex;

use victory_shader::emit::store::StoreClass;

/// A compare piece: the 64 KiB unit the card's compare counts and `traffic`
/// reports fetched pieces in.
const PIECE: f64 = 65536.0;

/// The same piece in bytes, as the integer the mask's grid indexes by.
const PIECE_BYTES: u64 = 65536;

/// How many copies the line names: the heaviest by declared pieces.
const TOP: usize = 8;

/// The most copies one tick keeps. A tick that names more than this is not a
/// scene (a bad address would make one), and the map is drained once a tick
/// anyway: this is the bound on a single tick, not on the run.
const MAX_SPANS: usize = 4096;

/// The most pieces one copy's mask will allocate for: 8 192 64 KiB pieces, a
/// 512 MiB copy. The widest copy run109 printed is the gate's key at 2 784
/// pieces (696 B of mask), and the rest are under 1 000; nearly three times
/// the widest is headroom, not a guess at a bigger scene. A copy above it allocates
/// nothing and the line prints `dword-only ? / N declared` with the refusal
/// named ([`Refused::Cap`]), so one tick's masks are at most
/// `MAX_SPANS × MASK_PIECES / 4` = 8 MiB — two bits a piece, four to a byte.
const MASK_PIECES: usize = 8192;

/// The mask's three states, two bits a piece. Only one move is possible —
/// [`UNDECLARED`] to [`DWORD_ONLY`] or [`OTHER`], and [`DWORD_ONLY`] to
/// [`OTHER`] — because a piece a non-dword declaration touched may never be
/// journaled on the strength of a later dword one.
const UNDECLARED: u8 = 0;
const DWORD_ONLY: u8 = 1;
const OTHER: u8 = 2;

/// The stage of the pipeline whose declarations a copy's pieces come from:
/// what decides whether a marks ceiling can be computed at all. A draw's
/// invocations are the rasterizer's business, so its marks are counted and
/// left out of the gate (§5's pixel share); a stage whose stores the
/// translator could not name makes the piece unknown (T007 §5.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    Compute,
    Graphics,
    /// A stage of the declaring pipeline whose stores could not be named.
    Unknown,
}

impl Stage {
    const fn bit(self) -> u8 {
        match self {
            Self::Compute => 1,
            Self::Graphics => 2,
            Self::Unknown => 4,
        }
    }
}

/// Where a declared piece went. Exactly one bucket per piece: the buckets
/// partition the declared pieces, so no piece is counted twice and none is
/// lost, and `W` of them is what the line's fallback is made of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Why {
    /// The compare pays for it and a dword journal covers it.
    Covered,
    /// The compare did not run: no "before" side to compare against, or no
    /// room left in the compare's results — the plan's only two reasons to
    /// leave a range out of it. Printed `no twin`, and one of the ways a piece
    /// cannot be named (it is counted with `U`), not a piece fetched by
    /// choice. Never covered.
    Whole,
    /// No store class names the view (`stored_views == None`, or a switch
    /// that turns the comparison off): every view is declared and nothing is
    /// covered.
    UnknownView,
    /// A pipeline with a stage whose stores could not be named: the range
    /// cannot be attributed, so it is not covered.
    UnknownStage,
    /// A class the journal does not write: narrow, typed, atomic, or a union
    /// that holds more than dwords.
    Other,
}

/// How many buckets [`Why`] has.
const WHY: usize = 5;

impl Why {
    const fn at(self) -> usize {
        match self {
            Self::Covered => 0,
            Self::Whole => 1,
            Self::UnknownView => 2,
            Self::UnknownStage => 3,
            Self::Other => 4,
        }
    }
}

/// How many class buckets the pre-join histogram has: one per class, and one
/// for a union of two or more.
const CLASSES: usize = 7;
const CLASS_NAMES: [&str; CLASSES] = [
    "none", "dword", "narrow", "typed", "atomic", "other", "mixed",
];

/// What one copy's plan says, accumulated over the tick's declarations.
#[derive(Default)]
struct Copy {
    /// Joined ranges: the declarations the compare actually pays for.
    declarations: u64,
    /// Pieces declared, after the join.
    pieces: u64,
    /// Pieces the compare pays for.
    compared: u64,
    /// Pieces a dword journal covers.
    covered: u64,
    /// Those covered pieces by the stage that declared them: compute first,
    /// pixel second. It is what §5's `M` is read from — the compute share of
    /// the covered pieces, because a pixel stage's marks are bounded by the
    /// rasterizer and cannot be counted — and it has to be counted where the
    /// stage is still known. The two sum to [`Copy::covered`]: only a
    /// [`Why::Covered`] piece is counted, and a covered piece is never
    /// [`Stage::Unknown`].
    covered_by_stage: [u64; 2],
    /// Pieces the picked look (`crate::picked`) declared.
    picked: u64,
    /// Pieces per [`Why`] bucket; they sum to `pieces`.
    why: [u64; WHY],
    /// The stages that declared pieces of this copy, a [`Stage::bit`] each.
    stages: u8,
    /// The per-piece mask: how many of the copy's own 64 KiB pieces are
    /// dword-only, and how many were named at all — §8 (b)'s safe piece-level
    /// share (`run-dirs/fleet/journal-granularity.md`), the pre-join named set,
    /// not the gate's `D`. Not divided by the interval's frames: it is a set of
    /// the copy's pieces, not a rate.
    mask: Mask,
}

/// One copy's per-piece mask: what the tick's declarations said about each
/// 64 KiB piece of it.
///
/// A piece has one of three states and only ever moves one way: not declared,
/// dword-only (every declaration touching it was exactly [`StoreClass::DWORD`]
/// through a stage that is not [`Stage::Unknown`]), and other (a non-dword, a
/// union, or a declaration from a stage that could not be named touched it —
/// and it stays other). The two declared states are counted as they change,
/// so the pair is read without a popcount over the bits.
///
/// Memory: two bits a piece, four to a byte — one cell per piece of the copy's
/// own grid, 696 B for run109's widest copy (2 784 pieces) and 2 KiB at
/// [`MASK_PIECES`], the cap. They are allocated once per copy, by the first
/// declaration that touches it, and never above the cap: a wider copy holds no
/// bits at all and the line prints `dword-only ? / N declared` with the refusal
/// named ([`Refused`]), never a number nothing measured. A tick holds at most
/// [`MAX_SPANS`] copies, so its masks are at most 8 MiB, and only the copies
/// a declaration named hold any.
#[derive(Default)]
struct Mask {
    /// Two bits a piece, packed four to a byte: empty until the first
    /// declaration touches the copy, and empty when the mask was refused.
    bits: Vec<u8>,
    /// Pieces in the dword-only state.
    dword_only: u64,
    /// Pieces declared at all: the two declared states, counted once.
    declared: u64,
    /// Why there is no mask for this copy, if there is none.
    refused: Option<Refused>,
}

impl Mask {
    /// The pair the line prints: `dword-only A / B declared`, or the named
    /// unknown of a refused copy. `pieces` is the copy's own piece count — the
    /// most it could have declared — printed as `N` in place of a denominator
    /// no mask measured.
    fn printed(&self, pieces: u64) -> String {
        match self.refused {
            None => format!(
                "dword-only {} / {} declared",
                self.dword_only, self.declared
            ),
            Some(Refused::Cap) => format!(
                "dword-only ? / {pieces} declared (mask refused: copy {pieces} pieces over the \
                 {}-piece cap)",
                MASK_PIECES
            ),
            Some(Refused::Beyond) => format!(
                "dword-only ? / {pieces} declared (mask refused: a declaration lies outside the \
                 copy)"
            ),
            Some(Refused::Alloc) => format!(
                "dword-only ? / {pieces} declared (mask refused: the mask's allocation failed)"
            ),
        }
    }
}

/// Why a copy has no mask: all three are refusals, not guesses, and the line
/// names the one that happened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Refused {
    /// The copy is wider than [`MASK_PIECES`]: nothing is allocated.
    Cap,
    /// A declaration's extent is not inside the copy, so the grid it indexes
    /// is not the copy's: nothing may be counted over it.
    Beyond,
    /// The mask's own allocation could not be made.
    Alloc,
}

/// What the tick's draws and dispatches would cost a journal of this copy.
#[derive(Default)]
struct Pending {
    /// Marks at most: store sites times invocations, over the dispatches.
    marks: u64,
    /// Draws that declare through this copy: their marks are bounded by the
    /// rasterizer, not by a count, so no ceiling covers them.
    unbounded: u64,
}

/// The pre-join side: what the declarations were, which the plan cannot see.
#[derive(Default)]
struct Declaration {
    /// Declarations before the join.
    all: u64,
    /// Pieces they declared, before the join.
    pieces: u64,
    /// Declarations per class bucket.
    classes: [u64; CLASSES],
    /// The stages that declared, a [`Stage::bit`] each.
    stages: u8,
}

/// One copy's three sides.
#[derive(Default)]
struct Span {
    copy: Copy,
    pending: Pending,
    declared: Declaration,
}

/// The tick's census, drained by [`line`].
fn spans() -> &'static Mutex<Option<HashMap<(u64, u64), Span>>> {
    static SPANS: Mutex<Option<HashMap<(u64, u64), Span>>> = Mutex::new(None);
    &SPANS
}

/// Whether the census prints. Set once from `VICTORY_CARD_CENSUS` (on unless
/// `0`), `VICTORY_AB`-flippable in a diagnostics build (`toggled!`).
fn on() -> bool {
    #[cfg(test)]
    {
        if OFF.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
    }
    // By its crate path: `switch` is declared after this module, so the bare
    // name would not resolve (every call site in this crate names it so).
    crate::toggled!("VICTORY_CARD_CENSUS")
}

/// The switch as a test flips it (`tests::off_ticks_still_drain`).
#[cfg(test)]
static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One joined range of one copy's plan: what it declares, whether the compare
/// pays for it, whether a dword journal covers it, and what the declaration
/// looked like.
///
/// `ranges` is how many joined ranges the call stands for (one, for a single
/// `CardRange`). `covered` is the plan's answer — the class is only the
/// reason — but it is masked twice: by [`StoreClass::covered`], because a
/// caller cannot claim coverage for a class the journal does not write, and by
/// the stage, because a range declared by a stage whose stores could not be
/// named has no nameable writer and so cannot be covered (T007 §5.1). A
/// covered piece is counted in [`Copy::covered_by_stage`] under the stage that
/// declared it.
pub(crate) fn planned(
    span: (u64, u64),
    ranges: u64,
    pieces: u64,
    compared: bool,
    covered: bool,
    picked: bool,
    class: StoreClass,
    stage: Stage,
) {
    let why = why(compared, covered, class, stage);
    let mut all = spans().lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    if all.len() >= MAX_SPANS && !all.contains_key(&span) {
        return;
    }
    let copy = &mut all.entry(span).or_default().copy;
    copy.declarations = copy.declarations.saturating_add(ranges);
    copy.pieces = copy.pieces.saturating_add(pieces);
    copy.why[why.at()] = copy.why[why.at()].saturating_add(pieces);
    if compared {
        copy.compared = copy.compared.saturating_add(pieces);
    }
    if why == Why::Covered {
        copy.covered = copy.covered.saturating_add(pieces);
        // `Some` for both stages [`why`] can call covered: a covered piece is
        // never `Stage::Unknown` (the veto below in `why`), so the halves sum
        // to `covered` rather than to something smaller.
        if let Some(side) = covered_side(stage) {
            copy.covered_by_stage[side] = copy.covered_by_stage[side].saturating_add(pieces);
        }
    }
    if picked {
        copy.picked = copy.picked.saturating_add(pieces);
    }
    copy.stages |= stage.bit();
}

/// One draw's or dispatch's pendings: `sites` store instructions the program
/// executes, `invocations` how many times each runs (`None` for a draw, whose
/// rate the rasterizer decides).
///
/// The marks ceiling is `sites × invocations`, in `u64`: a compute dispatch of
/// 1024 groups of 64 threads through two sites is 131 072 marks, and a number
/// that would overflow saturates rather than wraps.
pub(crate) fn pending(span: (u64, u64), sites: u32, invocations: Option<u64>) {
    let sites = u64::from(sites);
    let mut all = spans().lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    if all.len() >= MAX_SPANS && !all.contains_key(&span) {
        return;
    }
    let pending = &mut all.entry(span).or_default().pending;
    match invocations {
        Some(invocations) => {
            pending.marks = pending
                .marks
                .saturating_add(sites.saturating_mul(invocations));
        }
        // Counted, and left out of the ceiling: a pixel stage's executions are
        // the rasterizer's, and unmeasurable from here.
        None => pending.unbounded = pending.unbounded.saturating_add(1),
    }
}

/// One declaration before the join: its copy, its class, the stage of the
/// pipeline that made it, and the pieces it declares.
///
/// This is the side a plan cannot see — whether 29 joined ranges were made of
/// one declaration or 29 — and the class histogram the coverage rate is
/// explained by.
pub(crate) fn declaration(span: (u64, u64), class: StoreClass, pipeline_stage: Stage, pieces: u64) {
    let mut all = spans().lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    if all.len() >= MAX_SPANS && !all.contains_key(&span) {
        return;
    }
    let declared = &mut all.entry(span).or_default().declared;
    declared.all = declared.all.saturating_add(1);
    declared.pieces = declared.pieces.saturating_add(pieces);
    let slot = class_slot(class);
    declared.classes[slot] = declared.classes[slot].saturating_add(1);
    declared.stages |= pipeline_stage.bit();
}

/// Whether a declaration's extent `[from, to)` lies wholly in the copy `span`
/// `(start, len)` — the guard the host's pre-join [`mask`] call stands under.
///
/// Wholly inside is `from >= start && to <= start + len && to >= from`: a
/// declaration that ends exactly at the copy's end is inside (a whole-copy
/// view, and the shape most of a copy's denominator rests on), `to == from` is
/// inside and names no piece, and a reversed or partly-outside extent is not.
/// The subtraction the caller makes next — `from - start` — is safe because
/// `from >= start` is decided here.
///
/// The guard is this function rather than the inline chain it replaced so the
/// arithmetic has one home and a numeric test
/// (`a_declaration_is_in_the_copy_only_when_its_whole_extent_is`, in this
/// module's tests): a condition written in `host.rs` can only be read as text,
/// and `<=` → `<` there survived every test — dropping the whole-copy
/// declaration, and with it most of a copy's denominator.
pub(crate) fn in_copy(from: u64, to: u64, span: (u64, u64)) -> bool {
    let (start, len) = span;
    from >= start && to <= start + len && to >= from
}

/// One declaration's extent against the copy: the pieces `[from, to)` of the
/// copy's own grid it touches, `from` and `to` byte offsets from the copy's
/// start, and the class and stage that decide what those pieces may ever be.
///
/// Called once per declaration before the join, beside [`declaration`] — which
/// keeps the count and the class histogram — because the plan cannot see which
/// pieces a declaration touched once the join has merged them, and the gate's
/// safe share is a per-piece question (`journal-granularity.md` §8).
///
/// A piece is [`DWORD_ONLY`] while every declaration touching it is exactly
/// [`StoreClass::DWORD`] through a stage that is not [`Stage::Unknown`] — the
/// same veto [`why`] puts on coverage, so the mask cannot be less conservative
/// than the gate it feeds — and [`OTHER`] once any other declaration (a
/// non-dword class, a union, or an unnameable stage) touches it, for good. The
/// two counters move with the states, so the pair is read without a popcount.
/// The pair it feeds is `dword-only / declared` over the declared set — §8 (b),
/// not the gate's `D`: `declared` counts the pieces at least one declaration
/// named, never the copy's piece count, which only bounds it from above.
///
/// The bits are allocated by the first declaration that touches the copy, two
/// a piece and four to a byte, and never above [`MASK_PIECES`]. Nothing is
/// allocated and the pair becomes `?` with the reason named if the copy is
/// wider than the cap, if a declaration's extent is not inside the copy, or if
/// the allocation itself cannot be made — three refusals, never a share over a
/// grid the mask did not hold. `to == from` touches no piece and declares none;
/// a reversed extent (`to < from`) is refused like one outside the copy.
pub(crate) fn mask(span: (u64, u64), from: u64, to: u64, class: StoreClass, stage: Stage) {
    let mut all = spans().lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    if all.len() >= MAX_SPANS && !all.contains_key(&span) {
        return;
    }
    let (start, len) = span;
    let pieces = pieces_of(span);
    let mask = &mut all.entry(span).or_default().copy.mask;
    // A refusal is the copy's answer for the tick: the first one stands, and
    // the line names it rather than mixing a count with a grid that is not
    // the copy's.
    if mask.refused.is_some() {
        return;
    }
    if pieces > MASK_PIECES as u64 {
        // Nothing to zero, unlike `Beyond` below: the cap is decided before a
        // single piece is counted, and a span's piece count cannot change
        // between calls, so a copy refused here already holds `declared == 0`,
        // `dword_only == 0` and no bits. The invariant is why this arm can
        // return bare and still leave the pair unreadable rather than partial.
        mask.refused = Some(Refused::Cap);
        return;
    }
    if from > len || to > len || to < from {
        // Not the copy's grid: whatever these offsets index, it is not the
        // pieces the compare cuts, so nothing may be counted over it — and
        // unlike the cap, this can arrive after declarations were counted, so
        // the counts are cleared: a partial count printed beside a `?` would
        // read as a share of a grid nothing measured.
        mask.refused = Some(Refused::Beyond);
        mask.bits = Vec::new();
        mask.dword_only = 0;
        mask.declared = 0;
        return;
    }
    if to == from {
        // A declaration that touches no byte touches no piece.
        return;
    }
    if mask.bits.is_empty() {
        let cells = pieces.div_ceil(4) as usize;
        let mut bits: Vec<u8> = Vec::new();
        // Refused, not retried: an allocation that cannot be made leaves the
        // pair unknown, which is a printed `?`, not a number read from an
        // empty grid.
        if bits.try_reserve_exact(cells).is_err() {
            mask.refused = Some(Refused::Alloc);
            return;
        }
        bits.resize(cells, 0);
        mask.bits = bits;
    }
    let wanted = if class.covered() && stage != Stage::Unknown {
        DWORD_ONLY
    } else {
        OTHER
    };
    // The copy's own grid, cut where the compare cuts it: piece 0 is the piece
    // holding offset 0, and the count is `pieces_of` — the ledger's
    // `piece_index` arithmetic, on a copy-relative offset.
    let base = start / PIECE_BYTES;
    let first = (start + from) / PIECE_BYTES - base;
    let last = (start + to - 1) / PIECE_BYTES - base;
    for index in first..=last {
        let at = index as usize;
        let shift = (at % 4) as u32 * 2;
        let state = (mask.bits[at / 4] >> shift) & 3;
        if state == OTHER {
            // Final: nothing a later declaration says buys the piece back.
            continue;
        }
        if state == DWORD_ONLY {
            if wanted == OTHER {
                mask.dword_only = mask.dword_only.saturating_sub(1);
                mask.bits[at / 4] = (mask.bits[at / 4] & !(3u8 << shift)) | (OTHER << shift);
            }
            continue;
        }
        debug_assert_eq!(state, UNDECLARED, "the third state is the undeclared one");
        // The first declaration to touch the piece declares it, and only a
        // dword one makes it dword-only.
        mask.declared = mask.declared.saturating_add(1);
        if wanted == DWORD_ONLY {
            mask.dword_only = mask.dword_only.saturating_add(1);
        }
        mask.bits[at / 4] = (mask.bits[at / 4] & !(3u8 << shift)) | (wanted << shift);
    }
}

/// How many pieces a copy of `(start, len)` has in the compare's grid: the
/// pieces cut at multiples of 64 KiB of title memory, clipped to the copy, so
/// piece 0 holds offset 0 whatever the copy's alignment — the count
/// `host::upcheck`'s `piece_index` indexes, and the one `shadow`'s `pieces_of`
/// yields. Not `len / 64 KiB` for a copy that does not begin on a boundary.
fn pieces_of((start, len): (u64, u64)) -> u64 {
    if len == 0 {
        return 0;
    }
    let piece = PIECE_BYTES as usize;
    let (start, len) = (start as usize, len as usize);
    ((start + len - 1) / piece - start / piece) as u64 + 1
}

/// The one drain and the one printer: what the meter interval since the last
/// call counted, over that interval's own `frames` — never a five-second
/// block's (§2.4).
///
/// Called with the census off, the map is still drained and dropped: the
/// growth is bounded whether or not the line is printed, and the cost of the
/// tick's declarations and pendings — one lock and one map entry each — was
/// paid before this call either way. The switch saves the line, not the
/// counters.
pub(crate) fn line(frames: f64) {
    for text in drained(frames) {
        tracing::info!("{text}");
    }
}

/// [`line`]'s work, as the lines it would print: nothing when the tick is
/// empty or the census is off, and in either case nothing left behind.
fn drained(frames: f64) -> Vec<String> {
    let all = take();
    if all.is_empty() || !on() {
        return Vec::new();
    }
    render(&all, frames)
}

/// Everything the tick counted, dropped.
fn take() -> HashMap<(u64, u64), Span> {
    spans()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .unwrap_or_default()
}

/// The line, from what was drained.
fn render(all: &HashMap<(u64, u64), Span>, frames: f64) -> Vec<String> {
    // A tick that counted no frame divides by one, as `traffic` does: never by
    // zero.
    let frames = frames.max(1.0);
    let mut copies: Vec<((u64, u64), &Span)> = all.iter().map(|(&span, s)| (span, s)).collect();
    copies.sort_by_key(|&(span, s)| (std::cmp::Reverse(s.copy.pieces), span));

    let mut declarations = 0u64;
    let mut declared = 0u64;
    let mut compared = 0u64;
    let mut covered = 0u64;
    let mut why = [0u64; WHY];
    let mut marks = 0u64;
    let mut unbounded = 0u64;
    for (_, s) in &copies {
        declarations = declarations.saturating_add(s.copy.declarations);
        declared = declared.saturating_add(s.copy.pieces);
        compared = compared.saturating_add(s.copy.compared);
        covered = covered.saturating_add(s.copy.covered);
        for (total, &n) in why.iter_mut().zip(s.copy.why.iter()) {
            *total = total.saturating_add(n);
        }
        marks = marks.saturating_add(s.pending.marks);
        unbounded = unbounded.saturating_add(s.pending.unbounded);
    }

    let per_frame = |n: u64| n as f64 / frames;
    // A count, rounded to the interval's frames once and then printed as an
    // integer. Rounded through this, a partition always adds up to its total
    // on the line: four buckets of a third of a piece a frame print `0` each
    // and a fifth independent rounding of their sum would print `1` beside
    // them (`a_multi_frame_tick_s_parts_add_up_to_its_whole`). At one frame
    // per interval it is the raw count, so §2.3's shape is unchanged.
    let shown = |n: u64| per_frame(n).round() as u64;
    let mb = |n: u64| per_frame(n) * PIECE / 1e6;
    let copies_text = plural(copies.len() as u64, "copy", "copies");
    let declarations_text = plural(shown(declarations), "declaration", "declarations");
    // The fallback is the four buckets added up, not `declared - covered`: the
    // buckets are the counted thing, and a print that summed them wrongly is
    // what `fallback_reasons_partition_declared_pieces` exists to catch. The
    // four are rounded first and their total is the sum of those four, so the
    // printed parts and the printed total cannot disagree.
    let fallback = why[Why::Whole.at()]
        .saturating_add(why[Why::UnknownView.at()])
        .saturating_add(why[Why::UnknownStage.at()])
        .saturating_add(why[Why::Other.at()]);
    debug_assert_eq!(
        fallback,
        declared.saturating_sub(covered),
        "the four fallback buckets are the declared pieces minus the covered ones"
    );
    let mut head_why = [0u64; WHY];
    for (part, &n) in head_why.iter_mut().zip(why.iter()) {
        *part = shown(n);
    }
    let head_fallback = head_why[Why::Whole.at()]
        .saturating_add(head_why[Why::UnknownView.at()])
        .saturating_add(head_why[Why::UnknownStage.at()])
        .saturating_add(head_why[Why::Other.at()]);
    // The mask's pair over the tick's copies: the same two numbers the copy
    // lines print, added up. A refused copy contributes its piece bound to `N`
    // and no numerator, so the head's share is `?` too — a total over masks
    // that were never allocated is not a number.
    let mut mask_dword = 0u64;
    let mut mask_declared = 0u64;
    let mut mask_refused = 0u64;
    for (span, s) in &copies {
        match s.copy.mask.refused {
            None => {
                mask_dword = mask_dword.saturating_add(s.copy.mask.dword_only);
                mask_declared = mask_declared.saturating_add(s.copy.mask.declared);
            }
            Some(_) => {
                mask_refused = mask_refused.saturating_add(1);
                mask_declared = mask_declared.saturating_add(pieces_of(*span));
            }
        }
    }
    let mask_text = if mask_refused > 0 {
        // The `? / N` total below mixes the two kinds under one word: a
        // measured copy adds its distinct named pieces, a refused one adds its
        // grid bound (`pieces_of(*span)`), because a refused copy named nothing
        // that could be counted. So `N` here is a bound and not a count — which
        // is why the numerator is `?` and the text names the refusal rather
        // than printing a share over it.
        format!(
            "dword-only ? / {mask_declared} declared (mask refused on {} {})",
            mask_refused,
            plural(mask_refused, "copy", "copies")
        )
    } else {
        format!("dword-only {mask_dword} / {mask_declared} declared")
    };
    let mut lines = Vec::with_capacity(TOP + 1);
    lines.push(format!(
        "card census per frame: {} {copies_text}, {} {declarations_text}, {} pieces declared ({:.1} MB), \
         {} compared ({:.1} MB); journal-covered {:.1}% ({} pieces), \
         fallback {:.1}% ({} pieces: unknown view {}, unknown stage {}, other class {}, \
         no twin {}); marks at most {:.0} (compute {:.0}, pixel unbounded {}); {mask_text}; the most:",
        copies.len(),
        shown(declarations),
        shown(declared),
        mb(declared),
        shown(compared),
        mb(compared),
        percent(covered, declared),
        shown(covered),
        percent(fallback, declared),
        head_fallback,
        head_why[Why::UnknownView.at()],
        head_why[Why::UnknownStage.at()],
        head_why[Why::Other.at()],
        head_why[Why::Whole.at()],
        per_frame(marks).ceil(),
        per_frame(marks).ceil(),
        unbounded,
    ));

    for (span, s) in copies.iter().take(TOP) {
        let c = &s.copy;
        let stages = c.stages | s.declared.stages;
        let declarations_text = plural(shown(c.declarations), "declaration", "declarations");
        let mask_text = c.mask.printed(pieces_of(*span));
        let mut text = format!(
            "  {}: {} pieces, {} {declarations_text}, {} compared, {} picked, \
             {}% covered (cs {}/ps {}), marks<={:.0}{}, {mask_text}, stages {}",
            key(*span),
            shown(c.pieces),
            shown(c.declarations),
            shown(c.compared),
            shown(c.picked),
            whole_percent(c.covered, c.pieces),
            shown(c.covered_by_stage[0]),
            shown(c.covered_by_stage[1]),
            per_frame(s.pending.marks).ceil(),
            if s.pending.unbounded > 0 { "+gfx" } else { "" },
            stage_labels(stages),
        );
        // The pre-join side: how many declarations the joined ranges were made
        // of, what they declared, and of what classes — what the join took out.
        // The parenthetical is printed even when nothing was declared before
        // the join, so the switch marker that closes the block always follows
        // a class group and is never read as one.
        let _ = write!(text, ", pre-join {}", shown(s.declared.all));
        if s.declared.all > 0 {
            let _ = write!(
                text,
                " ({} pieces: {})",
                shown(s.declared.pieces),
                class_list(&s.declared.classes)
            );
        } else {
            text.push_str(" (no declarations recorded)");
        }
        // And this copy's own fallback make-up, because §5's `U` is read per
        // key: `view`, `stage` and `no twin` are the three ways a piece cannot
        // be named, and `class` is what makes the four add up to the copy's
        // fallback rather than to less. Same rule as the head: rounded once
        // each, totalled from those.
        let seen = [
            shown(c.why[Why::UnknownView.at()]),
            shown(c.why[Why::UnknownStage.at()]),
            shown(c.why[Why::Other.at()]),
            shown(c.why[Why::Whole.at()]),
        ];
        debug_assert_eq!(
            c.why
                .iter()
                .sum::<u64>()
                .saturating_sub(c.why[Why::Covered.at()]),
            c.pieces.saturating_sub(c.covered),
            "this copy's four fallback buckets are its declared pieces minus the covered ones"
        );
        let _ = write!(
            text,
            ", fallback {} (view {}, stage {}, class {}, no twin {})",
            seen.iter().sum::<u64>(),
            seen[0],
            seen[1],
            seen[2],
            seen[3]
        );
        lines.push(text);
    }
    if let Some(last) = lines.last_mut() {
        last.push_str(" (VICTORY_CARD_CENSUS)");
    }
    lines
}

/// Why a declared piece is not covered, or that it is: the one place the
/// buckets are decided, so they cannot overlap.
fn why(compared: bool, covered: bool, class: StoreClass, stage: Stage) -> Why {
    if !compared {
        // The plan compares a range only when it has a "before" side and room
        // in the results: `compared = false` is no twin (or no room), one of
        // the ways a piece cannot be named, never a piece fetched by choice.
        return Why::Whole;
    }
    // A caller can ask for coverage; it cannot claim it. Only the dword family
    // is ever covered, whatever the plan reports (T008a's `StoreClass`), and
    // never through a stage whose stores could not be named: the writer of the
    // range is not known, so nothing may say the journal would cover it
    // (T007 §5.1). Both are decided here, from what the call already holds.
    if covered && class.covered() && stage != Stage::Unknown {
        return Why::Covered;
    }
    if class.bits() == 0 {
        return Why::UnknownView;
    }
    if stage == Stage::Unknown {
        return Why::UnknownStage;
    }
    Why::Other
}

/// Which half of [`Copy::covered_by_stage`] a covered piece goes in: compute,
/// pixel, or `None` for a stage [`why`] never calls covered.
const fn covered_side(stage: Stage) -> Option<usize> {
    match stage {
        Stage::Compute => Some(0),
        Stage::Graphics => Some(1),
        Stage::Unknown => None,
    }
}

/// The class bucket of `class`: its index in [`CLASS_NAMES`], or the union
/// bucket for a set of two or more.
fn class_slot(class: StoreClass) -> usize {
    match class.bits() {
        0 => 0,  // none
        1 => 1,  // dword
        2 => 2,  // narrow
        4 => 3,  // typed
        8 => 4,  // atomic
        16 => 5, // other
        _ => 6,  // a union of classes
    }
}

/// A copy's key, in `traffic`'s own form (`0x88af0000+0xae00000`), so the two
/// lines join on it offline.
fn key((start, len): (u64, u64)) -> String {
    format!("{start:#x}+{len:#x}")
}

/// `part` of `whole`, in percent; zero of nothing is zero.
fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

/// `part` of `whole`, in whole percent, rounded half up.
fn whole_percent(part: u64, whole: u64) -> u64 {
    if whole == 0 {
        0
    } else {
        part.saturating_mul(100).saturating_add(whole / 2) / whole
    }
}

/// `one` or `many`, for a count the line prints.
fn plural(n: u64, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}

/// The stages of a copy's declarations: `cs`, `gfx`, `?`, or several of them.
fn stage_labels(bits: u8) -> String {
    let mut out = String::new();
    for (bit, label) in [
        (Stage::Compute.bit(), "cs"),
        (Stage::Graphics.bit(), "gfx"),
        (Stage::Unknown.bit(), "?"),
    ] {
        if bits & bit != 0 {
            if !out.is_empty() {
                out.push('|');
            }
            out.push_str(label);
        }
    }
    if out.is_empty() {
        out.push('?');
    }
    out
}

/// The pre-join declarations by class: `dword 27, atomic 2` — the journal's
/// own class first, and "no class at all" last, where it reads as an aside.
fn class_list(counts: &[u64; CLASSES]) -> String {
    let mut out = String::new();
    for i in [1, 2, 3, 4, 5, 6, 0] {
        let n = counts[i];
        if n == 0 {
            continue;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        let _ = write!(out, "{} {n}", CLASS_NAMES[i]);
    }
    if out.is_empty() {
        out.push_str("no class");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        MASK_PIECES, Stage, WHY, Why, declaration, drained, in_copy, key, mask, pending, pieces_of,
        planned, take, why,
    };
    use std::sync::{Mutex, MutexGuard};
    use victory_shader::emit::store::StoreClass as Class;

    /// The census is one process's: the tests take turns, as its caller is one
    /// thread of the frame's.
    fn fresh() -> MutexGuard<'static, ()> {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let _ = take();
        super::OFF.store(false, std::sync::atomic::Ordering::Relaxed);
        turn
    }

    /// The pieces in the drained map's buckets for `span`, before a drain.
    fn buckets(span: (u64, u64)) -> Option<[u64; WHY]> {
        let all = super::spans().lock().unwrap_or_else(|e| e.into_inner());
        all.as_ref()?.get(&span).map(|s| s.copy.why)
    }

    /// The covered pieces of `span` by stage, compute and pixel, before a
    /// drain.
    fn covered_split(span: (u64, u64)) -> Option<[u64; 2]> {
        let all = super::spans().lock().unwrap_or_else(|e| e.into_inner());
        all.as_ref()?.get(&span).map(|s| s.copy.covered_by_stage)
    }

    /// Every byte position `needle` starts at in `text` with its strings and
    /// comments blanked: a call a comment mentions is not a call, and the
    /// positions are the source's own, so an offset found here indexes `text`.
    fn occurrences(text: &str, needle: &str) -> Vec<usize> {
        let code = code(text);
        let needle = needle.as_bytes();
        if needle.is_empty() || code.len() < needle.len() {
            return Vec::new();
        }
        (0..=code.len() - needle.len())
            .filter(|&at| &code[at..at + needle.len()] == needle)
            .collect()
    }

    /// `text` with everything that is not code blanked out — strings, byte
    /// strings, char literals, both comment kinds — keeping byte positions, so
    /// a brace counted here is a brace the compiler saw.
    fn code(text: &str) -> Vec<u8> {
        let bytes = text.as_bytes();
        let mut out = bytes.to_vec();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'/' if bytes.get(i + 1) == Some(&b'/') => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        out[i] = b' ';
                        i += 1;
                    }
                }
                b'/' if bytes.get(i + 1) == Some(&b'*') => {
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                            out[i] = b' ';
                            out[i + 1] = b' ';
                            i += 2;
                            break;
                        }
                        out[i] = b' ';
                        i += 1;
                    }
                }
                b'"' => {
                    // A byte string's `b` is code, its quote is not.
                    out[i] = b' ';
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == b'\\' {
                            out[i] = b' ';
                            if i + 1 < bytes.len() {
                                out[i + 1] = b' ';
                            }
                            i += 2;
                            continue;
                        }
                        let close = bytes[i] == b'"';
                        out[i] = b' ';
                        i += 1;
                        if close {
                            break;
                        }
                    }
                }
                b'\'' => {
                    // A char literal if it closes within four bytes, else a
                    // lifetime's tick, which is code.
                    let closes = match bytes.get(i + 1) {
                        Some(b'\\') => {
                            bytes.get(i + 3) == Some(&b'\'') || bytes.get(i + 4) == Some(&b'\'')
                        }
                        Some(_) => bytes.get(i + 2) == Some(&b'\''),
                        None => false,
                    };
                    if !closes {
                        i += 1;
                        continue;
                    }
                    let mut j = i;
                    out[j] = b' ';
                    j += 1;
                    while j < bytes.len() {
                        if bytes[j] == b'\\' {
                            out[j] = b' ';
                            j += 1;
                            continue;
                        }
                        let close = bytes[j] == b'\'';
                        out[j] = b' ';
                        j += 1;
                        if close {
                            break;
                        }
                    }
                    i = j;
                }
                _ => i += 1,
            }
        }
        out
    }

    /// Every `{..}` in `code`, as its open and close byte positions.
    fn braces(code: &[u8]) -> Vec<(usize, usize)> {
        let mut stack = Vec::new();
        let mut all = Vec::new();
        for (at, &b) in code.iter().enumerate() {
            match b {
                b'{' => stack.push(at),
                b'}' => {
                    if let Some(open) = stack.pop() {
                        all.push((open, at));
                    }
                }
                _ => {}
            }
        }
        all
    }

    /// Which five-second shape a [`five_regions`] span is: what a drain inside
    /// it is refused for. Two shapes, two reasons — a control that asserts one
    /// says the detector found *that* gate, not whichever check fired first.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Gate {
        /// The block an `if five` (or `if !five`) opens, or its `else`: it
        /// runs once per five seconds.
        Block,
        /// After an `if !five { return; }`: the rest of the enclosing block
        /// runs only on the passes `five` was true, so it is five-gated too.
        EarlyOut,
    }

    /// The byte spans `host.rs` decides `five` in: the block an `if five` or
    /// `if !five` opens (and its `else`), and — for the `if !five { return; }`
    /// early-out — the rest of the enclosing block, which is five-gated too.
    ///
    /// This is what `tests::a_five_second_gate_cannot_hide_a_drain` reads: a
    /// census counter inside one of these spans is a counter drained inside
    /// the five-second block.
    fn five_regions(text: &str) -> Vec<(usize, usize, Gate)> {
        let code = code(text);
        let braces = braces(&code);
        let starts: Vec<usize> = std::iter::once(0)
            .chain(
                text.bytes()
                    .enumerate()
                    .filter(|&(_, b)| b == b'\n')
                    .map(|(at, _)| at + 1),
            )
            .collect();
        let mut regions: Vec<(usize, usize, Gate)> = Vec::new();
        for (n, &start) in starts.iter().enumerate() {
            let end = starts.get(n + 1).copied().unwrap_or(text.len());
            let line = &text[start..end];
            if !line.contains("if five") && !line.contains("if !five") {
                continue;
            }
            // The block this line opens: the first brace in it.
            let Some(&(open, close)) = braces.iter().find(|&&(o, _)| o >= start && o < end) else {
                continue;
            };
            let mut to = close + 1;
            // The `else` arm of the same decision.
            let after = &text[to..];
            let trimmed = after.trim_start();
            if let Some(rest) = trimmed.strip_prefix("else")
                && let Some(at) = rest.find('{')
                && let Some(&(_, close)) = braces
                    .iter()
                    .find(|&&(o, _)| o == to + (after.len() - trimmed.len()) + 4 + at)
            {
                to = close + 1;
            }
            // An early-out on `!five`: everything after it in the enclosing
            // block runs only when `five` did, so the span is not the block
            // but the rest of the block that holds it.
            let early =
                line.contains("if !five") && code[open..close].windows(6).any(|w| w == b"return");
            if early
                && let Some(&(_, outer)) = braces
                    .iter()
                    .filter(|&&(o, c)| o < start && c > close)
                    .min_by_key(|&&(o, c)| c - o)
            {
                to = outer + 1;
            }
            regions.push((start, to, if early { Gate::EarlyOut } else { Gate::Block }));
        }
        regions
    }

    /// The innermost `{..}` pair `at` sits in, if any: the block whose body
    /// holds it. A call whose innermost pair is not the meter closure's own is
    /// in a nested block — an `if`, a loop, a match arm — which the mouth of
    /// the closure does not guarantee will run.
    fn innermost(braces: &[(usize, usize)], at: usize) -> Option<(usize, usize)> {
        braces
            .iter()
            .copied()
            .filter(|&(open, close)| open < at && at < close)
            .min_by_key(|&(open, close)| close - open)
    }

    /// `fn late_line`'s body: from its signature to the first `}` in column
    /// zero after it (`host.rs`'s functions end that way). `None` when the
    /// source has no such function, so a control source need not have one.
    fn late_line(text: &str) -> Option<(usize, usize)> {
        let at = text.find("fn late_line(frames: f64)")?;
        let close = text[at..].find("\n}\n")? + at;
        Some((at, close))
    }

    /// The meter's closure body: where the tick's lines are made, on a thread
    /// of its own, and where `late_line(frames)` is called once per meter
    /// interval. From the `{` after `meter_lines(move ||` to its matching `}`,
    /// as the pair — both ends, so the innermost-pair rule can be checked
    /// against it.
    fn meter_closure(text: &str) -> Option<(usize, usize)> {
        let at = text.find("meter_lines(move ||")?;
        let open = at + text[at..].find('{')?;
        let close = braces(&code(text)).into_iter().find(|&(o, _)| o == open)?.1;
        Some((open, close))
    }

    /// The drain contract applied to one `host.rs` source: exactly one
    /// `cardcensus::line(frames);`, of the interval's own frames, in the meter's
    /// closure — the one place that runs once per meter interval — in that
    /// closure's own body and not a block inside it, and in neither place an
    /// interval does not reach. `Err` names the part the source breaks.
    ///
    /// Not in `fn late_line`: that function returns early when
    /// `VICTORY_GPU_TIMING` is set or `VICTORY_LATE_WAIT` is `0`, so a drain
    /// inside it goes silent exactly under the switches a gate run uses while
    /// the counters go on counting — a run-cumulative total divided by one
    /// interval's frames. Not in a five-second block, nor after an
    /// `if !five { return; }`: one interval's frames over five seconds'
    /// counters is T036's cadence. Not in a nested block either, which the
    /// innermost-pair rule covers for the shapes the five-region scanner
    /// misses — an `if five` whose brace is on the next line, a loop, a match
    /// arm.
    ///
    /// Zero calls fail: a census with no drain counts into a map that is never
    /// printed and never dropped, which is not the thing this module is for.
    fn drain_site(text: &str) -> Result<usize, String> {
        const CALL: &str = "cardcensus::line(frames);";
        let calls = occurrences(text, CALL);
        let named = occurrences(text, "cardcensus::line(");
        if calls.len() != named.len() {
            return Err(format!(
                "{} call(s) of cardcensus::line(, {} of `{CALL}`: the drain takes this interval's \
                 own frames and nothing else",
                named.len(),
                calls.len()
            ));
        }
        let at = match *calls.as_slice() {
            [] => {
                return Err(format!(
                    "no `{CALL}` in host.rs: the census would count and never drain, or T008c's \
                     call site was dropped"
                ));
            }
            [at] => at,
            ref many => {
                return Err(format!(
                    "{} calls of `{CALL}`: one interval, one drain",
                    many.len()
                ));
            }
        };
        if late_line(text).is_some_and(|(from, to)| from <= at && at < to) {
            return Err(
                "the drain is inside fn late_line, which returns early under VICTORY_GPU_TIMING \
                 and VICTORY_LATE_WAIT=0: the census would be silent under exactly the switches a \
                 gate run sets, and its counters would divide a run-cumulative total by one \
                 interval's frames"
                    .to_string(),
            );
        }
        for (from, to, gate) in five_regions(text) {
            if from <= at && at < to {
                return Err(match gate {
                    Gate::Block => {
                        "the drain is in a five-second block: one meter interval's frames over \
                         five seconds' counters is T036's cadence"
                    }
                    Gate::EarlyOut => {
                        "the drain is after an `if !five { return; }` early-out: the rest of that \
                         block runs only on the passes `five` was true, so it is a five-second \
                         drain by another name"
                    }
                }
                .to_string());
            }
        }
        let (open, close) = match meter_closure(text) {
            None => {
                return Err(
                    "meter_lines' closure was not found: the drain has to sit in it, beside \
                     late_line(frames), so that it runs once per meter interval"
                        .to_string(),
                );
            }
            Some((open, close)) if !(open < at && at < close) => {
                return Err(
                    "the drain is outside the meter_lines closure: it does not run once per \
                     meter interval"
                        .to_string(),
                );
            }
            Some(pair) => pair,
        };
        let pairs = braces(&code(text));
        if innermost(&pairs, at) != Some((open, close)) {
            return Err(
                "the drain is in a nested block inside the meter_lines closure, not in the \
                 closure's own body: a block can make it conditional or skip intervals, and it \
                 is the interval's one drain"
                    .to_string(),
            );
        }
        Ok(at)
    }

    /// That [`drain_site`] rejects `text` for `reason`: `is_err()` alone would
    /// pass for whatever came first, and each control below is one shape with
    /// one reason to be refused for.
    fn rejected(text: &str, reason: &str) {
        match drain_site(text) {
            Ok(at) => panic!("accepted at byte {at}: {text:?}"),
            Err(why) => assert!(why.contains(reason), "refused for the wrong reason: {why}"),
        }
    }

    #[test]
    fn a_multi_frame_tick_s_parts_add_up_to_its_whole() {
        let _turn = fresh();
        const SPAN: (u64, u64) = (0x9000, 0x90_0000);
        // Five pieces over a three-frame interval: one covered, and one in each
        // fallback bucket. Every count is a third of a piece a frame, so each
        // rounds to 0 on its own while the fallback's four thirds round to 1 —
        // and a line that printed that 1 beside four 0s would not add up.
        planned(SPAN, 1, 1, true, true, false, Class::DWORD, Stage::Compute);
        planned(SPAN, 1, 1, true, false, false, Class::NONE, Stage::Compute);
        planned(SPAN, 1, 1, true, false, false, Class::DWORD, Stage::Unknown);
        planned(SPAN, 1, 1, true, false, false, Class::TYPED, Stage::Compute);
        planned(
            SPAN,
            1,
            1,
            false,
            false,
            false,
            Class::DWORD,
            Stage::Compute,
        );

        let head = &drained(3.0)[0];
        // The total is the sum of the parts printed beside it, not a fifth
        // independent rounding: the rates stay exact, the counts partition.
        assert!(
            head.contains(
                "fallback 80.0% (0 pieces: unknown view 0, unknown stage 0, other class 0, \
                 no twin 0)"
            ),
            "{head}"
        );
    }

    #[test]
    fn a_tick_divides_by_its_own_frames() {
        let _turn = fresh();
        const SPAN: (u64, u64) = (0x1000, 0x10_0000);
        let declare = |pieces| {
            planned(
                SPAN,
                1,
                pieces,
                true,
                true,
                false,
                Class::DWORD,
                Stage::Compute,
            )
        };

        declare(100);
        let first = drained(1.0);
        assert!(first[0].contains("100 pieces declared"), "{first:?}");

        // What a later tick counts is not in a line already printed.
        declare(200);
        let second = drained(1.0);
        assert!(second[0].contains("200 pieces declared"), "{second:?}");
        assert!(!first[0].contains("200 pieces declared"), "{first:?}");

        // The same 900 pieces over three frames are 300 a frame, not 900: the
        // divisor is the tick's own frame count.
        declare(900);
        let third = drained(3.0);
        assert!(third[0].contains("300 pieces declared"), "{third:?}");
        assert!(third[0].contains("(19.7 MB)"), "{third:?}");

        // A tick that counted nothing prints nothing and carries nothing.
        assert!(drained(1.0).is_empty());
        declare(7);
        let after = drained(1.0);
        assert!(after[0].contains("7 pieces declared"), "{after:?}");
        assert!(!after[0].contains("300 pieces declared"), "{after:?}");
    }

    #[test]
    fn the_drain_is_one_call_at_the_meter_lines_site() {
        const HOST: &str = include_str!("host.rs");
        // Exactly one `cardcensus::line(frames);`, in the meter's closure —
        // beside `late_line(frames)` — and outside the two places an interval
        // does not reach.
        let at = drain_site(HOST).unwrap_or_else(|why| panic!("host.rs: {why}"));
        // It stands on its own, so no third condition wraps it (`if frames >
        // 0.0`, say): the two conditions that could are the ones the contract
        // already rules out, and this catches the next one.
        let line_from = HOST[..at].rfind('\n').map_or(0, |n| n + 1);
        let line_to = HOST[at..].find('\n').map_or(HOST.len(), |n| at + n);
        let statement = HOST[line_from..line_to].trim();
        assert!(
            matches!(
                statement,
                "cardcensus::line(frames);" | "crate::cardcensus::line(frames);"
            ),
            "the drain is not a statement of its own: {statement}"
        );
    }

    #[test]
    fn the_drain_contract_rejects_what_it_must() {
        // A source that satisfies it, so the rejections below are not a
        // checker that refuses everything.
        let good = concat!(
            "fn late_line(frames: f64) {\n",
            "}\n",
            "fn meter_lines(move || {\n",
            "    late_line(frames);\n",
            "    crate::cardcensus::line(frames);\n",
            "});\n",
        );
        assert!(drain_site(good).is_ok(), "{:?}", drain_site(good));

        // Zero calls: the census would count into a map nothing drains. This
        // is host.rs before T008c, and it has to be a failure rather than a
        // licence to forget the call.
        let none = "fn late_line(frames: f64) {\n}\n";
        rejected(none, "no `cardcensus::line(frames);`");

        // Inside `fn late_line`: silent under `VICTORY_GPU_TIMING` and
        // `VICTORY_LATE_WAIT=0`, which return before it.
        let inside = concat!(
            "fn late_line(frames: f64) {\n",
            "    cardcensus::line(frames);\n",
            "}\n",
        );
        rejected(inside, "inside fn late_line");

        // Inside the five-second block: one interval's frames over five
        // seconds' counters.
        let gated = concat!(
            "fn late_line(frames: f64) {\n",
            "}\n",
            "fn tick() {\n",
            "    let five = true;\n",
            "    if five {\n",
            "        cardcensus::line(frames);\n",
            "    }\n",
            "}\n",
        );
        rejected(gated, "five-second block");

        // After an `if !five { return; }`: four lines further on in the same
        // block, so the five-region scanner has to extend past the block it
        // opened, and the refusal has to name that shape and not the block.
        let early_out = concat!(
            "fn late_line(frames: f64) {\n",
            "}\n",
            "fn meter_lines(move || {\n",
            "    late_line(frames);\n",
            "    if !five { return; }\n",
            "    cardcensus::line(frames);\n",
            "});\n",
        );
        rejected(early_out, "after an `if !five { return; }` early-out");

        // Outside the meter's closure: it does not run once per interval.
        let elsewhere = concat!(
            "fn late_line(frames: f64) {\n",
            "}\n",
            "fn meter_lines(move || {\n",
            "    late_line(frames);\n",
            "});\n",
            "fn tick(frames: f64) {\n",
            "    cardcensus::line(frames);\n",
            "}\n",
        );
        rejected(elsewhere, "outside the meter_lines closure");

        // In a nested block of the closure, not its own body: the block can be
        // conditional (`if frames > 0.0`), or run more than once, and either
        // way it is not the interval's one drain. The `if five` block above is
        // caught for the sharper reason; this is the generic shape, and it is
        // also what catches an `if five` whose brace is on the next line, which
        // the five-region scanner (a brace on the `if five` line) misses.
        for nest in [
            "    for _ in 0..1 {\n        cardcensus::line(frames);\n    }\n",
            "    if five\n    {\n        cardcensus::line(frames);\n    }\n",
        ] {
            let nested = format!(
                "fn late_line(frames: f64) {{\n}}\nfn meter_lines(move || {{\n    \
                 late_line(frames);\n{nest}}});\n"
            );
            rejected(&nested, "not in the closure's own body");
        }

        // A call a comment mentions is not a call: the text is blanked before
        // it is read, so a commented-out drain leaves zero.
        let commented = concat!(
            "fn late_line(frames: f64) {\n",
            "}\n",
            "fn meter_lines(move || {\n",
            "    late_line(frames);\n",
            "    // cardcensus::line(frames);\n",
            "});\n",
        );
        rejected(commented, "no `cardcensus::line(frames);`");

        // Nor is one in a string literal: a line about the drain is not the
        // drain.
        let quoted = concat!(
            "fn late_line(frames: f64) {\n",
            "}\n",
            "fn meter_lines(move || {\n",
            "    late_line(frames);\n",
            "    tracing::info!(\"cardcensus::line(frames);\");\n",
            "});\n",
        );
        rejected(quoted, "no `cardcensus::line(frames);`");

        // An argument that is not the interval's own frames: a five-second
        // divisor, or a fixed one.
        for argument in ["cardcensus::line(frames / 5.0);", "cardcensus::line(1.0);"] {
            let wrong = format!(
                "fn late_line(frames: f64) {{\n}}\nfn meter_lines(move || {{\n    \
                 late_line(frames);\n    {argument}\n}});\n"
            );
            rejected(&wrong, "the drain takes this interval's own frames");
        }

        // Two calls: one interval, one drain.
        let twice = concat!(
            "fn late_line(frames: f64) {\n",
            "}\n",
            "fn meter_lines(move || {\n",
            "    cardcensus::line(frames);\n",
            "    late_line(frames);\n",
            "    cardcensus::line(frames);\n",
            "});\n",
        );
        rejected(twice, "one interval, one drain");
    }

    #[test]
    fn the_contract_accepts_the_real_source_with_the_call() {
        const HOST: &str = include_str!("host.rs");
        // What stands between `host.rs` and green is the call, not a scanner
        // that cannot read the file: put the call where T008c will, in the real
        // source, and the contract has to accept it. Before T008c the source
        // has none, so this is the acceptance path on the real text; after, the
        // source already has it and this changes nothing.
        let some = "late_line(frames);\n";
        assert_eq!(
            occurrences(HOST, some).len(),
            1,
            "the meter's own tick line"
        );
        let mut with = HOST.to_string();
        let mut put = None;
        if occurrences(HOST, "cardcensus::line(frames);").is_empty() {
            let after = HOST.find(some).expect("the meter's own tick line") + some.len();
            let call = "            crate::cardcensus::line(frames);\n";
            with.insert_str(after, call);
            put = Some(after + call.find("cardcensus").expect("the call's name"));
        }
        let site = drain_site(&with).unwrap_or_else(|why| panic!("with the call: {why}"));
        if let Some(put) = put {
            assert_eq!(site, put, "the site it found is the one that was put there");
        }

        // The ignore trap: `the_drain_is_one_call_at_the_meter_lines_site` is
        // `#[ignore]`d only because the file it constrains is T008c's. If the
        // call is in `host.rs` and the attribute is still here, the merged gate
        // counts 1 ignored and nothing fails — the contract would be off, not
        // green. So the acceptance side checks the attribute's absence the
        // moment the call exists, which makes it self-extinguishing: T008c
        // cannot leave it behind without this test going red. The needle is
        // built from parts so it cannot match the text of this check.
        if !occurrences(HOST, "cardcensus::line(frames);").is_empty() {
            let attribute = concat!("#[ignore", " = \"T008c");
            assert!(
                !include_str!("cardcensus.rs").contains(attribute),
                "host.rs has the drain and cardcensus.rs still carries `{attribute}…`: delete the \
                 attribute with the call, or the merged gate reports one ignored test and passes"
            );
        }
    }

    #[test]
    fn a_five_second_gate_cannot_hide_a_drain() {
        const HOST: &str = include_str!("host.rs");
        // No counter at all inside the five-second block.
        let regions = five_regions(HOST);
        // The guard must be able to see the block it guards: the card kinds
        // drain is inside it (`CARD_KINDS`, the T036 cadence the census exists
        // to answer for).
        assert!(
            regions
                .iter()
                .any(|&(from, to, _)| HOST[from..to].contains("card_kinds()")),
            "the five-second block was not found in host.rs: {} regions",
            regions.len()
        );
        for at in occurrences(HOST, "cardcensus::") {
            for &(from, to, gate) in &regions {
                assert!(
                    !(from <= at && at < to),
                    "a census counter is drained in the five-second block ({gate:?}, host.rs byte \
                     {at}): {}",
                    &HOST[from..to.min(from + 200)]
                );
            }
        }
    }

    #[test]
    fn classes_union_and_never_default_to_dword() {
        let _turn = fresh();
        const SPAN: (u64, u64) = (0x2000, 0x20_0000);
        // A dword store beside an atomic: a journal would have to write the
        // atomic's bytes too, so the view is not covered however it is asked.
        planned(
            SPAN,
            1,
            10,
            true,
            true,
            false,
            Class::DWORD.or(Class::ATOMIC),
            Stage::Compute,
        );
        // A view no class names: unknown, never dword by default.
        planned(SPAN, 1, 20, true, false, false, Class::NONE, Stage::Compute);
        // The narrow pair, which the lowering makes two dword atomics of.
        planned(
            SPAN,
            1,
            30,
            true,
            true,
            false,
            Class::NARROW,
            Stage::Compute,
        );
        // A dword view the plan does not cover (a switch turned the compare
        // off): the class alone cannot say covered.
        planned(
            SPAN,
            1,
            40,
            true,
            false,
            false,
            Class::DWORD,
            Stage::Compute,
        );

        assert_eq!(
            buckets(SPAN),
            Some([0, 0, 20, 0, 80]),
            "covered 0, unknown view 20, other 80"
        );
        let lines = drained(1.0);
        let head = &lines[0];
        assert!(head.contains("journal-covered 0.0% (0 pieces)"), "{head}");
        assert!(
            head.contains(
                "fallback 100.0% (100 pieces: unknown view 20, unknown stage 0, other class 80, \
                 no twin 0)"
            ),
            "{head}"
        );
    }

    #[test]
    fn fallback_reasons_partition_declared_pieces() {
        let _turn = fresh();
        const SPAN: (u64, u64) = (0x3000, 0x30_0000);
        // One of each way a declared piece can fall, and one covered and
        // picked: the buckets must sum to the declared pieces exactly.
        planned(SPAN, 1, 50, true, true, false, Class::DWORD, Stage::Compute);
        planned(SPAN, 1, 25, true, false, false, Class::NONE, Stage::Compute);
        planned(
            SPAN,
            1,
            12,
            true,
            false,
            false,
            Class::DWORD,
            Stage::Unknown,
        );
        planned(
            SPAN,
            1,
            8,
            true,
            false,
            false,
            Class::TYPED,
            Stage::Graphics,
        );
        planned(
            SPAN,
            1,
            5,
            false,
            false,
            false,
            Class::DWORD,
            Stage::Compute,
        );
        planned(SPAN, 1, 3, true, true, true, Class::DWORD, Stage::Compute);
        // The pre-join side: two declarations, of which the plan kept 103
        // pieces as six joined ranges.
        declaration(SPAN, Class::DWORD, Stage::Compute, 75);
        declaration(SPAN, Class::NONE, Stage::Compute, 28);

        let all = buckets(SPAN).expect("the span");
        assert_eq!(all, [53, 5, 25, 12, 8], "{all:?}");
        assert_eq!(all.iter().sum::<u64>(), 103);
        assert_eq!(
            all[Why::Covered.at()],
            53,
            "a picked piece is still covered"
        );

        let lines = drained(1.0);
        let head = &lines[0];
        assert!(head.contains("journal-covered 51.5% (53 pieces)"), "{head}");
        assert!(
            head.contains(
                "fallback 48.5% (50 pieces: unknown view 25, unknown stage 12, other class 8, \
                 no twin 5)"
            ),
            "{head}"
        );
        // The same number under one name. `no twin` is `Why::Whole`: §2.3
        // prints it a second time as `fetched whole`, which says the same
        // count twice and names it wrong — no piece here is fetched whole by
        // choice, the compare simply had no "before" side or no room.
        assert!(!head.contains("fetched whole"), "{head}");
        // And the copy itself: 103 pieces, one of them picked.
        assert!(lines[1].contains("103 pieces"), "{:?}", lines[1]);
        assert!(lines[1].contains("3 picked"), "{:?}", lines[1]);
        assert!(
            lines[1].contains(", pre-join 2 (103 pieces: dword 1, none 1)"),
            "{:?}",
            lines[1]
        );
        // And its own fallback make-up, because §5's `U` is read per key and
        // not frame-wide: unknown view, unknown stage and no twin are `U`, and
        // `class` is what stops the four from adding up to less than the
        // copy's fallback.
        assert!(
            lines[1].contains(", fallback 50 (view 25, stage 12, class 8, no twin 5)"),
            "{:?}",
            lines[1]
        );
    }

    #[test]
    fn the_key_is_printed_in_traffic_s_own_form() {
        let _turn = fresh();
        const SPAN: (u64, u64) = (0x88af_0000, 0xae0_0000);
        assert_eq!(key(SPAN), "0x88af0000+0xae00000");
        // The same form `traffic` prints, so the two lines join on the key.
        assert!(
            include_str!("host/traffic.rs").contains("{start:#x}+{len:#x}"),
            "traffic no longer prints its copies as an address and a length"
        );

        planned(
            SPAN,
            29,
            2784,
            true,
            true,
            false,
            Class::DWORD,
            Stage::Compute,
        );
        pending(SPAN, 1, Some(353));
        let lines = drained(1.0);
        assert!(
            lines[1].starts_with("  0x88af0000+0xae00000: "),
            "{:?}",
            lines[1]
        );
        // A copy the plan declared but nothing declared before the join still
        // closes its group, so the switch marker after it is not read as the
        // class parenthetical: `pre-join 0` says so, in a parenthetical of its
        // own, and the marker is a second one after it.
        assert!(
            lines[1].ends_with(
                "pre-join 0 (no declarations recorded), fallback 0 (view 0, stage 0, class 0, \
                 no twin 0) (VICTORY_CARD_CENSUS)"
            ),
            "{:?}",
            lines[1]
        );
        // A key small enough to read without the addresses is the same form.
        planned(
            (0x1000, 0x20),
            1,
            1,
            true,
            true,
            false,
            Class::DWORD,
            Stage::Compute,
        );
        let lines = drained(1.0);
        assert!(
            lines.iter().any(|l| l.starts_with("  0x1000+0x20: ")),
            "{lines:?}"
        );
    }

    #[test]
    fn marks_ceiling_is_sites_times_invocations() {
        let _turn = fresh();
        // Two store sites, 1024 groups of 64 threads: 131 072 marks at most.
        pending((0x4000, 0x40_0000), 2, Some(1024 * 64));
        // A draw: rasterization decides, so no ceiling — counted, and left
        // out of the gate's number.
        pending((0x5000, 0x50_0000), 3, None);

        let lines = drained(1.0);
        let head = &lines[0];
        assert!(
            head.contains("marks at most 131072 (compute 131072, pixel unbounded 1)"),
            "{head}"
        );
        let compute = lines
            .iter()
            .find(|l| l.starts_with("  0x4000+0x400000: "))
            .expect("the compute copy");
        assert!(compute.contains("marks<=131072"), "{compute}");
        assert!(!compute.contains("+gfx"), "{compute}");
        let drawn = lines
            .iter()
            .find(|l| l.starts_with("  0x5000+0x500000: "))
            .expect("the drawn copy");
        assert!(drawn.contains("marks<=0+gfx"), "{drawn}");
        // The arithmetic is `u64`'s: a count that would overflow saturates
        // rather than wrapping to something small.
        pending((0x6000, 0x60_0000), u32::MAX, Some(u64::MAX));
        let head = &drained(1.0)[0];
        let marks: f64 = head
            .split("marks at most ")
            .nth(1)
            .expect("the marks ceiling")
            .split(' ')
            .next()
            .expect("a number")
            .parse()
            .expect("a number");
        assert!(marks > 1e18, "{head}");
    }

    #[test]
    fn off_ticks_still_drain() {
        let _turn = fresh();
        const SPAN: (u64, u64) = (0x7000, 0x70_0000);
        planned(SPAN, 1, 10, true, true, false, Class::DWORD, Stage::Compute);
        super::OFF.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(drained(1.0).is_empty(), "the census is off: no line");
        assert_eq!(buckets(SPAN), None, "off still drains: nothing may grow");
        // Back on, the next tick starts from nothing rather than from what was
        // dropped.
        super::OFF.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(drained(1.0).is_empty());
    }

    #[test]
    fn a_covered_piece_is_split_by_the_stage_that_declared_it() {
        let _turn = fresh();
        const SPAN: (u64, u64) = (0x8000, 0x80_0000);
        // §5's `M` is the compute share of the covered pieces: a pixel stage's
        // marks are the rasterizer's, so a copy covered mostly by pixel has no
        // computable ceiling and the split has to be counted where the stage is
        // still known, not inferred later.
        planned(SPAN, 1, 60, true, true, false, Class::DWORD, Stage::Compute);
        planned(
            SPAN,
            1,
            40,
            true,
            true,
            false,
            Class::DWORD,
            Stage::Graphics,
        );
        // A stage whose stores could not be named cannot be covered at all:
        // the piece falls to `unknown stage`, and to neither half.
        planned(SPAN, 1, 9, true, true, false, Class::DWORD, Stage::Unknown);

        let split = covered_split(SPAN).expect("the span");
        assert_eq!(split, [60, 40], "compute 60, pixel 40");
        assert_eq!(split.iter().sum::<u64>(), 100, "the halves sum to covered");
        assert_eq!(
            buckets(SPAN),
            Some([100, 0, 0, 9, 0]),
            "the unknown stage's piece is not covered"
        );

        let lines = drained(1.0);
        assert!(
            lines[0].contains("journal-covered 91.7% (100 pieces)"),
            "{}",
            lines[0]
        );
        let copy = lines
            .iter()
            .find(|l| l.starts_with("  0x8000+0x800000: "))
            .expect("the copy");
        assert!(copy.contains("92% covered (cs 60/ps 40)"), "{copy}");
    }

    #[test]
    fn a_piece_is_in_one_bucket() {
        // The reason decision on its own, every way a piece can fall.
        assert_eq!(why(true, true, Class::DWORD, Stage::Compute), Why::Covered);
        assert_eq!(
            why(true, true, Class::DWORD.or(Class::ATOMIC), Stage::Compute),
            Why::Other
        );
        assert_eq!(why(false, true, Class::DWORD, Stage::Compute), Why::Whole);
        assert_eq!(
            why(true, false, Class::NONE, Stage::Compute),
            Why::UnknownView
        );
        assert_eq!(
            why(true, false, Class::DWORD, Stage::Unknown),
            Why::UnknownStage
        );
        // A covered request through a stage whose stores could not be named is
        // not covered: the range has no nameable writer, so neither the class
        // nor the plan's word can say the journal would cover it. Fail closed
        // on what the call already holds.
        assert_eq!(
            why(true, true, Class::DWORD, Stage::Unknown),
            Why::UnknownStage
        );
        assert_eq!(why(true, false, Class::NARROW, Stage::Compute), Why::Other);
        // An unknown view outranks an unknown stage: the view is what a
        // journal needs first.
        assert_eq!(
            why(true, false, Class::NONE, Stage::Unknown),
            Why::UnknownView
        );
    }

    // ---- T008c: the declaration and plan plumbing -------------------------
    //
    // The counters above are the module's; the cards below are T008c's side of
    // it — where it is called from, and what it is handed. The call sites are
    // in `host.rs` and `draw.rs`, which cannot be exercised without the game,
    // so they are source contracts like the drain's: a call in the wrong place
    // there is not a wrong number, it is no number.

    #[test]
    fn a_piece_the_compare_never_ran_for_is_no_twin() {
        let _turn = fresh();
        const SPAN: (u64, u64) = (0x9100, 0x91_0000);
        // The plan's only two reasons to leave a range out of the compare: no
        // "before" side, and no room in its results. Such a piece is unknown —
        // nothing says the journal would cover it — so it is one of the ways
        // `U` counts, not a piece fetched whole by choice.
        planned(SPAN, 1, 40, false, false, false, Class::DWORD, Stage::Compute);
        // A piece that was compared and is not covered is a different thing:
        // `other class`, and never a no-twin piece.
        planned(SPAN, 1, 60, true, false, false, Class::TYPED, Stage::Compute);

        assert_eq!(
            buckets(SPAN),
            Some([0, 40, 0, 0, 60]),
            "40 in the not-compared bucket, 60 other class"
        );
        let lines = drained(1.0);
        let head = &lines[0];
        assert!(
            !head.contains("not compared"),
            "a piece the compare never ran for is `no twin`, not `not compared`: the difference \
             is whether `U` counts it: {head}"
        );
        assert!(
            head.contains(
                "fallback 100.0% (100 pieces: unknown view 0, unknown stage 0, other class 60, \
                 no twin 40)"
            ),
            "{head}"
        );
        assert!(head.contains("journal-covered 0.0% (0 pieces)"), "{head}");
    }

    #[test]
    fn the_plan_counts_every_joined_range_with_its_own_class_and_stage() {
        const HOST: &str = include_str!("host.rs");
        let (from, to) = body(HOST, "fn card_before(").expect("host.rs: no `fn card_before(`");
        let all = calls(HOST, "planned");
        let total = all.len();
        let inside: Vec<(usize, Vec<String>)> = all
            .into_iter()
            .filter(|(at, _)| from <= *at && *at < to)
            .collect();
        assert_eq!(
            inside.len(),
            total,
            "planned(...) is made from card_before's build loop and nowhere else: {} of {} \
             call(s) stand outside it",
            total - inside.len(),
            total
        );
        assert!(
            !inside.is_empty(),
            "host.rs: no `cardcensus::planned(` in card_before: a copy's plan is never counted, \
             so the census has no post-join side at all"
        );

        // Once per joined range: the call that counts a range stands in the
        // same block as the range is pushed from — one for each push in the
        // file, and no call that counts something else. A push is read as
        // `plan.ranges.push(` whatever it is handed: the plan is a
        // `Vec<CardRange>`, so a push of a name is a range as much as a push of
        // a literal, and a push outside `card_before` is a range nobody would
        // otherwise count.
        let pairs = braces(&code(HOST));
        let pushes = occurrences(HOST, "plan.ranges.push(");
        assert_eq!(
            inside.len(),
            pushes.len(),
            "host.rs: {} planned(...) call(s) for {} joined range push(es): one per range, \
             beside its push",
            inside.len(),
            pushes.len()
        );
        let mut blocks: Vec<(usize, usize)> = pushes
            .iter()
            .map(|&at| {
                innermost(&pairs, at).unwrap_or_else(|| {
                    panic!(
                        "host.rs:{}: a joined range is pushed outside any block",
                        line_of(HOST, at)
                    )
                })
            })
            .collect();
        blocks.sort_unstable();
        blocks.dedup();
        for &(open, close) in &blocks {
            let here = occurrences(&HOST[open..close], "cardcensus::planned(").len();
            let there = occurrences(&HOST[open..close], "plan.ranges.push(").len();
            assert_eq!(
                here, there,
                "the block at host.rs:{} pushes {there} joined range(s) and plans {here} of them: \
                 one planned(...) per range, beside its push",
                line_of(HOST, open)
            );
        }

        // And each call is handed that range's own answers. An unknown view
        // must arrive as `NONE` and be counted in `unknown view`; a class or a
        // stage written here as a literal would hide exactly that.
        for (at, args) in &inside {
            let site = format!("host.rs:{}", line_of(HOST, *at));
            // In the same block as the push, not nested in an `if`, a match
            // arm or a closure of it: a planned call elsewhere plans some
            // ranges and not others, and the ones it drops are exactly the
            // not-compared pieces `U` needs.
            let (open, close) = innermost(&pairs, *at).expect("a call is in a block");
            let block = &HOST[open..close];
            assert!(
                blocks.contains(&(open, close)),
                "{site}: planned does not stand in the block that pushes its range, so which \
                 ranges are counted depends on a condition inside it"
            );
            assert_eq!(args.len(), 8, "{site}: planned takes T008b's signature: {args:?}");
            assert!(
                args[0].contains("shadow.span()"),
                "{site}: planned is keyed by the copy's span (`shadow.span()`), the key \
                 `traffic` records: {:?}",
                args[0]
            );
            assert_eq!(args[1].trim(), "1", "{site}: one joined CardRange");
            assert!(
                args[2].contains("span.pieces"),
                "{site}: the pieces are the joined range's (`span.pieces`): {:?}",
                args[2]
            );
            // The plan's own answers: coverage comes from the class, and the
            // class and the stage are values threaded out of the declaration —
            // an unknown view arrives as NONE and is counted in `unknown
            // view`, which a literal here would hide.
            assert!(
                args[4].contains("covered") || args[4].contains("class"),
                "{site}: the coverage answer is the range's class's, not a literal: {:?}",
                args[4]
            );
            for wanted in ["class", "stage"] {
                assert!(
                    args.iter().any(|a| a.contains(wanted)),
                    "{site}: planned is not handed the range's `{wanted}`: {args:?}"
                );
            }
            assert!(
                !args
                    .iter()
                    .any(|a| a.contains("Class::")
                        || a.contains("StoreClass::")
                        || a.contains("Stage::")),
                "{site}: the class and the stage are the joined range's, never a literal — an \
                 unknown view arrives as NONE and is counted in `unknown view`: {args:?}"
            );
            // And the two booleans the push gives its own range: what the call
            // reports must be what the range is, whether the push spells it
            // out or writes it as a literal.
            for (arg, name) in [(3usize, "compared"), (5usize, "picked")] {
                if let Some(value) = field(block, name) {
                    assert_eq!(
                        args[arg].trim(),
                        value.as_str(),
                        "{site}: the call and the push disagree about `{name}`"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pre_join_side_is_declared_before_the_join() {
        const HOST: &str = include_str!("host.rs");
        let (from, to) = body(HOST, "fn card_before(").expect("host.rs: no `fn card_before(`");
        let (at, args) = call_in(HOST, "declaration", (from, to))
            .unwrap_or_else(|why| panic!("host.rs: no pre-join declaration: {why}"));
        assert_eq!(
            args.len(),
            4,
            "host.rs:{}: declaration takes a copy's span, class, stage and pieces: {args:?}",
            line_of(HOST, at)
        );
        assert!(
            args[0].contains("shadow.span()"),
            "host.rs:{}: the declaration is keyed by the copy's span, as the plan is: {:?}",
            line_of(HOST, at),
            args[0]
        );
        for wanted in ["class", "stage"] {
            assert!(
                args.iter().any(|a| a.contains(wanted)),
                "host.rs:{}: declaration is not handed the declaration's `{wanted}`: {args:?}",
                line_of(HOST, at)
            );
        }
        assert!(
            !args
                .iter()
                .any(|a| a.contains("Class::")
                    || a.contains("StoreClass::")
                    || a.contains("Stage::")),
            "host.rs:{}: the class is the declaration's own, never a literal: {args:?}",
            line_of(HOST, at)
        );
        // Once per declaration, before they are joined: in a loop, since one
        // call in the per-copy block would count a copy as one declaration,
        // and outside the join — the join is the loop that pushes the plan's
        // ranges, so a count taken there is the plan's, not the
        // declarations' (read structurally: nothing here names a call the
        // join happens to make today).
        let loops = loops(HOST, (from, to));
        let (open, close) = innermost_loop(&loops, at).unwrap_or_else(|| {
            panic!(
                "host.rs:{}: the declaration is made once for the copy, not once per declared \
                 range",
                line_of(HOST, at)
            )
        });
        assert!(
            occurrences(&HOST[open..close], "plan.ranges.push(").is_empty(),
            "host.rs:{}: the declaration stands in the loop that pushes the joined ranges: what \
             went in before the join is what the plan cannot see",
            line_of(HOST, open)
        );
    }

    #[test]
    fn a_draw_and_a_dispatch_each_count_their_pendings_once() {
        const DRAW: &str = include_str!("draw.rs");
        assert_eq!(
            calls(DRAW, "pending").len(),
            2,
            "draw.rs counts a copy's pendings twice: once for a dispatch, once for a draw"
        );
        let (from, to) = body(DRAW, "fn dispatch(&mut self").expect("draw.rs: no `fn dispatch(`");
        let (at, args) = call_in(DRAW, "pending", (from, to))
            .unwrap_or_else(|why| panic!("draw.rs: fn dispatch: {why}"));
        assert_eq!(
            args.len(),
            3,
            "draw.rs:{}: pending takes a span, the bound sites and the invocations: {args:?}",
            line_of(DRAW, at)
        );
        assert!(
            args[0].contains(".span()"),
            "draw.rs:{}: the pendings are keyed by the copy's own span: {:?}",
            line_of(DRAW, at),
            args[0]
        );
        assert!(
            args[1].contains("sites"),
            "draw.rs:{}: the sites are the ones `bind` accumulated: {:?}",
            line_of(DRAW, at),
            args[1]
        );
        assert!(
            args[2].contains("Some("),
            "draw.rs:{}: a dispatch's invocations are known, so its marks have a ceiling: {:?}",
            line_of(DRAW, at),
            args[2]
        );

        let (from, to) = body(DRAW, "fn drew(&mut self").expect("draw.rs: no `fn drew(`");
        let (at, args) = call_in(DRAW, "pending", (from, to))
            .unwrap_or_else(|why| panic!("draw.rs: fn drew: {why}"));
        assert_eq!(
            args.len(),
            3,
            "draw.rs:{}: pending takes a span, the bound sites and the invocations: {args:?}",
            line_of(DRAW, at)
        );
        assert!(
            args[0].contains(".span()"),
            "draw.rs:{}: the pendings are keyed by the copy's own span: {:?}",
            line_of(DRAW, at),
            args[0]
        );
        assert!(
            args[1].contains("sites"),
            "draw.rs:{}: the sites are the ones `bind` accumulated: {:?}",
            line_of(DRAW, at),
            args[1]
        );
        assert_eq!(
            args[2].trim(),
            "None",
            "draw.rs:{}: a draw's invocations are the rasterizer's, so no ceiling covers them: \
             {:?}",
            line_of(DRAW, at),
            args[2]
        );

        // The sites are summed where the stages are bound: T008a's
        // `StoredView::sites` is per instruction, and a draw or dispatch casts
        // once whatever its stages store through.
        let (from, to) = body(DRAW, "fn bind(&mut self").expect("draw.rs: no `fn bind(`");
        assert!(
            !occurrences(&DRAW[from..to], "sites").is_empty(),
            "draw.rs: fn bind does not accumulate the store sites (`StoredView::sites`), so \
             every draw and dispatch reports none"
        );
    }

    #[test]
    fn the_census_key_is_the_span_traffic_records() {
        const HOST: &str = include_str!("host.rs");
        // The census's form is traffic's: `{start:#x}+{len:#x}`.
        assert_eq!(key((0x88af_0000, 0xae0_0000)), "0x88af0000+0xae00000");
        assert!(
            include_str!("host/traffic.rs").contains("{start:#x}+{len:#x}"),
            "traffic no longer prints its copies as an address and a length"
        );
        // And both sides name the same span: the copy's `span()`, never the
        // declared range, which is an offset into it. The gate's `F` — the
        // key's fetched pieces — joins the census only if they do.
        let moved = occurrences(HOST, "traffic::moved(");
        assert_eq!(
            moved.len(),
            2,
            "host.rs records a copy's traffic both ways: up and fetched"
        );
        for at in moved {
            let args = arguments(HOST, at).expect("traffic::moved closes");
            assert!(args.len() >= 2, "traffic::moved(way, span, ranges): {args:?}");
            assert_eq!(
                args[1].trim(),
                "shadow.span()",
                "host.rs:{}: traffic records {:?}, not the copy's `shadow.span()` — the census's \
                 key — so the two lines cannot be joined",
                line_of(HOST, at),
                args[1]
            );
        }
        // The census's own side names it the same way, at every call site.
        // `planned` is made once per joined range — one call in each of
        // `card_before`'s two push loops — so the calls are counted against
        // the pushes: a third push without a call is a range the census never
        // counts, and a call that is not beside a push counts what the plan
        // does not make.
        let planned = calls(HOST, "planned");
        let pushes = occurrences(HOST, "plan.ranges.push(");
        assert_eq!(
            planned.len(),
            pushes.len(),
            "host.rs: {} planned(...) call(s) for {} joined range push(es): one per range, \
             beside its push",
            planned.len(),
            pushes.len()
        );
        let pairs = braces(&code(HOST));
        let mut blocks: Vec<(usize, usize)> =
            pushes.iter().filter_map(|&at| innermost(&pairs, at)).collect();
        blocks.sort_unstable();
        blocks.dedup();
        for (at, args) in &planned {
            assert!(
                args[0].contains("shadow.span()"),
                "host.rs:{}: planned is keyed by {:?}, not the copy's span (`shadow.span()`) — \
                 the key `traffic` records, so `F` joins this call's copy and no other",
                line_of(HOST, *at),
                args[0]
            );
            assert!(
                blocks.contains(&innermost(&pairs, *at).expect("a call is in a block")),
                "host.rs:{}: planned does not stand in the block that pushes its joined range",
                line_of(HOST, *at)
            );
        }
        // And the pre-join side: one call, keyed the same way.
        let call = call_in(HOST, "declaration", (0, HOST.len()));
        let (at, args) = call.unwrap_or_else(|why| panic!("host.rs: {why}"));
        assert!(
            args[0].contains("shadow.span()"),
            "host.rs:{}: declaration is keyed by {:?}, not the copy's span",
            line_of(HOST, at),
            args[0]
        );
    }

    /// The body of the function whose signature starts with `signature`: from
    /// the `{` after it to its matching `}`. `None` when the source has no
    /// such signature, so a control source need not have one.
    fn body(text: &str, signature: &str) -> Option<(usize, usize)> {
        let at = text.find(signature)?;
        let open = at + text[at..].find('{')?;
        let close = braces(&code(text)).into_iter().find(|&(o, _)| o == open)?.1;
        Some((open, close))
    }

    /// `at`'s line in `text`, for a failure a human can act on.
    fn line_of(text: &str, at: usize) -> usize {
        text[..at].matches('\n').count() + 1
    }

    /// The value the `CardRange` literal in `block` gives its field `name`:
    /// the expression after `name:`, `name` itself for the shorthand
    /// (`picked,`), and `None` when the literal does not set it. The literal's
    /// own braces are walked, so a nested call's commas are not fields.
    fn field(block: &str, name: &str) -> Option<String> {
        let start = *occurrences(block, "CardRange {").first()? + "CardRange {".len();
        let code = code(block);
        let mut depth = 1usize;
        let mut from = start;
        for i in start..code.len() {
            match code[i] {
                b'{' | b'(' | b'[' => depth += 1,
                b'}' | b')' | b']' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                b',' if depth == 1 => {
                    let set = block[from..i].trim();
                    from = i + 1;
                    if let Some((key, value)) = set.split_once(':') {
                        if key.trim() == name {
                            return Some(value.trim().to_string());
                        }
                    } else if set == name {
                        return Some(name.to_string());
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The arguments of the call whose name starts at `at`, split at the
    /// commas outside another pair of brackets, so a nested call's arguments
    /// are not the call's own. `None` if it does not close.
    fn arguments(text: &str, at: usize) -> Option<Vec<String>> {
        let code = code(text);
        let open = at + code[at..].iter().position(|&b| b == b'(')?;
        let mut depth = 0usize;
        let mut commas = Vec::new();
        let mut close = None;
        for (i, &b) in code.iter().enumerate().skip(open) {
            match b {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                b',' if depth == 1 => commas.push(i),
                _ => {}
            }
        }
        let close = close?;
        let mut args = Vec::new();
        let mut from = open + 1;
        for comma in commas.into_iter().chain(std::iter::once(close)) {
            args.push(text[from..comma].trim().to_string());
            from = comma + 1;
        }
        // A trailing comma is not an argument: `f(a, b,)` takes two, and a
        // multi-line call is written that way.
        while args.last().is_some_and(|a| a.is_empty()) {
            args.pop();
        }
        Some(args)
    }

    /// Every call of `cardcensus::<name>(` in `text`, as its byte offset and
    /// its arguments.
    fn calls(text: &str, name: &str) -> Vec<(usize, Vec<String>)> {
        let needle = format!("cardcensus::{name}(");
        occurrences(text, &needle)
            .into_iter()
            .filter_map(|at| arguments(text, at).map(|args| (at, args)))
            .collect()
    }

    /// The one call of `cardcensus::<name>(` inside `span`, or what is wrong
    /// with the source.
    fn call_in(
        text: &str,
        name: &str,
        (from, to): (usize, usize),
    ) -> Result<(usize, Vec<String>), String> {
        let mut found: Vec<(usize, Vec<String>)> = calls(text, name)
            .into_iter()
            .filter(|(at, _)| from <= *at && *at < to)
            .collect();
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(format!("no `cardcensus::{name}(` in it")),
            n => Err(format!("{n} calls of `cardcensus::{name}(` in it: one is the contract")),
        }
    }

    /// Every `for` loop in `span`: the keyword's byte, the `{` it opens and
    /// that block's `}`.
    fn loops(text: &str, (from, to): (usize, usize)) -> Vec<(usize, usize, usize)> {
        let code = code(text);
        let pairs = braces(&code);
        let mut all = Vec::new();
        let mut i = from;
        while i + 4 < to {
            if &code[i..i + 3] == b"for"
                && code[i + 3].is_ascii_whitespace()
                && (i == 0 || !(code[i - 1].is_ascii_alphanumeric() || code[i - 1] == b'_'))
                && let Some(open) = (i..to).find(|&j| code[j] == b'{')
                && let Some(&(_, close)) = pairs.iter().find(|&&(o, _)| o == open)
            {
                all.push((i, open, close));
                i = open;
            }
            i += 1;
        }
        all
    }

    /// The innermost `for` block `at` sits in: the loop whose body runs it
    /// once per iteration.
    fn innermost_loop(loops: &[(usize, usize, usize)], at: usize) -> Option<(usize, usize)> {
        loops
            .iter()
            .filter(|&&(_, open, close)| open < at && at < close)
            .min_by_key(|&&(_, open, close)| close - open)
            .map(|&(_, open, close)| (open, close))
    }

    // ---- the per-copy piece mask ------------------------------------------
    //
    // §8 (b)'s safe piece-level share (`journal-granularity.md`), the pre-join
    // named set and not the gate's `D`: per copy, the pieces every declaration
    // touching them called dword, against the pieces any declaration named at
    // all. A piece moves undeclared -> dword-only -> other and never back, and a
    // copy wider than the cap refuses the mask and prints `?` with its reason.

    /// The `dword-only A / B declared` pair in `text`, with `A` as printed
    /// (`?` when the mask was refused), or `None` when the line carries none.
    fn mask_pair(text: &str) -> Option<(&str, &str)> {
        let at = text.find("dword-only ")? + "dword-only ".len();
        let (a, rest) = text[at..].split_once(" / ")?;
        let (b, _) = rest.split_once(" declared")?;
        Some((a.trim(), b.trim()))
    }

    /// The copy line of `span` in what a drain printed.
    fn copy_line(lines: &[String], span: (u64, u64)) -> String {
        let prefix = format!("  {}: ", key(span));
        lines
            .iter()
            .find(|line| line.starts_with(&prefix))
            .unwrap_or_else(|| panic!("no line starting {prefix:?} in {lines:?}"))
            .clone()
    }

    #[test]
    fn a_dword_declaration_over_a_copy_gives_dword_only_equal_to_declared() {
        let _turn = fresh();
        // Two 64 KiB pieces, one dword declaration over both: every piece the
        // declaration touched is declared, and every one of them is dword-only,
        // so the safe share of this copy is 1.
        const SPAN: (u64, u64) = (0x1_0000, 0x2_0000);
        mask(SPAN, 0, 0x2_0000, Class::DWORD, Stage::Compute);
        let lines = drained(1.0);
        let copy = copy_line(&lines, SPAN);
        assert_eq!(mask_pair(&copy), Some(("2", "2")), "{copy}");
        // Beside the existing fields, between the marks ceiling and the stages:
        // the pair is one more group of the same line, appended in a fixed
        // place, and nothing before it moved. (The stages read `?` because this
        // copy's census was fed by the mask alone — `mask` does not speak for
        // the stage labels, which `planned` and `declaration` set.)
        assert!(
            copy.contains(", marks<=0, dword-only 2 / 2 declared, stages "),
            "{copy}"
        );
        // The head adds up the same two numbers over the tick's copies.
        assert_eq!(mask_pair(&lines[0]), Some(("2", "2")), "{}", lines[0]);
    }

    #[test]
    fn a_typed_declaration_clears_the_dword_piece_it_touches() {
        let _turn = fresh();
        // One piece, declared dword, then half of it declared typed: the whole
        // 64 KiB piece is other now. The piece is the unit — one non-dword
        // declaration poisons it, which is the unclassed-declaration mechanism
        // at piece scale — so the share is 0/1, not 1/2.
        const SPAN: (u64, u64) = (0x11_0000, 0x1_0000);
        mask(SPAN, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        mask(SPAN, 0, 0x8000, Class::TYPED, Stage::Compute);
        let lines = drained(1.0);
        let copy = copy_line(&lines, SPAN);
        assert_eq!(mask_pair(&copy), Some(("0", "1")), "{copy}");
    }

    #[test]
    fn a_dword_after_a_typed_declaration_still_leaves_the_piece_other() {
        let _turn = fresh();
        // The order cannot matter: a piece that is other is other for good, so
        // a later dword declaration does not buy it back. Two copies, the two
        // orders, one piece each, one dword and one typed declaration over it.
        const DWORD_FIRST: (u64, u64) = (0x21_0000, 0x1_0000);
        const TYPED_FIRST: (u64, u64) = (0x31_0000, 0x1_0000);
        mask(DWORD_FIRST, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        mask(DWORD_FIRST, 0, 0x1_0000, Class::TYPED, Stage::Compute);
        mask(TYPED_FIRST, 0, 0x1_0000, Class::TYPED, Stage::Compute);
        mask(TYPED_FIRST, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        let lines = drained(1.0);
        for span in [DWORD_FIRST, TYPED_FIRST] {
            let copy = copy_line(&lines, span);
            assert_eq!(mask_pair(&copy), Some(("0", "1")), "{copy}");
        }
    }

    #[test]
    fn two_dword_declarations_over_an_overlapping_piece_count_it_once() {
        let _turn = fresh();
        // Three pieces; the two declarations share the middle one. The
        // declarations overlap, the pieces do not: 3 dword-only, 3 declared.
        const SPAN: (u64, u64) = (0x41_0000, 0x3_0000);
        mask(SPAN, 0, 0x2_0000, Class::DWORD, Stage::Compute);
        mask(SPAN, 0x1_0000, 0x3_0000, Class::DWORD, Stage::Compute);
        let lines = drained(1.0);
        let copy = copy_line(&lines, SPAN);
        assert_eq!(mask_pair(&copy), Some(("3", "3")), "{copy}");
    }

    #[test]
    fn the_copy_line_prints_the_pair_and_the_head_aggregates_it() {
        let _turn = fresh();
        const FIRST: (u64, u64) = (0x51_0000, 0x2_0000);
        const SECOND: (u64, u64) = (0x61_0000, 0x2_0000);
        // One copy with a dword piece and a typed one, one with both dword.
        mask(FIRST, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        mask(FIRST, 0x1_0000, 0x2_0000, Class::TYPED, Stage::Compute);
        mask(SECOND, 0, 0x2_0000, Class::DWORD, Stage::Compute);
        // Three frames to the interval. Every count beside the pair is divided
        // by them; the pair is not — a copy's pieces do not grow with the frame
        // rate — so a printer that ran it through `shown()` reads 1/1 here.
        let lines = drained(3.0);
        let head = &lines[0];
        assert_eq!(mask_pair(head), Some(("3", "4")), "{head}");
        assert!(
            head.contains("; dword-only 3 / 4 declared; the most:"),
            "{head}"
        );
        assert_eq!(mask_pair(&copy_line(&lines, FIRST)), Some(("1", "2")));
        assert_eq!(mask_pair(&copy_line(&lines, SECOND)), Some(("2", "2")));
    }

    #[test]
    fn a_copy_above_the_mask_cap_prints_the_named_unknown() {
        let _turn = fresh();
        // One piece more than the cap: no mask is allocated, and the line says
        // so instead of dividing something it never measured. `N` is the
        // copy's piece count — the most it could have declared — and the
        // reason names the cap.
        const SPAN: (u64, u64) = (0x71_0000, (MASK_PIECES as u64 + 1) * 0x1_0000);
        mask(SPAN, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        let lines = drained(1.0);
        let copy = copy_line(&lines, SPAN);
        assert_eq!(
            mask_pair(&copy).map(|(a, b)| (a, b.parse::<usize>().ok())),
            Some(("?", Some(MASK_PIECES + 1))),
            "{copy}"
        );
        let reason = format!(
            "(mask refused: copy {} pieces over the {}-piece cap)",
            MASK_PIECES + 1,
            MASK_PIECES
        );
        assert!(copy.contains(&reason), "{copy}");
        assert!(!copy.contains("dword-only 0"), "{copy}");
        // And the head cannot total a mask that was never allocated: it is `?`
        // too, with the refusal counted.
        assert!(
            lines[0].contains(&format!(
                "; dword-only ? / {} declared (mask refused on 1 copy); the most:",
                MASK_PIECES + 1
            )),
            "{}",
            lines[0]
        );
    }

    #[test]
    fn a_dword_declaration_through_an_unknown_stage_leaves_the_piece_other() {
        let _turn = fresh();
        // A dword store through a stage the translator could not name is not a
        // writer the journal can trust: nothing says those bytes were stored as
        // dwords of this piece, so the piece is other, never dword-only — the
        // same veto `why()` puts on coverage, or the mask would be more
        // optimistic than the gate it feeds. Twice, because the veto has two
        // jobs: it must not make a piece dword-only, and it must clear a piece
        // a nameable stage already made dword-only.
        const ALONE: (u64, u64) = (0x81_0000, 0x1_0000);
        const AFTER: (u64, u64) = (0x91_0000, 0x1_0000);
        mask(ALONE, 0, 0x1_0000, Class::DWORD, Stage::Unknown);
        mask(AFTER, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        mask(AFTER, 0, 0x1_0000, Class::DWORD, Stage::Unknown);

        let lines = drained(1.0);
        for span in [ALONE, AFTER] {
            let copy = copy_line(&lines, span);
            assert_eq!(
                mask_pair(&copy),
                Some(("0", "1")),
                "one piece, touched by a dword store whose stage is unknown: other, and not \
                 dword-only: {copy}"
            );
        }
    }

    #[test]
    fn a_copy_off_the_grid_is_cut_where_the_compare_cuts_it() {
        let _turn = fresh();
        // T017 F10's shape: a copy that begins and ends inside a piece. Its own
        // grid is the compare's — the bytes cut at 64 KiB of title memory and
        // clipped to the copy, piece 0 holding the copy's offset 0 — so this
        // copy is three pieces, not the two `len / 64 KiB` gives.
        const SPAN: (u64, u64) = (0x1_8000, 0x2_0000);
        assert_eq!(
            pieces_of(SPAN),
            3,
            "the compare's cut clips to the copy: 0x18000..0x38000 is three pieces, not \
             len / 64 KiB's two"
        );
        // A declaration over the whole copy declares every piece of that grid,
        // the last of which is half outside the copy.
        mask(SPAN, 0, 0x2_0000, Class::DWORD, Stage::Compute);
        // And a declaration whose last byte lands mid-piece marks the piece it
        // lands in and no other: this copy's two pieces are cut from 0x38000,
        // so [0xf000, 0x16000) is the tail of the second alone. The pair's
        // denominator is the pieces a declaration *named* — the set a journal
        // could cover — and not the copy's two-piece grid: the first piece was
        // never declared, so one declaration over one piece reads `1 / 1` and
        // the copy's grid is only the bound above it.
        const MID: (u64, u64) = (0x3_8000, 0x1_8000);
        assert_eq!(pieces_of(MID), 2, "0x38000..0x50000 is two pieces");
        mask(MID, 0xf000, 0x16000, Class::DWORD, Stage::Compute);

        let lines = drained(1.0);
        let copy = copy_line(&lines, SPAN);
        let (dword, declared) = mask_pair(&copy).expect("the pair");
        // The tie below holds because this declaration covers the whole copy:
        // the pieces it named and the copy's grid are then the same set.
        assert_eq!(
            declared.parse::<u64>().expect("a count"),
            pieces_of(SPAN),
            "a declaration over the whole copy declares every piece of its own grid: {copy}"
        );
        assert_eq!((dword, declared), ("3", "3"), "{copy}");
        let copy = copy_line(&lines, MID);
        assert_eq!(
            mask_pair(&copy),
            Some(("1", "1")),
            "one piece declared, and dword-only: the denominator is the declared set, not this \
             copy's two-piece grid: {copy}"
        );
        // And it moves with what is declared, not with the copy: a second tick
        // re-declares the tail and adds the first piece — which no declaration
        // had named — and the same copy reads `2 / 2`, its whole grid. (The tail
        // is declared again because a tick's mask is that tick's declarations:
        // the drain above dropped the last one.)
        mask(MID, 0xf000, 0x16000, Class::DWORD, Stage::Compute);
        mask(MID, 0, 0x8000, Class::DWORD, Stage::Compute);
        let lines = drained(1.0);
        let copy = copy_line(&lines, MID);
        assert_eq!(
            mask_pair(&copy),
            Some(("2", "2")),
            "both pieces declared now, both dword-only: the copy is unchanged and the \
             denominator grew to its grid: {copy}"
        );
    }

    #[test]
    fn a_dword_union_is_other_not_dword_only() {
        let _turn = fresh();
        // A union holding DWORD and ATOMIC carries the dword bit and is not
        // covered: `covered()` is exactly DWORD and nothing beside it, because
        // a journal would have to write the atomic's bytes too. So the
        // undeclared -> dword-only transition is reached by no other class —
        // a test of the bit (`holds(Class::DWORD)`) instead of the class would
        // read 1 / 1 here and hand the gate a share it cannot journal. Sniffed
        // twice: as the only declaration on the piece, and after a dword one.
        const ALONE: (u64, u64) = (0xa1_0000, 0x1_0000);
        const AFTER: (u64, u64) = (0xb1_0000, 0x1_0000);
        mask(
            ALONE,
            0,
            0x1_0000,
            Class::DWORD.or(Class::ATOMIC),
            Stage::Compute,
        );
        mask(AFTER, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        mask(
            AFTER,
            0,
            0x1_0000,
            Class::DWORD.or(Class::ATOMIC),
            Stage::Compute,
        );

        let lines = drained(1.0);
        for span in [ALONE, AFTER] {
            let copy = copy_line(&lines, span);
            assert_eq!(
                mask_pair(&copy),
                Some(("0", "1")),
                "one piece, touched by a dword-atomic union: other, and not dword-only: {copy}"
            );
        }
    }

    // ---- the host's side of the mask: one call per pre-join declaration -----
    //
    // `mask` has no caller at `f58f2b65`, so every copy line and the head print
    // `0 / 0` on a live run. The production round adds, beside the existing
    // `declaration(...)` in `card_before`'s pre-join loop, one
    // `cardcensus::mask(shadow.span(), from, to, class, stage)` per declaration,
    // with `from`/`to` the declaration's OWN `[address, end)` of title memory as
    // offsets from the copy's `span()`: `r.0 - copy_start` and `r.1 -
    // copy_start`, never the compare's clamped `CardSpan` (which rounds a
    // declaration lying outside the copy into it) and never a length the
    // compare rounded up to whole pieces. A declaration whose extent is not
    // wholly inside the copy is SKIPPED, not handed to the mask: `Refused::
    // Beyond` voids the copy's whole pair (`?`) and a declaration past the
    // copy's end — `gpu_writes` clamps it to zero bytes — names none of the
    // copy's pieces. The five tests below are the wire: each drives the pair
    // its fixture must print, then requires the host to make the call that
    // prints it.

    /// One `cardcensus::mask(` call: where it is, its arguments, the loop it is
    /// made in and that loop's own header and extent-field names.
    struct PreJoinMask {
        /// The call's byte offset in `host.rs`.
        at: usize,
        /// Its arguments, as written.
        args: Vec<String>,
        /// The `{`…`}` of the `for` block that runs it once per declaration.
        loop_body: (usize, usize),
        /// That loop's header, `for ((start, end, class, compute), span) in …`.
        pattern: String,
        /// The names the header gives the declaration's start and end — `r.0`
        /// and `r.1` in the brief.
        extent: (String, String),
    }

    /// The mask call `card_before` makes beside its pre-join declaration, or
    /// what is wrong with the source. There is none at `f58f2b65`: that is the
    /// lane's first RED, and each test says which behaviour it is missing.
    fn pre_join_mask(text: &str) -> Result<PreJoinMask, String> {
        let (from, to) = body(text, "fn card_before(").ok_or("host.rs: no `fn card_before(`")?;
        let (at, args) = call_in(text, "mask", (from, to))?;
        let loops = loops(text, (from, to));
        let (open, close) = innermost_loop(&loops, at).ok_or_else(|| {
            format!(
                "host.rs:{}: the mask is made once for the copy, not once per declared range",
                line_of(text, at)
            )
        })?;
        let (keyword, _, _) = *loops
            .iter()
            .find(|&&(_, o, c)| (o, c) == (open, close))
            .ok_or("host.rs: the mask is not made in a `for` loop")?;
        let pattern = text[keyword..open].to_string();
        let extent = declaration_extent(text, keyword, open)?;
        Ok(PreJoinMask {
            at,
            args,
            loop_body: (open, close),
            pattern,
            extent,
        })
    }

    /// The two field names the pre-join loop gives a declaration's extent, from
    /// its own header. The mask has to be handed the declaration's own bytes,
    /// so the loop cannot throw the extent away (`_`): a pair nobody can trace
    /// back to a declaration is what this lane exists to prevent.
    fn declaration_extent(
        text: &str,
        keyword: usize,
        open: usize,
    ) -> Result<(String, String), String> {
        let header = &text[keyword..open];
        let inner = header.find("((").map(|i| i + 2).ok_or_else(|| {
            format!(
                "host.rs:{}: the pre-join loop's pattern is not a declaration tuple: {header:?}",
                line_of(text, keyword)
            )
        })?;
        let close = header[inner..]
            .find(')')
            .map(|i| inner + i)
            .ok_or_else(|| {
                format!(
                    "host.rs:{}: the declaration tuple does not close: {header:?}",
                    line_of(text, keyword)
                )
            })?;
        let fields: Vec<&str> = header[inner..close].split(',').map(str::trim).collect();
        if fields.len() != 4 {
            return Err(format!(
                "host.rs:{}: a declaration is its extent, its class and the stage that made it: {header:?}",
                line_of(text, keyword)
            ));
        }
        for (field, name) in fields[..2].iter().zip(["start", "end"]) {
            if *field == "_" {
                return Err(format!(
                    "host.rs:{}: the pre-join loop throws the declaration's {name} away ({header:?}): the mask cannot be handed an extent the loop never named",
                    line_of(text, keyword)
                ));
            }
        }
        Ok((fields[0].to_string(), fields[1].to_string()))
    }

    /// Whether `expr` names `ident` as an identifier, not as part of a longer
    /// word: reading a call's arguments, `end` is not `extend`.
    fn mentions(expr: &str, ident: &str) -> bool {
        expr.match_indices(ident).any(|(at, _)| {
            let before = expr[..at].chars().next_back();
            let after = expr[at + ident.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    }

    /// The contract the host's pre-join mask call keeps whatever fixture a test
    /// names: one call, five arguments, keyed by the copy, made beside
    /// `declaration` in the loop that runs once per declaration, before the
    /// join, and handed the loop's own extent fields as offsets from the copy's
    /// start.
    fn check_pre_join_mask(text: &str) -> Result<PreJoinMask, String> {
        let site = pre_join_mask(text)?;
        let args = &site.args;
        let at = line_of(text, site.at);
        if args.len() != 5 {
            return Err(format!(
                "host.rs:{at}: mask takes the copy's span, the declaration's own [from, to), its class and stage: {args:?}"
            ));
        }
        if !args[0].contains("shadow.span()") {
            return Err(format!(
                "host.rs:{at}: the mask is keyed by {:?}, not the copy's `shadow.span()` — the key the declaration and the plan use: {args:?}",
                args[0]
            ));
        }
        let body = &text[site.loop_body.0..site.loop_body.1];
        if occurrences(body, "cardcensus::declaration(").is_empty() {
            return Err(format!(
                "host.rs:{at}: the mask is not made beside the declaration it belongs to, in the loop that runs once per declaration: {args:?}"
            ));
        }
        if !occurrences(body, "plan.ranges.push(").is_empty() {
            return Err(format!(
                "host.rs:{at}: the mask is made in the loop that pushes the joined ranges: the pre-join declarations are what it measures, and the join has already merged their extents"
            ));
        }
        let (start, end) = &site.extent;
        for (arg, field) in [(1usize, start), (2usize, end)] {
            if !mentions(&args[arg], field) || !mentions(&args[arg], "copy_start") {
                return Err(format!(
                    "host.rs:{at}: mask's argument {} is {:?}: it must be the declaration's own `{field}` as an offset from the copy's start (`copy_start`) — not the compare's clamped span, whose extent has already been cut to the copy and truncated to u32",
                    arg + 1,
                    args[arg]
                ));
            }
        }
        for bad in ["span.from", "span.to", "pieces", "clamp(", "min("] {
            if args[1..3].iter().any(|a| a.contains(bad)) {
                return Err(format!(
                    "host.rs:{at}: the extent is {:?}: the mask must be handed the declaration's own bytes — a clamped or rounded extent moves pieces between the pair's two halves and the mask cannot tell",
                    &args[1..3]
                ));
            }
        }
        for wanted in ["class", "stage"] {
            if !args.iter().any(|a| mentions(a.as_str(), wanted)) {
                return Err(format!(
                    "host.rs:{at}: mask is not handed the declaration's `{wanted}`: {args:?}"
                ));
            }
        }
        // The guard: the call stands in an `if` whose condition is an `in_copy`
        // of the loop's own extent against the copy's span. That arithmetic —
        // `from >= start && to <= start + len && to >= from` — is pinned on
        // numbers (`a_declaration_is_in_the_copy_only_when_its_whole_extent_is`);
        // here only the shape is read, so a guard whose operators are wrong
        // cannot hide behind a condition that merely names the right fields.
        let pairs = braces(&code(text));
        let (open, _) = innermost(&pairs, site.at)
            .ok_or_else(|| format!("host.rs:{at}: the mask call stands in no block"))?;
        let header = &text[site.loop_body.0..open];
        let at_if = *occurrences(header, "if ").last().ok_or_else(|| {
            format!(
                "host.rs:{at}: the mask is called unconditionally: an extent outside the copy would refuse the copy's whole pair"
            )
        })?;
        let condition = &header[at_if..];
        let (start, end) = &site.extent;
        if !condition.contains("in_copy(") || condition.contains("!in_copy(") {
            return Err(format!(
                "host.rs:{at}: the guard's condition is {:?}: the call must stand in `if in_copy({start}, {end}, …)`, whose arithmetic is pinned numerically — an inline comparison here is a contract no fixture can read, and `!in_copy` is the refusal read backwards",
                condition.trim()
            ));
        }
        for needed in [start.as_str(), end.as_str()] {
            if !mentions(condition, needed) {
                return Err(format!(
                    "host.rs:{at}: the guard's condition is {:?}: it must bound the declaration's own extent (`{start}`, `{end}`), not something else",
                    condition.trim()
                ));
            }
        }
        if !(condition.contains("shadow.span()")
            || (condition.contains("copy_start") && condition.contains("copy_len")))
        {
            return Err(format!(
                "host.rs:{at}: the guard's condition is {:?}: it must bound the extent by the copy's own span (`shadow.span()`, or its `copy_start` and `copy_len`), so an extent past the copy is skipped rather than refused",
                condition.trim()
            ));
        }
        Ok(site)
    }

    #[test]
    fn a_whole_copy_declaration_is_masked_with_the_copy_s_own_extent() {
        let _turn = fresh();
        // The host's side of a whole-copy declaration: a copy of two pieces,
        // and a dword store over all of it, declared at the absolute title
        // addresses `[0x10000, 0x30000)`. Its offsets from the copy's start
        // are `(0, 0x20000)`, and that is the extent the mask must be handed.
        const SPAN: (u64, u64) = (0x1_0000, 0x2_0000);
        let (from, to) = (0x1_0000 - SPAN.0, 0x3_0000 - SPAN.0);
        assert_eq!((from, to), (0, 0x2_0000));
        mask(SPAN, from, to, Class::DWORD, Stage::Compute);
        let lines = drained(1.0);
        let copy = copy_line(&lines, SPAN);
        assert_eq!(mask_pair(&copy), Some(("2", "2")), "{copy}");
        assert_eq!(mask_pair(&lines[0]), Some(("2", "2")), "{}", lines[0]);
        // And `card_before` makes that call: once per declaration, beside the
        // `declaration(...)` that keeps the count, keyed by the copy.
        const HOST: &str = include_str!("host.rs");
        check_pre_join_mask(HOST)
            .unwrap_or_else(|why| panic!("a whole-copy declaration never reaches the mask: {why}"));
    }

    #[test]
    fn a_declaration_over_part_of_the_copy_names_the_pieces_it_touches_once() {
        let _turn = fresh();
        // Four pieces. Two dword declarations, overlapping on the first piece:
        // `[0, 0x10000)` names piece 0, `[0x8000, 0x18000)` names pieces 0 and
        // 1. Two pieces are named, each once; the copy's other two pieces are
        // not in the denominator — it is the declared set (§8 (b)), not the
        // grid.
        const SPAN: (u64, u64) = (0x1_0000, 0x4_0000);
        assert_eq!(pieces_of(SPAN), 4);
        mask(
            SPAN,
            0x1_0000 - SPAN.0,
            0x2_0000 - SPAN.0,
            Class::DWORD,
            Stage::Compute,
        );
        mask(
            SPAN,
            0x1_8000 - SPAN.0,
            0x2_8000 - SPAN.0,
            Class::DWORD,
            Stage::Compute,
        );
        let copy = copy_line(&drained(1.0), SPAN);
        assert_eq!(
            mask_pair(&copy),
            Some(("2", "2")),
            "two pieces named, each once, and both dword-only: {copy}"
        );
        // The call is made per declaration, from the copy's declared ranges —
        // not once per copy and not over the join's merged spans, which would
        // count each piece once however many declarations named it.
        const HOST: &str = include_str!("host.rs");
        let site = check_pre_join_mask(HOST).unwrap_or_else(|why| {
            panic!("a declaration over part of the copy names nothing: {why}")
        });
        assert!(
            site.pattern.contains("ranges.iter()"),
            "host.rs:{}: the mask's loop walks {:?}, not the copy's declared ranges (`ranges.iter()`), so it is not one call per declaration: {}",
            line_of(HOST, site.at),
            site.pattern,
            "a piece named by two declarations must still be counted once"
        );
    }

    #[test]
    fn a_declaration_ending_mid_piece_marks_that_piece_and_no_other() {
        let _turn = fresh();
        // A copy that begins inside a piece: 0x38000..0x50000 is two pieces of
        // the compare's grid, cut at 0x40000, and piece 0 holds the copy's
        // offset 0.
        const OFF: (u64, u64) = (0x3_8000, 0x1_8000);
        assert_eq!(pieces_of(OFF), 2);
        // One dword declaration, absolute `[0x39000, 0x3f000)`: the copy's
        // offsets `[0x1000, 0x7000)`, inside piece 0 and ending mid-piece. One
        // piece is touched, so the pair is 1 / 1.
        let (from, to) = (0x3_9000 - OFF.0, 0x3_f000 - OFF.0);
        assert_eq!((from, to), (0x1000, 0x7000));
        mask(OFF, from, to, Class::DWORD, Stage::Compute);
        let copy = copy_line(&drained(1.0), OFF);
        assert_eq!(
            mask_pair(&copy),
            Some(("1", "1")),
            "the declaration's last byte lands mid-piece: that piece is named, and no other: {copy}"
        );
        // The length the compare rounds this declaration to is one whole piece
        // (0x10000 bytes), because that is what it hashes. A caller that used
        // it as the declaration's length would hand the mask `[0x1000,
        // 0x11000)`, reach into the next piece, and print 2 / 2 — so this
        // assertion, and only this one, is what dies when the extent comes from
        // the CardSpan instead of the declaration's own end (`r.1`).
        mask(OFF, from, from + 0x1_0000, Class::DWORD, Stage::Compute);
        let copy = copy_line(&drained(1.0), OFF);
        assert_eq!(
            mask_pair(&copy),
            Some(("2", "2")),
            "the rounded length crosses the piece boundary; the exact extent above must not: {copy}"
        );
        // And the host passes the loop's own end: no `span.to`, no `pieces`.
        const HOST: &str = include_str!("host.rs");
        check_pre_join_mask(HOST).unwrap_or_else(|why| {
            panic!("a declaration ending mid-piece is not masked exactly: {why}")
        });
    }

    #[test]
    fn a_declaration_outside_the_copy_is_skipped_and_the_pair_stands() {
        let _turn = fresh();
        // The copy's declarations, and one a shader's range past the copy's end
        // makes: `gpu_writes` clamps its length to what is left of the copy, so
        // it is empty and wholly outside. The host skips it; the pair and the
        // head total are the inside declaration's alone.
        const SPAN: (u64, u64) = (0x5_0000, 0x2_0000);
        mask(
            SPAN,
            0x5_0000 - SPAN.0,
            0x7_0000 - SPAN.0,
            Class::DWORD,
            Stage::Compute,
        );
        let outside = (0x7_0000u64, 0x7_1000u64);
        assert!(
            outside.0 >= SPAN.0 + SPAN.1,
            "the declaration lies past the copy's end"
        );
        let lines = drained(1.0);
        let copy = copy_line(&lines, SPAN);
        assert_eq!(
            mask_pair(&copy),
            Some(("2", "2")),
            "a declaration outside the copy corrupts neither the pair nor the head: {copy}"
        );
        assert_eq!(mask_pair(&lines[0]), Some(("2", "2")), "{}", lines[0]);
        // What the alternative prints, and why it is not taken: handed to the
        // mask, the same extent is a refusal that clears what the copy had
        // already counted — a `?` over a grid nothing measured, for a
        // declaration that names none of the copy's pieces.
        const OTHER: (u64, u64) = (0x6_0000, 0x1_0000);
        mask(OTHER, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        let (from, to) = (OTHER.1 + 0x1000, OTHER.1 + 0x2000);
        assert!(
            from > OTHER.1 && to > OTHER.1,
            "the extent lies past the copy"
        );
        mask(OTHER, from, to, Class::DWORD, Stage::Compute);
        let copy = copy_line(&drained(1.0), OTHER);
        assert_eq!(
            mask_pair(&copy),
            Some(("?", "1")),
            "Beyond names the refusal and clears the pair: the host must skip instead: {copy}"
        );
        assert!(
            copy.contains("(mask refused: a declaration lies outside the copy)"),
            "{copy}"
        );
        // The guard — that the call stands under an `in_copy` of the loop's own
        // extent against the copy's span, and is not made unconditionally — is
        // `check_pre_join_mask`'s, asserted there for this and every other
        // fixture of it; its arithmetic is pinned on numbers in
        // `a_declaration_is_in_the_copy_only_when_its_whole_extent_is`.
        const HOST: &str = include_str!("host.rs");
        check_pre_join_mask(HOST)
            .unwrap_or_else(|why| panic!("an extent outside the copy is not guarded: {why}"));
    }

    #[test]
    fn the_head_aggregates_each_copy_s_declared_pieces() {
        let _turn = fresh();
        // Two copies: the first with a dword piece and a typed one, the second
        // wholly dword. Their declarations are absolute `[0x80000, 0xa0000)`
        // in two halves and `[0xb0000, 0xd0000)` whole.
        const FIRST: (u64, u64) = (0x8_0000, 0x2_0000);
        const SECOND: (u64, u64) = (0xb_0000, 0x2_0000);
        mask(
            FIRST,
            0x8_0000 - FIRST.0,
            0x9_0000 - FIRST.0,
            Class::DWORD,
            Stage::Compute,
        );
        mask(
            FIRST,
            0x9_0000 - FIRST.0,
            0xa_0000 - FIRST.0,
            Class::TYPED,
            Stage::Compute,
        );
        mask(
            SECOND,
            0xb_0000 - SECOND.0,
            0xd_0000 - SECOND.0,
            Class::DWORD,
            Stage::Compute,
        );
        // Three frames: the pair is a set of pieces and is not divided by them.
        let lines = drained(3.0);
        assert_eq!(mask_pair(&lines[0]), Some(("3", "4")), "{}", lines[0]);
        assert!(
            lines[0].contains("; dword-only 3 / 4 declared; the most:"),
            "{}",
            lines[0]
        );
        assert_eq!(mask_pair(&copy_line(&lines, FIRST)), Some(("1", "2")));
        assert_eq!(mask_pair(&copy_line(&lines, SECOND)), Some(("2", "2")));
        // Which is only true because every declaration is keyed to its own
        // copy's span: a mask made against the span of the first declaration
        // the tick saw would total one copy and print it as the frame's.
        const HOST: &str = include_str!("host.rs");
        let site = check_pre_join_mask(HOST).unwrap_or_else(|why| {
            panic!("the head cannot aggregate a pair the host never makes: {why}")
        });
        assert!(
            site.args[0].contains("shadow.span()"),
            "host.rs:{}: the mask is not keyed by the copy the declaration is on: {:?}",
            line_of(HOST, site.at),
            site.args[0]
        );
    }

    #[test]
    fn a_classless_declaration_counts_in_the_denominator() {
        let _turn = fresh();
        // A view whose class the translation could not name: `StoreClass::NONE`,
        // bits 0. It is not covered, so `A` loses the piece — but the
        // declaration still *named* it, and `B` is the set a journal could
        // cover. Skipping classless declarations would shrink the denominator
        // and raise the share, the one direction the pair must never move.
        // One piece, `NONE` alone: 0 / 1, at the copy and at the head.
        const SPAN: (u64, u64) = (0xc_0000, 0x1_0000);
        mask(SPAN, 0, 0x1_0000, Class::NONE, Stage::Compute);
        let lines = drained(1.0);
        let copy = copy_line(&lines, SPAN);
        assert_eq!(
            mask_pair(&copy),
            Some(("0", "1")),
            "a classless declaration names its piece and is not dword-only: {copy}"
        );
        assert_eq!(mask_pair(&lines[0]), Some(("0", "1")), "{}", lines[0]);
        // And one-way: a dword declaration after it cannot take the piece back.
        mask(SPAN, 0, 0x1_0000, Class::NONE, Stage::Compute);
        mask(SPAN, 0, 0x1_0000, Class::DWORD, Stage::Compute);
        let copy = copy_line(&drained(1.0), SPAN);
        assert_eq!(
            mask_pair(&copy),
            Some(("0", "1")),
            "a dword store after the classless one leaves the piece other: {copy}"
        );
        // The host hands the mask the declaration's own class: a caller that
        // substituted `DWORD` for a classless declaration would print 1 / 1.
        const HOST: &str = include_str!("host.rs");
        let site = check_pre_join_mask(HOST).unwrap_or_else(|why| {
            panic!("a classless declaration is not handed to the mask: {why}")
        });
        assert!(
            mentions(&site.args[3], "class"),
            "host.rs:{}: mask's fourth argument is {:?}, not the declaration's own class — substituting DWORD for a classless one would read 1 / 1",
            line_of(HOST, site.at),
            site.args[3]
        );
    }

    #[test]
    fn a_declaration_is_in_the_copy_only_when_its_whole_extent_is() {
        // The guard the host's mask call stands under, pinned on numbers rather
        // than on the text of a condition: `*end <= …` → `*end < …` (or
        // `*start >= …` → `*start > …`) survived every test, and either drops
        // the whole-copy declaration — the shape the denominator rests on, so a
        // whole-copy classless declaration skipped beside an inside dword one
        // would print 100 % where the honest pair is 0 %. The arithmetic has one
        // home, `in_copy`, for that reason.
        //
        // A copy off the grid but ending on a piece boundary (0x38000..0x50000),
        // and a second whose end lands mid-piece (..0x4ffff).
        const SPAN: (u64, u64) = (0x3_8000, 0x1_8000);
        let (start, end) = (SPAN.0, SPAN.0 + SPAN.1);
        for (from, to, inside) in [
            // The whole copy, and the copy's first and last bytes.
            (start, end, true),
            (start, start + 0x1000, true),
            (start + 0x1000, end, true),
            (start + 0x1000, start + 0x7000, true),
            // Zero-length extents name no piece, and are inside it.
            (start, start, true),
            (end, end, true),
            (start + 0x1000, start + 0x1000, true),
            // One byte before its start; a whole copy's worth from before it.
            (start - 1, start + 1, false),
            (start - 0x1000, end, false),
            // One byte past its end; an extent that overshoots it.
            (start, end + 1, false),
            (start + 0x1000, end + 1, false),
            // Reversed; and empty, but past the end.
            (start + 0x2000, start + 0x1000, false),
            (end + 1, end + 1, false),
        ] {
            assert_eq!(
                in_copy(from, to, SPAN),
                inside,
                "{from:#x}..{to:#x} in {:#x}+{:#x}",
                SPAN.0,
                SPAN.1
            );
        }
        // A copy whose own end is not on the mask's grid: a declaration ending
        // there is inside and one byte further is not, so the guard cannot be
        // fooled by rounding the extent up to a piece.
        const ODD: (u64, u64) = (0x3_8000, 0x1_7fff);
        let odd_end = ODD.0 + ODD.1;
        assert_eq!(odd_end % 0x1_0000, 0xffff, "the copy's end is mid-piece");
        assert!(in_copy(ODD.0, odd_end, ODD));
        assert!(!in_copy(ODD.0, odd_end + 1, ODD));
    }
}
