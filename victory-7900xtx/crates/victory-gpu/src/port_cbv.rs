//! Renderer port #5: the title's constant buffers read by the card where the
//! title has them (`VICTORY_PORT_CBV=1`, off by default; read in [`on`]).
//!
//! What the console allows: a constant buffer anywhere on 16 bytes. What
//! D3D12 asks: a constant buffer view on 256. So the layer made every
//! constant buffer a draw's tables name afresh at each submission: a copy of
//! its bytes (out of title memory, on the CPU) into upload memory of its own
//! on 256, and a view of that ([`crate::draw`]'s tables, `defer_constants`):
//! ~23,000 a frame of the city, ~9 MB, and as many steps of the submitting
//! thread. With renderer port 1 (`VICTORY_PORT_CONSTANTS=1`) the memory they
//! are copied out of is the card's to read in place already.
//!
//! What is done here instead: shaders are translated to read constant buffers
//! as raw bytes (`victory_shader::emit::constants_raw`): a table's through
//! the raw twin of its slot, a root one as a root SRV. A raw view starts on 16
//! bytes, a root SRV on 4. So a constant buffer of a table in title memory in
//! place is a raw view of the title's bytes, made in the twin of its slot,
//! and nothing is copied or done at submission; a root one is bound at its
//! address as root SRVs are. Constant buffers anywhere else are copied as
//! before (the twin of their slot is a raw view of the copy, as it was).
//! The twin of a title slot that holds a constant buffer view is a raw view
//! of its bytes too (it was a constant buffer view: a raw read through one
//! on AMD has no end).
//!
//! What it assumes: what the card reads of a constant buffer at a draw is
//! what the title's CPU wrote before it submitted, as for every other title
//! buffer in place (renderer port 1): before, the copy at submission was
//! taken then whatever the title wrote after. The title writes its constants
//! into a ring it waits on its fences for.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Whether renderer port #5 is on: the shaders' side
/// (`victory_shader::emit::constants_raw`) and the host's views follow the
/// same switch.
pub(crate) fn on() -> bool {
    victory_shader::emit::constants_raw()
}

/// Whether a table's constant buffer in title memory in place is given to the
/// card where it is (on with the port; `VICTORY_PORT_CBV_PLACE=0`: copied as
/// before, and read through the raw twin all the same). With
/// `VICTORY_AB=<s>,VICTORY_PORT_CBV_PLACE` (diagnostics builds) on and off
/// while the title runs: both sides measured in one run.
pub(crate) fn in_place_on() -> bool {
    on() && crate::toggled!("VICTORY_PORT_CBV_PLACE")
}

/// Since the last line: tables' constant buffers given in place, their bytes;
/// copied as before because not in place, because not on 16 bytes; title
/// slots' constant buffers whose twin is a raw view.
static STATS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// A table's constant buffer of `size` bytes was given in place.
pub(crate) fn in_place(size: u32) {
    STATS[0].fetch_add(1, Relaxed);
    STATS[1].fetch_add(u64::from(size), Relaxed);
}

/// A table's constant buffer was copied as before: `aligned` false when it
/// is in place but not on 16 bytes.
pub(crate) fn copied(aligned: bool) {
    STATS[if aligned { 2 } else { 3 }].fetch_add(1, Relaxed);
}

/// A title slot's constant buffer view got a raw twin.
pub(crate) fn twinned() {
    STATS[4].fetch_add(1, Relaxed);
}

/// Whether a constant buffer at host address `gpu` can be a raw view of
/// those bytes: on 16 bytes.
pub(crate) fn raw_ok(gpu: u64) -> bool {
    gpu.is_multiple_of(16)
}

/// Since the last frame-rate line: constant buffer views the host cannot name
/// on its 256 bytes (`crate::descriptor::host` `make_twinned`) that got an
/// exact 256-aligned copy of their own bytes, the view bytes they justify, and
/// those no copy could be made for — they stay null, and every read through
/// them is zeros. These are every run's numbers, with the renderer port off as
/// well.
static RESCUE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// A constant buffer view off the host's 256 bytes was given an exact aligned
/// copy of its own bytes and a descriptor on that; `bytes` is the range the
/// view justifies. Counted whether the copy was made now or handed back kept
/// from the cache (and not filled then), so this is the views' bytes, not the
/// bytes filled: the copy's window is `bytes.next_multiple_of(256)`, and a copy
/// already up to date is not copied again.
pub(crate) fn rescued(bytes: u64) {
    RESCUE[0].fetch_add(1, Relaxed);
    RESCUE[1].fetch_add(bytes, Relaxed);
}

/// A constant buffer view off the host's 256 bytes was left null: no copy of
/// its bytes could be had.
pub(crate) fn still_null() {
    RESCUE[2].fetch_add(1, Relaxed);
}

/// The views left null since the last frame line, without taking them: for
/// tests only, which is why it is not in a diagnostics build's library
/// ([`split::snapshot`] of the other counter the same edge raises).
#[cfg(all(test, feature = "diagnostics"))]
pub(crate) fn nulls() -> u64 {
    RESCUE[2].load(Relaxed)
}

/// T047: where the rescue's per-frame time goes, split into the phases a
/// reader subtracts, and the counts each ran for.
///
/// The phases are disjoint and in the order a rescue pays them, so they add up
/// to the rescue's own time; [`Taken::total_ns`] is that sum and the line
/// prints it after the phases, so a reader checks the partition instead of
/// trusting it. Each is named on the line with its unit (`us` a frame):
///
/// | phase | where | what it prices |
/// | --- | --- | --- |
/// | `SCAN` | `descriptor::host` `make_twinned`, the `View::Constant` arm | `shadow::find` and the alignment decision, for every constant view whose copy was found, aligned or not (`ALIGNED` says how many of `SCANNED` were; a view with no copy is no candidate and is priced nowhere) |
/// | `CACHE` | `shadow::exact_made` | waiting for the copies table's mutex |
/// | `LOOKUP` | under that mutex | the key's lookup, `moment`, `busy_in` |
/// | `ALLOC` | a miss | the idle sweep, `shared_buffer`, the name, `Shadow::new`, the insert |
/// | `COPY_WAIT` | `shadow::fill_copy` | waiting for the copy's own merge lock |
/// | `COPY` | `shadow::fill_copy` | the title's bytes read in and the rounded tail zeroed (`COPIED` is the bytes asked for, `FILLED` the fills) |
/// | `DESC` | back in `make_twinned` | the views made on the copy and the copy's buffer kept |
/// | `FOLLOW` | `descriptor::host` `buffer_copy`'s constant arm | the per-slot re-decision the heap pass and a draw's `readable` ask (`FOLLOWED` askings, `ANSWERED` those that named a copy) |
///
/// A diagnostics build's mark is a `QueryPerformanceCounter` read, about 25 ns,
/// and a rescued view takes seven of them (eight when it has to allocate): the
/// split itself is ~0.1 ms of a 20 ms frame. Without the feature no mark is
/// made, no counter moves and no phase is timed — a plain build runs the code
/// it ran before, so a release build and a run measured without the feature are
/// unchanged (and the line says so rather than printing zeros).
pub(crate) mod split {
    #![cfg_attr(not(feature = "diagnostics"), allow(dead_code))]

    use std::sync::atomic::AtomicU64;
    #[cfg(feature = "diagnostics")]
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Instant;

    /// The make path's decision: `shadow::find` and the alignment test.
    pub(crate) const SCAN: usize = 0;
    /// Waiting for the copies table's mutex.
    pub(crate) const CACHE: usize = 1;
    /// Under that mutex: the key's lookup, `moment`, `busy_in`.
    pub(crate) const LOOKUP: usize = 2;
    /// A miss: the idle sweep, the allocation, the name, `Shadow::new`.
    pub(crate) const ALLOC: usize = 3;
    /// Waiting for a copy's merge lock.
    pub(crate) const COPY_WAIT: usize = 4;
    /// The title's bytes read into the copy, its rounded tail zeroed.
    pub(crate) const COPY: usize = 5;
    /// The views made on the copy and the copy's buffer kept.
    pub(crate) const DESC: usize = 6;
    /// `buffer_copy`'s constant arm: the per-slot re-decision.
    pub(crate) const FOLLOW: usize = 7;
    const PHASES: usize = 8;

    static NS: [AtomicU64; PHASES] = [const { AtomicU64::new(0) }; PHASES];
    /// Views the make path decided on, of them on the host's 256 already.
    static SCANNED: AtomicU64 = AtomicU64::new(0);
    static ALIGNED: AtomicU64 = AtomicU64::new(0);
    /// Copies of their own bytes made, and the fills and bytes they were given.
    static MADE: AtomicU64 = AtomicU64::new(0);
    static FILLED: AtomicU64 = AtomicU64::new(0);
    static COPIED: AtomicU64 = AtomicU64::new(0);
    /// Per-slot re-decisions, and those that named a copy.
    static FOLLOWED: AtomicU64 = AtomicU64::new(0);
    static ANSWERED: AtomicU64 = AtomicU64::new(0);
    /// Views left null.
    static NULL: AtomicU64 = AtomicU64::new(0);

    /// Where a phase began; [`took`] adds the time since. `None` is a mark that
    /// measures nothing: the `exact` a re-decision asks for runs inside
    /// `FOLLOW`, and timing its table lookup twice would make the phases sum
    /// past their total.
    pub(crate) struct Mark(Option<Instant>);

    /// A mark for a phase this path pays.
    #[inline(always)]
    pub(crate) fn mark() -> Mark {
        #[cfg(feature = "diagnostics")]
        let mark = Mark(Some(Instant::now()));
        #[cfg(not(feature = "diagnostics"))]
        let mark = Mark(None);
        mark
    }

    /// A mark only where `on`: a phase one arm of a path pays and another does
    /// not.
    #[inline(always)]
    pub(crate) fn mark_if(on: bool) -> Mark {
        #[cfg(feature = "diagnostics")]
        let mark = Mark(on.then(Instant::now));
        #[cfg(not(feature = "diagnostics"))]
        let mark = {
            let _ = on;
            Mark(None)
        };
        mark
    }

    /// Adds the time since `from` to `phase`, where that mark measured any.
    #[inline(always)]
    pub(crate) fn took(phase: usize, from: Mark) {
        #[cfg(feature = "diagnostics")]
        if let Some(since) = from.0 {
            NS[phase].fetch_add(since.elapsed().as_nanos() as u64, Relaxed);
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            let _ = (phase, from);
        }
    }

    /// A constant view reached the make path's decision.
    #[inline(always)]
    pub(crate) fn scanned() {
        #[cfg(feature = "diagnostics")]
        SCANNED.fetch_add(1, Relaxed);
    }

    /// One of those was on the host's 256 bytes already: no rescue, no copy.
    #[inline(always)]
    pub(crate) fn aligned() {
        #[cfg(feature = "diagnostics")]
        ALIGNED.fetch_add(1, Relaxed);
    }

    /// A copy of a view's own bytes was made.
    #[inline(always)]
    pub(crate) fn made() {
        #[cfg(feature = "diagnostics")]
        MADE.fetch_add(1, Relaxed);
    }

    /// A copy was filled: `bytes` of the view's own range, read in.
    #[inline(always)]
    pub(crate) fn filled(bytes: u64) {
        #[cfg(feature = "diagnostics")]
        {
            FILLED.fetch_add(1, Relaxed);
            COPIED.fetch_add(bytes, Relaxed);
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            let _ = bytes;
        }
    }

    /// A constant view was re-decided off the heap's slots; `answered` false
    /// when it named no copy (aligned, or no copy could be had).
    #[inline(always)]
    pub(crate) fn followed(answered: bool) {
        #[cfg(feature = "diagnostics")]
        {
            FOLLOWED.fetch_add(1, Relaxed);
            if answered {
                ANSWERED.fetch_add(1, Relaxed);
            }
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            let _ = answered;
        }
    }

    /// A view off the host's 256 bytes was left null.
    #[inline(always)]
    pub(crate) fn left_null() {
        #[cfg(feature = "diagnostics")]
        NULL.fetch_add(1, Relaxed);
    }

    /// Whether a constant buffer at host address `gpu` is off the host's 256
    /// bytes: a view of it needs an exact copy of its own bytes (T010). The one
    /// place that answers it, so the make path and the re-decision cannot
    /// disagree about what a candidate is.
    #[inline(always)]
    pub(crate) fn off_256(gpu: u64) -> bool {
        !gpu.is_multiple_of(256)
    }

    /// The counters as they stand, without taking them: for tests only, which
    /// is why it is not in a diagnostics build's library.
    #[cfg(all(test, feature = "diagnostics"))]
    pub(crate) fn snapshot() -> Taken {
        Taken {
            ns: std::array::from_fn(|i| NS[i].load(Relaxed)),
            scanned: SCANNED.load(Relaxed),
            aligned: ALIGNED.load(Relaxed),
            made: MADE.load(Relaxed),
            filled: FILLED.load(Relaxed),
            copied: COPIED.load(Relaxed),
            followed: FOLLOWED.load(Relaxed),
            answered: ANSWERED.load(Relaxed),
            null: NULL.load(Relaxed),
        }
    }

    /// [`snapshot`], and the counters start again from zero.
    pub(crate) fn take() -> Taken {
        #[cfg(feature = "diagnostics")]
        let taken = Taken {
            ns: std::array::from_fn(|i| NS[i].swap(0, Relaxed)),
            scanned: SCANNED.swap(0, Relaxed),
            aligned: ALIGNED.swap(0, Relaxed),
            made: MADE.swap(0, Relaxed),
            filled: FILLED.swap(0, Relaxed),
            copied: COPIED.swap(0, Relaxed),
            followed: FOLLOWED.swap(0, Relaxed),
            answered: ANSWERED.swap(0, Relaxed),
            null: NULL.swap(0, Relaxed),
        };
        #[cfg(not(feature = "diagnostics"))]
        let taken = Taken::default();
        taken
    }

    /// One frame line's worth of the split: what [`take`] found and how to say
    /// it, or nothing when the rescue did not engage.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Taken {
        /// ns a frame per phase, by the constants above.
        pub(crate) ns: [u64; PHASES],
        pub(crate) scanned: u64,
        pub(crate) aligned: u64,
        pub(crate) made: u64,
        pub(crate) filled: u64,
        /// The view bytes asked for (not the 256-rounded window filled).
        pub(crate) copied: u64,
        pub(crate) followed: u64,
        pub(crate) answered: u64,
        pub(crate) null: u64,
    }

    impl Taken {
        /// The phases' sum: what a rescue cost, as measured, in ns.
        pub(crate) fn total_ns(&self) -> u64 {
            self.ns.iter().sum()
        }

        /// The split as one line over `frames`, or `None` when nothing
        /// engaged (so no run's trace carries a line of zeros).
        ///
        /// The phases come first and the total after them, so the reading is
        /// `scan + cache-wait + … + follow = total`: a phase that does not
        /// explain its share is the one to look at, and a phase printing `0 us`
        /// while `RESCUED` moved is one the path did not enter.
        pub(crate) fn line(&self, frames: f64) -> Option<String> {
            if self.total_ns() == 0 && self.scanned == 0 && self.followed == 0 && self.null == 0 {
                return None;
            }
            let frames = frames.max(1e-9);
            let us = |ns: u64| ns as f64 / 1000.0 / frames;
            let n = |v: u64| v as f64 / frames;
            Some(format!(
                "cbv rescue split per frame (T047): scan {:.0} us + cache-wait {:.0} us + lookup {:.0} us + alloc {:.0} us \
                 + copy-wait {:.0} us + copy {:.0} us + descriptor {:.0} us + follow {:.0} us = {:.0} us; \
                 of {:.0} views {:.0} on the host's 256 already, {:.0} copies made, {:.0} B filled in {:.1} fills, \
                 {:.0} per-slot re-decisions ({:.0} answered a copy), {:.1} left null",
                us(self.ns[SCAN]),
                us(self.ns[CACHE]),
                us(self.ns[LOOKUP]),
                us(self.ns[ALLOC]),
                us(self.ns[COPY_WAIT]),
                us(self.ns[COPY]),
                us(self.ns[DESC]),
                us(self.ns[FOLLOW]),
                us(self.total_ns()),
                n(self.scanned),
                n(self.aligned),
                n(self.made),
                n(self.copied),
                n(self.filled),
                n(self.followed),
                n(self.answered),
                n(self.null),
            ))
        }
    }

    /// The split on the frame line, when the rescue engaged. A build without
    /// the feature says so once, not once a frame-rate interval: a run whose
    /// trace carries the note has no split to give, and the arm is void rather
    /// than zero, but a release run's trace is not to be filled with it.
    pub(crate) fn print(taken: Taken, frames: f64) {
        #[cfg(feature = "diagnostics")]
        if let Some(line) = taken.line(frames) {
            tracing::info!("{line}");
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            static SAID: std::sync::Once = std::sync::Once::new();
            let _ = (taken, frames);
            SAID.call_once(|| {
                tracing::info!(
                    "cbv rescue split: not measured in this build (built without the diagnostics feature; T047 needs `--features diagnostics`)"
                );
            });
        }
    }
}


/// The frame line's rescue clause, when it engaged: per frame, the views
/// rescued with a copy of their own bytes, the view bytes they declare, and the
/// ones left null. Printed whether renderer port 5 is on or off: a view off the
/// host's 256 bytes is the default path's problem.
fn rescue_line(frames: f64) {
    let rescued = RESCUE[0].swap(0, Relaxed);
    let bytes = RESCUE[1].swap(0, Relaxed);
    let null = RESCUE[2].swap(0, Relaxed);
    // T047: taken every frame line, printed only when the rescue engaged, so a
    // frame line that says nothing about the rescue leaves no counters to
    // carry into the next one.
    let taken = split::take();
    if rescued == 0 && null == 0 {
        return;
    }
    tracing::info!(
        "constant buffer views off the host's 256 bytes per frame: {:.1} rescued with an exact aligned copy ({:.1} KB of view bytes), {:.1} left null",
        rescued as f64 / frames.max(1e-9),
        bytes as f64 / frames.max(1e-9) / 1024.0,
        null as f64 / frames.max(1e-9),
    );
    split::print(taken, frames);
}

/// For the frame-rate line.
pub(crate) fn log(frames: f64) {
    rescue_line(frames);
    if !on() {
        return;
    }
    let s: Vec<f64> = STATS.iter().map(|s| s.swap(0, Relaxed) as f64 / frames.max(1e-9)).collect();
    tracing::info!(
        "renderer port 5 (VICTORY_PORT_CBV=1) per frame: {:.0} tables' constant buffers read by the card in place ({:.1} KB not copied, \
         no step at submission); copied as before: {:.0} not in place, {:.0} not on 16 bytes; {:.0} title slots' constant buffers with a raw twin",
        s[0],
        s[1] / 1024.0,
        s[2],
        s[3],
        s[4],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_views_need_sixteen_bytes() {
        assert!(raw_ok(0x3500_0010));
        assert!(raw_ok(0x3500_0100));
        assert!(!raw_ok(0x3500_0008));
        assert!(!raw_ok(0x3500_0004));
    }
}

/// T047: the counters the rescue's cost is split into, pinned at their edges.
///
/// Deterministic and device-free on purpose: T010's first RED was vacuous
/// because every test returned before it built anything, so nothing here asks
/// for a host device. What is pinned is the counter algebra and the line's
/// contract (each phase named, its unit named, the total the sum), the
/// candidate test itself, and the two production edges that justify no copy at
/// all (`shadow::exact_filled`'s zero-byte and off-dword asks, which return
/// before any device is asked for).
///
/// The build these run in needs the crate's `diagnostics` feature as well as
/// `test`: `cargo test --profile diag -p victory-gpu --lib --features
/// diagnostics`.
#[cfg(all(test, feature = "diagnostics"))]
mod rescue_split_tests {
    use super::split::{self, ALLOC, COPY, DESC, LOOKUP, SCAN, Taken};

    /// One phase's name as the line must spell it, and the figure it must put
    /// beside it for `ns` (all phases given the same figure in these tests).
    const NAMED: [&str; 8] = ["scan", "cache-wait", "lookup", "alloc", "copy-wait", "copy", "descriptor", "follow"];

    #[test]
    fn a_frame_that_rescued_nothing_splits_into_nothing() {
        let taken = Taken::default();
        assert_eq!(taken.total_ns(), 0, "no phase ran, so there is no time to split");
        assert_eq!(
            taken.line(3.0),
            None,
            "a frame with no rescued view printed a split line: every run's trace would carry a line of zeros"
        );
    }

    #[test]
    fn one_rescued_view_lands_in_the_phases_a_reader_subtracts() {
        let mut ns = [0u64; 8];
        ns[SCAN] = 2_000;
        ns[LOOKUP] = 3_000;
        ns[ALLOC] = 40_000;
        ns[COPY] = 1_000;
        ns[DESC] = 6_000;
        let taken = Taken { scanned: 1, made: 1, filled: 1, copied: 512, ns, ..Default::default() };
        let total = 52_000;
        assert_eq!(taken.total_ns(), total, "the split's total is not the sum of its phases");
        let line = taken.line(1.0).expect("one rescued view prints a split");
        // `total` is nanoseconds, as `Taken` holds them; the line prints
        // microseconds, so the figure it must carry is `total / 1_000`. (The
        // first cut of this assertion compared the nanosecond sum against the
        // microsecond line — "= 52000 us" for a line that says "= 52 us" — and
        // could never have held: the printer is right, the expectation was in
        // the wrong unit. The figures the line prints are checked against the
        // sum on either side of it by the two assertions here.)
        assert!(
            line.contains(&format!("= {} us", total / 1_000)),
            "the total is not printed as the sum a reader subtracts from: {line}"
        );
        assert_eq!(
            line.split(" + ").count(),
            8,
            "the line does not print eight phases before its total, so a phase is in the total but not on the line: {line}"
        );
        assert!(line.contains("scan 2 us"), "the scan's figure or its unit is missing: {line}");
        assert!(line.contains("alloc 40 us"), "the allocation's figure or its unit is missing: {line}");
        assert!(line.contains("descriptor 6 us"), "the descriptor's figure or its unit is missing: {line}");
        assert!(line.contains("1 copies made"), "the copies made are not named: {line}");
        assert!(line.contains("512 B filled"), "the bytes filled are not named: {line}");
    }

    #[test]
    fn an_aligned_view_pays_the_scan_and_no_copy() {
        let mut ns = [0u64; 8];
        ns[SCAN] = 1_500;
        let taken = Taken { scanned: 1, aligned: 1, ns, ..Default::default() };
        assert_eq!(taken.total_ns(), 1_500, "an aligned view must pay nothing but the decision");
        assert_eq!((taken.made, taken.filled, taken.copied), (0, 0, 0), "an aligned view was given a copy");
        let line = taken.line(1.0).expect("a scanned view prints a split");
        assert!(line.contains("of 1 views 1 on the host's 256 already"), "the aligned count is not named: {line}");
        assert!(line.contains("0 copies made"), "an aligned view is not said to have made no copy: {line}");
    }

    #[test]
    fn a_view_left_null_counts_one_and_copies_no_bytes() {
        // A view left null is one edge of the production path and it raises two
        // counters, in this order (`descriptor/host.rs:4941`: `make_twinned`'s
        // null edge): the rescue's own, which the frame line reports
        // (`still_null`), and the split's, which the split line's `left null`
        // column reports (`split::left_null`). This test called the first and
        // asserted on the second, so it could not have held however the code
        // behaved; it now drives the edge as the production path does and
        // checks both.
        let before = split::snapshot();
        let rescued_before = super::nulls();
        super::still_null();
        split::left_null();
        let after = split::snapshot();
        assert_eq!(after.null - before.null, 1, "a view left null did not count itself in the split");
        assert_eq!(
            super::nulls() - rescued_before,
            1,
            "a view left null did not count itself on the frame line: the two counters of one edge disagree"
        );
        assert_eq!(after.copied - before.copied, 0, "a view left null counted copy bytes");
        assert_eq!(after.made - before.made, 0, "a view left null made a copy");
        assert_eq!(after.filled - before.filled, 0, "a view left null was filled");
    }

    #[test]
    fn the_split_line_names_every_phase_with_its_unit() {
        let taken = Taken {
            scanned: 509,
            aligned: 4,
            made: 301,
            filled: 305,
            copied: 240_000,
            followed: 812,
            answered: 505,
            ns: [1_000_000; 8],
            ..Default::default()
        };
        let line = taken.line(1.0).expect("a frame with rescues prints a split");
        for name in NAMED {
            assert!(
                line.contains(&format!("{name} 1000 us")),
                "the split does not name the {name} phase with its figure and unit: {line}"
            );
        }
        assert_eq!(taken.total_ns(), 8_000_000, "the total is not the sum of the eight phases");
    }

    #[test]
    fn the_candidate_test_is_the_hosts_256_bytes() {
        assert!(split::off_256(0x7f00_0000_0110), "16 bytes past 256 is a candidate");
        assert!(split::off_256(0x7f00_0000_0101));
        assert!(!split::off_256(0x7f00_0000_0100), "a view on 256 is not a candidate");
        assert!(!split::off_256(0), "nothing is not a candidate");
        assert!(!split::off_256(0x1000));
    }

    #[test]
    fn an_ask_that_justifies_no_copy_takes_no_phase_time() {
        let before = split::snapshot();
        assert!(
            crate::shadow::exact_filled(0x7f00_0000_0110, 0).is_none(),
            "an ask for no bytes was answered with a copy"
        );
        assert!(
            crate::shadow::exact_filled(0x7f00_0000_0112, 64).is_none(),
            "an ask off the title's dwords was answered with a copy"
        );
        let after = split::snapshot();
        assert_eq!(after.ns, before.ns, "an ask that justifies no copy took phase time");
        assert_eq!(
            (after.made, after.filled, after.copied),
            (before.made, before.filled, before.copied),
            "an ask that justifies no copy made, filled or counted bytes"
        );
    }
}
