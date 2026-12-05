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

/// The frame line's rescue clause, when it engaged: per frame, the views
/// rescued with a copy of their own bytes, the view bytes they declare, and the
/// ones left null. Printed whether renderer port 5 is on or off: a view off the
/// host's 256 bytes is the default path's problem.
fn rescue_line(frames: f64) {
    let rescued = RESCUE[0].swap(0, Relaxed);
    let bytes = RESCUE[1].swap(0, Relaxed);
    let null = RESCUE[2].swap(0, Relaxed);
    if rescued == 0 && null == 0 {
        return;
    }
    tracing::info!(
        "constant buffer views off the host's 256 bytes per frame: {:.1} rescued with an exact aligned copy ({:.1} KB of view bytes), {:.1} left null",
        rescued as f64 / frames.max(1e-9),
        bytes as f64 / frames.max(1e-9) / 1024.0,
        null as f64 / frames.max(1e-9),
    );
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
        assert!(line.contains(&format!("= {} us", total)), "the total is not printed as the sum a reader subtracts from: {line}");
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
        let before = split::snapshot();
        super::still_null();
        let after = split::snapshot();
        assert_eq!(after.null - before.null, 1, "a view left null did not count itself");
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
