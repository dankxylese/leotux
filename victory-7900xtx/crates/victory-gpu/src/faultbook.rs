//! A book of the title's write faults on guarded view memory
//! (`VICTORY_FAULT_BOOK=<file>`; builds with diagnostics): which block, when
//! in the frame, what it waited for, and what else happened to the block
//! (taken by a refresh, asked about), for 40 frames from each of the times
//! `VICTORY_FAULT_BOOK_AT` gives (seconds after the start; 150,210,270 unless
//! given). Written as `<file>.<n>.bin`, records of 40 bytes: ticks of the
//! performance counter, two words, thread, what.
#![cfg(feature = "diagnostics")]

use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// What a record is of.
#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum What {
    /// A frame ended (a: its number).
    Frame = 0,
    /// A write fault opened block `a`; b: blocks opened with it (the upper
    /// 32 bits), nanoseconds of waiting for the guards' lock; c: nanoseconds
    /// with it.
    Fault = 1,
    /// Blocks `[a, b)` were found written, or never taken, and made read-only.
    Taken = 2,
    /// `[a, b)` was asked about and known unwritten by its bits.
    Known = 3,
    /// `[a, b)` was asked about block by block; c: how many were written.
    Asked = 4,
    /// We opened block `a` ourselves.
    Ours = 5,
    /// Another view of a page taken, block `a`, was made read-only.
    Alias = 6,
    /// A fault on block `a` that someone else had opened; b: nanoseconds.
    Open = 7,
    /// The instruction at `a` made the fault before (block `b`).
    Site = 9,
    /// A store (the instruction at `a`) was done beside the guard of block
    /// `b`.
    Stored = 10,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Record {
    at: i64,
    a: u64,
    b: u64,
    c: u64,
    thread: u32,
    what: u32,
}

static ON: AtomicBool = AtomicBool::new(false);
static BOOK: Mutex<Vec<Record>> = Mutex::new(Vec::new());

fn ticks() -> i64 {
    let mut t = 0;
    // SAFETY: an out pointer of the right size.
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut t) };
    t
}

/// Whether records are kept now.
pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}

pub(crate) fn note(what: What, a: usize, b: usize, c: u64) {
    if !on() {
        return;
    }
    // SAFETY: a question about this thread.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let record = Record { at: ticks(), a: a as u64, b: b as u64, c, thread, what: what as u32 };
    BOOK.lock().unwrap_or_else(|e| e.into_inner()).push(record);
}

/// A frame ended.
pub(crate) fn frame() {
    const FRAMES: u64 = 40;
    static SETTINGS: OnceLock<Option<(String, Vec<u64>)>> = OnceLock::new();
    static BEGAN: OnceLock<std::time::Instant> = OnceLock::new();
    static LEFT: AtomicU64 = AtomicU64::new(0);
    static MADE: AtomicU64 = AtomicU64::new(0);
    let began = *BEGAN.get_or_init(std::time::Instant::now);
    let Some((file, times)) = SETTINGS.get_or_init(|| {
        let file = std::env::var("VICTORY_FAULT_BOOK").ok().filter(|f| !f.is_empty())?;
        let times = std::env::var("VICTORY_FAULT_BOOK_AT").unwrap_or_else(|_| "150,210,270".into());
        Some((file, times.split(',').filter_map(|t| t.trim().parse().ok()).collect()))
    }) else {
        return;
    };
    note(What::Frame, crate::frame::current() as usize, 0, 0);
    if on() {
        if LEFT.fetch_sub(1, Relaxed) > 1 {
            return;
        }
        ON.store(false, Relaxed);
        let records = std::mem::take(&mut *BOOK.lock().unwrap_or_else(|e| e.into_inner()));
        let file = format!("{file}.{}.bin", MADE.fetch_add(1, Relaxed));
        std::thread::spawn(move || {
            // SAFETY: plain data, every byte of it written.
            let bytes = unsafe { std::slice::from_raw_parts(records.as_ptr().cast::<u8>(), size_of_val(&records[..])) };
            match std::fs::write(&file, bytes) {
                Ok(()) => tracing::info!(file, records = records.len(), "book of faults written"),
                Err(e) => tracing::warn!(file, %e, "book of faults not written"),
            }
        });
    } else if times.get(MADE.load(Relaxed) as usize).is_some_and(|&t| began.elapsed().as_secs() >= t) {
        LEFT.store(FRAMES, Relaxed);
        ON.store(true, Relaxed);
    }
}

/// The calibration books V7 derives the arm's clock from (design §7): run102's
/// first eight slots, the only books whose `m` is tight (30 fps, one frame is
/// 0.033 s). The onset slots are the coverage, not the measurement.
pub(crate) const CALIBRATION_BOOKS: usize = 8;

/// One preserved book, decoded: its slot, how many whole records it holds, and
/// the frame numbers of its `What::Frame` records in file order.
#[derive(Clone)]
pub(crate) struct Decoded {
    pub slot: u64,
    pub records: usize,
    pub frames: Vec<u64>,
}

impl Decoded {
    pub(crate) fn first(&self) -> Option<u64> {
        self.frames.first().copied()
    }

    pub(crate) fn last(&self) -> Option<u64> {
        self.frames.last().copied()
    }
}

/// Decodes `bytes` as the book of `slot` (design §7): 40-byte records
/// ([`Record`]), the frame number in the `a` word of each `What::Frame` record.
///
/// **The first *record* of a book is not a `Frame`**: the watch thread's
/// `Known`/`Fault` notes of the same frame take the lock first, so a decoder
/// that reads record 0 calls every book frame 0. A trailing partial record is
/// not a record; a book with no `Frame` record is no book at all (`None`),
/// never frame 0.
pub(crate) fn decode(slot: u64, bytes: &[u8]) -> Option<Decoded> {
    let size = size_of::<Record>();
    let records = bytes.len() / size;
    if records == 0 {
        return None;
    }
    let mut frames = Vec::new();
    for i in 0..records {
        let at = i * size;
        let what = u32::from_le_bytes([bytes[at + 36], bytes[at + 37], bytes[at + 38], bytes[at + 39]]);
        if what != What::Frame as u32 {
            continue;
        }
        let mut a = [0u8; 8];
        a.copy_from_slice(&bytes[at + 8..at + 16]);
        frames.push(u64::from_le_bytes(a));
    }
    if frames.is_empty() {
        return None;
    }
    Some(Decoded { slot, records, frames })
}

/// The offset the calibration books measure, and their spread (design §7):
/// `mₙ = trace time of book n's first Frame − its slot`, `offset = min(m) −
/// one frame` (the book's arming frame is dropped, §7's `note`-before-arm), and
/// the spread over the books within one frame of the minimum.
///
/// `trace` holds each book's first-frame trace time, in the books' order.
/// `None` unless there are **exactly** the eight calibration books and one trace
/// time each. More is not better: the twenty preserved books include the onset
/// slots, whose 40 frames span 1.7-34 s, and a `min` over those would be a
/// different estimator wearing the calibration one's name. V7 says INCONCLUSIVE
/// and names the missing slot rather than deriving a looser offset.
pub(crate) fn derive_offset(books: &[Decoded], trace: &[f64], frame: f64) -> Option<(f64, f64)> {
    if books.len() != CALIBRATION_BOOKS || trace.len() != books.len() {
        return None;
    }
    let mut m: Vec<f64> = books.iter().zip(trace).map(|(b, &t)| t - b.slot as f64).collect();
    m.sort_by(f64::total_cmp);
    let min = *m.first()?;
    if !min.is_finite() {
        return None;
    }
    let tight = m.iter().copied().filter(|&v| v - min <= frame).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    });
    Some((min - frame, tight.1 - tight.0))
}

/// Where the run's own onset frame lies, over the preserved books (V7(iii)).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Onset {
    /// Inside this book's recorded `[first, last]` range.
    Covered { book: usize },
    /// The one frame between two adjacent books: the tiling's arming frame,
    /// which is uncovered, and coverage is INCONCLUSIVE — not a silent pass.
    ArmingFrame,
    /// In the frame span between two adjacent recorded books, more than the
    /// arming frame's one. Also INCONCLUSIVE, and **not by itself a lost
    /// book**: two slots more than a book apart in time leave exactly this
    /// shape (arming is serialized on the slot clock, not on the previous
    /// book), and so does a book file that was never written. Which
    /// calibration book is missing is [`calibration_missing`]'s question, and
    /// it answers it from the slot map, not from the gap (C1).
    Gap,
    /// Outside every recorded range.
    Uncovered,
}

/// V7(iii): containment in a book's **recorded** range, never slot
/// arithmetic. The recorded last frame is what counts — book 12 of §14.1 arms
/// at 6835 and records 6836-6859, so `arm + 40` would claim frames the run
/// never reached.
pub(crate) fn onset_frame(onset: u64, books: &[Decoded]) -> Onset {
    let mut ranges: Vec<(usize, u64, u64)> = books
        .iter()
        .enumerate()
        .filter_map(|(i, b)| Some((i, b.first()?, b.last()?)))
        .collect();
    ranges.sort_by_key(|&(_, first, _)| first);
    for &(book, first, last) in &ranges {
        if first <= onset && onset <= last {
            return Onset::Covered { book };
        }
    }
    for w in ranges.windows(2) {
        let (_, _, last) = w[0];
        let (_, first, _) = w[1];
        if onset > last && onset < first {
            // One missing frame is the tiling's arming frame; more is a gap
            // between two books that are present, and the slot map — not the
            // distance — is what would name a book that is not.
            return if first == last + 2 { Onset::ArmingFrame } else { Onset::Gap };
        }
    }
    Onset::Uncovered
}

/// V7's other half: which calibration slot has no book. `None` when all eight
/// are there; otherwise the first calibration slot with no book of that
/// `slot` — by presence, not by count, so a hole in the middle (slot 75 of
/// 60,70,73,75,80,90,120,150) names 75 rather than the slot after the last
/// book (S5).
pub(crate) fn calibration_missing(books: &[Decoded], slots: &[u64]) -> Option<u64> {
    slots
        .iter()
        .take(CALIBRATION_BOOKS)
        .find(|slot| !books.iter().any(|b| b.slot == **slot))
        .copied()
}

/// V7 as one answer, for the harness that runs it over the preserved books after
/// a run (design §7, note §12's last step). It **composes** the three seams and
/// derives nothing of its own: the offset is [`derive_offset`]'s (`min(m) − one
/// frame`, not a second estimator), the book is [`onset_frame`]'s containment in
/// a recorded range, and a missing calibration book is [`calibration_missing`]'s
/// slot. V1-V7's word is what `Terms::of` takes as `gates_ok`; anything but
/// `Covered` is INCONCLUSIVE.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum V7 {
    /// The eight calibration books and an onset inside one of them: the offset,
    /// its spread, and the book the onset lies in.
    Covered { offset: f64, spread: f64, book: usize },
    /// A calibration slot with no book: INCONCLUSIVE, and the slot is named.
    Missing(u64),
    /// Not the eight calibration books with one trace time each — `derive_offset`
    /// refuses a superset (a `min` over the onset slots is a different estimator,
    /// S6). Named rather than reported as an onset fault: a ninth book is not a
    /// gap in the tiling (N4).
    Uncalibrated { books: usize, trace: usize },
    /// The onset is not inside any recorded book: the arming frame, a gap between
    /// two books that are both present, or outside the tiling.
    NotCovered(Onset),
}

impl V7 {
    /// Whether V7 is satisfied: only a covered onset beside **exactly** the
    /// eight calibration books is.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn ok(&self) -> bool {
        matches!(self, V7::Covered { .. })
    }
}

/// V7 over the books a run preserved. `slots` is the run's calibration slot map,
/// `trace` each book's first-frame trace time (book order) — **exactly**
/// `CALIBRATION_BOOKS` of each, or `Uncalibrated` — `onset` the run's own
/// first-nonzero frame and `frame` one frame in the trace's seconds.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn v7(books: &[Decoded], slots: &[u64], trace: &[f64], onset: u64, frame: f64) -> V7 {
    if let Some(slot) = calibration_missing(books, slots) {
        return V7::Missing(slot);
    }
    let Some((offset, spread)) = derive_offset(books, trace, frame) else {
        // Exactly eight books and one trace time each, or no derivation and no
        // coverage claim: the calibration is what V7 is about.
        return V7::Uncalibrated { books: books.len(), trace: trace.len() };
    };
    match onset_frame(onset, books) {
        Onset::Covered { book } => V7::Covered { offset, spread, book },
        other => V7::NotCovered(other),
    }
}

#[cfg(test)]
mod book_tests {
    use super::*;

    /// One 40-byte record as the file holds it ([`Record`]).
    fn record(what: u32, a: u64) -> [u8; 40] {
        let mut r = [0u8; 40];
        r[8..16].copy_from_slice(&a.to_le_bytes());
        r[36..40].copy_from_slice(&what.to_le_bytes());
        r
    }

    /// The watch thread's notes of the frame a book opens on: its first
    /// *record* is not a `Frame` (run102's books open `Known, Known, Known`).
    const OPENING: [u32; 3] = [What::Known as u32, What::Known as u32, What::Known as u32];

    /// A book of `first ..= last`, decoded: its opening notes and one `Frame`
    /// record a frame.
    fn frames_book(slot: u64, first: u64, last: u64) -> Decoded {
        let mut bytes = Vec::new();
        for what in OPENING {
            bytes.extend_from_slice(&record(what, 0));
        }
        for frame in first..=last {
            bytes.extend_from_slice(&record(What::Frame as u32, frame));
        }
        decode(slot, &bytes).expect("a book with frames")
    }

    /// The book a slot arms: 40 frames from `first` (§7).
    fn one_book(slot: u64, first: u64) -> Decoded {
        frames_book(slot, first, first + 39)
    }

    /// The eight calibration slots of §7, and run102's own books: slot, the
    /// frame of its first `Frame` record, and that frame's trace time.
    const CALIBRATION: [(u64, u64, f64); 8] = [
        (60, 1625, 74.787),
        (70, 1910, 84.774),
        (73, 1996, 87.846),
        (75, 2055, 89.784),
        (80, 2200, 94.774),
        (90, 2488, 104.913),
        (120, 3350, 134.776),
        (150, 4216, 164.807),
    ];

    /// §7's correction, from the books themselves: a book's first record is a
    /// watch-thread note, and the frame number is in the first `What::Frame`
    /// record. A decoder that reads record 0 calls every book frame 0, and a
    /// book with no `Frame` record at all is no book.
    #[test]
    fn the_first_record_of_a_book_is_not_its_first_frame() {
        let mut bytes = Vec::new();
        for what in OPENING {
            bytes.extend_from_slice(&record(what, 0));
        }
        for frame in 1625..1665 {
            bytes.extend_from_slice(&record(What::Frame as u32, frame));
        }
        let b = decode(60, &bytes).expect("a book");
        assert_eq!(b.slot, 60);
        assert_eq!((b.first(), b.last()), (Some(1625), Some(1664)), "the first Frame record, not record 0");
        assert_eq!(b.frames.len(), 40);
        assert_eq!(b.records, 43);
        // No Frame record: `None`, never frame 0.
        let mut none = Vec::new();
        for what in OPENING {
            none.extend_from_slice(&record(what, 0));
        }
        assert!(decode(60, &none).is_none(), "a book of no frames");
        // A trailing partial record is not read past.
        bytes.push(0);
        assert_eq!(decode(60, &bytes).map(|b| b.frames.len()), Some(40), "a cut record is not a record");
    }

    /// §7's offset, from the arm's own calibration books: `min(m) − one
    /// frame`, where `m = trace time of the book's first Frame − its slot`.
    /// The naive `median(m)` is one frame of arming lag too high, which is
    /// what this pins.
    #[test]
    fn the_offset_comes_from_the_calibration_books() {
        let books: Vec<Decoded> = CALIBRATION.iter().map(|&(slot, first, _)| one_book(slot, first)).collect();
        let trace: Vec<f64> = CALIBRATION.iter().map(|&(_, _, t)| t).collect();
        let (offset, spread) = derive_offset(&books, &trace, 1.0 / 30.0).expect("eight calibration books");
        // 14.774 − 0.0333 = 14.7407.
        assert!((offset - 14.7407).abs() < 0.005, "the offset: {offset}");
        // The tight books agree to one frame; the two books a long frame
        // straddled (slots 73, 90) are not part of the spread.
        assert!(spread <= 0.05, "the tight books' spread: {spread}");
        assert!((offset - 14.786).abs() > 0.03, "not the naive median: {offset}");
        // Fewer than eight: no derivation at all, rather than a looser one.
        assert!(derive_offset(&books[..7], &trace[..7], 1.0 / 30.0).is_none());
        assert!(derive_offset(&books, &trace[..7], 1.0 / 30.0).is_none(), "one trace time a book");
        // Exactly eight, as §7 says: the twenty preserved books include the
        // onset slots, and a `min` over those is a different estimator (S6).
        let mut nine = books.clone();
        nine.push(one_book(237, 6700));
        let mut trace_nine = trace.clone();
        trace_nine.push(245.0);
        assert!(derive_offset(&nine, &trace_nine, 1.0 / 30.0).is_none(), "nine books is not eight");
        assert!(derive_offset(&books, &trace_nine, 1.0 / 30.0).is_none(), "one trace time too many");
    }

    /// V7(iii): the run's own onset frame must lie in one preserved book's
    /// **recorded** range — containment, never slot arithmetic. The arming
    /// frame between two books is the one frame the tiling leaves uncovered,
    /// and it is named as such rather than found in another book.
    #[test]
    fn the_onset_frame_lies_in_a_book_window() {
        let books = vec![frames_book(237, 1001, 1040), frames_book(238, 1042, 1081)];
        assert_eq!(onset_frame(1060, &books), Onset::Covered { book: 1 });
        assert_eq!(onset_frame(1040, &books), Onset::Covered { book: 0 });
        assert_eq!(onset_frame(1041, &books), Onset::ArmingFrame, "the frame between two books");
        assert_eq!(onset_frame(900, &books), Onset::Uncovered);
        // The tail of §14.1: a book armed at 6835 whose run ended 24 frames
        // later records 6836-6859. The recorded last frame decides; `arm + 40`
        // would claim 6874 and cover an onset that never happened.
        let tail = vec![frames_book(249, 6836, 6859)];
        assert_eq!(onset_frame(6859, &tail), Onset::Covered { book: 0 });
        assert_eq!(onset_frame(6860, &tail), Onset::Uncovered);
        // A gap of exactly one frame is the tiling's arming frame: the next
        // book arms on the frame after the last one closed, and records from
        // the frame after that (§7).
        let one = vec![frames_book(237, 1001, 1040), frames_book(238, 1042, 1081)];
        assert_eq!(onset_frame(1041, &one), Onset::ArmingFrame);
        assert_eq!(onset_frame(1042, &one), Onset::Covered { book: 1 });
        // A wider gap between two books that are both present is a `Gap`, and
        // **not** a lost book: the calibration slots are 10 s apart and a book
        // is 1.3 s of frames, so books 0 and 1 leave ~260 frames uncovered
        // with nothing missing. A lost book is `calibration_missing`'s answer,
        // from the slot map, not from the distance (C1).
        let apart = vec![frames_book(60, 1625, 1664), frames_book(70, 1910, 1949)];
        assert_eq!(onset_frame(1700, &apart), Onset::Gap);
        assert_eq!(onset_frame(1949, &apart), Onset::Covered { book: 1 });
        assert_eq!(onset_frame(900, &one), Onset::Uncovered);
        // V7's other half: fewer than the eight calibration books names the
        // slot that is missing, and never falls back to whatever books exist.
        let slots: Vec<u64> = vec![60, 70, 73, 75, 80, 90, 120, 150, 237, 238];
        let eight: Vec<Decoded> = CALIBRATION.iter().map(|&(slot, first, _)| one_book(slot, first)).collect();
        assert_eq!(calibration_missing(&eight, &slots), None);
        assert_eq!(calibration_missing(&eight[..7], &slots), Some(150), "the eighth calibration slot");
        assert_eq!(calibration_missing(&eight[..3], &slots), Some(75), "the first one missing");
        // A hole in the middle, not a truncation: slot 75 has no book, and a
        // count of books would name 150 instead (S5).
        let hole: Vec<Decoded> = CALIBRATION
            .iter()
            .filter(|&&(slot, _, _)| slot != 75)
            .map(|&(slot, first, _)| one_book(slot, first))
            .collect();
        assert_eq!(calibration_missing(&hole, &slots), Some(75), "a hole names the hole");
    }

    /// The harness call the wiring adds (note §12 step 6): V7's engine over the
    /// preserved books, as one answer — the missing calibration slot first, then
    /// the offset, then the onset's book. It **composes** the three seams and
    /// derives nothing of its own: the estimator the arm reads is
    /// [`derive_offset`]'s, and coverage is containment in a recorded range.
    #[test]
    fn v7_names_the_book_the_onset_lies_in() {
        let books: Vec<Decoded> = CALIBRATION.iter().map(|&(slot, first, _)| one_book(slot, first)).collect();
        let slots: Vec<u64> = vec![60, 70, 73, 75, 80, 90, 120, 150];
        let trace: Vec<f64> = CALIBRATION.iter().map(|&(_, _, t)| t).collect();
        let frame = 1.0 / 30.0;
        // Inside the sixth book: slot 90 records frames 2488..=2527.
        let out = v7(&books, &slots, &trace, 2500, frame);
        let V7::Covered { offset, spread, book } = out else { panic!("{out:?}") };
        assert_eq!(book, 5, "the onset's book, by containment");
        let (want, want_spread) = derive_offset(&books, &trace, frame).expect("eight calibration books");
        assert_eq!((offset, spread), (want, want_spread), "the calibration books' offset, not a second estimator");
        assert!((offset - 14.7407).abs() < 0.005, "{offset}");
        assert!(out.ok());
        // Fewer than the eight calibration books: the missing slot is named, and
        // no offset is derived from whatever books exist.
        let short = v7(&books[..7], &slots, &trace[..7], 2500, frame);
        assert_eq!(short, V7::Missing(150), "{short:?}");
        assert!(!short.ok(), "a book that was never written is INCONCLUSIVE");
        // A gap between two adjacent books is not coverage, and neither is an
        // onset outside every recorded range.
        assert_eq!(v7(&books, &slots, &trace, 1700, frame), V7::NotCovered(Onset::Gap));
        assert_eq!(v7(&books, &slots, &trace, 900, frame), V7::NotCovered(Onset::Uncovered));
        // More than the eight calibration books: `derive_offset` refuses the
        // superset, and V7 names that rather than an onset fault (N4).
        let mut nine = books.clone();
        nine.push(one_book(237, 6700));
        let mut trace_nine = trace.clone();
        trace_nine.push(245.0);
        assert_eq!(v7(&nine, &slots, &trace_nine, 2500, frame), V7::Uncalibrated { books: 9, trace: 9 });
    }
}
