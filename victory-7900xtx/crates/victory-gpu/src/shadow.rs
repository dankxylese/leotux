//! Host copies of title buffers (decision 0007, step 3 and "Copies of title
//! memory"). Title buffers are title memory, which the host GPU cannot
//! read, so a buffer a draw uses gets a persistent host buffer of its size
//! on first use (system memory shaders may also write), and the ranges each
//! submission reads (vertex, index and constant data, buffer views) are
//! brought up to date from title memory before it runs: the 64 KiB pages
//! the title wrote since they were last copied ([`crate::watch`]: write
//! watching, or read-only guards on physical-page views), all of it where
//! neither works. A title GPU address inside the buffer is the same offset
//! in its copy. Ranges shaders write go back to title memory after the
//! submission ([`Shadow::gpu_writes`]).
//!
//! shortcut: only the ranges draws are known to read are brought up to
//! date (vertex and index buffer views, constant buffers in tables, root
//! descriptors, buffer views in tables); buffers read through directly
//! indexed heaps keep what their first use copied.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::{HostList, host};
use crate::watch::PAGE;

/// What a copy holds of title memory, and after which asking: page notes and
/// range notes, read and updated under one lock (born `b14f90d`), with this
/// tree's [`Ranged`] (the last few ranges taken whole and the longest — the
/// one range pair upstream kept lost the envelope a frame alternates).
struct CopyNotes {
    /// For each page from the buffer's first, the asking after which it
    /// was last copied (0: never).
    pages: Vec<u64>,
    /// How many of `pages` are still 0: blocks no refresh has copied. A note
    /// is only ever raised, so this only falls, and 0 says the copy has no
    /// block left to copy for the first time: the refresh's walk then has only
    /// the journal's written blocks to look at (`Shadow::walk_stale`).
    untaken: usize,
    /// The last few ranges taken whole and the longest, and the asking after
    /// each. These also describe copies of partial pages.
    ranges: Ranged,
}

impl CopyNotes {
    /// The latest asking after which a range covering `[from, to)` was
    /// taken whole (0: none is known).
    fn ranged(&self, from: usize, to: usize) -> u64 {
        self.ranges.holding(from, to)
    }
}

/// One whole-copied range as the lock-free mirror holds it ([`Shadow::ranged`],
/// `VICTORY_QUICK_ASK`).
#[derive(Default)]
struct RangedMirror {
    from: AtomicU64,
    to: AtomicU64,
    at: AtomicU64,
}

impl RangedMirror {
    /// The asking after which it was taken, if its range holds `[from, to)`
    /// and the reader's snapshot of the mirror is the published one.
    fn holding(&self, from: usize, to: usize) -> u64 {
        let (lo, hi) = (self.from.load(Ordering::Relaxed), self.to.load(Ordering::Relaxed));
        let at = self.at.load(Ordering::Relaxed);
        if hi != 0 && lo <= from as u64 && (to as u64) <= hi { at } else { 0 }
    }

    fn set(&self, (from, to, at): (usize, usize, u64)) {
        self.from.store(from as u64, Ordering::Relaxed);
        self.to.store(to as u64, Ordering::Relaxed);
        self.at.store(at, Ordering::Relaxed);
    }
}

/// A title buffer's host copy.
pub(crate) struct Shadow {
    /// Title memory's pages of 4 KiB (from the one `start` lies in on), a bit
    /// each, that what shaders wrote was put into since a refresh last looked
    /// at them ([`Shadow::take_landed`]); empty until then.
    landings: Mutex<Vec<u64>>,
    /// Whether any is.
    landing: std::sync::atomic::AtomicBool,
    /// The bytes of `buffer`, once asked.
    width: std::sync::OnceLock<u64>,
    pub(crate) buffer: ID3D12Resource,
    data: *mut u8,
    gpu: u64,
    /// Where the title buffer starts and how long it is.
    start: u64,
    len: u64,
    /// Page and range notes are read and updated under the same lock.
    copied: Mutex<CopyNotes>,
    /// Raised with every take recorded in `copied`'s ranges: what says a span
    /// whose summaries said "not untouched" need not be asked again until the
    /// copy takes something ([`DIRTY_AT`]).
    took: std::sync::atomic::AtomicU64,
    /// The two range notes of `copied` a refresh asks about most (the longest
    /// taken whole and the last), mirrored without its lock and published
    /// under a seqlock: `ranged_seq` even, and unchanged around the reads,
    /// means they are one consistent set (`VICTORY_QUICK_ASK`).
    ranged_seq: AtomicU64,
    ranged: [RangedMirror; 2],
    /// The title's memory behind the copy is gone (the title released the
    /// buffer, or an in-place window there was let go): nothing can be
    /// brought up to date from it any more, and asking about it is left out
    /// (`VICTORY_DEAD_COPIES=0`: asked about as before).
    dead: AtomicBool,
    /// Whether the memory is write-watched: unknown, yes, no.
    watched: AtomicU8,
    /// Ranges shaders of a submission not yet copied back may be writing:
    /// title memory there is older than the copy.
    pending: Mutex<Vec<(usize, usize)>>,
    /// How many `pending` holds, as a hint for readers
    /// (`VICTORY_QUICK_ASK`): an ask that finds none skips that lock, which
    /// every refresh of every copy took (a frame asked about view memory
    /// some 1,500 times, on up to seven threads).
    pending_count: AtomicU64,
    /// The generation of `pending`'s set: bumped under `pending`'s lock, and
    /// only when the set actually changes, so that what a refresh run saw of
    /// the set can be told from what a later point of use would find
    /// (`t003-refresh-readiness.md` §4 and §10, R2). A plan records it
    /// ([`plan::Plan::of`]) and [`crate::host::Batch::resolve`] acts on a claim
    /// only while it is the slot's still.
    pending_epoch: AtomicU32,
    /// With `VICTORY_WC_NO_BACK=1`: ranges shaders wrote and that were not
    /// copied back ([`crate::wc::no_back`]): title memory there is older
    /// than the copy for good, so a refresh that cannot tell what the CPU
    /// wrote (not watched) leaves them out.
    card_owned: Mutex<crate::wc::Ranges>,
    /// With [`relay`]: how many submissions not yet copied back declared
    /// each range of `pending` ([`Flights`]). Locked inside `pending`'s
    /// lock.
    flights: Mutex<Flights>,
    /// The copy's bytes before the submission ran, for the ranges its
    /// shaders write (`pending`), each at its offset in the copy: what the
    /// GPU wrote differs. Room for the whole copy; only those ranges' bytes
    /// are set (and read).
    before: Mutex<Option<Vec<u8>>>,
    /// Held shared while pieces of the copy are landed (`crate::land`), each
    /// its own bytes of it on several threads, and alone while title bytes
    /// go in under shader writes ([`Shadow::merge_under_writes`]), which
    /// takes `before`'s lock too. Taken ahead of that one.
    merging: RwLock<()>,
    /// With snapshots kept ([`keeps`]): which 64 KiB pieces of the snapshot
    /// hold the copy's bytes as they are now, and whether the snapshot is
    /// counted in [`KEPT_BYTES`].
    kept: Mutex<(Vec<bool>, bool)>,
    /// When the copy was last asked for (`crate::host::moment`): a window
    /// outside buffers nothing asked for in a while, and nothing holds, is
    /// let go ([`let_go_idle`]).
    used: AtomicU64,
    /// The lowest and highest title address asked for in the copy (a
    /// window is 4 MiB whatever was asked: measured for the memory line).
    asked: [AtomicU64; 2],
    /// Asks for the copy that gave no length (root views: they read from
    /// their address to the copy's end, whatever lies there).
    unsized_asks: AtomicU64,
    /// Whether shaders were ever declared to write it.
    written: std::sync::atomic::AtomicBool,
    /// A number no other copy has had. Its address is no name for a copy:
    /// one let go and another made may share it.
    id: u64,
    /// With [`cards`], for a big title buffer: `buffer` is in the card's
    /// own memory, and this is the rest of the copy.
    card: Option<Card>,
    /// A window of title memory outside buffers, not a title buffer's copy.
    window: bool,
    /// Of a copy with two sides: only the dwords the title changed go up,
    /// as with [`send_changed`] ([`by_address`]).
    changes_only: std::sync::atomic::AtomicBool,
    /// A window in card memory the CPU maps ([`window_mapped_for`]).
    mapped: bool,
    /// With `crate::inplace`: not a copy at all. `buffer` is placed in a
    /// heap opened on the title memory itself, so shaders read and write
    /// the title's own bytes and nothing is copied either way. The heap,
    /// and the bytes from the buffer's first byte to `start` (the heap
    /// begins on a 64 KiB line; a title buffer need not).
    place: Option<(windows::Win32::Graphics::Direct3D12::ID3D12Heap, u64)>,
    /// Test-only: the runs of this copy that a flush took out of its batch and
    /// judged — dropped as clean, or copied ([`Shadow::judged_runs`]). A run a
    /// claim re-applied is gone from the batch before any flush sees it, which
    /// leaves the batch exactly as a run never queued does; this count tells
    /// the two apart.
    #[cfg(test)]
    judged_runs: AtomicU64,
}

/// What a copy in the card's memory ([`cards`]) has beside the buffer
/// shaders see.
struct Card {
    /// The CPU's side, in the PC's memory: what `data` maps. Title memory
    /// is copied into it as into any copy, and what changed in it goes to
    /// the card's side before the next submission.
    staging: ID3D12Resource,
    /// The card side's bytes as they were when the submission's shaders
    /// started, in the card's memory too: made when shader writes are
    /// first declared for the copy, and compared with the card's side, on
    /// the card, after each submission that declares some.
    before: Mutex<Option<ID3D12Resource>>,
    /// Offsets of the copy whose bytes changed on the CPU's side and have
    /// not gone to the card's side yet.
    dirty: Mutex<Vec<(usize, usize)>>,
    /// With [`relay`]: the offsets that went from `dirty` to the card's
    /// side, each with the number of the send that took it
    /// ([`card_dirty`]), kept until a fetch sent after it has been merged.
    /// Locked inside `dirty`'s lock.
    sent: Mutex<SentRuns>,
    /// Whether something was put into `dirty` since it was last taken.
    touched: std::sync::atomic::AtomicBool,
    /// Whether the copy is in [`TOUCHED`] (once, until it is asked).
    listed: std::sync::atomic::AtomicBool,
    /// The copy itself, for [`TOUCHED`]: set where the copy is put in
    /// [`CARDED`] ([`carded`]).
    me: std::sync::OnceLock<std::sync::Weak<Shadow>>,
    /// The buffers' bytes (the title buffer's, rounded up to 64 KiB).
    size: u64,
}

/// What a copy took whole of title memory, and after which asking
/// ([`Shadow::copy_stale`]): the last few ranges and the longest.
///
/// A refresh of a copy is one of a few envelopes, again and again (the heap's
/// buffer views are 26 refreshes of the same 182 MB a frame); a page only
/// part of which a range holds cannot say so in `copied`, which is what a
/// range here answers. The last few are kept because the envelopes of a
/// frame alternate (its lists' views and the heap's), and the longest because
/// it covers the most of whatever comes next.
#[derive(Default)]
struct Ranged {
    /// The last [`Ranged::KEPT`] taken, newest at `next`'s predecessor.
    at: [(usize, usize, u64); Ranged::KEPT],
    next: usize,
    /// The longest of all taken (0, 0, 0: none).
    longest: (usize, usize, u64),
}

impl Ranged {
    const KEPT: usize = 4;

    fn add(&mut self, from: usize, to: usize, now: u64) {
        self.at[self.next] = (from, to, now);
        self.next = (self.next + 1) % Self::KEPT;
        if to - from >= self.longest.1.saturating_sub(self.longest.0) {
            self.longest = (from, to, now);
        }
    }

    /// The latest asking after which a range holding `[from, to)` was taken
    /// whole (0: none is known).
    fn holding(&self, from: usize, to: usize) -> u64 {
        // (The newest first: the span asked about is usually the last taken.)
        self.at
            .iter()
            .rev()
            .chain(std::iter::once(&self.longest))
            .filter(|r| r.0 < r.1 && r.0 <= from && to <= r.1)
            .map(|r| r.2)
            .max()
            .unwrap_or(0)
    }

    /// The two ranges [`Shadow::ranged`] mirrors without the notes' lock: the
    /// longest taken whole (it covers the most of whatever comes next) and
    /// the last (the one a frame's next ask is usually about). Both are of
    /// this set, so an answer off them is never newer than `holding`'s.
    fn mirrored(&self) -> [(usize, usize, u64); 2] {
        [self.longest, self.at[(self.next + Self::KEPT - 1) % Self::KEPT]]
    }
}

#[cfg(test)]
mod ranged_tests {
    use super::{PAGE, Ranged, RangedMirror};

    /// The mirror holds two ranges of the notes, and only answers inside one:
    /// an ask it answers is never newer than the notes' own answer, which is
    /// all `copy_stale` needs (a lower asking copies more, never less).
    #[test]
    fn the_mirror_never_answers_newer_than_the_notes() {
        let mut ranges = Ranged::default();
        let taken = [
            (0, 4 * PAGE, 3),
            (PAGE, 3 * PAGE, 7),
            (2 * PAGE, 9 * PAGE, 11),
            (0, PAGE, 13),
            (PAGE / 2, 2 * PAGE, 17),
        ];
        for &(from, to, at) in &taken {
            ranges.add(from, to, at);
            let [longest, newest] = ranges.mirrored();
            let mirrored = |from: usize, to: usize| {
                [longest, newest]
                    .iter()
                    .filter(|r| r.0 < r.1 && r.0 <= from && to <= r.1)
                    .map(|r| r.2)
                    .max()
                    .unwrap_or(0)
            };
            for from in [0, PAGE / 2, PAGE, 2 * PAGE, 3 * PAGE] {
                for to in [PAGE, 2 * PAGE, 3 * PAGE, 4 * PAGE, 9 * PAGE] {
                    if to <= from {
                        continue;
                    }
                    let notes = ranges.holding(from, to);
                    let mirror = mirrored(from, to);
                    assert!(mirror == 0 || mirror <= notes, "{from:#x}..{to:#x}: mirror {mirror} > notes {notes}");
                }
            }
        }
    }

    /// The range a frame asks about next is usually the one just taken: it is
    /// always of the two mirrored.
    #[test]
    fn the_last_range_taken_is_mirrored() {
        let mut ranges = Ranged::default();
        ranges.add(0, 4 * PAGE, 3);
        ranges.add(2 * PAGE, 9 * PAGE, 11);
        let [_, newest] = ranges.mirrored();
        assert_eq!(newest, (2 * PAGE, 9 * PAGE, 11));
        assert_eq!(ranges.holding(2 * PAGE, 9 * PAGE), 11);
    }

    /// A mirrored range answers for the spans inside it, and for no other.
    #[test]
    fn a_mirrored_range_answers_only_inside_it() {
        let mirror = RangedMirror::default();
        assert_eq!(mirror.holding(0, 1), 0);
        mirror.set((0x1000, 0x2000, 9));
        assert_eq!(mirror.holding(0x1000, 0x2000), 9);
        assert_eq!(mirror.holding(0x1800, 0x2000), 9);
        assert_eq!(mirror.holding(0x0fff, 0x2000), 0);
        assert_eq!(mirror.holding(0x1000, 0x2001), 0);
    }
}

/// Whether the host copies of big title buffers are in the card's own
/// memory (on by default since run 75 showed it holds: the BVH skinning
/// list went from 50.5 to 4.5 ms on the card; `VICTORY_CARD_BUFFERS=0`
/// keeps every copy in the PC's memory, as before. Read when a copy is
/// made, so it takes a fresh start).
///
/// Every host copy was a buffer in the PC's memory that the card reads
/// and writes over the bus, so that our code can fill it and compare it.
/// The title's shaders read almost all their buffer data from a few big
/// title buffers (in the gameplay frame of run 69, 190-330 MB of distinct
/// ranges of the 174 MB heap per list against 0-13 MB elsewhere), and a
/// skinning dispatch of ONE group of 32 threads took 1.8 ms on the card
/// (run 70): the time of some 170 loads one after the other, not of the
/// arithmetic.
///
/// With the switch, a title buffer of [`card_limits`]' size or more has two
/// sides. Shaders see `Shadow::buffer`, in the card's memory. The CPU's
/// side (`Card::staging`, what `Shadow::data` maps) takes title memory as
/// before, and the ranges that changed in it are copied to the card's side
/// before each submission (`Host::card_before`). What shaders wrote is
/// found on the card: after the submission's lists a compute pass of ours
/// compares each declared range, by 64 KiB piece, with the card side's
/// bytes from before (`Card::before`), and only the pieces that differ are
/// fetched and merged into title memory, byte by byte as
/// [`Shadow::copy_back`] does (`Host::card_back`, [`Shadow::card_merge`]).
/// No snapshot is taken and nothing is compared on the CPU for such a copy.
///
/// What it assumes is what [`keeps`] assumes: shaders write a copy only in
/// ranges declared as written. A write outside them is seen by later
/// shaders, as before, and goes back to the title the next time a declared
/// range holds its piece (before: never).
pub(crate) fn cards() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_BUFFERS").is_none_or(|v| v != "0"))
}

/// Default `(min_mb, max_mb)` for [`card_limits`] chosen from the adapter's
/// local VRAM budget (`DXGI_QUERY_VIDEO_MEMORY_INFO.Budget`), in bytes.
///
/// - Unknown (`None`, e.g. WARP) or `<= 12 GiB` (8–12 GB cards, whose WDDM
///   budget is below 12 GiB): `(16, 512)` MiB, matching the 12 GB baseline.
/// - `> 12 GiB` and `< 20 GiB` (16 GB cards, whose WDDM budget is typically
///   ~13.5–15.2 GiB): `(4, 2048)` MiB.
/// - `>= 20 GiB` (24–32+ GB cards): `(1, (budget_mb / 4).min(8192))` MiB,
///   capping at 25% of local budget (at most 8 GiB) so "before" twins (up to 2x)
///   still leave headroom for textures and render targets.
fn default_card_limits_mb(local_vram_budget: Option<u64>) -> (u64, u64) {
    let Some(budget_bytes) = local_vram_budget else {
        return (16, 512);
    };
    let budget_mb = budget_bytes >> 20;
    const TWELVE_GIB_MB: u64 = 12 * 1024;
    const TWENTY_GIB_MB: u64 = 20 * 1024;
    if budget_mb <= TWELVE_GIB_MB {
        (16, 512)
    } else if budget_mb < TWENTY_GIB_MB {
        (4, 2048)
    } else {
        (1, (budget_mb / 4).min(8192))
    }
}

/// Resolve `(min_bytes, max_bytes)` from the adapter's local VRAM budget and
/// optional explicit MiB overrides from `VICTORY_CARD_BUFFERS_MIN_MB` /
/// `VICTORY_CARD_BUFFERS_MB`.
fn resolve_card_limits(
    local_vram_budget: Option<u64>,
    min_mb_override: Option<u64>,
    max_mb_override: Option<u64>,
) -> (u64, u64) {
    const MIB: u64 = 1 << 20;
    let (default_min_mb, default_max_mb) = default_card_limits_mb(local_vram_budget);
    let min_bytes = min_mb_override.unwrap_or(default_min_mb).saturating_mul(MIB).max(MIB);
    let max_bytes = max_mb_override.unwrap_or(default_max_mb).saturating_mul(MIB);
    (min_bytes, max_bytes)
}

/// The smallest title buffer whose copy goes to the card's memory, and the
/// most bytes of such copies (their "before" twins not counted: a copy
/// shaders write takes its size twice), both in bytes:
/// `VICTORY_CARD_BUFFERS_MIN_MB` and `VICTORY_CARD_BUFFERS_MB`.
/// Defaults scale with the adapter's local VRAM budget (16 MiB / 512 MiB on
/// `<= 12 GiB` budgets, 4 MiB / 2048 MiB on 16 GB cards, 1 MiB / up to 8192 MiB
/// on `>= 20 GiB` budgets), and explicit env vars always override.
fn card_limits() -> (u64, u64) {
    static LIMITS: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    *LIMITS.get_or_init(|| {
        let env_mb = |name: &str| std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok());
        let vram_budget = crate::host::host().and_then(|h| h.video_memory()).map(|[budget, ..]| budget);
        let (mut min_bytes, max_bytes) = resolve_card_limits(
            vram_budget,
            env_mb("VICTORY_CARD_BUFFERS_MIN_MB"),
            env_mb("VICTORY_CARD_BUFFERS_MB"),
        );
        // `VICTORY_CARD_BUFFERS_MIN_KB` (after fxceless c36971b2) says the
        // least size in KiB, so that it can go under 1 MiB: 64 is every title
        // buffer. Copies under 1 MiB are nearly all there are and few bytes;
        // in the PC's memory every load, store and atomic a shader does on
        // them crosses the bus.
        if let Some(kib) = std::env::var("VICTORY_CARD_BUFFERS_MIN_KB").ok().and_then(|v| v.trim().parse::<u64>().ok())
            && kib > 0
        {
            min_bytes = kib << 10;
        }
        if card_all() {
            min_bytes = 0;
        }
        tracing::info!(
            vram_budget_mb = vram_budget.map(|b| b >> 20),
            card_buffers_min_kb = min_bytes >> 10,
            card_buffers_max_mb = max_bytes >> 20,
            "card buffer limits"
        );
        (min_bytes, max_bytes)
    })
}

/// Bytes alive of copies' card sides, and of their "before" twins.
static CARD_BYTES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Bytes of title-memory-by-address (RT BVH) arenas placed in local VRAM.
static BY_ADDRESS_CARD_BYTES: AtomicU64 = AtomicU64::new(0);

/// Local-VRAM buffer breakdown for the HUD: `[card_buffers_and_windows, bvh_arenas]`.
pub(crate) fn vram_breakdown() -> [u64; 2] {
    let bvh = BY_ADDRESS_CARD_BYTES.load(Ordering::Relaxed);
    let win = WINDOW_CARD_BYTES.load(Ordering::Relaxed).saturating_sub(bvh);
    let buf = CARD_BYTES[0].load(Ordering::Relaxed)
        + CARD_BYTES[1].load(Ordering::Relaxed)
        + win
        + WINDOW_MAPPED_BYTES.load(Ordering::Relaxed);
    [buf, bvh]
}

/// Whether the texture queue leaves room on the card for the card copies
/// of title buffers that are not made yet
/// (`VICTORY_CARD_ROOM_FOR_BUFFERS=1`; off by default).
///
/// The copies are made in one burst when the world loads (run 189: 94 of
/// its 95 within two seconds, right before the first world frame), and
/// [`card_for`] makes one only while the card is under eight tenths of its
/// budget. That held as long as the textures picked by index filled the
/// card after the burst. Since the texture queue keeps packed neighbours
/// (52b8060) it fills the card while the world loads: 85% and more at the
/// burst in runs 190 to 192, so one copy of 95 was made, the CPU looked
/// for shader writes in 600 to 720 MB a frame where it had been 30, and
/// the frame went from about 240 to 370-470 ms.
///
/// With the switch, the texture queue's rule (`resource::room`) counts the
/// part of [`card_limits`]' second number that no copy has taken yet as
/// used, and a copy may be made up to nine tenths of the budget: the room
/// it takes was kept for it. After the burst what is kept is what the
/// burst left of the limit (87 MB of 1,024 in run 189).
///
/// On by default from the build after run 199
/// (`VICTORY_CARD_ROOM_FOR_BUFFERS=0`: off, as before). Run 193 had it on and still made 31 copies of 95: the copies
/// and the world's render targets (+1,603 MB) arrive in the same first
/// world frame and raced for the 448 MB left under the line, and a copy
/// turned down is not asked for again (`lookup` asks once), while its room
/// went on being kept (616 MB to the end of the run). So now: the texture
/// queue also keeps room for the targets (`resource::targets_room_kept`),
/// a copy is made up to 97 hundredths of the budget (its room was kept),
/// and the room of a copy turned down is given up ([`CARD_REFUSED`]).
fn card_room_kept_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_ROOM_FOR_BUFFERS").is_none_or(|v| v != "0"))
}

/// Title buffers big enough for a copy in the card's memory that were
/// turned down for want of room, since the start, and their bytes: their
/// copies stay in the PC's memory for as long as the title keeps the
/// buffers, so no room is kept for them any more.
static CARD_REFUSED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The bytes of the card's memory the texture queue leaves free for card
/// copies of title buffers not made yet ([`card_room_kept_on`]): 0 with
/// the switch off or without card copies.
pub(crate) fn card_room_kept() -> u64 {
    if !card_room_kept_on() || !cards() {
        return 0;
    }
    // Not more than such copies came to in any session, whatever they may
    // come to: on a card of 24 GB a quarter of its budget was kept for them,
    // 5 GB that never came (941 MB in 97 copies after fifteen minutes), and
    // no texture was made any more with 5 GB of the card free (session
    // play-1125-0127: 1,453 passes refused, the ground and people black).
    const SEEN: u64 = 1 << 30;
    card_limits().1.min(SEEN).saturating_sub(CARD_BYTES[0].load(Ordering::Relaxed) + CARD_REFUSED[1].load(Ordering::Relaxed))
}

/// The copies in the card's memory.
static CARDED: Mutex<Vec<std::sync::Weak<Shadow>>> = Mutex::new(Vec::new());

/// The copies in the card's memory something was put into `dirty` of since
/// they were last asked ([`card_dirty`]): what `VICTORY_CARD_TOUCHED=1` asks
/// instead of every copy in [`CARDED`]. A submission asked all of them, some
/// 3,450 in the title's first scene, 28 times a frame, where a hundred or so
/// had changed: 6.9 % of the submitting thread's samples under Wine (run 123).
static TOUCHED: Mutex<Vec<std::sync::Weak<Shadow>>> = Mutex::new(Vec::new());

/// `VICTORY_CARD_TOUCHED=1` (unset: every copy is asked, as before): see
/// [`TOUCHED`]. Under diagnostics it can change while the title runs
/// (`crate::ab`); the list is kept either way, so that a change of sides
/// loses nothing.
fn touched_only() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_CARD_TOUCHED") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_TOUCHED").is_some_and(|v| v == "1"))
}

/// Puts a copy that has a card side in [`CARDED`], and tells it what it is
/// ([`Card::me`], for [`TOUCHED`]).
fn carded(shadow: &Arc<Shadow>) {
    let weak = Arc::downgrade(shadow);
    if let Some(card) = &shadow.card {
        let _ = card.me.set(weak.clone());
        // Changed before it knew itself: listed now.
        if card.touched.load(Ordering::Acquire) && !card.listed.swap(true, Ordering::AcqRel) {
            TOUCHED.lock().unwrap_or_else(|e| e.into_inner()).push(weak.clone());
        }
    }
    CARDED.lock().unwrap_or_else(|e| e.into_inner()).push(weak);
}

/// Since the last frame line: bytes copied to card sides and the ranges
/// they were; pieces compared on the card, pieces fetched and their
/// bytes; the waits for the card the fetches added and their microseconds.
pub(crate) static CARD_STATS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

/// Since the last frame-rate line, what the compare of copies in the card's
/// memory did, by the kind of declaration that asked for it: [0] pieces
/// compared under a declaration that reaches the end of its copy (a root
/// view, which has no size, or a view of the whole buffer) and [1] under a
/// span that ends inside its copy; [2], [3] the pieces fetched under those
/// (what the shaders wrote); [4] declarations left out because the shader's
/// code cannot store through the view ([`crate::draw`]'s
/// `VICTORY_CARD_COMPARE_NARROW`) and [5] their bytes — what the compare no
/// longer hashes.
pub(crate) static CARD_KINDS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// [`CARD_KINDS`], taken.
pub(crate) fn card_kinds() -> [u64; 6] {
    [0, 1, 2, 3, 4, 5].map(|i| CARD_KINDS[i].swap(0, Ordering::Relaxed))
}

/// Bytes of buffer copies in the card's memory and in windows (for the
/// memory pressure log, [`crate::residency`]).
pub(crate) fn live_span_bytes() -> u64 {
    CARD_BYTES[0].load(Ordering::Relaxed)
        + WINDOW_CARD_BYTES.load(Ordering::Relaxed)
        + WINDOW_MAPPED_BYTES.load(Ordering::Relaxed)
}

/// Bytes of windows outside buffers: those with a card side, less the
/// by-address (RT BVH) arenas — which are counted in [`WINDOW_CARD_BYTES`] but
/// carry a card side and are in [`CARDED`], so they are inside the look's
/// population, not outside it — and those mapped with no CPU side at all
/// (design §4.1b, §4.6). Its caller is the population print's `windows
/// outside this population` term, which is the wiring's, not this lane's.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn window_outside_bytes() -> (u64, u64) {
    let bvh = BY_ADDRESS_CARD_BYTES.load(Ordering::Relaxed);
    (
        WINDOW_CARD_BYTES.load(Ordering::Relaxed).saturating_sub(bvh),
        WINDOW_MAPPED_BYTES.load(Ordering::Relaxed),
    )
}

/// [`CARD_STATS`], taken; then the copies in the card's memory, their
/// bytes and their "before" twins' bytes.
pub(crate) fn card_stats() -> [u64; 10] {
    let mut out = [0u64; 10];
    for (i, stat) in CARD_STATS.iter().enumerate() {
        out[i] = stat.swap(0, Ordering::Relaxed);
    }
    out[7] = CARDED.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|w| w.strong_count() > 0).count() as u64;
    out[8] = CARD_BYTES[0].load(Ordering::Relaxed)
        + WINDOW_CARD_BYTES.load(Ordering::Relaxed)
        + WINDOW_MAPPED_BYTES.load(Ordering::Relaxed);
    out[9] = CARD_BYTES[1].load(Ordering::Relaxed);
    out
}

/// The bytes of the hashes kept on the card for a copy of `size` bytes: 16
/// for each 64 KiB piece (a copy that does not start on a piece boundary
/// has one piece more).
pub(crate) fn card_hash_bytes(size: u64) -> u64 {
    (size / PIECE as u64 + 2) * 16
}

/// A buffer of `size` bytes in the card's memory for a title buffer's
/// copy, if the copy is to be there: [`cards`] is on, the size is within
/// [`card_limits`] and below 1 GiB (the compare counts in 32 bits), and the
/// host has what it takes (`Host::card_ready`).
fn card_for(size: u64) -> Option<ID3D12Resource> {
    let there = card_room_for(size);
    if there.is_some() || !card_all() || size >= 1 << 30 {
        return there;
    }
    // Two sides all the same, the card's in the PC's memory.
    let host = host()?;
    if !cards() || !host.card_ready() {
        return None;
    }
    let (buffer, _) = host.shared_buffer(size)?;
    CARD_BYTES[0].fetch_add(size, Ordering::Relaxed);
    Some(buffer)
}

/// Whether every title buffer's copy has two sides, however small
/// (`VICTORY_CARD_ALL=1`; off by default).
///
/// A copy with one side, in the PC's memory, is what the card reads while
/// our refreshes write it: a submission that is prepared changes it under
/// the ones in the air ahead of it. The title's CPU does not write what they
/// still read, but its own buffer copies are done by us at preparing
/// (`crate::host::send` has the order of those right for copies with two
/// sides), and so are the bytes put in beside shaders' writes.
fn card_all() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_ALL").is_some_and(|v| v == "1"))
}

/// [`card_for`] in the card's own memory.
fn card_room_for(size: u64) -> Option<ID3D12Resource> {
    if !cards() {
        return None;
    }
    let (least, most) = card_limits();
    if size < least || size >= 1 << 30 {
        return None;
    }
    let host = host()?;
    if !host.card_ready() {
        return None;
    }
    // Only while the card has room: with this copy on it, a fifth of the
    // budget the system gives us must still be free. Copies are made when
    // the world loads, before the textures fill the card; the texture
    // queue's own rule (`resource::room`: nine tenths of the budget) counts
    // them, so the card's use stays where it was and the textures' share
    // shrinks by the copies' bytes, at most `card_limits`' second number.
    // (With `card_room_kept_on` the texture queue kept this copy's room
    // free, and the copy may go up to the queue's own line.)
    let hundredths = if card_room_kept_on() { 97 } else { 80 };
    if let Some([budget, used, ..]) = host.video_memory()
        && used + size > budget / 100 * hundredths
    {
        // Said, with the numbers it was decided by: run 193 made 31 copies
        // of 95 and no line named the others. The first 64, then every
        // 32nd.
        let n = CARD_REFUSED[0].fetch_add(1, Ordering::Relaxed) + 1;
        let bytes = CARD_REFUSED[1].fetch_add(size, Ordering::Relaxed) + size;
        if n <= 64 || n.is_multiple_of(32) {
            tracing::info!(
                "no card copy for a title buffer of {} KiB: the card has {} MB in use of a budget of {} MB and a copy is made up to \
                 {} MB; the copies made hold {} MB of at most {} MB; {} buffers turned down so far ({} MB), frame {}",
                size >> 10,
                used >> 20,
                budget >> 20,
                (budget / 100 * hundredths) >> 20,
                CARD_BYTES[0].load(Ordering::Relaxed) >> 20,
                most >> 20,
                n,
                bytes >> 20,
                crate::frame::current()
            );
        }
        return None;
    }
    if CARD_BYTES[0].fetch_add(size, Ordering::Relaxed) + size > most {
        CARD_BYTES[0].fetch_sub(size, Ordering::Relaxed);
        return None;
    }
    let buffer = host.uav_buffer(size);
    if buffer.is_none() {
        CARD_BYTES[0].fetch_sub(size, Ordering::Relaxed);
    }
    buffer
}

/// The most bytes of windows outside buffers whose copies go to the card's
/// memory (`VICTORY_CARD_WINDOWS_MB`; 0, the default, none).
///
/// Windows are two thirds of the PC memory the card shares (run 104: 861
/// windows, 3,552 MB of 5,400), and every draw that takes vertices, indices
/// or constants from the title's own allocator reads them over the bus.
/// Shaders write none of them (run 91: "0.0 MB compared in 0 ranges of
/// windows"), so a window on the card needs only what a card copy has
/// already: the CPU's side takes title memory as before, and what changed
/// in it goes up before each submission. No hashes, no compare, no fetch,
/// unless a shader does declare a write to it one day.
///
/// A window goes to the card while there is room under this number and
/// while a fifth of the card's budget is free, as title buffers do
/// (`card_for`): textures keep their room, and once they have filled the
/// card later windows stay where they are. The CPU's side stays in the PC's
/// memory, so the memory shared with the card does not shrink by this
/// alone; what moves is what shaders read.
fn window_card_most() -> u64 {
    static MOST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| {
        std::env::var("VICTORY_CARD_WINDOWS_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0) << 20
    })
}

/// Bytes alive of windows' card sides ([`window_card_most`]).
static WINDOW_CARD_BYTES: AtomicU64 = AtomicU64::new(0);

/// A buffer in the card's memory for a window of `size` bytes, if it is to
/// be there ([`window_card_most`]).
fn window_card_for(size: u64) -> Option<ID3D12Resource> {
    let there = window_room_for(size);
    if there.is_some() || !windows_own() || !cards() {
        return there;
    }
    // Two sides all the same, the card's in the PC's memory.
    let host = host()?;
    if !host.card_ready() {
        return None;
    }
    let (buffer, _) = host.shared_buffer(size)?;
    WINDOW_CARD_BYTES.fetch_add(size, Ordering::Relaxed);
    Some(buffer)
}

/// The most bytes of windows outside buffers that lie in the card's memory
/// and are filled by the CPU through the bus (`VICTORY_WINDOWS_BAR_MB`; 0, the
/// default, none): one buffer (`D3D12_HEAP_TYPE_GPU_UPLOAD`), no CPU's side, no
/// copy to send and no list of changes, unlike [`window_card_most`]. The CPU
/// only writes them, as no shader is declared to write a window; if one were,
/// its snapshot and compare would read through the bus, right but slow. In a
/// captured frame the lists take 26 ms of the card instead of 29, the frame 32
/// instead of 36; filling them costs the CPU what it did.
///
/// Windows go there while a fifth of the card's budget is free, as with
/// [`window_room_for`], which this comes before.
fn window_mapped_most() -> u64 {
    static MOST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| {
        std::env::var("VICTORY_WINDOWS_BAR_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0) << 20
    })
}

/// Bytes alive of windows in card memory the CPU maps.
static WINDOW_MAPPED_BYTES: AtomicU64 = AtomicU64::new(0);

/// A buffer for a window of `size` bytes in card memory the CPU maps, if it is
/// to be there ([`window_mapped_most`]).
fn window_mapped_for(size: u64) -> Option<(ID3D12Resource, *mut u8)> {
    let most = window_mapped_most();
    if most == 0 {
        return None;
    }
    let host = host()?;
    if let Some([budget, used, ..]) = host.video_memory()
        && used + size > budget / 10 * 8
    {
        return None;
    }
    if WINDOW_MAPPED_BYTES.fetch_add(size, Ordering::Relaxed) + size > most {
        WINDOW_MAPPED_BYTES.fetch_sub(size, Ordering::Relaxed);
        return None;
    }
    let made = host.mapped_card_buffer(size, true);
    if made.is_none() {
        WINDOW_MAPPED_BYTES.fetch_sub(size, Ordering::Relaxed);
    }
    made
}

/// Whether windows outside buffers have two sides too, so that submissions
/// in the air read the bytes they were prepared with (`VICTORY_WINDOWS_OWN=1`;
/// off by default: it takes the windows' bytes again, 3.3 GB in capture
/// replay2, and what changes in them under submissions in the air is what the
/// title's CPU writes, which it does not while they read it).
fn windows_own() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_WINDOWS_OWN").is_some_and(|v| v == "1"))
}

/// [`window_card_for`] in the card's own memory.
fn window_room_for(size: u64) -> Option<ID3D12Resource> {
    let most = window_card_most();
    if most == 0 || !cards() {
        return None;
    }
    let host = host()?;
    if !host.card_ready() {
        return None;
    }
    if let Some([budget, used, ..]) = host.video_memory()
        && used + size > budget / 10 * 8
    {
        return None;
    }
    if WINDOW_CARD_BYTES.fetch_add(size, Ordering::Relaxed) + size > most {
        WINDOW_CARD_BYTES.fetch_sub(size, Ordering::Relaxed);
        return None;
    }
    let buffer = host.uav_buffer(size);
    if buffer.is_none() {
        WINDOW_CARD_BYTES.fetch_sub(size, Ordering::Relaxed);
    }
    buffer
}

/// What went up, by send: its number, and the offsets, in order and joined
/// (a refresh sends thousands of runs of a few words).
#[derive(Default)]
struct SentRuns(Vec<(u64, Vec<(usize, usize)>)>);

impl SentRuns {
    #[cfg(test)]
    fn note(&mut self, number: u64, ranges: Vec<(usize, usize)>) {
        self.note_joined(number, joined(ranges));
    }

    /// `ranges` are in order and joined.
    fn note_joined(&mut self, number: u64, ranges: Vec<(usize, usize)>) {
        if ranges.is_empty() {
            return;
        }
        match self.0.iter_mut().find(|s| s.0 == number) {
            Some((_, all)) => *all = joined([std::mem::take(all), ranges].concat()),
            None => self.0.push((number, ranges)),
        }
    }

    /// Sends up to `number` are of no use any more.
    fn forget(&mut self, number: u64) {
        self.0.retain(|s| s.0 > number);
    }

    /// Adds to `out` what sends after `number` took of `[from, to)`.
    fn near(&self, number: u64, from: usize, to: usize, out: &mut Vec<(usize, usize)>) {
        for (_, ranges) in self.0.iter().filter(|s| s.0 > number) {
            let first = ranges.partition_point(|r| r.1 <= from);
            out.extend(ranges[first..].iter().take_while(|r| r.0 < to).copied());
        }
    }

    #[cfg(test)]
    fn of(all: &[(usize, usize, u64)]) -> SentRuns {
        let mut sent = SentRuns::default();
        for &(a, b, number) in all {
            sent.note(number, vec![(a, b)]);
        }
        sent
    }
}

/// The copies in the card's memory whose CPU side changed since they were
/// last asked: each with the changed offsets, in order and joined where
/// they touch. The ranges are taken: the caller copies them to the card's
/// side (`Host::card_before`).
///
/// With [`relay`], `sent_as` is the number of the send that takes them
/// (`crate::host`'s order of the queue): each range is noted with it, in
/// the same lock that took it, so that a merge of pieces fetched before
/// that send knows the card did not hold these bytes yet
/// ([`Shadow::card_merge_relay`]). Notes of sends that every fetch still to
/// be merged came after are dropped.
pub(crate) fn card_dirty(sent_as: u64) -> Vec<(Arc<Shadow>, Vec<(usize, usize)>)> {
    let mut out = Vec::new();
    let mut carded = CARDED.lock().unwrap_or_else(|e| e.into_inner());
    let fetched = RELAY_FETCHED.load(Ordering::Acquire);
    // The copies listed as changed, taken in any case (so that the list does
    // not grow where it is not used). With [`touched_only`] they are all
    // that is asked, in the order of their title addresses.
    let listed = std::mem::take(&mut *TOUCHED.lock().unwrap_or_else(|e| e.into_inner()));
    if touched_only() {
        let mut shadows: Vec<Arc<Shadow>> = listed.iter().filter_map(std::sync::Weak::upgrade).collect();
        shadows.sort_by_key(|s| s.start);
        for shadow in shadows {
            let Some(c) = shadow.card.as_ref() else { continue };
            // (Before `touched` is taken: a change from now on lists it again.)
            c.listed.store(false, Ordering::Release);
            if !c.touched.swap(false, Ordering::AcqRel) {
                continue;
            }
            let ranges = {
                let mut dirty = c.dirty.lock().unwrap_or_else(|e| e.into_inner());
                let ranges = joined(std::mem::take(&mut *dirty));
                if relay() {
                    let mut sent = c.sent.lock().unwrap_or_else(|e| e.into_inner());
                    sent.forget(fetched);
                    sent.note_joined(sent_as, ranges.clone());
                }
                ranges
            };
            if !ranges.is_empty() {
                out.push((shadow, ranges));
            }
        }
        // The dead ones go once in a while, not at every asking.
        static ASKED: AtomicU64 = AtomicU64::new(0);
        if ASKED.fetch_add(1, Ordering::Relaxed) % 4096 == 4095 {
            carded.retain(|weak| weak.strong_count() > 0);
        }
        return out;
    }
    for weak in &listed {
        if let Some(shadow) = weak.upgrade()
            && let Some(c) = shadow.card.as_ref()
        {
            c.listed.store(false, Ordering::Release);
        }
    }
    carded.retain(|weak| {
        let Some(shadow) = weak.upgrade() else {
            return false;
        };
        let ranges = shadow
            .card
            .as_ref()
            .filter(|c| c.touched.swap(false, Ordering::AcqRel))
            .map(|c| {
                let mut dirty = c.dirty.lock().unwrap_or_else(|e| e.into_inner());
                let ranges = joined(std::mem::take(&mut *dirty));
                if relay() {
                    let mut sent = c.sent.lock().unwrap_or_else(|e| e.into_inner());
                    sent.forget(fetched);
                    sent.note_joined(sent_as, ranges.clone());
                }
                ranges
            })
            .unwrap_or_default();
        if !ranges.is_empty() {
            out.push((shadow, ranges));
        }
        true
    });
    out
}

/// Diagnostics (`crate::host::upcheck`, nothing in the air): copies whose
/// pages the write watch and the guards hold for unchanged since they were
/// taken, compared with title memory, `most` bytes a call in turn. `say` gets
/// the copy, the title address of a page that is not the same, the words that
/// differ and the first of them (its address, the copy's value, title
/// memory's). Returns the bytes compared.
pub(crate) fn stale_pages(most: usize, say: &mut dyn FnMut(&Shadow, usize, usize, (usize, u32, u32))) -> usize {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut all: Vec<Arc<Shadow>> = buffers_read().values().filter_map(|e| e.shadow.clone()).collect();
    all.extend(LOOSE.write().unwrap_or_else(|e| e.into_inner()).values().cloned());
    all.retain(|s| s.place.is_none() && s.watched.load(Ordering::Relaxed) == 1);
    all.sort_by_key(|s| s.id);
    let next = NEXT.load(Ordering::Relaxed);
    let turn = all.partition_point(|s| s.id < next);
    let mut done = 0;
    let mut title = vec![0u8; PAGE];
    for shadow in all[turn..].iter().chain(&all[..turn]) {
        if done >= most {
            NEXT.store(shadow.id, Ordering::Relaxed);
            break;
        }
        let (start, end) = (shadow.start as usize, (shadow.start + shadow.len) as usize);
        // (What it finds written stays noted for the next refresh.)
        let Some((_, written)) = crate::watch::writes(start, end, true) else {
            continue;
        };
        let written: std::collections::HashMap<usize, u64> = written.into_iter().collect();
        let copied = shadow.copied.lock().unwrap_or_else(|e| e.into_inner()).pages.clone();
        for (i, &at) in copied.iter().enumerate() {
            let page = start / PAGE + i;
            if at == 0 || written.get(&page).is_some_and(|&w| w > at) {
                continue;
            }
            let (lo, hi) = ((page * PAGE).max(start), ((page + 1) * PAGE).min(end));
            let title = &mut title[..hi - lo];
            if !crate::host::read_into(lo as *const u8, title) {
                continue;
            }
            done += hi - lo;
            // SAFETY: inside the mapping; nothing is in the air and the
            // submission lock is held.
            let held = unsafe { std::slice::from_raw_parts(shadow.data.add(lo - start).cast_const(), hi - lo) };
            if held == title {
                continue;
            }
            let word = |b: &[u8], k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
            let differ: Vec<usize> = (0..(hi - lo) & !3).step_by(4).filter(|&k| word(held, k) != word(title, k)).collect();
            // Written meanwhile: not stale, and the next refresh sees it.
            let again = crate::watch::writes(lo, hi, true).is_none_or(|(_, w)| w.iter().any(|&(p, w)| p == page && w > at));
            if let Some(&k) = differ.first()
                && !again
            {
                say(shadow, lo, differ.len(), (lo + k, word(held, k), word(title, k)));
            }
        }
    }
    done
}

/// Copies of memory (from, to, bytes: apart), on several threads if they are
/// many.
pub(crate) fn copy_all(copies: Vec<(usize, usize, usize)>) {
    let bytes: usize = copies.iter().map(|c| c.2).sum();
    if bytes > 4 << 20 {
        wide(copy_jobs(copies));
        return;
    }
    for (src, dst, len) in copies {
        // SAFETY: the caller's ranges.
        unsafe { std::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, len) };
    }
}

/// A title buffer copy was done on the CPU into `[dst, dst + len)`: all of it
/// goes up to the copies in the card's memory that hold it, whether their
/// CPU side held the same before or not. Left out is what shaders in the air
/// may be writing (such a copy waits for them, or is done on the card).
pub(crate) fn send_copied(dst: usize, len: usize) {
    for shadow in carded_copies() {
        let (start, end) = (shadow.start as usize, (shadow.start + shadow.len) as usize);
        let (from, to) = (dst.max(start), (dst + len).min(end));
        if from >= to {
            continue;
        }
        let busy: Vec<(usize, usize)> =
            shadow.pending.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().filter(|&(a, b)| a < to && b > from).collect();
        for (a, b) in outside(from, to, busy) {
            shadow.copy(a, b);
        }
    }
}

/// Whether a refresh that goes around ranges shaders are writing takes what
/// its gaps hold together, behind the last gap (`VICTORY_GAPS_TOGETHER=0`:
/// each gap's as it is found, as before).
///
/// The title's 174 MB heap is refreshed by 12.6 submissions a frame, around
/// the ranges flights declared in it: 0.46 ms each time, 5.8 ms of the frame,
/// on the one thread that has that copy, and a flush is not over before its
/// longest copy is (run av5: "copied from 0xaf710000+0xae00000 ... 5.78
/// ms/frame" of 13.5 ms of refreshes). A megabyte or more to take goes over
/// several threads ([`Shadow::take_all`]), but that is counted gap by gap.
/// Taken together it is counted once, and from half a megabyte on. (Not
/// measured: how the heap's megabyte or two a refresh lie over its gaps.)
///
/// What is the same: the pages found, their notes, the bytes taken (the gaps
/// lie apart, and each run is cut to its gap), the note of each gap's range,
/// made when its bytes are in. What differs: the lock on the pages' notes is
/// not held while the bytes are taken. It keeps out a landing's note
/// ([`Shadow::landed`]) and the title's bytes going in under flights' writes
/// (`merge_under_writes`), and both look only at pages that hold a declared
/// range, which no gap holds whole and so none notes.
fn gaps_together() -> bool {
    crate::toggled!("VICTORY_GAPS_TOGETHER")
}

/// For [`gaps_together`]: the runs to take (from, to, known), the ranges to
/// note as taken whole (from, to, the asking), and the ranges to check
/// (`Shadow::refresh_check`).
#[derive(Default)]
struct Later {
    runs: Vec<(usize, usize, bool)>,
    ranged: Vec<(usize, usize, u64)>,
    checks: Vec<(usize, usize)>,
}

/// The copies in the card's memory (diagnostics: `crate::host::upcheck`).
pub(crate) fn carded_copies() -> Vec<Arc<Shadow>> {
    CARDED.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(std::sync::Weak::upgrade).collect()
}

/// Ranges in order, those that overlap or touch as one.
fn joined(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    // (The sort that finds what is in order already: they come as a few
    // stretches of tens of thousands in order, put behind one another.)
    ranges.sort();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (from, to) in ranges {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// Runs of pieces to hash again (`Host::card_before`), those that overlap
/// or touch as one, in order: every piece of `runs` is in the result once
/// and no other piece is. Ranges sent up lie close together (514 a frame
/// for 87 MB in run 102), and each had a pass of its own over its pieces,
/// so a piece that held several ranges was hashed once for each.
pub(crate) fn joined_piece_runs(mut runs: Vec<CardSpan>) -> Vec<CardSpan> {
    runs.sort_unstable_by_key(|r| r.first);
    let mut out: Vec<CardSpan> = Vec::new();
    for run in runs {
        match out.last_mut() {
            Some(last) if run.first <= last.first + last.pieces => {
                last.pieces = last.pieces.max(run.first + run.pieces - last.first);
                last.to = last.to.max(run.to);
            }
            _ => out.push(run),
        }
    }
    out
}

/// A declared range of a copy in the card's memory, as the compare on the
/// card takes it: its offsets in the copy, its first 64 KiB piece (pieces
/// are cut at multiples of 64 KiB of title memory; piece 0 holds offset
/// 0), how many pieces hold it, and where the copy starts in piece 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CardSpan {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) first: u32,
    pub(crate) pieces: u32,
    pub(crate) skew: u32,
}

/// [`CardSpan`] for offsets `[from, to)` (`from < to`) of a copy of title
/// memory from `start` on.
fn card_span_of(start: usize, from: usize, to: usize) -> CardSpan {
    let pieces = pieces_of(start, from, to);
    CardSpan {
        from: from as u32,
        to: to as u32,
        first: pieces.start as u32,
        pieces: pieces.len() as u32,
        skew: (start % PIECE) as u32,
    }
}

/// The offsets of piece `i` of `span` that lie in the span, for a copy of
/// `len` bytes of title memory from `start` on: what is fetched and merged
/// of a piece the compare found differing.
fn card_piece_of(start: usize, len: usize, span: &CardSpan, i: u32) -> (usize, usize) {
    let (lo, hi) = piece_at(start, len, (span.first + i) as usize);
    (lo.max(span.from as usize), hi.min(span.to as usize))
}

/// The offsets [`Shadow::card_hashed`] gives, for a card's buffer of `size`
/// bytes for title memory from `start` on.
fn card_hashed_of(start: usize, size: usize, piece: usize) -> (usize, usize) {
    let (lo, hi) = piece_at(start, size, piece);
    (lo & !15, hi.next_multiple_of(16))
}

#[cfg(test)]
mod card_tests {
    use super::{CardSpan, PIECE, card_hashed_of, card_piece_of, card_span_of, joined, joined_piece_runs};

    /// Joined runs hold every piece of the runs given, once, and no other.
    #[test]
    fn piece_runs_join_without_losing_or_adding_pieces() {
        let run = |first: u32, pieces: u32| CardSpan {
            from: first * 65536,
            to: (first + pieces) * 65536,
            first,
            pieces,
            skew: 7,
        };
        let runs = vec![run(40, 1), run(3, 2), run(4, 1), run(5, 3), run(40, 1), run(9, 1), run(41, 2), run(100, 1)];
        let mut wanted: Vec<u32> = runs.iter().flat_map(|r| r.first..r.first + r.pieces).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let joined = joined_piece_runs(runs);
        let got: Vec<u32> = joined.iter().flat_map(|r| r.first..r.first + r.pieces).collect();
        assert_eq!(got, wanted);
        assert_eq!(joined.iter().map(|r| (r.first, r.pieces)).collect::<Vec<_>>(), [(3, 5), (9, 1), (40, 3), (100, 1)]);
        assert!(joined.iter().all(|r| r.skew == 7));
        assert!(joined_piece_runs(Vec::new()).is_empty());
    }

    /// The offsets the compare's shader takes for a piece (`CARD_COMPARE`
    /// in host.rs), before it widens them to 16 bytes.
    fn shader_piece(span: &CardSpan, i: u32) -> (u32, u32) {
        let piece = span.first + i;
        let lo = piece * 65536;
        let lo = if lo > span.skew { lo - span.skew } else { 0 };
        let hi = (piece + 1) * 65536 - span.skew;
        (lo.max(span.from), hi.min(span.to))
    }

    /// The pieces of a span cover it without gaps, and the shader's
    /// arithmetic names the same bytes as ours.
    #[test]
    fn the_shader_and_the_merge_cut_the_same_pieces() {
        for start in [0usize, 4096, PIECE - 16, PIECE, 3 * PIECE + 0x1f00, 0xd_b790_df00] {
            let len = 5 * PIECE + 4096;
            for (from, to) in [(0, len), (0, 1), (16, PIECE), (PIECE - 4, PIECE + 4), (2 * PIECE, len), (12345, 4 * PIECE + 7)] {
                let span = card_span_of(start, from, to);
                let mut at = from;
                for i in 0..span.pieces {
                    let (lo, hi) = card_piece_of(start, len, &span, i);
                    assert_eq!(lo, at, "{start:#x} {from} {to} piece {i}");
                    assert!(hi > lo && hi - lo <= PIECE);
                    assert_eq!(shader_piece(&span, i), (lo as u32, hi as u32), "{start:#x} {from} {to} piece {i}");
                    at = hi;
                }
                assert_eq!(at, to, "{start:#x} {from} {to}");
            }
        }
    }

    /// Changed ranges are joined where they overlap or touch, and only there.
    /// What is fetched of a piece to hash it is what the shader hashes — the
    /// last piece of a copy whose length is not a multiple of 16 included. Both
    /// are given the copy's length raised to the hash's step
    /// (`Shadow::card_hash_size`), which is where T038's bound was wrong.
    #[test]
    fn a_piece_is_hashed_here_as_on_the_card() {
        for start in [0usize, 0x10_0000, 0xd_5edb_c780, 0x12_3456_7008] {
            for len in [
                1usize << 16,
                5 << 16,
                0x20_0000,
                // Lengths at every residue mod 16, raised to the step first, as
                // `card_hash_size` does before the compare is given one.
                1,
                17,
                (1 << 16) - 4,
                (1 << 16) + 4,
                (5 << 16) + 4,
                (5 << 16) + 12,
                0x20_0000 - 4,
            ] {
                let size = len.next_multiple_of(16);
                let span = card_span_of(start, 0, size);
                for i in 0..span.pieces {
                    // As `CARD_COMPARE` has it.
                    let (piece, skew, size) = (span.first + i, span.skew, size as u32);
                    let lo = (piece * 65536).saturating_sub(skew);
                    let hi = ((piece + 1) * 65536 - skew).min(size);
                    let shader = (lo & !15, (hi + 15) & !15);
                    let here = card_hashed_of(start, size as usize, piece as usize);
                    assert_eq!((here.0 as u32, here.1 as u32), shader, "start {start:#x} size {size:#x} piece {piece}");
                }
            }
        }
    }

    #[test]
    fn ranges_join_where_they_touch() {
        assert_eq!(joined(vec![(8, 12), (0, 4), (4, 6), (10, 20), (30, 31)]), [(0, 6), (8, 20), (30, 31)]);
        assert!(joined(Vec::new()).is_empty());
    }
}

/// The bound a relay fetch is recorded under (`Shadow::fetch_fits`): the
/// extents the fetch check can ask for, and the ones that must stay refused.
///
/// run93 (T038): the check fetches whole hashed pieces, and the last piece of a
/// copy whose length is not a multiple of 16 is hashed to the compare's 16-byte
/// step, 1..15 bytes past the copy's own length. The bound refused it and the
/// run died before any world sample.
#[cfg(test)]
mod fetch_tests {
    use super::{PIECE, Shadow};

    /// run93's copy: 11,896,236 bytes (`0xB585AC`) of title memory from
    /// `0x1059B90000`, with the card side a title buffer gets (`shadow.rs:7761`:
    /// the length rounded up to 64 KiB, `0xB60000`).
    const START: u64 = 0x1059_b90000;
    const LEN: u64 = 11_896_236;
    const CARD: u64 = 0xB60000;
    /// The piece holding the copy's last bytes: `[0xB50000, 0xB585AC)`, hashed
    /// to `[0xB50000, 0xB585B0)`.
    const TAIL: u32 = 181;

    /// The copy run93 died on, with no device behind it.
    fn copy() -> std::sync::Arc<Shadow> {
        Shadow::unbacked(START, std::ptr::null_mut(), LEN, true)
    }

    /// The tail piece of a copy whose length is not a multiple of 16 is fetched
    /// whole, to where the card's hashes end: inside the copy's card side
    /// (`0xB60000`) but past the copy's unrounded length (`0xB585AC`). That is
    /// the region run93's fetch was recorded for, and the bound refused.
    #[test]
    fn the_last_piece_of_a_copy_is_fetched_inside_its_card_side() {
        let shadow = copy();
        // What `torn::Check::new` builds for the landing: the whole piece, as
        // the compare hashes it.
        let (from, to) = shadow.card_hashed(TAIL);
        assert_eq!((from, to), (0xB50000, 0xB585B0), "the extent run93's check asked for");
        // The invariant the bound has to satisfy, not a constant: the extent
        // ends exactly where the hashes end.
        assert_eq!(to as u64, shadow.card_hash_size());
        // Why the copy's own length refused it (span().1 == 0xB585AC): 4 bytes.
        assert_eq!(shadow.span().1, LEN);
        assert!(to as u64 > shadow.span().1, "the region run93 died on");
        assert!(
            shadow.fetch_fits(from as u64, (to - from) as u64),
            "a fetch of {} bytes at {from:#x} lies in the copy's card side ({:#x}), whose hashes end at {:#x}",
            to - from,
            CARD,
            shadow.card_hash_size()
        );
    }

    /// The bound's original purpose (run 103): a title address where the card's
    /// buffer takes an offset in the copy. The real shape, `span().0 + from` —
    /// not an arbitrary large number.
    #[test]
    fn a_title_address_as_an_offset_is_refused() {
        let shadow = copy();
        let (from, to) = shadow.card_hashed(TAIL);
        let title_address = shadow.span().0 + from as u64;
        assert_eq!(title_address, 0x105A_6E0000, "the address run 103 recorded from");
        assert!(!shadow.fetch_fits(title_address, (to - from) as u64), "run 103's error class stays refused");
    }

    /// The widening is the hash's step and no more: 16 more bytes is refused.
    #[test]
    fn past_the_hash_step_is_refused() {
        let shadow = copy();
        let (from, to) = shadow.card_hashed(TAIL);
        assert!(!shadow.fetch_fits(from as u64, (to - from) as u64 + 16));
        assert!(!shadow.fetch_fits(from as u64, (to - from) as u64 + 1));
    }

    /// A card side of exactly the copy's length (`by_address`, `shadow.rs:8036`
    /// `size: len`): the same 4 bytes are a real `CopyBufferRegion` overrun
    /// there, so the bound must refuse them. The bound is the allocation, not
    /// the hash step.
    #[test]
    fn a_card_side_of_exactly_the_copy_stays_refused() {
        let shadow = Shadow::unbacked_with_card(START, std::ptr::null_mut(), LEN, Some(LEN));
        let (from, to) = shadow.card_hashed(TAIL);
        assert_eq!((from, to), (0xB50000, 0xB585B0), "the hashes still reach the step");
        assert_eq!(shadow.card_hash_size(), LEN, "with the card side the copy's length, so is the bound");
        assert!(to as u64 > LEN, "the hashes reach past a card side of exactly the copy's length");
        assert!(!shadow.fetch_fits(from as u64, (to - from) as u64), "a real 4-byte overrun stays refused");
    }

    /// Every piece of every carded copy: the extent the check builds ends
    /// inside what the card's hashes cover, and that never leaves the card
    /// side. The invariant the bound rests on — the one the copy's own length
    /// disagreed with on the last piece.
    #[test]
    fn every_hashed_extent_ends_inside_the_card_side() {
        let page = PIECE as u64;
        for start in [0u64, 0x10_0000, START, 0x12_3456_7008] {
            for len in [1u64, 15, 16, 17, page - 4, page - 1, page + 4, (5 * page) + 4, (5 * page) + 12, 0x20_0000 - 4] {
                let shadow = Shadow::unbacked(start, std::ptr::null_mut(), len, true);
                let card = shadow.card.as_ref().expect("a card side").size;
                assert!(shadow.card_hash_size() <= card, "the hashes never leave the card side: start {start:#x} len {len:#x}");
                let last = shadow.card_piece_of(len as usize - 1);
                for piece in 0..=last {
                    let (from, to) = shadow.card_hashed(piece);
                    assert!(from < to && from as u64 <= len, "start {start:#x} len {len:#x} piece {piece}");
                    assert!(to as u64 <= shadow.card_hash_size(), "start {start:#x} len {len:#x} piece {piece}: {to:#x} past the hashes' {:#x}", shadow.card_hash_size());
                    assert!(to as u64 <= card, "start {start:#x} len {len:#x} piece {piece}: {to:#x} past the card side's {card:#x}");
                }
            }
        }
    }
}

/// Whether the copy-back of what shaders wrote runs on a thread of its own,
/// beside the submitting thread and outside the submission lock
/// (`VICTORY_RELAY=1` or `2`; off by default; not with kept snapshots,
/// [`keeps`]). `crate::host::relay` says what it does; here it changes
/// what a copy keeps:
///
/// - the ranges shaders may be writing are counted per submission
///   ([`Flights`]): a range two flights declared stays closed to refreshes
///   until both have been copied back;
/// - the merge of what the card wrote never stores into memory the card
///   may be writing ([`merge_piece`]): what it learns goes into title
///   memory and into the copy's reference (the snapshot, or the CPU's side
///   of a copy in the card's memory), under that reference's lock;
/// - what goes up to a copy in the card's memory is numbered
///   ([`card_dirty`]), so that a merge can tell the title's bytes the card
///   had not received from bytes the card wrote.
pub(crate) fn relay() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // On by default (stage 2, `crate::host::relay_exact`); `VICTORY_RELAY=0`
    // turns it off, `=1` asks for the first stage.
    // The crate's own tests run without it unless they ask: several of
    // them look at title memory right after a submission, which the
    // relay's landing thread may still be writing.
    *ON.get_or_init(|| std::env::var("VICTORY_RELAY").map_or(!cfg!(test), |v| v == "1" || v == "2") && !keeps())
}

/// The submission being prepared (its number among those started): what
/// [`Shadow::writing`] counts a declared range for ([`Flights`]).
static PREPARED: AtomicU64 = AtomicU64::new(0);

/// A submission's preparing begins (`crate::host`, under the submission
/// lock).
pub(crate) fn preparing(number: u64) {
    PREPARED.store(number, Ordering::Relaxed);
}

/// With [`relay`]: the number of the last send of changed ranges to the
/// card (`crate::host`'s order of the queue) that every fetch still to be
/// merged came after. Notes of sends up to it are of no use any more.
static RELAY_FETCHED: AtomicU64 = AtomicU64::new(0);

/// A fetch sent after send `number` is the oldest one that may still be
/// merged ([`RELAY_FETCHED`]).
pub(crate) fn relay_fetched(number: u64) {
    RELAY_FETCHED.fetch_max(number, Ordering::AcqRel);
}

/// With [`relay`]: how many submissions that are not copied back yet
/// declared each range shaders may be writing (range, count, the last
/// submission that declared it).
///
/// Without it a range declared by two flights was one entry, and the end
/// of the first flight's copy-back removed it while the second was still
/// writing: the next refresh would have put title bytes over what the
/// second flight's shaders were writing.
#[derive(Default)]
struct Flights(std::collections::HashMap<(usize, usize), (u32, u64)>);

impl Flights {
    /// Submission `number` declares `range`: counted once for it, however
    /// often it declares it.
    fn declare(&mut self, range: (usize, usize), number: u64) {
        let f = self.0.entry(range).or_insert((0, number));
        if f.0 == 0 || f.1 != number {
            *f = (f.0 + 1, number);
        }
    }

    /// One submission that declared `ranges` (each once) is copied back:
    /// the ranges no other submission still holds, in order.
    fn done(&mut self, ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut free = Vec::new();
        for range in ranges {
            match self.0.get_mut(range) {
                Some(f) if f.0 > 1 => f.0 -= 1,
                Some(_) => {
                    self.0.remove(range);
                    free.push(*range);
                }
                // Not counted (declared before anything counted): free.
                None => free.push(*range),
            }
        }
        free.sort_unstable();
        free
    }
}

/// The relay's merge of a stretch of a copy ([`relay`]). `now` is what the
/// card's memory holds, read once; `held` is the copy's reference for the
/// stretch (its snapshot, or the CPU's side of a copy in the card's
/// memory): what the card's memory held when it was last looked at;
/// `title` is title memory as just read. Every byte the card changed
/// (`now` differs from `held`) goes into `title` and into `held`; every
/// other byte of both stays as it is, so a byte the title wrote and the
/// card did not keeps the title's value. Whether `title` changed.
///
/// Nothing is stored into `now`'s source: the card may be writing it for a
/// later flight at this moment, and a store there, even of the value just
/// read, could undo that write. (The merge of a waited-for submission
/// stores every byte of a differing stretch back into the copy.)
fn merge_piece(now: &[u8], held: &mut [u8], title: &mut [u8]) -> bool {
    let mut differs = 0u8;
    for ((n, h), t) in now.iter().zip(held.iter_mut()).zip(title.iter_mut()) {
        let wrote = if *n != *h { 0xffu8 } else { 0 };
        let merged = (*t & !wrote) | (*n & wrote);
        differs |= merged ^ *t;
        *t = merged;
        *h = (*h & !wrote) | (*n & wrote);
    }
    differs != 0
}

/// `[from, to)` without the ranges of `skip`, in order.
fn outside(from: usize, to: usize, mut skip: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    skip.sort_unstable();
    let mut out = Vec::new();
    let mut at = from;
    for (a, b) in skip {
        if b <= at {
            continue;
        }
        if a >= to {
            break;
        }
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
    out
}

#[cfg(test)]
mod relay_tests {
    use super::{Flights, changed_runs, merge_piece, outside};
    use crate::host::upcheck::pending_ranges;

    /// §4.1a/§4.6: what has not come down yet is not settled. `card_dirty_now`
    /// is the ranges that have not gone **up**; a range the relay sent and no
    /// fetch after it has merged is in `Card::sent` and is equally pending —
    /// the at-rest look compares against a CPU side that a landing may yet
    /// write (upcheck.rs:530 excludes `card_dirty_now` alone).
    #[test]
    fn pending_is_dirty_union_sent() {
        use super::Shadow;
        let copy = Shadow::unbacked_with_card(0x2_0000, std::ptr::null_mut(), 0x8000, Some(0x8000));
        {
            let card = copy.card.as_ref().expect("a card side");
            card.dirty.lock().unwrap_or_else(|e| e.into_inner()).push((0x1000, 0x2000));
            card.sent.lock().unwrap_or_else(|e| e.into_inner()).note(1, vec![(0x2000, 0x3000)]);
        }
        assert_eq!(copy.card_dirty_now(), vec![(0x1000, 0x2000)], "the ranges that have not gone up");
        assert_eq!(copy.card_sent_now(), vec![(0x2000, 0x3000)], "the ranges that went up and have not come down");
        let pending = pending_ranges(&copy.card_dirty_now(), &copy.card_sent_now());
        assert_eq!(pending, vec![(0x1000, 0x3000)], "joined, touching ranges as one");
        // The claim that matters: the sent run is pending, and `card_dirty_now`
        // alone never returns it.
        assert!(
            pending.iter().any(|&(a, b)| a <= 0x2000 && 0x3000 <= b),
            "pending: left {pending:x?}, right a set covering 0x2000..0x3000"
        );
        assert_eq!(copy.card_pending_now(), pending, "the accessor is the union, not the dirty list");
        // A copy with no card side has nothing pending.
        let bare = Shadow::unbacked_with_card(0x3_0000, std::ptr::null_mut(), 0x8000, None);
        assert_eq!(bare.card_pending_now(), Vec::new());
    }

    /// A range two flights declared is free only when both are done, in
    /// either order; a submission that declares it many times counts once.
    #[test]
    fn a_range_stays_closed_until_every_flight_that_declared_it_is_done() {
        let (a, b) = ((0x1000, 0x2000), (0x1800, 0x3000));
        let mut flights = Flights::default();
        for _ in 0..3 {
            flights.declare(a, 7);
        }
        flights.declare(b, 7);
        flights.declare(a, 8);
        // Flight 7 lands: `a` is still flight 8's, `b` was only flight 7's.
        assert_eq!(flights.done(&[a, b]), vec![b]);
        // Declared again meanwhile by a third.
        flights.declare(a, 9);
        assert_eq!(flights.done(&[a]), vec![]);
        assert_eq!(flights.done(&[a]), vec![a]);
        assert!(flights.0.is_empty());
        // The later flight first: the same.
        flights.declare(a, 1);
        flights.declare(a, 2);
        assert_eq!(flights.done(&[a]), vec![]);
        assert_eq!(flights.done(&[a]), vec![a]);
        // A range never counted is free at once.
        assert_eq!(flights.done(&[b]), vec![b]);
    }

    /// The merge moves exactly the bytes the card changed, into title
    /// memory and into the reference, and stores nothing else.
    #[test]
    fn the_merge_stores_only_what_the_card_changed() {
        let held0: Vec<u8> = (0..200u32).map(|i| (i * 5 + 1) as u8).collect();
        let mut now = held0.clone();
        for at in [0usize, 3, 4, 5, 64, 199] {
            now[at] ^= 0x33;
        }
        // The title wrote other bytes meanwhile, and one the card wrote too.
        let mut title = held0.clone();
        for at in [1usize, 5, 100] {
            title[at] = 0xee;
        }
        let title0 = title.clone();
        let mut held = held0.clone();
        assert!(merge_piece(&now, &mut held, &mut title));
        for at in 0..200 {
            if now[at] != held0[at] {
                assert_eq!((title[at], held[at]), (now[at], now[at]), "the card's byte at {at}");
            } else {
                assert_eq!((title[at], held[at]), (title0[at], held0[at]), "untouched at {at}");
            }
        }
        // Again with nothing new: nothing changes and nothing is reported.
        let (title1, held1) = (title.clone(), held.clone());
        assert!(!merge_piece(&now, &mut held, &mut title));
        assert_eq!((title, held), (title1, held1));
    }

    #[test]
    fn ranges_are_cut_out() {
        assert_eq!(outside(10, 50, vec![]), vec![(10, 50)]);
        assert_eq!(outside(10, 50, vec![(0, 10), (50, 60)]), vec![(10, 50)]);
        assert_eq!(outside(10, 50, vec![(30, 35), (0, 12), (34, 40), (48, 99)]), vec![(12, 30), (40, 48)]);
        assert_eq!(outside(10, 50, vec![(0, 99)]), vec![]);
    }

    /// A model of a copy in the PC's memory under the relay: the card
    /// writes `copy` directly; `snap` is the snapshot; `title` is title
    /// memory. Flight A and flight B declare overlapping ranges and both
    /// are in the air; the title's CPU writes in between and its bytes are
    /// put in beside the flights' (`merge_under_writes`: into the copy and
    /// the snapshot); A lands while B is still writing; then B lands.
    #[test]
    fn two_flights_overlapping_ranges_and_a_cpu_write_in_between() {
        const N: usize = 64;
        let base: Vec<u8> = (0..N as u32).map(|i| i as u8).collect();
        let (mut copy, mut title) = (base.clone(), base.clone());
        // A declares [0, 40), B declares [24, 64): each byte's snapshot is
        // taken when the first range that holds it is declared.
        let (a, b) = ((0usize, 40usize), (24usize, 64usize));
        let mut snap = base.clone();
        // The card runs A: writes 4..12 and 30..34.
        for at in (4..12).chain(30..34) {
            copy[at] = 0xa0;
        }
        // The title's CPU writes 8..10 (over A's bytes), 20 and 50, after
        // A's refresh: the next submission's preparing finds them against
        // the snapshot and puts them in, into the copy and the snapshot.
        for at in [8usize, 9, 20, 50] {
            title[at] = 0x77;
        }
        for (at, n) in changed_runs(&title, &snap) {
            copy[at..at + n].copy_from_slice(&title[at..at + n]);
            snap[at..at + n].copy_from_slice(&title[at..at + n]);
        }
        // The card starts B: it has written 32..36 so far, over A's 32..34.
        for at in 32..36 {
            copy[at] = 0xb0;
        }
        // A lands (B still on the card): its range is merged. The copy is
        // read once and not written.
        let seen = copy.clone();
        {
            let mut t = title[a.0..a.1].to_vec();
            assert!(merge_piece(&seen[a.0..a.1], &mut snap[a.0..a.1], &mut t));
            title[a.0..a.1].copy_from_slice(&t);
        }
        assert_eq!(copy, seen, "the merge stores nothing into the copy");
        // A's bytes are in title memory, except where the title wrote
        // after A's shaders did (8, 9: the title's); B's first bytes came
        // along; nothing of B's range beyond A's was touched.
        for at in (4..8).chain(10..12).chain(30..32) {
            assert_eq!(title[at], 0xa0, "A's byte at {at}");
        }
        assert_eq!((title[8], title[9], title[20], title[50]), (0x77, 0x77, 0x77, 0x77));
        for at in 32..36 {
            assert_eq!(title[at], 0xb0, "B's byte so far at {at}");
        }
        // The card finishes B: 36..44.
        for at in 36..44 {
            copy[at] = 0xb1;
        }
        // The title's CPU writes 40 after B's shader did: found against
        // the snapshot at the next preparing, which is before B lands.
        title[40] = 0x55;
        for (at, n) in changed_runs(&title[b.0..b.1], &snap[b.0..b.1]) {
            let at = at + b.0;
            copy[at..at + n].copy_from_slice(&title[at..at + n]);
            snap[at..at + n].copy_from_slice(&title[at..at + n]);
        }
        // B lands.
        let seen = copy.clone();
        {
            let mut t = title[b.0..b.1].to_vec();
            assert!(merge_piece(&seen[b.0..b.1], &mut snap[b.0..b.1], &mut t));
            title[b.0..b.1].copy_from_slice(&t);
        }
        // B's results are there, never replaced by A's older ones.
        for at in 32..36 {
            assert_eq!(title[at], 0xb0);
        }
        for at in (36..40).chain(41..44) {
            assert_eq!(title[at], 0xb1, "B's byte at {at}");
        }
        assert_eq!(title[40], 0x55, "the title wrote it last");
        // In the declared ranges the copy, the snapshot and title memory
        // now agree byte for byte: nothing is left to hand back, and
        // nothing was lost.
        assert_eq!(copy[a.0..b.1], title[a.0..b.1]);
        assert_eq!(snap[a.0..b.1], title[a.0..b.1]);
        // A third merge finds nothing.
        let mut t = title.clone();
        assert!(!merge_piece(&copy, &mut snap, &mut t));
    }

    /// A model of a copy in the card's memory under the relay: `card` is
    /// the card's side, `cpu` the CPU's side, `title` title memory. The
    /// title's changed bytes go into the CPU's side at once and up to the
    /// card with a later send; pieces fetched before that send must not
    /// take the card's older bytes there for something the card wrote.
    #[test]
    fn title_bytes_not_yet_on_the_card_are_not_taken_for_shader_writes() {
        const N: usize = 48;
        let base: Vec<u8> = (0..N as u32).map(|i| (i + 100) as u8).collect();
        let (mut card, mut cpu, mut title) = (base.clone(), base.clone(), base.clone());
        // Flight A's shaders write 10..14 on the card.
        for at in 10..14 {
            card[at] = 0xa0;
        }
        // The title's CPU writes 12 (over A's) and 30; the preparing of
        // the next submission puts both into the CPU's side and notes them
        // to go up (send 5). They are not on the card yet.
        title[12] = 0x77;
        title[30] = 0x78;
        let mut noted = Vec::new();
        for (at, n) in changed_runs(&title, &cpu) {
            cpu[at..at + n].copy_from_slice(&title[at..at + n]);
            noted.push((at, at + n, 5u64));
        }
        // A's pieces are fetched after send 4, before send 5: the fetch
        // holds A's bytes and the card's old bytes at 12 and 30.
        let fetched = card.clone();
        let fetched_after = 4u64;
        // Send 5 goes up behind it.
        for &(a, b, _) in &noted {
            card[a..b].copy_from_slice(&cpu[a..b]);
        }
        // The merge leaves out what went up after the fetch.
        let skip: Vec<(usize, usize)> = noted.iter().filter(|s| s.2 > fetched_after).map(|s| (s.0, s.1)).collect();
        let mut changed = false;
        for (a, b) in outside(0, N, skip) {
            let mut t = title[a..b].to_vec();
            changed |= merge_piece(&fetched[a..b], &mut cpu[a..b], &mut t);
            title[a..b].copy_from_slice(&t);
        }
        assert!(changed);
        // A's bytes arrived; the title's two writes stand, in title memory
        // and on both sides of the copy.
        for at in [10usize, 11, 13] {
            assert_eq!((title[at], cpu[at]), (0xa0, 0xa0));
        }
        assert_eq!((title[12], cpu[12], card[12]), (0x77, 0x77, 0x77));
        assert_eq!((title[30], cpu[30], card[30]), (0x78, 0x78, 0x78));
        assert_eq!(card, cpu);
        assert_eq!(card, title);
        // Without the leaving out, the card's old byte at 30 would have
        // been taken for a shader write and put over the title's.
        let mut wrong_title = title.clone();
        let mut wrong_cpu = cpu.clone();
        merge_piece(&fetched, &mut wrong_cpu, &mut wrong_title);
        assert_eq!(wrong_title[30], base[30]);
    }
}

/// Snapshot memory kept for reuse (already touched, so no page faults).
static POOL: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

/// An empty buffer with room for `n` bytes, from the pool if it has one
/// of about that size: a small copy's snapshot took the 174 MB buffer kept
/// for the big heap's, which then got another, until eight of them were
/// reserved (1.4 GB in run 24).
fn pooled(n: usize) -> Vec<u8> {
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    let most = n.saturating_mul(4).max(1 << 20);
    let fit = pool
        .iter()
        .enumerate()
        .filter(|(_, v)| v.capacity() >= n && v.capacity() <= most)
        .min_by_key(|(_, v)| v.capacity())
        .map(|(i, _)| i);
    let mut v = match fit {
        Some(i) => pool.swap_remove(i),
        None => Vec::with_capacity(n),
    };
    v.clear();
    v
}

/// How many snapshot buffers are kept (`VICTORY_SNAPSHOT_POOL`; `8`: as
/// before).
///
/// A frame gives some 330 ranges of copies in the PC's memory to shaders, and
/// most are of copies of their own; with two or three frames in the air eight
/// buffers were the eight largest, and every other snapshot was memory fresh
/// from the kernel and given back to it: 11 % of the submitting thread in the
/// opening (profile cpu-1: `NtAllocateVirtualMemory` under
/// [`Shadow::writing`]), and the page faults of filling it.
fn snapshots_kept() -> usize {
    static MOST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| std::env::var("VICTORY_SNAPSHOT_POOL").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(1024))
}

/// Returns a snapshot buffer to the pool: at most [`snapshots_kept`] kept,
/// the largest, and of those the largest one and the next ones up to `KEPT`
/// bytes in all.
fn give_back(v: Vec<u8>) {
    const KEPT: usize = 512 << 20;
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    pool.push(v);
    pool.sort_by_key(|v| std::cmp::Reverse(v.capacity()));
    let (mut kept, mut total) = (0, 0usize);
    for v in pool.iter().take(snapshots_kept()) {
        total = total.saturating_add(v.capacity());
        if kept > 0 && total > KEPT {
            break;
        }
        kept += 1;
    }
    // (Given back to the kernel without the lock: milliseconds.)
    let gone = pool.split_off(kept);
    drop(pool);
    drop(gone);
}

const NOT_WATCHED: u8 = 2;
/// Watched, not by the kernel but by the guards, when last asked about.
const GUARDED: u8 = 3;

// Fixed-size equality compiles to two SIMD comparisons on Windows x64.
// Only the first or last unequal chunk needs a byte-wise search.
const DIFF_CHUNK: usize = 32;

/// Where `a` and `b` first differ within their common length.
fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let len = a.len().min(b.len());
    let (a_chunks, a_tail) = a[..len].as_chunks::<DIFF_CHUNK>();
    let (b_chunks, b_tail) = b[..len].as_chunks::<DIFF_CHUNK>();
    let (offset, a, b) = match a_chunks.iter().zip(b_chunks).position(|(x, y)| x != y) {
        Some(i) => (i * DIFF_CHUNK, &a_chunks[i][..], &b_chunks[i][..]),
        None => (len - a_tail.len(), a_tail, b_tail),
    };
    a.iter().zip(b).position(|(x, y)| x != y).map(|i| offset + i)
}

/// Where `a` and `b` last differ within their common length.
fn last_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let len = a.len().min(b.len());
    let (a_chunks, a_tail) = a[..len].as_chunks::<DIFF_CHUNK>();
    let (b_chunks, b_tail) = b[..len].as_chunks::<DIFF_CHUNK>();
    if let Some(i) = a_tail.iter().zip(b_tail).rposition(|(x, y)| x != y) {
        return Some(len - a_tail.len() + i);
    }
    let chunk = a_chunks.iter().zip(b_chunks).rposition(|(x, y)| x != y)?;
    a_chunks[chunk]
        .iter()
        .zip(&b_chunks[chunk])
        .rposition(|(x, y)| x != y)
        .map(|i| chunk * DIFF_CHUNK + i)
}

#[cfg(test)]
mod difference_tests {
    use super::{first_difference, last_difference};

    /// The chunk searches agree with a byte-wise scan across chunk boundaries.
    #[test]
    fn differences_are_found_as_byte_by_byte() {
        let base: Vec<u8> = (0..98u32).map(|i| (i * 7 + 3) as u8).collect();
        for len in [0, 1, 31, 32, 33, 63, 64, 65, 97] {
            let a = &base[1..1 + len];
            let same = a.to_vec();
            assert_eq!(first_difference(&same, a), None);
            assert_eq!(last_difference(&same, a), None);
            for at in 0..len {
                for other in at..len {
                    let mut b = a.to_vec();
                    b[at] ^= 0x80;
                    b[other] ^= 0x01;
                    let first = a.iter().zip(&b).position(|(x, y)| x != y);
                    let last = a.iter().zip(&b).rposition(|(x, y)| x != y);
                    assert_eq!(first_difference(a, &b), first, "{len} {at} {other}");
                    assert_eq!(last_difference(a, &b), last, "{len} {at} {other}");
                }
            }
        }
    }

    #[test]
    fn differences_ignore_bytes_past_the_shorter_slice() {
        let a = [0; 65];
        let mut b = [0; 67];
        b[65] = 1;
        assert_eq!(first_difference(&a, &b), None);
        assert_eq!(last_difference(&b, &a), None);
        b[32] = 1;
        b[64] = 1;
        assert_eq!(first_difference(&b, &a), Some(32));
        assert_eq!(last_difference(&a, &b), Some(64));
    }
}

/// The unit shader writes are looked for and put back in.
const PIECE: usize = 64 << 10;

/// Calls `f` with `[from, to)` cut at multiples of [`PIECE`].
fn for_pieces_of(from: usize, to: usize, mut f: impl FnMut(usize, usize)) {
    let mut at = from;
    while at < to {
        let next = ((at / PIECE + 1) * PIECE).min(to);
        f(at, next);
        at = next;
    }
}

/// Copies `len` bytes, on several threads if they are many: a snapshot of
/// the world's big heap is 100-170 MB per submission, 2-4 GB a frame, and
/// one thread copies some 8 GB/s.
///
/// # Safety
/// Both ranges are valid for `len` bytes and do not overlap.
unsafe fn copy_wide(src: *const u8, dst: *mut u8, len: usize) {
    const PER_THREAD: usize = 16 << 20;
    let threads = (len / PER_THREAD).clamp(1, 6);
    if threads == 1 {
        // SAFETY: the caller's.
        unsafe { std::ptr::copy_nonoverlapping(src, dst, len) };
        return;
    }
    let (src, dst, each) = (src as usize, dst as usize, len.div_ceil(threads));
    std::thread::scope(|s| {
        for i in 0..threads {
            let at = (i * each).min(len);
            let n = each.min(len - at);
            s.spawn(move || {
                // SAFETY: a part of the caller's ranges.
                unsafe { std::ptr::copy_nonoverlapping((src + at) as *const u8, (dst + at) as *mut u8, n) };
            });
        }
    });
}

/// Whether the snapshots of a submission's shader-written ranges, and the
/// compare that finds what the shaders wrote, run on several threads
/// across ranges (`VICTORY_WIDE_BACK=1`; off by default).
///
/// Both ran range by range on the submitting thread, a range on several
/// threads only if it was 16 MiB or more. The ranges left on the CPU's side
/// since the big buffers went to the card are small and many: in run 86,
/// 7,024 declared ranges a frame, 375 MB of them compared after the card
/// ran in 563 pieces of work, none of 16 MiB: 51 ms a frame of snapshots
/// and 35 ms of comparing, one thread, bound by one core's memory speed.
///
/// With the switch a submission's snapshots are noted as it is prepared
/// and taken together when its refreshes are done, just before it goes to
/// the card ([`take_snapshots`]), and the compares of everything declared
/// run together after the card ([`find_all`]), both cut into pieces of
/// work of about 1 MiB for a few threads that are kept ([`wide`]). The
/// bytes taken and the bytes compared are the same ones: a range's bytes
/// cannot change between the moment it is declared and the end of the
/// preparing (a declared range is left alone by every refresh, the title's
/// own copies write title memory and not the copy, and the card runs the
/// lists only afterwards).
pub(crate) fn wide_back() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // On by default; `VICTORY_WIDE_BACK=0` turns it off.
    *ON.get_or_init(|| std::env::var_os("VICTORY_WIDE_BACK").is_none_or(|v| v != "0"))
}

type Job = Box<dyn FnOnce() + Send>;

/// Threads kept for [`wide`]: what they are to do, and the word that there
/// is something.
struct Workers {
    jobs: Mutex<std::collections::VecDeque<Job>>,
    more: std::sync::Condvar,
    /// Where the second half of the threads waits ([`wide_more`]).
    spare: std::sync::Condvar,
    /// How many jobs there are, for [`spin`].
    there: std::sync::atomic::AtomicUsize,
}

/// Waits awake until `there` says so, `VICTORY_WIDE_SPIN` microseconds at
/// most (0, the default: not at all): asleep, a thread is woken in 50 us and
/// more, 95 times a frame.
fn spin(there: impl Fn() -> bool) {
    static MOST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let most = *MOST.get_or_init(|| std::env::var("VICTORY_WIDE_SPIN").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0));
    if most == 0 {
        return;
    }
    let began = std::time::Instant::now();
    while !there() && (began.elapsed().as_micros() as u64) < most {
        for _ in 0..16 {
            std::hint::spin_loop();
        }
    }
}

/// Whether as many threads again take [`wide`]'s jobs (`VICTORY_WIDE_MORE=1`;
/// off by default): a flush has some eleven copies and the big heap's parts
/// besides, for six threads and the caller (timeline tl.85: 35 ms of
/// refreshes a frame took 13 ms).
fn wide_more() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_WIDE_MORE") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_WIDE_MORE").is_some_and(|v| v == "1"))
}

/// Whether what a refresh takes goes to several threads from 256 KiB on, in
/// parts of 64 KiB (`VICTORY_TAKE_FINE=1`; off by default: from 1 MiB, in
/// parts of 256 KiB).
fn take_fine() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_TAKE_FINE") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TAKE_FINE").is_some_and(|v| v == "1"))
}

/// How many threads take [`wide`]'s jobs now.
fn wide_active() -> usize {
    if wide_more() { wide_threads() * 2 } else { wide_threads() }
}

/// How many threads are kept for [`wide`] at the least.
fn wide_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get() / 4).clamp(2, 6)
}

fn workers() -> &'static Workers {
    static WORKERS: std::sync::OnceLock<Workers> = std::sync::OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let workers = WORKERS.get_or_init(|| Workers {
        jobs: Mutex::new(std::collections::VecDeque::new()),
        more: std::sync::Condvar::new(),
        spare: std::sync::Condvar::new(),
        there: std::sync::atomic::AtomicUsize::new(0),
    });
    STARTED.call_once(|| {
        let base = wide_threads();
        for i in 0..base * 2 {
            let spare = i >= base;
            let _ = std::thread::Builder::new().name(format!("victory-wide-{i}")).spawn(move || {
                crate::cores::keep_helper_on_fast_cores("victory-wide");
                let workers = WORKERS.get().expect("made above");
                loop {
                    let job = {
                        // A little while awake first: the next work comes
                        // within microseconds more often than not.
                        spin(|| workers.there.load(Ordering::Acquire) > 0);
                        let mut jobs = workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
                        // (One of the second half takes nothing while it is
                        // not to, and waits at a word of its own: it takes
                        // no wake-up from the first half.)
                        let word = if spare { &workers.spare } else { &workers.more };
                        loop {
                            if !(spare && !wide_more())
                                && let Some(job) = jobs.pop_front()
                            {
                                workers.there.fetch_sub(1, Ordering::AcqRel);
                                break job;
                            }
                            jobs = word.wait(jobs).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    let _working = crate::timeline::span("a job for another thread");
                    job();
                }
            });
        }
    });
    workers
}

/// Runs `jobs` on the kept threads and on this one, and returns when all
/// of them are done. The jobs copy and compare memory; they do not panic.
fn wide(jobs: Vec<Job>) {
    if jobs.len() < 2 {
        for job in jobs {
            job();
        }
        return;
    }
    let workers = workers();
    let _wide = crate::timeline::span("work spread over threads");
    let left = Arc::new((Mutex::new(jobs.len()), std::sync::Condvar::new()));
    {
        let mut queue = workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
        for job in jobs {
            let left = left.clone();
            workers.there.fetch_add(1, Ordering::AcqRel);
            queue.push_back(Box::new(move || {
                job();
                let mut n = left.0.lock().unwrap_or_else(|e| e.into_inner());
                *n -= 1;
                if *n == 0 {
                    left.1.notify_all();
                }
            }));
        }
    }
    workers.more.notify_all();
    if wide_more() {
        workers.spare.notify_all();
    }
    loop {
        let job = workers.jobs.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
        match job {
            Some(job) => {
                workers.there.fetch_sub(1, Ordering::AcqRel);
                job()
            }
            None => break,
        }
    }
    #[cfg(feature = "diagnostics")]
    let waiting = std::time::Instant::now();
    spin(|| left.0.try_lock().is_ok_and(|n| *n == 0));
    let mut n = left.0.lock().unwrap_or_else(|e| e.into_inner());
    while *n > 0 {
        n = left.1.wait(n).unwrap_or_else(|e| e.into_inner());
    }
    #[cfg(feature = "diagnostics")]
    WIDE_WAITED.with(|w| {
        let [times, ns] = w.get();
        w.set([times + 1, ns + waiting.elapsed().as_nanos() as u64]);
    });
}

#[cfg(feature = "diagnostics")]
thread_local! {
    /// What this thread spread over the kept threads so far ([`wide`]): how
    /// often, and the nanoseconds it then stood with nothing left to take,
    /// until the others were done with theirs.
    static WIDE_WAITED: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) };
}

/// [`WIDE_WAITED`] of the calling thread.
#[cfg(feature = "diagnostics")]
pub(crate) fn wide_waited() -> [u64; 2] {
    WIDE_WAITED.with(std::cell::Cell::get)
}

/// [`wide`], for the host's own work on host copies (a submission's
/// refreshes, the merge of what shaders wrote to card copies).
pub(crate) fn wide_run(jobs: Vec<Box<dyn FnOnce() + Send>>) {
    wide(jobs);
}

/// Calls `work` with every number under `n`, on the kept threads and on
/// this one, the next number to whichever is free: for thousands of small
/// pieces of work, where a job each ([`wide`]) is mostly the jobs' queue.
pub(crate) fn wide_each(n: usize, work: impl Fn(usize) + Send + Sync + 'static) {
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let work = Arc::new(work);
    let threads = (wide_active() + 1).min(n);
    let jobs = (0..threads)
        .map(|_| {
            let (next, work) = (next.clone(), work.clone());
            Box::new(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    work(i);
                }
            }) as Job
        })
        .collect();
    wide(jobs);
}

/// About this many bytes to a piece of work for [`wide`].
const WIDE_JOB: usize = 1 << 20;

/// Times declared ranges were being done with ([`Shadow::copy_back_done`]):
/// begun, and over. A range leaves a copy's declared ones only there, on
/// whatever thread lands flights; they are added only by the thread that
/// prepares a submission.
static DONE_WITH: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// [`DONE_WITH`]: begun, over. If as many were begun at the end of a stretch
/// of time as were over at its start, no declared range left any copy in it:
/// whoever looked at a copy's declared ranges later in the stretch found
/// every range an earlier look found.
pub(crate) fn ranges_done_with() -> [u64; 2] {
    [0, 1].map(|i| DONE_WITH[i].load(Ordering::SeqCst))
}

/// With [`wide_back`]: the snapshots noted while a submission is prepared
/// (from, to, bytes), taken by [`take_snapshots`].
static SNAPS: Mutex<Vec<(usize, usize, usize)>> = Mutex::new(Vec::new());

/// With [`wide_back`], when a submission's refreshes are done and before
/// its lists go to the card: takes the snapshots [`Shadow::writing`] noted.
/// Nothing to do without the switch.
pub(crate) fn take_snapshots() {
    take_noted(noted_snapshots());
}

/// The snapshots noted so far, for [`take_noted`]: what is noted from here on
/// is the next taking's.
pub(crate) fn noted_snapshots() -> Vec<(usize, usize, usize)> {
    std::mem::take(&mut *SNAPS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// [`take_snapshots`] of `snaps` ([`noted_snapshots`]), on whatever thread:
/// each is a copy from a declared range of a host copy, which nothing but the
/// card writes from its declaring on, into that copy's snapshot at the same
/// place, which nobody reads before the range's flight has landed.
pub(crate) fn take_noted(snaps: Vec<(usize, usize, usize)>) {
    if snaps.is_empty() {
        return;
    }
    wide(copy_jobs(snaps));
}

/// `copies` (from, to, bytes) as pieces of work of about [`WIDE_JOB`]
/// bytes each: long ones cut, short ones together.
fn copy_jobs(copies: Vec<(usize, usize, usize)>) -> Vec<Job> {
    let mut jobs: Vec<Job> = Vec::new();
    let mut group: Vec<(usize, usize, usize)> = Vec::new();
    let mut bytes = 0;
    let flush = |group: &mut Vec<(usize, usize, usize)>, jobs: &mut Vec<Job>| {
        let group = std::mem::take(group);
        if !group.is_empty() {
            jobs.push(Box::new(move || {
                for (src, dst, len) in group {
                    // SAFETY: the caller's ranges: a host copy's mapping and
                    // its snapshot, which do not overlap.
                    unsafe { std::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, len) };
                }
            }));
        }
    };
    for (src, dst, len) in copies {
        let mut at = 0;
        while at < len {
            let n = (WIDE_JOB - bytes).min(len - at);
            group.push((src + at, dst + at, n));
            at += n;
            bytes += n;
            if bytes >= WIDE_JOB {
                flush(&mut group, &mut jobs);
                bytes = 0;
            }
        }
    }
    flush(&mut group, &mut jobs);
    jobs
}

/// With [`wide_back`]: for each of `work` (a copy not in the card's memory
/// and a range `[address, end)` its shaders may have written, declared and
/// not yet done), the 64 KiB pieces that differ from the snapshot, as
/// [`Shadow::copy_back_with`] takes them; found on several threads.
pub(crate) fn find_all(work: &[(Arc<Shadow>, usize, usize)]) -> Vec<Vec<(usize, usize)>> {
    let scans = work
        .iter()
        .map(|(shadow, address, end)| {
            let (from, to) = shadow.inside(*address, end.saturating_sub(*address));
            // The snapshot's memory stays until the range is done with
            // (`copy_back_done`), which comes after this.
            match shadow.before.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                Some(before) => (shadow.data as usize, before.as_ptr() as usize, shadow.start as usize, from, to),
                None => (0, 0, 0, 0, 0),
            }
        })
        .collect();
    find_pieces(scans)
}

/// For each of `scans` (where a copy's bytes are, where its snapshot's
/// are, the title address the copy starts at, offsets from and to): the
/// 64 KiB pieces (cut at multiples of 64 KiB of title memory, as
/// [`Shadow::differing`] cuts them) of `[from, to)` whose bytes differ, as
/// (offset, bytes) in order. On several threads ([`wide`]), in pieces of
/// work of about [`WIDE_JOB`] bytes that hold whole pieces.
fn find_pieces(scans: Vec<(usize, usize, usize, usize, usize)>) -> Vec<Vec<(usize, usize)>> {
    // What a job finds: (which scan, its place among that scan's jobs, the
    // pieces).
    type Found = Vec<(usize, usize, Vec<(usize, usize)>)>;
    // A job's part of a scan: the scan, then which and place.
    type Part = (usize, usize, usize, usize, usize, usize, usize);
    let found: Arc<Mutex<Found>> = Arc::default();
    let mut jobs: Vec<Job> = Vec::new();
    let mut group: Vec<Part> = Vec::new();
    let mut bytes = 0;
    let flush = |group: &mut Vec<Part>, jobs: &mut Vec<Job>| {
        let group = std::mem::take(group);
        if group.is_empty() {
            return;
        }
        let found = found.clone();
        jobs.push(Box::new(move || {
            let mut mine: Found = Vec::with_capacity(group.len());
            for (data, before, start, from, to, which, place) in group {
                let mut pieces = Vec::new();
                let mut at = from;
                while at < to {
                    let n = (PIECE - (start + at) % PIECE).min(to - at);
                    // SAFETY: inside the copy's mapping and its snapshot
                    // (which holds the copy's bytes at the copy's offsets);
                    // nothing writes either while a submission's results
                    // are compared.
                    let (now, old) = unsafe {
                        (
                            std::slice::from_raw_parts((data + at) as *const u8, n),
                            std::slice::from_raw_parts((before + at) as *const u8, n),
                        )
                    };
                    if now != old {
                        pieces.push((at, n));
                    }
                    at += n;
                }
                mine.push((which, place, pieces));
            }
            found.lock().unwrap_or_else(|e| e.into_inner()).extend(mine);
        }));
    };
    let count = scans.len();
    for (which, (data, before, start, from, to)) in scans.into_iter().enumerate() {
        let (mut at, mut place) = (from, 0);
        while at < to {
            // Cut where pieces end, so that every job sees whole pieces.
            let room = (WIDE_JOB - bytes).max(PIECE);
            let mut next = (at + room).min(to);
            if next < to {
                next -= (start + next) % PIECE;
                if next <= at {
                    next = (at + PIECE - (start + at) % PIECE).min(to);
                }
            }
            group.push((data, before, start, at, next, which, place));
            bytes += next - at;
            place += 1;
            at = next;
            if bytes >= WIDE_JOB {
                flush(&mut group, &mut jobs);
                bytes = 0;
            }
        }
    }
    flush(&mut group, &mut jobs);
    wide(jobs);
    let mut found = std::mem::take(&mut *found.lock().unwrap_or_else(|e| e.into_inner()));
    found.sort_unstable_by_key(|f| (f.0, f.1));
    let mut out = vec![Vec::new(); count];
    for (which, _, pieces) in found {
        out[which].extend(pieces);
    }
    out
}

/// Since the last frame-rate line, of the shader-written ranges looked for
/// on the CPU (copies not in the card's memory): bytes snapshotted in
/// windows outside buffers and in title buffers' copies; bytes compared in
/// windows, in buffers' copies, and of those in copies of 1 MiB or more;
/// ranges compared in windows and in buffers' copies.
static BACK_CLASS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

/// For the frame-rate line: where the CPU's search for shader writes goes
/// (per frame). A copy of a title buffer can go to the card's memory,
/// where the card does the search (`VICTORY_CARD_BUFFERS_MIN_MB`); a
/// window outside buffers cannot as the code stands.
pub(crate) fn back_line(frames: f64) {
    let c: Vec<f64> = BACK_CLASS.iter().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    if c.iter().all(|&v| v == 0.0) {
        return;
    }
    let mb = |v: f64| v / (1 << 20) as f64;
    tracing::info!(
        "shader writes looked for on the CPU per frame: {:.1} MB compared in {:.0} ranges of windows outside buffers ({:.1} MB \
         snapshotted), {:.1} MB in {:.0} ranges of title buffers' copies ({:.1} MB snapshotted), of them {:.1} MB in copies \
         of 1 MiB or more (VICTORY_CARD_BUFFERS_MIN_MB=1 would have the card look there)",
        mb(c[2]),
        c[5],
        mb(c[0]),
        mb(c[3]),
        c[6],
        mb(c[1]),
        mb(c[4]),
    );
}

#[cfg(test)]
mod wide_tests {
    use super::{Job, PIECE, WIDE_JOB, copy_jobs, find_pieces, wide};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Every job runs once, however many there are, and `wide` returns
    /// only when all have.
    #[test]
    fn all_jobs_run_before_wide_returns() {
        for n in [0usize, 1, 2, 7, 300] {
            let ran = Arc::new(AtomicUsize::new(0));
            let jobs: Vec<Job> = (0..n)
                .map(|i| {
                    let ran = ran.clone();
                    Box::new(move || {
                        ran.fetch_add(i + 1, Ordering::Relaxed);
                    }) as Job
                })
                .collect();
            wide(jobs);
            assert_eq!(ran.load(Ordering::Relaxed), n * (n + 1) / 2, "{n} jobs");
        }
    }

    /// Copies cut into jobs copy every byte once: long ones, short ones
    /// and empty ones.
    #[test]
    fn copies_cut_into_jobs_copy_the_same_bytes() {
        let len = 3 * WIDE_JOB + 12345;
        let src: Vec<u8> = (0..len).map(|i| (i * 31 + i / 977) as u8).collect();
        let mut dst = vec![0u8; len];
        let (s, d) = (src.as_ptr() as usize, dst.as_mut_ptr() as usize);
        // Ranges of the buffer, each to the same offsets of the other.
        let cuts = [0, 1, 1, 4096, 70_000, WIDE_JOB + 3, 2 * WIDE_JOB + 3, 2 * WIDE_JOB + 9, len];
        let copies: Vec<(usize, usize, usize)> = cuts.windows(2).map(|w| (s + w[0], d + w[0], w[1] - w[0])).collect();
        let jobs = copy_jobs(copies);
        assert!(jobs.len() >= 3);
        wide(jobs);
        assert!(src == dst);
    }

    /// The pieces found on several threads are the ones a walk piece by
    /// piece finds, for copies that start anywhere in a 64 KiB piece of
    /// title memory and ranges that start and end anywhere.
    #[test]
    fn pieces_found_wide_are_those_found_one_by_one() {
        let len = 5 * WIDE_JOB / 2 + 777;
        let old: Vec<u8> = (0..len).map(|i| (i * 7 + i / 513) as u8).collect();
        let mut now = old.clone();
        // Changes: single bytes at piece edges, a run across two pieces,
        // the last byte, and nothing in between.
        for at in [0usize, 1, PIECE - 1, PIECE, 3 * PIECE + 5, WIDE_JOB - 1, WIDE_JOB, WIDE_JOB + PIECE / 2, 2 * WIDE_JOB + 9, len - 1] {
            now[at] ^= 0x5a;
        }
        for byte in &mut now[9 * PIECE - 40..9 * PIECE + 40] {
            *byte ^= 0x01;
        }
        let (data, before) = (now.as_ptr() as usize, old.as_ptr() as usize);
        let mut scans = Vec::new();
        let mut wanted = Vec::new();
        for start in [0usize, 4096, PIECE - 16, 0xd_b790_df00] {
            for (from, to) in [(0, len), (0, 1), (1, 2), (PIECE - 1, PIECE + 1), (3 * PIECE, 3 * PIECE), (12345, len - 1), (WIDE_JOB - 3, 2 * WIDE_JOB + 10)] {
                scans.push((data, before, start, from, to));
                let mut pieces = Vec::new();
                let mut at = from;
                while at < to {
                    let n = (PIECE - (start + at) % PIECE).min(to - at);
                    if now[at..at + n] != old[at..at + n] {
                        pieces.push((at, n));
                    }
                    at += n;
                }
                wanted.push(pieces);
            }
        }
        // A scan of nothing (a range whose snapshot is gone).
        scans.push((0, 0, 0, 0, 0));
        wanted.push(Vec::new());
        assert_eq!(find_pieces(scans), wanted);
    }
}

/// What [`Shadow::copy_back`] does with a piece that differs from the
/// snapshot: `host` is the copy's bytes there, `old` the snapshot's. From
/// the first byte that differs to the last, title memory is read into
/// `title` (scratch, sized to that stretch) by `read` (the stretch's offset
/// in the piece, where to), the GPU's bytes are put in and `host` takes the
/// result. The stretch's offset in the piece and its length if that changed
/// title memory; none if nothing differs or title memory is not there.
/// `runs` takes the runs of the stretch (offsets into `title`, lengths)
/// whose bytes are the GPU's and differ from the title's as read: only
/// those are to be written, so a title write that lands between the read
/// and the write elsewhere in the stretch stays (upstream VIctory #2009).
/// `mask` is scratch.
fn back_piece(
    host: &mut [u8],
    old: &[u8],
    title: &mut Vec<u8>,
    mask: &mut Vec<u8>,
    runs: &mut Vec<(usize, usize)>,
    read: impl FnOnce(usize, &mut [u8]) -> bool,
) -> Option<(usize, usize)> {
    runs.clear();
    // From the first byte that differs to the last: title memory is read
    // and written there only (a shader that sets a few words of a piece
    // cost a read, a walk and a write of all 64 KiB of it).
    let first = first_difference(host, old)?;
    let last = last_difference(host, old).unwrap_or(first);
    let n = last + 1 - first;
    let (host, old) = (&mut host[first..=last], &old[first..=last]);
    title.clear();
    title.resize(n, 0);
    if !read(first, title) {
        return None;
    }
    // Title memory with the GPU's bytes put in; the copy takes the title's
    // bytes in turn.
    // Without a branch, so the loop runs many bytes at a time: the GPU's
    // byte where the copy's byte is not what it was before the submission
    // and the title left its byte as it was, else the title's. (With the
    // two searches above this was 44 ms a frame for 970 pieces.)
    // Where the shader and the title both changed a byte while the GPU ran,
    // the title's stays: the shader computed its byte from the copy's older
    // data (one cleared a bit of a record the title had already replaced,
    // and copying it back broke the title's object: an access violation
    // through 0xffffffff00000000; PalmVIDev e0b70476, VIctory f39c6c2).
    mask.clear();
    mask.resize(n, 0);
    let mut differs = 0u8;
    for (((t, h), o), m) in title.iter_mut().zip(host.iter_mut()).zip(old).zip(mask.iter_mut()) {
        let gpu = if (*h != *o) & (*t == *o) { 0xffu8 } else { 0 };
        let merged = (*t & !gpu) | (*h & gpu);
        *m = merged ^ *t;
        differs |= *m;
        *t = merged;
        *h = merged;
    }
    if differs == 0 {
        return None;
    }
    let mut i = 0;
    while i < n {
        while i < n && mask[i] == 0 {
            i += 1;
        }
        let start = i;
        while i < n && mask[i] != 0 {
            i += 1;
        }
        if i > start {
            runs.push((start, i - start));
        }
    }
    Some((first, n))
}

/// Since the last frame-rate line, of [`Shadow::merge_under_writes`]: pages
/// compared, changed runs put in, and their bytes.
static MERGED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Why [`Shadow::merge_under_writes`] last left the caller to wait.
static STALE_WHY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn note_stale(why: usize) {
    STALE_WHY.store(why, Ordering::Relaxed);
}

/// [`STALE_WHY`] in words (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn stale_why() -> &'static str {
    const WHY: [&str; 4] = [
        "the memory is not watched",
        "the journal does not say what was written",
        "more changed runs than a submission sends up",
        "no snapshot",
    ];
    WHY[STALE_WHY.load(Ordering::Relaxed).min(3)]
}

/// Since the last frame-rate line, where [`Shadow::merge_under_writes`]'s
/// time went, in ns: 0 asking which pages were written, 1 finding the
/// stale ones, 2 waiting for the locks, 3 the pages compared (the wall
/// time), 4 noting the runs; summed over threads: 5 reading title memory,
/// 6 comparing and putting in. Then 7 (unused), 8 stale pages, 9 calls.
pub(crate) static UNDER_NS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

fn under_ns(i: usize, since: std::time::Instant) -> std::time::Instant {
    let now = std::time::Instant::now();
    UNDER_NS[i].fetch_add((now - since).as_nanos() as u64, Ordering::Relaxed);
    now
}

/// [`UNDER_NS`], taken.
pub(crate) fn under_stats() -> [u64; 10] {
    std::array::from_fn(|i| UNDER_NS[i].swap(0, Ordering::Relaxed))
}

/// [`MERGED`], taken.
pub(crate) fn merged_stats() -> [u64; 3] {
    [0, 1, 2].map(|i| MERGED[i].swap(0, Ordering::Relaxed))
}

/// Adds the time since it was made to [`UNDER_NS`]`[6]` when dropped.
struct Compared(std::time::Instant);

impl Drop for Compared {
    fn drop(&mut self) {
        under_ns(6, self.0);
    }
}

/// The runs of bytes where `now` differs from `was` (of one length), as
/// (offset, bytes) in order: every differing byte is in a run and no equal
/// byte is.
fn changed_runs(now: &[u8], was: &[u8]) -> Vec<(usize, usize)> {
    let n = now.len().min(was.len());
    let mut runs = Vec::new();
    let mut i = 0;
    while i < n {
        // Equal bytes, many at a time while they last (a page looked at
        // under a flight's writes hardly ever differs at all).
        while i + 512 <= n && now[i..i + 512] == was[i..i + 512] {
            i += 512;
        }
        while i + 8 <= n && now[i..i + 8] == was[i..i + 8] {
            i += 8;
        }
        while i < n && now[i] == was[i] {
            i += 1;
        }
        if i >= n {
            break;
        }
        let first = i;
        while i < n && now[i] != was[i] {
            i += 1;
        }
        runs.push((first, i - first));
    }
    runs
}

/// The kernel's page.
const KERNEL_PAGE: usize = 4096;

/// Whether a refresh looks if what counts as written is only what a landing
/// put there, and then sends nothing of it up (`VICTORY_LAND_ECHO=0`: it copies
/// and sends it, as before).
///
/// What shaders wrote comes down, goes into title memory and into the CPU's
/// side of the copy alike. In memory the kernel watches that is a write like
/// any other (it cannot be told as the guards' blocks can, `crate::land`), and
/// the next refresh of it copied the pages and sent them up again: in the dorm
/// 14.4 MB a frame of one copy of 90 MB whose 263 pieces were all fetched and
/// all sent, 28 of 72 MB over the bus in all (run submit-2). Only pages a
/// landing was noted in are compared, 4 KiB at a time: a page that is not the
/// same goes up whole, as before, and so does every other.
fn land_echo() -> bool {
    crate::toggled!("VICTORY_LAND_ECHO")
}

/// Since the last frame-rate line: bytes found to be a landing's alone, and
/// bytes a landing was noted in that were the title's too.
pub(crate) static ECHO: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Whether a refresh of a copy in the card's memory takes, and sends up,
/// the dwords that title memory changed and no others
/// (`VICTORY_SEND_CHANGED=1`; off: the 64 KiB pages written since it last
/// took them, whole). Off since run tile1-0: the room lost its indirect light
/// and geometry exploded; run bis1-0, the same but for this, was right.
///
/// A page that counts as written is mostly not the title's doing, or not all
/// of it: a word the title wrote, and around it what shaders wrote and the
/// title never touched; or only what the relay put into title memory, which
/// the card and the CPU's side hold already ([`Shadow::card_merge_relay`]).
/// Sent up whole, such a page goes over whatever the card holds there that
/// did not come back yet, or never will (a write through a view nobody
/// declared): what stood on the card, newer, was gone.
///
/// What it rests on: the CPU's side is what the card's side was last known
/// to hold, for every range no shader may be writing (no refresh touches
/// the others). So a dword goes up only if title memory holds another value
/// of it than the CPU's side, which then holds it too; title memory is read
/// once, what is compared is what is stored and sent. Dwords, not bytes:
/// no shader writes less, and the title's bytes beside a changed one in its
/// dword are those the CPU's side holds.
///
/// A page never taken goes up whole as long as no shader's write was ever
/// declared for the copy. After that it is compared as any other: the CPU's
/// side and the card's began as zeros, both.
///
/// What it cannot know: that the title wrote a value over the same value.
/// Where a shader wrote in between, through a view nobody declared, the
/// shader's stays.
fn send_changed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        #[cfg(feature = "diagnostics")]
        if crate::copystat::mode() != 0 {
            return false;
        }
        std::env::var_os("VICTORY_SEND_CHANGED").is_some_and(|v| v != "0")
    })
}

/// Since the last frame-rate line, of pages taken into copies in the
/// card's memory ([`send_changed`]): bytes compared, those of pages that
/// held the same, bytes to go up, and the runs they are.
static SEND: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// [`SEND`], taken.
#[cfg(feature = "diagnostics")]
pub(crate) fn send_stats() -> [u64; 4] {
    [0, 1, 2, 3].map(|i| SEND[i].swap(0, Ordering::Relaxed))
}

/// Whether a page the title wrote again is taken into a copy in the card's
/// memory by what changed in it (on by default; `VICTORY_CARD_FINE=0`: copied
/// and sent up whole, as before).
///
/// A refresh copied every part of a page that counts as written into the
/// copy's CPU side and noted all of it for the card: it went up, and every
/// 64 KiB piece it touched was hashed again there. Most of that is not a
/// change: the title wrote what stood there already, or a few bytes of it,
/// or it was we who wrote (what shaders wrote, put into title memory and
/// into the CPU's side alike, [`land_echo`]). With the switch the part is
/// read from title memory once and compared with the CPU's side, 256 bytes
/// at a time ([`fine_runs`]): only the runs that differ go into the CPU's
/// side and are noted for the card. A part with more of them than go up
/// apiece ([`FINE_RUNS`] of a page), or that differs in most of its bytes,
/// goes whole as before, and so does one that cannot be read. A part that is
/// the same costs no store, no send and no hash.
///
/// What it rests on is what [`send_changed`] and [`land_echo`] rest on:
/// outside the ranges shaders may be writing (no refresh touches those, they
/// are [`Shadow::merge_under_writes`]'), the card's side holds what the CPU's
/// side holds, but for what is noted for the card and not sent yet. Both
/// sides begin as zeros (no buffer of ours is made unzeroed), and only what
/// the copy held before is compared: a page never taken goes up whole
/// ([`Shadow::copy_stale`]'s `known`), so both sides are the same bytes from
/// the first send on. Runs of 256 bytes, not dwords as [`send_changed`]: a
/// page is a few copies of their own bytes on the card, not thousands.
///
/// What changes with it: where the card's side is not the CPU's (a shader
/// wrote through a view nobody declared, or a fetch came down torn,
/// `crate::host::torn`), the next write of the title into the page put the
/// CPU side's bytes over the card's. Now the card's stay until the title
/// changes those very 256 bytes; a value the title writes over the same
/// value is not known to be a write. ([`send_changed`], which rests on the
/// same and broke a scene in run tile1-0, is not known to have failed for
/// this; not run yet with the title: a scene that is wrong with it and right
/// with `=0` is this.) The title's own buffer copies go up whatever the
/// CPU's side held ([`send_copied`]), as before.
pub(crate) fn card_fine() -> bool {
    #[cfg(feature = "diagnostics")]
    if crate::copystat::mode() != 0 {
        return false;
    }
    // Asked for only (`VICTORY_CARD_FINE=1`): `send_changed`, which rests on
    // the same comparison, broke a scene, and this has not run with the
    // title yet.
    std::env::var_os("VICTORY_CARD_FINE").is_some() && crate::toggled!("VICTORY_CARD_FINE")
}

/// The step [`fine_runs`] compares in, and the most equal bytes between two
/// runs that go up as one.
const FINE_STEP: usize = 256;
/// The most runs of one page that go up apiece ([`card_fine`]): each is a
/// copy of its own on the card. Of a part of a page, as many as its share of
/// the page (one at least).
const FINE_RUNS: usize = 8;
/// With more runs than that, those up to so many bytes apart are joined
/// before the part is given up and goes whole.
const FINE_GAP: usize = 4096;

/// Since the last frame-rate line, of [`card_fine`]: parts of pages compared,
/// those found the same, those sent whole, the runs sent of the others, the
/// bytes noted for the card in all, and the bytes compared.
static FINE: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// [`FINE`], taken.
pub(crate) fn fine_stats() -> [u64; 6] {
    [0, 1, 2, 3, 4, 5].map(|i| FINE[i].swap(0, Ordering::Relaxed))
}

/// Where `now` differs from `was` (of one length), as (offset, bytes) in
/// order, in steps of [`FINE_STEP`] from the start: every differing byte is
/// in a run, a run begins and ends on a step (or at the end), and two runs
/// with one equal step or none between them are one. More than
/// [`FINE_RUNS`] of them for a page (for less, its share) are joined over up
/// to [`FINE_GAP`] equal bytes. `None` if that is still more, or if the runs
/// hold three quarters of the bytes or more: then the whole goes.
fn fine_runs(now: &[u8], was: &[u8]) -> Option<Vec<(usize, usize)>> {
    let n = now.len().min(was.len());
    let mut runs = fine_steps(&now[..n], &was[..n]);
    if runs.is_empty() {
        return Some(runs);
    }
    let most = (n / (PAGE / FINE_RUNS)).clamp(1, FINE_RUNS);
    let mut gap = FINE_STEP;
    while runs.len() > most && gap < FINE_GAP {
        gap *= 4;
        let mut kept = 0;
        for i in 1..runs.len() {
            let (at, len) = runs[i];
            let last = &mut runs[kept];
            if at <= last.0 + last.1 + gap {
                last.1 = at + len - last.0;
            } else {
                kept += 1;
                runs[kept] = (at, len);
            }
        }
        runs.truncate(kept + 1);
    }
    let bytes: usize = runs.iter().map(|r| r.1).sum();
    (runs.len() <= most && bytes * 4 < n * 3).then_some(runs)
}

/// Of [`fine_runs`]: the step `[at, end)` differs, the steps before it are
/// in `runs`.
#[inline]
fn fine_step(runs: &mut Vec<(usize, usize)>, at: usize, end: usize) {
    match runs.last_mut() {
        Some(last) if at <= last.0 + last.1 + FINE_STEP => last.1 = end - last.0,
        _ => runs.push((at, end - at)),
    }
}

/// Of [`fine_runs`]: the steps of two slices of one length that differ, as
/// runs.
fn fine_steps(now: &[u8], was: &[u8]) -> Vec<(usize, usize)> {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2, and the lengths are the same.
        return unsafe { fine_steps_avx2(now, was) };
    }
    let mut runs = Vec::new();
    let mut at = 0;
    while at < now.len() {
        let end = (at + FINE_STEP).min(now.len());
        if now[at..end] != was[at..end] {
            fine_step(&mut runs, at, end);
        }
        at = end;
    }
    runs
}

/// # Safety
/// AVX2, and two slices of one length.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn fine_steps_avx2(now: &[u8], was: &[u8]) -> Vec<(usize, usize)> {
    use std::arch::x86_64::*;
    let n = now.len();
    let mut runs = Vec::new();
    let mut at = 0;
    while at + FINE_STEP <= n {
        let mut any = _mm256_setzero_si256();
        for k in 0..FINE_STEP / 32 {
            // SAFETY: inside both slices (`at + FINE_STEP <= n`).
            let (a, b) = unsafe {
                (
                    _mm256_loadu_si256(now.as_ptr().add(at + 32 * k).cast()),
                    _mm256_loadu_si256(was.as_ptr().add(at + 32 * k).cast()),
                )
            };
            any = _mm256_or_si256(any, _mm256_xor_si256(a, b));
        }
        if _mm256_testz_si256(any, any) == 0 {
            fine_step(&mut runs, at, at + FINE_STEP);
        }
        at += FINE_STEP;
    }
    if at < n && now[at..] != was[at..] {
        fine_step(&mut runs, at, n);
    }
    runs
}

/// Whether what shaders wrote goes into title memory run by run
/// ([`put_changed`]; on by default, `VICTORY_EXACT_BACK=0` writes the whole
/// stretch from the first changed byte to the last, as before).
pub(crate) fn exact_back() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_EXACT_BACK").is_none_or(|v| v != "0"))
}

/// Since the last frame-rate line: pieces put back by [`put_changed`], the
/// writes they took, the bytes written, and the pieces whose runs were
/// joined over bytes that had not changed.
pub(crate) static PUT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The dwords (of title memory from `at` on) where `merged` differs from
/// `title`, as (offset, bytes) in order, joined where at most `gap` bytes
/// lie between.
fn dword_runs(at: usize, title: &[u8], merged: &[u8], gap: usize) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (from, n) in changed_runs(merged, title) {
        // Shaders write dwords: the whole of each.
        let lo = ((at + from) & !3).max(at) - at;
        let hi = ((at + from + n + 3) & !3).min(at + title.len()) - at;
        match runs.last_mut() {
            Some((a, len)) if lo <= *a + *len + gap => *len = (*len).max(hi - *a),
            _ => runs.push((lo, hi - lo)),
        }
    }
    runs
}

/// [`dword_runs`] with no gap, the fast way where it can be: a frame compares
/// 12 MB this way and finds 80,000 runs.
fn word_runs(at: usize, title: &[u8], held: &[u8]) -> Vec<(usize, usize)> {
    #[cfg(target_arch = "x86_64")]
    if at.is_multiple_of(4) && title.len().is_multiple_of(4) && title.len() == held.len() && std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2, and the lengths are the same.
        return unsafe { word_runs_avx2(title, held) };
    }
    dword_runs(at, title, held, 0)
}

/// # Safety
/// AVX2, and two slices of one length, whole words.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn word_runs_avx2(title: &[u8], held: &[u8]) -> Vec<(usize, usize)> {
    use std::arch::x86_64::*;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut push = |from: usize, len: usize| match runs.last_mut() {
        Some((a, n)) if *a + *n == from => *n += len,
        _ => runs.push((from, len)),
    };
    let n = title.len();
    let mut i = 0;
    while i + 256 <= n {
        let mut differ = 0u64;
        for k in 0..8 {
            // SAFETY: inside both slices (`i + 256 <= n`).
            let same = unsafe {
                _mm256_cmpeq_epi32(
                    _mm256_loadu_si256(title.as_ptr().add(i + 32 * k).cast()),
                    _mm256_loadu_si256(held.as_ptr().add(i + 32 * k).cast()),
                )
            };
            differ |= u64::from(!_mm256_movemask_ps(_mm256_castsi256_ps(same)) as u8) << (8 * k);
        }
        while differ != 0 {
            let first = differ.trailing_zeros();
            let count = (differ >> first).trailing_ones();
            push(i + 4 * first as usize, 4 * count as usize);
            if first + count >= 64 {
                break;
            }
            differ &= u64::MAX << (first + count);
        }
        i += 256;
    }
    while i + 4 <= n {
        if title[i..i + 4] != held[i..i + 4] {
            push(i, 4);
        }
        i += 4;
    }
    runs
}

/// Whether [`Shadow::merge_under_writes`] puts the title's bytes into the
/// CPU's side of a copy in the card's memory as it compares, a block of 32
/// bytes where one of its words differs (`VICTORY_UNDER_FUSED=0`: the runs
/// are found first and copied one by one afterwards, as before). The same
/// bytes end up there: the words of a block that do not differ are equal.
/// In session play-1125-1724 a frame had 190,000 runs in 400 pages, each
/// a copy of a few bytes of its own.
fn under_fused() -> bool {
    crate::toggled!("VICTORY_UNDER_FUSED")
}

/// [`word_runs`], and every 32-byte block of `held` in which a word differs
/// takes `title`'s bytes (the words of the tail that differ, one by one):
/// `held` is `title` afterwards.
fn word_runs_put(at: usize, title: &[u8], held: &mut [u8]) -> Vec<(usize, usize)> {
    #[cfg(target_arch = "x86_64")]
    if at.is_multiple_of(4) && title.len().is_multiple_of(4) && title.len() == held.len() && std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2, and the lengths are the same.
        return unsafe { word_runs_put_avx2(title, held) };
    }
    let runs = dword_runs(at, title, held, 0);
    for &(r, m) in &runs {
        held[r..r + m].copy_from_slice(&title[r..r + m]);
    }
    runs
}

/// # Safety
/// AVX2, and two slices of one length, whole words.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn word_runs_put_avx2(title: &[u8], held: &mut [u8]) -> Vec<(usize, usize)> {
    use std::arch::x86_64::*;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut push = |from: usize, len: usize| match runs.last_mut() {
        Some((a, n)) if *a + *n == from => *n += len,
        _ => runs.push((from, len)),
    };
    let n = title.len();
    let mut i = 0;
    while i + 256 <= n {
        let mut differ = 0u64;
        for k in 0..8 {
            let at = i + 32 * k;
            // SAFETY: inside both slices (`i + 256 <= n`).
            unsafe {
                let now = _mm256_loadu_si256(title.as_ptr().add(at).cast());
                let old = _mm256_loadu_si256(held.as_ptr().add(at).cast());
                let block = !_mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(now, old))) as u8;
                if block != 0 {
                    _mm256_storeu_si256(held.as_mut_ptr().add(at).cast(), now);
                }
                differ |= u64::from(block) << (8 * k);
            }
        }
        while differ != 0 {
            let first = differ.trailing_zeros();
            let count = (differ >> first).trailing_ones();
            push(i + 4 * first as usize, 4 * count as usize);
            if first + count >= 64 {
                break;
            }
            differ &= u64::MAX << (first + count);
        }
        i += 256;
    }
    while i + 4 <= n {
        if title[i..i + 4] != held[i..i + 4] {
            held[i..i + 4].copy_from_slice(&title[i..i + 4]);
            push(i, 4);
        }
        i += 4;
    }
    runs
}

/// Whether the pages of [`Shadow::merge_under_writes`] are compared on several
/// threads (`VICTORY_UNDER_WIDE=0`: on the submitting one).
fn under_wide() -> bool {
    crate::toggled!("VICTORY_UNDER_WIDE")
}

/// What shaders wrote goes into title memory from `at` on: `title` is what
/// was read there, `merged` the same with their bytes put in. Only the
/// dwords that differ are written. The whole stretch from the first changed
/// byte to the last was: between the read and the write the title's own
/// threads, or data streamed in, may have written the bytes between (a heap
/// holds what shaders write beside what the CPU does), and those writes were
/// undone. Beside running title threads (the relay) that is a piece of
/// memory going back in time now and then: runs pool1, blame1 and seriess2
/// ended in the title decoding garbage.
///
/// shortcut: a piece with very many runs has them joined over small gaps,
/// where the old race is left.
fn put_changed(at: usize, title: &[u8], merged: &[u8]) -> usize {
    crate::watch::landing(at, title.len());
    if !exact_back() {
        crate::host::write_mapped(at as *mut u8, merged.as_ptr(), merged.len());
        return merged.len();
    }
    if crate::safecopy::on() {
        PUT[0].fetch_add(1, Ordering::Relaxed);
        PUT[2].fetch_add(merged.len() as u64, Ordering::Relaxed);
        let since = crate::watch::changes();
        // SAFETY: title memory; a page of it that is not there fails the
        // put, and the rest is put page by page.
        if unsafe { crate::safecopy::put_changed(at as *mut u8, title, merged) } {
            return merged.len();
        }
        let mut from = 0;
        while from < merged.len() {
            let n = (4096 - (at + from) % 4096).min(merged.len() - from);
            let (was, now) = (&title[from..from + n], &merged[from..from + n]);
            // SAFETY: as above.
            let put = || unsafe { crate::safecopy::put_changed((at + from) as *mut u8, was, now) };
            // A page that is away only while the runtime changes a mapping
            // beside it gets its bytes when that is done.
            if !put() && !crate::watch::again_after_change(since, put) {
                crate::watch::lost("what shaders wrote", at + from, n);
            }
            from += n;
        }
        return merged.len();
    }
    let mut runs = dword_runs(at, title, merged, 0);
    if runs.len() > 64 {
        runs = dword_runs(at, title, merged, 32);
        PUT[3].fetch_add(1, Ordering::Relaxed);
    }
    let mut written = 0;
    for &(from, n) in &runs {
        crate::host::write_mapped((at + from) as *mut u8, merged[from..].as_ptr(), n);
        written += n;
    }
    PUT[0].fetch_add(1, Ordering::Relaxed);
    PUT[1].fetch_add(runs.len() as u64, Ordering::Relaxed);
    PUT[2].fetch_add(written as u64, Ordering::Relaxed);
    written
}

/// For `crate::land`'s measurement: a piece as [`Shadow::card_merge_relay`]
/// lands it without `VICTORY_LAND`: `n` bytes at `now`, `held` what the CPU's
/// side held, both the caller's alone.
#[cfg(test)]
pub(crate) fn land_as_before(start: usize, now: usize, held: usize, n: usize, title: &mut Vec<u8>) {
    // SAFETY: the caller's.
    let (gpu, held) = unsafe { (std::slice::from_raw_parts(now as *const u8, n), std::slice::from_raw_parts_mut(held as *mut u8, n)) };
    let Some(first) = first_difference(gpu, held) else {
        return;
    };
    let last = last_difference(gpu, held).unwrap_or(first);
    let n = last + 1 - first;
    title.clear();
    title.resize(n, 0);
    assert!(crate::host::read_into((start + first) as *const u8, title));
    let was = title.clone();
    if merge_piece(&gpu[first..=last], &mut held[first..=last], title) {
        put_changed(start + first, &was, title);
    }
}

#[cfg(test)]
mod merge_tests {
    use super::{PAGE, PIECE, back_piece, changed_runs, dword_runs, put_changed, word_runs, word_runs_put};

    /// A piece put back takes the GPU's bytes where the copy changed and
    /// the title's everywhere else, reads and writes title memory only from
    /// the first change to the last, and its scratch holds that stretch and
    /// no more: not the 64 KiB per range it once was.
    #[test]
    fn a_piece_put_back_reads_only_its_stretch() {
        let old: Vec<u8> = (0..PIECE).map(|i| (i * 7 + i / 251) as u8).collect();
        // The title wrote 7 and 40,000 since the snapshot; the GPU wrote 5,
        // 9 and 40,000 (the GPU's byte wins where both wrote).
        let mut title_memory = old.clone();
        title_memory[7] ^= 0x11;
        title_memory[40_000] ^= 0x22;
        let mut host = old.clone();
        for at in [5, 9] {
            host[at] ^= 0x33;
        }
        let gpu = host.clone();
        let mut scratch = Vec::new();
        let (mut mask, mut runs) = (Vec::new(), Vec::new());
        let mut asked = None;
        let read = |first: usize, into: &mut [u8]| {
            asked = Some((first, into.len()));
            into.copy_from_slice(&title_memory[first..first + into.len()]);
            true
        };
        assert_eq!(back_piece(&mut host, &old, &mut scratch, &mut mask, &mut runs, read), Some((5, 5)));
        assert_eq!(asked, Some((5, 5)));
        let mut wanted = title_memory[5..10].to_vec();
        wanted[0] = gpu[5];
        wanted[4] = gpu[9];
        assert_eq!(scratch, wanted);
        assert_eq!(host[5..10], wanted);
        // Only the GPU's two bytes are written back (upstream #2009).
        assert_eq!(runs, [(0, 1), (4, 1)]);
        // The copy outside the stretch is left as it was.
        assert!(host[..5] == gpu[..5] && host[10..] == gpu[10..]);
        assert!(scratch.capacity() < PIECE / 2, "scratch of {} bytes for a stretch of 5", scratch.capacity());

        // Nothing differs: title memory is not read.
        let mut same = old.clone();
        assert_eq!(back_piece(&mut same, &old, &mut scratch, &mut mask, &mut runs, |_, _| unreachable!()), None);
        // Title memory not there: nothing to write, the copy unchanged.
        let mut host = gpu.clone();
        assert_eq!(back_piece(&mut host, &old, &mut scratch, &mut mask, &mut runs, |_, _| false), None);
        assert!(host == gpu);
        // The GPU wrote what the title holds already: nothing to write.
        let mut title_memory = old.clone();
        title_memory[5] = gpu[5];
        title_memory[9] = gpu[9];
        let mut host = gpu.clone();
        let read = |first: usize, into: &mut [u8]| {
            into.copy_from_slice(&title_memory[first..first + into.len()]);
            true
        };
        assert_eq!(back_piece(&mut host, &old, &mut scratch, &mut mask, &mut runs, read), None);
        // A whole piece changed: the scratch grows to it.
        let mut host: Vec<u8> = old.iter().map(|b| !b).collect();
        assert_eq!(back_piece(&mut host, &old, &mut scratch, &mut mask, &mut runs, |_, into| into.len() == PIECE), Some((0, PIECE)));
        assert_eq!(scratch.len(), PIECE);
    }

    /// A byte the shader and the title both changed while the GPU ran keeps
    /// the title's (the shader computed it from the copy's older data); a
    /// byte only the shader changed goes back, and only such bytes are in
    /// the runs to write (PalmVIDev e0b70476, upstream #2009).
    #[test]
    fn a_byte_both_changed_keeps_the_titles_and_only_gpu_bytes_are_written() {
        let old = vec![1u8, 2, 3, 4, 5, 6];
        let mut host = old.clone();
        host[1] = 20; // the GPU alone
        host[3] = 40; // both
        host[4] = 50; // the GPU alone
        let mut title_memory = old.clone();
        title_memory[3] = 44;
        title_memory[5] = 66; // the title alone
        let (mut scratch, mut mask, mut runs) = (Vec::new(), Vec::new(), Vec::new());
        let read = |first: usize, into: &mut [u8]| {
            into.copy_from_slice(&title_memory[first..first + into.len()]);
            true
        };
        assert_eq!(back_piece(&mut host, &old, &mut scratch, &mut mask, &mut runs, read), Some((1, 4)));
        assert_eq!(scratch, [20, 3, 44, 50], "the title's byte where both changed");
        assert_eq!(host[1..5], [20, 3, 44, 50], "the copy takes the result");
        assert_eq!(runs, [(0, 1), (3, 1)], "the GPU's bytes only");
    }


    /// What shaders wrote reaches a page that is away only while the runtime
    /// changes a mapping; a page that stays away loses it, and nothing else.
    #[test]
    fn a_put_waits_for_a_change_of_mapping() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        // SAFETY: a reservation of ours, nothing of it committed.
        let at = unsafe { VirtualAlloc(std::ptr::null(), 1 << 16, MEM_RESERVE, PAGE_NOACCESS) } as usize;
        assert_ne!(at, 0);
        put_changed(at, &[0; 64], &[3; 64]);
        let (began, wait) = std::sync::mpsc::channel();
        let change = std::thread::spawn(move || {
            let _changing = crate::watch::title_memory_remapping();
            began.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            // SAFETY: the reservation's first page.
            assert!(!unsafe { VirtualAlloc(at as _, 4096, MEM_COMMIT, PAGE_READWRITE) }.is_null());
        });
        wait.recv().unwrap();
        put_changed(at, &[0; 64], &[1; 64]);
        change.join().unwrap();
        // SAFETY: committed by now.
        assert_eq!(unsafe { std::slice::from_raw_parts(at as *const u8, 64) }, [1; 64]);
        // SAFETY: our reservation.
        unsafe { VirtualFree(at as _, 0, MEM_RELEASE) };
    }

    /// Whole dwords around every changed byte and no other, whatever the
    /// alignment; small gaps joined only when asked.
    #[test]
    fn dword_runs_hold_the_dwords_that_changed() {
        let title: Vec<u8> = (0..200u32).map(|i| (i * 7 + 3) as u8).collect();
        for at in [0x1000usize, 0x1001, 0x1002, 0x1003] {
            for changes in [vec![0], vec![199], vec![5, 6], vec![8, 12, 40, 41, 43, 120]] {
                let mut merged = title.clone();
                for &c in &changes {
                    merged[c] ^= 0x55;
                }
                let runs = dword_runs(at, &title, &merged, 0);
                let held: Vec<usize> = runs.iter().flat_map(|&(a, n)| a..a + n).collect();
                let mut expect: Vec<usize> = (0..200).filter(|i| changes.iter().any(|c| (at + c) / 4 == (at + i) / 4)).collect();
                expect.dedup();
                assert_eq!(held, expect, "{at:#x} {changes:?}");
                let joined = dword_runs(at, &title, &merged, 32);
                assert!(joined.len() <= runs.len());
                assert!(runs.iter().all(|r| joined.iter().any(|j| j.0 <= r.0 && r.0 + r.1 <= j.0 + j.1)));
            }
        }
        assert!(dword_runs(0, &title, &title, 0).is_empty());
    }

    /// The runs hold exactly the bytes that differ: putting them into the
    /// old bytes gives the new ones, and no run holds an equal byte.
    /// What looking at a page that did not change costs, against the look
    /// eight bytes at a time that it was (a frame has some 250 of them, on
    /// the submitting thread). Run with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn runs_of_equal_pages() {
        let (a, b) = (vec![7u8; 64 << 10], vec![7u8; 64 << 10]);
        let eights = || {
            let (now, was) = (std::hint::black_box(&a), std::hint::black_box(&b));
            let mut i = 0;
            while i + 8 <= now.len() && now[i..i + 8] == was[i..i + 8] {
                i += 8;
            }
            std::hint::black_box(i);
        };
        let best = |f: &dyn Fn()| {
            (0..500)
                .map(|_| {
                    let t = std::time::Instant::now();
                    f();
                    t.elapsed().as_secs_f64() * 1e6
                })
                .fold(f64::MAX, f64::min)
        };
        let runs = || drop(std::hint::black_box(changed_runs(std::hint::black_box(&a), std::hint::black_box(&b))));
        println!("64 KiB that are the same: {:.1} us by eights, {:.1} us now", best(&eights), best(&runs));
    }

    #[test]
    fn word_runs_put_finds_the_word_runs_and_puts_the_title_in() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..300 {
            let n = [PAGE, 4096, 256, 260, 4, 0, 1000][round % 7];
            let held: Vec<u8> = (0..n).map(|_| next() as u8).collect();
            let mut title = held.clone();
            // Sparse words, dense stretches, single bytes of words.
            let changes = (next() % 600) as usize;
            for _ in 0..changes.min(n) {
                let at = (next() as usize) % n.max(1);
                let len = [1, 3, 4, 40, 300][(next() % 5) as usize].min(n - at);
                for b in &mut title[at..at + len] {
                    *b = b.wrapping_add(1 + (next() % 255) as u8);
                }
            }
            let want = word_runs(0, &title, &held);
            let mut merged = held.clone();
            let runs = word_runs_put(0, &title, &mut merged);
            assert_eq!(runs, want, "round {round}");
            assert_eq!(merged, title, "round {round}");
            // At most this many runs of more than 256 bytes (the page's
            // copies of their own, `merge_page_under_writes`).
            assert!(runs.iter().filter(|r| r.1 > 256).count() <= n / 260 + 1, "round {round}");
        }
    }

    #[test]
    fn word_runs_are_the_dword_runs() {
        let mut seed = 7u32;
        let mut random = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 8
        };
        for round in 0..200 {
            let n = 4 * (random() as usize % 400);
            let was: Vec<u8> = (0..n).map(|_| random() as u8).collect();
            let mut now = was.clone();
            for _ in 0..random() % 200 {
                if n == 0 {
                    break;
                }
                let at = random() as usize % n;
                let len = (random() as usize % 24).min(n - at);
                for b in &mut now[at..at + len] {
                    *b = random() as u8;
                }
            }
            assert_eq!(word_runs(0x1000, &now, &was), dword_runs(0x1000, &now, &was, 0), "round {round}");
        }
    }

    #[test]
    fn changed_runs_are_exactly_the_bytes_that_differ() {
        let was: Vec<u8> = (0..300u32).map(|i| (i * 13 + 5) as u8).collect();
        for changes in [vec![], vec![0], vec![299], vec![7, 8, 9], vec![7, 9], vec![15, 16, 17, 23, 24, 64, 65, 66, 67, 68, 69, 70, 71, 72, 298, 299]] {
            let mut now = was.clone();
            for &at in &changes {
                now[at] ^= 0x41;
            }
            let runs = changed_runs(&now, &was);
            let mut put = was.clone();
            let mut held = Vec::new();
            for &(at, n) in &runs {
                assert!(n > 0);
                put[at..at + n].copy_from_slice(&now[at..at + n]);
                held.extend(at..at + n);
            }
            assert_eq!(put, now, "{changes:?}");
            assert_eq!(held, changes, "{changes:?}");
            // Runs do not touch: two that did would be one.
            assert!(runs.windows(2).all(|w| w[0].0 + w[0].1 < w[1].0), "{changes:?}");
        }
        assert!(changed_runs(&[], &[]).is_empty());
    }
}

#[cfg(test)]
mod fine_tests {
    use super::{FINE_GAP, FINE_RUNS, FINE_STEP, PAGE, fine_runs};

    /// `was` with the bytes at `changes` made other ones.
    fn changed(was: &[u8], changes: &[usize]) -> Vec<u8> {
        let mut now = was.to_vec();
        for &at in changes {
            now[at] ^= 0x41;
        }
        now
    }

    #[test]
    fn fine_runs_are_the_steps_that_differ() {
        const S: usize = FINE_STEP;
        let was: Vec<u8> = (0..PAGE as u32).map(|i| (i * 13 + 5) as u8).collect();
        let runs = |changes: &[usize]| fine_runs(&changed(&was, changes), &was);
        assert_eq!(runs(&[]), Some(vec![]));
        assert_eq!(runs(&[S + 44]), Some(vec![(S, S)]));
        assert_eq!(runs(&[PAGE - 1]), Some(vec![(PAGE - S, S)]));
        // One equal step between two that differ: one run. Two: two runs.
        assert_eq!(runs(&[0, 2 * S + 7]), Some(vec![(0, 3 * S)]));
        assert_eq!(runs(&[S - 1, 3 * S]), Some(vec![(0, S), (3 * S, S)]));
        // A part of a page that ends within a step.
        let n = 5 * S + 100;
        assert_eq!(fine_runs(&changed(&was[..n], &[n - 1]), &was[..n]), Some(vec![(5 * S, 100)]));
        // As many as go up apiece.
        let apart: Vec<usize> = (0..FINE_RUNS).map(|i| i * 2 * FINE_GAP).collect();
        assert_eq!(runs(&apart), Some(apart.iter().map(|&at| (at, S)).collect()));
        // One more, near one another: joined.
        let near: Vec<usize> = (0..=FINE_RUNS).map(|i| i * 4 * S).collect();
        assert_eq!(runs(&near), Some(vec![(0, FINE_RUNS * 4 * S + S)]));
        // More, far from one another: the whole goes.
        let far: Vec<usize> = (0..FINE_RUNS + 4).map(|i| i * (FINE_GAP + 4 * S)).collect();
        assert!(far[far.len() - 1] < PAGE);
        assert_eq!(runs(&far), None);
        // Of a part of a page, its share: of an eighth one run.
        let n = PAGE / FINE_RUNS;
        assert_eq!(fine_runs(&changed(&was[..n], &[0, 8 * S]), &was[..n]), Some(vec![(0, 9 * S)]));
        assert_eq!(fine_runs(&changed(&was[..n], &[0, n - 1]), &was[..n]), None);
        assert_eq!(fine_runs(&changed(&was[..2 * n], &[0, n - 1]), &was[..2 * n]), Some(vec![(0, S), (n - S, S)]));
        // So it does where most of it differs.
        let most: Vec<usize> = (0..PAGE / FINE_GAP).map(|i| i * FINE_GAP).collect();
        assert_eq!(runs(&most), None);
        assert_eq!(runs(&(0..PAGE).step_by(S).collect::<Vec<_>>()), None);
        assert_eq!(fine_runs(&changed(&was[..100], &[3]), &was[..100]), None);
        assert_eq!(fine_runs(&[], &[]), Some(vec![]));
    }

    #[test]
    fn fine_runs_hold_every_byte_that_differs() {
        let mut seed = 0x1357_9BDF_0246_8ACEu64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize
        };
        for round in 0..400 {
            let n = if round % 3 == 0 { PAGE } else { 1 + random() % PAGE };
            let was: Vec<u8> = (0..n).map(|_| random() as u8).collect();
            let mut now = was.clone();
            for _ in 0..random() % 12 {
                let at = random() % n;
                let len = (random() % 700).min(n - at);
                for b in &mut now[at..at + len] {
                    *b = random() as u8;
                }
            }
            let Some(runs) = fine_runs(&now, &was) else {
                continue;
            };
            assert!(runs.len() <= (n * FINE_RUNS / PAGE).clamp(1, FINE_RUNS), "round {round}");
            let mut put = was.clone();
            for &(at, len) in &runs {
                assert!(len > 0 && at % FINE_STEP == 0 && (at + len == n || (at + len) % FINE_STEP == 0), "round {round}");
                put[at..at + len].copy_from_slice(&now[at..at + len]);
            }
            assert!(put == now, "round {round}");
            // In order, and more than a step apart.
            assert!(runs.windows(2).all(|w| w[0].0 + w[0].1 + FINE_STEP < w[1].0), "round {round}");
        }
    }
}

/// Host copies alive (also those only a list, a descriptor pass or a
/// snapshot still holds) and the bytes of title memory they copy.
static LIVE: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

impl Drop for Shadow {
    fn drop(&mut self) {
        if self.place.is_some() {
            // Never counted with the copies (`Shadow::placed`).
            crate::inplace::gone(self.window, self.start, self.len);
            return;
        }
        LIVE[0].fetch_sub(1, Ordering::Relaxed);
        LIVE[1].fetch_sub(self.len, Ordering::Relaxed);
        if crate::census::on() {
            let owned = self.card_owned.get_mut().unwrap_or_else(|e| e.into_inner());
            for (from, to) in owned.iter() {
                crate::census::forget(from, to);
            }
        }
        if self.kept.get_mut().unwrap_or_else(|e| e.into_inner()).1 {
            KEPT_BYTES.fetch_sub(self.len, Ordering::Relaxed);
        }
        let window = self.window;
        if self.mapped {
            WINDOW_MAPPED_BYTES.fetch_sub(self.len, Ordering::Relaxed);
        }
        if let Some(card) = &mut self.card {
            if window {
                WINDOW_CARD_BYTES.fetch_sub(card.size, Ordering::Relaxed);
            } else {
                CARD_BYTES[0].fetch_sub(card.size, Ordering::Relaxed);
            }
            if card.before.get_mut().unwrap_or_else(|e| e.into_inner()).is_some() {
                CARD_BYTES[1].fetch_sub(card_hash_bytes(card.size), Ordering::Relaxed);
            }
        }
    }
}

/// Whether a copy's snapshot is kept from one submission to the next and
/// only the pieces that changed in between are taken again
/// (`VICTORY_KEEP_SNAPSHOTS=1`; off by default).
///
/// A snapshot is the copy's bytes before a submission, to find what its
/// shaders wrote. Taken anew for every submission it is 1,050 MB of copying
/// a frame (72-86 ms in gameplay, runs 61 and 62) for buffers of which
/// 100 MB changed. Kept, a piece of it is taken again only after something
/// changed the copy there: a refresh from title memory ([`Shadow::copy`]),
/// shader writes found after a submission, or the bytes put back then
/// ([`Shadow::copy_back`]).
///
/// What it assumes, and why it is not on by default: that nothing else
/// writes a copy. A shader that writes a buffer through a view we did not
/// declare as written (we declare the unordered-access views of shaders
/// that can store) changes the copy unseen; with a fresh snapshot that
/// write is simply never put back, with a kept one it would be taken for a
/// write of a later submission and put back then, over whatever the title
/// wrote there since.
fn keeps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_KEEP_SNAPSHOTS").is_some_and(|v| v == "1"))
}

/// Bytes of the snapshots kept, and the most that may be.
static KEPT_BYTES: AtomicU64 = AtomicU64::new(0);
/// `VICTORY_KEEP_SNAPSHOTS_MB`, 256 unless set (it was 768: run 80, with
/// kept snapshots beside copies in the card's memory, ran the PC out of
/// memory in 27 s; kept snapshots are the PC's memory, all of it resident).
fn kept_most() -> u64 {
    static MOST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| {
        std::env::var("VICTORY_KEEP_SNAPSHOTS_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(256) << 20
    })
}

/// The 64 KiB pieces, cut at multiples of 64 KiB of title memory, that
/// hold offsets `[from, to)` of a copy of memory from `start` on
/// (`from < to`); piece 0 holds offset 0.
fn pieces_of(start: usize, from: usize, to: usize) -> std::ops::Range<usize> {
    let first = start / PIECE;
    (start + from) / PIECE - first..(start + to - 1) / PIECE - first + 1
}

/// The offsets that piece `piece` holds of a copy of `len` bytes of memory
/// from `start` on.
fn piece_at(start: usize, len: usize, piece: usize) -> (usize, usize) {
    let first = start / PIECE;
    let lo = ((first + piece) * PIECE).saturating_sub(start);
    let hi = ((first + piece + 1) * PIECE - start).min(len);
    (lo, hi)
}

#[cfg(test)]
mod piece_tests {
    use super::{PIECE, piece_at, pieces_of};

    /// The pieces cover a copy without gaps, each cut where the compare
    /// cuts (at multiples of 64 KiB of title memory).
    #[test]
    fn pieces_cover_the_copy_as_the_compare_cuts_it() {
        for start in [0usize, 1, 4096, PIECE - 1, PIECE, PIECE + 77, 5 * PIECE + 12345] {
            for len in [1usize, 100, PIECE - 1, PIECE, PIECE + 1, 3 * PIECE + 500] {
                let count = pieces_of(start, 0, len).end;
                let mut at = 0;
                for piece in 0..count {
                    let (lo, hi) = piece_at(start, len, piece);
                    assert_eq!(lo, at, "{start} {len} {piece}");
                    // As `Shadow::differing` cuts: to the next multiple.
                    let n = (PIECE - (start + at) % PIECE).min(len - at);
                    assert_eq!(hi, at + n, "{start} {len} {piece}");
                    assert_eq!(pieces_of(start, lo, hi), piece..piece + 1);
                    assert_eq!(pieces_of(start, hi - 1, hi), piece..piece + 1);
                    at = hi;
                }
                assert_eq!(at, len, "{start} {len}");
                assert_eq!(pieces_of(start, 0, len), 0..count);
            }
        }
    }
}

/// The pages of `[a, e)` (title addresses, `a < e`) that a copy whose
/// first page is `base` must take from title memory before it holds the
/// title's bytes: those it never took (`copied` 0), whether or not the
/// title wrote them since tracking began, and those `written` (as
/// `crate::watch::writes` gives it, by page in order) shows written after
/// the copy took them. As [`Shadow::copy_stale`] decides it.
///
/// [`Shadow::stale_under_writes`] and [`Shadow::merge_under_writes`] looked
/// at `written` alone, so a page of a range shaders may be writing that the
/// copy never took, and the title had not written lately, was neither
/// merged nor a reason to settle; the refresh leaves such ranges alone, and
/// shaders read zeros there (fxceless/victory-fork#206: missing geometry
/// with `VICTORY_LATE_WAIT`/`VICTORY_RELAY`).
fn stale_pages_in(base: usize, copied: &[u64], a: usize, e: usize, written: &[(usize, u64)]) -> Vec<usize> {
    (a / PAGE..e.div_ceil(PAGE))
        .filter(|&page| page >= base)
        .filter(|&page| match copied.get(page - base) {
            None => false,
            Some(0) => true,
            Some(&at) => written
                .binary_search_by_key(&page, |&(p, _)| p)
                .is_ok_and(|i| written[i].1 > at),
        })
        .collect()
}

/// `runs` (from, to, whether the copy held it before), cut in those of pages
/// held before (`pages`: page number and asking, in order) to the parts of
/// each page that were written since (`parts`: a bit for each 4 KiB).
fn by_parts(runs: Vec<(usize, usize, bool)>, pages: &[(usize, u64)], parts: &[u16]) -> Vec<(usize, usize, bool)> {
    const PART: usize = PAGE / 16;
    if parts.iter().all(|&p| p == u16::MAX) {
        return runs;
    }
    let mut out: Vec<(usize, usize, bool)> = Vec::with_capacity(runs.len() + pages.len());
    let mut pages = pages.iter().zip(parts).peekable();
    for (from, to, known) in runs {
        if !known {
            out.push((from, to, known));
            continue;
        }
        while let Some((&(page, _), &parts)) = pages.next_if(|((page, _), _)| page * PAGE < to) {
            for k in (0..16).filter(|k| parts >> k & 1 != 0) {
                let (a, b) = ((page * PAGE + k * PART).max(from), (page * PAGE + (k + 1) * PART).min(to));
                if a >= b {
                    continue;
                }
                match out.last_mut() {
                    Some((_, end, true)) if *end == a => *end = b,
                    _ => out.push((a, b, true)),
                }
            }
        }
    }
    out
}

// Test only: the pages a walk hands `parts_written` — `again_at`, the pages
// taken before and copied again ([`RecordedAgain`]).
#[cfg(test)]
thread_local! {
    static AGAIN_IN_TEST: std::cell::RefCell<Option<Vec<usize>>> = const { std::cell::RefCell::new(None) };
}

/// Test only: the pages of the `again_at` a walk on this thread hands
/// `parts_written`, recorded until the guard is dropped — the set `by_parts`
/// cuts a run to, not one read back off the runs it returns
/// (`docs/knowledge-base/t021-dirty-index-decision.md` 7.3: only what was
/// copied is cut by parts).
#[cfg(test)]
struct RecordedAgain(());

#[cfg(test)]
impl RecordedAgain {
    /// The pages recorded since this was armed, in the order walked.
    fn pages(&self) -> Vec<usize> {
        AGAIN_IN_TEST.with(|again| again.borrow().clone().unwrap_or_default())
    }
}

#[cfg(test)]
impl Drop for RecordedAgain {
    fn drop(&mut self) {
        AGAIN_IN_TEST.with(|again| *again.borrow_mut() = None);
    }
}

/// Test only: [`RecordedAgain`] armed, its pages cleared.
#[cfg(test)]
fn recorded_again() -> RecordedAgain {
    AGAIN_IN_TEST.with(|again| *again.borrow_mut() = Some(Vec::new()));
    RecordedAgain(())
}

/// (Tests only) The pages of an `again_at` about to be handed to
/// [`crate::watch::parts_written`], while [`RecordedAgain`] is armed.
#[cfg(test)]
fn again_recorded(again_at: &[(usize, u64)]) {
    AGAIN_IN_TEST.with(|again| {
        if let Some(pages) = again.borrow_mut().as_mut() {
            pages.extend(again_at.iter().map(|&(page, _)| page));
        }
    });
}

/// The 64 KiB blocks `runs` copy (from [`by_parts`]): a block counted once
/// however many pieces of it the runs are cut into, and none for a run with no
/// bytes. What the per-range line calls blocks copied.
#[cfg(any(test, feature = "diagnostics"))]
fn blocks_in(runs: &[(usize, usize, bool)]) -> u64 {
    let mut blocks = 0u64;
    // The page after the last one counted: the runs lie apart and in order,
    // so only a page a piece of the run before it already covered can repeat.
    let mut after = 0usize;
    for &(from, to, _) in runs {
        if to <= from {
            continue;
        }
        let (first, last) = (from / PAGE, (to - 1) / PAGE);
        let first = first.max(after);
        if first <= last {
            blocks += (last - first + 1) as u64;
            after = last + 1;
        }
    }
    blocks
}

#[cfg(test)]
mod blocks_in_tests {
    use super::{PAGE, blocks_in};

    #[test]
    fn pieces_of_one_block_count_once_and_neighbouring_blocks_do_not_merge() {
        const PART: usize = 4096;
        assert_eq!(blocks_in(&[]), 0);
        assert_eq!(blocks_in(&[(0, 0, true), (PART, PART, true)]), 0);
        assert_eq!(
            blocks_in(&[(0, PART, true), (PART, 2 * PART, true), (2 * PART, 3 * PART, true)]),
            1,
            "three pieces of one block are one copied block"
        );
        assert_eq!(
            blocks_in(&[(0, PART, true), (PAGE, PAGE + PART, true), (PAGE + PART, PAGE + 2 * PART, true)]),
            2,
            "a piece in the next block adds exactly one"
        );
        assert_eq!(blocks_in(&[(0, PAGE, true), (PAGE, 2 * PAGE, true)]), 2);
    }
}

#[cfg(test)]
mod landing_tests {
    use super::{KERNEL_PAGE, Shadow};

    /// A page that only a landing wrote is not sent up again; one the title
    /// wrote too is, and so is every page no landing was noted in.
    #[test]
    fn what_a_landing_wrote_is_not_sent_up_again() {
        const PAGES: usize = 6;
        let room = vec![7u8; (PAGES + 1) * KERNEL_PAGE];
        let title = room.as_ptr() as usize;
        let title = title.next_multiple_of(KERNEL_PAGE);
        let mut side = vec![7u8; PAGES * KERNEL_PAGE];
        let copy = Shadow::unbacked(title as u64, side.as_mut_ptr(), side.len() as u64, true);
        let write = |page: usize| {
            // SAFETY: in `room`.
            unsafe { ((title + page * KERNEL_PAGE + 9) as *mut u8).write_volatile(8) }
        };
        let page = |from: usize, to: usize| (title + from * KERNEL_PAGE, title + to * KERNEL_PAGE);
        copy.note_landing(KERNEL_PAGE, 4 * KERNEL_PAGE);
        // Page 2: the title's too.
        write(2);
        let (from, to) = page(0, 6);
        copy.take_landed(from, to);
        let mut dirty = copy.take_dirty();
        dirty.sort_unstable();
        let part = |a: usize, b: usize| (a * KERNEL_PAGE, b * KERNEL_PAGE);
        assert_eq!(super::joined(dirty), [part(0, 1), part(2, 3), part(4, 6)]);
        assert_eq!(side[2 * KERNEL_PAGE + 9], 8);
        // Looked at: from here on as any other.
        let (from, to) = page(1, 2);
        copy.take_landed(from, to);
        assert_eq!(copy.take_dirty(), [part(1, 2)]);
        // In part: looked at again when the rest is.
        copy.note_landing(3 * KERNEL_PAGE, 3 * KERNEL_PAGE + 1);
        let (from, to) = page(3, 4);
        copy.take_landed(from, from + 100);
        copy.take_landed(from, to);
        assert_eq!(copy.take_dirty(), []);
        drop(room);
    }
}

#[cfg(test)]
mod parts_tests {
    use super::{PAGE, by_parts};

    #[test]
    fn runs_are_cut_to_the_parts_written() {
        const P: usize = PAGE / 16;
        let at = |page: usize, part: usize| page * PAGE + part * P;
        // Pages 10 and 11 again (from the middle of 10's part 1 on), 12
        // never taken, 14 again.
        let runs = vec![
            (at(10, 1) + 100, at(12, 0), true),
            (at(12, 0), at(13, 0), false),
            (at(14, 0), at(14, 9) + 7, true),
        ];
        let pages = [(10, 5), (11, 5), (14, 6)];
        assert_eq!(by_parts(runs.clone(), &pages, &[u16::MAX; 3]), runs);
        assert_eq!(
            by_parts(runs, &pages, &[0b1000_0000_0000_0011, 0b11, 0b10_0000_0000]),
            [
                (at(10, 1) + 100, at(10, 2), true),
                (at(10, 15), at(11, 2), true),
                (at(12, 0), at(13, 0), false),
                (at(14, 9), at(14, 9) + 7, true),
            ]
        );
    }
}

#[cfg(test)]
mod stale_tests {
    use super::*;

    #[test]
    fn pages_never_taken_are_stale_written_or_not() {
        let base = 0x100;
        let copied = [5, 0, 5, 5];
        let at = |page: usize| page * PAGE;
        // Page 0x101 was never taken; page 0x102 was written after it was
        // taken, page 0x103 before.
        let written = [(0x102, 6), (0x103, 4)];
        assert_eq!(stale_pages_in(base, &copied, at(0x100), at(0x104), &written), [0x101, 0x102]);
        // Part of a page counts as the page; pages outside the copy do not.
        assert_eq!(stale_pages_in(base, &copied, at(0x101) + 8, at(0x101) + 16, &[]), [0x101]);
        assert!(stale_pages_in(base, &copied, at(0x104), at(0x106), &[(0x104, 9)]).is_empty());
    }
}

/// Copies of windows outside buffers let go since the start, and their
/// bytes.
static LET_GO: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// For the memory line: the windows let go since the start and their
/// bytes, and of the bytes of the windows alive, how many lie between the
/// lowest and the highest address ever asked for in each.
#[cfg(any(test, feature = "diagnostics"))]
pub(crate) fn windows() -> [u64; 3] {
    let asked: u64 = {
        let loose = LOOSE.write().unwrap_or_else(|e| e.into_inner());
        loose
            .values()
            .map(|s| {
                let low = s.asked[0].load(Ordering::Relaxed);
                let high = s.asked[1].load(Ordering::Relaxed);
                high.saturating_sub(low)
            })
            .sum()
    };
    [LET_GO[0].load(Ordering::Relaxed), LET_GO[1].load(Ordering::Relaxed), asked]
}

/// For the memory line, of the windows alive: the bytes of their pages
/// ever copied from title memory (the rest of each window is memory the
/// host zeroed and nothing read: what a window made no bigger than what is
/// read would not hold); the windows a descriptor slot shows and their
/// bytes (they stay until the title writes the slot again); the windows a
/// list or a pass over the heap holds and their bytes; the windows asked
/// for without a length (root views, which keep the 4 MiB grid) and their
/// bytes; and the window grid in bytes ([`window`]).
#[cfg(feature = "diagnostics")]
pub(crate) fn window_use() -> [u64; 8] {
    let mut out = [0u64; 8];
    let loose = LOOSE.write().unwrap_or_else(|e| e.into_inner());
    for s in loose.values() {
        let copied = s.copied.lock().unwrap_or_else(|e| e.into_inner());
        let pages = copied.pages.iter().filter(|&&at| at != 0).count() as u64;
        out[0] += (pages * PAGE as u64).min(s.len);
        if crate::host::references(&s.buffer) > 1 {
            out[1] += 1;
            out[2] += s.len;
        }
        if Arc::strong_count(s) > 1 {
            out[3] += 1;
            out[4] += s.len;
        }
        if s.unsized_asks.load(Ordering::Relaxed) > 0 {
            out[5] += 1;
            out[6] += s.len;
        }
    }
    out[7] = window();
    out
}

/// Optional byte cap for loose title-window copies, in MiB. Unset or `0`
/// keeps today's sweep. A positive value caps the copies only in the Watch
/// and High RAM bands; Calm is unchanged.
fn window_budget() -> Option<u64> {
    static MB: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *MB.get_or_init(|| {
        std::env::var("VICTORY_WINDOW_BUDGET_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&v| v > 0)
            .map(|v| v.saturating_mul(1 << 20))
    })
}

/// Oldest eligible copies to remove until their unique bytes fit `keep`.
/// Entries are `(last-used moment, bytes, unique copy identity)`, already
/// sorted oldest first; one copy standing under several keys counts once.
fn window_victims(entries: &[(u64, u64, usize)], keep: u64) -> Vec<usize> {
    let mut left = 0u64;
    let mut seen = std::collections::HashSet::new();
    for &(_, bytes, id) in entries {
        if seen.insert(id) {
            left = left.saturating_add(bytes);
        }
    }
    let mut out = Vec::new();
    for (i, &(_, bytes, id)) in entries.iter().enumerate() {
        if left <= keep {
            break;
        }
        if seen.remove(&id) {
            left = left.saturating_sub(bytes);
            out.push(i);
        }
    }
    out
}

/// Kept between sweeps so one sample near a watermark does not toggle the
/// policy on the next submission.
static WINDOW_BAND: std::sync::Mutex<crate::host::RamBand> =
    std::sync::Mutex::new(crate::host::RamBand::Calm);

/// Lets go of the copies of windows outside buffers that nothing names any
/// more. They were never freed, and the world's streaming keeps asking for
/// new ones: 648 windows (2.8 GB) when the cutscene began, 974 (4.3 GB)
/// eight minutes later (run 24). A window goes when
/// - only the table of windows holds its copy: no list not yet reset reads
///   or writes it, no pass over the heap keeps its range, no submission is
///   comparing it;
/// - only the copy holds its host buffer: no descriptor slot views it (a
///   slot keeps the buffer it views, `HostHeap::kept`), so no draw can read
///   it through a slot made earlier;
/// - nothing asked for it for `IDLE_MS` and `IDLE_FRAMES` frames.
///
/// The next read of that memory makes a new copy and copies the window
/// again. Called before a submission starts, by the thread that submits.
pub(crate) fn let_go_idle() {
    const IDLE_FRAMES: u64 = 4;
    let budget = window_budget();
    let mut idle_ms = crate::host::ram_idle_ms(crate::host::available_physical_ram());
    let mut keep = u64::MAX;
    if let Some(bytes) = budget
        && let Some((working, private, free, commit, total, limit)) = crate::host::ram_sample()
    {
        let mut band = WINDOW_BAND.lock().unwrap_or_else(|e| e.into_inner());
        *band = crate::host::ram_band(*band, working, private, free, commit, total, limit);
        match *band {
            crate::host::RamBand::Calm => {}
            crate::host::RamBand::Watch => {
                idle_ms = idle_ms.min(10_000);
                keep = bytes;
            }
            crate::host::RamBand::High => {
                idle_ms = idle_ms.min(2_000);
                keep = bytes / 2;
            }
        }
    }
    let gone: Vec<Arc<Shadow>> = {
        // Held from the look to the removal: `loose` hands a copy out
        // under the same lock, so none is handed out in between.
        let mut map = LOOSE.write().unwrap_or_else(|e| e.into_inner());
        if map.is_empty() {
            return;
        }
        let mut eligible: Vec<(u64, (u64, u64), usize, u64)> = map
            .iter()
            .filter(|(_, s)| {
                Arc::strong_count(s) == 1
                    && crate::host::long_ago(s.used.load(Ordering::Relaxed), idle_ms, IDLE_FRAMES)
                    && crate::host::references(&s.buffer) == 1
            })
            .map(|(&key, s)| {
                (s.used.load(Ordering::Relaxed), key, Arc::as_ptr(s) as usize, s.len)
            })
            .collect();
        eligible.sort_unstable_by_key(|&(used, _, _, _)| used);
        let victims = if keep == u64::MAX {
            (0..eligible.len()).collect()
        } else {
            let entries: Vec<(u64, u64, usize)> = eligible
                .iter()
                .map(|&(used, _, id, len)| (used, len, id))
                .collect();
            window_victims(&entries, keep)
        };
        victims.into_iter().filter_map(|i| map.remove(&eligible[i].1)).collect()
    };
    if !gone.is_empty() {
        let (went, bytes) = (gone.len(), gone.iter().map(|s| s.len).sum::<u64>());
        crate::host::trail(|| {
            format!("sweep: {went} host copies of windows of title memory let go ({} KiB), held by no list and no slot", bytes >> 10)
        });
    }
    for shadow in gone {
        LET_GO[0].fetch_add(1, Ordering::Relaxed);
        LET_GO[1].fetch_add(shadow.len, Ordering::Relaxed);
        // Nothing runs now and nothing names it: freed at once unless a
        // submission is running after all.
        crate::host::retire(shadow);
    }
}

/// For the memory line: host copies alive and their bytes, of them the
/// windows of memory outside buffers and their bytes, and the snapshot
/// buffers kept for reuse and the bytes they reserve.
#[cfg(any(test, feature = "diagnostics"))]
pub(crate) fn memory() -> [u64; 6] {
    let (windows, window_bytes) = {
        let loose = LOOSE.write().unwrap_or_else(|e| e.into_inner());
        // Each copy once: a window may stand under several keys.
        let mut seen = std::collections::HashSet::new();
        let bytes: u64 = loose
            .values()
            .filter(|s| seen.insert(Arc::as_ptr(s) as usize))
            .map(|s| s.len)
            .sum();
        (seen.len() as u64, bytes)
    };
    let (kept, kept_bytes) = {
        let pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        (pool.len() as u64, pool.iter().map(|v| v.capacity() as u64).sum::<u64>())
    };
    [
        LIVE[0].load(Ordering::Relaxed),
        LIVE[1].load(Ordering::Relaxed),
        windows,
        window_bytes,
        kept,
        kept_bytes,
    ]
}

// SAFETY: D3D12 resources are free-threaded; `data` is a persistent mapping
// written only on the submitting thread.
unsafe impl Send for Shadow {}
// SAFETY: as above.
unsafe impl Sync for Shadow {}

thread_local! {
    /// The copy whose page notes (`copied`) this thread holds, by
    /// [`Shadow::id`] (0: none): what says a refresh of the same copy has come
    /// back to the lock on the thread that holds it, which waits for ever. The
    /// page notes are taken one copy at a time ([`Pages`]).
    static PAGES_MINE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

thread_local! {
    /// The last span the journal's summaries were asked about and said **not**
    /// untouched — by copy, by the copy's count of takes, and the span — so
    /// the span is asked once, not once by `nothing_new` and again by
    /// `update` right after it (`VICTORY_REFRESH_EPOCH=1`). `took` changing,
    /// or the copy taking the span again, is a new answer's chance; a stale
    /// entry can only say "not clean" where clean was possible, which costs
    /// the walk it would have made anyway, never a stale copy.
    static DIRTY_AT: std::cell::Cell<(u64, u64, usize, usize)> = const { std::cell::Cell::new((0, 0, 0, 0)) };
}

/// Whether the journal's summaries have already been asked about this span,
/// of this copy as of its `took` count, and said "not untouched" ([`DIRTY_AT`]).
fn dirty_known(id: u64, took: u64, from: usize, to: usize) -> bool {
    DIRTY_AT.with(|d| {
        let d = d.get();
        d.0 == id && d.1 == took && d.2 == from && d.3 == to
    })
}

/// [`dirty_known`]'s record (a stale entry can only cost the walk it would
/// have made anyway).
fn dirty_remember(id: u64, took: u64, from: usize, to: usize) {
    let _ = DIRTY_AT.try_with(|d| d.set((id, took, from, to)));
}

/// Whether a refresh's asks are answered without the copies' notes lock where
/// the journal's summaries can answer: the pending hint and the mirrored
/// range notes (`VICTORY_QUICK_ASK=0`: both locks, as before). The copy the
/// answers lead to is the same either way: the mirror is only ever a lower
/// bound of what the notes hold, so an ask it cannot answer is walked.
fn quick_ask() -> bool {
    crate::toggled!("VICTORY_QUICK_ASK")
}

/// Whether copies whose title memory is gone are left out of the asks
/// (`VICTORY_DEAD_COPIES=0`: asked about as before).
fn dead_copies() -> bool {
    crate::toggled!("VICTORY_DEAD_COPIES")
}

/// The copy whose page notes this thread holds now (0: none).
fn pages_mine() -> u64 {
    PAGES_MINE.try_with(std::cell::Cell::get).unwrap_or(0)
}

/// [`Shadow::copied`], held, and the thread's [`PAGES_MINE`] told while it is:
/// dropped with it.
struct Pages<'a>(std::sync::MutexGuard<'a, CopyNotes>, u64);

impl<'a> Pages<'a> {
    /// `g`, the page notes of the copy `id`, and the thread told it holds
    /// them; what it held before is put back when this is dropped.
    fn new(g: std::sync::MutexGuard<'a, CopyNotes>, id: u64) -> Pages<'a> {
        let out = pages_mine();
        let _ = PAGES_MINE.try_with(|mine| mine.set(id));
        Pages(g, out)
    }
}

impl std::ops::Deref for Pages<'_> {
    type Target = CopyNotes;
    fn deref(&self) -> &CopyNotes {
        &self.0
    }
}

impl std::ops::DerefMut for Pages<'_> {
    fn deref_mut(&mut self) -> &mut CopyNotes {
        &mut self.0
    }
}

impl Drop for Pages<'_> {
    fn drop(&mut self) {
        let _ = PAGES_MINE.try_with(|mine| mine.set(self.1));
    }
}

impl Shadow {
    /// The host GPU address of a title address inside the buffer.
    pub(crate) fn gpu(&self, address: u64) -> u64 {
        self.gpu + (address - self.start)
    }

    /// The title memory the copy is of: its start and length.
    pub(crate) fn span(&self) -> (u64, u64) {
        (self.start, self.len)
    }

    /// The offset of a title address in the copy, if it lies in it.
    pub(crate) fn offset_in(&self, address: u64) -> Option<u64> {
        address.checked_sub(self.start).filter(|&at| at < self.len)
    }

    /// Bytes from a title address to the buffer's end.
    pub(crate) fn left(&self, address: u64) -> u64 {
        (self.start + self.len).saturating_sub(address)
    }

    /// Whether the memory behind the copy turned out not to be write-watched:
    /// every refresh then copies its whole range.
    pub(crate) fn unwatched(&self) -> bool {
        self.watched.load(Ordering::Relaxed) == NOT_WATCHED
    }

    /// Whether the memory behind the copy is write-watched, by the kernel
    /// or the guards, as of its last refresh (not before the first).
    pub(crate) fn watched_known(&self) -> bool {
        matches!(self.watched.load(Ordering::Relaxed), 1 | GUARDED)
    }

    /// Whether a submission asks the kernel about the copy's ranges ahead:
    /// not of memory that is not watched, nor of view memory, which the
    /// kernel would refuse (and with it the ranges asked about together).
    pub(crate) fn asked_ahead(&self) -> bool {
        let watched = self.watched.load(Ordering::Relaxed);
        watched != NOT_WATCHED && (watched != GUARDED || !crate::watch::light())
    }

    /// The copy's own number (see the field).
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// Whether the title's memory behind the copy is gone (the buffer it
    /// copies was released, or the in-place window there was let go). What
    /// is in the copy is all there is then: a refresh would copy from
    /// memory the title no longer owns, and zeros from a freed range were
    /// put over bytes the card is reading. Said of the copies that are not
    /// in place: an in-place window is its title memory.
    pub(crate) fn is_dead(&self) -> bool {
        dead_copies() && self.dead.load(Ordering::Acquire)
    }

    /// The title's memory behind the copy went ([`Shadow::is_dead`]): said
    /// where the tables let the copy go. The copy itself lives on, in the
    /// lists and slots that hold it.
    pub(crate) fn mark_dead(&self) {
        self.dead.store(true, Ordering::Release);
    }

    /// Whether the copy holds no range a shader may be writing now: the
    /// hint read (an atomic) instead of the lock, when `VICTORY_QUICK_ASK`
    /// is on. A hint of none is what the lock would have said to an ask
    /// made at the same moment: a range declared after it is one a refresh
    /// that took the lock would have missed just the same.
    fn no_pending(&self) -> bool {
        quick_ask() && self.pending_count.load(Ordering::Acquire) == 0
    }

    /// `pending` with the hint kept: the lock is held by the caller.
    fn held(&self, pending: &[(usize, usize)]) {
        self.pending_count.store(pending.len() as u64, Ordering::Release);
    }

    /// The copy's declared set changed (`pending`, under its lock): bumped here
    /// and not for a declaration of a range the set already holds, because the
    /// title declares the same ranges thousands of times a frame and an epoch
    /// that moved with each would refuse every claim there is
    /// (`t003-refresh-readiness.md` §10, R2).
    fn declared_set_changed(&self) {
        self.pending_epoch.fetch_add(1, Ordering::Release);
    }

    /// The generation of the copy's declared set. A plan records it, and a
    /// point of use refuses the plan's claim of the copy when it has moved since
    /// — and re-checks it at every later use, because a `copy_back_done` after
    /// the first use leaves bytes in the copy that no run of the plan took
    /// (`t003-refresh-readiness.md` §10, R2).
    pub(crate) fn pending_epoch(&self) -> u32 {
        self.pending_epoch.load(Ordering::Acquire)
    }

    /// The whole-copied range holding `[from, to)` as the mirrored notes say
    /// it, without their lock: `Some(at)` for the asking after which it was
    /// taken whole, `None` if the mirror holds none for the span (the notes
    /// themselves then answer, [`Shadow::ranged`]).
    fn ranged_quick(&self, from: usize, to: usize) -> Option<u64> {
        if !quick_ask() {
            return None;
        }
        let s1 = self.ranged_seq.load(Ordering::Acquire);
        // (0: nothing published yet; odd: being published.)
        if s1 == 0 || s1 & 1 == 1 {
            return None;
        }
        let held = [self.ranged[0].holding(from, to), self.ranged[1].holding(from, to)];
        std::sync::atomic::fence(Ordering::Acquire);
        if self.ranged_seq.load(Ordering::Relaxed) != s1 {
            return None;
        }
        let at = held[0].max(held[1]);
        (at != 0).then_some(at)
    }

    /// Publishes the notes' two mirrored ranges: called with `copied`'s lock
    /// held, after a range was added (a seqlock: odd while it is written,
    /// even and stable when the pair is one set).
    fn publish_ranged(&self, notes: &CopyNotes) {
        if !quick_ask() {
            return;
        }
        let seq = self.ranged_seq.load(Ordering::Relaxed);
        self.ranged_seq.store(seq.wrapping_add(1), Ordering::Release);
        for (slot, range) in self.ranged.iter().zip(notes.ranges.mirrored()) {
            slot.set(range);
        }
        std::sync::atomic::fence(Ordering::Release);
        self.ranged_seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    /// Whether it is no copy but title memory in place (`crate::inplace`).
    pub(crate) fn in_place(&self) -> bool {
        self.place.is_some()
    }

    /// Offset of a title address from the buffer's start.
    pub(crate) fn offset(&self, address: u64) -> u64 {
        address - self.start + self.place.as_ref().map_or(0, |place| place.1)
    }

    /// Title memory `[start, start + len)` in place: `placed` is a buffer
    /// over it in a heap opened on it. Shaped as a copy so that everything
    /// that binds, views or keeps a copy works on it unchanged; what
    /// copies does nothing ([`Shadow::update`], [`Shadow::gpu_writes`]).
    fn placed(placed: crate::inplace::Placed, start: u64, len: u64, window: bool) -> Shadow {
        crate::host::name(&placed.buffer, || format!("title memory {start:#x}+{len:#x} in place"));
        let mut shadow = Shadow::new(placed.buffer, start as *mut u8, placed.gpu, start, len);
        // Not a copy: not counted with them, and nothing asks what the
        // title wrote there.
        LIVE[0].fetch_sub(1, Ordering::Relaxed);
        LIVE[1].fetch_sub(len, Ordering::Relaxed);
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.window = window;
        shadow.place = Some((placed.heap, placed.bias));
        shadow
    }

    /// Brings `len` bytes at `address` up to date when `list` is submitted,
    /// and keeps the copy alive until the list is reset.
    pub(crate) fn refresh(self: &Arc<Self>, list: &HostList, address: u64, len: u64) {
        let len = len.min(self.start + self.len - address);
        list.defer_refresh(self, address as usize, len as usize);
    }

    /// The bytes of the host buffer.
    pub(crate) fn width(&self) -> u64 {
        // SAFETY: a live buffer.
        *self.width.get_or_init(|| unsafe { self.buffer.GetDesc() }.Width)
    }

    fn new(buffer: ID3D12Resource, data: *mut u8, gpu: u64, start: u64, len: u64) -> Shadow {
        let pages = (start + len).div_ceil(PAGE as u64) - start / PAGE as u64;
        LIVE[0].fetch_add(1, Ordering::Relaxed);
        LIVE[1].fetch_add(len, Ordering::Relaxed);
        Shadow {
            landings: Mutex::default(),
            landing: Default::default(),
            width: Default::default(),
            buffer,
            data,
            gpu,
            start,
            len,
            copied: Mutex::new(CopyNotes { pages: vec![0; pages as usize], untaken: pages as usize, ranges: Ranged::default() }),
            took: Default::default(),
            ranged_seq: AtomicU64::new(0),
            ranged: Default::default(),
            dead: AtomicBool::new(false),
            watched: AtomicU8::new(0),
            pending: Mutex::default(),
            pending_count: AtomicU64::new(0),
            pending_epoch: AtomicU32::new(0),
            card_owned: Mutex::default(),
            flights: Mutex::default(),
            before: Mutex::default(),
            merging: RwLock::default(),
            kept: Mutex::default(),
            used: AtomicU64::new(crate::host::moment()),
            asked: [AtomicU64::new(u64::MAX), AtomicU64::new(0)],
            unsized_asks: AtomicU64::new(0),
            written: Default::default(),
            id: {
                static NEXT: AtomicU64 = AtomicU64::new(1);
                NEXT.fetch_add(1, Ordering::Relaxed)
            },
            card: None,
            window: false,
            changes_only: Default::default(),
            mapped: false,
            place: None,
            #[cfg(test)]
            judged_runs: AtomicU64::new(0),
        }
    }

    /// The runs of this copy a flush took out of its batch and judged, which
    /// no shipped build counts: [`Shadow::judged_runs`].
    #[cfg(test)]
    pub(crate) fn judge_run(&self) {
        self.judged_runs.fetch_add(1, Ordering::Relaxed);
    }

    /// How many of the copy's queued runs a flush has taken and judged — in
    /// `crate::host`'s `Batch::flush_all` (judged clean, or handed to a thread
    /// as a job) and `Batch::flush_one` (judged before shaders get the copy).
    /// A run the light path keeps is judged there and again where it becomes a
    /// job, and counted both times: it was taken from the batch twice.
    ///
    /// A run a claim re-applied is dropped from the batch before any of them
    /// sees it, and that leaves the batch exactly as a run that was never
    /// queued does: nothing downstream tells the two apart. This does — T004's
    /// second-use test reads it to show that the run its second use queued
    /// reached the flush, whatever the flush then decided about it.
    #[cfg(test)]
    pub(crate) fn judged_runs(&self) -> u64 {
        self.judged_runs.load(Ordering::Relaxed)
    }

    /// `[address, address + len)` cut to the buffer, as offsets in the copy.
    fn inside(&self, address: usize, len: usize) -> (usize, usize) {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let from = address.clamp(start, end);
        (from - start, (address + len).clamp(from, end) - start)
    }

    /// Shaders of `list` may write `[address, address + len)` of the copy
    /// (unordered access): after the list's submission has run, the range
    /// is copied back into title memory, where the title reads it; until
    /// then no refresh copies title memory over it. Call after the
    /// [`Shadow::refresh`] that gives the shaders the title's data.
    ///
    /// `class` is the store class of the view the declaration came through
    /// and `stage` the stage of its pipeline (`Some(true)` compute,
    /// `Some(false)` pixel, `None` one whose stores could not be named): the
    /// census's, carried inertly by a build without it.
    ///
    /// shortcut: what shaders wrote is found by keeping the range's bytes
    /// before the submission (a copy per declared range and submission);
    /// a GPU-side dirty mask would save that if big ranges make it slow.
    pub(crate) fn gpu_writes(
        self: &Arc<Self>,
        list: &HostList,
        address: u64,
        len: u64,
        class: victory_shader::emit::store::StoreClass,
        stage: Option<bool>,
    ) {
        // In place the shaders write title memory itself: no snapshot, no
        // compare, nothing to copy back, and no wait on its account.
        // shortcut: another host copy of the same bytes (a title buffer
        // inside this one with a copy of its own, a texture in it) is not
        // told: the card's writes are not seen by write watching.
        if self.place.is_some() {
            return;
        }
        self.written.store(true, Ordering::Relaxed);
        let len = len.min(self.left(address));
        list.defer_gpu_write(self, address as usize, len as usize, class, stage);
    }

    /// At submission, after the range's refresh: a submitted list's shaders
    /// write this range. Its bytes are kept to tell later what the GPU wrote:
    /// one snapshot per copy and submission, each byte taken once, when the
    /// first range holding it is declared (the world declares overlapping
    /// views of its 174 MB heap dozens of times, from different offsets: a
    /// snapshot grown to cover each was copied whole every time), in reused
    /// memory (fresh snapshots cost ~2.3 million page faults per world
    /// frame).
    pub(crate) fn writing(&self, address: usize, len: usize) {
        if self.place.is_some() {
            return;
        }
        let range = (address, address + len);
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        // With the copy-back on its own thread: counted for this submission
        // (once), whether or not an earlier one still holds the range.
        if relay() {
            self.flights.lock().unwrap_or_else(|e| e.into_inner()).declare(range, PREPARED.load(Ordering::Relaxed));
        }
        // Dispatches declare the same ranges thousands of times.
        if pending.contains(&range) {
            return;
        }
        // In the card's memory: no snapshot. What shaders wrote is found on
        // the card (`Host::card_before` reads the declared ranges from the
        // lists).
        if self.card.is_some() {
            pending.push(range);
            self.held(&pending);
            self.declared_set_changed();
            return;
        }
        // The parts no declared range holds yet: their bytes are taken now,
        // just after the range's refresh (a part declared earlier has not
        // been refreshed since, and keeps the bytes taken then).
        let mut parts = vec![self.inside(address, len)];
        for &(a, e) in pending.iter() {
            let (a, e) = self.inside(a, e - a);
            let mut rest = Vec::with_capacity(parts.len() + 1);
            for (from, to) in parts {
                if e <= from || a >= to {
                    rest.push((from, to));
                    continue;
                }
                if from < a {
                    rest.push((from, a));
                }
                if e < to {
                    rest.push((e, to));
                }
            }
            parts = rest;
        }
        pending.push(range);
        self.held(&pending);
        self.declared_set_changed();
        let taken: usize = parts.iter().map(|&(from, to)| to.saturating_sub(from)).sum();
        BACK_CLASS[usize::from(!self.window)].fetch_add(taken as u64, Ordering::Relaxed);
        let total = self.len as usize;
        let mut before = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = before.get_or_insert_with(|| pooled(total));
        if keeps() {
            // Piece by piece, and only the pieces not known current. A
            // piece the part holds whole is current from now on; of a
            // piece it holds partly only the part's bytes are taken, as
            // without the switch, and it is taken again next time (the
            // rest of it may belong to a range declared earlier, whose
            // bytes stay as they were taken).
            let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            if kept.0.is_empty() {
                kept.0 = vec![false; self.pieces(0, total.max(1)).end];
            }
            for (from, to) in parts {
                if from >= to {
                    continue;
                }
                for piece in self.pieces(from, to) {
                    if kept.0[piece] {
                        continue;
                    }
                    let (lo, hi) = self.piece(piece);
                    let whole = from <= lo && hi <= to;
                    let (lo, hi) = (lo.max(from), hi.min(to));
                    // SAFETY: as below; `hi <= total`.
                    unsafe {
                        std::ptr::copy_nonoverlapping(self.data.add(lo), snapshot.as_mut_ptr().add(lo), hi - lo);
                    }
                    kept.0[piece] = whole;
                }
            }
            return;
        }
        if wide_back() {
            // Noted, and taken with the submission's other snapshots when
            // its refreshes are done (`take_snapshots`): the range is
            // declared from here on, so nothing changes its bytes before
            // then. The snapshot's memory stays where it is until the
            // range is done with (`copy_back_done`).
            let mut snaps = SNAPS.lock().unwrap_or_else(|e| e.into_inner());
            let (data, snapshot) = (self.data as usize, snapshot.as_mut_ptr() as usize);
            snaps.extend(parts.into_iter().filter(|&(from, to)| from < to).map(|(from, to)| (data + from, snapshot + from, to - from)));
            return;
        }
        for (from, to) in parts {
            if from < to {
                // SAFETY: the copy's mapping and the snapshot's allocation
                // (`pooled`) both hold `total` bytes, and `to <= total`.
                unsafe {
                    copy_wide(self.data.add(from), snapshot.as_mut_ptr().add(from), to - from);
                }
            }
        }
    }

    /// After the submission ran: copies the bytes its shaders wrote back
    /// into title memory (unmapped pages left alone), and only those: the
    /// title's threads write the same buffers while the GPU runs (its
    /// command memory shares the big GPU heap with what shaders write), and
    /// putting back the copy's older bytes there broke the title's own
    /// records (a fence list read as -1, title+0x4e9b54a). Returns the bytes
    /// written. The range must lie in ranges declared with
    /// [`Shadow::writing`] and not yet done: `Host::execute` passes the
    /// union of a submission's ranges, each byte once, then calls
    /// [`Shadow::copy_back_done`].
    pub(crate) fn copy_back(&self, address: usize, len: usize) -> usize {
        self.copy_back_with(address, len, None)
    }

    /// [`Shadow::copy_back`]; `found`, if given, is the pieces of the range
    /// that differ from the snapshot, found beforehand ([`find_all`]).
    pub(crate) fn copy_back_with(&self, address: usize, len: usize, found: Option<Vec<(usize, usize)>>) -> usize {
        if self.place.is_some() {
            return 0;
        }
        let snapshot = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let mut written = 0;
        let (from, to) = self.inside(address, len);
        let start = self.start as usize;
        self.compared(from, to);
        if let Some(before) = &*snapshot
            && from < to
        {
            // SAFETY: `writing` set the snapshot's bytes of every declared
            // range, at the copy's offsets.
            let before = unsafe { std::slice::from_raw_parts(before.as_ptr().add(from), to - from) };
            // By 64 KiB piece: the copy compared with its bytes before the
            // submission (on several threads: gigabytes a frame, bound by
            // memory speed), title memory read only where the GPU wrote.
            #[cfg(feature = "diagnostics")]
            let scanning = std::time::Instant::now();
            let differing = match found {
                Some(found) => found,
                None => self.differing(from, to, before),
            };
            #[cfg(feature = "diagnostics")]
            let syncing = {
                use crate::copystat::{C, add};
                add(C::BackScanUs, scanning.elapsed().as_micros() as u64);
                add(C::BackDiffer, differing.len() as u64);
                std::time::Instant::now()
            };
            // Where the copy changes (the GPU wrote, and below the title's
            // bytes come in), a kept snapshot is no longer current.
            for &(at, n) in &differing {
                self.changed(at, at + n);
            }
            // Sized to each stretch read (`back_piece`): a zeroed 64 KiB per
            // range, most of whose ranges differ nowhere, was most of the
            // work for small ranges.
            let (mut title, mut mask, mut runs) = (Vec::new(), Vec::new(), Vec::new());
            for (at, n) in differing {
                // SAFETY: inside the mapping; only the submitting thread
                // writes it.
                let host = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), n) };
                let old = &before[at - from..at - from + n];
                let read = |first: usize, title: &mut [u8]| crate::host::read_into((start + at + first) as *const u8, title);
                let Some((first, n)) = back_piece(host, old, &mut title, &mut mask, &mut runs, read) else {
                    continue;
                };
                // Title memory as read, beside it with the card's bytes put
                // in: only the dwords that differ are written.
                let was: Vec<u8> = title.iter().zip(&mask).map(|(now, changed)| now ^ changed).collect();
                if !runs.is_empty() {
                    written += put_changed(start + at + first, &was[..n], &title[..n]);
                }
            }
            // Our write shows as a title write at the copy's next refresh,
            // which copies those pages once more (some dozens of MB a
            // frame). Asking about the whole range here, to note them
            // current, cost more: 19-31 askings a frame over 110-174 MB of
            // view memory, each a walk of its guards.
            #[cfg(feature = "diagnostics")]
            crate::copystat::add(crate::copystat::C::BackSyncUs, syncing.elapsed().as_micros() as u64);
        }
        written
    }

    /// Offsets `[from, to)` of the copy are compared with the snapshot: for
    /// the frame line's counts.
    fn compared(&self, from: usize, to: usize) {
        #[cfg(feature = "diagnostics")]
        crate::copystat::add(crate::copystat::C::BackCompared, (to - from) as u64);
        let (bytes, ranges) = if self.window { (2, 5) } else { (3, 6) };
        BACK_CLASS[bytes].fetch_add((to - from) as u64, Ordering::Relaxed);
        BACK_CLASS[ranges].fetch_add(1, Ordering::Relaxed);
        if !self.window && self.len >= 1 << 20 {
            BACK_CLASS[4].fetch_add((to - from) as u64, Ordering::Relaxed);
        }
    }

    /// [`relay`]: the declared range `[address, address + len)` of a copy
    /// in the PC's memory is about to be looked through
    /// (`crate::shadow::find_all`) by the thread that settles: counted as
    /// [`Shadow::copy_back_with`] counts it.
    pub(crate) fn relay_compared(&self, address: usize, len: usize) {
        let (from, to) = self.inside(address, len);
        self.compared(from, to);
    }

    /// [`relay`], for a copy in the PC's memory: offsets `[at, at + n)`
    /// are a 64 KiB piece of a declared range that differed from the
    /// snapshot when it was looked through. What the card wrote there
    /// since the snapshot was last brought up goes into title memory, from
    /// the first to the last such byte, and into the snapshot, so that the
    /// next flight's merge finds only what the card writes from now on.
    /// The copy is read once and never written: a later flight's shaders
    /// may be writing it at this moment. Under the snapshot's lock, which
    /// [`Shadow::merge_under_writes`] holds while it reads title memory
    /// and puts the title's bytes into the copy and the snapshot: the two
    /// never see each other half done. `now` and `title` are scratch
    /// memory. Returns the bytes written to title memory.
    pub(crate) fn relay_merge(&self, at: usize, n: usize, now: &mut Vec<u8>, title: &mut Vec<u8>) -> usize {
        let start = self.start as usize;
        if self.card.is_some() || n == 0 || at + n > self.len as usize {
            return 0;
        }
        let mut snapshot = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let Some(before) = snapshot.as_mut() else {
            return 0;
        };
        now.clear();
        now.reserve(n);
        // SAFETY: inside the copy's mapping (checked above), read into
        // room just reserved; the card may write the mapping meanwhile, and
        // each byte read is one it held at some moment.
        unsafe {
            std::ptr::copy_nonoverlapping(self.data.add(at), now.as_mut_ptr(), n);
            now.set_len(n);
        }
        // SAFETY: the snapshot's allocation holds the copy's length
        // (`writing`), and these offsets are in a range declared and not
        // done with, whose bytes it holds; nothing else touches them
        // without the lock held here.
        let held = unsafe { std::slice::from_raw_parts_mut(before.as_mut_ptr().add(at), n) };
        let Some(first) = first_difference(now, held) else {
            return 0;
        };
        let last = last_difference(now, held).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (now, held) = (&now[first..=last], &mut held[first..=last]);
        title.clear();
        title.resize(n, 0);
        // Title memory not there: looked at again when the next flight
        // that declared the range lands (the snapshot stays as it is).
        if !crate::host::read_into((start + at) as *const u8, title) {
            return 0;
        }
        let was = title.clone();
        if !merge_piece(now, held, title) {
            return 0;
        }
        put_changed(start + at, &was, title)
    }

    /// The 64 KiB pieces (cut at multiples of 64 KiB of title memory) of
    /// `[from, to)` of the copy that differ from `before` (the bytes from
    /// `from` on), as (offset, bytes) in order; compared on several threads
    /// when the range is big.
    fn differing(&self, from: usize, to: usize, before: &[u8]) -> Vec<(usize, usize)> {
        let (start, data) = (self.start as usize, self.data as usize);
        let scan = |a: usize, b: usize| -> Vec<(usize, usize)> {
            let mut found = Vec::new();
            let mut at = a;
            while at < b {
                let n = (PIECE - (start + at) % PIECE).min(b - at);
                // SAFETY: inside the mapping, which nothing writes while a
                // submission's results are compared.
                let host = unsafe { std::slice::from_raw_parts((data + at) as *const u8, n) };
                if host != &before[at - from..at - from + n] {
                    found.push((at, n));
                }
                at += n;
            }
            found
        };
        const PER_THREAD: usize = 16 << 20;
        let threads = ((to - from) / PER_THREAD).clamp(1, 8);
        if threads == 1 {
            return scan(from, to);
        }
        // Cut on piece boundaries, so that every thread sees whole pieces.
        let cut = |i: usize| {
            if i == threads {
                return to;
            }
            let at = from + (to - from) / threads * i;
            (at - (start + at) % PIECE).max(from)
        };
        let scan = &scan;
        std::thread::scope(|s| {
            let parts: Vec<_> = (0..threads)
                .map(|i| {
                    let (a, b) = (cut(i), cut(i + 1));
                    s.spawn(move || scan(a, b))
                })
                .collect();
            parts
                .into_iter()
                .flat_map(|part| match part.join() {
                    Ok(found) => found,
                    Err(panic) => std::panic::resume_unwind(panic),
                })
                .collect()
        })
    }

    /// After [`Shadow::copy_back`] of a submission's ranges: every submitted
    /// step that declared one of `ranges` (`(address, end)`, as declared) is
    /// done with it (one submission runs at a time), and the snapshot with
    /// the last range.
    ///
    /// With [`relay`] several submissions may hold a range: `ranges` are
    /// those of one of them (each once), and a range is done with when the
    /// last submission that declared it is ([`Flights`]).
    pub(crate) fn copy_back_done(&self, ranges: &[(usize, usize)]) {
        if self.place.is_some() {
            return;
        }
        DONE_WITH[0].fetch_add(1, Ordering::SeqCst);
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let was = pending.len();
        if relay() {
            let free = self.flights.lock().unwrap_or_else(|e| e.into_inner()).done(ranges);
            pending.retain(|r| free.binary_search(r).is_err());
        } else {
            pending.retain(|r| !ranges.contains(r));
        }
        // (Only a range that actually left moved the declared set: with the
        // relay another submission may still hold it, and a set that did not
        // change must not refuse a claim.)
        if pending.len() != was {
            self.declared_set_changed();
        }
        self.held(&pending);
        // (Under the lock: who finds a range gone finds this counted.)
        DONE_WITH[1].fetch_add(1, Ordering::SeqCst);
        if !pending.is_empty() || self.card.is_some() {
            return;
        }
        if keeps() {
            // Kept for the next submission, if it is worth it (a megabyte
            // or more) and there is room.
            let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            if !kept.1 && self.len >= 1 << 20 {
                if KEPT_BYTES.fetch_add(self.len, Ordering::Relaxed) + self.len <= kept_most() {
                    kept.1 = true;
                } else {
                    KEPT_BYTES.fetch_sub(self.len, Ordering::Relaxed);
                }
            }
            if kept.1 {
                return;
            }
            // Given back: nothing of it is current next time. (The lock
            // on the pieces ends here: `copy_back` takes it while it holds
            // the snapshot's.)
            kept.0.clear();
        }
        if let Some(bytes) = self.before.lock().unwrap_or_else(|e| e.into_inner()).take() {
            give_back(bytes);
        }
    }

    /// The 64 KiB pieces (cut at multiples of 64 KiB of title memory, as
    /// [`Shadow::differing`] cuts them) that hold offsets `[from, to)` of
    /// the copy; `from < to`.
    pub(crate) fn pieces(&self, from: usize, to: usize) -> std::ops::Range<usize> {
        pieces_of(self.start as usize, from, to)
    }

    /// The offsets in the copy that piece `piece` holds: the copy's own grid,
    /// clipped at its first and last pieces when its start is not 64 KiB
    /// aligned ([`pieces_of`], `host/upcheck.rs`'s look).
    pub(crate) fn piece(&self, piece: usize) -> (usize, usize) {
        piece_at(self.start as usize, self.len as usize, piece)
    }

    /// The copy's bytes at offsets `[from, to)` change: a kept snapshot is
    /// not current there any more.
    fn changed(&self, from: usize, to: usize) {
        if !keeps() || from >= to {
            return;
        }
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if kept.0.is_empty() {
            return;
        }
        for piece in self.pieces(from, to) {
            kept.0[piece] = false;
        }
    }

    /// Whether shaders of a submission not yet copied back may be writing
    /// the copy.
    pub(crate) fn writes_pending(&self) -> bool {
        if self.no_pending() {
            return false;
        }
        !self.pending.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// Whether one of those submissions may be writing in title memory
    /// `[from, to)`.
    pub(crate) fn writes_pending_in(&self, from: usize, to: usize) -> bool {
        if self.no_pending() {
            return false;
        }
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|&(a, e)| a < to && e > from)
    }

    /// Whether title memory `[from, to)` holds bytes a whole copy of the
    /// title's must not be put over: shaders of a submission not yet copied
    /// back may be writing them, or the card keeps them and the write watch
    /// cannot say which pages the title wrote ([`Shadow::card_owns`],
    /// `VICTORY_WC_NO_BACK`). The ranges [`Shadow::update`] leaves alone, asked
    /// here for [`exact_filled`], whose fill would otherwise put title memory's
    /// older bytes over what those shaders wrote.
    fn busy_in(&self, from: usize, to: usize) -> bool {
        if from >= to {
            return false;
        }
        if self.writes_pending_in(from, to) {
            return true;
        }
        // As `update`: what the card keeps is left out only where the write
        // watch cannot say which pages the CPU wrote (the card's bytes are then
        // the newest there, and title memory's older).
        if matches!(self.watched.load(Ordering::Relaxed), 1 | GUARDED) {
            return false;
        }
        let owned = self.card_owned.lock().unwrap_or_else(|e| e.into_inner());
        !owned.is_empty() && owned.overlapping(from, to).next().is_some()
    }

    /// Whether [`Shadow::update`] of `[address, address + len)` would leave
    /// title bytes behind: a range shaders may be writing holds a page the
    /// title wrote since the copy last took it. The answer comes from the
    /// write-watch journal alone, as the submission's one asking left it
    /// (`crate::watch::asked`); where the journal cannot say (memory not
    /// write-watched, a range not asked about) it is yes. A page the copy
    /// never took whole counts as written if the title ever wrote it.
    ///
    /// For submissions sent to the card without a wait
    /// (`crate::host::late`): the ranges are those of flights in the air,
    /// which are then settled before this refresh.
    pub(crate) fn stale_under_writes(&self, address: usize, len: usize) -> bool {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to || self.no_pending() {
            return false;
        }
        let busy: Vec<(usize, usize)> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|&&(a, e)| a < to && e > from)
            .map(|&(a, e)| (a.max(from), e.min(to)))
            .collect();
        if busy.is_empty() {
            return false;
        }
        if self.watched.load(Ordering::Relaxed) == NOT_WATCHED {
            return true;
        }
        let base = start / PAGE;
        let copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        busy.into_iter().any(|(a, e)| match crate::watch::asked(a, e) {
            Some((_, written)) => !stale_pages_in(base, &copied.pages, a, e, &written).is_empty(),
            None => true,
        })
    }

    /// Where [`Shadow::stale_under_writes`] says yes: puts the bytes the
    /// title changed into the copy, in the ranges shaders may be writing,
    /// and only those bytes, so that what the shaders write beside them
    /// stays (`crate::host::late_exact`). For each page of such a range
    /// that the title wrote since the copy last took it, title memory as
    /// it is now is compared with what the copy held when the range was
    /// given to the shaders: the copy's CPU side for a copy in the card's
    /// memory (the changed runs go up before the next submission, each a
    /// copy of its own bytes, `runs_left` of them at most), the snapshot
    /// for the others (the changed bytes go into the copy and into the
    /// snapshot, so the compare after the card ran takes them for the
    /// title's and not the shaders').
    ///
    /// Whether the caller must still settle the flights: the journal
    /// cannot say what was written, a snapshot is missing, or `runs_left`
    /// ran out. Pages done before that stay done.
    pub(crate) fn merge_under_writes(&self, address: usize, len: usize, runs_left: &mut usize) -> bool {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to {
            return false;
        }
        let busy: Vec<(usize, usize)> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|&&(a, e)| a < to && e > from)
            .map(|&(a, e)| (a.max(from), e.min(to)))
            .collect();
        if busy.is_empty() {
            return false;
        }
        if self.watched.load(Ordering::Relaxed) == NOT_WATCHED {
            note_stale(0);
            return true;
        }
        // The declared ranges overlap (views of the title's whole heap from
        // dozens of offsets): as one range each page is asked about and
        // compared once. Every byte of it is in a declared range, and of a
        // copy in the PC's memory in the snapshot.
        let busy = if crate::watch::light() { joined(busy) } else { busy };
        let base = start / PAGE;
        UNDER_NS[9].fetch_add(1, Ordering::Relaxed);
        for (a, e) in busy {
            let t = std::time::Instant::now();
            // As the refresh itself asks (`update_free`): the journal if
            // the submission's asking covered the range, else the kernel,
            // else the guards. The journal alone said nothing for copies
            // of view memory, which is guarded and not write-watched, and
            // those were all of run 99's cases: the flights were settled
            // 4-5 times a frame for "0 pages looked at".
            let Some((now, written)) = crate::watch::writes(a, e, true) else {
                note_stale(1);
                return true;
            };
            let t = under_ns(0, t);
            let stale: Vec<usize> = {
                let copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
                stale_pages_in(base, &copied.pages, a, e, &written)
            };
            UNDER_NS[8].fetch_add(stale.len() as u64, Ordering::Relaxed);
            let t = under_ns(1, t);
            if stale.is_empty() {
                continue;
            }
            // The lock of the copy's reference (the snapshot, or the
            // CPU's side of a copy in the card's memory), from before
            // title memory is read until the title's bytes are in: with
            // the copy-back on its own thread ([`relay`]) that thread
            // puts what the card wrote into title memory and into the
            // reference under the same lock, and a page read before
            // such a merge and compared after it would take the card's
            // bytes for the title's.
            let merging = self.merging.write().unwrap_or_else(|e| e.into_inner());
            let mut before = self.before.lock().unwrap_or_else(|e| e.into_inner());
            let held = if self.card.is_some() {
                self.data as usize
            } else {
                before.as_mut().map_or(0, |snapshot| snapshot.as_mut_ptr() as usize)
            };
            if held == 0 {
                note_stale(3);
                return true;
            }
            let t = under_ns(2, t);
            // A page's part in the range, compared and put in: the runs it
            // changed; none for a page that is not there (left as it is, and
            // looked at again next time) or that had too many.
            type Done = Option<Vec<(usize, usize)>>;
            let left = std::sync::atomic::AtomicI64::new(*runs_left as i64);
            let over = std::sync::atomic::AtomicBool::new(false);
            let done: Vec<Mutex<Done>> = stale.iter().map(|_| Mutex::new(None)).collect();
            let page_of = |i: usize| -> (usize, usize) { ((stale[i] * PAGE).max(a), ((stale[i] + 1) * PAGE).min(e)) };
            let one = |i: usize| {
                let (lo, hi) = page_of(i);
                if lo < hi && !over.load(Ordering::Relaxed) {
                    // SAFETY: the reference holds the copy's bytes at the
                    // copy's offsets, and these are in a declared range; the
                    // locks held above keep out what else writes them, and
                    // no two pages are the same.
                    let runs = unsafe { self.merge_page_under_writes(lo, hi - lo, held as *mut u8, &left) };
                    match runs {
                        Ok(runs) => *done[i].lock().unwrap_or_else(|e| e.into_inner()) = runs,
                        Err(()) => over.store(true, Ordering::Relaxed),
                    }
                }
            };
            // (Not on the threads of `wide`: the thread that waits there
            // takes whatever work comes, and a landing's takes the lock.)
            if stale.len() > 2 && under_wide() {
                crate::land::each_under(stale.len(), &one);
            } else {
                (0..stale.len()).for_each(one);
            }
            let t = under_ns(3, t);
            *runs_left = left.into_inner().max(0) as usize;
            let mut taken = Vec::new();
            // The runs of all the pages, noted at once (`card.dirty` is
            // sorted and joined when it is taken).
            let mut changed: Vec<(usize, usize)> = Vec::new();
            let (mut runs_in, mut bytes_in) = (0u64, 0u64);
            for (i, runs) in done.into_iter().enumerate() {
                let Some(runs) = runs.into_inner().unwrap_or_else(|e| e.into_inner()) else {
                    continue;
                };
                let (lo, hi) = ((stale[i] * PAGE).max(a), ((stale[i] + 1) * PAGE).min(e));
                runs_in += runs.len() as u64;
                bytes_in += runs.iter().map(|r| r.1 as u64).sum::<u64>();
                if self.card.is_some() {
                    changed.extend(runs.into_iter().map(|(r, m)| (lo - start + r, lo - start + r + m)));
                }
                // Taken, if the range holds all of the page that is in the
                // copy; else the rest of it is the refresh's, which notes
                // only whole pages, and the page is looked at again.
                if lo < hi && (stale[i] * PAGE).max(start) >= a && ((stale[i] + 1) * PAGE).min(end) <= e {
                    taken.push(stale[i]);
                }
            }
            MERGED[1].fetch_add(runs_in, Ordering::Relaxed);
            MERGED[2].fetch_add(bytes_in, Ordering::Relaxed);
            self.card_changed_runs(changed.into_iter());
            drop(before);
            drop(merging);
            {
                let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
                // (Blocks noted for the first time: `CopyNotes::untaken`.)
                let mut first = 0;
                for page in taken {
                    if let Some(at) = copied.pages.get_mut(page - base) {
                        if *at == 0 {
                            first += 1;
                        }
                        *at = now;
                    }
                }
                copied.untaken -= first;
            }
            under_ns(4, t);
            if over.into_inner() {
                note_stale(2);
                return true;
            }
        }
        false
    }

    /// Of [`Shadow::merge_under_writes`]: title memory `[lo, lo + n)`, in one
    /// page, compared with the reference, which begins at `held`, and put in.
    /// The runs that changed, none if it cannot be read, and an error if
    /// there were more to copy one by one than `left`.
    ///
    /// # Safety
    /// The reference holds the copy's length, and nothing else writes these
    /// bytes of it during the call.
    unsafe fn merge_page_under_writes(
        &self,
        lo: usize,
        n: usize,
        held: *mut u8,
        left: &std::sync::atomic::AtomicI64,
    ) -> Result<Option<Vec<(usize, usize)>>, ()> {
        thread_local! {
            static TITLE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        TITLE.with_borrow_mut(|title| {
            title.resize(PAGE, 0);
            let title = &mut title[..n];
            let t = std::time::Instant::now();
            if !crate::host::read_into(lo as *const u8, title) {
                return Ok(None);
            }
            let t = under_ns(5, t);
            let _compared = Compared(t);
            MERGED[0].fetch_add(1, Ordering::Relaxed);
            let at = lo - self.start as usize;
            // SAFETY: the caller's.
            let held = unsafe { std::slice::from_raw_parts_mut(held.add(at), n) };
            if self.card.is_some() {
                // Whole words go up as pairs, all of them in one
                // dispatch: only what is a copy of its own counts.
                // Compared and put in, in one pass ([`under_fused`]), where
                // the most copies of their own the page can have are left
                // to take: they are taken first, and what is not used is
                // given back. (Whole words at word offsets of the copy: a
                // copy of its own is a run of more than 256 bytes.)
                let most = (n / 260 + 1) as i64;
                let fused = crate::host::words_under()
                    && under_fused()
                    && !crate::host::upcheck::on()
                    && at.is_multiple_of(4)
                    && lo.is_multiple_of(4)
                    && n.is_multiple_of(4)
                    && {
                        if left.fetch_sub(most, Ordering::Relaxed) >= most {
                            true
                        } else {
                            left.fetch_add(most, Ordering::Relaxed);
                            false
                        }
                    };
                let runs = if fused {
                    word_runs_put(lo, title, held)
                } else if crate::host::words_under() {
                    word_runs(lo, title, held)
                } else {
                    changed_runs(title, held)
                };
                let own = |&&(r, m): &&(usize, usize)| !crate::host::words_under() || !crate::host::goes_as_words(at + r, m);
                let copies = runs.iter().filter(own).count() as i64;
                if fused {
                    debug_assert!(copies <= most);
                    left.fetch_add(most - copies, Ordering::Relaxed);
                    return Ok(Some(runs));
                }
                if copies > 0 && left.fetch_sub(copies, Ordering::Relaxed) < copies {
                    return Err(());
                }
                let was = (!runs.is_empty() && crate::host::upcheck::on()).then(|| held.to_vec());
                if !fused {
                    for &(r, m) in &runs {
                        held[r..r + m].copy_from_slice(&title[r..r + m]);
                    }
                }
                if let Some(was) = was {
                    crate::host::upcheck::note(self.id, at, &was, held);
                }
                return Ok(Some(runs));
            }
            let runs = changed_runs(title, held);
            for &(r, m) in &runs {
                // SAFETY: inside the copy's mapping. The card may be
                // writing the copy beside these bytes; they are
                // written here and nothing around them.
                unsafe { std::ptr::copy_nonoverlapping(title.as_ptr().add(r), self.data.add(at + r), m) };
                held[r..r + m].copy_from_slice(&title[r..r + m]);
            }
            Ok(Some(runs))
        })
    }

    /// Shaders write `[address, address + len)` and it is not copied back
    /// (`VICTORY_WC_NO_BACK`, [`crate::wc::skip_back`]): the copy holds the
    /// newest bytes there from now on (see [`Shadow::update`]).
    pub(crate) fn card_owns(&self, address: usize, len: usize) {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to {
            return;
        }
        self.card_owned.lock().unwrap_or_else(|e| e.into_inner()).add(from, to);
        crate::census::note(from, to);
        // Title memory there holds older bytes than the card: a refresh of a
        // part the CPU wrote sends up only the dwords it changed, not the
        // part whole over what shaders wrote beside them ([`send_changed`]:
        // the CPU's side holds what title memory held, as nothing comes back).
        if self.card.is_some() {
            if crate::wc::keep_stores() {
                self.keep_stores();
            }
        } else {
            crate::wc::uncarded((to - from) as u64);
        }
    }

    /// At submission: copies what changed of `[address, address + len)`
    /// since it was last copied (all of it if the memory is not
    /// write-watched). Returns the bytes copied, and the blocks the walks of
    /// the refresh visited and copied (none for a copy taken whole without a
    /// walk), for the per-range line (`crate::copystat::range`).
    pub(crate) fn update(&self, address: usize, len: usize) -> (usize, u64, u64) {
        let _census = crate::census::tag();
        // (Test builds: how many updates of this copy are in the air at once.)
        #[cfg(test)]
        let _one_at_a_time = crate::shadow::overlap::enter(self);
        // In place: the card reads title memory itself.
        if self.place.is_some() {
            return (0, 0, 0);
        }
        // The title's memory behind it is gone: what the copy holds is all
        // there is, and a copy from a freed range would put its zeros over
        // bytes the card reads ([`Shadow::is_dead`]).
        if self.is_dead() {
            return (0, 0, 0);
        }
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to {
            return (0, 0, 0);
        }
        // Provably untouched since the copy last took the span whole: nothing
        // to copy, and nothing to walk (`VICTORY_REFRESH_EPOCH=1`). The gaps
        // around shaders' writes would copy nothing either, so the busy
        // ranges below need not be looked for.
        if matches!(self.watched.load(Ordering::Relaxed), 1 | GUARDED) && self.epoch_clean(from, to) {
            return (0, 0, 0);
        }
        let mut busy: Vec<(usize, usize)> = if self.no_pending() {
            Vec::new()
        } else {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .copied()
                .filter(|&(a, e)| a < to && e > from)
                .collect()
        };
        // Ranges the card keeps (`VICTORY_WC_NO_BACK`): left out where the
        // write watch cannot say which pages the CPU wrote, so a whole copy
        // would put the title's old bytes over what shaders wrote.
        if !matches!(self.watched.load(Ordering::Relaxed), 1 | GUARDED) {
            let owned = self.card_owned.lock().unwrap_or_else(|e| e.into_inner());
            if !owned.is_empty() {
                let before = busy.len();
                busy.extend(owned.overlapping(from, to));
                let left: usize = busy[before..].iter().map(|&(a, e)| e.min(to) - a.max(from)).sum();
                if left != 0 {
                    crate::wc::unwatched(left as u64);
                }
            }
        }
        if !busy.is_empty() {
            // Around ranges shaders are writing: the gaps, each as below
            // (in the world most submissions have such ranges; copying the
            // gaps whole cost ~1 s per frame).
            busy.sort_unstable();
            // What the gaps have to take, taken together behind the last.
            let mut later = gaps_together().then(Later::default);
            let (mut at, mut bytes) = (from, 0);
            let (mut visited, mut copied) = (0u64, 0u64);
            for (a, e) in busy {
                if a > at {
                    let (gap_bytes, gap_visited, gap_copied) = self.update_gap(at, a, later.as_mut());
                    bytes += gap_bytes;
                    visited += gap_visited;
                    copied += gap_copied;
                }
                at = at.max(e);
            }
            if at < to {
                let (gap_bytes, gap_visited, gap_copied) = self.update_gap(at, to, later.as_mut());
                bytes += gap_bytes;
                visited += gap_visited;
                copied += gap_copied;
            }
            if let Some(later) = later {
                self.take_later(later);
            }
            return (bytes, visited, copied);
        }
        self.update_free(from, to)
    }

    /// What [`Shadow::update_gap`] left for when all of a refresh's gaps are
    /// looked at.
    fn take_later(&self, later: Later) {
        // (From half a megabyte on, in smaller pieces: the threads that had
        // the flush's other copies are free by now, and this copy is what
        // the flush waits for.)
        self.take_parts(later.runs, 512 << 10, 128 << 10);
        if !later.ranged.is_empty() {
            let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
            for (from, to, now) in later.ranged {
                copied.ranges.add(from, to, now);
            }
            // (Under the notes' lock: the mirror is published with them.)
            self.publish_ranged(&copied);
            drop(copied);
            self.took.fetch_add(1, Ordering::Relaxed);
        }
        for (from, to) in later.checks {
            self.refresh_check(from, to);
        }
    }

    /// Whether [`Shadow::update`] of `[address, address + len)` would copy
    /// nothing, and knows it without asking anything
    /// (`crate::watch::nothing_new`). `false` if it would have to ask.
    pub(crate) fn nothing_new(&self, address: usize, len: usize) -> bool {
        let Some((from, to)) = self.asks(address, len) else {
            return true;
        };
        if !matches!(self.watched.load(Ordering::Relaxed), 1 | GUARDED) {
            return false;
        }
        // Around ranges shaders are writing the refresh asks gap by gap.
        if !self.no_pending()
            && self.pending.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|&(a, e)| a < to && e > from)
        {
            return false;
        }
        // First, the journal's summaries (`VICTORY_REFRESH_EPOCH=1`): nothing
        // noted written in the span since the copy last took it whole, and
        // every block of it published, is clean without walking a page. The
        // asking it needs is the copy's own mirrored notes when they cover
        // the span (`VICTORY_QUICK_ASK`, no lock at all), the notes' lock
        // otherwise; a span the summaries said not clean is not asked again
        // ([`DIRTY_AT`]).
        //
        // (A span the verifier samples takes the notes' path whatever the
        // mirror says: it is walked as well and the two answers compared,
        // `VICTORY_EPOCH_VERIFY=1`.)
        let took = self.took.load(Ordering::Relaxed);
        let known = dirty_known(self.id, took, from, to);
        let sampled = crate::watch::epoch_sample(from, to);
        if !known
            && !sampled
            && let Some(since) = self.ranged_quick(from, to)
            && self.epoch_clean_at(from, to, since, took, None)
        {
            return true;
        }
        // The notes, one take of their lock: pages and range notes read
        // together (the mirror may hold a lower asking than they do).
        let copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        let since = copied.ranged(from, to);
        if !known && since != 0 && self.epoch_clean_at(from, to, since, took, Some(&copied)) {
            return true;
        }
        let same = crate::watch::nothing_new(from, to, self.start as usize / PAGE, &copied.pages, since);
        #[cfg(feature = "diagnostics")]
        if same {
            use crate::copystat::{C, add};
            add(C::Checked, (to - from) as u64);
            add(C::Unchanged, (to - from) as u64);
        }
        same
    }

    /// [`Shadow::nothing_new`] answered from the journal's summaries alone,
    /// with `journal`, a read of it the caller holds for a whole flush of
    /// spans (`crate::watch::Read`): no lock of the copy is taken, so one
    /// read answers for every span where a frame asks about view memory some
    /// 1,500 times, on up to seven threads. `false` if the summaries cannot
    /// answer (the span is then asked of its notes, [`Shadow::nothing_new`]);
    /// a span the verifier samples is not answered here, so that its walk is
    /// compared as it would be.
    pub(crate) fn nothing_new_fast(&self, journal: &crate::watch::Read<'_>, address: usize, len: usize) -> bool {
        let Some((from, to)) = self.asks(address, len) else {
            return true;
        };
        if !matches!(self.watched.load(Ordering::Relaxed), 1 | GUARDED) {
            return false;
        }
        if !self.no_pending()
            && self.pending.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|&(a, e)| a < to && e > from)
        {
            return false;
        }
        if crate::watch::epoch_sample(from, to) {
            return false;
        }
        let took = self.took.load(Ordering::Relaxed);
        if dirty_known(self.id, took, from, to) {
            return false;
        }
        let Some(since) = self.ranged_quick(from, to) else {
            return false;
        };
        let clean = journal.untouched(from, to, since);
        if !clean {
            dirty_remember(self.id, took, from, to);
            return false;
        }
        if crate::watch::epoch() {
            crate::watch::epoch_answered((to - from) as u64);
            return true;
        }
        false
    }

    /// The span of the copy an ask of `[address, address + len)` is about, or
    /// `None` where the copy copies nothing at all (in place, its memory
    /// gone, or the ask outside it): what is in the copy is all there is.
    /// Memory that is not write-watched is *not* this: it is copied whole at
    /// every refresh, which the callers say themselves.
    fn asks(&self, address: usize, len: usize) -> Option<(usize, usize)> {
        if self.place.is_some() {
            return None;
        }
        // Nothing can arrive from memory the title no longer owns: what the
        // copy holds is what the card reads ([`Shadow::is_dead`]).
        if self.is_dead() {
            return None;
        }
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        (from < to).then_some((from, to))
    }

    /// Whether `[from, to)` of the copy is provably untouched by the
    /// journal's region, piece and block summaries, which answer without walking it
    /// (`crate::watch::untouched_since`, `VICTORY_REFRESH_EPOCH=1`).
    ///
    /// `since` is the asking after which a range holding the span was last
    /// taken whole ([`Shadow::ranged`], O(1)): it is only a lower bound of
    /// what the copy holds, so the answer is never cleaner than the walk's.
    /// With the verifier on (`VICTORY_EPOCH_VERIFY=1`) one span in
    /// `VICTORY_EPOCH_VERIFY_RATE` is walked as well and the two compared.
    fn epoch_clean(&self, from: usize, to: usize) -> bool {
        if !crate::watch::summarised() {
            return false;
        }
        // Asked once a span (see [`DIRTY_AT`]): no lock taken for the answer
        // `nothing_new` has just given for it.
        let took = self.took.load(Ordering::Relaxed);
        if dirty_known(self.id, took, from, to) {
            return false;
        }
        // The mirrored notes answer without their lock (`VICTORY_QUICK_ASK`);
        // a span no mirrored range covers takes the lock, as before.
        let since = match self.ranged_quick(from, to) {
            Some(since) => since,
            None => self.ranged(from, to),
        };
        if since == 0 {
            return false;
        }
        self.epoch_clean_at(from, to, since, took, None)
    }

    /// [`Shadow::epoch_clean`] at the asking `since` the caller has already
    /// taken ([`Shadow::nothing_new`] takes it for the walk anyway), with
    /// `took` as it was read before it.
    ///
    /// `held`, the copy's notes when the caller holds them, is what the
    /// verifier's walk reads (`VICTORY_EPOCH_VERIFY=1`): they are not taken
    /// twice. Where the caller holds none, the guard taken here can live
    /// across the journal's read and `epoch_compare`; no journal path takes a
    /// copy's notes. The required order is the other direction: the notes'
    /// lock is never taken while the journal's is held.
    fn epoch_clean_at(&self, from: usize, to: usize, since: u64, took: u64, held: Option<&CopyNotes>) -> bool {
        if since == 0 {
            dirty_remember(self.id, took, from, to);
            return false;
        }
        let clean = crate::watch::untouched_since(from, to, since);
        // (The asking counter as the clean answer was computed: one relaxed
        // load, taken here and carried to the comparison, so the rare line can
        // say how many askings its window let through (`read_at`/`window`).
        // Not `since` — that is the range's take, which can be arbitrarily
        // older — and not a second journal read: the sampled verification's own
        // window work comes after this line.)
        let read_at = crate::watch::asking_now();
        if !clean {
            dirty_remember(self.id, took, from, to);
        }
        if crate::watch::epoch_sample(from, to) {
            // (Tests only: the clear that lands in the same window — a
            // give-back, a fault's open, a landing beside — at the block a
            // test armed. A clear takes no lock, so it is legal here with
            // `held: Some` too; only the note below is kept to `held: None`,
            // because it takes the journal's write lock.)
            #[cfg(test)]
            crate::watch::window_clear_in_test();
            // (Tests only: the write that lands between the answer just
            // computed and the second opinion that checks it — the window
            // run92's whole-span disagreement is in. Made by the journal's own
            // `note`, never by a mocked answer: `crate::watch::arm_window_note`.)
            #[cfg(test)]
            if held.is_none() {
                // Only the unheld fixture may take the journal's WRITE lock
                // here: with `held: Some` the notes lock is already held, and
                // `window_note_in_test`'s `journal_mut` must not be taken under
                // it. With `held: None` the write finishes before the notes
                // guard below; that guard then lives across the journal READ,
                // which is the order this function uses.
                crate::watch::window_note_in_test();
            }
            let mine;
            let notes = match held {
                Some(notes) => notes,
                None => {
                    mine = self.copied.lock().unwrap_or_else(|e| e.into_inner());
                    &mine
                }
            };
            let read = crate::watch::read();
            let walk = read.nothing_new(from, to, self.start as usize / PAGE, &notes.pages, since);
            drop(read);
            // (Tests only: the next asking's publish of the block, between the
            // walk and the report that follows it. A report that read the bits
            // again instead of keeping the words its decision read would call
            // the span clean here.)
            #[cfg(test)]
            crate::watch::window_republish_in_test();
            crate::watch::epoch_compare(from, to, since, read_at, clean, walk, self.id);
            if clean && !walk {
                // The first answer is stale by the verifier's own evidence:
                // fall through to the walk rather than skipping the write.
                return false;
            }
        }
        if clean && crate::watch::epoch() {
            crate::watch::epoch_answered((to - from) as u64);
            return true;
        }
        false
    }

    /// The latest asking after which a range that holds `[from, to)` was
    /// taken whole (0: none is known). Takes `copied`'s lock itself: no
    /// caller of this holds it.
    fn ranged(&self, from: usize, to: usize) -> u64 {
        self.copied.lock().unwrap_or_else(|e| e.into_inner()).ranged(from, to)
    }

    /// The copy's own notes of `[from, to)` ([`crate::watch::Taken`]): the
    /// asking after which each block of the span was last copied, the one a
    /// range holding it was taken whole, and the least of the two over each
    /// piece the snapshot holds whole — what a descent weighs a piece by
    /// rather than scanning its pages (t021 7.6). Read under the notes' lock,
    /// which is released there — before the minima are built and before the
    /// journal is asked, never with it held (`crate::watch::collecting`).
    fn taken(&self, from: usize, to: usize) -> crate::watch::Taken {
        let base = self.start as usize / PAGE;
        let (first, last) = (from / PAGE, to.saturating_sub(1) / PAGE);
        // (The span's notes cloned under their lock, which is released before
        // the snapshot's piece minima are built from the clone and before the
        // journal is asked: `crate::watch::collecting`, t021 7.1.)
        let (from_page, stamps, ranged) = {
            let notes = self.copied.lock().unwrap_or_else(|e| e.into_inner());
            let till = (last + 1).saturating_sub(base).min(notes.pages.len());
            let since = first.saturating_sub(base).min(till);
            let ranged = if crate::watch::light() { notes.ranged(from, to) } else { 0 };
            (base + since, notes.pages[since..till].to_vec(), ranged)
        };
        crate::watch::Taken::new(from_page, stamps, ranged)
    }

    /// [`Shadow::update`] of `[from, to)` (inside the buffer) where no
    /// shader writes.
    fn update_free(&self, from: usize, to: usize) -> (usize, u64, u64) {
        self.update_gap(from, to, None)
    }

    /// [`Shadow::update_free`]; with `later`, what it finds to take is left
    /// there for [`Shadow::take_later`] ([`gaps_together`]). Returns the bytes
    /// copied and the blocks the walk visited and copied; a copy taken whole
    /// without a walk adds no blocks.
    fn update_gap(&self, from: usize, to: usize, mut later: Option<&mut Later>) -> (usize, u64, u64) {
        if self.watched.load(Ordering::Relaxed) != NOT_WATCHED {
            // The copy's own notes of the span, taken before the journal is
            // asked and with their lock released: the collector runs in the
            // asking (`crate::watch::writes_taken`), which must never be
            // waited for with this copy's notes held
            // (`docs/knowledge-base/t021-dirty-index-decision.md` 7.1).
            let taken = crate::watch::collecting().then(|| self.taken(from, to));
            if let Some((now, written)) = crate::watch::writes_taken(from, to, true, taken.as_ref()) {
                // (A range whose blocks rest after a write has no guard now.)
                let guarded = crate::watch::guarded(from, to) || self.watched.load(Ordering::Relaxed) == GUARDED;
                self.watched.store(if guarded { GUARDED } else { 1 }, Ordering::Relaxed);
                let walked = self.copy_stale(from, to, now, &written, later.as_deref_mut());
                let copied = walked.bytes;
                match later {
                    Some(later) => later.checks.push((from, to)),
                    None => self.refresh_check(from, to),
                }
                #[cfg(feature = "diagnostics")]
                {
                    use crate::copystat::{C, add};
                    add(C::Checked, (to - from) as u64);
                    add(C::Unchanged, (to - from).saturating_sub(copied) as u64);
                }
                return (copied, walked.blocks, walked.copied);
            }
            self.watched.store(NOT_WATCHED, Ordering::Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        crate::copystat::add(crate::copystat::C::WholeBytes, (to - from) as u64);
        #[cfg(feature = "diagnostics")]
        let started = std::time::Instant::now();
        self.copy(from, to);
        #[cfg(feature = "diagnostics")]
        crate::copystat::whole(from, to - from, started.elapsed().as_micros() as u64);
        (to - from, 0, 0)
    }

    /// Diagnostic (`VICTORY_REFRESH_CHECK=1`; off by default): after a
    /// refresh of `[from, to)` that trusted the write watch or the guards,
    /// the first 256 bytes of every 64 KiB block of it are read from title
    /// memory and compared with the copy. A block that differs on three
    /// refreshes in a row was changed with nothing to tell of it (a write
    /// through another view of its pages, as DirectStorage's page
    /// destinations make) and the card reads old bytes there: said with
    /// the copy and the address. One that differs once is a write of the
    /// title's that arrived between the refresh and the look.
    fn refresh_check(&self, from: usize, to: usize) {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ON.get_or_init(|| std::env::var_os("VICTORY_REFRESH_CHECK").is_some_and(|v| v == "1")) {
            return;
        }
        const SAMPLE: usize = 256;
        // Blocks found differing: how many refreshes in a row.
        static DIFFERING: Mutex<Option<std::collections::HashMap<usize, u32>>> = Mutex::new(None);
        static SAID: AtomicU64 = AtomicU64::new(0);
        let start = self.start as usize;
        let mut title = [0u8; SAMPLE];
        let mut at = from;
        while at < to {
            let n = SAMPLE.min(to - at);
            if crate::host::read_into(at as *const u8, &mut title[..n]) {
                // SAFETY: `[from, to)` lies inside the buffer (`update`),
                // so these bytes are inside the copy's mapping.
                let copy = unsafe { std::slice::from_raw_parts(self.data.add(at - start).cast_const(), n) };
                let mut map = DIFFERING.lock().unwrap_or_else(|e| e.into_inner());
                let map = map.get_or_insert_with(Default::default);
                if copy == &title[..n] {
                    map.remove(&at);
                } else {
                    let times = map.entry(at).or_insert(0);
                    *times += 1;
                    if *times == 3 {
                        let said = SAID.fetch_add(1, Ordering::Relaxed) + 1;
                        if said <= 64 || said.is_power_of_two() {
                            tracing::warn!(
                                said,
                                copy = self.id,
                                copy_start = format_args!("{start:#x}"),
                                copy_bytes = self.len,
                                address = format_args!("{at:#x}"),
                                refreshed = format_args!("{from:#x}..{to:#x}"),
                                on_the_card = self.card.is_some(),
                                window = self.window,
                                "a host copy of title memory is stale after its refresh, three times in a row:                                  the memory changed with nothing to tell of it (VICTORY_REFRESH_CHECK=1)"
                            );
                        }
                    }
                }
            }
            // The first bytes of the next 64 KiB block.
            at = (at / PAGE + 1) * PAGE;
        }
    }

}

/// What [`Shadow::walk_stale`] looked at: the bytes it found to copy, the
/// blocks it looked at, of those the blocks the journal said were written,
/// and the blocks it copied (the counts the diagnostics log per frame,
/// `C::BlocksWalked`, and per range, `crate::copystat::range`).
#[cfg_attr(not(any(test, feature = "diagnostics")), allow(dead_code))]
struct Walked {
    bytes: usize,
    blocks: u64,
    /// The blocks the list the walk was handed names in the span: with
    /// `VICTORY_GENERATION_WALK` those the journal found written after the copy
    /// took them, and on its fallback every block of the span the journal has a
    /// note of — not every block the journal has ever said was written
    /// (`C::BlocksWritten`).
    named: u64,
    /// The blocks the walk decided to copy, one per block, however many runs
    /// (`by_parts`) the block is cut into.
    copied: u64,
}

/// Whether a refresh's walk looks only at the blocks it can find anything in,
/// and not at every 64 KiB block of its range ([`Shadow::walk_stale`]).
/// `VICTORY_SPARSE_WALK=0`: every block, as before (for the A/B).
fn sparse_walk() -> bool {
    crate::toggled!("VICTORY_SPARSE_WALK")
}

/// The blocks of page numbers `[first, last]` whose note in `pages` (`base`:
/// the page the first note is of) is still 0: those no refresh has copied.
/// Word at a time, eight askings to a test: the common case is that the copy
/// has no such block at all and the caller does not come here
/// (`CopyNotes::untaken`).
fn never_taken(pages: &[u64], base: usize, first: usize, last: usize) -> Vec<usize> {
    let a = first.saturating_sub(base);
    let b = (last + 1).saturating_sub(base).min(pages.len());
    let mut out = Vec::new();
    if a >= b {
        return out;
    }
    for (word, askings) in pages[a..b].chunks(8).enumerate() {
        if askings.iter().all(|&at| at != 0) {
            continue;
        }
        for (i, &at) in askings.iter().enumerate() {
            if at == 0 {
                out.push(base + a + word * 8 + i);
            }
        }
    }
    out
}

/// The fixtures of the sparse walk and the collector. Their arms — the
/// summaries, the collector's switch, the recorded `again_at` — are the
/// thread's, while the journal they note into is the whole process's: they run
/// one thread at a time (`--test-threads=1`, as the gate runs them). A second
/// thread's notes in the journal would answer a fixture's refresh for it, and
/// its arms would answer another's.
#[cfg(test)]
mod sparse_walk_tests {
    use super::{Later, PAGE, Ranged, Shadow, Walked, recorded_again, sparse_walk};
    use std::sync::Arc;

    /// The blocks of a copy here.
    const BLOCKS: usize = 64;

    /// A copy of `BLOCKS` blocks of "title memory" (its own CPU side: nothing
    /// is copied from anywhere, `Later` keeps the runs), and the room that side
    /// is in.
    fn copy_of() -> (Arc<Shadow>, Vec<u8>) {
        let mut room = vec![0u8; BLOCKS * PAGE + PAGE];
        let at = (room.as_mut_ptr() as usize).next_multiple_of(PAGE);
        let copy = Shadow::unbacked(at as u64, at as *mut u8, (BLOCKS * PAGE) as u64, false);
        (copy, room)
    }

    /// The copy's side of "title memory" at a page boundary.
    fn aligned(room: &mut [u8]) -> usize {
        (room.as_mut_ptr() as usize).next_multiple_of(PAGE)
    }

    /// [`Shadow::walk_stale`] of the copy's blocks `[from, to]`, the journal
    /// naming the blocks of `written` written at `now`: the runs it found
    /// (offsets in the copy) and what it looked at. (`Later` keeps the runs
    /// instead of taking them: no byte is copied.)
    fn walk(copy: &Shadow, from: usize, to: usize, now: u64, written: &[usize], sparse: bool) -> (Vec<(usize, usize, bool)>, Walked) {
        let (at, base) = (copy.start as usize, copy.start as usize / PAGE);
        let written: Vec<(usize, u64)> = written.iter().map(|&block| (base + block, now)).collect();
        let mut later = Later::default();
        let walked = copy.walk_stale(at + from * PAGE, at + (to + 1) * PAGE, now, &written, Some(&mut later), sparse);
        (later.runs.iter().map(|&(from, to, known)| (from - at, to - at, known)).collect(), walked)
    }

    /// A copy of `BLOCKS` blocks of "title memory" at `start`, and the room its
    /// CPU side is in (a refresh of it is walked with `Later`, which keeps the
    /// runs: no byte is copied). The title address is the fixture's: low in the
    /// address space, which the journal's summaries reach — 64 KiB blocks up to
    /// `BLOCKS_MAX`, 64 GiB — where a heap address of this process is past them
    /// and a collector must answer "unknown" and fall back to the journal's list
    /// (`docs/knowledge-base/t021-dirty-index-decision.md` 3.3).
    fn copy_at(start: usize) -> (Arc<Shadow>, Vec<u8>) {
        let mut room = vec![0u8; BLOCKS * PAGE + PAGE];
        let at = (room.as_mut_ptr() as usize).next_multiple_of(PAGE);
        let copy = Shadow::unbacked(start as u64, at as *mut u8, (BLOCKS * PAGE) as u64, false);
        (copy, room)
    }

    /// A title address low enough for the journal's summaries: 16 MiB.
    const TITLE: usize = 0x0100_0000;

    /// The copy's own notes of its span, as the two sides of the collector's
    /// cutoff need them: `pages` are (block, the asking it was last copied at),
    /// and `ranged` the asking a range holding the whole span was taken at
    /// (`None`: no range note). A fixture sets them by hand to put the two
    /// stamps on either side of a note; a run's come from its takes.
    fn notes_of(copy: &Shadow, pages: &[(usize, u64)], ranged: Option<u64>) {
        let (at, end) = (copy.start as usize, (copy.start + copy.len) as usize);
        let mut notes = copy.copied.lock().unwrap_or_else(|e| e.into_inner());
        notes.ranges = Ranged::default();
        for &(block, stamp) in pages {
            notes.pages[block] = stamp;
        }
        if let Some(taken) = ranged {
            notes.ranges.add(at, end, taken);
        }
    }

    /// The asking the copy took `block` at (0: never).
    fn stamp_of(copy: &Shadow, block: usize) -> u64 {
        copy.copied.lock().unwrap_or_else(|e| e.into_inner()).pages[block]
    }

    /// [`copy_at`] of `blocks` blocks: a copy whose span is `blocks` 64 KiB
    /// blocks of "title memory" at `start`, and the room its CPU side is in.
    fn copy_span(start: usize, blocks: usize) -> (Arc<Shadow>, Vec<u8>) {
        let mut room = vec![0u8; blocks * PAGE + PAGE];
        let at = (room.as_mut_ptr() as usize).next_multiple_of(PAGE);
        let copy = Shadow::unbacked(start as u64, at as *mut u8, (blocks * PAGE) as u64, false);
        (copy, room)
    }

    /// The journal's summary unit between a 64 MiB region and a 64 KiB block, in
    /// blocks: a 4 MiB piece is 64 of them (`watch.rs`'s `PIECE`).
    const PIECE_BLOCKS: usize = (4 * 1024 * 1024) / PAGE;

    /// The copy of [`a_refresh_through_the_journal_does_not_look_at_a_clean_pieces_entries`]:
    /// four pieces, 256 blocks.
    const PIECES_SPAN: usize = 4 * PIECE_BLOCKS;

    /// [`Shadow::walk_stale`] of the copy's blocks `[from, to]`, the journal
    /// naming `written` as (block, the asking that last found it written),
    /// `sparse` choosing between the journal's blocks and every block of the
    /// range (the full walk: the oracle the refresh's runs, blocks and bytes
    /// are compared with): the runs it found (offsets in the copy) and what it
    /// looked at. (`Later` keeps the runs instead of taking them: no byte is
    /// copied.)
    fn walk_written(
        copy: &Shadow,
        from: usize,
        to: usize,
        now: u64,
        written: &[(usize, u64)],
        sparse: bool,
    ) -> (Vec<(usize, usize, bool)>, Walked) {
        let (at, base) = (copy.start as usize, copy.start as usize / PAGE);
        let written: Vec<(usize, u64)> = written.iter().map(|&(block, write)| (base + block, write)).collect();
        let mut later = Later::default();
        let walked = copy.walk_stale(at + from * PAGE, at + (to + 1) * PAGE, now, &written, Some(&mut later), sparse);
        (shifted(&later.runs, at), walked)
    }

    /// The runs of a `Later`, as offsets in the copy at `at`.
    fn shifted(runs: &[(usize, usize, bool)], at: usize) -> Vec<(usize, usize, bool)> {
        runs.iter().map(|&(from, to, known)| (from - at, to - at, known)).collect()
    }

    /// The blocks of the copy the runs touch, in order.
    fn blocks_of(runs: &[(usize, usize, bool)]) -> Vec<usize> {
        let mut out: Vec<usize> = runs.iter().map(|r| r.0 / PAGE).collect();
        out.dedup();
        out
    }

    /// Sixty-four blocks of which the journal names a handful written: the
    /// sparse walk copies what the walk of every block copies, and looks at the
    /// blocks the journal names, not at all sixty-four.
    #[test]
    fn the_sparse_walk_copies_the_full_walks_blocks_and_walks_only_those_written() {
        let (full, mut full_room) = copy_of();
        assert_eq!(full.start as usize, aligned(&mut full_room));
        let (sparse, mut sparse_room) = copy_of();
        assert_eq!(sparse.start as usize, aligned(&mut sparse_room));

        // The copy's first refresh: no block has a note, so both walks look at
        // all sixty-four and copy all of them, as one run of blocks never
        // copied before (the journal's few written blocks are in it).
        let (runs, walked) = walk(&full, 0, BLOCKS - 1, 2, &[3, 17, 18, 60], false);
        assert_eq!(runs, vec![(0, BLOCKS * PAGE, false)]);
        assert_eq!((walked.blocks, walked.named, walked.bytes), (BLOCKS as u64, 4, BLOCKS * PAGE));
        let (runs, walked) = walk(&sparse, 0, BLOCKS - 1, 2, &[3, 17, 18, 60], true);
        assert_eq!(runs, vec![(0, BLOCKS * PAGE, false)], "the never-taken blocks are copied");
        assert_eq!((walked.blocks, walked.named, walked.bytes), (BLOCKS as u64, 4, BLOCKS * PAGE));

        // The second: every block is taken, three are written. The walk of
        // every block looks at sixty-four, the sparse walk at three, and the
        // runs (and so the bytes) are the same. (The 4 KiB parts
        // `VICTORY_PAGE_PARTS` may cut a block's run to are cut the same way
        // in both: the same pages, the same notes.)
        let (full_runs, full_walked) = walk(&full, 0, BLOCKS - 1, 3, &[5, 31, 40], false);
        let (sparse_runs, sparse_walked) = walk(&sparse, 0, BLOCKS - 1, 3, &[5, 31, 40], true);
        assert_eq!(full_walked.blocks, BLOCKS as u64);
        assert_eq!((sparse_walked.blocks, sparse_walked.named), (3, 3), "three blocks, not sixty-four");
        assert_eq!(sparse_runs, full_runs);
        assert_eq!(sparse_walked.bytes, full_walked.bytes);
        assert_eq!(blocks_of(&sparse_runs), vec![5, 31, 40]);

        // The third, nothing written: neither copies anything, and the sparse
        // walk looks at no block at all.
        let (runs, walked) = walk(&sparse, 0, BLOCKS - 1, 4, &[], true);
        assert!(runs.is_empty());
        assert_eq!((walked.blocks, walked.bytes), (0, 0));
        let (runs, walked) = walk(&full, 0, BLOCKS - 1, 4, &[], false);
        assert!(runs.is_empty());
        assert_eq!(walked.blocks, BLOCKS as u64);
    }

    /// A block no refresh has copied is copied even though the journal does
    /// not name it: the walk of the blocks that can hold anything is the
    /// journal's blocks and the blocks without a note, and misses neither.
    #[test]
    fn a_block_never_taken_is_copied_without_a_write() {
        let (full, _full_room) = copy_of();
        let (sparse, _sparse_room) = copy_of();

        // Blocks 2 and 3 are taken; nothing else is.
        let (runs, _) = walk(&sparse, 2, 3, 2, &[], true);
        assert_eq!(runs, vec![(2 * PAGE, 4 * PAGE, false)]);
        let (runs, _) = walk(&full, 2, 3, 2, &[], false);
        assert_eq!(runs, vec![(2 * PAGE, 4 * PAGE, false)]);

        // Blocks 2 and 4 are written: block 2 is copied (written after it was
        // taken), block 4 because it was never taken. Block 3, taken and not
        // written, is looked at by neither.
        let (full_runs, full_walked) = walk(&full, 2, 4, 3, &[2, 4], false);
        let (sparse_runs, sparse_walked) = walk(&sparse, 2, 4, 3, &[2, 4], true);
        assert_eq!(full_walked.blocks, 3);
        assert_eq!((sparse_walked.blocks, sparse_walked.named), (2, 2));
        assert_eq!(sparse_runs, full_runs);
        assert_eq!(blocks_of(&sparse_runs), vec![2, 4]);
        assert!(sparse_runs.contains(&(4 * PAGE, 5 * PAGE, false)), "the never-taken block, whole");
    }

    /// Four hundred refreshes of random parts of the copy, the journal naming
    /// random blocks of them written: the three walks find the same runs, the
    /// sparse one never looks at more blocks than the full one, and the
    /// collector's never more than the sparse walk over the same journal. (The
    /// sequence is fixed: `written` is in page order, as `crate::watch::writes`
    /// gives it.)
    ///
    /// The third arm is the collector's: a copy at a title address its summaries
    /// reach, walked with the pages [`crate::watch::Journal::written_since`]
    /// hands its take ([`crate::watch::collected`]) out of a journal kept across
    /// the whole sequence — every block any step found written, with the asking
    /// that last found it written — and a second copy walked sparsely over that
    /// journal's whole list, which is what the collector is read against. A step
    /// writes a block and copies it in the same refresh, so that list is the
    /// step's writes and the history the copy has since taken: the collector
    /// looks at the first and not the second, and strictly fewer blocks than the
    /// sparse walk of the whole list at least once.
    #[test]
    fn every_refresh_of_a_random_sequence_finds_the_same_blocks() {
        let (full, _full_room) = copy_of();
        let (sparse, _sparse_room) = copy_of();
        // The generation arms, at a title address the summaries reach (a heap
        // address of this process is past them, where the collector answers with
        // the whole list), with the summaries and the switch armed for the
        // thread: `Journal::note` raises the summaries on the journal `collected`
        // builds, and the collector answers only with both on.
        let _armed = crate::watch::armed_asks_in(Vec::new(), true, true);
        let base = crate::watch::unused_span(2 * BLOCKS);
        let (generation, _generation_room) = copy_at(base * PAGE);
        let (sparse_journal, _sparse_journal_room) = copy_at((base + BLOCKS) * PAGE);
        // The journal's history across the sequence: every block found written,
        // with the asking that last found it written (`Journal::note`'s record,
        // monotone — a page keeps the asking of its last write).
        let mut history: std::collections::BTreeMap<usize, u64> = std::collections::BTreeMap::new();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut fewer = false;
        let mut fewer_generation = false;
        for step in 0..400u64 {
            let (x, y) = (next(BLOCKS), next(BLOCKS));
            let (a, b) = (x.min(y), x.max(y));
            // (None, one or two blocks written.)
            let mut written: Vec<usize> = (0..next(3)).map(|_| a + next(b - a + 1)).collect();
            written.sort_unstable();
            written.dedup();
            let now = 10 + step;
            let (full_runs, full_walked) = walk(&full, a, b, now, &written, false);
            let (sparse_runs, sparse_walked) = walk(&sparse, a, b, now, &written, true);
            assert_eq!(
                full_runs, sparse_runs,
                "step {step}: blocks {a}..={b}, written {written:?}"
            );
            assert_eq!(full_walked.bytes, sparse_walked.bytes, "step {step}");
            assert_eq!(full_walked.named, sparse_walked.named, "step {step}");
            assert!(sparse_walked.blocks <= full_walked.blocks, "step {step}");
            fewer |= sparse_walked.blocks < full_walked.blocks;

            // The third arm: this step's notes into the history, the copy's take
            // as it stands, the collector's list for the span, and the same walk
            // of it — beside the sparse walk of the journal's whole list.
            for &block in &written {
                history.insert(base + block, now);
            }
            let (from, to) = (generation.start as usize + a * PAGE, generation.start as usize + (b + 1) * PAGE);
            let taken = generation.taken(from, to);
            let pages: Vec<(usize, u64)> = history.iter().map(|(&page, &at)| (page, at)).collect();
            let collected: Vec<(usize, u64)> = crate::watch::collected(&pages, from / PAGE, to.div_ceil(PAGE), Some(&taken))
                .iter()
                .map(|&(page, at)| (page - base, at))
                .collect();
            let whole: Vec<(usize, u64)> = pages.iter().map(|&(page, at)| (page - base, at)).collect();
            let (generation_runs, generation_walked) = walk_written(&generation, a, b, now, &collected, true);
            let (_, sparse_journal_walked) = walk_written(&sparse_journal, a, b, now, &whole, true);
            assert_eq!(
                generation_runs, full_runs,
                "step {step}: the collector's blocks are the ones written since the take"
            );
            assert_eq!(generation_walked.bytes, full_walked.bytes, "step {step}");
            assert_eq!(generation_walked.copied, full_walked.copied, "step {step}");
            assert_eq!(generation_walked.named, collected.len() as u64, "step {step}: the collector's own list");
            assert!(generation_walked.named <= sparse_journal_walked.named, "step {step}");
            assert!(
                generation_walked.blocks <= sparse_walked.blocks,
                "step {step}: the collector looks at no more blocks than the journal's list"
            );
            assert!(
                generation_walked.blocks <= sparse_journal_walked.blocks,
                "step {step}: and no more than the sparse walk of the journal it was collected from"
            );
            fewer_generation |= generation_walked.blocks < sparse_journal_walked.blocks;
        }
        assert!(fewer, "the sparse walk looked at fewer blocks at least once");
        assert!(
            fewer_generation,
            "the collector looked at fewer blocks than the journal's list at least once"
        );
    }

    /// The blocks a refresh copies are the blocks of the runs it leaves, not
    /// the blocks it looked at: a new copy copies every block it visits, a
    /// partially stale one only those of its runs, and a refresh with nothing
    /// to take copies none. (The count is per block however `by_parts` cuts a
    /// run, so a run's pieces never count it twice.)
    #[test]
    fn a_refresh_counts_the_blocks_its_runs_copy() {
        let (full, _full_room) = copy_of();
        let (sparse, _sparse_room) = copy_of();

        // The first refresh: no block has a note, so both walks copy all
        // sixty-four of the sixty-four they visit.
        let (_, wide) = walk(&full, 0, BLOCKS - 1, 2, &[], false);
        let (_, thin) = walk(&sparse, 0, BLOCKS - 1, 2, &[], true);
        assert_eq!((wide.blocks, wide.copied), (BLOCKS as u64, BLOCKS as u64), "a first refresh copies what it visits");
        assert_eq!(thin.copied, wide.copied, "the sparse walk copies the same blocks");

        // Three blocks written since they were taken: three copied, of the
        // three the sparse walk looks at and the sixty-four the full one does.
        let (full_runs, full_walked) = walk(&full, 0, BLOCKS - 1, 3, &[5, 31, 40], false);
        let (sparse_runs, sparse_walked) = walk(&sparse, 0, BLOCKS - 1, 3, &[5, 31, 40], true);
        assert_eq!(sparse_runs, full_runs);
        assert_eq!((sparse_walked.copied, full_walked.copied), (3, 3), "three runs, three blocks");
        assert_eq!(full_walked.blocks, BLOCKS as u64);
        assert_eq!(sparse_walked.blocks, 3);
        assert!(full_walked.copied <= full_walked.blocks);
        assert!(sparse_walked.copied <= sparse_walked.blocks);

        // Nothing written since, nothing to copy: no block counted.
        let (runs, quiet) = walk(&sparse, 0, BLOCKS - 1, 4, &[], true);
        assert!(runs.is_empty(), "no runs");
        assert_eq!((quiet.blocks, quiet.copied), (0, 0), "nothing visited, nothing copied");
    }

    /// Two refreshes of a copy through [`Shadow::update_gap`], which asks
    /// [`crate::watch::writes`] for the journal's pages and hands its list to
    /// the walk: blocks 3, 17 and 18 are found written at the first asking,
    /// which also takes 0..=49 at it; block 40 at the second; 50..=63 no
    /// refresh has taken. The second refresh copies block 40 and the fourteen
    /// never taken, and looks at no block the journal's three old notes name —
    /// fifteen blocks, not the eighteen a walk makes of every block the journal
    /// names however old its note.
    ///
    /// The notes are the journal's own: a fixture's kernel answer, noted and
    /// summarised by `writes`, which is where T006's collector sits and takes
    /// the copy's page notes from (`docs/knowledge-base/t021-dirty-index-decision.md`
    /// 7.1). The summaries are kept, as a run keeps them (6.1), and
    /// `VICTORY_GENERATION_WALK` is on, as a run has it unless it is `0` (6.5).
    #[test]
    fn a_refresh_through_the_journal_visits_only_blocks_written_since_the_take() {
        assert!(sparse_walk(), "the refresh walks sparsely unless VICTORY_SPARSE_WALK=0");
        assert!(
            !std::env::var_os("VICTORY_GENERATION_WALK").is_some_and(|v| v == "0"),
            "this test measures the walk VICTORY_GENERATION_WALK=0 turns off"
        );
        let (thin, _thin_room) = copy_at(TITLE);
        let (full, _full_room) = copy_at(TITLE + BLOCKS * PAGE);
        let at = thin.start as usize;
        let base = at / PAGE;

        // The two askings' answers, as a kernel gives them (page numbers): the
        // first span's three blocks found written at it, the second's one found
        // written after the first took.
        let pages = |blocks: &[usize]| -> Vec<(usize, u16)> { blocks.iter().map(|&block| (base + block, u16::MAX)).collect() };
        let (first, first_runs, second, second_runs) = {
            let _armed = crate::watch::armed_asks(vec![
                (base, base + 50, pages(&[3, 17, 18])),
                (base, base + BLOCKS, pages(&[40])),
            ]);
            // (Nothing is taken: `Later` keeps the runs, and no byte is copied.)
            let mut later = Later::default();
            let first = thin.update_gap(at, at + 50 * PAGE, Some(&mut later));
            let first_runs = std::mem::take(&mut later.runs);
            let second = thin.update_gap(at, at + BLOCKS * PAGE, Some(&mut later));
            let second_runs = std::mem::take(&mut later.runs);
            (first, first_runs, second, second_runs)
        };

        // The oracle: a copy in the same state — 0..=49 taken at asking 2, the
        // rest never taken — walked block by block over a journal of the same
        // notes (block 40's asking past the take, the other three's at it).
        let _take = walk_written(&full, 0, 49, 2, &[], true);
        let (oracle_runs, oracle) = walk_written(&full, 0, BLOCKS - 1, 3, &[(3, 1), (17, 1), (18, 1), (40, u64::MAX)], false);

        assert_eq!((first.1, first.2), (50, 50), "the first refresh takes what it visits");
        assert_eq!(first.0, 50 * PAGE);
        assert_eq!(shifted(&first_runs, at), vec![(0, 50 * PAGE, false)]);
        let runs = shifted(&second_runs, at);
        assert_eq!(runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(second.2, oracle.copied, "and the same blocks");
        assert_eq!(second.0, oracle.bytes, "and the same bytes");
        assert!(runs.contains(&(50 * PAGE, BLOCKS * PAGE, false)), "the never-taken tail, whole");
        assert_eq!(
            second.1, 15,
            "the three the journal names and the copy took after they were written (3, 17, 18) are \
             not visited: the fourteen never taken and block 40, fifteen blocks, not the walk's eighteen"
        );
    }

    /// A copy of four 4 MiB pieces — 256 blocks — whose first refresh finds
    /// blocks 0..=191 (the first three pieces) written, at the asking that also
    /// takes the whole copy, and whose second finds blocks 192 and 255 (the
    /// fourth piece) written: the refresh copies those two, and the collector
    /// does not look at one entry of the three clean pieces — their stamps say
    /// they have had nothing since the take, and the span's 192 old notes are
    /// never materialized (T021 §3.1, §7.6).
    ///
    /// The visits are the same with a filter or a descent, so the count is the
    /// only thing that tells the two apart: [`crate::watch::counting_entries`]
    /// counts the journal's `written` entries the collector examines — every
    /// entry of the span for a filter, the two the fourth piece names for a
    /// descent. The stamps of blocks, pieces and regions are not entries: a
    /// descent may read the 64 blocks of the one dirty piece.
    ///
    /// Its span is a fixture's own: [`crate::watch::unused_span`] hands out one
    /// no note of the journal is in, and the oracle's copy is the half after it,
    /// so what the two refreshes make is the span's whole history whatever the
    /// harness ran before them — the fixed title addresses of these tests are
    /// each other's neighbours.
    #[test]
    fn a_refresh_through_the_journal_does_not_look_at_a_clean_pieces_entries() {
        assert!(sparse_walk(), "the refresh walks sparsely unless VICTORY_SPARSE_WALK=0");
        assert!(
            !std::env::var_os("VICTORY_GENERATION_WALK").is_some_and(|v| v == "0"),
            "this test measures the walk VICTORY_GENERATION_WALK=0 turns off"
        );
        // (A span no note is in yet, the oracle's half beside it: the two
        // refreshes below are the span's whole history.)
        let first_page = crate::watch::unused_span(2 * PIECES_SPAN);
        let (thin, _thin_room) = copy_span(first_page * PAGE, PIECES_SPAN);
        let (full, _full_room) = copy_span((first_page + PIECES_SPAN) * PAGE, PIECES_SPAN);
        let (at, base) = (thin.start as usize, thin.start as usize / PAGE);
        let pages = |blocks: &[usize]| -> Vec<(usize, u16)> { blocks.iter().map(|&block| (base + block, u16::MAX)).collect() };
        let span = (base, base + PIECES_SPAN);
        assert!(
            crate::watch::no_notes(span.0, span.1),
            "a note of another fixture is in the span before its first refresh"
        );

        // The first refresh: three pieces' notes, and all 256 blocks taken at
        // that asking (nothing had been).
        let (first, first_runs) = {
            let old: Vec<usize> = (0..3 * PIECE_BLOCKS).collect();
            let _armed = crate::watch::armed_asks(vec![(span.0, span.1, pages(old.as_slice()))]);
            let mut later = Later::default();
            let first = thin.update_gap(at, at + PIECES_SPAN * PAGE, Some(&mut later));
            (first, std::mem::take(&mut later.runs))
        };
        // The second: two notes, both in the fourth piece, and the collector's
        // looks at the journal's entries counted.
        let (second, second_runs, examined) = {
            let _armed = crate::watch::armed_asks(vec![(span.0, span.1, pages(&[3 * PIECE_BLOCKS, PIECES_SPAN - 1]))]);
            let counted = crate::watch::counting_entries();
            let mut later = Later::default();
            let second = thin.update_gap(at, at + PIECES_SPAN * PAGE, Some(&mut later));
            (second, std::mem::take(&mut later.runs), counted.examined())
        };

        // The oracle: a copy in the same state — all 256 taken at asking 2 —
        // walked over every block with the fourth piece's two notes.
        let _take = walk_written(&full, 0, PIECES_SPAN - 1, 2, &[], true);
        let (oracle_runs, oracle) =
            walk_written(&full, 0, PIECES_SPAN - 1, 3, &[(3 * PIECE_BLOCKS, u64::MAX), (PIECES_SPAN - 1, u64::MAX)], false);

        assert_eq!((first.1, first.2), (PIECES_SPAN as u64, PIECES_SPAN as u64), "the first refresh takes what it visits");
        assert_eq!(first.0, PIECES_SPAN * PAGE);
        assert_eq!(shifted(&first_runs, at), vec![(0, PIECES_SPAN * PAGE, false)]);
        let runs = shifted(&second_runs, at);
        assert_eq!((second.1, second.2), (2, 2), "the two the fourth piece's notes name, and no other");
        assert_eq!(runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(second.2, oracle.copied, "and the same blocks");
        assert_eq!(second.0, oracle.bytes, "and the same bytes");
        assert_eq!(runs.len(), 2, "one run a block, apart");
        assert!(
            examined <= 2,
            "the collector looked at {examined} entries of the journal's `written` for the span: the \
             two the fourth piece's notes name, not the 192 the three clean pieces hold"
        );
    }

    /// The two sides of the collector's cutoff, one refresh each: a block whose
    /// own stamp is newer than a range's, with the note between them; a block
    /// whose range's stamp is newer than its own, the note between; and a block
    /// never taken on its own (stamp 0) that the range's take holds. None of the
    /// three is visited — each note is a write the copy already holds — and a
    /// fourth block, written after the copy took it, is copied in the first. A
    /// collector that weighed the range alone, the page alone, or their least
    /// visits at least one of the three: `max` of the two is the whole test.
    ///
    /// The copy's notes are set by hand between the refreshes ([`notes_of`]),
    /// against the asking the journal itself gave the take: the sides are put
    /// relative to it, never guessed.
    #[test]
    fn a_refresh_through_the_journal_takes_the_greater_of_a_blocks_stamp_and_the_ranges() {
        assert!(sparse_walk(), "the refresh walks sparsely unless VICTORY_SPARSE_WALK=0");
        assert!(
            !std::env::var_os("VICTORY_GENERATION_WALK").is_some_and(|v| v == "0"),
            "this test measures the walk VICTORY_GENERATION_WALK=0 turns off"
        );
        assert!(
            crate::watch::light(),
            "the range's asking is read only with VICTORY_LIGHT_REFRESH on: the cases below weigh a \
             range note against a block's own, and with it off both sides are 0 — the test would \
             pass without weighing anything"
        );
        const SPAN: usize = 8;
        let first_page = crate::watch::unused_span(2 * SPAN);
        let (thin, _thin_room) = copy_span(first_page * PAGE, SPAN);
        let (full, _full_room) = copy_span((first_page + SPAN) * PAGE, SPAN);
        let (at, base) = (thin.start as usize, thin.start as usize / PAGE);
        let pages = |blocks: &[usize]| -> Vec<(usize, u16)> { blocks.iter().map(|&block| (base + block, u16::MAX)).collect() };
        let span = (base, base + SPAN);
        assert!(
            crate::watch::no_notes(span.0, span.1),
            "a note of another fixture is in the span before its first refresh"
        );

        // The take that gives all eight blocks a stamp of their own, at one
        // asking, nothing written: the askings below are put against it.
        let (taken, taken_runs) = {
            let _armed = crate::watch::armed_asks(vec![(span.0, span.1, Vec::new())]);
            let mut later = Later::default();
            let taken = thin.update_gap(at, at + SPAN * PAGE, Some(&mut later));
            (taken, shifted(&later.runs, at))
        };
        assert_eq!((taken.1, taken.2), (SPAN as u64, SPAN as u64), "the first refresh takes what it visits");
        assert_eq!(taken_runs, vec![(0, SPAN * PAGE, false)]);
        let asking = stamp_of(&thin, 0);
        assert!(asking != 0, "the copy's blocks carry the asking they were taken at");
        // (An asking past any the journal reaches here, so a stamp set to it is
        // newer than every note of this fixture.)
        let newer = asking + 1_000_000;

        // A case's notes: every block at the take's asking, but those named.
        let notes = |over: &[(usize, u64)]| -> Vec<(usize, u64)> {
            let mut all: Vec<(usize, u64)> = (0..SPAN).map(|block| (block, asking)).collect();
            for &(block, stamp) in over {
                all[block] = (block, stamp);
            }
            all
        };
        // One refresh with those notes on the copy, the journal told of the
        // blocks `written` names, and the runs it left.
        let refresh = |written: &[usize], of: &[(usize, u64)], ranged: Option<u64>| {
            notes_of(&thin, of, ranged);
            let _armed = crate::watch::armed_asks(vec![(span.0, span.1, pages(written))]);
            let mut later = Later::default();
            let walked = thin.update_gap(at, at + SPAN * PAGE, Some(&mut later));
            (walked, shifted(&later.runs, at))
        };

        // (a) Block 1's own stamp is `newer`, the range's `asking`, and the note
        // falls between them: the range alone would visit it. Block 2 was taken
        // at `asking` and written after: it is copied.
        let case = notes(&[(1, newer), (2, asking)]);
        let (first, first_runs) = refresh(&[1, 2], case.as_slice(), Some(asking));
        notes_of(&full, case.as_slice(), Some(asking));
        let (oracle_runs, oracle) = walk_written(&full, 0, SPAN - 1, 1, &[(1, 1), (2, u64::MAX)], false);
        assert_eq!(first_runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(first.0, oracle.bytes, "and the same bytes");
        assert_eq!(first.2, oracle.copied, "and the same blocks");
        assert_eq!(first_runs, vec![(2 * PAGE, 3 * PAGE, true)], "block 2, and only block 2");
        assert_eq!(
            (first.1, first.2),
            (1, 1),
            "one block visited and copied: block 1's own stamp (`newer`) is past its note, though the \
             range's `asking` is not — a collector weighing the range alone visits it too"
        );

        // (b) Block 3's own stamp is `asking`, the range's `newer`, and the note
        // falls between them: the page alone would visit it.
        let case = notes(&[(1, newer), (2, asking), (3, asking)]);
        let (second, second_runs) = refresh(&[3], case.as_slice(), Some(newer));
        notes_of(&full, case.as_slice(), Some(newer));
        let (oracle_runs, oracle) = walk_written(&full, 0, SPAN - 1, 1, &[(1, 1), (2, 1), (3, 1)], false);
        assert_eq!(second_runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(second.0, oracle.bytes, "and the same bytes");
        assert_eq!(second.2, oracle.copied, "and the same blocks");
        assert_eq!(
            (second.1, second.2, second.0),
            (0, 0, 0),
            "nothing visited, nothing copied: the range's `newer` holds block 3, though its own stamp \
             (`asking`) does not — a collector weighing the page alone visits it"
        );

        // (c) Block 4 was never taken on its own (stamp 0) and the range's
        // `newer` holds it: dropping the range leaves 0, which every write is
        // after.
        let case = notes(&[(1, newer), (2, asking), (3, asking), (4, 0)]);
        let (third, third_runs) = refresh(&[4], case.as_slice(), Some(newer));
        notes_of(&full, case.as_slice(), Some(newer));
        let (oracle_runs, oracle) = walk_written(&full, 0, SPAN - 1, 1, &[(1, 1), (2, 1), (3, 1), (4, 1)], false);
        assert_eq!(third_runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(third.0, oracle.bytes, "and the same bytes");
        assert_eq!(third.2, oracle.copied, "and the same blocks");
        assert_eq!(
            (third.1, third.2, third.0),
            (0, 0, 0),
            "nothing visited: block 4's stamp of 0 is a block the range's `newer` has taken, not one \
             never taken — dropping the ranged term visits it"
        );
    }

    /// The two ways a run turns the collector off — `VICTORY_GENERATION_WALK=0`
    /// and the summaries not kept — one fixture each, beside the switch on: a
    /// copy of eight blocks whose first refresh notes blocks 1 and 3 and takes
    /// all of them, and whose second notes block 5. On, only block 5 is visited
    /// and copied; off, the journal's whole list is handed over — 1, 3 and 5
    /// visited, and still only 5 copied, so the runs, the blocks copied and the
    /// bytes are the same three ways, and the walk's.
    ///
    /// Each mode is asked for on the thread that runs it
    /// ([`crate::watch::armed_asks_in`]), never through the environment or a
    /// switch read once, and its own span and copies come from the unused_span
    /// fixture: the summaries-off fixture's notes are not summarized, and the
    /// span a later fixture takes has no note in it.
    #[test]
    fn a_refresh_with_the_collector_off_or_the_summaries_not_kept_hands_over_the_journals_list() {
        assert!(sparse_walk(), "the refresh walks sparsely unless VICTORY_SPARSE_WALK=0");
        // One fixture of the mode: its own span and copies, the take that notes
        // blocks 1 and 3, the refresh that notes block 5 — the refresh's counts
        // and runs, and the walk's over the same notes.
        let run = |summaries: bool, generation: bool| {
            const SPAN: usize = 8;
            let first_page = crate::watch::unused_span(2 * SPAN);
            let (thin, _thin_room) = copy_span(first_page * PAGE, SPAN);
            let (full, _full_room) = copy_span((first_page + SPAN) * PAGE, SPAN);
            let (at, base) = (thin.start as usize, thin.start as usize / PAGE);
            let pages = |blocks: &[usize]| -> Vec<(usize, u16)> { blocks.iter().map(|&block| (base + block, u16::MAX)).collect() };
            let span = (base, base + SPAN);
            assert!(
                crate::watch::no_notes(span.0, span.1),
                "a note of another fixture is in the span before its first refresh"
            );
            // The take: blocks 1 and 3 written at it, all eight taken at it.
            let (taken, taken_runs) = {
                let _armed = crate::watch::armed_asks_in(vec![(span.0, span.1, pages(&[1, 3]))], summaries, generation);
                let mut later = Later::default();
                let taken = thin.update_gap(at, at + SPAN * PAGE, Some(&mut later));
                (taken, shifted(&later.runs, at))
            };
            assert_eq!((taken.1, taken.2), (SPAN as u64, SPAN as u64), "the first refresh takes what it visits");
            assert_eq!(taken_runs, vec![(0, SPAN * PAGE, false)]);
            let asking = stamp_of(&thin, 0);
            // The refresh: block 5 written after the take, the rest not.
            let (refresh, refresh_runs) = {
                let _armed = crate::watch::armed_asks_in(vec![(span.0, span.1, pages(&[5]))], summaries, generation);
                let mut later = Later::default();
                let refresh = thin.update_gap(at, at + SPAN * PAGE, Some(&mut later));
                (refresh, shifted(&later.runs, at))
            };
            // The oracle: every block walked over the take's notes and the three.
            let stamps: Vec<(usize, u64)> = (0..SPAN).map(|block| (block, asking)).collect();
            notes_of(&full, stamps.as_slice(), None);
            let (oracle_runs, oracle) = walk_written(&full, 0, SPAN - 1, 1, &[(1, 1), (3, 1), (5, u64::MAX)], false);
            (refresh, refresh_runs, oracle_runs, oracle)
        };

        // On: the collector's own answer, the block written since the take alone.
        let (on, on_runs, oracle_runs, oracle) = run(true, true);
        assert_eq!((on.1, on.2), (1, 1), "the collector visits and copies the new block alone");
        assert_eq!(on_runs, vec![(5 * PAGE, 6 * PAGE, true)], "block 5, and only block 5");
        assert_eq!(on_runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(on.0, oracle.bytes, "and the same bytes");
        assert_eq!(on.2, oracle.copied, "and the same blocks");

        // The switch off: the journal's list, old notes and all, the same one
        // block copied out of it.
        let (off, off_runs, oracle_runs, oracle) = run(true, false);
        assert_eq!((off.1, off.2), (3, 1), "every block the journal names — 1, 3 and 5 — and only 5 copied");
        assert_eq!(off_runs, vec![(5 * PAGE, 6 * PAGE, true)], "block 5, and only block 5");
        assert_eq!(off_runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(off.0, oracle.bytes, "and the same bytes");
        assert_eq!(off.2, oracle.copied, "and the same blocks");

        // The summaries not kept: the same list, and the same answer.
        let (bare, bare_runs, oracle_runs, oracle) = run(false, true);
        assert_eq!((bare.1, bare.2), (3, 1), "every block the journal names — 1, 3 and 5 — and only 5 copied");
        assert_eq!(bare_runs, vec![(5 * PAGE, 6 * PAGE, true)], "block 5, and only block 5");
        assert_eq!(bare_runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(bare.0, oracle.bytes, "and the same bytes");
        assert_eq!(bare.2, oracle.copied, "and the same blocks");
    }

    /// The pages a refresh hands `parts_written` are the ones it copied again —
    /// not the journal's old notes, and not the blocks it never took: a block
    /// taken at one asking and written in one 4 KiB part at the next is the
    /// walk's whole `again_at`, and the run it cuts is that part alone
    /// (`docs/knowledge-base/t021-dirty-index-decision.md` 7.3).
    #[test]
    fn a_refresh_hands_parts_written_only_the_pages_it_copied() {
        assert!(sparse_walk(), "the refresh walks sparsely unless VICTORY_SPARSE_WALK=0");
        assert!(
            std::env::var_os("VICTORY_PAGE_PARTS").is_none_or(|v| v != "0"),
            "a page's parts are kept unless VICTORY_PAGE_PARTS=0"
        );
        const SPAN: usize = 8;
        // (A page's 4 KiB part, and the one written: 8192..12288 of the page.)
        const PART: usize = PAGE / 16;
        const WRITTEN: u16 = 1 << 2;
        let base = crate::watch::unused_span(SPAN);
        assert!(
            crate::watch::no_notes(base, base + SPAN),
            "a note of another fixture is in the span before its first refresh"
        );
        // (The oracle is a second copy of the same title memory: the parts a run
        // is cut by are the journal's notes of its pages.)
        let (thin, _thin_room) = copy_span(base * PAGE, SPAN);
        let (oracle, _oracle_room) = copy_span(base * PAGE, SPAN);
        let at = thin.start as usize;

        // The take, at the journal's own asking (the askings are the journal's,
        // not this fixture's): blocks 1 and 3 written whole, blocks 0..=5 taken,
        // 6 and 7 never. Only thin takes — a second `update_gap` for the oracle
        // would note blocks 1 and 3 again at a later asking, and thin's refresh
        // would then find them written after the take this refresh measured.
        let (copied, visited, blocks) = {
            let _armed = crate::watch::armed_asks_in(
                vec![(base, base + 6, vec![(base + 1, u16::MAX), (base + 3, u16::MAX)])],
                true,
                true,
            );
            let mut later = Later::default();
            thin.update_gap(at, at + 6 * PAGE, Some(&mut later))
        };
        assert_eq!((copied, visited, blocks), (6 * PAGE, 6, 6), "the take copies what it visits");
        // (The oracle's notes are thin's, not a take of its own: they are what a
        // second copy of this memory holds after that one take, and no note of
        // the journal's is made for it. thin took with `Later`, so it noted no
        // range: the oracle's are the default.)
        {
            let thin_notes = thin.copied.lock().unwrap_or_else(|e| e.into_inner());
            let mut oracle_notes = oracle.copied.lock().unwrap_or_else(|e| e.into_inner());
            oracle_notes.pages.clone_from(&thin_notes.pages);
            oracle_notes.untaken = thin_notes.untaken;
            oracle_notes.ranges = Ranged::default();
        }

        // The refresh, at a later asking: block 5 written in one 4 KiB part.
        // The collector drops the notes of 1 and 3 (taken at that asking), so
        // the walk copies block 5 in part, and 6 and 7 whole because they were
        // never taken.
        let (runs, again, counts) = {
            let recorded = recorded_again();
            let _armed = crate::watch::armed_asks_in(vec![(base, base + SPAN, vec![(base + 5, WRITTEN)])], true, true);
            let mut later = Later::default();
            let counts = thin.update_gap(at, at + SPAN * PAGE, Some(&mut later));
            (shifted(&later.runs, at), recorded.pages(), counts)
        };
        // (The recorder is dropped with the block above: the oracle's walk
        // records nothing, and the assertions below are made with it gone.)
        assert_eq!(again, vec![base + 5], "the pages `parts_written` was handed: the copied one alone");
        assert_eq!(
            runs,
            vec![
                (5 * PAGE + 2 * PART, 5 * PAGE + 3 * PART, true),
                (6 * PAGE, 8 * PAGE, false),
            ],
            "the part's run, and the never-taken blocks'"
        );
        assert_eq!(counts, (2 * PAGE + PART, 3, 3), "the bytes, the blocks visited and copied");

        // The full walk over the same notes is the oracle: the same runs, bytes
        // and blocks, cut to the same part. Its write is derived from the take
        // the oracle holds (thin's) — the askings are the journal's, so neither
        // it nor the refresh's is a number this fixture can name.
        let taken = stamp_of(&oracle, 5);
        assert!(taken != 0, "the oracle's take copied block 5");
        let write = taken + 1;
        let (oracle_runs, oracle_walked) = walk_written(&oracle, 0, SPAN - 1, write, &[(5, write)], false);
        assert_eq!(runs, oracle_runs, "the refresh copies the walk's runs");
        assert_eq!(counts.0, oracle_walked.bytes);
        assert_eq!(counts.2, oracle_walked.copied);
    }

    /// §7.5: a span that reaches past the summaries' limit is answered with the
    /// journal's whole list — never an empty or a filtered one. (The walk is not
    /// run over it: the span is 64 GiB of pages, and what a walk does with a
    /// list is the other fixtures' subject — the list is the whole of this
    /// guard.)
    #[test]
    fn a_span_past_the_summary_limit_is_answered_with_the_journals_list() {
        let _armed = crate::watch::armed_asks_in(Vec::new(), true, true);
        let base = crate::watch::unused_span(8);
        let limit = crate::watch::blocks_limit();
        let replay = crate::watch::Replay::new(&[(base + 1, 10), (base + 2, 20)]);
        // (Every block of the span taken at the first asking: a collector that
        // filtered these would keep the one written after the take and drop the
        // other, and one that gave up would answer with nothing.)
        let taken = crate::watch::Taken::new(base, vec![10; 8], 0);
        let list = replay.collect(base, limit + 1, Some(&taken));
        assert_eq!(list, vec![(base + 1, 10), (base + 2, 20)], "the journal's whole list");
        assert_eq!(list, replay.raw(base, limit + 1), "the list today's walk is handed");
    }

    /// §7.5: a `block_last` that does not reach the span is answered with the
    /// journal's whole list, never a shorter one — and the walk given that list
    /// still copies the block written since the take.
    #[test]
    fn a_block_summary_that_does_not_reach_the_span_is_answered_with_the_journals_list() {
        let _armed = crate::watch::armed_asks_in(Vec::new(), true, true);
        let base = crate::watch::unused_span(8);
        let mut replay = crate::watch::Replay::new(&[(base + 1, 10), (base + 2, 20)]);
        // (The block summaries cut before the span's end: the pages the notes are
        // of kept none of their askings.)
        replay.shorten_block_last(base + 1);
        let (copy, _room) = copy_span(base * PAGE, 4);
        notes_of(&copy, &[(0, 10), (1, 10), (2, 10), (3, 10)], None);
        let from = copy.start as usize;
        let taken = copy.taken(from, from + 4 * PAGE);
        let list = replay.collect(base, base + 4, Some(&taken));
        assert_eq!(list, vec![(base + 1, 10), (base + 2, 20)], "the journal's whole list");
        assert_eq!(list, replay.raw(base, base + 4), "the list today's walk is handed");
        // (And the walk it is handed to: block 2 was written after the take and
        // is copied, block 1's write is the take's own and is not.)
        let written: Vec<(usize, u64)> = list.iter().map(|&(page, at)| (page - base, at)).collect();
        let (runs, walked) = walk_written(&copy, 0, 3, 20, &written, true);
        assert_eq!(runs, vec![(2 * PAGE, 3 * PAGE, true)], "the stale block, whole");
        assert_eq!((walked.blocks, walked.named, walked.copied), (2, 2, 1), "two named, one copied");
    }

    /// A piece is weighed by its least taken page, not by its latest: the
    /// snapshot's `since` for a piece is the minimum of its pages' takes (t021
    /// 7.6), and the piece is skipped only when nothing in it was written after
    /// every one of them was taken. One whole piece, sixty-three pages taken at
    /// 10 and one at 20; the journal names a page taken at 10 and written at 15,
    /// and the page taken at 20 written at its own take. Weighed by the least
    /// take (10) the piece is descended and the page written at 15 is collected;
    /// by the latest take (20) it would be skipped whole, and the answer would
    /// be empty.
    #[test]
    fn a_piece_is_weighed_by_its_least_taken_page() {
        let _armed = crate::watch::armed_asks_in(Vec::new(), true, true);
        const PIECE: usize = 64;
        // (The page taken later, and the one written between the two takes.)
        const LATE: usize = 40;
        const STALE: usize = 8;
        let base = crate::watch::unused_span(PIECE);
        let (copy, _room) = copy_span(base * PAGE, PIECE);
        let mut notes: Vec<(usize, u64)> = (0..PIECE).map(|block| (block, 10)).collect();
        notes[LATE].1 = 20;
        notes_of(&copy, &notes, None);
        let from = copy.start as usize;
        let taken = copy.taken(from, from + PIECE * PAGE);
        let replay = crate::watch::Replay::new(&[(base + STALE, 15), (base + LATE, 20)]);
        let list = replay.collect(base, base + PIECE, Some(&taken));
        assert_eq!(list, vec![(base + STALE, 15)], "the page written after its own take, and no other");
        // (And the walk it is handed to copies that page.)
        let written: Vec<(usize, u64)> = list.iter().map(|&(page, at)| (page - base, at)).collect();
        let (runs, walked) = walk_written(&copy, 0, PIECE - 1, 21, &written, true);
        assert_eq!(runs, vec![(STALE * PAGE, (STALE + 1) * PAGE, true)], "the stale page, whole");
        assert_eq!((walked.blocks, walked.named, walked.copied), (1, 1, 1), "one named, one copied");
    }
}

impl Shadow {
    /// Copies the pages of `[from, to)` written after their last copy
    /// (`written`: last writes by page, in page order; `now`: this
    /// asking), whole pages within the buffer.
    ///
    /// The walk looks at the blocks it can find anything in, and not at every
    /// 64 KiB block of the range ([`Shadow::walk_stale`]; `VICTORY_SPARSE_WALK=0`
    /// for the full scan): a frame walked 66,406 blocks of the big heap's 182 MB
    /// copies and copied 580 of them, 17.5 ms of its 31 ms of copies.
    ///
    /// Returns the bytes it found to copy and the blocks it visited and
    /// copied ([`Walked`]), the two counts the per-range line keeps.
    fn copy_stale(&self, from: usize, to: usize, now: u64, written: &[(usize, u64)], later: Option<&mut Later>) -> Walked {
        let walked = self.walk_stale(from, to, now, written, later, sparse_walk());
        #[cfg(feature = "diagnostics")]
        {
            use crate::copystat::{C, add};
            add(C::BlocksWalked, walked.blocks);
            add(C::BlocksWritten, walked.named);
        }
        walked
    }


    /// [`Shadow::copy_stale`]: the walk itself, `sparse` choosing between the
    /// blocks a range can hold anything in and every block of it.
    ///
    /// A block is copied when it was never taken or written after it was
    /// taken (`taken == 0 || write > taken`), so the blocks a range can copy
    /// are exactly the journal's `written` blocks and the blocks with no note
    /// yet; every other block only ends a run, and is copied by neither walk.
    /// The blocks of both are seen in page order and each block is decided by
    /// the same test, so the runs and the bytes are the same.
    ///
    /// The blocks with no note are the ones no refresh of the copy has copied
    /// yet: the copy is new, or the range is a part of it that no refresh took
    /// whole. A page note is never cleared, so the copy only ever has fewer of
    /// them (`CopyNotes::untaken`, 0 for a copy that was taken whole once,
    /// which is every copy after a frame or two), and a range note holding the
    /// span (`ranged`) says every block of it is taken: then there are none to
    /// look for, and the walk is the journal's blocks alone.
    fn walk_stale(
        &self,
        from: usize,
        to: usize,
        now: u64,
        written: &[(usize, u64)],
        later: Option<&mut Later>,
        sparse: bool,
    ) -> Walked {
        let base = self.start as usize / PAGE;
        // (One job a copy is what keeps this lock from being taken twice on one
        // thread — a flush hands a copy's runs to one job, `Batch`: `runs-hang.md`.
        // If that ever stops being so, say it instead of waiting for ever: the
        // job another run of this copy would need is what `wide`'s own drain runs.)
        if pages_mine() == self.id {
            // (The deadlock run27 froze in, said instead: `runs-hang.md`.)
            static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let said = SAID.fetch_add(1, Ordering::Relaxed) + 1;
            if said <= 8 || said.is_power_of_two() {
                tracing::error!(
                    copy = self.id,
                    span = format_args!("{from:#x}..{to:#x}"),
                    "a refresh of a copy re-enters the copy's own page notes on the one thread: a second job of that copy is in the air (VICTORY_REFRESH_RUNS hands one job per copy; runs-hang.md)"
                );
            }
        }
        let mut copied = Pages::new(self.copied.lock().unwrap_or_else(|e| e.into_inner()), self.id);
        // Pages the range holds in part are never noted in `copied`, and
        // were copied again at every refresh of the range, written or not:
        // of the heap's buffer views alone two ends for each of 4,400
        // copies, every frame. A range that was taken whole, and not written
        // since, is as it was.
        let ranged = if crate::watch::light() { copied.ranged(from, to) } else { 0 };
        let (mut runs, mut run) = (Vec::new(), None::<(usize, bool)>);
        // Pages taken before and written since: in the order of their runs.
        let mut again_at: Vec<(usize, u64)> = Vec::new();
        let (first, last) = (from / PAGE, (to - 1) / PAGE);
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        // Where the open run ends: the page after the last block it holds.
        let mut run_end = 0;
        let mut walked = Walked {
            bytes: 0,
            blocks: 0,
            named: written.iter().filter(|&&(p, _)| (first..=last).contains(&p)).count() as u64,
            copied: 0,
        };
        {
            // One block of the walk, in page order: `write` is the journal's
            // last write of it (0: none). A block that is not copied closes
            // the run in front of it, which the drivers skip over.
            let mut visit = |copied: &mut CopyNotes, page: usize, write: u64| {
                walked.blocks += 1;
                if let Some((first, known)) = run
                    && run_end != page
                {
                    runs.push(((first * PAGE).max(from), (run_end * PAGE).min(to), known));
                    run = None;
                }
                let at = copied.pages[page - base];
                let taken = at.max(ranged);
                if taken == 0 || write > taken {
                    // A page only partly in the range is copied in part: it
                    // stays stale for the rest. (A note once raised is never
                    // lowered, so the copy's count of blocks with none only
                    // falls: `CopyNotes::untaken`.)
                    if (page * PAGE).max(start) >= from && ((page + 1) * PAGE).min(end) <= to {
                        if at == 0 {
                            copied.untaken -= 1;
                        }
                        copied.pages[page - base] = now;
                    }
                    // Cut where pages taken before meet pages never taken.
                    let again = taken != 0;
                    if again {
                        again_at.push((page, taken));
                    }
                    if let Some((first, known)) = run
                        && known != again
                    {
                        runs.push(((first * PAGE).max(from), (page * PAGE).min(to), known));
                        run = None;
                    }
                    run.get_or_insert((page, again));
                    run_end = page + 1;
                }
            };
            if sparse {
                // The journal's blocks and the blocks never taken, as one list
                // in page order: the only blocks either walk copies. (A range
                // note holding the span says every block of it is taken, and a
                // copy with no block left untaken has none anywhere: then
                // neither is looked for, which is every copy in the steady
                // state.)
                let never = if ranged == 0 && copied.untaken != 0 {
                    never_taken(&copied.pages, base, first, last)
                } else {
                    Vec::new()
                };
                let mut never = never.into_iter().peekable();
                let mut named = written.iter().filter(|&&(p, _)| (first..=last).contains(&p)).peekable();
                loop {
                    let next = match (never.peek().copied(), named.peek().map(|&&(p, _)| p)) {
                        (Some(p), Some(q)) => Some(p.min(q)),
                        (Some(p), None) => Some(p),
                        (None, Some(q)) => Some(q),
                        (None, None) => None,
                    };
                    let Some(page) = next else {
                        break;
                    };
                    let write = if named.peek().is_some_and(|&&(p, _)| p == page) {
                        named.next().map_or(0, |&(_, w)| w)
                    } else {
                        0
                    };
                    if never.peek().is_some_and(|&p| p == page) {
                        never.next();
                    }
                    visit(&mut copied, page, write);
                }
            } else {
                // Every block of the range (`VICTORY_SPARSE_WALK=0`).
                let mut writes = written.iter().peekable();
                for page in first..=last {
                    let write = match writes.peek() {
                        Some(&&(p, w)) if p == page => {
                            writes.next();
                            w
                        }
                        _ => 0,
                    };
                    visit(&mut copied, page, write);
                }
            }
        }
        // Cut to the range: next to it shaders may be writing the copy.
        if let Some((first, known)) = run {
            runs.push(((first * PAGE).max(from), (run_end * PAGE).min(to), known));
        }
        #[cfg(test)]
        again_recorded(&again_at);
        let runs = by_parts(runs, &again_at, &crate::watch::parts_written(&again_at));
        #[cfg(any(test, feature = "diagnostics"))]
        {
            walked.copied = blocks_in(&runs);
        }
        let bytes = match later {
            Some(later) => {
                // The pages are noted as taken, as they are below before a byte
                // of them is: the taking follows, and the note of the range.
                let bytes = runs.iter().map(|r| r.1 - r.0).sum();
                later.runs.extend(runs);
                if crate::watch::light() {
                    later.ranged.push((from, to, now));
                }
                bytes
            }
            None => {
                let bytes = self.take_all(runs);
                if crate::watch::light() {
                    // All of the range is in the copy as of this asking.
                    // The notes are this thread's already (`Pages` holds their lock):
                    // our `Ranged` adds the last few and the longest, and `took` says
                    // a span's summary answer is stale from here on.
                    copied.ranges.add(from, to, now);
                    // (Published with the notes, so an ask off the mirror is the
                    // answer this thread would have given.)
                    self.publish_ranged(&copied);
                    self.took.fetch_add(1, Ordering::Relaxed);
                }
                bytes
            }
        };
        walked.bytes = bytes;
        walked
    }

    /// [`Shadow::take`] of `runs` (from, to, known), on several threads if
    /// they are long: the big heap's copy has some 4 MB of them in each of
    /// 14 refreshes a frame, on one thread while the others had nothing.
    fn take_all(&self, runs: Vec<(usize, usize, bool)>) -> usize {
        if take_fine() {
            return self.take_parts(runs, 256 << 10, 64 << 10);
        }
        self.take_parts(runs, 1 << 20, 256 << 10)
    }

    /// [`Shadow::take_all`]: on several threads from `long` bytes on, `part`
    /// bytes (whole pages) to each piece of work.
    fn take_parts(&self, runs: Vec<(usize, usize, bool)>, long: usize, part: usize) -> usize {
        let bytes = runs.iter().map(|r| r.1 - r.0).sum();
        if bytes < long || !crate::watch::light() {
            for (from, to, known) in runs {
                self.take(from, to, known);
            }
            return bytes;
        }
        let mut parts = Vec::with_capacity(bytes / part + runs.len());
        for (from, to, known) in runs {
            let mut at = from;
            while at < to {
                // Whole pages to a part.
                let next = ((at / PAGE) * PAGE + part).min(to);
                parts.push((at, next, known));
                at = next;
            }
        }
        let this = std::ptr::from_ref(self) as usize;
        // The confirmation of run27's fix (`runs-hang.md`): this thread holds
        // the copy's page notes while the work goes to the kept threads, and
        // `wide`'s own drain runs whatever job is in front of that queue. Safe
        // only while a flush hands **one job a copy** (`Batch::flush_all`,
        // `Batch::refresh_spans`): a second job of this copy in the air would
        // come back to the notes held here, on the thread holding them, and
        // wait for ever. Said once, so a run's log carries it.
        if pages_mine() == self.id {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::error!(
                    copy = self.id,
                    bytes,
                    "a copy's refresh goes wide with its own page notes held: one job a copy is what makes that safe (VICTORY_REFRESH_RUNS; runs-hang.md)"
                );
            });
        }
        wide_each(parts.len(), move |i| {
            // SAFETY: `wide_each` returns when every part is done, before
            // the borrow of `self` ends. The parts lie apart.
            let this = unsafe { &*(this as *const Shadow) };
            let (from, to, known) = parts[i];
            this.take(from, to, known);
        });
        bytes
    }

    /// What shaders wrote in `[from, to)` (offsets) was put into title memory.
    fn note_landing(&self, from: usize, to: usize) {
        let first = self.start as usize / KERNEL_PAGE;
        let pages = (self.start as usize + from) / KERNEL_PAGE - first..(self.start as usize + to).div_ceil(KERNEL_PAGE) - first;
        let mut bits = self.landings.lock().unwrap_or_else(|e| e.into_inner());
        if bits.is_empty() {
            let all = (self.start + self.len).div_ceil(KERNEL_PAGE as u64) as usize - first;
            bits.resize(all.div_ceil(64), 0);
        }
        for page in pages {
            bits[page / 64] |= 1 << (page % 64);
        }
        self.landing.store(true, Ordering::Release);
    }

    /// [`Shadow::take`] of `[from, to)`, which the copy held before and which
    /// is written since: where it may be only the landing that wrote it, the
    /// 4 KiB that title memory and the CPU's side have alike are left as they
    /// are, and nothing of them is sent ([`land_echo`]).
    fn take_landed(&self, from: usize, to: usize) -> usize {
        thread_local! {
            static TITLE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let start = self.start as usize;
        let first = start / KERNEL_PAGE;
        // Runs of pages noted, and not noted (any more).
        let mut runs: Vec<(usize, usize, bool)> = Vec::new();
        {
            let mut bits = self.landings.lock().unwrap_or_else(|e| e.into_inner());
            let mut at = from;
            while at < to {
                let next = ((at / KERNEL_PAGE + 1) * KERNEL_PAGE).min(to);
                let page = at / KERNEL_PAGE - first;
                let noted = bits.get(page / 64).is_some_and(|word| word >> (page % 64) & 1 != 0);
                // (A page looked at in part is looked at again.)
                if noted && next - at == KERNEL_PAGE {
                    bits[page / 64] &= !(1 << (page % 64));
                }
                match runs.last_mut() {
                    Some(last) if last.2 == noted && next - last.0 <= PAGE => last.1 = next,
                    _ => runs.push((at, next, noted)),
                }
                at = next;
            }
        }
        TITLE.with_borrow_mut(|title| {
            for (from, to, noted) in runs {
                if !noted {
                    self.copy(from, to);
                    continue;
                }
                title.resize(to - from, 0);
                // (Pages that are not there read as zeros.)
                crate::host::copy_mapped(title.as_mut_ptr(), from as *const u8, to - from, false);
                let mut at = from;
                while at < to {
                    let next = ((at / KERNEL_PAGE + 1) * KERNEL_PAGE).min(to);
                    let title = &title[at - from..next - from];
                    // SAFETY: inside the mapping of the copy's CPU side, which
                    // nothing else reads or writes there: no shader's range
                    // holds it, and the parts of a refresh lie apart.
                    let held = unsafe { std::slice::from_raw_parts_mut(self.data.add(at - start), next - at) };
                    if title == held {
                        ECHO[0].fetch_add((next - at) as u64, Ordering::Relaxed);
                    } else {
                        ECHO[1].fetch_add((next - at) as u64, Ordering::Relaxed);
                        held.copy_from_slice(title);
                        self.changed(at - start, next - start);
                        self.card_changed(at - start, next - start);
                    }
                    at = next;
                }
            }
        });
        to - from
    }

    /// Copies title memory `[from, to)` (inside the buffer) into the copy;
    /// `known`: the copy held it before ([`send_changed`]).
    fn take(&self, from: usize, to: usize, known: bool) -> usize {
        thread_local! {
            /// A page of title memory, as read.
            static TITLE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let Some(card) = self.card.as_ref().filter(|_| self.changes_only.load(Ordering::Relaxed) || send_changed()) else {
            if known && self.card.is_some() && card_fine() {
                return self.take_fine(from, to);
            }
            if known && self.card.is_some() && self.landing.load(Ordering::Acquire) && land_echo() && !crate::host::upcheck::on() {
                return self.take_landed(from, to);
            }
            return self.copy(from, to);
        };
        let whole = !known && card.before.lock().unwrap_or_else(|e| e.into_inner()).is_none();
        let start = self.start as usize;
        TITLE.with_borrow_mut(|title| {
            title.resize(PAGE, 0);
            let mut at = from;
            while at < to {
                let n = (PAGE - at % PAGE).min(to - at);
                let title = &mut title[..n];
                // (Pages that are not there read as zeros.)
                crate::host::copy_mapped(title.as_mut_ptr(), at as *const u8, n, false);
                // SAFETY: inside the mapping of the copy's CPU side, which
                // nothing else reads or writes there (the card copies from
                // it): no shader's range holds it, and the parts of a
                // refresh lie apart.
                let held = unsafe { std::slice::from_raw_parts_mut(self.data.add(at - start), n) };
                let was = crate::host::upcheck::on().then(|| held.to_vec());
                let runs = if whole { vec![(0, n)] } else { word_runs(at, held, title) };
                for &(a, len) in &runs {
                    held[a..a + len].copy_from_slice(&title[a..a + len]);
                    self.changed(at - start + a, at - start + a + len);
                }
                self.card_changed_runs(runs.iter().map(|&(a, len)| (at - start + a, at - start + a + len)));
                if let Some(was) = was {
                    crate::host::upcheck::note(self.id, at - start, &was, held);
                }
                SEND[0].fetch_add(n as u64, Ordering::Relaxed);
                if runs.is_empty() {
                    SEND[1].fetch_add(n as u64, Ordering::Relaxed);
                }
                SEND[2].fetch_add(runs.iter().map(|r| r.1 as u64).sum(), Ordering::Relaxed);
                SEND[3].fetch_add(runs.len() as u64, Ordering::Relaxed);
                at += n;
            }
        });
        to - from
    }

    /// [`Shadow::take`] of `[from, to)` (inside the buffer), which a copy in
    /// the card's memory held before, with [`card_fine`]: the bytes that
    /// differ from the CPU's side go into it and are noted for the card, the
    /// others are left as they are, on both sides. By page of title memory,
    /// each read once, and only within the range: next to it shaders may be
    /// writing the copy, and there the card's side is the newer one. Returns
    /// the bytes looked at, as [`Shadow::copy`] returns the bytes it took.
    fn take_fine(&self, from: usize, to: usize) -> usize {
        thread_local! {
            /// A page of title memory, as read.
            static TITLE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let start = self.start as usize;
        let check = crate::host::upcheck::on();
        // (Summed, and added once: the parts of a refresh run on several
        // threads.)
        let mut stats = [0u64; 6];
        TITLE.with_borrow_mut(|title| {
            title.resize(PAGE, 0);
            let mut at = from;
            while at < to {
                let n = (PAGE - at % PAGE).min(to - at);
                let (lo, off) = (at, at - start);
                at += n;
                stats[0] += 1;
                let title = &mut title[..n];
                if !crate::host::read_into(lo as *const u8, title) {
                    // A page of it is not there: as before (zeros for what
                    // cannot be read), and whole.
                    self.copy(lo, lo + n);
                    stats[2] += 1;
                    stats[4] += n as u64;
                    continue;
                }
                stats[5] += n as u64;
                // SAFETY: inside the mapping of the copy's CPU side, which
                // nothing else reads or writes there (the card copies from
                // it): no shader's range holds it, and the parts of a
                // refresh lie apart.
                let held = unsafe { std::slice::from_raw_parts_mut(self.data.add(off), n) };
                let runs = fine_runs(title, held);
                if runs.as_ref().is_some_and(Vec::is_empty) {
                    stats[1] += 1;
                    continue;
                }
                let was = check.then(|| held.to_vec());
                match runs {
                    Some(runs) => {
                        for &(r, m) in &runs {
                            held[r..r + m].copy_from_slice(&title[r..r + m]);
                            self.changed(off + r, off + r + m);
                        }
                        self.card_changed_runs(runs.iter().map(|&(r, m)| (off + r, off + r + m)));
                        stats[3] += runs.len() as u64;
                        stats[4] += runs.iter().map(|r| r.1 as u64).sum::<u64>();
                    }
                    None => {
                        held.copy_from_slice(title);
                        self.changed(off, off + n);
                        self.card_changed(off, off + n);
                        stats[2] += 1;
                        stats[4] += n as u64;
                    }
                }
                if let Some(was) = was {
                    crate::host::upcheck::note(self.id, off, &was, held);
                }
            }
        });
        for (i, n) in stats.into_iter().enumerate().filter(|s| s.1 != 0) {
            FINE[i].fetch_add(n, Ordering::Relaxed);
        }
        to - from
    }

    /// Copies title memory `[from, to)`, cut to the buffer, into the copy.
    fn copy(&self, from: usize, to: usize) -> usize {
        let _census = crate::census::tag();
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (from.max(start), to.min(end));
        // SAFETY: inside the mapping (`from` and `to` are within the buffer).
        let at = unsafe { self.data.add(from - start) };
        if self.card.is_some() && from < to && crate::host::upcheck::on() {
            for_pieces_of(from - start, to - start, |a, b| {
                let was = self.card_held(a, b - a);
                // SAFETY: inside the mapping, as above.
                crate::host::copy_mapped(unsafe { self.data.add(a) }, (start + a) as *const u8, b - a, false);
                crate::host::upcheck::note(self.id, a, &was, &self.card_held(a, b - a));
            });
        } else {
            crate::host::copy_mapped(at, from as *const u8, to - from, false);
        }
        // After the bytes are in: a snapshot taken meanwhile is not current.
        self.changed(from - start, to - start);
        self.card_changed(from - start, to - start);
        to - from
    }

    /// Whether shaders read and write this copy in the card's own memory
    /// ([`cards`]).
    pub(crate) fn carded(&self) -> bool {
        self.card.is_some()
    }

    /// Shaders store in it what is not declared: from here on only the dwords
    /// the title changes go up ([`by_address`]).
    pub(crate) fn keep_stores(&self) {
        self.changes_only.store(true, Ordering::Relaxed);
    }

    /// Offsets `[from, to)` go up again whole, as the CPU's side has them.
    pub(crate) fn resend(&self, from: usize, to: usize) {
        self.card_changed(from, to);
    }

    /// The CPU side's bytes at offsets `[from, to)` changed: they go to the
    /// card's side before the next submission.
    fn card_changed(&self, from: usize, to: usize) {
        self.card_changed_runs(std::iter::once((from, to)));
    }

    /// [`Shadow::card_changed`] of each of `runs`.
    fn card_changed_runs(&self, runs: impl Iterator<Item = (usize, usize)>) {
        let Some(card) = &self.card else {
            return;
        };
        let most = runs.size_hint().0;
        let mut runs = runs.filter(|r| r.0 < r.1).peekable();
        if runs.peek().is_none() {
            return;
        }
        let mut dirty = card.dirty.lock().unwrap_or_else(|e| e.into_inner());
        dirty.reserve(most);
        for (from, to) in runs {
            match dirty.last_mut() {
                Some(last) if from <= last.1 && to >= last.0 => *last = (last.0.min(from), last.1.max(to)),
                _ => dirty.push((from, to)),
            }
        }
        // (Under the lock: what takes the list sees it or finds it set.)
        card.touched.store(true, Ordering::Release);
        // (A copy that does not know itself yet is listed when it is told:
        // [`carded`].)
        if let Some(me) = card.me.get()
            && !card.listed.swap(true, Ordering::AcqRel)
        {
            TOUCHED.lock().unwrap_or_else(|e| e.into_inner()).push(me.clone());
        }
    }

    /// Whether shaders were ever declared to write it.
    pub(crate) fn written(&self) -> bool {
        self.written.load(Ordering::Relaxed)
    }

    /// `bytes` were put into title memory at `address`, and the submission
    /// being prepared copies the same to the copy at that copy's place in its
    /// list: the reference (the CPU's side of a copy in the card's memory, the
    /// snapshot) takes them and nothing is sent. What the card makes of them
    /// is then what differs from them when the submission has run. The range
    /// is declared written by it, and its sends are taken.
    pub(crate) fn placed_copy(&self, address: usize, bytes: &[u8]) {
        let (from, to) = self.inside(address, bytes.len());
        if from >= to || self.place.is_some() {
            return;
        }
        let bytes = &bytes[self.start as usize + from - address..][..to - from];
        let _merging = self.merging.write().unwrap_or_else(|e| e.into_inner());
        if self.card.is_some() {
            // SAFETY: inside the mapping of the CPU's side, in a range no
            // refresh writes; the lock keeps the landing out.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.data.add(from), bytes.len()) };
        } else if let Some(snapshot) = self.before.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            // SAFETY: the snapshot's allocation holds the copy's length.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), snapshot.as_mut_ptr().add(from), bytes.len()) };
        }
        self.changed(from, to);
    }

    /// Of a copy in the card's memory: where its CPU side is.
    pub(crate) fn card_data(&self) -> *const u8 {
        self.data
    }

    /// Diagnostics: of a copy in the card's memory, what its CPU side holds
    /// at offsets `[at, at + len)` (cut to the copy).
    pub(crate) fn card_held(&self, at: usize, len: usize) -> Vec<u8> {
        let to = (at + len).min(self.len as usize);
        if self.card.is_none() || at >= to {
            return Vec::new();
        }
        // SAFETY: inside the mapping; the caller holds the submission lock,
        // under which it is written but for what is being landed.
        unsafe { std::slice::from_raw_parts(self.data.add(at).cast_const(), to - at) }.to_vec()
    }

    /// Diagnostics: the offsets whose bytes have not gone to the card's side
    /// yet.
    pub(crate) fn card_dirty_now(&self) -> Vec<(usize, usize)> {
        self.card.as_ref().map_or_else(Vec::new, |c| c.dirty.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// Diagnostics: the offsets a send took and no fetch sent after it has
    /// merged — what the relay still owes the CPU's side. `Card::sent` is
    /// pruned to sends after the last **global** fetch ([`SentRuns::forget`]),
    /// so this is the set a look can see, not the set that ever went up: the
    /// ledger's `sent_ever` is its own bitset for exactly that reason
    /// (`host/upcheck.rs`, design §4.3).
    pub(crate) fn card_sent_now(&self) -> Vec<(usize, usize)> {
        self.card.as_ref().map_or_else(Vec::new, |c| {
            let sent = c.sent.lock().unwrap_or_else(|e| e.into_inner());
            joined(sent.0.iter().flat_map(|(_, ranges)| ranges.iter().copied()).collect())
        })
    }

    /// Diagnostics: what has not been settled — `dirty ∪ sent`, joined. A
    /// range that has gone up and not come down is not a settled byte, so the
    /// at-rest look must treat it as pending (design §4.1a, §4.6).
    pub(crate) fn card_pending_now(&self) -> Vec<(usize, usize)> {
        crate::host::upcheck::pending_ranges(&self.card_dirty_now(), &self.card_sent_now())
    }

    /// Diagnostics: the asking after which the page holding `at` was last
    /// taken — on the copy's own 64 KiB grid ([`Shadow::card_piece_of`], not
    /// `at / PIECE`), the unit the take note is per. `None` when the copy has
    /// no card side. Its caller is `look()`'s `Before.take`, which is the
    /// wiring's, not this lane's.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn card_take(&self, at: usize) -> Option<u64> {
        self.card.as_ref()?;
        let page = self.card_piece_of(at) as usize;
        self.copied.lock().unwrap_or_else(|e| e.into_inner()).pages.get(page).copied()
    }

    /// Of a copy in the card's memory: the CPU's side (PC memory), the
    /// card side's bytes from before if made yet, and their size.
    pub(crate) fn card_sides(&self) -> Option<(&ID3D12Resource, Option<ID3D12Resource>, u64)> {
        let card = self.card.as_ref()?;
        let before = card.before.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Some((&card.staging, before, card.size))
    }

    /// Shader writes are declared for a copy in the card's memory: makes
    /// its "before" twin with `make` (bytes to buffer) if it has none.
    /// Whether one was made now: the caller fills it, whole, from the
    /// card's side before the submission's lists run. Without one (no
    /// memory) every piece of a declared range is fetched.
    pub(crate) fn card_make_before(&self, make: impl FnOnce(u64) -> Option<ID3D12Resource>) -> bool {
        let Some(card) = &self.card else {
            return false;
        };
        let mut before = card.before.lock().unwrap_or_else(|e| e.into_inner());
        if before.is_some() {
            return false;
        }
        *before = make(card.size);
        if before.is_some() {
            CARD_BYTES[1].fetch_add(card_hash_bytes(card.size), Ordering::Relaxed);
        }
        before.is_some()
    }

    /// The declared range `[address, end)` as the compare on the card
    /// takes it; `None` if none of it lies in the copy.
    pub(crate) fn card_span(&self, address: usize, end: usize) -> Option<CardSpan> {
        let (from, to) = self.inside(address, end.saturating_sub(address));
        (from < to).then(|| card_span_of(self.start as usize, from, to))
    }

    /// The pieces that hold offsets `[from, to)` of the copy (cut to it),
    /// as the card's hashing takes them.
    pub(crate) fn card_run(&self, from: usize, to: usize) -> CardSpan {
        let to = to.min(self.len as usize);
        card_span_of(self.start as usize, from.min(to.saturating_sub(1)), to)
    }

    /// The offsets of piece `i` of `span` that lie in the span.
    pub(crate) fn card_piece(&self, span: &CardSpan, i: u32) -> (usize, usize) {
        card_piece_of(self.start as usize, self.len as usize, span, i)
    }

    /// The piece that holds offset `at`.
    pub(crate) fn card_piece_of(&self, at: usize) -> u32 {
        self.pieces(at, at + 1).start as u32
    }

    /// The offsets the compare on the card hashes of a piece: what lies of
    /// it in the card's buffer (which may be longer than the copy), widened
    /// to 16 bytes.
    pub(crate) fn card_hashed(&self, piece: u32) -> (usize, usize) {
        let size = self.card_hash_size() as usize;
        card_hashed_of(self.start as usize, size, piece as usize)
    }

    /// The bytes of the copy the card's hashes cover: the title buffer's own,
    /// rounded up to the hash's 16-byte step. The card's buffer is the title
    /// buffer rounded up to 64 KiB, of which a title buffer of 288 bytes can
    /// give nothing back but those (after fxceless c36971b2).
    /// `VICTORY_CARD_HASH_LEN=0`: the whole buffer.
    pub(crate) fn card_hash_size(&self) -> u64 {
        static OWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let size = self.card.as_ref().map_or(self.len, |c| c.size);
        if *OWN.get_or_init(|| std::env::var_os("VICTORY_CARD_HASH_LEN").is_none_or(|v| v != "0")) {
            self.len.next_multiple_of(16).min(size)
        } else {
            size
        }
    }

    /// Whether a fetch of `len` bytes at offset `at` of this copy may be
    /// recorded of the copy's card side: the guard on every
    /// `CopyBufferRegion` a relay fetch records (`host.rs:5587`), which fails
    /// rather than queue a read that is not there.
    ///
    /// Bounded by `card_hash_size()`: the copy's length raised to the card
    /// compare's 16-byte step, and never past the buffer. With
    /// `VICTORY_FETCH_CHECK` the extents fetched are the hashes' own
    /// (`card_hashed`), which reach that step on the last piece of a copy whose
    /// length is not a multiple of 16 — 1..15 bytes past the copy's own length
    /// (run93: 4 bytes on a copy of 0xB585AC; T038). What the bound still
    /// refuses is an offset that is not the copy's at all (run 103's title
    /// addresses); it is no longer a memory bound of its own, since the extent
    /// and the bound come from one function.
    pub(crate) fn fetch_fits(&self, at: u64, len: u64) -> bool {
        at + len <= self.card_hash_size()
    }

    /// The walls trace (`crate::host::walls_trace`): a piece of `fetched`
    /// bytes of this copy came back from the card and `written` of them
    /// went into title memory. Summed per buffer and logged once a frame:
    /// which shader-written buffers the title's CPU could see fresh in
    /// that frame, and how much of each changed.
    pub(crate) fn walls_merged(&self, fetched: usize, written: usize) {
        if !crate::host::walls_trace() {
            return;
        }
        static SEEN: Mutex<(u64, BTreeMap<u64, (u64, u32, u64, u64)>)> = Mutex::new((0, BTreeMap::new()));
        let frame = crate::frame::current();
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if seen.0 != frame {
            let buffers: Vec<String> = seen
                .1
                .iter()
                .map(|(at, v)| format!("{at:#x}+{:#x}: {} pieces, {} fetched, {} written", v.0, v.1, v.2, v.3))
                .take(32)
                .collect();
            if !buffers.is_empty() {
                tracing::info!(
                    frame = seen.0,
                    count = seen.1.len(),
                    buffers = ?buffers,
                    "walls trace: shader-written card buffers merged into title memory in this frame"
                );
            }
            seen.1.clear();
            seen.0 = frame;
        }
        let entry = seen.1.entry(self.start).or_insert((self.len, 0, 0, 0));
        entry.1 += 1;
        entry.2 += fetched as u64;
        entry.3 += written as u64;
    }

    /// After a submission, for a copy in the card's memory: `gpu` is what
    /// the card's side holds at offset `at` on, in a piece the compare
    /// found differing. The bytes shaders wrote (those that differ from the
    /// CPU's side, which is what the card's side held when they started)
    /// go into title memory, from the first to the last of them, as
    /// [`Shadow::copy_back`] puts them; the CPU's side takes the result and
    /// sends it up before the next submission. `title` is scratch memory.
    /// Returns the bytes written to title memory.
    pub(crate) fn card_merge(&self, at: usize, gpu: &[u8], title: &mut Vec<u8>) -> usize {
        let start = self.start as usize;
        if self.card.is_none() || at + gpu.len() > self.len as usize {
            return 0;
        }
        // SAFETY: inside the mapping (checked above); only the submitting
        // thread writes it.
        let old = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), gpu.len()) };
        let Some(first) = first_difference(gpu, old) else {
            return 0;
        };
        let last = last_difference(gpu, old).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (gpu, old) = (&gpu[first..=last], &mut old[first..=last]);
        title.clear();
        title.resize(n, 0);
        let mut written = 0;
        if crate::host::read_into((start + at) as *const u8, title) {
            // The stretch as read: what the card did not change is the
            // title's, and may have been written again since.
            // As in `copy_back`: the card's byte where it is not what it
            // was before the submission, else the title's.
            let mut differs = 0u8;
            let was = title.clone();
            for ((t, g), o) in title.iter_mut().zip(gpu).zip(old.iter_mut()) {
                let wrote = if *g != *o { 0xffu8 } else { 0 };
                let merged = (*t & !wrote) | (*g & wrote);
                differs |= merged ^ *t;
                *t = merged;
                *o = merged;
            }
            if differs != 0 {
                written = put_changed(start + at, &was, title);
            }
        } else {
            // Title memory is not mapped there: the copy keeps what the
            // card wrote, as before.
            old.copy_from_slice(gpu);
        }
        // The card's side and its "before" take the result.
        self.card_changed(at, at + n);
        written
    }

    /// [`relay`], for a copy in the card's memory: `gpu` is what the
    /// card's side held at offset `at` on when a fetch sent after send
    /// `fetched_after` (`crate::host`'s order of the queue) ran, in a piece
    /// the compare found differing. The bytes that differ from the CPU's
    /// side are what shaders wrote; they go into title memory, from the
    /// first to the last of them, and into the CPU's side. Nothing is sent
    /// up afterwards (the card holds these bytes or newer ones: sending
    /// them up could undo a later flight's write), and the title's other
    /// bytes are left to the refresh.
    ///
    /// Left out: bytes of the CPU's side that hold title bytes the card
    /// had not received when the fetch ran, those still to go up and those
    /// that went up with a later send. There the card's side is the older
    /// one, and taking it for a shader's write would put it over what the
    /// title wrote. Under the CPU side's lock (the snapshot's, which such
    /// a copy has no other use for), as [`Shadow::merge_under_writes`].
    /// `title` is scratch memory. Returns the bytes written to title
    /// memory.
    pub(crate) fn card_merge_relay(&self, at: usize, gpu: &[u8], fetched_after: u64, title: &mut Vec<u8>) -> usize {
        let start = self.start as usize;
        let Some(card) = &self.card else {
            return 0;
        };
        if at + gpu.len() > self.len as usize {
            return 0;
        }
        let _side = self.before.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: inside the mapping (checked above). The offsets are in a
        // range declared and not done with, which no refresh writes; what
        // does write it (the title's bytes put in under shader writes)
        // holds the lock held here.
        let held = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), gpu.len()) };
        let Some(first) = first_difference(gpu, held) else {
            return 0;
        };
        let last = last_difference(gpu, held).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (gpu, held) = (&gpu[first..=last], &mut held[first..=last]);
        let skip: Vec<(usize, usize)> = {
            let dirty = card.dirty.lock().unwrap_or_else(|e| e.into_inner());
            let sent = card.sent.lock().unwrap_or_else(|e| e.into_inner());
            let mut skip: Vec<(usize, usize)> = dirty.iter().copied().filter(|&(a, b)| a < at + n && b > at).collect();
            sent.near(fetched_after, at, at + n, &mut skip);
            skip
        };
        title.clear();
        title.resize(n, 0);
        let mapped = crate::host::read_into((start + at) as *const u8, title);
        let was = title.clone();
        let mut changed = false;
        for (a, b) in outside(at, at + n, skip) {
            let (a, b) = (a - at, b - at);
            // Title memory that is not mapped: the CPU's side keeps what
            // the card wrote, as before; `title` is scratch then.
            changed |= merge_piece(&gpu[a..b], &mut held[a..b], &mut title[a..b]);
        }
        if !mapped || !changed {
            return 0;
        }
        put_changed(start + at, &was, title)
    }
}

/// For tests: copies with no host buffer behind them.
#[cfg(test)]
impl Shadow {
    /// A copy at `data` of title memory `[start, start + len)`, with a card
    /// side if `card`. It is never let go: there is no buffer to release.
    pub(crate) fn unbacked(start: u64, data: *mut u8, len: u64, card: bool) -> Arc<Shadow> {
        // A title buffer's card side is the copy rounded up to 64 KiB
        // (`shadow.rs:7761`, `card.size`).
        let card = card.then(|| len.next_multiple_of(PIECE as u64));
        Shadow::unbacked_with_card(start, data, len, card)
    }

    /// [`Shadow::unbacked`] with the card side's size given: `card.size` is the
    /// buffer's own `Width`, which is the copy's length rounded up to 64 KiB
    /// for a title buffer (`shadow.rs:7761`) and the copy's own length for
    /// [`by_address`] (`shadow.rs:8036`). `None`: no card side.
    pub(crate) fn unbacked_with_card(start: u64, data: *mut u8, len: u64, card: Option<u64>) -> Arc<Shadow> {
        // SAFETY: an interface pointer nothing calls.
        let none = || unsafe { std::mem::transmute::<usize, ID3D12Resource>(8) };
        let mut shadow = Shadow::new(none(), data, 0, start, len);
        if let Some(size) = card {
            shadow.card = Some(Card {
                staging: none(),
                before: Mutex::default(),
                dirty: Mutex::default(),
                sent: Mutex::default(),
                touched: Default::default(),
                listed: Default::default(),
                me: std::sync::OnceLock::new(),
                size,
            });
        }
        let shadow = Arc::new(shadow);
        std::mem::forget(shadow.clone());
        shadow
    }

    /// [`Shadow::epoch_clean_at`] as `nothing_new` asks it with the copy's
    /// notes taken here (`held: None`): the whole-span answer for `[from, to)`
    /// at `since`, with the sampled second opinion and its comparison, for a
    /// test of the verifier's two reads (T035). `took` is the copy's take
    /// count the answer is remembered against.
    pub(crate) fn epoch_clean_at_in_test(&self, from: usize, to: usize, since: u64, took: u64) -> bool {
        self.epoch_clean_at(from, to, since, took, None)
    }

    /// [`Shadow::epoch_clean_at`] as `nothing_new` asks it when the caller
    /// already holds the copy's notes (`held: Some`): the notes are locked here
    /// for the whole call, which is what a refresh's own walk does. A test of
    /// the window's clear goes through this path because a `PUBLISHED.clear`
    /// takes no lock and so is legal with the notes held, while a note in the
    /// window is not made here (`window_note_in_test` takes the journal's write
    /// lock, which must never be taken with the notes held).
    pub(crate) fn epoch_clean_at_held_in_test(&self, from: usize, to: usize, since: u64, took: u64) -> bool {
        let notes = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        self.epoch_clean_at(from, to, since, took, Some(&notes))
    }

    /// What shaders wrote goes into title memory ([`put_changed`]).
    pub(crate) fn put(at: usize, title: &[u8], merged: &[u8]) {
        put_changed(at, title, merged);
    }

    /// What is to go up to the card, noted as sent with `number`, as
    /// [`card_dirty`] does; notes of sends up to `merged` go.
    pub(crate) fn send_up(&self, number: u64, merged: u64) -> Vec<(usize, usize)> {
        let card = self.card.as_ref().unwrap();
        let mut dirty = card.dirty.lock().unwrap();
        let ranges = std::mem::take(&mut *dirty);
        let mut sent = card.sent.lock().unwrap();
        sent.forget(merged);
        sent.note(number, ranges.clone());
        ranges
    }

    /// What is to go up to the card, taken.
    pub(crate) fn take_dirty(&self) -> Vec<(usize, usize)> {
        std::mem::take(&mut *self.card.as_ref().unwrap().dirty.lock().unwrap())
    }
}

impl Shadow {
    /// [`Shadow::card_merge_relay`] of several pieces, each within one
    /// 64 KiB block of title memory: from and to (offsets in the copy), and
    /// where the fetched bytes are. On any thread: several may land pieces
    /// of one copy, no two the same bytes. Returns the bytes put into title
    /// memory.
    ///
    /// What is left out is as there, asked once for all of them: the notes
    /// of bytes that went up (or are to go up) behind the fetch only move
    /// from `dirty` to `sent`, with a later number, and grow only by
    /// [`Shadow::merge_under_writes`], which the lock held here keeps out.
    ///
    /// # Safety
    /// The third of each piece is the address of its bytes, which stay as
    /// they are during the call.
    pub(crate) unsafe fn land_card(&self, pieces: &[(usize, usize, usize)], fetched_after: u64, notes: &mut crate::land::Notes) -> u64 {
        let Some(card) = &self.card else {
            return 0;
        };
        let waiting = std::time::Instant::now();
        let _merging = self.merging.read().unwrap_or_else(|e| e.into_inner());
        crate::land::spent(crate::land::stat::LOCK, waiting);
        let (from, to) = pieces.iter().fold((usize::MAX, 0), |(a, b), p| (a.min(p.0), b.max(p.1)));
        let skip: Vec<(usize, usize)> = {
            let dirty = card.dirty.lock().unwrap_or_else(|e| e.into_inner());
            let sent = card.sent.lock().unwrap_or_else(|e| e.into_inner());
            let mut skip: Vec<(usize, usize)> = dirty.iter().copied().filter(|&(a, b)| a < to && b > from).collect();
            sent.near(fetched_after, from, to, &mut skip);
            skip
        };
        let mut put = 0;
        for &(lo, hi, now) in pieces {
            if lo >= hi || hi > self.len as usize {
                continue;
            }
            let near: Vec<(usize, usize)> = skip.iter().copied().filter(|&(a, b)| a < hi && b > lo).collect();
            let parts: Vec<(usize, usize)> = outside(lo, hi, near).into_iter().map(|(a, b)| (a - lo, b - lo)).collect();
            // SAFETY: inside the mapping (checked above), in a range
            // declared and not done with, which no refresh writes; the
            // title's bytes are kept out by the lock; the caller's.
            // Where title memory is not mapped the CPU's side keeps what
            // the card wrote, as before.
            let merged =
                unsafe { crate::land::piece(self.start as usize + lo, now as *const u8, self.data.add(lo), &parts, true, notes, self) };
            self.walls_merged(hi - lo, merged as usize);
            if merged > 0 {
                self.note_landing(lo, hi);
            }
            put += merged;
        }
        put
    }

    /// [`Shadow::relay_merge`] of a piece `[at, at + n)` (within one 64 KiB
    /// block of title memory) of a copy in the PC's memory; on any thread,
    /// as [`Shadow::land_card`]. The copy is read once and never written.
    /// Returns the bytes put into title memory.
    pub(crate) fn land_back(&self, at: usize, n: usize, notes: &mut crate::land::Notes) -> u64 {
        if self.card.is_some() || n == 0 || at + n > self.len as usize {
            return 0;
        }
        let waiting = std::time::Instant::now();
        let _merging = self.merging.read().unwrap_or_else(|e| e.into_inner());
        crate::land::spent(crate::land::stat::LOCK, waiting);
        // The snapshot's memory stays where it is until the range is done
        // with (`copy_back_done`), which comes after this.
        let Some(held) = self.before.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(Vec::as_mut_ptr) else {
            return 0;
        };
        // SAFETY: inside the copy's mapping (checked above), which only the
        // card writes there, and inside the snapshot's allocation, which
        // holds the copy's length (`writing`): these offsets are in a range
        // declared and not done with, whose bytes it holds, and the lock
        // keeps out what else writes them. Title memory that is not there
        // is looked at again when the next flight that declared the range
        // lands.
        unsafe { crate::land::piece(self.start as usize + at, self.data.add(at), held.add(at), &[(0, n)], false, notes, self) }
    }

    /// What shaders wrote in 64 KiB block `block` (of title memory) of this
    /// copy was put into title memory beside the guard, which was noted as a
    /// write with number `now`, `before` the number of the block's last write
    /// before. If the copy held title memory's bytes of the block ahead of
    /// that it holds them still, and is noted to ([`crate::land`] says why);
    /// whether it was.
    ///
    /// That it did: it took the whole block after that write, and no other
    /// came that is not noted yet. Looked at after the note, whatever comes
    /// later has a number above it: a write of the title's takes the block's
    /// bit, until an asking has noted it.
    pub(crate) fn landed(&self, block: usize, before: u64, now: u64) -> bool {
        let Some(page) = block.checked_sub(self.start as usize / PAGE) else {
            return false;
        };
        let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        let Some(at) = copied.pages.get_mut(page) else {
            return false;
        };
        let held = *at != 0 && *at >= before && crate::watch::block_published(block);
        if held {
            *at = (*at).max(now);
        }
        held
    }
}

#[cfg(test)]
mod land_tests {
    use super::{Card, PIECE, Shadow};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    /// A copy in the card's memory of title memory at `title` (its card side
    /// is never looked at here), all bytes 0 on the CPU's side.
    fn copy_of(title: usize, len: usize) -> Option<Shadow> {
        let (buffer, data) = crate::host::host()?.shared_buffer(len as u64)?;
        // SAFETY: the mapping, `len` bytes.
        unsafe { std::ptr::write_bytes(data, 0, len) };
        let mut shadow = Shadow::new(buffer.clone(), data, 0, title as u64, len as u64);
        shadow.card = Some(Card {
            staging: buffer,
            before: Mutex::default(),
            dirty: Mutex::default(),
            sent: Mutex::default(),
                touched: Default::default(),
                listed: Default::default(),
                me: std::sync::OnceLock::new(),
            size: len as u64,
        });
        Some(shadow)
    }

    /// Memory that stays (`crate::watch` knows its addresses): private, or a
    /// view noted as the runtime notes the title's.
    fn memory(len: usize, view: bool) -> usize {
        use windows_sys::Win32::System::Memory as mem;
        // SAFETY: plain allocations of our own.
        unsafe {
            if !view {
                return mem::VirtualAlloc(std::ptr::null(), len, mem::MEM_RESERVE | mem::MEM_COMMIT, mem::PAGE_READWRITE) as usize;
            }
            let section = mem::CreateFileMappingW(-1isize as _, std::ptr::null(), mem::PAGE_READWRITE, 0, len as u32, std::ptr::null());
            let at = mem::MapViewOfFile(section, mem::FILE_MAP_WRITE, 0, 0, len).Value as usize;
            crate::inplace::title_memory_section(section as usize, len as u64, true);
            crate::title_memory_remapped(at, len);
            crate::inplace::title_memory_view(at, len, section as usize, 0);
            at
        }
    }

    fn random(seed: &mut u64) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed >> 8) as usize
    }

    /// [`Shadow::land_card`] leaves title memory and the CPU's side as
    /// [`Shadow::card_merge_relay`] does, with title bytes that went up
    /// behind the fetch, or have not gone up, left out.
    #[test]
    fn pieces_land_as_the_merge_one_by_one_lands_them() {
        assert!(crate::safecopy::on());
        const LEN: usize = 3 * PIECE;
        let mut seed = 0x1234_5678_9abcu64;
        for view in [false, true] {
            let (a, b) = (memory(LEN, view), memory(LEN, view));
            let (Some(one), Some(many)) = (copy_of(a, LEN), copy_of(b, LEN)) else {
                return; // no host GPU
            };
            // SAFETY: the two memories and the two mappings.
            let bytes = |at: usize| unsafe { std::slice::from_raw_parts_mut(at as *mut u8, LEN) };
            for round in 0..40u32 {
                let base: Vec<u8> = (0..LEN).map(|_| random(&mut seed) as u8).collect();
                let (mut held, mut title, mut now) = (base.clone(), base.clone(), base);
                let (mut dirty, mut sent) = (Vec::new(), Vec::new());
                for k in 0..120 {
                    let at = random(&mut seed) % LEN / 4 * 4;
                    let n = (random(&mut seed) % 900 / 4 * 4).min(LEN - at);
                    match k % 4 {
                        0 | 1 => now[at..at + n].fill(random(&mut seed) as u8),
                        2 => title[at..at + n].fill(random(&mut seed) as u8),
                        // Title bytes put into the CPU's side meanwhile.
                        _ => {
                            let byte = random(&mut seed) as u8;
                            held[at..at + n].fill(byte);
                            title[at..at + n].fill(byte);
                            if k % 8 == 3 {
                                dirty.push((at, at + n));
                            } else {
                                sent.push((at, at + n, u64::from(round % 3) + (k as u64 / 16)));
                            }
                        }
                    }
                }
                let after = 4u64;
                for (shadow, at) in [(&one, a), (&many, b)] {
                    crate::watch::writing(at, LEN);
                    bytes(at).copy_from_slice(&title);
                    bytes(shadow.data as usize).copy_from_slice(&held);
                    let card = shadow.card.as_ref().expect("made with one");
                    *card.dirty.lock().unwrap() = dirty.clone();
                    *card.sent.lock().unwrap() = super::SentRuns::of(&sent);
                }
                let pieces: Vec<(usize, usize)> = (0..3).map(|p| (p * PIECE + 16, (p + 1) * PIECE - 4)).collect();
                let mut scratch = Vec::new();
                for &(lo, hi) in &pieces {
                    one.card_merge_relay(lo, &now[lo..hi], after, &mut scratch);
                }
                let addressed: Vec<(usize, usize, usize)> =
                    pieces.iter().map(|&(lo, hi)| (lo, hi, now.as_ptr() as usize + lo)).collect();
                let mut notes = crate::land::Notes::default();
                // SAFETY: the fetched bytes are `now`'s.
                unsafe { many.land_card(&addressed, after, &mut notes) };
                notes.flush();
                assert!(bytes(a) == bytes(b), "title memory, round {round}");
                assert!(bytes(one.data as usize) == bytes(many.data as usize), "the CPU's side, round {round}");
            }
        }
    }

    /// Landings of one copy on several threads, the title writing dwords of
    /// the same blocks, and the title's bytes put into the CPU's side under
    /// the shaders' writes ([`Shadow::merge_under_writes`]), all at once. The
    /// card has never received the title's bytes: what is fetched holds older
    /// ones there, which must not be taken for shaders' writes.
    #[test]
    fn landings_and_title_bytes_going_in_keep_each_others_bytes() {
        assert!(crate::safecopy::on());
        const BLOCKS: usize = 16;
        const LEN: usize = BLOCKS * PIECE;
        let title = memory(LEN, true);
        let Some(shadow) = copy_of(title, LEN) else {
            return; // no host GPU
        };
        shadow.pending.lock().unwrap().push((title, title + LEN));
        shadow.held(&[(0, 1)]);
        // SAFETY: committed, aligned; touched as atomics or by the landing's
        // stores of whole dwords.
        let dword = |i: usize| unsafe { &*((title + i * 4) as *const AtomicU32) };
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            let writer = s.spawn(|| {
                let mut value = 1u32;
                while !stop.load(Ordering::Relaxed) {
                    for i in (1..LEN / 4).step_by(4 * 331) {
                        assert_eq!(dword(i).swap(value, Ordering::Relaxed), value - 1, "dword {i}: undone");
                    }
                    value += 1;
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
                value - 1
            });
            s.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let mut runs = usize::MAX;
                    assert!(!shadow.merge_under_writes(title, LEN, &mut runs));
                    // Sent up, as the preparing of a submission would: noted
                    // with a number behind the fetches'.
                    let card = shadow.card.as_ref().expect("made with one");
                    let mut dirty = card.dirty.lock().unwrap();
                    let mut sent = card.sent.lock().unwrap();
                    sent.note(9, std::mem::take(&mut *dirty));
                }
            });
            let mut now = vec![0u8; LEN];
            for round in 1..200u32 {
                for block in (0..BLOCKS).filter(|b| !(*b as u32 * 5 + round).is_multiple_of(3)) {
                    for i in (block * PIECE / 4 + 3..(block + 1) * PIECE / 4).step_by(4) {
                        now[i * 4..i * 4 + 4].copy_from_slice(&(round << 20 | i as u32).to_le_bytes());
                    }
                }
                let at = now.as_ptr() as usize;
                crate::land::each(BLOCKS, &|b| {
                    let mut notes = crate::land::Notes::default();
                    let (lo, hi) = (b * PIECE, (b + 1) * PIECE);
                    // SAFETY: the fetched bytes are `now`'s; each block once.
                    unsafe { shadow.land_card(&[(lo, hi, at + lo)], 8, &mut notes) };
                    notes.flush();
                });
                for i in (3..LEN / 4).step_by(4 * 53) {
                    let expect = u32::from_le_bytes(now[i * 4..i * 4 + 4].try_into().expect("four"));
                    assert_eq!(dword(i).load(Ordering::Relaxed), expect, "round {round} dword {i}");
                }
            }
            stop.store(true, Ordering::Relaxed);
            let last = writer.join().expect("nothing undone");
            assert!((1..LEN / 4).step_by(4 * 331).all(|i| dword(i).load(Ordering::Relaxed) == last));
        });
    }
}

struct Entry {
    end: u64,
    shadow: Option<Arc<Shadow>>,
}

/// Title buffers by (start address, resource), with their copy once made.
///
/// Read by every view a draw names, on all recording threads at once, and
/// written when a buffer comes, goes or gets its copy: readers share it.
static BUFFERS: std::sync::RwLock<BTreeMap<(u64, usize), Entry>> = std::sync::RwLock::new(BTreeMap::new());

fn buffers() -> std::sync::RwLockWriteGuard<'static, BTreeMap<(u64, usize), Entry>> {
    BUFFERS.write().unwrap_or_else(|e| e.into_inner())
}

/// How often the tables of copies were changed for good ([`BUFFERS`], and the
/// in-place windows beside them): the epoch a thread's remembered answers
/// ([`FOUND`]) are of. Raised where a table changes for good, not where one is
/// merely taken: answers stayed valid while a buffer came and went about
/// (`VICTORY_QUICK_FIND`), and the cache is wide enough to keep a world
/// frame's asks ([`FOUND_MOST`]).
static SHADOW_EPOCH: AtomicU64 = AtomicU64::new(1);

/// [`SHADOW_EPOCH`] now: the [`FOUND`] answers of a thread are of it.
pub(crate) fn epoch() -> u64 {
    SHADOW_EPOCH.load(Ordering::Acquire)
}

/// Says a table changed for good: no remembered answer is of after it.
fn changed() {
    SHADOW_EPOCH.fetch_add(1, Ordering::Release);
}

/// Answers a thread remembers: the asks of a frame's views and root
/// descriptors, a few thousand, without conflict thrashing.
const FOUND_MOST: usize = 8192;

/// An ask (address, bytes), the epoch it was answered at, and the answer.
type Found = (u64, u64, u64, std::sync::Weak<Shadow>);

thread_local! {
    /// The last answers of [`lookup`] out of [`BUFFERS`], by a hash of the
    /// ask: the same buffers are asked about draw after draw, from five
    /// threads, each time through the map's lock and a dozen of its nodes
    /// (7 % of the recording threads' time, profile waits-1).
    static FOUND: std::cell::RefCell<Vec<Found>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether [`FOUND`] is kept (`VICTORY_QUICK_FIND=0`: not).
fn quick_find() -> bool {
    crate::toggled!("VICTORY_QUICK_FIND")
}

fn found_at(address: u64, len: u64) -> usize {
    let h = (address ^ len.rotate_left(32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (h >> 51) as usize & (FOUND_MOST - 1)
}

/// What this thread remembers of an ask, if [`SHADOW_EPOCH`] did not advance
/// and the copy it found still has the title's memory behind it
/// ([`Shadow::is_dead`]: a copy let go there must not be handed out again).
fn found(address: u64, len: u64) -> Option<Arc<Shadow>> {
    let changed = epoch();
    let shadow = FOUND.with(|f| {
        let f = f.borrow();
        let (a, n, at, shadow) = f.get(found_at(address, len))?;
        ((*a, *n, *at) == (address, len, changed)).then(|| shadow.upgrade()).flatten()
    })?;
    if shadow.is_dead() {
        return None;
    }
    // Whoever takes the map to let a copy go that nobody holds finds it held
    // now, or had counted before: then it is not handed out.
    std::sync::atomic::fence(Ordering::SeqCst);
    (epoch() == changed).then_some(shadow)
}

/// Remembers an answer given while `changed` was the epoch.
fn remember(address: u64, len: u64, changed: u64, shadow: &Arc<Shadow>) {
    if !same_epoch(changed) {
        return;
    }
    FOUND.with(|f| {
        let mut f = f.borrow_mut();
        if f.is_empty() {
            f.resize_with(FOUND_MOST, || (0, 0, 0, std::sync::Weak::new()));
        }
        f[found_at(address, len)] = (address, len, changed, Arc::downgrade(shadow));
    });
}

/// Whether no table changed since `changed` was read.
fn same_epoch(changed: u64) -> bool {
    SHADOW_EPOCH.load(Ordering::Acquire) == changed
}

/// A thread's last answers to asks, by a hash of the ask, compared by the ask
/// itself and valid only at the epoch it was given at.
///
/// The reasoning of [`FOUND`] — a thread's own answers need no lock — for the
/// other ask that is made per slot rather than per view ([`exact_answer`]).
/// Smaller than `FOUND_MOST`: what is remembered here is one answer per constant
/// slot of a pass, some hundreds, not a frame's views.
struct Memo<V> {
    slots: Vec<(u64, u64, u64, Option<V>)>,
}

impl<V: Clone> Memo<V> {
    /// How many asks a thread remembers. A pass re-decides 654-661 slots and a
    /// frame's draws add a few hundred views (run139); 2,048 is above both, with
    /// room for two passes' worth of the same keys before they collide.
    const MOST: usize = 2048;

    const fn new() -> Self {
        Self { slots: Vec::new() }
    }

    fn at(a: u64, b: u64) -> usize {
        let hash = (a ^ b.rotate_left(32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (hash >> 51) as usize & (Self::MOST - 1)
    }

    /// The answer to the ask, if this thread gave one at `epoch`. An empty
    /// slot's zeroed key matches only an ask of `(0, 0)` at epoch 0, and its
    /// value is `None` either way: an empty memo answers nothing.
    fn get(&self, a: u64, b: u64, epoch: u64) -> Option<&V> {
        let (at_a, at_b, at_epoch, value) = self.slots.get(Self::at(a, b))?;
        ((*at_a, *at_b, *at_epoch) == (a, b, epoch)).then_some(value.as_ref()).flatten()
    }

    /// Remembers an answer given at `epoch`, replacing whatever that slot held:
    /// another ask's answer, or this ask's at an epoch that has passed.
    fn put(&mut self, a: u64, b: u64, epoch: u64, value: V) {
        if self.slots.is_empty() {
            self.slots.resize_with(Self::MOST, || (0, 0, 0, None));
        }
        self.slots[Self::at(a, b)] = (a, b, epoch, Some(value));
    }
}

/// What a thread remembers of an answer: the copy, and the bytes of the view it
/// justifies.
type Answer = (std::sync::Weak<Shadow>, u64);

thread_local! {
    /// The last answers of the per-slot re-decision (`crate::descriptor::host`
    /// `constant_copy`): the asking is 654-661 a frame (run139) and almost all
    /// of them ask again what the last pass asked.
    static ANSWERED: std::cell::RefCell<Memo<Answer>> = const { std::cell::RefCell::new(Memo::new()) };
}

/// The copy a constant buffer view off the host's 256 bytes at `address`, of
/// `size` bytes, was answered with, if this thread asked a moment ago and no
/// table changed since.
///
/// The answer stands while the copy it named is alive: an entry the copies table
/// lets go drops it, and this then fails. The epoch is the one thing a
/// remembered answer cannot check for itself — a title buffer coming or going
/// can change which copy an address belongs to — and it is read twice, as
/// [`found`] reads it, so a table that changed under this thread is not missed.
pub(crate) fn exact_answered(address: u64, size: u32) -> Option<(Arc<Shadow>, u64)> {
    let changed = epoch();
    let (weak, bytes) = ANSWERED.with(|a| a.borrow().get(address, u64::from(size), changed).cloned())?;
    let shadow = weak.upgrade()?;
    if shadow.is_dead() {
        return None;
    }
    std::sync::atomic::fence(Ordering::SeqCst);
    (epoch() == changed).then_some((shadow, bytes))
}

/// Remembers the answer to an ask of `address` and `size`: the copy, and the
/// bytes of the view it justifies ([`exact_answered`]).
///
/// `changed` is the epoch the answer was worked out at, read by the caller
/// *before* its lookups — the shape [`remember`] takes, and for the same reason.
/// The answer is stored only while that is still the epoch: one worked out
/// across a `register` or `unregister` is of the tables *before* the change, and
/// stamped with the epoch after it it would be served for that whole epoch — the
/// `bytes` of a range those tables no longer say, which a slot then reads as
/// zeros (S1, review of T047).
pub(crate) fn exact_answer(address: u64, size: u32, copy: &Arc<Shadow>, bytes: u64, changed: u64) {
    if !same_epoch(changed) {
        return;
    }
    ANSWERED.with(|a| a.borrow_mut().put(address, u64::from(size), changed, (Arc::downgrade(copy), bytes)));
}

fn buffers_read() -> std::sync::RwLockReadGuard<'static, BTreeMap<(u64, usize), Entry>> {
    BUFFERS.read().unwrap_or_else(|e| e.into_inner())
}

/// A title buffer exists at `start` (`len` bytes).
pub(crate) fn register(resource: usize, start: u64, len: u64) {
    buffers().insert(
        (start, resource),
        Entry {
            end: start + len,
            shadow: None,
        },
    );
    // A buffer a thread's remembered answers did not know of may be the
    // innermost holding what it asked about.
    changed();
}

/// The title released it; lists that still hold its copy keep it alive. What
/// the copy holds is all there is of it from here on ([`Shadow::is_dead`]):
/// it is left out of the asks, and copying from the memory the title has
/// given up would put its zeros over the copy's bytes.
pub(crate) fn unregister(resource: usize, start: u64) {
    let gone = buffers().remove(&(start, resource));
    if let Some(shadow) = gone.and_then(|entry| entry.shadow) {
        shadow.mark_dead();
        // (The entry is gone: nothing finds it again, and what was
        // remembered of it is of another epoch.)
        changed();
    }
}

/// The title buffer holding `address`, as (start, length), without making
/// its copy (diagnostics: which buffer a dropped program's root view names).
#[cfg(feature = "diagnostics")]
pub(crate) fn extent(address: u64) -> Option<(u64, u64)> {
    buffers_read()
        .range(..=(address, usize::MAX))
        .rev()
        .take(64)
        .find(|(_, e)| e.end > address)
        .map(|(k, e)| (k.0, e.end - k.0))
}

/// Title memory `[at, at + len)` is about to show something else or be
/// given up: what is in place there (`crate::inplace`) is taken out of the
/// tables, so that the next ask makes a copy or opens the memory anew, and
/// goes when no list and no slot holds it any more. Returns how many.
pub(crate) fn in_place_let_go(at: u64, len: u64) -> u64 {
    let end = at.saturating_add(len);
    let mut gone: Vec<Arc<Shadow>> = Vec::new();
    {
        let mut map = LOOSE.write().unwrap_or_else(|e| e.into_inner());
        let keys: Vec<(u64, u64)> = map
            .range((at.saturating_sub(WINDOW), 0)..(end, 0))
            .filter(|(key, shadow)| shadow.place.is_some() && key.0 + key.1 > at)
            .map(|(key, _)| *key)
            .collect();
        gone.extend(keys.into_iter().filter_map(|key| map.remove(&key)));
    }
    {
        // As `lookup` finds a buffer: among the 256 that start below.
        let mut map = buffers();
        for (_, entry) in map.range_mut(..(end, 0)).rev().take(256) {
            if entry.end > at && entry.shadow.as_ref().is_some_and(|s| s.place.is_some()) {
                gone.extend(entry.shadow.take());
            }
        }
    }
    let n = gone.len() as u64;
    for shadow in gone {
        // The title's memory there is going: what such a copy holds is all
        // there is, so a refresh of it is left out ([`Shadow::is_dead`]).
        shadow.mark_dead();
        crate::host::retire(shadow);
    }
    if n != 0 {
        changed();
    }
    n
}

/// For the in-place census (`crate::inplace`): the title buffers (start,
/// bytes, false) and the windows outside buffers that have a copy (start,
/// bytes, true).
pub(crate) fn spans() -> Vec<(u64, u64, bool)> {
    let mut spans: Vec<(u64, u64, bool)> = buffers_read().iter().map(|(key, entry)| (key.0, entry.end - key.0, false)).collect();
    let loose = LOOSE.write().unwrap_or_else(|e| e.into_inner());
    spans.extend(loose.keys().map(|&(start, len)| (start, len, true)));
    spans
}

/// The copy of the innermost title buffer holding `[address, address +
/// len)`, made on first use. A `len` of 0 or 1 is an ask without a length
/// (a root view: the caller reads on to the copy's end).
pub(crate) fn find(address: u64, len: u64) -> Option<Arc<Shadow>> {
    lookup(address, len, false)
}

/// As [`find`], for an ask that is done with the copy when its list has
/// run (a draw's vertex and index buffers, indirect arguments): outside
/// buffer objects it takes a window that is there already and holds the
/// range ([`holder`]), and makes one of its own only if none does.
///
/// [`find`] names a window by the ask alone, which a descriptor slot needs
/// (the slot shows the window its view found when it was made, and the
/// pass that brings it up to date must find the same one). A draw needs no
/// such thing: it binds the copy it found and brings that copy up to date.
/// Named by the ask alone, every draw's range was a window of its own
/// wherever the windows are cut finer than 4 MiB: draws that bind
/// different ranges of the same memory then each copied their range, and
/// windows nothing asked for again for ten seconds were let go and made
/// (and copied) anew. Run 71, on a 256 KiB grid: 350 MB copied per frame
/// against 120 MB, 7,087 write-watch askings against 2,600, and 5,263
/// windows (4.5 GB) let go in two minutes against 393 in a whole run.
pub(crate) fn find_any(address: u64, len: u64) -> Option<Arc<Shadow>> {
    // With whole windows (the default) there is one window to a cell and
    // nothing to choose: exactly `find`.
    if !fine() {
        return find(address, len);
    }
    lookup(address, len, true)
}

/// The copy [`find`] gives for a range inside a title buffer, if it was made.
pub(crate) fn peek(address: u64, len: u64) -> Option<Arc<Shadow>> {
    let end = address.checked_add(len.max(1))?;
    buffers_read().range(..=(address, usize::MAX)).rev().take(64).find(|(_, e)| e.end >= end).and_then(|(_, e)| e.shadow.clone())
}

fn lookup(address: u64, len: u64, any: bool) -> Option<Arc<Shadow>> {
    let quick = quick_find();
    if quick && let Some(shadow) = found(address, len) {
        return Some(shadow);
    }
    let end = address.checked_add(len.max(1))?;
    {
        let map = buffers_read();
        match map.range(..=(address, usize::MAX)).rev().take(64).find(|(_, e)| e.end >= end) {
            // The copy is made already (nearly always).
            Some((_, Entry { shadow: Some(shadow), .. })) => {
                if quick {
                    // (Nobody changes the map while this lock is held.)
                    remember(address, len, epoch(), shadow);
                }
                return Some(shadow.clone());
            }
            Some(_) => {}
            None => {
                drop(map);
                return loose(address, end, len <= 1, any);
            }
        }
    }
    let mut map = buffers();
    let key = map
        .range(..=(address, usize::MAX))
        .rev()
        .take(64)
        .find(|(_, e)| e.end >= end)
        .map(|(k, _)| *k);
    let Some(key) = key else {
        drop(map);
        return loose(address, end, len <= 1, any);
    };
    let entry = map.get_mut(&key)?;
    if entry.shadow.is_none() {
        let len = entry.end - key.0;
        // Rounded up so that views ending in the buffer's last 256 bytes fit.
        // Shaders write some buffers (unordered access), so not upload memory.
        let size = len.next_multiple_of(1 << 16);
        // In place, if asked for and the memory can be opened
        // (`crate::inplace::place_for`): the buffer is the title's own
        // memory. Not the big ones `cards` puts in the card's memory: those
        // are read too often to stay in the PC's.
        let big = cards() && (size >= card_limits().0 || card_all());
        // Renderer port 1 (`crate::port`, `VICTORY_PORT_CONSTANTS=1`): the
        // title's 32-bit graphics heap in place, big or not.
        if let Some(placed) = crate::port::place_for(key.0, len, false) {
            entry.shadow = Some(Arc::new(Shadow::placed(placed, key.0, len, false)));
            return entry.shadow.clone();
        }
        if !big && let Some(placed) = crate::inplace::place_for(key.0, len, false) {
            entry.shadow = Some(Arc::new(Shadow::placed(placed, key.0, len, false)));
            return entry.shadow.clone();
        }
        let (buffer, data) = host()?.shared_buffer(size)?;
        crate::host::name(&buffer, || format!("title buffer {:#x}+{len:#x}", key.0));
        // A big one, with `cards`: shaders get a buffer in the card's own
        // memory, and the one just made is the CPU's side.
        let (buffer, card) = match card_for(size) {
            Some(on_card) => {
                crate::host::name(&on_card, || format!("title buffer {:#x}+{len:#x} on the card", key.0));
                tracing::info!(
                    start = format_args!("{:#x}", key.0),
                    len,
                    "a buffer's host copy is in the card's memory"
                );
                let card = Card {
                    staging: buffer,
                    before: Mutex::default(),
                    dirty: Mutex::default(),
                    sent: Mutex::default(),
                touched: Default::default(),
                listed: Default::default(),
                me: std::sync::OnceLock::new(),
                    size,
                };
                (on_card, Some(card))
            }
            None => (buffer, None),
        };
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        if len >= 16 << 20 {
            tracing::info!(
                start = format_args!("{:#x}", key.0),
                len,
                "large buffer copied to the host"
            );
        } else {
            tracing::debug!(
                start = format_args!("{:#x}", key.0),
                len,
                "buffer copied to the host"
            );
        }
        let mut shadow = Shadow::new(buffer, data, gpu, key.0, len);
        shadow.card = card;
        let shadow = Arc::new(shadow);
        if shadow.card.is_some() {
            carded(&shadow);
        }
        entry.shadow = Some(shadow);
    }
    entry.shadow.clone()
}

/// Titles also use memory outside any buffer object as GPU memory (
/// the title's interface vertices, from its own allocator). Such memory
/// gets copies of the aligned windows it touches.
/// A window nothing names any more is let go ([`let_go_idle`]).
/// shortcut: a window is 4 MiB however little of it is read (the memory
/// line says how much was ever asked for, and how much was ever copied);
/// [`window`] cuts the windows of asks that give a length on a finer grid.
const WINDOW: u64 = 4 << 20;

/// The grid the windows of asks with a length are cut on, in bytes: 4 MiB
/// unless `VICTORY_WINDOW_KB` names a smaller power of two (64 at least).
/// A window is the PC's memory, all of it, however little of it is read:
/// 803 windows held 3.3 GB in run 60's gameplay, and all that was ever
/// asked for in them lay within 1.6 GB. On a grid of 1 MiB or 256 KiB a
/// window ends nearer to what is read. An ask without a length keeps the
/// 4 MiB grid whatever is set: a root view reads from its address to its
/// window's end, and mesh streams bound that way reach megabytes.
/// shortcut: the default stays 4 MiB until a run with the memory line's
/// window counts has shown what the finer grids give; the same memory
/// asked for with different ranges then lies in more than one window.
fn window() -> u64 {
    static GRID: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *GRID.get_or_init(|| {
        let kb = std::env::var("VICTORY_WINDOW_KB").ok().and_then(|v| v.trim().parse::<u64>().ok());
        grid(kb)
    })
}

/// The window grid in bytes for a setting in KiB: a power of two from
/// 64 KiB to 4 MiB, 4 MiB for anything else.
fn grid(kb: Option<u64>) -> u64 {
    match kb {
        Some(kb) if kb.is_power_of_two() && (64..=4096).contains(&kb) => kb << 10,
        _ => WINDOW,
    }
}

/// The window (start, bytes) of title memory for an ask of `[address,
/// end)` on a grid of `grid` bytes.
fn window_of(address: u64, end: u64, grid: u64) -> (u64, u64) {
    let start = address & !(grid - 1);
    (start, end.next_multiple_of(grid) - start)
}

/// Whether the window of an ask without a length begins at the ask instead
/// of at the 4 MiB line below it. Such an ask (a root view) reads from its
/// address to the end of its 4 MiB cell; what lies below the lowest
/// address ever asked for in the cell is memory the host zeroed and nothing
/// reads (513 of run 65's 782 windows were asked for that way, 2,052 MB;
/// of all windows' 3,236 MB, 1,988 MB were ever copied). With this on, the
/// window is the cell's tail from the ask's step on ([`TAIL_STEP`]); an ask
/// lower in the cell later makes a longer tail, which every ask from then
/// on takes, and the shorter one goes when nothing holds it any more.
/// shortcut: off unless `VICTORY_WINDOW_TAILS=1`. A longer tail is another
/// host buffer than the shorter one: what was bound to the shorter stays
/// right only because every list brings up to date the copy it bound
/// (`draw.rs` keeps a root view's copy with its slot). It pays only
/// together with `VICTORY_WINDOW_KB` below 4096: on the 4 MiB grid an ask
/// with a length in the same cell makes the whole cell's window, and the
/// tail is that.
fn tails() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_WINDOW_TAILS").is_some_and(|v| v == "1"))
}

/// Tails begin on multiples of this. A longer tail is a new host buffer,
/// filled from title memory from its first byte to its last: begun on the
/// 64 KiB page of each ask, a cell whose asks came from the top down made
/// up to 63 of them, one after the other (part of run 71's copies). On
/// this step it is 15 at most, and a tail holds up to 192 KiB it did not
/// need.
const TAIL_STEP: u64 = 256 << 10;

/// The window (start, bytes) a tail ask at `address` makes: from the ask's
/// step ([`TAIL_STEP`]) to the end of its 4 MiB cell.
fn tail_of(address: u64, end: u64) -> (u64, u64) {
    let (cell, len) = window_of(address, end, WINDOW);
    let start = address & !(TAIL_STEP - 1);
    (start, cell + len - start)
}

/// Of `windows` (start, bytes), the one an ask of `[address, end)` that
/// may take any window takes ([`find_any`]): the longest that holds the
/// whole range.
fn holder(windows: impl Iterator<Item = (u64, u64)>, address: u64, end: u64) -> Option<(u64, u64)> {
    windows
        .filter(|&(start, bytes)| start <= address && start + bytes >= end)
        .max_by_key(|&(start, bytes)| (bytes, std::cmp::Reverse(start)))
}

/// Whether windows may be smaller than their 4 MiB cell (a finer grid, or
/// tails): only then is there more than one window to choose from.
fn fine() -> bool {
    tails() || window() < WINDOW
}

/// For the memory line: the bytes of title memory the windows alive lie
/// over (each byte once), beside the windows' own bytes in
/// [`memory`]: the difference is memory that is in more than one window,
/// which is copied once for each.
#[cfg(feature = "diagnostics")]
pub(crate) fn window_cover() -> u64 {
    let loose = LOOSE.write().unwrap_or_else(|e| e.into_inner());
    cover(loose.keys().copied())
}

/// The bytes `windows` (start, bytes; in order of start) lie over, each
/// byte once.
#[cfg_attr(not(any(test, feature = "diagnostics")), allow(dead_code))]
fn cover(windows: impl Iterator<Item = (u64, u64)>) -> u64 {
    let (mut covered, mut reached) = (0, 0);
    for (start, bytes) in windows {
        let end = start + bytes;
        if end > reached {
            covered += end - start.max(reached);
            reached = end;
        }
    }
    covered
}

/// Of `windows` (start, bytes; in order), the longest tail a tail ask at
/// `address` can take: the first that begins in the ask's cell at or below
/// the ask's page and ends where the cell ends.
fn longest_tail(windows: impl Iterator<Item = (u64, u64)>, address: u64, end: u64) -> Option<(u64, u64)> {
    let (cell, len) = window_of(address, end, WINDOW);
    let step = address & !(TAIL_STEP - 1);
    windows
        .filter(|&(start, bytes)| start >= cell && start <= step && start + bytes == cell + len)
        .min()
}

/// Whether `[address, address + len)` lies in one title buffer.
pub(crate) fn in_buffer(address: u64, len: u64) -> Option<(u64, u64)> {
    let end = address.checked_add(len)?;
    let map = buffers_read();
    let found = map.range(..=(address, usize::MAX)).rev().take(64).find(|(_, e)| e.end >= end);
    found.map(|(k, e)| (k.0, e.end - k.0))
}

/// Whether a title buffer of at most `most` bytes lies in `[address, address
/// + len)`, all of it or in part.
pub(crate) fn small_buffer_in(address: u64, len: u64, most: u64) -> bool {
    let map = buffers_read();
    map.range((address.saturating_sub(most), 0)..(address + len, 0))
        .any(|(key, entry)| entry.end > address && entry.end - key.0 <= most)
}

/// A copy of the memory `[start, start + len)` (an arena of
/// [`crate::memory`]'s, its directory, title memory around a small buffer)
/// for the programs that find memory by address, on the card: the structures
/// rays are traced through, read with every step of every ray.
///
/// What shaders write there by address is not brought back, so the copy is
/// the only place that has it. The CPU's side holds the bytes as they were
/// last taken, and only dwords that changed since go up.
pub(crate) fn by_address(start: u64, len: u64) -> Option<Arc<Shadow>> {
    let host = host()?;
    if !cards() || !host.card_ready() {
        return None;
    }
    // At most so much on the card's own memory (4 GiB unless
    // `VICTORY_MEMORY_CARD_MB` says otherwise), and while it has room; past
    // that the side shaders see is in the PC's memory.
    static MOST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    static USED: AtomicU64 = AtomicU64::new(0);
    let most = *MOST.get_or_init(|| {
        let mb = std::env::var("VICTORY_MEMORY_CARD_MB").ok().and_then(|v| v.trim().parse::<u64>().ok());
        mb.unwrap_or(4096) << 20
    });
    let room = host.video_memory().is_none_or(|[budget, used, ..]| used + len < budget / 100 * 97);
    let (staging, data) = host.shared_buffer(len)?;
    let on_card = if room && USED.fetch_add(len, Ordering::Relaxed) + len <= most {
        host.uav_buffer(len).or_else(|| {
            USED.fetch_sub(len, Ordering::Relaxed);
            None
        })
    } else {
        if room {
            USED.fetch_sub(len, Ordering::Relaxed);
        }
        None
    };
    let buffer = match on_card {
        Some(buffer) => {
            BY_ADDRESS_CARD_BYTES.fetch_add(len, Ordering::Relaxed);
            buffer
        }
        None => host.shared_buffer(len)?.0,
    };
    crate::host::name(&staging, || format!("title memory {start:#x}+{len:#x} by address, the CPU's side"));
    crate::host::name(&buffer, || format!("title memory {start:#x}+{len:#x} by address"));
    // (Counted down with the windows' on the card when it goes.)
    WINDOW_CARD_BYTES.fetch_add(len, Ordering::Relaxed);
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    let mut shadow = Shadow::new(buffer, data, gpu, start, len);
    shadow.window = true;
    shadow.changes_only.store(true, Ordering::Relaxed);
    shadow.card = Some(Card {
        staging,
        before: Mutex::default(),
        dirty: Mutex::default(),
        sent: Mutex::default(),
        touched: Default::default(),
        listed: Default::default(),
        me: std::sync::OnceLock::new(),
        size: len,
    });
    let shadow = Arc::new(shadow);
    carded(&shadow);
    Some(shadow)
}

/// Copies of title memory outside buffers, by (start, length).
static LOOSE: std::sync::RwLock<BTreeMap<(u64, u64), Arc<Shadow>>> = std::sync::RwLock::new(BTreeMap::new());

fn loose(address: u64, end: u64, unsized_ask: bool, any: bool) -> Option<Arc<Shadow>> {
    let (cell, _) = window_of(address, end, WINDOW);
    let named = window_of(address, end, if unsized_ask { WINDOW } else { window() });
    // Under the lock, with the handing out: see `let_go_idle`.
    let note = |shadow: &Shadow| {
        // (Read first: the lines are shared by all recording threads.)
        let now = crate::host::moment();
        if shadow.used.load(Ordering::Relaxed) != now {
            shadow.used.store(now, Ordering::Relaxed);
        }
        if shadow.asked[0].load(Ordering::Relaxed) > address {
            shadow.asked[0].fetch_min(address, Ordering::Relaxed);
        }
        if shadow.asked[1].load(Ordering::Relaxed) < end {
            shadow.asked[1].fetch_max(end, Ordering::Relaxed);
        }
        if unsized_ask {
            shadow.unsized_asks.fetch_add(1, Ordering::Relaxed);
        }
    };
    // The window is there already (nearly always): readers share the lock.
    if !(unsized_ask && tails()) && !(any && fine() && !unsized_ask) {
        let map = LOOSE.read().unwrap_or_else(|e| e.into_inner());
        if let Some(shadow) = map.get(&named) {
            note(shadow);
            return Some(shadow.clone());
        }
    }
    let mut map = LOOSE.write().unwrap_or_else(|e| e.into_inner());
    let (start, len) = if unsized_ask && tails() {
        let there = map.range((cell, 0)..=(address, u64::MAX)).map(|(key, _)| *key);
        longest_tail(there, address, end).unwrap_or_else(|| tail_of(address, end))
    } else if any && fine() && !unsized_ask {
        // The windows that begin in the ask's cell at or below the ask (one
        // that begins in a cell below and reaches this far is passed over:
        // the ask then makes its own).
        let there = map.range((cell, 0)..=(address, u64::MAX)).map(|(key, _)| *key);
        holder(there, address, end).unwrap_or(named)
    } else {
        named
    };
    if let Some(shadow) = map.get(&(start, len)) {
        note(shadow);
        return Some(shadow.clone());
    }
    // In place, if asked for and the window's memory can be opened: the
    // window is the title's own memory, with nothing to copy.
    if let Some(placed) = crate::port::place_for(start, len, true).or_else(|| crate::inplace::place_for(start, len, true)) {
        let shadow = Arc::new(Shadow::placed(placed, start, len, true));
        note(&shadow);
        map.insert((start, len), shadow.clone());
        return Some(shadow);
    }
    // One buffer in the card's memory, filled by the CPU through the bus.
    if let Some((buffer, data)) = window_mapped_for(len) {
        crate::host::name(&buffer, || format!("title memory {start:#x}+{len:#x} mapped on the card"));
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, data, gpu, start, len);
        shadow.window = true;
        shadow.mapped = true;
        let shadow = Arc::new(shadow);
        note(&shadow);
        map.insert((start, len), shadow.clone());
        return Some(shadow);
    }
    let (buffer, data) = host()?.shared_buffer(len)?;
    crate::host::name(&buffer, || format!("title memory {start:#x}+{len:#x}"));
    // With room for windows on the card (`window_card_most`): shaders get a
    // buffer there, and the one just made is the CPU's side.
    let (buffer, card) = match window_card_for(len) {
        Some(on_card) => {
            crate::host::name(&on_card, || format!("title memory {start:#x}+{len:#x} on the card"));
            let card = Card {
                staging: buffer,
                before: Mutex::default(),
                dirty: Mutex::default(),
                sent: Mutex::default(),
                touched: Default::default(),
                listed: Default::default(),
                me: std::sync::OnceLock::new(),
                size: len,
            };
            (on_card, Some(card))
        }
        None => (buffer, None),
    };
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    tracing::debug!(
        start = format_args!("{start:#x}"),
        len,
        "loose memory copied to the host"
    );
    let mut shadow = Shadow::new(buffer, data, gpu, start, len);
    shadow.window = true;
    shadow.card = card;
    let shadow = Arc::new(shadow);
    if shadow.card.is_some() {
        carded(&shadow);
    }
    note(&shadow);
    map.insert((start, len), shadow.clone());
    Some(shadow)
}

/// A key of [`EXACT`]: the title address a copy starts at, and its bytes.
type Key = (u64, u64);

/// How many making locks there are ([`Copies::once`]). Two threads never make
/// two copies of one key; two keys share a lock only where the hash puts them
/// there, which costs a little serialisation and never a second copy.
const MAKERS: usize = 64;

/// The most copies of views' own bytes the table keeps, and the askings a copy
/// asked for lately stays.
///
/// `EXACT_MOST` is above the views a frame decides on, not below them: run139
/// saw 682 a frame (117-148 of them on the host's 256 already), so a bound of
/// 256 turned the table over every frame — a copy made into a buffer
/// `CreateCommittedResource`d and `Map`ped, to replace one let go — which is
/// `alloc`'s 17,088 us.
const EXACT_MOST: usize = 1024;
/// Askings a frame makes of the copies table: the 682 views the make path
/// decides on, the 654 per-slot re-decisions (run139), and the extra asking a
/// miss makes to install its copy. The unit here is *askings*, not views — the
/// two differ by nearly half, and a window read as views is under a frame.
const ASKINGS_PER_FRAME: u64 = 682 + 654 + 320;
/// Askings a copy asked for lately stays: two frames of them, so a ring position
/// a frame asks for again is never let go between the two.
const EXACT_LATELY: u64 = 2 * ASKINGS_PER_FRAME;

/// Askings between sweeps of the table. A sweep is a pass over every entry,
/// each an `Arc` count and a COM AddRef/Release pair, and it ran on every miss
/// (256 entries, ~100 misses a frame): one pass in `EXACT_SWEEP` askings is a
/// quarter of the table's own bound, so the table can grow past the bound
/// between sweeps by at most that and no more.
const EXACT_SWEEP: u64 = (EXACT_MOST as u64) / 4;

/// When the table is swept next: not on every miss ([`Copies::sweep`]).
#[derive(Default)]
struct Sweep {
    next: AtomicU64,
}

impl Sweep {
    /// Whether this miss is the one that sweeps: the last sweep `EXACT_SWEEP`
    /// askings back, and claimed here — a compare-exchange, so of the misses
    /// that find it due one sweeps and the others carry on to their copy.
    fn claimed(&self, now: u64) -> bool {
        let last = self.next.load(Ordering::Relaxed);
        now >= last && self.next.compare_exchange(last, now + EXACT_SWEEP, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }
}

/// Which copies to let go, in the order they go, of `(the asking that took it
/// last, whether anything else holds it)`.
///
/// A copy nothing else holds and nothing asked for lately goes whatever the
/// table's size. While the table is still over `most`, the least recently asked
/// of the rest go too — the bound is the table's memory, and a copy let go is
/// made again if a later frame asks for it. A copy a list or a slot holds never
/// goes, however old: it is not a cache entry but the bytes something shows.
fn let_go(entries: &[(u64, bool)], now: u64, lately: u64, most: usize) -> Vec<usize> {
    let idle = |&(used, held): &(u64, bool)| !held && used + lately <= now;
    let mut gone: Vec<usize> = (0..entries.len()).filter(|&i| idle(&entries[i])).collect();
    let kept = entries.len() - gone.len();
    if kept > most {
        let mut fresh: Vec<usize> = (0..entries.len()).filter(|&i| !entries[i].1 && !idle(&entries[i])).collect();
        fresh.sort_unstable_by_key(|&i| entries[i].0);
        gone.extend(fresh.into_iter().take(kept - most));
        gone.sort_unstable();
    }
    gone
}

/// Copies of single buffer views' own bytes ([`exact`]), by (start, bytes),
/// each with the asking that last took it.
///
/// Read-mostly, on purpose: a lookup takes the table shared, so the threads of
/// a heap pass are answered at once, and a miss is made with the table's lock
/// let go, under its key's making lock alone ([`Copies::once`]). Held as one
/// `Mutex` across the allocation, the fill and the idle sweep, the table cost
/// a frame of the city 48,732 us of `cache-wait` (T047, run139): threads
/// queueing behind one thread's `CreateCommittedResource`.
struct Copies<V> {
    map: RwLock<BTreeMap<Key, (V, AtomicU64)>>,
    /// The askings so far. An entry keeps the one that took it last, which is
    /// what tells a copy asked for lately from one to let go ([`Copies::sweep`]);
    /// an `AtomicU64` beside the map's lock, so a lookup records itself holding
    /// only the table shared.
    asked: AtomicU64,
    /// One per [`MAKERS`], by [`maker_of`].
    makers: [Mutex<()>; MAKERS],
    /// When the table is swept next.
    sweeps: Sweep,
}

impl<V> Copies<V> {
    const fn new() -> Self {
        Self {
            map: RwLock::new(BTreeMap::new()),
            asked: AtomicU64::new(0),
            makers: [const { Mutex::new(()) }; MAKERS],
            sweeps: Sweep { next: AtomicU64::new(0) },
        }
    }
}

/// Which making lock a key's copy is made under: the same key always takes the
/// same one, so two threads asking for one key never make two copies of it.
fn maker_of(key: Key) -> usize {
    let hash = (key.0 ^ key.1.rotate_left(32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (hash >> 32) as usize % MAKERS
}

impl<V: Clone> Copies<V> {
    /// The copy `key` has, if it has one, recorded as asked for now: the
    /// table's read lock and nothing else, so any number of threads are
    /// answered at once.
    ///
    /// `timed` prices the wait for the table and the lookup as the split's
    /// `CACHE` and `LOOKUP`: only the make path's asks are priced, so that a
    /// re-decision's lookup is not counted twice.
    fn get(&self, key: Key, timed: bool) -> Option<V> {
        let asking = self.asked.fetch_add(1, Ordering::Relaxed);
        let locking = crate::port_cbv::split::mark_if(timed);
        let map = self.map.read().unwrap_or_else(|e| e.into_inner());
        crate::port_cbv::split::took(crate::port_cbv::split::CACHE, locking);
        let looking = crate::port_cbv::split::mark_if(timed);
        let found = map.get(&key).map(|(value, used)| {
            used.store(asking, Ordering::Relaxed);
            value.clone()
        });
        crate::port_cbv::split::took(crate::port_cbv::split::LOOKUP, looking);
        found
    }

    /// The copy `key` has, made by `make` if it has none.
    ///
    /// `make` runs once per key however many threads ask at once — its copy is
    /// the one the table keeps, so a slot and a heap pass cannot be given two
    /// copies of one key, one of which nothing brings up to date — and never
    /// with the table's lock held: the allocation, the fill and the sweep of
    /// idle copies are the miss's, not the table's. The wait for another
    /// thread's making of the same key is priced as `CACHE` and the insert as
    /// `ALLOC`, where `timed` asks it.
    fn once<F: FnOnce() -> Option<V>>(&self, key: Key, timed: bool, make: F) -> Option<V> {
        if let Some(value) = self.get(key, false) {
            return Some(value);
        }
        let making = crate::port_cbv::split::mark_if(timed);
        let _making = self.makers[maker_of(key)].lock().unwrap_or_else(|e| e.into_inner());
        crate::port_cbv::split::took(crate::port_cbv::split::CACHE, making);
        // (Another thread of this key may have made it while we waited.)
        if let Some(value) = self.get(key, false) {
            return Some(value);
        }
        // A copy that could not be made is not kept: the next ask tries again.
        let value = make()?;
        let inserting = crate::port_cbv::split::mark_if(timed);
        {
            let mut map = self.map.write().unwrap_or_else(|e| e.into_inner());
            map.insert(key, (value.clone(), AtomicU64::new(self.asked.fetch_add(1, Ordering::Relaxed))));
        }
        crate::port_cbv::split::took(crate::port_cbv::split::ALLOC, inserting);
        Some(value)
    }

    /// How many copies the table keeps now.
    fn len(&self) -> usize {
        self.map.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Sweeps the table when it is due ([`Sweep`]), letting go of what
    /// [`let_go`] names, and hands those copies back to the caller — a copy's
    /// buffer can be given out again ([`recycle`]).
    ///
    /// The table is over its bound once in a while, not on every miss: the
    /// gate is one atomic load, and `held` — a `Shadow`'s `Arc` count and its
    /// buffer's COM count, per entry — is paid only when the sweep runs.
    fn sweep(&self, mut held: impl FnMut(&V) -> bool) -> Vec<V> {
        let now = self.asked.load(Ordering::Relaxed);
        if !self.sweeps.claimed(now) {
            return Vec::new();
        }
        let mut map = self.map.write().unwrap_or_else(|e| e.into_inner());
        if map.len() < EXACT_MOST {
            return Vec::new();
        }
        let at: Vec<Key> = map.keys().copied().collect();
        let entries: Vec<(u64, bool)> = map.values().map(|(value, used)| (used.load(Ordering::Relaxed), held(value))).collect();
        let mut gone = Vec::new();
        for i in let_go(&entries, now, EXACT_LATELY, EXACT_MOST) {
            if let Some((value, _)) = map.remove(&at[i]) {
                gone.push(value);
            }
        }
        gone
    }
}

/// Since the last frame line: askings for such copies, and copies made.
static EXACT_STATS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Copies of single views' own bytes, by (start, bytes) ([`Copies`]).
static EXACT: Copies<Arc<Shadow>> = Copies::new();

/// A copy's buffer, given back and waiting to be given out again: the resource,
/// its persistent mapping and its GPU address. Its width is the pool's key
/// ([`SPARES`]), not a field here — a spare carrying its own copy of it is what
/// let the assertion below be a tautology (C1, review of T047).
///
/// A copy's window is its `bytes.next_multiple_of(256)` exactly — `fill_copy`
/// asserts it against the buffer's width — so a spare serves an ask of its own
/// width, and none of another.
struct Spare {
    gpu: u64,
    buffer: ID3D12Resource,
    data: *mut u8,
}

// SAFETY: D3D12 resources are free-threaded and a resource's mapping is
// persistent (`unsafe impl Send for Shadow`, above). A spare is only given back
// by a copy nothing else names: its buffer's COM count was one (no descriptor
// slot keeps it) and its `Arc` the table's alone (no list holds it —
// `HostList`'s `defer_refresh` keeps the `Arc`).
unsafe impl Send for Spare {}
unsafe impl Sync for Spare {}

/// How long a spare rests before it is given out again: `crate::pool`'s `REST`
/// (2,500 ms) for the same reason — nothing the card was told before the moment
/// it was let go is still running — and it costs nothing while none is needed.
const SPARE_REST_MS: u64 = 2500;
/// Spares kept: their bytes, and how many. A frame lets go ~100 copies of ~1 KB,
/// so this holds several frames of them while they rest.
const SPARE_BYTES: u64 = 8 << 20;
const SPARE_MOST: usize = 4096;

/// Buffers by width, oldest first, and what they cost ([`SPARES`]).
struct Spares<T> {
    by_width: BTreeMap<u64, Vec<(u64, T)>>,
    bytes: u64,
    count: usize,
}

impl<T> Spares<T> {
    const fn new() -> Self {
        Self {
            by_width: BTreeMap::new(),
            bytes: 0,
            count: 0,
        }
    }

    /// The spare of `width` that may be given out now, the oldest such: `rest`
    /// says whether the one let go at that moment has rested long enough. `None`
    /// while there is none of that width, or none that has — the ask then makes
    /// a buffer of its own, as it did before there were spares.
    fn take(&mut self, width: u64, mut rest: impl FnMut(u64) -> bool) -> Option<T> {
        let spares = self.by_width.get_mut(&width)?;
        let at = spares.iter().position(|(since, _)| rest(*since))?;
        let (_, spare) = spares.remove(at);
        self.bytes -= width;
        self.count -= 1;
        if spares.is_empty() {
            self.by_width.remove(&width);
        }
        Some(spare)
    }

    /// Gives one back, let go at `since`. The pool's bound is the oldest spares'
    /// first, and one that does not fit once they are gone is not kept.
    ///
    /// A spare wider than the whole pool is refused before any of that: it can
    /// never be kept, so evicting the spares that could be, to make room for it,
    /// would leave an empty pool for nothing. (A copy may be up to `MOST` =
    /// 64 MiB and `view_home` feeds `exact` with view-sized ones, so this is a
    /// width that does occur, not a hypothetical one — S2, review of T047.)
    fn give(&mut self, width: u64, since: u64, spare: T) {
        if width > SPARE_BYTES {
            return;
        }
        while self.count >= SPARE_MOST || self.bytes + width > SPARE_BYTES {
            let Some((oldest, at)) = self.oldest() else { break };
            let spares = self.by_width.get_mut(&oldest).expect("the width of a spare");
            spares.remove(at);
            self.bytes -= oldest;
            self.count -= 1;
            if spares.is_empty() {
                self.by_width.remove(&oldest);
            }
        }
        if self.count >= SPARE_MOST || self.bytes + width > SPARE_BYTES {
            return;
        }
        self.by_width.entry(width).or_default().push((since, spare));
        self.bytes += width;
        self.count += 1;
    }

    /// The width of the spare let go longest ago, and where in its bucket it is
    /// (each bucket is kept oldest first).
    fn oldest(&self) -> Option<(u64, usize)> {
        let mut oldest: Option<(u64, u64)> = None;
        for (&width, spares) in &self.by_width {
            if let Some((since, _)) = spares.first()
                && oldest.is_none_or(|(at, _)| *since < at)
            {
                oldest = Some((*since, width));
            }
        }
        oldest.map(|(_, width)| (width, 0))
    }
}

/// Copies' buffers given back ([`recycle`]).
static SPARES: Mutex<Spares<Spare>> = Mutex::new(Spares::new());

/// Gives a copy's buffer back as a spare, if nothing else can be using it.
///
/// Only the copy the table let go: `Arc::try_unwrap` fails while any thread
/// holds it (a list, or a `FOUND` answer being upgraded), and such a copy is let
/// drop. Not a copy with a card-side buffer, a window of title memory, a mapped
/// card buffer, or one placed in the title's own memory: those are not what
/// [`exact_made`] makes for a view's bytes, and their resources are not this
/// buffer's to hand out.
fn recycle(shadow: Arc<Shadow>) {
    let Ok(copy) = Arc::try_unwrap(shadow) else { return };
    if copy.card.is_some() || copy.window || copy.mapped || copy.place.is_some() {
        return;
    }
    let (width, gpu, data) = (copy.width(), copy.gpu, copy.data);
    // (A handle of our own: dropping the copy releases its, and the resource —
    // and so its mapping — lives while one is held.)
    let buffer = copy.buffer.clone();
    drop(copy);
    SPARES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .give(width, crate::host::moment(), Spare { gpu, buffer, data });
}

/// A copy of the title memory `[address, address + len)` that starts at
/// `address` itself: for a buffer view whose bytes do not start on an
/// element of the copy its buffer has (`descriptor/host.rs` `view_home`).
/// A host view counts its first element from its buffer's start; a console
/// view starts at any address, and the title places views at ring
/// positions inside its big GPU heap. Such a view was refused and its slot
/// read zeros ("buffer view not on an element of its host copy", in every
/// run; upstream VIctory 86a5ed6 found its meshlet culling constants and
/// colour-bake parameter blocks among them and gives each a copy of its
/// own bytes, as here).
///
/// The copy is brought up to date and written back like any other (a list
/// refreshes the copy its view's slot shows, `buffer_copy`). Kept by
/// (start, bytes) for as long as a list or a slot holds it; of the others,
/// those not asked for lately go once there are many (ring positions
/// change every frame).
pub(crate) fn exact(address: u64, len: u64) -> Option<Arc<Shadow>> {
    exact_made(address, len, false)
}

/// [`exact`] with the title's bytes put in before the copy is shown: what a
/// descriptor that shows the copy needs before any list has had the chance to
/// bring it up to date (`crate::descriptor::host` `make_twinned`, a constant
/// buffer view off the host's 256 bytes).
///
/// The bytes put in are the title memory `[address, address + len)` as it is
/// now — `len`, the range the caller justified, and no more. The window the
/// host's 256 round declares past it (`len.next_multiple_of(256)`) is zeroed
/// in the copy: it is in no view the title declared, so it is neither a
/// neighbour's bytes nor memory a read may depend on being there. A copy
/// already kept is filled the same way before it is returned: it may have been
/// made by [`exact`] (a buffer view off its copy's elements), which does not
/// fill, and a descriptor must not show that copy's uninitialised bytes. Not
/// where a submission not yet copied back may be writing the range, or the card
/// keeps it: there the copy holds what its shaders wrote and title memory is
/// older, so the copy is returned as it is and the flight's copy back publishes
/// those bytes ([`Shadow::busy_in`]). Its rounded tail is zeros either way: it
/// lies in no declared range, so nothing but a fill has ever written it, and a
/// fill zeroes it.
pub(crate) fn exact_filled(address: u64, len: u64) -> Option<Arc<Shadow>> {
    exact_made(address, len, true)
}

/// Puts the title memory `[address, address + len)` into the copy's mapping,
/// and zeros the rest of the 256-rounded window a constant buffer view
/// declares. Only `len` is the view's own range: reading the rounded tail from
/// title memory would copy a neighbour's bytes into the descriptor, and would
/// fail the whole read on a page past the view that is not there.
///
/// For a copy no submission may be writing, only: the caller asks first
/// ([`Shadow::busy_in`]). The lock taken here is not the one a plain refresh
/// takes ([`Shadow::update`] takes none); it holds out the writers of a copy's
/// bytes that carry what shaders wrote — a flight's landing
/// ([`Shadow::land_card`], which puts the card's bytes in) and the title's bytes
/// put in under shader writes ([`Shadow::merge_under_writes`],
/// [`Shadow::placed_copy`]). A plain refresh of the copy can run beside a fill;
/// it writes title memory's bytes as this does, and on the ranges the caller's
/// condition leaves, what a fill meets there is a second read of the same title
/// memory, not a submission's bytes.
fn fill_copy(shadow: &Shadow, address: u64, len: u64) {
    let filled = len.next_multiple_of(256) as usize;
    // (The copy's buffer is its 256-rounded window: `exact_made` allocates that
    // and `Shadow::new` keeps `len`. Checked in every build — the `unsafe` below
    // writes `filled` bytes of the mapping — not only in a debug one.)
    assert_eq!(filled as u64, shadow.width(), "the copy's buffer is not its 256-rounded window");
    // T047: the merge lock and the copy itself, priced apart: a lock a frame's
    // other threads hold is not a memcpy, and the fix for each differs.
    let merging = crate::port_cbv::split::mark();
    let _merging = shadow.merging.write().unwrap_or_else(|e| e.into_inner());
    crate::port_cbv::split::took(crate::port_cbv::split::COPY_WAIT, merging);
    let copying = crate::port_cbv::split::mark();
    // SAFETY: the copy's own mapping, `filled` bytes (asserted above to be the
    // buffer's width), mapped on both sides; `read_into` reads the title memory
    // at `address` into its first `len`.
    unsafe {
        let data = std::slice::from_raw_parts_mut(shadow.data, filled);
        crate::host::read_into(address as *const u8, &mut data[..len as usize]);
        data[len as usize..].fill(0);
    }
    crate::port_cbv::split::took(crate::port_cbv::split::COPY, copying);
    crate::port_cbv::split::filled(len);
}

fn exact_made(address: u64, len: u64, fill: bool) -> Option<Arc<Shadow>> {
    /// The largest, and no view the title made on purpose: off its dwords.
    const MOST: u64 = 64 << 20;
    if len == 0 || len > MOST || !address.is_multiple_of(4) {
        return None;
    }
    EXACT_STATS[0].fetch_add(1, Ordering::Relaxed);
    // T047: the table's locks, the lookup under them and a miss's allocation
    // are priced apart, and only for the fill path (`exact_filled`): the
    // `exact` a heap-pass re-decision asks for runs inside that re-decision's
    // own phase and must not be counted twice.
    let key = (address, len);
    if let Some(shadow) = EXACT.get(key, fill) {
        shadow.used.store(crate::host::moment(), Ordering::Relaxed);
        if fill {
            // A copy this key already has may have been made by `exact`
            // (fill = false): a descriptor over it would show a fresh
            // buffer's bytes until a list refreshed it, so fill it here too.
            //
            // Not where a submission not yet copied back may be writing the
            // range, or the card keeps it: what its shaders wrote is in the
            // copy and title memory there is older, so a fill would put the
            // title's bytes over them and the copy back would find nothing of
            // the shaders' to put in title memory — the exclusion
            // `Shadow::update` makes, asked here. The descriptor shows the copy
            // as it is; those bytes are the shaders' until the flight lands, and
            // that flight's copy back publishes them.
            if !shadow.busy_in(address as usize, (address + len) as usize) {
                fill_copy(&shadow, address, len);
            }
        }
        return Some(shadow);
    }
    // A miss: its copy is allocated, swept for and filled with the table's lock
    // let go, under this key's making lock alone (T047), so the threads of a
    // heap pass are not queued behind one thread's `CreateCommittedResource`.
    EXACT.once(key, fill, || {
        let allocating = crate::port_cbv::split::mark_if(fill);
        // (What the table lets go is given back to the pool of spares, so it is
        // swept before this miss asks for a buffer: one let go now is one this
        // miss may be handed.)
        for gone in EXACT.sweep(|shadow| Arc::strong_count(shadow) > 1 || crate::host::references(&shadow.buffer) > 1) {
            recycle(gone);
        }
        let width = len.next_multiple_of(256);
        let spare = SPARES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(width, |since| crate::host::long_ago(since, SPARE_REST_MS, 0));
        let made = match spare {
            Some(spare) => Some(spare),
            None => host().and_then(|h| h.shared_buffer(width)).map(|(buffer, data)| {
                // SAFETY: a live buffer.
                let gpu = unsafe { buffer.GetGPUVirtualAddress() };
                Spare { gpu, buffer, data }
            }),
        };
        let Some(Spare { buffer, data, gpu }) = made else {
            crate::port_cbv::split::took(crate::port_cbv::split::ALLOC, allocating);
            return None;
        };
        // (The buffer is asked, not the record of what was asked for: on the
        // spare branch the width came from the pool's key, and a tautology there
        // is what let the assert pass while telling nobody anything. This is the
        // one place a copy's buffer and the window `fill_copy` fills are said to
        // be one — for a spare and for a fresh allocation alike — before either
        // writes `filled` bytes of the mapping.)
        // SAFETY: a live buffer.
        let buffered = unsafe { buffer.GetDesc() }.Width;
        assert_eq!(buffered, width, "a copy's buffer is not the 256-rounded window of the view it is for");
        crate::host::name(&buffer, || format!("title view {address:#x}+{len:#x}"));
        let shadow = Arc::new(Shadow::new(buffer, data, gpu, address, len));
        crate::port_cbv::split::made();
        // (The allocation is priced up to here and the insert after the fill, so
        // a copy's own phases are not inside it: the split's phases must not
        // nest. The insert is priced where the table takes its lock.)
        crate::port_cbv::split::took(crate::port_cbv::split::ALLOC, allocating);
        if fill {
            fill_copy(&shadow, address, len);
        } else {
            // A spare still holds the copy that held it before. A copy made
            // without a fill is shown by a descriptor until a list refreshes it
            // ([`exact_filled`] fills for that reason), so it starts as a fresh
            // buffer's does — zeros, not another view's constants.
            // SAFETY: the copy's own mapping, its whole width (its 256-rounded
            // window, `Shadow::new` of `width` bytes).
            unsafe { std::ptr::write_bytes(shadow.data, 0, width as usize) };
        }
        EXACT_STATS[1].fetch_add(1, Ordering::Relaxed);
        OWN_MADE.fetch_add(1, Ordering::Relaxed);
        Some(shadow)
    })
}

/// Copies of single views' bytes made since the start.
pub(crate) static OWN_MADE: AtomicU64 = AtomicU64::new(0);

/// With the frame line: the buffer views that got a copy of their own
/// bytes ([`exact`]), per frame over `frames`, and the copies kept now.
/// Nothing while there are none.
pub(crate) fn exact_line(frames: f64) {
    let [asked, made] = [0, 1].map(|i| EXACT_STATS[i].swap(0, Ordering::Relaxed));
    if asked == 0 {
        return;
    }
    let kept = EXACT.len();
    tracing::info!(
        "buffer views off their copy's elements (they were refused and read zeros; VICTORY_VIEW_BYTES=0 refuses them again): \
         {:.1} asked for per frame, {:.1} copies of their own bytes made per frame, {kept} kept",
        asked as f64 / frames,
        made as f64 / frames
    );
}

#[cfg(test)]
mod window_tests {
    use super::{
        WINDOW, cover, default_card_limits_mb, grid, holder, longest_tail, resolve_card_limits,
        tail_of, window_of, window_victims,
    };

    #[test]
    fn window_budget_evicts_oldest_only_until_it_fits() {
        const M: u64 = 1 << 20;
        // Oldest first: 10, 20 and 30 MiB. Keeping 50 MiB must free only the
        // oldest copy (60 MiB left before, 50 MiB after).
        let entries = [(1u64, 10 * M, 1usize), (2, 20 * M, 2), (3, 30 * M, 3)];
        assert_eq!(window_victims(&entries, 50 * M), vec![0]);
        // A tighter cap takes the newest as well.
        assert_eq!(window_victims(&entries, 20 * M), vec![0, 1, 2]);
    }

    #[test]
    fn window_budget_counts_one_copy_under_several_keys_once() {
        const M: u64 = 1 << 20;
        // The first two entries are one copy; 50 MiB is live, not 80.
        // Without dedupe both would be picked to reach a 40 MiB cap.
        let entries = [(1u64, 30 * M, 7usize), (2, 30 * M, 7), (3, 20 * M, 8)];
        assert_eq!(window_victims(&entries, 40 * M), vec![0]);
    }

    #[test]
    fn card_limits_scale_with_local_vram_budget() {
        const GIB: u64 = 1 << 30;
        const MIB: u64 = 1 << 20;

        // Unknown (WARP / query failure) and <= 12 GiB keep the 12 GB baseline.
        assert_eq!(default_card_limits_mb(None), (16, 512));
        assert_eq!(default_card_limits_mb(Some(8 * GIB)), (16, 512));
        assert_eq!(default_card_limits_mb(Some(11 * GIB)), (16, 512));
        assert_eq!(default_card_limits_mb(Some(12 * GIB)), (16, 512));

        // 16 GB tier (> 12 GiB, < 20 GiB), including WDDM budgets around 13.5–15 GiB.
        assert_eq!(default_card_limits_mb(Some(13 * GIB)), (4, 2048));
        assert_eq!(default_card_limits_mb(Some(14 * GIB)), (4, 2048));
        assert_eq!(default_card_limits_mb(Some(15 * GIB)), (4, 2048));
        assert_eq!(default_card_limits_mb(Some(16 * GIB)), (4, 2048));

        // 24–32+ GB tier (>= 20 GiB): 1 MiB min, 25% of budget capped at 8192 MiB.
        assert_eq!(default_card_limits_mb(Some(20 * GIB)), (1, 5120));
        assert_eq!(default_card_limits_mb(Some(24 * GIB)), (1, 6144));
        assert_eq!(default_card_limits_mb(Some(32 * GIB)), (1, 8192));
        assert_eq!(default_card_limits_mb(Some(48 * GIB)), (1, 8192));

        // Explicit env overrides always win, clamp min to >= 1 MiB, and saturate on overflow.
        assert_eq!(resolve_card_limits(Some(32 * GIB), Some(8), Some(4096)), (8 * MIB, 4096 * MIB));
        assert_eq!(resolve_card_limits(Some(12 * GIB), Some(0), Some(1024)), (MIB, 1024 * MIB));
        assert_eq!(resolve_card_limits(None, Some(u64::MAX), Some(u64::MAX)), (u64::MAX, u64::MAX));
        assert_eq!(resolve_card_limits(None, None, None), (16 * MIB, 512 * MIB));
    }

    /// An ask that may take any window takes the longest that holds all of
    /// it, and none that holds only a part.
    #[test]
    fn an_ask_takes_the_longest_window_that_holds_it() {
        let cell = 0xd_1200_0000u64;
        let (ask, end) = (cell + 0x9_0000, cell + 0xb_0000);
        assert_eq!(holder([].into_iter(), ask, end), None);
        let there = [
            (cell, 0x4_0000),            // ends below the ask
            (cell + 0x8_0000, 0x2_0000), // holds its first half only
            (cell + 0x8_0000, 0x4_0000), // holds it
            (cell + 0x4_0000, 0x10_0000), // holds it, longer
            (cell + 0xa_0000, 0x40_0000), // begins above it
        ];
        assert_eq!(holder(there.into_iter(), ask, end), Some((cell + 0x4_0000, 0x10_0000)));
        // Of two as long, the one that begins lower.
        let two = [(cell + 0x8_0000, 0x8_0000), (cell + 0x4_0000, 0x8_0000)];
        assert_eq!(holder(two.into_iter(), ask, end), Some((cell + 0x4_0000, 0x8_0000)));
    }

    /// What windows lie over counts each byte once.
    #[test]
    fn overlapping_windows_cover_their_memory_once() {
        assert_eq!(cover([].into_iter()), 0);
        let apart = [(0x10_0000u64, 0x4_0000u64), (0x20_0000, 0x4_0000)];
        assert_eq!(cover(apart.into_iter()), 0x8_0000);
        // One inside another, one overlapping its end, one touching.
        let over = [
            (0x10_0000u64, 0x10_0000u64),
            (0x14_0000, 0x4_0000),
            (0x1c_0000, 0x8_0000),
            (0x24_0000, 0x4_0000),
        ];
        assert_eq!(cover(over.into_iter()), 0x18_0000);
    }

    /// A tail runs from the ask's page to the end of its 4 MiB cell, and an
    /// ask takes the longest tail there is that holds it.
    #[test]
    fn tails_run_to_the_cells_end_and_the_longest_is_taken() {
        let cell = 0xd_1200_0000u64;
        let ask = cell + 0x12_3456;
        assert_eq!(tail_of(ask, ask + 1), (cell + 0x10_0000, WINDOW - 0x10_0000));
        // The cell's first page: the whole cell, the window there always was.
        assert_eq!(tail_of(cell + 0xffff, cell + 0x1_0000), (cell, WINDOW));
        let end = cell + WINDOW;
        let tail = |from: u64| (cell + from, WINDOW - from);
        // Nothing there, or only tails that begin above the ask.
        assert_eq!(longest_tail([].into_iter(), ask, ask + 1), None);
        assert_eq!(longest_tail([tail(0x20_0000)].into_iter(), ask, ask + 1), None);
        // The longest of those that hold the ask; windows that do not reach
        // the cell's end (cut on a finer grid for asks with a length) and
        // windows of other cells are not tails.
        let there = [
            (cell - WINDOW, WINDOW),
            (cell, 0x4_0000),
            tail(0x8_0000),
            tail(0x10_0000),
            (cell + 0x10_0000, 0x4_0000),
            tail(0x20_0000),
        ];
        assert_eq!(longest_tail(there.into_iter(), ask, ask + 1), Some(tail(0x8_0000)));
        let (start, bytes) = tail(0x8_0000);
        assert!(start <= ask && start + bytes == end);
        // The whole cell's window is the longest tail of all.
        let with_whole = [(cell, WINDOW), tail(0x8_0000)];
        assert_eq!(longest_tail(with_whole.into_iter(), ask, ask + 1), Some((cell, WINDOW)));
    }

    /// The setting takes powers of two from 64 KiB to 4 MiB; anything else
    /// leaves the grid as it was.
    #[test]
    fn the_grid_is_a_power_of_two_or_the_default() {
        assert_eq!(grid(None), WINDOW);
        assert_eq!(grid(Some(4096)), WINDOW);
        assert_eq!(grid(Some(1024)), 1 << 20);
        assert_eq!(grid(Some(256)), 256 << 10);
        assert_eq!(grid(Some(64)), 64 << 10);
        for bad in [0, 32, 100, 1000, 8192] {
            assert_eq!(grid(Some(bad)), WINDOW, "{bad}");
        }
    }

    /// A window holds its ask and is cut on the grid; on the default grid
    /// it is the window there always was.
    #[test]
    fn windows_hold_their_ask_on_the_grid() {
        let (address, end) = (0xd_1234_5678u64, 0xd_1234_5678u64 + 0x9000);
        assert_eq!(window_of(address, end, WINDOW), (0xd_1200_0000, 4 << 20));
        assert_eq!(window_of(address, end, 1 << 20), (0xd_1230_0000, 1 << 20));
        assert_eq!(window_of(address, end, 256 << 10), (0xd_1234_0000, 256 << 10));
        // An ask across a grid line takes both cells.
        let end = address + 0x4_0000;
        assert_eq!(window_of(address, end, 256 << 10), (0xd_1234_0000, 512 << 10));
        for g in [64u64 << 10, 256 << 10, 1 << 20, WINDOW] {
            let (start, len) = window_of(address, end, g);
            assert!(start <= address && start + len >= end);
            assert!(start % g == 0 && len % g == 0);
        }
    }
}

/// T047: the copies table's access rules — one copy per key, made with the
/// table's lock let go — pinned on a table of plain numbers.
///
/// What a copy *is* has nothing to do with the rules, and a `Shadow` needs a
/// device; a table of `Arc<AtomicU64>` is the same table. Why the rules matter
/// is in the plan rather than in a profile: one `Mutex` held across the
/// allocation made fourteen threads wait 48,732 us a frame of `cache-wait`
/// (run139) for one thread's `CreateCommittedResource`, and a key made twice
/// would leave a slot showing a copy nothing brings up to date.
#[cfg(test)]
mod copies_tests {
    use super::{Copies, maker_of};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier, mpsc};
    use std::time::{Duration, Instant};

    /// A copy, in these tests: the number it was made with.
    type Copy = Arc<AtomicU64>;

    fn made(what: u64) -> Copy {
        Arc::new(AtomicU64::new(what))
    }

    #[test]
    fn an_ask_the_table_has_not_is_answered_with_nothing() {
        let table = Copies::<Copy>::new();
        assert!(table.get((0x1000, 256), false).is_none(), "a lookup of a key nothing made answered with a copy");
        assert_eq!(table.len(), 0, "a lookup inserted a copy");
    }

    #[test]
    fn a_maker_that_answers_nothing_keeps_nothing() {
        let table = Copies::<Copy>::new();
        assert!(table.once((0x6000, 256), false, || None).is_none(), "a copy that could not be made was answered");
        assert_eq!(table.len(), 0, "a copy that could not be made was kept");
        let mut tries = 0;
        assert!(table.once((0x6000, 256), false, || {
            tries += 1;
            Some(made(3))
        })
        .is_some());
        assert_eq!(tries, 1, "a failure was remembered: the next ask of that key did not try again");
    }

    #[test]
    fn an_ask_of_a_kept_copy_records_itself_as_asked_for() {
        let table = Copies::<Copy>::new();
        let key = (0x7000, 256);
        table.once(key, false, || Some(made(7))).expect("a copy is made");
        let asked = || table.map.read().unwrap_or_else(|e| e.into_inner()).get(&key).unwrap().1.load(Ordering::Relaxed);
        let first = asked();
        table.get(key, false).expect("the copy is there");
        assert!(asked() > first, "an ask of a copy did not record itself: the sweep could not tell it was wanted");
        assert_eq!(table.len(), 1, "an ask of a copy inserted another");
    }

    #[test]
    fn a_copy_is_made_with_the_tables_lock_let_go() {
        let table = Copies::<Copy>::new();
        let copy = table
            .once((0x5000, 256), false, || {
                assert!(
                    table.map.try_write().is_ok(),
                    "the table's lock was held while a copy was allocated: that is what made fourteen threads queue behind one \
                     CreateCommittedResource (T047, run139)"
                );
                Some(made(2))
            })
            .expect("a copy is made");
        assert_eq!(copy.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn another_keys_ask_is_answered_while_a_copy_is_made() {
        let table = Arc::new(Copies::<Copy>::new());
        let (ready, ready_rx) = mpsc::channel::<()>();
        let (go, go_rx) = mpsc::channel::<()>();
        let (asking, answered) = mpsc::channel::<bool>();
        let reader = {
            let table = table.clone();
            std::thread::spawn(move || {
                table.once((0x8000, 256), false, || Some(made(1))).expect("the reader's own copy");
                ready.send(()).unwrap();
                go_rx.recv().unwrap();
                asking.send(table.get((0x8000, 256), false).is_some()).unwrap();
            })
        };
        ready_rx.recv().expect("the reader made its copy");
        table
            .once((0x9000, 256), false, || {
                go.send(()).unwrap();
                let answered = answered.recv_timeout(Duration::from_secs(5)).expect(
                    "another key's ask waited for this copy to be made: the table's lock is held across the allocation",
                );
                assert!(answered, "the other key's copy was not there to be answered");
                Some(made(4))
            })
            .expect("a copy is made");
        reader.join().expect("the reader panicked");
    }

    #[test]
    fn one_key_is_made_once_however_many_threads_ask() {
        let table = Arc::new(Copies::<Copy>::new());
        let makes = Arc::new(AtomicUsize::new(0));
        let at = Arc::new(Barrier::new(8));
        let key = (0x4000, 512);
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (table, makes, at) = (table.clone(), makes.clone(), at.clone());
                std::thread::spawn(move || {
                    at.wait();
                    table
                        .once(key, false, || {
                            makes.fetch_add(1, Ordering::Relaxed);
                            // (Long enough for the other seven to be inside the
                            // ask, so the making lock is what answers them.)
                            std::thread::sleep(Duration::from_millis(20));
                            Some(made(9))
                        })
                        .expect("every ask of one key is answered")
                })
            })
            .collect();
        let copies: Vec<Copy> = threads.into_iter().map(|t| t.join().expect("a thread panicked")).collect();
        assert_eq!(makes.load(Ordering::Relaxed), 1, "one key was made into more than one copy");
        for copy in &copies {
            assert!(
                Arc::ptr_eq(copy, &copies[0]),
                "two threads were given different copies of one key: the one the table keeps and one nothing brings up to date"
            );
        }
    }

    #[test]
    fn copies_of_distinct_keys_are_made_beside_each_other() {
        // Eight keys on eight making locks: two on one would serialise by
        // design and this test would fail for the wrong reason.
        let mut keys: Vec<(u64, u64)> = Vec::new();
        let mut shards = std::collections::BTreeSet::new();
        for i in 0..10_000u64 {
            let key = (0x1_0000 + i * 0x1000, 256);
            if shards.insert(maker_of(key)) {
                keys.push(key);
            }
            if keys.len() == 8 {
                break;
            }
        }
        assert_eq!(keys.len(), 8, "ten thousand keys never landed on eight making locks");
        let table = Arc::new(Copies::<Copy>::new());
        let inside = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = keys
            .iter()
            .map(|&key| {
                let (table, inside) = (table.clone(), inside.clone());
                std::thread::spawn(move || {
                    table
                        .once(key, false, || {
                            inside.fetch_add(1, Ordering::SeqCst);
                            let began = Instant::now();
                            while inside.load(Ordering::SeqCst) < 8 {
                                assert!(
                                    began.elapsed() < Duration::from_secs(10),
                                    "two keys were made one after the other: copies of different keys serialise"
                                );
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            Some(made(1))
                        })
                        .expect("a copy is made")
                })
            })
            .collect();
        for thread in threads {
            thread.join().expect("a maker panicked");
        }
        assert_eq!(table.len(), 8, "not every key's copy was kept");
    }
}

/// T047: what a copy's allocation costs — a buffer given back and given out
/// again rather than `CreateCommittedResource`d — pinned on a pool of numbers.
///
/// The device parts (`ID3D12Resource`, its mapping) are the payload; what these
/// pin is the policy: the rest, the width, and the bound.
#[cfg(test)]
mod spare_tests {
    use super::Spares;

    /// `crate::pool`'s rest: a piece given back is not given out again for
    /// 2,500 ms (`SPARE_REST_MS`, and `pool::REST`).
    fn rested(since: u64, now: u64) -> bool {
        since + 2500 <= now
    }

    #[test]
    fn a_spare_is_given_out_again_only_after_its_rest() {
        let mut pool: Spares<u64> = Spares::new();
        pool.give(256, 10, 1);
        assert_eq!(
            pool.take(256, |since| rested(since, 10 + 2499)),
            None,
            "a spare was given out again before what the card was told of it could have finished"
        );
        assert_eq!(pool.take(256, |since| rested(since, 10 + 2500)), Some(1), "a spare that had rested was not given out");
        assert_eq!(pool.take(256, |since| rested(since, 10 + 2500)), None, "one spare was given out twice");
    }

    #[test]
    fn a_spare_is_never_given_out_for_another_width() {
        let mut pool: Spares<u64> = Spares::new();
        pool.give(512, 0, 1);
        assert_eq!(
            pool.take(256, |_| true),
            None,
            "a buffer of another width was handed out for a 256-byte window: a copy's window is its buffer's width exactly (fill_copy asserts it)"
        );
        assert_eq!(pool.take(512, |_| true), Some(1));
    }

    #[test]
    fn the_pool_stays_in_its_bound_and_lets_the_oldest_go_first() {
        // A width of 4 KiB, so the bound that binds is the bytes' and not the
        // count's (8 MiB of them is 2,048 spares, under `SPARE_MOST`).
        const WIDTH: u64 = 4096;
        let mut pool: Spares<u64> = Spares::new();
        let mut given = 0u64;
        while pool.bytes + WIDTH <= super::SPARE_BYTES {
            pool.give(WIDTH, given, given);
            given += 1;
        }
        assert_eq!(pool.bytes, super::SPARE_BYTES, "the pool did not fill to its bound");
        assert!(pool.count < super::SPARE_MOST, "the count's bound, not the bytes', was what filled it");
        pool.give(WIDTH, given, given);
        assert_eq!(pool.bytes, super::SPARE_BYTES, "the pool grew past its bound");
        let since: Vec<u64> = pool.by_width[&WIDTH].iter().map(|(since, _)| *since).collect();
        assert!(!since.contains(&0), "the spare let go longest ago was not the one let go to stay in the bound");
        assert!(since.contains(&given), "the spare just given back was not kept");
    }

    /// S2, review of T047: a copy can be wider than this whole pool — `exact_made`
    /// takes up to 64 MiB and `view_home` feeds `exact` with view-sized ones — and
    /// such a spare can never be kept. Evicting the spares that *could* be, to
    /// make room for it, emptied the pool for nothing.
    #[test]
    fn a_spare_wider_than_the_pool_leaves_the_others_intact() {
        let mut pool: Spares<u64> = Spares::new();
        for i in 0..4u64 {
            pool.give(4096, i, 100 + i);
        }
        let (bytes, count) = (pool.bytes, pool.count);
        assert_eq!(count, 4);
        pool.give(16 << 20, 9, 999);
        assert_eq!(
            (pool.bytes, pool.count),
            (bytes, count),
            "a spare wider than the pool emptied it of the spares that fit"
        );
        assert!(!pool.by_width.contains_key(&(16 << 20)), "a spare that can never fit was kept anyway");
        assert_eq!(pool.take(4096, |_| true), Some(100), "a spare that fit was let go");
    }
}

/// T047: when the copies table is swept, and what it lets go.
#[cfg(test)]
mod sweep_tests {
    use super::{ASKINGS_PER_FRAME, EXACT_LATELY, EXACT_MOST, EXACT_SWEEP, Sweep, let_go};

    /// A frame of the city decides on 682 views (run139).
    const VIEWS_PER_FRAME: u64 = 682;

    #[test]
    fn the_sweep_is_claimed_once_and_not_on_every_miss() {
        let sweep = Sweep::default();
        assert!(sweep.claimed(0), "the first miss does not sweep");
        assert!(!sweep.claimed(0), "two misses swept for one due sweep");
        for now in 1..EXACT_SWEEP {
            assert!(!sweep.claimed(now), "a sweep was due again {now} askings after the last, not {EXACT_SWEEP}");
        }
        assert!(sweep.claimed(EXACT_SWEEP), "no sweep is due {EXACT_SWEEP} askings after the last");
    }

    #[test]
    fn the_bound_is_sized_to_a_frame_and_not_under_it() {
        assert!(
            EXACT_MOST >= 700,
            "the table's bound is under a frame's ring positions (682 views a frame, run139): copies are let go and made again every frame"
        );
        assert!(
            ASKINGS_PER_FRAME > VIEWS_PER_FRAME,
            "a frame's askings are taken for its views: the make path's 682 and the heap pass's 654 are both askings of this table"
        );
        assert!(
            EXACT_LATELY >= 2 * ASKINGS_PER_FRAME,
            "a copy asked for once a frame is let go between frames: the window is in askings, and a frame makes more of them than it has views"
        );
        assert!(EXACT_SWEEP > 0 && EXACT_SWEEP < EXACT_MOST as u64, "a sweep is never due, or runs at once again");
    }

    #[test]
    fn a_copy_asked_for_every_frame_is_kept() {
        // Every entry asked for within the last frame, the table at its bound.
        let now = 100_000u64;
        let entries: Vec<(u64, bool)> = (0..EXACT_MOST).map(|i| (now - (i as u64 % ASKINGS_PER_FRAME), false)).collect();
        assert!(
            let_go(&entries, now, EXACT_LATELY, EXACT_MOST).is_empty(),
            "a copy asked for within the last frame was let go: it would be made again, which is the allocation this is for"
        );
        // The same entries, three frames later: nothing holds them.
        let entries: Vec<(u64, bool)> =
            (0..EXACT_MOST).map(|i| (now - 3 * ASKINGS_PER_FRAME - (i as u64 % ASKINGS_PER_FRAME), false)).collect();
        assert_eq!(
            let_go(&entries, now, EXACT_LATELY, EXACT_MOST).len(),
            EXACT_MOST,
            "a copy nothing holds and nothing asked for in three frames was kept"
        );
    }

    #[test]
    fn what_a_list_or_a_slot_holds_is_never_let_go() {
        let entries = [(0u64, true), (0, false), (1, false)];
        assert_eq!(
            let_go(&entries, 10_000, EXACT_LATELY, EXACT_MOST),
            vec![1, 2],
            "a copy something holds was let go, or one nothing holds was kept"
        );
        // Not to stay in the bound either: a copy a slot shows is not a cache
        // entry but the bytes the slot's view reads.
        let held: Vec<(u64, bool)> = (0..4).map(|i| (i, true)).collect();
        assert!(
            let_go(&held, 1_000_000, EXACT_LATELY, 0).is_empty(),
            "a copy a slot shows was let go to stay under the bound"
        );
    }

    #[test]
    fn over_the_bound_the_least_recently_asked_go_too() {
        // Both asked for lately; the bound is one. The older goes.
        let entries = [(1u64, false), (2, false)];
        assert_eq!(let_go(&entries, 100, EXACT_LATELY, 1), vec![0], "the bound did not let the least recently asked go");
        // With room for both, neither does.
        assert!(let_go(&entries, 100, EXACT_LATELY, 2).is_empty(), "a copy within the bound was let go");
    }
}

/// T047: what a thread remembers of the per-slot re-decision — an answer given
/// back without a lock, at the epoch it was given, and only for the ask it was
/// given for.
///
/// What the answer *is* (a copy) needs a device; the rules do not, and they are
/// the ones a wrong cache would break: an answer of another ask, or one from
/// before a table changed, would point a slot's refresh at the wrong copy.
#[cfg(test)]
mod answer_tests {
    use super::{Memo, Shadow};
    use std::sync::Arc;

    /// A remembered answer, in these tests.
    type Answer = u64;

    #[test]
    fn an_empty_memo_answers_nothing() {
        let memo = Memo::<Answer>::new();
        assert_eq!(memo.get(0x7f00_0000_0110, 256, 1), None, "an empty memo answered an ask");
        assert_eq!(memo.get(0, 0, 0), None, "an empty memo answered the ask its zeroed slots spell");
    }

    #[test]
    fn an_answer_is_given_back_at_the_epoch_it_was_given() {
        let mut memo = Memo::<Answer>::new();
        memo.put(0x7f00_0000_0110, 256, 7, 42);
        assert_eq!(memo.get(0x7f00_0000_0110, 256, 7), Some(&42), "an answer given a moment ago was not given back");
    }

    #[test]
    fn an_answer_is_not_given_back_after_a_table_changed() {
        let mut memo = Memo::<Answer>::new();
        memo.put(0x7f00_0000_0110, 256, 7, 42);
        assert_eq!(
            memo.get(0x7f00_0000_0110, 256, 8),
            None,
            "an answer from before a title buffer changed was given back: its copy may not be the one the address belongs to now"
        );
    }

    #[test]
    fn an_answer_is_never_given_back_for_another_ask() {
        // Two asks that share this memo's slot, *found* rather than hoped for:
        // 4,096 asks into 2,048 slots must collide (pigeonhole), and the first
        // slot already taken names the pair. The first cut of this test walked
        // addresses by 0x1000 and would have met its own slot 1,693 steps
        // later, past the bound it checked — so it tested the walk, not the
        // memo, and passed only on a day the hash was kind.
        let mut first: std::collections::HashMap<usize, u64> = std::collections::HashMap::new();
        let mut pair = None;
        for i in 0..4096u64 {
            let address = 0x7f00_0000_0000 + i * 0x100;
            match first.entry(Memo::<Answer>::at(address, 256)) {
                std::collections::hash_map::Entry::Occupied(seen) => {
                    pair = Some((*seen.get(), address));
                    break;
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(address);
                }
            }
        }
        let (a, b) = pair.expect("4,096 asks into 2,048 slots did not collide, which cannot happen");
        assert_ne!(a, b, "the pair found is one ask");
        assert_eq!(
            Memo::<Answer>::at(a, 256),
            Memo::<Answer>::at(b, 256),
            "the pair found does not share a slot, so this test proves nothing"
        );

        let mut memo = Memo::<Answer>::new();
        memo.put(a, 256, 7, 1);
        assert_eq!(memo.get(a, 256, 7), Some(&1), "an answer given a moment ago was not given back");
        memo.put(b, 256, 7, 2);
        assert_eq!(memo.get(b, 256, 7), Some(&2), "the ask that took the slot was not answered");
        assert_eq!(memo.get(a, 256, 7), None, "an ask was answered with another ask's answer: they share a slot, not a key");

        // The same address at another size is another ask, and asks another
        // slot: the size is part of the key, not only the address.
        let other = (2u32..4096)
            .map(|k| 256 * k)
            .find(|&size| Memo::<Answer>::at(a, u64::from(size)) != Memo::<Answer>::at(a, 256))
            .expect("no size of one address asks another slot");
        let mut sizes = Memo::<Answer>::new();
        sizes.put(a, 256, 7, 3);
        sizes.put(a, u64::from(other), 7, 4);
        assert_eq!(sizes.get(a, 256, 7), Some(&3), "a view of another size was answered with this one's answer");
        assert_eq!(sizes.get(a, u64::from(other), 7), Some(&4), "the view of the other size was not answered");
    }

    #[test]
    fn the_last_answer_of_an_ask_replaces_the_one_before() {
        let mut memo = Memo::<Answer>::new();
        memo.put(0x7f00_0000_0110, 256, 7, 1);
        memo.put(0x7f00_0000_0110, 256, 7, 2);
        assert_eq!(memo.get(0x7f00_0000_0110, 256, 7), Some(&2), "an answer was not replaced by the later one");
    }

    #[test]
    fn a_memo_is_bounded() {
        let mut memo = Memo::<Answer>::new();
        for i in 0..10_000u64 {
            memo.put(0x7f00_0000_0000 + i * 0x100, 256, 7, i);
        }
        assert_eq!(memo.slots.len(), Memo::<Answer>::MOST, "the memo grew past its size: a long run would grow it without end");
        assert!(
            Memo::<Answer>::MOST >= 700,
            "the memo is smaller than a pass's slots (654-661 a frame, run139): answers would be lost before the pass ended"
        );
    }

    /// S1, review of T047: the answer a re-decision works out is of the tables it
    /// *started* with. `register`/`unregister` can land between its lookup and
    /// its store — `exact` may sit on the copies table's making lock for
    /// hundreds of microseconds — and an answer stamped with the epoch it ended
    /// at would be served, for that whole epoch, with the `bytes` of a range the
    /// address no longer belongs to. Nothing is memoised across the change; the
    /// ask is worked out again at the new epoch.
    #[test]
    fn an_answer_worked_out_across_a_change_is_not_memorised() {
        // A copy of a view's bytes with no host buffer behind it (`Shadow::unbacked`):
        // what the memo holds is the copy, and the rule here is when it is stored.
        let data = Box::leak(vec![0u8; 256].into_boxed_slice()).as_mut_ptr();
        let (address, size, bytes) = (0x2_0000_0000u64, 256u32, 192u64);
        let copy = Shadow::unbacked(address, data, bytes, false);

        let changed = super::epoch();
        // A title buffer comes or goes while the ask's lookups run.
        super::changed();
        assert_ne!(super::epoch(), changed, "the epoch did not move");
        super::exact_answer(address, size, &copy, bytes, changed);
        assert!(
            super::exact_answered(address, size).is_none(),
            "an answer of the tables before a title buffer changed was remembered as one of after it: its range is the buffer that left"
        );

        // The same answer, offered at the epoch it was worked out at, is kept and
        // given back with the copy and the bytes it was worked out with.
        let changed = super::epoch();
        super::exact_answer(address, size, &copy, bytes, changed);
        let (answered, answered_bytes) = super::exact_answered(address, size).expect("an answer of its own epoch was not kept");
        assert!(Arc::ptr_eq(&answered, &copy), "the memo answered with another copy");
        assert_eq!(answered_bytes, bytes, "the memo answered with another range");
    }
}

/// T010 review B2: what [`exact_filled`] may read, and what the copy it makes
/// may hold past the view. The fill reads `len.next_multiple_of(256)` bytes
/// from the title, while the copy is of `len` — the range `make_twinned`
/// justified (`min(constant_bytes(size), shadow.left(address)) & !3`). The
/// padding the host's 256 round adds is in no view the title declared, so it
/// must be zeros: those bytes are a neighbour's, and a neighbour's page need
/// not be there at all.
#[cfg(test)]
mod exact_fill_tests {
    use super::{Shadow, exact_filled};

    /// The dword the fixture's title memory holds, distinct per dword and
    /// never zero.
    const PATTERN: u32 = 0xa5a5_0000;

    /// The host GPU, without which no copy of title memory can be made.
    fn fixture(what: &str) -> &'static crate::host::Host {
        match crate::host::host() {
            Some(host) => host,
            None => panic!(
                "{what}: no host D3D12 device was made, so no copy of title memory can be made or read. \
                 This test needs the host GPU; it fails here rather than passing without looking"
            ),
        }
    }

    /// The copy's own bytes from `from`, `len` of them.
    fn head(copy: &Shadow, from: usize, len: usize) -> Vec<u8> {
        let width = copy.width() as usize;
        assert!(from + len <= width, "the copy's buffer is {width} bytes, not {len} from {from}");
        // SAFETY: the copy's own mapping, `width` bytes, mapped on both sides.
        unsafe { std::slice::from_raw_parts(copy.data.add(from), len).to_vec() }
    }

    /// Title memory of `bytes`, page-aligned in it, a dword of distinct
    /// non-zero patterns each, and a page of room past them.
    struct Memory {
        memory: Vec<u8>,
        /// Offset of the page-aligned start in `memory`.
        at: usize,
    }

    impl Memory {
        fn new(bytes: usize) -> Memory {
            let mut memory = vec![0u8; bytes + 8192];
            let at = (memory.as_ptr() as u64).next_multiple_of(4096) as usize - memory.as_ptr() as usize;
            for (i, dword) in memory[at..at + bytes + 4096].chunks_exact_mut(4).enumerate() {
                dword.copy_from_slice(&(PATTERN + i as u32).to_le_bytes());
            }
            Memory { memory, at }
        }

        /// The address the page-aligned memory starts at.
        fn page(&self) -> u64 {
            self.memory.as_ptr() as u64 + self.at as u64
        }

        /// What the title has at `from`, `len` bytes.
        fn bytes(&self, from: usize, len: usize) -> &[u8] {
            &self.memory[self.at + from..self.at + from + len]
        }
    }

    /// A reservation of the test's, released however the test ends: a test
    /// that fails must not leave a guard page behind for the next one.
    struct Reserved(*mut std::ffi::c_void);

    impl Drop for Reserved {
        fn drop(&mut self) {
            use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
            // SAFETY: the reservation this fixture made, nothing of it kept.
            unsafe { VirtualFree(self.0, 0, MEM_RELEASE) };
        }
    }

    /// T010 review B2(a): the 256-byte fill must not take the title's bytes
    /// past the view's `len` into the padding the descriptor declares. The
    /// fixture's memory there is mapped and holds non-zero patterns — a
    /// neighbour's bytes, which the console's view never covered and which no
    /// refresh will ever correct (`Shadow.len == len`).
    #[test]
    fn an_exact_copy_pads_the_256_rounding_with_zeros() {
        let _host = fixture("the padding of an exact copy");
        let title = Memory::new(0x2000);
        let address = title.page() + 0x110;
        let past = title.bytes(0x110 + 96, 4).to_vec();
        assert!(
            past.iter().any(|&b| b != 0),
            "the fixture's bytes past the view are zero: the padding assertion below could pass by accident"
        );
        let copy = exact_filled(address, 96).expect("a copy of the view's bytes");
        assert_eq!(copy.width(), 256, "the copy's buffer is not the 256 bytes the host's rounding wants");
        assert_eq!(
            head(&copy, 0, 96),
            title.bytes(0x110, 96).to_vec(),
            "the copy does not hold the view's own 96 bytes"
        );
        assert_eq!(
            head(&copy, 96, 160),
            vec![0u8; 160],
            "the 256-byte fill took the title's bytes past the view into the padding [96, 256): the descriptor \
             declares them part of the constant buffer, they are a neighbour's, and no refresh corrects them"
        );
    }

    /// T010 review B2(b), kept as a guard rather than as RED evidence: the
    /// view's last bytes lie in the last committed page and the page after
    /// them is not there. The copy must hold the prefix it can read and zeros
    /// past it. Measured at `8e64b470` on the lane's real read path this
    /// passes — the prefix is the title's and `[96, 256)` is zero — so the
    /// review's "the whole read fails and the legitimate prefix goes with it"
    /// hypothesis is disproven for this path (the safe copy writes what lies
    /// before the fault). It stays as an immediate-GREEN safety guard: it
    /// fails if a fill ever reads past the copy's own extent, loses the prefix
    /// on a page that is not there, or leaves the padding uninitialised.
    #[test]
    fn a_fill_across_a_guard_page_keeps_the_prefix_it_can_read() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc};
        let _host = fixture("a fill across a guard page");
        // SAFETY: a reservation of ours, nothing of it committed.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 3 * 4096, MEM_RESERVE, PAGE_NOACCESS) };
        assert!(!base.is_null(), "the fixture's reservation");
        let _reserved = Reserved(base);
        // SAFETY: the first two pages of the reservation.
        assert_eq!(
            unsafe { VirtualAlloc(base, 2 * 4096, MEM_COMMIT, PAGE_READWRITE) },
            base,
            "the fixture's committed pages"
        );
        // The view's 96 bytes end exactly where the page that stays away begins.
        let address = base as u64 + 2 * 4096 - 96;
        let pattern: Vec<u8> = (0..24u32).flat_map(|i| (PATTERN + i).to_le_bytes()).collect();
        // SAFETY: the last 96 bytes of the committed pages.
        unsafe { std::ptr::copy_nonoverlapping(pattern.as_ptr(), address as *mut u8, 96) };
        let copy = exact_filled(address, 96).expect("a copy of the view's bytes");
        assert_eq!(copy.width(), 256, "the copy's buffer is not the 256 bytes the host's rounding wants");
        assert_eq!(
            head(&copy, 0, 96),
            pattern,
            "the copy does not hold the view's own 96 bytes: the 256-byte fill ran into the page past the view \
             and the legitimate prefix went with it"
        );
        assert_eq!(
            head(&copy, 96, 160),
            vec![0u8; 160],
            "the padding [96, 256) is not zeros: nothing was written there, so it holds a fresh buffer's \
             uninitialised bytes"
        );
    }
}

/// For device-removed reports: the copy of title memory whose host range
/// starts closest below host GPU address `va`, and where `va` is in it.
pub(crate) fn near(va: u64) -> String {
    let mut all: Vec<(u64, u64, u64)> = buffers()
        .values()
        .filter_map(|e| e.shadow.as_deref().map(|s| (s.gpu, s.start, s.len)))
        .collect();
    all.extend(
        LOOSE
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|s| (s.gpu, s.start, s.len)),
    );
    let below = all.iter().filter(|c| c.0 <= va).max();
    let above = all.iter().filter(|c| c.0 > va).min();
    let mut text = match below {
        Some(&(gpu, start, len)) => format!(
            "; the nearest title memory copy below it: {start:#x}+{len:#x} at host {gpu:#x}, offset {:#x}",
            va - gpu
        ),
        None => "; no title memory copy below it".into(),
    };
    if let Some(&(gpu, start, len)) = above {
        text.push_str(&format!(
            "; the nearest above: {start:#x}+{len:#x} at host {gpu:#x} ({} copies in all)",
            all.len()
        ));
    }
    text
}

#[cfg(test)]
mod dirty_at_tests {
    use super::{dirty_known, dirty_remember};

    /// The "not untouched" a span is given is kept for that one span, of that
    /// one copy, at the one count of takes it was asked at: no other span is
    /// answered by it, and a copy that takes a range again is asked again
    /// (`VICTORY_REFRESH_EPOCH=1`: `nothing_new` asks and `update`, right after
    /// it for the same span, does not).
    #[test]
    fn a_span_answered_not_clean_is_asked_once_a_take() {
        dirty_remember(9, 4, 0x1000, 0x2000);
        assert!(dirty_known(9, 4, 0x1000, 0x2000));
        assert!(!dirty_known(9, 5, 0x1000, 0x2000), "the copy took a range again");
        assert!(!dirty_known(8, 4, 0x1000, 0x2000), "another copy");
        assert!(!dirty_known(9, 4, 0x1000, 0x3000), "another span");
        assert!(!dirty_known(9, 4, 0x0800, 0x2000));
        assert!(dirty_known(9, 4, 0x1000, 0x2000) || true);
        // (This thread is the test's own: leave nothing behind for the next.)
        dirty_remember(0, 0, 0, 0);
        assert!(!dirty_known(9, 4, 0x1000, 0x2000));
    }
}

/// T004: the copy's declared-set generation, in both directions. A plan records
/// it when its runs are made and every point of use compares it (`host/plan.rs`,
/// `Batch::resolve`), so which one of the copy's operations move it is the
/// whole of R2's soundness.
#[cfg(test)]
mod epoch_tests {
    use super::Shadow;

    const BLOCK: usize = 64 << 10;

    /// The generation moves when a range the set does **not** hold is declared,
    /// and not when one it holds is declared again — the title declares the same
    /// ranges thousands of times a frame, and an epoch that moved with each
    /// would refuse nearly every claim there is (`t003-refresh-readiness.md`
    /// §10, R2) — and it moves when a range that left the set is done with,
    /// not for one the copy never held.
    ///
    /// (The other direction has no other witness: bumping the epoch for every
    /// `writing` is the unsound change, it refuses claims that should stand, and
    /// every test in `host::refresh_tests` still passes it.)
    #[test]
    fn the_epoch_moves_for_a_new_range_and_not_for_a_held_one() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        const LEN: usize = 4 * BLOCK;
        const FROM: usize = BLOCK + 512;
        const N: usize = 1024;
        // SAFETY: plain allocations, never given back (the copy names them).
        let (title, data) = unsafe {
            (
                VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) as usize,
                VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) as *mut u8,
            )
        };
        assert_ne!(title, 0, "the title's memory");
        assert!(!data.is_null(), "the copy's memory");
        let copy = Shadow::unbacked(title as u64, data, LEN as u64, false);
        let fresh = copy.pending_epoch();
        copy.writing(title + FROM, N);
        let declared = copy.pending_epoch();
        assert_eq!(declared, fresh + 1, "declaring a range did not move the epoch");
        // (A dispatch declares the same range thousands of times a frame.)
        copy.writing(title + FROM, N);
        copy.writing(title + FROM, N);
        assert_eq!(copy.pending_epoch(), declared, "re-declaring a range the set holds moved the epoch");
        // A done-with range the copy never held leaves the set as it was ...
        copy.copy_back_done(&[(title + 2 * BLOCK, title + 2 * BLOCK + N)]);
        assert_eq!(copy.pending_epoch(), declared, "a range the copy never held moved the epoch");
        // ... and the one it held leaves it.
        copy.copy_back_done(&[(title + FROM, title + FROM + N)]);
        assert_eq!(copy.pending_epoch(), declared + 1, "a range leaving the declared set did not move the epoch");
    }
}

/// §7.6's replay: what a collected refresh costs against the list it replaces,
/// on the heap run89's census found — no game data, no trace and no kernel
/// asking: the journal is the test's own and the copy's notes are the census's
/// shape (`docs/knowledge-base/t021-dirty-index-decision.md` 1, 6.1, 7.6).
///
/// Ignored, so the ordinary suite keeps to the fixtures: the test's own note has
/// the exact invocation, optimized (`--profile diag`), and why a dev build's
/// numbers are not the gate's.
#[cfg(test)]
mod replay_tests {
    use super::{PAGE, Shadow};
    use std::time::{Duration, Instant};

    /// The heap run89's census found: 174.0 MiB, 2,784 × 64 KiB
    /// (`docs/knowledge-base/t005-allocation-census.md` 6).
    const HEAP_BLOCKS: usize = 2_784;
    /// The blocks one refresh found written, run89's 984.74 (t021 §6.1): the
    /// list today's walk is handed.
    const NOTED: usize = 985;
    /// The blocks a collected refresh hands the walk: run89 copied 167.05 blocks
    /// in 7.02 runs, one to a piece (§6.1).
    const DIRTY: usize = 7;
    /// A piece's blocks: 4 MiB of 64 KiB.
    const PIECE_BLOCKS: usize = (4 * 1024 * 1024) / PAGE;
    /// Refreshes a frame runs over the heap: 23.80 (§1).
    const PER_FRAME: f64 = 23.8;
    /// The asking the copy took every block at, and the one the seven were
    /// written at — after the take, as a refresh's writes are.
    const TAKEN_AT: u64 = 10;
    const WRITTEN_AT: u64 = 11;
    /// §7.6's gate for the snapshot and the collection together: 0.3 ms a frame
    /// at 23.80 refreshes, 12,605 ns a refresh.
    const GATE_NS: u64 = 12_605;
    /// Batches a median is taken of, and the refreshes in one.
    const BATCHES: usize = 9;
    const REFRESHES: usize = 200;

    /// t021 §7.6's replay. Ignored, and run optimized — a dev build's numbers
    /// are not this gate's:
    ///
    /// ```text
    /// cargo test --profile diag -p victory-gpu --lib --features diagnostics \
    ///   --target x86_64-pc-windows-msvc \
    ///   shadow::replay_tests::a_replay_of_the_heaps_refreshes_measures_the_collector_against_the_list_it_replaces \
    ///   -- --ignored --exact --nocapture --test-threads=1
    /// ```
    ///
    /// (Measured at 2,136/1,830 ns a refresh — baseline/candidate — 43.6 µs a
    /// frame at 23.80 refreshes, 1.17×. The `diag` profile is the optimized one
    /// the gate is read at; `cargo test` without it is a debug build, and its
    /// numbers are not comparable.)
    ///
    /// The sweep is not §4.1's curve of a whole span gone dirty: it is the
    /// fraction of a run's refreshes that fall back to the journal's list (the
    /// summaries not kept, or a `writes` that cannot answer), so it prices the
    /// collection at a fallback rate and says nothing of what a span with more of
    /// it written costs the walk. Its absolute numbers also drift between runs —
    /// the all-raw endpoint read ~4.2 µs a refresh against the 2.14 µs baseline
    /// line of the same run — so the paired baseline/candidate ratio (`speedup`)
    /// is the measurement to read, not an absolute ns.
    #[test]
    #[ignore = "a replay benchmark, optimized: cargo test --profile diag -p victory-gpu --lib --features diagnostics --target x86_64-pc-windows-msvc shadow::replay_tests::a_replay_of_the_heaps_refreshes_measures_the_collector_against_the_list_it_replaces -- --ignored --exact --nocapture --test-threads=1 (a dev build's numbers are not valid for the gate)"]
    fn a_replay_of_the_heaps_refreshes_measures_the_collector_against_the_list_it_replaces() {
        // The summaries and the switch, armed for this thread: `Journal::note`
        // raises the summaries of the journal below, and the collector answers
        // only with both (`crate::watch::armed_asks_in`, cleared on drop).
        let _armed = crate::watch::armed_asks_in(Vec::new(), true, true);

        // The heap's copy: 2,784 blocks of title memory at an address the
        // journal's summaries reach. Its CPU side is one page of this test's —
        // nothing here copies a byte, and `Shadow::taken` reads the copy's notes
        // and not the memory — so the 174 MiB is address space, never touched.
        let base = crate::watch::unused_span(HEAP_BLOCKS);
        let room = vec![0u8; PAGE];
        let copy = Shadow::unbacked((base * PAGE) as u64, room.as_ptr() as *mut u8, (HEAP_BLOCKS * PAGE) as u64, false);
        {
            // Every block taken at one asking, no range note over them, none
            // untaken: the shape of a heap every refresh has swept (§1).
            let mut notes = copy.copied.lock().unwrap_or_else(|e| e.into_inner());
            notes.pages.fill(TAKEN_AT);
            notes.untaken = 0;
        }

        // The seven blocks written since: one in each of seven pieces, as a
        // collected refresh's dirty blocks fall.
        let dirty: Vec<usize> = (0..DIRTY).map(|piece| piece * PIECE_BLOCKS + PIECE_BLOCKS / 2).collect();
        // The rest of the journal's list: `NOTED` blocks in all, spread over the
        // heap as its writes are.
        let mut noted: Vec<usize> = Vec::with_capacity(NOTED - DIRTY);
        let mut step = 0usize;
        while noted.len() < NOTED - DIRTY {
            let block = (step * 7) % HEAP_BLOCKS;
            if !dirty.contains(&block) {
                noted.push(block);
            }
            step += 1;
        }
        noted.sort_unstable();
        let mut written: Vec<(usize, u64)> = noted.iter().map(|&block| (base + block, TAKEN_AT)).collect();
        written.extend(dirty.iter().map(|&block| (base + block, WRITTEN_AT)));
        written.sort_unstable();
        // (Built once, before the clock: a refresh pays for the collection, not
        // for the journal.)
        let journal = crate::watch::Replay::new(&written);

        let (from, to) = (base * PAGE, (base + HEAP_BLOCKS) * PAGE);
        let span = (base, base + HEAP_BLOCKS);
        // (Before the clock: the collector hands the walk the seven, and the list
        // it replaces is the journal's 985 — the walk's 984.74 visits a refresh.)
        let taken = copy.taken(from, to);
        let collected = journal.collect(span.0, span.1, Some(&taken));
        assert_eq!(collected.len(), DIRTY, "the collector hands over the dirty blocks alone");
        assert_eq!(
            collected.iter().map(|&(page, _)| page).collect::<Vec<_>>(),
            dirty.iter().map(|&block| base + block).collect::<Vec<_>>(),
            "and they are the blocks written since the take"
        );
        assert_eq!(journal.raw(span.0, span.1).len(), NOTED, "the list today's walk is handed");
        assert_eq!(journal.collect(span.0, span.1, None).len(), NOTED, "and the collector's own fallback");
        {
            let notes = copy.copied.lock().unwrap_or_else(|e| e.into_inner());
            assert!(notes.pages.iter().all(|&stamp| stamp == TAKEN_AT), "every block of the copy is the take's");
            assert_eq!(notes.untaken, 0, "and none untaken");
        }

        // One batch: `REFRESHES` refreshes, `fallback` of them as a run with the
        // collector off does it — no snapshot, the journal's whole list.
        let batch = |fallback: f64| -> Duration {
            let raws = (REFRESHES as f64 * fallback).round() as usize;
            let started = Instant::now();
            let mut sink = 0usize;
            for i in 0..REFRESHES {
                let list = if i < raws {
                    journal.raw(span.0, span.1)
                } else {
                    let taken = copy.taken(from, to);
                    journal.collect(span.0, span.1, Some(&taken))
                };
                sink += std::hint::black_box(&list).len();
            }
            let took = started.elapsed();
            std::hint::black_box(sink);
            took
        };
        // The median batch, ns a refresh: one clock reading can be a scheduler's
        // and not the work's.
        let per_refresh = |fallback: f64| -> u64 {
            let mut ns: Vec<u64> = (0..BATCHES)
                .map(|_| (batch(fallback).as_nanos() / REFRESHES as u128) as u64)
                .collect();
            ns.sort_unstable();
            ns[ns.len() / 2]
        };
        // (Two batches not reported: the first 22 KiB snapshot allocation, and
        // the journal's nodes into cache.)
        let _ = batch(1.0);
        let _ = batch(0.0);

        let baseline = per_refresh(1.0);
        let candidate = per_refresh(0.0);
        println!(
            "T006 replay: heap_blocks={HEAP_BLOCKS} noted={NOTED} dirty={DIRTY} refreshes_per_frame={PER_FRAME} batches={BATCHES} refreshes_per_batch={REFRESHES}"
        );
        println!(
            "T006 replay: baseline_ns_per_refresh={baseline} candidate_ns_per_refresh={candidate} candidate_us_per_frame={:.3} speedup={:.2}",
            candidate as f64 * PER_FRAME / 1e3,
            baseline as f64 / candidate.max(1) as f64
        );
        for fallback in [0.0, 0.10, 0.25, 0.33, 0.50, 1.00] {
            let ns = per_refresh(fallback);
            println!(
                "T006 replay: fallback={fallback:.2} ns_per_refresh={ns} us_per_frame={:.3}",
                ns as f64 * PER_FRAME / 1e3
            );
        }
        // §7.6's gate: with nothing falling back, the snapshot and the collection
        // are within 0.3 ms of a 23.80-refresh frame, and cheaper than the list
        // they replace.
        assert!(
            candidate <= GATE_NS,
            "the collector's snapshot and collection cost {candidate} ns a refresh, {:.3} ms a frame at {PER_FRAME} refreshes: over the {GATE_NS} ns a refresh (0.3 ms) gate",
            candidate as f64 * PER_FRAME / 1e6
        );
        assert!(
            candidate < baseline,
            "the collector costs {candidate} ns a refresh, the list it replaces {baseline}: not cheaper"
        );
        println!(
            "T006 replay: gate=pass candidate_ns_per_refresh={candidate} limit_ns_per_refresh={GATE_NS} baseline_ns_per_refresh={baseline}"
        );
    }
}

/// Test-only: how many `Shadow::update`s of one copy are in the air at once.
///
/// R3 (`t003-refresh-readiness.md` §10) forbids more than one: a copy's page
/// notes are not re-entrant on one thread, and run27 froze on exactly that
/// (`runs-hang.md`). `wide`'s wrapper cannot tell — it decrements its
/// outstanding count after `job()` — so the count is measured here and the
/// tests assert it; nothing in production compiles this module.
#[cfg(test)]
pub(crate) mod overlap {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};

    use super::Shadow;

    /// The most `Shadow::update`s of one copy that were ever in the air at the
    /// same time.
    static MOST: AtomicU32 = AtomicU32::new(0);

    fn in_air() -> &'static Mutex<std::collections::HashMap<usize, u32>> {
        static IN_AIR: OnceLock<Mutex<std::collections::HashMap<usize, u32>>> = OnceLock::new();
        IN_AIR.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
    }

    /// Counts this update of `copy` in; the guard counts it out, however the
    /// update ends.
    pub(crate) struct InAir(usize);

    /// Counts one `Shadow::update` of `copy` in.
    pub(crate) fn enter(copy: &Shadow) -> InAir {
        let key = std::ptr::from_ref(copy) as usize;
        let mut now = in_air().lock().unwrap_or_else(|e| e.into_inner());
        let count = now.entry(key).or_insert(0);
        *count += 1;
        MOST.fetch_max(*count, Ordering::Relaxed);
        InAir(key)
    }

    impl Drop for InAir {
        fn drop(&mut self) {
            let mut now = in_air().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(count) = now.get_mut(&self.0) {
                *count = count.saturating_sub(1);
            }
        }
    }

    /// The most updates of one copy that were ever in the air at once (R3: at
    /// most one).
    pub(crate) fn most() -> u32 {
        MOST.load(Ordering::Relaxed)
    }
}
