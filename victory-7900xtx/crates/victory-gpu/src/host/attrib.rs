//! Diagnostics: what a submission's time on the card is made of, by operation
//! (`VICTORY_GPU_ATTRIB=1`).
//!
//! One query heap of `POOL` timestamps, one mapped readback buffer, one
//! allocator, and `POOL` lists recorded once: each of nothing but `EndQuery` on
//! its own query and the resolve of that one into its own word. A submission is
//! sent with one of them at each boundary between the segments its list array
//! already falls into ([`victory_attrib::plan`]), inside the same
//! `ExecuteCommandLists` calls it sent before: no command moves, no call is
//! added, nothing waits.
//!
//! The probes are taken under the submission lock, at the fence value the
//! submission's last `Signal` will carry ([`victory_attrib::final_target`]), and
//! read once when that fence is observed — sync path after its groups, `settle`
//! and `relay_land` for the flights. A probe is free again only once its results
//! have been read and given back ([`victory_attrib::Pool`]); the fence passing
//! is not a release, because between the two the card has run the probe while
//! the submission that owns it has not yet read it, and taking it then would
//! hand the older submission the newer one's ticks.
//!
//! What it cannot see it says so: the copy queue, uploads sent ahead, the fetch
//! lists of compares and the present's copy are submissions of their own or of
//! another queue, and [`victory_attrib::line`] names them rather than folding
//! their time into a role, into idle, or into zero.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use victory_attrib::{Book, Offer, Pool, Refusal, Reserved, Role, Shape, Slot};
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::Host;

/// Probe lists in the pool. The count `spans` carries, and generous for one
/// landing pass of 30-60 submissions a frame.
const POOL: usize = 512;

/// The probes, their results and the sums of one window.
struct Attrib {
    _allocator: ID3D12CommandAllocator,
    _heap: ID3D12QueryHeap,
    _back: ID3D12Resource,
    /// The mapped timestamps, one a probe.
    data: usize,
    lists: Vec<ID3D12CommandList>,
    /// The drawing queue's own ticks a millisecond, from its frequency.
    ticks_per_ms: f64,
    pool: Pool,
    book: Book,
    /// Where one submission's ticks are read into, then handed to the sums.
    scratch: Vec<u64>,
}

// SAFETY: free-threaded objects, and a mapping only read behind the lock.
unsafe impl Send for Attrib {}

static ATTRIB: Mutex<Option<Option<Attrib>>> = Mutex::new(None);

/// Submissions whose landing dropped their probes unread (a fence that never
/// came, a device that went, a plan that did not match its lists): counted and
/// printed, never counted as measured.
static UNREAD: AtomicU64 = AtomicU64::new(0);

/// Whether the counters are asked for. `switch::on`, so `=0` turns them off and
/// the submission is exactly what it was.
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_GPU_ATTRIB"))
}

/// Whether `VICTORY_CARD_SPANS` is inserting lists of its own. Read here rather
/// than borrowed from `spans` (whose switch is its own): spans puts a list in
/// front and one behind and shifts `firsts` **without** pushing a mark, so a
/// plan made from the marks afterwards would name segments that no longer begin
/// where it thinks. Same expression, same reading, so the two always agree.
fn card_spans() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_SPANS").is_some_and(|v| v == "1"))
}

/// `copystat::Timed`'s kind as the counters' own role: the one place the two
/// meet, so an index can never be read off the wrong enum.
fn role(timed: crate::copystat::Timed) -> Role {
    match timed {
        crate::copystat::Timed::Prelude => Role::Prelude,
        crate::copystat::Timed::Title(_) => Role::Title,
        crate::copystat::Timed::Steps => Role::Steps,
        crate::copystat::Timed::Compare => Role::Compare,
        crate::copystat::Timed::Other => Role::Other,
    }
}

/// The probes one submission took, held by its `Sent` and then its `Flight`.
///
/// Dropped without being read, it is counted ([`UNREAD`]) rather than forgotten:
/// a landing path that skips a token must not look like a measurement of zero.
#[derive(Default)]
pub(super) struct Held(Option<Reserved>);

impl Held {
    /// Nothing measured.
    pub(super) fn none() -> Held {
        Held(None)
    }

    /// The probes, for a caller that is about to read them.
    pub(super) fn take(&mut self) -> Option<Reserved> {
        self.0.take()
    }

    /// Whether there is something to read.
    pub(super) fn is_some(&self) -> bool {
        self.0.is_some()
    }

    /// The submission fence its probes wait for, if it has any.
    pub(super) fn target(&self) -> Option<u64> {
        self.0.as_ref().map(|reserved| reserved.target())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.0.is_some() {
            UNREAD.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Rewrites a submission's list array for the counters, if the marks describe it
/// and the pool can cover it, and returns the cuts to send it with and the token
/// to read once its fence is observed.
///
/// Called with the submission lock held and `target` the value the submission's
/// last signal will carry. With the switch off, beside card spans, under
/// `VICTORY_GPU_TIMING`, when the marks say nothing usable, or when the pool has
/// fewer probes than this submission would take, nothing is inserted and the
/// array, `firsts` and the cuts are exactly what they were.
pub(super) fn attribute(
    host: &Host,
    marks: &[(usize, crate::copystat::Timed)],
    firsts: &mut Vec<usize>,
    parts: &[usize],
    lists: &mut Vec<Option<ID3D12CommandList>>,
    target: u64,
) -> (Vec<usize>, Held) {
    // What the submission sends today, which is also what it sends whenever
    // nothing below is inserted.
    let today = || -> Vec<usize> {
        parts
            .iter()
            .filter_map(|&n| firsts.get(n).copied())
            .collect()
    };
    if !on() {
        return (today(), Held::none());
    }
    let mut made = ATTRIB.lock().unwrap_or_else(|e| e.into_inner());
    let attrib = match made.get_or_insert_with(|| {
        host.make_attrib()
            .inspect_err(
                |e| tracing::warn!(error = %e, "no probes for the card's time by operation"),
            )
            .ok()
    }) {
        Some(attrib) => attrib,
        None => return (today(), Held::none()),
    };
    // SAFETY: a plain query, under the submission lock.
    let completed = unsafe { host.fence.GetCompletedValue() };
    let segments: Vec<victory_attrib::Segment> = marks
        .iter()
        .map(|&(at, timed)| victory_attrib::Segment {
            at,
            role: role(timed),
        })
        .collect();
    let shape = Shape {
        lists: lists.len(),
        segments: &segments,
        firsts,
        parts,
    };
    let offer = Offer {
        enabled: true,
        card_spans: card_spans(),
        timing: super::timing(),
        budget: attrib.pool.budget(completed, target),
    };
    let decision = victory_attrib::plan(&shape, offer);
    if let Some(why) = decision.refusal() {
        attrib.book.note_refused(why);
        return (today(), Held::none());
    }
    let want = decision.plan().probes();
    let probes = match attrib.pool.take(want, completed, target) {
        Ok(probes) => probes,
        Err(why) => {
            // The budget said it could; if it cannot after all, the submission
            // goes as it would have, and says so.
            attrib.book.note_refused(why);
            return (today(), Held::none());
        }
    };
    let plan = decision.into_plan();
    let mut slots = Vec::with_capacity(plan.slots().len());
    let mut next = probes.iter();
    let mut whole = true;
    for slot in plan.slots() {
        match slot {
            Slot::Real(i) => slots.push(lists[*i].clone()),
            Slot::Probe => match next.next().and_then(|&probe| attrib.lists.get(probe)) {
                Some(list) => slots.push(Some(list.clone())),
                // A probe that is not there: no partial set is ever sent.
                None => {
                    whole = false;
                    break;
                }
            },
        }
    }
    if !whole || slots.len() != plan.slots().len() {
        attrib.pool.give_back(&probes);
        attrib.book.note_refused(Refusal::Malformed);
        return (today(), Held::none());
    }
    *lists = slots;
    *firsts = plan.firsts().to_vec();
    attrib.book.note_probed();
    (
        plan.cuts().to_vec(),
        Held(Some(Reserved::new(probes, plan.roles().to_vec(), target))),
    )
}

/// Reads a submission's probes, once, at the fence value the caller observed,
/// and gives them back only on success. A pending read leaves the token and its
/// probes owned; any refused read leaves the slots permanently owned rather
/// than risking an early re-stamp, and the submission is counted as unread.
pub(super) fn read(held: &mut Held, completed: u64) {
    // A pending read neither takes the token nor touches the mapping: its
    // probes remain owned by this submission and are never re-stamped early.
    if held.target().is_some_and(|target| completed != u64::MAX && completed < target) {
        return;
    }
    let Some(mut reserved) = held.take() else {
        return;
    };
    let mut made = ATTRIB.lock().unwrap_or_else(|e| e.into_inner());
    let Some(Some(attrib)) = made.as_mut() else {
        UNREAD.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let n = reserved.probes().len();
    if attrib.scratch.len() < n {
        attrib.scratch.resize(n, 0);
    }
    if completed != u64::MAX {
        // SAFETY: both the words and the recorded submission fence are inside
        // the mapping. The target check above proves the resolves ran. The CPU
        // never writes the readback buffer, and each word is read once while
        // the slot is owned (see `victory_attrib::Pool`).
        unsafe {
            let at = attrib.data as *const u64;
            for (i, &probe) in reserved.probes().iter().enumerate() {
                attrib.scratch[i] = at.add(probe).read_volatile();
            }
        }
    }
    match reserved.read(completed, &attrib.scratch[..n], &mut attrib.book) {
        Ok(slots) => attrib.pool.give_back(slots),
        Err(_) => {
            // A failed read never releases probes: in particular, a slot whose
            // earlier resolve has not completed can never be re-stamped. The
            // unread submission is counted instead of becoming a zero sample.
            UNREAD.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The frame-rate line: what the window's submissions were made of, by role,
/// and what was not measured. Silent until something happened, and it is the
/// only place these counters are divided by frames.
pub(super) fn line(frames: f64) {
    let unread = UNREAD.swap(0, Ordering::Relaxed);
    let mut made = ATTRIB.lock().unwrap_or_else(|e| e.into_inner());
    let Some(Some(attrib)) = made.as_mut() else {
        return;
    };
    let text = victory_attrib::line(&attrib.book, attrib.ticks_per_ms, frames, unread);
    attrib.book.restart();
    if let Some(text) = text {
        tracing::info!("{text}");
    }
}

impl Host {
    fn make_attrib(&self) -> windows::core::Result<Attrib> {
        let device = &self.device;
        // SAFETY: plain object creation; lists of one allocator recorded one
        // after the other, as `spans::make_spans` does.
        unsafe {
            let mut heap: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    Count: POOL as u32,
                    NodeMask: 0,
                },
                &mut heap,
            )?;
            let heap = heap.ok_or_else(windows::core::Error::empty)?;
            let back = self
                .read_back_buffer(8 * POOL as u64)
                .ok_or_else(windows::core::Error::empty)?;
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data))?;
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let mut lists = Vec::with_capacity(POOL);
            for i in 0..POOL as u32 {
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(
                    0,
                    D3D12_COMMAND_LIST_TYPE_DIRECT,
                    &allocator,
                    None,
                )?;
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, i);
                list.ResolveQueryData(
                    &heap,
                    D3D12_QUERY_TYPE_TIMESTAMP,
                    i,
                    1,
                    &back,
                    u64::from(i) * 8,
                );
                list.Close()?;
                lists.push(list.cast()?);
            }
            Ok(Attrib {
                _allocator: allocator,
                _heap: heap,
                _back: back,
                data: data as usize,
                lists,
                // The queue that runs the lists, never the title-facing
                // synthetic 100 MHz (`queue::TIMESTAMP_FREQUENCY`).
                ticks_per_ms: self.queue.GetTimestampFrequency()? as f64 / 1000.0,
                pool: Pool::new(POOL),
                book: Book::default(),
                scratch: vec![0; POOL],
            })
        }
    }
}
