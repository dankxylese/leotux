//! Which title memory the title wrote since a host copy took it (decision
//! 0007, "Copies of title memory"). The runtime reserves title GPU memory
//! with write watching (`victory-hle` xmem), so the kernel keeps a dirty bit
//! per 4 KiB page; asking for a range's written pages also clears them. Host
//! copies of the same memory can overlap (nested buffers, textures in
//! buffers), so what one asks is kept here for the others: a journal of
//! each page's last write, numbered by the asking.
//!
//! Physical-page views (xmem's sections) cannot be write-watched. There a
//! copy leaves each 64 KiB block it took read-only, and our vectored handler
//! takes the first write to it: it notes the block as written and gives the
//! write access back. The runtime tells us when it maps or unmaps views
//! ([`title_memory_remapped`]), which resets their protection. Blocks found
//! wholly uncommitted are skipped while they remain so; one query can
//! confirm a whole region, including ordinary reservations between views.
//!
//! The title shows one physical page at several addresses, and writes it
//! through one while the card reads it at another. So a block is clean, and
//! known by its bit, only while every view of its page is read-only
//! ([`cover`]): a write through any of them faults, opens them all and takes
//! clean and bit from all of them ([`open`]). A view mapped anew of a page
//! that is guarded elsewhere has the others looked at again
//! ([`views_mapped`]). What we write ourselves is told at one address and
//! counts at all ([`writing`], [`landed_beside`], [`wrote`]). Not so for a
//! page shown in more than [`MANY_VIEWS`] places (what the title shows where
//! it has nothing). `VICTORY_VIEW_GUARD=0`: each address for itself, as
//! before.
//!
//! The sets above are the guards' state, and it is sharded by address: one
//! [`Guards`] and one mutex for each hash of the 64 MiB region a block lies in
//! (8 of them, which is the default; `VICTORY_GUARDS_SHARDED=0` keeps the one
//! mutex — see [`sharded`]). An asker walks its range in address order and
//! holds one shard's lock at a time ([`Segments`]), so askers over different
//! heaps never queue on the same mutex, and no thread waits for a second
//! shard while holding one — no order between them has to be kept. What
//! Windows is asked about a range (what is committed there, where its views
//! end) is asked with no lock held; a change of a block's protection, and the
//! note of what it means (guarded, clean, open), is made under its shard's
//! lock, as one step — never with one of the two without the other, which
//! would either lose a write of the title's or leave a fault nobody takes.
//! One ask makes one call for each run of blocks that follow one another,
//! where it made one for each block.
//!
//! The one thing no single shard can decide alone is a page the title shows at
//! more than one address: a block is clean only while *every* view of its page
//! is read-only, and those views lie in as many shards. So the page's views
//! are taken together in one step over all of them ([`ViewsStep`], taken
//! before any shard's lock and given back after the last): [`cover_here`]
//! makes each view read-only and only then notes the block clean, and
//! [`open_fault`] tells every view written and only then gives the write
//! access back — neither in between the other's halves. That step is taken for
//! the pages shown at more than one address only (some per cent of the blocks a
//! frame guards, see the "guards over several views of a page" line); a page
//! shown once is guarded, opened and unguarded by its own shard's lock alone,
//! as it was with one mutex.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Bound, RangeBounds};
use std::sync::{Condvar, Mutex, RwLock};

/// The unit tracked and copied: 64 KiB, the console's page (the kernel's
/// 4 KiB pages fold into it). Finer units made the checks of the world's
/// big buffers cost more than the copies they saved.
pub(crate) const PAGE: usize = 64 << 10;
/// The kernel's page, the unit of its answers.
const KERNEL_PAGE: usize = 4096;

/// The unit of the journal's coarsest summary, the 64 MiB region of address
/// space ("page >> 14" of a kernel page, here `at >> 26`): 1024 of the
/// journal's pages ([`PAGE`]). A refresh asks whether any write was noted in
/// the regions of its span before walking a page of it
/// ([`untouched_since`]).
const REGION: usize = 64 << 20;

/// The unit of the summary between the two, the 4 MiB piece of address space:
/// 64 of the journal's pages. A 64 MiB region that has had a write says
/// nothing about the 182 MB envelope that lies in it, and asking its 2,912
/// blocks one by one cost more than the walk the answer saves; the pieces of
/// it say which 64 blocks are worth looking at, and usually none are.
const PIECE: usize = 4 << 20;

/// A piece's pages: 64 of the journal's 64 KiB blocks. The unit a snapshot
/// keeps its least take in ([`Taken::pieces`]) and a descent weighs a piece
/// by.
const PIECE_PAGES: usize = PIECE / PAGE;

/// The regions, pieces and 64 KiB blocks whose last write the journal
/// summarises: 8 MB of each (64 TiB, 4 TiB and 64 GiB of address space),
/// grown in steps as writes come (R6: 8 bytes each, far under the windows
/// alive). A write beyond them is not summarised, and a span that reaches
/// there is never answered from the summary.
const REGIONS_MAX: usize = 1 << 20;
const PIECES_MAX: usize = 1 << 20;
const BLOCKS_MAX: usize = 1 << 20;
/// How many entries are made at a time: a note at one far address makes
/// this much and no more.
const SUMMARY_STEP: usize = 1 << 12;

/// The parts of a page.
const PARTS: usize = PAGE / KERNEL_PAGE;
/// All of them.
const WHOLE: u16 = u16::MAX;

/// Whether the parts of a page that the kernel names are kept, and a refresh
/// copies those (`VICTORY_PAGE_PARTS=0`: the 64 KiB page, as before).
///
/// The kernel says which 4 KiB pages were written, and a copy took the 64 KiB
/// around each: 29 MB a frame written so were most of 114 MB copied, and as
/// much sent up and hashed again on the card (session play-1125-0203, run
/// cpu-2). What is checked is as before, a page.
fn parts_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PAGE_PARTS").is_none_or(|v| v != "0"))
}

impl Journal {
    /// Page `page` was found written by asking `now`: the parts in `parts`
    /// (a bit each). The asking that found it written before (0: none).
    fn note(&mut self, page: usize, parts: u16, now: u64) -> u64 {
        if summarised() {
            self.summarise(page, now);
        }
        let before = self.written.insert(page, now).unwrap_or(0);
        if parts == WHOLE || !parts_on() {
            self.parts.remove(&page);
            return before;
        }
        let all = self.parts.entry(page).or_insert([before; PARTS]);
        for (k, at) in all.iter_mut().enumerate() {
            if parts >> k & 1 != 0 {
                *at = now;
            }
        }
        before
    }

    /// Raises the summary of the block and of the region `page` lies in to
    /// `now`, under the lock the note is made under (R2). Never lowered (a
    /// note is made under the journal's write lock, and asks are numbered one
    /// after the other), and made by [`Journal::note`] only while a summary is
    /// read ([`summarised`]).
    fn summarise(&mut self, page: usize, now: u64) {
        raise(&mut self.region_last, page / (REGION / PAGE), REGIONS_MAX, now);
        raise(&mut self.piece_last, page / (PIECE / PAGE), PIECES_MAX, now);
        raise(&mut self.block_last, page, BLOCKS_MAX, now);
    }

    /// Whether nothing of `[start, end)` was noted written after the asking
    /// `since`: every 64 MiB region of it, every 4 MiB piece of it, and every
    /// 64 KiB block of it was last written at or before `since` (see
    /// [`untouched_since`]).
    ///
    /// Asked from the coarsest down, and a level only read where the one
    /// above it had a write: three loads for a span whose regions are quiet
    /// (most of them), and for the 182 MB envelope in a region the heap
    /// writes elsewhere in, 46 piece loads and the 64 blocks of the pieces
    /// that had — where its 2,912 blocks were read one by one before.
    fn untouched(&self, start: usize, end: usize, since: u64) -> bool {
        let (first, last) = (start / PAGE, end.div_ceil(PAGE));
        let (from, to) = (first / (REGION / PAGE), last.div_ceil(REGION / PAGE));
        let Some(regions) = self.region_last.get(from..to) else {
            return false;
        };
        if regions.iter().all(|&at| at <= since) {
            return true;
        }
        let (of, ot) = (first / (PIECE / PAGE), last.div_ceil(PIECE / PAGE));
        let Some(pieces) = self.piece_last.get(of..ot) else {
            return false;
        };
        if pieces.iter().all(|&at| at <= since) {
            return true;
        }
        // The blocks of the pieces that had a write, only: the others' are
        // as clean as the piece.
        pieces.iter().enumerate().all(|(k, &at)| {
            if at <= since {
                return true;
            }
            let piece = (of + k) * (PIECE / PAGE);
            let (lo, hi) = (piece.max(first), (piece + PIECE / PAGE).min(last));
            self.block_last.get(lo..hi).is_some_and(|blocks| blocks.iter().all(|&at| at <= since))
        })
    }

    /// The first page of `[start, end)` the journal has written after asking
    /// `since`, and that asking (for the verifier's line, on a
    /// disagreement).
    fn first_write_after(&self, start: usize, end: usize, since: u64) -> Option<(usize, u64)> {
        self.written
            .range(start / PAGE..end.div_ceil(PAGE))
            .find(|&(_, &at)| at > since)
            .map(|(&page, &at)| (page, at))
    }

    /// The parts of `page` written by an asking after `taken`.
    fn parts_since(&self, page: usize, taken: u64) -> u16 {
        match self.parts.get(&page) {
            Some(all) => all.iter().enumerate().filter(|(_, at)| **at > taken).fold(0, |m, (k, _)| m | 1 << k),
            None => WHOLE,
        }
    }

    /// The pages of `[first, last)` written since the copy took them (`taken`):
    /// T006's collector. Every page the journal has written there, as before,
    /// where the answer cannot be trusted — the switch off, the summaries not
    /// kept, a span past their arrays, or a block the summaries say was written
    /// and `written` has no note of — and never an empty list for a span the
    /// journal has notes in (`docs/knowledge-base/t021-dirty-index-decision.md`
    /// 3.3, 7.2).
    ///
    /// Descended the way [`Journal::untouched`] asks it: a 64 MiB region whose
    /// last write is not after the piece's oldest take skips its pieces, a 4 MiB
    /// piece whose is not skips its blocks, and only a block whose last write is
    /// after the copy's take of it is looked up in `written` — the old notes of
    /// a clean piece are never materialized (3.1). The piece's oldest take comes
    /// from the snapshot: a piece is never weighed against one page's take.
    ///
    /// A page is kept when its last write is after the copy's take of it,
    /// `max(its note, the range's)` ([`Taken::cutoff`]), and the stamp kept is
    /// `written`'s, which is the summaries' too: [`Journal::note`] raises both
    /// at one asking. A note the summaries did not see cannot be skipped this
    /// way, and no run makes one: `summarised` is one `OnceLock`, read by the
    /// one note path, so it never turns on after a note — a collector that runs
    /// has had it on for every note of the process. (The `#[cfg(test)]` seam can
    /// make that state; `armed_asks` refuses a span that holds a note of it.)
    fn written_since(&self, first: usize, last: usize, taken: Option<&Taken>) -> Vec<(usize, u64)> {
        let raw = |j: &Journal| -> Vec<(usize, u64)> {
            let mut out = Vec::new();
            for (&page, &write) in j.written.range(first..last) {
                // (Tests only: every entry the fallback hands back —
                // [`CountingEntries`].)
                #[cfg(test)]
                examined();
                out.push((page, write));
            }
            out
        };
        let Some(taken) = taken.filter(|_| generation_walk() && summarised()) else {
            return raw(self);
        };
        // The summaries must reach the span, and no note at or past `BLOCKS_MAX`
        // is summarized at all (3.3).
        if last > BLOCKS_MAX || self.block_last.len() < last {
            return raw(self);
        }
        let mut out = Vec::new();
        for piece in first / PIECE_PAGES..last.div_ceil(PIECE_PAGES) {
            let (lo, hi) = ((piece * PIECE_PAGES).max(first), ((piece + 1) * PIECE_PAGES).min(last));
            // The piece's least take, from the snapshot's minima: no page of the
            // piece was taken after it, so a write at or before it is one no
            // block of the piece can lack, and the piece is clean. (A piece the
            // snapshot does not hold whole is 0 here: descended, not skipped.)
            let since = taken.piece_cutoff(piece);
            // (A region or a piece the arrays do not reach is not skipped: the
            // blocks below say.)
            let region_at = self.region_last.get(piece / (REGION / PIECE)).copied().unwrap_or(u64::MAX);
            let piece_at = self.piece_last.get(piece).copied().unwrap_or(u64::MAX);
            if region_at <= since || piece_at <= since {
                continue;
            }
            for page in lo..hi {
                let Some(&at) = self.block_last.get(page) else {
                    return raw(self);
                };
                if at <= taken.cutoff(page) {
                    continue;
                }
                let Some(&write) = self.written.get(&page) else {
                    // (The summaries say written and the journal has no note of
                    // it: not a state a run makes, and not one to answer from.)
                    return raw(self);
                };
                // (Tests only: the one entry this collector materializes at a
                // block — [`CountingEntries`].)
                #[cfg(test)]
                examined();
                // (Tests only: a candidate page a test says this collector
                // missed, the fault the verifier is there to catch —
                // [`armed_verify`].)
                #[cfg(test)]
                if DROPPED_IN_TEST.with(|dropped| dropped.get()) == Some(page) {
                    continue;
                }
                out.push((page, write));
            }
        }
        // (T022: the sampled verification of what was left out. Every page the
        // journal has written after the copy took it must be in the answer; one
        // that is not is a page the walk will not copy, and the journal's whole
        // list is answered in its place. Checked under this same journal guard:
        // no second acquisition.)
        if verifying() && epoch_sample(first * PAGE, last * PAGE) && !collected_verified(self, first, last, taken, &out) {
            return raw(self);
        }
        out
    }
}

// Test only: how many of the journal's `written` entries a collector examines
// on a thread ([`counting_entries`]).
#[cfg(test)]
thread_local! {
    static EXAMINED_IN_TEST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Test only: the journal's `written` entries a collector examines on this
/// thread, counted from here until the guard is dropped, so that a test can say
/// what a span's clean pieces cost it: a collector that filters the span walks
/// every entry of it, one that descends the summaries materializes the notes of
/// the pieces that had a write only
/// (`docs/knowledge-base/t021-dirty-index-decision.md` 3.1, 7.6).
#[cfg(test)]
pub(crate) struct CountingEntries(());

#[cfg(test)]
impl CountingEntries {
    /// The entries examined since this was armed.
    pub(crate) fn examined(&self) -> u64 {
        EXAMINED_IN_TEST.with(|n| n.get())
    }
}

#[cfg(test)]
impl Drop for CountingEntries {
    fn drop(&mut self) {
        EXAMINED_IN_TEST.with(|n| n.set(0));
    }
}

/// Test only: [`CountingEntries`] armed, its count reset.
#[cfg(test)]
pub(crate) fn counting_entries() -> CountingEntries {
    EXAMINED_IN_TEST.with(|n| n.set(0));
    CountingEntries(())
}

/// (Tests only) One `written` entry of a span a collector looks at: a filter
/// counts each it walks, a descent each it materializes ([`CountingEntries`]).
#[cfg(test)]
fn examined() {
    EXAMINED_IN_TEST.with(|n| n.set(n.get() + 1));
}

/// Where a fixture's span is first looked for ([`unused_span`]): 1 GiB up, past
/// the title addresses the fixed fixtures of these tests use.
#[cfg(test)]
const FREE_FROM: usize = 1 << 30;

/// Test only: the first page of a span of `pages` pages that no note of the
/// journal touches — no `written` note, and so no part of one — 4 MiB aligned
/// (a piece's start, so a descent sees whole pieces), and low enough in the
/// address space that the summaries cover it.
///
/// Searched from [`FREE_FROM`] under the journal's lock, so a note another
/// fixture made before this, in whatever order the harness ran them, is seen
/// and the span moved past: the span a test is handed has no history. A
/// fixture that needs two takes `2 * pages` and puts its oracle in the second
/// half, which is as untouched as the first.
#[cfg(test)]
pub(crate) fn unused_span(pages: usize) -> usize {
    let step = PIECE / PAGE;
    let j = journal();
    let mut first = (FREE_FROM / PAGE).div_ceil(step) * step;
    loop {
        let last = first + pages;
        assert!(last <= BLOCKS_MAX, "no span of {pages} pages is left untouched below BLOCKS_MAX");
        if j.written.range(first..last).next().is_none() {
            return first;
        }
        first += step;
    }
}

/// Test only: whether the journal has no note in the pages `[first, last)` —
/// the state [`unused_span`] hands a fixture, asserted again where a test uses
/// it, before the refresh whose counts say what came before it.
#[cfg(test)]
pub(crate) fn no_notes(first: usize, last: usize) -> bool {
    journal().written.range(first..last).next().is_none()
}

/// Test only: the page the summaries stop at ([`BLOCKS_MAX`]) — a span that
/// reaches past it is answered with the journal's whole list
/// (`docs/knowledge-base/t021-dirty-index-decision.md` 7.5).
#[cfg(test)]
pub(crate) fn blocks_limit() -> usize {
    BLOCKS_MAX
}

/// Test only: the pages [`Journal::written_since`] hands a walk over
/// `[first, last)` for a copy whose notes are `taken`, on a journal of the notes
/// `written` (`(page, the asking that last found it written)`, in page order) —
/// the collector asked over a journal the test built, in the state a run asks it
/// in, without the process's journal and a kernel asking per refresh.
///
/// The notes are made by [`Journal::note`] with the summaries armed
/// ([`armed_asks_in`]), so the summaries are the ones a run's notes raise: a
/// journal whose summaries were not raised answers with the whole list rather
/// than the collector's, which [`Replay::new`] refuses — a test that forgot to
/// arm them would otherwise compare the journal's list with itself.
#[cfg(test)]
pub(crate) fn collected(written: &[(usize, u64)], first: usize, last: usize, taken: Option<&Taken>) -> Vec<(usize, u64)> {
    Replay::new(written).collect(first, last, taken)
}

/// Test only: a journal of the notes a replay asks the collector over, built
/// once and asked many times — so that a timed refresh pays for the collection
/// and not for the journal, which a run builds as its writes come
/// (`docs/knowledge-base/t021-dirty-index-decision.md` 7.6: what a collected
/// refresh costs a frame, against the list it replaces).
#[cfg(test)]
pub(crate) struct Replay(Journal);

#[cfg(test)]
impl Replay {
    /// The journal of `written` (`(page, the asking that last found it
    /// written)`, in page order), its summaries raised by [`Journal::note`] as a
    /// run's notes raise them.
    pub(crate) fn new(written: &[(usize, u64)]) -> Replay {
        assert!(summarised(), "a collected journal is summarized: arm the summaries before its notes");
        let mut j = Journal {
            written: BTreeMap::new(),
            parts: std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::new()),
            ahead: Vec::new(),
            ahead_asked: 0,
            kept: false,
            region_last: Vec::new(),
            piece_last: Vec::new(),
            block_last: Vec::new(),
        };
        for &(page, now) in written {
            j.note(page, WHOLE, now);
        }
        Replay(j)
    }

    /// Today's list for `[first, last)`: every note of the span materialized
    /// from `written`, as the walk is handed it — `written_since`'s own `raw`,
    /// without the test-only count of its entries ([`CountingEntries`]).
    pub(crate) fn raw(&self, first: usize, last: usize) -> Vec<(usize, u64)> {
        self.0.written.range(first..last).map(|(&page, &write)| (page, write)).collect()
    }

    /// [`Journal::written_since`] over this journal: the collector's list for a
    /// copy whose notes are `taken`, and the whole list when they are not (a run
    /// with the collector off).
    pub(crate) fn collect(&self, first: usize, last: usize, taken: Option<&Taken>) -> Vec<(usize, u64)> {
        self.0.written_since(first, last, taken)
    }

    /// Test only: the journal's block summaries cut to `len` entries — a journal
    /// whose summaries do not reach the span it is asked about, which must be
    /// answered with the whole list and never a shorter one (t021 7.5).
    pub(crate) fn shorten_block_last(&mut self, len: usize) {
        self.0.block_last.truncate(len);
    }
}

/// Grows a summary to hold `at` and raises it to `now`: in steps of
/// [`SUMMARY_STEP`], to `max` at most ([`REGIONS_MAX`], [`BLOCKS_MAX`]). An
/// entry beyond `max` is not made, and a span that reaches it is never
/// answered from the summary ([`Journal::untouched`]).
fn raise(summary: &mut Vec<u64>, at: usize, max: usize, now: u64) {
    if at >= max {
        return;
    }
    if at >= summary.len() {
        summary.resize((at + SUMMARY_STEP).min(max), 0);
    }
    summary[at] = summary[at].max(now);
}

/// Of the pages of a copy that were written after it took them (page number,
/// the asking it took the page at): the parts to take again, a bit for each
/// 4 KiB, in the same order.
pub(crate) fn parts_written(pages: &[(usize, u64)]) -> Vec<u16> {
    let j = journal();
    pages.iter().map(|&(page, taken)| j.parts_since(page, taken)).collect()
}

/// Numbers the askings; 0 is "never". Counted up with the journal held
/// (shared will do: what notes an answer holds it alone).
static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_asking() -> u64 {
    ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

/// The asking counter as it stands: one relaxed load, no lock, no ordering of
/// its own, and nothing decided from it.
///
/// [`Shadow::epoch_clean_at`](crate::shadow::Shadow) takes it **once, immediately
/// after the clean answer**, and carries that value to [`epoch_compare`]: a load
/// taken when the report is written would be after the verifier's own window
/// work, and one taken before the answer would sometimes predate the range's
/// take. What it adds to the line is the difference between it and `since` — the
/// askings this reader let through, `window`.
pub(crate) fn asking_now() -> u64 {
    ASKED.load(std::sync::atomic::Ordering::Relaxed)
}

/// A title-memory range whose changed pages another subsystem needs to read.
pub(crate) struct Tracked {
    start: usize,
    end: usize,
    seen: Mutex<BTreeMap<usize, u64>>,
}

/// Tracks a runtime GPU-memory range, including physical-page views when
/// `views` is true. Other process memory is not tracked.
pub(crate) fn track(start: usize, len: usize, views: bool) -> Option<Tracked> {
    let end = start.checked_add(len)?;
    if len == 0 || writes(start, end, views).is_none() {
        return None;
    }
    Some(Tracked {
        start,
        end,
        seen: Mutex::default(),
    })
}

struct Journal {
    /// Page number → the asking that last found it written.
    written: BTreeMap<usize, u64>,
    /// The same for each of a page's sixteen parts ([`KERNEL_PAGE`]), where
    /// the parts are known ([`parts_on`]); a page that is not here was
    /// written whole, as far as anyone knows.
    parts: std::collections::HashMap<usize, [u64; PARTS], std::hash::BuildHasherDefault<PageHash>>,
    /// Page ranges asked ahead for a submission's refreshes ([`ask_ahead`])
    /// and the asking that did: `writes` answers for a range inside one
    /// from the journal, without another kernel call.
    ahead: Vec<(usize, usize)>,
    ahead_asked: u64,
    /// The ahead asking stands for a whole submission ([`ask_once`]): no
    /// other ahead asking is made, and `ahead` stays, until
    /// [`ask_once_end`].
    kept: bool,
    /// The 64 MiB regions of address space, each with the asking that last
    /// noted a write in it ([`Journal::summarise`]): a refresh asks the few
    /// of them its span lies in instead of walking its pages
    /// ([`untouched_since`]). Grown as writes come, to [`REGIONS_MAX`].
    region_last: Vec<u64>,
    /// The same for each 4 MiB piece: what says a span is untouched when
    /// another part of its region was written.
    piece_last: Vec<u64>,
    /// The same for each 64 KiB block: what says a span is untouched when
    /// another block of its piece was.
    block_last: Vec<u64>,
}

/// Read by many threads at once (a submission's refreshes run on several),
/// written only to note an answer: the kernel is asked, and view memory
/// guarded, with the range held in [`ASKING`] and not under this lock. Under
/// one lock for all of it those threads ran one at a time: 22 of 96 looks at
/// the submitting thread, and one in six of those at the six threads beside
/// it, found it waiting for that lock (run pooloff1).
static JOURNAL: RwLock<Journal> = RwLock::new(Journal {
    written: BTreeMap::new(),
    parts: std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::new()),
    ahead: Vec::new(),
    ahead_asked: 0,
    kept: false,
    region_last: Vec::new(),
    piece_last: Vec::new(),
    block_last: Vec::new(),
});

fn journal() -> std::sync::RwLockReadGuard<'static, Journal> {
    if let Ok(j) = JOURNAL.try_read() {
        return j;
    }
    waited(1, || JOURNAL.read().unwrap_or_else(|e| e.into_inner()))
}

fn journal_mut() -> std::sync::RwLockWriteGuard<'static, Journal> {
    if let Ok(j) = JOURNAL.try_write() {
        return j;
    }
    waited(2, || JOURNAL.write().unwrap_or_else(|e| e.into_inner()))
}

/// A read of the journal held by a caller across a whole flush of spans
/// ([`crate::host`], `Shadow::nothing_new_with`): a frame asks about view
/// memory some 1,500 times on up to seven threads, and each take of this lock
/// is one the recording threads wait for. Nothing of the journal changes
/// under a reader (only [`journal_mut`] writes it), so one read answers for
/// every span it is held across — the answers are those [`nothing_new`] would
/// give one at a time, up to a write of the title's noted after it.
pub(crate) struct Read<'a>(std::sync::RwLockReadGuard<'a, Journal>);

/// The journal held for reading, for a whole flush of spans ([`Read`]).
pub(crate) fn read() -> Read<'static> {
    Read(journal())
}

impl Read<'_> {
    /// [`nothing_new`] for `[start, end)` with this read of the journal.
    pub(crate) fn nothing_new(&self, start: usize, end: usize, base: usize, copied: &[u64], ranged: u64) -> bool {
        nothing_new_in(&self.0, start, end, base, copied, ranged)
    }

    /// [`untouched_since`] with this read of the journal.
    pub(crate) fn untouched(&self, start: usize, end: usize, since: u64) -> bool {
        untouched_in(&self.0, start, end, since)
    }
}

/// Since the last line: waits and nanoseconds of waiting, of all threads, for
/// the ranges held ([`ASKING`]), the journal to read it, the journal to note
/// in it, and the guards (faults of the title's among them).
#[cfg(feature = "diagnostics")]
static WAITS: [[std::sync::atomic::AtomicU64; 2]; 4] = [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; 4];

#[cfg(feature = "diagnostics")]
fn waited<T>(what: usize, f: impl FnOnce() -> T) -> T {
    use std::sync::atomic::Ordering::Relaxed;
    let began = std::time::Instant::now();
    let got = f();
    WAITS[what][0].fetch_add(1, Relaxed);
    WAITS[what][1].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    got
}

#[cfg(not(feature = "diagnostics"))]
fn waited<T>(_: usize, f: impl FnOnce() -> T) -> T {
    f()
}

/// [`WAITS`], taken, for the log: per frame.
#[cfg(feature = "diagnostics")]
pub(crate) fn lock_waits(frames: f64) -> String {
    let of = |what: usize| {
        let [n, ns] = [0, 1].map(|i| WAITS[what][i].swap(0, std::sync::atomic::Ordering::Relaxed));
        format!("{:.0} {:.2} ms", n as f64 / frames, ns as f64 / 1e6 / frames)
    };
    // (The shards in use, one at a time: the guards' blocked time as it is
    // spread, which is what the sharding is for.)
    let shards: Vec<String> = (0..shard_count())
        .map(|shard| {
            let [n, ns] = [0, 1].map(|i| SHARD_WAITS[shard][i].swap(0, std::sync::atomic::Ordering::Relaxed));
            format!("{shard}: {:.2} ms/{}", ns as f64 / 1e6 / frames, n as f64 / frames)
        })
        .collect();
    let [off, off_blocks] = std::array::from_fn(|i| OFF_LOCK[i].swap(0, std::sync::atomic::Ordering::Relaxed));
    let covered = COVERED_FAULTS.swap(0, std::sync::atomic::Ordering::Relaxed);
    format!(
        "ranges held {}, journal read {}, journal noted in {}, guards {}; guards by shard (blocked ms and waits per frame) [{}]: {}; \
         {:.0} protections with no shard's lock held ({:.0} blocks, VICTORY_PROTECT_OFFLOCK); \
         {:.0} covered faults given back (VICTORY_GUARD_BATCH)",
        of(0),
        of(1),
        of(2),
        of(3),
        if sharded() { "8 shards" } else { "1" },
        shards.join(", "),
        off as f64 / frames,
        off_blocks as f64 / frames,
        covered as f64 / frames
    )
}

/// Since the last line, the protections asked of Windows with no shard's lock
/// held (`VICTORY_PROTECT_OFFLOCK`, [`apply_runs`]) and the blocks they were
/// for: the calls the shards' blocked time above is spent no more on.
#[cfg(feature = "diagnostics")]
static OFF_LOCK: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Since the last frame line, the write faults a batch's span left to answer
/// and no copy of ours took: given back for their block alone and charged to
/// nothing ([`covered_fault`], `VICTORY_GUARD_BATCH`). The other half of what
/// the batch costs — the calls it saves are the protections line, and these
/// are the faults its over-coverage drew. A frame whose covered faults are
/// more than an eighteenth of the calls it saved lost on the trade (a
/// fault-open is 18x a protect under Wine).
#[cfg(feature = "diagnostics")]
static COVERED_FAULTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The page ranges some thread is asking about: asking forgets what it
/// answers, so until the answer is in the journal no other thread may ask
/// about any of the same pages (it would be told they were not written).
/// Taken before the journal's lock, never under it.
static ASKING: (Mutex<Vec<(usize, usize)>>, Condvar) = (Mutex::new(Vec::new()), Condvar::new());

/// Pages `[first, last)` held in [`ASKING`] until dropped.
struct Asking(usize, usize);

impl Asking {
    fn hold(first: usize, last: usize) -> Asking {
        let mut held = ASKING.0.lock().unwrap_or_else(|e| e.into_inner());
        if held.iter().any(|&(a, b)| a < last && first < b) {
            held = waited(0, || {
                let mut held = held;
                while held.iter().any(|&(a, b)| a < last && first < b) {
                    held = ASKING.1.wait(held).unwrap_or_else(|e| e.into_inner());
                }
                held
            });
        }
        held.push((first, last));
        Asking(first, last)
    }

    /// Everything: an asking for a whole submission — what [`Askings`] holds
    /// while `VICTORY_PAGE_ASKINGS=0`, as before.
    fn hold_all() -> Asking {
        Asking::hold(0, usize::MAX)
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        let mut held = ASKING.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = held.iter().position(|&r| r == (self.0, self.1)) {
            held.swap_remove(i);
        }
        drop(held);
        ASKING.1.notify_all();
    }
}

/// Whether a submission's askings ([`ask_ahead`], [`ask_rest`]) hold only
/// the pages they ask about ([`Askings`]) instead of all memory. On by
/// default; `VICTORY_PAGE_ASKINGS=0` holds all memory, as before.
///
/// Holding all memory, every asking waited for every other asking to end and
/// made every other wait for it: [`ask_once`] held everything across both its
/// parts, a second hold waiting 0.5 ms for the other threads' askings (run
/// fills-ab3), and through that hold the descriptor heaps' thread — which
/// holds a heap's pages through its asking and through guarding them again —
/// waited its round out, as the texture refreshes on the helpers did.
///
/// The pages an asking asks about are held either way, so neither asks about
/// the submission's pages any more often than before: only about others, at
/// the same time. What is held for an asking of a submission's own list is
/// its ranges and the few pages between them ([`merged`] of the runs
/// [`ask_ahead`] makes) — 174 MB of heap, not the world's memory.
fn hold_pages() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PAGE_ASKINGS").is_none_or(|v| v != "0"))
}

/// Page ranges held in [`ASKING`] together until dropped: all of them or
/// none, so that two threads that each hold several never wait for each
/// other in a circle.
struct Askings(Vec<(usize, usize)>);

impl Askings {
    /// `ranges`: page ranges in order, none touching another ([`merged`]).
    fn hold(ranges: Vec<(usize, usize)>) -> Askings {
        let mut held = ASKING.0.lock().unwrap_or_else(|e| e.into_inner());
        if held.iter().any(|&(a, b)| overlaps(&ranges, a, b)) {
            held = waited(0, || {
                let mut held = held;
                while held.iter().any(|&(a, b)| overlaps(&ranges, a, b)) {
                    held = ASKING.1.wait(held).unwrap_or_else(|e| e.into_inner());
                }
                held
            });
        }
        held.extend_from_slice(&ranges);
        Askings(ranges)
    }

    /// Those of `ranges` (in order, none touching another) if
    /// [`hold_pages`], else all memory.
    fn hold_or_all(ranges: Vec<(usize, usize)>) -> Result<Askings, Asking> {
        if hold_pages() { Ok(Askings::hold(ranges)) } else { Err(Asking::hold_all()) }
    }
}

impl Drop for Askings {
    fn drop(&mut self) {
        let mut held = ASKING.0.lock().unwrap_or_else(|e| e.into_inner());
        for range in &self.0 {
            if let Some(i) = held.iter().position(|r| r == range) {
                held.swap_remove(i);
            }
        }
        drop(held);
        ASKING.1.notify_all();
    }
}

/// Whether `[a, b)` overlaps one of `ranges` (in order, none touching
/// another).
fn overlaps(ranges: &[(usize, usize)], a: usize, b: usize) -> bool {
    // The first that ends after `a`: it overlaps if it begins before `b`.
    let i = ranges.partition_point(|&(_, end)| end <= a);
    ranges.get(i).is_some_and(|&(start, _)| start < b)
}

/// `ranges` in order, those that overlap or touch made one, empty ones
/// left out.
fn merged(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.retain(|r| r.0 < r.1);
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

thread_local! {
    /// Room for the kernel's answer.
    static FOUND: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

// Test only: the pages the kernel is to be said to have found written in a
// span (page numbers), for [`kernel_written`] and so for [`writes`], and the
// journal's summaries kept — the state a run is in (`VICTORY_REFRESH_EPOCH=1`;
// `docs/knowledge-base/t021-dirty-index-decision.md` 6.1).
//
// Nothing of a collector is here and nothing a run does: it is the answer the
// kernel gives an asking, so the notes [`writes`] makes of it, the summaries
// those raise and the list it hands the walk are the ones a run's are. (A
// collector of the summaries must answer "unknown" and fall back while they
// are not kept — 3.3 — which is what every test process would answer without
// this.)
#[cfg(test)]
thread_local! {
    /// (First page, past the last, the pages found written): [`armed_asks`].
    static ASKS_IN_TEST: std::cell::RefCell<Vec<(usize, usize, Vec<(usize, u16)>)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// What [`summarised`] answers on this thread, when a test armed it.
    static SUMMARISED_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// What [`generation_walk`] answers on this thread, when a test armed it.
    static GENERATION_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test only: [`ASKS_IN_TEST`], [`SUMMARISED_IN_TEST`] and
/// [`GENERATION_IN_TEST`] armed, cleaned up when the guard is dropped — a test
/// that fails before its own clean-up leaves nothing armed for the next test
/// the harness runs on the thread.
#[cfg(test)]
pub(crate) struct ArmedAsks(());

#[cfg(test)]
impl Drop for ArmedAsks {
    fn drop(&mut self) {
        ASKS_IN_TEST.with(|asks| asks.borrow_mut().clear());
        SUMMARISED_IN_TEST.with(|on| on.set(None));
        GENERATION_IN_TEST.with(|on| on.set(None));
    }
}

/// Test only: the pages the kernel is to be said to have found written in each
/// span of `answers` (first page, past the last, the pages with their parts),
/// for this thread, and the summaries kept: a fixture's writes seen through
/// [`writes`], with no write-watch memory and no asking of Windows. The
/// collector's switch is the one a run has (on).
#[cfg(test)]
pub(crate) fn armed_asks(answers: Vec<(usize, usize, Vec<(usize, u16)>)>) -> ArmedAsks {
    armed_asks_in(answers, true, true)
}

/// Test only: [`armed_asks`], in the mode a run can also be started in — the
/// summaries not kept (`VICTORY_REFRESH_EPOCH=0`), or the collector's switch
/// off (`VICTORY_GENERATION_WALK=0`) — chosen for this thread rather than read
/// from the environment or a `OnceLock`, so a serial test can ask for each in
/// turn. Both answers are cleaned up with the guard.
///
/// The spans must hold only notes the summaries saw, which is what the check
/// below refuses a span without: with the summaries kept (a run's state, and
/// the only one the collector answers in — `summarised` is one `OnceLock`, read
/// by the one note path), a collected span never holds such a note. With them
/// off the check is not made: a note noted without them is that mode's state,
/// and the collector falls back rather than collecting across it.
#[cfg(test)]
pub(crate) fn armed_asks_in(answers: Vec<(usize, usize, Vec<(usize, u16)>)>, summaries: bool, generation: bool) -> ArmedAsks {
    if summaries {
        let j = journal();
        for &(first, last, _) in &answers {
            for (&page, &write) in j.written.range(first..last) {
                let raised = j.block_last.get(page).copied().unwrap_or(0);
                assert!(
                    raised >= write,
                    "the note at page {page} of the span was made with the summaries off, or after \
                     they stopped: its block's summary says {raised} and the note {write} — a \
                     fixture that collects arms them before its notes"
                );
            }
        }
    }
    ASKS_IN_TEST.with(|asks| *asks.borrow_mut() = answers);
    SUMMARISED_IN_TEST.with(|on| on.set(Some(summaries)));
    GENERATION_IN_TEST.with(|on| on.set(Some(generation)));
    ArmedAsks(())
}

/// [`armed_asks`]: the pages armed for the span asked about, if that span is
/// one of them; `None` where nothing is armed, which is asked of the kernel. An
/// asking of another span hears "nothing written" while a fixture is armed: it
/// is the fixture's memory the kernel is not asked about, and a span that
/// answered wrongly fails its counts rather than reading title memory no
/// fixture of ours owns.
#[cfg(test)]
fn kernel_written_in_test(first: usize, last: usize) -> Option<Vec<(usize, u16)>> {
    ASKS_IN_TEST.with(|asks| {
        let asks = asks.borrow();
        if asks.is_empty() {
            return None;
        }
        Some(
            asks.iter()
                .find(|answer| answer.0 == first && answer.1 == last)
                .map(|answer| answer.2.clone())
                .unwrap_or_default(),
        )
    })
}

/// The pages of `[first, last)` the kernel says were written since it was
/// last asked, in order, each once, with their written parts; `None` if the range is not write-watched
/// memory of one reservation. The caller holds the range ([`Asking`]).
fn kernel_written(first: usize, last: usize) -> Option<Vec<(usize, u16)>> {
    // (Tests only: a fixture's pages, with no write-watch memory and no asking
    // of the host — [`armed_asks`].)
    #[cfg(test)]
    if let Some(pages) = kernel_written_in_test(first, last) {
        return Some(pages);
    }
    // Under Wine, asked of Linux directly where that is on (`crate::pagemap`):
    // [`kernel_written_linux`] or the host's `GetWriteWatch` as before.
    if let Some(pages) = kernel_written_linux(first, last) {
        return Some(pages);
    }
    kernel_written_as(first, last, 0)
}

/// [`kernel_written`] asked of Linux's `PAGEMAP_SCAN` (on under Wine,
/// `VICTORY_LINUX_SCAN=0` off; [`crate::pagemap`]), the pages found written
/// and protected again in one step without Wine's lock over the host's
/// memory tables.
///
/// Not taken (and the host asked as before):
/// - where the range is not one reservation the runtime made write-watched
///   ([`crate::pagemap::memory_watched`]: what xmem reserved with
///   `MEM_WRITE_WATCH`, and the upload reservoir). The guards' blocks are
///   view memory, which is never `MEM_WRITE_WATCH` there (xmem keeps the two
///   apart), and a heap in place is never registered: so no block we hold
///   read-only is in a range the scan is taken for;
/// - what a heap in place pins (`crate::inplace::pinned`: re-protecting a
///   page the card is pinned to is what the guards forbid, and the scan
///   protects again);
/// - where the askings are asked with their watch kept (`no_reset`,
///   `VICTORY_ASK_NORESET=1`): `PM_SCAN_WP_MATCHING` protects the pages it
///   found again, which is the reset that switch turns off;
/// - where the kernel refuses (`-EFAULT`: a hole left by a sub-allocation, a
///   page not write-protected asynchronously) or native calls are not there:
///   `None`, and the asking is made as before.
fn kernel_written_linux(first: usize, last: usize) -> Option<Vec<(usize, u16)>> {
    if no_reset() || crate::inplace::pinned(first * PAGE, last * PAGE) {
        return None;
    }
    let found = crate::pagemap::written(first * PAGE, last * PAGE)?;
    #[cfg(feature = "diagnostics")]
    {
        tally(0, 1);
        tally(1, ((last - first) * (PAGE >> 10)) as u64);
    }
    let mut pages: Vec<(usize, u16)> = Vec::new();
    for at in found {
        let (page, part) = (at / PAGE, 1u16 << (at % PAGE / KERNEL_PAGE));
        match pages.last_mut() {
            Some((last, parts)) if *last == page => *parts |= part,
            _ => pages.push((page, part)),
        }
    }
    Some(pages)
}

/// Views of the title's physical pages are mapped with the host kernel's
/// write tracking ([`title_memory_views_tracked`]).
static VIEWS_TRACKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Since the last line of [`views_asked_line`]: kernel askings about
/// tracked views, their nanoseconds, the 4 KiB pages they found written, and
/// view ranges left to the guards because a page of theirs is shown at
/// another address too.
static VIEW_ASKS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// The runtime maps the title's views with the kernel's write tracking: a
/// host (a Wine with `views-writewatch.patch`) where `MapViewOfFile3` takes
/// `MEM_WRITE_WATCH` and `GetWriteWatch` with [`SPAN`] answers for a range
/// of several views. From now on a view range no page of which is shown at
/// another address is asked about there ([`tracked_views`]) and neither
/// made read-only nor faulted on: 350 to 550 write faults a frame (some
/// 130 us of a title thread each), 800 to 900 changes of protection and 22
/// to 38 ms of the guards' askings were what the guards cost (sessions
/// spin1, tl1); the kernel notes a first write in a quarter of a
/// microsecond and answers for 4 MiB of views in some five.
/// `VICTORY_VIEW_WATCH_USE=0`: the guards as before, though the views are
/// tracked (and with `VICTORY_AB`, on and off while the title runs).
pub fn title_memory_views_tracked() {
    if !VIEWS_TRACKED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        tracing::info!("the title's views are write-tracked by the host's kernel (VICTORY_VIEW_WATCH=1)");
    }
}

/// Whether every view range is asked about with the kernel's tracking
/// (`VICTORY_VIEW_WATCH_ALL=1`; off): the first way it was used. Nearly
/// every page the refreshes ask about is shown at two addresses, each to be
/// asked about on its own, and nothing is known without asking: 216,000
/// askings a frame and frames of 220 to 300 ms (run vw2). What is on in its
/// place is the kernel for the blocks the title keeps writing ([`views_hot`]).
fn views_whole() -> bool {
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    VIEWS_TRACKED.load(std::sync::atomic::Ordering::Relaxed)
        && *ALL.get_or_init(|| std::env::var_os("VICTORY_VIEW_WATCH_ALL").is_some_and(|v| v == "1"))
}

/// Whether a failed first try on a shard's lock spins briefly before the
/// thread sleeps (`VICTORY_GUARD_SPIN=0`: block at once, as before). A
/// shard's hold is usually microseconds; a futex wake costs more than a
/// 200 us spin.
fn guard_spin() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_GUARD_SPIN").is_none_or(|v| v != "0"))
}

/// Whether a block the title keeps writing is asked about with the
/// kernel's tracking while it is hot ([`hot_frames`]): the views are
/// tracked, and `VICTORY_VIEW_WATCH_USE` is not `0`.
///
/// A hot block was left open and told as written at every asking, 64 KiB
/// read again each time; a block asked about more often than it is worth
/// was made read-only again and banned ([`HOT_WORTH`]). And a fault heated
/// the address it came through only, while most pages have two: the title
/// writes at one, the refreshes ask at the other, which was never hot, and
/// making that one read-only again made the first so too ([`cover`]). So the
/// title faulted on the same pages in every frame, 350 to 550 times. With
/// the kernel's word a hot block stays open at every address, is told as
/// written only when it was, at 4 KiB, and costs an asking of a microsecond;
/// a fault heats every address of its page; and nothing is banned.
fn views_hot() -> bool {
    VIEWS_TRACKED.load(std::sync::atomic::Ordering::Relaxed) && crate::toggled!("VICTORY_VIEW_WATCH_USE")
}

thread_local! {
    /// Pages at other addresses of hot blocks that [`guard`] found written
    /// by the kernel's word: for [`writes`] to note in the journal, which is
    /// how a refresh that asks there hears of it (the asking here took the
    /// kernel's note of the write away).
    static HOT_ELSEWHERE: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether the hot block `block` was written since it was last asked about,
/// by the kernel's word, at any address of its page; `None` if that cannot
/// be asked (it is no view the runtime told of, or the kernel refuses, as
/// for a view that is not tracked): then it is as a hot block was before.
///
/// Each address is asked about on its own and without [`SPAN`]: a block
/// lies in one view, and for a view it does not track the kernel then
/// refuses, where with the flag it would pass it over in silence. (The
/// first try asked only where every address lay in a placeholder
/// reservation the runtime had told of: none of the hot pages' did, and the
/// kernel was not asked once in run vw3.)
fn hot_written(block: usize) -> Option<bool> {
    use std::sync::atomic::Ordering::Relaxed;
    let began = std::time::Instant::now();
    let views = crate::inplace::pages_of(block * BLOCK);
    if views.is_empty() {
        VIEW_ASKS[3].fetch_add(1, Relaxed);
        return None;
    }
    let (mut written, mut pages) = (false, 0u64);
    for &view in &views {
        let Some(found) = kernel_written_as(view / PAGE, view / PAGE + 1, 0) else {
            VIEW_ASKS[3].fetch_add(1, Relaxed);
            return None;
        };
        pages += found.iter().map(|p| u64::from(p.1.count_ones())).sum::<u64>();
        written |= !found.is_empty();
    }
    if written {
        HOT_ELSEWHERE.with(|noted| {
            noted.borrow_mut().extend(views.iter().filter(|&&view| view / BLOCK != block).map(|&view| view / PAGE));
        });
    }
    VIEW_ASKS[0].fetch_add(views.len() as u64, Relaxed);
    VIEW_ASKS[1].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    VIEW_ASKS[2].fetch_add(pages, Relaxed);
    Some(written)
}

/// `GetWriteWatch`'s flag, of our own Wine, for a range of several views
/// and holes: what the kernel tracks in it is answered for, what it does
/// not track is passed over in silence. So only for ranges that are
/// tracked views and holes all through ([`tracked_views`]).
const SPAN: u32 = 0x8000_0000;

/// Whether `[start, end)` is asked about with the kernel's tracking of
/// views, and then the 64 KiB pages of it that the title shows at other
/// addresses too, with those: the range lies in one placeholder reservation
/// of the runtime's (views of the title's pages and holes, nothing else),
/// and so does every other address of its pages. The kernel tracks a write
/// by the address it went through, so a page is asked about at each of its
/// addresses ([`views_written`]); most of the world's pages have two (where
/// the title writes them and where the card reads them), and the first
/// version of this, which left those to the guards, left 1,000 to 3,300
/// ranges a second there and asked the kernel 6 to 36 times (run vw1).
fn tracked_views(start: usize, end: usize) -> Option<Vec<(usize, Vec<usize>)>> {
    if !views_whole() || !crate::toggled!("VICTORY_VIEW_WATCH_USE") {
        return None;
    }
    let (start, end) = (start / BLOCK * BLOCK, end.div_ceil(BLOCK).saturating_mul(BLOCK));
    if !arena_holds(start, end) {
        return None;
    }
    let shared = crate::inplace::shown_elsewhere(start, end);
    if shared.iter().any(|(_, others)| others.iter().any(|&other| !arena_holds(other, other + BLOCK))) {
        VIEW_ASKS[3].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return None;
    }
    Some(shared)
}

/// The kernel's answer for the tracked views `[first, last)` (64 KiB
/// pages), each page asked about at its other addresses too (`shared`, from
/// [`tracked_views`]): the pages written and their parts, and what is to be
/// noted of the other addresses, where the same bytes changed. `None` if
/// the kernel refuses any of it (then the guards answer, as before).
#[allow(clippy::type_complexity)]
fn views_written(first: usize, last: usize, shared: &[(usize, Vec<usize>)]) -> Option<(Vec<(usize, u16)>, Vec<(usize, u16)>)> {
    let began = std::time::Instant::now();
    let found = kernel_written_as(first, last, SPAN)?;
    let mut asked = 1;
    let (mut found, mut elsewhere) = (found, Vec::new());
    if !shared.is_empty() {
        let mut pages: std::collections::BTreeMap<usize, u16> = found.into_iter().collect();
        for (at, others) in shared {
            let page = at / PAGE;
            let mut parts = pages.get(&page).copied().unwrap_or(0);
            for &other in others {
                let other = other / PAGE;
                asked += 1;
                parts |= kernel_written_as(other, other + 1, SPAN)?.first().map_or(0, |written| written.1);
            }
            if parts != 0 {
                pages.insert(page, parts);
                elsewhere.extend(others.iter().map(|&other| (other / PAGE, parts)));
            }
        }
        found = pages.into_iter().collect();
    }
    use std::sync::atomic::Ordering::Relaxed;
    VIEW_ASKS[0].fetch_add(asked, Relaxed);
    VIEW_ASKS[1].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    VIEW_ASKS[2].fetch_add(found.iter().map(|p| u64::from(p.1.count_ones())).sum(), Relaxed);
    views_asked_line();
    Some((found, elsewhere))
}

/// The runtime changes what `[at, at + len)` shows (a view mapped, unmapped
/// or mapped again in another extent): with the kernel's tracking of views
/// the pages count as written from now on, there and wherever else the
/// title shows them. A view mapped anew is tracked from its mapping on, so
/// what was written through the one before it at that address is known to
/// nobody; and a write through a view that goes away was, for the other
/// addresses of its pages, seen by the guards only.
fn views_changed(at: usize, len: usize) {
    if !views_whole() || len == 0 {
        return;
    }
    let others = elsewhere(at, len);
    let range = (at / PAGE, at.saturating_add(len).div_ceil(PAGE));
    // Once more when the change is done ([`Remapping`]'s end): a write that
    // comes between this and the unmapping is in no view's tracking after.
    VIEWS_NOTED.with(|noted| {
        let mut noted = noted.borrow_mut();
        noted.push(range);
        noted.extend(others.iter().flat_map(|(_, others)| others.iter().map(|&other| (other / PAGE, other / PAGE + 1))));
    });
    let mut j = journal_mut();
    let now = next_asking();
    for page in range.0..range.1 {
        j.note(page, WHOLE, now);
    }
    for (_, others) in others {
        for other in others {
            j.note(other / PAGE, WHOLE, now);
        }
    }
}

thread_local! {
    /// The pages [`views_changed`] noted in the change of mapping this
    /// thread has under way.
    static VIEWS_NOTED: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The change of mapping is done: the pages noted in it count as written
/// once more, after whatever was written while it was under way.
fn views_change_done() {
    let noted = VIEWS_NOTED.with(|noted| std::mem::take(&mut *noted.borrow_mut()));
    if noted.is_empty() {
        return;
    }
    let mut j = journal_mut();
    let now = next_asking();
    for (first, last) in noted {
        for page in first..last {
            j.note(page, WHOLE, now);
        }
    }
}

/// Diagnostics, every five seconds while views are tracked: what the
/// kernel was asked about them.
fn views_asked_line() {
    use std::sync::atomic::Ordering::Relaxed;
    static SAID: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let Ok(mut said) = SAID.try_lock() else {
        return;
    };
    let since = said.get_or_insert_with(std::time::Instant::now);
    if since.elapsed() < std::time::Duration::from_secs(5) {
        return;
    }
    let seconds = since.elapsed().as_secs_f64();
    *since = std::time::Instant::now();
    let [asked, ns, pages, shared] = [0, 1, 2, 3].map(|i| VIEW_ASKS[i].swap(0, Relaxed));
    tracing::info!(
        "the kernel's write tracking of views, a second: {:.0} askings, {:.2} ms, {:.0} pages of 4 KiB found written; \
         {:.0} blocks the kernel could not be asked about \
         (VICTORY_VIEW_WATCH_USE=0: the guards alone)",
        asked as f64 / seconds,
        ns as f64 / 1e6 / seconds,
        pages as f64 / seconds,
        shared as f64 / seconds,
    );
}

/// Whether an asking walks the pages without the kernel's reset, and resets
/// only the pages it found written after (`VICTORY_ASK_NORESET=1`; off by
/// default). What is answered is the same: a page found written is reset
/// before the caller copies it, so a write after the walk is in the copy or
/// seen by the next asking; a page not found is not reset.
fn no_reset() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_ASK_NORESET") {
        return on;
    }
    // Read here: askings that reset only what they found.
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_ASK_NORESET").is_some_and(|v| v == "1"))
}

/// Resets the write watch of the 4 KiB pages at `found` (in order), a run of
/// neighbours at a time.
fn reset_found(found: &[usize]) {
    use windows_sys::Win32::System::Memory::ResetWriteWatch;
    let mut i = 0;
    while i < found.len() {
        let mut k = i + 1;
        while k < found.len() && found[k] == found[k - 1] + KERNEL_PAGE {
            k += 1;
        }
        // SAFETY: pages the kernel just reported write-watched.
        unsafe { ResetWriteWatch(found[i] as *const _, (k - i) * KERNEL_PAGE) };
        i = k;
    }
}

/// [`kernel_written`], with `flags` beside the reset ([`SPAN`]).
fn kernel_written_as(first: usize, last: usize, flags: u32) -> Option<Vec<(usize, u16)>> {
    use windows_sys::Win32::System::Memory::GetWriteWatch;
    const WRITE_WATCH_FLAG_RESET: u32 = 1;
    // Not memory a heap in place holds (`crate::inplace::pinned`: the
    // asking resets the watch, which takes the card's pinning away): it
    // counts as not watched, and a copy over it is taken whole.
    if crate::inplace::pinned(first * PAGE, last * PAGE) {
        return None;
    }
    FOUND.with(|found| {
        let mut found = found.borrow_mut();
        let mut count = (last - first) * PAGE / KERNEL_PAGE;
        if found.len() < count {
            found.resize(count, 0);
        }
        let mut granularity = 0;
        #[cfg(feature = "diagnostics")]
        let started = std::time::Instant::now();
        let keep = no_reset();
        // SAFETY: the answer buffer holds `count` entries.
        let failed = unsafe {
            GetWriteWatch(
                if keep { flags } else { WRITE_WATCH_FLAG_RESET | flags },
                (first * PAGE) as *const _,
                (last - first) * PAGE,
                found.as_mut_ptr().cast(),
                &mut count,
                &mut granularity,
            )
        } != 0;
        #[cfg(feature = "diagnostics")]
        {
            tally(10, u64::from(failed));
            tally(11, started.elapsed().as_nanos() as u64);
        }
        if failed {
            // (On the timeline: how many askings the kernel refuses.)
            crate::timeline::span("asking refused").end();
            return None;
        }
        if keep {
            reset_found(&found[..count]);
        }
        #[cfg(feature = "diagnostics")]
        {
            tally(12, count as u64);
            use crate::copystat::{C, add};
            add(C::Watches, 1);
            add(C::WatchUs, started.elapsed().as_micros() as u64);
            slow(started.elapsed().as_micros() as u64);
            tally(0, 1);
            tally(1, ((last - first) * (PAGE >> 10)) as u64);
        }
        let mut pages: Vec<(usize, u16)> = Vec::new();
        for &at in &found[..count] {
            let (page, part) = (at / PAGE, 1u16 << (at % PAGE / KERNEL_PAGE));
            match pages.last_mut() {
                Some((last, parts)) if *last == page => *parts |= part,
                _ => pages.push((page, part)),
            }
        }
        Some(pages)
    })
}

/// Ranges of one submission closer than this are asked about together:
/// walking the pages between them costs less than another kernel call (a
/// call that resets written pages costs 30-70 microseconds whatever the
/// range).
/// `VICTORY_AHEAD_GAP_KIB` sets it (default 8 MiB): under Wine an asking
/// costs by the bytes it walks, not by the call.
fn ahead_gap() -> usize {
    static GAP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *GAP.get_or_init(|| {
        std::env::var("VICTORY_AHEAD_GAP_KIB").ok().and_then(|v| v.trim().parse::<usize>().ok()).map_or(8 << 20, |k| k << 10) / PAGE
    })
}
/// The most one asking covers (its answer needs 8 bytes per 4 KiB page);
/// `VICTORY_AHEAD_MAX_MIB` (default 1 GiB).
fn ahead_max() -> usize {
    static MAX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| {
        std::env::var("VICTORY_AHEAD_MAX_MIB").ok().and_then(|v| v.trim().parse::<usize>().ok()).map_or(1 << 30, |m| m.max(1) << 20) / PAGE
    })
}

/// Asks the kernel about many ranges `(start, end)` at once, before the
/// [`writes`] of each: ranges close together are one asking, and `writes`
/// then answers from the journal until [`ask_ahead_done`]. The world's
/// submissions refresh thousands of host copies (6,664 askings a frame,
/// 456 ms, in run 14). Ranges that are not write-watched, or lie alone, are
/// left to `writes`.
pub(crate) fn ask_ahead(ranges: &[(usize, usize)]) {
    // The submission's one asking stands ([`ask_once`]): what it does not
    // hold is left to `writes`. (Looked at first: the list that makes the
    // heap's buffers ready comes here with thousands of ranges once a frame,
    // each looked up below to be left alone after all.)
    if journal().kept {
        return;
    }
    let mut pieces: Vec<(usize, usize)> = ranges
        .iter()
        // Not view memory known by its bits: the kernel would refuse the
        // asking (and, asked together with others, theirs). Nor, where a
        // refused asking is dear, what the guards hold ([`known_view`]) or
        // what touches a placeholder reservation ([`ask_known`]).
        .filter(|r| r.0 < r.1 && !published(r.0, r.1) && !told_refused(r.0, r.1) && !known_view(r.0 / PAGE))
        .map(|&(start, end)| (start / PAGE, end.div_ceil(PAGE)))
        .collect();
    if pieces.len() < 2 {
        return;
    }
    pieces.sort_unstable();
    // The runs asked about: pieces close together, with the pages between
    // them, which the kernel's asking walks and resets too.
    let mut runs = Vec::new();
    let mut i = 0;
    while i < pieces.len() {
        let first = pieces[i].0;
        let mut last = pieces[i].1;
        let mut k = i + 1;
        while k < pieces.len()
            && pieces[k].0 <= last + ahead_gap()
            && last.max(pieces[k].1) - first <= ahead_max()
        {
            last = last.max(pieces[k].1);
            k += 1;
        }
        runs.push((i, k, first, last));
        i = k;
    }
    // Those pages held ([`hold_pages`]) until the answers are in the
    // journal — all the runs at once, so that two askings never wait for
    // each other in a circle — and no other thread asks about any of them
    // in between. ([`ask_once`] held all memory here instead, as
    // `VICTORY_PAGE_ASKINGS=0` does.)
    let _held = Askings::hold_or_all(merged(runs.iter().map(|&(.., first, last)| (first, last)).collect()));
    let (mut asked, mut written) = (Vec::new(), Vec::new());
    for &(i, k, ..) in &runs {
        ask_run(&pieces[i..k], &mut asked, &mut written);
    }
    note_hot(&written);
    let mut j = journal_mut();
    j.ahead_asked = next_asking();
    j.ahead = asked;
    let now = j.ahead_asked;
    for (page, parts) in written {
        j.note(page, parts, now);
    }
}

/// Since the last frame line: the kernel askings that took a millisecond
/// or more, their microseconds, and the longest asking's. An asking walks
/// page tables, some ten microseconds for most ranges; in run 75 the 2,644
/// askings of a frame took 219 ms in the lines where the pass over the
/// heap's views ran long, 25-50 ms in the others. These numbers say
/// whether a few askings wait for something or all of them are slow.
#[cfg(feature = "diagnostics")]
static SLOW: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

#[cfg(feature = "diagnostics")]
fn slow(us: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    if us >= 1000 {
        SLOW[0].fetch_add(1, Relaxed);
        SLOW[1].fetch_add(us, Relaxed);
    }
    SLOW[2].fetch_max(us, Relaxed);
}

/// [`SLOW`], taken.
#[cfg(feature = "diagnostics")]
pub(crate) fn slow_asks() -> [u64; 3] {
    [0, 1, 2].map(|i| SLOW[i].swap(0, std::sync::atomic::Ordering::Relaxed))
}

/// Whether a thread asks, between a submission's askings, about the memory
/// they found written (`VICTORY_ASK_EARLY=<ms>` between its rounds; off
/// unless given: in run cpu-2 the submissions' own askings were none the
/// cheaper for its 650 a frame, 12 to 18 ms where 9 were).
///
/// An asking's cost is the pages it finds written and resets, some 1.4
/// microseconds each, and the title writes 7,000 a frame: the first
/// submission that refreshes its 174 MB heap stood 8 to 10 ms in one call
/// (session play-1125-0203). Asked a little at a time while the title
/// records, the same pages are in the journal when the submission comes, and
/// its own asking finds those written since.
///
/// Nothing is seen later than before: a page goes into the journal as found
/// written by an asking of its own number, as from any thread that asks, and
/// the submission still asks for itself. A page the title writes again after
/// such a round faults once more.
fn early() -> Option<std::time::Duration> {
    static EVERY: std::sync::OnceLock<Option<std::time::Duration>> = std::sync::OnceLock::new();
    *EVERY.get_or_init(|| {
        let ms = match std::env::var("VICTORY_ASK_EARLY") {
            Ok(v) => v.trim().parse::<f64>().unwrap_or(2.0),
            Err(_) => 0.0,
        };
        std::time::Duration::try_from_secs_f64(ms / 1000.0).ok().filter(|d| !d.is_zero())
    })
}

/// The pieces of memory (by [`EARLY_PIECE`] pages) that submissions' askings
/// found written lately: how many pages each, halved every round of 64.
static HOT: Mutex<BTreeMap<usize, u32>> = Mutex::new(BTreeMap::new());
/// The pieces asked in a round, at most.
const EARLY_MOST: usize = 24;
/// The pages of a piece: 2 MiB.
const EARLY_PIECE: usize = (2 << 20) / PAGE;
/// Told when a submission asked.
static HOT_MOVED: Condvar = Condvar::new();

/// Since the last frame line: pieces asked early, the microseconds of it.
static EARLY: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// [`EARLY`], taken.
#[cfg(feature = "diagnostics")]
pub(crate) fn early_asks() -> [u64; 2] {
    [0, 1].map(|i| EARLY[i].swap(0, std::sync::atomic::Ordering::Relaxed))
}

/// A submission's asking found `written` (pages).
fn note_hot(written: &[(usize, u16)]) {
    let Some(every) = early() else {
        return;
    };
    let mut hot = HOT.lock().unwrap_or_else(|e| e.into_inner());
    for (page, _) in written {
        let n = hot.entry(page / EARLY_PIECE).or_default();
        *n = (*n + 1).min(1 << 10);
    }
    HOT_MOVED.notify_one();
    drop(hot);
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("victory-ask-early".into()).spawn(move || ask_early(every));
    });
}

fn ask_early(every: std::time::Duration) {
    use std::sync::atomic::Ordering::Relaxed;
    // So many rounds without a submission's asking: wait for one.
    const IDLE: u32 = 100;
    let mut round = 0u32;
    let mut idle = 0;
    let mut last = 0u64;
    loop {
        std::thread::sleep(every);
        let pieces: Vec<usize> = {
            let mut hot = HOT.lock().unwrap_or_else(|e| e.into_inner());
            let now = ASKED.load(Relaxed);
            idle = if now == last { idle + 1 } else { 0 };
            while idle > IDLE {
                hot = HOT_MOVED.wait(hot).unwrap_or_else(|e| e.into_inner());
                idle = 0;
            }
            round += 1;
            if round.is_multiple_of(64) {
                hot.retain(|_, n| {
                    *n /= 2;
                    *n > 0
                });
            }
            // The most written: a piece with a few pages is as dear to ask as
            // one with many.
            let mut most: Vec<(u32, usize)> = hot.iter().filter(|h| *h.1 >= 16).map(|(&p, &n)| (n, p)).collect();
            most.sort_unstable_by(|a, b| b.cmp(a));
            most.into_iter().take(EARLY_MOST).map(|(_, p)| p).collect()
        };
        let began = std::time::Instant::now();
        let mut asked = 0;
        for piece in pieces {
            // (A submission's asking stands: what it holds is answered from
            // the journal, and costs nothing here.)
            if published(piece * EARLY_PIECE * PAGE, (piece + 1) * EARLY_PIECE * PAGE) {
                continue;
            }
            asked += 1;
            let _ = writes(piece * EARLY_PIECE * PAGE, (piece + 1) * EARLY_PIECE * PAGE, false);
        }
        EARLY[0].fetch_add(asked, Relaxed);
        EARLY[1].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        last = ASKED.load(Relaxed);
    }
}

/// The submission's refreshes are done: `writes` asks the kernel again.
pub(crate) fn ask_ahead_done() {
    let mut j = journal_mut();
    if !j.kept {
        j.ahead.clear();
    }
}

/// Whether a submission asks the kernel once, before its first refresh,
/// about every range its lists refresh (`VICTORY_ASK_ONCE=1`; off by
/// default).
///
/// A submission's refreshes are done in groups, between the title's own
/// buffer copies (each copy flushes the refreshes recorded before it), and
/// every group asked the kernel again: 2,644 askings a frame, 70 a
/// submission. With the switch the journal answers all of them from one
/// asking made when the submission starts.
///
/// What changes: memory the title's other threads write while the
/// submission is being prepared is seen by the next submission's asking,
/// not by this one's later groups. What this submission's lists read was
/// written before they were submitted, so before the asking. Our own
/// writes into title memory while preparing are told to the journal
/// ([`wrote`]) or end the asking ([`ask_once_end`]).
pub(crate) fn once() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // On by default since run 81 (with card buffers: 375-450 ms a frame
    // against 573-647, the picture unchanged over four minutes);
    // `VICTORY_ASK_ONCE=0` asks per range, as before.
    *ON.get_or_init(|| std::env::var_os("VICTORY_ASK_ONCE").is_none_or(|v| v != "0"))
}

/// With [`once`]: asks about `ranges` (everything a submission's lists
/// refresh) as [`ask_ahead`] does, and lets that asking stand until
/// [`ask_once_end`].
pub(crate) fn ask_once(ranges: &[(usize, usize)]) {
    if !once() {
        return;
    }
    let mut spent = crate::timeline::span("asking: ahead");
    ask_once_end();
    // Each part holds the pages it asks about ([`Askings`]): a hold of
    // everything, taken twice, waited for the other threads' askings at each
    // take (0.5 ms a time, run fills-ab3) and made theirs wait for it — and
    // nothing between the parts needs one hold now that the second part has
    // a number of its own ([`ask_rest`]).
    ask_ahead(ranges);
    spent.next("asking: the rest");
    ask_rest(ranges);
    spent.end();
}

/// With [`once`], while the submission's asking stands: `ranges` are asked
/// about too, where it does not hold them (a list of ours that joined the
/// submission after the asking was made, `crate::host`'s `ask_beside`). What
/// was asked before stays as it was asked.
pub(crate) fn ask_more(ranges: &[(usize, usize)]) {
    if !once() || ranges.is_empty() {
        return;
    }
    ask_rest(ranges);
}

/// [`ask_once`] after its [`ask_ahead`]: what that left to `writes`, and the
/// asking stands.
fn ask_rest(ranges: &[(usize, usize)]) {
    // Read, not taken: holding only its own pages ([`hold_pages`]), this
    // asking lets other threads ask meanwhile, and the journal goes on
    // answering them for what `ask_ahead` asked.
    let mut ahead = journal().ahead.clone();
    // The ranges it asks about: those `ask_ahead` left, held until the
    // answers are in the journal.
    let alone: Vec<(usize, usize)> = ranges
        .iter()
        .filter(|&&(start, end)| {
            start < end && !published(start, end) && !told_refused(start, end) && !known_view(start / PAGE)
        })
        .map(|&(start, end)| (start / PAGE, end.div_ceil(PAGE)))
        .filter(|&(first, last)| !ahead.iter().any(|&(a, b)| a <= first && last <= b) && !refused_lately(first, last))
        .collect();
    let _held = Askings::hold_or_all(merged(alone.clone()));
    // `ask_ahead` leaves a range that lies alone to `writes`, which asks
    // once per flush: with one asking for the submission that was every
    // such range asked again at each of its 70 flushes (run 76: 2,300
    // askings a frame with the switch on, as without it). They are asked
    // here, once; what is not write-watched stays with `writes`.
    // (Those held, and no others: a range's bits found since are no reason
    // to ask about a range not held.)
    let mut written = Vec::new();
    for &(first, last) in &alone {
        if ahead.iter().any(|&(a, b)| a <= first && last <= b) {
            continue;
        }
        match kernel_written(first, last) {
            Some(pages) => {
                written.extend(pages);
                ahead.push((first, last));
            }
            None => note_refused(first, last),
        }
    }
    note_hot(&written);
    let mut j = journal_mut();
    // A number of its own, and the one this asking stands under: between
    // the two parts another thread may have asked about a range of the
    // second, copied it, and the title written it since. Under the first
    // part's number that write was older than the copy, and never copied.
    let now = next_asking();
    j.ahead_asked = now;
    for (page, parts) in written {
        j.note(page, parts, now);
    }
    j.kept = !ahead.is_empty();
    j.ahead = ahead;
}

/// The submission's one asking stands no longer: its refreshes are done,
/// or title memory was written in a way the journal was not told.
pub(crate) fn ask_once_end() {
    let mut j = journal_mut();
    if j.kept {
        j.kept = false;
        j.ahead.clear();
    }
}

/// We wrote title memory `[at, at + len)` while a submission's one asking
/// stands (the title's buffer copies, done at submission): its pages count
/// as written after that asking, so the refreshes that follow copy them.
pub(crate) fn wrote(at: usize, len: usize) {
    let mut j = journal_mut();
    if !j.kept || len == 0 {
        return;
    }
    let now = next_asking();
    // What is copied from now on counts as copied after these writes (fork
    // PR 410): answers older than the writes in them made every refresh
    // until the next asking copy the pages again.
    j.ahead_asked = now;
    for page in at / PAGE..at.saturating_add(len).div_ceil(PAGE) {
        j.note(page, WHOLE, now);
    }
    for (_, others) in elsewhere(at, len) {
        for other in others {
            j.note(other / PAGE, WHOLE, now);
        }
    }
}

/// The blocks of `[at, at + len)` whose pages the title shows at other
/// addresses too, and there.
fn elsewhere(at: usize, len: usize) -> Vec<(usize, Vec<usize>)> {
    if !view_guard() || len == 0 {
        return Vec::new();
    }
    crate::inplace::shown_elsewhere(at / BLOCK * BLOCK, at.saturating_add(len))
}

/// One kernel asking for `pieces` (page ranges in order); by halves if it
/// fails, as a run across two reservations or into memory that is not
/// write-watched does. A piece alone is left to [`writes`]. Adds what was
/// asked to `asked` and the pages found written to `written`.
fn ask_run(pieces: &[(usize, usize)], asked: &mut Vec<(usize, usize)>, written: &mut Vec<(usize, u16)>) {
    if pieces.len() < 2 {
        return;
    }
    let first = pieces[0].0;
    let last = pieces.iter().map(|p| p.1).max().unwrap_or(first);
    // (Refused lately: by halves at once, [`REFUSED`].)
    if !refused_lately(first, last) {
        if let Some(pages) = kernel_written(first, last) {
            written.extend(pages);
            asked.push((first, last));
            return;
        }
        note_refused(first, last);
    }
    let (a, b) = pieces.split_at(pieces.len() / 2);
    ask_run(a, asked, written);
    ask_run(b, asked, written);
}

/// What [`writes`] would say of `[start, end)` from the journal alone, if
/// the range lies in one asked ahead ([`ask_ahead`], [`ask_once`]): the
/// pages written since tracking began and the asking that last found each
/// written, with the number of the asking that stands (as [`writes`] gives
/// it). `None` if the kernel would have to be asked.
pub(crate) fn asked(start: usize, end: usize) -> Option<(u64, Vec<(usize, u64)>)> {
    let (first, last) = (start / PAGE, end.div_ceil(PAGE));
    let j = journal();
    j.ahead
        .iter()
        .any(|&(a, b)| a <= first && last <= b)
        .then(|| (j.ahead_asked, j.written.range(first..last).map(|(&p, &w)| (p, w)).collect()))
}

/// Whether a refresh's walk is fed only the blocks the journal found written
/// after the copy took them (`VICTORY_GENERATION_WALK`; on unless it is `0`):
/// T006's collector ([`Taken`], [`Journal::written_since`]). `0` hands the walk
/// every page the journal has written in the span, as before, whatever the
/// summaries say.
fn generation_walk() -> bool {
    // (Tests only: the switch as a run has it, or as it was turned off, without
    // the environment or its cached read — [`armed_asks_in`].)
    #[cfg(test)]
    if let Some(on) = GENERATION_IN_TEST.with(|on| on.get()) {
        return on;
    }
    crate::toggled!("VICTORY_GENERATION_WALK")
}

/// Whether a refresh collects its copy's pages at all: [`generation_walk`] with
/// the summaries kept, which is what the collector reads to know the span is
/// covered. Off, there is nothing to take the copy's notes for, and nothing is
/// taken (`Shadow::update_gap`).
pub(crate) fn collecting() -> bool {
    generation_walk() && summarised()
}

/// A copy's own notes of a refresh's span, taken under the copy's notes' lock
/// before the journal is asked: the asking after which each 64 KiB block of
/// the span from `base` on was last copied (0: never), and the asking after
/// which a range holding the span was taken whole (0: none). The asking
/// [`writes_taken`] makes is given it, so that the pages it hands the walk are
/// those written since the copy took them
/// (`docs/knowledge-base/t021-dirty-index-decision.md` 7.1, 7.2).
pub(crate) struct Taken {
    /// The page the first of `pages` is of.
    base: usize,
    /// The span's blocks' notes, from `base` on.
    pages: Vec<u64>,
    /// The asking a range holding the span was taken whole (0: none).
    ranged: u64,
    /// The piece [`Taken::pieces`] starts at.
    first_piece: usize,
    /// The least asking after which the copy had taken any block of each piece
    /// the snapshot holds whole, `max` the range note — 0 for a piece it does
    /// not, which skips nothing.
    pieces: Vec<u64>,
}

impl Taken {
    /// The notes of the span from `base` on, and its range note: the piece
    /// minima are built here, from the snapshot, after the copy's notes have
    /// been released and before the journal is asked — so a descent reads one
    /// value a piece instead of scanning its pages
    /// (`docs/knowledge-base/t021-dirty-index-decision.md` 7.6).
    pub(crate) fn new(base: usize, pages: Vec<u64>, ranged: u64) -> Taken {
        // `min` of `max(note, range)` over a piece is `max` of the least note,
        // the range: `max` is monotone. A piece the snapshot holds only in part
        // is 0 — a minimum over fewer pages than the piece can only be greater,
        // and a piece weighed against one that skips it would skip a write.
        let first_piece = base / PIECE_PAGES;
        let mut pieces = Vec::with_capacity(pages.len() / PIECE_PAGES + 1);
        let mut at = 0;
        while at < pages.len() {
            let page = base + at;
            // (The pages to the piece's end, and those the snapshot holds.)
            let held = ((page / PIECE_PAGES + 1) * PIECE_PAGES - page).min(pages.len() - at);
            let whole = page % PIECE_PAGES == 0 && held == PIECE_PAGES;
            let least = pages[at..at + held].iter().copied().min().unwrap_or(0);
            pieces.push(if whole { least.max(ranged) } else { 0 });
            at += held;
        }
        Taken { base, pages, ranged, first_piece, pieces }
    }

    /// The asking after which the copy last took `page`: its own note, or a
    /// range's holding the span — `max` of the two, the `taken` the walk tests
    /// (`Shadow::walk_stale`). A page the notes do not reach is 0, which
    /// collects rather than skips: an older snapshot may only over-collect,
    /// and the walk rechecks the notes it holds live.
    fn cutoff(&self, page: usize) -> u64 {
        let at = page.checked_sub(self.base).and_then(|i| self.pages.get(i)).copied().unwrap_or(0);
        at.max(self.ranged)
    }

    /// [`Taken::cutoff`] of the piece's least taken page: no page of the piece
    /// the snapshot holds whole was taken after it, so a piece whose last write
    /// is not after it has nothing to collect. (`0` — a piece the snapshot does
    /// not hold whole — is not after any write, and skips nothing.)
    fn piece_cutoff(&self, piece: usize) -> u64 {
        piece.checked_sub(self.first_piece).and_then(|i| self.pieces.get(i).copied()).unwrap_or(0)
    }
}

/// The pages of `[start, end)` (whole pages) as last written, for pages
/// written since tracking began: `(page number, asking)` in page order, and
/// this asking's number, which is higher than any in the list but those the
/// kernel just reported. `None` if the memory is not write-watched (nor,
/// with `guarded`, view memory, which is then guarded).
///
/// No copy's notes go with it: every page the journal has written in the span
/// is returned. A refresh asks with them ([`writes_taken`]).
pub(crate) fn writes(start: usize, end: usize, guarded: bool) -> Option<(u64, Vec<(usize, u64)>)> {
    writes_taken(start, end, guarded, None)
}

/// [`writes`] for a refresh of a copy whose notes of the span are `taken`: the
/// pages handed back are those written after the copy took them, collected in
/// the one journal acquisition the asking makes. `taken` was read before the
/// ask, under the copy's notes' lock and not with it held, so nothing of the
/// copy's is locked while the journal's is waited for
/// (`docs/knowledge-base/t021-dirty-index-decision.md` 7.1).
pub(crate) fn writes_taken(start: usize, end: usize, guarded: bool, taken: Option<&Taken>) -> Option<(u64, Vec<(usize, u64)>)> {
    let (first, last) = (start / PAGE, end.div_ceil(PAGE));
    let of = |j: &Journal| -> Vec<(usize, u64)> { j.written_since(first, last, taken) };
    // Asked ahead with the submission's other ranges: the journal has it.
    let ahead = |j: &Journal| j.ahead.iter().any(|&(a, b)| a <= first && last <= b).then(|| (j.ahead_asked, of(j)));
    if let Some(known) = ahead(&journal()) {
        #[cfg(feature = "diagnostics")]
        more(0, 1);
        return Some(known);
    }
    // Read-only since an asking noted it: the bits first, then the journal.
    if guarded && published(start, end) {
        #[cfg(feature = "diagnostics")]
        {
            tally(2, 1);
            crate::faultbook::note(crate::faultbook::What::Known, first, last, 0);
        }
        let j = journal();
        return Some((next_asking(), of(&j)));
    }
    // In a placeholder reservation of the runtime's, where nothing is
    // write-watched: the kernel would refuse, and is not asked
    // ([`ask_known`]). What is asked in its place is what was asked after
    // the refusal: the guards, or nobody.
    let told = told_refused(start, end);
    if told && !guarded {
        #[cfg(feature = "diagnostics")]
        more(1, 1);
        return None;
    }
    // Asked, and the answer noted, with the range held: nothing else asks
    // about any of it in between.
    let _range = Asking::hold(first, last);
    if let Some(known) = ahead(&journal()) {
        return Some(known);
    }
    let mut guards_asked = false;
    // Views the kernel tracks: asked there, at every address of their pages.
    let shared = if guarded { tracked_views(start, end) } else { None };
    let tracked = shared.is_some();
    // What is to be noted of those other addresses.
    let mut elsewhere = Vec::new();
    // (View memory read-only by our hand: the kernel would refuse.)
    let refused = !tracked && guarded && (light() && PROTECTED.any(first, last) || told || known_view(first));
    #[cfg(feature = "diagnostics")]
    if !tracked && told && !(light() && PROTECTED.any(first, last)) {
        more(1, 1);
    }
    let asked = if let Some(shared) = &shared {
        views_written(first, last, shared).map(|(found, others)| {
            elsewhere = others;
            found
        })
    } else if refused {
        None
    } else {
        kernel_written(first, last)
    };
    let pages = match asked {
        Some(pages) => pages,
        None => {
            guards_asked = true;
            if !guarded {
                return None;
            }
            #[cfg(feature = "diagnostics")]
            let guarding = std::time::Instant::now();
            let written = guard(first * PAGE, last * PAGE).map(|pages| pages.into_iter().map(|p| (p, WHOLE)).collect::<Vec<_>>());
            elsewhere.extend(HOT_ELSEWHERE.with(|noted| std::mem::take(&mut *noted.borrow_mut())).into_iter().map(|page| (page, WHOLE)));
            if views_hot() {
                views_asked_line();
            }
            #[cfg(feature = "diagnostics")]
            {
                use crate::copystat::{C, add};
                let us = guarding.elapsed().as_micros() as u64;
                add(C::GuardUs, us);
                more(9, us);
                if written.is_some() {
                    add(C::Watches, 1);
                    add(C::WatchUs, us);
                    slow(us);
                }
            }
            written?
        }
    };
    if pages.is_empty() {
        // Nothing to note: the others may go on reading.
        let j = journal();
        return Some((next_asking(), of(&j)));
    }
    let answer = {
        let mut j = journal_mut();
        let now = next_asking();
        for &(page, parts) in pages.iter().chain(&elsewhere) {
            j.note(page, parts, now);
        }
        (now, of(&j))
    };
    // Noted: what the guards made clean of it is known by its bits from
    // now on. (The range is still held: no other asking of any of it came
    // between.)
    if guards_asked && light() {
        publish(&pages.iter().map(|p| p.0).collect::<Vec<_>>());
    }
    Some(answer)
}

/// Whether nothing of `[start, end)` was written that a copy with the notes
/// `copied` (the asking after which each page from page `base` on was taken)
/// and `ranged` (the asking after which a range that holds this one was
/// taken whole, or 0) does not hold, as [`writes`] would answer with nothing
/// asked: the submission's asking covers the range, or its blocks are known
/// by their bits. `false` if something would have to be asked.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn nothing_new(start: usize, end: usize, base: usize, copied: &[u64], ranged: u64) -> bool {
    nothing_new_in(&journal(), start, end, base, copied, ranged)
}

/// [`nothing_new`] with the journal already held for reading ([`Read`]).
fn nothing_new_in(j: &Journal, start: usize, end: usize, base: usize, copied: &[u64], ranged: u64) -> bool {
    let (first, last) = (start / PAGE, end.div_ceil(PAGE));
    // The bits first, then the journal, as in `writes`.
    let known = published(start, end);
    #[cfg(feature = "diagnostics")]
    if known {
        crate::faultbook::note(crate::faultbook::What::Known, first, last, 1);
    }
    if !known && !j.ahead.iter().any(|&(a, b)| a <= first && last <= b) {
        return false;
    }
    let Some(taken) = first.checked_sub(base).and_then(|from| copied.get(from..last - base)) else {
        return false;
    };
    (ranged != 0 || taken.iter().all(|&at| at != 0))
        && j.written.range(first..last).all(|(&page, &write)| write <= taken[page - first].max(ranged))
}

impl Tracked {
    /// Takes changed pages of `[from, to)`, cut to the tracked range. A
    /// partial page stays changed so a later take can read its other bytes.
    pub(crate) fn take(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        let (from, to) = (from.max(self.start), to.min(self.end));
        if from >= to {
            return Vec::new();
        }
        let Some((_, pages)) = writes(from, to, true) else {
            return Vec::new();
        };
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut new: Vec<(usize, u64)> = Vec::new();
        for (page, write) in pages {
            let last = seen.get(&page).copied();
            if last.is_some_and(|last| last >= write) || (page * PAGE).max(from) >= ((page + 1) * PAGE).min(to) {
                continue;
            }
            // Keep partial pages dirty: the caller has not taken the rest.
            if (page * PAGE).max(self.start) >= from
                && ((page + 1) * PAGE).min(self.end) <= to
            {
                seen.insert(page, write);
            }
            new.push((page, last.unwrap_or(0)));
        }
        // Of a page taken before, the parts written since, where they are
        // known (`VICTORY_TAKE_PARTS=0`: the page).
        let parts = if crate::toggled!("VICTORY_TAKE_PARTS") { parts_written(&new) } else { vec![WHOLE; new.len()] };
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        for (&(page, last), &parts) in new.iter().zip(&parts) {
            let mut parts = if last == 0 { WHOLE } else { parts };
            while parts != 0 {
                let first = parts.trailing_zeros() as usize;
                let past = first + (!(parts >> first)).trailing_zeros() as usize;
                parts &= if past >= PARTS { 0 } else { u16::MAX << past };
                let (start, end) = ((page * PAGE + first * KERNEL_PAGE).max(from), (page * PAGE + past.min(PARTS) * KERNEL_PAGE).min(to));
                if start >= end {
                    continue;
                }
                match ranges.last_mut() {
                    Some((_, last)) if *last == start => *last = end,
                    _ => ranges.push((start, end)),
                }
            }
        }
        ranges
    }
}

/// Guarded blocks of view memory.
const BLOCK: usize = PAGE;

/// A switch that is on under Wine unless its variable says `0`, and on
/// anywhere with `1`; read once.
fn wine_switch(name: &str, on: &'static std::sync::OnceLock<bool>) -> bool {
    *on.get_or_init(|| match std::env::var(name).ok().as_deref().map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => crate::host::on_wine(),
    })
}

/// Whether the holes of the reservations the runtime made as placeholders
/// ([`title_memory_placeholder`]) are known for placeholders by its word
/// where the host cannot say (`VICTORY_HOLES_TOLD`; on under Wine).
///
/// [`placeholder`] asks with an information class Wine does not know
/// (`NtQueryVirtualMemory` answers `STATUS_INVALID_INFO_CLASS` there), so no
/// hole was ever known for one: a range with a hole was never known by its
/// bits, and every asking about it went to the guards, under their lock,
/// with a question to the host for each of its holes. In the world that was
/// 1,000 of a frame's 1,400 askings and 7,600 questions (session av4:
/// "7676 questions about holes; view ranges: 359 answered by their bits, 0
/// by the guards whole, 1033 block by block", "guards 156.1 ms", and 51 of
/// the 71 ms of "askings of a millisecond or more" where the kernel's own
/// askings took 20).
///
/// Why the runtime's word is as good: a hole in such a reservation is filled
/// only by the runtime's mapping calls, which tell
/// ([`title_memory_remapped`], [`title_memory_regrouped`]) before the title
/// has the memory, and the reservation goes only by the title's free, which
/// tells first ([`title_memory_freed`]). An allocation the runtime makes
/// there is told too ([`title_memory_allocated`]) and takes its range out.
/// What is there must still be reserved, and no view ([`reserved_hole`]).
fn holes_told() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    wine_switch("VICTORY_HOLES_TOLD", &ON)
}

/// Whether the kernel's write watch is not asked where the asking is known
/// to fail (`VICTORY_ASK_KNOWN`; on under Wine): a range that touches a
/// placeholder reservation of the runtime's ([`ARENAS`]), and a joined
/// asking that was refused in the last frames ([`REFUSED`]).
///
/// A texture in view memory asked the kernel at every refresh, to be
/// refused, before it asked the guards (session av4: 217 to 234 "askings
/// refused" of some 475 made a frame), and a refused call is a system call
/// under the lock of the host's memory tables, which the title's faults and
/// every change of protection wait for.
///
/// Nothing is missed by it: an asking that is not made resets nothing, so
/// what the kernel holds of written pages stays for the next asking; and
/// the answer given in its place is the one the refused call got (not
/// write-watched: the guards are asked, or the range is taken whole).
fn ask_known() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    wine_switch("VICTORY_ASK_KNOWN", &ON)
}

/// Whether a submission's one asking ([`ask_once`]) is also about the
/// textures its lists refresh, where they lie in write-watched memory
/// (`VICTORY_TEXTURE_ASK_ONCE`; on under Wine): their refreshes are then
/// answered from the journal, as its copies' are, and do not each ask the
/// kernel for themselves.
///
/// As for the copies ([`once`]): what the lists read of a texture was
/// written before they were submitted, so before the asking; a page written
/// after it is found by the next asking, whose number is above the one the
/// texture was taken at.
pub(crate) fn texture_ask_once() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    wine_switch("VICTORY_TEXTURE_ASK_ONCE", &ON) && once()
}

/// Whether an asking about `[start, end)` would go to the kernel, and may
/// be answered: not memory known by its bits, read-only by our hand, or in a
/// placeholder reservation of the runtime's.
pub(crate) fn kernel_asked(start: usize, end: usize) -> bool {
    start < end
        && !PROTECTED.any(start / BLOCK, end.div_ceil(BLOCK))
        && !published(start, end)
        && !arena_meets(start / PAGE * PAGE, end.div_ceil(PAGE).saturating_mul(PAGE))
}

/// The reservations the runtime made as placeholders for the title's
/// physical pages (`[start, end)`, in order, apart): never write-watched,
/// and what is not mapped in them is a hole only the runtime fills.
static ARENAS: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());
/// The first start and the last end of [`ARENAS`]: most questions about
/// other memory are answered without the lock.
static ARENAS_SPAN: [std::sync::atomic::AtomicUsize; 2] =
    [std::sync::atomic::AtomicUsize::new(usize::MAX), std::sync::atomic::AtomicUsize::new(0)];

/// The runtime reserved `[at, at + len)` as a placeholder, for views of the
/// title's physical pages to be mapped into.
pub fn title_memory_placeholder(at: usize, len: usize) {
    use std::sync::atomic::Ordering::SeqCst;
    let end = at.saturating_add(len);
    if len == 0 {
        return;
    }
    let mut arenas = ARENAS.write().unwrap_or_else(|e| e.into_inner());
    cut(&mut arenas, at, end);
    let i = arenas.partition_point(|a| a.0 < at);
    arenas.insert(i, (at, end));
    ARENAS_SPAN[0].fetch_min(at, SeqCst);
    ARENAS_SPAN[1].fetch_max(end, SeqCst);
}

/// `[at, end)` is no placeholder reservation any more (freed, or allocated
/// in).
fn arenas_cut(at: usize, end: usize) {
    use std::sync::atomic::Ordering::SeqCst;
    if at >= end || end <= ARENAS_SPAN[0].load(SeqCst) || ARENAS_SPAN[1].load(SeqCst) <= at {
        return;
    }
    let mut arenas = ARENAS.write().unwrap_or_else(|e| e.into_inner());
    if arenas.iter().any(|&(a, b)| a < end && at < b) {
        cut(&mut arenas, at, end);
    }
}

/// Takes `[at, end)` out of `arenas`.
fn cut(arenas: &mut Vec<(usize, usize)>, at: usize, end: usize) {
    let mut i = 0;
    while i < arenas.len() {
        let (a, b) = arenas[i];
        if b <= at || end <= a {
            i += 1;
        } else if a < at && end < b {
            arenas[i] = (a, at);
            arenas.insert(i + 1, (end, b));
            i += 2;
        } else if a < at {
            arenas[i] = (a, at);
            i += 1;
        } else if end < b {
            arenas[i] = (end, b);
            i += 1;
        } else {
            arenas.remove(i);
        }
    }
}

/// The reservation of [`ARENAS`] that holds `at`, or the first after it.
fn arena_at(at: usize) -> Option<(usize, usize)> {
    use std::sync::atomic::Ordering::SeqCst;
    if ARENAS_SPAN[1].load(SeqCst) <= at {
        return None;
    }
    let arenas = ARENAS.read().unwrap_or_else(|e| e.into_inner());
    arenas.get(arenas.partition_point(|a| a.1 <= at)).copied()
}

/// Whether all of `[start, end)` lies in one placeholder reservation of the
/// runtime's.
fn arena_holds(start: usize, end: usize) -> bool {
    start < end && arena_at(start).is_some_and(|(a, b)| a <= start && end <= b)
}

/// Whether `at` lies in a placeholder reservation of the runtime's: what is
/// there is a view of the title's physical pages, or nothing.
pub(crate) fn in_placeholder(at: usize) -> bool {
    arena_holds(at, at.saturating_add(1))
}

/// Whether any of `[start, end)` lies in a placeholder reservation of the
/// runtime's: the range is then not one write-watched reservation, and the
/// kernel refuses an asking about it.
fn arena_meets(start: usize, end: usize) -> bool {
    start < end && end > ARENAS_SPAN[0].load(std::sync::atomic::Ordering::SeqCst) && arena_at(start).is_some_and(|(a, _)| a < end)
}

/// Whether the kernel is known to refuse an asking about `[start, end)`
/// (its whole pages), and is not asked ([`ask_known`]).
fn told_refused(start: usize, end: usize) -> bool {
    ask_known() && arena_meets(start / PAGE * PAGE, end.div_ceil(PAGE).saturating_mul(PAGE))
}

/// How many reservations [`ARENAS`] holds.
#[cfg(feature = "diagnostics")]
pub(crate) fn arenas() -> usize {
    ARENAS.read().unwrap_or_else(|e| e.into_inner()).len()
}

/// The end (exclusive) of the whole blocks from `block` on that are a hole
/// of a placeholder reservation by the runtime's word ([`holes_told`]);
/// `block` if it is none. One question for the blocks of a hole.
///
/// A hole: in a reservation of [`ARENAS`], reserved and nothing more, and
/// no view. (A view the runtime has mapped and not yet committed is reserved
/// too, and a view; memory that is free is no reservation.)
fn told_hole_end(block: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_IMAGE, MEM_MAPPED, MEM_RESERVE, MEMORY_BASIC_INFORMATION, VirtualQuery};
    if !holes_told() {
        return block;
    }
    let Some((start, end)) = arena_at(block * BLOCK) else {
        return block;
    };
    if start > block * BLOCK || end < (block + 1) * BLOCK {
        return block;
    }
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery((block * BLOCK) as *const _, &mut info, size_of_val(&info)) };
    if n != 0 && info.State == MEM_RESERVE && !matches!(info.Type, MEM_MAPPED | MEM_IMAGE) {
        ((info.BaseAddress as usize).saturating_add(info.RegionSize).min(end) / BLOCK).max(block)
    } else {
        block
    }
}

/// Joined askings ([`ask_run`], [`ask_rest`]) the kernel refused, by their
/// pages, and the frame it did: not tried again for [`REFUSED_FRAMES`]
/// ([`ask_known`]). Such a run lies across two reservations, or over memory
/// that is not watched, and was asked again, and refused, by every
/// submission, 17 a frame. Not trying leaves its pieces to be asked by
/// halves, or each by [`writes`], as the refusal did.
static REFUSED: Mutex<std::collections::HashMap<(usize, usize), u64, std::hash::BuildHasherDefault<PageHash>>> =
    Mutex::new(std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::new()));
/// See [`REFUSED`]. (Memory there may be watched by then: a reservation
/// freed and another made.)
const REFUSED_FRAMES: u64 = 32;

/// Whether the joined asking about pages `[first, last)` was refused lately.
fn refused_lately(first: usize, last: usize) -> bool {
    if !ask_known() {
        return false;
    }
    let now = crate::frame::current();
    let refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    let lately = refused.get(&(first, last)).is_some_and(|&at| now.saturating_sub(at) < REFUSED_FRAMES);
    #[cfg(feature = "diagnostics")]
    if lately {
        more(2, 1);
    }
    lately
}

/// The kernel refused the joined asking about pages `[first, last)`.
fn note_refused(first: usize, last: usize) {
    const MANY: usize = 1 << 10;
    if !ask_known() {
        return;
    }
    let now = crate::frame::current();
    let mut refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    if refused.len() >= MANY {
        refused.retain(|_, at| now.saturating_sub(*at) < REFUSED_FRAMES);
        if refused.len() >= MANY {
            refused.clear();
        }
    }
    refused.insert((first, last), now);
}

/// Since the last frame line, for the switches of this file that are on
/// under Wine: askings answered from the submission's one asking; askings
/// not made because the kernel would refuse ([`ask_known`]); joined askings
/// not tried again ([`REFUSED`]); calls that made blocks read-only; calls
/// that gave write access back; blocks told as written because they are hot
/// ([`hot`]); blocks that turned hot; holes known by the runtime's word
/// ([`holes_told`]); write faults taken by the guards; microseconds of
/// asking the guards.
#[cfg(feature = "diagnostics")]
static MORE: [std::sync::atomic::AtomicU64; 10] = [const { std::sync::atomic::AtomicU64::new(0) }; 10];

#[cfg(feature = "diagnostics")]
fn more(what: usize, n: u64) {
    MORE[what].fetch_add(n, std::sync::atomic::Ordering::Relaxed);
}

/// [`MORE`], taken; and the blocks that are hot now.
#[cfg(feature = "diagnostics")]
pub(crate) fn more_asks() -> ([u64; 10], usize) {
    let now = crate::frame::current();
    let hot = (0..shard_count())
        .map(|shard| {
            let g = Guards::lock(shard);
            g.heat.values().filter(|heat| heat.until > now).count()
        })
        .sum();
    (std::array::from_fn(|i| MORE[i].swap(0, std::sync::atomic::Ordering::Relaxed)), hot)
}

/// Whether the block `first` is view memory the guards hold already
/// (read-only by our hand, or noted absent): asking the kernel's write watch
/// about a range that begins there can only fail, and the guards answer
/// for it. Looked at under Wine only, where the failed call is the dear one
/// (some 250 microseconds: 600 ms of a world frame for 2,300 askings) and
/// the look, under the guards' lock, is not; `VICTORY_VIEW_ASK=0` looks on
/// any host, `VICTORY_VIEW_ASK=1` (or `VICTORY_GUARD_ASK=1`) asks the
/// kernel anyway. (A range with a block read-only by our hand is known
/// without either, by its bits.)
fn known_view(first: usize) -> bool {
    static LOOK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let look = *LOOK.get_or_init(|| {
        if std::env::var_os("VICTORY_GUARD_ASK").is_some_and(|v| v == "1") {
            return false;
        }
        match std::env::var("VICTORY_VIEW_ASK").ok().as_deref() {
            Some("1") => false,
            Some("0") => true,
            _ => crate::host::on_wine(),
        }
    });
    if !look {
        return false;
    }
    if PROTECTED.any(first, first + 1) {
        return true;
    }
    // Where the runtime tells of its placeholder reservations
    // ([`ask_known`]) the title's views and their holes lie in those: a
    // block outside them is not looked up under the guards' lock, which
    // every asking of a submission, some thousand a frame, took here beside
    // the faults that wait for it. (Were it a hole noted absent all the
    // same, the kernel is asked and refuses, as it did before this look
    // was made.)
    if ask_known()
        && ARENAS_SPAN[1].load(std::sync::atomic::Ordering::SeqCst) != 0
        && !arena_meets(first * BLOCK, (first + 1) * BLOCK)
    {
        return false;
    }
    guards_at(first * BLOCK).absent.contains(first)
}

/// Whether the refreshes of host copies go the light way
/// (`VICTORY_LIGHT_REFRESH=0`: as before): view memory nothing wrote since
/// it was last asked about is known by its bits ([`PUBLISHED`]), a copy
/// nothing of whose range changed is told so before any thread is woken
/// for it (`crate::host`, `Shadow::nothing_new`), and the ends of a range,
/// pages the range holds in part, are not copied again at every refresh
/// (`Shadow::copy_stale`).
///
/// A frame asked about view memory some 1,500 times, for nearly all of it
/// to hear that nothing was written, on up to seven threads at once, each
/// asking under the guards' one lock and behind [`ASKING`]'s: 94 ms a frame
/// of all threads' time (run record-1), most of it waiting.
pub(crate) fn light() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LIGHT_REFRESH").is_none_or(|v| v != "0"))
}

/// A bit per block of the address space, in pieces made when first needed
/// and never let go.
struct Bits([std::sync::atomic::AtomicPtr<BitsPiece>; Bits::PIECES]);

/// The bits of 4 GiB.
type BitsPiece = [std::sync::atomic::AtomicU64; Bits::WORDS];

impl Bits {
    const WORDS: usize = 1 << 10;
    /// 128 TiB, what a process has.
    const PIECES: usize = 1 << 15;

    const fn new() -> Bits {
        Bits([const { std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()) }; Bits::PIECES])
    }

    fn piece(&self, word: usize) -> Option<&BitsPiece> {
        let piece = self.0.get(word / Bits::WORDS)?.load(std::sync::atomic::Ordering::Acquire);
        // SAFETY: null, or a piece made by `set`, which is never freed.
        unsafe { piece.as_ref() }
    }

    fn set(&self, block: usize) {
        use std::sync::atomic::Ordering::{AcqRel, Acquire, SeqCst};
        let word = block / 64;
        let Some(place) = self.0.get(word / Bits::WORDS) else {
            return;
        };
        if place.load(Acquire).is_null() {
            let piece: Box<BitsPiece> = Box::new([const { std::sync::atomic::AtomicU64::new(0) }; Bits::WORDS]);
            let piece = Box::into_raw(piece);
            if place.compare_exchange(std::ptr::null_mut(), piece, AcqRel, Acquire).is_err() {
                // SAFETY: made just now, and another thread's is there.
                drop(unsafe { Box::from_raw(piece) });
            }
        }
        if let Some(piece) = self.piece(word) {
            piece[word % Bits::WORDS].fetch_or(1 << (block % 64), SeqCst);
        }
    }

    /// Sixty-four of them.
    fn word(&self, word: usize) -> u64 {
        self.piece(word).map_or(0, |piece| piece[word % Bits::WORDS].load(std::sync::atomic::Ordering::SeqCst))
    }

    /// Whether it was set, and is no more.
    fn take(&self, block: usize) -> bool {
        self.any(block, block + 1) && {
            let (word, bit) = (block / 64, 1 << (block % 64));
            self.piece(word)
                .is_some_and(|piece| piece[word % Bits::WORDS].fetch_and(!bit, std::sync::atomic::Ordering::SeqCst) & bit != 0)
        }
    }

    fn clear(&self, block: usize) {
        let word = block / 64;
        if let Some(piece) = self.piece(word) {
            // Ahead of the protection's change, and seen by whoever the
            // writer tells of its write.
            piece[word % Bits::WORDS].fetch_and(!(1 << (block % 64)), std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Whether a bit of `[first, last)` is set.
    fn any(&self, first: usize, last: usize) -> bool {
        self.any_word(first, last).0
    }

    /// [`Bits::any`], with the word it read last (or the one that had a bit):
    /// what a report names as the word the decision refused on. The reads and
    /// their order are [`Bits::any`]'s — one piece is looked at only when the
    /// span reaches it, and a piece that was never made is skipped.
    fn any_word(&self, first: usize, last: usize) -> (bool, Option<Word>) {
        let mut block = first;
        let mut read = None;
        while block < last {
            let word = block / 64;
            let until = ((word + 1) * 64).min(last);
            let mask = (u64::MAX >> (64 - (until - block))) << (block % 64);
            match self.piece(word) {
                Some(piece) => {
                    let bits = piece[word % Bits::WORDS].load(std::sync::atomic::Ordering::SeqCst);
                    read = Some(Word { index: word, bits });
                    if bits & mask != 0 {
                        return (true, read);
                    }
                    block = until;
                }
                // None of the piece's.
                None => block = (word / Bits::WORDS + 1) * Bits::WORDS * 64,
            }
        }
        (false, read)
    }

    /// Whether the bits of all of `[first, last)` are set (not so of none).
    fn all(&self, first: usize, last: usize) -> bool {
        self.all_word(first, last).0
    }

    /// [`Bits::all`], with the word that was not all set (or, where no piece
    /// was ever made for it, that word as zero): what a report names as the
    /// word the decision refused on. The reads and their order are
    /// [`Bits::all`]'s.
    fn all_word(&self, first: usize, last: usize) -> (bool, Option<Word>) {
        let mut block = first;
        while block < last {
            let word = block / 64;
            let until = ((word + 1) * 64).min(last);
            let mask = (u64::MAX >> (64 - (until - block))) << (block % 64);
            let Some(piece) = self.piece(word) else {
                return (false, Some(Word { index: word, bits: 0 }));
            };
            let bits = piece[word % Bits::WORDS].load(std::sync::atomic::Ordering::Acquire);
            if bits & mask != mask {
                return (false, Some(Word { index: word, bits }));
            }
            block = until;
        }
        (first < last, None)
    }
}

/// The blocks that are read-only by our hand, not written since, and of
/// which the journal holds every write from before that: for those, what
/// [`writes`] answers is in the journal, and neither the kernel, nor the
/// guards' lock, nor [`ASKING`] need be asked.
///
/// Why that is so: a block's bit is set under the guards' lock while the
/// block is clean, by the asking that made it clean, after that asking noted
/// in the journal what it found ([`publish`]). It is cleared under the same
/// lock, before the block becomes writable again ([`open`]) or is forgotten
/// ([`title_memory_remapped`]). So while the bit is set nothing can have
/// written the block through this address, and who sees the bit and looks
/// at the journal after that finds every earlier write in it. A write that
/// comes while the bit is looked at is no different from one that comes just
/// after an asking: the next asking finds the block open.
///
/// So too for the blocks of placeholders that were copied as zeros
/// (`Guards::held`): nothing can be there before the runtime maps it, and
/// it tells of that ([`title_memory_remapped`]) before the title is.
static PUBLISHED: Bits = Bits::new();

/// The site that cleared a block's [`PUBLISHED`] bit: what a report of a
/// premise lapse names.
///
/// The guards' own record of a block (`Guards::protected`, `clean`, `opened`,
/// `desynced`) is a non-atomic member of a shard's state, readable only under
/// that shard's lock — which a refresh holding a copy's notes must not take
/// (`docs/knowledge-base/t021-dirty-index-decision.md` 7.1, `shadow.rs`'s
/// `epoch_clean_at`). So the site is named where the clear is made instead,
/// by a store that takes no lock at all.
///
/// Each is a distinct *site*, never merely a distinct state: 5459 clears a
/// block that 5436 cleared two lines earlier, for every block of a group whose
/// give-back Windows then refused, so one reason for both would let a refusal
/// read as an ordinary give-back. The numbers are the marker's, not an ABI.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Why {
    /// `put_beside`: the title's bytes landed at our view of the block.
    Beside = 1,
    /// `publish`: the bit was just set and cleared again because `BESIDE` held it.
    PublishBeside,
    /// `title_memory_allocated`: the block was given up as a placeholder.
    Allocated,
    /// `look_at_holes`: a placeholder was found filled.
    HoleFilled,
    /// `Held::drop`: memory of our own turned foreign.
    HeldDropped,
    /// `apply_runs`: an off-lock protection call gave the block back.
    ApplyRuns,
    /// `unguard_blocks`: an ordinary give-back.
    Unguard,
    /// `unguard_blocks`: the give-back was refused and the block recorded.
    UnguardRefused,
    /// `open_fault`: the block and its aliases told written before the store.
    FaultTold,
    /// `open_fault`: the block opened for the title's store.
    FaultOpened,
    /// `open_fault`: the kernel's own write let in over a placeholder.
    FaultKernel,
    /// `title_memory_splitting`: the view was split, so no page of it is clean.
    Splitting,
    /// `title_memory_unmapping_with_census`: the view was unmapped.
    Unmapping,
    /// `title_memory_regrouped`: the view was mapped again in another extent.
    Regrouped,
    /// `title_memory_freed`: the title's memory was freed.
    Freed,
    /// `title_memory_changed_with_census`: the runtime changed the mapping.
    Changed,
    /// `install`: the off-lock fallback resumed the store.
    OffLockResumed,
    /// `install`: the off-lock fallback's give-back was refused.
    OffLockRefused,
    /// `install`: a `desynced` block opened through its fallback.
    DesyncedFallback,
    /// `open_every_view`: every view of the page was opened.
    EveryView,
}

impl Why {
    /// Every site, so that a test can require the marker's table is complete.
    pub(crate) const ALL: [Why; 20] = [
        Why::Beside,
        Why::PublishBeside,
        Why::Allocated,
        Why::HoleFilled,
        Why::HeldDropped,
        Why::ApplyRuns,
        Why::Unguard,
        Why::UnguardRefused,
        Why::FaultTold,
        Why::FaultOpened,
        Why::FaultKernel,
        Why::Splitting,
        Why::Unmapping,
        Why::Regrouped,
        Why::Freed,
        Why::Changed,
        Why::OffLockResumed,
        Why::OffLockRefused,
        Why::DesyncedFallback,
        Why::EveryView,
    ];

    /// The site's name in a report (`clear=fault_opened`).
    pub(crate) fn name(self) -> &'static str {
        match self {
            Why::Beside => "beside",
            Why::PublishBeside => "publish_beside",
            Why::Allocated => "allocated",
            Why::HoleFilled => "hole_filled",
            Why::HeldDropped => "held_dropped",
            Why::ApplyRuns => "apply_runs",
            Why::Unguard => "unguard",
            Why::UnguardRefused => "unguard_refused",
            Why::FaultTold => "fault_told",
            Why::FaultOpened => "fault_opened",
            Why::FaultKernel => "fault_kernel",
            Why::Splitting => "splitting",
            Why::Unmapping => "unmapping",
            Why::Regrouped => "regrouped",
            Why::Freed => "freed",
            Why::Changed => "changed",
            Why::OffLockResumed => "off_lock_resumed",
            Why::OffLockRefused => "off_lock_refused",
            Why::DesyncedFallback => "desynced_fallback",
            Why::EveryView => "every_view",
        }
    }

    /// The site a marker's low byte names, if it names one: [`Why::ALL`] is
    /// searched rather than the discriminants being written a second time, so
    /// a site added to the table is a site the marker can read back.
    fn from_u8(mark: u8) -> Option<Why> {
        Why::ALL.into_iter().find(|why| *why as u8 == mark)
    }
}

/// How many blocks' last clear a report can name, by
/// `block % CLEARED_SLOTS`: 8,192 slots of one word — the shape [`PUT`] has,
/// with a mark rather than a count in each.
///
/// One word a slot holds the block and the site, so a block that finds
/// another's mark there is reported unknown and never with that block's
/// reason: a count may alias, an attribution may not.
pub(crate) const CLEARED_SLOTS: usize = 1 << 13;

/// The last clear recorded at each block, by `block % CLEARED_SLOTS`:
/// `(block << 8) | why`, one relaxed store from the clear site.
///
/// Read for the verifier's line only, with no lock: the guards' own record of
/// a block is a non-atomic member of a shard's state, and taking that shard's
/// lock under a copy's notes is the one thing a refresh holding them must not
/// do (`docs/knowledge-base/t021-dirty-index-decision.md` 7.1). No ordering is
/// derived from this store and none is needed — the block is in the word, so
/// an old, delayed or overwritten mark is answered as another block's or as
/// none rather than as a reason.
static CLEARED: [std::sync::atomic::AtomicU64; CLEARED_SLOTS] = [const { std::sync::atomic::AtomicU64::new(0) }; CLEARED_SLOTS];

/// [`PUBLISHED`]'s bit of `block` is cleared, at the site `why` names.
///
/// Every place that stops trusting a block's bit clears it through here — a
/// give-back, a fault's open, a landing beside, a remap, a booking — so that a
/// block's last lapse is attributed to the site that made it. The clear is
/// [`Bits::clear`]'s, unchanged: the same `SeqCst` `fetch_and` on the same
/// piece, in the same place in each site's own order, under the lock that site
/// already holds (and, for [`put_beside`], none). The mark beside it is one
/// relaxed store and takes no lock either.
fn unpublish(block: usize, why: Why) {
    PUBLISHED.clear(block);
    CLEARED[block % CLEARED_SLOTS].store(((block as u64) << 8) | why as u64, std::sync::atomic::Ordering::Relaxed);
}

/// The blocks read-only by our hand, or about to be: set under the guards'
/// lock ahead of the protection, cleared under it when the block is open
/// again. Who finds none set has no guard to open and need not wait for the
/// lock ([`writing`]): some 700 pieces a frame are landed in memory that is
/// no view.
static PROTECTED: Bits = Bits::new();

/// The blocks a `set_read_only` call is in flight over: set for the span of
/// the call just before Windows is asked for it, and cleared once it has
/// answered. A title's write that opens one of them in between leaves the
/// block read-only with no bit or entry of ours when the call lands
/// (`Guards::desynced`) — the one state the handler's fallback is for.
static IN_FLIGHT: Bits = Bits::new();

/// The blocks guarded together with the other views of their page
/// (`Guards::aliased`: set and cleared with it, under that block's shard's
/// lock). What a range of blocks with any of them set is asked of before it
/// is opened ([`open_fault`]) or unguarded ([`views_mapped`]): the views of
/// the page are other shards' state, so the step over them
/// ([`ViewsStep`]) is taken for exactly these. Over the blocks of a range it
/// is a few words, where the census of views would be a look at every page.
static ALIASED: Bits = Bits::new();

/// `block` is guarded together with the other views of its page: `g`'s set
/// and [`ALIASED`] in one step, under that state's lock.
fn alias_noted(g: &mut Guards, block: usize) {
    g.aliased.insert(block);
    ALIASED.set(block);
}

/// Not guarded together with them any more: both in one step, as
/// [`alias_noted`].
fn alias_forgotten(g: &mut Guards, block: usize) {
    g.aliased.remove(block);
    ALIASED.clear(block);
}

/// The blocks the title's bytes were put in beside their guards
/// ([`put_beside`]) and that no asking has told as written since. Such a
/// block is as it was else: read-only, clean, and an asking that finds its
/// bit here takes the bit and tells it as written.
///
/// The bit is set when the bytes are in, at every view of the page, and
/// [`PUBLISHED`]'s is cleared after that. So an asking either finds the bit
/// or came before the title's thread went on from its write; and who takes
/// the bit reads the bytes after.
static BESIDE: Bits = Bits::new();

/// How much was put into a block beside its guard since it was last told as
/// written (`crate::titlewrite::MOST`), by a few bits of its number.
static PUT: [std::sync::atomic::AtomicU32; 1 << 13] = [const { std::sync::atomic::AtomicU32::new(0) }; 1 << 13];

fn put_count(block: usize) -> &'static std::sync::atomic::AtomicU32 {
    &PUT[block % PUT.len()]
}

/// Whether [`put_beside`] put it there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Beside {
    Done,
    /// The block has had its share.
    Full,
    /// Not guarded, or there is no other way to its page, or the runtime is
    /// changing a mapping.
    Cannot,
}

/// Whether a block of `[at, at + len)` is (or is about to be) read-only by
/// our hand. `len` is not 0.
#[inline]
pub(crate) fn guards_any(at: usize, len: usize) -> bool {
    PROTECTED.any(at / BLOCK, (at.saturating_add(len) - 1) / BLOCK + 1)
}

/// The title's bytes for a guarded block, put in by `put` at our own view of
/// the same page: it is given what to add to an address of the block (as by
/// `wrapping_add`). `weight`: how much of the block's share it is.
pub(crate) fn put_beside(block: usize, weight: u32, put: impl FnOnce(usize)) -> Beside {
    use std::sync::atomic::Ordering::Relaxed;
    if !light() || !view_guard() || !PROTECTED.any(block, block + 1) {
        return Beside::Cannot;
    }
    let count = put_count(block);
    if count.load(Relaxed) + weight > crate::titlewrite::MOST {
        return Beside::Full;
    }
    // No mapping changes until all is told: a view of the page that came
    // after the look at them would not be.
    let Some(_reading) = title_memory_reading_now() else {
        return Beside::Cannot;
    };
    let Some((page, shown)) = crate::inplace::beside_page(block * BLOCK) else {
        return Beside::Cannot;
    };
    put(page.wrapping_sub(block * BLOCK));
    count.fetch_add(weight, Relaxed);
    for view in shown.iter().filter(|&&view| view != 0) {
        BESIDE.set(view / BLOCK);
    }
    for view in shown.iter().filter(|&&view| view != 0) {
        unpublish(view / BLOCK, Why::Beside);
    }
    Beside::Done
}

/// A faulting store of the title's leaves `block` as it is: whether it may be
/// left out (until that has been so often, since the block was taken, that
/// the faults cost more than opening it).
pub(crate) fn nothing_put(block: usize) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let count = put_count(block);
    count.load(Relaxed) < crate::titlewrite::MOST && count.fetch_add(1, Relaxed) < crate::titlewrite::MOST
}

/// The title is about to write block by block around `at`: as by a fault.
pub(crate) fn opened_for_writing(at: usize) {
    if open(at, at + 1) != 0 {
        guards_at(at).opened(at / BLOCK);
    }
}

/// An asking made blocks of `pages` clean and noted them in the journal.
fn publish(pages: &[usize]) {
    for (shard, blocks) in by_shard(pages.to_vec()) {
        let g = Guards::lock(shard);
        for block in blocks {
            if g.clean.contains(block) || g.held.contains(block) {
                PUBLISHED.set(block);
                // (Put there since: whoever did clears the bit after this is
                // set, or its own bit is found here.)
                if BESIDE.any(block, block + 1) {
                    unpublish(block, Why::PublishBeside);
                }
            }
        }
    }
}

/// Whether placeholders are known for what they are (`VICTORY_KNOWN_HOLES=0`:
/// every hole is looked at at every asking, as before).
///
/// Most ranges asked about have holes, reservations the title maps its pages
/// into as it streams (231,000 regions, 1,125 of a frame's 1,530 asked view
/// ranges, run next1-1). Such a range was never known whole: each asking put
/// a question to Windows for each of its holes, under the guards' lock, and
/// 111 ms a frame of all threads' time went into waiting for that lock.
fn known_holes() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_KNOWN_HOLES").is_none_or(|v| v != "0") && light())
}

/// The host does not answer [`placeholder`]'s question (Wine).
static PLACEHOLDERS_UNKNOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `block` lies in a placeholder: a reservation in which pages come
/// to be only by mapping a view (or an allocation) in its place, which an
/// ordinary commit cannot do.
fn placeholder(block: usize) -> bool {
    /// `MEMORY_REGION_INFORMATION` (ntddk).
    #[repr(C)]
    #[derive(Default)]
    struct Region {
        allocation_base: usize,
        allocation_protect: u32,
        region_type: u32,
        region_size: usize,
        commit_size: usize,
        partition_id: usize,
        node_preference: usize,
    }
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtQueryVirtualMemory(
            process: *mut std::ffi::c_void,
            at: *const std::ffi::c_void,
            class: u32,
            out: *mut std::ffi::c_void,
            len: usize,
            returned: *mut usize,
        ) -> i32;
    }
    // (Class 3 answers with the kind of memory in that word, not the flags.)
    const MEMORY_REGION_INFORMATION_EX: u32 = 7;
    const PLACEHOLDER_RESERVATION: u32 = 1 << 8;
    const STATUS_INVALID_INFO_CLASS: i32 = 0xC000_0003_u32 as i32;
    // (Under Wine, a reservation that stands for one: the GPU side knows it
    // by [`title_view_space`] and its pieces.)
    if in_view_space(block * BLOCK) {
        return true;
    }
    // A host that does not know the class (Wine) is not asked again: there
    // the runtime's word stands in ([`told_hole_end`]).
    if PLACEHOLDERS_UNKNOWN.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let mut region = Region::default();
    // SAFETY: the answer's room and its size.
    let status = unsafe {
        NtQueryVirtualMemory(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            (block * BLOCK) as *const _,
            MEMORY_REGION_INFORMATION_EX,
            (&raw mut region).cast(),
            size_of::<Region>(),
            std::ptr::null_mut(),
        )
    };
    if status == STATUS_INVALID_INFO_CLASS {
        PLACEHOLDERS_UNKNOWN.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    status >= 0 && region.region_type & PLACEHOLDER_RESERVATION != 0
}

/// The runtime gave the title memory at `[at, at + len)`, allocated or
/// committed: what was known of holes there is asked again.
pub fn title_memory_allocated(at: usize, len: usize) {
    // No hole of a placeholder reservation any more ([`ARENAS`]).
    arenas_cut(at, at.saturating_add(len));
    if len == 0 || !known_holes() {
        return;
    }
    for (shard, from, to) in segments(at / BLOCK, at.saturating_add(len).div_ceil(BLOCK)) {
        let mut g = Guards::lock(shard);
        let blocks: Vec<usize> = g.held.range(from..to).collect();
        for block in blocks {
            g.held.remove(block);
            unpublish(block, Why::Allocated);
        }
    }
}

/// Once a frame: a hundredth of the known holes are looked at, in case one
/// was filled with nobody telling ([`title_memory_allocated`],
/// [`title_memory_remapped`]), which no title we know does.
pub(crate) fn look_at_holes() {
    const PARTS: usize = 100;
    if !known_holes() {
        return;
    }
    static FROM: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let blocks: Vec<usize> = {
        // (A part of each shard's: the blocks of one are found in its own
        // set, and the scan goes on from the last taken there.)
        let from = FROM.load(std::sync::atomic::Ordering::Relaxed);
        let mut part: Vec<usize> = Vec::new();
        for shard in 0..shard_count() {
            let g = Guards::lock(shard);
            let take = (g.held.len() / PARTS + 1).min(1 << 12);
            part.extend(g.held.range(from..).take(take));
        }
        part.sort_unstable();
        FROM.store(part.last().map_or(0, |b| b + 1), std::sync::atomic::Ordering::Relaxed);
        part
    };
    // Where the holes are known by the runtime's word ([`holes_told`]) each
    // is a region of its own to the host, and a question a system call under
    // the lock its faults wait for: so many a frame, and on from there in
    // the next.
    let mut questions = if PLACEHOLDERS_UNKNOWN.load(std::sync::atomic::Ordering::Relaxed) { 64 } else { usize::MAX };
    let mut until = 0;
    for block in blocks {
        if block >= until {
            if questions == 0 {
                FROM.store(block, std::sync::atomic::Ordering::Relaxed);
                break;
            }
            questions -= 1;
            until = uncommitted_end(block);
            #[cfg(feature = "diagnostics")]
            tally(9, 1);
        }
        if block >= until {
            // (Or unmapped memory was mapped since the part was taken: told
            // already, and forgotten. Re-checked under the lock, as born
            // `a71d324` has it: a concurrent remap+unmap cycle must not lose
            // a fresh placeholder from `held`.)
            let mut g = guards_at(block * BLOCK);
            if g.held.contains(block) && uncommitted_end(block) <= block {
                g.held.remove(block);
                unpublish(block, Why::HoleFilled);
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    tracing::warn!(
                        address = format_args!("{:#x}", block * BLOCK),
                        "a placeholder of the title's was filled with nobody telling (VICTORY_KNOWN_HOLES=0 asks every time)"
                    );
                });
            }
        }
    }
}

/// Whether a block of `[start, end)` is view memory read-only by our hand:
/// the kernel keeps no written pages of it and would refuse an asking.
pub(crate) fn guarded(start: usize, end: usize) -> bool {
    PROTECTED.any(start / BLOCK, end.div_ceil(BLOCK))
}

/// What [`published`] read for one span, on this thread: the words the
/// verifier's decision used, kept so that the report written after the walk
/// names them and not a read made then ([`EpochReport`]).
///
/// One [`published`] call overwrites it, and the walk's is the last before
/// `epoch_compare` on the same thread — a thread-local because only that
/// thread reads it, and no atomic is needed for a report of one span.
#[derive(Clone, Copy)]
struct Words {
    first: usize,
    last: usize,
    light: bool,
    /// The `PUBLISHED` word the read refused on (None: it did not refuse there).
    published: Option<Word>,
    /// The `BESIDE` word, where the read got that far.
    beside: Option<Word>,
}

thread_local! {
    static READ_WORDS: std::cell::Cell<Option<Words>> = const { std::cell::Cell::new(None) };
}

/// Whether nothing of `[start, end)` can have been written since an asking
/// noted it in the journal ([`PUBLISHED`]).
///
/// The words it reads are kept ([`Words`]) for the report of a refusal: the
/// same two loads, in the same order and with the same short-circuits as
/// before, and no read is made again later — by the time a report is written
/// the next asking may have published the span again.
fn published(start: usize, end: usize) -> bool {
    let (first, last) = (start / BLOCK, end.div_ceil(BLOCK));
    // (In this order: who puts something in beside a guard sets the one bit,
    // then clears the other, which an asking that is publishing the block may
    // just be setting.)
    let light = light();
    let mut published = None;
    let mut beside = None;
    let mut answer = false;
    if light {
        let (all, word) = PUBLISHED.all_word(first, last);
        if all {
            let (any, word) = BESIDE.any_word(first, last);
            beside = word;
            answer = !any;
        } else {
            published = word;
        }
    }
    READ_WORDS.with(|words| words.set(Some(Words { first, last, light, published, beside })));
    answer
}

/// Whether a refresh may answer "nothing new" for a span from the journal's
/// summaries alone (`VICTORY_REFRESH_EPOCH=1`; off by default): the 64 MiB
/// regions a span lies in, and its 64 KiB blocks, each with the asking that
/// last noted a write in them ([`Journal::summarise`]).
///
/// Off, every refresh walks its range's pages ([`nothing_new`]); a frame
/// walked 21 GB to find some 90 MB written, 87 % of its entries already
/// known to copy nothing, and the heap's 26 identical refreshes a frame
/// each walked 182 MB. On, one of them walks and the rest ask three regions.
pub(crate) fn epoch() -> bool {
    // (Tests only: the switch as one test asks for it, without the environment
    // or its cached read — `armed_epoch`.)
    #[cfg(test)]
    if let Some(on) = EPOCH_IN_TEST.with(|on| on.get()) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_REFRESH_EPOCH"))
}

#[cfg(test)]
thread_local! {
    /// What [`epoch`] answers on this thread, when a test armed it
    /// ([`armed_epoch`]).
    static EPOCH_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test only: [`epoch`] on for this thread — the summaries answering without
/// the walk, which a run has with `VICTORY_REFRESH_EPOCH=1` and one test of a
/// process cannot ask for through the environment (it is one `OnceLock` for
/// the suite). Cleared when the guard is dropped, so a test that fails before
/// its own clean-up leaves nothing armed for the next test the harness runs on
/// the thread.
#[cfg(test)]
pub(crate) struct ArmedEpoch(());

#[cfg(test)]
impl Drop for ArmedEpoch {
    fn drop(&mut self) {
        EPOCH_IN_TEST.with(|on| on.set(None));
    }
}

/// Test only: [`ArmedEpoch`] armed.
#[cfg(test)]
pub(crate) fn armed_epoch() -> ArmedEpoch {
    EPOCH_IN_TEST.with(|on| on.set(Some(true)));
    ArmedEpoch(())
}

/// Whether the summaries are kept and read at all ([`epoch`], and the
/// verifier below, which is worth nothing without them).
pub(crate) fn summarised() -> bool {
    // (Tests only: what a run has, `VICTORY_REFRESH_EPOCH=1`, without the
    // environment — [`armed_asks`].)
    #[cfg(test)]
    if let Some(on) = SUMMARISED_IN_TEST.with(|on| on.get()) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| epoch() || verifying())
}

/// Whether one span in [`verify_rate`] is answered both from the summary and
/// by the full walk, and the two compared (`VICTORY_EPOCH_VERIFY=1`; off by
/// default). T006's collector is checked the same way and one span in the same
/// rate: its list against the journal's own notes ([`collected_verified`]).
///
/// A disagreement where the summary said "clean" and the walk did not proves
/// the first answer was stale. Since T035, that answer is withheld and the
/// ordinary copy is taken instead of leaving the span stale on the card. The
/// disagreement remains loud and counted: it must be 0 before the summary is
/// defaulted on.
pub(crate) fn verifying() -> bool {
    // (Tests only: the verifier as a test asks for it, without the environment
    // or its cached read — [`armed_verify`].)
    #[cfg(test)]
    if let Some(on) = VERIFYING_IN_TEST.with(|on| on.get()) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_EPOCH_VERIFY"))
}

/// One span in this many is verified (`VICTORY_EPOCH_VERIFY_RATE`, 256
/// unless given): of a frame's 6,553 refresh entries some 25 are walked
/// twice. One verifies every span and every collected refresh — a correctness
/// pass only. Its per-range milliseconds include the raw verification walk and
/// are not the collector's cost; T017's timed arms leave verification unset.
fn verify_rate() -> usize {
    // (Tests only: one span in one, or whatever a test asked for —
    // [`armed_verify`].)
    #[cfg(test)]
    if let Some(rate) = VERIFY_RATE_IN_TEST.with(|rate| rate.get()) {
        return rate;
    }
    static RATE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *RATE.get_or_init(|| {
        std::env::var("VICTORY_EPOCH_VERIFY_RATE")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(256)
    })
}

// Test only: what [`verifying`] and [`verify_rate`] answer on this thread, and
// the page a test says [`Journal::written_since`]'s collector missed, when a
// test armed them ([`armed_verify`]).
#[cfg(test)]
thread_local! {
    static VERIFYING_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static VERIFY_RATE_IN_TEST: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static DROPPED_IN_TEST: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Test only: the verifier on for this thread, one span in `rate` sampled, and
/// `dropped` — a page [`Journal::written_since`] is to leave out of its answer,
/// the fault a verifier is there to catch — all cleared when the guard is
/// dropped, so a test that fails before its own clean-up leaves nothing armed
/// for the next test the harness runs on the thread.
#[cfg(test)]
pub(crate) struct ArmedVerify(());

#[cfg(test)]
impl Drop for ArmedVerify {
    fn drop(&mut self) {
        VERIFYING_IN_TEST.with(|on| on.set(None));
        VERIFY_RATE_IN_TEST.with(|rate| rate.set(None));
        DROPPED_IN_TEST.with(|page| page.set(None));
    }
}

/// Test only: [`ArmedVerify`] armed — [`verifying`] on, [`verify_rate`] `rate`
/// (1: every span), and `dropped` a candidate page the collector is to miss
/// (`None`: a collector whole).
#[cfg(test)]
pub(crate) fn armed_verify(rate: usize, dropped: Option<usize>) -> ArmedVerify {
    VERIFYING_IN_TEST.with(|on| on.set(Some(true)));
    VERIFY_RATE_IN_TEST.with(|r| r.set(Some(rate.max(1))));
    DROPPED_IN_TEST.with(|page| page.set(dropped));
    ArmedVerify(())
}

/// Since the last line: spans an answer said nothing was written of, their
/// bytes, verifications of whole spans and the bytes they walked, disagreements
/// this line and since the start (an answer was withheld because the span
/// stopped being provably clean between the two reads: a note the journal had —
/// `class=note` on the line — or a lapse of the premise, the bits refusing with
/// no note anywhere: a block that stopped being published, or one that landed
/// beside its guard and is still published — `class=premise`; found by the
/// whole-span verifier, or by the collection one short of the journal's own
/// notes), the misses (an answer said more was written than the journal had: no
/// harm, no win), and — apart from the whole-span counts, so one span checked
/// twice is not counted twice — the refreshes whose collection was verified and
/// the bytes they covered.
static EPOCH: [std::sync::atomic::AtomicU64; 10] = [const { std::sync::atomic::AtomicU64::new(0) }; 10];

/// [`untouched_since`]'s answer for `[start, end)` at asking `since`: whether
/// nothing of it was written since the copy took it.
///
/// The summary alone never answers: every block of the span must be
/// published ([`PUBLISHED`]: read-only by our hand, not written since, so a
/// write would have faulted and been noted), and no region or block of it may
/// have had a write noted after `since`. So a write the kernel or the title
/// made is either a note (the summaries see it) or a fault (the block stops
/// being published): what is left is clean (R1). `false` if either summary
/// does not reach the span, which it never does while the summaries are not
/// kept ([`summarised`]).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn untouched_since(start: usize, end: usize, since: u64) -> bool {
    untouched_in(&journal(), start, end, since)
}

/// [`untouched_since`] with the journal already held for reading ([`Read`]).
fn untouched_in(j: &Journal, start: usize, end: usize, since: u64) -> bool {
    if since == 0 || start >= end {
        return false;
    }
    // The journal's summaries first and the published bits after, though
    // both must hold: a span one of whose regions, pieces or blocks had a
    // write noted is answered without the bits being read at all, and those
    // are the spans a frame walks (`published` reads a word a 64 blocks, but
    // over the whole span: 92 loads of a 182 MB envelope).
    if !j.untouched(start, end, since) {
        return false;
    }
    published(start, end)
}

/// A span was answered from the summary: counted for the epoch line.
pub(crate) fn epoch_answered(bytes: u64) {
    EPOCH[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    EPOCH[1].fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    /// A note a test has the refresh make between its clean read and its
    /// second opinion, once ([`arm_window_note`]): the window a title write,
    /// a guard take or a `publish()` falls in, and the one run92's whole-span
    /// disagreement was made in.
    static WINDOW_NOTE_IN_TEST: std::cell::Cell<Option<(usize, u64)>> = const { std::cell::Cell::new(None) };
}

/// Test only: a note `Shadow::epoch_clean_at` is to make between its clean
/// read and its second opinion — the write in the verifier's window, made by
/// [`Journal::note`] under the journal's own lock, so the second opinion sees
/// exactly what a write of the title's would leave. Cleared when the guard is
/// dropped. Arm this only through `Shadow::epoch_clean_at_in_test` (`held:
/// None`): a caller already holding the copy's notes must not take the journal's
/// write lock here, which would invert the production lock order.
#[cfg(test)]
pub(crate) struct ArmedWindow(());

#[cfg(test)]
impl Drop for ArmedWindow {
    fn drop(&mut self) {
        WINDOW_NOTE_IN_TEST.with(|note| note.set(None));
    }
}

/// Test only: [`ArmedWindow`] armed at `page`, noted at asking `at`.
#[cfg(test)]
pub(crate) fn arm_window_note(page: usize, at: u64) -> ArmedWindow {
    WINDOW_NOTE_IN_TEST.with(|note| note.set(Some((page, at))));
    ArmedWindow(())
}

/// Test only: the note [`arm_window_note`] armed, made now and disarmed:
/// `Shadow::epoch_clean_at` calls this between the answer it computed and the
/// second opinion that checks it. No production path makes a note here.
#[cfg(test)]
pub(crate) fn window_note_in_test() {
    let Some((page, at)) = WINDOW_NOTE_IN_TEST.with(|note| note.take()) else {
        return;
    };
    journal_mut().note(page, WHOLE, at);
}

#[cfg(test)]
thread_local! {
    /// A clear a test has the refresh make between its clean read and its
    /// second opinion, once ([`arm_window_clear`], [`arm_window_beside`]): the
    /// block, and the site — `None` for a landing beside, which sets
    /// [`BESIDE`] and then clears the bit.
    static WINDOW_CLEAR_IN_TEST: std::cell::Cell<Option<(usize, Option<Why>)>> = const { std::cell::Cell::new(None) };
    /// A republish a test has made between the second opinion's walk and the
    /// comparison that reports it, once ([`arm_window_republish`]).
    static WINDOW_REPUBLISH_IN_TEST: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) struct ArmedWindowClear(());

#[cfg(test)]
impl Drop for ArmedWindowClear {
    fn drop(&mut self) {
        WINDOW_CLEAR_IN_TEST.with(|arm| arm.set(None));
    }
}

/// Test only: a clear of `block` in `Shadow::epoch_clean_at`'s window, at the
/// site `why` names, once — what a give-back, a fault's open or a booking does
/// to a block's bit.
///
/// A `PUBLISHED.clear` takes no lock, so unlike [`arm_window_note`] this may be
/// armed on the path that already holds the copy's notes (`held: Some`) — the
/// path a refresh's own walk reads them on. It must not inherit that seam's
/// `held.is_none()` guard, which exists only because a note takes the
/// journal's write lock.
#[cfg(test)]
pub(crate) fn arm_window_clear(block: usize, why: Why) -> ArmedWindowClear {
    WINDOW_CLEAR_IN_TEST.with(|arm| arm.set(Some((block, Some(why)))));
    ArmedWindowClear(())
}

/// Test only: [`BESIDE`] set at `block` in the same window, once, and nothing
/// else — the state [`put_beside`] passes through between setting the bit and
/// clearing `PUBLISHED` for the views, and the one `publish` can be caught in
/// (its comment: whoever clears does so after the bit is set). It is the only
/// state in which `published()`'s short-circuit reaches the `BESIDE` word, so
/// it is the only way a test can see that leg refuse; an ordinary landing
/// clears `PUBLISHED` too and refuses on that leg, which T2 already covers.
#[cfg(test)]
pub(crate) fn arm_window_beside(block: usize) -> ArmedWindowClear {
    WINDOW_CLEAR_IN_TEST.with(|arm| arm.set(Some((block, None))));
    ArmedWindowClear(())
}

/// Test only: the clear [`arm_window_clear`] or the landing [`arm_window_beside`]
/// armed, made now and disarmed. No production path makes either here.
#[cfg(test)]
pub(crate) fn window_clear_in_test() {
    let Some((block, why)) = WINDOW_CLEAR_IN_TEST.with(|arm| arm.take()) else {
        return;
    };
    match why {
        Some(why) => unpublish(block, why),
        None => BESIDE.set(block),
    }
}

#[cfg(test)]
pub(crate) struct ArmedWindowRepublish(());

#[cfg(test)]
impl Drop for ArmedWindowRepublish {
    fn drop(&mut self) {
        WINDOW_REPUBLISH_IN_TEST.with(|arm| arm.set(None));
    }
}

/// Test only: `PUBLISHED.set(block)` between the second opinion's walk and the
/// comparison that follows it, once — what the next asking's [`publish`] does
/// to a span. A report that reads the bits again instead of reporting the words
/// its own decision read cannot survive this; one that keeps them is unaffected.
#[cfg(test)]
pub(crate) fn arm_window_republish(block: usize) -> ArmedWindowRepublish {
    WINDOW_REPUBLISH_IN_TEST.with(|arm| arm.set(Some(block)));
    ArmedWindowRepublish(())
}

/// Test only: the republish [`arm_window_republish`] armed, made now and
/// disarmed.
#[cfg(test)]
pub(crate) fn window_republish_in_test() {
    let Some(block) = WINDOW_REPUBLISH_IN_TEST.with(|arm| arm.take()) else {
        return;
    };
    PUBLISHED.set(block);
}

/// Whether this span is one of the sampled ones ([`verify_rate`]): a hash of
/// its address and length, so the sample is spread over the frame's spans
/// and the same span is not always taken.
pub(crate) fn epoch_sample(start: usize, end: usize) -> bool {
    if !verifying() {
        return false;
    }
    let n = start.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (end.rotate_left(17)).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    (n >> 24) as usize % verify_rate() == 0
}

/// Which of the two classes a refusal falls in: a note the journal made after
/// the copy took the span (run92's), or a lapse of the answer's premise — the
/// bits refused with no note anywhere: a block that stopped being published, or
/// one that landed beside its guard and is still published (run96's). The leg
/// is not in this name; the report's `published`/`beside`/`unpublished` fields
/// say which it was.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    Note,
    Premise,
}

impl Class {
    /// The class's name in a report (`class=premise`).
    fn name(self) -> &'static str {
        match self {
            Class::Note => "note",
            Class::Premise => "premise",
        }
    }
}

/// One [`Bits`] word as a read of it found it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Word {
    /// Which word of the bits it is (`block / 64`).
    pub index: usize,
    pub bits: u64,
}

/// The last clear recorded at a block ([`CLEARED_SLOTS`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LastClear {
    /// No clear has marked it.
    None,
    /// The slot holds another block's mark: this block's is unknown.
    Unknown,
    /// The site that last cleared it.
    By(Why),
}

impl LastClear {
    /// Its name in a report: the site's, or `unknown`, or `none`.
    fn name(self) -> &'static str {
        match self {
            LastClear::None => "none",
            LastClear::Unknown => "unknown",
            LastClear::By(why) => why.name(),
        }
    }
}

/// The provenance of one `clean && !walk` refusal: what the loud line says
/// beside `page` and `written_at`, and what a test of it reads.
///
/// The words are the ones the decision read (`nothing_new_in`'s `published()`),
/// not a read made when the report is written. Between the walk and the report
/// the next asking may publish the span again ([`publish`]), and a report that
/// read the bits a second time would sometimes say nothing was wrong about a
/// block that refused the walk. `beside` is `None` where the decision's
/// short-circuit never reached it — `published()` asks `PUBLISHED` first and
/// `BESIDE` only if that answered yes — and the report says so rather than
/// pretending the word was read.
///
/// `read_at`/`window` are the note window's measure (T040): the asking counter
/// as the clean answer was computed ([`asking_now`]), and the askings between
/// that and the note — so a `class=note` line says whether it was the very next
/// asking (`window=1`, the reader lost the journal's hand-off once) or a reader
/// delayed across other threads' writing sections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EpochReport {
    pub class: Class,
    /// The span's blocks: `first..last`.
    pub first: usize,
    pub last: usize,
    /// `light()` as the decision read it. False: neither word was read.
    pub light: bool,
    /// The `PUBLISHED` word the walk refused on (None: it did not refuse there,
    /// or did not get that far).
    pub published: Option<Word>,
    /// The `BESIDE` word, when the decision reached it.
    pub beside: Option<Word>,
    /// The blocks of the word the walk refused on that have no `PUBLISHED` bit
    /// (empty where the walk did not refuse there: there is no failing word to
    /// read them from). For a span of more than one word, only that word's
    /// blocks — the first word that was not all set.
    pub unpublished: Vec<usize>,
    /// The blocks of the `BESIDE` word it read that have a bit set (empty where
    /// the decision's short-circuit never read it).
    pub beside_blocks: Vec<usize>,
    /// The one block to name, when exactly one block of the word it read failed
    /// the predicate — on either leg: `unpublished` and `beside_blocks`
    /// together. (A span wider than one word reports the first failing word
    /// only, so a later word's blocks are not named.)
    pub block: Option<usize>,
    /// The last clear recorded at `block`, where one is named. It is the cause
    /// only when the walk refused on `PUBLISHED`: a `BESIDE` leg refusal names
    /// a block whose bit is still set, so its last clear is an older event and
    /// the line says so by printing `beside_at_walk` beside it. (A clear of the
    /// same block between the window and the line overwrites the slot, so this
    /// is the last one recorded, not necessarily the one in the window.)
    pub clear: LastClear,
    /// The asking counter as it stood immediately after the clean answer was
    /// computed ([`asking_now`], one relaxed load, taken there and carried here).
    /// `Some` on every refusal this comparison reports: it is not the range's
    /// take (`since`), which can be arbitrarily older than the answer.
    pub read_at: Option<u64>,
    /// How wide the two-read window was, in askings: the note's asking less
    /// `read_at` ([`window_of`]). `Some` only where both are known — a named
    /// note and a captured counter — so a `class=premise` line, which has no
    /// note to measure from, carries `None` and prints `window=none`.
    /// `window == 1` is the narrowest window there is: the note was the very
    /// next asking, and the reader lost the journal's hand-off once; a larger
    /// one is a reader delayed across other threads' writing sections
    /// (run98 §6.2).
    pub window: Option<u64>,
}

/// [`EpochReport::window`] from the note the comparison found and the asking
/// counter it captured after the clean answer: `written_at - read_at`, or
/// `None` where either is missing or the note's asking is not after the
/// counter's (a note the read already held cannot make a window — it is the
/// agreeing pair, not a refusal).
fn window_of(note: Option<(usize, u64)>, read_at: Option<u64>) -> Option<u64> {
    let (_, written_at) = note?;
    written_at.checked_sub(read_at?)
}

/// The last site that cleared `block`'s [`PUBLISHED`] bit, as far as the marker
/// can say: [`LastClear::None`] if no clear has marked the block,
/// [`LastClear::Unknown`] if the slot holds another block's mark, and
/// [`LastClear::By`] otherwise. Lock-free, and the caller's own thread may
/// have written the mark it reads.
pub(crate) fn last_clear(block: usize) -> LastClear {
    let mark = CLEARED[block % CLEARED_SLOTS].load(std::sync::atomic::Ordering::Relaxed);
    if mark == 0 {
        return LastClear::None;
    }
    if (mark >> 8) as usize != block {
        return LastClear::Unknown;
    }
    match Why::from_u8(mark as u8) {
        Some(why) => LastClear::By(why),
        // (A block in the word with no site of the table's in it: no clear of
        // this process wrote that mark.)
        None => LastClear::Unknown,
    }
}

/// Test only: forget the marker at `block`'s slot, so that a fixture can read a
/// block that no clear of *this test* has marked.
///
/// The table is process-global and every test that unguards real memory writes
/// marks into it, so a fixture block's slot (`block % CLEARED_SLOTS`) may hold
/// another test's mark by the time it is read. Zeroing the one slot the fixture
/// uses changes nothing a production path reads: no clear makes a zero mark,
/// and `last_clear` answers it as [`LastClear::None`] either way.
#[cfg(test)]
pub(crate) fn forget_clear(block: usize) {
    CLEARED[block % CLEARED_SLOTS].store(0, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    /// The report the last refusal on this thread made ([`epoch_compare`]), for
    /// a test of it.
    static LAST_REPORT: std::cell::RefCell<Option<EpochReport>> = const { std::cell::RefCell::new(None) };
}

/// Test only: the [`EpochReport`] the last `clean && !walk` comparison on this
/// thread made.
#[cfg(test)]
pub(crate) fn epoch_report_in_test() -> Option<EpochReport> {
    LAST_REPORT.with(|report| report.borrow().clone())
}

/// The blocks of `[first, last)` that lie in `word` and whose bit is `set`.
fn blocks_of(first: usize, last: usize, word: Word, set: bool) -> Vec<usize> {
    let lo = first.max(word.index * 64);
    let hi = last.min((word.index + 1) * 64);
    let want = u64::from(set);
    (lo..hi).filter(|&block| (word.bits >> (block % 64)) & 1 == want).collect()
}

/// The report of one `clean && !walk` refusal: the words its decision read
/// (taken from [`Words`], and never read again), the blocks of the span those
/// words say failed, the one block to name, the last clear recorded at it, the
/// class the journal's own note — or its absence — gives the event, and the
/// asking counter the clean answer was computed at (`read_at`) with the width of
/// the window that follows from it.
fn epoch_report(start: usize, end: usize, note: Option<(usize, u64)>, read_at: u64) -> EpochReport {
    let (first, last) = (start / BLOCK, end.div_ceil(BLOCK));
    // (The capture of this span, or none: a capture of another span is not this
    // report's evidence. `light` is the switch as it stands, which one
    // `OnceLock` fixes for the run.)
    let (light, published, beside) = match READ_WORDS.with(|words| words.take()) {
        Some(words) if words.first == first && words.last == last => (words.light, words.published, words.beside),
        _ => (light(), None, None),
    };
    let unpublished = published.map_or_else(Vec::new, |word| blocks_of(first, last, word, false));
    let beside_blocks = beside.map_or_else(Vec::new, |word| blocks_of(first, last, word, true));
    let block = match (unpublished.as_slice(), beside_blocks.as_slice()) {
        ([one], []) | ([], [one]) => Some(*one),
        _ => None,
    };
    // (The counter the clean answer was computed at, as `epoch_clean_at` took it:
    // one relaxed load, before this comparison's own work. `window` is the one
    // thing derived from it, and only where the journal gave a note to measure
    // to.)
    let read_at = Some(read_at);
    EpochReport {
        class: match note {
            Some(_) => Class::Note,
            None => Class::Premise,
        },
        first,
        last,
        light,
        published,
        beside,
        unpublished,
        beside_blocks,
        block,
        clear: block.map_or(LastClear::None, last_clear),
        read_at,
        window: window_of(note, read_at),
    }
}

/// The span `[start, end)` of copy `id` was answered `clean` by the summary
/// and `walk` by the full [`nothing_new`]: compared, counted, and said loudly
/// if the summary answered clean and the walk did not.
///
/// The line names the class of the refusal — a note in the journal
/// (`class=note`) or a lapse of the premise with no note anywhere
/// (`class=premise`) — the block that failed, the last clear the marker
/// recorded there, and how wide the two-read window was (`read_at`, the counter
/// the clean answer was computed at, and `window`, the note's asking less it);
/// the words it names are the ones the walk read ([`epoch_report`]), never a
/// read of its own.
pub(crate) fn epoch_compare(start: usize, end: usize, since: u64, read_at: u64, clean: bool, walk: bool, id: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    EPOCH[2].fetch_add(1, Relaxed);
    EPOCH[3].fetch_add((end - start) as u64, Relaxed);
    if clean && !walk {
        EPOCH[4].fetch_add(1, Relaxed);
        let all = EPOCH[6].fetch_add(1, Relaxed) + 1;
        // Loudly: every one of the first 64, then one in a power of two.
        // (Tests: every one, so a test's report does not depend on how many
        // the suite has counted before it.)
        if all <= 64 || all.is_power_of_two() || cfg!(test) {
            // (One read of the journal, the one this line has always made: the
            // note it finds, or none. `written_at = 0` is neither a page nor a
            // time — askings start at 1 — so a report of `class=premise` says
            // the span had no note at all.)
            let note = journal().first_write_after(start, end, since);
            let (page, at) = note.unwrap_or((0, 0));
            let report = epoch_report(start, end, note, read_at);
            let block = report
                .block
                .map_or_else(|| "none".to_string(), |block| format!("{:#x}", block * BLOCK));
            let published_at_walk = match report.published {
                Some(word) => format!("{:#x}@{:#x}", word.bits, word.index),
                None => "none".to_string(),
            };
            let beside_at_walk = match report.beside {
                Some(word) => format!("{:#x}@{:#x}", word.bits, word.index),
                None => "not-read".to_string(),
            };
            // (The note's asking less the counter's: the askings the reader let
            // through. `none` where there is no note to measure to — a premise
            // lapse — because a zero would read as a window of no askings.)
            let window = report
                .window
                .map_or_else(|| "none".to_string(), |askings| askings.to_string());
            tracing::error!(
                id,
                span = format_args!("{start:#x}..{end:#x}"),
                since,
                page = format_args!("{:#x}", page * PAGE),
                written_at = at,
                read_at,
                window = window.as_str(),
                class = report.class.name(),
                block = block.as_str(),
                blocks = report.last - report.first,
                unpublished = report.unpublished.len(),
                beside = report.beside_blocks.len(),
                published_at_walk = published_at_walk.as_str(),
                beside_at_walk = beside_at_walk.as_str(),
                clear = report.clear.name(),
                "a refresh's whole-span answer said nothing was written since the copy took it, and its own walk \
                 disagreed: the clean answer is withheld and the ordinary copy is taken. `class=note` is a note the \
                 journal had (`page`/`written_at`); `class=premise` is no note anywhere — a block that stopped being \
                 published, or one that landed beside its guard and is still published (`published_at_walk` and \
                 `beside_at_walk` say which), which no journal read can explain. The line names that block and the \
                 last clear recorded there. `read_at` is the asking counter as the clean answer was computed and \
                 `window` the askings to the note (`written_at - read_at`): 1 is the very next asking — the reader \
                 lost the journal's hand-off once — and more is a reader delayed across other threads' sections \
                 (VICTORY_EPOCH_VERIFY=1)"
            );
            #[cfg(test)]
            LAST_REPORT.with(|slot| *slot.borrow_mut() = Some(report));
        }
    } else if walk && !clean {
        EPOCH[5].fetch_add(1, Relaxed);
        EPOCH[7].fetch_add(1, Relaxed);
    }
}

/// [`Journal::written_since`]'s answer `collected` for `[first, last)` was
/// checked against the journal's own notes: every page it has written after the
/// copy took it is in the answer. Counted for the epoch line — the collection's
/// own slots, with the whole-span verifier's left alone — and `false` if one is
/// missing: the list the walk would have taken is short, and the journal's whole
/// list is to be answered in its place. Said loudly.
///
/// Read under the guard [`Journal::written_since`] holds, of the same journal it
/// collected from: no second asking (`docs/knowledge-base/t021-dirty-index-decision.md`
/// 7.2).
fn collected_verified(j: &Journal, first: usize, last: usize, taken: &Taken, collected: &[(usize, u64)]) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    EPOCH[8].fetch_add(1, Relaxed);
    EPOCH[9].fetch_add(((last - first) * PAGE) as u64, Relaxed);
    // (The answer is in page order: a page is looked up, not walked for.)
    let missing = j.written.range(first..last).find(|&(&page, &write)| {
        write > taken.cutoff(page) && collected.binary_search_by_key(&page, |&(at, _)| at).is_err()
    });
    if let Some((&page, &write)) = missing {
        EPOCH[4].fetch_add(1, Relaxed);
        let all = EPOCH[6].fetch_add(1, Relaxed) + 1;
        // Loudly: every one of the first 64, then one in a power of two.
        if all <= 64 || all.is_power_of_two() {
            tracing::error!(
                page = format_args!("{:#x}", page * PAGE),
                written_at = write,
                span = format_args!("{:#x}..{:#x}", first * PAGE, last * PAGE),
                "a refresh's journal collection left out a page written after the copy took it, and the walk would have taken the short list: the journal's whole list is answered (VICTORY_EPOCH_VERIFY=1)"
            );
        }
        return false;
    }
    // (A page the answer collected and the copy had already taken: over-
    // collection, which costs a copy and nothing else — the miss counters. Not a
    // state a run makes today: one note raises `written` and `block_last`
    // together, so a page the collector keeps has `written[page]` and
    // `block_last[page]` equal and both above the cutoff. Kept as the guard for
    // the day a filter weighs one without the other.)
    if collected.iter().any(|&(page, write)| write <= taken.cutoff(page)) {
        EPOCH[5].fetch_add(1, Relaxed);
        EPOCH[7].fetch_add(1, Relaxed);
    }
    true
}

/// [`EPOCH`], taken, for the log, per frame: what the summaries answered,
/// what was verified, and the disagreements (this line, and since the
/// start).
#[cfg(feature = "diagnostics")]
pub(crate) fn epoch_line(frames: f64) -> String {
    use std::sync::atomic::Ordering::Relaxed;
    let of = |i: usize| EPOCH[i].swap(0, Relaxed) as f64 / frames;
    let since = [6, 7].map(|i| EPOCH[i].load(Relaxed));
    format!(
        "{:.0} spans answered clean ({:.1} MB), {:.1} whole-span verifications over {:.1} MB, {:.1} \
         collection verifications over {:.1} MB; disagreements {:.1} a frame, {} since the start (an \
         answer withheld: the journal had a note, or a block stopped being published or became beside); \
         misses {:.1} a frame, {} since the start (an answer said more was written than the journal had)",
        of(0),
        of(1) / 1e6,
        of(2),
        of(3) / 1e6,
        of(8),
        of(9) / 1e6,
        of(4),
        since[0],
        of(5),
        since[1]
    )
}

/// What the journal's summaries hold now, for the memory line (R6): the
/// bytes of the regions', the pieces' and the blocks' summaries, and the
/// address space each reaches.
#[cfg(feature = "diagnostics")]
pub(crate) fn epoch_memory() -> [u64; 6] {
    let j = journal();
    [
        (j.region_last.len() * 8) as u64,
        (j.piece_last.len() * 8) as u64,
        (j.block_last.len() * 8) as u64,
        (j.region_last.len() as u64) * REGION as u64,
        (j.piece_last.len() as u64) * PIECE as u64,
        (j.block_last.len() as u64) * PAGE as u64,
    ]
}

/// Since the last frame line: what asking about title memory was. Kernel
/// askings and the KiB they walked; view ranges answered by their bits, by
/// the guards whole clean, and block by block; blocks made read-only; blocks
/// opened by ourselves; nanoseconds waiting for the guards' lock and
/// nanoseconds of changing protections (all threads); questions to Windows
/// about holes; kernel askings refused; nanoseconds in kernel askings; the
/// 4 KiB pages they found written.
#[cfg(feature = "diagnostics")]
static ASKS: [std::sync::atomic::AtomicU64; 13] = [const { std::sync::atomic::AtomicU64::new(0) }; 13];

#[cfg(feature = "diagnostics")]
fn tally(what: usize, n: u64) {
    ASKS[what].fetch_add(n, std::sync::atomic::Ordering::Relaxed);
}

/// [`ASKS`], taken.
#[cfg(feature = "diagnostics")]
pub(crate) fn asks() -> [u64; 13] {
    std::array::from_fn(|i| ASKS[i].swap(0, std::sync::atomic::Ordering::Relaxed))
}

/// A set of blocks, a bit each: a fault, or a look at a range of thousands of
/// blocks, is a few words of it and no walk through a tree of every guarded
/// block there is.
struct Blocks(BTreeMap<usize, Box<[u64; Blocks::WORDS]>>);

impl Blocks {
    /// The words of 4 GiB.
    const WORDS: usize = 1 << 10;
    const IN_PIECE: usize = Blocks::WORDS * 64;

    const fn new() -> Blocks {
        Blocks(BTreeMap::new())
    }

    fn word(&self, word: usize) -> u64 {
        self.0.get(&(word / Blocks::WORDS)).map_or(0, |piece| piece[word % Blocks::WORDS])
    }

    fn contains(&self, block: usize) -> bool {
        self.word(block / 64) >> (block % 64) & 1 != 0
    }

    /// Whether it was not there.
    fn insert(&mut self, block: usize) -> bool {
        let piece = self.0.entry(block / Blocks::IN_PIECE).or_insert_with(|| Box::new([0; Blocks::WORDS]));
        let word = &mut piece[block % Blocks::IN_PIECE / 64];
        let was = *word;
        *word |= 1 << (block % 64);
        was != *word
    }

    /// Whether it was there.
    fn remove(&mut self, block: usize) -> bool {
        let Some(piece) = self.0.get_mut(&(block / Blocks::IN_PIECE)) else {
            return false;
        };
        let word = &mut piece[block % Blocks::IN_PIECE / 64];
        let was = *word;
        *word &= !(1 << (block % 64));
        was != *word
    }

    fn insert_all(&mut self, blocks: std::ops::Range<usize>) {
        for block in blocks {
            self.insert(block);
        }
    }


    /// Those of `range`, in order.
    fn range(&self, range: impl RangeBounds<usize>) -> impl Iterator<Item = usize> + '_ {
        let first = match range.start_bound() {
            Bound::Included(&first) => first,
            Bound::Excluded(&before) => before.saturating_add(1),
            Bound::Unbounded => 0,
        };
        // (Exclusive. No block's number is near the top.)
        let last = match range.end_bound() {
            Bound::Included(&last) => last.saturating_add(1),
            Bound::Excluded(&last) => last,
            Bound::Unbounded => usize::MAX,
        }
        .max(first);
        self.0.range(first / Blocks::IN_PIECE..=last / Blocks::IN_PIECE).flat_map(move |(&piece, words)| {
            let base = piece * Blocks::IN_PIECE;
            let from = first.max(base) - base;
            let to = last.min(base + Blocks::IN_PIECE).saturating_sub(base);
            let words = if from < to { &words[from / 64..to.div_ceil(64)] } else { &[][..] };
            words.iter().enumerate().flat_map(move |(k, &bits)| {
                let at = (from / 64 + k) * 64;
                BitsOf(bits & in_word(at, from, to)).map(move |bit| base + at + bit)
            })
        })
    }

    fn len(&self) -> usize {
        self.0.values().flat_map(|piece| piece.iter()).map(|word| word.count_ones() as usize).sum()
    }
}

/// Of the 64 blocks from `at` on, those in `[from, to)`, a bit each.
fn in_word(at: usize, from: usize, to: usize) -> u64 {
    let low = from.saturating_sub(at).min(64);
    let high = to.saturating_sub(at).min(64);
    if low >= high { 0 } else { (u64::MAX >> (64 - (high - low))) << low }
}

/// The bits of a word that are set, by number.
struct BitsOf(u64);

impl Iterator for BitsOf {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        let bit = (self.0 != 0).then(|| self.0.trailing_zeros() as usize)?;
        self.0 &= self.0 - 1;
        Some(bit)
    }
}

/// Whether a write fault opens the view that was written and leaves the
/// page's other views read-only, not clean any more
/// (`VICTORY_OPEN_ONE_VIEW=0`: opens them all, as before).
///
/// The others were opened (a change of protection each, under the guards'
/// lock, with other faults waiting) and made read-only again when the page
/// was next taken, though the title writes through one of them: 586 faults a
/// frame opened 880 blocks (run faults-1). A write through one left as it was
/// faults, and opens it.
fn open_one_view() -> bool {
    // (Tests only: the switch is read once for the process, and a fixture of
    // the page's other views needs the open to take them — [`seams::arm_open_one_view`].)
    #[cfg(test)]
    if let Some(one) = seams::open_one_view_in_test() {
        return one;
    }
    crate::toggled!("VICTORY_OPEN_ONE_VIEW")
}

/// How long a block the title has just opened by a write is left open by
/// those that take it (`VICTORY_GUARD_REST=<microseconds>`, 3,000 unless
/// given; `0`: not at all, as before).
///
/// 220 of a frame's 586 faults came within 3 ms after a refresh had taken the
/// block and made it read-only, while the title was still writing it, and
/// what a refresh takes is asked about again by the next within a millisecond
/// (run faults-1): made read-only, written, opened, up to a dozen times a
/// frame. A block that rests counts as written at each asking, so nothing is
/// missed; it is read-only at the first asking after its rest, which the
/// title's later writes are seen by.
fn rest() -> std::time::Duration {
    #[cfg(test)]
    {
        REST_IN_TEST.get()
    }
    #[cfg(not(test))]
    {
        static US: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        if !crate::toggled!("VICTORY_GUARD_REST") {
            return std::time::Duration::ZERO;
        }
        let us = *US.get_or_init(|| {
            std::env::var("VICTORY_GUARD_REST").ok().and_then(|v| v.trim().parse().ok()).filter(|us| *us > 1).unwrap_or(3000)
        });
        std::time::Duration::from_micros(us)
    }
}

#[cfg(test)]
thread_local! {
    /// [`rest`], for what this thread asks.
    static REST_IN_TEST: std::cell::Cell<std::time::Duration> = const { std::cell::Cell::new(std::time::Duration::ZERO) };
}

struct Guards {
    /// Blocks we made read-only — or, with `VICTORY_PROTECT_OFFLOCK`, are
    /// making so: one of those is in `protecting` until the call is made and
    /// its answer noted, and is writable until then (a write that comes at it
    /// is the fault handler's, [`open_fault`]).
    protected: Blocks,
    /// Of those, the ones not written since a copy took them.
    clean: Blocks,
    /// Blocks already copied as zeros. While they remain wholly uncommitted,
    /// the copy can skip hundreds of MB of failing kernel reads per world frame.
    absent: Blocks,
    /// Of those, the ones in placeholders ([`known_holes`]).
    held: Blocks,
    /// Blocks that were absent and turned out to be other memory than views
    /// when something was there again: never guarded, copied every time.
    foreign: BTreeSet<usize>,
    /// Blocks (first, past the last) the kernel writes now
    /// ([`kernel_writing`]), and blocks the runtime has unmapped in a change
    /// not yet done ([`title_memory_unmapping`]). Not in the sets above, and
    /// left as they are by [`guard`], which reports them written.
    kernel: Vec<(usize, usize)>,
    changing: Vec<(usize, usize)>,
    /// Blocks whose page is shown at other addresses too and that were made
    /// read-only together with those (which are in it as well): what opens
    /// one opens them all. (A write's range can be huge, `fread`'s, so only
    /// these are looked up.)
    aliased: Blocks,
    /// Blocks whose protection is being asked of Windows with the lock given
    /// back (`VICTORY_PROTECT_OFFLOCK`, [`apply_runs`]), and the claim of the
    /// asking that is asking for it: no other asking protects them or notes
    /// them clean meanwhile. A claim is its holder's to give up (at the one
    /// lock it takes after the call), so one left behind by a path that did
    /// not finish would only cost the block its protection — it would be told
    /// written at each asking, never noted clean — and never a write.
    protecting: std::collections::HashMap<usize, u64, std::hash::BuildHasherDefault<PageHash>>,
    /// Blocks opened by a write fault, and when ([`rest`]).
    opened: std::collections::HashMap<usize, std::time::Instant, std::hash::BuildHasherDefault<PageHash>>,
    /// Read-only blocks with no bit or entry of ours, but with exact recovery
    /// provenance: a title's write took their state while a protection call
    /// was over them ([`IN_FLIGHT`]), a give-back was refused, or a partial
    /// cut left their surviving pages so. Opened by the handler's fallback
    /// (`desynced_block`) only when the current protection and view ownership
    /// agree, and dropped wherever the block is guarded, opened, or forgotten.
    desynced: BTreeSet<usize>,
    /// Blocks a batched span made read-only that no range of its asking's plan
    /// covered: not `protected` (no asking's), not `clean` (no copy took their
    /// bytes), and kept read-only by the span's one call. The batch's own until
    /// a write gives one back ([`covered_fault`]), which notes nothing and
    /// charges nothing: a fault there is foreign, not the title's write to a
    /// copy. Excluded wherever the guards' sets are read as "a copy's"
    /// ([`passed_over`], the plan's `theirs`) and never cleaned by a span.
    /// A [`Blocks`] bit like `protected`'s — read by value, as those are.
    covered: Blocks,
    /// Blocks whose write faults follow one another ([`hot_frames`]).
    heat: std::collections::HashMap<usize, Heat, std::hash::BuildHasherDefault<PageHash>>,
    /// Those of them that are hot, or were and have not been made read-only
    /// since.
    hot_blocks: usize,
}

impl Guards {
    const fn new() -> Guards {
        Guards {
            protected: Blocks::new(),
            clean: Blocks::new(),
            absent: Blocks::new(),
            held: Blocks::new(),
            foreign: BTreeSet::new(),
            kernel: Vec::new(),
            changing: Vec::new(),
            aliased: Blocks::new(),
            protecting: std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::new()),
            opened: std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::new()),
            desynced: BTreeSet::new(),
            covered: Blocks::new(),
            heat: std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::new()),
            hot_blocks: 0,
        }
    }
}

/// How a block's write faults follow one another ([`hot_frames`]).
#[derive(Clone, Copy, Default)]
struct Heat {
    /// The frame of its last fault, or the one it was made read-only in
    /// after being hot.
    last: u64,
    /// Its faults that came no more than a frame after the one before.
    streak: u8,
    /// How often it turned hot again right after cooling: its hot time is
    /// as many times doubled.
    level: u8,
    /// Its faults in the frame `counted`.
    count: u8,
    counted: u64,
    /// Hot, and left open, until this frame; 0 when it is not hot, or was
    /// and has been made read-only since.
    until: u64,
    /// Hot since this frame, with so many faults a frame before that, and
    /// told as written so often since.
    since: u64,
    rate: u8,
    told: u32,
    /// Not hot again before this frame: it was asked about far more often
    /// than it was written ([`HOT_WORTH`]).
    banned: u64,
}

/// The frames a block that keeps being written stays open, counting as
/// written at every asking, before it is made read-only again
/// (`VICTORY_GUARD_HOT=<frames>`; 8 under Wine, where `0` turns it off;
/// elsewhere off unless given).
///
/// A block the title writes frame after frame was made read-only by the
/// refresh that took it and opened again by the fault of the next write, a
/// change of protection each (a system call under the lock of the host's
/// memory tables, and every thread's processor told of it) and a fault
/// through the host's exception dispatch (tens of microseconds of a title
/// thread under Wine, and the guards' lock): 245 to 330 faults and as many
/// blocks made read-only a frame (session av4). [`rest`] spares the cycles
/// that come within 3 ms; a frame is 50 to 75.
///
/// A block is hot after [`HOT_STREAK`] faults that each came no more than a
/// frame after the one before. While it is hot [`guard`] leaves it open and
/// tells it as written at every asking, as it does a block that rests: so no
/// write to it is missed, whenever it comes, and what a copy pays is the
/// block taken again at each of its refreshes. When its frames are over the
/// next asking makes it read-only (and tells it as written once more, the
/// copy reading after that): the title's later writes fault again. One that
/// comes within a frame makes it hot again for twice as long (up to eight
/// times); a block left alone for longer starts over.
///
/// Only for the refreshes of buffers' host copies ([`hot_asker`]), to which
/// a block told as written is 64 KiB read again: a texture is read and
/// hashed whole for it, and a tracked range of descriptors made again, so
/// for those the block is made read-only as before. And only while it is
/// worth it: a block written once a frame and asked about at each of a
/// frame's 37 flushes would be taken 37 times where one fault did; one told
/// as written more than [`HOT_WORTH`] times as often as it faulted before is
/// made read-only at once and not hot again for [`HOT_BAN`] frames.
fn hot_frames() -> u64 {
    static FRAMES: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *FRAMES.get_or_init(|| match std::env::var("VICTORY_GUARD_HOT").ok().as_deref().map(str::trim) {
        Some("0") => 0,
        Some("1") => HOT_FRAMES,
        Some(given) => given.parse().unwrap_or(HOT_FRAMES),
        None if crate::host::on_wine() => HOT_FRAMES,
        None => 0,
    })
}

/// See [`hot_frames`].
const HOT_FRAMES: u64 = 8;
/// The faults in a row that make a block hot.
const HOT_STREAK: u8 = 3;
/// The blocks that are hot at once, at most: each is 64 KiB taken again by
/// every refresh over it.
const HOT_MOST: usize = 1 << 10;
/// How many times a hot block is told as written for each fault it took
/// before, at most: a change of protection and a fault cost some eight
/// times a block read again, and half of that is left as the gain.
const HOT_WORTH: u32 = 4;
/// See [`HOT_WORTH`].
const HOT_BAN: u64 = 512;

thread_local! {
    /// This thread asks for a refresh of a buffer's host copy
    /// ([`hot_asker`]).
    static HOT_ASKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Until it is dropped, what this thread asks is asked for a refresh of a
/// buffer's host copy: hot blocks are left open for it ([`hot_frames`]).
pub(crate) struct HotAsker(bool);

/// See [`HotAsker`].
pub(crate) fn hot_asker() -> HotAsker {
    HotAsker(HOT_ASKER.replace(true))
}

impl Drop for HotAsker {
    fn drop(&mut self) {
        HOT_ASKER.set(self.0);
    }
}

/// `VICTORY_WATCH_RANGE=<base:end>` (both hex, and both inside one 64 KiB
/// block): the write journal's block, kept read-only for the whole run.
///
/// A guarded block is normally let go once the title has written it and left
/// open while it keeps writing ([`Guards::rests`], [`Guards::stays_hot`]). A
/// block this names is not: every store into it faults, each fault is made
/// writable so the store goes on, and the block is made read-only again at
/// the next asking — so every write to it is seen. Each fault is journaled
/// with the time, the thread, the address, and the qword there before and
/// after the block was opened (the title's streaming records are published
/// header-first, and a reader that arrives between the store of a record's
/// pointer and the store that follows it is the crash this names).
fn watched_range() -> Option<(usize, usize)> {
    static RANGE: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
    *RANGE.get_or_init(|| {
        let given = std::env::var("VICTORY_WATCH_RANGE").ok()?;
        let parsed = given.split_once(':').and_then(|(from, to)| {
            let hex = |s: &str| usize::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
            Some((hex(from)?, hex(to)?))
        });
        let Some((from, to)) = parsed else {
            tracing::warn!(range = %given, "VICTORY_WATCH_RANGE: not <base:end> in hex, nothing watched");
            return None;
        };
        if to <= from || from / BLOCK != (to - 1) / BLOCK {
            tracing::warn!(
                range = %given,
                block = BLOCK,
                "VICTORY_WATCH_RANGE: not one block, nothing watched"
            );
            return None;
        }
        tracing::info!(
            from = format_args!("{from:#x}"),
            to = format_args!("{to:#x}"),
            block = from / BLOCK,
            "a block watched: kept read-only, every write fault on it journaled"
        );
        Some((from, to))
    })
}

/// Whether `block` is the watched one ([`watched_range`]).
fn watched(block: usize) -> bool {
    #[cfg(test)]
    if seams::watched_in_test(block) {
        return true;
    }
    watched_range().is_some_and(|(from, _)| from / BLOCK == block)
}

/// Said once: the watched block is not ours to guard at this asking (another
/// view's page, or the kernel's, or a range the runtime is changing), so its
/// stores will not fault and the journal will not see them. A journal with no
/// line on it is otherwise read as "the title never wrote there", which is the
/// wrong conclusion of the two.
fn watched_not_guarded() {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        tracing::warn!(
            "VICTORY_WATCH_RANGE: the watched block is not ours to guard at this asking (another view's, the kernel's, or being changed): its stores are not journaled while that lasts"
        );
    }
}

/// When the run's watch journal started counting microseconds, and the one
/// its last line was written at.
static JOURNAL_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static JOURNAL_LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The qword at `at` — its 8-byte slot, so that the read stays inside one
/// page — if `at` is in the watched block.
fn journal_qword(at: usize) -> Option<u64> {
    if !watched(at / BLOCK) {
        return None;
    }
    let mut bytes = [0u8; 8];
    // SAFETY: a read of title memory through the system, which copies into
    // our buffer and reads nothing through a pointer of ours.
    crate::host::read_into((at & !7) as *const u8, &mut bytes).then(|| u64::from_le_bytes(bytes))
}

/// One line of the journal: a write fault on the watched block at `at`, and
/// the qword there read before the block was opened (`before`).
///
/// The line carries the microseconds since the run started, the thread that
/// faulted, the address, the qword before, and the qword after the block was
/// made writable again. The faulting store has not run yet when this is
/// written (the fault is how it is seen: it runs when the handler returns),
/// so a qword that differs is another thread's write in that window — and
/// the store's own value is the *next* line's `before` at that address,
/// which is what the gap beside it times.
fn journal_write(at: usize, before: Option<u64>) {
    let Some(before) = before else {
        return;
    };
    let started = JOURNAL_START.get_or_init(std::time::Instant::now);
    let us = started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
    let gap = JOURNAL_LAST.swap(us, std::sync::atomic::Ordering::Relaxed);
    let after = journal_qword(at);
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    // SAFETY: asks the system which thread this is; nothing is read through
    // a pointer.
    let thread = unsafe { GetCurrentThreadId() };
    let of = |q: Option<u64>| match q {
        Some(q) => format!("{q:#018x}"),
        None => "unreadable".to_owned(),
    };
    tracing::warn!(
        us,
        thread,
        at = format_args!("{at:#x}"),
        before = %of(Some(before)),
        after = %of(after),
        gap_us = us.saturating_sub(if gap == 0 { us } else { gap }),
        "a write fault on the watched block"
    );
}

impl Guards {
    fn left_alone(&self, block: usize) -> bool {
        // (What a change that is done left in `changing` counts no more:
        // [`changing_now`].)
        let changing: &[(usize, usize)] = if changing_now(shard_of(block)) { &self.changing } else { &[] };
        self.kernel.iter().chain(changing).any(|&(first, last)| (first..last).contains(&block))
    }

    /// Whether `block` is left open for now: the title has just written it,
    /// or keeps writing it ([`hot_frames`]). Never the watched block: its
    /// stores are the journal's, and they are seen by its faults
    /// ([`watched_range`]).
    fn rests(&self, block: usize, rest: std::time::Duration) -> bool {
        if watched(block) {
            return false;
        }
        !rest.is_zero() && self.opened.get(&block).is_some_and(|at| at.elapsed() < rest)
    }

    /// Whether `block`, which is open, is hot and stays open at this asking
    /// of a refresh ([`hot_frames`]): told as written once more. Not if that
    /// has been far more often than it was written ([`HOT_WORTH`]), and not
    /// the watched block: it is made read-only again at every asking, so that
    /// its stores fault and are journaled ([`watched_range`]).
    fn stays_hot(&mut self, block: usize) -> bool {
        if watched(block) || self.heat.is_empty() {
            return false;
        }
        let now = crate::frame::current();
        let Some(heat) = self.heat.get_mut(&block) else {
            return false;
        };
        if heat.until <= now {
            return false;
        }
        heat.told = heat.told.saturating_add(1);
        let frames = (now.saturating_sub(heat.since) + 1).min(1 << 16) as u32;
        // (With the kernel's word a hot block is told as written only when
        // it was: nothing to weigh, [`views_hot`].)
        if !views_hot() && heat.told > HOT_WORTH * u32::from(heat.rate.max(1)) * frames {
            heat.banned = now + HOT_BAN;
            return false;
        }
        true
    }

    /// The kernel says the hot `block` was written: hot for as many frames
    /// again from now, so it stays open for as long as the title writes it.
    fn stays_hot_longer(&mut self, block: usize) {
        let until = crate::frame::current() + hot_frames();
        if let Some(heat) = self.heat.get_mut(&block)
            && heat.until != 0
        {
            heat.until = heat.until.max(until);
        }
    }

    /// `block` is about to be made read-only: if it was hot, it is no more,
    /// and a fault that comes within a frame makes it so again.
    fn cooled(&mut self, block: usize) {
        if !self.heat.is_empty()
            && let Some(heat) = self.heat.get_mut(&block)
            && heat.until != 0
        {
            heat.until = 0;
            heat.last = crate::frame::current();
            self.hot_blocks = self.hot_blocks.saturating_sub(1);
        }
    }

    /// Blocks `[first, last)` show other memory from now on, or none: what
    /// was noted of their faults is of the memory before.
    fn unheated(&mut self, first: usize, last: usize) {
        if self.heat.is_empty() {
            return;
        }
        let before = self.heat.len();
        if last.saturating_sub(first) <= before {
            for block in first..last {
                self.heat.remove(&block);
            }
        } else {
            self.heat.retain(|block, _| !(first..last).contains(block));
        }
        if self.heat.len() != before {
            self.hot_blocks = self.heat.values().filter(|heat| heat.until != 0).count();
        }
    }

    /// A write fault opened `block`.
    fn opened(&mut self, block: usize) {
        const MANY: usize = 1 << 13;
        if self.opened.len() >= MANY {
            self.opened.retain(|_, at| at.elapsed().as_millis() < 50);
            if self.opened.len() >= MANY {
                self.opened.clear();
            }
        }
        put_count(block).store(0, std::sync::atomic::Ordering::Relaxed);
        self.opened.insert(block, std::time::Instant::now());
        self.heated(block);
    }

    /// A write fault opened `block`: whether it is hot from now on
    /// ([`hot_frames`]).
    fn heated(&mut self, block: usize) {
        /// Faults noted at most; and the frames after which one is forgotten.
        const MANY: usize = 1 << 13;
        const LONG: u64 = 256;
        let frames = hot_frames();
        if frames == 0 {
            return;
        }
        let now = crate::frame::current();
        if self.heat.len() >= MANY {
            self.heat.retain(|_, heat| now.saturating_sub(heat.last.max(heat.until)) < LONG || heat.banned > now);
            if self.heat.len() >= MANY {
                // (Those that are open are told as written until they are
                // made read-only, as any open block is.)
                self.heat.clear();
            }
            self.hot_blocks = self.heat.values().filter(|heat| heat.until != 0).count();
        }
        if self.hot_blocks >= HOT_MOST {
            // (Not those whose frames are over and that nothing has asked
            // about since.)
            self.hot_blocks = 0;
            for heat in self.heat.values_mut() {
                if heat.until > now {
                    self.hot_blocks += 1;
                } else {
                    heat.until = 0;
                }
            }
        }
        let hot_now = self.hot_blocks;
        let heat = self.heat.entry(block).or_default();
        if heat.counted == now {
            heat.count = heat.count.saturating_add(1);
        } else {
            (heat.count, heat.counted) = (1, now);
        }
        if now.saturating_sub(heat.last) <= 1 && heat.streak != 0 {
            heat.streak = heat.streak.saturating_add(1);
        } else {
            (heat.streak, heat.level) = (1, 0);
        }
        heat.last = now;
        // (Opened while it was hot, by our own hand for a write of ours and
        // then written by the title: hot as it was.)
        if heat.streak >= HOT_STREAK && heat.until <= now && now >= heat.banned && hot_now < HOT_MOST {
            if heat.until == 0 {
                self.hot_blocks += 1;
            }
            (heat.since, heat.told, heat.rate) = (now, 0, heat.count);
            heat.until = now + (frames << heat.level.min(3));
            heat.level = (heat.level + 1).min(3);
            // One more fault right after it has cooled, and it is hot again.
            heat.streak = HOT_STREAK - 1;
            #[cfg(feature = "diagnostics")]
            more(6, 1);
        }
    }
}

/// The guard state, one shard per hash of the 64 MiB region a block lies in
/// (`VICTORY_GUARDS_SHARDED`: `0` restores the one mutex, as before).
///
/// One mutex over all of it was taken by every asker of a frame — the
/// submitting thread, the beside-refresh's and the four landing threads' —
/// and held across the `VirtualProtect` calls of `guard` and `open`: 265
/// waits and 71.67 ms of thread-time a frame at 13.3 fps (prologue, 7800 XT),
/// 13.6 ms of them changing protections. The sets it holds are all keyed by
/// block, so they split cleanly where [`Blocks`] already splits its words:
/// by region. Nothing is shared between the shards but the atomics below
/// (`PROTECTED`, `BESIDE`, `PUBLISHED`, `ASKED`), which were taken without
/// this lock before.
static GUARDS: [Mutex<Guards>; SHARDS] = [const { Mutex::new(Guards::new()) }; SHARDS];

/// The region the state is sharded by: 64 MiB, the unit the title's heaps
/// and views lie in — and the unit a region's blocks are looked up by.
const SHARD_REGION_BLOCKS: usize = (64 << 20) / BLOCK;

/// Shards: a power of two, so a region's shard is a mask of its hash.
const SHARDS: usize = 1 << SHARD_BITS;

/// See [`SHARDS`].
const SHARD_BITS: usize = 3;

/// Since the last line, for each shard: acquisitions of its lock that had to
/// wait, and the nanoseconds they waited. What the sharded guards' line prints
/// one shard at a time (`lock_waits`), so that a run can read the one mutex's
/// 106 to 125 ms a frame of blocked time against the eight it is spread over
/// (some 15 ms a shard, if the askers are as spread as their heaps).
#[cfg(feature = "diagnostics")]
static SHARD_WAITS: [[std::sync::atomic::AtomicU64; 2]; SHARDS] =
    [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; SHARDS];

/// The sharding in use ([`SHARDS`], which is the default; `VICTORY_GUARDS_SHARDED=0`:
/// one, the mutex of before).
///
/// **Default: eight shards.** The one mutex was the frame's governor: 106 to
/// 125 ms of blocked time a frame over all threads at 70 to 80 ms a frame
/// (some 1.5 threads queued), 295 to 376 µs an acquisition (born-regression
/// dig, run35/run36) — while what it guards is keyed by block and splits where
/// [`Blocks`] already splits its words. At eight shards the serialized guard
/// time is some 15 ms a shard a frame. The multi-view window that kept it off
/// is closed: the views of a page shown at more than one address are taken in
/// one step ([`ViewsStep`], [`cover_here`], [`open_fault`]), so a block is
/// never noted clean while a view of its page is writable, as the one mutex
/// kept from happening. What is safe either way and stays: the runs of one ask
/// are one `VirtualProtect` each, and what Windows is asked about a range is
/// asked with no lock held.
///
/// Read once: which shard a block's state lives in cannot change while any of
/// it is noted. (So not [`crate::toggled!`], which [`crate::ab`] may turn
/// while the title runs.)
fn sharded() -> bool {
    static ON: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        if std::env::var_os("VICTORY_GUARDS_SHARDED").is_some_and(|v| v == "0") { 1 } else { SHARDS }
    }) > 1
}

/// The shards in use.
fn shard_count() -> usize {
    if sharded() { SHARDS } else { 1 }
}

/// [`shard_of`] for a region's index: the spread of one shard of `count`, or
/// none.
///
/// The region is hashed (the multiplier is the usual odd 64-bit one): the
/// title's big heaps lie in a few regions with no order between them
/// (0x6fae0000 is region 27, 0xe22210000 region 56, the 0x101f…/0x106f…
/// ones 64 and 65), so neither address order nor the region itself spreads
/// them; the top bits of the product do.
fn shard_for(region: usize, count: usize) -> usize {
    if count <= 1 {
        return 0;
    }
    let mixed = (region as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (mixed >> (64 - SHARD_BITS)) as usize & (count - 1)
}

/// The shard the state of `block` is in.
fn shard_of(block: usize) -> usize {
    shard_for(block / SHARD_REGION_BLOCKS, shard_count())
}

/// The shards' parts of blocks `[first, last)`, in address order: `(shard,
/// from, past the last)`.
///
/// One lock is held at a time (see [`Held`]): a segment is looked at, its
/// lock given back, and only then the next taken. (Two regions that hash to
/// one shard come as two segments; only the lock is taken twice.)
struct Segments {
    at: usize,
    last: usize,
    shards: usize,
}

impl Iterator for Segments {
    type Item = (usize, usize, usize);
    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.last {
            return None;
        }
        let from = self.at;
        let end = if self.shards == 1 {
            self.last
        } else {
            ((from / SHARD_REGION_BLOCKS + 1) * SHARD_REGION_BLOCKS).min(self.last)
        };
        self.at = end;
        Some((shard_for(from / SHARD_REGION_BLOCKS, self.shards), from, end))
    }
}

/// See [`Segments`], of the shards in use.
fn segments(first: usize, last: usize) -> Segments {
    segments_with(first, last, shard_count())
}

/// See [`Segments`], of `shards` (`1`: one segment for the whole range, as
/// with the one mutex).
fn segments_with(first: usize, last: usize, shards: usize) -> Segments {
    Segments { at: first, last: last.max(first), shards }
}

/// The step in which the views of a page are taken together.
///
/// A block is clean — known by its bit, and its copies skipped — only while
/// every view of its page is read-only, and those views lie in as many shards
/// as their addresses hash to. So what one shard's lock cannot hold in one
/// step is taken here instead: [`cover_here`] makes every view read-only and
/// *then* notes the block clean, [`open_fault`] tells every view written and
/// *then* gives the write access back. Held before the first shard's lock and
/// given back after the last (they are still taken one at a time, so no order
/// between the shards has to be argued for), it is to those two what the one
/// mutex of before was: neither can come between the other's halves.
///
/// Taken for the pages the title shows at more than one address only — the
/// blocks [`ALIASED`] has: a page shown once is guarded, opened and unguarded
/// by its own shard's lock alone. Those are a small part of what a frame
/// guards (the "guards over several views of a page" line counts them), so
/// the step costs the sharding nothing measurable.
///
/// Taken by a thread that already holds it it is nothing (the fault handler
/// runs inside it when a write of our own through a guarded range faults; the
/// handler may not wait for a lock this thread holds): see [`ViewsStep::take`].
static VIEWS_STEP: Mutex<()> = Mutex::new(());

thread_local! {
    /// This thread is in [`VIEWS_STEP`] (see [`ViewsStep::take`]).
    static IN_VIEWS_STEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`VIEWS_STEP`], held; nothing where this thread holds it already.
struct ViewsStep(Option<std::sync::MutexGuard<'static, ()>>);

impl ViewsStep {
    fn take() -> ViewsStep {
        if IN_VIEWS_STEP.try_with(|in_it| in_it.get()).unwrap_or(false) {
            return ViewsStep(None);
        }
        let held = VIEWS_STEP.lock().unwrap_or_else(|e| e.into_inner());
        let _ = IN_VIEWS_STEP.try_with(|in_it| in_it.set(true));
        ViewsStep(Some(held))
    }
}

impl Drop for ViewsStep {
    fn drop(&mut self) {
        if self.0.is_some() {
            let _ = IN_VIEWS_STEP.try_with(|in_it| in_it.set(false));
        }
    }
}

/// [`ViewsStep`], held where some block of `[first, last)` is guarded together
/// with the other views of its page ([`ALIASED`]); nothing where none is.
fn views_step_over(first: usize, last: usize) -> Option<ViewsStep> {
    (view_guard() && ALIASED.any(first, last)).then(ViewsStep::take)
}

thread_local! {
    /// Which shard of [`GUARDS`] this thread holds, if one ([`Held`]).
    static GUARDS_HELD: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// Blocks this thread's own writes faulted in while it held a shard,
    /// how many, and how often one of them faulted again: opened by the
    /// handler without the lock ([`opened_held`]), noted when the lock is
    /// given back.
    static OPENED_HELD: std::cell::Cell<([usize; 32], usize, u32)> = const { std::cell::Cell::new(([0; 32], 0, 0)) };
    /// Whether [`OPENED_HELD`] holds anything (asked each time a lock is
    /// given back).
    static OPENED_ANY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// For the fault handler, on a thread that holds [`GUARDS`]: gives write
/// access back to `block` if the guards hold it, without the lock, and
/// notes it for [`Held`]'s end. False if the block is none of theirs, or
/// has faulted again and again (it does not open: not ours to settle).
fn opened_held(block: usize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    const AGAIN: u32 = 64;
    if !PROTECTED.any(block, block + 1) {
        return false;
    }
    let go_on = OPENED_HELD.try_with(|o| {
        let (mut blocks, mut n, mut again) = o.get();
        if blocks[..n].contains(&block) {
            again += 1;
        } else if n < blocks.len() {
            // (More than the list holds: opened all the same. Memory of
            // our own, of which nothing is to be known.)
            blocks[n] = block;
            n += 1;
        }
        o.set((blocks, n, again));
        again <= AGAIN
    });
    let _ = OPENED_ANY.try_with(|any| any.set(true));
    if go_on != Ok(true) {
        return false;
    }
    let mut old = 0;
    // SAFETY: only the protection of the faulting block changes.
    unsafe { VirtualProtect((block * BLOCK) as *const _, BLOCK, PAGE_READWRITE, &mut old) != 0 }
}

/// One shard of the guards, locked. While a thread holds it, a write of its
/// own that faults on a guarded block (the handler, [`install`]) is let
/// through without the lock; see [`Drop`].
///
/// A guarded range can come to cover memory of the layer's own (a range
/// asked about by raw address, a window whose cell reaches past the
/// title's memory; `protect_here` leaves out what is no view, but the
/// other views of a page are taken on the census' word). The next write
/// there under this lock (a set's node, the handler's own record) faulted
/// into the handler, which waited for the lock its own thread held: every
/// thread then stood still.
///
/// A thread holds at most one of them at a time (see [`Segments`] and
/// [`Held::give_back`]): no order between the shards has to be argued for,
/// and none can be got wrong.
struct Held {
    shard: usize,
    guard: Option<std::sync::MutexGuard<'static, Guards>>,
}

impl std::ops::Deref for Held {
    type Target = Guards;
    fn deref(&self) -> &Guards {
        self.guard.as_deref().expect("the shard is held")
    }
}

impl std::ops::DerefMut for Held {
    fn deref_mut(&mut self) -> &mut Guards {
        self.guard.as_deref_mut().expect("the shard is held")
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // What the handler opened under the lock: memory of our own. Noted
        // so (never guarded again, `Guards::foreign`), and opened in the
        // sets too (which may fault again and add to the list: until it
        // stays empty).
        let mut mine: Vec<usize> = Vec::new();
        let mut others: Vec<usize> = Vec::new();
        while self.guard.is_some() && OPENED_ANY.try_with(|any| any.replace(false)).unwrap_or(false) {
            let Ok((blocks, n, _)) = OPENED_HELD.try_with(|o| o.replace(([0; 32], 0, 0))) else {
                break;
            };
            for &block in &blocks[..n] {
                if shard_of(block) == self.shard {
                    self.foreign.insert(block);
                    mine.push(block);
                } else {
                    // (Memory of ours elsewhere: opened with that shard's
                    // lock, once this one is given back.)
                    others.push(block);
                }
            }
        }
        // All of them told as not ours before the first may be written.
        for &block in &mine {
            self.protected.remove(block);
            self.clean.remove(block);
            alias_forgotten(self, block);
            unpublish(block, Why::HeldDropped);
            PROTECTED.clear(block);
        }
        let _ = GUARDS_HELD.try_with(|h| h.set(None));
        drop(self.guard.take());
        // Outside it (the handler's own writes, and nothing to wait for).
        if !mine.is_empty() {
            mine.sort_unstable();
            mine.dedup();
            make_writable(&mine);
        }
        for block in others {
            unguard_blocks(&[block]);
        }
    }
}

impl Guards {
    /// Holds this shard's lock: tried at once, waited for counted — in the
    /// one line [`lock_waits`] prints and in this shard's own ([`SHARD_WAITS`]:
    /// the one mutex's blocked time, spread over the shards, is what a run
    /// reads to see the sharding pay).
    fn lock(shard: usize) -> Held {
        // (One shard at a time, and never the one this thread holds: a
        // second would wait for itself. Nothing takes two at once.)
        debug_assert_ne!(GUARDS_HELD.try_with(|h| h.get()).unwrap_or(None), Some(shard), "a shard taken twice");
        let slot = &GUARDS[shard];
        let guard = match slot.try_lock() {
            Ok(g) => g,
            Err(_) => {
                // Spin briefly before sleeping (VICTORY_GUARD_SPIN): a shard's
                // hold is usually microseconds, and a Wine futex wake costs
                // more than a short spin. Their measurement: the title's write
                // faults waited 30.3 -> 10.6 ms/frame.
                let mut g = None;
                if guard_spin() {
                    let until = std::time::Instant::now() + std::time::Duration::from_micros(200);
                    loop {
                        for _ in 0..32 {
                            std::hint::spin_loop();
                        }
                        match slot.try_lock() {
                            Ok(taken) => {
                                g = Some(taken);
                                break;
                            }
                            Err(_) => {}
                        }
                        if std::time::Instant::now() >= until {
                            break;
                        }
                    }
                }
                #[cfg(feature = "diagnostics")]
                let began = std::time::Instant::now();
                let g = match g {
                    Some(taken) => taken,
                    None => waited(3, || slot.lock().unwrap_or_else(|e| e.into_inner())),
                };
                #[cfg(feature = "diagnostics")]
                {
                    use std::sync::atomic::Ordering::Relaxed;
                    SHARD_WAITS[shard][0].fetch_add(1, Relaxed);
                    SHARD_WAITS[shard][1].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
                }
                g
            }
        };
        let _ = GUARDS_HELD.try_with(|h| h.set(Some(shard)));
        Held { shard, guard: Some(guard) }
    }
}

/// The guards of the shard `at` (an address) lies in, locked.
fn guards_at(at: usize) -> Held {
    Guards::lock(shard_of(at / BLOCK))
}

/// [`guards_at`], the wait for the lock counted.
fn guards_timed_at(at: usize) -> Held {
    #[cfg(feature = "diagnostics")]
    let started = std::time::Instant::now();
    let g = guards_at(at);
    #[cfg(feature = "diagnostics")]
    tally(7, started.elapsed().as_nanos() as u64);
    g
}

/// The 4 KiB pages of title memory that what shaders wrote was put into,
/// and the frame it last was: in pieces made when first needed and never let
/// go. Some 20,000 pages a frame are noted by the relay and the landing
/// threads: in a map behind one lock that was 309 waits for it and 280 looks
/// at its table in the 40 s of a profile, as many as all else of the landings'
/// notes (run faults-5).
struct Landed([std::sync::atomic::AtomicPtr<LandedPiece>; Landed::PIECES]);

/// Of 256 MiB: the frame (its low 31 bits and one), 0 for never.
type LandedPiece = [std::sync::atomic::AtomicU32; Landed::PAGES];

impl Landed {
    const PAGES: usize = 1 << 16;
    /// 128 TiB, what a process has.
    const PIECES: usize = 1 << 19;

    fn stamp(frame: u64) -> u32 {
        (frame as u32 & 0x7fff_ffff) + 1
    }

    fn note(&self, page: usize, frame: u64) {
        use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed};
        let Some(place) = self.0.get(page / Landed::PAGES) else {
            return;
        };
        let mut piece = place.load(Acquire);
        if piece.is_null() {
            let made: Box<LandedPiece> = Box::new([const { std::sync::atomic::AtomicU32::new(0) }; Landed::PAGES]);
            let made = Box::into_raw(made);
            piece = match place.compare_exchange(std::ptr::null_mut(), made, AcqRel, Acquire) {
                Ok(_) => made,
                Err(there) => {
                    // SAFETY: made just now, and another thread's is there.
                    drop(unsafe { Box::from_raw(made) });
                    there
                }
            };
        }
        // SAFETY: a piece, which is never freed.
        let at = unsafe { &(&*piece)[page % Landed::PAGES] };
        let stamp = Landed::stamp(frame);
        // (Most are noted several times a frame: no write then.)
        if at.load(Relaxed) != stamp {
            at.store(stamp, Relaxed);
        }
    }

    /// Whether `page` was noted in a frame from `since` on, up to `now`.
    fn since(&self, page: usize, since: u64, now: u64) -> bool {
        let Some(place) = self.0.get(page / Landed::PAGES) else {
            return false;
        };
        // SAFETY: null, or a piece, which is never freed.
        let Some(piece) = (unsafe { place.load(std::sync::atomic::Ordering::Acquire).as_ref() }) else {
            return false;
        };
        let stamp = piece[page % Landed::PAGES].load(std::sync::atomic::Ordering::Relaxed);
        stamp != 0 && u64::from(Landed::stamp(now).wrapping_sub(stamp) & 0x7fff_ffff) <= now.saturating_sub(since)
    }
}

static LANDED: Landed = Landed([const { std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()) }; Landed::PIECES]);

/// A page's number, spread.
#[derive(Default)]
struct PageHash(u64);

impl std::hash::Hasher for PageHash {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0 ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(26).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

/// What shaders wrote is about to go into title memory at `[at, at + len)`.
pub(crate) fn landing(at: usize, len: usize) {
    {
        let frame = crate::frame::current();
        let (first, last) = (at / KERNEL_PAGE, (at + len.max(1) - 1) / KERNEL_PAGE);
        (first..=last).for_each(|page| LANDED.note(page, frame));
        for (block, others) in elsewhere(at, len) {
            let block = block / KERNEL_PAGE;
            let here = first.max(block)..=last.min(block + BLOCK / KERNEL_PAGE - 1);
            for other in others {
                here.clone().for_each(|page| LANDED.note(page - block + other / KERNEL_PAGE, frame));
            }
        }
    }
    writing(at, len);
}


/// What shaders wrote went into title memory through another view of the
/// same pages (`crate::inplace::beside`): `pages` (of 4 KiB, by number)
/// hold some of it, all of them in `spans` (address, bytes).
///
/// Nothing faulted and no guard was opened. A guarded block stays read-only,
/// clean, and known by its bit ([`PUBLISHED`]), all of which say that the
/// title wrote nothing there: our write is an entry of the journal, which
/// every answer about the block comes from, the quick ones and the guards'
/// alike (a block whose guard is off they report anyway). So neither the
/// guards' lock nor a protection is touched here, or by the next refresh.
/// Noted after the bytes are in, never before: a copy that read the block
/// before they were did so with the number of an asking made before that,
/// which is under the one given here, and takes it again; noted before, a
/// copy could read the older bytes with a number above the note's.
///
/// Returns the note's number, and for each 64 KiB block noted the number of
/// the block's last write before (0: none is known).
pub(crate) fn landed_beside(pages: &[usize], spans: &[(usize, usize)]) -> (u64, Vec<(usize, u64)>) {
    let mut before = Vec::with_capacity(spans.len());
    let noted;
    // The same pages at other addresses: copies of the memory there have not
    // what was put in either.
    let elsewhere: Vec<(usize, Vec<usize>)> = spans.iter().flat_map(|&(at, len)| elsewhere(at, len)).collect();
    {
        let frame = crate::frame::current();
        for &page in pages {
            LANDED.note(page, frame);
        }
        for (block, others) in &elsewhere {
            let first = block / KERNEL_PAGE;
            for &page in pages.iter().filter(|&&page| (first..first + BLOCK / KERNEL_PAGE).contains(&page)) {
                others.iter().for_each(|other| LANDED.note(page - first + other / KERNEL_PAGE, frame));
            }
        }
    }
    {
        let mut j = journal_mut();
        let now = next_asking();
        noted = now;
        let mut blocks: Vec<(usize, u16)> = Vec::with_capacity(spans.len());
        for &page in pages {
            let (block, part) = (page / PARTS, 1u16 << (page % PARTS));
            match blocks.last_mut() {
                Some((last, parts)) if *last == block => *parts |= part,
                _ => blocks.push((block, part)),
            }
        }
        for (block, parts) in blocks {
            before.push((block, j.note(block, parts, now)));
        }
        for (_, others) in &elsewhere {
            for other in others {
                j.note(other / PAGE, WHOLE, now);
            }
        }
    }
    for &(at, len) in spans {
        // A placed texture there changes with no descriptor written.
        crate::descriptor::host::remapped(at, len);
    }
    for other in elsewhere.into_iter().flat_map(|(_, others)| others) {
        crate::descriptor::host::remapped(other, BLOCK);
    }
    (noted, before)
}

/// Whether every write of the title's to 64 KiB block `block` so far is in
/// the journal ([`PUBLISHED`]).
pub(crate) fn block_published(block: usize) -> bool {
    published(block * BLOCK, (block + 1) * BLOCK)
}

/// Whether shaders' writes went into a page of `[at, at + len)` in the last
/// `frames` frames.
pub(crate) fn landed_lately(at: usize, len: usize, frames: u64) -> bool {
    let now = crate::frame::current();
    (at / 4096..=(at + len.max(1) - 1) / 4096).any(|page| LANDED.since(page, now.saturating_sub(frames), now))
}

/// Whether every block of `[at, at + len)` is view memory written since a
/// host copy last took it: guarded then, and the guard is off. (Written by
/// the title, or by us putting a flight's shader writes into it, if not
/// beside the guard, [`landed_beside`].) Not for
/// blocks no copy ever took, which were never guarded: the caller's range
/// lies in a copy a flight was given, which took all of it. (Nor for blocks
/// read-only by way of another view of their page: whether they were written
/// since is not known.)
pub(crate) fn written_since_taken(at: usize, len: usize) -> bool {
    if len == 0 {
        return false;
    }
    let first = at / BLOCK;
    let last = (at + len - 1) / BLOCK + 1;
    segments(first, last).all(|(shard, from, to)| {
        let g = Guards::lock(shard);
        (from..to).all(|b| !g.clean.contains(b) && !g.absent.contains(b) && !g.protected.contains(b))
    })
}

/// For view memory: the pages of `[start, end)`'s blocks written since
/// they were last guarded (all of a block's pages), guarding them again
/// before the caller copies them. `None` if the memory is not a view.
fn guard(start: usize, end: usize) -> Option<Vec<usize>> {
    // A range whose first block the guards hold already (read-only by our
    // hand, or noted absent) is a view: no question to Windows. The
    // question walks the page tables to the end of the pages that share the
    // first one's state, and a guarded view is one long run of read-only
    // pages: 0.6 ms for the title's 174 MB heap, 16 times a frame, and most
    // of the 68 ms a frame of "guards" (run 58).
    // `VICTORY_GUARD_ASK=1` asks every time, as before.
    static ASK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let (first, last) = (start / BLOCK, end.div_ceil(BLOCK));
    let known = !*ASK.get_or_init(|| std::env::var_os("VICTORY_GUARD_ASK").is_some_and(|v| v == "1"))
        && (PROTECTED.any(first, first + 1)
            // (Or it begins in a placeholder reservation of the runtime's,
            // where what is there is a view or a hole: no lock for it.)
            || holes_told() && arena_holds(first * BLOCK, (first + 1) * BLOCK)
            || {
                let g = guards_timed_at(first * BLOCK);
                g.protected.contains(first) || g.absent.contains(first)
            });
    if !known && !is_view(start, end) {
        return None;
    }
    install();
    // The range's blocks of each shard, in address order: the state is
    // looked at under that shard's lock, and Windows is asked with none held
    // ([`apply_runs`]). One shard's lock at a time, so no two askers of
    // different heaps meet, and none holds one while it waits for another.
    let mut written: Vec<usize> = Vec::new();
    for (shard, from, to) in segments(first, last) {
        // The holes that an ordinary commit may have filled, with no word of
        // the runtime's. Windows is asked with the lock not held (the range
        // is, no other thread asks about it: `ASKING`); what the runtime
        // tells meanwhile takes the block out of the set, and it is looked at
        // as any other.
        let unsure: Vec<usize> = {
            let g = Guards::lock(shard);
            if g.clean.range(from..to).count() == to - from && !BESIDE.any(from, to) {
                // Nothing written, mapped or new since the range was last
                // taken.
                #[cfg(feature = "diagnostics")]
                tally(3, 1);
                continue;
            }
            g.absent.range(from..to).filter(|block| !g.held.contains(*block)).collect()
        };
        let rest = rest();
        let hot_ok = HOT_ASKER.get() && hot_frames() != 0;
        // (No hole to ask about, as when all of them are known for
        // placeholders: no lock is taken for it.)
        if !unsure.is_empty() {
            let mut came: Vec<(usize, bool)> = Vec::new();
            let mut uncommitted_until = from;
            for block in unsure {
                // One question for the blocks of a region.
                if block >= uncommitted_until {
                    uncommitted_until = uncommitted_end(block);
                    #[cfg(feature = "diagnostics")]
                    tally(9, 1);
                }
                if block >= uncommitted_until {
                    // The hole may have been given up, and its address be the
                    // title's heap's, or code's, now: not ours to guard.
                    came.push((block, is_view(block * BLOCK, (block + 1) * BLOCK)));
                }
            }
            if !came.is_empty() {
                let mut g = Guards::lock(shard);
                for &(block, view) in &came {
                    if g.absent.remove(block) && !view {
                        g.foreign.insert(block);
                    }
                }
            }
        }
        #[cfg(feature = "diagnostics")]
        tally(4, 1);
        // The segment's blocks that are neither clean nor known to be holes,
        // and the decision on each: made here, with the protection asked of
        // Windows afterwards ([`apply_runs`]), so the lock is not held across
        // a call that takes 35 microseconds under Wine.
        let mut blocks: Vec<usize> = Vec::new();
        // Runs to make read-only, and guarded runs to cover
        // ([`cover_runs`]).
        let mut plan: Vec<(usize, usize)> = Vec::new();
        let mut covers: Vec<(usize, usize)> = Vec::new();
        // Hot blocks the kernel says were not written (in order, as
        // `blocks`).
        let mut quiet: Vec<usize> = Vec::new();
        {
            let mut g = Guards::lock(shard);
            // A frame asks about some 10 GB of view memory, 150,000 blocks,
            // nearly all clean.
            for word in from / 64..to.div_ceil(64) {
                let known = g.clean.word(word) & !BESIDE.word(word) | g.absent.word(word);
                blocks.extend(BitsOf(!known & in_word(word * 64, from, to)).map(|bit| word * 64 + bit));
            }
            let mut run: Option<(usize, usize)> = None;
            let kernel_hot = hot_frames() != 0 && views_hot();
            for &block in &blocks {
                // (A plan's run ends where the blocks stop following one
                // another.)
                if let Some((_, last)) = run
                    && last != block
                    && let Some(run) = run.take()
                {
                    plan.push(run);
                }
                // Told as written by this, and read by the caller after.
                let beside = BESIDE.take(block);
                if beside {
                    put_count(block).store(0, std::sync::atomic::Ordering::Relaxed);
                }
                if g.protected.contains(block) {
                    // Read-only by way of another view of its page, or not
                    // clean because one could not be made so. (Or clean, and
                    // bytes were put in beside the guard: it stays.)
                    if let Some(run) = run.take() {
                        plan.push(run);
                    }
                    if g.clean.contains(block) {
                        continue;
                    }
                    covers.push((block, block + 1));
                } else if g.foreign.contains(&block)
                    || g.left_alone(block)
                    || g.rests(block, rest)
                    // (A block a batch's span made read-only and no range of
                    // the plan covers: the batch's, and no copy's. Left as it
                    // is — never a run of this asking's, and never noted clean
                    // by it.)
                    || g.covered.contains(block)
                {
                    if watched(block) && (g.foreign.contains(&block) || g.left_alone(block)) {
                        // (The journal's block, which this pass cannot make
                        // read-only: said once, so that a journal with no
                        // lines on it is not read as a page never written.)
                        watched_not_guarded();
                    }
                    if let Some(run) = run.take() {
                        plan.push(run);
                    }
                } else {
                    // Hot: for a buffer's refresh, or for any asking where the
                    // kernel says whether the block was written ([`views_hot`]:
                    // the heaps' records and the textures were left out because
                    // a block told as written unasked is made again whole; by
                    // the kernel's word it is told only when it was. Not a
                    // block bytes were put into beside its guard, which no
                    // write of the title's tells of.)
                    let hot = (hot_ok || kernel_hot) && g.stays_hot(block);
                    let word = if hot && kernel_hot && !beside { hot_written(block) } else { None };
                    if !(hot && (hot_ok || word.is_some())) {
                        g.cooled(block);
                        run = Some((run.map_or(block, |r| r.0), block + 1));
                        continue;
                    }
                    // Open, and told as written by this unless the kernel says
                    // no.
                    #[cfg(feature = "diagnostics")]
                    more(5, 1);
                    if let Some(run) = run.take() {
                        plan.push(run);
                    }
                    match word {
                        Some(false) => quiet.push(block),
                        Some(true) => g.stays_hot_longer(block),
                        None => {}
                    }
                }
            }
            if let Some(run) = run {
                plan.push(run);
            }
        }
        // Windows is asked here, under the shard's lock, once for each run of
        // blocks that follow one another ([`apply_runs`]); the other views of
        // their pages are made read-only in the same step.
        apply_runs(shard, &plan, &covers);
        if !quiet.is_empty() {
            blocks.retain(|block| quiet.binary_search(block).is_err());
        }
        written.extend(blocks);
    }
    #[cfg(feature = "diagnostics")]
    crate::faultbook::note(crate::faultbook::What::Asked, first, last, written.len() as u64);
    Some(written)
}

/// Whether `[start, end)` is view memory. The title's views lie in
/// placeholders, mapped and unmapped block by block as it streams, so a
/// range can begin in a block that is not mapped right now: the first
/// pages of the range that are there decide. A range with nothing there
/// counts as a view (its blocks are noted absent, and looked at again when
/// the runtime maps them).
///
/// Looking at the first address only took such a range for "not a view":
/// its copy was marked not watched for good and copied whole at every
/// refresh, around its unmapped pages (run 54: 300 such ranges, 570 MB
/// copied a frame for them, 255 copies a frame reading around holes).
/// `VICTORY_GUARD_HOLES=0` looks at the first address only, as before.
fn is_view(start: usize, end: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_FREE, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery,
    };
    static HOLES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let holes = *HOLES.get_or_init(|| std::env::var_os("VICTORY_GUARD_HOLES").is_none_or(|v| v != "0"));
    let mut at = start;
    loop {
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
        if n == 0 {
            return false;
        }
        // (Under Wine, pages shown as memory of their own are private memory
        // to the guards too, never read-only by our hand: `inplace::HOMES`.)
        if info.Type == MEM_MAPPED || (info.State == MEM_COMMIT && in_view_space(at) && !crate::inplace::at_home(at, 1)) {
            return true;
        }
        // Committed memory that is no view (the title's heaps, ours), or
        // the answer as it was before.
        if info.State == MEM_COMMIT || !holes {
            return false;
        }
        // Free memory is no hole of a view (a placeholder is reserved): the
        // window a null address falls in, 0 to 4 MiB, is free where nothing
        // is allocated, and taken for a view its blocks were guarded once
        // something was. Under Wine that is the process heap: its writes
        // then fault into the guards' handler on a thread that holds their
        // lock, and the run stands still at the end of loading
        // (Marvisak/VIctory#1849, found there on an RX 6800 XT under
        // Proton).
        if info.State == MEM_FREE {
            return false;
        }
        // A hole (a placeholder): on to what follows it.
        let next = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if next <= at || next >= end {
            return true;
        }
        at = next;
    }
}

/// Blocks that follow one another, as runs `(first, past the last)`: one ask
/// of Windows for a run where there was one for each block. `blocks` in
/// order, without repeats.
fn runs_of(blocks: &[usize]) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::with_capacity(blocks.len());
    for &block in blocks {
        match runs.last_mut() {
            Some((_, to)) if *to == block => *to = block + 1,
            _ => runs.push((block, block + 1)),
        }
    }
    runs
}

/// `blocks` grouped by the shard their state is in, the shards in order: one
/// lock for a group, and none held while another's is. (Ordered by shard and
/// not by address, so that a shard's blocks are one group however the
/// addresses fall across it.)
fn by_shard(blocks: Vec<usize>) -> Vec<(usize, Vec<usize>)> {
    let mut keyed: Vec<(usize, usize)> = blocks.into_iter().map(|block| (shard_of(block), block)).collect();
    keyed.sort_unstable();
    keyed.dedup();
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    for (shard, block) in keyed {
        match out.last_mut() {
            Some((had, group)) if *had == shard => group.push(block),
            _ => out.push((shard, vec![block])),
        }
    }
    out
}

/// The end (past the last block) of the committed view memory at `block`:
/// as far as one `VirtualProtect` may be asked for around it. `None` where
/// what is there is no view (private memory, code, a hole) — as
/// `protect_here` asked it, and for the same reason: `VirtualProtect` takes
/// memory of the layer's own as readily, and our own writes to it would then
/// fault into the handler.
fn view_until(block: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery((block * BLOCK) as *const _, &mut info, size_of_val(&info)) };
    (n != 0 && info.State == MEM_COMMIT && info.Type == MEM_MAPPED)
        .then(|| (info.BaseAddress as usize).saturating_add(info.RegionSize) / BLOCK)
}

/// What Windows says of the blocks of a run, asked with no shard's lock held:
/// it changes nothing. The protection itself is asked under the lock
/// ([`apply_runs`]) — a block must not be writable, and taken for clean, at
/// any moment in between.
#[derive(Default)]
struct Surveyed {
    /// Committed view memory: runs of blocks, none of them across two views.
    view: Vec<(usize, usize)>,
    /// Not committed: a hole of a view, or a placeholder with nothing in it
    /// yet. Noted absent, and copied as zeros.
    absent: Vec<(usize, usize)>,
    /// Of those, the blocks in placeholders ([`known_holes`]).
    held: Vec<usize>,
    /// Committed and no view (private memory, code): left as they are.
    foreign: Vec<(usize, usize)>,
}

/// The end (exclusive) of the whole uncommitted blocks starting at `block`.
fn uncommitted_end(block: usize) -> usize {
    use windows_sys::Win32::System::Memory::{
        MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, VirtualQuery,
    };
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery((block * BLOCK) as *const _, &mut info, size_of_val(&info)) };
    if n != 0 && matches!(info.State, MEM_RESERVE | MEM_FREE) {
        (info.BaseAddress as usize).saturating_add(info.RegionSize) / BLOCK
    } else {
        block
    }
}

/// Walks the blocks of a run, asking Windows what is there: the view each
/// lies in, or that it is a hole or no view at all. One question for a run of
/// blocks that share an answer.
fn survey(from: usize, to: usize) -> Surveyed {
    let mut out = Surveyed::default();
    let (mut uncommitted_until, mut view_end, mut told_until) = (from, from, from);
    let mut block = from;
    while block < to {
        let fresh = block >= view_end;
        let mut view = !fresh;
        if fresh && let Some(end) = view_until(block) {
            view_end = end.max(block + 1);
            view = true;
        }
        if view && block >= uncommitted_until {
            // One call for the blocks of one view: a run never crosses into
            // the next (its protection, and what Windows says it was, are
            // the next one's).
            match out.view.last_mut() {
                Some((_, last)) if *last == block && !fresh => *last = block + 1,
                _ => out.view.push((block, block + 1)),
            }
            block += 1;
            continue;
        }
        if block >= uncommitted_until {
            uncommitted_until = uncommitted_end(block);
            #[cfg(feature = "diagnostics")]
            tally(9, 1);
        }
        if block < uncommitted_until {
            let until = uncommitted_until.min(to);
            out.absent.push((block, until));
            for b in block..until {
                if known_holes() && (b < told_until || placeholder(b)) {
                    out.held.push(b);
                    #[cfg(feature = "diagnostics")]
                    more(7, u64::from(b < told_until));
                } else if known_holes() {
                    told_until = told_hole_end(b);
                    if b < told_until {
                        out.held.push(b);
                        #[cfg(feature = "diagnostics")]
                        more(7, 1);
                    }
                }
            }
            block = until;
            continue;
        }
        // Committed, and no view: someone's own memory.
        match out.foreign.last_mut() {
            Some((_, last)) if *last == block => *last = block + 1,
            _ => out.foreign.push((block, block + 1)),
        }
        block += 1;
    }
    out
}

/// Makes one run of blocks read-only, with the shard's lock held: `Ok` if
/// Windows did it, `Err` if it would not (not ours to guard, or not there).
///
/// The lock stays held across the call, as it was before the state was
/// sharded, and the run is one `VirtualProtect` where it used to be one for
/// each block. Both matter: a block that is writable and taken for clean is a
/// write lost for every asker whose copy came before — and a store of the
/// title's to a block that is read-only and taken for nothing of ours is an
/// access violation nobody takes. Each of those is only excluded while the
/// change of protection and its note are one step under the lock.
fn set_read_only(from: usize, to: usize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READONLY, PAGE_READWRITE, VirtualProtect};
    // (Tests only: the call and the span it is made over, for the tests that
    // count an asking's protections and read what they covered —
    // [`seams::take_calls`].)
    #[cfg(test)]
    seams::note_call(from, to);
    // (Tests only: a call Windows would refuse, for a span a test asks about —
    // [`seams::call_refused`].)
    #[cfg(test)]
    if seams::call_refused(from, to) {
        return false;
    }
    let mut old = 0;
    #[cfg(feature = "diagnostics")]
    let started = std::time::Instant::now();
    // SAFETY: title view memory; only its protection changes.
    let mut done = unsafe {
        VirtualProtect((from * BLOCK) as *const _, (to - from) * BLOCK, PAGE_READONLY, &mut old) != 0
    };
    if done && !matches!(old, PAGE_READWRITE | PAGE_READONLY) {
        // What is there is not for us to guard (code, or memory the title
        // protects itself): as it was.
        // SAFETY: as above.
        unsafe { VirtualProtect((from * BLOCK) as *const _, (to - from) * BLOCK, old, &mut old) };
        done = false;
    }
    #[cfg(feature = "diagnostics")]
    {
        tally(5, (to - from) as u64);
        tally(8, started.elapsed().as_nanos() as u64);
        more(3, 1);
    }
    done
}

/// Whether the protections of one plan's pieces are coalesced across the
/// blocks between them that are read-only by our hand already
/// (`VICTORY_PROTECT_COALESCE`, on unless `0`).
///
/// The blocks a frame writes are isolated in the views they lie in — 436
/// blocks in 345 calls a frame, 1.26 blocks a call — and a change of
/// protection is cheap per call and ruinous per block: 4 MiB coalesced is
/// 0.046 ms, 64 KiB blocks are 6.2 µs each. So a call may span the runs
/// between two pieces of one plan whose pages are read-only already: it
/// changes nothing of their protection, and the pieces' own calls were made
/// at the same point anyway.
///
/// Two things a span may not do. It may not arrive late — the protection is
/// the write detector, so the call is made where the pieces' calls were made,
/// with no lock held (the give-back of a block opened while it is in flight is
/// [`apply_runs`]'s, and the handler's fallback is what opens one whose
/// give-back failed). And it may not span a block another asking holds, or one
/// whose page the title shows at another address ([`passed_over`]): one view
/// made read-only and its others' copies trusting it is a write lost, and the
/// desync it can leave is one the handler declines.
fn protect_coalesce() -> bool {
    crate::toggled!("VICTORY_PROTECT_COALESCE")
}

// ---- the batch (`VICTORY_GUARD_BATCH`) ------------------------------------
//
// A frame makes 445 protect calls over 827 blocks, 1.86 blocks a call
// (`docs/kernel-watch-probe.md`), some 32 ms of a 67 ms prepare — and under
// Wine a protect is 11x its native price and a fault-open 18x. The coalescing
// above joins a plan's pieces only across blocks that are read-only by our
// hand already, eight blocks a span (`MERGE_SPAN_MAX`): at 1.86 blocks a call
// there is little left for it to join. The batch is the same selection with
// the blocks between two pieces taken whatever is there, a bound on how far a
// span reaches, and a budget of calls a frame.
//
// What is not given up: every block of every range of the plan is made
// read-only and noted clean, exactly as without it; the frame's calls are
// never more than today's; and a block a span covers that no range does is
// `Guards::covered` — read-only by that one call, no copy's, and given back on
// its first write with nothing noted ([`covered_fault`]).

/// Whether one asking's protections are joined into spans over the blocks
/// between its pieces (`VICTORY_GUARD_BATCH`; **off unless set and not `0`**,
/// so the first measurement arm runs on today's path and the A/B is this one
/// variable).
///
/// The switch is the whole difference: `=0` (or unset) is `apply_runs`' path
/// as it was, the pieces coalesced or one call each.
fn guard_batch() -> bool {
    #[cfg(test)]
    if let Some(on) = seams::guard_batch_in_test() {
        return on;
    }
    // (Read once. This is asked by the write handler on every fault, and the
    // environment is an allocation and a lock on a thread that may hold any of
    // ours at the time — the rule `install` keeps for the journal's block. After
    // the first call the handler's read is one atomic load.)
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_GUARD_BATCH"))
}

/// The most protect calls a frame's batched askings may make, all of them
/// together. The frame makes 445 today and upstream's batch measured 60 a
/// frame with theirs; 64 leaves that shape its room and is 7x below today, and
/// an asking whose plan does not fit what is left protects as it does today —
/// so the batch can never make a frame's calls more than today's.
const BATCH_CALLS_MAX: usize = 64;

/// The most blocks a batch's span may cover between two of its ranges: 16
/// blocks, 1 MiB. Over-coverage trades protects for faults at 18 to one under
/// Wine, so a span may not reach far past a range into blocks no asking of its
/// plan watches; the ones it does reach are the batch's alone, and the first
/// write to one gives it back ([`covered_fault`]).
const BATCH_GAP_MAX: usize = 16;

/// This frame's batched calls: the frame number in the high half, the calls it
/// has spent in the low half, one atomic so that two askings of a frame cannot
/// both spend the last of its allowance and no frame line has to reset it (a
/// build without the diagnostics has no frame line).
static BATCH_BUDGET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The frame's allowance of batched calls ([`BATCH_CALLS_MAX`] unless a test
/// armed one, `seams::arm_batch_cap`).
fn batch_cap() -> usize {
    #[cfg(test)]
    if let Some(calls) = seams::batch_cap_in_test() {
        return calls;
    }
    BATCH_CALLS_MAX
}

/// Whether this frame's allowance has `calls` calls left for the batch, and
/// the frame's spend moved by them if it has: taken for a whole plan or not at
/// all, so an asking never half-batches and a frame's calls stay under the cap
/// in the frame they are taken in.
fn batch_allowed(calls: usize) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    // (The frame counter as the frame number, the low half of the word.)
    let frame = crate::frame::current() & 0xffff_ffff;
    let (cap, calls) = (batch_cap() as u64, calls as u64);
    let mut now = BATCH_BUDGET.load(Relaxed);
    loop {
        let (of, spent) = (now >> 32, now & 0xffff_ffff);
        let next = if of == frame {
            if spent + calls > cap {
                return false;
            }
            (frame << 32) | (spent + calls)
        } else {
            // (Another frame's: the spend starts again — and a plan that does
            // not fit a fresh allowance is no batch at all.)
            if calls > cap {
                return false;
            }
            (frame << 32) | calls
        };
        match BATCH_BUDGET.compare_exchange_weak(now, next, Relaxed, Relaxed) {
            Ok(_) => return true,
            Err(seen) => now = seen,
        }
    }
}

/// A batched asking's plan: the calls Windows is asked for, and the ranges of
/// ours they were joined from.
#[derive(Debug, Default)]
struct Batch {
    /// One span a call, in address order, none touching another.
    spans: Vec<(usize, usize)>,
    /// The plan's own ranges, in address order, none overlapping: every block
    /// of them is made read-only by the call and noted clean, as without the
    /// batch. A block of a span that is no range's is [`Guards::covered`], and
    /// is nobody's.
    watched: Vec<(usize, usize)>,
}

/// Whether `[from, to)` may be one call of a batch's: every block of it either
/// in one of the runs `survey` found to be committed view memory (`views`) or
/// **read-only by our hand already and noted clean** — a copy's, whose
/// protection the call does not change — and none of them another asking's
/// claim, a page the title shows at another address, the kernel's, or a block
/// the guards' own record says is someone else's.
///
/// The two halves are the two shapes a gap comes in. A span that passes over
/// blocks inside one of the surveyed runs is over view memory the survey looked
/// at. A span that reaches from one of the plan's runs to the next is over
/// blocks no survey covered — the plan's runs are what was surveyed, and the
/// blocks between two of them are not in `runs` — and those may be passed over
/// only where they are a copy's already (`clean` and `protected`): a hole, a
/// placeholder with nothing in it, or memory that is no view is none of those,
/// so no span reaches over one.
fn span_callable(views: &[(usize, usize)], g: &Guards, from: usize, to: usize) -> bool {
    let mut view = 0usize;
    for block in from..to {
        while view < views.len() && views[view].1 <= block {
            view += 1;
        }
        let surveyed = views.get(view).is_some_and(|&(start, end)| start <= block && block < end);
        if !surveyed && !(g.clean.contains(block) && g.protected.contains(block)) {
            return false;
        }
        if g.absent.contains(block)
            || g.held.contains(block)
            || g.protecting.contains_key(&block)
            || g.aliased.contains(block)
            || g.left_alone(block)
            || g.foreign.contains(&block)
        {
            return false;
        }
    }
    true
}

/// `ranges` joined into spans, each covering the ranges it joins and at most
/// `gap` blocks between two of them: `None` when that takes more than `cap`
/// calls, the asking then protecting as it does today.
///
/// `ranges` in address order, none overlapping (what `apply_runs`' pieces
/// are). Nothing is asked of Windows or of the guards' state here — a span
/// reaches over whatever is between its ranges, and `span_callable` is what
/// says afterwards whether it may — and the blocks of it that no range covers
/// are the batch's to answer for ([`covered_fault`]).
fn batched(ranges: &[(usize, usize)], gap: usize, cap: usize) -> Option<Batch> {
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for &(from, to) in ranges {
        match spans.last_mut() {
            Some((_, end)) if *end <= from && from - *end <= gap => *end = to,
            _ => spans.push((from, to)),
        }
    }
    if spans.len() > cap {
        return None;
    }
    Some(Batch { spans, watched: ranges.to_vec() })
}

/// Whether a call of the plan's may pass over `block`: read-only by our hand
/// already and noted clean, with nothing of another asking's or of the
/// handler's outstanding on it — no claim, no hole, no other's memory, not left
/// alone or resting (hot), not the journal's, and not a page the title shows at
/// another address (`Guards::aliased`, [`elsewhere`]).
///
/// The alias test is half the point: a span over a block shown twice is a page
/// made read-only at one view without the step that covers the others
/// ([`cover_here`], [`ViewsStep`]), and the desync that can leave is one
/// [`open_fault`] declines. The census is read here, under the shard's lock,
/// as [`seen_elsewhere`] reads it; a view mapped after this moment is the
/// fallback's, [`open_every_view`].
///
/// Read from the state the plan was made against, under the lock, and before
/// the span is claimed: a claimed block is no candidate for another asking's
/// merge either.
fn passed_over(g: &Guards, block: usize) -> bool {
    g.clean.contains(block)
        && g.protected.contains(block)
        && !g.protecting.contains_key(&block)
        && !g.aliased.contains(block)
        && !g.absent.contains(block)
        && !g.held.contains(block)
        && !g.foreign.contains(&block)
        && !g.covered.contains(block)
        && !g.left_alone(block)
        && !g.rests(block, rest())
        && !watched(block)
        && elsewhere(block * BLOCK, BLOCK).is_empty()
}

/// The most blocks a merge may pass over between two of a plan's pieces: 4
/// MiB. A call is cheap per call and dear per block (4 MiB coalesced both ways
/// is 0.046 ms; 64 KiB blocks are 6.2 µs each), but a span over blocks that
/// were never going to be protected is a `VirtualProtect` over memory no write
/// of the frame touched — the plan's pieces are scattered through a view, and
/// the blocks between two of them are what the merge is for, not the distance
/// between two heaps.
const MERGE_GAP_MAX: usize = 64;

/// The most blocks a whole merged call may cover, pieces included. The gap cap
/// alone let a chain of small pieces turn into one view-sized VirtualProtect:
/// run77 paid for 25 covered blocks per actual write in the R* intro, and for
/// hundreds in sparser frames. Eight blocks (512 KiB) keeps the small-call win
/// without making every clean block between distant writes part of the call.
const MERGE_SPAN_MAX: usize = 8;

/// Whether every block of `[from, to)` is read-only by our hand already and
/// may be passed over ([`passed_over`]): what a call of the plan's may span
/// between two of its pieces, and no further than [`MERGE_GAP_MAX`] blocks.
fn passed_over_range(g: &Guards, from: usize, to: usize) -> bool {
    from <= to
        && to - from <= MERGE_GAP_MAX
        && (from..to).all(|block| passed_over(g, block))
}

/// Makes the runs of one shard read-only and notes them guarded and clean,
/// leaving out any that fail and noting those not committed (unmapped)
/// absent; and covers them ([`cover_here`]): the same physical pages at every
/// other view of them are made read-only too, a write through one of those
/// being this memory written. `covers`: blocks of the same shard that are
/// read-only by our hand already and not clean — guarded by way of another
/// view of their page, or not clean because one could not be made so — looked
/// at again.
///
/// The questions are asked with no lock held ([`survey`], which changes
/// nothing); the plan is made under the shard's lock, and with
/// `VICTORY_PROTECT_OFFLOCK` (the default) the protection of a block no other
/// view of its page shares is asked for **after the lock is given back**, at
/// the one lock the call's answer is noted under — a `VirtualProtect` under
/// Wine is a server round trip of 20 to 50 µs, and a frame of the prologue
/// guarded 361 blocks in 254 calls, 17.6 ms of the shard's lock held while
/// every other asking of that shard stood in line. The blocks whose page is
/// shown elsewhere keep the protection under the lock: their other views are
/// taken with them ([`cover_here`], in one [`ViewsStep`]), and the window in
/// which one view is read-only and another still writable is the ViewsStep's
/// to keep small — this is not the place to widen it. `=0` asks Windows under
/// the lock for every run, as before.
///
/// A plan's entry is the **span** a call is asked over — the pieces it takes
/// ([`protect_coalesce`]), and the blocks between them it passes over — and
/// every block of it is claimed before the lock is given back: the whole of
/// every call is one asking's, which is the argument the handler's fallback
/// rests on (`IN_FLIGHT`'s record is exact while a call is in flight because
/// no other asking can make a call over any block of it), and a block of the
/// span a title's write opens meanwhile is noted (or given back) with the span.
fn apply_runs(shard: usize, runs: &[(usize, usize)], covers: &[(usize, usize)]) {
    if runs.is_empty() && covers.is_empty() {
        return;
    }
    #[cfg(feature = "diagnostics")]
    for &(from, to) in runs {
        crate::faultbook::note(crate::faultbook::What::Taken, from, to, 0);
    }
    let surveyed: Vec<Surveyed> = runs.iter().map(|&(from, to)| survey(from, to)).collect();
    let off_lock = protect_off_lock();
    let claim = next_claim();
    let coalesce = protect_coalesce();
    // Blocks whose protection is asked of Windows with the lock given back,
    // and that are noted clean once it is back, call by call — a merged span
    // as one.
    let mut plan: Vec<(usize, usize)> = Vec::new();
    // Blocks of this shard's that are read-only by our hand but not noted
    // clean here: their page is shown at other addresses, and its other views
    // are not read-only yet — taken with them below, in one step
    // ([`cover_here`]). Nothing is noted clean at one view before every view
    // of its page is read-only, and that step is where both halves happen.
    let mut viewed: Vec<usize> = Vec::new();
    // The batch's plan, where the switch is on and the frame has the calls
    // for it: read outside the lock, at the note after the calls
    // ([`batched`]).
    let mut batch: Option<Batch> = None;
    {
        let mut g = Guards::lock(shard);
        // The plan's pieces, in address order: the runs of blocks this asking
        // makes read-only with the lock given back.
        let mut pieces: Vec<(usize, usize)> = Vec::new();
        for said in &surveyed {
            // Not committed: a hole, and nothing to protect.
            for &(from, to) in &said.absent {
                for block in from..to {
                    g.protected.remove(block);
                    g.clean.remove(block);
                    PROTECTED.clear(block);
                }
                g.absent.insert_all(from..to);
            }
            for &block in &said.held {
                g.held.insert(block);
            }
            // Committed and no view: someone else's memory, left as it is.
            for &(from, to) in &said.foreign {
                for block in from..to {
                    PROTECTED.clear(block);
                }
            }
            for &(from, to) in &said.view {
                if !off_lock {
                    protect_here(&mut g, from, to, &mut viewed);
                    continue;
                }
                // The sub-runs of this run: the blocks whose page the title
                // shows at no other address — theirs is the protection no
                // other view has to wait for, and it is asked of Windows
                // with the lock given back — the blocks a page is shown
                // elsewhere by, and those another asking has guarded,
                // claimed or noted clean since this plan was made (left to
                // it, and told written by this one all the same).
                let mut shown = elsewhere(from * BLOCK, (to - from) * BLOCK).into_iter().peekable();
                let mut sub: Vec<(usize, usize, u8)> = Vec::new();
                for block in from..to {
                    while shown.peek().is_some_and(|(page, _)| page / BLOCK < block) {
                        shown.next();
                    }
                    // (A block another asking has claimed is that asking's,
                    // whatever the census says of its page: a call over one
                    // whose call is in flight is what the claim is for.)
                    let claimed = g.protecting.contains_key(&block);
                    let aliased = !claimed && shown.peek().is_some_and(|(page, _)| page / BLOCK == block);
                    let theirs = !aliased
                        && (claimed || g.protected.contains(block) || g.clean.contains(block) || g.covered.contains(block));
                    let class = if aliased {
                        2
                    } else if theirs {
                        0
                    } else {
                        1
                    };
                    match sub.last_mut() {
                        Some((_, last, same)) if *last == block && *same == class => *last = block + 1,
                        _ => sub.push((block, block + 1, class)),
                    }
                }
                for (from, to, class) in sub {
                    match class {
                        // (Its page is shown elsewhere: as it was.)
                        2 => protect_here(&mut g, from, to, &mut viewed),
                        1 => pieces.push((from, to)),
                        // (Left to another asking, or read-only by our hand
                        // already: whether a call may span it is asked of the
                        // pieces on either side of it.)
                        _ => {}
                    }
                }
            }
        }
        // The calls' spans, selected here — before anything is claimed, so
        // that the selection reads the state the plan was made against: the
        // pieces, joined across the blocks between them that are read-only by
        // our hand already and passed over ([`passed_over_range`]).
        let mut spans: Vec<(usize, usize)> = Vec::new();
        if coalesce {
            for &(from, to) in &pieces {
                match spans.last_mut() {
                    Some((start, end))
                        if *end <= from
                            && to - *start <= MERGE_SPAN_MAX
                            && passed_over_range(&g, *end, from) =>
                    {
                        *end = to;
                    }
                    _ => spans.push((from, to)),
                }
            }
        } else {
            spans.clone_from(&pieces);
        }
        // (The batch, where it is on and the frame has the calls for its plan:
        // the pieces joined over the blocks between them whatever is there —
        // that is the cut in calls — and one call a span, the whole plan taken
        // from the frame's allowance or not at all ([`batched`],
        // [`batch_allowed`]). A plan above what is left of the allowance, or one
        // whose span cannot be one call, takes the path above, exactly, which is
        // today's.)
        if guard_batch() && !pieces.is_empty() {
            // (The runs the survey found to be committed view memory, in address
            // order: a batched span may only be made inside one of them, so that
            // no call of the batch's reaches over a hole, a placeholder with
            // nothing in it, another's memory, or a view's end
            // ([`span_callable`]). Only the batch reads it.)
            let mut views: Vec<(usize, usize)> = Vec::new();
            for said in &surveyed {
                views.extend_from_slice(&said.view);
            }
            if let Some(joined) = batched(&pieces, BATCH_GAP_MAX, batch_cap())
                && joined.spans.iter().all(|&(from, to)| span_callable(&views, &g, from, to))
                && batch_allowed(joined.spans.len())
            {
                spans.clone_from(&joined.spans);
                batch = Some(joined);
            }
        }
        // (A test's candidate gap — "a call that reaches the block after the
        // span" — decided by the same selection as any other block a merge
        // could take: [`seams::candidate_gap`], [`passed_over`].)
        #[cfg(test)]
        for span in &mut spans {
            if coalesce && seams::candidate_gap(span.1) && passed_over(&g, span.1) {
                span.1 += 1;
            }
        }
        // Every block of every call claimed — the pieces and the gaps between
        // them, one claim number — before the lock is given back. A block
        // claimed is one no other asking protects, notes clean, or makes a call
        // over until this one has (`seen_elsewhere`, [`passed_over`]), which is
        // what makes `IN_FLIGHT`'s one-record-per-block exact for a merged span.
        for &(from, to) in &spans {
            for block in from..to {
                PROTECTED.set(block);
                g.protecting.insert(block, claim);
            }
            plan.push((from, to));
        }
        // (The guards' own are the calls' blocks, unless the batch made the
        // call: then only the ranges it joined are a copy's, and the rest of a
        // span is the batch's until a write gives it back — not `protected`,
        // not `clean`, never taken for a copy's ([`Guards::covered`]).)
        match &batch {
            Some(batch) => {
                for &(from, to) in &batch.watched {
                    g.protected.insert_all(from..to);
                }
            }
            None => {
                for &(from, to) in &plan {
                    g.protected.insert_all(from..to);
                }
            }
        }
        // (Blocks of the plan read-only by our hand already and not clean:
        // guarded by way of another view of their page, or not clean because
        // one could not be made so — looked at again.)
        for &(from, to) in covers {
            seen_elsewhere(&mut g, from, to, &mut viewed);
        }
    }
    // Windows is asked here, with no shard's lock held: each of these calls is
    // what the lock was held across before ([`protect_off_lock`]). A merged
    // span is asked for here too — the whole of it is claimed, so no other
    // asking makes a call over any block of it while this one is in flight, and
    // a block of the span a title's write opens meanwhile is recorded by the
    // handler's fallback (`IN_FLIGHT`) and given back below.
    if !plan.is_empty() {
        #[cfg(feature = "diagnostics")]
        {
            use std::sync::atomic::Ordering::Relaxed;
            OFF_LOCK[0].fetch_add(plan.len() as u64, Relaxed);
            OFF_LOCK[1].fetch_add(plan.iter().map(|&(from, to)| (to - from) as u64).sum::<u64>(), Relaxed);
        }
        let mut applied: Vec<bool> = Vec::with_capacity(plan.len());
        for &(from, to) in &plan {
            // (Still the guards' when the call is made: every path that gives
            // write access back takes a block out of `PROTECTED` under this
            // lock, so one of them that has been opened since the claim is
            // not asked for — and is given back below rather than noted.)
            // (The call's span, in flight: a title write that opens a block of
            // it now is recorded with the block's state — the call lands after
            // the open, and makes the span read-only again with nothing of
            // ours saying so ([`Guards::desynced`]). Cleared the moment the
            // call has answered: an open after it is the give-back's below.)
            for block in from..to {
                IN_FLIGHT.set(block);
            }
            let claimed = PROTECTED.all(from, to);
            // (Tests only: a title write to a block of the span, made after
            // the claim and before Windows is asked for it —
            // [`seams::interleave_write`], the run70/75 window driven — and
            // the closure a test arms for the same moment —
            // [`seams::in_window`], a second asking inside it.)
            #[cfg(test)]
            if claimed {
                seams::interleave_write(from, to);
                seams::in_window(from, to);
            }
            let taken = claimed && set_read_only(from, to);
            for block in from..to {
                IN_FLIGHT.clear(block);
            }
            // (Tests only: the moment after the answer, with the claim still
            // held and `IN_FLIGHT` clear — [`seams::after_call`].)
            #[cfg(test)]
            seams::after_call(from, to);
            applied.push(taken);
        }
        let mut g = Guards::lock(shard);
        let mut back: Vec<usize> = Vec::new();
        // (A batched span Windows would not take — refused whole, or its pages
        // taken by the title's own protection between the claim and the call:
        // its ranges are protected with one call each, as they were before the
        // batch, under this lock (the path of every protection before
        // `VICTORY_PROTECT_OFFLOCK`). A refused span may cost its gaps their
        // protection, never its ranges': under-coverage is what this switch may
        // not have, and [`span_callable`] keeps the case rare.)
        if let Some(batch) = &batch {
            for (i, &(from, to)) in plan.iter().enumerate() {
                if applied[i] {
                    continue;
                }
                for &(start, end) in &batch.watched {
                    let (start, end) = (start.max(from), end.min(to));
                    if start < end {
                        protect_here(&mut g, start, end, &mut viewed);
                    }
                }
            }
        }
        // (Where the batch's ranges fall in this call, for the note below: a
        // span's blocks between two of them are the batch's and no copy's. The
        // spans and the ranges are both in address order, so one cursor walks
        // them all.)
        let mut cursor = 0usize;
        for (i, &(from, to)) in plan.iter().enumerate() {
            // (A batched span whose call did not land: its ranges were
            // protected one call each above, under this lock, and are the
            // guards' again — the note below is theirs, not the given-back
            // gaps'.)
            let retried = batch.is_some() && !applied[i];
            for block in from..to {
                g.protecting.remove(&block);
                // (A span's block of no range: the batch's, unless the call
                // did not land or something else has a claim on it.)
                let in_range = match &batch {
                    Some(batch) => {
                        while batch.watched.get(cursor).is_some_and(|&(_, end)| end <= block) {
                            cursor += 1;
                        }
                        batch.watched.get(cursor).is_some_and(|&(start, end)| start <= block && block < end)
                    }
                    // (No batch: every block of every call is a range's.)
                    None => true,
                };
                if !in_range && (g.protected.contains(block) || g.clean.contains(block)) {
                    // (A span's block that is no range's and that another asking
                    // holds already — a cover of a page shown at more views, one
                    // this plan's pieces had none of: read-only by that asking's
                    // hand, and its `clean` note is `seen_elsewhere`'s, not this
                    // span's. Left exactly as it is.)
                    g.covered.remove(block);
                } else if !in_range {
                    if applied[i]
                        && !g.aliased.contains(block)
                        && !g.left_alone(block)
                        && !g.foreign.contains(&block)
                    {
                        // (A block of the span that is no range's, and that no
                        // copy has taken: read-only by the call, kept for the
                        // batch and nobody's — [`Guards::covered`], given back on
                        // its first write with nothing noted ([`covered_fault`]).
                        // Noted clean by nothing: only a cover over every view of
                        // its page may ([`seen_elsewhere`]). The bit is set again
                        // because the call landed over it: an open that raced the
                        // call took it out, and "read-only by our hand" is what
                        // [`make_writable`] and the handler know a block by — its
                        // `desynced` record is superseded by the bit and this
                        // entry.)
                        PROTECTED.set(block);
                        g.covered.insert(block);
                        g.desynced.remove(&block);
                    } else {
                        // (The call did not land, or the block is one no span
                        // may keep read-only with nothing of ours over it: given
                        // back below, as any other.)
                        g.protected.remove(block);
                        g.clean.remove(block);
                        g.covered.remove(block);
                        PROTECTED.clear(block);
                        unpublish(block, Why::ApplyRuns);
                        back.push(block);
                    }
                } else if (applied[i] || retried) && g.protected.contains(block) {
                    // (Still the guards', and read-only by the call above:
                    // nothing has opened it since — every open of a block
                    // takes it out of `protected` under this lock before the
                    // write access is back.)
                    g.clean.insert(block);
                    // (Noted guarded: nothing of an open racing the call
                    // stands of it.)
                    g.desynced.remove(&block);
                } else {
                    // Opened, or taken away, meanwhile; or Windows would not
                    // make it read-only: nothing is noted, and the write
                    // access this asking took is given back below. (The next
                    // asking guards it again: a block opened and not yet told
                    // does not rest.)
                    //
                    // (A block the call passed over — read-only by our hand
                    // already — is given back here too: a call that did not
                    // land leaves nothing of its span read-only with no bit of
                    // ours and no entry, the one state the handler declines.
                    // Owned one way or the other, never both: the give-back is
                    // the plan's, and only a give-back Windows refuses leaves
                    // the block to the handler's fallback, recorded in
                    // `desynced`.)
                    g.protected.remove(block);
                    g.clean.remove(block);
                    g.covered.remove(block);
                    PROTECTED.clear(block);
                    // (And nothing of it is the journal's to answer for: the
                    // write access is given back below, so what is there can
                    // change with no fault to tell the journal — a page it
                    // answered "nothing new" for would keep the bytes from
                    // before the write.)
                    unpublish(block, Why::ApplyRuns);
                    back.push(block);
                }
            }
        }
        if !back.is_empty() {
            back.sort_unstable();
            back.dedup();
            // ([`make_writable`] counts its own time, which the asks line
            // prints as changing protections; the shard's lock is held, as
            // for every other give-back of its blocks. One block at a time:
            // the give-back's answer is what says whether the record of an
            // open that raced the call goes — and it is not enough on its own,
            // which is T043: a block is not always one region, and the walk
            // gives back the regions it owns while another stays read-only.
            // The record goes only for a block the walk agrees is writable
            // now, as [`unguard_blocks`] asks of the blocks it gives back.)
            for &block in &back {
                if make_writable(&[block]) && regions_writable(block) {
                    g.desynced.remove(&block);
                } else {
                    // (One Windows refused, or a region of it the give-back did
                    // not touch is read-only still: the block is read-only and
                    // no longer one of ours to call guarded, so the handler's
                    // record is the only thing that says why — made here
                    // whatever opened it, or the write after it is declined
                    // with nothing to know it by.)
                    g.desynced.insert(block);
                }
            }
        }
    }
    cover_here(shard, &viewed);
}

/// Makes `[from, to)` read-only and notes it, with the shard's lock held:
/// the path of every protection before `VICTORY_PROTECT_OFFLOCK` (`=0`), and
/// of a block whose page the title shows elsewhere, whose other views are
/// taken with it by [`cover_here`] once the lock is given back.
fn protect_here(g: &mut Guards, from: usize, to: usize, viewed: &mut Vec<usize>) {
    // Ahead of the protection (`PROTECTED`), as it was before: a fault that
    // comes once the page is read-only waits for this shard's lock, and finds
    // the block noted.
    for block in from..to {
        PROTECTED.set(block);
    }
    if set_read_only(from, to) {
        // (After the call, not before: a store of the title's that lands
        // while Windows is asked — the page writable until the last moment of
        // it — would be taken for clean otherwise.)
        g.protected.insert_all(from..to);
        seen_elsewhere(g, from, to, viewed);
        for block in from..to {
            // (Noted guarded by our hand: nothing of an open racing a call is
            // left of it.)
            g.desynced.remove(&block);
        }
    } else {
        for block in from..to {
            PROTECTED.clear(block);
        }
    }
}

/// Whether a run no other view of whose page shares is made read-only with
/// the shard's lock given back (`VICTORY_PROTECT_OFFLOCK`; `=0`: every
/// protection under the lock, as it was before it).
///
/// A `VirtualProtect` under Wine is a server round trip, some 20 to 50 µs, and
/// the guards make 254 of them for a frame of the prologue (361 blocks of
/// 5,776 pages), 17.6 ms of the frame with the shard's lock held — while every
/// other asking of the same shard waited for it (the per-shard line of
/// [`lock_waits`] prints the blocked time, and is where this shows).
///
/// What the lock is for is the decision, not the call: which blocks are to be
/// made read-only (and which of them by way of another view of their page),
/// and which may be noted clean. The call changes nothing of that state, so
/// it is made with no lock held, and the blocks are noted clean at the next
/// one only if nothing has opened them since — every path that gives write
/// access back takes a block out of `PROTECTED` and `protected` under the
/// shard's lock, and the claim (`Guards::protecting`) keeps every other asking
/// off them until that note is made. A block whose page is shown elsewhere
/// keeps its protection under the lock: the ViewsStep that covers its other
/// views ([`cover_here`]) is what keeps a write through one of them from
/// landing between the two halves, and moving the protection out of the lock
/// would widen the window between this view's protection and its cover.
fn protect_off_lock() -> bool {
    crate::toggled!("VICTORY_PROTECT_OFFLOCK")
}

/// The number of the next claim of blocks whose protection is asked with no
/// lock held ([`Guards::protecting`]).
static CLAIMS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// See [`CLAIMS`].
fn next_claim() -> u64 {
    CLAIMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Of this shard's blocks `[from, to)`, those read-only by our hand: the ones
/// whose page the title shows at another address are noted guarded together
/// with those views (`alias_noted`, so that an open of any of them tells every
/// view written, even before the cover below has been made), and go in
/// `viewed`, to be taken with them by [`cover_here`]; the rest are noted clean,
/// as one view's page needs no other to be read-only with it.
///
/// The census of views is read under the shard's lock (`g`), as it was before
/// the state was sharded, and after the protection that `PROTECTED` was noted
/// ahead of — so that a view of the page mapped meanwhile is seen by one of
/// the two ([`views_mapped`] looks for `PROTECTED` on the views it is told of
/// after the census has them; this looks at the census after `PROTECTED`).
/// A block another asking is applying the protection of with no lock held is
/// left to it (`Guards::protecting`, [`apply_runs`]): its page is writable
/// until that asking's call is made, so noting it clean here would be noting
/// it clean before it is read-only. `[from, to)` in address order, within this
/// shard.
fn seen_elsewhere(g: &mut Guards, from: usize, to: usize, viewed: &mut Vec<usize>) {
    let mut shown = elsewhere(from * BLOCK, (to - from) * BLOCK).into_iter().peekable();
    for block in from..to {
        if !g.protected.contains(block) || g.protecting.contains_key(&block) {
            continue;
        }
        // (Both in address order: a page shown elsewhere is passed as the
        // blocks are.)
        while shown.peek().is_some_and(|(page, _)| page / BLOCK < block) {
            shown.next();
        }
        if shown.peek().is_some_and(|(page, _)| page / BLOCK == block) {
            alias_noted(g, block);
            viewed.push(block);
        } else {
            g.clean.insert(block);
        }
    }
}

/// Views of one page past which its views are not guarded together.
pub(crate) const MANY_VIEWS: usize = 64;

/// Whether all the views of a guarded page are guarded together
/// (`VICTORY_VIEW_GUARD`).
fn view_guard() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_VIEW_GUARD").is_none_or(|v| v != "0"))
}

/// Diagnostics: blocks guarded together with their other views, blocks
/// opened because another view of theirs was written, and blocks opened
/// because a view of theirs was mapped; since the start.
#[cfg(feature = "diagnostics")]
pub(crate) static ALIASES: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// Of the blocks of `viewed` (this shard's), those read-only by our hand whose
/// page the title shows at other addresses: every other view of the page is
/// made read-only too, and the block is then noted clean — both halves in one
/// [`ViewsStep`], which no open of any of those views can come between (it is
/// the step the one mutex of before took them in).
///
/// Where one view cannot be made read-only (the kernel writes through it, the
/// runtime is changing it, a heap in place must stay writable, or it is memory
/// of our own), a write through it would not be seen: the block is not clean,
/// and is told as written at every asking, until it can be.
///
/// Called with no shard's lock held: the step takes them one at a time itself
/// (the block's own state may be of any shard, as its other views' are).
fn cover_here(shard: usize, viewed: &[usize]) {
    for &block in viewed {
        // The state may have moved since the plan: another asking, or a write
        // of the title's, may have opened it.
        if !Guards::lock(shard).protected.contains(block) {
            continue;
        }
        let _step = ViewsStep::take();
        #[cfg(feature = "diagnostics")]
        ALIASES[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut covered = true;
        for (page, others) in elsewhere(block * BLOCK, BLOCK) {
            debug_assert_eq!(page / BLOCK, block);
            for other in others {
                covered &= protect_alias(other / BLOCK);
            }
        }
        let mut g = Guards::lock(shard);
        if !g.protected.contains(block) {
            continue;
        }
        alias_noted(&mut g, block);
        if covered {
            g.clean.insert(block);
        } else {
            g.clean.remove(block);
        }
    }
}

/// Makes `block` read-only: another view of a page a copy is about to take
/// through its own, so that a write through this one faults too. It is not
/// noted clean: the copies of title memory at this view have not taken the
/// page ([`guard`] tells such a block as written, then notes it clean). One
/// that is clean stays so: had the page been written since its copies took it,
/// [`open_fault`] would have opened it.
///
/// *Whether it is read-only by our hand now* — its own shard's lock taken for
/// the look and the call (one at a time: the caller holds [`ViewsStep`], which
/// takes no two).
fn protect_alias(block: usize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READONLY, PAGE_READWRITE, VirtualProtect};
    let mut g = Guards::lock(shard_of(block));
    alias_noted(&mut g, block);
    // (A block whose protection is being asked with no lock held
    // ([`apply_runs`], `VICTORY_PROTECT_OFFLOCK`) is no view of a page shown
    // elsewhere — a page shown at more than one address is protected under the
    // lock — and were the census to have given it one since, it is writable
    // until that asking's call is made: not covered.)
    if g.protecting.contains_key(&block) {
        return false;
    }
    if g.protected.contains(block) {
        return true;
    }
    // (Nor a block found to hold memory of our own, [`Held`]; nor one at home
    // the host has a heap on and must stay writable — born `73d7b69`: the
    // kernel refused every submission once a page of such a heap was
    // read-only, the device lost at the scene change after the intro.)
    if g.left_alone(block)
        || g.rests(block, rest())
        || g.foreign.contains(&block)
        || crate::inplace::home_stays_writable(block * BLOCK, BLOCK)
    {
        return false;
    }
    // Ahead of the protection.
    PROTECTED.set(block);
    let mut old = 0;
    #[cfg(feature = "diagnostics")]
    let started = std::time::Instant::now();
    // SAFETY: title view memory; only its protection changes.
    let done = unsafe { VirtualProtect((block * BLOCK) as *const _, BLOCK, PAGE_READONLY, &mut old) } != 0;
    #[cfg(feature = "diagnostics")]
    {
        tally(5, 1);
        tally(8, started.elapsed().as_nanos() as u64);
        more(3, 1);
    }
    if done && matches!(old, PAGE_READWRITE | PAGE_READONLY) {
        g.protected.insert(block);
        // (Read-only by our hand: nothing of an open racing a call is left of
        // it.)
        g.desynced.remove(&block);
        #[cfg(feature = "diagnostics")]
        crate::faultbook::note(crate::faultbook::What::Alias, block, 0, 0);
        return true;
    }
    if done {
        // Not for us to guard: as it was.
        let mut old = old;
        // SAFETY: as above.
        unsafe { VirtualProtect((block * BLOCK) as *const _, BLOCK, old, &mut old) };
    }
    PROTECTED.clear(block);
    false
}

/// Gives write access back to `blocks`, guarded ones.
///
/// One lock at a time, and only that shard's blocks: their state is cleared
/// before the first may be written (a write through one is a write of the
/// others' bytes), and Windows is asked for one run of blocks that follow one
/// another where it was asked for each.
///
/// A give-back that does not come back leaves a block read-only with no entry
/// and no bit of ours; it is recorded here, per block, in
/// [`Guards::desynced`] — the record the handler's fallback takes such a block
/// by ([`desynced_block`]), as [`open_fault`] keeps it for the same refusal.
/// Which blocks came back is asked of the blocks ([`regions_writable`]), never
/// taken from the give-back's one answer for the group.
///
/// Blocks of a page the title shows at more than one address are a guarded
/// view's: what calls this with such blocks holds the views' step
/// ([`ViewsStep`], [`views_mapped`], [`title_memory_regrouped`]), so that no
/// cover of theirs notes the page clean once it is writable here.
/// ([`Held`]'s end calls it with memory of our own, which is no view of the
/// title's and has no other view to tell.)
fn unguard_blocks(blocks: &[usize]) {
    if blocks.is_empty() {
        return;
    }
    let mut all = blocks.to_vec();
    all.sort_unstable();
    all.dedup();
    for (shard, group) in by_shard(all) {
        let mut g = Guards::lock(shard);
        for &block in &group {
            g.protected.remove(block);
            g.clean.remove(block);
            unpublish(block, Why::Unguard);
        }
        // ([`make_writable`] counts its own time, which the asks line prints
        // as changing protections.) Its answer is the group's — one bool for
        // every block of it — so a refusal is asked of the block: of a group a
        // run Windows refused, some blocks come back and some not, and one it
        // did not reach is read-only now with no entry, no bit and, without a
        // record, nothing of the guards' to know it by. Every store after it
        // is declined the same silent way, and this is the only place that
        // sees the refusal. What did come back is left alone: a record there
        // is one the fallback would take a writable block by. A region walk
        // that could not look answers not-writable, so such a block is
        // recorded too, never dropped ([`Regions`]).
        if !make_writable(&group) {
            for &block in &group {
                if regions_writable(block) {
                    continue;
                }
                // (As the handler's own refusal leaves a block: nothing of the
                // page clean or published for a copy to trust, and the record
                // exact — read-only, no entry, no bit, the page shown once,
                // which is the provenance [`desynced_block`] asks.)
                g.clean.remove(block);
                unpublish(block, Why::UnguardRefused);
                g.desynced.insert(block);
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    more(4, blocks.len() as u64);
}

/// Whether the un-guard asks Windows for a run of blocks that follow one
/// another in one call, as the guard does ([`set_read_only`])
/// (`VICTORY_OPEN_RUNS=0`: one call a block, as it was before).
///
/// A run of guarded blocks is one protection: ours. The call is made, and
/// the protection Windows reports for the run (its first block's) is what
/// tells whether that is so — and where it is not, the run is put back as it
/// was and asked for a block at a time, so a hole, a placeholder or a page
/// the runtime took keeps its own protection as before.
fn open_runs() -> bool {
    crate::toggled!("VICTORY_OPEN_RUNS")
}

/// Gives write access back to `blocks`, guarded ones: one region query and
/// one `VirtualProtect` for each run of blocks that follow one another
/// ([`open_runs`]), as for the guard. A mixed or holed run goes a block at a
/// time. Whether every one of
/// them got it: a caller that goes on to the store must know (a page it did
/// not open faults again on the same page).
///
/// (One run of blocks in one call was tried before and read better, but it
/// cost a `VirtualQuery` for every block whose range was not one committed
/// view — every hole, and every placeholder under Wine, which is most of what
/// a `fread` opens. That is a server round trip each, on the title's own
/// faulting threads, and run25 paid it 200–1,100 times a frame without a
/// counter of the file noticing: hence the [`tally`], which the asks line
/// prints as "changing protections" beside the calls that make blocks
/// read-only. The region query here is per run, not per block; the protection
/// call says whether the run is one of ours, and is put back and asked a block
/// at a time where it is not.)
///
/// Called with the shard's lock held, as the protection of a block we guard
/// is; `blocks` in order, no repeats.
fn make_writable(blocks: &[usize]) -> bool {
    make_writable_with(blocks, |_| {}, false)
}

/// [`make_writable`] for the all-view recovery of a `desynced` record. With
/// no protection bit left, each block re-proves its base view before any
/// whole-block give-back; a protected block keeps the old fast path.
fn make_writable_recorded(blocks: &[usize]) -> bool {
    make_writable_with(blocks, |_| {}, true)
}

/// [`make_writable`], telling `back` each block whose write access came back —
/// which, of a group a run was refused over, is not all of them: the answer is
/// one bool for the group, and half of a group can be openable (a run Windows
/// refuses is asked for a block at a time, and one of those can refuse too).
/// `open_fault`'s count and its records are per block, so they are taken here
/// rather than from the bool.
fn make_writable_with(blocks: &[usize], mut back: impl FnMut(usize), recorded: bool) -> bool {
    if blocks.is_empty() {
        return true;
    }
    // (Tests only: a give-back Windows refuses, for one call — the page stays
    // read-only and the caller must not go on as if it were writable.
    // [`seams::give_back_fails`].)
    #[cfg(test)]
    if seams::give_back_fails(blocks) {
        return false;
    }
    #[cfg(feature = "diagnostics")]
    let started = std::time::Instant::now();
    // (Every one of them: a caller that goes on with the write access of a
    // block that did not get it faults on the same page again.)
    let mut all = true;
    let mut counted = |block| {
        #[cfg(feature = "diagnostics")]
        more(4, 1);
        back(block);
    };
    let give_back = |block| {
        if recorded { writable_one_recorded(block) } else { writable_one(block) }
    };
    if !open_runs() || recorded {
        for &block in blocks {
            if give_back(block) {
                counted(block);
            } else {
                all = false;
            }
        }
    } else {
        for (from, to) in runs_of(blocks) {
            if writable_run(from, to) {
                for block in from..to {
                    counted(block);
                }
            } else {
                // Not ours to give back as one (a block of the run is other
                // memory's now, and the run was put back as it was — or the run
                // is no one region: a view the host has unmapped in part leaves
                // a hole in its block, and a call over the whole of the block
                // is refused). Asked for a block at a time, as it was before,
                // and the answer is those blocks' own: the run's refused call
                // says nothing of the blocks that did come back — a consumer
                // that keeps a record of one that did not must not be told
                // "none of them" when every one of them did.
                for block in from..to {
                    if give_back(block) {
                        counted(block);
                    } else {
                        all = false;
                    }
                }
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    tally(8, started.elapsed().as_nanos() as u64);
    all
}

/// [`writable_one`] for a block recovered from a `desynced` record. The
/// protection bit proves a block we made read-only; without it the base view
/// is revalidated first, and a block whose base is a hole or another owner's
/// goes through the region-wise ownership checks instead.
fn writable_one_recorded(block: usize) -> bool {
    let start = block * BLOCK;
    if !PROTECTED.all(block, block + 1) && base_owner(start, start + BLOCK).is_none() {
        return writable_regions(block);
    }
    writable_one(block)
}

/// One block writable again: a region query and one `VirtualProtect` where
/// the block is one region; whether it came back (the call succeeded and what
/// it replaced was ours or already writable).
///
/// The region is asked every time, the `PROTECTED` bit notwithstanding: the
/// bit says the block was guarded by us, not that its protection is still one
/// region. A protection split after the guard — the title's own over one of
/// the block's pages, or a cut of ours — leaves the first page's protection
/// speaking for a tail that is not ours to make writable, and only the walk
/// sees it ([`regions_of`], which refuses a region of another's).
///
/// A block is not always one region: a title unmaps a view in part, and what
/// stays of the block is views of it and a hole between them — and a
/// `VirtualProtect` over the whole of it is refused. Then it is given back a
/// committed region at a time ([`writable_regions`]): the holes skipped,
/// memory that is not a view of the title's left as it is.
fn writable_one(block: usize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READONLY, PAGE_READWRITE, VirtualProtect};
    // (Tests only: one block's give-back refused after the others of its run
    // came back — [`seams::arm_partial_give_back`].)
    #[cfg(test)]
    if seams::partial_give_back_one(block) {
        return false;
    }
    let mut old = 0;
    // SAFETY: blocks we made read-only; only their protection changes.
    let mut back = false;
    let (start, end) = (block * BLOCK, (block + 1) * BLOCK);
    // (One region, asked of the region the block begins in: the first page's
    // protection is the whole block's only while that region reaches the
    // block's end. The bit is no evidence of that — a split protection, by
    // the title or by us, leaves it set — so it is not consulted here.)
    let one_region = allocation_at(start).is_some_and(|(_, region_end)| region_end >= end);
    unsafe {
        if !one_region {
            // (More than one region or allocation: the first page's old
            // protection does not speak for a foreign tail. Check each region
            // before changing any of them.)
            back = writable_regions(block);
        } else if VirtualProtect((block * BLOCK) as *const _, BLOCK, PAGE_READWRITE, &mut old) != 0 {
            if matches!(old, PAGE_READONLY | PAGE_READWRITE) {
                back = true;
            } else {
                // Not what we left there: the address is other memory's
                // (code's, say), which keeps its protection.
                VirtualProtect((block * BLOCK) as *const _, BLOCK, old, &mut old);
            }
        } else {
            // (The block is not one region — the host has unmapped a view in
            // part — or is gone. Given back by its regions.)
            back = writable_regions(block);
        }
    }
    // (As it was before: the bit goes with the give-back, back or not — a
    // block that did not get its write access is no longer one of ours to call
    // guarded, and the next asking plans it again.)
    PROTECTED.clear(block);
    back
}

/// [`writable_one`] for a block that is not one region: each committed view
/// region of it given back, one call a region — the holes skipped (a view the
/// host has unmapped in part leaves a placeholder, and there is nothing there
/// to make writable), memory that is not a view of the title's left as it is,
/// and a protection of the title's own (guarded, executable, inaccessible) not
/// touched. Whether every committed view region of it came back, and there was
/// one at all.
fn writable_regions(block: usize) -> bool {
    regions_of(block, true).writable()
}

/// Whether every committed view region of `block` is writable now — what
/// [`writable_one`] answers "back" with, region at a time, asked without
/// changing anything: a block that is two views and a hole is no block whose
/// base alone says whether it came back.
fn regions_writable(block: usize) -> bool {
    regions_of(block, false).writable()
}

/// An alias with no committed title region is gone and imposes no give-back;
/// an owned one must be writable before an all-view open resumes.
fn regions_absent_or_writable(block: usize) -> bool {
    regions_of(block, false).absent_or_writable()
}

/// The allocation owning `at` and the end of its current region, if any.
fn allocation_at(at: usize) -> Option<(usize, usize)> {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    #[cfg(test)]
    seams::note_query();
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    (n != 0).then_some((info.AllocationBase as usize, (info.BaseAddress as usize).saturating_add(info.RegionSize)))
}

/// Whether a committed region is title view memory the guards may touch.
/// The block's first allocation is one owner; the runtime's view reservation
/// and section census prove the others (a cut view may be mapped again under
/// another allocation base). A different section merely sharing the block is
/// none of those, and pages at home stay writable for their host heap.
fn owned_region(at: usize, end: usize, allocation: usize, owner: Option<usize>) -> bool {
    if crate::inplace::home_stays_writable(at, end.saturating_sub(at)) {
        return false;
    }
    Some(allocation) == owner
        || (end > at && in_view_space(at) && in_view_space(end - 1))
        || crate::inplace::shown_bytes(at, end.saturating_sub(at)) == Some(end.saturating_sub(at) as u64)
}

/// The first region's allocation if it is a view the guards may own. This is
/// the proof that distinguishes the base from a foreign tail; merely being
/// the block's first AllocationBase is not itself ownership.
fn base_owner(start: usize, end: usize) -> Option<usize> {
    let (allocation, region_end) = allocation_at(start)?;
    let region_end = region_end.min(end);
    (is_view(start, region_end) && !crate::inplace::home_stays_writable(start, region_end - start)).then_some(allocation)
}

/// The two facts a region walk answers: every owned committed region has the
/// requested state, and there was at least one such region. A block with no
/// owned committed region is absent, not a refused give-back.
///
/// There is a third answer, and it is not that one: a walk that could not look
/// at a region of the block — the query failed, or the region did not advance
/// it — answers `any: true, all: false`, so that the block is *present and not
/// proved writable* ([`writable`]) and never absent ([`absent_or_writable`]).
/// Unknown fails closed: a record kept for such a block stays, and an all-view
/// open does not admit a store onto memory it could not inspect.
#[derive(Clone, Copy)]
struct Regions {
    all: bool,
    any: bool,
}

impl Regions {
    fn writable(self) -> bool {
        self.all && self.any
    }

    /// Whether the block is one to skip — nothing of the title's committed
    /// there — or one whose every owned region is writable already. A walk
    /// that could not answer is neither: it is `any` without `all`, so it is
    /// as present and unwritable as a region we may not change.
    fn absent_or_writable(self) -> bool {
        !self.any || self.all
    }
}

/// [`writable_regions`] (`give`: the regions made writable) and
/// [`regions_writable`] (whether they are): the committed view regions of the
/// block, one at a time.
fn regions_of(block: usize, give: bool) -> Regions {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READONLY, PAGE_READWRITE, VirtualProtect, VirtualQuery,
    };
    let (start, end) = (block * BLOCK, (block + 1) * BLOCK);
    let owner = base_owner(start, end);
    let mut at = start;
    let mut all = true;
    let mut any = false;
    while at < end {
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
        if n == 0 {
            // (Could not look: present, and not proved writable — never absent.
            // A block read as absent here is a refusal record dropped and an
            // all-view open admitted onto memory nothing of it inspected.)
            return Regions { all: false, any: true };
        }
        let region_end = (info.BaseAddress as usize).saturating_add(info.RegionSize).min(end);
        if region_end <= at {
            // (A region that did not advance the walk: the same unknown, and
            // the same answer to it — the walk would never end otherwise.)
            return Regions { all: false, any: true };
        }
        if info.State == MEM_COMMIT {
            // (Tests only: a region the give-back's walk reads as not ours to
            // touch — the census losing a view's region between the guard and
            // the give-back, which is run110's block left as it was found
            // (T043, [`seams::region_skipped`]). Only the give-back is armed:
            // the walk that asks whether a block came back sees the region as it
            // is, and that is the proof the call sites take.)
            #[cfg(test)]
            if give && seams::region_skipped(at) {
                at = region_end;
                continue;
            }
            if owned_region(at, region_end, info.AllocationBase as usize, owner) {
                any = true;
                if give {
                    match info.Protect {
                        // (Given back already: nothing to do.)
                        PAGE_READWRITE => {}
                        PAGE_READONLY => {
                            let mut old = 0;
                            // SAFETY: a region of a view of the title's, read-only
                            // by our hand; only its protection changes.
                            let done = unsafe { VirtualProtect(at as *const _, region_end - at, PAGE_READWRITE, &mut old) } != 0;
                            if !done || !matches!(old, PAGE_READONLY | PAGE_READWRITE) {
                                if done {
                                    // (Not ours: put back as it was.)
                                    let mut was = old;
                                    // SAFETY: as above; what it was, put back.
                                    unsafe { VirtualProtect(at as *const _, region_end - at, old, &mut was) };
                                }
                                all = false;
                            }
                        }
                        // (A protection of the title's own, or a guard: not for us
                        // to change.)
                        _ => all = false,
                    }
                } else if info.Protect != PAGE_READWRITE {
                    all = false;
                }
            }
        }
        at = region_end;
    }
    Regions { all, any }
}

/// Blocks `[from, to)` writable in one call: whether Windows took them as
/// one (and every block of them is noted writable if so).
///
/// The protection it reports is the run's first block's, and a run of blocks
/// we guard is one protection only while one region reaches the run's end —
/// which is asked of Windows every time. A protection split after the guard
/// (the title's own over one page of the run, or a cut of ours) makes the run
/// several protections while every `PROTECTED` bit of it still stands, and the
/// first block's protection does not speak for the rest: such a run is refused
/// before any call, and `make_writable` asks for it a block at a time.
/// Anything else it would report (code, a placeholder, memory the runtime gave
/// another use) is not ours to give back either, and the run is put back as it
/// was for [`writable_one`] to ask for a block at a time.
fn writable_run(from: usize, to: usize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READONLY, PAGE_READWRITE, VirtualProtect};
    // (Tests only: a run's give-back refused over a block one of them is not
    // to reach, so that `make_writable` asks for it a block at a time and one
    // of those comes back — the part that came back of a group
    // [`seams::arm_partial_give_back`] is for.)
    #[cfg(test)]
    if seams::partial_give_back_run(from, to) {
        return false;
    }
    // (One block goes through writable_one itself: no duplicate region query,
    // and its record-only ownership check applies.)
    if to == from + 1 {
        return writable_one(from);
    }
    let bytes = (to - from) * BLOCK;
    if !allocation_at(from * BLOCK).is_some_and(|(_, region_end)| region_end >= to * BLOCK) {
        // (A run may cross regions or owners, and the bits of it are no
        // evidence that it does not: a protection split under a guarded run
        // leaves them all set. The per-block path checks each block's regions;
        // one call over the run does not get to assume the first page speaks
        // for all of them.)
        return false;
    }
    let mut old = 0;
    // SAFETY: blocks we made read-only; only their protection changes.
    let ok = unsafe { VirtualProtect((from * BLOCK) as *const _, bytes, PAGE_READWRITE, &mut old) != 0 };
    if !ok {
        return false;
    }
    if matches!(old, PAGE_READONLY | PAGE_READWRITE) {
        for block in from..to {
            PROTECTED.clear(block);
        }
        return true;
    }
    let mut back = old;
    // SAFETY: as above; what it was, put back.
    unsafe { VirtualProtect((from * BLOCK) as *const _, bytes, old, &mut back) };
    false
}

/// Gives write access back to the guarded blocks of `[at, end)` and notes
/// them written; how many there were. The same physical pages at
/// every other view of them are written by that too (the write that faulted,
/// or is ours, `crate::host::copy_mapped`, goes through one view): they are
/// clean no longer, whether they are opened as well ([`open_one_view`]) or
/// not.
fn open(at: usize, end: usize) -> usize {
    open_fault(at, end, None, false, None).0
}

/// [`open`] with one attempt's read recorded in `seen` — the capture of T042,
/// asked for by [`came_back`]'s give-back alone. `seen` is filled at the locked
/// read `open_fault` already takes ([`Attempt`], [`Snapshot`]) and with the two
/// answers the `here` return drops.
fn open_seen(at: usize, end: usize, seen: &mut Seen) -> usize {
    open_fault(at, end, None, false, Some(seen)).0
}

/// [`open`]; `fault`: the block a write of the title's faulted on, noted
/// opened ([`Guards::opened`]) in the same step as the open; `kernel`: the
/// runtime is about to have the kernel write the range ([`kernel_writing`]),
/// so the census' guards come off and the range is noted as the kernel's here
/// too. Returns how many blocks of the range actually got their write access
/// back (a block Windows did not give back is not counted: of a group a run
/// was refused over, some can come back and some not), whether the faulting
/// block was noted, the parts noted as the kernel's, and whether any block of
/// the range was refused — the handler's to act on ([`on_write`]: a page
/// writable at one view and read-only at another is not one a store may go on
/// onto).
///
/// A block the give-back did not reach is left read-only and recorded in
/// [`Guards::desynced`] — the record is what the handler's fallback takes it
/// by ([`desynced_block`], [`open_every_view`]) — and nothing that did come
/// back is taken again: the copy paths go on with the part of a range that is
/// open (`read_sparse`, `read_pieces`).
///
/// `seen`: one attempt's read and answers (T042), filled only for the
/// one-block range [`came_back`] asks about, at the shard lock this function
/// already takes and **before** the open below removes `clean`/`protected` or a
/// refusal records `desynced` — so the memberships are what the attempt found.
/// Every other caller passes `None`, and nothing about the open changes.
///
/// Two steps for each part of the range, one shard's lock at a time: every
/// view of the pages opened there is told its bytes change (its `clean` taken
/// from its own shard's state, whether that is this shard or another), and
/// only then is the write access given back ([`make_writable`], with that
/// shard's lock held, as before). A page the title shows at more than one
/// address is taken in one [`ViewsStep`] with all its views, so that no cover
/// of it comes between the two — a copy told a block is clean must not find a
/// view of its page writable. (A page shown once needs none of that: its
/// block is the only view, and the two steps are this shard's alone.) A block
/// opened and not yet told does not rest, so the next asking guards it again
/// and the title faults on it once more (run25's guard faults, +95 % on a
/// +40 % workload).
fn open_fault(
    at: usize,
    end: usize,
    fault: Option<usize>,
    kernel: bool,
    mut seen: Option<&mut Seen>,
) -> (usize, bool, Vec<(usize, usize, usize)>, bool) {
    let (first, last) = (at / BLOCK, end.div_ceil(BLOCK));
    if first >= last {
        return (0, false, Vec::new(), false);
    }
    // (T042: the one block an attempt is of. `came_back` asks `open(at, at + 1)`
    // with no `fault`, so the range — not the fault argument — is what fixes it.)
    let captured = at / BLOCK;
    let one = open_one_view();
    // Only an unbookmarked title fault needs the alias census. Read its own
    // protection and recovery record in ONE shard-lock pass; a recorded fault
    // stays with the established all-view recovery.
    let alias_candidate = fault.is_some_and(|block| {
        let g = Guards::lock(shard_of(block));
        !g.protected.contains(block) && !g.desynced.contains(&block)
    });
    let fault_aliases = fault.filter(|_| alias_candidate).map_or_else(Vec::new, |block| {
        crate::inplace::pages_of(block * BLOCK)
    });
    // A census-proven alias needs the same serialization as a bookkeeping one:
    // cover_here must not mark an alias clean between our invalidation and the
    // give-back. A census containing only the fault view itself needs no step:
    // its block is off `protected`, so cover_here cannot protect an alias.
    let fault_has_alias = fault.is_some_and(|block| fault_aliases.iter().any(|other| other / BLOCK != block));
    let _views = if fault_has_alias {
        Some(ViewsStep::take())
    } else {
        views_step_over(first, last)
    };
    let mut here = 0;
    let mut faulted = false;
    let mut fault_back = false;
    let mut refused_any = false;
    let mut kernel_noted: Vec<(usize, usize, usize)> = Vec::new();
    for (shard, from, to) in segments(first, last) {
        // What this part of the range has guarded, and every view of the pages
        // of those: the pages' other views are read-only too, and their copies
        // are this memory's (the census has them; it takes no lock of ours).
        let (mine, mut told) = {
            let g = Guards::lock(shard);
            let mine: Vec<usize> = g.protected.range(from..to).collect();
            // (T042: what this attempt's read found, in the same lock and
            // before anything below takes the entry or `clean` out and before a
            // refusal records `desynced`. `known` is true: the lock is held.)
            if let Some(seen) = seen.as_deref_mut()
                && (from..to).contains(&captured)
            {
                seen.attempt.entry = mine.contains(&captured);
                seen.attempt.desynced = g.desynced.contains(&captured);
                seen.snapshot = Snapshot {
                    marks: Marks::of(&g, captured),
                    watched: watched(captured),
                    in_flight: IN_FLIGHT.any(captured, captured + 1),
                };
            }
            let mut told = mine.clone();
            for block in g.aliased.range(from..to) {
                for other in crate::inplace::pages_of(block * BLOCK) {
                    told.push(other / BLOCK);
                }
            }
            (mine, told)
        };
        // `mine` revalidates the early census decision against a protection
        // that landed meanwhile. Restrict the fault to its own segment so a
        // future multi-block fault range cannot open/count it more than once.
        let alias_fault = fault.filter(|block| alias_candidate && (from..to).contains(block) && !mine.contains(block));
        if alias_fault.is_some() {
            told.extend(fault_aliases.iter().map(|other| other / BLOCK));
        }
        told.sort_unstable();
        told.dedup();
        #[cfg(feature = "diagnostics")]
        let mine_len = mine.len();
        // (Their bytes change, and before the first of them can be written:
        // each in its own shard's state, one lock at a time. What was guarded
        // together with them is not from now on — a cover says so again, and
        // until then these pages are told written at every asking.)
        for (shard_of_block, group) in by_shard(told.clone()) {
            let mut g = Guards::lock(shard_of_block);
            for block in group {
                g.clean.remove(block);
                unpublish(block, Why::FaultTold);
                if !one {
                    alias_forgotten(&mut g, block);
                }
            }
        }
        // (The answer counts this range's blocks, not aliases opened with
        // them; `open` can reach views at other addresses below.)
        let mut range = mine.clone();
        let mut open: Vec<usize> = mine;
        let proof_fault = alias_fault.filter(|block| !open.contains(block));
        let mut protected_alias = false;
        if !one || proof_fault.is_some() {
            // One pass over the groups: all-view opens every protected alias;
            // one-view only takes the alias's protected ENTRY as proof. A bit
            // alone is set before the protection call and is not proof enough.
            for (shard_of_block, group) in by_shard(told) {
                let g = Guards::lock(shard_of_block);
                if let Some(block) = proof_fault {
                    protected_alias |= group.iter().any(|other| *other != block && g.protected.contains(*other));
                }
                if !one {
                    open.extend(group.into_iter().filter(|block| g.protected.contains(*block)));
                }
            }
        }
        // A protected alias proves this page is guarded. One-view mode leaves
        // that alias protected; all-view opened it above. With no protected
        // alias this adds nothing, so title-owned read-only memory is declined.
        if let Some(block) = proof_fault {
            if protected_alias {
                open.push(block);
                // This block IS in the caller's range, unlike an alias opened
                // incidentally: count its give-back for journaling/metrics.
                range.push(block);
            }
        }
        open.sort_unstable();
        open.dedup();
        range.sort_unstable();
        range.dedup();
        #[cfg(feature = "diagnostics")]
        ALIASES[1].fetch_add(open.len().saturating_sub(mine_len) as u64, std::sync::atomic::Ordering::Relaxed);
        for (shard_of_block, group) in by_shard(open) {
            let mut g = Guards::lock(shard_of_block);
            for &block in &group {
                g.protected.remove(block);
                g.clean.remove(block);
                // (Opened: whatever the batch had of it is gone with the
                // write access — no span covers a writable block.)
                g.covered.remove(block);
                alias_forgotten(&mut g, block);
                unpublish(block, Why::FaultOpened);
                // (A title's write opening a block a protection call is over:
                // when that call lands the block is read-only again with no
                // bit or entry of ours, and the write after it is the
                // handler's to open ([`desynced_block`]). Ours, or the
                // kernel's — `fault` is `None` — is no such state, and one
                // opened now is no longer desynced either way.)
                if fault == Some(block) && IN_FLIGHT.any(block, block + 1) {
                    g.desynced.insert(block);
                } else {
                    g.desynced.remove(&block);
                }
            }
            // (Which of them got it: the group's answer is one bool, and of a
            // run Windows refused some can come back and some not — the count
            // and the record are per block, not for the group. `reached` is the
            // per-block half of that answer, which the record needs: a block
            // the give-back did not reach keeps its record whatever the walk
            // says of the regions it can see (T043).)
            let mut back_count = 0usize;
            let mut fault_came_back = false;
            let mut reached: Vec<usize> = Vec::new();
            let all = {
                let mut note = |block: usize| {
                    back_count += usize::from(range.contains(&block));
                    fault_came_back |= fault == Some(block);
                    reached.push(block);
                };
                make_writable_with(&group, &mut note, false)
            };
            here += back_count;
            fault_back |= fault_came_back;
            if !all {
                // (What the call did not reach, asked rather than derived: a
                // block of the group that is not writable now is one it left
                // read-only. Read-only with no entry, no bit and the open on
                // record is what the handler's fallback takes it by
                // ([`desynced_block`], [`open_every_view`]) — and nothing that
                // did come back is taken again: the copy paths go on with it.
                // Two facts go into one record: that the give-back reached the
                // block, and that the walk agrees it is writable now. Either
                // alone is one answer trusted for a block that is not always
                // one region (T043).)
                refused_any = true;
                for &block in &group {
                    if reached.contains(&block) && regions_writable(block) {
                        // (A record an in-flight protection call made before
                        // this open is spent where the block actually came
                        // back; it is not a refusal record any more.)
                        g.desynced.remove(&block);
                    } else {
                        g.desynced.insert(block);
                    }
                }
            }
        }
        // (The runtime's own kernel write, in this same step and after the
        // write access is back: Windows takes a `PAGE_GUARD` off with
        // `PAGE_READWRITE`, so a page still read-only by our hand would be
        // left open and taken for clean — and one guarded again before the
        // kernel is let in would make its write fail.)
        if kernel {
            let mut g = Guards::lock(shard);
            let (from_at, to_at) = ((from * BLOCK).max(at), (to * BLOCK).min(end));
            crate::census::disarm(from_at, to_at - from_at);
            // Nothing known of them stands while they are left alone.
            let absent: Vec<usize> = g.absent.range(from..to).collect();
            for block in absent {
                g.absent.remove(block);
                if g.held.remove(block) {
                    unpublish(block, Why::FaultKernel);
                }
            }
            g.kernel.push((from, to));
            kernel_noted.push((shard, from, to));
        }
    }
    // (The faulting block reported opened now that its write access is back —
    // and only while nothing has taken it back since: an asking that re-guarded
    // it between the give-back and this note has it read-only and clean again,
    // and it is no open of ours. Nothing of the range that did come back is
    // taken again ([`refused_any`] is the handler's, not ours: the copy paths
    // go on with the part of a range that is open).)
    if fault_back {
        if let Some(block) = fault {
            let mut g = Guards::lock(shard_of(block));
            // (Noted only while nothing has re-guarded it since: an asking that
            // covered it between the give-back and this note has it read-only
            // and clean again, and it is no open of ours. That is the whole of
            // the question — the give-back already said it is writable, and a
            // query here would be one per fault.)
            if !g.protected.contains(block) && !PROTECTED.any(block, block + 1) {
                g.opened(block);
                faulted = true;
            }
        }
    }
    // (T042: what this attempt asked. `here` is 0 or 1 for the one-block range
    // `came_back` asks about — a multi-block range is no attempt's.)
    if let Some(seen) = seen.as_deref_mut() {
        seen.attempt.opened = u8::from(here != 0);
        seen.attempt.refused = refused_any;
    }
    (here, faulted, kernel_noted, refused_any)
}

/// Before our own write into title memory `[at, at + len)` through the
/// kernel (which does not fault into our handler): opens its guarded blocks.
/// The runtime calls it (as `kernel_will_write`) before the title's kernel
/// reads into its own memory.
pub fn writing(at: usize, len: usize) {
    // The length is the title's (`fread`'s size times count, saturated).
    let last = at.saturating_add(len).div_ceil(BLOCK);
    if !light() || PROTECTED.any(at / BLOCK, last) {
        let opened = open(at, at.saturating_add(len));
        #[cfg(feature = "diagnostics")]
        {
            tally(6, opened as u64);
            crate::faultbook::note(crate::faultbook::What::Ours, at / BLOCK, last, opened as u64);
        }
        let _ = opened;
    }
    // A placed texture there changes with no descriptor written.
    crate::descriptor::host::remapped(at, len);
}

/// The kernel writes title memory `[at, at + len)` until what this returns
/// is dropped ([`kernel_writing`]).
pub struct KernelWrite(Vec<(usize, usize, usize)>);

/// The runtime is about to have the kernel write title memory
/// `[at, at + len)` (a file read): its guarded blocks are opened, as by
/// [`writing`], and no refresh guards them again before what this returns is
/// dropped, at the end of that call. One that did would make the kernel's
/// write fail (the kernel does not fault into our handler): a read cut
/// short, which the title takes for what the file holds.
pub fn kernel_writing(at: usize, len: usize) -> KernelWrite {
    // ([`open_fault`] gives the range's write access back, takes the census'
    // guards off and notes the parts as the kernel's, one part at a time and
    // each in one step under its shard's lock.)
    let (_, _, noted, _) = open_fault(at, at.saturating_add(len), None, len != 0, None);
    crate::descriptor::host::remapped(at, len);
    KernelWrite(noted)
}

/// For the census ([`crate::census::arm`]): runs `f` holding the guards
/// alone, so that no block's protection changes meanwhile; `f` is given
/// whether the block of an address is ours to leave alone (read-only by our
/// hand, or about to be, or being written by the kernel for the title).
pub(crate) fn census_arm(f: impl FnOnce(&dyn Fn(usize) -> bool)) {
    // Every shard's lock, taken in ascending order and held while `f` runs:
    // what `f` does, putting `PAGE_GUARD` on 4 KiB pages of title memory,
    // must not run beside a change of a block's protection — in any shard, a
    // page's address being its own. This is the only place that holds more
    // than one, and everything else holds one at a time and never waits for a
    // second while holding it, so the order cannot be got wrong.
    let held: Vec<Held> = (0..shard_count()).map(Guards::lock).collect();
    let busy = |at: usize| {
        let block = at / BLOCK;
        let g = &*held[shard_of(block)];
        PROTECTED.any(block, block + 1)
            || g.protected.contains(block)
            || g.kernel.iter().any(|&(first, last)| (first..last).contains(&block))
    };
    f(&busy);
}

impl Drop for KernelWrite {
    fn drop(&mut self) {
        for &(shard, from, to) in &self.0 {
            let mut g = Guards::lock(shard);
            if let Some(i) = g.kernel.iter().position(|&r| r == (from, to)) {
                g.kernel.swap_remove(i);
            }
        }
    }
}

/// What `VICTORY_PAGE_WRITES` asks to be done with a write the guards do
/// not see once its bytes are there ([`title_memory_written`]), as bits:
/// 1, the guarded blocks under it are opened and count as written (host
/// copies of buffers and textures read through tables take them again);
/// 2, the placed textures picked by index that lie under it are due again;
/// 4, both also for reads to plain addresses when they have finished.
/// Unset or `guards`: bit 1 alone. `0`: nothing, counted only (the default
/// until run 199). `1`: bits 1 and 2. `slots`: bit 2 alone. `all`:
/// everything.
/// (Bit 1 by default: in every run 10,000 to 50,000 guarded blocks of host
/// copies lay under such writes and kept the bytes from before; runs 197
/// and 198 opened them, 9,766 and 10,796 blocks, with nothing worse for
/// it. Bit 2 makes texture slots due and is the one that flooded the
/// queue in an earlier form: still asked for by name.)
pub(crate) fn page_writes() -> u8 {
    static MODE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("VICTORY_PAGE_WRITES").as_deref().map(str::trim) {
        Ok("0") => 0,
        Ok("1") => 3,
        Ok("slots") => 2,
        Ok("all") => 7,
        _ => 1,
    })
}

/// Since the start: writes into physical pages through the runtime's own
/// views that landed at addresses the title has mapped (one for each run
/// of addresses); their bytes; guarded blocks that lay under them (host
/// copies that would otherwise keep the bytes from before); reads to
/// plain addresses that finished.
pub(crate) static WRITTEN: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// The bytes of a write the guards do not see are there: title memory
/// `[at, at + len)`. `pages`: DirectStorage wrote them into physical pages
/// through a view of the runtime's own, and this is an address where the
/// title has those pages mapped (no title address faulted, nothing was
/// mapped or unmapped; the shortcut this file's header names). Otherwise a
/// read to a plain address has finished, of which [`writing`] was told
/// before it began.
///
/// Upstream's c75fdba does the same for its trackers (its `Writing` marks
/// the pages once more when dropped; page destinations are reported at
/// each address showing them). Here it is counted always and acted on as
/// [`page_writes`] says. Called without the runtime's page-table lock;
/// takes the guards' lock, then, alone, the lock of the ranges kept for
/// the texture pass.
pub fn title_memory_written(at: usize, len: usize, pages: bool) {
    use std::sync::atomic::Ordering::Relaxed;
    if len == 0 {
        return;
    }
    let mode = page_writes();
    let end = at.saturating_add(len);
    if pages {
        WRITTEN[0].fetch_add(1, Relaxed);
        WRITTEN[1].fetch_add(len as u64, Relaxed);
    } else {
        WRITTEN[3].fetch_add(1, Relaxed);
        if mode & 4 == 0 {
            return;
        }
    }
    let mut guarded = 0;
    for (shard, from, to) in segments(at / BLOCK, end.div_ceil(BLOCK)) {
        let g = Guards::lock(shard);
        guarded += g.protected.range(from..to).count() as u64;
    }
    if pages {
        WRITTEN[2].fetch_add(guarded, Relaxed);
    }
    if mode & 1 != 0 && guarded != 0 {
        open(at, end);
    }
    // A placed texture there changed with no descriptor written.
    crate::descriptor::host::page_written(at, len);
}

/// The runtime mapped a view of the physical bytes `[offset, offset + len)`
/// of `section` (`crate::inplace::title_memory_view`): the view is
/// writable, so the same bytes guarded at another view must be checked
/// again - and are, the pages noted written, which also has the next check
/// guard the new view ([`cover`]).
pub(crate) fn views_mapped(section: usize, offset: u64, len: usize) {
    if !view_guard() {
        return;
    }
    let ranges = crate::inplace::views_of_section(section, offset, len);
    // (A block is noted in `PROTECTED` ahead of the look at its page's views
    // that did not find this one yet.)
    if !ranges.iter().any(|&(at, n)| PROTECTED.any(at / BLOCK, (at + n).div_ceil(BLOCK))) {
        return;
    }
    // (The step the views of a page are guarded in: no cover of theirs comes
    // between what is read below and the write access given back, and none
    // notes a block clean once one of its page's views is writable again.)
    let _step = ViewsStep::take();
    // All of them, once one is guarded: another may have been made clean
    // since that look, relying on those that are opened here. And all
    // together: none may be writable while another is clean (who asks about
    // that one by its bits takes no lock).
    let mut blocks: Vec<usize> = Vec::new();
    for &(at, n) in &ranges {
        for (shard, from, to) in segments(at / BLOCK, (at + n).div_ceil(BLOCK)) {
            let g = Guards::lock(shard);
            blocks.extend(g.protected.range(from..to));
        }
    }
    #[cfg(feature = "diagnostics")]
    ALIASES[2].fetch_add(blocks.len() as u64, std::sync::atomic::Ordering::Relaxed);
    // All of them before the first may be written: one shard's lock at a
    // time, and Windows asked with none held.
    unguard_blocks(&blocks);
}

/// The runtime is about to unmap a view of which it maps a part again at
/// once ([`title_memory_unmapping`] of all of it comes next): the title's
/// threads may write through that part before we are told of it
/// ([`views_mapped`]). What is guarded of its pages at other views is opened,
/// and not guarded again before the change is done ([`Remapping`]).
///
/// (For a view the title takes away in part, the runtime tells
/// [`title_memory_cut`] instead: what stays of it keeps what the guards know
/// of its blocks, instead of every copy of them being taken again.)
pub fn title_memory_splitting(at: usize, len: usize) {
    let others: Vec<usize> = elsewhere(at, len).into_iter().flat_map(|(_, others)| others).collect();
    if others.is_empty() {
        return;
    }
    // (One step: what is told written below and the write access given back
    // cannot come between a cover's protection of these pages and its note of
    // clean — nor can that cover see a page clean once a view of it is
    // writable here.)
    let _step = ViewsStep::take();
    // (The view itself too: the part that stays is read-only until then. And
    // all of them told as written before the first is writable.)
    for (shard, group) in by_shard(others.iter().map(|other| other / BLOCK).collect()) {
        let mut g = Guards::lock(shard);
        for block in group {
            g.clean.remove(block);
            unpublish(block, Why::Splitting);
        }
    }
    open(at, at.saturating_add(len));
    for other in others {
        open(other, other + BLOCK);
        if CHANGING.get().0 {
            note_changing(shard_of(other / BLOCK), other / BLOCK, other / BLOCK + 1, false);
        }
    }
}

/// Held shared by a read of title memory in place, and alone by the runtime
/// while it changes what title memory shows.
///
/// The runtime does not change a mapping in one step. To unmap one page of
/// a view it unmaps the whole view and maps what stays again
/// (`xmem.rs` `unmap`), and a view it maps is a reservation until the next
/// call commits it (`map`, then `commit`). For that moment pages the title
/// never gave up are "reserved, never committed", and a thread reading
/// them in place takes an access violation: run 71 in `Layout::detile`,
/// run 74 in the hash before it, both under `Staging::refresh_now`, which
/// had asked whether the texture was all mapped and been told yes. Asking
/// cannot help; not changing the mapping while such a read is under way
/// does.
static MAPPING: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// What the runtime holds while it changes what title memory shows
/// ([`title_memory_remapping`]).
pub struct Remapping(#[allow(dead_code)] std::sync::RwLockWriteGuard<'static, ()>);

impl Drop for Remapping {
    fn drop(&mut self) {
        views_change_done();
        // The change is done: what is there now may be guarded. (With
        // [`remap_lean`] the count of changes says so by itself,
        // [`changing_now`], and the guards' lock is not waited for.)
        if CHANGING.replace((false, false)).1 && !remap_lean() {
            for shard in 0..shard_count() {
                Guards::lock(shard).changing.clear();
            }
        }
        CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Whether the runtime's changes of mapping take the guards' lock less often
/// (`VICTORY_REMAP_LEAN`: `1` and `0` say so; unset it is on under Wine,
/// where the title's mapping calls are dear and where it was written for).
/// On: the end of a change does not take the lock to empty
/// [`Guards::changing`] (what is in it counts only while the change that put
/// it there is under way, [`changing_now`], and goes when the next change
/// notes its first blocks), and [`title_memory_regrouped`] takes it once for
/// the new part and the part that stays, not once for each. Every refresh
/// and every write fault of the title's wants that lock (745 waits of 58 us
/// a world frame in run av4), and a page mapped into a view beside it took it
/// five times.
fn remap_lean() -> bool {
    #[cfg(test)]
    if let Some(lean) = LEAN_IN_TEST.get() {
        return lean;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| match std::env::var("VICTORY_REMAP_LEAN").ok().as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => crate::host::on_wine(),
    })
}

#[cfg(test)]
thread_local! {
    /// What [`remap_lean`] answers for this thread's calls, whatever the
    /// host and the environment.
    static LEAN_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// [`CHANGES`] as it was when the blocks now in a shard's
/// [`Guards::changing`] were put there (odd: during a change); written under
/// that shard's lock. One for each shard: a change that notes blocks of one
/// shard does not make another's stale ones count.
static CHANGING_AT: [std::sync::atomic::AtomicU64; SHARDS] =
    [const { std::sync::atomic::AtomicU64::new(0) }; SHARDS];

/// Whether the change of mapping that put blocks in `shard`'s
/// [`Guards::changing`] is still under way: only then are they left alone
/// ([`Guards::left_alone`]).
fn changing_now(shard: usize) -> bool {
    use std::sync::atomic::Ordering::SeqCst;
    CHANGING_AT[shard].load(SeqCst) == CHANGES.load(SeqCst)
}

/// Notes blocks `[first, last)` as changing until this thread's change of
/// mapping is done ([`Remapping`], which it holds); `grow`: as one range with
/// the last noted where they follow it. What an earlier change left goes
/// first.
fn note_changing(shard: usize, first: usize, last: usize, grow: bool) {
    use std::sync::atomic::Ordering::SeqCst;
    let now = CHANGES.load(SeqCst);
    let mut g = Guards::lock(shard);
    if CHANGING_AT[shard].swap(now, SeqCst) != now {
        // (What an earlier change left here goes; another shard's goes when
        // it is next noted, [`changing_now`].)
        g.changing.clear();
    }
    CHANGING.set((true, true));
    match g.changing.last_mut() {
        Some(before) if grow && before.1 == first => before.1 = last,
        _ => g.changing.push((first, last)),
    }
}

/// How often the runtime began or ended a change of what title memory
/// shows: odd while one is under way.
static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

thread_local! {
    /// This thread holds [`Remapping`]; and put blocks in
    /// [`Guards::changing`].
    static CHANGING: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}

/// For [`again_after_change`]: to be asked before what may fail.
pub(crate) fn changes() -> u64 {
    CHANGES.load(std::sync::atomic::Ordering::SeqCst)
}

/// `f` failed to read or write title memory, at some time since [`changes`]
/// said `since`. If the runtime changed a mapping in that time, the pages
/// may have been away for that moment only ([`MAPPING`]): again, when the
/// change is done. Whether `f` did it.
pub(crate) fn again_after_change(since: u64, mut f: impl FnMut() -> bool) -> bool {
    let mut since = since;
    for _ in 0..4 {
        // (Tests only: what another thread finished between two attempts — a
        // change of mapping and, if the test asked, a re-guard of the block —
        // [`seams::between_attempts`]. Nothing is armed in a run.)
        #[cfg(test)]
        seams::between_attempts();
        let now = change_done();
        if now == since {
            return false;
        }
        since = now;
        if f() {
            return true;
        }
    }
    false
}

/// Returns when the change of a mapping that is under way, if one is, is
/// over (or has been going on for 2 ms): pages it took away for its moment
/// are back. Another may have begun.
pub(crate) fn change_over() {
    let now = changes();
    if now.is_multiple_of(2) {
        return;
    }
    let started = std::time::Instant::now();
    while changes() == now && started.elapsed().as_millis() < 2 {
        for _ in 0..50 {
            std::hint::spin_loop();
        }
    }
}

/// [`changes`], when no change is under way (or one has been for a second).
fn change_done() -> u64 {
    let mut tries = 0;
    let mut started = None;
    loop {
        let now = changes();
        if now.is_multiple_of(2) {
            return now;
        }
        tries += 1;
        if tries < 100 {
            std::hint::spin_loop();
            continue;
        }
        if started.get_or_insert_with(std::time::Instant::now).elapsed().as_secs() >= 1 {
            return now;
        }
        // SAFETY: gives the processor to another thread.
        unsafe { windows_sys::Win32::System::Threading::Sleep(u32::from(tries > 200)) };
    }
}

/// Faults of title threads that met a change of mapping and went on after
/// it ([`came_back`]).
static MET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// [`MET`]: accesses of title threads that fell into a change of mapping
/// and were made again after it, since the start.
pub fn remap_retries() -> u64 {
    MET.load(std::sync::atomic::Ordering::Relaxed)
}

/// A title thread's access to `at` (`write`: a write) faulted. Whether it
/// can be made now: if a change of mapping is under way, after it.
///
/// The console changes one page's mapping and no other's. Here the rest of
/// a view is unmapped and mapped again ([`MAPPING`]), and a title thread that
/// uses a page of it just then, which the title never gave up, faulted
/// ("reserved, never committed", or read-only for the moment between our
/// forgetting a guarded block and its unmapping). It waits here instead.
/// Memory that is not there with no change under way is not waited for.
///
/// `tail`: T042's capture of what the attempts answered, filled only when the
/// answer is `false` and only for the tail's own call; the read path passes
/// `None` and is unchanged.
fn came_back(at: usize, write: bool, tail: Option<&mut Tail>) -> bool {
    let mut tail = tail;
    // A fault of the thread that is changing the mapping is its own:
    // waiting for the change to be over would be waiting for itself.
    if CHANGING.try_with(|c| c.get().0).unwrap_or(true) {
        // (T042: no read was made, so there are no marks to print — only why.)
        if let Some(tail) = tail.as_deref_mut() {
            *tail = Tail::NotOpened;
        }
        return false;
    }
    // (T042: one slot per attempt — this first open and the wait's four — and
    // the last read's snapshot. Fixed size, no allocation, nothing appended.)
    let mut attempts = [Attempt::default(); ATTEMPTS];
    let mut made = 0u8;
    let mut last = Snapshot::default();
    let mut seen = Seen::default();
    let mut there = || {
        if !write {
            return readable_view(at);
        }
        // (A refresh may have guarded the page that came back.)
        seen.attempt = Attempt::default();
        let opened = open_seen(at, at + 1, &mut seen);
        last = seen.snapshot;
        if let Some(slot) = attempts.get_mut(usize::from(made)) {
            *slot = seen.attempt;
        }
        made = made.saturating_add(1);
        opened != 0 || writable(at)
    };
    let before = changes();
    if there() || again_after_change(before, &mut there) {
        MET.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return true;
    }
    if let Some(tail) = tail.as_deref_mut() {
        // (T042: the bound is the only way five attempts are made — one that
        // came back would have returned above — so `Four` is exactly "the wait
        // spent its four tries" and every shorter list stopped for want of a
        // change.)
        let ended = if usize::from(made) == ATTEMPTS { Ended::Four } else { Ended::NoChange };
        *tail = Tail::Opened { made, ended, attempts, marks_at: last };
    }
    false
}

/// [`came_back`] for a fault whose give-back left a `desynced` record. The
/// ordinary open used there only looks at `protected`; this recovery uses the
/// all-view fallback that knows the record, immediately and again after the
/// mapping change. It is never used for an ordinary title fault with no
/// refused give-back, so the negative desynced controls stay exact.
fn came_back_with_record(block: usize) -> bool {
    if CHANGING.try_with(|c| c.get().0).unwrap_or(true) {
        return false;
    }
    // (Only a complete all-view open admits the store. The fault view alone
    // being writable is the half-open state this recovery must repair.)
    let there = || open_every_view(block);
    let before = changes();
    if there() || again_after_change(before, there) {
        MET.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return true;
    }
    false
}

/// Whether `at` is in a committed page of a view that can be read.
fn readable_view(at: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_MAPPED, MEMORY_BASIC_INFORMATION, PAGE_READONLY, PAGE_READWRITE, VirtualQuery,
    };
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    n != 0
        && info.State == MEM_COMMIT
        && (info.Type == MEM_MAPPED || in_view_space(at))
        && matches!(info.Protect, PAGE_READONLY | PAGE_READWRITE)
}

/// Title memory that could not be written with what was to go there (what a
/// shader wrote, a title's copy): counted, and said at the 1st, 2nd, 4th, 8th
/// and so on. A page the title unmapped loses nothing by it; a page that is
/// there does.
pub(crate) fn lost(what: &'static str, at: usize, len: usize) {
    static LOST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = LOST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        let there = writable(at);
        tracing::warn!(n, what, at = format_args!("{at:#x}"), len, there, "title memory not written");
    }
}


/// The runtime is about to map, unmap or move physical pages of title
/// memory: until what it returns is dropped, no read of title memory in
/// place is under way and none begins ([`title_memory_reading`]). Taken
/// around the whole change, the unmapping and the mapping again.
pub fn title_memory_remapping() -> Remapping {
    // For the title's own threads ([`came_back`]).
    install();
    let met = MET.load(std::sync::atomic::Ordering::Relaxed);
    if met != 0 {
        static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if met >= 2 * SAID.load(std::sync::atomic::Ordering::Relaxed) {
            SAID.store(met, std::sync::atomic::Ordering::Relaxed);
            tracing::info!(met, "accesses of title threads that waited for a change of mapping");
        }
    }
    let changing = MAPPING.write().unwrap_or_else(|e| e.into_inner());
    CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    CHANGING.set((true, false));
    Remapping(changing)
}

/// What a read of title memory in place holds ([`title_memory_reading`]).
pub struct Reading(#[allow(dead_code)] std::sync::RwLockReadGuard<'static, ()>);

/// For reading title memory in place: until what it returns is dropped,
/// the runtime changes no mapping, so memory found mapped stays mapped.
/// Not to be taken twice by one thread, nor held across anything that
/// maps title memory.
pub fn title_memory_reading() -> Reading {
    Reading(MAPPING.read().unwrap_or_else(|e| e.into_inner()))
}

/// [`title_memory_reading`] if it can be had at once: `None` while the
/// runtime changes a mapping (or waits to), for a caller that has another
/// way to read and would rather not wait.
pub fn title_memory_reading_now() -> Option<Reading> {
    match MAPPING.try_read() {
        Ok(guard) => Some(Reading(guard)),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(Reading(e.into_inner())),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// The runtime mapped title memory `[at, at + len)`: what it shows is new,
/// so it is no longer guarded (nor known unmapped), and read-write.
///
/// The view is there before we are told of it, and a copy's refresh on
/// another thread may have guarded its blocks in between (it finds blocks
/// it knew absent committed, and holds [`GUARDS`], which we wait for).
/// Forgetting such a block and leaving it read-only would make the title's
/// next write to it an access violation nobody takes (`on_write` finds it
/// neither guarded nor writable) and a kernel read into it fail, so the
/// write access is given back.
pub fn title_memory_remapped(at: usize, len: usize) {
    views_changed(at, len);
    crate::texback::remapped(at, len);
    title_memory_changed(at, len);
    open(at, at.saturating_add(len));
}

/// The runtime is about to unmap title memory `[at, at + len)`: it is
/// nothing of ours any more. Its protection goes with it. Until the change
/// is done ([`Remapping`]) no refresh guards what is there: one that did
/// before the unmapping would leave the address guarded, clean and known by
/// its bits ([`PUBLISHED`]) with no view behind it.
pub fn title_memory_unmapping(at: usize, len: usize) {
    title_memory_unmapping_with_census(at, len, true);
}

/// [`title_memory_unmapping`], optionally leaving the census' views for the
/// caller to replace atomically after the guards have been given back
/// ([`title_memory_cut`]).
fn title_memory_unmapping_with_census(at: usize, len: usize, forget_views: bool) {
    views_changed(at, len);
    crate::texback::remapped(at, len);
    if len == 0 {
        title_memory_changed_with_census(at, len, forget_views);
        return;
    }
    let end = at.saturating_add(len);
    let (first, last) = (at / BLOCK, end.div_ceil(BLOCK));
    // (What of ours the range reaches — the guards' entries *and* the records
    // an open left read-only ([`Guards::desynced`]) — gathered before
    // [`title_memory_changed`] drops what says which views of their pages there
    // are. What it takes whole goes with the unmapping; what it takes in part
    // stays mapped, and cannot stay read-only with nothing saying it is ours.)
    let (mut whole, mut partial) = (Vec::new(), Vec::new());
    for (shard, from, to) in segments(first, last) {
        let g = Guards::lock(shard);
        let mut ours: Vec<usize> = g.protected.range(from..to).collect();
        ours.extend(g.desynced.range(from..to).copied());
        for block in ours {
            if block * BLOCK >= at && (block + 1) * BLOCK <= end {
                whole.push(block);
            } else {
                partial.push(block);
            }
        }
    }
    whole.sort_unstable();
    whole.dedup();
    partial.sort_unstable();
    partial.dedup();
    // (The blocks the range takes in part: every view of their pages is told
    // written and given back where the guards hold it read-only — or, where
    // Windows refuses, recorded — in one step, by the machinery a write into
    // them is opened by ([`open_every_view`]). Nothing of such a page is left
    // taken for current while any view of it is writable, and what stays
    // read-only keeps the record its next fault is taken by. Run before the
    // change drops the views, or the census has none of them to answer with.)
    let refused: Vec<usize> = partial
        .iter()
        .copied()
        .filter(|&block| !open_every_view(block))
        .collect();
    title_memory_changed_with_census(at, len, forget_views);
    // (The change forgets state over the cut range, including a record the
    // refused give-back just made. Put back exactly the refusals: a block that
    // came back needs no record, and the cut range is still committed here, so
    // asking its new census coverage would mistake every success for a
    // refusal.)
    for block in refused {
        Guards::lock(shard_of(block)).desynced.insert(block);
    }
    // (What the range takes whole is the host's from now: nothing of ours
    // stands over it — entry, bit, copy or record.)
    for (shard, from, to) in segments(first, last) {
        if CHANGING.get().0 {
            note_changing(shard, from, to, true);
        }
        // (A bit can exist without a shard entry while an off-lock
        // protection call is in flight. It goes with the unmapped range too,
        // whether the block was in `whole`, `partial`, or only this bitmap.)
        for block in from..to {
            PROTECTED.clear(block);
        }
        let mut g = Guards::lock(shard);
        for &block in whole.iter().filter(|block| (from..to).contains(*block)) {
            g.protected.remove(block);
            g.clean.remove(block);
            unpublish(block, Why::Unmapping);
            PROTECTED.clear(block);
            g.desynced.remove(&block);
        }
    }
}

/// The runtime is about to unmap the view `[at, at + len)` and to map it
/// again at once, in a view of another extent that shows the same pages at
/// the same addresses (views joined into one: `xmem.rs` `map_joined`). What
/// the guards know of its blocks stays; until the change is done
/// ([`Remapping`]) no refresh guards what is open there, nor takes the
/// placeholder it is for that moment for a hole of the title's.
/// [`title_memory_regrouped`] follows, or [`title_memory_remapped`] if the
/// host would not map it again.
///
/// False, and nothing is to be unmapped, if the kernel writes there now
/// ([`kernel_writing`]): its write would fail on the page that is away. (A
/// write that begins after this still can, as with any view the title has
/// unmapped in part; who reads into title memory tries again.)
pub fn title_memory_regrouping(at: usize, len: usize) -> bool {
    // (The view that comes in its place is tracked from its mapping on:
    // what the kernel knew of this one goes with it.)
    views_changed(at, len);
    if len == 0 || !CHANGING.get().0 {
        return true;
    }
    let (first, last) = (at / BLOCK, at.saturating_add(len).div_ceil(BLOCK));
    for (shard, from, to) in segments(first, last) {
        let g = Guards::lock(shard);
        if g.kernel.iter().any(|&(a, b)| a < to && from < b) {
            return false;
        }
    }
    for (shard, from, to) in segments(first, last) {
        note_changing(shard, from, to, true);
    }
    true
}

/// The runtime is about to unmap the view `[at, at + len)` of `section`
/// from `offset` on, and to map all of it again at once but
/// `[cut, cut + cut_len)`, which the title unmaps: in place of
/// [`title_memory_splitting`] and [`title_memory_unmapping`] of the whole
/// view, which have every copy of what stays taken again (with views joined,
/// `xmem.rs` `join_views`, a page unmapped is most often one of a view of
/// many). The parts that stay are views of their own from now on, as far as
/// the census goes, and keep what the guards know of them
/// ([`title_memory_regrouping`]); [`title_memory_regrouped`] follows for
/// each, or [`title_memory_remapped`] if the host would not map it again.
pub fn title_memory_cut(at: usize, len: usize, section: usize, offset: u64, cut: usize, cut_len: usize) {
    views_changed(at, len);
    let end = at.saturating_add(len);
    let (cut, cut_end) = (cut.clamp(at, end), cut.saturating_add(cut_len).clamp(at, end));
    // Give the old view back while the census still proves the whole block is
    // ours; leave that census here so the surviving views replace it in one
    // step below, with no uncovered interval in between.
    title_memory_unmapping_with_census(cut, cut_end - cut, false);
    // In one step: nobody who asks where a page is shown finds the parts
    // that stay missing.
    crate::inplace::views_regrouped(
        at,
        len,
        &[(at, cut - at, section, offset), (cut_end, end - cut_end, section, offset + (cut_end - at) as u64)],
    );
    // (Whatever the kernel writes there now: the title unmaps the view.)
    if CHANGING.get().0 {
        for (from, to) in [(at, cut), (cut_end, end)] {
            if from < to {
                for (shard, first, last) in segments(from / BLOCK, to.div_ceil(BLOCK)) {
                    note_changing(shard, first, last, false);
                }
            }
        }
    }
}

/// The runtime mapped `[at, at + len)` as one view of `section` from
/// `offset` on, of which only `[fresh, fresh + fresh_len)` shows anything
/// new: the rest shows the pages it showed before at the addresses it
/// showed them at, in a view of another extent (views joined into one, or
/// what stays of a view unmapped in part; [`title_memory_regrouping`] or
/// [`title_memory_cut`] came before the unmapping). For
/// [`title_memory_remapped`] and [`crate::title_memory_view`] of the whole,
/// which would have every copy of the unchanged part taken again.
///
/// The unchanged part is read-write again as far as the host knows, so the
/// blocks we had made read-only there are made so again, and keep what the
/// guards know of them.
// shortcut: between the view's mapping and this, a write of the title's to
// such a block is not seen (the console has no such moment); the block was
// read-only because nothing had written it since its copy, and the moment
// is that of a few protection calls. Noting those blocks written instead
// would close it at the price of every copy there being taken again.
pub fn title_memory_regrouped(at: usize, len: usize, section: usize, offset: u64, fresh: usize, fresh_len: usize) {
    views_changed(at, len);
    let end = at.saturating_add(len);
    let (fresh, fresh_end) = (fresh.clamp(at, end), fresh.saturating_add(fresh_len).clamp(at, end));
    // (The new part as [`title_memory_remapped`]; no shard's lock is held
    // from one part to the other — the census' lock is taken under a
    // shard's elsewhere too, [`open`], and the order is the same.)
    if fresh_end > fresh {
        if remap_lean() {
            // As [`title_memory_remapped`].
            crate::texback::remapped(fresh, fresh_end - fresh);
            title_memory_changed(fresh, fresh_end - fresh);
            open(fresh, fresh_end);
        } else {
            title_memory_remapped(fresh, fresh_end - fresh);
        }
    }
    // The views the census has there are those of before; in one step.
    crate::inplace::views_regrouped(at, len, &[(at, len, section, offset)]);
    for (from, to) in [(at, fresh), (fresh_end, end)] {
        if from >= to {
            continue;
        }
        // (Read-only again, under the shard's lock as any change of a
        // block's protection here: they were read-write again only because
        // the view was mapped anew, and the guards still hold them, clean.)
        let mut refused: Vec<usize> = Vec::new();
        for (shard, first, last) in segments(from / BLOCK, to.div_ceil(BLOCK)) {
            let mut g = Guards::lock(shard);
            // (Nothing there is a hole, whatever was noted in the moment it
            // was one.)
            let absent: Vec<usize> = g.absent.range(first..last).collect();
            for block in absent {
                g.absent.remove(block);
                if g.held.remove(block) {
                    unpublish(block, Why::Regrouped);
                }
            }
            let blocks: Vec<usize> = g.protected.range(first..last).collect();
            // One call for each run of blocks that follow one another.
            for (first, last) in runs_of(&blocks) {
                if !set_read_only(first, last) {
                    refused.extend(first..last);
                    for block in first..last {
                        g.protected.remove(block);
                        g.clean.remove(block);
                    }
                }
            }
        }
        if !refused.is_empty() {
            // As a write would leave them: open, and their pages not clean at
            // any other view. (In one step, so that no cover of them notes one
            // clean once one of its page's views is writable again.)
            refused.sort_unstable();
            let _step = ViewsStep::take();
            unguard_blocks(&refused);
        }
    }
    if fresh_end > fresh {
        // (The census has the view already.)
        views_mapped(section, offset + (fresh - at) as u64, fresh_end - fresh);
    }
}

/// The title is about to free or decommit memory of its own,
/// `[at, at + len)`, or with no length the whole allocation at `at`: what
/// was noted of its blocks (guarded, clean, absent) would be taken for true
/// of the next memory at the address.
pub fn title_memory_freed(at: usize, len: usize) {
    // What was write-watched there is none from now on (the direct scan's
    // reservations, [`crate::pagemap`]).
    crate::pagemap::memory_released(at, len);
    // What was a placeholder reservation there is none from now on
    // ([`ARENAS`]; with no length, from `at` to the end of the one that
    // holds it: no less than the allocation).
    match len {
        0 => {
            if let Some((_, end)) = arena_at(at).filter(|a| a.0 <= at) {
                arenas_cut(at, end);
            }
        }
        _ => arenas_cut(at, at.saturating_add(len)),
    }
    let first = at / BLOCK;
    let noted = {
        let g = guards_at(first * BLOCK);
        // A block whose only note is an alias of another view counts too
        // (born `ed8e4cc`): the invalidation of that view must not be skipped
        // because nothing else was noted of it.
        [
            g.protected.range(first..).next(),
            g.absent.range(first..).next(),
            g.foreign.range(first..).next().copied(),
            g.aliased.range(first..).next(),
            // (And a block whose only note is an open that raced a protection
            // call: the record is the guards' — the only thing that says a
            // page read-only there is ours — and what comes next at that
            // address is no page of ours to open ([`forget_opened`]'s to
            // drop, and the one this probe would otherwise skip.)
            g.desynced.range(first..).next().copied(),
        ]
    };
    let Some(noted) = noted.into_iter().flatten().min() else {
        return;
    };
    let end = if len != 0 {
        at.saturating_add(len).div_ceil(BLOCK)
    } else {
        allocation_end(at, noted * BLOCK).div_ceil(BLOCK)
    };
    if noted >= end {
        return;
    }
    for (shard, from, to) in segments(first, end) {
        let mut g = Guards::lock(shard);
        let absent: Vec<usize> = g.absent.range(from..to).collect();
        for block in absent {
            g.absent.remove(block);
            if g.held.remove(block) {
                unpublish(block, Why::Freed);
            }
        }
        let foreign: Vec<usize> = g.foreign.range(from..to).copied().collect();
        for block in foreign {
            g.foreign.remove(&block);
        }
        // What the title opened for writing there is nothing of whatever
        // comes next (born `ed8e4cc`).
        forget_opened(&mut g, from..to);
    }
    // (Memory that is still a view is not freed by that call, which fails:
    // it must not stay read-only.)
    open(at, end * BLOCK);
}

/// The end of the allocation at `at`, if `inside` lies in it; else `at`.
fn allocation_end(at: usize, inside: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    let ask = |address: usize| {
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        let n = unsafe { VirtualQuery(address as *const _, &mut info, size_of_val(&info)) };
        (n != 0 && info.AllocationBase as usize == at)
            .then(|| (info.BaseAddress as usize).saturating_add(info.RegionSize))
    };
    let mut end = at;
    let mut next = ask(inside.max(at));
    while let Some(to) = next {
        end = to;
        next = ask(to);
    }
    end
}

/// Drops what `g` noted opened in `range` (born `ed8e4cc`'s `forget_opened`).
/// The caller holds the shard's lock, which is what guards ours' `opened`.
fn forget_opened(g: &mut Guards, range: std::ops::Range<usize>) {
    // (And what an open racing a protection call left: the range is being
    // unmapped, freed or changed, and no call is in flight over it any more.)
    if !g.desynced.is_empty() {
        g.desynced.retain(|block| !range.contains(block));
    }
    if g.opened.is_empty() {
        return;
    }
    if range.end.saturating_sub(range.start) <= 64 {
        for block in range {
            g.opened.remove(&block);
        }
    } else {
        g.opened.retain(|block, _| !range.contains(block));
    }
}

/// Tells what keeps track of what title memory shows; the guards, with no
/// block of the range known unmapped.
fn title_memory_changed(at: usize, len: usize) {
    if len == 0 {
        title_memory_changed_with_census(at, len, true);
        return;
    }
    let end = at.saturating_add(len);
    // A refused regroup can drop the shard entry before unguard_blocks gives
    // the block back; Held::drop has a similar interval. Recover any such
    // bit-only block before the old view census is dropped. Clearing the bit
    // under the shard lock BEFORE the open is load-bearing: the give-back must
    // revalidate ownership, not take the ordinary protected-bit fast path over
    // what may now be a different mapping.
    let mut bit_only = Vec::new();
    let mut records_before = BTreeSet::new();
    for (shard, from, to) in segments(at / BLOCK, end.div_ceil(BLOCK)) {
        if !PROTECTED.any(from, to) {
            continue;
        }
        let g = Guards::lock(shard);
        for block in from..to {
            if PROTECTED.all(block, block + 1) && !g.protected.contains(block) {
                PROTECTED.clear(block);
                bit_only.push(block);
            }
        }
    }
    let mut refused = BTreeSet::new();
    if !bit_only.is_empty() {
        // Uniformly distinguish old records from recovery records in EVERY
        // segment, but pay this second lock pass only when a recovery exists.
        for (shard, from, to) in segments(at / BLOCK, end.div_ceil(BLOCK)) {
            records_before.extend(Guards::lock(shard).desynced.range(from..to).copied());
        }
        for block in bit_only {
            // The bool cannot identify which view of an alias failed. The
            // exact per-view records left behind are the recovery result.
            open_every_view(block);
        }
        // Cleanup below forgets records in this range. Keep only records the
        // recovery just made (including an aliased view), not stale records a
        // remap is meant to forget.
        for (shard, from, to) in segments(at / BLOCK, end.div_ceil(BLOCK)) {
            let g = Guards::lock(shard);
            refused.extend(
                g.desynced
                    .range(from..to)
                    .filter(|block| !records_before.contains(*block))
                    .copied(),
            );
        }
    }
    // Decide while the old census still proves ownership: an owned region
    // still read-only needs its handler record; gone or foreign needs none.
    let refused: Vec<usize> = refused.into_iter().filter(|&block| !regions_absent_or_writable(block)).collect();
    title_memory_changed_with_census(at, len, true);
    for block in refused {
        Guards::lock(shard_of(block)).desynced.insert(block);
    }
}

/// [`title_memory_changed`], with the census' views optionally left for the
/// caller to replace in one step ([`title_memory_cut`]).
fn title_memory_changed_with_census(at: usize, len: usize, forget_views: bool) {
    // A placed texture there arrives, goes or changes with no descriptor
    // written.
    crate::descriptor::host::remapped(at, len);
    // The views the runtime told us of there are no longer what it shows.
    if forget_views {
        crate::inplace::views_gone(at, len);
    }
    // And nothing stays in place over it.
    crate::inplace::title_memory_freeing(at, len);
    for (shard, from, to) in segments(at / BLOCK, at.saturating_add(len).div_ceil(BLOCK)) {
        let mut g = Guards::lock(shard);
        let absent: Vec<usize> = g.absent.range(from..to).collect();
        for block in absent {
            g.absent.remove(block);
            if g.held.remove(block) {
                unpublish(block, Why::Changed);
            }
        }
        let foreign: Vec<usize> = g.foreign.range(from..to).copied().collect();
        for block in foreign {
            g.foreign.remove(&block);
        }
        // (Nor a block a batched span covered and no range did: the memory it
        // was read-only over is gone or someone else's.)
        let covered: Vec<usize> = g.covered.range(from..to).collect();
        for block in covered {
            g.covered.remove(block);
        }
        let aliased: Vec<usize> = g.aliased.range(from..to).collect();
        for block in aliased {
            alias_forgotten(&mut g, block);
        }
        // (Nor stays a block opened for writing there: born `ed8e4cc`.)
        forget_opened(&mut g, from..to);
        g.unheated(from, to);
    }
}

/// What a write fault on a block a batch's span covered is ([`covered_fault`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cover {
    /// No batch's — or a record a copy has taken since: the handler's path is
    /// the one it was before this switch.
    No,
    /// The batch's, and given back for that block alone with nothing noted.
    Given,
    /// The batch's, and Windows would not give it back: the block is read-only
    /// still with the refusal recorded (`desynced`), and the store is declined
    /// rather than taken for a copy's.
    Refused,
}

/// A write fault on a block a batch's span covered and no range of its plan
/// does ([`Guards::covered`], `VICTORY_GUARD_BATCH`): the protection is the
/// batch's, not a copy's, so the write access is given back for that block
/// alone and **nothing is noted** — no copy is told its bytes were written, the
/// journal keeps no line, `titlewrite` sees nothing, and no count of the
/// title's writes moves. The span's ranges are untouched: their bits, their
/// protection and their `clean` note stand, and not one byte of them is opened
/// with the block that faulted.
///
/// `No` when the block is no batch's — including a record that a copy has taken
/// since (`protected` or `clean` now), which is not to be acted on: only a
/// block that is neither can be given back with nothing told. `Refused` when
/// Windows would not give it back: the caller declines the store there, rather
/// than letting it fall through to paths that would charge the write to a copy.
fn covered_fault(block: usize) -> Cover {
    let mut g = Guards::lock(shard_of(block));
    if !g.covered.contains(block) || g.protected.contains(block) || g.clean.contains(block) {
        return Cover::No;
    }
    g.covered.remove(block);
    if !make_writable(std::slice::from_ref(&block)) {
        g.desynced.insert(block);
        return Cover::Refused;
    }
    #[cfg(feature = "diagnostics")]
    COVERED_FAULTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Cover::Given
}

/// Registers the handler that takes writes to guarded blocks, once, ahead
/// of the crash reporter's.
pub(crate) fn install() {
    // (The watch journal's block, read here and not in the handler: a
    // faulting thread may hold any lock, and this reads the environment and
    // logs once.)
    let _ = watched_range();
    // (The batch's switch, read here and not on the first fault: the same
    // rule, and after this the handler's read is one atomic load
    // ([`guard_batch`]).)
    let _ = guard_batch();
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn on_write(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        const READ: usize = 0;
        const WRITE: usize = 1;
        // A write of this thread's own while it holds the guards' lock
        // ([`Held`]), to a block they hold: opened here and now, without
        // the lock (waiting for it would be waiting for ourselves), and
        // before anything below writes memory of our own.
        let held = GUARDS_HELD.try_with(|h| h.get()).unwrap_or(None).is_some();
        if held
            && r.ExceptionCode == EXCEPTION_ACCESS_VIOLATION as NTSTATUS
            && r.NumberParameters >= 2
            && r.ExceptionInformation[0] == WRITE
            && opened_held(r.ExceptionInformation[1] / BLOCK)
        {
            return EXCEPTION_CONTINUE_EXECUTION;
        }
        let _fault = crate::timeline::span("a fault looked at");
        // A fault of our own copies (`crate::safecopy`): whatever it is, if
        // it is not a block we guard, the copy fails and goes on from there.
        let ours = crate::safecopy::failing_exit(r.ExceptionAddress as usize);
        // SAFETY: as above.
        let context = unsafe { (*info).ContextRecord };
        let fail = move |exit: usize| {
            const EXCEPTION_GUARD_PAGE: NTSTATUS = 0x8000_0001_u32 as NTSTATUS;
            if r.ExceptionCode == EXCEPTION_GUARD_PAGE && r.NumberParameters >= 2 {
                crate::safecopy::restore_guard(r.ExceptionInformation[1]);
            }
            // SAFETY: the context the system passes, to go on from.
            unsafe { (*context).Rip = exit as u64 };
            EXCEPTION_CONTINUE_EXECUTION
        };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS
            || r.NumberParameters < 2
            || r.ExceptionInformation[0] != WRITE
        {
            return match ours {
                Some(exit) => fail(exit),
                None if r.ExceptionCode == EXCEPTION_ACCESS_VIOLATION as NTSTATUS
                    && r.NumberParameters >= 2
                    && r.ExceptionInformation[0] == READ
                    && came_back(r.ExceptionInformation[1], false, None) =>
                {
                    EXCEPTION_CONTINUE_EXECUTION
                }
                None => {
                    // (An exception that carried no address is recorded as `at = 0`: the gate
                    // says what it was, and there is nothing else to say of where.)
                    let at = if r.NumberParameters >= 2 { r.ExceptionInformation[1] } else { 0 };
                    terminal_decline(at, at / BLOCK, Gate::NotWrite, 0, 0, false, Tail::NotRun, GiveBack::None, GiveBack::None)
                }
            };
        }
        let at = r.ExceptionInformation[1];
        let block = at / BLOCK;
        // (Renderer port #6's fallback: who wrote the block last, for the
        // marks it keeps, if it keeps any.)
        #[cfg(target_arch = "x86_64")]
        // SAFETY: the context the system passes.
        crate::port_descriptors::faulted(at, unsafe { (*context).Rip } as usize);
        // (Under the guards' lock, and not a block of theirs: nothing here
        // may wait for the lock.)
        if held {
            return match ours {
                _ if !PROTECTED.any(block, block + 1) && writable(at) => EXCEPTION_CONTINUE_EXECUTION,
                Some(exit) => fail(exit),
                None => terminal_decline(at, block, Gate::UnderLock, 0, 0, false, Tail::NotRun, GiveBack::None, GiveBack::None),
            };
        }
        // (A block a batch's span covered and no watched range does
        // (`VICTORY_GUARD_BATCH`): the protection is the batch's, not a
        // copy's. Given back for that block alone with nothing noted — not
        // the title's write to any copy, not `titlewrite`'s — while the
        // span's ranges keep their bits and their clean note. Ahead of
        // `titlewrite`, which would take the write for a copy's; and a
        // give-back Windows refuses is declined here, not fallen through to
        // the paths that would charge it.)
        if guard_batch() {
            match covered_fault(block) {
                Cover::No => {}
                Cover::Given => return EXCEPTION_CONTINUE_EXECUTION,
                Cover::Refused => {
                    return terminal_decline(
                        at,
                        block,
                        Gate::EveryViewRefused,
                        0,
                        0,
                        true,
                        Tail::NotRun,
                        GiveBack::None,
                        GiveBack::None,
                    );
                }
            }
        }
        if ours.is_none()
            && PROTECTED.any(block, block + 1)
            // SAFETY: the context the system passes, to go on from.
            && crate::titlewrite::store(unsafe { &mut *context }, at)
        {
            return EXCEPTION_CONTINUE_EXECUTION;
        }
        // Another thread may have opened the block since this one faulted
        // (then nothing waits for the lock), and a copy may have guarded it
        // again since that (then it is ours again, not read-only for some
        // other reason).
        // (The pass a decline was decided on — 3 when all three ran and opened
        // nothing, the pass it broke on otherwise — and what the last open of
        // them brought back and refused. The record's, no decision's: nothing
        // below reads either to choose.)
        let mut passes = 0u8;
        let (mut opened_last, mut refused_last) = (0usize, false);
        // (T042: the tail's capture — filled by `came_back` and the two
        // post-loop branches, read only by the record at the return. Nothing
        // below reads either to choose.)
        let mut came = Tail::default();
        let mut offlock = GiveBack::None;
        let mut fallback = GiveBack::None;
        for _ in 0..3 {
            passes += 1;
            if !PROTECTED.any(block, block + 1) && writable(at) {
                #[cfg(feature = "diagnostics")]
                crate::faultbook::note(crate::faultbook::What::Open, block, 0, 0);
                return EXCEPTION_CONTINUE_EXECUTION;
            }
            #[cfg(feature = "diagnostics")]
            let began = std::time::Instant::now();
            // (The watch journal's qword, read before the block is opened:
            // [`journal_write`] reads it again once it is writable. Nothing
            // is read at all unless `VICTORY_WATCH_RANGE` named this block.)
            let journaled = journal_qword(at);
            // (Let go again before the next look: the runtime wants the
            // guards to end a change. [`open`] holds a shard's lock only for
            // its lookups, and asks Windows with none held.)
            let mapping_before = changes();
            let (opened, noted, _, refused) = open_fault(at, at + 1, Some(block), false, None);
            opened_last = opened;
            refused_last = refused;
            #[cfg(feature = "diagnostics")]
            let waited = began.elapsed();
            // (After the write access is back, and after the fault's own time
            // is taken: the journal's read of the page is not the guard's
            // cost and must not pad it.)
            if opened != 0 {
                journal_write(at, journaled);
            }
            // (A block of that open was refused: the page is writable at one
            // view and read-only at another, and the look the loop makes next
            // would find it writable and let the store go on onto it. Every
            // view of the page is opened at once here — resumed only if all of
            // them are writable — or the store is declined: nothing goes on
            // onto half a page.
            //
            // (T043, run111: the open's answer is not the page's proof. A region
            // of the block the walk cannot see — not the census's, or not ours —
            // can stay read-only while every view's give-back answers "back",
            // and a store resumed onto it faults the same page again, for ever.
            // The page is asked, as the door's branch below asks it, and a block
            // that does not prove is recorded before the decline.)
            if refused {
                let every_view = open_every_view(block);
                if !every_view || !writable(at) {
                    // (A page away for a mapping change is not a genuine
                    // protection refusal: wait for the change and open it as
                    // before — and the page is asked again after it, for the
                    // same reason. With no mapping change, a genuine refusal
                    // still declines rather than being retried through
                    // came_back.)
                    let moved = mapping_before != changes() || !changes().is_multiple_of(2);
                    if moved && came_back_with_record(block) && writable(at) {
                        return EXCEPTION_CONTINUE_EXECUTION;
                    }
                    {
                        let mut g = guards_at(at);
                        g.clean.remove(block);
                        g.desynced.insert(block);
                    }
                    return terminal_decline(
                        at,
                        block,
                        Gate::EveryViewRefused,
                        passes,
                        opened,
                        refused,
                        // (T042: neither post-loop branch has run; the capture is
                        // the tail's and this return is before it.)
                        Tail::NotRun,
                        GiveBack::None,
                        GiveBack::None,
                    );
                }
                if opened == 0 {
                    journal_write(at, journaled);
                }
                return EXCEPTION_CONTINUE_EXECUTION;
            }
            // (The store needs the page writable: a give-back Windows refused
            // would make it fault here again, on the same page, for ever.)
            if opened != 0 && !writable(at) {
                // (A refresh may have taken the block back between its
                // give-back and this look. It is ours again then, and the next
                // pass opens it; declining here would strand an owned block.)
                let guarded_again = {
                    let g = guards_at(at);
                    g.protected.contains(block) || PROTECTED.any(block, block + 1)
                };
                if guarded_again {
                    continue;
                }
                // (T043, run111: the give-back counted the block as given back
                // — `opened`, the group's answer — and the page the store came
                // at is read-only still, because a region the walk could not see
                // is the one it did not give back. Then the block is read-only
                // by our hand with no bit and no entry, and without the record
                // this store and every one after it is declined with nothing
                // saying why: `desynced_block`'s provenance is exactly this
                // state, and it is what the fallback and the Δ door take a block
                // by. The page has been asked already, so nothing extra is.)
                {
                    let mut g = guards_at(at);
                    g.clean.remove(block);
                    g.desynced.insert(block);
                }
                break;
            }
            if opened != 0 {
                if !noted {
                    // (Its state is another shard's: noted there — and only
                    // while nothing has re-guarded it since, which a cover
                    // between the give-back and this note does.)
                    let mut g = guards_at(at);
                    if !g.protected.contains(block) && !PROTECTED.any(block, block + 1) && writable(at) {
                        g.opened(block);
                    }
                }
                // Every address of the page: the refreshes ask at another
                // than the title writes at ([`views_hot`]).
                if views_hot() {
                    let others: Vec<usize> = crate::inplace::pages_of(block * BLOCK)
                        .into_iter()
                        .map(|other| other / BLOCK)
                        .filter(|other| *other != block)
                        .collect();
                    for (shard, group) in by_shard(others) {
                        let mut g = Guards::lock(shard);
                        for other in group {
                            g.heated(other);
                        }
                    }
                }
                #[cfg(feature = "diagnostics")]
                {
                    crate::copystat::add(crate::copystat::C::GuardFaults, 1);
                    more(8, 1);
                    let ns = waited.as_nanos().min(u128::from(u32::MAX)) as usize;
                    let held = (began.elapsed() - waited).as_nanos() as u64;
                    crate::faultbook::note(crate::faultbook::What::Fault, block, opened << 32 | ns, held);
                    crate::faultbook::note(crate::faultbook::What::Site, r.ExceptionAddress as usize, block, 0);
                }
                return EXCEPTION_CONTINUE_EXECUTION;
            }
        }
        // (A protection taken with the shard's lock given back
        // (`VICTORY_PROTECT_OFFLOCK`, [`apply_runs`]) that a write has come at
        // in the moment between its call and the note that makes the block the
        // guards' — or one that an open of the block, made while that call was
        // under way, has taken back since: `PROTECTED` has it and no shard's
        // state does, so nothing of the loops above could open it. Its write
        // access is given back here and it is told written, as that open would
        // have; the next asking guards it again. (Without this, the store
        // below would fault on a page read-only by our hand and noted by
        // nothing, which nobody takes.)
        if protect_off_lock() && ours.is_none() && PROTECTED.any(block, block + 1) && !writable(at) {
            let mut g = guards_at(at);
            if !g.protected.contains(block) {
                // (The give-back first: a store let through onto a page that
                // did not get its write access back faults here again. Its
                // success clears the bit, as before — and, T043, only a block
                // the walk agrees is writable is resumed: a region the
                // give-back did not touch that is read-only still is no page to
                // resume onto, and this window is the one the run's fatal store
                // came out of.
                //
                // (T043, run111: the walk's agreement is the block's, and the
                // page is the fault's. A region the census does not have — a
                // view the walk cannot see, or another section's in the same
                // block — is skipped by both the give-back and the proof, so
                // the block is proved and the page is read-only still; the page
                // is asked too, as the door's branch asks it.)
                if make_writable(&[block]) && regions_writable(block) && writable(at) {
                    // (T042: `offlock = GiveBack::Back` would be dead — the
                    // store goes on and no record follows, which is why a
                    // record that ever printed `back` is the capture being
                    // wrong, not a run shape.)
                    g.clean.remove(block);
                    unpublish(block, Why::OffLockResumed);
                    g.desynced.remove(&block);
                    #[cfg(feature = "diagnostics")]
                    crate::faultbook::note(crate::faultbook::What::Open, block, 0, 0);
                    return EXCEPTION_CONTINUE_EXECUTION;
                }
                // (Refused — or a region of the block the give-back did not
                // touch is read-only still: the bit went with the attempt
                // whatever Windows answered ([`writable_one`]) and there was no
                // entry, so
                // without the record the block is read-only by our hand and
                // nothing of the guards' says so — the store below declined,
                // and every store after it declined the same way, with no
                // evidence and no way back. The record made is exact:
                // read-only, no bit, no entry, and the page shown once (the
                // off-lock window is a page shown once's), which is the
                // provenance the fallback takes a block by
                // ([`desynced_block`]) — the same record
                // [`title_memory_changed`] keeps for a bit-only block whose
                // recovery refused. Nothing of the page is left clean or
                // published for a copy to trust.)
                g.clean.remove(block);
                unpublish(block, Why::OffLockRefused);
                g.desynced.insert(block);
                // (T042: tried and refused — the bit went with the attempt.)
                offlock = GiveBack::Refused;
            }
        }
        // (What an open in a protection call's window left, with no bit of ours
        // at all (run70, run75): the call landed after the title's write opened
        // the block, made it read-only again, and the bit and entry the open
        // had taken are gone with it. [`desynced_block`] is the record of that
        // open — exact, not an age — and the page/block checks are this
        // device's: read-only again, and nothing read-only for another reason.
        // Its write access is given back and it is told opened again, as that
        // open would have. Nothing outside those conditions is taken, and
        // nothing is resumed unless the write access came back.
        // (`VICTORY_PROTECT_FALLBACK=0` declines all of them.))
        if protect_fallback() && ours.is_none() && !PROTECTED.any(block, block + 1) && read_only_block(block, at) {
            let mut g = guards_at(at);
            let one_view = desynced_block(&g, block);
            // (The same record, on a page the title shows at more than one
            // address: one view opened and its others left is a copy of a page
            // that can be written, so the single-view open is not for it —
            // every view of the page is opened, in one step, or none
            // ([`open_every_view`]).)
            let every_view = !one_view && desynced_alias_block(&g, block);
            if one_view || every_view {
                // (The give-back first: the store goes on only onto a page that
                // is writable, and nothing is noted as opened unless it is.)
                if one_view {
                    // (T043, run111: `make_writable`'s answer is the block's,
                    // and a region of the block the walk cannot see can stay
                    // read-only while it answers "back" — the same one answer
                    // the three sites before this one stopped trusting. The
                    // walk is asked beside it, and a block it does not prove
                    // keeps its record and reads `fallback=refused` below.)
                    if make_writable(&[block]) && regions_writable(block) {
                        // (As above: `fallback = GiveBack::Back` would be dead
                        // — the store goes on and no record follows.)
                        g.clean.remove(block);
                        unpublish(block, Why::DesyncedFallback);
                        g.desynced.remove(&block);
                        g.opened(block);
                        #[cfg(feature = "diagnostics")]
                        crate::faultbook::note(crate::faultbook::What::Open, block, 0, 0);
                        return EXCEPTION_CONTINUE_EXECUTION;
                    }
                    // (T042: tried and refused — the record it leaves is
                    // `open_fault`'s, and the store below is declined.)
                    fallback = GiveBack::Refused;
                }
                if every_view {
                    // (No shard's lock held while the step takes its own.)
                    drop(g);
                    if open_every_view(block) {
                        return EXCEPTION_CONTINUE_EXECUTION;
                    }
                    // (One view of the page would not open: the store does not
                    // go on. Fail-closed on a call Windows refused — the fault's
                    // own page may be writable, and resuming onto it would
                    // write memory whose other views are read-only still and
                    // trusted; every view that did not come back is recorded,
                    // so its own next fault is this handler's, and none of them
                    // is left clean.)
                    // (T042: the all-view repair's refusal is what the gate
                    // names; `fallback` is the one-view give-back's word and
                    // this return never made it — so it prints `none`.)
                    return terminal_decline(
                        at,
                        block,
                        Gate::FallbackRefused,
                        passes,
                        opened_last,
                        refused_last,
                        Tail::NotRun,
                        offlock,
                        fallback,
                    );
                }
            }
        }
        if writable(at) {
            return EXCEPTION_CONTINUE_EXECUTION;
        }
        match ours {
            Some(exit) => fail(exit),
            None if came_back(at, true, Some(&mut came)) => EXCEPTION_CONTINUE_EXECUTION,
            // (After `came_back`'s answer: what the record reads is the state at the return, and a
            // `came_back` that opened the block is no decline at all.)
            None => {
                // (T043: the Δ without a record — a page read-only by our
                // hand, a region of it the walk calls ours, and nothing of the
                // guards' saying so. run110's fatal store came at exactly this
                // and was declined with no way back: `VICTORY_GUARD_DELTA_DOOR`
                // opens it through the all-view open, which refuses if any view
                // does not come back, and counts it — off unless a run says the
                // door is what the block needed.)
                if delta_door() && delta_without_record(at, block) && door_may_open(block) {
                    // (The open gives back the regions of the block the walk
                    // owns; the page the store came at is what says whether that
                    // was enough. A region the walk does not own can be
                    // read-only still while the open answers "every view came
                    // back", and this is the one resume in the handler whose
                    // page is asked only before the open, never after it.)
                    if open_every_view(block) && writable(at) {
                        let _ = DOOR_RESUMED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        return EXCEPTION_CONTINUE_EXECUTION;
                    }
                    // (Opened, or not, and the page is read-only still: nothing
                    // of the block the store is in is the guards' to open. The
                    // record is what says so, and the store declines.)
                    let mut g = guards_at(at);
                    g.desynced.insert(block);
                }
                terminal_decline(at, block, Gate::Tail, passes, opened_last, refused_last, came, offlock, fallback)
            }
        }
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: the handler only touches our guard state and protections.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(on_write));
    });
}

/// Whether `at` is committed read-write memory now.
fn writable(at: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery,
    };
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    n != 0 && info.State == MEM_COMMIT && info.Protect == PAGE_READWRITE
}

// ---------------------------------------------------------------------------
// T041 — the record of a write the guards decline.
//
// A `Fault` record exists only for a store the guards *took*: `on_write` notes
// it inside `if opened != 0`, and a decline writes nothing at all
// ([`crate::faultbook`], run99's dig §6). So a run that ends in one of
// `on_write`'s `EXCEPTION_CONTINUE_SEARCH` returns ends with no record of which
// return it was — run99's fatal store did, 2.5 s after the fault book's window
// closed, and the book would have written nothing even with the window open.
//
// This is the contract for that record: one per declined write, taken at the
// return site, naming the gate and the state the decision saw. **Nothing calls
// it yet** — the call sites are the next commit — so a test that drives a
// decline and reads the record fails on the missing record, not on a type.
//
// The shape holds the constraints the call sites must keep: no guard or journal
// lock (the shard's sets are read with a `try_lock` and answer `known = false`
// when it is held — a fault may be on a thread that holds it), no change to any
// decision, counter or protection, no dependence on the fault book's window (a
// decline ends the process, so the record is kept unconditionally), and no
// allocation on the fault's path beyond the record itself.
// ---------------------------------------------------------------------------

/// Which of `on_write`'s `EXCEPTION_CONTINUE_SEARCH` returns ended a store.
///
/// The return site, not the cause: causes that end at the same site are told
/// apart by [`Terminal`]'s fields. run99's three candidates map onto them as
/// (*unbookmarked fault* → `Tail` with `marks.known`, `!marks.desynced`,
/// `!refused`; *refused give-back* → `EveryViewRefused` with `refused`;
/// *given back but not at the fault's address* → `Tail` with `opened > 0` and
/// `!writable`). `dig`'s "broke on an unwritable page" is not a return site —
/// that `break` falls through to `Tail` — so it is `Tail` with `loops < 3` and
/// `opened > 0`, not a gate of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Gate {
    /// The tail: the last look opened nothing, and `came_back` found no
    /// mapping change to wait for either.
    Tail = 0,
    /// A give-back the guards asked for was refused and the page could not be
    /// made writable: `open_every_view` could not open every view of a copy's
    /// block whose open was refused — or every view came back and the page is
    /// read-only still, a region of the block the walk cannot see (T043,
    /// run111) — or, with `VICTORY_GUARD_BATCH`, the one-block give-back of a
    /// block a batch's span covered was refused ([`covered_fault`]'s
    /// `Cover::Refused`). No other way is tried for that one — it is no copy's,
    /// and the paths below would charge the write to a copy — so the store is
    /// declined here rather than fallen through.
    EveryViewRefused = 1,
    /// The `desynced` fallback's all-view open could not open every view.
    FallbackRefused = 2,
    /// A fault on a thread that holds a shard's lock: nothing is opened there
    /// (waiting for it would be waiting for itself).
    UnderLock = 3,
    /// Not a write the guards take: not an access violation, a read, or a write
    /// whose mapping-change wait refused it.
    NotWrite = 4,
}

impl Gate {
    /// The word the record's line names it by, one per gate.
    fn id(self) -> &'static str {
        match self {
            Gate::Tail => "tail",
            Gate::EveryViewRefused => "every-view-refused",
            Gate::FallbackRefused => "fallback-refused",
            Gate::UnderLock => "under-lock",
            Gate::NotWrite => "not-write",
        }
    }
}

/// The shard's sets for the block the fault was in, as the record read them.
///
/// `known` is false when the shard's lock was held elsewhere (or poisoned) when
/// the record was taken: the record never waits for it, so the memberships are
/// then unknown rather than false. A gate the record names with `known` false is
/// one decided on a shard another thread was in, which is itself worth reading.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Marks {
    pub(crate) known: bool,
    pub(crate) protected: bool,
    pub(crate) clean: bool,
    pub(crate) absent: bool,
    pub(crate) held: bool,
    pub(crate) desynced: bool,
    /// A batch's span keeps it read-only and no range of its asking's plan does
    /// ([`Guards::covered`]): the protection is the batch's, and a write on it
    /// is given back with nothing noted ([`covered_fault`]).
    pub(crate) covered: bool,
    pub(crate) foreign: bool,
    pub(crate) left_alone: bool,
    pub(crate) aliased: bool,
}

/// One region of the block the fault was in, as the record names it (T043):
/// its start, its bytes inside the block, the protection Windows reports for it
/// and the allocation that owns it.
///
/// A block is not always one region — run110's mapped region began three pages
/// into its block — and which region stayed read-only is what a give-back that
/// did not come back leaves the next reader to find. Up to three are kept.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct RegionFact {
    pub(crate) base: usize,
    pub(crate) size: usize,
    pub(crate) protect: u32,
    pub(crate) allocation: usize,
}

/// The block's regions as the record took them (T043), for the line's
/// `regions_at=`: at most three, `more` when the block has a fourth, and
/// `unread` where the walk could not look at all.
///
/// Taken where the record is taken — the state the decision saw — never read
/// off the live protection when the line is printed: a record built by hand (a
/// test's) is `unread`, which is the truth of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RegionsAt {
    regions: [RegionFact; 3],
    made: u8,
    more: bool,
    unread: bool,
}

impl Default for RegionsAt {
    fn default() -> Self {
        RegionsAt { regions: [RegionFact::default(); 3], made: 0, more: false, unread: true }
    }
}

impl RegionsAt {
    /// The walk over `block`, one `VirtualQuery` a region: each region's start,
    /// its bytes clamped to the block, its protection and its allocation. At
    /// most three; a fourth makes the list `more`. A query that fails, or a
    /// region that did not advance the walk, is `unread`.
    fn of(block: usize) -> RegionsAt {
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
        let (start, end) = (block * BLOCK, (block + 1) * BLOCK);
        let mut regions = RegionsAt { made: 0, more: false, unread: false, ..RegionsAt::default() };
        let mut at = start;
        while at < end {
            // SAFETY: plain data filled in by the query.
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a valid out pointer of the right size.
            let n = unsafe { VirtualQuery(at as *const _, &mut info, std::mem::size_of_val(&info)) };
            if n == 0 {
                regions.unread = true;
                break;
            }
            let base = info.BaseAddress as usize;
            let region_end = base.saturating_add(info.RegionSize).min(end);
            if region_end <= at {
                // (A region that did not advance the walk: nothing to say of it,
                // and saying it for ever is worse.)
                regions.unread = true;
                break;
            }
            let slot = usize::from(regions.made);
            if slot == regions.regions.len() {
                regions.more = true;
                break;
            }
            regions.regions[slot] = RegionFact {
                base,
                size: region_end - at,
                protect: info.Protect,
                allocation: info.AllocationBase as usize,
            };
            regions.made += 1;
            at = region_end;
        }
        regions
    }

    /// The record's words for them: `base+size/protect/allocation` a region,
    /// `,more` past three, `unread` where nothing could be read.
    fn words(&self) -> String {
        let mut words = String::new();
        for region in self.regions.iter().take(usize::from(self.made)) {
            if !words.is_empty() {
                words.push(',');
            }
            words.push_str(&format!(
                "{:#x}+{:#x}/{:#x}/{:#x}",
                region.base, region.size, region.protect, region.allocation
            ));
        }
        if self.more {
            words.push_str(",more");
        }
        if self.unread {
            if !words.is_empty() {
                words.push(',');
            }
            words.push_str("unread");
        }
        words
    }
}

/// One write the guards declined: the address and block of the fault, the gate
/// it was declined at, and the state the decision saw.
///
/// `regions_all` and `regions_any` are [`regions_of`]'s two answers with nothing
/// given back: `any` is "the block has a committed region of ours at all", and
/// `all` is "every one of them is writable now". A block of the guards' that is
/// read-only therefore reads `any = true, all = false`; one with nothing of ours
/// in it reads `any = false`. `elsewhere` is the census's count of the block's
/// pages shown at other addresses (`VICTORY_VIEW_GUARD=0`: always 0, the census
/// is not consulted). `loops` is the ordinal (1-based) of the retry loop's pass
/// the decline was decided on, and 3 when all three passes ran and opened
/// nothing; it is 0 for the gates before the loop (`UnderLock`, `NotWrite`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Terminal {
    pub(crate) at: usize,
    pub(crate) block: usize,
    pub(crate) gate: Gate,
    pub(crate) loops: u8,
    pub(crate) opened: usize,
    pub(crate) refused: bool,
    pub(crate) writable: bool,
    pub(crate) bit: bool,
    pub(crate) in_flight: bool,
    pub(crate) marks: Marks,
    pub(crate) regions_all: bool,
    pub(crate) regions_any: bool,
    pub(crate) elsewhere: usize,
    pub(crate) changes: u64,
    pub(crate) thread: u32,
    /// What `came_back` answered, per attempt (T042). `NotRun` on every gate
    /// that does not reach the tail's `came_back`; the tail's own capture is
    /// `Opened` (or `NotOpened` for the thread changing the mapping).
    pub(crate) came: Tail,
    /// The off-lock rescue's give-back (T042): `none` on a record — a `back`
    /// resumes the store, so a record that prints one is the capture being
    /// wrong, not a run shape.
    pub(crate) offlock: GiveBack,
    /// The `desynced` fallback's give-back (T042), read as `offlock` is.
    pub(crate) fallback: GiveBack,
    /// The block's regions as this record took them (T043), for the line's
    /// `regions_at=` — which region stayed read-only, and whose it is.
    pub(crate) regions_at: RegionsAt,
}

impl Terminal {
    /// The line the record ends up in: the gate first, then every field the
    /// decision saw, so one line answers which return it was and what was true there.
    /// `page` and `off` are the 4 KiB [`KERNEL_PAGE`] the write landed in and the offset
    /// within it; `block` is the 64 KiB block the guards book (run99: page + 0xfe8, block + 0xffe8).
    ///
    /// `regions_at` is T043's per-region print ([`RegionsAt`]): `base+size/
    /// protect/allocation` for each region of the block, at most three, so the
    /// line says which region stayed read-only and whose it is — a block is not
    /// always one region, and run110's block was not. `door` is how many stores
    /// [`delta_door`] resumed since the process began ([`DOOR_RESUMED`]): a
    /// decline after a door that fired is not the same run as one before it.
    fn line(&self) -> String {
        let marks = &self.marks;
        format!(
            "gate={} at={:#x} page={:#x} block={:#x} off={:#x} loops={} opened={} refused={} writable={} bit={} \
             in-flight={} regions={}/{} regions_at={} door={} elsewhere={} changes={} thread={} marks={{known={} \
             protected={} clean={} absent={} held={} desynced={} covered={} foreign={} left-alone={} aliased={}}} {} \
             offlock={} fallback={}",
            self.gate.id(),
            self.at,
            // (`PAGE` here is the 64 KiB block, and the block has a field of its own: the page is the 4 KiB one.)
            self.at & !(KERNEL_PAGE - 1),
            self.block,
            self.at & (KERNEL_PAGE - 1),
            self.loops,
            self.opened,
            self.refused,
            self.writable,
            self.bit,
            self.in_flight,
            self.regions_all,
            self.regions_any,
            self.regions_at.words(),
            DOOR_RESUMED.load(std::sync::atomic::Ordering::Relaxed),
            self.elsewhere,
            self.changes,
            self.thread,
            marks.known,
            marks.protected,
            marks.clean,
            marks.absent,
            marks.held,
            marks.desynced,
            marks.covered,
            marks.foreign,
            marks.left_alone,
            marks.aliased,
            self.came.summary(),
            self.offlock.id(),
            self.fallback.id(),
        )
    }
}

// ---------------------------------------------------------------------------
// T042 — what `came_back` answered, one attempt at a time.
//
// At `gate=tail` the dispatch's last act is `came_back(at, true)`, and it makes
// one to five opens (run100's dig §5, §10). Each of them throws its answer away:
// `open` keeps `open_fault`'s `here` and drops `refused_any`, and nothing keeps
// which attempt held the block's entry or which one found the refusal's record.
// The record then says only `gate=tail`, so no antecedent family is excluded.
//
// This is the capture: fixed size, no allocation, no new lock, no wait, no
// state, and no decision. The attempt is read inside the shard lock
// `open_fault` already holds, **before** the open removes `clean`/`protected`
// and before a refusal records `desynced` — so the memberships are what the
// attempt *found*, not what it left. `open_fault` fills one [`Seen`] per call
// (only where `came_back` asks, through [`open_seen`]), `came_back` copies it
// into its `[Attempt; 5]`, and `terminal_decline` copies the whole thing into
// the record — which writes no line unless the store was declined.
// ---------------------------------------------------------------------------

/// One `open` of `came_back`'s: `at..at + 1`, one block.
///
/// On a record an attempt is either `refused` (its own entry was there and the
/// give-back Windows answered no to) or `none` (no entry, so nothing was asked):
/// `entry` with neither is the entailment broken, and `opened` is printed beside
/// them so a broken one shows as a contradiction rather than as a plausible line.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Attempt {
    /// `g.protected.contains(block)` at this attempt's locked read — the same
    /// bit `Marks::protected` carries for that read, kept per attempt because
    /// the marks themselves are kept for the last one only.
    pub(crate) entry: bool,
    /// `g.desynced.contains(&block)` at the same read.
    pub(crate) desynced: bool,
    /// `open_fault`'s `here`: 0 or 1 for a one-block range.
    pub(crate) opened: u8,
    /// `open_fault`'s `refused_any`, which `open` discards.
    pub(crate) refused: bool,
}

/// `Marks`, plus the two predicates the desynced fallback reads that `Marks`
/// lacks ([`desynced_block`]'s `watched` and `IN_FLIGHT`).
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) marks: Marks,
    pub(crate) watched: bool,
    pub(crate) in_flight: bool,
}

/// One attempt's own locked read and what it asked: [`open_fault`] fills it
/// where it already holds the shard's lock, and [`came_back`] copies the slot
/// out once the open has returned. Nothing else reads it, and no length is
/// dynamic: it is the one slot `came_back` reuses for every attempt.
#[derive(Clone, Copy, Default, Debug)]
struct Seen {
    attempt: Attempt,
    snapshot: Snapshot,
}

/// `came_back`'s `open`, once per call: the first, and `again_after_change`'s four.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const ATTEMPTS: usize = 5;

/// Why `again_after_change` stopped: no new change of mapping to wait for, or
/// its four tries spent.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// `change_done() == since`: the pages were not away for a change.
    #[default]
    NoChange,
    /// Four changes, four more attempts, and still nothing: the bound, not the
    /// absence of a change, is what ended it.
    Four,
}

impl Ended {
    fn id(self) -> &'static str {
        match self {
            Ended::NoChange => "no-change",
            Ended::Four => "four-tries",
        }
    }
}

/// What `came_back` answered: the attempts it made (or why it read none).
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) enum Tail {
    /// A gate that never reaches the tail's `came_back`: `n/a(gate)`.
    #[default]
    NotRun,
    /// This thread is the one changing the mapping (`CHANGING`): `there()` never
    /// ran, so there was no read and there are no marks.
    NotOpened,
    Opened {
        /// The attempts made, 1 to [`ATTEMPTS`].
        made: u8,
        ended: Ended,
        attempts: [Attempt; ATTEMPTS],
        /// The last attempt's read, labelled with its ordinal: the marks, and
        /// the two fallback predicates, of the state the last open found.
        marks_at: Snapshot,
    },
}

impl Tail {
    /// The capture's words on the record's line. `n/a(gate)` where no
    /// `came_back` ran, `not-opened(changing)` where none was read, and
    /// otherwise the attempts over the bound, why the wait stopped, what each
    /// attempt saw and asked, and the last read's state.
    fn summary(&self) -> String {
        let Tail::Opened { made, ended, attempts, marks_at } = self else {
            return match self {
                Tail::NotRun => "came_back=n/a(gate)".to_owned(),
                _ => "came_back=not-opened(changing)".to_owned(),
            };
        };
        let mut line = format!("came_back={made}/{ATTEMPTS} ended={}", ended.id());
        line.push_str(" attempts=");
        for (ordinal, attempt) in attempts.iter().take(usize::from(*made)).enumerate() {
            line.push_str(&format!(
                "[{}:{} entry={} desynced={}]",
                ordinal + 1,
                if attempt.refused { "refused" } else { "none" },
                u8::from(attempt.entry),
                u8::from(attempt.desynced),
            ));
        }
        line.push_str(" came_opened=");
        for (ordinal, attempt) in attempts.iter().take(usize::from(*made)).enumerate() {
            if ordinal != 0 {
                line.push(',');
            }
            line.push_str(&attempt.opened.to_string());
        }
        let marks = marks_at.marks;
        line.push_str(&format!(
            " marks_at={made}{{known={} protected={} clean={} absent={} held={} desynced={} covered={} foreign={} left-alone={} aliased={} \
             watched={} in-flight={}}}",
            marks.known,
            marks.protected,
            marks.clean,
            marks.absent,
            marks.held,
            marks.desynced,
            marks.covered,
            marks.foreign,
            marks.left_alone,
            marks.aliased,
            marks_at.watched,
            marks_at.in_flight,
        ));
        line
    }
}

/// One post-loop give-back of the handler's: the off-lock rescue's or the
/// `desynced` fallback's.
///
/// On a record only `None` and `Refused` are reachable — a `Back` resumes the
/// store, so a line that prints one is the capture being wrong. `Back` is kept
/// for that: the word exists so a broken capture shows as `back` rather than as
/// a plausible `none`, and nothing constructs it.
#[allow(dead_code)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) enum GiveBack {
    /// Not tried, or the branch's condition was not met.
    #[default]
    None,
    /// Tried and the write access came back: the store went on.
    Back,
    /// Tried and Windows refused — or the walk did not agree the block came
    /// back (T043): the bit is gone and `desynced` was recorded.
    Refused,
}

impl GiveBack {
    fn id(self) -> &'static str {
        match self {
            GiveBack::None => "none",
            GiveBack::Back => "back",
            GiveBack::Refused => "refused",
        }
    }
}

impl Marks {
    /// The memberships of `block` in `g`, as every record reads them. `known` is
    /// the caller's: false only where a shard could not be read at all
    /// ([`marks_of`]), never for a shard whose lock it holds ([`Snapshot`] of an
    /// attempt, T042).
    fn of(g: &Guards, block: usize) -> Marks {
        Marks {
            known: true,
            protected: g.protected.contains(block),
            clean: g.clean.contains(block),
            absent: g.absent.contains(block),
            held: g.held.contains(block),
            desynced: g.desynced.contains(&block),
            covered: g.covered.contains(block),
            foreign: g.foreign.contains(&block),
            left_alone: g.left_alone(block),
            aliased: g.aliased.contains(block),
        }
    }
}

/// The shard's sets for `block`, read without waiting: the lock is tried, and a
/// shard another thread is in answers `known = false` rather than being waited
/// for. Nothing is inserted, removed or noted, and no `Held` is made — its end
/// does work of its own.
fn marks_of(block: usize) -> Marks {
    let Ok(g) = GUARDS[shard_of(block)].try_lock() else {
        return Marks::default();
    };
    Marks::of(&g, block)
}

/// The record of a write at `at` (block `at / BLOCK`) that `on_write` declined
/// at `gate`, after `loops` passes of its retry loop, with `opened` blocks of the
/// last open brought back and `refused` whether it refused one of its range.
///
/// Reads the state and decides nothing: it takes no guard lock ([`marks_of`]
/// tries and says so — and a fault on a thread *inside* the guards reads none of
/// their sets at all, so `under-lock` records `known = false` by construction),
/// no journal lock, and the census's read lock only where `open_fault`'s alias
/// census already reads it on a fault (`pages_of`, `shown_elsewhere`). It changes
/// no protection, no counter and no decision, and the record it keeps is kept for
/// the thread to hand out, not for a window.
fn terminal_at(
    at: usize,
    block: usize,
    gate: Gate,
    loops: u8,
    opened: usize,
    refused: bool,
    came: Tail,
    offlock: GiveBack,
    fallback: GiveBack,
) -> Terminal {
    let regions = regions_of(block, false);
    let terminal = Terminal {
        at,
        block,
        gate,
        loops,
        opened,
        refused,
        writable: writable(at),
        bit: PROTECTED.any(block, block + 1),
        in_flight: IN_FLIGHT.any(block, block + 1),
        marks: if gate == Gate::UnderLock { Marks::default() } else { marks_of(block) },
        regions_all: regions.all,
        regions_any: regions.any,
        elsewhere: elsewhere(block * BLOCK, BLOCK).len(),
        changes: changes(),
        // SAFETY: a question about this thread.
        thread: unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() },
        // (T042: what the handler's own work answered, passed in as it stood at
        // the return — `NotRun`/`None` on every gate that reached neither.)
        came,
        offlock,
        fallback,
        // (T043: the block's regions as this decision found them — one to three
        // queries, once a decline, and never read off the live protection when
        // the line is printed.)
        regions_at: RegionsAt::of(block),
    };
    keep_terminal(&terminal);
    terminal
}

/// [`terminal_at`], its line printed, and the handler's answer: a call site reads
/// `return terminal_decline(...)` and nothing of the decision moves with it.
///
/// Unconditional, and outside every window: a decline is the one event that can
/// end the process, so its line is printed where it happens and not kept for a
/// forty-frame capture — which is why run99's fatal was not caught. A decline the
/// title's own handler then answers (`skip_null_faults`) prints too: the handler
/// cannot know whether this one is the last, and the line before the end names
/// the one that was. Nothing is counted, nothing is stored, and no switch of the
/// fault book's is read.
///
/// `at` is the exception's address where the system gave one
/// (`NumberParameters >= 2`); a `not-write` record with `at = 0` may be an
/// exception that carried no address at all.
fn terminal_decline(
    at: usize,
    block: usize,
    gate: Gate,
    loops: u8,
    opened: usize,
    refused: bool,
    came: Tail,
    offlock: GiveBack,
    fallback: GiveBack,
) -> i32 {
    let terminal = terminal_at(at, block, gate, loops, opened, refused, came, offlock, fallback);
    tracing::warn!(terminal = %terminal.line(), "a write the guards declined (T041)");
    windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_CONTINUE_SEARCH
}

thread_local! {
    /// T041: the first terminal record this thread took, and how many it took. The first is kept whole,
    /// so a second decline on the same thread cannot hide the record a test is reading.
    static TERMINAL: std::cell::Cell<Option<Terminal>> = const { std::cell::Cell::new(None) };
    static TERMINALS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Keeps `terminal` for this thread, if this thread has not kept one already.
fn keep_terminal(terminal: &Terminal) {
    let _ = TERMINAL.try_with(|slot| {
        if slot.get().is_none() {
            slot.set(Some(*terminal));
        }
    });
    let _ = TERMINALS.try_with(|n| n.set(n.get() + 1));
}

/// The terminal record this thread's last declined write left, if any.
#[cfg(test)]
fn terminal_in_test() -> Option<Terminal> {
    TERMINAL.try_with(|slot| slot.get()).ok().flatten()
}

/// How many declined writes this thread's handler made since [`forget_terminal`].
#[cfg(test)]
fn terminals_in_test() -> u32 {
    TERMINALS.try_with(|n| n.get()).unwrap_or(0)
}

/// Clears what this thread's earlier declines left (there is one record a
/// process, so nothing of production ever clears it).
#[cfg(test)]
fn forget_terminal() {
    let _ = TERMINAL.try_with(|slot| slot.set(None));
    let _ = TERMINALS.try_with(|n| n.set(0));
}

/// Whether a write fault to a block a protection call's open left read-only
/// with no bit of ours is opened by the handler ([`desynced_block`],
/// [`read_only_block`]); `=0`: declined, as it was before the fallback
/// (`VICTORY_PROTECT_FALLBACK`).
///
/// The desync it is for is not one path's: a call over a span leaves the block
/// read-only with the bit and entry the open took, whether the call was the
/// whole of one run or a span over blocks read-only already. So it is not tied
/// to [`protect_off_lock`]; the window outlives the switches that widen it.
fn protect_fallback() -> bool {
    crate::toggled!("VICTORY_PROTECT_FALLBACK")
}

/// Whether the Δ-without-record tail door is on — the block run110's write died
/// on: read-only by our hand, owned by the region walk, and with no bit, entry,
/// covered fault, claim or other view of it saying so
/// ([`delta_without_record`]).
///
/// On, such a block is opened through [`open_every_view`] and the store resumed,
/// where the handler declines it today; the door fails closed for everything
/// else (a block not ours, one the guards are to leave alone, one whose page is
/// not read-only, one read-only for a reason that is not ours). **Off**
/// (`VICTORY_GUARD_DELTA_DOOR=1` turns it on): the state is one the guards
/// cannot prove, and a store onto it is the handler's to refuse until a run says
/// the door is what the block needed (T043's part 2).
fn delta_door() -> bool {
    #[cfg(test)]
    if let Some(on) = seams::delta_door_in_test() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // (Only `1` is on: unset, `0`, or any other word is off.)
    *ON.get_or_init(|| std::env::var_os("VICTORY_GUARD_DELTA_DOOR").is_some_and(|v| v == "1"))
}

/// Whether the write at `at` (block `block`) is the state T043's door is for:
/// the page read-only by our hand, a region of the block the walk calls ours,
/// and nothing of the guards' — no bit, entry, covered fault, claim, clean note,
/// other view — saying anything of it. A `desynced` record is not a refusal: it
/// is "read-only by our hand, and nothing else", which is the state the door is
/// for — the handler records one where an open's give-back counted a block whose
/// page did not come back, and the door is what can still open it.
///
/// Fails closed for everything else, and each clause is a refusal: a page not
/// `PAGE_READONLY` exactly (code, `PAGE_NOACCESS`, a `PAGE_GUARD`, a protection
/// of the title's own), memory at home for its host heap
/// ([`crate::inplace::home_stays_writable`]), a block another asking holds, has
/// told clean, covered or absent, a block the guards are to leave alone or one
/// the census made foreign, a page shown at more than one address, and a block a
/// protection call is over. Nothing is opened here: the handler's door opens it
/// and refuses if any view does not come back.
fn delta_without_record(at: usize, block: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_READONLY, VirtualQuery,
    };
    // (The page the store came at, asked of itself: read-only exactly, and not
    // for a reason of its own. `writable(at)` above already said no; this says
    // the no is ours to lift — a view made read-only by the guards, not code,
    // not a hole, not the title's own protection.)
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: plain data filled in by the query.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, std::mem::size_of_val(&info)) };
    if n == 0
        || info.State != MEM_COMMIT
        || info.Protect != PAGE_READONLY
        || info.Type == MEM_IMAGE
        || crate::inplace::home_stays_writable(at, 1)
    {
        return false;
    }
    // (Nothing of the guards' in flight over it: the bit is set before the call
    // and outlives it to the note, and a claim is another asking's.)
    if PROTECTED.any(block, block + 1) || IN_FLIGHT.any(block, block + 1) {
        return false;
    }
    let marks = marks_of(block);
    if !marks.known
        || marks.protected
        || marks.clean
        || marks.absent
        || marks.held
        || marks.covered
        || marks.foreign
        || marks.left_alone
        || marks.aliased
    {
        return false;
    }
    // (One view of the page: a page shown twice is [`open_every_view`]'s on the
    // fallback's record, and the door does not take a copy's page by itself.)
    if !elsewhere(block * BLOCK, BLOCK).is_empty() {
        return false;
    }
    // (A region of the block the walk calls ours: the memory is the title's, not
    // a page read-only for another's reasons.)
    regions_of(block, false).any
}

/// Whether the Δ door may open `block` now: always, but for a fixture's cap on
/// its resumptions ([`seams::arm_door_once`]) — a door that resumes a store onto
/// a page it did not prove faults again and is resumed again, and a suite that
/// waits is no measurement.
fn door_may_open(block: usize) -> bool {
    #[cfg(test)]
    if let Some(may) = seams::door_may_resume(block) {
        return may;
    }
    let _ = block;
    true
}

/// How many stores the Δ-without-record door resumed since the process began
/// ([`delta_door`]; T043's part 2). The record's line prints it beside the gate
/// (`door=`), so a run says how far the door was leaned on; a fixture reads it
/// with [`door_resumed_in_test`].
static DOOR_RESUMED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// [`DOOR_RESUMED`], for a fixture (`VICTORY_GUARD_DELTA_DOOR`).
#[cfg(test)]
fn door_resumed_in_test() -> u32 {
    DOOR_RESUMED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether `g` holds a block opened by a title's write while a protection call
/// was over it ([`Guards::desynced`], recorded by [`open_fault`]) — and
/// nothing that says it is not the guards' to open: no entry of theirs, no
/// block of someone else's, no hole, none the kernel writes or a change took,
/// no claim of a protection being asked for, and not the journal's.
///
/// A page the title shows at more than one address is not taken: the write
/// that opened it opened one view, its other views are read-only by our hand
/// still, and opening this one alone would leave a copy of another taking the
/// page for current while it can be written (see `open_fault`'s `told`, and
/// the step [`ViewsStep`] is for). The off-lock window is a page shown once's
/// ([`apply_runs`]): a page shown twice is protected under the lock.
fn desynced_block(g: &Guards, block: usize) -> bool {
    g.desynced.contains(&block)
        && !g.protected.contains(block)
        && !g.clean.contains(block)
        && !g.absent.contains(block)
        && !g.held.contains(block)
        && !g.foreign.contains(&block)
        // (Not while a call is over it — `IN_FLIGHT`, set for the span before
        // Windows is asked and cleared the moment it answers — and not the
        // claim: the claim outlives the call, to the note that gives back and
        // notes, and a write in that interval is a block read-only with the
        // open recorded, which is this handler's. Asking the claim refused it.)
        && !IN_FLIGHT.any(block, block + 1)
        && !g.left_alone(block)
        && !watched(block)
        && !g.aliased.contains(block)
        && elsewhere(block * BLOCK, BLOCK).is_empty()
}

/// Whether `g` holds a block opened by a title's write while a protection call
/// was over it ([`Guards::desynced`]) on a page the title shows at more than
/// one address: the one case [`desynced_block`] refuses, and
/// [`open_every_view`] is for. Every entry that says the block is not the
/// guards' to open is the same; the alias is what differs.
fn desynced_alias_block(g: &Guards, block: usize) -> bool {
    g.desynced.contains(&block)
        && !g.protected.contains(block)
        && !g.clean.contains(block)
        && !g.absent.contains(block)
        && !g.held.contains(block)
        && !g.foreign.contains(&block)
        // (As [`desynced_block`]: a call in flight is not a claim that has
        // outlived its call.)
        && !IN_FLIGHT.any(block, block + 1)
        && !g.left_alone(block)
        && !watched(block)
        && (g.aliased.contains(block) || !elsewhere(block * BLOCK, BLOCK).is_empty())
}

/// Opens every view of `block`'s page in one [`ViewsStep`] — the view the
/// title's write faulted in, out of `protected` and recorded in `desynced`,
/// and every other view the guards hold read-only — and says whether the page
/// can be written at every one of them.
///
/// A page shown at more than one address is the case [`desynced_block`] does
/// not take one view of: one view opened and its others left reading a page
/// that can be written is a copy taken for current of memory that changed, and
/// one view opened and another declined is the run70/75 crash at a second
/// address. The selection a merge's gaps are made with refuses such a block
/// ([`passed_over`]), so this is for the view the title maps after the plan was
/// made — inside the call's window or after it — which no selection can see.
///
/// Nothing is resumed unless every give-back came back, and no view of the
/// page is left clean: what the step holds is the page's state at all its
/// views, and the write goes on only onto a page that is writable at all of
/// them. One that Windows refuses keeps its `desynced` record, and the write
/// after it is this handler's again.
fn open_every_view(block: usize) -> bool {
    let _step = ViewsStep::take();
    let mut views: Vec<usize> = vec![block];
    for (_page, others) in elsewhere(block * BLOCK, BLOCK) {
        views.extend(others.iter().map(|other| other / BLOCK));
    }
    views.sort_unstable();
    views.dedup();
    // (Told written at every view before any of them is opened: nothing of the
    // page is taken for current, at any address, while it can be written.)
    for &each in &views {
        let mut g = Guards::lock(shard_of(each));
        g.clean.remove(each);
        unpublish(each, Why::EveryView);
        alias_forgotten(&mut g, each);
    }
    // (Every one the guards hold read-only — the fault's own block included,
    // whose record the give-back is what repairs — given its write access
    // back, one shard's lock at a time.)
    let mut every = true;
    for &each in &views {
        let mut g = Guards::lock(shard_of(each));
        // (Held read-only by the guards: an entry of theirs, the bit, or the
        // record of an open whose give-back was refused — a view left read-only
        // with nothing else to know it by, which is [`desynced_block`]'s case
        // and what [`open_fault`] leaves of a block it could not give back.)
        let held = each == block
            || g.protected.contains(each)
            || PROTECTED.all(each, each + 1)
            || g.desynced.contains(&each);
        if !held {
            // (A view with no committed title region is gone, not a refused
            // give-back. An owned one that is present must be writable; one
            // read-only for its own reason still declines.)
            every &= regions_absent_or_writable(each);
            continue;
        }
        g.protected.remove(each);
        if make_writable_recorded(&[each]) && regions_writable(each) {
            g.desynced.remove(&each);
        } else {
            // (Read-only still — or a region of it that the give-back did not
            // touch is (T043) — and no longer ours to call guarded: recorded,
            // so that its own next fault is this handler's to take, and
            // nothing of the page is left clean above for a copy to trust.)
            g.desynced.insert(each);
            every = false;
        }
    }
    if every {
        // (The fault's block opened, as the fault's own open would have.)
        let mut g = Guards::lock(shard_of(block));
        g.opened(block);
        #[cfg(feature = "diagnostics")]
        crate::faultbook::note(crate::faultbook::What::Open, block, 0, 0);
    }
    every
}

/// Whether the whole 64 KiB block `block` is committed data of views of the
/// title's that is read-only *exactly*: each committed region of it one
/// protection — `PAGE_READONLY` with no `PAGE_GUARD`, no `PAGE_NOACCESS`, no
/// execute and no write-copy (the protections that stay refused, as
/// [`set_read_only`] and [`writable_one`] ask of what Windows reports), no
/// image (code), and a view over the region ([`is_view`], as [`guard`] asks
/// it) — and the page `at` in one of them.
///
/// A block is not always one region: a view the host has unmapped in part
/// leaves views of the block and a hole between them, and what stays is
/// read-only by our hand still. The hole is nothing to validate (it is not
/// writable and never will be through the guards), and the regions after it
/// are looked at in their turn: a record kept for such a block
/// ([`Guards::desynced`]) is one the handler can act on, a region at a time
/// ([`writable_regions`]).
fn read_only_block(block: usize, at: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_FREE, MEM_IMAGE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_READONLY, VirtualQuery,
    };
    let (start, end) = (block * BLOCK, (block + 1) * BLOCK);
    if !(start..end).contains(&at) {
        return false;
    }
    let owner = base_owner(start, end);
    let mut walk = start;
    let mut here = false;
    while walk < end {
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        let n = unsafe { VirtualQuery(walk as *const _, &mut info, size_of_val(&info)) };
        if n == 0 {
            return false;
        }
        let region_end = (info.BaseAddress as usize).saturating_add(info.RegionSize).min(end);
        if region_end <= walk {
            return false;
        }
        match info.State {
            // (A hole — a placeholder a view was unmapped out of, or memory the
            // host has given back: nothing of the title's to write there, and
            // nothing of the block's to validate.)
            MEM_FREE | MEM_RESERVE => {}
            MEM_COMMIT => {
                if info.Protect != PAGE_READONLY
                    || info.Type == MEM_IMAGE
                    || !owned_region(walk, region_end, info.AllocationBase as usize, owner)
                {
                    return false;
                }
                if (walk..region_end).contains(&at) {
                    here = true;
                }
            }
            _ => return false,
        }
        walk = region_end;
    }
    here
}

/// Serializes tests that exercise the single process-global standing asking
/// (`ask_once` / `ask_ahead` / `ask_rest` / `ask_once_end`), which the runtime
/// drives from one submitting thread.
#[cfg(test)]
pub(crate) fn lock_standing_asking() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod parts_tests {
    use super::*;

    #[test]
    fn the_parts_of_a_page_written_since_it_was_taken() {
        let mut j = Journal {
            written: BTreeMap::new(),
            parts: std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::new()),
            ahead: Vec::new(),
            ahead_asked: 0,
            kept: false,
            region_last: Vec::new(),
            piece_last: Vec::new(),
            block_last: Vec::new(),
        };
        assert_eq!(j.parts_since(7, 0), WHOLE);
        assert_eq!(j.note(7, WHOLE, 3), 0);
        // Parts 0 and 5 at 4, part 5 again at 6: at 2 the whole page is due.
        assert_eq!(j.note(7, 0b10_0001, 4), 3);
        assert_eq!(j.note(7, 0b10_0000, 6), 4);
        assert_eq!(j.parts_since(7, 2), WHOLE);
        assert_eq!(j.parts_since(7, 3), 0b10_0001);
        assert_eq!(j.parts_since(7, 4), 0b10_0000);
        assert_eq!(j.parts_since(7, 5), 0b10_0000);
        assert_eq!(j.parts_since(7, 6), 0);
        // Written whole: all of it, whoever took it before.
        assert_eq!(j.note(7, WHOLE, 8), 6);
        assert_eq!(j.parts_since(7, 7), WHOLE);
        // A page never written before: what was not named was never written.
        assert_eq!(j.note(9, 0b100, 9), 0);
        assert_eq!(j.parts_since(9, 5), 0b100);
    }
}

#[cfg(test)]
mod shard_tests {
    use super::*;

    /// A block of the region `region`, at its first block.
    fn at(region: usize) -> usize {
        region * SHARD_REGION_BLOCKS
    }

    /// The state of a region's blocks is one shard's, and that of the one
    /// mutex is the only one.
    #[test]
    fn a_region_keeps_its_blocks_in_one_shard() {
        for region in [0, 1, 27, 56, 64, 65, 1023, 4096] {
            let shard = shard_for(region, SHARDS);
            assert_eq!(shard, shard_for(region, SHARDS));
            assert!(shard < SHARDS);
            // Every block of it, the last one too.
            for block in [at(region), at(region) + 1, at(region) + SHARD_REGION_BLOCKS - 1] {
                assert_eq!(shard_for(block / SHARD_REGION_BLOCKS, SHARDS), shard);
            }
            // The next region's first block is another's (the hash of two
            // regions in a row does not collide here, nor near here).
            assert_eq!(shard_for(region, 1), 0);
        }
    }

    /// The title's big heaps lie in a handful of regions: they must not all
    /// come out in one shard, or nothing is gained.
    #[test]
    fn the_title_s_regions_are_spread() {
        // The prologue's heaps: 0x6fae0000, 0xe22210000, 0x101f600000 and the
        // 0x106f… ones.
        let regions = [27, 56, 64, 65, 66, 67];
        let mut shards: Vec<usize> = regions.iter().map(|&region| shard_for(region, SHARDS)).collect();
        let before = shards.len();
        shards.sort_unstable();
        shards.dedup();
        assert!(shards.len() >= 3, "regions {regions:?} share {} shards", shards.len());
        assert_eq!(before, regions.len());
        // Nothing of the spread is one shard's by accident: 256 regions in a
        // row fill every shard.
        let mut per = [0usize; SHARDS];
        for region in 0..256 {
            per[shard_for(region, SHARDS)] += 1;
        }
        assert!(per.iter().all(|&n| (30..=34).contains(&n)), "{per:?}");
    }

    /// The parts of a range: in address order, no gap and no overlap, each
    /// in one region, and each known by the shard of that region.
    #[test]
    fn a_range_is_cut_into_its_regions_in_address_order() {
        let (first, last) = (at(64) + 3, at(67) + 5);
        let parts: Vec<(usize, usize, usize)> = segments_with(first, last, SHARDS).collect();
        assert_eq!(parts.first().map(|p| p.1), Some(first));
        assert_eq!(parts.last().map(|p| p.2), Some(last));
        let mut block = first;
        for &(shard, from, to) in &parts {
            assert_eq!(from, block, "a gap or an overlap at {block}");
            assert!(from < to);
            assert_eq!(from / SHARD_REGION_BLOCKS, (to - 1) / SHARD_REGION_BLOCKS, "one region a part");
            assert_eq!(shard, shard_for(from / SHARD_REGION_BLOCKS, SHARDS));
            block = to;
        }
        assert_eq!(parts.len(), 4, "one part a region: {parts:?}");
        // One shard, the mutex of before: one part for the whole range.
        let one: Vec<(usize, usize, usize)> = segments_with(first, last, 1).collect();
        assert_eq!(one, [(0, first, last)]);
        // Nothing of a range of no blocks.
        assert_eq!(segments_with(first, first, SHARDS).count(), 0);
    }

    /// A run of blocks made read-only by our hand is given back writable in
    /// one call, and a run one block of which is writable already is taken as
    /// one too (its protection is what we left there, as far as the call
    /// says).
    #[test]
    fn a_run_is_given_back_writable_in_one_call() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_READONLY, PAGE_READWRITE,
            VirtualAlloc, VirtualFree, VirtualQuery,
        };
        const MEM_WRITE_WATCH: u32 = 0x20_0000;
        // SAFETY: fresh pages, freed at the end.
        let p = unsafe {
            VirtualAlloc(std::ptr::null(), 3 * PAGE, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE)
        } as usize;
        assert_ne!(p, 0);
        let blocks: Vec<usize> = (0..3).map(|i| p / BLOCK + i).collect();
        let protection = |block: usize| {
            // SAFETY: plain data filled in by the query.
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a valid out pointer of the right size.
            unsafe { VirtualQuery((block * BLOCK) as *const _, &mut info, size_of_val(&info)) };
            info.Protect
        };
        // Two blocks, read-only by our hand: one call gives them back.
        assert!(set_read_only(blocks[0], blocks[1] + 1));
        assert_eq!((protection(blocks[0]), protection(blocks[1])), (PAGE_READONLY, PAGE_READONLY));
        make_writable(&blocks[..2]);
        assert_eq!((protection(blocks[0]), protection(blocks[1])), (PAGE_READWRITE, PAGE_READWRITE));
        assert!(!PROTECTED.all(blocks[0], blocks[0] + 1), "not noted guarded");
        assert!(!PROTECTED.all(blocks[1], blocks[1] + 1));
        // A run that takes in a block that was writable already: the run is
        // read-only by its first block, and every block of it is given back.
        assert!(set_read_only(blocks[0], blocks[1] + 1));
        make_writable(&blocks);
        assert_eq!((protection(blocks[0]), protection(blocks[2])), (PAGE_READWRITE, PAGE_READWRITE));
        // With the runs off, one call a block, as it was before.
        assert!(set_read_only(blocks[0], blocks[1] + 1));
        for block in &blocks[..2] {
            writable_one(*block);
        }
        assert_eq!(protection(blocks[0]), PAGE_READWRITE);
        // SAFETY: our own pages, as allocated above.
        unsafe { VirtualFree(p as *mut _, 3 * PAGE, MEM_RELEASE) };
    }

    /// Blocks that follow one another are one ask of Windows.
    #[test]
    fn runs_join_blocks_that_follow() {
        assert_eq!(runs_of(&[]), Vec::new());
        assert_eq!(runs_of(&[7]), [(7, 8)]);
        assert_eq!(runs_of(&[5, 6, 7, 9, 10, 12]), [(5, 8), (9, 11), (12, 13)]);
        // A whole view's blocks (the 174 MB heap is 2,784 of them): one run,
        // where there was a call for each.
        let heap: Vec<usize> = (1000..1000 + 2784).collect();
        assert_eq!(runs_of(&heap), [(1000, 1000 + 2784)]);
    }

    /// Blocks are looked at under the lock of the shard they are in, in
    /// shard order, one group for each.
    #[test]
    fn blocks_are_grouped_by_their_shard() {
        let blocks: Vec<usize> = (0..64).map(|region| at(region) + 2).collect();
        let groups = by_shard(blocks.clone());
        let mut seen: Vec<usize> = Vec::new();
        let mut last = 0;
        for (shard, group) in &groups {
            assert!(*shard < shard_count());
            if !seen.is_empty() {
                assert!(*shard > last, "shard order");
            }
            last = *shard;
            assert!(group.iter().all(|&block| shard_for(block / SHARD_REGION_BLOCKS, shard_count()) == *shard));
            seen.extend(group);
        }
        seen.sort_unstable();
        assert_eq!(seen, blocks, "every block once");
        assert_eq!(by_shard(Vec::new()).len(), 0);
        // One that is there twice is looked at once.
        let twice = by_shard(vec![at(3), at(3), at(4)]);
        assert_eq!(twice.iter().map(|(_, g)| g.len()).sum::<usize>(), 2);
    }
}

/// Reservations of the title's in which memory comes to be only as its
/// physical pages shown there, and which the host does not call views: under
/// Wine the runtime shows those pages with the host kernel's `mmap` in plain
/// reservations (`victory-hle`'s `wine_map`), and a query says "private" of
/// them. Start and end, in order; none on Windows.
static VIEW_SPACE: std::sync::RwLock<Vec<(usize, usize)>> = std::sync::RwLock::new(Vec::new());
static VIEW_SPACE_ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The runtime made (`there`) or gave up such a reservation, or part of one,
/// at `[at, at + len)` ([`VIEW_SPACE`]).
pub fn title_view_space(at: usize, len: usize, there: bool) {
    let (start, end) = (at, at.saturating_add(len));
    let mut spaces = VIEW_SPACE.write().unwrap_or_else(|e| e.into_inner());
    // What was known of the range goes; what lies beside it stays.
    let mut now: Vec<(usize, usize)> = Vec::with_capacity(spaces.len() + 2);
    for &(a, b) in spaces.iter() {
        if a < start.min(b) {
            now.push((a, start.min(b)));
        }
        if end.max(a) < b {
            now.push((end.max(a), b));
        }
    }
    if there && start < end {
        now.push((start, end));
    }
    now.sort_unstable();
    *spaces = now;
    VIEW_SPACE_ANY.store(!spaces.is_empty(), std::sync::atomic::Ordering::Relaxed);
}

/// Whether `at` lies in a reservation of [`VIEW_SPACE`]: what is committed
/// there is a view of the title's pages, whatever the host calls it.
pub(crate) fn in_view_space(at: usize) -> bool {
    if !VIEW_SPACE_ANY.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let spaces = VIEW_SPACE.read().unwrap_or_else(|e| e.into_inner());
    let n = spaces.partition_point(|s| s.0 <= at);
    n > 0 && at < spaces[n - 1].1
}

/// Renderer port #7's switch (`VICTORY_PORT_JOURNAL=1`, off by default):
/// the heaps' records asked for at the title's submit (`crate::port_journal`)
/// are here with it; the journal's notes in parts of their own
/// ([`port_journal_counts`]) are not (see [`PORT_JOURNAL_PARTS_ABSENT`]).
pub(crate) fn port_journal() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_PORT_JOURNAL") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PORT_JOURNAL").is_some_and(|v| v == "1"))
}

/// Said once, where the frame line would count the journal's parts.
const PORT_JOURNAL_PARTS_ABSENT: &str = "the journal's notes in parts of their own are not in this tree (the Wine tree keeps the journal whole)";

/// Renderer port #7's journal counts: here only the word that the parts are
/// not ([`PORT_JOURNAL_PARTS_ABSENT`]).
pub(crate) struct PortJournalCounts;

impl PortJournalCounts {
    pub(crate) fn per_frame(&self, _frames: f64) -> &'static str {
        PORT_JOURNAL_PARTS_ABSENT
    }
}

/// [`PortJournalCounts`], taken.
pub(crate) fn port_journal_counts() -> PortJournalCounts {
    PortJournalCounts
}

/// Renderer port #6's guard planning (`VICTORY_PORT_GUARD=1`, off by
/// default). Its guards, shared with the faults and their claims on blocks,
/// are not in this tree's `watch`: the guards here are held alone, with the
/// faults of our own memory let through under them ([`Held`]). Off, so the
/// planning they make wider is not asked for.
pub(crate) fn port_guard_plan() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let set = *ON.get_or_init(|| std::env::var_os("VICTORY_PORT_GUARD").is_some_and(|v| v != "0"));
    if set {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                "VICTORY_PORT_GUARD is set, but renderer port 6's guards shared with the faults are not in this tree \
                 (UPSTREAM.md): the guards are held alone, as before"
            );
        });
    }
    false
}

/// Renderer port #6's line of the frame lines: nothing here (no shared
/// guards to count).
#[allow(unused_variables)]
pub(crate) fn port_guard_line(frames: f64) {}

/// Renderer port #7's line of the askings made each range alone: nothing
/// here (`crate::watch::ask_rest` asks them as before).
#[allow(unused_variables)]
pub(crate) fn alone_line(frames: f64) {}

/// Test-only seams into the protection path, for the tests of the handler's
/// fallback ([`protect_fallback`]): the run70/75 window driven on purpose, a
/// give-back Windows refuses, and the journal's block. Each is armed on the
/// thread that asks (a test's own) and is inert until armed; the code they
/// reach is the code a run takes, not a copy of it.
#[cfg(test)]
mod seams {
    use super::BLOCK;
    use std::cell::Cell;

    thread_local! {
        /// The block a test asks the merge's selection to consider (0: none):
        /// the block after a call's span, read-only already — a coalesced
        /// call's gap, which [`passed_over`] decides like any other
        /// ([`candidate_gap`]).
        static WIDENED: Cell<usize> = const { Cell::new(0) };
        /// The address a title write is made at, inside the moment between a
        /// call's claim and the call (0: none).
        static WRITE_AT: Cell<usize> = const { Cell::new(0) };
        /// The block whose give-back is to fail (0: none).
        static GIVE_BACK: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
        /// The block whose give-back is to fail *after* the others of its run
        /// came back (0: none): the run's call refused, then this block's
        /// ([`partial_give_back_run`], [`partial_give_back_one`]) — a group
        /// that comes back in part, which no bool of [`make_writable`]'s says
        /// ([`arm_partial_give_back`]).
        static PARTIAL: Cell<usize> = const { Cell::new(0) };
        /// The page whose region the give-back's walk is to read as not ours to
        /// touch (0: none): the census losing a view's region between the guard
        /// and the give-back, as run110's block was left — its mapped region
        /// three pages in, not given back, and the block read-only with no bit
        /// of ours afterwards (T043, [`super::regions_of`]). One-shot, and only
        /// the give-back's walk is armed: the walk that asks whether a block
        /// came back sees the region as it is, which is the proof the call
        /// sites take ([`arm_region_skipped`]).
        static SKIPPED: Cell<usize> = const { Cell::new(0) };
        /// [`super::delta_door`] for one test (`None`: as the switch has it): the
        /// switch is read once for the process, and the door's two sides are one
        /// fixture's ([`arm_delta_door`]).
        static DOOR: Cell<Option<bool>> = const { Cell::new(None) };
        /// The block a fixture caps the door's resumptions for, and how many are
        /// left (0, 0: no cap): `(block, left)` ([`arm_door_once`]). A door that
        /// resumes a store onto a page it did not prove faults again and is
        /// resumed again — for ever. The cap makes that one resume and no more,
        /// so the test sees the resume and fails on it, instead of the suite
        /// waiting on a store that never lands.
        static DOOR_ONCE: Cell<(usize, u8)> = const { Cell::new((0, 0)) };
        /// Region queries made through `allocation_at`, for the no-query
        /// ordinary give-back regression.
        static QUERIES: Cell<usize> = const { Cell::new(0) };
        /// The block `watched` is to say is the journal's (0: none).
        static WATCHED: Cell<usize> = const { Cell::new(0) };
        /// The calls `set_read_only` made on this thread, in order, by span in
        /// blocks ([`note_call`], [`take_calls`]): what the granularity of an
        /// asking is counted and read by.
        static CALLS: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
        /// The closure run inside the next claim-checked call's window, after
        /// the armed write and before Windows is asked ([`in_window`]).
        static IN_WINDOW: std::cell::RefCell<Option<Box<dyn FnMut(usize, usize)>>> = const { std::cell::RefCell::new(None) };
        /// The closure run once the next call has answered and its
        /// `IN_FLIGHT` bits are cleared, before the note ([`after_call`]): the
        /// claim is held for the whole of it.
        static AFTER_CALL: std::cell::RefCell<Option<Box<dyn FnMut(usize, usize)>>> = const { std::cell::RefCell::new(None) };
        /// The closure run between the attempts of [`super::again_after_change`],
        /// once per try and before the count is read ([`between_attempts`]):
        /// what another thread does in that gap.
        static BETWEEN: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
        /// The block whose protection call Windows is to refuse (0: none):
        /// the span's call answers "no", as a page it may not change does, and
        /// what the asking took is left for the give-back ([`call_refused`]).
        static REFUSED: Cell<usize> = const { Cell::new(0) };
        /// [`open_one_view`] for one test (`None`: as the switch has it): the
        /// switch itself is read once for the process, and a fixture of a
        /// page's other views needs the open to take them.
        static ONE_VIEW: Cell<Option<bool>> = const { Cell::new(None) };
        /// [`guard_batch`] for one test (`None`: as the switch has it): the
        /// switch is read once for the process, and a test of both arms needs
        /// it both ways ([`arm_guard_batch`]).
        static BATCH: Cell<Option<bool>> = const { Cell::new(None) };
        /// The frame's allowance of batched calls for one test (`None`: as it
        /// is), the spend starting from nothing whenever it is armed
        /// ([`arm_batch_cap`]).
        static BATCH_CAP: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// [`guard_batch`] as the test arming it would have the switch: `true`
    /// batches, `false` protects each run as it does today — the two arms of
    /// the A/B, in one process.
    pub(super) fn arm_guard_batch(on: bool) {
        BATCH.set(Some(on));
    }

    /// [`arm_guard_batch`]: `None` unless a test armed it.
    pub(super) fn guard_batch_in_test() -> Option<bool> {
        BATCH.get()
    }

    /// The frame's allowance of batched calls, armed for one test with the
    /// spend set to nothing: a plan above it falls back to today's calls
    /// ([`super::batch_cap`]). The spend is the frame's, so a test that armed a
    /// cap would otherwise start from every call the tests before it made.
    pub(super) fn arm_batch_cap(calls: usize) {
        super::BATCH_BUDGET.store(0, std::sync::atomic::Ordering::Relaxed);
        BATCH_CAP.set(Some(calls));
    }

    /// [`arm_batch_cap`]: `None` unless a test armed it.
    pub(super) fn batch_cap_in_test() -> Option<usize> {
        BATCH_CAP.get()
    }

    /// [`open_one_view`] as the test arming it would have the switch: `false`
    /// opens the page's other views with the one written
    /// (`VICTORY_OPEN_ONE_VIEW=0`'s way, one give-back a shard).
    pub(super) fn arm_open_one_view(one: bool) {
        ONE_VIEW.set(Some(one));
    }

    /// [`arm_open_one_view`]: `None` unless a test armed it.
    pub(super) fn open_one_view_in_test() -> Option<bool> {
        ONE_VIEW.get()
    }

    /// The block after a merge's span that a test asks the selection to
    /// consider — "a coalesced call over the piece and the `gap` after it"
    /// (`VICTORY_PROTECT_COALESCE`), armed for one call. It is a candidate
    /// like any other block: [`apply_runs`]' selection decides it with
    /// [`passed_over`], so a gap the merge may not take (a page shown at
    /// another address, one another asking holds) is refused here too.
    pub(super) fn arm_widened_call(gap: usize) {
        WIDENED.set(gap);
    }

    /// [`arm_widened_call`]: whether the armed gap is the block at `end` (the
    /// span's end before the candidate), the arm spent either way — and spent
    /// when the regular selection has already passed it.
    pub(super) fn candidate_gap(end: usize) -> bool {
        let gap = WIDENED.get();
        if gap == 0 || gap > end {
            return false;
        }
        WIDENED.set(0);
        gap == end
    }

    /// A title write at `at`, made inside the next claim-checked call whose
    /// span holds it: the write that opens a block of the span between the
    /// claim and the call, one-shot.
    pub(super) fn arm_interleaved_write(at: usize) {
        WRITE_AT.set(at);
    }

    pub(super) fn interleave_write(from: usize, to: usize) {
        let at = WRITE_AT.get();
        if at != 0 && (from..to).contains(&(at / BLOCK)) {
            WRITE_AT.set(0);
            // SAFETY: memory of the test's own view; the store faults into
            // the guards' handler, which opens the block it lands in.
            unsafe { (at as *mut u32).write(0x5EED_0001) };
        }
    }

    /// A closure run inside the window of the next claim-checked call, after
    /// [`interleave_write`]'s store and before Windows is asked, given the
    /// span the call is made over: the second asking, the guards' claims read
    /// as they stand, the shape seen from inside it. One-shot, like the write.
    pub(super) fn arm_in_window(f: impl FnMut(usize, usize) + 'static) {
        IN_WINDOW.with(|armed| *armed.borrow_mut() = Some(Box::new(f)));
    }

    pub(super) fn in_window(from: usize, to: usize) {
        let armed = IN_WINDOW.with(|armed| armed.borrow_mut().take());
        if let Some(mut f) = armed {
            f(from, to);
        }
    }

    /// A closure run once the next call has answered, its `IN_FLIGHT` bits
    /// cleared and the claim still held — the interval a title's write has to
    /// be taken in, and the one the note comes after. One-shot.
    pub(super) fn arm_after_call(f: impl FnMut(usize, usize) + 'static) {
        AFTER_CALL.with(|armed| *armed.borrow_mut() = Some(Box::new(f)));
    }

    pub(super) fn after_call(from: usize, to: usize) {
        let armed = AFTER_CALL.with(|armed| armed.borrow_mut().take());
        if let Some(mut f) = armed {
            f(from, to);
        }
    }

    /// A closure run between the attempts of [`super::again_after_change`], once
    /// per try and before the count is read: what another thread did in that
    /// gap — finish a change of mapping ([`note_change`]) and, if the test
    /// likes, guard the block again. Armed for the rest of the test; [`Armed`]
    /// clears it however the test ends.
    pub(super) fn arm_between_attempts(f: impl FnMut() + 'static) {
        BETWEEN.with(|armed| *armed.borrow_mut() = Some(Box::new(f)));
    }

    pub(super) fn between_attempts() {
        BETWEEN.with(|armed| {
            if let Some(f) = armed.borrow_mut().as_mut() {
                f();
            }
        });
    }

    /// A change of mapping finished: `CHANGES` as [`super::Remapping`]'s end
    /// leaves it (a start and an end, so the count is even again), which is
    /// what `again_after_change` reads and waits on.
    pub(super) fn note_change() {
        super::CHANGES.fetch_add(2, std::sync::atomic::Ordering::SeqCst);
    }

    /// A protection call Windows refuses, for the next span holding `block`:
    /// one-shot ([`call_refused`]).
    pub(super) fn arm_refused_call(block: usize) {
        REFUSED.set(block);
    }

    pub(super) fn call_refused(from: usize, to: usize) -> bool {
        let block = REFUSED.get();
        if block != 0 && (from..to).contains(&block) {
            REFUSED.set(0);
            return true;
        }
        false
    }

    /// A protection call made, `[from, to)` in blocks: what [`take_calls`]
    /// answers with.
    pub(super) fn note_call(from: usize, to: usize) {
        CALLS.with(|calls| calls.borrow_mut().push((from, to)));
    }

    /// The protection calls this thread made since the last take, in order:
    /// their number is the asking's calls and their spans what it covered.
    pub(super) fn take_calls() -> Vec<(usize, usize)> {
        CALLS.with(|calls| std::mem::take(&mut *calls.borrow_mut()))
    }

    pub(super) fn note_query() {
        QUERIES.set(QUERIES.get() + 1);
    }

    pub(super) fn take_queries() -> usize {
        QUERIES.replace(0)
    }

    /// One give-back that Windows refuses: `block`'s, one-shot.
    pub(super) fn arm_failed_give_back(block: usize) {
        GIVE_BACK.set((block, 1));
    }

    /// Two refused give-backs of the same block, then one that can come back:
    /// the handler's open and its all-view repair both refuse, leaving its
    /// mapping-change recovery to be exercised.
    pub(super) fn arm_failed_give_back_twice(block: usize) {
        GIVE_BACK.set((block, 2));
    }

    /// Refuse every give-back of `block`: a negative all-view recovery test
    /// must not turn into a success merely because recovery asked again.
    pub(super) fn arm_failed_give_back_always(block: usize) {
        GIVE_BACK.set((block, usize::MAX));
    }

    pub(super) fn give_back_fails(blocks: &[usize]) -> bool {
        let (block, left) = GIVE_BACK.get();
        if block != 0 && blocks.contains(&block) {
            GIVE_BACK.set(if left > 1 { (block, left - 1) } else { (0, 0) });
            // (What a refused call leaves: `writable_one` takes the bit out of
            // `PROTECTED` whatever Windows answers, so the pages are read-only
            // and nothing of the guards' holds them — the state a fault after
            // it meets. A seam that skipped that would hand a test a state no
            // run makes.)
            for &each in blocks {
                super::PROTECTED.clear(each);
            }
            return true;
        }
        false
    }

    /// One give-back of a run of blocks that comes back for part of it and not
    /// one block's: the run's own call refused, as one over memory not ours is
    /// ([`writable_run`]), and then, in the per-block fallback [`make_writable`]
    /// makes of that, the blocks before this one given back and this one's own
    /// call refused ([`writable_one`]). The state a group is left in when
    /// Windows refuses one block of it: some of it writable, one read-only, and
    /// `make_writable` answering false for the lot. One-shot.
    pub(super) fn arm_partial_give_back(block: usize) {
        PARTIAL.set(block);
    }

    /// [`arm_partial_give_back`]: whether the run `[from, to)` is the one
    /// armed — not spent here: the block's own call is what spends it, in the
    /// fallback the refused run sends `make_writable` to.
    pub(super) fn partial_give_back_run(from: usize, to: usize) -> bool {
        let block = PARTIAL.get();
        block != 0 && (from..to).contains(&block)
    }

    /// [`arm_partial_give_back`]: whether this block's own give-back is the one
    /// armed, one-shot — and what a refused call leaves: the bit out of
    /// `PROTECTED` whatever Windows answers, the page as it was (read-only), as
    /// [`give_back_fails`] leaves its blocks.
    pub(super) fn partial_give_back_one(block: usize) -> bool {
        if block != 0 && PARTIAL.get() == block {
            PARTIAL.set(0);
            super::PROTECTED.clear(block);
            return true;
        }
        false
    }

    /// The region starting at `page` that the give-back's walk is to read as not
    /// ours to touch — armed for one give-back of a block whose census has lost
    /// that view's region, as run110's had (T043). It is asked only where the
    /// walk gives write access back ([`super::regions_of`]'s `give`), one-shot:
    /// the walk that asks whether the block came back is not armed, and sees the
    /// region for what it is.
    pub(super) fn arm_region_skipped(page: usize) {
        SKIPPED.set(page);
    }

    /// [`arm_region_skipped`]: whether the region starting at `at` is the one
    /// armed, one-shot.
    pub(super) fn region_skipped(at: usize) -> bool {
        if at != 0 && SKIPPED.get() == at {
            SKIPPED.set(0);
            return true;
        }
        false
    }

    /// [`super::delta_door`] for one test: the switch is read once for the
    /// process, and the door's two sides are one fixture's.
    pub(super) fn arm_delta_door(on: bool) {
        DOOR.set(Some(on));
    }

    /// [`arm_delta_door`]: `None` unless a test armed it.
    pub(super) fn delta_door_in_test() -> Option<bool> {
        DOOR.get()
    }

    /// One resumption of the door for `block`, and none after it: the fixture
    /// that shows a door resuming a page it did not prove would otherwise fault
    /// and be resumed for ever (`super::door_may_open`).
    pub(super) fn arm_door_once(block: usize) {
        DOOR_ONCE.set((block, 1));
    }

    /// [`arm_door_once`]: `None` where nothing is armed; `Some(true)` for the
    /// one resumption it allows, and `Some(false)` for every one after it.
    pub(super) fn door_may_resume(block: usize) -> Option<bool> {
        let (armed, left) = DOOR_ONCE.get();
        if armed == 0 || armed != block {
            return None;
        }
        if left == 0 {
            return Some(false);
        }
        DOOR_ONCE.set((armed, left - 1));
        Some(true)
    }

    /// `block` as the journal's block, for one test (`0` to disarm).
    pub(super) fn arm_watched(block: usize) {
        WATCHED.set(block);
    }

    pub(super) fn watched_in_test(block: usize) -> bool {
        let armed = WATCHED.get();
        armed != 0 && armed == block
    }

    /// Nothing armed: a test that failed before its arm was spent leaves none
    /// for the next test the harness runs on the thread.
    pub(super) fn disarm() {
        WIDENED.set(0);
        WRITE_AT.set(0);
        GIVE_BACK.set((0, 0));
        PARTIAL.set(0);
        SKIPPED.set(0);
        DOOR.set(None);
        DOOR_ONCE.set((0, 0));
        WATCHED.set(0);
        IN_WINDOW.with(|armed| *armed.borrow_mut() = None);
        AFTER_CALL.with(|armed| *armed.borrow_mut() = None);
        BETWEEN.with(|armed| *armed.borrow_mut() = None);
        REFUSED.set(0);
        ONE_VIEW.set(None);
        BATCH.set(None);
        BATCH_CAP.set(None);
        CALLS.with(|calls| calls.borrow_mut().clear());
        QUERIES.set(0);
    }

    /// Held by a test that arms: nothing armed when it starts, and nothing
    /// armed however the test ends — a seam left armed reaches the next test's
    /// asking on the same thread (the plan's call, a give-back, a store).
    pub(super) struct Armed;

    impl Drop for Armed {
        fn drop(&mut self) {
            disarm();
        }
    }

    /// Nothing armed now; [`Armed`] disarms again when it is dropped.
    pub(super) fn armed() -> Armed {
        disarm();
        Armed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        VirtualProtect,
    };
    const MEM_WRITE_WATCH: u32 = 0x20_0000;

    #[test]
    fn written_pages_are_reported_to_every_asker() {
        // SAFETY: a fresh write-watched allocation, freed at the end.
        let p = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                4 * PAGE,
                MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH,
                PAGE_READWRITE,
            )
        } as usize;
        assert_ne!(p, 0);
        let (start, end) = (p, p + 4 * PAGE);
        // The journal may hold pages of another test's memory that was here.
        let (none, before) = writes(start, end, false).expect("watched");
        assert!(before.iter().all(|&(_, w)| w < none), "{before:?}");
        // SAFETY: committed pages of ours.
        unsafe { ((p + PAGE + 8) as *mut u8).write(1) };
        let (now, after) = writes(start, end, false).expect("watched");
        let new = |w: Vec<(usize, u64)>| w.into_iter().filter(|w| w.1 > none).collect::<Vec<_>>();
        assert_eq!(new(after), [(p / PAGE + 1, now)]);
        // Another asker after the kernel's bit was cleared still sees it.
        let (later, again) = writes(p + PAGE, p + 2 * PAGE, false).expect("watched");
        assert!(later > now);
        assert_eq!(new(again), [(p / PAGE + 1, now)]);
        let mut plain = vec![0u8; PAGE];
        assert!(
            writes(
                plain.as_mut_ptr() as usize,
                plain.as_ptr() as usize + PAGE,
                true
            )
            .is_none()
        );
        // SAFETY: our allocation.
        unsafe { VirtualFree(p as *mut _, 0, MEM_RELEASE) };
    }

    /// Every mark the guards, the journal's bits and the hot marks can hold of
    /// the blocks `[first, last)`, forgotten: the sets, the claims, the open
    /// marks, the hot marks, the kernel's ranges, the page's bits.
    ///
    /// A test's view goes and its address is the OS's again, and whatever the
    /// suite maps there next must start with nothing of it: the addresses are
    /// recycled (a `MapViewOfFile` after an unmap returns the same base often
    /// enough), and a `protected` or `protecting` entry at one is a block the
    /// next test's asking takes for the guards' and never makes read-only. The
    /// suite is one process, and a test's failure is not a boundary.
    fn forget_guard_state(first: usize, last: usize) {
        for (shard, from, to) in segments(first, last) {
            let mut g = Guards::lock(shard);
            for block in from..to {
                g.protected.remove(block);
                g.clean.remove(block);
                g.absent.remove(block);
                g.held.remove(block);
                g.foreign.remove(&block);
                g.protecting.remove(&block);
                g.opened.remove(&block);
                g.desynced.remove(&block);
                // (A block a batch's span covered and no range does — the
                // batch's alone until its first fault, [`covered_fault`].)
                g.covered.remove(block);
                // (A call the test left in flight — a panic between its set
                // and its clear — would make the next test's open at a
                // recycled block look like a race.)
                IN_FLIGHT.clear(block);
                alias_forgotten(&mut g, block);
            }
            g.kernel.retain(|&(a, b)| b <= from || to <= a);
            g.unheated(from, to);
        }
        for block in first..last {
            PUBLISHED.clear(block);
            PROTECTED.clear(block);
            BESIDE.clear(block);
        }
    }

    /// Clears stale process-global watch notes left at an address the OS just
    /// handed to a fresh test allocation.
    fn forget_test_range(at: usize, len: usize) {
        let (first, last) = (at / BLOCK, at.saturating_add(len).div_ceil(BLOCK));
        if len == 0 || first >= last {
            return;
        }
        // Wait for any in-flight `Remapping` whose `UnmapViewOfFile` freed this
        // address to drop and clear `g.changing` before we guard it.
        let _changing = title_memory_remapping();
        forget_guard_state(first, last);
        crate::inplace::views_gone(at, at.saturating_add(len));
    }

    /// A view (or two) of a section, unmapped and forgotten when this goes —
    /// however the test ends. On the failure of a test that expects one, the
    /// view would otherwise stay mapped with its blocks' marks standing, and
    /// the next test's mapping at that address would inherit them. Each view
    /// with its own length: the two views of a section need not cover the
    /// same bytes.
    struct Views {
        section: usize,
        views: Vec<(usize, usize)>,
    }

    impl Views {
        fn take(section: usize, views: &[(usize, usize)]) -> Views {
            Views { section, views: views.to_vec() }
        }
    }

    impl Drop for Views {
        fn drop(&mut self) {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
            {
                let _changing = title_memory_remapping();
                for &(view, bytes) in &self.views {
                    title_memory_remapped(view, bytes);
                    // SAFETY: a view of the section, mapped by the test.
                    unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ }) };
                }
                // Unregister before CloseHandle so a recycled handle in another
                // test cannot be unmapped here.
                crate::title_memory_section_gone(self.section);
            }
            for &(view, bytes) in &self.views {
                forget_guard_state(view / BLOCK, (view + bytes).div_ceil(BLOCK));
            }
            // SAFETY: the section's last reference.
            unsafe { CloseHandle(self.section as *mut std::ffi::c_void) };
        }
    }

    /// A page of the test's own, freed and forgotten when this goes — however
    /// the test ends (see [`Views`]).
    struct PrivatePage(usize);

    impl PrivatePage {
        fn take() -> PrivatePage {
            // SAFETY: a page of our own, freed when this goes.
            let at = unsafe { VirtualAlloc(std::ptr::null(), PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
            assert_ne!(at, 0);
            forget_test_range(at, PAGE);
            PrivatePage(at)
        }

        /// A page of our own at `at`, which the OS has just given out again —
        /// the title's own memory where a view was. Not [`PrivatePage::take`]'s
        /// `forget_test_range`: what the guards noted of that address is what
        /// this is for.
        fn reclaim(at: usize) -> PrivatePage {
            // SAFETY: the address is free (the view of it was unmapped) and the
            // page is ours, freed when this goes.
            let got = unsafe { VirtualAlloc(at as *const _, PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
            assert_eq!(got, at, "the address given out again");
            PrivatePage(at)
        }
    }

    impl Drop for PrivatePage {
        fn drop(&mut self) {
            forget_guard_state(self.0 / BLOCK, (self.0 + PAGE).div_ceil(BLOCK));
            // SAFETY: our allocation.
            unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
        }
    }

    /// A 64 KiB block of the test's own — private memory, no view and no
    /// allocation of the title's — freed and forgotten when this goes, as
    /// [`PrivatePage`] is. The whole block is the test's, so what the region
    /// walk answers of it is settled by this allocation alone.
    struct PrivateBlock(usize);

    impl PrivateBlock {
        fn take() -> PrivateBlock {
            // SAFETY: a block of our own, freed when this goes.
            let at = unsafe { VirtualAlloc(std::ptr::null(), BLOCK, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
            assert_ne!(at, 0);
            assert_eq!(at % BLOCK, 0, "a block of its own, on the guards' grid");
            forget_test_range(at, BLOCK);
            PrivateBlock(at)
        }
    }

    impl Drop for PrivateBlock {
        fn drop(&mut self) {
            forget_guard_state(self.0 / BLOCK, (self.0 + BLOCK).div_ceil(BLOCK));
            // SAFETY: our allocation.
            unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
        }
    }

    /// A kernel read into a guarded view block fails; opened first, it
    /// lands and the block counts as written.
    #[test]
    fn kernel_reads_into_guarded_blocks_after_opening() {
        use std::io::{Read, Seek, Write};
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, UnmapViewOfFile,
        };
        // SAFETY: a pagefile section of two blocks, mapped read-write.
        let view = unsafe {
            let section = CreateFileMappingW(
                -1isize as _,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                (2 * BLOCK) as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let view = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, 2 * BLOCK).Value as usize;
            CloseHandle(section);
            view
        };
        assert_ne!(view, 0);
        forget_test_range(view, 2 * BLOCK);
        assert!(guard(view, view + 2 * BLOCK).is_some()); // now read-only
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"from the disk").unwrap();
        // `ReadFile` inside: the kernel writes the view.
        let read = |file: &mut std::fs::File| {
            file.rewind().unwrap();
            // SAFETY: 13 bytes of our view, nothing else refers to them.
            let into = unsafe { std::slice::from_raw_parts_mut((view + 100) as *mut u8, 13) };
            file.read(into).is_ok_and(|n| n == 13)
        };
        assert!(
            !read(&mut file),
            "the kernel does not fault into our handler"
        );
        writing(view + 100, 13);
        assert!(read(&mut file));
        // SAFETY: the bytes just read.
        let landed = unsafe { std::slice::from_raw_parts((view + 100) as *const u8, 13) };
        assert_eq!(landed, b"from the disk");
        assert_eq!(
            guard(view, view + 2 * BLOCK),
            Some((view / PAGE..view / PAGE + 1).collect())
        );
        // Before the view goes, as the runtime does: the address may be
        // another test's the moment it is free.
        title_memory_unmapping(view, 2 * BLOCK);
        // SAFETY: our view.
        unsafe {
            UnmapViewOfFile(
                windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: view as *mut _,
                },
            )
        };
    }

    /// A placeholder of `blocks` blocks, each its own.
    fn placeholder(blocks: usize) -> usize {
        use windows_sys::Win32::System::Memory::{
            MEM_PRESERVE_PLACEHOLDER, MEM_RESERVE_PLACEHOLDER, PAGE_NOACCESS, VirtualAlloc2,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: a fresh placeholder, split.
        unsafe {
            let p = VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                blocks * BLOCK,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            ) as usize;
            assert_ne!(p, 0);
            for block in 0..blocks - 1 {
                assert_ne!(
                    VirtualFree((p + block * BLOCK) as *mut _, BLOCK, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER),
                    0
                );
            }
            forget_test_range(p, blocks * BLOCK);
            p
        }
    }

    /// Private memory of `protect` in place of the placeholder of one block.
    fn private_at(at: usize, protect: u32) {
        use windows_sys::Win32::System::Memory::{MEM_REPLACE_PLACEHOLDER, VirtualAlloc2};
        // SAFETY: our placeholder.
        let got = unsafe {
            VirtualAlloc2(
                windows_sys::Win32::System::Threading::GetCurrentProcess(),
                at as *const _,
                BLOCK,
                MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER,
                protect,
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(got as usize, at);
    }

    fn protection(at: usize) -> u32 {
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
        // SAFETY: plain data the query fills in.
        unsafe {
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            VirtualQuery(at as *const _, &mut info, size_of_val(&info));
            info.Protect
        }
    }

    /// A refresh between the opening of a kernel read's destination and the
    /// read itself leaves it open: the read lands, and is seen.
    #[test]
    fn a_refresh_leaves_open_what_the_kernel_is_writing() {
        use std::io::{Read, Seek, Write};
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, UnmapViewOfFile};
        // SAFETY: a pagefile section of two blocks, mapped read-write.
        let view = unsafe {
            let section = CreateFileMappingW(
                -1isize as _,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                (2 * BLOCK) as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, 2 * BLOCK)
        };
        let at = view.Value as usize;
        assert_ne!(at, 0);
        forget_test_range(at, 2 * BLOCK);
        let pages = |block: usize| at / PAGE + block..at / PAGE + block + 1;
        assert!(writes(at, at + 2 * BLOCK, true).is_some());
        assert!(published(at, at + 2 * BLOCK) || !light());
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"from the disk").unwrap();
        file.rewind().unwrap();
        let writing = kernel_writing(at + 100, 13);
        // The refresh: the block being written is new to it every time, and
        // stays open; the other is as it was.
        for _ in 0..2 {
            assert_eq!(guard(at, at + 2 * BLOCK), Some(pages(0).collect()));
            let (now, found) = writes(at, at + BLOCK, true).expect("a view");
            assert!(found.contains(&(at / PAGE, now)));
            assert!(writable(at) && !writable(at + BLOCK));
            assert!(!published(at, at + BLOCK));
        }
        // SAFETY: 13 bytes of our view, nothing else refers to them.
        let into = unsafe { std::slice::from_raw_parts_mut((at + 100) as *mut u8, 13) };
        assert_eq!(file.read(into).expect("the kernel's write lands"), 13);
        assert_eq!(into, b"from the disk");
        drop(writing);
        // Seen by the next refresh, and guarded again.
        assert_eq!(guard(at, at + 2 * BLOCK), Some(pages(0).collect()));
        assert!(!writable(at));
        assert_eq!(guard(at, at + 2 * BLOCK), Some(Vec::new()));
        title_memory_unmapping(at, 2 * BLOCK);
        // SAFETY: our view.
        unsafe { UnmapViewOfFile(view) };
    }

    /// A hole the kernel is to write is no known hole meanwhile, nor is one
    /// the runtime has begun to change; after that it is again.
    #[test]
    fn what_is_left_alone_is_no_known_hole() {
        let p = placeholder(3);
        title_memory_placeholder(p, 3 * BLOCK);
        let known = |block: usize| published(p + block * BLOCK, p + (block + 1) * BLOCK);
        let ask = || writes(p, p + 3 * BLOCK, true).expect("as a view");
        ask();
        let holes = known_holes();
        assert!((0..3).all(known) == holes);
        let writing = kernel_writing(p + BLOCK + 5, 100);
        for _ in 0..2 {
            assert!(known(0) == holes && !known(1) && known(2) == holes);
            let (now, written) = ask();
            assert!(written.contains(&(p / PAGE + 1, now)));
            assert!(written.iter().all(|w| w.0 == p / PAGE + 1 || w.1 < now));
        }
        assert!(!guards_at(p + BLOCK).held.contains(p / BLOCK + 1));
        drop(writing);
        ask();
        assert!((0..3).all(known) == holes);
        {
            let _changing = title_memory_remapping();
            title_memory_unmapping(p, BLOCK);
            ask();
            assert!(!known(0) && !guards_at(p).held.contains(p / BLOCK));
        }
        ask();
        assert!((0..3).all(known) == holes);
        title_memory_freed(p, BLOCK);
        assert!(!known(0) && !guards_at(p).held.contains(p / BLOCK));
        title_memory_unmapping(p, 3 * BLOCK);
        title_memory_freed(p, 3 * BLOCK);
        // SAFETY: our placeholders.
        unsafe {
            for block in 0..3 {
                VirtualFree((p + block * BLOCK) as *mut _, 0, MEM_RELEASE);
            }
        }
    }

    /// A refresh during a change of mapping guards nothing the runtime has
    /// begun to unmap: no note of it stays behind.
    #[test]
    fn nothing_is_guarded_between_our_forgetting_it_and_its_unmapping() {
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, UnmapViewOfFile};
        // SAFETY: a pagefile section of a block, mapped read-write.
        let view = unsafe {
            let section =
                CreateFileMappingW(-1isize as _, std::ptr::null(), PAGE_READWRITE, 0, BLOCK as u32, std::ptr::null());
            assert!(!section.is_null());
            MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, BLOCK)
        };
        let at = view.Value as usize;
        assert_ne!(at, 0);
        assert!(writes(at, at + BLOCK, true).is_some());
        let changing = title_memory_remapping();
        title_memory_unmapping(at, BLOCK);
        assert!(writes(at, at + BLOCK, true).is_some());
        {
            let g = guards_at(at);
            assert!(!g.protected.contains(at / BLOCK) && !g.clean.contains(at / BLOCK));
        }
        assert!(!published(at, at + BLOCK));
        // SAFETY: our view.
        unsafe { UnmapViewOfFile(view) };
        drop(changing);
        assert!(!guards_at(at).left_alone(at / BLOCK));
    }

    /// What a change of mapping began to unmap is left alone until the
    /// change is done and no longer, whether its end empties the list or
    /// the count of changes says so (`remap_lean`); the next change's
    /// blocks do not bring an earlier one's back.
    #[test]
    fn blocks_of_a_change_are_left_alone_until_it_is_done() {
        let p = placeholder(2);
        for lean in [false, true] {
            LEAN_IN_TEST.set(Some(lean));
            {
                let _changing = title_memory_remapping();
                title_memory_unmapping(p, BLOCK);
                assert!(guards_at(p).left_alone(p / BLOCK));
                assert!(!guards_at(p + BLOCK).left_alone(p / BLOCK + 1));
            }
            assert!(!guards_at(p).left_alone(p / BLOCK));
            {
                let _changing = title_memory_remapping();
                assert!(!guards_at(p).left_alone(p / BLOCK));
                assert!(title_memory_regrouping(p + BLOCK, BLOCK));
                let g = guards_at(p + BLOCK);
                assert!(g.left_alone(p / BLOCK + 1) && !g.left_alone(p / BLOCK));
            }
            assert!(!guards_at(p + BLOCK).left_alone(p / BLOCK + 1));
        }
        LEAN_IN_TEST.set(None);
        // SAFETY: our placeholders.
        unsafe {
            for block in 0..2 {
                VirtualFree((p + block * BLOCK) as *mut _, 0, MEM_RELEASE);
            }
        }
    }

    /// Memory at an address where blocks were guarded or absent is not
    /// taken for them: code stays code, private memory is not guarded.
    #[test]
    fn other_memory_at_a_guarded_address_keeps_its_protection() {
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_REPLACE_PLACEHOLDER, MapViewOfFile3, PAGE_EXECUTE_READ,
            PAGE_EXECUTE_READWRITE, UnmapViewOfFile2,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let p = placeholder(3);
        // SAFETY: a section's block in place of the first placeholder.
        let view = unsafe {
            let section =
                CreateFileMappingW(-1isize as _, std::ptr::null(), PAGE_READWRITE, 0, BLOCK as u32, std::ptr::null());
            assert!(!section.is_null());
            MapViewOfFile3(
                section,
                GetCurrentProcess(),
                p as *const _,
                0,
                BLOCK,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(view.Value as usize, p);
        // One block guarded, two absent.
        assert_eq!(guard(p, p + 3 * BLOCK).map(|w| w.len()), Some(3));
        // Not told of what comes: the view goes, code is there; and private
        // memory in the holes.
        // SAFETY: our view.
        assert_ne!(unsafe { UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER) }, 0);
        private_at(p, PAGE_EXECUTE_READ);
        private_at(p + BLOCK, PAGE_READWRITE);
        private_at(p + 2 * BLOCK, PAGE_EXECUTE_READWRITE);
        // (The runtime's allocations it tells of, or the holes stay known.)
        title_memory_allocated(p + BLOCK, 2 * BLOCK);
        let as_made = || {
            assert_eq!(protection(p), PAGE_EXECUTE_READ);
            assert_eq!(protection(p + BLOCK), PAGE_READWRITE);
            assert_eq!(protection(p + 2 * BLOCK), PAGE_EXECUTE_READWRITE);
        };
        let holes = [p / PAGE + 1, p / PAGE + 2];
        for _ in 0..2 {
            let written = guard(p, p + 3 * BLOCK).expect("as a view");
            assert!(holes.iter().all(|page| written.contains(page)), "copied every time");
            as_made();
            assert!(holes.iter().all(|&block| {
                let g = guards_at(block * BLOCK);
                !g.held.contains(block) && !g.absent.contains(block)
            }));
        }
        writing(p, BLOCK);
        as_made();
        title_memory_unmapping(p, 3 * BLOCK);
        // SAFETY: our allocations.
        unsafe {
            for block in 0..3 {
                VirtualFree((p + block * BLOCK) as *mut _, 0, MEM_RELEASE);
            }
        }
    }

    /// Memory the title frees leaves no note of its blocks, whether it names
    /// its length or the allocation.
    #[test]
    fn freed_memory_leaves_no_notes() {
        let p = placeholder(3);
        let noted = |at: usize| {
            let block = p / BLOCK + at;
            let g = guards_at(block * BLOCK);
            g.protected.contains(block) || g.clean.contains(block) || g.absent.contains(block)
        };
        assert!(guard(p, p + 3 * BLOCK).is_some());
        assert!(noted(0) && noted(1) && noted(2));
        // The middle allocation.
        title_memory_freed(p + BLOCK, 0);
        assert!(noted(0) && !noted(1) && noted(2));
        title_memory_freed(p, BLOCK);
        assert!(!noted(0) && noted(2));
        // Nothing noted there: nothing to do, and nothing beside it.
        title_memory_freed(p + BLOCK, 0);
        assert!(noted(2));
        title_memory_freed(p + 2 * BLOCK, 0);
        assert!(!noted(2));
        // SAFETY: our placeholders.
        unsafe {
            for block in 0..3 {
                VirtualFree((p + block * BLOCK) as *mut _, 0, MEM_RELEASE);
            }
        }
    }

    /// A write between another thread's asking about a range and the second
    /// part of a submission's one asking is later than what that thread
    /// copied.
    #[test]
    fn the_rest_of_the_one_asking_has_a_number_of_its_own() {
        // SAFETY: a fresh write-watched allocation, freed at the end.
        let p = unsafe {
            VirtualAlloc(std::ptr::null(), 4 * PAGE, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE)
        } as usize;
        assert_ne!(p, 0);
        let _standing = lock_standing_asking();
        // One range: `ask_ahead` leaves it.
        let ranges = [(p, p + 4 * PAGE)];
        ask_ahead(&ranges);
        let (copied, _) = writes(p, p + 4 * PAGE, false).expect("watched");
        // SAFETY: committed pages of ours.
        unsafe { ((p + PAGE) as *mut u8).write_volatile(1) };
        ask_rest(&ranges);
        let last = journal().written.get(&(p / PAGE + 1)).copied();
        ask_once_end();
        assert!(last.is_some_and(|last| last > copied), "{last:?} is not after {copied}");
        // SAFETY: our allocation.
        unsafe { VirtualFree(p as *mut _, 0, MEM_RELEASE) };
    }

    /// The runtime maps a view and then tells us; a copy's refresh on another
    /// thread can guard it in between. Told, it is the title's to write: a
    /// block left read-only and forgotten would be an access violation in
    /// title code.
    #[test]
    fn a_block_guarded_before_we_were_told_of_its_view_can_be_written() {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, UnmapViewOfFile,
        };
        // SAFETY: a pagefile section of two blocks, mapped read-write; the
        // view holds it.
        let view = unsafe {
            let section = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                (2 * BLOCK) as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let view = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, 2 * BLOCK);
            CloseHandle(section);
            view
        };
        let at = view.Value as usize;
        assert_ne!(at, 0);
        // The refresh, then the runtime's word.
        assert!(guard(at, at + 2 * BLOCK).is_some());
        assert!(!writable(at) && !writable(at + BLOCK));
        title_memory_remapped(at, 2 * BLOCK);
        assert!(writable(at) && writable(at + BLOCK));
        // SAFETY: inside the view; a fault would end the process.
        unsafe { ((at + 8) as *mut u8).write_volatile(1) };
        // Looked at again as new, and guarded again.
        assert_eq!(
            guard(at, at + 2 * BLOCK),
            Some((at / PAGE..at / PAGE + 2).collect())
        );
        assert!(!writable(at));
        title_memory_unmapping(at, 2 * BLOCK);
        // SAFETY: our view.
        unsafe { UnmapViewOfFile(view) };
    }

    /// A refused regroup removes the shard entry before unguard_blocks gives
    /// the block back. If a remap notification lands in that interval, the bit
    /// is the only remaining proof of ownership; the remap must still recover
    /// the page rather than forget a read-only block.
    #[test]
    fn a_remap_recovers_a_bit_left_by_a_refused_regroup() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        assert!(guard(view, view + BLOCK).is_some());
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()));
        let block = view / BLOCK;
        assert!(PROTECTED.all(block, block + 1));
        // The regrouped-refusal window: the entry is gone under the shard
        // lock, while the bit remains until unguard_blocks runs outside it.
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
            g.clean.remove(block);
        }
        assert!(PROTECTED.all(block, block + 1));
        assert!(!writable(view));
        title_memory_remapped(view, BLOCK);
        assert!(!PROTECTED.any(block, block + 1), "the old protection bit is forgotten");
        assert!(writable(view), "the remap recovered the bit-only block");
    }

    /// If the bit-only recovery is refused, census cleanup must not erase the
    /// record that lets the handler take the title's next write.
    #[test]
    fn a_remap_keeps_a_refused_bit_only_recovery_takeable() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        assert!(guard(view, view + BLOCK).is_some());
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()));
        let block = view / BLOCK;
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
            g.clean.remove(block);
        }
        assert!(PROTECTED.all(block, block + 1));
        seams::arm_failed_give_back(block);
        title_memory_remapped(view, BLOCK);
        assert!(!PROTECTED.any(block, block + 1));
        assert!(!writable(view));
        assert!(
            guarded(block, |g| g.desynced.contains(&block)),
            "census cleanup erased the refused recovery's record"
        );
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the handler must open the recorded block or the probe
        // declines; the probe itself opens nothing on success.
        unsafe { ((view + 16) as *mut u32).write(0x5251_8181) };
        assert_eq!(probe.declined(), 0, "the write after the refused remap recovery was declined");
        assert!(writable(view));
        drop(probe);
    }

    #[test]
    fn writes_in_partly_committed_view_blocks_are_reported() {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            SEC_RESERVE, UnmapViewOfFile,
        };

        const SIZE: usize = 3 * BLOCK;
        struct View(MEMORY_MAPPED_VIEW_ADDRESS);
        impl Drop for View {
            fn drop(&mut self) {
                title_memory_unmapping(self.0.Value as usize, SIZE);
                // SAFETY: our view is still mapped.
                unsafe { UnmapViewOfFile(self.0) };
            }
        }
        // SAFETY: a new reserved pagefile section. The view holds its own
        // reference after we close the handle, including on assertion failure.
        let view = unsafe {
            let section = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE | SEC_RESERVE,
                0,
                SIZE as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let view = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, SIZE);
            CloseHandle(section);
            assert!(!view.Value.is_null());
            forget_test_range(view.Value as usize, SIZE);
            View(view)
        };
        let start = view.0.Value as usize;
        let commit = |at: usize, len| {
            // SAFETY: these pages belong to our reserved view.
            let committed = unsafe { VirtualAlloc(at as _, len, MEM_COMMIT, PAGE_READWRITE) };
            assert_eq!(committed as usize, at);
        };
        let early = start + BLOCK + 3 * KERNEL_PAGE;
        let late = start + 2 * BLOCK + 3 * KERNEL_PAGE;
        commit(start, BLOCK);
        commit(early, KERNEL_PAGE);
        let refresh = || guard(start, start + SIZE).unwrap();
        assert_eq!(refresh(), [start / PAGE, early / PAGE, late / PAGE]);
        // The last block is still entirely reserved.
        assert!(!refresh().contains(&(late / PAGE)));

        commit(late, KERNEL_PAGE); // Ordinary commit, without a runtime mapping notification.
        for at in [early, late] {
            assert!(writable(at));
            // SAFETY: each address is inside its committed read-write page.
            unsafe { (at as *mut u8).write_volatile(1) };
        }
        assert_eq!(refresh(), [early / PAGE, late / PAGE]);
    }

    /// Pages at home (under Wine the host may have a heap open on them) stay
    /// writable when a range that begins in a hole the guards know reaches
    /// into them, and are told as written at every asking.
    #[test]
    fn pages_at_home_are_never_made_read_only() {
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, PAGE_NOACCESS, VirtualQuery};
        // SAFETY: a fresh reservation of three blocks; the last two are
        // committed, the first stays a hole.
        let p = unsafe {
            let p = VirtualAlloc(std::ptr::null(), 3 * BLOCK, MEM_RESERVE, PAGE_NOACCESS) as usize;
            assert_ne!(p, 0);
            assert!(!VirtualAlloc((p + BLOCK) as *const _, 2 * BLOCK, MEM_COMMIT, PAGE_READWRITE).is_null());
            p
        };
        forget_test_range(p, 3 * BLOCK);
        let protection = |block: usize| {
            // SAFETY: plain data filled in by the query.
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a valid out pointer of the right size.
            assert_ne!(unsafe { VirtualQuery((p + block * BLOCK) as *const _, &mut info, size_of_val(&info)) }, 0);
            info.Protect
        };
        // The hole alone: a view with its block absent, known from here on.
        assert!(guard(p, p + BLOCK).is_some());
        crate::inplace::title_memory_home(p + BLOCK, 2 * BLOCK, true);
        let home = [p / BLOCK + 1, p / BLOCK + 2];
        for _ in 0..2 {
            let written = guard(p, p + 3 * BLOCK).expect("known for a view by its first block");
            assert!(home.iter().all(|block| written.contains(block)), "{written:?}");
            assert_eq!([protection(1), protection(2)], [PAGE_READWRITE; 2]);
        }
        assert!(!crate::inplace::home_stays_writable(p, BLOCK));
        assert!(crate::inplace::home_stays_writable(p, BLOCK + 1));
        crate::inplace::title_memory_home(p + BLOCK, 2 * BLOCK, false);
        assert!(!crate::inplace::home_stays_writable(p, 3 * BLOCK));
        forget_test_range(p, 3 * BLOCK);
        // SAFETY: our reservation.
        unsafe { VirtualFree(p as *mut _, 0, MEM_RELEASE) };
    }

    /// A range of view memory whose first block is not mapped is a view
    /// all the same: its blocks are reported once, then the ones written
    /// or mapped since.
    #[test]
    fn a_range_that_begins_in_an_unmapped_block_is_guarded() {
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_REPLACE_PLACEHOLDER,
            MEM_RESERVE_PLACEHOLDER, MapViewOfFile3, PAGE_NOACCESS, UnmapViewOfFile2,
            VirtualAlloc2,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: a fresh placeholder of three blocks and a pagefile
        // section of three; the middle block is mapped first.
        let (p, section) = unsafe {
            let p = VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                3 * BLOCK,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            ) as usize;
            assert_ne!(p, 0);
            let section = CreateFileMappingW(
                -1isize as _,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                (3 * BLOCK) as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            forget_test_range(p, 3 * BLOCK);
            (p, section)
        };
        let map = |block: usize| {
            // SAFETY: splits the placeholder at the block and maps the
            // section's block there.
            let view = unsafe {
                VirtualFree(
                    (p + block * BLOCK) as *mut _,
                    BLOCK,
                    MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER,
                );
                MapViewOfFile3(
                    section,
                    GetCurrentProcess(),
                    (p + block * BLOCK) as *const _,
                    (block * BLOCK) as u64,
                    BLOCK,
                    MEM_REPLACE_PLACEHOLDER,
                    PAGE_READWRITE,
                    std::ptr::null_mut(),
                    0,
                )
            };
            assert_eq!(view.Value as usize, p + block * BLOCK);
            view
        };
        let pages = |block: usize| (p + block * BLOCK) / PAGE..(p + (block + 1) * BLOCK) / PAGE;
        let all: Vec<usize> = (0..3).flat_map(pages).collect();
        // Nothing mapped at all: a view with every block absent.
        assert!(is_view(p, p + 3 * BLOCK));
        let middle = map(1);
        title_memory_remapped(p + BLOCK, BLOCK);
        // The range begins in the placeholder, its middle block is a view.
        assert!(is_view(p, p + 3 * BLOCK));
        assert_eq!(guard(p, p + 3 * BLOCK), Some(all));
        assert_eq!(guard(p, p + 3 * BLOCK), Some(Vec::new()), "nothing written since");
        // SAFETY: inside the mapped middle block.
        unsafe { ((p + BLOCK + 8) as *mut u8).write_volatile(1) };
        assert_eq!(guard(p, p + 3 * BLOCK), Some(pages(1).collect()));
        let first = map(0);
        title_memory_remapped(p, BLOCK);
        assert_eq!(guard(p, p + 3 * BLOCK), Some(pages(0).collect()));
        assert_eq!(guard(p, p + 3 * BLOCK), Some(Vec::new()));
        // Memory of ours that is no view stays none.
        let mut local = [0u8; 16];
        let at = local.as_mut_ptr() as usize;
        assert!(!is_view(at, at + local.len()));
        title_memory_unmapping(p, 3 * BLOCK);
        // SAFETY: our views and placeholder.
        unsafe {
            UnmapViewOfFile2(GetCurrentProcess(), first, MEM_PRESERVE_PLACEHOLDER);
            UnmapViewOfFile2(GetCurrentProcess(), middle, MEM_PRESERVE_PLACEHOLDER);
            for block in 0..3 {
                VirtualFree((p + block * BLOCK) as *mut _, 0, MEM_RELEASE);
            }
            windows_sys::Win32::Foundation::CloseHandle(section);
        }
    }

    /// Blocks of a placeholder between views are reported once, then not
    /// again (they cannot be guarded) until the runtime maps them.
    #[test]
    fn unmapped_blocks_are_reported_once_until_mapped() {
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_REPLACE_PLACEHOLDER,
            MEM_RESERVE_PLACEHOLDER, MapViewOfFile3, PAGE_NOACCESS, UnmapViewOfFile2,
            VirtualAlloc2,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: a fresh placeholder of three blocks and a pagefile
        // section of two; block 0 shows the section's first block, as the
        // runtime maps physical pages.
        let (p, section) = unsafe {
            let p = VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                3 * BLOCK,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            ) as usize;
            assert_ne!(p, 0);
            let section = CreateFileMappingW(
                -1isize as _,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                (2 * BLOCK) as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            forget_test_range(p, 3 * BLOCK);
            (p, section)
        };
        let map = |block: usize| {
            // SAFETY: splits the placeholder at the block and maps the
            // section's block there.
            let view = unsafe {
                VirtualFree(
                    (p + block * BLOCK) as *mut _,
                    BLOCK,
                    MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER,
                );
                MapViewOfFile3(
                    section,
                    GetCurrentProcess(),
                    (p + block * BLOCK) as *const _,
                    (block * BLOCK) as u64,
                    BLOCK,
                    MEM_REPLACE_PLACEHOLDER,
                    PAGE_READWRITE,
                    std::ptr::null_mut(),
                    0,
                )
            };
            assert_eq!(view.Value as usize, p + block * BLOCK);
            view
        };
        let first = map(0);
        let pages = |block: usize| (p + block * BLOCK) / PAGE..(p + (block + 1) * BLOCK) / PAGE;
        let all: Vec<usize> = (0..3).flat_map(pages).collect();
        assert_eq!(guard(p, p + 3 * BLOCK), Some(all));
        assert_eq!(
            guard(p, p + 3 * BLOCK),
            Some(Vec::new()),
            "nothing written since"
        );
        let second = map(1);
        title_memory_remapped(p + BLOCK, BLOCK);
        assert_eq!(guard(p, p + 3 * BLOCK), Some(pages(1).collect()));
        assert_eq!(guard(p, p + 3 * BLOCK), Some(Vec::new()));
        title_memory_unmapping(p, 3 * BLOCK);
        // SAFETY: our views and placeholder.
        unsafe {
            UnmapViewOfFile2(GetCurrentProcess(), first, MEM_PRESERVE_PLACEHOLDER);
            UnmapViewOfFile2(GetCurrentProcess(), second, MEM_PRESERVE_PLACEHOLDER);
            for block in 0..3 {
                VirtualFree((p + block * BLOCK) as *mut _, 0, MEM_RELEASE);
            }
            windows_sys::Win32::Foundation::CloseHandle(section);
        }
    }

    /// A pagefile section mapped twice: two views of the same physical
    /// pages, the second left for the test; the section handle, the two
    /// addresses.
    fn two_views(bytes: usize) -> (usize, usize, usize) {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile,
        };
        seams::disarm();
        // SAFETY: a fresh pagefile section, mapped twice; the views keep
        // the section alive and the handle is closed by the caller.
        unsafe {
            let section = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                bytes as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let one = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, bytes).Value as usize;
            let two = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, bytes).Value as usize;
            assert_ne!(one, 0);
            assert_ne!(two, 0);
            forget_test_range(one, bytes);
            forget_test_range(two, bytes);
            crate::inplace::title_memory_view(one, bytes, section as usize, 0);
            crate::inplace::title_memory_view(two, bytes, section as usize, 0);
            (section as usize, one, two)
        }
    }

    /// The section of [`two_views`] is closed and its views unmapped; the
    /// guard is told they are gone first.
    fn drop_views(section: usize, views: &[usize], bytes: usize) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        {
            let _changing = title_memory_remapping();
            for &view in views {
                title_memory_remapped(view, bytes);
                // SAFETY: a view of the section mapped by `two_views`.
                unsafe {
                    UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                        Value: view as *mut _,
                    })
                };
            }
            // Unregister before CloseHandle so a recycled handle in another test cannot be unmapped here.
            crate::title_memory_section_gone(section);
        }
        // SAFETY: the section's last reference.
        unsafe { CloseHandle(section as *mut std::ffi::c_void) };
    }

    /// The title wrote the pages of a guarded texture through another view
    /// of them: the fault at that view is the guard's to see, and the
    /// guarded view's next check reports the pages written.
    #[test]
    fn a_write_through_another_view_is_reported_at_the_guarded_one() {
        const SIZE: usize = 2 * BLOCK;
        let (section, guarded, other) = two_views(SIZE);
        let pages = |block: usize| (guarded + block * BLOCK) / PAGE;
        // The first check takes it in (and every view of its pages).
        assert_eq!(guard(guarded, guarded + SIZE), Some(vec![pages(0), pages(1)]));
        assert_eq!(guard(guarded, guarded + SIZE), Some(Vec::new()), "nothing written yet");
        // Writing through the other view faults into the handler, which
        // opens that view and the guarded one: the next check sees it.
        // SAFETY: the second view, read-write once the handler has opened it.
        unsafe { ((other + BLOCK + 8) as *mut u8).write(1) };
        assert_eq!(guard(guarded, guarded + SIZE), Some(vec![pages(1)]));
        assert_eq!(guard(guarded, guarded + SIZE), Some(Vec::new()));
        drop_views(section, &[guarded, other], SIZE);
    }

    /// A view of guarded pages is mapped anew: it is writable, so the
    /// guarded view checks its pages again (and guards the new view).
    #[test]
    fn a_view_mapped_beside_a_guarded_one_makes_it_check_again() {
        const SIZE: usize = 2 * BLOCK;
        let (section, guarded, other) = two_views(SIZE);
        let pages = |block: usize| (guarded + block * BLOCK) / PAGE;
        assert_eq!(guard(guarded, guarded + SIZE), Some(vec![pages(0), pages(1)]));
        assert_eq!(guard(guarded, guarded + SIZE), Some(Vec::new()), "nothing written yet");
        title_memory_remapped(other, SIZE);
        crate::inplace::title_memory_view(other, SIZE, section, 0);
        assert_eq!(guard(guarded, guarded + SIZE), Some(vec![pages(0), pages(1)]));
        assert_eq!(guard(guarded, guarded + SIZE), Some(Vec::new()));
        drop_views(section, &[guarded, other], SIZE);
    }

    /// A write of the runtime's own, told at one view of the pages
    /// (`writing`): the other views' next checks report the pages written.
    #[test]
    fn a_write_told_at_one_view_is_reported_at_the_others() {
        const SIZE: usize = 2 * BLOCK;
        let (section, guarded, other) = two_views(SIZE);
        let pages = |block: usize| (guarded + block * BLOCK) / PAGE;
        assert_eq!(guard(guarded, guarded + SIZE), Some(vec![pages(0), pages(1)]));
        assert_eq!(guard(guarded, guarded + SIZE), Some(Vec::new()), "nothing written yet");
        writing(other + BLOCK, BLOCK);
        assert_eq!(guard(guarded, guarded + SIZE), Some(vec![pages(1)]));
        assert_eq!(guard(guarded, guarded + SIZE), Some(Vec::new()));
        // Half a page and the next: both blocks, not just the first's.
        writing(other + BLOCK / 2, BLOCK);
        assert_eq!(guard(guarded, guarded + SIZE), Some(vec![pages(0), pages(1)]));
        drop_views(section, &[guarded, other], SIZE);
    }

    /// Both views of the pages are checked, each for a copy of its own
    /// (the title shows one physical page at several addresses, and each
    /// address has its host copy): a write through either is reported at
    /// both, whichever is checked first. Guarding the pages for the first
    /// view's check must not note the second view clean, or its copy would
    /// keep the bytes from before the write.
    #[test]
    fn a_write_is_reported_at_every_checked_view() {
        const SIZE: usize = 2 * BLOCK;
        let (section, one, two) = two_views(SIZE);
        let pages = |view: usize, block: usize| (view + block * BLOCK) / PAGE;
        assert_eq!(guard(one, one + SIZE), Some(vec![pages(one, 0), pages(one, 1)]));
        assert_eq!(guard(two, two + SIZE), Some(vec![pages(two, 0), pages(two, 1)]), "the second view's first check");
        assert_eq!(guard(one, one + SIZE), Some(Vec::new()), "nothing written yet");
        assert_eq!(guard(two, two + SIZE), Some(Vec::new()), "nothing written yet");
        // SAFETY: the second view, read-write once the handler has opened it.
        unsafe { ((two + BLOCK + 8) as *mut u8).write(1) };
        assert_eq!(guard(one, one + SIZE), Some(vec![pages(one, 1)]));
        assert_eq!(guard(two, two + SIZE), Some(vec![pages(two, 1)]), "written through this view, checked second");
        // SAFETY: the first view, as above.
        unsafe { ((one + 8) as *mut u8).write(1) };
        assert_eq!(guard(two, two + SIZE), Some(vec![pages(two, 0)]));
        assert_eq!(guard(one, one + SIZE), Some(vec![pages(one, 0)]), "written through this view, checked second");
        assert_eq!(guard(one, one + SIZE), Some(Vec::new()));
        assert_eq!(guard(two, two + SIZE), Some(Vec::new()));
        drop_views(section, &[one, two], SIZE);
    }

    /// A write opens the view it goes through and no other: the others stay
    /// read-only, are told as written, and take writes of their own.
    #[test]
    fn a_write_opens_the_view_it_goes_through() {
        let (section, one, two) = two_views(BLOCK);
        let page = |view: usize| view / PAGE;
        for view in [one, two] {
            assert_eq!(guard(view, view + BLOCK), Some(vec![page(view)]));
        }
        // SAFETY (all): a view, opened by the handler.
        unsafe { ((two + 8) as *mut u8).write(1) };
        assert!(writable(two) && !writable(one));
        unsafe { ((one + 8) as *mut u8).write(1) };
        assert!(writable(two) && writable(one));
        assert_eq!(guard(one, one + BLOCK), Some(vec![page(one)]));
        assert_eq!(guard(two, two + BLOCK), Some(vec![page(two)]));
        // Written at the view that was left as it was, after the other.
        unsafe { ((two + 8) as *mut u8).write(1) };
        assert_eq!(guard(one, one + BLOCK), Some(vec![page(one)]), "not clean, though never opened");
        assert!(!writable(two) && !writable(one));
        assert_eq!(guard(two, two + BLOCK), Some(vec![page(two)]));
        assert_eq!(guard(one, one + BLOCK), Some(Vec::new()));
        // Of a page that was told at one view, a kernel write to the other
        // finds it open.
        unsafe { ((two + 8) as *mut u8).write(1) };
        assert!(!writable(one));
        writing(one, 8);
        assert!(writable(one));
        drop_views(section, &[one, two], BLOCK);
    }

    /// A block the title has just written is not made read-only, and is told
    /// as written at each asking, at every view of it, until it has rested.
    #[test]
    fn a_block_just_written_rests() {
        struct ResetRest;
        impl Drop for ResetRest {
            fn drop(&mut self) {
                REST_IN_TEST.set(std::time::Duration::ZERO);
            }
        }
        let _reset = ResetRest;
        let (section, one, two) = two_views(BLOCK);
        let page = one / PAGE;
        let rests = |rests: bool| REST_IN_TEST.set(std::time::Duration::from_secs(if rests { 3600 } else { 0 }));
        assert_eq!(guard(one, one + BLOCK), Some(vec![page]));
        assert_eq!(guard(one, one + BLOCK), Some(Vec::new()));
        rests(true);
        assert_eq!(guard(one, one + BLOCK), Some(Vec::new()), "nothing written: as it was");
        // SAFETY (all): a view, opened by the handler.
        unsafe { ((two + 8) as *mut u8).write(1) };
        for _ in 0..3 {
            assert_eq!(guard(one, one + BLOCK), Some(vec![page]));
            assert!(writable(two), "no fault for the next write");
            assert!(writes(two, two + BLOCK, true).is_some() && !published(two, two + BLOCK) && !published(one, one + BLOCK));
            unsafe { ((two + 8) as *mut u8).write(1) };
        }
        rests(false);
        assert_eq!(guard(one, one + BLOCK), Some(vec![page]));
        assert!(!writable(two) && !writable(one));
        assert_eq!(guard(one, one + BLOCK), Some(Vec::new()));
        drop_views(section, &[one, two], BLOCK);
    }

    /// What is put in beside a guard is told at every view, once, and the
    /// block stays read-only; until it has had its share.
    #[test]
    fn what_the_title_puts_in_beside_a_guard_is_told() {
        let (section, one, two) = two_views(BLOCK);
        crate::title_memory_section(section, BLOCK as u64, true);
        let page = |view: usize| view / PAGE;
        for view in [one, two] {
            assert_eq!(guard(view, view + BLOCK), Some(vec![page(view)]));
        }
        assert!(writes(one, one + BLOCK, true).is_some() && writes(two, two + BLOCK, true).is_some());
        put_count(one / BLOCK).store(0, std::sync::atomic::Ordering::Relaxed);
        let put = |byte: u8| loop {
            // SAFETY: a byte of the section's only page.
            let done = put_beside(one / BLOCK, 1, |delta| unsafe { ((one + 100).wrapping_add(delta) as *mut u8).write(byte) });
            // (Other tests hold changes of mapping.)
            if done != Beside::Cannot {
                return done;
            }
        };
        for round in 1..4 {
            assert_eq!(put(round), Beside::Done);
            // SAFETY: the view the title reads it by.
            assert_eq!(unsafe { ((two + 100) as *const u8).read_volatile() }, round);
            assert!(!writable(one) && !writable(two) && !published(one, one + BLOCK) && !published(two, two + BLOCK));
            for view in [two, one] {
                assert_eq!(guard(view, view + BLOCK), Some(vec![page(view)]));
                assert_eq!(guard(view, view + BLOCK), Some(Vec::new()));
            }
        }
        for _ in 0..crate::titlewrite::MOST {
            assert_eq!(put(9), Beside::Done);
        }
        assert_eq!(put(9), Beside::Full);
        // A refresh between gives it its share again.
        assert_eq!(guard(one, one + BLOCK), Some(vec![page(one)]));
        assert_eq!(put(9), Beside::Done);
        // Opened by a fault, it is told by that.
        assert_eq!(guard(one, one + BLOCK), Some(vec![page(one)]));
        // SAFETY: a view, opened by the handler.
        unsafe { ((one + 8) as *mut u8).write(1) };
        assert_eq!(put_beside(one / BLOCK, 1, |_| panic!("it is not guarded")), Beside::Cannot);
        assert_eq!(guard(one, one + BLOCK), Some(vec![page(one)]));
        assert_eq!(guard(one, one + BLOCK), Some(Vec::new()));
        drop_views(section, &[one, two], BLOCK);
    }

    /// Stores that fault, and copies, as the title makes them: what is there
    /// after, the block's guard and what the next asking says.
    #[test]
    fn stores_and_copies_of_the_title_leave_the_guard() {
        use std::sync::atomic::{AtomicU32, Ordering};
        unsafe extern "system-unwind" fn real(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
            // SAFETY: by the caller.
            unsafe { std::ptr::copy(from, to, n) };
            to
        }
        const SIZE: usize = 2 * BLOCK;
        let (section, one, two) = two_views(SIZE);
        crate::title_memory_section(section, SIZE as u64, true);
        let pages = |view: usize| vec![view / PAGE, view / PAGE + 1];
        assert_eq!(guard(one, one + SIZE), Some(pages(one)));
        assert_eq!(guard(two, two + SIZE), Some(pages(two)));
        let copy = crate::titlewrite::import("memcpy", real as *const () as usize);
        crate::titlewrite::ON_IN_TEST.set(true);
        let copy = if copy == real as *const () as usize {
            crate::titlewrite::copy_for_test(real as *const () as usize)
        } else {
            copy
        };
        // SAFETY: of that signature.
        let copy: unsafe extern "system-unwind" fn(*mut u8, *const u8, usize) -> *mut u8 = unsafe { std::mem::transmute(copy) };
        // No change of mapping meanwhile but the other tests' moments of it:
        // a store that meets one opens the block, as before.
        let mut kept = 0;
        let quiet = || {
            while title_memory_reading_now().is_none() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        for round in 1..200u32 {
            quiet();
            // SAFETY (all): words of the view.
            unsafe { ((one + 64) as *mut u32).write_volatile(round) };
            let was = unsafe { AtomicU32::from_ptr((two + 64) as *mut u32) }.fetch_sub(1, Ordering::SeqCst);
            assert_eq!((was, unsafe { ((one + 64) as *const u32).read_volatile() }), (round, round - 1));
            let bytes = vec![round as u8; 3000 + round as usize];
            // Over the end of the first block.
            assert_eq!(unsafe { copy((one + BLOCK - 1000) as *mut u8, bytes.as_ptr(), bytes.len()) } as usize, one + BLOCK - 1000);
            let there = unsafe { std::slice::from_raw_parts((two + BLOCK - 1000) as *const u8, bytes.len()) };
            assert!(there == bytes && unsafe { ((two + BLOCK + 2000 + round as usize) as *const u8).read_volatile() } != round as u8);
            kept += usize::from(!writable(one) && !writable(two));
            for view in [one, two] {
                assert_eq!(guard(view, view + SIZE), Some(pages(view)), "round {round}");
                assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "round {round}");
            }
        }
        assert!(kept > 10, "the guard stayed {kept} times: {:?}", crate::titlewrite::DONE);
        // What is there already is not written: nothing to tell.
        for k in 0..10 {
            // SAFETY (all): as above.
            unsafe { ((one + 64) as *mut u32).write_volatile(198) };
            let same = unsafe { std::slice::from_raw_parts((one + BLOCK - 900) as *const u8, 1500) }.to_vec();
            unsafe { copy((one + BLOCK - 900) as *mut u8, same.as_ptr(), same.len()) };
            assert!(!writable(one) && !writable(two), "{k}");
        }
        assert_eq!(guard(one, one + SIZE), Some(Vec::new()));
        // Many stores to a block: it is opened.
        quiet();
        for k in 0..20 {
            unsafe { ((one + 128 + k * 4) as *mut u32).write_volatile(7) };
        }
        assert!(writable(one));
        crate::titlewrite::ON_IN_TEST.set(false);
        drop_views(section, &[one, two], SIZE);
    }

    /// Of a page taken before, what is taken again is the kernel's pages
    /// written since; where they are not known, all of it.
    #[test]
    fn what_is_taken_again_is_what_was_written() {
        // SAFETY: a fresh write-watched allocation, freed at the end.
        let p = unsafe {
            VirtualAlloc(std::ptr::null(), 4 * PAGE, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE)
        } as usize;
        assert_ne!(p, 0);
        let write = |at: usize| {
            // SAFETY: committed pages of ours.
            unsafe { ((p + at) as *mut u8).write_volatile(1) }
        };
        let tracked = track(p, 4 * PAGE, false).expect("watched");
        // (Other tests' memory was here.)
        (0..4).for_each(|page| write(page * PAGE + 5));
        assert_eq!(tracked.take(p, p + 4 * PAGE), [(p, p + 4 * PAGE)], "never taken");
        assert!(tracked.take(p, p + 4 * PAGE).is_empty());
        write(PAGE + 5000);
        write(PAGE + 8192);
        write(PAGE + 65535);
        write(2 * PAGE);
        assert_eq!(
            tracked.take(p, p + 4 * PAGE),
            [(p + PAGE + 4096, p + PAGE + 3 * 4096), (p + 2 * PAGE - 4096, p + 2 * PAGE + 4096)]
        );
        write(2 * PAGE + 70);
        // Two askings' writes are in what is taken after both.
        assert!(writes(p, p + 4 * PAGE, false).is_some());
        write(2 * PAGE + 9000);
        assert_eq!(tracked.take(p, p + 4 * PAGE), [(p + 2 * PAGE, p + 2 * PAGE + 4096), (p + 2 * PAGE + 8192, p + 2 * PAGE + 12288)]);
        // SAFETY: our allocation.
        unsafe { VirtualFree(p as *mut _, 0, MEM_RELEASE) };
    }

    /// The frames pages were last landed in.
    #[test]
    fn landed_pages_are_known_by_their_frame() {
        static LANDED: Landed = Landed([const { std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()) }; Landed::PIECES]);
        let landed = &LANDED;
        for page in [0, 5, Landed::PAGES - 1, Landed::PAGES, 7 * Landed::PAGES + 3] {
            assert!(!landed.since(page, 0, 100));
            landed.note(page, 100);
            assert!(landed.since(page, 100, 100) && landed.since(page, 0, 100) && landed.since(page, 90, 110));
            assert!(!landed.since(page, 101, 110));
            landed.note(page, 0x1_0000_0005);
            assert!(landed.since(page, 0x1_0000_0000, 0x1_0000_0007) && !landed.since(page, 0x1_0000_0006, 0x1_0000_0007));
            assert!(!landed.since(page + 1, 0, 0x1_0000_0007));
        }
        landed.note(usize::MAX / 4096, 1);
        assert!(!landed.since(usize::MAX / 4096, 0, 1));
    }

    /// The set of blocks against another of the same.
    #[test]
    fn blocks_are_a_set() {
        let (mut set, mut other) = (Blocks::new(), BTreeSet::new());
        let mut seed = 1u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for round in 0..40_000 {
            // About the ends of pieces and words.
            let block = [0, 63, Blocks::IN_PIECE, 3 * Blocks::IN_PIECE - 70][next(4)] + next(140);
            if next(3) == 0 {
                assert_eq!(set.remove(block), other.remove(&block));
            } else {
                assert_eq!(set.insert(block), other.insert(block));
            }
            assert_eq!(set.contains(block), other.contains(&block));
            if round % 64 == 0 {
                let a = [0, 63, Blocks::IN_PIECE, 3 * Blocks::IN_PIECE - 70][next(4)] + next(140);
                let b = a + [next(10), next(300), 2 * Blocks::IN_PIECE + next(100)][next(3)];
                assert!(set.range(a..b).eq(other.range(a..b).copied()), "{a}..{b}");
                assert!(set.range(a..).eq(other.range(a..).copied()) && set.range(..).eq(other.iter().copied()));
                assert!(set.range(a..=b).eq(other.range(a..=b).copied()));
                assert_eq!(set.len(), other.len());
            }
        }
        assert_eq!(set.range(5..usize::MAX).next(), other.range(5..).next().copied());
    }

    /// What is known of a block by its bit is so at every view of its page:
    /// the write through one takes the bits of all.
    #[test]
    fn bits_go_at_every_view() {
        const SIZE: usize = 2 * BLOCK;
        let (section, one, two) = two_views(SIZE);
        let ask = |at: usize| writes(at, at + SIZE, true).expect("a view");
        for at in [one, two, one, two] {
            ask(at);
        }
        assert!(published(one, one + SIZE) && published(two, two + SIZE));
        let (before, _) = ask(two);
        // SAFETY: the first view, opened by the handler.
        unsafe { ((one + BLOCK + 8) as *mut u8).write(1) };
        assert!(published(one, one + BLOCK) && published(two, two + BLOCK), "the other block is as it was");
        assert!(!published(one + BLOCK, one + SIZE) && !published(two + BLOCK, two + SIZE));
        let told = |at: usize| ask(at).1.iter().find(|w| w.0 == (at + BLOCK) / PAGE).map_or(0, |w| w.1);
        assert!(told(two) > before && told(one) > before);
        drop_views(section, &[one, two], SIZE);
    }

    /// While the kernel writes through one view, the same page at another
    /// is told as written at every asking, and the first is not guarded.
    #[test]
    fn what_the_kernel_writes_through_is_not_guarded_for_another_view() {
        let (section, one, two) = two_views(BLOCK);
        let page = one / PAGE;
        assert_eq!(guard(one, one + BLOCK), Some(vec![page]));
        assert_eq!(guard(one, one + BLOCK), Some(Vec::new()));
        let writing = kernel_writing(two, 100);
        for _ in 0..3 {
            assert_eq!(guard(one, one + BLOCK), Some(vec![page]), "the kernel may be writing it");
            assert!(writable(two));
        }
        assert!(!written_since_taken(one, 8), "by whom is not known");
        drop(writing);
        assert_eq!(guard(one, one + BLOCK), Some(vec![page]));
        assert!(!writable(two));
        assert_eq!(guard(one, one + BLOCK), Some(Vec::new()));
        // SAFETY: opened by the handler.
        unsafe { ((two + 8) as *mut u8).write(1) };
        assert_eq!(guard(one, one + BLOCK), Some(vec![page]));
        drop_views(section, &[one, two], BLOCK);
    }

    /// What shaders wrote, put in past the guards and told at one view, is
    /// told at the others, whose copies have not got it; and so is what we
    /// wrote while a submission's one asking stands.
    #[test]
    fn what_is_put_in_beside_the_guards_is_told_at_every_view() {
        let (section, one, two) = two_views(BLOCK);
        writes(two, two + BLOCK, true).expect("a view");
        let (before, _) = writes(two, two + BLOCK, true).expect("a view");
        assert!(published(two, two + BLOCK));
        landed_beside(&[one / 4096 + 3], &[(one + 3 * 4096, 16)]);
        let (_, told) = writes(two, two + BLOCK, true).expect("a view");
        assert!(told.iter().any(|w| w.0 == two / PAGE && w.1 > before), "{told:?} after {before}");
        assert!(landed_lately(two + 3 * 4096, 16, 1) && !landed_lately(two + 4 * 4096, 16, 1));
        drop_views(section, &[one, two], BLOCK);
    }

    /// A view is cut in two by the runtime: until that is done, its pages
    /// count as written wherever else they are shown.
    #[test]
    fn a_view_being_split_leaves_its_pages_unguarded_elsewhere() {
        const SIZE: usize = 3 * BLOCK;
        let (section, one, two) = two_views(SIZE);
        let pages: Vec<usize> = (0..3).map(|k| one / PAGE + k).collect();
        assert_eq!(guard(one, one + SIZE), Some(pages.clone()));
        assert_eq!(guard(one, one + SIZE), Some(Vec::new()));
        let changing = title_memory_remapping();
        title_memory_splitting(two, SIZE);
        title_memory_unmapping(two, SIZE);
        for _ in 0..2 {
            assert_eq!(guard(one, one + SIZE), Some(pages.clone()), "written through the part that stays");
        }
        // The first and last page stay mapped.
        for k in [0, 2] {
            title_memory_remapped(two + k * BLOCK, BLOCK);
            crate::inplace::title_memory_view(two + k * BLOCK, BLOCK, section, (k * BLOCK) as u64);
        }
        drop(changing);
        assert_eq!(guard(one, one + SIZE), Some(pages));
        assert_eq!(guard(one, one + SIZE), Some(Vec::new()));
        assert!(!writable(two) && writable(two + BLOCK) && !writable(two + 2 * BLOCK));
        drop_views(section, &[one, two], SIZE);
    }

    /// A view is cut by the runtime with what the guards know of the parts
    /// that stay kept (`title_memory_cut`, then `title_memory_regrouped`,
    /// as with views joined): those are read-only again and clean as before,
    /// nothing is told as written at the other view of their pages, and a
    /// write through one of them is seen there.
    #[test]
    fn what_stays_of_a_cut_view_keeps_its_guards() {
        use windows_sys::Win32::System::Memory::VirtualProtect;
        const SIZE: usize = 3 * BLOCK;
        let (section, one, two) = two_views(SIZE);
        let pages = |view: usize| (0..3).map(|k| view / PAGE + k).collect::<Vec<usize>>();
        assert_eq!(guard(one, one + SIZE), Some(pages(one)));
        assert_eq!(guard(two, two + SIZE), Some(pages(two)));
        assert_eq!(guard(one, one + SIZE), Some(Vec::new()));
        assert_eq!(guard(two, two + SIZE), Some(Vec::new()));
        let changing = title_memory_remapping();
        // The middle page of `two` goes; the first and last stay.
        title_memory_cut(two, SIZE, section, 0, two + BLOCK, BLOCK);
        assert_eq!(crate::inplace::cover(two, BLOCK), crate::inplace::Cover::Run(section, 0));
        assert_eq!(crate::inplace::cover(two + BLOCK, BLOCK), crate::inplace::Cover::None);
        for k in [0, 2] {
            let mut old = 0;
            // (As the view the runtime maps in its place is: read-write.)
            // SAFETY: a block of the test's own view.
            unsafe { VirtualProtect((two + k * BLOCK) as *const _, BLOCK, PAGE_READWRITE, &mut old) };
            title_memory_regrouped(two + k * BLOCK, BLOCK, section, (k * BLOCK) as u64, two + k * BLOCK, 0);
        }
        drop(changing);
        assert!(!writable(two) && !writable(two + 2 * BLOCK), "read-only again");
        assert_eq!(guard(one, one + SIZE), Some(Vec::new()), "nothing was written");
        assert_eq!(crate::inplace::cover(two + 2 * BLOCK, BLOCK), crate::inplace::Cover::Run(section, 2 * BLOCK as u64));
        // SAFETY: the view, read-write once the handler has seen the write.
        unsafe { ((two + 8) as *mut u8).write(1) };
        assert_eq!(guard(one, one + SIZE), Some(vec![pages(one)[0]]));
        assert_eq!(guard(one, one + SIZE), Some(Vec::new()));
        drop_views(section, &[one, two], SIZE);
    }

    /// A page shown in more than `MANY_VIEWS` views is guarded at each by
    /// itself: the others stay writable, and nothing looks through them all.
    #[test]
    fn a_page_of_many_views_is_guarded_one_view_at_a_time() {
        let (section, one, two) = two_views(BLOCK);
        let filler = one + (1 << 45);
        for n in 0..MANY_VIEWS {
            crate::inplace::title_memory_view(filler + n * BLOCK, BLOCK, section, 0);
        }
        assert_eq!(guard(one, one + BLOCK), Some(vec![one / PAGE]));
        assert!(writable(two), "another view of it is left alone");
        // SAFETY: the guarded view, opened by the handler.
        unsafe { ((one + 8) as *mut u8).write(1) };
        assert_eq!(guard(one, one + BLOCK), Some(vec![one / PAGE]));
        title_memory_remapped(filler, MANY_VIEWS * BLOCK);
        drop_views(section, &[one, two], BLOCK);
    }

    /// A write or mapping that runs past the end of the address space (a
    /// title's `fread` with a huge count) covers up to the end; the sum used
    /// to overflow. Up there no test has guarded blocks.
    #[test]
    fn ranges_past_the_address_space_end_do_not_overflow() {
        let top = usize::MAX - 16;
        writing(top, PAGE);
        title_memory_remapped(top, usize::MAX);
    }

    fn is_opened(block: usize) -> bool {
        guards_at(block * BLOCK).opened.contains_key(&block)
    }

    /// Born's tests ask one `Guards` about a block; here that is the block's
    /// shard's, read under its lock.
    fn aliased_has(block: usize) -> bool {
        guards_at(block * BLOCK).aliased.contains(block)
    }

    fn aliased_insert(block: usize) {
        let mut g = guards_at(block * BLOCK);
        super::alias_noted(&mut g, block);
    }

    fn put_beside_once(block: usize, byte: u8) {
        let started = std::time::Instant::now();
        loop {
            // SAFETY: a byte of the view's first page.
            let done = put_beside(block, 1, |delta| unsafe {
                ((block * BLOCK + 100).wrapping_add(delta) as *mut u8).write(byte)
            });
            match done {
                Beside::Done => return,
                Beside::Full => put_count(block).store(0, std::sync::atomic::Ordering::Relaxed),
                Beside::Cannot => {
                    if started.elapsed() >= std::time::Duration::from_secs(30) {
                        let reading = title_memory_reading_now();
                        let beside = reading.as_ref().is_some_and(|_| crate::inplace::beside_page(block * BLOCK).is_some());
                        panic!(
                            "put_beside stayed Cannot for 30s (light={}, view_guard={}, protected={}, reading={}, beside={})",
                            light(), view_guard(), PROTECTED.any(block, block + 1), reading.is_some(), beside
                        );
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }
    }

    #[test]
    // FLAGGED (born merge): born's test of its own BESIDE/opened model, which
    // this tree's guards-v2 replaced — our `BESIDE` is set by a put beside
    // (`put_beside`, `opened_for_writing`) and taken by `guard`, and the
    // remap/free path clears `opened` (`forget_opened`) but not `BESIDE`,
    // whose stale bits only cost a re-guard, never a missed write. Passing it
    // as written needs born's beside registry back; not guessed at in the
    // merge. `put_beside` returns Cannot here for the same reason.
    #[ignore = "born's BESIDE model, not ours (flagged in UPSTREAM.md, 2026-11-28 merge)"]
    fn remapping_and_unmapping_clear_beside_and_opened_state() {
        struct ResetRest;
        impl Drop for ResetRest {
            fn drop(&mut self) {
                REST_IN_TEST.set(std::time::Duration::ZERO);
            }
        }
        let _reset = ResetRest;

        // Part A: BESIDE cleared by title_memory_remapped and title_memory_unmapping.
        let (section, one, two) = two_views(BLOCK);
        crate::title_memory_section(section, BLOCK as u64, true);
        assert!(guard(one, one + BLOCK).is_some() && guard(two, two + BLOCK).is_some());
        put_beside_once(one / BLOCK, 0x42);
        assert!(BESIDE.any(one / BLOCK, one / BLOCK + 1) && BESIDE.any(two / BLOCK, two / BLOCK + 1));
        title_memory_remapped(one, BLOCK);
        assert!(!BESIDE.any(one / BLOCK, one / BLOCK + 1));
        title_memory_unmapping(two, BLOCK);
        assert!(!BESIDE.any(two / BLOCK, two / BLOCK + 1));
        drop_views(section, &[one, two], BLOCK);

        // Part B: g.opened cleared by title_memory_remapped and title_memory_unmapping.
        let (section, one, two) = two_views(BLOCK);
        REST_IN_TEST.set(std::time::Duration::from_secs(3600));
        assert!(guard(one, one + BLOCK).is_some());
        // SAFETY: guarded view, opened by the fault handler.
        unsafe { ((one + 8) as *mut u8).write(1) };
        assert!(is_opened(one / BLOCK));
        title_memory_remapped(one, BLOCK);
        assert!(!is_opened(one / BLOCK));
        assert!(guard(one, one + BLOCK).is_some());
        assert_eq!(guard(one, one + BLOCK), Some(Vec::new()), "remapped block must not stay resting");

        assert!(guard(two, two + BLOCK).is_some());
        // SAFETY: guarded view, opened by the fault handler.
        unsafe { ((two + 8) as *mut u8).write(1) };
        assert!(is_opened(two / BLOCK));
        title_memory_unmapping(two, BLOCK);
        assert!(!is_opened(two / BLOCK));
        drop_views(section, &[one, two], BLOCK);
    }

    #[test]
    // FLAGGED (born merge): as above — born's BESIDE model, ours in its place.
    // What it checks of `opened` and of the alias invalidation does hold here:
    // `forget_opened` on remap/free, `open_fault` clearing `aliased` and the
    // other views' `PUBLISHED`.
    #[ignore = "born's BESIDE model, not ours (flagged in UPSTREAM.md, 2026-11-28 merge)"]
    fn freeing_memory_clears_beside_opened_and_aliased_state() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_REPLACE_PLACEHOLDER,
            MapViewOfFile3, UnmapViewOfFile2,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        // Case 1: len != 0 on an opened-only block (not in protected/absent/foreign).
        let (section, one, two) = two_views(BLOCK);
        assert!(guard(one, one + BLOCK).is_some());
        // SAFETY: guarded view, opened by the fault handler.
        unsafe { ((one + 8) as *mut u8).write(1) };
        assert!(is_opened(one / BLOCK));
        title_memory_freed(one, BLOCK);
        assert!(!is_opened(one / BLOCK));
        drop_views(section, &[one, two], BLOCK);

        // Case 2: len != 0 with BESIDE + g.aliased.
        let (section, one, two) = two_views(BLOCK);
        crate::title_memory_section(section, BLOCK as u64, true);
        assert!(guard(one, one + BLOCK).is_some() && guard(two, two + BLOCK).is_some());
        put_beside_once(one / BLOCK, 0x55);
        assert!(BESIDE.any(one / BLOCK, one / BLOCK + 1) && aliased_has(one / BLOCK));
        title_memory_freed(one, BLOCK);
        assert!(!BESIDE.any(one / BLOCK, one / BLOCK + 1) && !aliased_has(one / BLOCK));
        drop_views(section, &[one, two], BLOCK);

        // Case 2b: freeing a live aliased view must still invalidate sibling views
        // (when VirtualFree fails on a view, writes through `one` must be seen at `two`).
        let (section, one, two) = two_views(BLOCK);
        assert!(writes(one, one + BLOCK, true).is_some() && writes(two, two + BLOCK, true).is_some());
        assert!(published(two, two + BLOCK) && aliased_has(one / BLOCK));
        title_memory_freed(one, BLOCK);
        assert!(!aliased_has(one / BLOCK) && writable(one));
        assert!(!published(two, two + BLOCK), "sibling view must be invalidated when freed view opens");
        // SAFETY: `one` stays mapped (as when VirtualFree fails on a view) and is now writable.
        unsafe { ((one + 16) as *mut u8).write(0x77) };
        assert_eq!(guard(two, two + BLOCK), Some(vec![two / PAGE]));
        drop_views(section, &[one, two], BLOCK);

        // Case 3: len == 0 (whole allocation via allocation_end) clears block 0 only.
        let p = placeholder(2);
        // SAFETY: replace placeholder block 0 with a 1-block view.
        let view = unsafe {
            let section = CreateFileMappingW(-1isize as _, std::ptr::null(), PAGE_READWRITE, 0, BLOCK as u32, std::ptr::null());
            assert!(!section.is_null());
            let view = MapViewOfFile3(
                section, GetCurrentProcess(), p as *const _, 0, BLOCK,
                MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE, std::ptr::null_mut(), 0,
            );
            CloseHandle(section);
            view
        };
        assert_eq!(view.Value as usize, p);
        assert!(guard(p, p + BLOCK).is_some());
        // SAFETY: guarded view, opened by the fault handler.
        unsafe { ((p + 8) as *mut u8).write(1) };
        BESIDE.set(p / BLOCK);
        aliased_insert(p / BLOCK);
        BESIDE.set((p + BLOCK) / BLOCK);
        title_memory_freed(p, 0);
        assert!(!BESIDE.any(p / BLOCK, p / BLOCK + 1) && !aliased_has(p / BLOCK) && !is_opened(p / BLOCK));
        assert!(BESIDE.any((p + BLOCK) / BLOCK, (p + BLOCK) / BLOCK + 1), "adjacent allocation must not be cleared");
        BESIDE.clear((p + BLOCK) / BLOCK);
        title_memory_freed(p + BLOCK, BLOCK);
        // SAFETY: our view and placeholders.
        unsafe {
            assert_ne!(UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER), 0);
            for block in 0..2 {
                VirtualFree((p + block * BLOCK) as *mut _, 0, MEM_RELEASE);
            }
        }
    }

    /// One pagefile section mapped once: the title's kind of view, and
    /// tracked ([`crate::inplace::title_memory_view`]); the section handle
    /// and the view.
    ///
    /// ([`two_views`] is for the pages a copy sees at more than one address.
    /// A page the title shows once is the kind an off-lock protection is
    /// asked for with the shard's lock given back, so the window that leaves
    /// one read-only with no bit of ours is a window of a one-view page.)
    fn one_view(bytes: usize) -> (usize, usize) {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile};
        seams::disarm();
        // SAFETY: a fresh pagefile section, mapped once; the view keeps the
        // section alive and the handle is closed by the caller.
        unsafe {
            let section = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, bytes as u32, std::ptr::null());
            assert!(!section.is_null());
            let view = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, bytes).Value as usize;
            assert_ne!(view, 0);
            forget_test_range(view, bytes);
            crate::inplace::title_memory_view(view, bytes, section as usize, 0);
            (section as usize, view)
        }
    }

    /// The protection Windows reports for the page `at` lies in.
    fn protection_of(at: usize) -> u32 {
        use std::mem::size_of_val;
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
        assert_ne!(n, 0, "a view");
        info.Protect
    }

    /// One view of `bytes` at a [`PIECE`]-aligned start, or `None` where no
    /// placeholder could be reserved.
    ///
    /// The start is the point. [`one_view`] asks for a view at a null base and
    /// gets the granularity-aligned start the allocator has free; a view is one
    /// region's only from a start as aligned as its own size, and nothing
    /// finer than a granularity is promised. A piece-aligned start serves every
    /// view this suite asks for at once, the region being sixteen pieces. So
    /// the start is chosen here instead of hoped for — a placeholder of two
    /// pieces is reserved, cut down to the one piece inside it that is
    /// piece-aligned, and the section mapped into that, the idiom of
    /// [`two_views_in_different_shards`] for the other reason.
    fn one_view_at_piece(bytes: usize) -> Option<(usize, usize)> {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE, MEM_REPLACE_PLACEHOLDER, MEM_RESERVE,
            MEM_RESERVE_PLACEHOLDER, MapViewOfFile3, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc2, VirtualFree,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        assert!(bytes <= PIECE, "a {bytes}-byte view is more than one piece");
        // SAFETY: a placeholder and a section of ours; the piece kept is the
        // view's, and its placeholder goes with it ([`Views`] unmaps the view).
        unsafe {
            let hole = VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                2 * PIECE,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            ) as usize;
            if hole == 0 {
                return None;
            }
            let at = hole.div_ceil(PIECE) * PIECE;
            let end = hole + 2 * PIECE;
            // (What is not the piece kept is given back where it is — a
            // placeholder of its own once cut, and released rather than held
            // open — so `bytes` at `at` is all that is left of the
            // reservation.)
            if at > hole {
                assert_ne!(
                    VirtualFree(hole as *mut _, at - hole, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER),
                    0,
                    "the range before the piece kept"
                );
                assert_ne!(VirtualFree(hole as *mut _, 0, MEM_RELEASE), 0, "the range before it, given back");
            }
            if end > at + bytes {
                assert_ne!(
                    VirtualFree((at + bytes) as *mut _, end - (at + bytes), MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER),
                    0,
                    "the range after it"
                );
                assert_ne!(VirtualFree((at + bytes) as *mut _, 0, MEM_RELEASE), 0, "the range after it, given back");
            }
            let section = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, bytes as u32, std::ptr::null());
            assert!(!section.is_null());
            let view = MapViewOfFile3(
                section,
                GetCurrentProcess(),
                at as *const _,
                0,
                bytes,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
            .Value as usize;
            assert_eq!(view, at, "the view where its placeholder was");
            forget_test_range(view, bytes);
            crate::inplace::title_memory_view(view, bytes, section as usize, 0);
            Some((section as usize, view))
        }
    }

    /// [`one_view`], with its blocks one shard's: the window's plan and its gap
    /// are one asking's, or the gap is a plan of its own and no call spans it.
    ///
    /// The start is what makes that hold, and it is not left to the allocator.
    /// A null-base view used to be retried while it straddled, which assumes a
    /// retry gets a different start: it does not. A retry is placed in the
    /// address space the failed attempt has just restored, so the same search
    /// gives the same start, eight times over. That stayed harmless only while
    /// the allocator happened to place these fixtures on a piece; a title view
    /// of a size that is not a piece's multiple (T004's 2 MiB one) moves every
    /// later start off it, and a straddle is then one draw the retry cannot
    /// change. [`one_view_at_piece`] places the view instead, so the blocks are
    /// one region's whatever the address space has been handed.
    fn one_view_one_shard(bytes: usize) -> (usize, usize) {
        assert!(PIECE % bytes == 0, "a {bytes}-byte view: a piece is not a whole number of them");
        seams::disarm();
        for _ in 0..8 {
            if let Some((section, view)) = one_view_at_piece(bytes) {
                debug_assert_eq!(
                    shard_of(view / BLOCK),
                    shard_of(view / BLOCK + bytes / BLOCK - 1),
                    "a piece of a view's own is one region's"
                );
                return (section, view);
            }
        }
        panic!("no {bytes}-byte view at a {PIECE}-byte-aligned start");
    }

    /// A section of two blocks: `one`, a view of both, and `two`, a view of
    /// the second block alone — the page of `one`'s block 1 shown at two
    /// addresses, and `one`'s block 0 shown at one (the off-lock call's, and
    /// the plan's when the aliased block is clean).
    ///
    /// Both views are plain null-base mappings, and that is the whole contract:
    /// under this Wine a view placed in a placeholder does **not** alias a plain
    /// view of the same section — a protection taken at one is not seen at the
    /// other, and the guards' cover of the page is what makes it read-only
    /// everywhere (the lane log's probe: `whole` placed, `view = whole + BLOCK`
    /// stayed `PAGE_READWRITE` while the plain `other` was made
    /// `PAGE_READONLY`). So a fixture that needs the page at two addresses maps
    /// both without a placeholder and takes the start the allocator gives.
    ///
    /// Nothing here chooses a start, and nothing promises the two blocks are one
    /// region's: they are wherever the draw put them, and a two-block view is
    /// two regions' one draw in 1024. A fixture whose calls must be one asking's
    /// plan (one region, one shard's lock) asks for that separately —
    /// [`one_view_one_shard`] for one view, [`two_views_of_one_page_one_region`]
    /// for this shape at a chosen pair of blocks.
    ///
    /// (`two_views` shows every page twice, and a page shown twice is
    /// protected under the lock — `class 2` in `apply_runs` — so no off-lock
    /// call ever spans one. A page shown once *beside* one shown twice is the
    /// shape a coalesced span could reach over an aliased block.)
    fn two_views_of_one_page() -> (usize, usize, usize) {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile};
        // (Mapped here rather than through `one_view`: that helper disarms the
        // test seams, and the callers of this one arm a seam before they call
        // it — measured: `a_write_through_an_alias_not_in_the_guard_set_is_opened`
        // failed with "the configured view mode was not preserved".)
        // SAFETY: a fresh pagefile section, mapped twice; the views keep the
        // section alive and the handle is closed when the views go.
        unsafe {
            let section = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, (2 * BLOCK) as u32, std::ptr::null());
            assert!(!section.is_null());
            let one = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, 2 * BLOCK).Value as usize;
            let two = MapViewOfFile(section, FILE_MAP_WRITE, 0, BLOCK as u32, BLOCK).Value as usize;
            assert_ne!(one, 0);
            assert_ne!(two, 0, "the section's second block at an address of its own");
            assert_ne!(two, one, "the two views of the page, two addresses");
            forget_test_range(one, 2 * BLOCK);
            forget_test_range(two, BLOCK);
            crate::inplace::title_memory_view(one, 2 * BLOCK, section as usize, 0);
            crate::inplace::title_memory_view(two, BLOCK, section as usize, BLOCK as u64);
            (section as usize, one, two)
        }
    }

    /// The blocks [`two_views_of_one_page_one_region`] maps: nine, so that a
    /// pair of its blocks is inside one region whatever the draw — the view
    /// crosses a region boundary at most once, and eight pairs are its.
    const PAIR_BLOCKS: usize = 9;

    /// [`two_views_of_one_page`], with a pair of its blocks inside one region:
    /// one asking's plan, for the fixtures whose call must not be split by a
    /// shard's lock ([`segments`]).
    ///
    /// The pair is chosen, the start is not. Both views are plain null-base
    /// mappings, because that is what makes them one page under this Wine — a
    /// view placed in a placeholder does not alias a plain view of the same
    /// section (the lane log's probe) — and a plain view lands where the
    /// allocator puts it. So the view is taken [`PAIR_BLOCKS`] wide and a pair
    /// of its blocks that shares a region is picked from the address it got.
    ///
    /// Returns the views ([`Views`], dropped by the fixture), then the pair's
    /// first block's address and the pair's second block at an address of its
    /// own.
    fn two_views_of_one_page_one_region() -> (Views, usize, usize) {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile};
        // (Mapped here rather than through `one_view`: that helper disarms the
        // test seams, and the fixtures call this one with a seam armed — the
        // same reason `two_views_of_one_page` maps its own.)
        // SAFETY: a fresh pagefile section, mapped once; the views keep the
        // section alive and the handle is closed with them.
        let (section, base) = unsafe {
            let section = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, (PAIR_BLOCKS * BLOCK) as u32, std::ptr::null());
            assert!(!section.is_null());
            let base = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, PAIR_BLOCKS * BLOCK).Value as usize;
            assert_ne!(base, 0);
            forget_test_range(base, PAIR_BLOCKS * BLOCK);
            crate::inplace::title_memory_view(base, PAIR_BLOCKS * BLOCK, section as usize, 0);
            (section as usize, base)
        };
        let first = base / BLOCK;
        // (The draw's second block opens the next region only where the first
        // is a region's last: the pair moves one on, and the seven after it are
        // inside the region it lands in either way.)
        let piece = if first % SHARD_REGION_BLOCKS == SHARD_REGION_BLOCKS - 1 { first + 1 } else { first };
        let offset = (piece + 1 - first) * BLOCK;
        // SAFETY: the same section, the pair's second block alone, at an
        // address of its own; the views keep the section alive and the handle
        // is closed when the views go.
        let two = unsafe {
            MapViewOfFile(section as *mut std::ffi::c_void, FILE_MAP_WRITE, 0, offset as u32, BLOCK).Value as usize
        };
        assert_ne!(two, 0, "the pair's second block at an address of its own");
        assert_ne!(two, (piece + 1) * BLOCK, "the pair, at two addresses");
        forget_test_range(two, BLOCK);
        crate::inplace::title_memory_view(two, BLOCK, section, offset as u64);
        debug_assert_eq!(
            shard_of(piece),
            shard_of(piece + 1),
            "the pair the fixture is built on is one asking's"
        );
        let views = Views::take(section, &[(base, PAIR_BLOCKS * BLOCK), (two, BLOCK)]);
        (views, piece * BLOCK, two)
    }

    /// A view [`one_view_one_shard`] places is one shard's however the address
    /// space sits around it: each round shifts the start a null base would get
    /// — a view of a size that is not a piece's multiple, kept mapped — and the
    /// fixture still comes back with a start of the piece's and its blocks one
    /// region's.
    ///
    /// (This is the state T004's 2 MiB title view left the suite in: a start
    /// moved half a piece off, and a retry — placed in the address space it has
    /// just restored — answering with that same start eight times. The
    /// alignment is what a null base never promises: one start in sixty-four
    /// is a piece's, so the first round's shift of three blocks already leaves
    /// a start that fails it.)
    ///
    /// One helper is tested here, not two: a chosen start is a *placed* view's
    /// property, and it is [`one_view_one_shard`]'s alone.
    /// [`two_views_of_one_page`] promises the page at two addresses instead,
    /// and its start is the allocator's — under this Wine a view placed in a
    /// placeholder does not share its pages with a plain view of the section,
    /// so the aliasing it is for cannot come from a chosen start (the lane log's
    /// probe). A fixture that needs both asks
    /// [`two_views_of_one_page_one_region`], which chooses a pair of blocks
    /// inside a plain view rather than the view's start.
    #[test]
    fn a_view_is_one_shard_however_the_address_space_is_shifted() {
        let mut kept = Vec::new();
        for blocks in 3..=10usize {
            // A view of three blocks, four, …: never a piece's multiple, and
            // kept mapped, so the start the next null-base view would get is
            // moved by an offset that is not the piece's.
            let bytes = blocks * BLOCK;
            let (section, view) = one_view(bytes);
            kept.push(Views::take(section, &[(view, bytes)]));
            let (section, view) = one_view_one_shard(PIECE);
            assert_eq!(
                view % PIECE,
                0,
                "a 4 MiB view at {view:#x} after a {bytes}-byte shift: its start is not one piece's"
            );
            assert_eq!(
                shard_of(view / BLOCK),
                shard_of(view / BLOCK + PIECE / BLOCK - 1),
                "a 4 MiB view at {view:#x}: its first and last block are two regions'"
            );
            let _ = Views::take(section, &[(view, PIECE)]);
        }
        assert_eq!(kept.len(), 8, "eight shifts, all kept mapped");
    }

    /// Two views of one page of a pagefile section, in **different shards**:
    /// one placeholder reservation of eight shard regions, cut down to two
    /// 64 KiB placeholders — the second as many whole regions on as its
    /// `shard_of` differs from the first's by, read from the hash, so it is
    /// chosen and not hoped for. The two views of that page are then given
    /// their write access back in two calls, one a shard's: what a fixture of
    /// the handler's all-view rule needs, and what two views the OS happened to
    /// place side by side (one region, one shard) can never be.
    ///
    /// `None` where the guards are one shard's: no two addresses differ then.
    fn two_views_in_different_shards() -> Option<(usize, usize, usize)> {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_REPLACE_PLACEHOLDER, MEM_RESERVE_PLACEHOLDER,
            MapViewOfFile3, VirtualAlloc2,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        if shard_count() == 1 {
            return None;
        }
        let region = SHARD_REGION_BLOCKS * BLOCK;
        // (Eight regions: a region's shard is a hash of it, spread over the
        // eight with no order between neighbours, so one of the seven after
        // the first is another shard's — and a reservation whose regions do
        // not spread is given back and another asked for.)
        const REGIONS: usize = 8;
        // SAFETY (the whole function): a fresh placeholder reservation of
        // ours, cut down to the two pages kept; the two placeholders the cut
        // leaves are released here, and the kept ones' go with the views
        // ([`Views`] unmaps them).
        unsafe {
            for _ in 0..4 {
                let hole = VirtualAlloc2(
                    GetCurrentProcess(),
                    std::ptr::null(),
                    REGIONS * region,
                    MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                    PAGE_NOACCESS,
                    std::ptr::null_mut(),
                    0,
                ) as usize;
                assert_ne!(hole, 0, "a placeholder of {REGIONS} shard regions");
                let second = (1..REGIONS)
                    .map(|i| hole + i * region)
                    .find(|&at| shard_of(at / BLOCK) != shard_of(hole / BLOCK));
                let Some(second) = second else {
                    // (These regions one shard's: give it back and ask again.)
                    assert_ne!(VirtualFree(hole as *mut _, 0, MEM_RELEASE), 0, "the placeholder, given back");
                    continue;
                };
                let end = hole + REGIONS * region;
                if second > hole + BLOCK {
                    assert_ne!(
                        VirtualFree((hole + BLOCK) as *mut _, second - (hole + BLOCK), MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER),
                        0,
                        "the range between the two pages kept"
                    );
                }
                if end > second + BLOCK {
                    assert_ne!(
                        VirtualFree((second + BLOCK) as *mut _, end - (second + BLOCK), MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER),
                        0,
                        "the range after them"
                    );
                }
                let section = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, BLOCK as u32, std::ptr::null());
                assert!(!section.is_null());
                let map = |at: usize| {
                    MapViewOfFile3(
                        section,
                        GetCurrentProcess(),
                        at as *const _,
                        0,
                        BLOCK,
                        MEM_REPLACE_PLACEHOLDER,
                        PAGE_READWRITE,
                        std::ptr::null_mut(),
                        0,
                    )
                    .Value as usize
                };
                let one = map(hole);
                let two = map(second);
                // (What is left of the reservation, as two placeholders of its
                // own: released now. The kept two are the views'.)
                VirtualFree((hole + BLOCK) as *mut _, 0, MEM_RELEASE);
                VirtualFree((second + BLOCK) as *mut _, 0, MEM_RELEASE);
                assert!(one == hole && two == second, "the views where their placeholders were cut");
                assert_ne!(shard_of(one / BLOCK), shard_of(two / BLOCK), "the two views of the page, two shards");
                forget_test_range(one, BLOCK);
                forget_test_range(two, BLOCK);
                crate::inplace::title_memory_view(one, BLOCK, section as usize, 0);
                crate::inplace::title_memory_view(two, BLOCK, section as usize, 0);
                return Some((section as usize, one, two));
            }
            panic!("no placeholder whose regions are two shards");
        }
    }

    /// The range a [`DecliningProbe`] watches (0 to 0 when none), and how
    /// many write faults of it got past the guards.
    static PROBE_FIRST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static PROBE_END: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static PROBE_DECLINED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    /// One probe at a time: the statics above are the process's, and the suite
    /// runs tests in parallel unless it is asked not to.
    static PROBE_SERIAL: Mutex<()> = Mutex::new(());

    /// The last handler in the chain (the guards' is first): a write fault
    /// the guards declined is recorded, and the page is opened here, so that
    /// the test that armed this can say the write was declined instead of
    /// the process dying on it. (What a declined write does in a run —
    /// `EXCEPTION_CONTINUE_SEARCH` and an access violation nobody takes — is
    /// the run70/75 crash; a test cannot let that happen and still report.)
    unsafe extern "system" fn probe_declined(
        info: *mut windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
    ) -> i32 {
        use std::sync::atomic::Ordering::Relaxed;
        use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
        const CONTINUE_SEARCH: i32 = 0;
        const CONTINUE_EXECUTION: i32 = -1;
        const WRITE: usize = 1;
        // SAFETY: the system passes the exception being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION as i32
            || r.NumberParameters < 2
            || r.ExceptionInformation[0] != WRITE
        {
            return CONTINUE_SEARCH;
        }
        let at = r.ExceptionInformation[1];
        if at < PROBE_FIRST.load(Relaxed) || at >= PROBE_END.load(Relaxed) {
            return CONTINUE_SEARCH;
        }
        PROBE_DECLINED.fetch_add(1, Relaxed);
        let mut old = 0;
        // SAFETY: the page the write faulted on, which the guards left
        // read-only; only its protection changes.
        unsafe { VirtualProtect((at & !0xfff) as *const _, 0x1000, PAGE_READWRITE, &mut old) };
        CONTINUE_EXECUTION
    }

    /// [`probe_declined`], watching one range for the life of a test — and
    /// the only one armed at a time (the statics it reads are the process's).
    struct DecliningProbe {
        handle: *mut std::ffi::c_void,
        _serial: std::sync::MutexGuard<'static, ()>,
    }

    impl DecliningProbe {
        fn arm(first: usize, end: usize) -> DecliningProbe {
            use std::sync::atomic::Ordering::Relaxed;
            use windows_sys::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler;
            let serial = PROBE_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
            PROBE_FIRST.store(first, Relaxed);
            PROBE_END.store(end, Relaxed);
            PROBE_DECLINED.store(0, Relaxed);
            // SAFETY: a handler that lives until the handle is removed.
            let handle = unsafe { AddVectoredExceptionHandler(0, Some(probe_declined)) };
            assert!(!handle.is_null(), "the last handler in the chain");
            DecliningProbe { handle, _serial: serial }
        }

        /// The write faults of the range that got past the guards.
        fn declined(&self) -> usize {
            PROBE_DECLINED.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    impl Drop for DecliningProbe {
        fn drop(&mut self) {
            use std::sync::atomic::Ordering::Relaxed;
            use windows_sys::Win32::System::Diagnostics::Debug::RemoveVectoredExceptionHandler;
            // SAFETY: the handle `arm` was given.
            unsafe { RemoveVectoredExceptionHandler(self.handle) };
            PROBE_FIRST.store(0, Relaxed);
            PROBE_END.store(0, Relaxed);
        }
    }

    /// `g.opened` for `block`, as a write's open leaves it.
    fn seed_opened(block: usize) {
        Guards::lock(shard_of(block)).opened(block);
    }

    /// `f` of the guards of `block`, the lock given back before its answer is
    /// used: a failing assertion must not unwind through a shard's lock.
    fn guarded<R>(block: usize, f: impl FnOnce(&Guards) -> R) -> R {
        f(&Guards::lock(shard_of(block)))
    }

    /// A write at `at` that the guards must decline: the probe records it and
    /// opens the page, so the store lands and the test goes on.
    fn assert_declined(probe: &DecliningProbe, at: usize) {
        // SAFETY: memory of the test's own view, opened by the probe once the
        // guards refuse the store.
        unsafe { (at as *mut u32).write(0xD00D_0001) };
        assert_eq!(probe.declined(), 1, "the write at {at:#x} was taken: it must be declined");
        // SAFETY: the store the probe's open let through.
        assert_eq!(unsafe { (at as *const u32).read() }, 0xD00D_0001);
    }

    /// The run70/75 state of a view, driven through the protection path: a
    /// call over a span that reached a block read-only already and not a piece
    /// of the plan (the gap a merge passes over), with a title write to that
    /// block landing in the window between the claim and the call. The write
    /// opens the block; the call makes it read-only again; the give-back that
    /// follows is refused (`seams::arm_failed_give_back`), and what is left is
    /// the guards' record of the open (`Guards::desynced`) and nothing else of
    /// theirs — the one state the handler's fallback is for.
    ///
    /// Returns the views' guard (cleanup, however the test ends), the view,
    /// and the block the window left.
    fn window_left_read_only() -> (Views, usize, usize) {
        const SIZE: usize = 2 * BLOCK;
        let (section, view) = one_view_one_shard(SIZE);
        let views = Views::take(section, &[(view, SIZE)]);
        let gap = view / BLOCK + 1;
        // A copy takes both blocks: read-only, guarded, and clean.
        assert_eq!(guard(view, view + SIZE), Some((view / PAGE..(view + SIZE) / PAGE).collect()));
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // The first block written: it opens, and it is the plan's piece when
        // the view is asked about again. The second stays clean, so it is not
        // in the plan — the span's gap.
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        assert!(!guarded(gap - 1, |g| g.clean.contains(gap - 1)), "opened");
        assert!(guarded(gap, |g| g.clean.contains(gap)), "clean, so not in the plan");
        seams::arm_widened_call(gap);
        seams::arm_interleaved_write(gap * BLOCK + 16);
        // (The call's span is claimed whole and the block it passes over is
        // given back after it, writable: one whose give-back Windows refuses is
        // the read-only-and-recorded state this fixture is — the handler's, and
        // the only state the fallback is for. Armed inside the window, after the
        // open the write in it makes gave the block its access back: it is the
        // call's give-back that must fail, not the open's.)
        seams::arm_in_window(move |_, _| seams::arm_failed_give_back(gap));
        assert!(guard(view, view + SIZE).is_some(), "a view");
        // The window's state.
        assert_eq!(protection_of(gap * BLOCK), PAGE_READONLY, "read-only again");
        assert!(!PROTECTED.all(gap, gap + 1), "no bit of ours");
        // (Read out of the lock before it is asserted on: a failing assertion
        // must not leave a shard's lock held — or poisoned — for the suite.)
        let (protected, clean, opened, recorded) = {
            let g = Guards::lock(shard_of(gap));
            (
                g.protected.contains(gap),
                g.clean.contains(gap),
                g.opened.contains_key(&gap),
                g.desynced.contains(&gap),
            )
        };
        assert!(!protected && !clean, "not the guards'");
        assert!(opened, "the write in the window opened it");
        assert!(recorded, "and the give-back the call refused left it recorded");
        (views, view, gap)
    }

    /// The window's state (see [`window_left_read_only`]) is the guards' still:
    /// the next write to the block a call left read-only is taken, not
    /// declined. The run70/75 crash was this write, declined.
    ///
    /// Driven through `apply_runs` — the plan, the claim, the call — with the
    /// span a coalesced call asked for and the title's write inside it, not
    /// by putting the state there by hand: the state is what the production
    /// path makes, and the `g.opened` entry the open in it leaves is all the
    /// evidence the handler is given.
    #[test]
    fn a_write_to_a_view_page_the_window_left_read_only_is_taken() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        let at = gap * BLOCK + 16;
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view, opened by the handler.
        unsafe { (at as *mut u32).write(0x2222_2222) };
        assert_eq!(probe.declined(), 0, "the guards declined the write at {at:#x}");
        // SAFETY: as above.
        assert_eq!(unsafe { (at as *const u32).read() }, 0x2222_2222);
        assert!(writable(at), "the page is writable again");
        assert!(!PROTECTED.all(gap, gap + 1), "and no bit left behind");
        // Told written at the next asking: the block is not clean.
        assert_eq!(guard(view, view + SIZE), Some(vec![gap]));
        drop(probe);
        // (The view and the seams go with the scope, the assertions or not.)
    }

    /// A give-back Windows refuses leaves the page read-only. The handler must
    /// decline the write then, not go on to the store: a store it lets through
    /// onto a page the give-back could not open faults on the same page again,
    /// and the fault is the handler's once more — a loop of the same store.
    ///
    /// (One give-back is made to fail, [`seams::arm_failed_give_back`]; the
    /// next succeeds. On a handler that resumes regardless the write lands on
    /// its second fault, quietly, and the assertion says so.)
    #[test]
    fn a_failed_give_back_declines_instead_of_faulting_again() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        forget_terminal();
        let at = gap * BLOCK + 48;
        let probe = DecliningProbe::arm(view, view + SIZE);
        seams::arm_failed_give_back(gap);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x3333_3333) };
        assert_eq!(
            probe.declined(),
            1,
            "the store went on to a page the give-back could not open: a fault loop at {at:#x}"
        );
        // SAFETY: the store the probe's open let through.
        assert_eq!(unsafe { (at as *const u32).read() }, 0x3333_3333);
        assert!(writable(at), "and the probe made the page writable, once");
        let record = terminal_in_test().expect("the refusal left a terminal record");
        assert_eq!(record.gate, Gate::Tail, "the fallback's refusal falls through to the tail");
        assert_eq!(
            (record.offlock, record.fallback),
            (GiveBack::None, GiveBack::Refused),
            "the fallback alone refused: the two post-loop sites cannot be swapped"
        );
        drop(probe);
    }

    /// The off-lock rescue's give-back, refused, must not leave the block with
    /// nothing of the guards': the bit goes with the attempt whether it came
    /// back or not ([`writable_one`]), the page stays read-only, and no shard
    /// entry is made — so without a record the store after it is declined with
    /// no evidence, and every store after that is declined the same way.
    ///
    /// The state the rescue is given is the one it is for: the `PROTECTED` bit
    /// of a protection asked for with the shard's lock given back
    /// ([`apply_runs`]), its shard entry gone before the give-back. That is the
    /// state `title_memory_changed` recovers from and keeps a refusal record
    /// for ("a refused regroup can drop the shard entry before
    /// `unguard_blocks` gives the block back; `Held::drop` has a similar
    /// interval"), and the rescue is the same state seen by a fault.
    ///
    /// [`window_left_read_only`] cannot be the base of this test: its refused
    /// give-back has already taken the bit out of `PROTECTED` and left a
    /// `desynced` record, so a write at its block is the fallback's open and
    /// never this branch's.
    #[test]
    fn a_refused_give_back_in_the_off_lock_branch_records_the_block() {
        if !protect_off_lock() {
            eprintln!("VICTORY_PROTECT_OFFLOCK is 0: the rescue this test is about is not reached");
            return;
        }
        let _seams = seams::armed();
        // (The bit is a real plan's — [`guard`] claims the block and asks for
        // its protection with the lock given back — and the entry is dropped
        // as the production drop of one does, before its give-back:
        // [`unguard_blocks`] and [`Held`]'s end.)
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        let at = view + 16;
        assert!(guard(view, view + BLOCK).is_some(), "a view");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "clean, so nothing to plan");
        assert!(PROTECTED.all(block, block + 1), "the bit of the plan's protection");
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
            g.clean.remove(block);
        }
        // (The premises, before the store: a test that failed to reach the
        // rescue's state must say so here and not at the assertion below.)
        let (bit, entry, recorded) = (
            PROTECTED.all(block, block + 1),
            guarded(block, |g| g.protected.contains(block)),
            guarded(block, |g| g.desynced.contains(&block)),
        );
        assert!(bit, "the premise: no bit of ours for the rescue to take away");
        assert!(!entry, "the premise: a shard entry, so the guarded path is what would take the store");
        assert!(!recorded, "the premise: a record the fallback would take the store by");
        assert_eq!(
            protection_of(at),
            PAGE_READONLY,
            "the premise: the block is not read-only, so the store does not fault"
        );
        // (Only the rescue can take this bit: with it set the fallback's branch
        // does not run (`!PROTECTED.any`), and no other give-back is asked for
        // a block with no entry. A give-back that never comes back is the state
        // every other refused one is recorded for.)
        seams::arm_failed_give_back_always(block);
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view; the rescue gives the block back and the probe opens
        // the page if the handler declines the store.
        unsafe { (at as *mut u32).write(0x7405_0001) };
        let declined = probe.declined();
        drop(probe);
        let (bit_left, entry, recorded) = (
            PROTECTED.all(block, block + 1),
            guarded(block, |g| g.protected.contains(block)),
            guarded(block, |g| g.desynced.contains(&block)),
        );
        assert!(
            !bit_left,
            "the bit did not go with a give-back attempt: the rescue is not the branch the store met"
        );
        assert!(!entry, "the rescue left a shard entry for a block it could not give back");
        // (Not `writable(at)` as the whole of the taken arm: the probe opens the
        // page itself once the guards decline, which is what lets the test
        // report instead of dying on the store. A store that was not declined
        // is one the rescue resumed, and it resumes only on a give-back that
        // came back.)
        assert!(
            declined == 0 || recorded,
            "the rescue's give-back at {at:#x} was refused and the block was left with neither its write access nor \
             a `desynced` record: the store was declined, and so is every store after it, with nothing to know it by"
        );
        if declined == 0 {
            assert!(writable(at), "the rescue resumed the store onto a page it did not give back");
        }
    }

    /// The same state with nothing refusing its give-back: the rescue opens the
    /// block, the store goes on, and no refusal record is left — the record is
    /// for a block left read-only, and a block that is writable again has
    /// nothing for the fallback to take.
    #[test]
    fn the_off_lock_branch_opening_a_block_leaves_no_record_behind() {
        if !protect_off_lock() {
            eprintln!("VICTORY_PROTECT_OFFLOCK is 0: the rescue this test is about is not reached");
            return;
        }
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        let at = view + 16;
        assert!(guard(view, view + BLOCK).is_some(), "a view");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "clean, so nothing to plan");
        assert!(PROTECTED.all(block, block + 1), "the bit of the plan's protection");
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
            g.clean.remove(block);
        }
        assert!(!guarded(block, |g| g.protected.contains(block)), "the premise: no shard entry");
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: the block is read-only");
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the rescue's give-back.
        unsafe { (at as *mut u32).write(0x7405_0002) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(declined, 0, "the rescue declined a block whose give-back came back");
        // SAFETY: the store the rescue let through.
        assert_eq!(unsafe { (at as *const u32).read() }, 0x7405_0002);
        assert!(writable(at), "opened");
        let (bit, entry, recorded) = (
            PROTECTED.all(block, block + 1),
            guarded(block, |g| g.protected.contains(block)),
            guarded(block, |g| g.desynced.contains(&block)),
        );
        assert!(!bit && !entry, "a bit or a shard entry left after a give-back that came back");
        assert!(!recorded, "a refusal record left for a block that is writable again");
    }

    /// The un-guard's give-back, refused, must not leave the block with nothing
    /// of the guards' either: [`unguard_blocks`] strips `protected`, `clean` and
    /// `PUBLISHED`, asks Windows for the write access of the group and throws
    /// its answer away, so a refusal leaves a block that is read-only,
    /// entry-less, bit-less and record-less — nothing for `on_write`'s fallback
    /// to know it by, and every store after it declined the same silent way.
    ///
    /// The un-guard is reached the way the runtime reaches it: the block is
    /// guarded by the plan, and the section's bytes are shown at a view the
    /// guards hold, so [`views_mapped`] — what
    /// [`crate::inplace::title_memory_view`] calls for a view of those bytes —
    /// gives every guarded block of them back. Nothing of the state is put
    /// there by hand; only the give-back is made to fail
    /// ([`seams::arm_failed_give_back_always`], whose refusal performs the
    /// state change a failing `VirtualProtect` performs — `writable_one`'s
    /// clearing of the bit, 5649).
    #[test]
    fn a_refused_give_back_in_the_unguard_records_the_block() {
        if !view_guard() {
            eprintln!("VICTORY_VIEW_GUARD is 0: the un-guard this test is about is not reached");
            return;
        }
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        let at = view + 16;
        assert!(guard(view, view + BLOCK).is_some(), "a view");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "clean, so nothing to plan");
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: guarded and read-only");
        assert!(
            !guarded(block, |g| g.desynced.contains(&block)),
            "the premise: a record before the un-guard"
        );
        // (The un-guard, as a mapped view of these bytes makes it: every guarded
        // block of them given back, and Windows refusing.)
        seams::arm_failed_give_back_always(block);
        views_mapped(section, 0, BLOCK);
        // (What the refusal left, before the store: the un-guard's three strips
        // are done and the write access did not come back, so the block is
        // read-only and entry-less. The record is the assertion's, not this
        // premise's: a fix makes it, the defect does not.)
        let (entry, clean) = (
            guarded(block, |g| g.protected.contains(block)),
            guarded(block, |g| g.clean.contains(block)),
        );
        assert!(
            !entry && !clean,
            "the premise: the un-guard did not strip what it gives back for"
        );
        assert!(
            !PROTECTED.all(block, block + 1),
            "the premise: PROTECTED survived, so the off-lock rescue could record the refusal instead of the un-guard"
        );
        assert_eq!(
            protection_of(at),
            PAGE_READONLY,
            "the premise: the refused give-back left the block writable, so the store does not fault"
        );
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view; with no entry, no bit and no record the handler has
        // nothing to open it by, and the probe opens the page once it declines.
        unsafe { (at as *mut u32).write(0x3704_0001) };
        let declined = probe.declined();
        drop(probe);
        // (Not `writable(at)` as the whole of the restored arm: the probe opens
        // the page itself once the guards decline, which is what lets the test
        // report instead of dying on the store. A store that was not declined is
        // one the handler gave the write access back for. The record is asked of
        // the fallback's own predicate — exact per-block provenance, nothing of
        // the page left clean or owned — not of the set alone.)
        assert!(
            declined == 0 || guarded(block, |g| desynced_block(g, block)),
            "the un-guard's give-back at {at:#x} was refused and the block was left read-only with no `desynced` \
             provenance the fallback takes a block by: the store was declined, and so is every store after it, \
             with nothing to know it by"
        );
        if declined == 0 {
            assert!(writable(at), "the handler resumed the store onto a page it did not give back");
        }
    }

    /// The same un-guard with nothing refusing its give-back: the block is
    /// writable again when it returns, the store goes on, and no refusal record
    /// is left — the record is for a block a give-back could not open, and a
    /// block that is writable has nothing for the fallback to take.
    #[test]
    fn the_unguard_giving_a_block_back_leaves_no_record_behind() {
        if !view_guard() {
            eprintln!("VICTORY_VIEW_GUARD is 0: the un-guard this test is about is not reached");
            return;
        }
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        let at = view + 16;
        assert!(guard(view, view + BLOCK).is_some(), "a view");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "clean, so nothing to plan");
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: guarded and read-only");
        // (The same un-guard, with Windows answering yes.)
        views_mapped(section, 0, BLOCK);
        assert!(writable(at), "the premise: the un-guard's give-back did not come back");
        let (bit, entry, clean, recorded) = (
            PROTECTED.all(block, block + 1),
            guarded(block, |g| g.protected.contains(block)),
            guarded(block, |g| g.clean.contains(block)),
            guarded(block, |g| g.desynced.contains(&block)),
        );
        assert!(!bit && !entry && !clean, "a bit, an entry or a clean mark left by the un-guard");
        assert!(!recorded, "a refusal record left for a block the give-back opened");
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, writable since the un-guard.
        unsafe { (at as *mut u32).write(0x3704_0002) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(declined, 0, "the un-guard's success left a page the store faulted on");
        // SAFETY: the store the un-guard let through.
        assert_eq!(unsafe { (at as *const u32).read() }, 0x3704_0002);
        assert!(
            !guarded(block, |g| g.desynced.contains(&block)),
            "a refusal record left after a give-back that came back"
        );
    }

    /// A refusal while a mapping change is under way is not a permanent
    /// protection failure: after the handler's open and its all-view repair
    /// both refuse, the mapping-change path gets another try and the store is
    /// resumed rather than declined (the run-71/74 recovery).
    #[test]
    fn a_give_back_refused_during_a_mapping_change_is_recovered() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert_eq!(guard(view, view + BLOCK), Some(vec![view / PAGE]));
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()));
        assert!(guarded(block, |g| g.protected.contains(block)));
        seams::arm_failed_give_back_twice(block);
        // The mapping guard belongs to another thread, as in the title: this
        // thread is a title writer, not the thread making the change.
        let (ready, wait) = std::sync::mpsc::channel();
        let changing = std::thread::spawn(move || {
            let _changing = title_memory_remapping();
            ready.send(()).unwrap();
            // (Long enough that a loaded test host cannot end the mapping
            // window before the handler has looked at it.)
            std::thread::sleep(std::time::Duration::from_millis(500));
        });
        wait.recv().unwrap();
        let probe = DecliningProbe::arm(view, view + BLOCK);
        let at = view + 16;
        // SAFETY: the view, opened by the handler's mapping-change recovery or
        // by the probe if that recovery regresses.
        unsafe { (at as *mut u32).write(0x7174_0001) };
        let declined = probe.declined();
        drop(probe);
        changing.join().unwrap();
        assert_eq!(declined, 0, "the mapping-change refusal was declined instead of recovered");
        assert!(writable(at), "the recovered store's page is writable");
    }

    /// The mapping-change recovery is still an all-view rule. If the written
    /// view came back but its alias's give-back is permanently refused, the
    /// writable fault address is not enough to resume the store.
    #[test]
    fn a_mapping_change_does_not_resume_a_half_open_page() {
        let _seams = seams::armed();
        seams::arm_open_one_view(false);
        let Some((section, one, two)) = two_views_in_different_shards() else {
            eprintln!("guards are one shard's: the page's two views cannot be two calls");
            return;
        };
        let _views = Views::take(section, &[(one, BLOCK), (two, BLOCK)]);
        let (view, other) = (one / BLOCK, two / BLOCK);
        assert!(guard(one, one + BLOCK).is_some());
        assert!(guard(two, two + BLOCK).is_some());
        assert!(guarded(view, |g| g.protected.contains(view)));
        assert!(guarded(other, |g| g.protected.contains(other)));
        seams::arm_failed_give_back_always(other);
        let (ready, wait) = std::sync::mpsc::channel();
        let changing = std::thread::spawn(move || {
            let _changing = title_memory_remapping();
            ready.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        });
        wait.recv().unwrap();
        let probe = DecliningProbe::arm(one, one + BLOCK);
        let at = view * BLOCK + 16;
        // SAFETY: the view, opened by the probe after the guards decline.
        unsafe { (at as *mut u32).write(0x7174_0002) };
        let declined = probe.declined();
        drop(probe);
        changing.join().unwrap();
        assert_eq!(declined, 1, "the writable fault view hid its read-only alias");
        assert!(writable(at), "the probe opened the fault view");
        assert_eq!(protection_of(other * BLOCK), PAGE_READONLY, "the refused alias stayed read-only");
        assert!(guarded(other, |g| g.desynced.contains(&other)), "and kept its recovery record");
    }

    /// A give-back the handler's own open is refused is recorded, and the
    /// store is retried on that record: `open_fault` leaves the block out of
    /// `protected` and `clean`, out of `PROTECTED`, and in `desynced` — not
    /// marked opened, and not counted among those opened (a page still
    /// read-only is no open of ours) — and `on_write`, which has nothing else
    /// to go on, finds it there and opens the page through its fallback once
    /// the give-back comes back. Without the record the store is declined and
    /// the title dies: run76's `write 0x8a1fffe8: read-only`.
    ///
    /// The refusal is [`seams::arm_failed_give_back`], one call's; the state
    /// around it is the one `writable_one` makes of a refused give-back (the
    /// bit cleared with the call, the page read-only still —
    /// [`seams::give_back_fails`] clears it as the call's own failure does).
    #[test]
    fn a_refused_give_back_in_the_handlers_open_is_recorded_and_the_store_retried() {
        const SIZE: usize = BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let block = view / BLOCK;
        // A copy takes the block: read-only by our hand, guarded and clean.
        assert_eq!(guard(view, view + SIZE), Some(vec![view / PAGE]), "the block's page, written");
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written since");
        assert_eq!(protection_of(view), PAGE_READONLY, "read-only by our hand");
        assert!(guarded(block, |g| g.protected.contains(block) && g.clean.contains(block)));
        assert!(PROTECTED.all(block, block + 1), "a bit of ours over it");
        // The title's write: the handler opens the block to let the store
        // through, and the give-back that open needs is refused (a page the
        // host will not give write access back to).
        seams::arm_failed_give_back(block);
        let probe = DecliningProbe::arm(view, view + SIZE);
        let at = view + 16;
        // SAFETY: the view, opened by the handler or by the probe.
        unsafe { (at as *mut u32).write(0x1234_5678) };
        assert_eq!(
            probe.declined(),
            0,
            "the store at {at:#x} was declined: a give-back refused once left nothing to retry it on"
        );
        // (It went on because the guards opened the page on the record the
        // refusal made, not because the probe did: the probe opens nothing
        // when the store is taken.)
        assert!(writable(at), "the store's page is writable, and by the guards' open");
        // (The state, read out of the lock before anything asserts on it: a
        // failing assertion must not poison a shard's lock for the suite.)
        let (protected, clean, bit, recorded, opened) = {
            let g = Guards::lock(shard_of(block));
            (
                g.protected.contains(block),
                g.clean.contains(block),
                PROTECTED.all(block, block + 1),
                g.desynced.contains(&block),
                g.opened.contains_key(&block),
            )
        };
        assert!(!protected, "the block is out of the guards' set");
        assert!(!clean, "and not noted clean");
        assert!(!bit, "and no bit of ours is left over it: the give-back takes it with the call");
        assert!(!recorded, "the fallback opened the page on the record, and took it");
        assert!(opened, "the open the fallback made is the one reported");
        drop(probe);
    }

    /// The same refusal, but over a run of two blocks and through `open` — our
    /// own copy's path, whose open is one `make_writable` for the whole run
    /// (`fault` is `None`). What `make_writable`'s contract leaves is what this
    /// pins: every block of the refused run is out of `protected`, out of
    /// `PROTECTED`, read-only still — and *each* recorded, with none of them
    /// reported opened (`open` answers 0 for the run). The title's write to
    /// either block is then taken on that block's own record.
    #[test]
    fn a_give_back_refused_over_a_run_records_every_block_it_left_read_only() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let (first, second) = (view / BLOCK, view / BLOCK + 1);
        let pages = vec![first * BLOCK / PAGE, second * BLOCK / PAGE];
        assert_eq!(guard(view, view + SIZE), Some(pages), "both blocks' pages, written");
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written since");
        assert!(PROTECTED.all(first, second + 1), "both read-only by our hand");
        // One give-back over the pair, refused: the run `make_writable` asks
        // for is the whole of what the open took.
        seams::arm_failed_give_back(second);
        assert_eq!(open(view, view + SIZE), 0, "nothing of the run was given back: none reported opened");
        let (bits, held, records) = {
            let g = Guards::lock(shard_of(first));
            let held = g.protected.range(first..second + 1).next().is_some();
            let records = (g.desynced.contains(&first), g.desynced.contains(&second));
            (PROTECTED.any(first, second + 1), held, records)
        };
        assert!(!bits, "no bit survives the refused give-back, over the run");
        assert!(!held, "and neither block is in the guards' set");
        assert_eq!(records, (true, true), "every block the run left read-only is recorded");
        let at = second * BLOCK + 16;
        assert_eq!(protection_of(at), PAGE_READONLY, "the pages it refused are read-only still");
        // The title's write to the second block: taken on its record.
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view, opened by the handler or by the probe.
        unsafe { (at as *mut u32).write(0x2345_6789) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(declined, 0, "a write onto a page a refused give-back left read-only was declined");
        assert!(writable(at), "the store's page is writable, and by the guards' open");
        let (first_record, second_record) = {
            let g = Guards::lock(shard_of(first));
            (g.desynced.contains(&first), g.desynced.contains(&second))
        };
        assert!(first_record, "the block no write opened keeps the record the refusal made");
        assert!(!second_record, "the block the fallback opened has given its record up");
    }

    /// Opening a page also opens its aliases when configured, but the count is
    /// the caller's range alone: an alias outside that range is not another
    /// block of the caller's own open.
    #[test]
    fn an_open_counts_its_own_range_not_the_aliases_it_opens_too() {
        let _seams = seams::armed();
        seams::arm_open_one_view(false);
        let (section, one, two) = two_views_of_one_page();
        let _views = Views::take(section, &[(one, 2 * BLOCK), (two, BLOCK)]);
        assert!(guard(one + BLOCK, one + 2 * BLOCK).is_some(), "the range's page");
        assert!(guard(two, two + BLOCK).is_some(), "its alias at another address");
        assert_eq!(
            open(one + BLOCK, one + 2 * BLOCK),
            1,
            "the alias outside the caller's range was counted as a block of the range"
        );
    }

    /// The all-view rule on the handler's own open. A page shown at two
    /// addresses, both views guarded, and a write through one of them: the
    /// open gives each shard's blocks their write access back in its own call
    /// (`VICTORY_OPEN_ONE_VIEW=0`'s way, which the fixture arms), and the call
    /// of the *other* view is refused while the written one's came back. The
    /// store may not go on then — a page writable at one view and read-only at
    /// another is one a copy can take bytes from before a write to it — and
    /// neither view may be left clean or published. Either the write is
    /// declined, or the page is writable at every view when it goes on; a view
    /// left read-only keeps the record its next fault is taken by.
    #[test]
    fn a_two_view_open_is_not_resumed_while_a_views_give_back_is_refused() {
        const SIZE: usize = BLOCK;
        let _seams = seams::armed();
        // (The switch is read once for the process: the fixture arms it, and
        // `seams::Armed` puts it back however the test ends.)
        seams::arm_open_one_view(false);
        let Some((section, one, two)) = two_views_in_different_shards() else {
            // (One shard of guards: no page can be at two shards' addresses,
            // so the rule this test is of cannot be shown.)
            eprintln!("guards are one shard's: the page's two views cannot be two calls");
            return;
        };
        let _views = Views::take(section, &[(one, SIZE), (two, SIZE)]);
        let (view, other) = (one / BLOCK, two / BLOCK);
        // A copy takes the page at both of its addresses: read-only by our
        // hand, guarded, at either view.
        assert!(guard(one, one + SIZE).is_some(), "a view");
        assert!(guard(two, two + SIZE).is_some(), "the page at its other view");
        assert!(guarded(view, |g| g.protected.contains(view)), "the view the write goes through");
        assert!(guarded(other, |g| g.protected.contains(other)), "and the page's other view");
        assert!(PROTECTED.all(view, view + 1), "read-only by our hand, the one written");
        assert!(PROTECTED.all(other, other + 1), "and the other view of its page");
        // The other view's give-back refused, one call (its shard's); the
        // written view's is another shard's and comes back.
        seams::arm_failed_give_back(other);
        let probe = DecliningProbe::arm(one, one + SIZE);
        let at = view * BLOCK + 16;
        // SAFETY: the view, opened by the handler or by the probe.
        unsafe { (at as *mut u32).write(0x5A5A_0001) };
        let declined = probe.declined();
        drop(probe);
        // (The state at both views, out of the locks before anything asserts
        // on it: a failing assertion must not poison a shard's lock.)
        let this_read_only = protection_of(at) == PAGE_READONLY;
        let other_read_only = protection_of(other * BLOCK) == PAGE_READONLY;
        let (this_clean, this_recorded) = guarded(view, |g| (g.clean.contains(view), g.desynced.contains(&view)));
        let (other_clean, other_recorded) = guarded(other, |g| (g.clean.contains(other), g.desynced.contains(&other)));
        let this_published = published(view * BLOCK, (view + 1) * BLOCK);
        let other_published = published(other * BLOCK, (other + 1) * BLOCK);
        assert!(
            declined != 0 || writable(other * BLOCK),
            "the store at {at:#x} went on with the page's other view ({:#x}) not open: one view of \
             the page given back and another left taking it for current (declined={declined}, \
             read-only={other_read_only})",
            other * BLOCK
        );
        assert!(
            !this_read_only || this_recorded,
            "the view the write came through is read-only with no record: the next write there is declined"
        );
        assert!(
            !other_read_only || other_recorded,
            "the page's other view is read-only with no record: the next write through it is declined"
        );
        assert!(!this_clean && !other_clean, "no copy may trust the page, at either view");
        assert!(!this_published && !other_published, "nor answer from the journal there");
    }

    /// One give-back over a run of two blocks that comes back for one of them:
    /// the run's own call refused, then the first block's own taken and the
    /// second's refused ([`seams::arm_partial_give_back`]) — what a run is left
    /// as when Windows refuses one block of it. A group is not a bool: `open`
    /// says one, the block that is writable, and the copy paths go on with what
    /// came back (`read_sparse`, `read_pieces`); the block it did not reach is
    /// read-only still and *recorded*, so its own next fault is the handler's
    /// to take.
    #[test]
    fn a_give_back_that_came_back_for_part_of_a_run_opens_only_what_came_back() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let (first, second) = (view / BLOCK, view / BLOCK + 1);
        assert_eq!(
            guard(view, view + SIZE),
            Some(vec![first * BLOCK / PAGE, second * BLOCK / PAGE]),
            "both blocks' pages, written"
        );
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written since");
        assert!(PROTECTED.all(first, second + 1), "both read-only by our hand");
        // The give-back of the pair, its second block's refused after the
        // first's came back.
        seams::arm_partial_give_back(second);
        assert_eq!(
            open(view, view + SIZE),
            1,
            "the block the give-back came back for, and only it: a group a call came back for in part \
             is not all of it opened, and what is open is what the copy paths go on with"
        );
        assert!(writable(first * BLOCK), "the block that came back is writable");
        assert_eq!(
            protection_of(second * BLOCK),
            PAGE_READONLY,
            "and the block it did not reach, read-only still"
        );
        // (The state, read out of the lock before anything asserts on it: a
        // failing assertion must not poison a shard's lock for the suite.)
        let (bit, clean, recorded, came_back) = {
            let g = Guards::lock(shard_of(second));
            (
                PROTECTED.all(second, second + 1),
                g.clean.contains(second),
                g.desynced.contains(&second),
                g.desynced.contains(&first),
            )
        };
        assert!(!bit, "no bit of ours over the block it did not reach: the give-back takes it with the call");
        assert!(!clean, "and it is not noted clean");
        assert!(!came_back, "the block the give-back came back for is not recorded as one left read-only");
        assert!(
            recorded,
            "the block a run's give-back did not reach ({:#x}) is not recorded: its own next fault is \
             declined, and no copy path is left anything to know it by",
            second * BLOCK
        );
        // The title's write into it: taken on that record, as a single block's
        // refused give-back is.
        let at = second * BLOCK + 16;
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view, opened by the handler or by the probe.
        unsafe { (at as *mut u32).write(0x4D4D_0001) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(
            declined, 0,
            "the write at {at:#x} was declined: the block it faulted on was left read-only with no record"
        );
        assert!(writable(at), "the store's block is writable, and by the guards' open");
        assert!(
            !guarded(second, |g| g.desynced.contains(&second)),
            "the record the fallback opened the block on is not given up"
        );
    }

    /// A non-held alias with no committed title region is gone, not a refused
    /// give-back. This is the teardown case: the census still names the alias,
    /// but the host has already unmapped it.
    #[test]
    fn an_all_view_open_skips_an_alias_with_no_committed_title_region() {
        let _seams = seams::armed();
        let (section, view, other) = two_views_of_one_page();
        let _views = Views::take(section, &[(view, BLOCK), (other, BLOCK)]);
        assert!(guard(view, view + BLOCK).is_some());
        // SAFETY: the other view is this test's mapping. Its census entry is
        // deliberately retained until Views::drop, reproducing teardown.
        assert_ne!(
            unsafe {
                windows_sys::Win32::System::Memory::UnmapViewOfFile(
                    windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS { Value: other as *mut _ },
                )
            },
            0
        );
        assert!(open_every_view(view / BLOCK), "a gone alias blocked the owned view's give-back");
        assert!(writable(view));
    }

    /// A view can be read-only through a protected alias while having no bit,
    /// entry, or alias bookkeeping of its own. The physical-page census must
    /// find that proof. One-view mode opens only the fault view; all-view mode
    /// opens the protected alias too. The in-range fault counts as opened.
    #[test]
    fn a_write_through_an_alias_not_in_the_guard_set_is_opened() {
        let _seams = seams::armed();
        for one in [true, false] {
            seams::arm_open_one_view(one);
            let (section, whole, other) = two_views_of_one_page();
            let _views = Views::take(section, &[(whole, 2 * BLOCK), (other, BLOCK)]);
            // `other` and the second page of `whole` are two addresses of one
            // physical page; the first page is not part of this test.
            let view = whole + BLOCK;
            assert!(guard(other, other + BLOCK).is_some());
            assert!(!writable(view) && !writable(other));
            let block = view / BLOCK;
            for each in [block, other / BLOCK] {
                let mut g = Guards::lock(shard_of(each));
                alias_forgotten(&mut g, each);
            }
            {
                let mut g = Guards::lock(shard_of(block));
                g.protected.remove(block);
                g.clean.remove(block);
                g.desynced.remove(&block);
                PUBLISHED.clear(block);
                PROTECTED.clear(block);
            }
            assert!(crate::inplace::pages_of(view).contains(&other), "the census lost the physical alias");
            assert!(Guards::lock(shard_of(other / BLOCK)).protected.contains(other / BLOCK));
            assert!(!Guards::lock(shard_of(block)).desynced.contains(&block));
            let (opened, noted, _, refused) = open_fault(view, view + 1, Some(block), false, None);
            assert_eq!(opened, 1, "the in-range fault view is counted as opened");
            assert!(!refused, "the give-back was not refused");
            assert!(noted, "the protected alias did not bring the fault view back");
            assert!(writable(view));
            assert!(!Guards::lock(shard_of(block)).desynced.contains(&block));
            if one {
                assert!(Guards::lock(shard_of(other / BLOCK)).protected.contains(other / BLOCK));
            }
            assert_eq!(writable(other), !one, "the configured view mode was not preserved");
        }
    }

    /// A view the all-view open does not hold read-only may be writable at its
    /// base and read-only later in the same block. The base's protection is not
    /// an answer for the whole view: the open must refuse to resume until every
    /// committed region of that view is writable.
    #[test]
    fn an_all_view_open_asks_every_region_of_a_view_it_does_not_hold() {
        use windows_sys::Win32::System::Memory::VirtualProtect;
        let _seams = seams::armed();
        let (section, one, two) = two_views_of_one_page();
        let _views = Views::take(section, &[(one, 2 * BLOCK), (two, BLOCK)]);
        let fault = one / BLOCK + 1;
        let mut old = 0;
        // SAFETY: this test's second view; only its protection changes.
        assert_ne!(
            unsafe { VirtualProtect((two + KERNEL_PAGE) as *const _, BLOCK - KERNEL_PAGE, PAGE_READONLY, &mut old) },
            0,
            "the second view after its first page, read-only"
        );
        assert!(writable(two), "the view's first page is writable");
        assert_eq!(protection_of(two + KERNEL_PAGE), PAGE_READONLY, "a later page is read-only");
        assert!(
            !open_every_view(fault),
            "the open took the other view's writable first page for a writable whole block"
        );
        assert!(writable(two), "the first page's protection was not the bug's casualty");
        assert_eq!(protection_of(two + KERNEL_PAGE), PAGE_READONLY, "nor was the later page opened silently");
    }

    /// A title view and a different owner's section can share one 64 KiB
    /// block. A whole-block give-back must not make the foreign tail writable
    /// on the title page's evidence; the region walk opens only the owned
    /// regions and leaves the foreign tail exactly as it was.
    #[test]
    fn a_region_give_back_refuses_a_foreign_section_view() {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE, MEM_REPLACE_PLACEHOLDER, MapViewOfFile3,
            UnmapViewOfFile2, VirtualFree, VirtualProtect,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        struct Mixed {
            base: usize,
            title: *mut core::ffi::c_void,
            foreign: *mut core::ffi::c_void,
        }
        impl Drop for Mixed {
            fn drop(&mut self) {
                // SAFETY: this test's two views, their two placeholders, and
                // the section handles. Unmapping is harmless if a setup
                // assertion failed before a view was mapped.
                unsafe {
                    for at in [self.base, self.base + KERNEL_PAGE] {
                        UnmapViewOfFile2(GetCurrentProcess(), windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS { Value: at as *mut _ }, MEM_PRESERVE_PLACEHOLDER);
                        VirtualFree(at as *mut _, 0, MEM_RELEASE);
                    }
                    for handle in [self.title, self.foreign] {
                        if !handle.is_null() {
                            CloseHandle(handle);
                        }
                    }
                }
                crate::inplace::views_gone(self.base, BLOCK);
                forget_guard_state(self.base / BLOCK, self.base / BLOCK + 1);
            }
        }
        let _seams = seams::armed();
        let base = placeholder(1);
        let mut mixed = Mixed { base, title: std::ptr::null_mut(), foreign: std::ptr::null_mut() };
        unsafe {
            // SAFETY: two fresh sections and two views in the test's
            // placeholder, split after the first 4 KiB page.
            mixed.title = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, KERNEL_PAGE as u32, std::ptr::null());
            mixed.foreign = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, (BLOCK - KERNEL_PAGE) as u32, std::ptr::null());
            assert!(!mixed.title.is_null() && !mixed.foreign.is_null());
            assert_ne!(VirtualFree((base + KERNEL_PAGE) as *mut _, BLOCK - KERNEL_PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER), 0);
            assert_eq!(
                MapViewOfFile3(mixed.title, GetCurrentProcess(), base as *const _, 0, KERNEL_PAGE, MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE, std::ptr::null_mut(), 0).Value as usize,
                base,
                "the title's first page"
            );
            assert_eq!(
                MapViewOfFile3(mixed.foreign, GetCurrentProcess(), (base + KERNEL_PAGE) as *const _, 0, BLOCK - KERNEL_PAGE, MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE, std::ptr::null_mut(), 0).Value as usize,
                base + KERNEL_PAGE,
                "the foreign section's tail"
            );
        }
        crate::inplace::title_memory_view(base, KERNEL_PAGE, mixed.title as usize, 0);
        assert!(!set_read_only(base / BLOCK, base / BLOCK + 1), "the mixed-owner guard call must fail");
        assert!(!protect_alias(base / BLOCK), "the mixed-owner alias guard call must fail");
        assert!(
            writable(base) && writable(base + KERNEL_PAGE),
            "a refused mixed-owner guard changed one owner's protection"
        );
        let mut old = 0;
        // SAFETY: the two views; only their protection changes. They are two
        // allocations, so each is protected in its own call.
        assert_ne!(unsafe { VirtualProtect(base as *const _, KERNEL_PAGE, PAGE_READONLY, &mut old) }, 0);
        assert_ne!(unsafe { VirtualProtect((base + KERNEL_PAGE) as *const _, BLOCK - KERNEL_PAGE, PAGE_READONLY, &mut old) }, 0);
        assert!(
            writable_one(base / BLOCK),
            "the title-owned region was not given back because a foreign region shares the block"
        );
        assert!(writable(base), "the title-owned first page was given back");
        assert_eq!(
            protection_of(base + KERNEL_PAGE),
            PAGE_READONLY,
            "the foreign section's tail was made writable by the title page's give-back"
        );
        drop(mixed);
    }

    /// The ordinary protected-block give-back asks the region walk once: the
    /// block's first region reaching its end is the whole-block proof, and one
    /// query buys the one `VirtualProtect`. The `PROTECTED` bit is no part of
    /// that proof — it says the block was guarded, not that its protection is
    /// still one region, and a protection split under it must be seen
    /// (`a_split_protection_in_a_protected_block_is_not_made_writable`). The
    /// record-only, cut and externally changed blocks keep the region-wise
    /// path.
    #[test]
    fn an_ordinary_protected_give_back_asks_one_region_query() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(guard(view, view + BLOCK).is_some());
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()));
        assert!(PROTECTED.all(block, block + 1));
        let _ = seams::take_queries();
        assert!(writable_one(block), "the protected view was not given back");
        assert_eq!(
            seams::take_queries(),
            1,
            "the ordinary give-back did not ask the region walk exactly once: one query is the \
             one-region proof, and a whole block made writable on less is a split protection unlocked"
        );
        assert!(writable(view));
    }

    /// A block the guards made read-only in one region, and whose protection
    /// the title splits afterwards (its second 4 KiB page `PAGE_NOACCESS`, a
    /// protection of its own): the give-back may not take the block's first
    /// page's protection for the whole of it. The `PROTECTED` bit says the
    /// block was guarded; it does not say the block is still one protection,
    /// and a whole-block `VirtualProtect(PAGE_READWRITE)` on its word makes
    /// the title's page writable — the region-wise path refuses it, and that
    /// refusal is what this pins.
    #[test]
    fn a_split_protection_in_a_protected_block_is_not_made_writable() {
        use windows_sys::Win32::System::Memory::{PAGE_NOACCESS, VirtualProtect};
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(guard(view, view + BLOCK).is_some(), "the block, read-only by our hand");
        assert!(PROTECTED.all(block, block + 1), "the bit that stands for the block");
        // (The title protects the block's second page itself: one call over
        // that page alone, its protection, not the block's.)
        let mut old = 0;
        assert_ne!(
            unsafe { VirtualProtect((view + KERNEL_PAGE) as *const _, KERNEL_PAGE, PAGE_NOACCESS, &mut old) },
            0,
            "the title's own protection of the block's second page"
        );
        // (The precondition that makes the block's answer ambiguous: two
        // protections in one block, the first ours.)
        assert_eq!(protection_of(view), PAGE_READONLY, "the first page, read-only by our hand");
        assert_eq!(protection_of(view + KERNEL_PAGE), PAGE_NOACCESS, "the second page, the title's");
        let back = writable_one(block);
        assert!(
            !back,
            "the give-back of a block split under it came back \"given back\" on its first page's \
             protection ({:#x} is {:#x} now): the title's own protection of the second page was made \
             writable with it",
            view + KERNEL_PAGE,
            protection_of(view + KERNEL_PAGE)
        );
        assert_eq!(
            protection_of(view + KERNEL_PAGE),
            PAGE_NOACCESS,
            "the title's own protection of the block's second page was made writable by the give-back"
        );
    }

    /// The same split in a run of two guarded blocks, through the production
    /// fault path: one `VirtualProtect` over the whole run on the strength of
    /// its `PROTECTED` bits takes the second block's `PAGE_NOACCESS` tail with
    /// it. The run's call is refused, the block that is ours comes back a block
    /// at a time, and the block left read-only keeps the record its next fault
    /// is taken by.
    #[test]
    fn a_split_protection_in_a_protected_run_is_not_made_writable() {
        use windows_sys::Win32::System::Memory::{PAGE_NOACCESS, VirtualProtect};
        const TWO: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(TWO);
        let _views = Views::take(section, &[(view, TWO)]);
        let (first, second) = (view / BLOCK, view / BLOCK + 1);
        assert!(guard(view, view + TWO).is_some(), "both blocks, read-only by our hand");
        assert!(PROTECTED.all(first, second + 1), "the bits that stand for the run");
        // (The title protects the run's last page itself: the run is no one
        // protection and the second block is two regions.)
        let tail = view + TWO - KERNEL_PAGE;
        let mut old = 0;
        assert_ne!(
            unsafe { VirtualProtect(tail as *const _, KERNEL_PAGE, PAGE_NOACCESS, &mut old) },
            0,
            "the title's own protection of the run's last page"
        );
        assert_eq!(protection_of(view), PAGE_READONLY, "the run's first page, read-only by our hand");
        assert_eq!(protection_of(tail), PAGE_NOACCESS, "its last page, the title's");
        let (opened, _, _, refused) = open_fault(view, view + TWO, Some(second), false, None);
        assert!(
            refused,
            "the give-back over a split run was not refused: one call took both blocks' bits for one \
             protection and made the title's PAGE_NOACCESS page writable ({tail:#x} is {:#x} now)",
            protection_of(tail)
        );
        assert_eq!(
            protection_of(tail),
            PAGE_NOACCESS,
            "the title's own protection of the run's last page was made writable by the run's give-back"
        );
        assert!(
            writable(view),
            "the block that is ours did not come back a block at a time ({opened} opened)"
        );
        assert!(
            guarded(second, |g| g.desynced.contains(&second)),
            "the block the run's give-back did not reach is not recorded ({:#x}): its next fault is declined",
            second * BLOCK
        );
        assert!(
            !guarded(first, |g| g.desynced.contains(&first)),
            "the block the give-back came back for is recorded as one left read-only"
        );
    }

    /// A block at the top of the address space — `0x7fff_ffff_0000`, past the
    /// user range, so one Windows will not describe and the last the guards'
    /// 128 TiB of bits still reach — forgotten however the test ends: no
    /// record, bit or mark of it reaches the next test on the thread.
    struct UnmappedTop(usize);

    impl Drop for UnmappedTop {
        fn drop(&mut self) {
            forget_guard_state(self.0, self.0 + 1);
        }
    }

    /// The region walk's third answer — the query failed, or did not advance —
    /// is not the absent one. A block it could not look at keeps the refusal
    /// record the all-view give-back left, so the next title fault there is the
    /// handler's to take; read as absent, the record is dropped by the mapping
    /// change's own cleanup and that fault is declined.
    #[test]
    fn a_refused_give_back_over_a_walk_that_could_not_answer_keeps_its_record() {
        /// The address space's last 64 KiB block: `0x7fff_ffff_0000`.
        const LAST: usize = 0x7FFF_FFFF;
        let _seams = seams::armed();
        assert!(
            allocation_at(LAST * BLOCK).is_none(),
            "the fixture's premise: {:#x} is an address VirtualQuery cannot answer for",
            LAST * BLOCK
        );
        let _top = UnmappedTop(LAST);
        // (The bit of a block the guards made read-only, and no entry of theirs:
        // the state a refused regroup or a `Held` in its drop interval leaves,
        // which the mapping change's recovery is for.)
        {
            let mut g = Guards::lock(shard_of(LAST));
            g.protected.remove(LAST);
            g.desynced.remove(&LAST);
        }
        PROTECTED.set(LAST);
        assert!(PROTECTED.all(LAST, LAST + 1), "the bit of a block we made read-only");
        // (The runtime's own notification — `title_memory_remapped` reaches
        // this — and its recovery: the give-back is tried, the walk cannot
        // answer for the block, and the record a refused give-back leaves is
        // what the block's own next fault is taken by.)
        title_memory_changed(LAST * BLOCK, BLOCK);
        assert!(
            guarded(LAST, |g| g.desynced.contains(&LAST)),
            "the refusal record at {:#x} was dropped: the region walk's unknown answer was read as an \
             absent block, and the next title fault there is declined",
            LAST * BLOCK
        );
    }

    /// The two facts a region walk gives are not the only states there are: a
    /// walk that could not look must fail closed, where a block with no
    /// committed title region — a repeat's hole, a view the host has unmapped —
    /// is an absent one and no refused give-back. The unknown answer is what an
    /// all-view open reads to admit a store onto memory it could not look at,
    /// and what a mapping change's refusal filter reads to drop a record.
    #[test]
    fn a_region_walk_that_could_not_answer_is_not_an_absent_block() {
        /// The address space's last 64 KiB block: `0x7fff_ffff_0000`.
        const LAST: usize = 0x7FFF_FFFF;
        let _seams = seams::armed();
        let _top = UnmappedTop(LAST);
        assert!(
            allocation_at(LAST * BLOCK).is_none(),
            "the fixture's premise: {:#x} is an address VirtualQuery cannot answer for",
            LAST * BLOCK
        );
        assert!(
            !regions_writable(LAST),
            "a walk that could not answer is no block of writable regions"
        );
        assert!(
            !regions_absent_or_writable(LAST),
            "the walk's unknown answer at {:#x} reads as an absent block: a refusal record there is \
             dropped and an all-view open admits a store onto memory it could not look at",
            LAST * BLOCK
        );
        // (The absent answer a gone view gives stays a success: the walk reaches
        // the end of a block with nothing committed of the title's there.)
        let hole = placeholder(1);
        let absent = hole / BLOCK;
        let answer = regions_absent_or_writable(absent);
        // SAFETY: our placeholder, as `placeholder` reserved it.
        unsafe { VirtualFree(hole as *mut _, 0, MEM_RELEASE) };
        forget_guard_state(absent, absent + 1);
        assert!(
            answer,
            "a block with no committed title region became a refused give-back: a view the host has \
             unmapped is skipped by an all-view open, not declined"
        );
    }

    /// A partial cut whose give-back is refused keeps its recovery record after
    /// the mapping change has finished. The change clears guard state for the
    /// cut range, but must not erase the only provenance for the surviving
    /// read-only pages.
    #[test]
    fn a_cut_whose_give_back_is_refused_keeps_the_record_after_the_change() {
        const CUT: usize = 0x1000;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        let cut = view + 2 * CUT;
        assert_eq!(guard(view, view + BLOCK), Some(vec![view / PAGE]));
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()));
        assert!(guarded(block, |g| g.protected.contains(block)));
        seams::arm_failed_give_back(block);
        {
            let _changing = title_memory_remapping();
            title_memory_cut(view, BLOCK, section, 0, cut, CUT);
        }
        assert_eq!(protection_of(view + BLOCK - CUT), PAGE_READONLY, "the give-back was refused");
        assert!(
            guarded(block, |g| g.desynced.contains(&block)),
            "the mapping change erased the only record of the surviving read-only block"
        );
    }

    /// A block a cut takes in part: `title_memory_cut` for a 4 KiB range inside
    /// one of the two guarded blocks of one view. What stays of it is not the
    /// host's to leave read-only and unowned: the block is given back at every
    /// view of its page (the machinery a write there is opened by,
    /// [`open_every_view`]) — or, where Windows refuses, left read-only *with
    /// the record* its next fault is taken by ([`Guards::desynced`]). The block
    /// the cut never reached keeps its entry and its cleanness — it is the
    /// block, not the range — and a write into the cut block's surviving page
    /// is never resumed onto a page read-only still.
    #[test]
    fn a_block_a_cut_left_read_only_carries_the_record_a_write_there_is_taken_by() {
        const SIZE: usize = 2 * BLOCK;
        const CUT: usize = 0x1000;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let (kept, cut_block) = (view / BLOCK, view / BLOCK + 1);
        let cut = view + BLOCK + 2 * CUT;
        assert_eq!(
            guard(view, view + SIZE),
            Some(vec![view / PAGE, (view + BLOCK) / PAGE]),
            "both blocks' pages, written"
        );
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written since");
        assert!(guarded(cut_block, |g| g.protected.contains(cut_block) && g.clean.contains(cut_block)));
        assert!(guarded(kept, |g| g.protected.contains(kept) && g.clean.contains(kept)));
        // The discriminating precondition: page-aligned *inside* the second
        // block, not at either end, where a block-granular clear would be the
        // whole of it.
        assert_eq!((cut - view) % CUT, 0, "the cut begins on a 4 KiB page");
        assert_ne!((cut - view) % BLOCK, 0, "and inside a block, not at its edge");
        assert!(cut + CUT < view + SIZE, "and ends inside it too");
        // The runtime's own notification, inside the change it makes it in.
        {
            let _changing = title_memory_remapping();
            title_memory_cut(view, SIZE, section, 0, cut, CUT);
        }
        let (protected, clean, bit, recorded, given_back) = {
            let g = Guards::lock(shard_of(cut_block));
            (
                g.protected.contains(cut_block),
                g.clean.contains(cut_block),
                PROTECTED.all(cut_block, cut_block + 1),
                g.desynced.contains(&cut_block),
                writable(cut_block * BLOCK),
            )
        };
        assert!(!protected && !clean, "the notification took the cut block out of the guards' hands");
        assert!(!bit, "and its bit with it");
        assert!(
            given_back || recorded,
            "the block a cut left ({:#x}) is neither writable nor recorded: read-only with no entry, no bit and \
             nothing saying it is the guards' to open — a write there is declined, as run76's was at \
             0x8a1fffe8 (protected={protected}, clean={clean}, bit={bit})",
            cut_block * BLOCK
        );
        // (The block the cut did not reach keeps its entry and its cleanness:
        // the record is the block cut into, not the range.)
        assert!(
            guarded(kept, |g| g.protected.contains(kept) && g.clean.contains(kept)),
            "the block beside the cut lost its guard entry or its cleanness to a cut that never reached it"
        );
        // A page of the cut block that stays, written: opened on the record, or
        // declined — the block is one a part of which the host has unmapped, and
        // a give-back of it as one block may be refused (`read_only_block` asks
        // the whole block). Nothing is resumed onto a page read-only still.
        let at = cut_block * BLOCK + 4 * CUT;
        assert!(at < (cut_block + 1) * BLOCK, "the page written is inside the cut block");
        assert_ne!(at / CUT, cut / CUT, "and not the page the title unmapped");
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view, opened by the handler or by the probe.
        unsafe { (at as *mut u32).write(0x6B6B_0001) };
        let declined = probe.declined();
        drop(probe);
        assert!(
            declined != 0 || writable(at),
            "the write at {at:#x} went on with the cut block ({:#x}) left as it was: no record, no open, a \
             store onto a page that is not writable",
            cut_block * BLOCK
        );
    }

    /// A block the host has *actually* unmapped a view of in part — the shape
    /// the notification of the test above only announces: a view, its whole
    /// mapped into a placeholder, taken away and split, and the two parts the
    /// title keeps mapped again with a hole between them (`xmem`'s cut,
    /// `join_views`/`split`). What stays is read-only by our hand still and
    /// carries the record of an open that could not give it back.
    ///
    /// A block-granular `VirtualProtect` cannot cover that: the hole is not
    /// committed. So the give-back is made a committed region at a time
    /// ([`writable_regions`]) and the record is acted on only where every
    /// region of the block is a view of the title's, read-only
    /// ([`read_only_block`]) — the write is taken, the hole is left a hole, and
    /// a genuine refusal fails closed. Where the host will not take a view away
    /// into a placeholder and split it, the case cannot be built and says so:
    /// nothing here claims a hole was exercised then.
    #[test]
    fn a_block_the_host_has_unmapped_in_part_is_given_back_by_its_regions() {
        use windows_sys::Win32::System::Memory::{
            MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS, MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE,
            MEM_REPLACE_PLACEHOLDER, MEM_RESERVE, MapViewOfFile3, UnmapViewOfFile, UnmapViewOfFile2, VirtualFree,
            VirtualQuery,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        const CUT: usize = 0x1000;
        let _seams = seams::armed();
        let block_view = placeholder(1);
        let section = unsafe {
            // SAFETY: a pagefile section of one block, unmapped into the
            // placeholder.
            let section = windows_sys::Win32::System::Memory::CreateFileMappingW(
                -1isize as _,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                BLOCK as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            assert_eq!(
                MapViewOfFile3(
                    section,
                    GetCurrentProcess(),
                    block_view as *const _,
                    0,
                    BLOCK,
                    MEM_REPLACE_PLACEHOLDER,
                    PAGE_READWRITE,
                    std::ptr::null_mut(),
                    0
                )
                .Value as usize,
                block_view,
                "the block's view, in the placeholder"
            );
            section
        };
        // (What the host does when the title unmaps the view and maps the parts
        // it keeps again: the whole taken away into its placeholder, the
        // placeholder split, and two views of what stays with a hole between.)
        let split = unsafe {
            UnmapViewOfFile2(
                GetCurrentProcess(),
                MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: block_view as *mut _,
                },
                MEM_PRESERVE_PLACEHOLDER,
            ) != 0
                // (The suffix off first, then the hole out of what is left: the
                // three placeholders the parts are mapped into.)
                && VirtualFree((block_view + 4 * CUT) as *mut _, BLOCK - 4 * CUT, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER)
                    != 0
                && VirtualFree((block_view + 2 * CUT) as *mut _, 2 * CUT, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0
        };
        if !split {
            // (This host will not take a view apart: the block with a hole is
            // not built, and nothing here claims it was.)
            eprintln!("a view will not be unmapped in part and split here: the hole is not exercised");
            unsafe {
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: block_view as *mut _,
                });
                VirtualFree(block_view as *mut _, 0, MEM_RELEASE);
                windows_sys::Win32::Foundation::CloseHandle(section);
            }
            forget_guard_state(block_view / BLOCK, (block_view + BLOCK).div_ceil(BLOCK));
            return;
        }
        // (The two parts the title keeps, mapped again: what stays of the block
        // is views of it and the hole between.)
        let parts = unsafe {
            (
                MapViewOfFile3(
                    section,
                    GetCurrentProcess(),
                    block_view as *const _,
                    0,
                    2 * CUT,
                    MEM_REPLACE_PLACEHOLDER,
                    PAGE_READWRITE,
                    std::ptr::null_mut(),
                    0,
                )
                .Value as usize,
                MapViewOfFile3(
                    section,
                    GetCurrentProcess(),
                    (block_view + 4 * CUT) as *const _,
                    (4 * CUT) as u64,
                    BLOCK - 4 * CUT,
                    MEM_REPLACE_PLACEHOLDER,
                    PAGE_READWRITE,
                    std::ptr::null_mut(),
                    0,
                )
                .Value as usize,
            )
        };
        /// (The two views and the hole, unmapped and released however the test
        /// ends.)
        struct Apart {
            section: usize,
            parts: [(usize, usize); 2],
            hole: usize,
        }
        impl Drop for Apart {
            fn drop(&mut self) {
                use windows_sys::Win32::System::Memory::{
                    MEMORY_MAPPED_VIEW_ADDRESS, MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE, UnmapViewOfFile2, VirtualFree,
                };
                // SAFETY: our views (each its own placeholder's) taken away into
                // them and the three placeholders released; the section's last
                // reference.
                unsafe {
                    for (at, _) in self.parts {
                        UnmapViewOfFile2(
                            windows_sys::Win32::System::Threading::GetCurrentProcess(),
                            MEMORY_MAPPED_VIEW_ADDRESS { Value: at as *mut _ },
                            MEM_PRESERVE_PLACEHOLDER,
                        );
                        VirtualFree(at as *mut _, 0, MEM_RELEASE);
                    }
                    VirtualFree(self.hole as *mut _, 0, MEM_RELEASE);
                    windows_sys::Win32::Foundation::CloseHandle(self.section as *mut _);
                }
                crate::inplace::views_gone(self.parts[0].0, BLOCK);
                forget_guard_state(self.parts[0].0 / BLOCK, (self.parts[0].0 + BLOCK).div_ceil(BLOCK));
            }
        }
        let apart = Apart {
            section: section as usize,
            parts: [(parts.0, 2 * CUT), (parts.1, BLOCK - 4 * CUT)],
            hole: block_view + 2 * CUT,
        };
        assert_eq!((apart.parts[0].0, apart.parts[1].0), (block_view, block_view + 4 * CUT), "the two parts");
        // The census knows the surviving title views and their section
        // offsets; the reserved hole between them is not title memory.
        crate::inplace::title_memory_view(block_view, 2 * CUT, section as usize, 0);
        crate::inplace::title_memory_view(block_view + 4 * CUT, BLOCK - 4 * CUT, section as usize, (4 * CUT) as u64);
        let block = block_view / BLOCK;
        // (Read-only by our hand, region at a time: one call over the block
        // would be refused, the hole between the views.)
        for (at, len) in apart.parts {
            let mut old = 0;
            // SAFETY: our views; only their protection changes.
            assert_ne!(
                unsafe { windows_sys::Win32::System::Memory::VirtualProtect(at as *const _, len, PAGE_READONLY, &mut old) },
                0,
                "the part at {at:#x}, read-only"
            );
        }
        // (The record an open leaves where a give-back did not come back.)
        {
            let mut g = Guards::lock(shard_of(block));
            g.desynced.insert(block);
        }
        assert!(
            !PROTECTED.all(block, block + 1),
            "no bit of ours over a block it could not give back"
        );
        let at = block_view + 4 * CUT + 16;
        assert_eq!(protection_of(at), PAGE_READONLY, "read-only by our hand");
        let probe = DecliningProbe::arm(block_view, block_view + BLOCK);
        // SAFETY: the view's page, opened by the handler.
        unsafe { (at as *mut u32).write(0x4848_0001) };
        let declined = probe.declined();
        drop(probe);
        // (The whole block is no longer one region, and the give-back of it was
        // asked for as one: taken a committed region at a time.)
        assert_eq!(
            declined, 0,
            "the write at {at:#x} was declined: the block is two views and a hole, and the give-back was asked \
             for the block"
        );
        assert!(writable(at), "the part written is writable");
        assert!(
            writable(block_view),
            "the block's other part is not writable: the give-back did not cover every region of it"
        );
        // (The hole is left alone: nothing of the title's is there to make
        // writable.)
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: plain data filled in by the query.
        unsafe { VirtualQuery((block_view + 2 * CUT) as *const _, &mut info, size_of_val(&info)) };
        assert_eq!(info.State, MEM_RESERVE, "the hole the host left is committed or gone: {:#x}", block_view + 2 * CUT);
        assert!(
            !guarded(block, |g| g.desynced.contains(&block)),
            "the record the give-back was taken by is not given up"
        );
        drop(apart);
    }

    /// A page shown at two addresses, guarded, noted clean and in the journal at
    /// both, and a cut inside the block of one of them: `title_memory_cut` takes
    /// that block out of the guards' hands — and the page's *other* view cannot
    /// stay clean or published. The bytes a copy there holds are of a page the
    /// title has unmapped a part of, and a write into that part through the
    /// other view lands with no fault at all.
    #[test]
    fn a_cut_inside_a_page_shown_twice_leaves_no_view_of_it_clean() {
        use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, MapViewOfFile};
        const SIZE: usize = 2 * BLOCK;
        const CUT: usize = 0x1000;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let views = std::sync::Arc::new(std::sync::Mutex::new(Views::take(section, &[(view, SIZE)])));
        // A second view of the section's second block, at an address of the
        // OS's choosing: the page the cut is made in, shown twice.
        // SAFETY: another view of the section; the `Views` of this test unmaps
        // it.
        let two = unsafe { MapViewOfFile(section as *mut _, FILE_MAP_WRITE, 0, BLOCK as u32, BLOCK).Value as usize };
        assert_ne!(two, 0, "a second view");
        forget_test_range(two, BLOCK);
        views.lock().unwrap_or_else(|e| e.into_inner()).views.push((two, BLOCK));
        // (Both views told to the census again: the late address's forget takes
        // the entry of whichever view it overlapped.)
        crate::inplace::views_gone(view, SIZE);
        crate::inplace::title_memory_view(view, SIZE, section, 0);
        crate::inplace::title_memory_view(two, BLOCK, section, BLOCK as u64);
        let other = two / BLOCK;
        // The other view's own asking: read-only by the guards' hand, clean, and
        // its page in the journal — a copy of it is current there.
        assert!(guard(two, two + BLOCK).is_some(), "the page, at its other view");
        assert!(
            guarded(other, |g| g.protected.contains(other) && g.clean.contains(other)),
            "read-only by our hand, and clean"
        );
        publish(&[other]);
        assert!(PUBLISHED.any(other, other + 1), "and its page is in the journal");
        // The whole view taken with it (the page's other view is covered by the
        // asking above), and the cut inside that page's block.
        assert!(guard(view, view + SIZE).is_some(), "a view");
        let cut_block = view / BLOCK + 1;
        let cut = view + BLOCK + 2 * CUT;
        assert_eq!(cut_block, cut / BLOCK, "the cut is inside the second block");
        assert_eq!((cut - view) % CUT, 0, "on a 4 KiB page");
        assert_ne!((cut - view) % BLOCK, 0, "and inside the block, not at its edge");
        {
            let _changing = title_memory_remapping();
            title_memory_cut(view, SIZE, section, 0, cut, CUT);
        }
        let (protected, clean, bit) = {
            let g = Guards::lock(shard_of(cut_block));
            (
                g.protected.contains(cut_block),
                g.clean.contains(cut_block),
                PROTECTED.all(cut_block, cut_block + 1),
            )
        };
        assert!(!protected && !clean && !bit, "the cut block is out of the guards' hands");
        // The page's other view is not left trusting it.
        let (other_clean, other_published) = (
            guarded(other, |g| g.clean.contains(other)),
            PUBLISHED.any(other, other + 1),
        );
        assert!(
            !other_clean,
            "the page was unmapped in part at {cut:#x} and its other view ({:#x}) is still noted clean: a \
             copy keeps the bytes from before the unmapping, and a write into it through that view lands \
             with no fault",
            other * BLOCK
        );
        assert!(
            !other_published,
            "and the journal still answers for that view ({:#x}): the same write, one asking later",
            other * BLOCK
        );
    }

    /// A block is only partly what the runtime takes away: `title_memory_cut`
    /// for a 4 KiB range inside a guarded 64 KiB block (`xmem::unmap`'s cut, a
    /// view the title unmaps in part, `xmem.rs` `unmap`). The notification is
    /// block-granular — `title_memory_unmapping` clears *whole* blocks
    /// overlapping the range and gives no write access back, its protection
    /// being the host's unmapping to take — so where the range does not cover
    /// the block, the part that stays is left `PAGE_READONLY`, out of the sets
    /// and out of `PROTECTED`: read-only with no ownership, the one state
    /// `on_write` declines. (xmem's own `PAGE` is [`BLOCK`], so this is the
    /// range a cut of a view unmapped *in part* makes: the view's ends are
    /// block-aligned, the range the title gave up need not be.)
    ///
    /// **The invariant**: the part that stays must be writable, or the block
    /// must keep exact provenance for the handler — never read-only with
    /// nothing to know it by. (It was RED before `title_memory_unmapping`
    /// gave a partly covered block's pages their write access back.)
    #[test]
    fn a_cut_inside_a_guarded_block_leaves_no_read_only_half_unowned() {
        const SIZE: usize = BLOCK;
        const CUT: usize = 0x1000;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let block = view / BLOCK;
        let cut = view + 2 * CUT;
        assert_eq!(guard(view, view + SIZE), Some(vec![view / PAGE]), "the block's page, written");
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written since");
        // The discriminating precondition: the block is the guards', clean and
        // read-only, and the cut is page-aligned *inside* it — not at either
        // end, where a block-granular clear would be the whole of it.
        assert!(guarded(block, |g| g.protected.contains(block) && g.clean.contains(block)));
        assert!(PROTECTED.all(block, block + 1), "a bit of ours over it");
        assert_eq!((cut - view) % CUT, 0, "the cut begins on a 4 KiB page");
        assert_ne!((cut - view) % BLOCK, 0, "and inside the block, not at its edge");
        assert!(cut + CUT <= view + SIZE, "the cut ends inside the block too");
        // The runtime's own notification, inside the change it makes it in.
        {
            let _changing = title_memory_remapping();
            title_memory_cut(view, SIZE, section, 0, cut, CUT);
        }
        // What the notification left: the whole block out of the guards' hands
        // and nothing recorded of it — and the pages as we made them (the
        // unmapping and remapping of the parts is the host's to make).
        let (protected, clean, bit, recorded) = {
            let g = Guards::lock(shard_of(block));
            (
                g.protected.contains(block),
                g.clean.contains(block),
                PROTECTED.all(block, block + 1),
                g.desynced.contains(&block),
            )
        };
        assert!(!protected && !clean, "the notification took the block out of the guards' hands");
        assert!(!bit, "and its bit with it");
        assert!(!recorded, "a successful give-back must not leave a refusal record");
        let surviving = view + SIZE - CUT;
        let protection = protection_of(surviving);
        assert_ne!(protection, PAGE_READONLY, "the successful give-back left the surviving page read-only");
        assert!(
            protection != PAGE_READONLY || recorded,
            "a cut inside block {block:#x} left the page that stays ({surviving:#x}) read-only \
             ({protection:#x}) with no guard entry, no bit and no record (protected={protected}, \
             clean={clean}, bit={bit}): a title write there is declined, as run76's was at 0x8a1fffe8"
        );
    }

    /// Whether any of `calls`' spans covers a block of `[first, last)`.
    fn calls_over(calls: &[(usize, usize)], first: usize, last: usize) -> bool {
        calls.iter().any(|&(from, to)| from < last && first < to)
    }

    /// A view guarded again: the blocks a frame wrote are protected one call
    /// each while the coalescing is off, and in one call over the view's run
    /// of blocks when it is on — the blocks between them are read-only by our
    /// hand already, so a span across them changes no protection of theirs
    /// (`VICTORY_PROTECT_COALESCE`).
    ///
    /// Measured on a view of 64 blocks with every eighth block written and
    /// the last: 9 calls over 9 blocks without the coalescing. With it, the
    /// last two pieces join into one 8-block span (the total-span cap), while
    /// the earlier equally spaced pieces stay separate. (The record of the
    /// calls is the thread's; the suite runs one test at a time,
    /// `--test-threads=1`.)
    ///
    /// `VICTORY_PROTECT_COALESCE=0` asks Windows piece by piece, as before:
    /// one call a run, and the runs are one block each here.
    #[test]
    fn a_view_guarded_again_is_protected_in_as_few_calls_as_its_runs() {
        const BLOCKS: usize = 64;
        // The first block, and every eighth, and the last.
        let written: Vec<usize> = (0..BLOCKS - 1).step_by(8).chain([BLOCKS - 1]).collect();
        let (section, view) = one_view_one_shard(BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BLOCKS * BLOCK)]);
        let first = view / BLOCK;
        assert_eq!(
            guard(view, view + BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(BLOCKS * BLOCK / PAGE),
            "a copy of the whole view"
        );
        assert_eq!(guard(view, view + BLOCKS * BLOCK), Some(Vec::new()), "nothing written since");
        for &k in &written {
            // SAFETY: the view, opened by the guard's handler.
            unsafe { ((view + k * BLOCK + 8) as *mut u8).write(1) }
        }
        let _ = seams::take_calls();
        let again = guard(view, view + BLOCKS * BLOCK).unwrap_or_default();
        let calls = seams::take_calls();
        assert_eq!(again.len(), written.len(), "the blocks written, page for page");
        if protect_coalesce() {
            let expected: Vec<(usize, usize)> = written
                .iter()
                .take(written.len() - 2)
                .map(|&k| (first + k, first + k + 1))
                .chain([(first + BLOCKS - 8, first + BLOCKS)])
                .collect();
            assert_eq!(calls, expected, "only the last pair fits the 8-block total-span cap");
        } else {
            assert_eq!(
                calls.len(),
                written.len(),
                "one call a run, as before (VICTORY_PROTECT_COALESCE=0): {calls:#x?}"
            );
        }
    }

    /// A call's span is claimed whole — every block of it, the gaps a merge
    /// passed over included — before the shard's lock is given back, so that
    /// the one-call-per-block argument `IN_FLIGHT` rests on holds over a
    /// merged span too: a second asking that comes at a gap while the call is
    /// in flight finds it claimed (`Guards::protecting`) and leaves it to the
    /// one whose call is over it.
    ///
    /// Without the claim a gap a title's write opened inside the window (out
    /// of `protected`, out of `clean`) is a block of the second asking's plan:
    /// two calls are over one block at once, the second asking's clear of
    /// `IN_FLIGHT` is what stands, and a write after it — the same window,
    /// still before the first call — is recorded nowhere. The first call
    /// lands, makes the block read-only with no bit and no entry, and the
    /// write after it is the handler's to decline: the run70/75 crash, with
    /// no switch to turn off. (Only a whole span claimed, before the lock is
    /// given back, keeps the argument the fallback was verified on; a count
    /// of claims would be the other way.)
    #[test]
    fn a_merged_calls_span_is_claimed_whole_and_left_to_it() {
        const SIZE: usize = 2 * BLOCK;
        #[derive(Default)]
        struct Seen {
            /// (block, claimed in `protecting`) for every block of the span.
            claims: Vec<(usize, bool)>,
            /// The calls the second asking made inside the window.
            second: Vec<(usize, usize)>,
            /// Whether it ran at all.
            asked: bool,
        }
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let (piece, gap) = (view / BLOCK, view / BLOCK + 1);
        assert!(guard(view, view + SIZE).is_some(), "a view");
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // The piece written, so it is the plan's; the gap clean, so it is not
        // — the block a widened call passes over.
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        assert!(guarded(gap, |g| g.clean.contains(gap)), "clean, so no plan of its own");
        seams::arm_widened_call(gap);
        // What is seen from inside the window, recorded there and asserted
        // after it (a failing assertion must not unwind through the path the
        // asking is on).
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Seen::default()));
        let inside = seen.clone();
        seams::arm_in_window(move |from, to| {
            let claims: Vec<(usize, bool)> = (from..to)
                .map(|block| {
                    let held = Guards::lock(shard_of(block)).protecting.contains_key(&block);
                    (block, held)
                })
                .collect();
            let _ = seams::take_calls();
            // A second asking over the same view, inside the window: the gap
            // is what it protects if the first asking has not claimed it.
            let asked = guard(view, view + SIZE).is_some();
            let second = seams::take_calls();
            // The title's write to the gap, after the second asking and
            // before the call: the state the window's record is for. A
            // second asking that called over the gap has cleared the mark
            // the first asking set, so this open is recorded nowhere.
            // SAFETY: the view, opened by the guard's handler.
            unsafe { ((gap * BLOCK + 16) as *mut u32).write(0x5EED_0002) };
            let mut seen = inside.lock().unwrap_or_else(|e| e.into_inner());
            seen.claims = claims;
            seen.second = second;
            seen.asked = asked;
        });
        assert!(guard(view, view + SIZE).is_some(), "a view");
        let seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        assert!(seen.asked, "the second asking inside the window ran");
        // The span is the piece and the gap it was widened over.
        assert_eq!(seen.claims.first().map(|&(block, _)| block), Some(piece), "the span's first block");
        assert_eq!(seen.claims.last().map(|&(block, _)| block), Some(gap), "the span's last block");
        let unclaimed: Vec<usize> = seen
            .claims
            .iter()
            .filter(|(_, held)| !held)
            .map(|&(block, _)| block)
            .collect();
        assert!(
            unclaimed.is_empty(),
            "the call over {piece:#x}..={gap:#x} left blocks {unclaimed:#x?} unclaimed while it was in flight: \
             a second asking protects one of them, and the first asking's note is the one that lands"
        );
        assert!(
            !calls_over(&seen.second, gap, gap + 1),
            "the second asking made a call over the gap {gap:#x} while the first's span was in flight: {:#x?}",
            seen.second
        );
        // And what the asking leaves: nothing of the span read-only with
        // nothing of ours saying so (the write after it would be the
        // handler's to decline), no claim or in-flight bit left behind.
        for block in [piece, gap] {
            let (protected, clean, recorded, claimed) = {
                let g = Guards::lock(shard_of(block));
                (
                    g.protected.contains(block),
                    g.clean.contains(block),
                    g.desynced.contains(&block),
                    g.protecting.contains_key(&block),
                )
            };
            assert!(!claimed, "a claim left behind at {block:#x}");
            assert!(
                writable(block * BLOCK) || PROTECTED.all(block, block + 1) || protected || clean || recorded,
                "block {block:#x} is read-only with nothing of ours saying so: the write after it is declined"
            );
        }
        assert!(
            !IN_FLIGHT.any(piece, gap + 1),
            "a block of the span is still marked in flight"
        );
    }

    /// A merged call never crosses a block the title shows at another address.
    /// A span over one is a page made read-only without the step that covers
    /// its other views ([`cover_here`], [`ViewsStep`]) and noted clean at one
    /// view alone; the desync it can leave is one the handler declines
    /// (`a_desync_on_a_page_shown_twice_is_declined`) — an access violation in
    /// a run, not a repair. So the gaps a merge may take are selected with the
    /// aliases checked (`g.aliased`, `elsewhere`) there where the span is
    /// claimed, under the shard's lock.
    ///
    /// (The span is the one `seams::arm_widened_call` asks for — the merge's
    /// stand-in until the re-land makes the asking itself; the assertion is
    /// the same then, and the seam's blind widening is not what may survive
    /// as the merge.)
    #[test]
    fn a_merged_call_does_not_cross_a_block_shown_at_another_view() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        // (The piece and the gap are one region's — one asking's plan, which a
        // plain two-block view does not promise: the pair is chosen inside the
        // view instead, [`two_views_of_one_page_one_region`]. Both views are
        // plain, so the gap is one page at two addresses.)
        let (_views, one, two) = two_views_of_one_page_one_region();
        let (piece, gap) = (one / BLOCK, one / BLOCK + 1);
        assert!(guard(one, one + SIZE).is_some(), "a view");
        assert!(guard(two, two + BLOCK).is_some(), "the page at its other view");
        // The block shown once written: the plan's piece. The gap is the page
        // shown twice, read-only under the lock (`class 2`), and the block a
        // blind merge would span.
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((one + 16) as *mut u32).write(0x1111_1111) };
        seams::arm_widened_call(gap);
        let _ = seams::take_calls();
        assert!(guard(one, one + SIZE).is_some(), "a view");
        let calls = seams::take_calls();
        assert!(
            calls_over(&calls, piece, piece + 1),
            "the piece's own call was made: {calls:#x?}"
        );
        let crossed: Vec<(usize, usize)> = calls
            .iter()
            .copied()
            .filter(|&(from, to)| {
                (from..to).any(|block| {
                    guarded(block, |g| g.aliased.contains(block))
                        || !elsewhere(block * BLOCK, BLOCK).is_empty()
                })
            })
            .collect();
        assert!(
            crossed.is_empty(),
            "a call's span crossed a block the title shows at another address: {crossed:#x?}"
        );
    }

    /// A merge's span is split by a block the title shows at another address,
    /// wherever in the run it lies: a 4 MiB view written every eighth block,
    /// with the page of the block between the first two of them shown twice.
    /// The pieces on either side of it are calls of their own — the block is
    /// not crossed, and not passed over.
    #[test]
    fn a_merged_call_is_split_by_a_block_shown_at_another_view() {
        const BLOCKS: usize = 64;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BLOCKS * BLOCK)]);
        let first = view / BLOCK;
        // The page of block 4 — between the pieces at 0 and 8 — shown at
        // another address: the guards' own record of it, as [`cover_here`]
        // leaves one ([`alias_noted`]).
        let twice = first + 4;
        let written: Vec<usize> = (0..BLOCKS - 1).step_by(8).chain([BLOCKS - 1]).collect();
        assert_eq!(
            guard(view, view + BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(BLOCKS * BLOCK / PAGE),
            "a copy of the whole view"
        );
        assert_eq!(guard(view, view + BLOCKS * BLOCK), Some(Vec::new()), "nothing written yet");
        aliased_insert(twice);
        assert!(guarded(twice, |g| g.aliased.contains(twice)), "the guards' record of it");
        for &k in &written {
            // SAFETY: the view, opened by the guard's handler.
            unsafe { ((view + k * BLOCK + 8) as *mut u8).write(1) }
        }
        let _ = seams::take_calls();
        assert!(guard(view, view + BLOCKS * BLOCK).is_some(), "a view");
        let calls = seams::take_calls();
        assert!(
            !calls_over(&calls, twice, twice + 1),
            "a call's span crossed the block shown at another address, {twice:#x}: {calls:#x?}"
        );
        // (Split there: the piece before it, and the pieces after it joined.)
        assert!(
            calls.len() >= 2,
            "the asking was one call over the block shown twice: {calls:#x?}"
        );
        assert!(calls_over(&calls, first, first + 1), "the first piece's own call: {calls:#x?}");
        assert!(calls_over(&calls, first + 8, first + 64), "and the rest: {calls:#x?}");
    }

    /// A desync on a page the title shows at two addresses: the handler opens
    /// every view of the page in one [`ViewsStep`] — or a run takes an access
    /// violation. One view opened and the page's other copies left trusting it
    /// is the lost-write shape; one view opened and the other left read-only
    /// and every copy of it taken for current is the crash (run70/75's shape,
    /// at a second address).
    ///
    /// The selection a merge's gaps are made with refuses a block whose page
    /// the title shows at another address
    /// (`a_merged_call_does_not_cross_a_block_shown_at_another_view`), so what
    /// this drives is the view the title maps *after* the plan — inside the
    /// call's window or after it, which no selection can see: the block is left
    /// read-only and recorded by the call (its give-back refused), a second
    /// view of its page is mapped, and taken read-only by the guards' own step
    /// for a page shown elsewhere ([`protect_alias`], what [`cover_here`] uses).
    /// The write after it is opened at both views, or declined.
    #[test]
    fn a_desync_on_a_page_shown_twice_is_opened_at_every_view() {
        use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, MapViewOfFile};
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let gap = view / BLOCK + 1;
        // The section's second view is mapped below; the `Views` owns both from
        // the start, so the teardown unmaps what was mapped and nothing else.
        let views = std::sync::Arc::new(std::sync::Mutex::new(Views::take(section, &[(view, SIZE)])));
        assert_eq!(
            guard(view, view + SIZE).map(|pages| pages.len()),
            Some(SIZE / PAGE),
            "a copy of the whole view"
        );
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // The first block written: the plan's piece. The second is clean, and
        // is the block the call's span passes over.
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        seams::arm_widened_call(gap);
        seams::arm_interleaved_write(gap * BLOCK + 16);
        // (The call's give-back of the block refused — armed inside the window,
        // after the open gave it back its access — so the block is the
        // handler's only if the call leaves it read-only with the open
        // recorded.)
        seams::arm_in_window(move |_, _| seams::arm_failed_give_back(gap));
        assert!(guard(view, view + SIZE).is_some(), "a view");
        // The window's state on the block: read-only again, no bit of ours, not
        // the guards', and the open that raced the call recorded.
        assert_eq!(protection_of(gap * BLOCK), PAGE_READONLY, "read-only again");
        assert!(!PROTECTED.all(gap, gap + 1), "no bit of ours");
        let (protected, clean, recorded) = {
            let g = Guards::lock(shard_of(gap));
            (g.protected.contains(gap), g.clean.contains(gap), g.desynced.contains(&gap))
        };
        assert!(!protected && !clean, "not the guards'");
        assert!(recorded, "the open that raced the call was recorded");
        assert!(elsewhere(gap * BLOCK, BLOCK).is_empty(), "one view of the page, so far");
        // A second view of the page, mapped after the plan: the case no
        // selection can see, and the one the handler's step is for.
        // SAFETY: another view of the section, of its second block; the
        // `Views` of this test unmaps it.
        let two = unsafe { MapViewOfFile(section as *mut _, FILE_MAP_WRITE, 0, BLOCK as u32, BLOCK).Value as usize };
        assert_ne!(two, 0, "a second view");
        forget_test_range(two, BLOCK);
        views.lock().unwrap_or_else(|e| e.into_inner()).views.push((two, BLOCK));
        // (The census is told of both again: `forget_test_range` of the new
        // address forgot whatever view overlapped it, which is this one's when
        // it lies below it — and the address is the OS's to choose.)
        crate::inplace::views_gone(view, SIZE);
        crate::inplace::title_memory_view(view, SIZE, section, 0);
        crate::inplace::title_memory_view(two, BLOCK, section, BLOCK as u64);
        let other = two / BLOCK;
        assert!(!elsewhere(gap * BLOCK, BLOCK).is_empty(), "the page is shown twice");
        assert!(protect_alias(other), "the other view, read-only by our hand");
        // The write: every view of the page opened, or a decline.
        let probe = DecliningProbe::arm(view, view + SIZE);
        let at = gap * BLOCK + 16;
        // SAFETY: the view, opened by the handler or by the probe.
        unsafe { (at as *mut u32).write(0x2222_2222) };
        let declined = probe.declined();
        // SAFETY: the store, if it was let through.
        let landed = unsafe { (at as *const u32).read() };
        drop(probe);
        assert_eq!(
            declined, 0,
            "the write at {at:#x} was declined: a page shown twice, one view opened, the other left taking it for current"
        );
        assert_eq!(landed, 0x2222_2222, "the store at {at:#x} is there");
        // Every view of the page is writable, and none of them clean.
        assert!(writable(gap * BLOCK), "this view, writable");
        assert!(writable(other * BLOCK), "and the one the title mapped after the plan");
        assert!(!guarded(gap, |g| g.clean.contains(gap)), "no copy may trust the page");
        assert!(!guarded(other, |g| g.clean.contains(other)), "at either view");
    }

    /// A block a call's span passed over, opened by a title's write inside the
    /// window: the call lands, the block is off `protected` and `clean`, and
    /// its ownership is the plan's — the give-back, writable and nothing
    /// recorded — not left read-only to the handler's fallback.
    ///
    /// The other way is coherent too (read-only with `desynced` recorded, the
    /// fallback's to open, what a give-back Windows refuses leaves), and this
    /// is the one chosen: a gap a merge passed over is a block of the call's
    /// span (`a_merged_calls_span_is_claimed_whole_and_left_to_it`), and every
    /// other block of a call that fails to land is given back. One rule for
    /// the span, not two. A give-back that fails leaves the fallback's state,
    /// which `a_failed_give_back_declines_instead_of_faulting_again` covers.
    #[test]
    fn a_block_a_call_passed_over_is_given_back_writable() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let (piece, gap) = (view / BLOCK, view / BLOCK + 1);
        assert!(guard(view, view + SIZE).is_some(), "a view");
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        seams::arm_widened_call(gap);
        seams::arm_interleaved_write(gap * BLOCK + 16);
        assert!(guard(view, view + SIZE).is_some(), "a view");
        // Its ownership, from the state and from the store: writable, nothing
        // of ours recorded, and a write taken by the store alone.
        let (protected, clean, recorded, claimed) = {
            let g = Guards::lock(shard_of(gap));
            (
                g.protected.contains(gap),
                g.clean.contains(gap),
                g.desynced.contains(&gap),
                g.protecting.contains_key(&gap),
            )
        };
        assert!(
            writable(gap * BLOCK),
            "the block the span passed over is left read-only ({:#x}): the fallback's, not the give-back's \
             (piece {piece:#x}, protected {protected}, clean {clean}, recorded {recorded})",
            protection_of(gap * BLOCK)
        );
        assert!(!PROTECTED.all(gap, gap + 1), "no bit of ours left");
        assert!(!recorded, "nothing of an open left to the fallback: it is writable");
        assert!(!protected && !clean && !claimed, "nothing of the guards' left of it");
        let probe = DecliningProbe::arm(view, view + SIZE);
        let at = gap * BLOCK + 48;
        // SAFETY: the view, writable, and opened by the probe if it is not.
        unsafe { (at as *mut u32).write(0x3333_3333) };
        assert_eq!(probe.declined(), 0, "the write at {at:#x} was declined");
        // SAFETY: as above.
        assert_eq!(unsafe { (at as *const u32).read() }, 0x3333_3333);
        drop(probe);
    }

    /// The title's writer on the blocks between the ones a frame writes, with
    /// the view asked about again and again: a merged call passes over those
    /// gaps, so the second write to one of them — the one that finds the page
    /// read-only again — is the run70/75 crash if the span's state is not
    /// sound. Every write of the writer's after the last asking stands.
    #[test]
    fn a_write_to_a_block_a_call_passes_over_is_taken() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
        const BLOCKS: usize = 16;
        const ROUNDS: usize = 300;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BLOCKS * BLOCK)]);
        let dword = |block: usize| {
            // SAFETY: inside the view, committed and aligned; the guards only
            // change its protection.
            unsafe { &*((view + block * BLOCK + 16) as *const AtomicU32) }
        };
        // The whole view guarded, and clean.
        assert_eq!(
            guard(view, view + BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(BLOCKS * BLOCK / PAGE)
        );
        assert_eq!(guard(view, view + BLOCKS * BLOCK), Some(Vec::new()), "nothing written since");
        let gaps: Vec<usize> = (1..BLOCKS).step_by(2).collect();
        let even: Vec<usize> = (0..BLOCKS).step_by(2).collect();
        let stop = AtomicBool::new(false);
        let last = std::thread::scope(|s| {
            // The title's writes to the blocks a merge passes over: each is
            // read-only again after every asking, so each faults, is opened,
            // and is written again — the second write is the one that finds a
            // page made read-only while the first was being taken.
            let writer = s.spawn(|| {
                let mut value = 0u32;
                while !stop.load(Relaxed) {
                    value += 1;
                    for &block in &gaps {
                        dword(block).store(value, Relaxed);
                    }
                }
                value
            });
            // The reads' own writes: the blocks between the gaps, so that the
            // plan's pieces are those and the gaps are the blocks a span
            // passes over.
            for _ in 0..ROUNDS {
                for &block in &even {
                    // SAFETY: the guarded view, opened by the guard's handler.
                    unsafe { ((view + block * BLOCK + 8) as *mut u8).write(1) }
                }
                assert!(guard(view, view + BLOCKS * BLOCK).is_some(), "a view");
            }
            stop.store(true, Relaxed);
            writer.join().expect("no write declined")
        });
        for &block in &gaps {
            assert_eq!(dword(block).load(Relaxed), last, "block {block:#x}: a write lost");
        }
    }

    /// A span whose call did not land: what the asking gave back is writable,
    /// and none of it may stay `PUBLISHED` — a page the journal has an answer
    /// for, and that can be written now, is a page the next `writes()` answers
    /// from the journal: nothing new, where a write of the title's has landed.
    #[test]
    fn a_span_whose_call_did_not_land_leaves_nothing_published() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let (piece, gap) = (view / BLOCK, view / BLOCK + 1);
        assert!(guard(view, view + SIZE).is_some(), "a view");
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // (The gap written once, and the asking after it: noted clean, and the
        // journal told what an asking that noted it clean tells it —
        // [`publish`], the step `writes()` takes after its own asking. From
        // then on the journal is where an asking about it is answered, which is
        // right while the block is read-only.)
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((gap * BLOCK + 16) as *mut u32).write(0x1111_1111) };
        assert!(guard(view, view + SIZE).is_some(), "a view");
        assert!(guarded(gap, |g| g.clean.contains(gap)), "noted clean");
        publish(&[gap]);
        assert!(PUBLISHED.any(gap, gap + 1), "and told the journal");
        // (The piece written, and the span over both asked for: Windows
        // refusing the call, nothing of it is made read-only by it, and what
        // the asking took is given back.)
        // SAFETY: the view's piece, opened by the handler when it is written.
        unsafe { ((view + 16) as *mut u32).write(0x2222_2222) };
        seams::arm_widened_call(gap);
        seams::arm_refused_call(piece);
        assert!(guard(view, view + SIZE).is_some(), "a view");
        assert!(writable(gap * BLOCK), "the block the span passed over is given back");
        assert!(
            !PUBLISHED.any(gap, gap + 1),
            "the block the span gave back is still published: the journal answers for a page that can be written"
        );
        // (And the asking after the write cannot answer from the journal:
        // `published` is the fast path's question — a page that can be written
        // with no fault tells the journal nothing, so its bits are what find
        // the write.)
        // SAFETY: the block, writable.
        unsafe { ((gap * BLOCK + 32) as *mut u32).write(0x3333_3333) };
        assert!(
            !published(gap * BLOCK, (gap + 1) * BLOCK),
            "writes() would answer for {gap:#x} from the journal, with the bytes from before the write"
        );
        assert_eq!(
            guard(gap * BLOCK, (gap + 1) * BLOCK),
            Some(vec![gap]),
            "the asking after the write does not find it"
        );
    }

    /// A title's write between the call's answer and the note — `IN_FLIGHT`
    /// clear, the claim still held, the give-back still to come — is taken: the
    /// block is read-only with the open recorded, and the record is what the
    /// handler reads. (The interval is every block of a span's bookkeeping with
    /// the coalescing on, and the whole rest of the plan with it off.)
    #[test]
    fn a_write_between_the_call_and_the_note_is_taken() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let gap = view / BLOCK + 1;
        assert!(guard(view, view + SIZE).is_some(), "a view");
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        let probe = DecliningProbe::arm(view, view + SIZE);
        seams::arm_widened_call(gap);
        seams::arm_interleaved_write(gap * BLOCK + 16);
        // (Two writes after the answer and before the note: the first finds the
        // block read-only again once the call has landed — it was given back by
        // the open in the window, and the call made it read-only — and the
        // second finds it as the first left it. No give-back is refused here:
        // the state is the one the handler must take, and the one the note is
        // about to repair.)
        seams::arm_after_call(move |_, _| {
            // SAFETY: the view, opened by the handler.
            unsafe {
                ((gap * BLOCK + 32) as *mut u32).write(0x2222_2222);
                ((gap * BLOCK + 48) as *mut u32).write(0x3333_3333);
            }
        });
        assert!(guard(view, view + SIZE).is_some(), "a view");
        assert_eq!(
            probe.declined(),
            0,
            "a write in the claim-held interval was declined: the block is recorded, and the claim is not a call in flight"
        );
        drop(probe);
    }

    /// A give-back Windows refuses for a block no title write opened in the
    /// window (the runtime's own open took it): read-only again, nothing of the
    /// guards', and no record — so the record must be made here, or the write
    /// after it is declined with nothing to know it by.
    #[test]
    fn a_refused_give_back_records_the_block_it_left_read_only() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let _views = Views::take(section, &[(view, SIZE)]);
        let gap = view / BLOCK + 1;
        assert!(guard(view, view + SIZE).is_some(), "a view");
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        seams::arm_widened_call(gap);
        seams::arm_in_window(move |_, _| {
            // (The runtime's own open, not a fault's: nothing is recorded for
            // it, and the block is writable again.)
            assert_ne!(open(gap * BLOCK, (gap + 1) * BLOCK), 0, "the block, opened");
            // (And the give-back of the call that follows refused.)
            seams::arm_failed_give_back(gap);
        });
        assert!(guard(view, view + SIZE).is_some(), "a view");
        // Read-only again, and nothing of the guards' says why.
        assert_eq!(protection_of(gap * BLOCK), PAGE_READONLY, "read-only again");
        let (protected, clean, recorded) = {
            let g = Guards::lock(shard_of(gap));
            (g.protected.contains(gap), g.clean.contains(gap), g.desynced.contains(&gap))
        };
        assert!(!protected && !clean, "not the guards'");
        assert!(recorded, "a refused give-back must record the block it left read-only");
        // The write after it: taken, by the record that must be there.
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view, opened by the handler.
        unsafe { ((gap * BLOCK + 32) as *mut u32).write(0x2222_2222) };
        assert_eq!(probe.declined(), 0, "the write after the refused give-back was declined");
        drop(probe);
    }

    /// A page shown twice, one view's give-back refused: the write must not go
    /// on — nothing is resumed on a page that is not writable at every view of
    /// it — and the view whose give-back failed keeps a record, so its own next
    /// fault is taken.
    #[test]
    fn a_page_shown_twice_is_not_resumed_until_every_view_is_open() {
        use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, MapViewOfFile};
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let gap = view / BLOCK + 1;
        let views = std::sync::Arc::new(std::sync::Mutex::new(Views::take(section, &[(view, SIZE)])));
        assert_eq!(
            guard(view, view + SIZE).map(|pages| pages.len()),
            Some(SIZE / PAGE),
            "a copy of the whole view"
        );
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        seams::arm_widened_call(gap);
        seams::arm_interleaved_write(gap * BLOCK + 16);
        seams::arm_in_window(move |_, _| seams::arm_failed_give_back(gap));
        assert!(guard(view, view + SIZE).is_some(), "a view");
        // Read-only and recorded, as the one-view case leaves it.
        let recorded = {
            let g = Guards::lock(shard_of(gap));
            g.desynced.contains(&gap)
        };
        assert!(recorded, "the open that raced the call was recorded");
        // A view of the page mapped after the plan, read-only by the step for a
        // page shown elsewhere.
        // SAFETY: another view of the section, of its second block; the `Views`
        // of this test unmaps it.
        let two = unsafe { MapViewOfFile(section as *mut _, FILE_MAP_WRITE, 0, BLOCK as u32, BLOCK).Value as usize };
        assert_ne!(two, 0, "a second view");
        forget_test_range(two, BLOCK);
        views.lock().unwrap_or_else(|e| e.into_inner()).views.push((two, BLOCK));
        // (Both views told to the census again: `forget_test_range` of the new
        // address forgot whichever view overlapped it — this one's, when the
        // address the OS chose lies below it — and the handler's step for a page
        // shown twice is the census' to find: without it the page looks shown
        // once, the single-view open is the one made, and it comes back.)
        crate::inplace::views_gone(view, SIZE);
        crate::inplace::title_memory_view(view, SIZE, section, 0);
        crate::inplace::title_memory_view(two, BLOCK, section, BLOCK as u64);
        let other = two / BLOCK;
        assert!(protect_alias(other), "the other view, read-only by our hand");
        // (Its give-back refused: the page cannot be opened at every view.)
        let probe = DecliningProbe::arm(view, view + SIZE);
        seams::arm_failed_give_back(other);
        let at = gap * BLOCK + 32;
        // SAFETY: the view, opened by the handler or by the probe.
        unsafe { (at as *mut u32).write(0x2222_2222) };
        let declined = probe.declined();
        drop(probe);
        assert!(declined != 0, "the write at {at:#x} went on to a page one view of which is not open");
        let (recorded, writable) = {
            let g = Guards::lock(shard_of(other));
            (g.desynced.contains(&other), writable(other * BLOCK))
        };
        assert!(
            recorded || writable,
            "the view whose give-back failed is left with nothing to know its next fault by"
        );
    }

    /// A span's give-back makes one view of a page writable: no other view of
    /// that page may be clean or published while it can be written — a write
    /// through one of those lands with no fault, and a copy keeps the bytes
    /// from before it. (What keeps it so is the claim: a cover of a claimed
    /// block is refused, so the other view is never noted clean.)
    #[test]
    fn a_give_back_leaves_no_view_clean_on_a_page_it_made_writable() {
        use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, MapViewOfFile};
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let gap = view / BLOCK + 1;
        let views = std::sync::Arc::new(std::sync::Mutex::new(Views::take(section, &[(view, SIZE)])));
        assert_eq!(
            guard(view, view + SIZE).map(|pages| pages.len()),
            Some(SIZE / PAGE),
            "a copy of the whole view"
        );
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        let other = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (views_in, other_in) = (views.clone(), other.clone());
        seams::arm_widened_call(gap);
        seams::arm_interleaved_write(gap * BLOCK + 16);
        // (A view of the page the span passes over, mapped inside the window
        // and taken read-only by the guards' step for a page shown elsewhere —
        // never noted clean, because the block it shares is claimed.)
        seams::arm_in_window(move |_from, _to| {
            use std::sync::atomic::Ordering::Relaxed;
            // SAFETY: another view of the section, of its second block; the
            // `Views` of this test unmaps it.
            let two = unsafe { MapViewOfFile(section as *mut _, FILE_MAP_WRITE, 0, BLOCK as u32, BLOCK).Value as usize };
            assert_ne!(two, 0, "a second view");
            forget_test_range(two, BLOCK);
            views_in.lock().unwrap_or_else(|e| e.into_inner()).views.push((two, BLOCK));
            // (Both views told to the census again: the late address's forget
            // takes the entry of whichever view it overlapped.)
            crate::inplace::views_gone(view, SIZE);
            crate::inplace::title_memory_view(view, SIZE, section, 0);
            crate::inplace::title_memory_view(two, BLOCK, section, BLOCK as u64);
            let block = two / BLOCK;
            assert!(protect_alias(block), "the other view, read-only by our hand");
            other_in.store(block, Relaxed);
        });
        assert!(guard(view, view + SIZE).is_some(), "a view");
        let other = other.load(std::sync::atomic::Ordering::Relaxed);
        assert_ne!(other, 0, "the view was mapped inside the window");
        // The invariant, at every view of the page: a view that can be written
        // is not clean, and not published.
        for block in [gap, other] {
            let (clean, published) = (guarded(block, |g| g.clean.contains(block)), PUBLISHED.any(block, block + 1));
            assert!(
                !(writable(block * BLOCK) && clean),
                "block {block:#x} is writable and clean: a write through it would never be seen"
            );
            assert!(
                !(writable(block * BLOCK) && published),
                "block {block:#x} is writable and published: the journal would answer for it"
            );
        }
        // A write through the other view is taken (read-only, and the guards').
        let probe = DecliningProbe::arm(other * BLOCK, (other + 1) * BLOCK);
        // SAFETY: the other view, opened by the handler.
        unsafe { ((other * BLOCK + 16) as *mut u32).write(0x4444_4444) };
        assert_eq!(probe.declined(), 0, "the write through the other view was declined");
        drop(probe);
    }

    /// A block another asking has claimed is not called over, even when the
    /// title's census now shows its page at a second address: a second call over
    /// a block a call is in flight over is what the claim is for, so the claim
    /// has to be asked before the alias class.
    #[test]
    fn a_claimed_block_is_not_called_over_when_its_page_is_shown_elsewhere() {
        use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, MapViewOfFile};
        const SIZE: usize = 2 * BLOCK;
        #[derive(Default)]
        struct Seen {
            twice: bool,
            claimed: bool,
            second: Vec<(usize, usize)>,
            asked: bool,
        }
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(SIZE);
        let gap = view / BLOCK + 1;
        let views = std::sync::Arc::new(std::sync::Mutex::new(Views::take(section, &[(view, SIZE)])));
        assert_eq!(
            guard(view, view + SIZE).map(|pages| pages.len()),
            Some(SIZE / PAGE),
            "a copy of the whole view"
        );
        assert_eq!(guard(view, view + SIZE), Some(Vec::new()), "nothing written yet");
        // SAFETY: the view, opened by the guard's handler.
        unsafe { ((view + 16) as *mut u32).write(0x1111_1111) };
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Seen::default()));
        let (seen_in, views_in) = (seen.clone(), views.clone());
        seams::arm_widened_call(gap);
        seams::arm_in_window(move |_from, _to| {
            // (The census gains a second view of the page the span passes over:
            // `views_mapped` opens what the guards hold of it, and the claim is
            // the asking's still.)
            // SAFETY: another view of the section, of its second block; the
            // `Views` of this test unmaps it.
            let two = unsafe { MapViewOfFile(section as *mut _, FILE_MAP_WRITE, 0, BLOCK as u32, BLOCK).Value as usize };
            assert_ne!(two, 0, "a second view");
            forget_test_range(two, BLOCK);
            views_in.lock().unwrap_or_else(|e| e.into_inner()).views.push((two, BLOCK));
            // (Both views told to the census again — the classification reads
            // it, and the late address's forget takes the entry of whichever
            // view it overlapped.)
            crate::inplace::views_gone(view, SIZE);
            crate::inplace::title_memory_view(view, SIZE, section, 0);
            crate::inplace::title_memory_view(two, BLOCK, section, BLOCK as u64);
            let twice = !elsewhere(gap * BLOCK, BLOCK).is_empty();
            let claimed = Guards::lock(shard_of(gap)).protecting.contains_key(&gap);
            let _ = seams::take_calls();
            // A second asking over the same view, inside the window.
            let asked = guard(view, view + SIZE).is_some();
            let second = seams::take_calls();
            let mut seen = seen_in.lock().unwrap_or_else(|e| e.into_inner());
            seen.twice = twice;
            seen.claimed = claimed;
            seen.second = second;
            seen.asked = asked;
        });
        assert!(guard(view, view + SIZE).is_some(), "a view");
        let seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        assert!(seen.asked, "the second asking inside the window ran");
        assert!(seen.twice, "the census shows the page at a second address inside the window");
        assert!(seen.claimed, "the gap is the asking's while its call is in flight");
        assert!(
            !calls_over(&seen.second, gap, gap + 1),
            "a second asking made a call over the claimed block {gap:#x}: {:#x?}",
            seen.second
        );
    }

    /// A read-only page that is no view's — and `g.opened` for it, as a write
    /// that opened the block would leave — is still declined: the view is the
    /// discriminant, and memory of the layer's or the title's own is not
    /// taken for one. Green on both trees; the probe records the refusal.
    #[test]
    fn a_write_to_a_read_only_page_that_is_no_view_is_still_declined() {
        let page = PrivatePage::take();
        let at = page.0;
        seed_opened(at / BLOCK);
        // The title's own protection, and no view: PAGE_READONLY exactly.
        let mut old = 0;
        // SAFETY: our page; only its protection changes.
        assert_ne!(unsafe { VirtualProtect(at as *const _, PAGE, PAGE_READONLY, &mut old) }, 0);
        assert_eq!(protection_of(at), PAGE_READONLY);
        assert!(!is_view(at, at + PAGE), "no view");
        let probe = DecliningProbe::arm(at, at + PAGE);
        assert_declined(&probe, at + 8);
        drop(probe);
        // (The page is freed and forgotten with `page`, assertions or not.)
    }

    /// A page the OS gives out again where a view was, after the block's only
    /// note is dropped with the page: a block whose one mark was the record of
    /// an open that raced a call (`desynced`) — the window's real state, nothing
    /// put by hand — is freed ([`title_memory_freed`]) and must keep nothing.
    ///
    /// (`title_memory_freed` decides what it has to clear from `protected`,
    /// `absent`, `foreign` and `aliased` alone: a block whose only mark is
    /// `desynced` returns before `forget_opened` is reached, and the record
    /// outlives the page it was made for — after which the block is the
    /// handler's to open for a page that is no view's, which is the ownership
    /// the record decides.)
    ///
    /// The reclaimed page is the test's tail, not its discriminator: under Wine
    /// the memory the OS hands out again is private (`MEM_PRIVATE`), and
    /// [`is_view`] does not answer for that as it does for a mapping, so whether
    /// [`read_only_block`] takes it is not something this test can lean on. What
    /// the record's assertion above settles is the ownership; the write after it
    /// is only what such a page's next fault would be.
    #[test]
    fn a_freed_block_keeps_no_record_for_the_page_the_title_puts_there() {
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (mut views, view, gap) = window_left_read_only();
        let (protected, clean) = {
            let g = Guards::lock(shard_of(gap));
            (g.protected.contains(gap), g.clean.contains(gap))
        };
        assert!(!protected && !clean, "the fixture's state: no entry of ours");
        assert!(!PROTECTED.all(gap, gap + 1), "and no bit of ours");
        assert!(guarded(gap, |g| g.desynced.contains(&gap)), "and the record");
        // (The view goes, and the census is told with it: a view of a section
        // this test has closed behind it is nobody's. A run tells the guards of
        // a free before the title's `VirtualFree`; here the mapping is taken
        // first so that the address is free for the title's own page, which is
        // what the record must not reach.)
        views.views.clear();
        // SAFETY: the fixture's view.
        unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ }) };
        crate::inplace::views_gone(view, SIZE);
        // (The block beside it — the plan's piece — keeps nothing of the asking
        // that opened it: its heat and its `opened` are no part of this, and a
        // stale one would be a note of ours at a recycled address. The record's
        // own block, `gap`, is past the range.)
        forget_guard_state(view / BLOCK, gap);
        title_memory_freed(gap * BLOCK, BLOCK);
        assert!(
            !guarded(gap, |g| g.desynced.contains(&gap)),
            "a freed block keeps the record of the page that was there"
        );
        // (The address is the title's again: its own page, made read-only.)
        let page = PrivatePage::reclaim(gap * BLOCK);
        let mut old = 0;
        // SAFETY: the page is ours; only its protection changes.
        assert_ne!(unsafe { VirtualProtect(page.0 as *const _, PAGE, PAGE_READONLY, &mut old) }, 0);
        assert_eq!(protection_of(page.0), PAGE_READONLY, "read-only exactly");
        let probe = DecliningProbe::arm(page.0, page.0 + PAGE);
        // SAFETY: the page, opened by the probe once the guards decline.
        unsafe { ((page.0 + 8) as *mut u32).write(0x7777_7777) };
        let declined = probe.declined();
        drop(probe);
        drop(page);
        assert_eq!(declined, 1, "the write at the title's own page was taken, not declined");
    }

    /// A page the title made inaccessible: read-only for a reason that is not
    /// the guards' at all — the protection is not `PAGE_READONLY` — and it is
    /// declined. (The fallback's word on the page is that exact protection;
    /// `PAGE_GUARD`, executable and write-copy protections fall out the same
    /// way.)
    #[test]
    fn a_write_to_a_page_the_title_made_inaccessible_is_still_declined() {
        let page = PrivatePage::take();
        let at = page.0;
        seed_opened(at / BLOCK);
        let mut old = 0;
        // SAFETY: our page; only its protection changes.
        assert_ne!(unsafe { VirtualProtect(at as *const _, PAGE, PAGE_NOACCESS, &mut old) }, 0);
        assert_eq!(protection_of(at), PAGE_NOACCESS);
        let probe = DecliningProbe::arm(at, at + PAGE);
        assert_declined(&probe, at + 8);
        drop(probe);
        // (The page is freed and forgotten with `page`, assertions or not.)
    }

    /// A view's page the title made read-only itself, after an old write of
    /// its had opened the block: declined. The evidence of the window's state
    /// is a protection call that was in flight when the open took the block —
    /// not the age of an open, which a page made read-only for the title's own
    /// reason also has.
    #[test]
    fn a_page_the_title_made_read_only_after_an_old_open_is_still_declined() {
        let (section, view) = one_view(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(guard(view, view + BLOCK).is_some(), "a view");
        // SAFETY: the view, opened by the guard's handler.
        unsafe { (view as *mut u32).write(0x1111_1111) };
        assert!(writable(view), "opened");
        assert!(guarded(block, |g| g.opened.contains_key(&block)), "a write opened it");
        // The title protects the page itself: its own `VirtualProtect`, no
        // note of ours anywhere.
        let mut old = 0;
        // SAFETY: the view's block; only its protection changes.
        assert_ne!(unsafe { VirtualProtect((block * BLOCK) as *const _, BLOCK, PAGE_READONLY, &mut old) }, 0);
        assert_eq!(protection_of(view), PAGE_READONLY);
        assert!(!PROTECTED.all(block, block + 1), "no bit of ours");
        assert!(!guarded(block, |g| g.protected.contains(block)), "no entry of ours");
        let probe = DecliningProbe::arm(view, view + BLOCK);
        assert_declined(&probe, view + 32);
        drop(probe);
        // (The view goes with `_views`, the assertion or not.)
    }

    /// The window's block, which the guards had found to hold memory of
    /// someone else's: not taken.
    #[test]
    fn a_foreign_block_is_not_taken_even_after_the_window_opened_it() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        Guards::lock(shard_of(gap)).foreign.insert(gap);
        let probe = DecliningProbe::arm(view, view + SIZE);
        assert_declined(&probe, gap * BLOCK + 16);
        drop(probe);
    }

    /// The window's block, which the kernel is writing now (a file read, or a
    /// mapping change): not taken.
    #[test]
    fn the_kernels_block_is_not_taken_even_after_the_window_opened_it() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        Guards::lock(shard_of(gap)).kernel.push((gap, gap + 1));
        let probe = DecliningProbe::arm(view, view + SIZE);
        assert_declined(&probe, gap * BLOCK + 16);
        drop(probe);
    }

    /// The window's block as the journal's block (`VICTORY_WATCH_RANGE`): not
    /// taken — the journal's note is the fault's, and an open here would skip
    /// it.
    #[test]
    fn the_watched_block_is_not_taken_even_after_the_window_opened_it() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        seams::arm_watched(gap);
        let probe = DecliningProbe::arm(view, view + SIZE);
        assert_declined(&probe, gap * BLOCK + 16);
        drop(probe);
        seams::arm_watched(0);
    }

    /// The window's block with a protection for it in flight (the claim, the
    /// bit and the entry a plan makes before its call): the *guarded* path
    /// opens it — `apply_runs` notes a block `protected` before its call for
    /// exactly this — and the handler must not have stopped taking those.
    #[test]
    fn a_block_a_protection_is_asking_for_is_opened() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        {
            let mut g = Guards::lock(shard_of(gap));
            PROTECTED.set(gap);
            g.protecting.insert(gap, 7);
            g.protected.insert(gap);
            g.clean.insert(gap);
        }
        let at = gap * BLOCK + 16;
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view; the guarded path opens the block.
        unsafe { (at as *mut u32).write(0x6666_6666) };
        assert_eq!(probe.declined(), 0, "a block a plan has noted is opened, as any guarded one");
        // SAFETY: as above.
        assert_eq!(unsafe { (at as *const u32).read() }, 0x6666_6666);
        assert!(writable(at), "opened");
        assert!(!PROTECTED.all(gap, gap + 1), "and the bit with it");
        assert!(!guarded(gap, |g| g.protected.contains(gap)), "and the entry");
        drop(probe);
    }

    /// A fault of a thread that holds one of the guards' locks: the handler
    /// opens nothing there (it may not wait for the lock its own thread
    /// holds), so the window's state or not, the write is declined.
    #[test]
    fn a_write_is_declined_on_a_thread_that_holds_the_guards() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        let probe = DecliningProbe::arm(view, view + SIZE);
        {
            let _held = Guards::lock(shard_of(gap));
            // SAFETY: the view, read-only still; the handler opens nothing on
            // this thread, so the probe does.
            unsafe { ((gap * BLOCK + 16) as *mut u32).write(0x5555_5555) };
        }
        // (Asserted with the lock given back: a failure must not leave it held.)
        assert_eq!(probe.declined(), 1, "a page opened with the shard's lock held");
        drop(probe);
    }

    /// A read-only page of a tracked view, data, with no write that has opened
    /// it and no call of ours ever in flight over it: nothing says it is the
    /// guards' to open — a page read-only for a reason of its own — and it is
    /// still declined, as the run71 switch-off run was right to be.
    #[test]
    fn a_write_to_a_view_page_read_only_with_no_open_before_it_is_still_declined() {
        let (section, view) = one_view(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(is_view(view, view + BLOCK), "a tracked view");
        assert!(set_read_only(block, block + 1), "made read-only");
        assert_eq!(protection_of(view), PAGE_READONLY);
        // (Read out of the lock before it is asserted on.)
        assert!(!guarded(block, |g| g.opened.contains_key(&block)), "no write has opened it");
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards refuse it.
        unsafe { (view as *mut u32).write(1) };
        assert_eq!(probe.declined(), 1, "no open before it: not the guards' to take");
        drop(probe);
    }

    // -----------------------------------------------------------------------
    // T041 — the terminal decline record (`on_write`'s `EXCEPTION_CONTINUE_SEARCH`
    // returns). The contract is landed inert: `terminal_at` builds the record and
    // keeps it for the thread, and nothing calls it yet, so the two decline tests
    // here read `None` — a missing record at runtime, not a missing type. The
    // call sites are the next commit; these assertions do not change with it.
    // -----------------------------------------------------------------------

    /// The contract itself: one word a gate, and a line that names every field a
    /// record is read for. No fault, no handler, nothing of the guards' — the
    /// shape the two decline tests below read back off a real one.
    #[test]
    fn a_terminal_record_names_its_gate_and_carries_its_state() {
        let ids: Vec<&str> = [
            Gate::Tail,
            Gate::EveryViewRefused,
            Gate::FallbackRefused,
            Gate::UnderLock,
            Gate::NotWrite,
        ]
        .iter()
        .map(|gate| gate.id())
        .collect();
        assert_eq!(
            ids,
            vec!["tail", "every-view-refused", "fallback-refused", "under-lock", "not-write"],
            "one word a gate, so a run's log names one thing and not two"
        );
        // A record built by hand: the fields a decline must leave, and what its
        // line says of them. (`Marks::default()` is what an unread shard answers:
        // unknown, never "nothing of the guards'".)
        let record = Terminal {
            at: 0x89fc_ffe8,
            block: 0x89fc,
            gate: Gate::Tail,
            loops: 3,
            opened: 0,
            refused: false,
            writable: false,
            bit: false,
            in_flight: false,
            marks: Marks::default(),
            regions_all: false,
            regions_any: true,
            elsewhere: 0,
            changes: 4,
            thread: 7,
            // (T042's fields: nothing fills the capture yet — the tail's call
            // site is a later commit — and a record that never reached
            // `came_back` says so.)
            came: Tail::default(),
            offlock: GiveBack::None,
            fallback: GiveBack::None,
            // (T043's print: a record built by hand never looked at the block.)
            regions_at: RegionsAt::default(),
        };
        let line = record.line();
        for field in [
            "gate=tail",
            "at=0x89fcffe8",
            "page=0x89fcf000",
            "block=0x89fc",
            "off=0xfe8",
            "loops=3",
            "opened=0",
            "refused=false",
            "writable=false",
            "bit=false",
            "in-flight=false",
            "regions=false/true",
            "elsewhere=0",
            "changes=4",
            "thread=7",
            "marks={known=false",
        ] {
            assert!(line.contains(field), "the line does not say {field}: {line}");
        }
        assert!(!Marks::default().known, "an unread shard says so rather than saying nothing of the guards'");
    }

    /// T041, a give-back refused on a block a plan has guarded and its all-view
    /// repair refusing too: the store ends at `on_write`'s every-view return
    /// (`refused`, with nothing opened). The record must name that gate and the
    /// two fields that tell it from the tail — `refused`, and a `desynced` record
    /// left by the refusal. This is the run99 candidate no `Fault` record can
    /// express: a give-back that was asked for and did not come back.
    #[test]
    fn every_view_refused_decline_leaves_one_terminal_record() {
        let _seams = seams::armed();
        forget_terminal();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        let at = view + 16;
        assert!(guard(view, view + BLOCK).is_some(), "a view");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "clean, so nothing to plan");
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: guarded and read-only");
        // (Every give-back of the block refused: the open's and the all-view
        // repair's after it, so the decline is the every-view return and not the
        // tail's.)
        seams::arm_failed_give_back_always(block);
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view; the probe opens the page once the guards decline.
        unsafe { (at as *mut u32).write(0x7411_0001) };
        assert_eq!(
            probe.declined(),
            1,
            "the store must be declined: one let through onto a page the repair could not open faults for ever"
        );
        // SAFETY: the store the probe's open let through.
        assert_eq!(unsafe { (at as *const u32).read() }, 0x7411_0001);
        let record = terminal_in_test();
        assert_eq!(
            record.map(|terminal| terminal.gate),
            Some(Gate::EveryViewRefused),
            "a write the guards declined must leave one terminal record naming the gate it declined at (T041)"
        );
        let record = record.expect("the gate assertion named the record's absence");
        assert_eq!(terminals_in_test(), 1, "one decline, one record");
        assert_eq!((record.block, record.at), (block, at), "the block and the address the record is of");
        assert_eq!(record.loops, 1, "the decline was decided in the retry loop's first pass, on its refusal");
        assert_eq!(
            (record.opened, record.refused),
            (0, true),
            "nothing came back, and a give-back of the open was refused: the two fields that tell this gate from the tail's"
        );
        assert!(
            !record.writable && !record.bit && !record.in_flight,
            "the state it was decided on: read-only, no bit of ours, no call in flight"
        );
        assert!(record.marks.known, "the record read the shard it was decided in");
        assert!(
            !record.marks.protected && !record.marks.clean && record.marks.desynced,
            "the open took the entry out and the refusal left its record: {:?}",
            record.marks
        );
        assert!(
            record.regions_any && !record.regions_all,
            "an owned region of a view is there and read-only still: the give-back that did not come"
        );
        drop(probe);
    }

    /// T041, a page of a tracked view made read-only with no write of the title's
    /// ever having opened it, and no bit, entry or record of the guards': the
    /// state run99's dig calls the unbookmarked fault. It is declined — correctly;
    /// a page read-only for a reason of its own is not the guards' to open — and
    /// the record's job is to name *which* refusal it was, not to make it a bug.
    /// Nothing `Fault` writes can say this: the store was never taken.
    #[test]
    fn an_unbookmarked_read_only_view_decline_leaves_one_terminal_record() {
        forget_terminal();
        let (section, view) = one_view(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(is_view(view, view + BLOCK), "a tracked view");
        assert!(set_read_only(block, block + 1), "made read-only");
        assert_eq!(protection_of(view), PAGE_READONLY);
        // (The premises, before the store: nothing of the guards' holds it.)
        assert!(!PROTECTED.all(block, block + 1), "the premise: no bit of ours");
        assert!(!guarded(block, |g| g.protected.contains(block)), "the premise: no entry");
        assert!(!guarded(block, |g| g.desynced.contains(&block)), "the premise: no refusal record");
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards refuse it.
        unsafe { (view as *mut u32).write(1) };
        assert_eq!(probe.declined(), 1, "no open before it: not the guards' to take");
        let record = terminal_in_test();
        assert_eq!(
            record.map(|terminal| terminal.gate),
            Some(Gate::Tail),
            "a write the guards declined must leave one terminal record naming the gate it declined at (T041)"
        );
        let record = record.expect("the gate assertion named the record's absence");
        assert_eq!(terminals_in_test(), 1, "one decline, one record");
        assert_eq!((record.block, record.at), (block, view), "the block and the address the record is of");
        assert_eq!(record.loops, 3, "all three passes ran and opened nothing");
        assert_eq!(
            (record.opened, record.refused),
            (0, false),
            "nothing was opened and nothing was refused: the walk found nothing of the guards' to ask for"
        );
        assert!(
            !record.writable && !record.bit && !record.in_flight,
            "read-only, no bit of ours, no call in flight"
        );
        assert!(
            record.marks.known
                && !record.marks.protected
                && !record.marks.clean
                && !record.marks.desynced
                && !record.marks.foreign
                && !record.marks.absent
                && !record.marks.aliased
                && !record.marks.left_alone,
            "nothing of the guards' holds the block: {:?}",
            record.marks
        );
        assert!(
            record.regions_any && !record.regions_all,
            "an owned region of a view is there, read-only: the page was not someone else's"
        );
        assert_eq!(record.elsewhere, 0, "one view of these bytes: the census shows no second address");
        drop(probe);
    }

    /// T041's control: a store the guards take leaves no terminal record. The
    /// window's state, with its give-back coming back — the fallback opens the
    /// block and the store goes on. A decline recorded here would be the run70/75
    /// crash by another name, and a record kept here would make the record
    /// useless (one a store, not one a decline).
    #[test]
    fn a_taken_write_leaves_no_terminal_record() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        forget_terminal();
        let at = gap * BLOCK + 16;
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view, opened by the handler's fallback.
        unsafe { (at as *mut u32).write(0x7411_0003) };
        assert_eq!(probe.declined(), 0, "the fallback takes the write: a decline here is the run70/75 crash");
        assert!(writable(at), "opened");
        assert_eq!(terminals_in_test(), 0, "a store the guards took is no terminal record");
        assert!(terminal_in_test().is_none(), "nor a record's state");
        drop(probe);
    }

    // -----------------------------------------------------------------------
    // T042 — what `came_back` answered at the tail, one attempt at a time.
    // The capture is filled by `open_fault` at the locked read it already takes
    // (through `open_seen`) and reaches the record only from the tail's return;
    // every assertion below was written and measured RED before that call site
    // existed and is unchanged by it. The two controls (a gate before the tail,
    // and a write the fallback takes) are green before and after it, and are
    // what say the capture is only the tail's.
    // -----------------------------------------------------------------------

    /// T042's contract: the capture's shape, one word a gate and one a bound,
    /// and the words a record's line carries of it. No fault and no handler —
    /// a `Tail` built by hand, read back through [`Terminal::line`].
    #[test]
    fn a_tail_capture_names_its_attempts_and_what_each_saw() {
        assert_eq!(ATTEMPTS, 5, "one open, and `again_after_change`'s four");
        assert_eq!(Tail::default(), Tail::NotRun, "a gate that never reaches the tail says so");
        assert_eq!(
            Attempt::default(),
            Attempt { entry: false, desynced: false, opened: 0, refused: false },
            "an attempt is all-false before anything fills it, and `opened` is a count, not a flag"
        );
        let mut attempts = [Attempt::default(); ATTEMPTS];
        attempts[1] = Attempt { entry: true, desynced: false, opened: 0, refused: true };
        let record = Terminal {
            at: 0x89fc_ffe8,
            block: 0x89fc,
            gate: Gate::Tail,
            loops: 3,
            opened: 0,
            refused: false,
            writable: false,
            bit: false,
            in_flight: false,
            marks: Marks::default(),
            regions_all: false,
            regions_any: true,
            elsewhere: 0,
            changes: 4,
            thread: 7,
            came: Tail::Opened {
                made: 2,
                ended: Ended::NoChange,
                attempts,
                // (The read before the second attempt's open: the entry it
                // consumed and `clean` are still there, and the record the
                // refusal makes is not — the dig's first sample, §10.4.)
                marks_at: Snapshot {
                    marks: Marks { known: true, protected: true, clean: true, ..Marks::default() },
                    watched: true,
                    in_flight: false,
                },
            },
            offlock: GiveBack::None,
            fallback: GiveBack::None,
            // (T043's print: a record built by hand never looked at the block.)
            regions_at: RegionsAt::default(),
        };
        let line = record.line();
        for word in [
            "came_back=2/5",
            "ended=no-change",
            "attempts=[1:none entry=0 desynced=0][2:refused entry=1 desynced=0]",
            "came_opened=0,0",
            "marks_at=2{known=true protected=true clean=true",
            "watched=true",
            "in-flight=false}",
            "offlock=none",
            "fallback=none",
        ] {
            assert!(line.contains(word), "the line does not say {word}: {line}");
        }
        assert_eq!(Ended::NoChange.id(), "no-change", "one word for the wait that found no change");
        assert_eq!(Ended::Four.id(), "four-tries", "and one for the wait that spent its four tries");
        assert_eq!(Tail::NotOpened.summary(), "came_back=not-opened(changing)", "a thread changing the mapping says why it read nothing");
        assert_eq!(Tail::NotRun.summary(), "came_back=n/a(gate)", "a gate before the tail says it has no capture");
        assert!(
            Terminal { came: Tail::default(), ..record }.line().contains("came_back=n/a(gate)"),
            "and a record that carries the default prints it, not an empty capture"
        );
    }

    /// T042, the plain tail: a page of a tracked view read-only with nothing of
    /// the guards' ever having opened it, and no change of mapping to wait for.
    /// `came_back` makes one `open`, which finds no entry and no record and is
    /// refused nothing. Before the capture this test reads `NotRun`.
    #[test]
    fn a_tail_decline_with_no_change_records_the_one_attempt_it_made() {
        let _seams = seams::armed();
        forget_terminal();
        let (section, view) = one_view(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(is_view(view, view + BLOCK), "a tracked view");
        assert!(set_read_only(block, block + 1), "made read-only");
        assert_eq!(protection_of(view), PAGE_READONLY);
        // (The premises, before the store: nothing of the guards' holds it, and
        // no change of mapping is armed, so the wait has nothing to find.)
        assert!(!PROTECTED.all(block, block + 1), "the premise: no bit of ours");
        assert!(!guarded(block, |g| g.protected.contains(block)), "the premise: no entry");
        assert!(!guarded(block, |g| g.desynced.contains(&block)), "the premise: no refused record");
        assert!(
            !guarded(
                block,
                |g| g.held.contains(block) || g.absent.contains(block) || g.foreign.contains(&block) || g.aliased.contains(block)
            ),
            "the premise: no hole, no other's memory and no alias — the state the read is asserted to see whole"
        );
        assert!(!watched(block), "the premise: not the journal's block");
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (view as *mut u32).write(0x7420_0001) };
        assert_eq!(probe.declined(), 1, "no open before it: not the guards' to take");
        let record = terminal_in_test().expect("the decline left a record (T041)");
        assert_eq!(record.gate, Gate::Tail, "the premise: the tail is the gate that reached `came_back`");
        assert!(
            matches!(record.came, Tail::Opened { .. }),
            "a tail decline must carry the attempts `came_back` made (T042); got {:?}",
            record.came
        );
        let Tail::Opened { made, ended, attempts, marks_at } = record.came else {
            unreachable!("asserted just above")
        };
        assert_eq!(made, 1, "one `open`, and no change of mapping to ask again after");
        assert_eq!(ended, Ended::NoChange, "it stopped because no change came, not at its four tries");
        assert_eq!(
            attempts[0],
            Attempt::default(),
            "the open found no entry and no refused record, asked for nothing and was refused nothing"
        );
        assert_eq!(
            marks_at,
            Snapshot { marks: Marks { known: true, ..Marks::default() }, ..Snapshot::default() },
            "the read saw nothing of the guards' — `known`, not unknown — and no call or journal block"
        );
        assert_eq!(
            (record.offlock, record.fallback),
            (GiveBack::None, GiveBack::None),
            "neither post-loop give-back was tried: there was no bit and no record for them"
        );
        assert_eq!(terminals_in_test(), 1, "one decline, one record");
        drop(probe);
    }

    /// T042, the bound: a change of mapping finished between every two attempts,
    /// so `came_back` looks five times (the first open and the wait's four) and
    /// finds the same nothing. The reason it stopped is the four tries, and a
    /// reader must not take five attempts for five changes of state.
    #[test]
    fn a_tail_decline_after_four_changes_records_five_attempts_and_why_it_stopped() {
        let _seams = seams::armed();
        forget_terminal();
        let (section, view) = one_view(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(is_view(view, view + BLOCK), "a tracked view");
        assert!(set_read_only(block, block + 1), "made read-only");
        // (One change of mapping between each pair of attempts: what another
        // thread's finished change leaves behind, four times.)
        seams::arm_between_attempts(|| seams::note_change());
        assert!(!PROTECTED.all(block, block + 1), "the premise: no bit of ours");
        assert!(!guarded(block, |g| g.protected.contains(block)), "the premise: no entry");
        assert!(
            !guarded(
                block,
                |g| g.held.contains(block) || g.absent.contains(block) || g.foreign.contains(&block) || g.aliased.contains(block)
            ),
            "the premise: no hole, no other's memory and no alias — the state the read is asserted to see whole"
        );
        assert!(!watched(block), "the premise: not the journal's block");
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (view as *mut u32).write(0x7420_0002) };
        assert_eq!(probe.declined(), 1, "the page is no more the guards' on the fifth look than on the first");
        let record = terminal_in_test().expect("the decline left a record (T041)");
        assert_eq!(record.gate, Gate::Tail, "the premise: the tail is the gate that reached `came_back`");
        assert!(
            matches!(record.came, Tail::Opened { .. }),
            "a tail decline must carry the attempts `came_back` made (T042); got {:?}",
            record.came
        );
        let Tail::Opened { made, ended, attempts, marks_at } = record.came else {
            unreachable!("asserted just above")
        };
        assert_eq!(made, 5, "one open and four in the wait: 1 + 4, the whole buffer");
        assert_eq!(ended, Ended::Four, "it stopped at its four tries, not for want of a change");
        assert!(
            attempts.iter().all(|attempt| *attempt == Attempt::default()),
            "every attempt found the same nothing: {:?}",
            attempts
        );
        assert_eq!(
            marks_at,
            Snapshot { marks: Marks { known: true, ..Marks::default() }, ..Snapshot::default() },
            "the last read too: the five attempts changed nothing"
        );
        // (The capture is the record's, not the guards': no bit, no entry, no
        // record and no protection was written by reading it.)
        assert!(!PROTECTED.all(block, block + 1), "the capture wrote no bit");
        assert!(!guarded(block, |g| g.protected.contains(block)), "nor an entry");
        assert!(!guarded(block, |g| g.desynced.contains(&block)), "nor a refused record");
        drop(probe);
    }

    /// T042, a re-guard between two attempts: a change of mapping finishes and a
    /// refresh guards the block again — the bit, the entry and `clean` — so the
    /// second attempt is the one that holds the entry, and its give-back is
    /// refused. That is why the capture says *which* attempt rather than
    /// assuming the first: attempt 1 found nothing, attempt 2 refused.
    ///
    /// The snapshot is the read **before** the open, so it still carries the
    /// entry and `clean` the refused open consumed, and not the `desynced`
    /// record the refusal makes (`record.marks`, taken after, has that).
    #[test]
    fn a_reguard_between_attempts_is_the_attempt_that_holds_the_entry_and_refuses() {
        let _seams = seams::armed();
        forget_terminal();
        let (section, view) = one_view(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(is_view(view, view + BLOCK), "a tracked view");
        assert!(set_read_only(block, block + 1), "made read-only");
        // (Between the first attempt and the second: a change of mapping
        // finished, the block is guarded again under the lock as a refresh
        // guards it, and the give-back the second attempt makes is refused. No
        // assertion in here: this runs inside the guards' handler.)
        let reguarded = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = std::rc::Rc::clone(&reguarded);
        let round = std::rc::Rc::new(std::cell::Cell::new(false));
        let told = std::rc::Rc::clone(&round);
        seams::arm_between_attempts(move || {
            // (Once: the second look is the one after the re-guard, and the
            // third must find no further change.)
            if told.replace(true) {
                return;
            }
            seams::note_change();
            seams::arm_failed_give_back(block);
            flag.set(guard(view, view + BLOCK).is_some());
        });
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (view as *mut u32).write(0x7420_0003) };
        assert!(reguarded.get(), "the re-guard between attempts did not take: the fixture, not the record");
        assert_eq!(probe.declined(), 1, "the second attempt's give-back is refused: the store is declined");
        let record = terminal_in_test().expect("the decline left a record (T041)");
        assert_eq!(record.gate, Gate::Tail, "the premise: the tail is the gate that reached `came_back`");
        assert!(
            matches!(record.came, Tail::Opened { .. }),
            "a tail decline must carry the attempts `came_back` made (T042); got {:?}",
            record.came
        );
        let Tail::Opened { made, ended, attempts, marks_at } = record.came else {
            unreachable!("asserted just above")
        };
        assert_eq!(made, 2, "the open before the re-guard, and the one after it");
        assert_eq!(ended, Ended::NoChange, "the re-guard's change was the only one: the third look found none");
        assert_eq!(attempts[0], Attempt::default(), "the first attempt: no entry, nothing asked");
        assert_eq!(
            attempts[1],
            Attempt { entry: true, desynced: false, opened: 0, refused: true },
            "the second attempt held the re-guard's entry, and Windows refused its give-back"
        );
        assert_eq!(
            marks_at,
            Snapshot {
                marks: Marks { known: true, protected: true, clean: true, ..Marks::default() },
                ..Snapshot::default()
            },
            "the read before the open: the entry and `clean` it consumed are still in it, and the refusal's record is not"
        );
        assert!(
            !record.marks.protected && !record.marks.clean && record.marks.desynced,
            "after the refusal: the entry and `clean` gone, its record made: {:?}",
            record.marks
        );
        drop(probe);
    }

    /// T042, the attempt after a refusal: the entry is gone (the refusal took
    /// it) and the `desynced` record it made is what the next read finds. One
    /// sample of that state cannot say who refused, or when — which is the
    /// whole reason the capture is the list and not the last look.
    #[test]
    fn the_refusal_of_one_attempt_is_the_record_the_next_attempt_reads() {
        let _seams = seams::armed();
        forget_terminal();
        let (section, view) = one_view(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(is_view(view, view + BLOCK), "a tracked view");
        assert!(set_read_only(block, block + 1), "made read-only");
        // (Round one: a change, a re-guard, and the give-back refused — attempt
        // 2. Round two: a change and nothing else, so attempt 3 reads what
        // attempt 2 left.)
        let round = std::rc::Rc::new(std::cell::Cell::new(0u8));
        let told = std::rc::Rc::clone(&round);
        let reguarded = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = std::rc::Rc::clone(&reguarded);
        seams::arm_between_attempts(move || match told.get() {
            0 => {
                seams::note_change();
                seams::arm_failed_give_back(block);
                flag.set(guard(view, view + BLOCK).is_some());
                told.set(1);
            }
            1 => {
                seams::note_change();
                told.set(2);
            }
            _ => {}
        });
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (view as *mut u32).write(0x7420_0004) };
        assert!(reguarded.get(), "the re-guard between attempts did not take: the fixture, not the record");
        assert_eq!(probe.declined(), 1, "read-only still, and the refused attempt left no entry: declined");
        let record = terminal_in_test().expect("the decline left a record (T041)");
        assert_eq!(record.gate, Gate::Tail, "the premise: the tail is the gate that reached `came_back`");
        assert!(
            matches!(record.came, Tail::Opened { .. }),
            "a tail decline must carry the attempts `came_back` made (T042); got {:?}",
            record.came
        );
        let Tail::Opened { made, ended, attempts, marks_at } = record.came else {
            unreachable!("asserted just above")
        };
        assert_eq!(made, 3, "the first open, the re-guard's, and the look after the refusal");
        assert_eq!(ended, Ended::NoChange, "the second change was the last: the fourth look found none");
        assert_eq!(attempts[0], Attempt::default(), "the first attempt: no entry, nothing asked");
        assert_eq!(
            attempts[1],
            Attempt { entry: true, desynced: false, opened: 0, refused: true },
            "the attempt that held the entry and was refused"
        );
        assert_eq!(
            attempts[2],
            Attempt { entry: false, desynced: true, opened: 0, refused: false },
            "the attempt after it: no entry left, and the record the refusal made is what it reads"
        );
        assert!(
            marks_at.marks.desynced && !marks_at.marks.protected && !marks_at.marks.clean,
            "the last read is the third attempt's: the refusal's record, no entry, no `clean`: {:?}",
            marks_at
        );
        drop(probe);
    }

    /// T042, E2 — a record nothing in this dispatch asked for. The block is the
    /// journal's, which `desynced_block` refuses ("not the guards' to open"), so
    /// the fallback is skipped; there is no bit, so the off-lock branch is
    /// skipped; and every attempt finds no entry and the older record. Neither
    /// post-loop local was tried, and the attempt does not date the record.
    #[test]
    fn a_record_the_fallback_skips_is_read_by_the_attempt_and_nothing_is_asked() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        let at = gap * BLOCK + 16;
        // (The journal's block: the fallback refuses it by `watched` alone, and
        // the state was made through the protection path, not by hand.)
        seams::arm_watched(gap);
        assert!(!PROTECTED.all(gap, gap + 1), "the premise: no bit of ours for the off-lock branch");
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: read-only");
        assert!(guarded(gap, |g| g.desynced.contains(&gap)), "the premise: the older record is there");
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view; the probe opens the page the guards decline.
        unsafe { (at as *mut u32).write(0x7420_0005) };
        assert_eq!(probe.declined(), 1, "the record is not one the guards open a store by");
        let record = terminal_in_test().expect("the decline left a record (T041)");
        assert_eq!(record.gate, Gate::Tail, "the premise: the tail is the gate that reached `came_back`");
        assert!(
            matches!(record.came, Tail::Opened { .. }),
            "a tail decline must carry the attempts `came_back` made (T042); got {:?}",
            record.came
        );
        let Tail::Opened { made, ended, attempts, marks_at } = record.came else {
            unreachable!("asserted just above")
        };
        assert_eq!(made, 1, "no change of mapping to wait for: one open");
        assert_eq!(ended, Ended::NoChange);
        assert_eq!(
            attempts[0],
            Attempt { entry: false, desynced: true, opened: 0, refused: false },
            "no entry, the older record, and nothing asked"
        );
        assert!(
            marks_at.marks.desynced && marks_at.watched && !marks_at.in_flight,
            "the read is the record's, on the journal's block, with no call in flight: {:?}",
            marks_at
        );
        assert_eq!(
            (record.offlock, record.fallback),
            (GiveBack::None, GiveBack::None),
            "neither post-loop give-back was tried: no bit for one, the journal's block for the other"
        );
        drop(probe);
    }

    /// T042, E5 — both post-loop give-backs tried and refused. The off-lock
    /// rescue's give-back is refused (the bit goes with the attempt, and the
    /// record is made), which leaves the block uniformly read-only, so the
    /// `desynced` fallback takes it and is refused too. The attempts after them
    /// find no entry and the record those refusals made; the two words name the
    /// sites the attempts cannot.
    #[test]
    fn both_post_loop_give_backs_refused_are_named_beside_the_attempts() {
        if !protect_off_lock() || !protect_fallback() {
            eprintln!("VICTORY_PROTECT_OFFLOCK or VICTORY_PROTECT_FALLBACK is 0: the two branches this test is about are not reached");
            return;
        }
        let _seams = seams::armed();
        // (The state the off-lock rescue is for: a plan's `PROTECTED` bit with
        // its shard entry dropped before the give-back — the same fixture
        // `a_refused_give_back_in_the_off_lock_branch_records_the_block` builds.)
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        let at = view + 16;
        assert!(guard(view, view + BLOCK).is_some(), "a view");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "clean, so nothing to plan");
        assert!(PROTECTED.all(block, block + 1), "the bit of the plan's protection");
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
            g.clean.remove(block);
        }
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: read-only");
        assert!(!guarded(block, |g| g.desynced.contains(&block)), "the premise: no record yet");
        // (The off-lock rescue's give-back refused, then the fallback's after it.)
        seams::arm_failed_give_back_twice(block);
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x7420_0006) };
        assert_eq!(probe.declined(), 1, "read-only still: the store is declined, not resumed");
        let record = terminal_in_test().expect("the decline left a record (T041)");
        assert_eq!(record.gate, Gate::Tail, "the premise: the tail is the gate that reached `came_back`");
        assert_eq!(
            (record.offlock, record.fallback),
            (GiveBack::Refused, GiveBack::Refused),
            "both post-loop give-backs were tried and refused (T042): the sites the attempts cannot name"
        );
        assert!(
            matches!(record.came, Tail::Opened { .. }),
            "a tail decline must carry the attempts `came_back` made (T042); got {:?}",
            record.came
        );
        let Tail::Opened { made, ended, attempts, marks_at } = record.came else {
            unreachable!("asserted just above")
        };
        assert_eq!(made, 1, "no change of mapping to wait for: one open");
        assert_eq!(ended, Ended::NoChange);
        assert_eq!(
            attempts[0],
            Attempt { entry: false, desynced: true, opened: 0, refused: false },
            "the refusals were before it: no entry to open, and their record is what it reads"
        );
        assert!(marks_at.marks.desynced && !marks_at.watched && !marks_at.in_flight, "{:?}", marks_at);
        drop(probe);
    }

    /// T042, the thread changing the mapping: `came_back` answers before it
    /// reads anything (waiting for the change would be waiting for itself), so
    /// the record says `not-opened(changing)` and carries no marks. The state it
    /// would have read is not there to fake: no read was made.
    #[test]
    fn a_tail_decline_on_the_thread_changing_the_mapping_reads_no_attempt() {
        let _seams = seams::armed();
        forget_terminal();
        let (section, view) = one_view(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert!(is_view(view, view + BLOCK), "a tracked view");
        assert!(set_read_only(block, block + 1), "made read-only");
        assert_eq!(protection_of(view), PAGE_READONLY);
        // (This thread is the one changing the mapping, as the runtime's thread
        // is when its own write faults inside the change.)
        let remapping = title_memory_remapping();
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (view as *mut u32).write(0x7420_0007) };
        assert_eq!(probe.declined(), 1, "no open before it: not the guards' to take");
        let record = terminal_in_test().expect("the decline left a record (T041)");
        assert_eq!(record.gate, Gate::Tail, "the premise: the tail is the gate that reached `came_back`");
        assert_eq!(
            record.came,
            Tail::NotOpened,
            "a thread inside a change of mapping is not made to wait for it, and its attempt is not read (T042)"
        );
        assert_eq!(terminals_in_test(), 1, "one decline, one record");
        drop(probe);
        drop(remapping);
    }

    /// T042's control on the gates before the tail: the every-view return is
    /// past the loop and before both post-loop branches, so it carries no
    /// capture (`n/a(gate)`) and neither give-back word. Green before and after
    /// the tail's call site: a capture filled here would be the record claiming
    /// an attempt no `came_back` made.
    #[test]
    fn a_decline_before_the_tail_carries_no_capture() {
        let _seams = seams::armed();
        forget_terminal();
        let (section, view) = one_view_one_shard(BLOCK);
        let _views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        let at = view + 16;
        assert!(guard(view, view + BLOCK).is_some(), "a view");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "clean, so nothing to plan");
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: guarded and read-only");
        seams::arm_failed_give_back_always(block);
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view; the probe opens the page once the guards decline.
        unsafe { (at as *mut u32).write(0x7420_0008) };
        assert_eq!(probe.declined(), 1, "the loop's open and its all-view repair both refuse");
        let record = terminal_in_test().expect("the decline left a record (T041)");
        assert_eq!(record.gate, Gate::EveryViewRefused, "the premise: the gate before the tail's `came_back`");
        assert_eq!(
            record.came,
            Tail::NotRun,
            "a gate that never reaches the tail's `came_back` carries no capture (T042)"
        );
        assert_eq!(
            (record.offlock, record.fallback),
            (GiveBack::None, GiveBack::None),
            "the every-view return is before both post-loop branches"
        );
        drop(probe);
    }

    /// T042's control on a store the guards take: the fallback opens the block
    /// and the write goes on, so there is no decline and no record at all. A
    /// capture here would be a capture of a store, not of a decline.
    #[test]
    fn a_write_the_fallback_takes_leaves_no_tail_capture() {
        const SIZE: usize = 2 * BLOCK;
        let _seams = seams::armed();
        let (_views, view, gap) = window_left_read_only();
        forget_terminal();
        let at = gap * BLOCK + 16;
        let probe = DecliningProbe::arm(view, view + SIZE);
        // SAFETY: the view, opened by the handler's fallback.
        unsafe { (at as *mut u32).write(0x7420_0009) };
        assert_eq!(probe.declined(), 0, "the fallback takes the write: a decline here is the run70/75 crash");
        assert!(writable(at), "opened");
        assert!(terminal_in_test().is_none(), "a store the guards took is no decline and carries no capture");
        assert_eq!(terminals_in_test(), 0, "nor a record's count");
        drop(probe);
    }

    // ---- the batch (`VICTORY_GUARD_BATCH`) --------------------------------
    //
    // One asking makes one protect call for each run of blocks it must make
    // read-only (`apply_runs`), and a frame makes 445 of them over 827 blocks,
    // 1.86 blocks a call (`docs/kernel-watch-probe.md`): some 32 ms of a 67 ms
    // prepare, a protect being 11x its native price under Wine. The batch joins
    // a plan's runs into spans — one call a span — over the blocks between
    // them, and spends at most `BATCH_CALLS_MAX` calls a frame: above what is
    // left of that an asking protects each of its runs as it does today, so a
    // frame's calls are never more than today's.
    //
    // Four things these tests pin. Every page watched before is watched with
    // the switch on, and no page of a copy's is added to the watch set (the
    // blocks a span passes over are `covered`, not watched). A fault on a
    // covered block is foreign: the write access is given back for that block
    // alone, nothing is noted, and no byte of any range of the span is opened
    // with it. A plan above the cap covers the same pages by today's calls.
    // And the switch off is today's calls, exactly.
    //
    // The switch itself is off unless `VICTORY_GUARD_BATCH` is set and not `0`
    // (`crate::switch::on`), so the first measurement arm runs with it off and
    // the A/B is the one variable.

    /// The view these tests use: 4 MiB, one piece and one shard
    /// ([`one_view_one_shard`]), 64 blocks.
    const BATCH_BLOCKS: usize = PIECE / BLOCK;

    /// One byte into each of `blocks` of `view`, through the guards' handler:
    /// every block written is a run of the next asking's plan.
    fn batch_written_into(view: usize, blocks: &[usize]) {
        for &block in blocks {
            // SAFETY: the view, opened by the guard's handler.
            unsafe { ((view + block * BLOCK + 8) as *mut u8).write(1) }
        }
    }

    /// The whole view guarded once — every block of it read-only by our hand
    /// and clean — and the calls of that asking read off and dropped.
    fn batch_guard_whole(view: usize) {
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(BATCH_BLOCKS * BLOCK / PAGE),
            "a copy of the whole view"
        );
        assert_eq!(guard(view, view + BATCH_BLOCKS * BLOCK), Some(Vec::new()), "nothing written since");
        let _ = seams::take_calls();
    }

    /// The blocks of the view the guards hold as watched — read-only by our
    /// hand and noted clean, what a copy's range covers — **by offset in the
    /// view**, which is how the ranges are written here.
    fn batch_watched(view: usize) -> BTreeSet<usize> {
        let first = view / BLOCK;
        (0..BATCH_BLOCKS)
            .filter(|&k| guarded(first + k, |g| g.protected.contains(first + k) && g.clean.contains(first + k)))
            .collect()
    }

    /// The view's blocks a batch recorded as `covered`, by offset: read-only by
    /// a span and no range's.
    fn batch_covered(view: usize) -> Vec<usize> {
        let first = view / BLOCK;
        (0..BATCH_BLOCKS).filter(|&k| guarded(first + k, |g| g.covered.contains(first + k))).collect()
    }

    /// `calls`, in the view's blocks rather than the address space's.
    fn batch_offsets(view: usize, calls: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let first = view / BLOCK;
        calls.iter().map(|&(from, to)| (from - first, to - first)).collect()
    }

    /// The batch covers exactly the pages its ranges cover, with the switch on
    /// and off alike (`VICTORY_GUARD_BATCH`).
    ///
    /// Two views of 64 blocks, the same two blocks written in each: blocks 0
    /// and 16, sixteen apart. Today's coalescing cannot join them — a span may
    /// hold at most `MERGE_SPAN_MAX` (eight) blocks — so the plan is two calls
    /// of one block each. With the batch they are one span of 17 blocks: one
    /// call, the fifteen blocks between them passed over.
    ///
    /// The watch set — the blocks a copy's range covers, read-only by our hand
    /// and clean — is the same set either way: the batch adds no page to it and
    /// loses none, and every page of every range lies inside a span. The blocks
    /// the span passes over were the view's own already (it was taken whole
    /// before either write), so none of them is a `covered` block: over-coverage
    /// is not what this fixture shows, and asserting it here would be asserting
    /// that the batch protects what a copy already has.
    #[test]
    fn batch_watches_exactly_the_pages_its_ranges_cover() {
        let _seams = seams::armed();
        let written = [0usize, 16];
        let mut arms: Vec<(Vec<(usize, usize)>, BTreeSet<usize>)> = Vec::new();
        for on in [false, true] {
            let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
            let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
            batch_guard_whole(view);
            batch_written_into(view, &written);
            // (Armed after the fixture: `one_view_one_shard` disarms.)
            seams::arm_guard_batch(on);
            let _ = seams::take_calls();
            assert_eq!(
                guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
                Some(written.len()),
                "the blocks written, page for page (batch {on})"
            );
            arms.push((batch_offsets(view, &seams::take_calls()), batch_watched(view)));
            // (The blocks between the two ranges were the guards' already — the
            // view was taken whole before either write — so the span added no
            // over-coverage: nothing of the gap is a `covered` block. The case
            // where a span does cover a block nobody has is
            // `batch_fault_on_a_covered_block_is_foreign`'s.)
            assert_eq!(
                batch_covered(view),
                Vec::<usize>::new(),
                "the batch recorded a covered block it should only have passed over (batch {on})"
            );
        }
        let (off, watched_off) = &arms[0];
        let (on, watched_on) = &arms[1];
        assert_eq!(
            off,
            &vec![(0, 1), (16, 17)],
            "the switch off: one call a run, as today (VICTORY_PROTECT_COALESCE cannot join them)"
        );
        assert_eq!(on, &vec![(0, 17)], "the switch on: one call over the span, the gap between over-covered");
        assert!(on.len() < off.len(), "the batch's point: fewer calls for the same ranges ({on:?} against {off:?})");
        assert_eq!(watched_on, watched_off, "no page of a copy's is lost or added by the batch");
        for &block in &written {
            assert!(watched_on.contains(&block), "block {block} watched with the batch on");
            assert!(
                on.iter().any(|&(from, to)| from <= block && block < to),
                "block {block} inside a span: {on:?}"
            );
        }
    }

    /// The merge itself, without a view: ranges joined across a gap of at most
    /// the batch's maximum, every range inside a span, and no batch at all
    /// above the cap.
    ///
    /// The bounds are part of the contract, not tuning: `BATCH_GAP_MAX` blocks
    /// (1 MiB) is how far a span may reach past a range into blocks that are no
    /// range's, and `BATCH_CALLS_MAX` is the frame's whole allowance of calls.
    #[test]
    fn batch_joins_only_across_a_gap_of_the_batch_max() {
        assert_eq!((BATCH_GAP_MAX, BATCH_CALLS_MAX), (16, 64), "the bounds the frame is measured against");
        let ranges = [(0usize, 1usize), (17, 18), (40, 41)];
        let joined = batched(&ranges, BATCH_GAP_MAX, BATCH_CALLS_MAX).expect("three ranges, two spans: a batch");
        assert_eq!(joined.watched, ranges.to_vec(), "every range watched, and no page but theirs");
        assert_eq!(joined.spans, vec![(0, 18), (40, 41)], "the first gap is sixteen blocks, the second twenty-three");
        for &(from, to) in &ranges {
            assert!(
                joined.spans.iter().any(|&(a, b)| a <= from && to <= b),
                "the range {from}..{to} is inside no span of {:?}",
                joined.spans
            );
        }
        assert!(
            batched(&ranges, BATCH_GAP_MAX, 1).is_none(),
            "two spans against an allowance of one call: no batch, and the asking protects as it does today"
        );
        assert!(
            batched(&[], BATCH_GAP_MAX, BATCH_CALLS_MAX).is_some_and(|batch| batch.spans.is_empty() && batch.watched.is_empty()),
            "nothing watched, nothing to protect"
        );
    }

    /// A fault on a block a span covers and no range does is foreign: the write
    /// access is given back for that block alone and nothing of it is charged,
    /// and no byte of either range of the span goes with it.
    ///
    /// The block is reached the way the frame reaches one: blocks 0 and 16
    /// written (two pieces sixteen blocks apart, one span over 0..17), and a
    /// title's write to block 4 **inside the span's window**, between the claim
    /// and the call. At that moment block 4 is a copy's — clean, read-only — so
    /// the handler opens it and charges it, as it must; the call then lands and
    /// makes it read-only again with nothing of ours over it but the span. So
    /// after the asking it is inside a protected span, outside every watched
    /// range, and nobody's: `covered`, and not clean.
    ///
    /// Two things the span may not do with it, both asserted. It may not note it
    /// clean (only a cover over every view of its page may), and a fault on it
    /// may not be charged as a title write to a copy — none took it now. What
    /// must not happen is the cheaper give-back, the whole span's: that would
    /// leave the two ranges writable with nothing of ours over them, the one
    /// state the handler declines.
    #[test]
    fn batch_fault_on_a_covered_block_is_foreign() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
        batch_guard_whole(view);
        let first = view / BLOCK;
        let block = first + 4;
        seams::arm_guard_batch(true);
        batch_written_into(view, &[0, 16]);
        // The title's write to the block between the two, in the one window the
        // span is in flight (`seams::arm_interleaved_write`).
        seams::arm_interleaved_write(block * BLOCK + 8);
        let _ = seams::take_calls();
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(2),
            "the two blocks written before the plan; the third was written inside the window"
        );
        let calls = seams::take_calls();
        assert_eq!(calls.len(), 1, "one call over the span: {calls:#x?}");
        assert_eq!(batch_offsets(view, &calls), vec![(0, 17)], "the span, the block between the ranges inside it");
        // Inside the span and no range's: marked apart, clean by nothing, and
        // the write that opened it in flight is the call's proof, not a copy's.
        let covered = batch_covered(view);
        assert_eq!(covered, vec![block - first], "the block between the ranges is the batch's, and only it");
        assert_eq!(protection_of(block * BLOCK), PAGE_READONLY, "the spanning call made it read-only");
        assert!(PROTECTED.any(block, block + 1), "the bit of ours stands over it until its fault");
        assert!(
            guarded(block, |g| !g.clean.contains(block) && !g.protected.contains(block) && !g.desynced.contains(&block)),
            "no copy of ours took it, and the open's refusal record is superseded: the bit and the batch's entry say it all"
        );
        assert_eq!(covered_fault(block), Cover::Given, "a covered block's fault is foreign, not the title's");
        // The write is given back; nothing is noted; no bit of ours is left.
        assert_ne!(protection_of(block * BLOCK), PAGE_READONLY, "the store goes on");
        assert!(
            guarded(block, |g| !g.covered.contains(block) && !g.clean.contains(block) && !g.protected.contains(block)),
            "nothing of the covered block is charged to a copy"
        );
        assert!(!PROTECTED.any(block, block + 1), "and no bit of ours stands over it");
        // Every byte of both ranges is still watched: the give-back was the
        // covered block's alone, not the span's.
        for &range in &[first, first + 16] {
            assert_eq!(protection_of(range * BLOCK), PAGE_READONLY, "the range's block {range:#x} was opened with the gap");
            assert!(
                guarded(range, |g| g.protected.contains(range) && g.clean.contains(range)),
                "and the range's record stands over it"
            );
        }
        // And the store lands.
        // SAFETY: the view, given back by the covered fault above.
        unsafe { ((block * BLOCK + 16) as *mut u32).write(0x5EED_0002) };
        // SAFETY: as above; the word just written.
        assert_eq!(unsafe { ((block * BLOCK + 16) as *const u32).read() }, 0x5EED_0002);
    }

    /// A plan above the frame's allowance of calls protects as it does today,
    /// and covers the same pages.
    ///
    /// Four blocks written, at 0, 16, 40 and 56: two spans the batch would
    /// make — 0..17 and 40..57, the gaps between within `BATCH_GAP_MAX` — and
    /// four single-block calls today's coalescing makes (twelve blocks apart at
    /// the nearest, past `MERGE_SPAN_MAX`). With the allowance armed to one
    /// call the plan falls back and the calls are today's four; with two it is
    /// the batch's two, which is what says the fallback was the allowance's
    /// doing and not the runs'.
    #[test]
    fn batch_above_the_cap_falls_back_to_the_ranges() {
        let _seams = seams::armed();
        let written = [0usize, 16, 40, 56];
        let mut arms: Vec<(Vec<(usize, usize)>, BTreeSet<usize>)> = Vec::new();
        for cap in [1usize, 2] {
            let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
            let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
            batch_guard_whole(view);
            batch_written_into(view, &written);
            seams::arm_guard_batch(true);
            seams::arm_batch_cap(cap);
            let _ = seams::take_calls();
            assert_eq!(
                guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
                Some(written.len()),
                "the blocks written, page for page (a cap of {cap})"
            );
            arms.push((batch_offsets(view, &seams::take_calls()), batch_watched(view)));
        }
        let (one, watched_one) = &arms[0];
        let (two, watched_two) = &arms[1];
        assert_eq!(
            one,
            &vec![(0, 1), (16, 17), (40, 41), (56, 57)],
            "a plan of two spans against one call: today's calls, one a run"
        );
        assert_eq!(two, &vec![(0, 17), (40, 57)], "two calls allowed: the batch's spans");
        assert_eq!(watched_one, watched_two, "the fallback covers the same pages");
        for &block in &written {
            assert!(watched_one.contains(&block), "block {block} watched by the fallback");
            assert!(
                one.iter().any(|&(from, to)| from <= block && block < to),
                "block {block} inside a call of the fallback: {one:?}"
            );
        }
    }

    /// The switch off makes today's calls, exactly: one a run, five runs.
    ///
    /// Blocks 0, 12, 24, 36 and 48 of the view written, twelve blocks apart at
    /// the nearest — past `MERGE_SPAN_MAX`, so no coalescing of today's joins
    /// them — and the batch off is the same five calls of one block each. A
    /// count and the spans both: a batch left on by a default would make one
    /// call over 0..49, and the count alone would not say which plan came out.
    ///
    /// **The seam is not armed here.** `guard_batch()` is the production
    /// question — `crate::switch::on("VICTORY_GUARD_BATCH")`, false while the
    /// variable is unset — and this is the one test that reads it, so that a
    /// default turned on (`switch::on` replaced by `true`) is a failure and not
    /// a fallback to an armed seam. The gate runs with the variable unset; an
    /// arm that exported it would fail here first.
    #[test]
    fn batch_off_makes_the_calls_it_makes_today() {
        let _seams = seams::armed();
        let written = [0usize, 12, 24, 36, 48];
        let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
        batch_guard_whole(view);
        batch_written_into(view, &written);
        // (No seam: the switch is the answer, and it is off.)
        assert_eq!(
            guard_batch(),
            crate::switch::on("VICTORY_GUARD_BATCH"),
            "guard_batch() is the switch's answer, not a default of its own"
        );
        assert!(!guard_batch(), "VICTORY_GUARD_BATCH unset: the first arm's default is off");
        let _ = seams::take_calls();
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(written.len()),
            "the blocks written, page for page"
        );
        let calls = seams::take_calls();
        assert_eq!(calls.len(), 5, "one call a run, as before (VICTORY_GUARD_BATCH unset): {calls:#x?}");
        assert_eq!(
            batch_offsets(view, &calls),
            vec![(0, 1), (12, 13), (24, 25), (36, 37), (48, 49)],
            "each call over its own block"
        );
    }

    /// Nothing watched makes no protect call, with the switch on.
    ///
    /// A view guarded already and nothing written since: the plan is empty and
    /// `apply_runs` is not reached with a run, so a batch has nothing to join
    /// and must not invent a span over the view (the empty plan is the frame's
    /// common case — 150,000 of its blocks are clean).
    #[test]
    fn batch_of_nothing_protects_nothing() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
        batch_guard_whole(view);
        seams::arm_guard_batch(true);
        let _ = seams::take_calls();
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK),
            Some(Vec::new()),
            "nothing written since the copy took it"
        );
        assert_eq!(seams::take_calls(), Vec::new(), "an empty watch set is no protect call");
    }

    /// The frame's allowance of calls, and not `batched`'s per-plan cap: two
    /// askings of one frame, the second made to protect one call a run although
    /// its plan fits the cap just as the first's did, because the frame has
    /// spent what it had.
    ///
    /// `arm_batch_cap` supplies the *value* of the allowance and nothing else —
    /// `batched`'s `spans.len() > cap` and `batch_allowed`'s
    /// `spent + calls > cap` both read it — so a comparison disabled behind the
    /// seam is a failure here. The first asking's one span fits and is taken
    /// (1 of 1); the second's fits the cap but not what is left (1 + 1 > 1) and
    /// falls back to the five-run path of today, two calls for this fixture.
    ///
    /// (Both askings are on their own views, and both views are mapped before
    /// either asking: `one_view_one_shard` disarms the seams, and the spend is
    /// the frame's — a second view is no second allowance.)
    #[test]
    fn batch_the_frame_allowance_stops_after_its_calls() {
        let _seams = seams::armed();
        let written = [0usize, 16];
        let (section_one, view_one) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views_one = Views::take(section_one, &[(view_one, BATCH_BLOCKS * BLOCK)]);
        let (section_two, view_two) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views_two = Views::take(section_two, &[(view_two, BATCH_BLOCKS * BLOCK)]);
        for view in [view_one, view_two] {
            batch_guard_whole(view);
            batch_written_into(view, &written);
        }
        seams::arm_guard_batch(true);
        seams::arm_batch_cap(1);
        let _ = seams::take_calls();
        assert_eq!(
            guard(view_one, view_one + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(written.len()),
            "the first asking's two blocks"
        );
        let first = batch_offsets(view_one, &seams::take_calls());
        assert_eq!(
            guard(view_two, view_two + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(written.len()),
            "the second asking's two blocks"
        );
        let second = batch_offsets(view_two, &seams::take_calls());
        assert_eq!(first, vec![(0, 17)], "the first asking has the allowance: one call over the span");
        assert_eq!(
            second,
            vec![(0, 1), (16, 17)],
            "the frame's allowance is spent: the second asking protects one call a run, as today"
        );
    }

    /// A `covered` record that a copy has taken since is not acted on: the block
    /// is a copy's again, and giving it back with nothing noted would take that
    /// copy's protection away without telling it.
    ///
    /// The block is reached as (b) reaches one — a write inside the span's
    /// window leaves it covered — and then put back in `protected`, the state a
    /// view of its page mapped anew leaves it in (`views_mapped` guards the new
    /// view and the block is a copy's again while the batch's record is still
    /// there). `covered_fault` must answer false and leave it alone: the page
    /// read-only and the record where the guard reads it.
    #[test]
    fn batch_a_covered_record_a_copy_has_taken_since_is_not_acted_on() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
        batch_guard_whole(view);
        let first = view / BLOCK;
        let block = first + 4;
        seams::arm_guard_batch(true);
        batch_written_into(view, &[0, 16]);
        seams::arm_interleaved_write(block * BLOCK + 8);
        let _ = seams::take_calls();
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(2),
            "the two blocks written before the plan"
        );
        assert_eq!(batch_covered(view), vec![block - first], "the block between the ranges is the batch's");
        // (A copy has taken it since.)
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.insert(block);
        }
        assert_eq!(covered_fault(block), Cover::No, "a block a copy has taken is no batch's");
        assert_eq!(
            protection_of(block * BLOCK),
            PAGE_READONLY,
            "and it is left as the copy's guard left it, not opened with nothing noted"
        );
        assert!(
            guarded(block, |g| g.covered.contains(block) && g.protected.contains(block)),
            "the record and the copy's entry stand, for the guard to read"
        );
    }

    /// A span is only one call's where one call may be asked: over blocks the
    /// survey found to be committed view memory, or over blocks that are a
    /// copy's already, and over no hole, no placeholder with nothing in it, no
    /// memory that is no view, and no block another asking holds.
    ///
    /// Three shapes. The runs the survey returned, with a hole between two of
    /// them: no span reaches across it. Two views mapped side by side, which are
    /// two runs with nothing between them: a span across the boundary is over
    /// blocks that are all in a run, and is a join. And the shape a span over a
    /// gap really has — the plan's *runs* are what was surveyed, so the blocks
    /// between two of them were never looked at — where the gap is passable only
    /// as a copy's (`clean` and `protected`), which a hole, a placeholder and
    /// another's memory are not.
    ///
    /// The state this reads is set here and cleared at the end
    /// ([`forget_guard_state`]): the blocks are the low ones, which no view of
    /// the suite is mapped at.
    ///
    /// Each refusal is shown with the state it names alone — an `absent` block,
    /// a `foreign` one, a claim, and a `held` one with nothing absent beside it
    /// — so no case rests on another clause of the same test happening to
    /// refuse first.
    #[test]
    fn batch_a_span_never_reaches_over_a_hole_or_anothers_memory() {
        let _seams = seams::armed();
        let mut g = Guards::lock(shard_of(1));
        // (One 64 MiB region: one shard's state, which is all this reads.)
        let runs = [(0usize, 4usize), (8, 12)];
        assert!(span_callable(&runs, &g, 0, 1), "a piece of the first run");
        assert!(span_callable(&runs, &g, 0, 4), "the whole of it");
        assert!(span_callable(&runs, &g, 8, 12), "and of the second");
        assert!(!span_callable(&runs, &g, 0, 5), "a span that reaches one block into the hole");
        assert!(!span_callable(&runs, &g, 0, 12), "one that reaches across it");
        assert!(!span_callable(&runs, &g, 4, 8), "one over nothing but the hole");
        assert!(!span_callable(&runs, &g, 2, 9), "one that begins in a run and ends in the next");

        // (Two views mapped side by side are two runs with no hole between
        // them: a join, not a refusal.)
        let adjacent = [(0usize, 4usize), (4, 12)];
        assert!(span_callable(&adjacent, &g, 0, 12), "a span across two adjacent runs, nothing between them");

        // (The plan's runs surveyed and the gap between them not: passable as a
        // copy's, and only as one.)
        let plan_runs = [(0usize, 1usize), (16, 17)];
        g.clean.insert_all(1..16);
        g.protected.insert_all(1..16);
        assert!(span_callable(&plan_runs, &g, 0, 17), "a span from one run to the next over a copy's blocks");
        g.absent.insert_all(1..16);
        assert!(!span_callable(&plan_runs, &g, 0, 17), "not over a hole: an absent block is no copy's");
        for block in 1..16 {
            g.absent.remove(block);
        }
        assert!(span_callable(&plan_runs, &g, 0, 17), "and passable again once the hole is gone");
        g.foreign.insert(4);
        assert!(!span_callable(&plan_runs, &g, 0, 17), "not over a block the guards' record says is another's");
        g.foreign.remove(&4);

        // (A block another asking has claimed is no span's either: the claim is
        // one asking's, and `IN_FLIGHT`'s one-record-per-block rests on that.)
        g.protecting.insert(1, 7);
        assert!(!span_callable(&plan_runs, &g, 0, 17), "a span over another asking's claim");
        g.protecting.remove(&1);
        assert!(span_callable(&plan_runs, &g, 0, 17), "and it is a span again when the claim is gone");

        // (A placeholder's block is refused on its own too, with nothing of it
        // absent: `held` is consulted, not left to the invariant that a `held`
        // block is an `absent` one as well.)
        g.held.insert(9);
        assert!(!span_callable(&plan_runs, &g, 0, 17), "a span over a block that is only held");
        g.held.remove(9);
        assert!(span_callable(&plan_runs, &g, 0, 17), "and a span again once it is not");
        drop(g);
        forget_guard_state(0, 17);
    }

    /// A span Windows refuses costs its gaps their protection and **not its
    /// ranges**: each range of the refused span is protected with its own call
    /// before anything is given back, so no byte watched before the refusal is
    /// unwatched after it.
    ///
    /// The refusal is the seam's (`seams::arm_refused_call`, one call), and it
    /// takes the span's call and not the retry's: the retry's calls do not
    /// contain the armed block.
    #[test]
    fn batch_a_refused_span_keeps_its_ranges() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
        batch_guard_whole(view);
        let first = view / BLOCK;
        seams::arm_guard_batch(true);
        batch_written_into(view, &[0, 16]);
        seams::arm_refused_call(first + 4);
        let _ = seams::take_calls();
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(2),
            "the two blocks written"
        );
        assert_eq!(
            batch_offsets(view, &seams::take_calls()),
            vec![(0, 17), (0, 1), (16, 17)],
            "the span, refused whole, and each of its ranges on its own"
        );
        // (Every byte of both ranges is the guards' as it was before the span.)
        for &range in &[first, first + 16] {
            assert_eq!(protection_of(range * BLOCK), PAGE_READONLY, "the range's block {range:#x} is still read-only");
            assert!(
                guarded(range, |g| g.protected.contains(range) && g.clean.contains(range)),
                "and still watched: no byte the refused span held lost its protection"
            );
        }
        // (The blocks between them are as the whole-view guard left them — a
        // copy's, read-only, clean — and nothing of the batch's is recorded
        // over them: the call that would have kept them did not land.)
        for k in [1usize, 4, 15] {
            let gap = first + k;
            assert_eq!(protection_of(gap * BLOCK), PAGE_READONLY, "the gap's block {k} is as it was");
            assert!(
                guarded(gap, |g| g.clean.contains(gap) && !g.covered.contains(gap)),
                "still a copy's, and nothing of the batch's over it"
            );
        }
    }

    /// A block the guards hold as a placeholder's — `held` **alone**, with
    /// nothing of it `absent`, `foreign` or claimed — is no span's: the span is
    /// refused, and both ranges of the plan are protected by their own calls,
    /// as they are with the switch off.
    ///
    /// The block is one of the gap's, which the whole-view guard left a copy's
    /// (clean, read-only), and the `held` note is set on it alone: the fixture is
    /// the guard's own state and not a survey's answer, because no path today
    /// clears `absent` while leaving `held` — the clause is consulted
    /// explicitly (`span_callable`) so that the rule does not rest on that
    /// invariant, and this is the clause read on its own. The state is cleared
    /// with the view ([`Views`], [`forget_guard_state`]).
    #[test]
    fn batch_a_held_block_alone_is_no_span_and_both_ranges_keep_their_calls() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
        batch_guard_whole(view);
        let first = view / BLOCK;
        let held = first + 4;
        {
            let mut g = Guards::lock(shard_of(held));
            g.held.insert(held);
        }
        seams::arm_guard_batch(true);
        assert!(guard_batch(), "the switch must be on for this test to pin the span rule");
        batch_written_into(view, &[0, 16]);
        let _ = seams::take_calls();
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(2),
            "the two blocks written"
        );
        assert!(
            guarded(held, |g| g.held.contains(held)
                && !g.absent.contains(held)
                && !g.foreign.contains(&held)
                && !g.protecting.contains_key(&held)),
            "the premise: the block is held and nothing else"
        );
        assert!(
            guarded(held, |g| g.clean.contains(held) && g.protected.contains(held)),
            "and otherwise a copy's: the only state refusing the span is `held`"
        );
        assert_eq!(
            batch_offsets(view, &seams::take_calls()),
            vec![(0, 1), (16, 17)],
            "the span over 0..17 refused: one call a range, not one over the span"
        );
        assert_eq!(batch_covered(view), Vec::<usize>::new(), "nothing passed over, so nothing is the batch's");
        // (Both ranges are watched as they were before the asking: the refused
        // span cost them neither a call nor a bit.)
        for &range in &[first, first + 16] {
            assert_eq!(protection_of(range * BLOCK), PAGE_READONLY, "the range's block {range:#x} is read-only");
            assert!(
                guarded(range, |g| g.protected.contains(range) && g.clean.contains(range)),
                "and still a copy's: its own call protected it"
            );
        }
        assert_eq!(protection_of(held * BLOCK), PAGE_READONLY, "the held block is the copy's it was, untouched");
    }

    /// A covered block Windows would not give back is **declined** by the handler,
    /// at its own gate — not taken for a copy's, and not resumed onto a page that
    /// is read-only still.
    ///
    /// The write is real, so `on_write` is what answers it and the arm's own
    /// decision is what the test reads: the record T041 keeps names
    /// `every-view-refused`, `refused`, with no pass of the retry loop run. A
    /// handler that resumed the store instead would fault again on the same
    /// read-only page, be answered by the ordinary paths, and leave a record at
    /// another gate (or none, if the `desynced` fallback opened it) — and the
    /// probe below would say so either way.
    #[test]
    fn batch_a_covered_blocks_refused_give_back_is_a_decline() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
        batch_guard_whole(view);
        let first = view / BLOCK;
        let block = first + 4;
        seams::arm_guard_batch(true);
        batch_written_into(view, &[0, 16]);
        seams::arm_interleaved_write(block * BLOCK + 8);
        let _ = seams::take_calls();
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(2),
            "the two blocks written before the plan"
        );
        assert_eq!(batch_covered(view), vec![block - first], "the block between the ranges is the batch's");
        // (The give-back of that one block fails, and the store is the handler's.)
        seams::arm_failed_give_back(block);
        forget_terminal();
        let probe = DecliningProbe::arm(view, view + BATCH_BLOCKS * BLOCK);
        assert_declined(&probe, block * BLOCK + 8);
        let terminal = terminal_in_test().expect("a declined write leaves the record of its gate");
        assert_eq!(
            terminal.gate,
            Gate::EveryViewRefused,
            "declined at the covered block's own gate, where a give-back the guards asked for was refused"
        );
        assert!(terminal.refused, "and the record says a give-back was refused");
        assert_eq!(terminal.loops, 0, "before the retry loop ran at all: the arm is the decision");
        assert_eq!(terminals_in_test(), 1, "one decline, not a second one from a resumed store faulting again");
        assert!(!guarded(block, |g| g.covered.contains(block)), "the batch's record is spent");
        drop(probe);
    }

    /// The other half of the same arm: a covered block the handler *can* give back
    /// is resumed, and nothing is declined.
    ///
    /// The write is real again; with no refused give-back the handler gives the
    /// block its write access back, the store runs, and the record T041 keeps is
    /// never made — which is the `Cover::Given` path read from outside the match.
    #[test]
    fn batch_a_covered_blocks_given_back_write_is_resumed() {
        let _seams = seams::armed();
        let (section, view) = one_view_one_shard(BATCH_BLOCKS * BLOCK);
        let _views = Views::take(section, &[(view, BATCH_BLOCKS * BLOCK)]);
        batch_guard_whole(view);
        let first = view / BLOCK;
        let block = first + 4;
        seams::arm_guard_batch(true);
        batch_written_into(view, &[0, 16]);
        seams::arm_interleaved_write(block * BLOCK + 8);
        let _ = seams::take_calls();
        assert_eq!(
            guard(view, view + BATCH_BLOCKS * BLOCK).map(|pages| pages.len()),
            Some(2),
            "the two blocks written before the plan"
        );
        assert_eq!(batch_covered(view), vec![block - first], "the block between the ranges is the batch's");
        forget_terminal();
        let probe = DecliningProbe::arm(view, view + BATCH_BLOCKS * BLOCK);
        // SAFETY: the view; the handler gives the block back and the store goes on.
        unsafe { ((block * BLOCK + 8) as *mut u32).write(0x5EED_0003) };
        // SAFETY: as above; the word just written.
        assert_eq!(unsafe { ((block * BLOCK + 8) as *const u32).read() }, 0x5EED_0003);
        assert_eq!(probe.declined(), 0, "a covered block's write is given back, not declined");
        assert!(terminal_in_test().is_none(), "and no decline record is taken");
        assert!(!guarded(block, |g| g.covered.contains(block)), "the batch's record is spent");
        assert!(!guarded(block, |g| g.desynced.contains(&block)), "and no refusal was recorded");
        drop(probe);
    }

    // -----------------------------------------------------------------------
    // T043 — the give-back that walked past a region, and the Δ-without-record
    // door.
    //
    // run110's decline (`leotux-t017/run110-protect-coalesce-trace.log:15425`)
    // reads `gate=tail … writable=false … desynced=false marks={known=true
    // protected=false clean=false …} regions=false/true`: block 0x88d6, whose
    // mapped region began three pages in — read-only, owned, and nothing of the
    // guards' saying so. A give-back's one answer said "back" while a region of
    // the block stayed read-only, and the record of the open that raced a
    // protection call was cleared on it (`watch.rs:6096`, `:7033`, `:9197`).
    //
    // The fixtures below are that block: one view, two (or three) regions, and
    // the region the give-back does not touch armed as not ours at the give-back
    // ([`seams::arm_region_skipped`]) — the census losing a view's region
    // between the guard and the give-back. Nothing but the seam is put together
    // by hand: the guard, the split, the record and the protection are the
    // guards' own calls, and the bit and entry a landed call takes with it are
    // cleared here as that landing leaves them.
    // -----------------------------------------------------------------------

    /// The block run110 was left with, driven through the guards' calls: a view
    /// block guarded and clean, read-only over two regions, with the record of
    /// an open that raced a protection call (`Guards::desynced`) and neither the
    /// bit nor the entry that call took with it.
    ///
    /// The split is the call's landing as the run left it — the region at the
    /// block's start read-only still, the rest of the block given back by the
    /// open — and the give-back under test is over the start's region, armed as
    /// not ours ([`seams::arm_region_skipped`]) so that its own answer is "back"
    /// while the region stays read-only.
    ///
    /// Returns the view (cleanup, however the test ends), the view's base, the
    /// block, and the page of the region the give-back does not reach — the page
    /// run110's store faulted on (+0x3a0).
    fn run110_shape() -> (Views, usize, usize, usize) {
        let (section, view) = one_view_one_shard(BLOCK);
        let views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        // A copy takes the block: read-only by our hand, guarded and clean.
        assert_eq!(guard(view, view + BLOCK), Some(vec![view / PAGE]), "the block's page, written");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "nothing written since");
        assert_eq!(protection_of(view), PAGE_READONLY, "read-only by our hand");
        assert!(guarded(block, |g| g.protected.contains(block) && g.clean.contains(block)));
        // The landing: the open gave the block's tail back, the region at the
        // block's start read-only still. One call over the tail's half is what
        // leaves the block two regions — the shape run110's block had, its
        // mapped region three pages in.
        let mut old = 0;
        // SAFETY: a view of ours; only the tail's protection changes.
        assert_ne!(
            unsafe { VirtualProtect((view + 8 * KERNEL_PAGE) as *const _, 8 * KERNEL_PAGE, PAGE_READWRITE, &mut old) },
            0,
            "the block split in two regions"
        );
        assert_eq!(protection_of(view), PAGE_READONLY, "the region the write comes at, read-only");
        assert_eq!(protection_of(view + 8 * KERNEL_PAGE), PAGE_READWRITE, "the rest, given back");
        // (The bit, the entry and the cleanliness the landed call left: gone
        // with the open that made them, as `window_left_read_only` leaves them.
        // The record the open makes while the call is over the block
        // (`open`'s `fault == Some(block) && IN_FLIGHT`) is made here rather
        // than by a second thread's store: the give-back's answer is what this
        // fixture is of, not the fault that wrote the record.)
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
            g.clean.remove(block);
            g.opened.remove(&block);
            g.desynced.insert(block);
        }
        PROTECTED.clear(block);
        PUBLISHED.clear(block);
        // (The premises: read-only, owned, a record, and nothing else of ours.)
        assert!(!PROTECTED.all(block, block + 1), "the premise: no bit of ours");
        assert!(guarded(block, |g| !g.protected.contains(block) && g.desynced.contains(&block)));
        let regions = regions_of(block, false);
        assert!(
            regions.any && !regions.all,
            "the premise: an owned region of the block is read-only — run110's `regions=false/true`"
        );
        (views, view, block, view)
    }

    /// T043 (1), the give-back must prove the page before it gives up the record.
    ///
    /// A give-back that answers "back" for a block while one of its regions
    /// stayed read-only — the walk did not touch it — must not clear the record
    /// of the open that raced the call: what the give-back did not prove is a
    /// block read-only with nothing saying so, and the next store onto it is
    /// declined with no way back (run110). Kept, the record is the block's
    /// provenance, and the next write is the existing fallback's — the block
    /// read-only by our hand at every region again, as a landed call leaves it,
    /// and the fallback opening it on the record: `PAGE_READWRITE`.
    #[test]
    fn a_give_back_that_gave_back_one_region_and_not_the_other_keeps_the_record() {
        let _seams = seams::armed();
        let (views, view, block, region) = run110_shape();
        seams::arm_region_skipped(region);
        let gave_back = open_every_view(block);
        // (The state, read out of the lock before anything asserts on it: a
        // failing assertion must not poison a shard's lock for the suite.)
        let (recorded, protected, clean) =
            guarded(block, |g| (g.desynced.contains(&block), g.protected.contains(block), g.clean.contains(block)));
        assert_eq!(
            protection_of(region + 0x3a0),
            PAGE_READONLY,
            "the premise: the region the give-back did not touch is read-only still"
        );
        assert!(
            recorded,
            "the give-back answered `back` for the block ({block:#x}) and the record of the open that raced the call \
             was cleared on that one answer, while the region at {region:#x} it did not touch is read-only still: the \
             next store there is declined with no bit, entry or record (T043, run110)"
        );
        assert!(
            !gave_back,
            "the all-view open said every view came back while a region of the block ({region:#x}) is read-only still"
        );
        assert!(!protected && !clean, "the record is the whole of what of ours the block has");
        // The next write, with the block read-only by our hand at every region
        // again — the call's landing, which is where run110's fatal store came
        // from: the existing fallback opens the block on the record the give-back
        // kept, and the store goes on.
        assert!(set_read_only(block, block + 1), "read-only again, over both regions");
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
            g.clean.remove(block);
        }
        PROTECTED.clear(block);
        PUBLISHED.clear(block);
        if !protect_fallback() {
            eprintln!("VICTORY_PROTECT_FALLBACK=0: the fallback this test's second half is of is off");
            drop(views);
            return;
        }
        forget_terminal();
        let at = region + 0x3a0;
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view; the guards' fallback opens the block on the record.
        unsafe { (at as *mut u32).write(0x0430_0001) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(
            declined, 0,
            "the write at {at:#x} was declined: the block a give-back did not prove is read-only with the record the \
             give-back kept, and the fallback did not take it (T043)"
        );
        assert_eq!(protection_of(at), PAGE_READWRITE, "the store's page is writable, by the guards' own fallback");
        assert_eq!(terminals_in_test(), 0, "a store the guards took is no decline");
        assert!(
            !guarded(block, |g| g.desynced.contains(&block)),
            "the record the fallback opened the block on is given up"
        );
        drop(views);
    }

    /// T043 (2), the fixture is run110's: with the proof removed it reproduces
    /// the record the run died on — `gate=tail … desynced=false … regions=false/true`,
    /// a page read-only, owned, and nothing of the guards' saying so. The test is
    /// the exclusion of that line, and its failure prints the line it excluded.
    #[test]
    fn the_block_a_give_back_did_not_prove_is_not_declined_as_run110s_was() {
        let _seams = seams::armed();
        let (views, view, _block, region) = run110_shape();
        seams::arm_region_skipped(region);
        let _ = open_every_view(_block);
        forget_terminal();
        let at = region + 0x3a0;
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_0002) };
        let record = terminal_in_test();
        let declined = probe.declined();
        drop(probe);
        assert!(
            record.is_none() || record.is_some_and(|terminal| terminal.marks.desynced),
            "the store at {at:#x} was declined (declined={declined}) with nothing of the guards' saying why: the \
             fixture reproduced run110's record — {}",
            record.map_or_else(|| "no record at all".to_owned(), |terminal| terminal.line())
        );
        drop(views);
    }

    /// A block read-only by our hand with no bit, entry, covered fault, claim,
    /// clean note or record — a Δ without a record — over three regions, the page
    /// the write lands in the first. `read_write_pages` are the pages left
    /// writable, so the block is the shape run110's was: a region read-only, a
    /// region of the title's own beside it, and the write coming at the first.
    ///
    /// Returns the view (cleanup, however the test ends), the view's base, and
    /// the address the write is made at.
    fn delta_without_record(read_write_pages: &[usize]) -> (Views, usize, usize) {
        let (section, view) = one_view_one_shard(BLOCK);
        let views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        assert_eq!(guard(view, view + BLOCK), Some(vec![view / PAGE]), "the block's page, written");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "nothing written since");
        let mut old = 0;
        for &page in read_write_pages {
            // SAFETY: a view of ours; only these pages' protection changes.
            assert_ne!(
                unsafe { VirtualProtect((view + page * KERNEL_PAGE) as *const _, KERNEL_PAGE, PAGE_READWRITE, &mut old) },
                0,
                "the block split at page {page}"
            );
        }
        // (What a landed call and the open that raced it leave: the block
        // read-only with nothing of the guards' over it at all.)
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
            g.clean.remove(block);
            g.opened.remove(&block);
            g.desynced.remove(&block);
        }
        PROTECTED.clear(block);
        PUBLISHED.clear(block);
        // (The premises the door's predicate is written against, asserted before
        // the store: a failing fixture must fail here and not at the door.)
        let at = view + 0x3a0;
        assert!(!writable(at), "the premise: the page the write comes at is read-only");
        assert!(!PROTECTED.all(block, block + 1), "the premise: no bit of ours");
        assert!(guarded(block, |g| {
            !g.protected.contains(block)
                && !g.clean.contains(block)
                && !g.covered.contains(block)
                && !g.desynced.contains(&block)
                && !g.foreign.contains(&block)
                && !g.left_alone(block)
        }));
        assert!(!IN_FLIGHT.any(block, block + 1), "the premise: no protection call is over the block");
        assert!(elsewhere(block * BLOCK, BLOCK).is_empty(), "the premise: one view of these bytes");
        assert!(regions_of(block, false).any, "the premise: the region walk owns a region of the block");
        (views, view, at)
    }

    /// The `regions_at=` words the record must carry for `block`, built from the
    /// query itself: `base+size/protect/allocation`, one a region, at most
    /// three — a block with a fourth ends the list with `,more`. A test builds
    /// it here rather than reading it from the record, so the format is pinned
    /// independently of the print.
    fn regions_at_want(block: usize) -> String {
        use std::mem::size_of_val;
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
        let (start, end) = (block * BLOCK, (block + 1) * BLOCK);
        let mut at = start;
        let mut parts: Vec<String> = Vec::new();
        let mut more = false;
        while at < end {
            // SAFETY: plain data filled in by the query.
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a valid out pointer of the right size.
            assert_ne!(unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) }, 0, "a region of the block");
            let base = info.BaseAddress as usize;
            let region_end = base.saturating_add(info.RegionSize).min(end);
            assert!(region_end > at, "a region that advances the walk");
            if parts.len() == 3 {
                more = true;
                break;
            }
            parts.push(format!("{base:#x}+{:#x}/{:#x}/{:#x}", region_end - at, info.Protect, info.AllocationBase as usize));
            at = region_end;
        }
        format!("regions_at={}{}", parts.join(","), if more { ",more" } else { "" })
    }

    /// T043 (3), the door off — the switch's default, and the fail-closed answer.
    /// A Δ without a record is declined at the tail exactly as it is today, and
    /// the record now says which region of the block stayed read-only and whose
    /// it is: the question run110's record could not answer.
    #[test]
    fn the_door_off_declines_the_delta_at_the_tail_and_names_the_blocks_regions() {
        let _seams = seams::armed();
        forget_terminal();
        let before = door_resumed_in_test();
        let (views, view, at) = delta_without_record(&[1]);
        // (Armed after the fixture: `one_view_one_shard` disarms the seams.)
        seams::arm_delta_door(false);
        let block = view / BLOCK;
        // (Asked before the store: the probe below opens the page the write
        // faults on, and the record names the block as the decline found it.)
        let want = regions_at_want(block);
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_0003) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(
            declined, 1,
            "the write at {at:#x} was resumed with the door off: nothing of the guards' proves the block"
        );
        let record = terminal_in_test().expect("a declined write leaves its record");
        let line = record.line();
        assert_eq!(record.gate, Gate::Tail, "the Δ without a record is the tail's decline, as today");
        assert_eq!(terminals_in_test(), 1, "one decline, one record");
        assert!(!record.marks.desynced, "the premise: no record of an open says why the page is read-only");
        assert!(
            record.regions_any && !record.regions_all,
            "an owned region of the block is read-only still: the give-back that did not come"
        );
        assert_eq!(door_resumed_in_test(), before, "the door was not leaned on: it is off");
        assert!(
            line.contains(&want),
            "the record must name each region of the block as `{want}` — base+size/protect/allocation, so a run says \
             which one stayed read-only and whose it is (T043): {line}"
        );
        drop(views);
    }

    /// T043 (4), the door on: the same Δ is opened through the existing all-view
    /// open and the store resumes — counted once, and the block it opened is not
    /// another's and not one the guards are to leave alone.
    #[test]
    fn the_door_on_resumes_the_delta_and_counts_it_once() {
        let _seams = seams::armed();
        forget_terminal();
        let before = door_resumed_in_test();
        let (views, view, at) = delta_without_record(&[1]);
        // (Armed after the fixture: `one_view_one_shard` disarms the seams.)
        seams::arm_delta_door(true);
        let block = view / BLOCK;
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the door's all-view open.
        unsafe { (at as *mut u32).write(0x0430_0004) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(declined, 0, "the door did not open the Δ: the store at {at:#x} was declined with the door on");
        assert_eq!(protection_of(at), PAGE_READWRITE, "the page the store landed on is writable");
        assert_eq!(door_resumed_in_test(), before + 1, "the door's resumption is counted once");
        assert!(terminal_in_test().is_none(), "a store the door resumed is no decline and carries no record");
        let (foreign, left_alone, protected) =
            guarded(block, |g| (g.foreign.contains(&block), g.left_alone(block), g.protected.contains(block)));
        assert!(!foreign && !left_alone, "the door opened a block of another's, or one the guards are to leave alone");
        assert!(!protected, "a block the door opened is out of the guards' set until the next asking");
        drop(views);
    }

    /// T043 (4), the door's negative: a page read-only that is nothing of the
    /// walk's — a block of private memory, no view and no allocation of the
    /// title's — still declines, once, with the door on.
    #[test]
    fn the_door_refuses_a_page_that_is_not_ours() {
        let _seams = seams::armed();
        seams::arm_delta_door(true);
        forget_terminal();
        let before = door_resumed_in_test();
        let block_page = PrivateBlock::take();
        let at = block_page.0;
        let mut old = 0;
        // SAFETY: our page; only its protection changes.
        assert_ne!(unsafe { VirtualProtect(at as *const _, BLOCK, PAGE_READONLY, &mut old) }, 0);
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: read-only");
        assert!(
            !regions_of(at / BLOCK, false).any,
            "the premise: the walk owns nothing of the block"
        );
        let probe = DecliningProbe::arm(at, at + PAGE);
        // SAFETY: our page, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_0005) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(
            declined, 1,
            "the door resumed a store onto a page nothing of the guards' owns: a page read-only for a reason of its own"
        );
        assert_eq!(terminals_in_test(), 1, "one decline, one record");
        assert_eq!(door_resumed_in_test(), before, "the door was not leaned on: the block is not its to open");
        // (And it did not even try the block: `open_every_view` on a block
        // nothing of the walk's owns records a `desynced` on the way out — a
        // record of the guards' for memory that is nobody's — so the ownership
        // clause is what keeps the door off it, not the open's refusal.)
        let block = at / BLOCK;
        let record = terminal_in_test().expect("a declined write leaves its record");
        assert!(
            !record.marks.desynced,
            "the door reached a block nothing of the guards' owns: its record says `desynced`, and the next asking \
             would take that memory for the guards'"
        );
        assert!(!guarded(block, |g| g.desynced.contains(&block)), "and the shard carries the record");
    }

    /// T043 (5), the record's per-region print: `base+size/protect/allocation`
    /// for each region of the block, and a block with a fourth region ends the
    /// list with `,more` — the line stays bounded, and it answers which region
    /// stayed read-only and who owns it.
    #[test]
    fn a_terminal_record_names_the_blocks_regions_one_to_three() {
        let _seams = seams::armed();
        forget_terminal();
        let (views, view, at) = delta_without_record(&[1]);
        // (Armed after the fixture: `one_view_one_shard` disarms the seams.)
        seams::arm_delta_door(false);
        let block = view / BLOCK;
        let want = regions_at_want(block);
        assert_eq!(
            want.matches(',').count() + 1,
            3,
            "the fixture's block is three regions — the bound this half pins: {want}"
        );
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_0006) };
        let record = terminal_in_test();
        drop(probe);
        let record = record.expect("the Δ-without-record write leaves the record of its decline");
        let line = record.line();
        assert!(
            line.contains(&want),
            "the record must name the block's regions as `{want}` — base+size/protect/allocation, one a region (T043): {line}"
        );
        drop(views);
        // (A fourth region is not read out: the list ends with `,more`.)
        forget_terminal();
        let (views, view, at) = delta_without_record(&[1, 3]);
        // (Armed after the fixture: `one_view_one_shard` disarms the seams.)
        seams::arm_delta_door(false);
        let block = view / BLOCK;
        let want = regions_at_want(block);
        assert!(want.ends_with(",more"), "four regions must end the list with `,more`: {want}");
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_0007) };
        let record = terminal_in_test();
        drop(probe);
        let record = record.expect("the Δ-without-record write leaves the record of its decline");
        let line = record.line();
        assert!(
            line.contains(&want),
            "the record must bound the block's regions at three and say `,more` for a fourth, as `{want}` (T043): {line}"
        );
        drop(views);
    }

    /// T043 (7): the door's predicate is asked of the block, the page is what
    /// decides. A block with a region the walk owns beside a read-only region
    /// that is not ours — ownership at the block, the page nothing of ours — is
    /// admitted by `delta_without_record`, and `open_every_view` gives back the
    /// regions it owns and says every view came back. So the door must ask the
    /// page again after the open: resuming on the open's answer alone faults the
    /// same page for ever, and it would be the one resume in the handler that
    /// does not check the page. run110's block, one region further out.
    ///
    /// The block is private memory: pages 0..8 the census's (a view's, as far as
    /// the walk can tell — the walk's ownership is the census's, and the census
    /// can be wrong, which is run110's shape), pages 8..16 read-only and no
    /// view's, the write coming at the second.
    ///
    /// The door's resumptions are capped at one for the block
    /// ([`seams::arm_door_once`]): without the cap this fixture faults and is
    /// resumed for ever, and a suite that waits is no measurement.
    #[test]
    fn the_door_does_not_resume_a_page_that_is_not_the_walks() {
        let _seams = seams::armed();
        forget_terminal();
        let before = door_resumed_in_test();
        let block_page = PrivateBlock::take();
        let view = block_page.0;
        let block = view / BLOCK;
        let at = view + 8 * KERNEL_PAGE + 0x3a0;
        let mut old = 0;
        // SAFETY: our block; only the second half's protection changes.
        assert_ne!(
            unsafe { VirtualProtect((view + 8 * KERNEL_PAGE) as *const _, 8 * KERNEL_PAGE, PAGE_READONLY, &mut old) },
            0,
            "the block split: the page the write comes at read-only"
        );
        crate::inplace::title_memory_view(view, 8 * KERNEL_PAGE, 0x7465_7374, 0);
        // (The premises: the page is read-only and nothing of the guards' says
        // anything of the block; a region of it is the walk's.)
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: read-only");
        assert!(!writable(at), "the premise: not writable");
        assert!(regions_of(block, false).any, "the premise: a region of the block is the walk's");
        assert!(guarded(block, |g| {
            !g.protected.contains(block) && !g.clean.contains(block) && !g.desynced.contains(&block)
        }));
        // (The door on, and its resumptions capped: a door that resumed would
        // fault again and be resumed again, and the test must fail, not wait.)
        seams::arm_delta_door(true);
        seams::arm_door_once(block);
        let probe = DecliningProbe::arm(at, at + KERNEL_PAGE);
        // SAFETY: our page, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_0008) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(
            declined, 1,
            "the write at {at:#x} was not declined: the door resumed a store onto a page nothing of the guards' owns"
        );
        assert_eq!(
            door_resumed_in_test(),
            before,
            "the door resumed a store onto a page its open did not make writable: the one resume in the handler \
             that does not ask the page, and a fault for ever in a run with VICTORY_GUARD_DELTA_DOOR=1"
        );
        assert_eq!(terminals_in_test(), 1, "one decline, one record");
        let record = terminal_in_test().expect("a declined write leaves its record");
        assert_eq!(record.gate, Gate::Tail, "the page nothing of ours is the tail's decline");
        assert!(
            record.marks.desynced,
            "the block the door could not open is not recorded: the next store there is declined with nothing saying why"
        );
    }

    /// T043 (8): the off-lock rescue must prove the page too. A block read-only
    /// by our hand with the bit still set and the entry a landed call took away
    /// — the window's state — whose give-back comes back for the region it owns
    /// and not for the one the write comes at: `make_writable` answers true, the
    /// page stays read-only, and the store must not be resumed. The record it
    /// leaves is the block's only provenance, and `offlock=refused` is the word
    /// this return says it by.
    #[test]
    fn the_off_lock_rescue_keeps_the_record_when_the_give_back_does_not_prove_the_page() {
        let _seams = seams::armed();
        if !protect_off_lock() {
            eprintln!("VICTORY_PROTECT_OFFLOCK=0: the branch this test is of is off");
            return;
        }
        let (section, view) = one_view_one_shard(BLOCK);
        let views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        // A copy takes the block: read-only by our hand, guarded and clean.
        assert_eq!(guard(view, view + BLOCK), Some(vec![view / PAGE]), "the block's page, written");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "nothing written since");
        // The landing: the region at the block's start read-only still, the tail
        // given back — and the entry gone, the bit still set, as the window
        // leaves them.
        let mut old = 0;
        // SAFETY: a view of ours; only the tail's protection changes.
        assert_ne!(
            unsafe { VirtualProtect((view + 8 * KERNEL_PAGE) as *const _, 8 * KERNEL_PAGE, PAGE_READWRITE, &mut old) },
            0,
            "the block split in two regions"
        );
        {
            let mut g = Guards::lock(shard_of(block));
            g.protected.remove(block);
        }
        assert!(PROTECTED.any(block, block + 1), "the premise: the bit is set");
        assert!(guarded(block, |g| !g.protected.contains(block)), "the premise: no entry");
        assert_eq!(protection_of(view), PAGE_READONLY, "the premise: the page is read-only");
        // (The give-back's walk reads the start's region as not ours, so it gives
        // back nothing of it and answers `back` while the page stays read-only.)
        seams::arm_region_skipped(view);
        forget_terminal();
        let at = view + 0x3a0;
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_0009) };
        let declined = probe.declined();
        drop(probe);
        assert_eq!(declined, 1, "the write at {at:#x} was not declined: the rescue resumed onto a page it did not prove");
        let record = terminal_in_test().expect("a declined write leaves its record");
        assert_eq!(
            record.offlock,
            GiveBack::Refused,
            "the off-lock rescue resumed a store onto a page its give-back did not prove, and the record does not say so"
        );
        assert!(
            record.marks.desynced,
            "the block the rescue could not prove is not recorded: the next store there is declined with nothing saying why"
        );
        assert!(guarded(block, |g| g.desynced.contains(&block)), "and the shard carries the record");
    }

    // -----------------------------------------------------------------------
    // T043, run111 — the open that answered without the page, and the three
    // sites the first four did not cover.
    //
    // run111 (`2e7cc13e` in, 66 s, before the world) died writing 0x89c6ffe8
    // and its record reads `gate=tail … opened=1 refused=false writable=false
    // bit=false in-flight=false regions=false/true regions_at=0x89c60000+0x10000
    // /0x2/0x88af0000 door=0 … desynced=false`: an open's give-back counted the
    // block as given back, the page stayed read-only, and nothing of the
    // guards' says so. `opened` is `open_fault`'s count, so the give-back that
    // answered is its, and the record was cleared where the group answered
    // "back" as a whole (`:7019`) — the branch T043's conjunct (`:7054`) is not
    // asked on. The fixtures below are that answer, and the two sites beside it
    // (`apply_runs`'s tail, the `desynced` fallback's one-view give-back), each
    // with the give-back's walk reading a region as not ours
    // ([`seams::arm_region_skipped`]) while the walk that asks whether the
    // block came back sees it as it is — the proof the call sites take.
    // -----------------------------------------------------------------------

    /// The block run111's store was declined on, driven through the guards'
    /// calls: a copy's block — entry, bit and clean — split so that the region
    /// at the block's start is read-only and the tail has been given back.
    ///
    /// This is the state before the store, not its record: the open's
    /// give-back answers "back" for the block (the tail's region provides the
    /// walk's `any`), the page the store comes at stays read-only, the loop
    /// breaks at its own page check (`:8390`) and nothing of the guards' is
    /// left saying why — run111's `opened=1 … writable=false … desynced=false`.
    ///
    /// Returns the view (cleanup, however the test ends), the view's base, the
    /// block, and the page of the region the give-back does not reach.
    fn run111_shape() -> (Views, usize, usize, usize) {
        let (section, view) = one_view_one_shard(BLOCK);
        let views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        // A copy takes the block: read-only by our hand, guarded and clean.
        assert_eq!(guard(view, view + BLOCK), Some(vec![view / PAGE]), "the block's page, written");
        assert_eq!(guard(view, view + BLOCK), Some(Vec::new()), "nothing written since");
        assert_eq!(protection_of(view), PAGE_READONLY, "read-only by our hand");
        // The split: the region at the block's start read-only, the tail given
        // back — the landing a give-back that did not come back leaves.
        let mut old = 0;
        // SAFETY: a view of ours; only the tail's protection changes.
        assert_ne!(
            unsafe { VirtualProtect((view + 8 * KERNEL_PAGE) as *const _, 8 * KERNEL_PAGE, PAGE_READWRITE, &mut old) },
            0,
            "the block split in two regions"
        );
        assert_eq!(protection_of(view), PAGE_READONLY, "the region the write comes at, read-only");
        assert_eq!(protection_of(view + 8 * KERNEL_PAGE), PAGE_READWRITE, "the rest, given back");
        // (The premises: the copy's block — the entry and the bit still set, no
        // record — two regions, one of them read-only and owned.)
        assert!(PROTECTED.any(block, block + 1), "the premise: the bit is set");
        assert!(
            guarded(block, |g| g.protected.contains(block) && !g.desynced.contains(&block)),
            "the premise: the entry is the guards', and no record says otherwise"
        );
        let regions = regions_of(block, false);
        assert!(
            regions.any && !regions.all,
            "the premise: an owned region of the block is read-only — run111's `regions=false/true`"
        );
        (views, view, block, view)
    }

    /// T043 (9), run111's decline: the open's give-back counts the block as
    /// given back while the page the store came at stays read-only.
    ///
    /// The give-back was asked and answered for the block (`opened=1`), the
    /// page the store is in did not come back (`writable=false`), and the record
    /// of the open is cleared where the group answered "back" as a whole
    /// (`:7019`) — the branch T043's conjunct (`:7054`) never runs on, because
    /// it is asked only when the group's answer was "not all". The block is
    /// then read-only by our hand with no bit, no entry and **no record**:
    /// `desynced_block`'s provenance is exactly what is missing, so every store
    /// after it is declined the same way, with no evidence and no way back.
    /// The record must be kept, as the two refusal branches beside it keep it.
    ///
    /// run111's line (`gate=tail … opened=1 refused=false writable=false
    /// bit=false in-flight=false regions=false/true … desynced=false`) is what
    /// this fixture reproduces; the assertion that fails is the record's
    /// `desynced`.
    #[test]
    fn the_open_that_counted_a_block_it_did_not_prove_keeps_the_record() {
        let _seams = seams::armed();
        let (views, view, block, region) = run111_shape();
        // (The give-back's walk reads the start's region — the one the write
        // comes at — as not ours to touch, so it gives back the tail and
        // answers "back" while the page stays read-only.)
        seams::arm_region_skipped(region);
        forget_terminal();
        let at = region + 0x3a0;
        let probe = DecliningProbe::arm(view, view + BLOCK);
        // SAFETY: the view, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_000a) };
        let declined = probe.declined();
        drop(probe);
        let record = terminal_in_test().expect("a declined write leaves its record");
        assert_eq!(declined, 1, "the write at {at:#x} was not declined once: {}", record.line());
        assert_eq!(record.gate, Gate::Tail, "the give-back's page is the tail's decline: {}", record.line());
        assert_eq!(
            record.opened, 1,
            "the premise: the open's give-back counted the block as given back — run111's `opened=1`: {}",
            record.line()
        );
        assert!(
            !record.writable && !record.bit,
            "the premise: the page the store came at is read-only and the bit went with the give-back: {}",
            record.line()
        );
        assert!(
            matches!(record.came, Tail::Opened { made: 1, ended: Ended::NoChange, .. }),
            "the premise: the tail's `came_back` made one attempt and found no change of mapping — run111's \
             `came_back=1/5`: {}",
            record.line()
        );
        assert!(
            record.marks.desynced,
            "the block the give-back counted as opened ({block:#x}) is read-only at {at:#x} with no bit and no \
             entry, and the record does not say so: run111's line was `opened=1 … writable=false … \
             desynced=false`, and every store after it is declined with nothing to know it by: {}",
            record.line()
        );
        assert!(
            guarded(block, |g| g.desynced.contains(&block)),
            "and the shard carries no record of the block"
        );
        drop(views);
    }

    /// T043 (10), `apply_runs`' tail (`:6100`): the give-back of the blocks a
    /// protection call gave back, where the proof already is
    /// (`&& regions_writable(block)`).
    ///
    /// The state: the title's own split of a view's block (the tail read-only,
    /// the start writable) and a protection call over the block that Windows
    /// refuses, so the block is given back at the plan's tail. The give-back's
    /// walk reads the tail's region as not ours to touch and answers "back"
    /// while it stays read-only; the walk that asks whether the block came back
    /// sees it as it is, and the record must be kept. Removing the proof leaves
    /// nothing of the guards' saying the block is read-only — run110's state,
    /// one call on. (GREEN at HEAD; the mutation row is what it pins.)
    #[test]
    fn a_protection_calls_give_back_that_did_not_prove_the_block_keeps_the_record() {
        let _seams = seams::armed();
        if !protect_off_lock() {
            eprintln!("VICTORY_PROTECT_OFFLOCK=0: the block is given back under the lock, and the plan's tail is not reached");
            return;
        }
        let (section, view) = one_view_one_shard(BLOCK);
        let views = Views::take(section, &[(view, BLOCK)]);
        let block = view / BLOCK;
        // The title's own protection over the tail: the block is two regions
        // before the asking, and no call of the guards' has touched it.
        let mut old = 0;
        // SAFETY: a view of ours; only the tail's protection changes.
        assert_ne!(
            unsafe { VirtualProtect((view + 8 * KERNEL_PAGE) as *const _, 8 * KERNEL_PAGE, PAGE_READONLY, &mut old) },
            0,
            "the block split in two regions"
        );
        assert!(
            guarded(block, |g| !g.protected.contains(block) && !g.clean.contains(block)),
            "the premise: nothing of the guards' holds the block"
        );
        // (The call over the block is refused — so the block is given back at
        // the plan's tail, not noted — and its give-back's walk reads the
        // tail's region as not ours, so the give-back answers "back" and the
        // region stays read-only.)
        seams::arm_refused_call(block);
        seams::arm_region_skipped(view + 8 * KERNEL_PAGE);
        assert!(guard(view, view + BLOCK).is_some(), "the asking's call");
        let (protected, recorded) = guarded(block, |g| (g.protected.contains(block), g.desynced.contains(&block)));
        assert_eq!(
            protection_of(view + 8 * KERNEL_PAGE),
            PAGE_READONLY,
            "the premise: the region the give-back did not touch is read-only still"
        );
        assert!(!protected, "the block is given back: no entry of the guards' is left");
        assert!(
            recorded,
            "the give-back answered `back` for {block:#x} at the plan's tail while the region at {:#x} it did \
             not touch is read-only still, and no record of the block is kept: the next store there is declined \
             with nothing to know it by (T043, `apply_runs`:6100)",
            view + 8 * KERNEL_PAGE
        );
        drop(views);
    }

    /// T043 (11), the resume that asks the open and not the page (`:8360`): the
    /// group's give-back is refused and the all-view repair answers "every view
    /// came back" while the page the store came at is read-only still.
    ///
    /// The block is one the walk cannot see in full — private memory the census
    /// knows in part, as test 7's is (the walk's ownership is the census's, and
    /// the census can be wrong) — with the copy's entry on it as a landed call
    /// leaves it. Only the region the census knows is the walk's; the region the
    /// write comes at is not, so the repair's give-back answers "back" for the
    /// block and the page stays `PAGE_READONLY`. The store must not be resumed
    /// onto it: today the repair's answer is taken, the store faults again on
    /// the same page, and its decline says nothing of the guards'.
    ///
    /// (The gate is what tells the two apart: today the record is the *second*
    /// fault's, `gate=tail` with `loops=3`; with the check the first decline is
    /// `every-view-refused` with `loops=1`.)
    #[test]
    fn an_all_view_open_that_left_the_page_read_only_does_not_resume_the_store() {
        let _seams = seams::armed();
        forget_terminal();
        let block_page = PrivateBlock::take();
        let view = block_page.0;
        let block = view / BLOCK;
        let at = view + 8 * KERNEL_PAGE + 0x3a0;
        let mut old = 0;
        // SAFETY: our block; only the second half's protection changes.
        assert_ne!(
            unsafe { VirtualProtect((view + 8 * KERNEL_PAGE) as *const _, 8 * KERNEL_PAGE, PAGE_READONLY, &mut old) },
            0,
            "the block split: the page the write comes at read-only"
        );
        // (The first half is the walk's, as the census has it; the second is
        // nobody's, and read-only.)
        crate::inplace::title_memory_view(view, 8 * KERNEL_PAGE, 0x7465_7374, 0);
        // (The copy's entry, as a landed call leaves it: the block is the
        // guards' and the page is read-only with nothing else of theirs on it.)
        Guards::lock(shard_of(block)).protected.insert(block);
        assert_eq!(protection_of(at), PAGE_READONLY, "the premise: read-only");
        assert!(!writable(at), "the premise: not writable");
        assert!(!PROTECTED.any(block, block + 1), "the premise: no bit of ours");
        assert!(
            guarded(block, |g| g.protected.contains(block) && !g.desynced.contains(&block)),
            "the premise: the entry is the guards'"
        );
        assert!(regions_of(block, false).any, "the premise: a region of the block is the walk's");
        // (The group's give-back is refused — the handler's own refusal, once —
        // and the repair's, which follows, is not: it answers "every view came
        // back" and the page stays read-only.)
        seams::arm_failed_give_back(block);
        let probe = DecliningProbe::arm(at, at + KERNEL_PAGE);
        // SAFETY: our page, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_000b) };
        let declined = probe.declined();
        drop(probe);
        let record = terminal_in_test().expect("a declined write leaves its record");
        assert_eq!(terminals_in_test(), 1, "one decline, one record: {}", record.line());
        assert_eq!(declined, 1, "the write at {at:#x} landed in neither pass: {}", record.line());
        assert_eq!(
            record.gate,
            Gate::EveryViewRefused,
            "the all-view repair resumed the store onto a page it did not make writable, and the store faulted \
             again and was declined at the tail with nothing of the guards' saying why: the resume after an open \
             must ask the page, as the door's does (T043, `:8360`): {}",
            record.line()
        );
        assert!(
            record.marks.desynced,
            "the block the repair could not open is not recorded: the next store there is declined with nothing \
             saying why: {}",
            record.line()
        );
    }

    /// The block the `desynced` fallback takes a one-view give-back on: private
    /// memory the census knows in two regions with a hole between them — the
    /// shape `read_only_block` documents (a view the host has unmapped in part
    /// leaves views of the block and a hole between them) — read-only at both
    /// regions, with the record and nothing else of the guards' on it.
    ///
    /// Returns the block (cleanup, however the test ends), its base, the
    /// first (read-only) region's start, and the address the write comes at.
    fn fallback_shape() -> (PrivateBlock, usize, usize, usize) {
        use windows_sys::Win32::System::Memory::MEM_DECOMMIT;
        let block_page = PrivateBlock::take();
        let view = block_page.0;
        let block = view / BLOCK;
        let mut old = 0;
        // The hole: the middle of the block given back to the reservation, as a
        // view unmapped in part leaves it — two committed regions and nothing
        // between them.
        // SAFETY: our block; only the middle's commit goes.
        assert_ne!(
            unsafe { VirtualFree((view + 4 * KERNEL_PAGE) as *mut _, 4 * KERNEL_PAGE, MEM_DECOMMIT) },
            0,
            "the hole between the two regions"
        );
        // SAFETY: our block; only the two committed halves' protection changes.
        assert_ne!(
            unsafe { VirtualProtect(view as *const _, 4 * KERNEL_PAGE, PAGE_READONLY, &mut old) },
            0,
            "the first region read-only"
        );
        // SAFETY: as above.
        assert_ne!(
            unsafe { VirtualProtect((view + 8 * KERNEL_PAGE) as *const _, 8 * KERNEL_PAGE, PAGE_READONLY, &mut old) },
            0,
            "the second region read-only"
        );
        // (The whole block the census's, one view: each committed half's
        // `shown_bytes` is then its own length — the walk's ownership is the
        // census's — and the block is shown at one address, so nothing of it is
        // another view's.)
        crate::inplace::title_memory_view(view, BLOCK, 0x7465_7374, 0x1_0000);
        // (The record, as an open whose give-back was refused leaves it.)
        Guards::lock(shard_of(block)).desynced.insert(block);
        let at = view + 0x3a0;
        // (The premises the branch is entered on: read-only exactly at every
        // region of the walk's, and the record with nothing else of ours.)
        assert!(!PROTECTED.any(block, block + 1), "the premise: no bit of ours");
        assert!(
            read_only_block(block, at),
            "the premise: the block is read-only at every committed region of the walk's, with a hole between"
        );
        assert!(
            guarded(block, |g| desynced_block(g, block)),
            "the premise: the record, and nothing else of the guards' on the block"
        );
        let regions = regions_of(block, false);
        assert!(regions.any && !regions.all, "the premise: an owned region of the block is read-only");
        (block_page, view, view, at)
    }

    /// T043 (12), the `desynced` fallback's one-view give-back (`:8517`): the
    /// site the last verdict named and left unpinned, which still clears on
    /// `make_writable`'s answer alone.
    ///
    /// The block is `fallback_shape`'s: two committed regions of the walk's
    /// with a hole between them, read-only, recorded. The give-back's walk
    /// reads the first region as not ours to touch and gives back the second,
    /// so it answers "back" while the page the write comes at stays read-only;
    /// the fallback must not clear the record and resume the store onto it. The
    /// record it leaves is the block's only provenance, and `fallback=refused`
    /// is the word this return says it by.
    #[test]
    fn the_desynced_fallback_keeps_the_record_when_the_give_back_does_not_prove_the_page() {
        let _seams = seams::armed();
        if !protect_fallback() {
            eprintln!("VICTORY_PROTECT_FALLBACK=0: the branch this test is of is off");
            return;
        }
        let (block_page, view, region, at) = fallback_shape();
        let block = view / BLOCK;
        // (The give-back's walk reads the first region — the one the write
        // comes at — as not ours to touch, so it gives back the second and
        // answers "back" while the page stays read-only.)
        seams::arm_region_skipped(region);
        forget_terminal();
        let probe = DecliningProbe::arm(at, at + KERNEL_PAGE);
        // SAFETY: our page, opened by the probe once the guards decline.
        unsafe { (at as *mut u32).write(0x0430_000c) };
        let declined = probe.declined();
        drop(probe);
        let record = terminal_in_test().expect("a declined write leaves its record");
        assert_eq!(terminals_in_test(), 1, "one decline, one record: {}", record.line());
        assert_eq!(declined, 1, "the write at {at:#x} landed in neither pass: {}", record.line());
        assert_eq!(
            record.fallback,
            GiveBack::Refused,
            "the fallback's one-view give-back answered `back` for {block:#x} while the region at {region:#x} it \
             did not touch is read-only still, the record was cleared on that one answer, and the store was \
             resumed onto the page: run110's state, one site on (T043, `:8517`): {}",
            record.line()
        );
        assert!(
            record.marks.desynced,
            "the block the fallback could not prove is not recorded: the next store there is declined with \
             nothing saying why: {}",
            record.line()
        );
        drop(block_page);
    }
}

#[cfg(test)]
mod mapping_tests {
    use super::{title_memory_reading, title_memory_remapping};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    /// A change of mapping waits for a read in place that is under way, and
    /// a read in place waits for a change of mapping.
    #[test]
    fn reads_in_place_and_remappings_wait_for_each_other() {
        // A reader holds; the change does not begin until it lets go.
        let changed = Arc::new(AtomicBool::new(false));
        let reading = title_memory_reading();
        let (began, wait) = mpsc::channel();
        let change = {
            let changed = changed.clone();
            std::thread::spawn(move || {
                began.send(()).unwrap();
                let _changing = title_memory_remapping();
                changed.store(true, Ordering::SeqCst);
            })
        };
        wait.recv().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(!changed.load(Ordering::SeqCst), "the mapping changed under a read in place");
        drop(reading);
        change.join().unwrap();
        assert!(changed.load(Ordering::SeqCst));
        // A change holds; the read does not begin until it is done.
        let read = Arc::new(AtomicBool::new(false));
        let changing = title_memory_remapping();
        let (began, wait) = mpsc::channel();
        let reader = {
            let read = read.clone();
            std::thread::spawn(move || {
                began.send(()).unwrap();
                let _reading = title_memory_reading();
                read.store(true, Ordering::SeqCst);
            })
        };
        wait.recv().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(!read.load(Ordering::SeqCst), "a read in place began during a change of mapping");
        drop(changing);
        reader.join().unwrap();
        assert!(read.load(Ordering::SeqCst));
    }
}

#[cfg(test)]
mod many_askers_tests {
    use super::{PAGE, writes};
    use windows_sys::Win32::System::Memory::*;

    /// Threads that write pages and ask about overlapping ranges at the same
    /// time: whoever wrote a page before asking is told of that write (by
    /// its own asking or by one that took the kernel's answer before it).
    #[test]
    fn no_write_is_lost_between_askers() {
        const MEM_WRITE_WATCH: u32 = 0x20_0000;
        const PAGES: usize = 48;
        const THREADS: usize = 8;
        // SAFETY: a reservation of our own, freed at the end.
        let at = unsafe {
            VirtualAlloc(std::ptr::null(), PAGES * PAGE, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE)
        } as usize;
        assert!(at != 0 && at.is_multiple_of(PAGE));
        std::thread::scope(|s| {
            for t in 0..THREADS {
                s.spawn(move || {
                    let mut last = [0u64; PAGES];
                    let mut seed = t as u64 * 7919 + 1;
                    let mut next = |n: usize| {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        (seed >> 33) as usize % n
                    };
                    for _ in 0..4000 {
                        let page = next(PAGES);
                        let from = page - next(page.min(12) + 1);
                        let to = page + 1 + next((PAGES - page).min(12));
                        // SAFETY: committed memory of ours; what the racing
                        // writers leave in it does not matter.
                        unsafe { ((at + page * PAGE + t * 8) as *mut u64).write_volatile(1) };
                        let (now, written) = writes(at + from * PAGE, at + to * PAGE, false).expect("write-watched");
                        let number = written.iter().find(|w| w.0 == at / PAGE + page).map_or(0, |w| w.1);
                        assert!(number > last[page], "page {page}: {number} is not after {}", last[page]);
                        for l in &mut last[from..to] {
                            *l = now;
                        }
                    }
                });
            }
        });
        // SAFETY: the reservation made above.
        unsafe { VirtualFree(at as *mut _, 0, MEM_RELEASE) };
    }

    /// The same of view memory, which is guarded: what its bits answer
    /// misses no write either, however often blocks are opened and guarded
    /// again between.
    #[test]
    fn no_write_to_views_is_lost_between_askers() {
        writes_to_views_are_not_lost::<1>(0);
    }

    /// The same with blocks that rest after a write ([`super::rest`]).
    #[test]
    fn no_write_to_resting_views_is_lost_between_askers() {
        writes_to_views_are_not_lost::<1>(50);
        writes_to_views_are_not_lost::<3>(50);
    }

    /// The same of pages shown at three addresses, each of which has copies
    /// of its own: a write through any of them, or put past the guards, is
    /// told at all. A fourth view comes and goes meanwhile, and is written
    /// too. (The first assertion fails within a few rounds if a guard holds
    /// for one address only, `VICTORY_VIEW_GUARD=0`.)
    #[test]
    fn no_write_through_another_view_is_lost_between_askers() {
        writes_to_views_are_not_lost::<3>(0);
    }

    fn writes_to_views_are_not_lost<const VIEWS: usize>(rest: u64) {
        let rest = std::time::Duration::from_micros(rest);
        const PAGES: usize = 12;
        const THREADS: usize = 8;
        // SAFETY: views of a section of our own.
        let (section, all): (usize, [usize; VIEWS]) = unsafe {
            let section = CreateFileMappingW(
                -1isize as _,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                (PAGES * PAGE) as u32,
                std::ptr::null(),
            );
            crate::title_memory_section(section as usize, (PAGES * PAGE) as u64, true);
            let all = std::array::from_fn(|_| {
                let at = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, PAGES * PAGE).Value as usize;
                assert!(at != 0 && at.is_multiple_of(PAGE));
                super::title_memory_remapped(at, PAGES * PAGE);
                crate::title_memory_view(at, PAGES * PAGE, section as usize, 0);
                at
            });
            (section as usize, all)
        };
        let by_bits = std::sync::atomic::AtomicUsize::new(0);
        let past = std::sync::atomic::AtomicUsize::new(0);
        let title_beside = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            if VIEWS > 1 {
                s.spawn(move || {
                    super::REST_IN_TEST.set(rest);
                    let mut last = [0u64; VIEWS];
                    for round in 0..300usize {
                        let (page, asked) = (round * 5 % PAGES, round % VIEWS);
                        // SAFETY (all): a view of one page of the section,
                        // this thread's alone.
                        let one = unsafe {
                            MapViewOfFile(section as _, FILE_MAP_WRITE, 0, (page * PAGE) as u32, PAGE).Value as usize
                        };
                        assert_ne!(one, 0);
                        super::title_memory_remapped(one, PAGE);
                        crate::title_memory_view(one, PAGE, section, (page * PAGE) as u64);
                        unsafe { ((one + THREADS * 8) as *mut u64).write_volatile(round as u64) };
                        let (now, written) =
                            writes(all[asked] + page * PAGE, all[asked] + (page + 1) * PAGE, true).expect("a view");
                        let number = written.first().map_or(0, |w| w.1);
                        assert!(number > last[asked], "page {page}, through a new view: {number} is not after {}", last[asked]);
                        last[asked] = now.max(last[asked]);
                        {
                            let _changing = super::title_memory_remapping();
                            super::title_memory_unmapping(one, PAGE);
                            unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: one as *mut _ }) };
                        }
                        last = [last[asked]; VIEWS];
                    }
                });
            }
            for t in 0..THREADS {
                let (by_bits, past, title_beside) = (&by_bits, &past, &title_beside);
                s.spawn(move || {
                    super::REST_IN_TEST.set(rest);
                    let mut last = [[0u64; PAGES]; VIEWS];
                    let mut seed = t as u64 * 7919 + 1;
                    let mut next = |n: usize| {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        (seed >> 33) as usize % n
                    };
                    for _ in 0..500 {
                        let page = next(PAGES);
                        let from = page - next(page.min(3) + 1);
                        let to = page + 1 + next((PAGES - page).min(3));
                        // Written through one view, asked about at another.
                        let (through, asked) = (all[next(VIEWS)], next(VIEWS));
                        #[allow(unused_assignments)]
                        let mut how = 0;
                        let (at, last) = (all[asked], &mut last[asked]);
                        if next(4) != 0 {
                            // As in the test above, or after a word of ours,
                            // or past the guard.
                            let word = through + page * PAGE + t * 8;
                            // SAFETY (both): as above.
                            // (Waited for: other tests hold changes of mapping.)
                            // (Some as a copy of the title's, or a store of it, does.)
                            if next(3) == 0
                                && super::put_beside(word / PAGE, 1, |delta| unsafe {
                                    (word.wrapping_add(delta) as *mut u64).write_volatile(3);
                                }) == super::Beside::Done
                            {
                                title_beside.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let (now, written) = writes(at + from * PAGE, at + to * PAGE, true).expect("a view");
                                let number = written.iter().find(|w| w.0 == at / PAGE + page).map_or(0, |w| w.1);
                                assert!(number > last[page], "page {page}, beside: {number} is not after {}", last[page]);
                                for l in &mut last[from..to] {
                                    *l = now;
                                }
                                continue;
                            }
                            let reading = (next(3) == 0).then(super::title_memory_reading);
                            how = usize::from(reading.is_some());
                            let beside = reading.as_ref().and_then(|_| crate::inplace::beside(word, 8));
                            if let Some(to) = beside {
                                unsafe { (to as *mut u64).write_volatile(2) };
                                super::landed_beside(&[word / 4096], &[(word, 8)]);
                                past.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                assert_eq!(unsafe { (word as *const u64).read_volatile() }, 2, "put elsewhere");
                            } else {
                                how += 2;
                                if next(4) == 0 {
                                    super::writing(word, 8);
                                    how += 4;
                                }
                                unsafe { (word as *mut u64).write_volatile(1) };
                            }
                        } else {
                            // Nothing written: what is asked counts as before.
                            by_bits.fetch_add(
                                usize::from(super::published(at + from * PAGE, at + to * PAGE)),
                                std::sync::atomic::Ordering::Relaxed,
                            );
                            let (now, _) = writes(at + from * PAGE, at + to * PAGE, true).expect("a view");
                            for l in &mut last[from..to] {
                                *l = now;
                            }
                            continue;
                        }
                        let (now, written) = writes(at + from * PAGE, at + to * PAGE, true).expect("a view");
                        let number = written.iter().find(|w| w.0 == at / PAGE + page).map_or(0, |w| w.1);
                        assert!(
                            number > last[page],
                            "{VIEWS} views, page {page}, through {:x} ({how}), asked at {:x}: {number} is not after {}",
                            through / PAGE + page,
                            at / PAGE + page,
                            last[page]
                        );
                        for l in &mut last[from..to] {
                            *l = now;
                        }
                    }
                });
            }
        });
        assert!(by_bits.into_inner() > 0, "the bits answered none");
        assert!(past.into_inner() > 0, "nothing was put past the guards");
        assert!(title_beside.into_inner() > 0, "nothing of the title's was put in beside the guards");
        // (The view stays: at its address other tests' memory would be told
        // of these writes.)
    }

    /// A range of a placeholder with views in it is known whole, its holes
    /// among it, until something is mapped into one, unmapped from it or
    /// allocated there. A hole that is no placeholder's is asked about.
    #[test]
    fn holes_are_known_until_the_runtime_tells() {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        const BLOCKS: usize = 8;
        // SAFETY (all): a placeholder and a section of our own, which stay.
        let (at, section) = unsafe {
            let at = VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                BLOCKS * PAGE,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            ) as usize;
            let section =
                CreateFileMappingW(-1isize as _, std::ptr::null(), PAGE_READWRITE, 0, (BLOCKS * PAGE) as u32, std::ptr::null());
            (at, section)
        };
        super::title_memory_placeholder(at, BLOCKS * PAGE);
        let map = |block: usize| unsafe {
            let to = at + block * PAGE;
            VirtualFree(to as *mut _, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER);
            let view = MapViewOfFile3(
                section,
                GetCurrentProcess(),
                to as *const _,
                (block * PAGE) as u64,
                PAGE,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            );
            assert_eq!(view.Value as usize, to);
            super::title_memory_remapped(to, PAGE);
        };
        map(1);
        map(5);
        let hole = |block| super::placeholder(block) || super::told_hole_end(block) > block;
        assert!(hole(at / PAGE) && hole(at / PAGE + 7) && !hole(at / PAGE + 5));
        let end = at + BLOCKS * PAGE;
        let ask = |since: u64| -> (u64, Vec<usize>) {
            let (now, written) = writes(at, end, true).expect("a view");
            (now, written.into_iter().filter(|w| w.1 > since).map(|w| w.0 - at / PAGE).collect())
        };
        let (first, all) = ask(0);
        assert_eq!(all, (0..BLOCKS).collect::<Vec<_>>());
        assert!(super::published(at, end), "with its holes");
        // Written; mapped into; unmapped.
        unsafe { ((at + 5 * PAGE) as *mut u8).write_volatile(1) };
        assert!(!super::published(at, end));
        let (second, all) = ask(first);
        assert_eq!(all, [5]);
        map(2);
        assert!(!super::published(at, end));
        let (third, all) = ask(second);
        assert_eq!(all, [2]);
        unsafe { ((at + 2 * PAGE) as *mut u8).write_volatile(1) };
        let (fourth, all) = ask(third);
        assert_eq!(all, [2]);
        super::title_memory_unmapping(at + 5 * PAGE, PAGE);
        unsafe {
            let view = MEMORY_MAPPED_VIEW_ADDRESS { Value: (at + 5 * PAGE) as *mut _ };
            UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER);
        }
        let (fifth, all) = ask(fourth);
        assert_eq!(all, [5]);
        assert!(super::published(at, end));
        // Told of memory there, though there is none: asked about again.
        super::title_memory_allocated(at, PAGE);
        assert!(!super::published(at, end));
        let (_, all) = ask(fifth);
        assert_eq!(all, []);
        // A reservation of the ordinary kind is no placeholder.
        let plain = unsafe { VirtualAlloc(std::ptr::null(), PAGE, MEM_RESERVE, PAGE_NOACCESS) } as usize;
        assert!(!super::placeholder(plain / PAGE));
        super::look_at_holes();
        assert!(!super::published(at, end), "block 0 stays asked about");
        assert!(super::published(at + PAGE, end), "the others are as they were");
        super::title_memory_unmapping(at, BLOCKS * PAGE);
        super::title_memory_freed(at, BLOCKS * PAGE);
    }

    /// Pages mapped into a placeholder, written and unmapped again, each by a
    /// thread of its own as the runtime does it, while others ask about all
    /// of it: what was written, and that a page came or went, is told to
    /// whoever asks after it, and blocks are known by their bits meanwhile.
    #[test]
    fn no_mapping_is_lost_between_askers() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        const BLOCKS: usize = 12;
        // SAFETY (all): a placeholder and a section of our own, which stay.
        let (at, section) = unsafe {
            let at = VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                BLOCKS * PAGE,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            ) as usize;
            for block in 0..BLOCKS - 1 {
                VirtualFree((at + block * PAGE) as *mut _, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER);
            }
            let section =
                CreateFileMappingW(-1isize as _, std::ptr::null(), PAGE_READWRITE, 0, (BLOCKS * PAGE) as u32, std::ptr::null());
            (at, section as usize)
        };
        let end = at + BLOCKS * PAGE;
        super::title_memory_placeholder(at, BLOCKS * PAGE);
        let (stop, by_bits) = (AtomicBool::new(false), AtomicUsize::new(0));
        let number = |written: &[(usize, u64)], block: usize| written.iter().find(|w| w.0 == at / PAGE + block).map_or(0, |w| w.1);
        std::thread::scope(|s| {
            let mappers: Vec<_> = (0..4usize)
                .map(|t| {
                    let number = &number;
                    s.spawn(move || {
                        for round in 0..120 {
                            let block = t * 3 + round % 3;
                            let to = at + block * PAGE;
                            let (before, _) = writes(at, end, true).expect("a view");
                            unsafe {
                                let view = MapViewOfFile3(
                                    section as _,
                                    GetCurrentProcess(),
                                    to as *const _,
                                    (block * PAGE) as u64,
                                    PAGE,
                                    MEM_REPLACE_PLACEHOLDER,
                                    PAGE_READWRITE,
                                    std::ptr::null_mut(),
                                    0,
                                );
                                assert_eq!(view.Value as usize, to);
                                super::title_memory_remapped(to, PAGE);
                                (to as *mut u8).write_volatile(round as u8);
                            }
                            let (mapped, written) = writes(at, end, true).expect("a view");
                            assert!(number(&written, block) > before, "mapped and written: not told");
                            unsafe { ((to + 9) as *mut u8).write_volatile(round as u8) };
                            let (again, written) = writes(to, to + PAGE, true).expect("a view");
                            assert!(number(&written, block) > mapped, "written again: not told");
                            super::title_memory_unmapping(to, PAGE);
                            unsafe {
                                let view = MEMORY_MAPPED_VIEW_ADDRESS { Value: to as *mut _ };
                                assert_ne!(UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER), 0);
                            }
                            let _ = again;
                        }
                    })
                })
                .collect();
            for t in 0..3usize {
                let (stop, by_bits) = (&stop, &by_bits);
                s.spawn(move || {
                    let mut k = t;
                    while !stop.load(Ordering::Relaxed) {
                        k = (k * 5 + 3) % 64;
                        let (from, to) = (at + k % 6 * PAGE, end - k / 8 % 5 * PAGE);
                        by_bits.fetch_add(usize::from(super::published(from, to)), Ordering::Relaxed);
                        assert!(writes(from, to, true).is_some());
                    }
                });
            }
            let failed = mappers.into_iter().map(|m| m.join()).filter(Result::is_err).count();
            stop.store(true, Ordering::Relaxed);
            assert_eq!(failed, 0);
        });
        assert!(by_bits.into_inner() > 0, "the bits answered none");
        // All unmapped: known whole, and nothing but holes.
        writes(at, end, true).expect("a view");
        assert!(super::published(at, end));
        super::title_memory_unmapping(at, BLOCKS * PAGE);
        super::title_memory_freed(at, BLOCKS * PAGE);
    }

    /// A block's bit goes with everything that makes it the title's to write,
    /// or forgets it.
    #[test]
    fn bits_go_with_the_guard() {
        // SAFETY: a view of a section of our own, which stays.
        let at = unsafe {
            let section =
                CreateFileMappingW(-1isize as _, std::ptr::null(), PAGE_READWRITE, 0, (2 * PAGE) as u32, std::ptr::null());
            MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, 2 * PAGE).Value as usize
        };
        let end = at + 2 * PAGE;
        let takes: [&dyn Fn(); 4] = [
            &|| super::title_memory_remapped(at, PAGE),
            // SAFETY: the view.
            &|| unsafe { ((at + 8) as *mut u8).write_volatile(1) },
            &|| super::writing(at, 1),
            // (Told again, as of a view mapped there next: it is read-only.)
            &|| {
                super::title_memory_unmapping(at, PAGE);
                assert!(!super::published(at, end), "forgotten");
                super::title_memory_remapped(at, PAGE);
                let mut old = 0;
                // SAFETY: the view.
                unsafe { VirtualProtect(at as *const _, PAGE, PAGE_READWRITE, &mut old) };
            },
        ];
        for (i, take) in takes.iter().enumerate() {
            writes(at, end, true).expect("a view");
            assert!(super::published(at, end), "{i}");
            take();
            assert!(!super::published(at, end), "{i}");
            assert!(super::published(at + PAGE, end), "{i}: the other block");
        }
        // (The protection is asked of Windows with the shard's lock given back
        // — `VICTORY_PROTECT_OFFLOCK`, the default — and the block noted clean
        // at the next one: clean is read-only, and nothing is left claimed.
        // A block left open for a fault of its own — hot, or resting — is
        // neither, and is as it was.)
        writes(at, end, true).expect("a view");
        let block = at / PAGE;
        let g = super::Guards::lock(super::shard_of(block));
        assert!(!g.protecting.contains_key(&block), "a claim left behind");
        if g.clean.contains(block) {
            // SAFETY: plain data filled in by the query.
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a valid out pointer of the right size.
            unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
            assert_eq!(info.Protect, PAGE_READONLY, "clean, though the lock was given back before the call");
        }
        drop(g);
        super::title_memory_unmapping(at, 2 * PAGE);
    }

    /// A range's bits are all of its blocks', whatever lies beside them.
    #[test]
    fn bits_of_ranges() {
        static BITS: super::Bits = super::Bits::new();
        let blocks = [0usize, 1, 63, 64, 65, 127, 128, 200, 65535, 65536, 65537, 1 << 20, (1 << 31) - 1];
        for &b in &blocks {
            assert!(!BITS.all(b, b + 1));
            BITS.set(b);
            assert!(BITS.all(b, b + 1));
        }
        assert!(BITS.all(0, 2) && BITS.all(63, 66) && BITS.all(127, 129) && BITS.all(65535, 65538));
        assert!(!BITS.all(0, 3) && !BITS.all(62, 64) && !BITS.all(65534, 65536) && !BITS.all(5, 5));
        for b in 300..700 {
            BITS.set(b);
        }
        assert!(BITS.all(300, 700) && !BITS.all(299, 700) && !BITS.all(300, 701));
        BITS.clear(511);
        assert!(!BITS.all(300, 700) && BITS.all(300, 511) && BITS.all(512, 700));
        assert!(!BITS.all(1 << 40, (1 << 40) + 1), "outside the address space");
    }
}

/// The epoch verifier's tests — and the collector verifier's, whose checks are
/// counted in the same [`EPOCH`]. Those counters are one set for the process, so
/// these run one thread at a time (`--test-threads=1`, as the gate runs them):
/// another test's verification, of another test's spans, would be counted
/// between a read here and its assertion.
#[cfg(test)]
mod epoch_tests {
    use super::*;

    /// A journal of our own: the askings' notes and their summaries, without
    /// the one the process shares.
    fn journal() -> Journal {
        Journal {
            written: BTreeMap::new(),
            parts: std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::new()),
            ahead: Vec::new(),
            ahead_asked: 0,
            kept: false,
            region_last: Vec::new(),
            piece_last: Vec::new(),
            block_last: Vec::new(),
        }
    }

    /// A page number of a title address of ours (the journal's are of `PAGE`).
    const AT: usize = 0x6f2e_0000;

    #[test]
    fn a_span_is_untouched_until_a_write_in_it_is_noted() {
        let mut j = journal();
        let (first, next) = (AT / PAGE, AT / PAGE + 1);
        // Taken whole at asking 7.
        j.summarise(first, 7);
        assert!(j.untouched(AT, AT + PAGE, 7));
        assert!(!j.untouched(AT, AT + PAGE, 6), "a write after the copy took it");
        assert!(!j.untouched(AT, AT + PAGE, 0), "nothing is known before one was taken");
        // A write in the block after, at asking 8: the span that holds it is
        // not untouched, and the block before it is.
        j.summarise(next, 8);
        assert!(j.untouched(AT, AT + PAGE, 7));
        assert!(!j.untouched(AT, AT + 2 * PAGE, 7));
        assert!(!j.untouched(AT + PAGE, AT + 2 * PAGE, 7));
        // Noted again by a later asking: the write of before is not newer.
        j.summarise(next, 9);
        assert!(!j.untouched(AT + PAGE, AT + 2 * PAGE, 8));
        assert!(j.untouched(AT + PAGE, AT + 2 * PAGE, 9));
    }

    #[test]
    fn a_write_elsewhere_in_the_region_is_told_apart_by_the_blocks() {
        let mut j = journal();
        let first = AT / PAGE;
        j.summarise(first, 7);
        // Another heap's block, 100 blocks (6.5 MB) on: the same 64 MiB
        // region, no part of our span.
        j.summarise(first + 100, 9);
        assert_eq!(j.region_last[first / (REGION / PAGE)], 9);
        // The region says something was written, the span's blocks say not
        // in it.
        assert!(j.untouched(AT, AT + PAGE, 7));
        assert!(j.untouched(AT, AT + 2 * PAGE, 7));
        // A span that reaches the block that was written is not.
        assert!(!j.untouched(AT, AT + 101 * PAGE, 7));
    }

    /// A 64 MiB region that has had a write elsewhere says nothing of the
    /// 32 MB envelope in it: the 4 MiB pieces do, and only the blocks of the
    /// pieces that had are read (a span's region that had sent every one of
    /// its 512 blocks to be read, at 8 bytes each, to answer a question about
    /// three loads' worth of address space).
    #[test]
    fn a_write_elsewhere_in_the_region_is_told_apart_by_the_pieces() {
        let mut j = journal();
        // (The start of a 64 MiB region of its own, so the writes below stay
        // in one.)
        let first = (AT / PAGE / (REGION / PAGE) + 1) * (REGION / PAGE);
        let at = first * PAGE;
        let piece = PIECE / PAGE; // 64 blocks
        j.summarise(first, 7);
        // Another heap's block, in the region's twelfth piece (48 MB on): no
        // part of a span of its first eight pieces.
        j.summarise(first + 12 * piece, 9);
        assert_eq!(j.region_last[first / (REGION / PAGE)], 9);
        assert_eq!(j.piece_last[(first + 12 * piece) / piece], 9);
        // The region says something was written, the span's pieces say not in
        // it — and no block of it is read to find that out.
        assert!(j.untouched(at, at + 8 * PIECE, 7));
        // A write in the span's fourth piece at 11, past its first block.
        j.summarise(first + 3 * piece + 5, 11);
        assert!(!j.untouched(at, at + 8 * PIECE, 7));
        // (The pieces after it have nothing newer: their blocks are not read
        // either.)
        assert!(j.untouched(at + 4 * PIECE, at + 8 * PIECE, 7));
        // A span of the piece that had, past the block that had: its own
        // blocks say, and they are read.
        assert!(j.untouched(at + 3 * PIECE + 6 * PAGE, at + 4 * PIECE, 7));
        assert!(!j.untouched(at + 3 * PIECE + 5 * PAGE, at + 4 * PIECE, 7));
        assert!(
            !j.untouched(at + 3 * PIECE + 5 * PAGE, at + 3 * PIECE + 6 * PAGE, 6),
            "and at the asking before it"
        );
    }

    /// The summaries are asked before the published bits, though both must
    /// hold: a span the journal has seen written is answered without the bits
    /// being walked over it (`published` reads a word a 64 blocks: 46 of them
    /// over a 182 MB envelope, on every ask).
    #[test]
    fn a_span_the_journal_has_seen_written_is_answered_without_the_bits() {
        let mut j = journal();
        let first = AT / PAGE;
        j.summarise(first, 7);
        j.summarise(first + 1, 9);
        assert!(!j.untouched(AT, AT + 2 * PAGE, 7));
        // (And `untouched_since` says no for it whatever the bits say: the
        // memory here is nobody's view, so no block of it is published.)
        assert!(!untouched_since(AT, AT + 2 * PAGE, 7));
    }

    #[test]
    fn a_span_outside_the_summaries_is_never_answered() {
        let mut j = journal();
        j.summarise(AT / PAGE, 7);
        // Never grown to the address: nothing is known of the regions there.
        assert!(!j.untouched(0x7fff_0000_0000, 0x7fff_0000_0000 + PAGE, 7));
        assert!(!j.untouched(0x7fff_f000_0000, 0x7fff_f000_0000 + PAGE, 7));
        // A span that runs past the blocks the summary holds is not answered
        // from them, whatever its region says.
        let mut capped = journal();
        capped.summarise(3, 9);
        assert!(capped.untouched(0, PAGE, 7), "block 0 was never written");
        assert!(!capped.untouched(0, (SUMMARY_STEP as usize + 16) * PAGE, 7));
        // (Beyond its cap an entry is not made at all.)
        let mut blocks = Vec::new();
        raise(&mut blocks, BLOCKS_MAX, BLOCKS_MAX, 9);
        assert!(blocks.is_empty());
        raise(&mut blocks, 5, BLOCKS_MAX, 9);
        assert_eq!(blocks.len(), 5 + SUMMARY_STEP);
        assert_eq!(blocks[5], 9);
    }

    #[test]
    fn the_summaries_are_raised_never_lowered_and_grown_in_steps() {
        let mut j = journal();
        j.summarise(1000, 9);
        j.summarise(1000, 5);
        assert_eq!(j.block_last[1000], 9);
        assert_eq!(j.region_last[1000 / (REGION / PAGE)], 9);
        // A note far on grows the summaries by a step, not to the address.
        assert_eq!(j.block_last.len(), 1000 + SUMMARY_STEP);
        j.summarise(1000 + 3 * SUMMARY_STEP, 4);
        assert!(j.block_last.len() > 1000 + 3 * SUMMARY_STEP - SUMMARY_STEP);
        assert!(j.block_last.len() <= 1000 + 4 * SUMMARY_STEP);
        assert_eq!(j.block_last[1000 + 3 * SUMMARY_STEP], 4);
    }

    #[test]
    fn the_summary_never_answers_for_a_span_whose_blocks_are_not_published() {
        // Title memory nobody has guarded: not view memory, so no block of it
        // is published, and the summary is never asked.
        let buf = vec![0u8; 2 * PAGE];
        let at = buf.as_ptr() as usize;
        assert!(!published(at, at + PAGE));
        assert!(!untouched_since(at, at + PAGE, 1));
    }

    #[test]
    fn a_disagreement_is_counted_where_the_summary_said_clean() {
        use std::sync::atomic::Ordering::Relaxed;
        let before = [EPOCH[2].load(Relaxed), EPOCH[6].load(Relaxed), EPOCH[7].load(Relaxed)];
        // (The counter as `epoch_clean_at` takes it after the clean answer: a real
        // asking, not the take. The counters below are all this test reads.)
        let read_at = next_asking();
        // (Both said clean: no disagreement.)
        epoch_compare(AT, AT + PAGE, 7, read_at, true, true, 1);
        assert_eq!([EPOCH[2].load(Relaxed) - before[0], EPOCH[6].load(Relaxed) - before[1]], [1, 0]);
        // (The summary said clean, the walk did not: the one that matters.)
        epoch_compare(AT, AT + PAGE, 7, read_at, true, false, 2);
        assert_eq!([EPOCH[2].load(Relaxed) - before[0], EPOCH[6].load(Relaxed) - before[1]], [2, 1]);
        // (The walk said clean, the summary did not: no harm, no win.)
        epoch_compare(AT, AT + PAGE, 7, read_at, false, true, 3);
        assert_eq!(EPOCH[7].load(Relaxed) - before[2], 1);
        assert_eq!(EPOCH[6].load(Relaxed) - before[1], 1);
    }

    /// The generation verifier (T022): with `VICTORY_EPOCH_VERIFY=1` and every
    /// span sampled, a collector that drops a page the journal has written since
    /// the copy took it is caught — the answer is the journal's whole list, and
    /// the disagreement is counted — where a collector without a verifier hands
    /// the walk the shortened answer and the page stays stale on the card.
    ///
    /// The old note at the take is dropped by the collector itself and must not
    /// be counted: a verifier that answered with the journal's list whenever it
    /// was armed would fail the control below, and the fault's raw answer would
    /// then prove nothing.
    #[test]
    fn a_page_the_collector_drops_is_caught_and_the_journals_list_answered() {
        use std::sync::atomic::Ordering::Relaxed;
        let _summaries = armed_asks_in(Vec::new(), true, true);
        // (The arm above turns the collector's switch on for this thread: with it
        // off there is no collected answer to verify.)
        assert!(generation_walk(), "the collector is off: there is no answer to verify");
        let base = unused_span(8);
        // (An old note at the copy's take, the page a broken collector drops, and
        // one it keeps: an answer that is short, not empty, so a verifier that
        // only compared lengths — or stopped at the first entry — is caught.)
        let replay = Replay::new(&[(base + 1, 10), (base + 3, 20), (base + 5, 30)]);
        let taken = Taken::new(base, vec![10; 8], 0);
        let before = EPOCH[6].load(Relaxed);

        // The control: the verifier armed, the collector whole — its own answer
        // (the old note filtered, the two written after the take kept) and
        // nothing to count.
        let (control, after_control) = {
            let _armed = armed_verify(1, None);
            let list = replay.collect(base, base + 8, Some(&taken));
            (list, EPOCH[6].load(Relaxed))
        };
        assert_eq!(control, vec![(base + 3, 20), (base + 5, 30)], "the collector's own answer");
        assert_eq!(after_control - before, 0, "no disagreement to count");

        // The fault: the collector leaves out one of the two pages the journal
        // has written since the take, and keeps the other.
        let (dropped, after_dropped) = {
            let _armed = armed_verify(1, Some(base + 3));
            let list = replay.collect(base, base + 8, Some(&taken));
            (list, EPOCH[6].load(Relaxed))
        };
        // (Both guards are dropped with their blocks: the assertions below are
        // made with nothing armed on the thread.)
        assert_eq!(after_dropped - after_control, 1, "the dropped page counted as a disagreement");
        assert_eq!(
            dropped,
            vec![(base + 1, 10), (base + 3, 20), (base + 5, 30)],
            "and the journal's whole list answered in its place"
        );
    }
}

#[cfg(test)]
mod whole_span_verifier_tests {
    use super::*;

    // Every test in this module requires `--test-threads=1`: EPOCH and the
    // fixture block's PUBLISHED bit are process-global, and the three tests
    // deliberately use one shared address to order their state transitions.
    /// T035: the whole-span verifier's window. `Shadow::epoch_clean_at` computes
    /// its answer (`untouched_since`), then takes a second opinion
    /// (`nothing_new`) on a sampled span, then ships the first answer anyway. A
    /// write noted between the two reads leaves the refresh answering clean over
    /// a span its own second opinion has just called written, and the caller
    /// skips the copy — run92's one disagreement (`span=0x8b586980..0x8b586c00`,
    /// `since=112269`, `page=0x8b580000 written_at=112541`), which no collection
    /// verifier reported.
    ///
    /// The window is made deterministic by [`arm_window_note`]: the refresh makes
    /// the note between the two reads itself, through the journal's own `note`
    /// (never a dropped answer, never a mocked outcome). Everything else is the
    /// real path — the journal's summaries and bits, `untouched_since`,
    /// `nothing_new`, `epoch_compare`, and `Shadow::epoch_clean_at` itself.
    ///
    /// The span is a title address low enough for the summaries (4 MiB, as
    /// `shadow::sparse_walk_tests`' copies are). This process has no view there
    /// — a heap or a view address is past the summaries' 64 GiB — so the block's
    /// published bit is set directly, as `publish` would leave it: the verifier
    /// reads that bit, not the guards behind it.
    ///
    /// The answer asserted here is the one a clean span ships today: it must not
    /// be shipped once the second opinion has disagreed, whether the note is
    /// classified as a window or as a defect. The counters say which verifier
    /// saw it: the whole-span one, with the collection verifier's left at zero
    /// (the span never reached `writes_taken`). Today `EPOCH[4]/[6]` also take the
    /// one disagreement; that is not pinned here — a fix may classify the note as
    /// a window — only the withheld answer is.
    #[test]
    fn a_whole_span_answer_is_not_shipped_after_its_second_opinion_disagrees() {
        use std::sync::atomic::Ordering::Relaxed;
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, block, room) = published_span();
        // The span's own note, older than the copy's take: the summary's answer
        // is genuinely clean, and the note grew the summaries to the span so the
        // answer can be computed at all.
        let old = next_asking();
        journal_mut().note(block, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(span, span + BLOCK, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, BLOCK as u64, false);
        let before = [
            EPOCH[2].load(Relaxed),
            EPOCH[8].load(Relaxed),
            EPOCH[9].load(Relaxed),
            EPOCH[0].load(Relaxed),
            EPOCH[1].load(Relaxed),
        ];
        let _write = arm_window_note(block, next_asking());
        let answer = shadow.epoch_clean_at_in_test(span, span + BLOCK, since, 0);
        assert!(
            !answer,
            "the refresh answered clean though its own second opinion found the span written: the copy is skipped and \
             the span stays stale on the card for a refresh"
        );
        assert_eq!(EPOCH[2].load(Relaxed) - before[0], 1, "the whole-span verifier compared the span once");
        assert_eq!(
            EPOCH[8].load(Relaxed) - before[1],
            0,
            "no collection verification: the span never reached the collector"
        );
        assert_eq!(EPOCH[9].load(Relaxed) - before[2], 0, "and none of its bytes");
        assert_eq!(EPOCH[0].load(Relaxed) - before[3], 0, "a withheld answer is not counted as answered");
        assert_eq!(EPOCH[1].load(Relaxed) - before[4], 0, "and none of its bytes are answered clean");
    }

    /// T035's control: the same block, its `PUBLISHED` bit cleared *before* the
    /// clean read — what a fault, a guard take or `publish`'s conservative clear
    /// does. The journal is as quiet at `since` as the failing test's, so only
    /// the bit differs: the answer is not clean at either read (`untouched_since`
    /// reads the journal first and the bits after; `nothing_new` reads the bits
    /// first), the two agree, nothing is counted, and the span is not shipped
    /// clean. A verifier that counted a disagreement unconditionally fails here;
    /// the positive guard below catches an unconditional refusal instead.
    #[test]
    fn a_span_whose_block_is_cleared_before_the_read_is_not_a_disagreement() {
        use std::sync::atomic::Ordering::Relaxed;
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, block, room) = published_span();
        let old = next_asking();
        journal_mut().note(block, WHOLE, old);
        let since = next_asking();
        PUBLISHED.clear(block);
        assert!(!published(span, span + BLOCK), "the bit fell before the answer");
        assert!(journal().untouched(span, span + BLOCK, since), "the journal is quiet at the take: only the bit differs");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, BLOCK as u64, false);
        let before = [EPOCH[2].load(Relaxed), EPOCH[4].load(Relaxed), EPOCH[6].load(Relaxed)];
        let answer = shadow.epoch_clean_at_in_test(span, span + BLOCK, since, 0);
        assert!(!answer, "an unpublished block is not answered clean");
        assert_eq!(EPOCH[2].load(Relaxed) - before[0], 1, "the span was still compared");
        assert_eq!(EPOCH[6].load(Relaxed) - before[2], 0, "two answers that agree count nothing");
        assert_eq!(EPOCH[4].load(Relaxed) - before[1], 0, "and nothing on this line");
    }

    /// T035's positive guard: with no write in the window, both opinions agree
    /// and the clean answer is shipped. This catches an unconditional `clean =>
    /// false` mutant that the disagreement and early-transition controls cannot.
    #[test]
    fn a_whole_span_answer_is_shipped_when_both_opinions_agree() {
        use std::sync::atomic::Ordering::Relaxed;
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, block, room) = published_span();
        let old = next_asking();
        journal_mut().note(block, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(span, span + BLOCK, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, BLOCK as u64, false);
        let before = [EPOCH[0].load(Relaxed), EPOCH[1].load(Relaxed), EPOCH[2].load(Relaxed), EPOCH[6].load(Relaxed)];
        let answer = shadow.epoch_clean_at_in_test(span, span + BLOCK, since, 0);
        assert!(answer, "two agreeing reads must not withhold the clean answer");
        assert_eq!(EPOCH[0].load(Relaxed) - before[0], 1, "one clean span answered");
        assert_eq!(EPOCH[1].load(Relaxed) - before[1], BLOCK as u64, "and its bytes");
        assert_eq!(EPOCH[2].load(Relaxed) - before[2], 1, "with one whole-span comparison");
        assert_eq!(EPOCH[6].load(Relaxed) - before[3], 0, "and no disagreement");
    }

    /// T035's fixture: a 64 KiB block at the 4 MiB title address (the summaries
    /// reach it; a heap or a view address of this process is past their 64 GiB),
    /// its block published, and the room the copy's CPU side is in. `span` is
    /// page aligned and `block` its page number.
    fn published_span() -> (usize, usize, Vec<u8>) {
        const SPAN: usize = 0x0040_0000;
        let room = vec![0u8; BLOCK];
        let block = SPAN / PAGE;
        // (Nothing of an earlier fixture's at the block: the bit as `publish`
        // leaves it for a block the guards made clean, and `BESIDE` as
        // `forget_guard_state` clears it.)
        PUBLISHED.clear(block);
        BESIDE.clear(block);
        PUBLISHED.set(block);
        assert!(published(SPAN, SPAN + BLOCK), "the fixture's block is published");
        (SPAN, block, room)
    }

    /// T039's fixture: `blocks` blocks from the same 4 MiB title address, every
    /// bit published and none beside. Run96's span shape is `blocks == 64`: one
    /// `Bits` word over 4 MiB of 64 KiB blocks, starting at a word boundary.
    /// `span` is page aligned, `first` its first block, `room` the copy's CPU
    /// side.
    fn published_run(blocks: usize) -> (usize, usize, Vec<u8>) {
        const SPAN: usize = 0x0040_0000;
        let room = vec![0u8; blocks * BLOCK];
        let first = SPAN / BLOCK;
        for block in first..first + blocks {
            PUBLISHED.clear(block);
            BESIDE.clear(block);
        }
        for block in first..first + blocks {
            PUBLISHED.set(block);
        }
        assert!(
            published(SPAN, SPAN + blocks * BLOCK),
            "the fixture's {blocks} blocks are published and none is beside"
        );
        (SPAN, first, room)
    }

    /// T039's report of the refusal just made: what the loud line is to say
    /// about it beside `page` and `written_at`.
    fn epoch_report() -> EpochReport {
        epoch_report_in_test().expect(
            "the verifier made no provenance report for the refusal: epoch_compare neither captures the words its \
             decision read nor classifies the lapse (T039)",
        )
    }

    /// T039 (T1): run96's mechanism, through the real method. The answer is
    /// clean at the take; one block stops being published in the verifier's
    /// window; the walk refuses; and the journal has no note anywhere in the
    /// span. The line this made before T039 said only `page=0x0 written_at=0`
    /// — no class, no block, no site — which is why the event cost a run to
    /// attribute, and why the dig enumerated three sites where there are
    /// twenty.
    #[test]
    fn a_clear_in_the_window_is_reported_as_a_premise_lapse_at_its_block() {
        use std::sync::atomic::Ordering::Relaxed;
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, block, room) = published_span();
        let old = next_asking();
        journal_mut().note(block, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(span, span + BLOCK, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, BLOCK as u64, false);
        let before = [
            EPOCH[2].load(Relaxed),
            EPOCH[4].load(Relaxed),
            EPOCH[6].load(Relaxed),
            EPOCH[0].load(Relaxed),
            EPOCH[1].load(Relaxed),
        ];
        let _clear = arm_window_clear(block, Why::FaultOpened);
        let answer = shadow.epoch_clean_at_in_test(span, span + BLOCK, since, 0);
        assert!(!answer, "a block that stopped being published in the window is not answered clean");
        assert_eq!(
            journal().first_write_after(span, span + BLOCK, since),
            None,
            "run96's fields: the journal has no note in the span at any read"
        );
        assert_eq!(EPOCH[2].load(Relaxed) - before[0], 1, "the whole-span verifier compared the span once");
        assert_eq!(EPOCH[4].load(Relaxed) - before[1], 1, "the refusal is counted where it always was");
        assert_eq!(EPOCH[6].load(Relaxed) - before[2], 1, "and once on the loud line");
        assert_eq!(EPOCH[0].load(Relaxed) - before[3], 0, "a withheld answer is not counted as answered");
        assert_eq!(EPOCH[1].load(Relaxed) - before[4], 0, "and none of its bytes are answered clean");
        let report = epoch_report();
        assert_eq!(report.class, Class::Premise, "no note in the span: the lapse is the premise's, not a note's");
        assert_eq!((report.first, report.last), (block, block + 1), "the span the report names");
        assert_eq!(report.unpublished, vec![block], "the one block that stopped being published");
        assert_eq!(report.block, Some(block), "the report names that block");
        assert_eq!(report.clear, LastClear::By(Why::FaultOpened), "and the site that cleared it, from the marker");
    }

    /// T039 (T2): run96's own span shape — sixty-four blocks, one `Bits` word,
    /// and the clear at a block that is neither the span's first nor its
    /// lowest. The journal has no note in the span beyond the one that grew the
    /// summaries to it, so the refusal is the premise's alone. A report that
    /// looked at the span's first block, or at one block and called it the
    /// span, cannot produce this.
    #[test]
    fn a_clear_at_the_thirty_seventh_of_sixty_four_blocks_is_named_as_that_block() {
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, first, room) = published_run(64);
        let (from, to) = (span, span + 64 * BLOCK);
        let old = next_asking();
        journal_mut().note(first, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(from, to, since), "the answer at the take is clean over all sixty-four blocks");
        assert!(journal().untouched(from, to, since), "and the journal is quiet, not only the bits");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, (64 * BLOCK) as u64, false);
        let target = first + 37;
        let _clear = arm_window_clear(target, Why::Unguard);
        let answer = shadow.epoch_clean_at_in_test(from, to, since, 0);
        assert!(!answer, "one unpublished block of sixty-four is enough to withhold the answer");
        assert_eq!(journal().first_write_after(from, to, since), None, "run96's fields: no note in the span");
        let report = epoch_report();
        assert_eq!(report.class, Class::Premise, "no note in the span");
        assert_eq!((report.first, report.last), (first, first + 64), "the whole span, not the block");
        assert_eq!(
            report.unpublished,
            vec![target],
            "exactly one block of the sixty-four, and not the first: a report of the span's first block cannot name this"
        );
        assert_eq!(
            report.beside, None,
            "the decision refused on PUBLISHED and its short-circuit never read BESIDE: the report must not claim it did"
        );
        assert!(report.beside_blocks.is_empty(), "and nothing is reported beside");
        assert_eq!(report.block, Some(target), "the report names the block that failed");
        assert_eq!(report.clear, LastClear::By(Why::Unguard), "and the site that cleared it");
        let word = report.published.expect("the PUBLISHED word the walk refused on").bits;
        assert_eq!(word & (1 << 37), 0, "in the captured word itself, block thirty-seven's bit was clear");
        assert_eq!(
            word,
            u64::MAX ^ (1 << 37),
            "and every other bit of the span's word was set: bit thirty-seven alone was clear"
        );
    }

    /// T039 (T3): the other leg — `BESIDE` set at a block whose `PUBLISHED` bit
    /// is still set, the state `put_beside` passes through between its two
    /// loops and the only one in which `published()`'s short-circuit reaches
    /// the `BESIDE` word. Its refusal has the same *shape* as a cleared bit
    /// (clean, then not published, no note, `page=0x0`), which is exactly why
    /// run96's line could not tell the two apart. The report must: every block
    /// is still published here, and `BESIDE` is what the walk refused on.
    #[test]
    fn a_landing_beside_in_the_window_is_reported_as_beside_and_not_as_an_unpublished_block() {
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, first, room) = published_run(64);
        let (from, to) = (span, span + 64 * BLOCK);
        let old = next_asking();
        journal_mut().note(first, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(from, to, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, (64 * BLOCK) as u64, false);
        let target = first + 37;
        let _landing = arm_window_beside(target);
        let answer = shadow.epoch_clean_at_in_test(from, to, since, 0);
        assert!(!answer, "a block that landed beside its guard is not answered clean");
        assert_eq!(journal().first_write_after(from, to, since), None, "and no note was made for it");
        let report = epoch_report();
        assert_eq!(report.class, Class::Premise, "no note in the span");
        assert!(report.unpublished.is_empty(), "every block was still published: nothing of PUBLISHED moved");
        assert_eq!(report.beside_blocks, vec![target], "the landing beside the guard, at its block");
        assert_eq!(
            report.published, None,
            "PUBLISHED held every block, so the walk refused on the BESIDE word and there is no failing PUBLISHED word to report"
        );
        assert_eq!(report.beside.map(|word| word.bits & (1 << 37)), Some(1 << 37), "the BESIDE word the decision read");
        assert_eq!(report.block, Some(target), "the report names that block");
        // (The marker at this block is not this refusal's cause — its bit is
        // still set — so it is not asserted here: what separates this case from
        // T2's is the leg the decision refused on, not the last clear of a block
        // that did not clear.)
    }

    /// T039 (T4): the report must carry the words its decision read, not a read
    /// made when the line is written. Here the block is published again between
    /// the walk and the report — what `publish` does to a span on its next
    /// asking — so a report that read the bits again would say nothing was
    /// wrong about a block that had just refused the walk.
    #[test]
    fn a_republish_before_the_report_does_not_falsify_the_words_the_walk_read() {
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, first, room) = published_run(64);
        let (from, to) = (span, span + 64 * BLOCK);
        let old = next_asking();
        journal_mut().note(first, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(from, to, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, (64 * BLOCK) as u64, false);
        let target = first + 37;
        let _clear = arm_window_clear(target, Why::Unguard);
        let _republish = arm_window_republish(target);
        let answer = shadow.epoch_clean_at_in_test(from, to, since, 0);
        assert!(!answer, "the answer was withheld on what the walk saw");
        assert!(
            published(from, to),
            "the block was published again after the walk: the bits now say nothing is wrong"
        );
        let report = epoch_report();
        assert_eq!(
            report.unpublished,
            vec![target],
            "the words the decision read, not the words now: a republish after the walk must not falsify the report"
        );
        assert_eq!(report.block, Some(target), "the block is still named");
        assert_eq!(report.clear, LastClear::By(Why::Unguard), "and the marker stands, as no republish clears it");
    }

    /// T039 (T5): the marker's table, through the production write path. Every
    /// site leaves its own reason, and a slot that has another block's mark
    /// reports unknown rather than that block's reason — an attribution must
    /// not alias the way a count may.
    #[test]
    fn the_last_clear_marker_names_its_site_or_unknown_but_never_another_blocks() {
        // (A block no fixture of this file uses: 256 GiB, past every copy and
        // every bit the other tests touch. The marker table is process-global
        // though, and any earlier test that unguarded real memory may have
        // written this block's slot — so the fixture forgets it before reading
        // a block that no clear has marked. Every read afterwards follows a
        // write this test made to the same slot, and needs no such thing.)
        const SCRATCH: usize = 1 << 22;
        forget_clear(SCRATCH);
        assert_eq!(last_clear(SCRATCH), LastClear::None, "a block no clear has marked");
        let mut names = std::collections::BTreeSet::new();
        for why in Why::ALL {
            unpublish(SCRATCH, why);
            assert_eq!(last_clear(SCRATCH), LastClear::By(why), "the marker names the site that cleared the block: {why:?}");
            assert!(names.insert(why.name()), "two sites report the same name: {}", why.name());
        }
        assert_eq!(names.len(), Why::ALL.len(), "every site has a name of its own");
        // (One word a slot: a second block hashing to it overwrites the first's
        // mark, and neither may be reported as the other.)
        let other = SCRATCH + CLEARED_SLOTS;
        unpublish(SCRATCH, Why::FaultTold);
        unpublish(other, Why::EveryView);
        assert_eq!(
            last_clear(SCRATCH),
            LastClear::Unknown,
            "a slot overwritten by another block's clear reports unknown, never that block's reason"
        );
        assert_eq!(last_clear(other), LastClear::By(Why::EveryView), "and the block whose mark is there is named");
    }

    /// T039 (T7): the clear on the path that already holds the copy's notes
    /// (`held: Some`, which `Shadow::nothing_new` reaches and the note seam
    /// cannot be armed on). A clear takes no lock, so the seam is legal here; a
    /// seam that copied the note's `held.is_none()` guard never fires, the walk
    /// finds the span published, and the answer is shipped.
    #[test]
    fn a_clear_in_the_window_reaches_the_path_that_holds_the_copys_notes() {
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, first, room) = published_run(64);
        let (from, to) = (span, span + 64 * BLOCK);
        let old = next_asking();
        journal_mut().note(first, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(from, to, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, (64 * BLOCK) as u64, false);
        let target = first + 37;
        let _clear = arm_window_clear(target, Why::ApplyRuns);
        let answer = shadow.epoch_clean_at_held_in_test(from, to, since, 0);
        assert!(!answer, "the withheld answer does not depend on who took the notes lock");
        let report = epoch_report();
        assert_eq!(report.unpublished, vec![target], "and the report names what the held path's walk saw");
        assert_eq!(report.block, Some(target), "the block");
        assert_eq!(report.clear, LastClear::By(Why::ApplyRuns), "and the site");
    }

    /// T039 (T8): the other class, in the same window and the same shape — a
    /// note the journal made after the take, which is run92's event. Without a
    /// class field a report could call every refusal a premise lapse, and every
    /// test above would still pass.
    #[test]
    fn a_note_in_the_window_is_reported_as_a_note_and_not_a_premise_lapse() {
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, block, room) = published_span();
        let old = next_asking();
        journal_mut().note(block, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(span, span + BLOCK, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, BLOCK as u64, false);
        let _write = arm_window_note(block, next_asking());
        let answer = shadow.epoch_clean_at_in_test(span, span + BLOCK, since, 0);
        assert!(!answer, "a note in the window still withholds the answer");
        assert!(
            journal().first_write_after(span, span + BLOCK, since).is_some(),
            "the journal has a note in the span after the take: this is run92's class, not run96's"
        );
        let report = epoch_report();
        assert_eq!(report.class, Class::Note, "a note in the span is the note class, never the premise's");
    }

    /// T040's control: forget what an earlier test in this process left in the
    /// report slot, so "this comparison made no report" is a statement about
    /// *this* call. `epoch_compare` writes the slot only on a `clean && !walk`
    /// refusal, so a call whose reads agree leaves whatever was there before it.
    fn forget_report() {
        super::LAST_REPORT.with(|slot| *slot.borrow_mut() = None);
    }

    /// T040 (1), the unchanged GREEN control: a note the clean read already saw
    /// is not a disagreement. The note is made at asking `N` before the call and
    /// the answer is asked at `since = N - 1`, so the summary itself answers
    /// written: the two reads agree, nothing is counted and no report is made,
    /// and the ordinary copy is taken for the ordinary reason — a summary that
    /// says written, no verifier catching a stale answer.
    ///
    /// Run98 §3 is what this pins: in one journal snapshot `written[p] <=
    /// block_last[p]` for every page, because every note raises both at one
    /// asking, so `untouched` answering true at `since` bounds `written[p] <=
    /// since` and the walk cannot refuse in that same snapshot. The only way a
    /// `class=note` line could ever mean a stale summary is a note inserted into
    /// `written` outside `summarise`'s critical section, and this test fails
    /// then. It must stay green: it is not T040's RED.
    #[test]
    fn a_note_the_read_saw_is_not_a_disagreement() {
        use std::sync::atomic::Ordering::Relaxed;
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, block, room) = published_span();
        // (The summaries grown to the span, as every fixture here does: an
        // answer over a span they do not reach is refused before it is compared.)
        let old = next_asking();
        journal_mut().note(block, WHOLE, old);
        // The note the read will see, after the take: the answer is asked at the
        // asking just before it.
        let n = next_asking();
        journal_mut().note(block, WHOLE, n);
        let since = n - 1;
        assert_ne!(since, 0, "the fixture's take is a real asking, not the `never` that answers nothing");
        assert!(
            !untouched_since(span, span + BLOCK, since),
            "the summary saw the note: the answer at the take is written, so the copy is taken anyway"
        );
        assert!(
            published(span, span + BLOCK),
            "every bit is set: the journal leg answers written here, not a lapse of the premise"
        );
        assert_eq!(
            journal().first_write_after(span, span + BLOCK, since),
            Some((block, n)),
            "the note is the one the answer is asked just before"
        );
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, BLOCK as u64, false);
        let before = [
            EPOCH[2].load(Relaxed),
            EPOCH[4].load(Relaxed),
            EPOCH[6].load(Relaxed),
            EPOCH[0].load(Relaxed),
            EPOCH[1].load(Relaxed),
        ];
        forget_report();
        let answer = shadow.epoch_clean_at_in_test(span, span + BLOCK, since, 0);
        assert!(!answer, "a summary that says written is not answered clean, and the note is not why it is withheld");
        assert_eq!(
            EPOCH[2].load(Relaxed) - before[0],
            1,
            "the span was still compared: the answer was not short-circuited before the second opinion"
        );
        assert_eq!(
            EPOCH[4].load(Relaxed) - before[1],
            0,
            "two reads that agree count nothing: a note the read already saw is never a disagreement"
        );
        assert_eq!(EPOCH[6].load(Relaxed) - before[2], 0, "and nothing since the start moved either");
        assert_eq!(EPOCH[0].load(Relaxed) - before[3], 0, "no span was answered clean");
        assert_eq!(EPOCH[1].load(Relaxed) - before[4], 0, "and none of its bytes");
        assert_eq!(
            epoch_report_in_test(),
            None,
            "a pair of agreeing reads makes no provenance report: `class=note` is only for a refusal"
        );
    }

    /// T040 (2): run98's shape exactly — one 64 KiB block, one `Bits` word with
    /// every bit set, the answer clean at the take, and one note made in the
    /// window at the very next asking. What the run's line printed is frozen
    /// here — `class="note" block="none" blocks=1 unpublished=0 beside=0
    /// published_at_walk="none" beside_at_walk="not-read" clear="none"` — plus
    /// the window's measure the line is to gain: the asking the clean answer was
    /// computed at, and how many askings the note was after it.
    ///
    /// Run98's window was the narrowest there is: the note was the very next
    /// asking, so the reader lost the journal's hand-off once (§6.2). Nothing
    /// between the take and the call mints an asking, so the counter the
    /// implementation loads after the clean answer stands at `since` and the
    /// note is at `since + 1` — `window == 1`. The class, the refusal and the
    /// attribution half are T039's and pass already; `read_at`/`window` are the
    /// inert contract's `None` and are what this test is meant to fail on.
    #[test]
    fn a_note_in_the_window_of_one_block_is_class_note_and_names_no_block() {
        use std::sync::atomic::Ordering::Relaxed;
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, block, room) = published_span();
        let old = next_asking();
        journal_mut().note(block, WHOLE, old);
        let since = next_asking();
        assert!(untouched_since(span, span + BLOCK, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, BLOCK as u64, false);
        let before = [EPOCH[0].load(Relaxed), EPOCH[1].load(Relaxed)];
        let written_at = since + 1;
        let _write = arm_window_note(block, written_at);
        let answer = shadow.epoch_clean_at_in_test(span, span + BLOCK, since, 0);
        assert!(!answer, "a note in the window withholds the clean answer: the ordinary copy is taken (T035)");
        assert_eq!(
            journal().first_write_after(span, span + BLOCK, since),
            Some((block, written_at)),
            "run98's fields: the journal has the note in the span, at the asking right after the take"
        );
        assert_eq!(EPOCH[0].load(Relaxed) - before[0], 0, "a withheld answer is not counted as answered");
        assert_eq!(EPOCH[1].load(Relaxed) - before[1], 0, "and none of its bytes are answered clean");
        let report = epoch_report();
        assert_eq!(report.class, Class::Note, "one note in the span: the note class, never the premise's");
        assert!(report.light, "the bits were read: `published_at_walk=none` below means all set, not unread");
        assert_eq!(
            report.published, None,
            "every bit of the span's one word was set, so the walk did not refuse on PUBLISHED (`published_at_walk=\"none\"`)"
        );
        assert!(
            report.unpublished.is_empty(),
            "no block attribution: `unpublished=0` in run98, because no block failed the bits"
        );
        assert!(report.beside_blocks.is_empty(), "and none beside (`beside=0`)");
        assert_eq!(
            report.block, None,
            "a journal-leg refusal names no block (`block=\"none\"`), and with one block in the span a report that named one would be guessing"
        );
        assert_eq!(report.clear, LastClear::None, "and no clear to name (`clear=\"none\"`)");
        // (The arithmetic, independently of the capture: the note's asking less
        // the counter's, one asking. This half is green at the inert contract
        // and must stay so — the RED below is the missing load, nothing else.)
        assert_eq!(
            window_of(Some((block, written_at)), Some(since)),
            Some(1),
            "the window is the note's asking less the asking the answer was computed at: one asking"
        );
        assert_eq!(
            report.read_at,
            Some(since),
            "the report must carry the asking counter as it stood when the clean answer was computed — one relaxed load right after it (T040): without it a note-class line cannot say how wide the window was"
        );
        assert_eq!(
            report.window,
            Some(1),
            "and the width it implies: run98's narrowest window, the note the very next asking"
        );
    }

    /// T040 (3): `read_at` is the asking counter at the clean answer, not the
    /// range's take. Here a real asking is minted between the take and the call
    /// — what any other thread's asking does — so the counter the answer is
    /// computed at is `since + 1`, not `since`, and a note one asking after it
    /// must report `read_at = since + 1` and `window = 1`.
    ///
    /// The two previous tests cannot see the difference: there nothing mints
    /// between the take and the call, so `read_at == since` either way, and an
    /// implementation that carried `since` through would pass both. Here it
    /// reads `Some(since)` where the counter was at `since + 1`, and its window
    /// is one asking too wide (`Some(2)`) — both assertions fail, at runtime,
    /// for exactly the reason the other note test does: no capture yet.
    #[test]
    fn the_read_at_is_the_asking_at_the_clean_answer_not_the_ranges_take() {
        let _summaries = armed_asks_in(Vec::new(), true, true);
        let _epoch = armed_epoch();
        let _verify = armed_verify(1, None);
        let (span, block, room) = published_span();
        let old = next_asking();
        journal_mut().note(block, WHOLE, old);
        // The range's take: what the copy was last taken whole at, and what the
        // answer is asked at — the take is not the read.
        let since = next_asking();
        // A real asking between the take and the call, as another thread's would
        // be: the counter the clean answer is computed at moves past `since`.
        let at_the_answer = next_asking();
        assert_ne!(at_the_answer, since, "the fixture must mint a real asking between the take and the call");
        assert!(untouched_since(span, span + BLOCK, since), "the answer at the take is clean");
        let shadow = crate::shadow::Shadow::unbacked(span as u64, room.as_ptr() as *mut u8, BLOCK as u64, false);
        let written_at = at_the_answer + 1;
        let _write = arm_window_note(block, written_at);
        let answer = shadow.epoch_clean_at_in_test(span, span + BLOCK, since, 0);
        assert!(!answer, "a note in the window still withholds the clean answer (T035)");
        assert_eq!(
            journal().first_write_after(span, span + BLOCK, since),
            Some((block, written_at)),
            "the note is one asking after the counter the answer was computed at, two after the take"
        );
        let report = epoch_report();
        assert_eq!(report.class, Class::Note, "one note in the span: the note class");
        assert_eq!(
            window_of(Some((block, written_at)), Some(at_the_answer)),
            Some(1),
            "the arithmetic, independently of the capture: one asking between the counter and the note"
        );
        assert_eq!(
            report.read_at,
            Some(at_the_answer),
            "read_at must be the ASKED counter as the clean answer was computed — one relaxed load right after it, not the range's take carried through (T040)"
        );
        assert_eq!(
            report.window,
            Some(1),
            "and the width that follows: the note one asking after the counter. A `since` pass-through reports Some(2) here, one asking too wide"
        );
    }

}
