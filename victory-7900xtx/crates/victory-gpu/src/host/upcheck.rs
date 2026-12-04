//! Diagnostics (`VICTORY_UPCOPY_CHECK=1`; off by default): whether what goes
//! up to a copy in the card's memory is older than what the card holds.
//!
//! What every send up rests on: outside ranges shaders may be writing, and
//! but for what the title wrote since, a copy's CPU side holds what its card
//! side holds. Two looks at that, both on the card:
//!
//! - **at each send**: a refresh tells what the CPU's side held before
//!   ([`note`]) and what it took. Ahead of the send, in its place on the
//!   queue, the card's words are compared with the former. A word the title
//!   did not change (both are equal) and the card holds another value of is
//!   one the send puts an older value over;
//! - **at rest**: every few seconds, when the flights were settled for the
//!   sweep and nothing is in the air, every copy is compared whole with its
//!   CPU side. A word that differs is one a later send would undo. The log
//!   line says which buffers, what stands on the card, on the CPU's side and
//!   in title memory, and whether the range was declared as written at all
//!   (if not: a shader writes through a view nobody declared) and fetched
//!   lately (if so: what came down was not what the card ended with).
//!
//! The looks cost memory and time (the bytes sent twice more, and each
//! copy read over the bus at rest): the check is not for runs that are timed.

use std::collections::{BTreeMap, HashMap};

use windows::Win32::Foundation::CloseHandle;

use super::*;
use crate::shadow::Shadow;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_UPCOPY_CHECK").is_some_and(|v| v == "1"))
}

/// One dispatch looks at up to a piece: `words` words of the card's buffer
/// from `at`, beside `was` (what the CPU's side held when both were known to
/// be alike) and `new` (what the title has there now). Where the two are
/// equal and the card's word is another one, it is counted, and the first
/// found is kept: its offset, the card's value, the CPU's.
const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=5, b0), SRV(t0), SRV(t1), UAV(u0)"
cbuffer Look : register(b0) { uint at; uint words; uint was; uint now; uint found_at; };
ByteAddressBuffer card : register(t0);
ByteAddressBuffer cpu : register(t1);
RWByteAddressBuffer found : register(u0);
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= words) return;
    uint k = id.x * 4u, n;
    uint c = card.Load(at + k), w = cpu.Load(was + k);
    if (c == w || cpu.Load(now + k) != w) return;
    found.InterlockedAdd(found_at, 1u, n);
    if (n == 0u) found.Store3(found_at + 4u, uint3(at + k, c, w));
}
"#;

/// Bytes of an answer.
const ANSWER: u64 = 16;
const PIECE: usize = 64 << 10;

struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

fn pass(host: &Host) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let code = compile(SOURCE, windows::core::s!("main"), windows::core::s!("cs_5_1")).ok()?;
        // SAFETY: the code lives through the calls. The blob's own root
        // signature first: only where the host refuses it (Wine, E_FAIL) is
        // the description read from the source's `RS` and serialized here
        // used, as the title's own signatures are.
        unsafe {
            let root: ID3D12RootSignature = crate::rootstring::make(&host.device, SOURCE, &code).ok()?;
            let pso: ID3D12PipelineState = host
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .ok()?;
            Some(Pass { root, pso })
        }
    })
    .as_ref()
}

/// A piece a refresh took: its offset in the copy, what the CPU's side held
/// and what it holds now.
pub(crate) struct Noted {
    at: usize,
    was: Vec<u8>,
    new: Vec<u8>,
}

/// Refreshes since the last send, per copy (by its number).
static NOTED: Mutex<BTreeMap<u64, Vec<Noted>>> = Mutex::new(BTreeMap::new());

/// At most this much is looked at per submission.
const MOST: usize = 128 << 20;

/// Offsets `[at, at + was.len())` of `copy`'s CPU side held `was` and hold
/// `new` from here on. (Whole words: a word only partly in it is left out.)
pub(crate) fn note(copy: u64, at: usize, was: &[u8], new: &[u8]) {
    let skip = at.wrapping_neg() & 3;
    let n = was.len().min(new.len()).saturating_sub(skip) & !3;
    if n == 0 {
        return;
    }
    let at = at + skip;
    let (mut was, new) = (was[skip..skip + n].to_vec(), new[skip..skip + n].to_vec());
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.entry(copy).or_default();
    // What was noted before in this submission has not gone up yet: the card
    // knows what stood there before that. And what it took is not what goes
    // up where this took it again.
    for t in noted.iter_mut() {
        let (a, b) = (at.max(t.at), (at + n).min(t.at + t.was.len()));
        if a < b {
            was[a - at..b - at].copy_from_slice(&t.was[a - t.at..b - t.at]);
            t.new[a - t.at..b - t.at].copy_from_slice(&new[a - at..b - at]);
        }
    }
    noted.push(Noted { at, was, new });
}

/// A submission's look at what it sends up, until it has run.
pub(super) struct Looks {
    found: (ID3D12Resource, usize),
    _bytes: ID3D12Resource,
    /// Per answer: the copy, and the bytes looked at.
    of: Vec<(std::sync::Arc<Shadow>, usize)>,
}

/// Per copy, since the last line: sends looked at, their bytes, words an
/// older value went over, and the first few of them.
#[derive(Default)]
struct Stale {
    looked: u64,
    bytes: u64,
    sends: u64,
    words: u64,
    /// The words found on pieces the send wrote whole, and on pieces it did not
    /// write whole (§4.3): an overwrite and an artefact, counted apart.
    whole: u64,
    part: u64,
    some: Vec<String>,
}

static STALE: Mutex<BTreeMap<(u64, u64), Stale>> = Mutex::new(BTreeMap::new());

/// What the at-send check has seen since its last line and cannot put per copy:
/// the notes the 128 MB cap dropped, the bytes noted before it, and the whole
/// dirty list's marking (§4.3).
#[derive(Default)]
struct Sending {
    dropped: u64,
    dropped_bytes: u64,
    noted_bytes: u64,
    marked: u64,
    marked_words: u64,
}

static SENDING: Mutex<Sending> = Mutex::new(Sending { dropped: 0, dropped_bytes: 0, noted_bytes: 0, marked: 0, marked_words: 0 });

/// The ledger's state for the run (§4.5, the note's §12 order): the maps, the
/// send marks and the at-send totals. Made on the first look or send under
/// `on()`; never rebuilt, so `lost` stays cumulative.
///
/// `look()` holds it across its compute submits and the copy-backs (the passes
/// need the marks to answer `sent`), so a `record()` on another thread — there is
/// none today; both are on the submission thread — would stall for the look, not
/// deadlock: nothing takes this lock and then the submission lock.
static LEDGERS: Mutex<Option<Ledgers>> = Mutex::new(None);

/// Whether the arm's gates (V1-V7) passed: the one term a look cannot supply
/// (§2.5). `VICTORY_UPCOPY_GATES=1` is the arm's word; off by default, so a run
/// whose gates were never asserted prints INCONCLUSIVE rather than a PASS.
fn gates_ok() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_UPCOPY_GATES").is_some_and(|v| v == "1"))
}

/// The ranges of `ranges` inside `[at, end)`, moved to that piece's own offsets.
fn within(ranges: &[(usize, usize)], at: usize, end: usize) -> Vec<(usize, usize)> {
    ranges
        .iter()
        .filter_map(|&(a, b)| {
            let (a, b) = (a.max(at), b.min(end));
            (a < b).then_some((a - at, b - at))
        })
        .collect()
}

/// Records the looks at what `dirty` sends up into `list`, ahead of the
/// sends.
pub(super) fn record(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)],
) -> Option<Looks> {
    // The ledger's marks, from the submission's **whole** dirty list and before
    // the at-send cap below can drop a note — and ahead of the early return, so a
    // submission with nothing noted still marks (§4.3).
    {
        let live: std::collections::BTreeSet<u64> = crate::shadow::carded_copies().iter().map(|s| s.id()).collect();
        let sends: Vec<Dirty> = dirty.iter().map(|(s, r)| Dirty { id: s.id(), span: s.span(), ranges: r.clone() }).collect();
        let marked = LEDGERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(Ledgers::new)
            .sent(&sends, |id| live.contains(&id));
        let mut sending = SENDING.lock().unwrap_or_else(|e| e.into_inner());
        sending.marked += marked.pieces;
        sending.marked_words += marked.words;
    }
    let mut noted = std::mem::take(&mut *NOTED.lock().unwrap_or_else(|e| e.into_inner()));
    let mut all: Vec<(std::sync::Arc<Shadow>, Noted)> = Vec::new();
    let mut total = 0usize;
    let (mut noted_bytes, mut dropped, mut dropped_bytes) = (0u64, 0u64, 0u64);
    for (shadow, _) in dirty {
        for taken in noted.remove(&shadow.id()).unwrap_or_default() {
            let n = 2 * taken.was.len();
            noted_bytes += n as u64;
            total += n;
            if total <= MOST {
                all.push((shadow.clone(), taken));
            } else {
                // The cap's cost, named: a note it drops is a piece of the
                // submission the look did not make (§4.3).
                dropped += 1;
                dropped_bytes += n as u64;
            }
        }
    }
    {
        let mut sending = SENDING.lock().unwrap_or_else(|e| e.into_inner());
        sending.noted_bytes += noted_bytes;
        sending.dropped += dropped;
        sending.dropped_bytes += dropped_bytes;
    }
    if all.is_empty() {
        return None;
    }
    let pass = pass(host)?;
    let (bytes, to) = host.shared_buffer(total.min(MOST) as u64)?;
    let size = (all.len() as u64 * ANSWER).next_multiple_of(256);
    let (found, answers) = host.shared_buffer(size)?;
    // SAFETY: mappings of the sizes asked for; an open list, whose compute
    // state is set whole by what follows; live buffers, the ranges in them.
    unsafe {
        std::ptr::write_bytes(answers, 0, size as usize);
        list.SetComputeRootSignature(&pass.root);
        list.SetPipelineState(&pass.pso);
        list.SetComputeRootShaderResourceView(2, bytes.GetGPUVirtualAddress());
        list.SetComputeRootUnorderedAccessView(3, found.GetGPUVirtualAddress());
        let mut at = 0usize;
        for (i, (shadow, taken)) in all.iter().enumerate() {
            let n = taken.was.len();
            std::ptr::copy_nonoverlapping(taken.was.as_ptr(), to.add(at), n);
            std::ptr::copy_nonoverlapping(taken.new.as_ptr(), to.add(at + n), n);
            list.SetComputeRootShaderResourceView(1, shadow.buffer.GetGPUVirtualAddress());
            let constants = [taken.at as u32, (n / 4) as u32, at as u32, (at + n) as u32, (i as u64 * ANSWER) as u32];
            list.SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
            list.Dispatch((n / 4).div_ceil(64) as u32, 1, 1);
            at += 2 * n;
        }
        // The sends come after the looks.
        let mut seen = std::collections::HashSet::new();
        let done: Vec<D3D12_RESOURCE_BARRIER> = all
            .iter()
            .filter(|(s, _)| seen.insert(std::sync::Arc::as_ptr(s) as usize))
            .map(|(s, _)| transition(&s.buffer, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST))
            .collect();
        list.ResourceBarrier(&done);
    }
    Some(Looks {
        found: (found, answers as usize),
        _bytes: bytes,
        of: all.into_iter().map(|(s, t)| (s, t.was.len())).collect(),
    })
}

impl Looks {
    /// Whether `shadow` was looked at: it is left in `COPY_DEST`.
    pub(super) fn hold(&self, shadow: &Shadow) -> bool {
        self.of.iter().any(|(s, _)| s.id() == shadow.id())
    }

    /// The submission has run: what it found is counted.
    pub(super) fn read(self) {
        // SAFETY: the mapping holds an answer for each; the card has run.
        let answers = unsafe { std::slice::from_raw_parts(self.found.1 as *const [u32; 4], self.of.len()) };
        let knowns = LEDGERS.lock().unwrap_or_else(|e| e.into_inner());
        let mut stale = STALE.lock().unwrap_or_else(|e| e.into_inner());
        for ((shadow, bytes), &[words, at, card, cpu]) in self.of.iter().zip(answers) {
            let (start, len) = shadow.span();
            let e = stale.entry((start, len)).or_default();
            e.looked += 1;
            e.bytes += *bytes as u64;
            if words > 0 {
                e.sends += 1;
                e.words += u64::from(words);
                // Whether the piece the send looked at went up whole (§4.3): the
                // marks are the submission's whole dirty list, so this is the
                // overwrite half of the finding, not the artefact.
                let how = knowns
                    .as_ref()
                    .map_or(SentHow::Never, |l| l.knowns().sent(shadow.id(), shadow.card_piece_of(at as usize) as usize));
                match how {
                    SentHow::Whole => e.whole += u64::from(words),
                    SentHow::Part => e.part += u64::from(words),
                    SentHow::Never => {}
                }
                if e.some.len() < 4 {
                    e.some.push(format!("{words} words from +{at:#x} (card {card:#x}, sent {cpu:#x}; {})", known(shadow.id(), at as usize)));
                }
            }
        }
        drop(knowns);
        line(&mut stale);
    }
}

/// Once a second: what was found since.
fn line(stale: &mut BTreeMap<(u64, u64), Stale>) {
    static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = now_ms();
    let said = SAID.load(Ordering::Relaxed);
    if now < said + 1000 || SAID.compare_exchange(said, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let all = std::mem::take(stale);
    let sending = std::mem::take(&mut *SENDING.lock().unwrap_or_else(|e| e.into_inner()));
    let sum = |f: fn(&Stale) -> u64| all.values().map(f).sum::<u64>();
    tracing::info!(
        frame = crate::frame::current(),
        "{}",
        send_line(&SendTally {
            looked: sum(|s| s.looked),
            bytes: sum(|s| s.bytes),
            buffers: all.len() as u64,
            sends: sum(|s| s.sends),
            words: sum(|s| s.words),
            whole: sum(|s| s.whole),
            part: sum(|s| s.part),
            dropped: sending.dropped,
            dropped_bytes: sending.dropped_bytes,
            noted_bytes: sending.noted_bytes,
            marked: sending.marked,
            marked_words: sending.marked_words,
        }),
    );
    let mut worst: Vec<_> = all.into_iter().filter(|(_, s)| s.words > 0).collect();
    worst.sort_by_key(|(_, s)| std::cmp::Reverse(s.words));
    for ((start, len), s) in worst.into_iter().take(12) {
        tracing::warn!(
            "up-copy check: older values sent up to {start:#x}+{len:#x}: {} words in {} pieces: {}",
            s.words,
            s.sends,
            s.some.join(", ")
        );
    }
}

/// Of a copy: the ranges shaders were declared to write (joined), and the
/// frame each piece was last fetched in.
#[derive(Default)]
struct Known {
    declared: Vec<(usize, usize)>,
    fetched: HashMap<usize, u64>,
}

static KNOWN: Mutex<BTreeMap<u64, Known>> = Mutex::new(BTreeMap::new());

/// Offsets `[from, to)` of a copy were declared as written.
pub(super) fn declared(copy: u64, from: usize, to: usize) {
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.entry(copy).or_default();
    if !known.declared.iter().any(|r| r.0 <= from && to <= r.1) {
        join_ranges(&mut known.declared, [(from, to)]);
    }
}

/// A piece from offset `at` on of a copy was fetched.
pub(super) fn fetched(copy: u64, at: usize) {
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    known.entry(copy).or_default().fetched.insert(at / PIECE, crate::frame::current());
}

fn known(copy: u64, at: usize) -> String {
    let all = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let Some(known) = all.get(&copy) else {
        return "no shader was declared to write the buffer".into();
    };
    if !touches(&known.declared, at, at + 4) {
        return "never declared as written there".into();
    }
    // (Fetched pieces begin where title memory's do; the copy may begin
    // inside one.)
    let last = [at / PIECE, (at / PIECE).saturating_sub(1)].iter().filter_map(|p| known.fetched.get(p)).max().copied();
    match last {
        Some(frame) => format!("declared; last fetched {} frames ago", crate::frame::current().saturating_sub(frame)),
        None => "declared; never fetched".into(),
    }
}

/// Reads of title memory through one copy while a flight in the air may
/// write it through another: (reader, writer) by their spans: how often, and
/// the last range they share.
type Crossed = BTreeMap<((u64, u64), (u64, u64)), (u64, usize, usize)>;
static CROSSED: Mutex<(u64, Crossed)> = Mutex::new((0, BTreeMap::new()));

/// Flights are in the air and `runs` are about to be prepared: which
/// refreshes of theirs read title memory that a flight may be writing through
/// another copy of it. Such a refresh takes what was there before the flight
/// (nothing waits for it), and no later one knows that it was too early but
/// for the landing's own write.
pub(super) fn reads(runs: &[&HostList]) {
    let mut writes: Vec<(std::sync::Arc<Shadow>, usize, usize)> = Vec::new();
    let mut all = Vec::new();
    for item in &super::line().line {
        if let Late::Run(flight) = item {
            for (shadow, ranges) in &flight.back {
                writes.extend(ranges.iter().map(|&(a, b, ..)| (shadow.clone(), a, b)));
                // The ends only: this asks which refreshes read what a flight
                // writes, and `join_ranges` and the `meets` scan below are the
                // production pair form. The class does not survive, and is not
                // read here.
                join_ranges(&mut all, ranges.iter().map(|&(a, b, ..)| (a, b)));
            }
        }
    }
    if writes.is_empty() {
        return;
    }
    let mut crossed = CROSSED.lock().unwrap_or_else(|e| e.into_inner());
    for list in runs {
        for step in &list.deferred().copies {
            let Step::Refresh(shadow, at, len) = step else {
                continue;
            };
            let (from, to) = (*at, *at + *len);
            if !touches(&all, from, to) {
                continue;
            }
            for (writer, a, b) in &writes {
                if *a < to && from < *b && !std::sync::Arc::ptr_eq(writer, shadow) {
                    let e = crossed.1.entry((shadow.span(), writer.span())).or_default();
                    *e = (e.0 + 1, (*a).max(from), (*b).min(to));
                }
            }
        }
    }
    let now = now_ms();
    if now < crossed.0 + 4000 {
        return;
    }
    crossed.0 = now;
    let mut all: Vec<_> = std::mem::take(&mut crossed.1).into_iter().collect();
    all.sort_by_key(|(_, e)| std::cmp::Reverse(e.0));
    for (((r, rn), (w, wn)), (n, a, b)) in all.into_iter().take(12) {
        tracing::warn!(
            "up-copy check: {n} refreshes of {r:#x}+{rn:#x} read title memory that flights in the air may write through              {w:#x}+{wn:#x} (the last at {a:#x}..{b:#x})"
        );
    }
}

/// The title's buffer copies that are out of their place in a submission:
/// by what is wrong, bytes and destination: how often, the last source, and
/// (for shader writes) how much was declared.
type Misplaced = BTreeMap<(&'static str, usize, usize), (u64, usize, usize)>;
static MISPLACED: Mutex<(u64, Misplaced)> = Mutex::new((0, BTreeMap::new()));

/// A submission is about to be prepared: its title buffer copies are done on
/// the CPU then, all of them before the first of its draws runs. Where that
/// is not the order of its lists: what an earlier draw of it reads of the
/// destination, or shaders of it write there, or an earlier copy of it put
/// there for what lies between; and a source that shaders of it write first.
pub(super) fn order(runs: &[&HostList]) {
    let (mut read, mut written, mut copied): (Vec<(usize, usize)>, Vec<(usize, usize)>, Vec<(usize, usize)>) =
        (Vec::new(), Vec::new(), Vec::new());
    let meets = |all: &[(usize, usize)], from: usize, to: usize| all.iter().rev().find(|r| r.0 < to && from < r.1).copied();
    let mut misplaced = MISPLACED.lock().unwrap_or_else(|e| e.into_inner());
    for list in runs {
        for step in &list.deferred().copies {
            match step {
                Step::Refresh(_, at, len) => read.push((*at, *at + *len)),
                Step::GpuWrite(_, at, len, ..) => written.push((*at, *at + *len)),
                &Step::Copy(dst, src, len) => {
                    let mut say = |what: &'static str, range: (usize, usize)| {
                        let e = misplaced.1.entry((what, len, dst)).or_default();
                        *e = (e.0 + 1, src, range.1 - range.0);
                    };
                    if let Some(r) = meets(&written, src, src + len) {
                        say("its source is declared written earlier in the submission", r);
                    }
                    if let Some(r) = meets(&written, dst, dst + len) {
                        say("its destination is declared written earlier in the submission", r);
                    }
                    if let Some(r) = meets(&copied, dst, dst + len) {
                        say("its destination is copied to earlier in the submission", r);
                    } else if let Some(r) = meets(&read, dst, dst + len) {
                        say("its destination is read earlier in the submission", r);
                    }
                    copied.push((dst, dst + len));
                }
                _ => {}
            }
        }
    }
    let now = now_ms();
    if now < misplaced.0 + 4000 {
        return;
    }
    misplaced.0 = now;
    let mut all: Vec<_> = std::mem::take(&mut misplaced.1).into_iter().collect();
    all.sort_by_key(|(_, e)| std::cmp::Reverse(e.0));
    let mut kinds: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    for ((what, len, _), (n, ..)) in &all {
        let e = kinds.entry(what).or_default();
        *e = (e.0 + n, e.1 + n * *len as u64);
    }
    for (what, (n, bytes)) in kinds {
        tracing::warn!("up-copy check, copies out of place: {n} ({bytes} bytes): {what}");
    }
    for ((what, len, dst), (n, src, declared)) in all.into_iter().take(16) {
        tracing::warn!("up-copy check, a copy out of place: {n} times {len:#x} bytes from {src:#x} to {dst:#x}: {what} ({declared:#x} bytes there)");
    }
}

/// A run of words that differ at rest.
struct Differs {
    shadow: std::sync::Arc<Shadow>,
    at: usize,
    len: usize,
    words: u32,
}

/// Nothing is in the air, and nothing is sent meanwhile (the submission
/// lock is held): compares every copy in the card's memory with its CPU
/// side, every few seconds.
pub(super) fn at_rest(host: &Host) {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = now_ms();
    if now < LAST.load(Ordering::Relaxed) + 4000 {
        return;
    }
    let began = std::time::Instant::now();
    if look(host).is_none() {
        tracing::warn!("up-copy check: the look at rest could not be made");
    }
    look_for_stale();
    tracing::info!(ms = began.elapsed().as_millis(), "up-copy check: the look at rest is done");
    LAST.store(now_ms(), Ordering::Relaxed);
}

/// At rest: copies of title memory, whatever reads them (meshes too), that
/// are not what title memory holds although nothing told that it changed: a
/// refresh will not bring them up to date.
fn look_for_stale() {
    const MOST: usize = 1 << 30;
    let mut by: BTreeMap<(u64, u64), (bool, u64, usize, Vec<String>)> = BTreeMap::new();
    let compared = crate::shadow::stale_pages(MOST, &mut |shadow, page, words, (at, copy, title)| {
        let e = by.entry(shadow.span()).or_insert((shadow.carded(), 0, 0, Vec::new()));
        e.1 += words as u64;
        e.2 += 1;
        if e.3.len() < 4 {
            e.3.push(format!("{words} words in the 64 KiB at {page:#x} (the first at {at:#x}: the copy {copy:#x}, title memory {title:#x})"));
        }
    });
    tracing::info!(
        "up-copy check at rest: {} MB of copies held for unchanged compared with title memory, {} copies are stale",
        compared >> 20,
        by.len()
    );
    let mut by: Vec<_> = by.into_iter().collect();
    by.sort_by_key(|(_, e)| std::cmp::Reverse(e.1));
    for ((start, len), (carded, words, pages, some)) in by.into_iter().take(16) {
        tracing::warn!(
            "up-copy check at rest, stale: {start:#x}+{len:#x} ({}): {words} words in {pages} pages are not title memory's, and nothing \
             told of it: {}",
            if carded { "on the card" } else { "in PC memory" },
            some.join("; ")
        );
    }
}

/// Sends `list` (recorded by `f`) and waits for it.
fn run(host: &Host, f: impl FnOnce(&ID3D12GraphicsCommandList)) -> Option<()> {
    let (allocator, list) = host.make_prelude()?;
    // SAFETY: objects of our own, waited for before they go.
    unsafe {
        allocator.Reset().ok()?;
        list.Reset(&allocator, None).ok()?;
        f(&list);
        list.Close().ok()?;
        let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
        let event = CreateEventW(None, false, false, None).ok()?;
        host.queue.ExecuteCommandLists(&[Some(list.cast().ok()?)]);
        let done = host.queue.Signal(&fence, 1).and_then(|()| fence.SetEventOnCompletion(1, event));
        if done.is_ok() {
            WaitForSingleObject(event, INFINITE);
        }
        let _ = CloseHandle(event);
        done.ok()
    }
}

/// The words that differ.
fn look(host: &Host) -> Option<u64> {
    let pass = pass(host)?;
    let copies = crate::shadow::carded_copies();
    let frame = crate::frame::current();

    // One piece of the population as this look enumerated it: the copy's own grid
    // (§5.2), its pending set in that grid's offsets, the in-scope runs the
    // compare dispatches (§4.1c), and the take note of its page.
    struct Planned {
        copy: usize,
        piece: u32,
        at: usize,
        len: usize,
        dirty: Vec<(usize, usize)>,
        sent: Vec<(usize, usize)>,
        /// `None`: more than `MAXSPLIT` pending runs, excluded whole.
        runs: Option<Vec<(usize, usize)>>,
        take: u64,
        card_side: bool,
        skipped: bool,
    }

    let mut planned: Vec<Planned> = Vec::new();
    for (copy, shadow) in copies.iter().enumerate() {
        // What has not gone up yet, and what went up and has not come down: both
        // are pending (§4.1a, F5).
        let dirty = shadow.card_dirty_now();
        let sent = shadow.card_sent_now();
        let card_side = shadow.card_sides().is_some();
        let len = shadow.span().1 as usize & !3;
        if len == 0 {
            continue;
        }
        // The copy's own pieces (§5.2): the take note, the card's compare and
        // this pass must name one 64 KiB cell; a copy whose start is not 64 KiB
        // aligned has a clipped first and last piece.
        for piece in shadow.pieces(0, len) {
            let (at, end) = shadow.piece(piece);
            let end = end.min(len);
            if at >= end {
                continue;
            }
            let n = end - at;
            let dirty = within(&dirty, at, at + n);
            let sent = within(&sent, at, at + n);
            let runs = in_scope_runs((0, n), &pending_ranges(&dirty, &sent));
            planned.push(Planned {
                copy,
                piece: piece as u32,
                at,
                len: n,
                dirty,
                sent,
                runs,
                take: shadow.card_take(at).unwrap_or(0),
                card_side,
                skipped: false,
            });
        }
    }

    // One dispatch an in-scope run: a piece is compared in parts instead of being
    // dropped whole for one pending byte, and a piece with more than `MAXSPLIT`
    // pending runs is excluded whole (`Account`'s `part_pending`).
    let mut dispatch: Vec<(usize, usize, usize)> = Vec::new();
    for (index, piece) in planned.iter().enumerate() {
        if !piece.card_side {
            continue;
        }
        let Some(runs) = &piece.runs else { continue };
        for &(a, b) in runs {
            if a < b {
                dispatch.push((index, piece.at + a, b - a));
            }
        }
    }
    let mut words: Vec<u64> = vec![0; planned.len()];
    if !dispatch.is_empty() {
        let size = (dispatch.len() as u64 * ANSWER).next_multiple_of(256);
        let (found, answers) = host.shared_buffer(size)?;
        // SAFETY: a mapping of that size.
        unsafe { std::ptr::write_bytes(answers, 0, size as usize) };
        run(host, |list| {
            // SAFETY: an open list; live buffers (held by `copies`).
            unsafe {
                list.SetComputeRootSignature(&pass.root);
                list.SetPipelineState(&pass.pso);
                list.SetComputeRootUnorderedAccessView(3, found.GetGPUVirtualAddress());
                let mut bound = u64::MAX;
                for (i, &(index, at, n)) in dispatch.iter().enumerate() {
                    let shadow = &copies[planned[index].copy];
                    let Some((staging, ..)) = shadow.card_sides() else {
                        // In the dispatch list, not dispatched: the account names
                        // it as `dispatch_skipped` (§4.1a).
                        planned[index].skipped = true;
                        continue;
                    };
                    if bound != shadow.id() {
                        bound = shadow.id();
                        list.SetComputeRootShaderResourceView(1, shadow.buffer.GetGPUVirtualAddress());
                        list.SetComputeRootShaderResourceView(2, staging.GetGPUVirtualAddress());
                    }
                    let at = at as u32;
                    let constants = [at, (n / 4) as u32, at, at, (i as u64 * ANSWER) as u32];
                    list.SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
                    list.Dispatch((n / 4).div_ceil(64) as u32, 1, 1);
                }
            }
        })?;
        // SAFETY: the mapping holds an answer for each; the card has run.
        let answers = unsafe { std::slice::from_raw_parts(answers as *const [u32; 4], dispatch.len()) };
        for (i, answer) in answers.iter().enumerate() {
            words[dispatch[i].0] += u64::from(answer[0]);
        }
    }

    // The ledger's pass: one look's population, its map and its joins, in this
    // same walk (§12's first step). The dispatched pieces' card bytes come back a
    // window at a time, so a look never maps the whole population on the CPU side.
    const WINDOW: usize = 64 << 20;
    let window = (WINDOW / PIECE).max(1);
    let report = {
        let mut guard = LEDGERS.lock().unwrap_or_else(|e| e.into_inner());
        let state = guard.get_or_insert_with(Ledgers::new);
        let mut look = state.begin(frame, copies.len() as u64);
        // (A `?` below abandons this look without `Look::end`. What it leaves is
        // coherent: `begin` may arm the anchor claim (a *completed* look with
        // cells is still what claims it), the epoch is cleared only by a
        // completed look, and the next join's interval is the previous completed
        // look's frame — so the window still matches the interval it is read
        // against. The look prints nothing, as it did nothing.)
        let counted: Vec<usize> = (0..planned.len())
            .filter(|&index| planned[index].card_side && !planned[index].skipped && planned[index].runs.is_some())
            .collect();
        let mut done = vec![false; planned.len()];
        for chunk in counted.chunks(window) {
            let (held, data) = host.shared_buffer((chunk.len() * PIECE) as u64)?;
            run(host, |list| {
                // SAFETY: an open list; live buffers, the ranges in them.
                unsafe {
                    for (slot, &index) in chunk.iter().enumerate() {
                        let piece = &planned[index];
                        let shadow = &copies[piece.copy];
                        let base = (slot * PIECE) as u64;
                        for &(a, b) in piece.runs.as_ref().expect("a counted piece has runs") {
                            list.CopyBufferRegion(&held, base + a as u64, &shadow.buffer, (piece.at + a) as u64, (b - a) as u64);
                        }
                    }
                }
            })?;
            for (slot, &index) in chunk.iter().enumerate() {
                let piece = &planned[index];
                let shadow = &copies[piece.copy];
                let start = shadow.span().0 as usize;
                // Where this copy starts, for the span line's absolute addresses:
                // print-only, and declared once a piece (the map keyed by id is
                // idempotent).
                look.origin(shadow.id(), start as u64);
                // SAFETY: the mapping; the copies into it have run.
                let card = unsafe { std::slice::from_raw_parts(data.add(slot * PIECE).cast_const(), piece.len) };
                let mut samples = vec![NIL; piece.len / 4];
                let mut mapped = true;
                for &(a, b) in piece.runs.as_ref().expect("a counted piece has runs") {
                    let cpu = shadow.card_held(piece.at + a, b - a);
                    let mut title = vec![0u8; b - a];
                    let mut again = vec![0u8; b - a];
                    // Two reads of the same title words: the guard that keeps a
                    // title write between them from scoring `NEITHER` (§4.4).
                    mapped &= read_into((start + piece.at + a) as *const u8, &mut title);
                    mapped &= read_into((start + piece.at + a) as *const u8, &mut again);
                    let word = |buf: &[u8], k: usize| u32::from_le_bytes([buf[k], buf[k + 1], buf[k + 2], buf[k + 3]]);
                    for k in (0..(b - a) & !3).step_by(4) {
                        samples[(a + k) / 4] = Sample {
                            card: word(card, a + k),
                            cpu: word(&cpu, k),
                            title: word(&title, k),
                            title_again: word(&again, k),
                            card_side: true,
                            pending: None,
                            mapped: true,
                        };
                    }
                }
                let l = Looked {
                    id: shadow.id(),
                    piece: piece.piece,
                    len: piece.len,
                    card_side: piece.card_side,
                    mapped,
                    skipped: piece.skipped,
                    dirty: piece.dirty.clone(),
                    sent: piece.sent.clone(),
                    take: piece.take,
                };
                look.piece(l, &samples);
                done[index] = true;
            }
        }
        // The pieces the compare did not dispatch still have their account's
        // entry — no card side, excluded whole, or a skipped dispatch — and the
        // population line is over every piece of every carded copy (§4.1c).
        for (index, piece) in planned.iter().enumerate() {
            if done[index] {
                continue;
            }
            let shadow = &copies[piece.copy];
            look.origin(shadow.id(), shadow.span().0);
            look.piece(
                Looked {
                    id: shadow.id(),
                    piece: piece.piece,
                    len: piece.len,
                    card_side: piece.card_side,
                    mapped: true,
                    skipped: piece.skipped,
                    dirty: piece.dirty.clone(),
                    sent: piece.sent.clone(),
                    take: piece.take,
                },
                &[],
            );
        }
        let report = look.end(gates_ok());
        drop(guard);
        report
    };
    // The population line, then each ledger with its cells line, its spans line and
    // the verdict its gates allow beside it (§12's order, S1; the attribution is
    // print-only and sits between a ledger and its verdict). The verdict is
    // printed with every ledger: with `VICTORY_UPCOPY_GATES` unset it reads
    // `Inconclusive` — an unwired run says so rather than saying nothing.
    for line in printed_cells(&report) {
        tracing::info!(frame, "{}", line);
    }

    let differs: Vec<Differs> = planned
        .iter()
        .enumerate()
        .filter(|(index, piece)| words[*index] > 0 && !piece.skipped)
        .map(|(index, piece)| Differs { shadow: copies[piece.copy].clone(), at: piece.at, len: piece.len, words: words[index] as u32 })
        .collect();
    let total: u64 = differs.iter().map(|d| u64::from(d.words)).sum();
    tracing::info!(
        frame,
        "up-copy check at rest: {} copies, {} MB; {total} words in {} pieces of them differ from the CPU's side",
        copies.len(),
        report.population.account.compared >> 20,
        differs.len()
    );
    if differs.is_empty() {
        return Some(0);
    }
    // Per copy, what stands where, of a few pieces.
    const SHOWN: usize = 64;
    let shown = &differs[..differs.len().min(SHOWN)];
    let (held, data) = host.shared_buffer((SHOWN * PIECE) as u64)?;
    run(host, |list| {
        for (i, d) in shown.iter().enumerate() {
            // SAFETY: an open list; live buffers, the ranges in them.
            unsafe { list.CopyBufferRegion(&held, (i * PIECE) as u64, &d.shadow.buffer, d.at as u64, d.len as u64) };
        }
    })?;
    let mut by: BTreeMap<(u64, u64), (u64, usize, Vec<String>)> = BTreeMap::new();
    for d in &differs {
        let e = by.entry(d.shadow.span()).or_default();
        e.0 += u64::from(d.words);
        e.1 += 1;
    }
    for (i, d) in shown.iter().enumerate() {
        let (start, _) = d.shadow.span();
        // SAFETY: the mapping; the copy into it has run.
        let card = unsafe { std::slice::from_raw_parts(data.add(i * PIECE).cast_const(), d.len) };
        let cpu = d.shadow.card_held(d.at, d.len);
        let mut title = vec![0u8; d.len];
        let mapped = read_into((start as usize + d.at) as *const u8, &mut title);
        // Of the words that differ: title memory holds the CPU side's
        // value, the card's, another one.
        let (mut as_cpu, mut as_card, mut other) = (0, 0, 0);
        let mut first = None;
        let (mut low, mut high) = (usize::MAX, 0);
        for at in (0..d.len & !3).step_by(4) {
            let word = |b: &[u8]| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
            let (c, h, t) = (word(card), word(&cpu), word(&title));
            if c == h {
                continue;
            }
            (low, high) = (low.min(at), at);
            first.get_or_insert((at, c, h, t));
            if t == h {
                as_cpu += 1;
            } else if t == c {
                as_card += 1;
            } else {
                other += 1;
            }
        }
        let Some((at, c, h, t)) = first else {
            continue;
        };
        if let Some(e) = by.get_mut(&d.shadow.span())
            && e.2.len() < 6
        {
            e.2.push(format!(
                "{} words in +{:#x}..{:#x} (title memory: {as_cpu} as the CPU's side, {as_card} as the card, {other} neither{}; first: \
                 card {c:#x}, CPU {h:#x}, title {t:#x}; {})",
                d.words,
                d.at + low,
                d.at + high + 4,
                if mapped { "" } else { ", not all mapped" },
                known(d.shadow.id(), d.at + at)
            ));
        }
    }
    let mut by: Vec<_> = by.into_iter().collect();
    by.sort_by_key(|(_, e)| std::cmp::Reverse(e.0));
    for ((start, len), (words, pieces, some)) in by.into_iter().take(16) {
        tracing::warn!(
            "up-copy check at rest: {start:#x}+{len:#x}: {words} words in {pieces} pieces are not the CPU side's: {}",
            some.join("; ")
        );
    }
    Some(total)
}

/// The ledger (design §4.1, §4.3, §4.4, §4.5, §10): the cell, the population's
/// closure, the sent attribute, the fates, the two joins, the verdict — and, at
/// the end, the wiring that drives them across looks (`Ledgers`/`Look`) and the
/// two prints. Nothing here touches a device, a lock or the title, so every rule
/// of the instrument is testable without one (`host::upcheck::tests`); `look()`
/// and `record()` are the callers.
///
/// Re-exported flat below, because the tests name these as `upcheck`'s own
/// (`use super::*`), and the design names them in `host/upcheck.rs`.
///
/// **Every item carries `#[cfg_attr(not(test), allow(dead_code))]`** — the ones
/// only the tests call are quiet in a production build, and anything nobody
/// annotated still warns. The four that used to hide incompleteness are read now:
/// `KNOWN_CAP` by `Knowns::default`, `no_side`, `pending_words` and
/// `sent_mb`/`sent_ranges` by `Ledger::line`, and the anchor epoch by
/// `Knowns::anchor` (and so by the `repaired`/`vanished` split, §4.5).
pub(crate) mod instrument {
    use std::collections::{BTreeMap, BTreeSet};

    use super::PIECE;

    /// The most pending runs a piece may hold and still be dispatched in parts
    /// (§4.1c). More than this and the piece is excluded whole, as
    /// `part_pending` — named, counted, never silent.
    pub(crate) const MAXSPLIT: usize = 4;

    /// Where a word's three reads stand, of the nine cells' three classes
    /// (§4.4).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Cell {
        /// Title memory agrees with the CPU side; the card holds another value.
        CardOnly,
        /// Title memory agrees with the card; the CPU side is behind.
        CpuOnly,
        /// None of the three agree.
        Neither,
    }

    impl Cell {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn name(self) -> &'static str {
            match self {
                Cell::CardOnly => "CARD-ONLY",
                Cell::CpuOnly => "CPU-ONLY",
                Cell::Neither => "NEITHER",
            }
        }
    }

    /// What a send did with the piece a word is in (§4.3, §4.4). `SentHow`, not
    /// `Sent`: `host` has a `Sent` (a submission's deferred work) and this
    /// module is re-exported into a module that globs `host` (§11.1 of the
    /// note).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum SentHow {
        /// A send covered the whole piece.
        Whole,
        /// A send covered part of it — an over-approximation, per 64 KiB piece.
        Part,
        /// No send covered any of it.
        Never,
    }

    impl SentHow {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn name(self) -> &'static str {
            match self {
                SentHow::Whole => "sent-whole",
                SentHow::Part => "sent-part",
                SentHow::Never => "never-sent",
            }
        }
    }

    /// Whether a refresh ever took the page (§4.4): an attribute, never a
    /// scope — `fill_copy` puts the bytes on the card, so a divergence on a
    /// never-taken page is a live violation.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Taken {
        Taken,
        NeverTaken,
    }

    impl Taken {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn name(self) -> &'static str {
            match self {
                Taken::Taken => "taken",
                Taken::NeverTaken => "never-taken",
            }
        }
    }

    /// Which list a pending range came from, so the exclusion is counted by
    /// cause (§4.1a).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum PendingCause {
        Dirty,
        Sent,
    }

    impl PendingCause {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn name(self) -> &'static str {
            match self {
                PendingCause::Dirty => "dirty",
                PendingCause::Sent => "sent",
            }
        }
    }

    /// Where one word stands at one look: §4.4's ordered decision list's
    /// answer, plus the two buckets that are validity rather than a cell.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Standing {
        /// No CPU side to compare with: outside the population.
        NoCardSide,
        /// Inside a range that has not been settled: excluded, by cause.
        Pending(PendingCause),
        /// Title memory for the piece did not map: no reference.
        Unmapped,
        /// The card and the CPU side agree; whatever the pass counted, it is
        /// not a divergence now.
        Same,
        /// Two reads of the title word disagree: no cell (§4.4's guard).
        TitleMoved,
        /// The nine cells' class.
        In(Cell),
    }

    /// One word's three reads, and the look's own terms about its piece.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Sample {
        pub card: u32,
        pub cpu: u32,
        pub title: u32,
        /// The second read of the title word (`TITLE-MOVED`'s guard).
        pub title_again: u32,
        pub card_side: bool,
        pub pending: Option<PendingCause>,
        pub mapped: bool,
    }

    /// §4.4's decision list, first match wins — the order is the
    /// disjointness proof.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn standing(s: Sample) -> Standing {
        if !s.card_side {
            return Standing::NoCardSide;
        }
        if let Some(cause) = s.pending {
            return Standing::Pending(cause);
        }
        if !s.mapped {
            return Standing::Unmapped;
        }
        if s.card == s.cpu {
            return Standing::Same;
        }
        if s.title == s.cpu {
            return Standing::In(Cell::CardOnly);
        }
        if s.title == s.card {
            return Standing::In(Cell::CpuOnly);
        }
        if s.title != s.title_again {
            return Standing::TitleMoved;
        }
        Standing::In(Cell::Neither)
    }

    /// The take note's answer for a word's page (§4.4).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn takenness(take: u64) -> Taken {
        if take == 0 { Taken::NeverTaken } else { Taken::Taken }
    }

    /// One piece of the look's population, as `look()` enumerates it: its
    /// bytes, whether it has a card side, whether its dispatch was skipped
    /// (`card_sides()` was `None` at the dispatch, §4.1a), and what has not
    /// been settled.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct LookPiece {
        pub len: usize,
        pub card_side: bool,
        /// The piece was in the dispatch list but could not be dispatched.
        pub skipped: bool,
        pub dirty: Vec<(usize, usize)>,
        pub sent: Vec<(usize, usize)>,
    }

    /// The look's population, byte by byte (§4.1): the terms that must sum to
    /// `carded`, the dispatch count against its cost reference, and the
    /// histogram that makes `MAXSPLIT` a measurement.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Default, Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Account {
        pub carded: u64,
        /// The bytes actually dispatched. Never includes a skipped piece's.
        pub compared: u64,
        /// A piece in the dispatch list whose `card_sides()` was `None`.
        /// Expected 0 — every `CARDED` entry was pushed where `card.is_some()`
        /// — and the count is the diagnosis when it is not.
        ///
        /// Only the *in-scope* bytes of a skipped piece are counted here: a
        /// skipped piece that also holds more than `MAXSPLIT` pending runs is
        /// excluded whole before the skip is looked at, so it lands in
        /// `part_pending` and is **not** counted in this term or in
        /// `skipped_pieces` (see [`account`]) — the split, not the skip, is
        /// what its bytes are filed under, and `hist[5]` is where it shows.
        pub dispatch_skipped: u64,
        pub skipped_pieces: u64,
        pub pending_dirty: u64,
        pub pending_sent: u64,
        pub part_pending: u64,
        pub no_card_side: u64,
        pub in_pieces: u64,
        pub dispatches: u64,
        /// Pieces by pending runs: 0, 1, 2, 3, 4, 5+ — card-side pieces only.
        pub hist: [u64; 6],
    }

    impl Account {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn pending(&self) -> u64 {
            self.pending_dirty + self.pending_sent
        }

        /// The printed witness of §4.1c: every byte of `carded` in exactly one
        /// of the four terms the design prints. A skipped dispatch is in none
        /// of them, so it **breaks this witness** — which is the gate (§10 V4),
        /// and why `dispatch_skipped` is also counted and printed.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn closes(&self) -> bool {
            self.compared + self.pending() + self.part_pending + self.no_card_side == self.carded
        }

        /// The same accounting with `dispatch_skipped` as a fifth term: this
        /// one holds for any input and is what proves nothing was dropped
        /// twice or not at all.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn balances(&self) -> bool {
            self.compared + self.dispatch_skipped + self.pending() + self.part_pending + self.no_card_side == self.carded
        }

        /// The expected number of dispatches: a piece with one pending run
        /// splits into two. A cost bound, never a gate.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn dispatch_reference(&self) -> u64 {
            2 * self.in_pieces
        }

        /// The most `MAXSPLIT` permits: four excluded interior runs leave five
        /// runs. An upper bound, never an equality.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn dispatch_ceiling(&self) -> u64 {
            (MAXSPLIT as u64 + 1) * self.in_pieces
        }
    }

    /// `[a, b)` of `piece` outside every pending run (§4.1c). `None` when the
    /// piece holds more than `MAXSPLIT` pending runs: it is excluded whole and
    /// its bytes go to `part_pending`, and to no other term.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn in_scope_runs(piece: (usize, usize), pending: &[(usize, usize)]) -> Option<Vec<(usize, usize)>> {
        let (mut at, end) = piece;
        if at >= end {
            return Some(Vec::new());
        }
        let mut inside: Vec<(usize, usize)> = pending.iter().copied().filter(|&(a, b)| a < end && b > at).collect();
        if inside.len() > MAXSPLIT {
            return None;
        }
        inside.sort_unstable();
        let mut out = Vec::with_capacity(inside.len() + 1);
        for (a, b) in inside {
            let a = a.max(at);
            if a > at {
                out.push((at, a));
            }
            at = at.max(b.min(end));
        }
        if at < end {
            out.push((at, end));
        }
        Some(out)
    }

    /// The look's population over `pieces`, counted so that the four printed
    /// terms sum to `carded` exactly (§4.1c, F9) and the five-term accounting
    /// includes every skipped byte.
    ///
    /// The split gate comes first: a piece with more than `MAXSPLIT` pending
    /// runs is `part_pending` whatever else it is, so a skipped piece of that
    /// shape is counted in `part_pending` and `hist[5]`, and in neither
    /// `dispatch_skipped` nor `skipped_pieces`. Its bytes are in exactly one
    /// term (`balances()` still holds), and the histogram is what says the
    /// piece was split out rather than dispatched.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn account(pieces: impl IntoIterator<Item = LookPiece>) -> Account {
        let mut a = Account::default();
        for p in pieces {
            a.carded += p.len as u64;
            if !p.card_side {
                a.no_card_side += p.len as u64;
                continue;
            }
            let pending = pending_ranges(&p.dirty, &p.sent);
            let Some(runs) = in_scope_runs((0, p.len), &pending) else {
                a.part_pending += p.len as u64;
                a.hist[5] += 1;
                continue;
            };
            let in_bytes: usize = runs.iter().map(|&(a, b)| b - a).sum();
            if p.skipped {
                // In the dispatch list, not dispatched: the bytes are the
                // diagnosis, never `compared` (§4.1a).
                a.dispatch_skipped += in_bytes as u64;
                a.skipped_pieces += 1;
            } else {
                a.compared += in_bytes as u64;
                a.in_pieces += 1;
                a.dispatches += runs.len() as u64;
            }
            a.hist[pending.len().min(5)] += 1;
            // The excluded bytes, by cause: the union's runs are disjoint, and
            // the dirty part is the intersection with the *joined* dirty list,
            // so a run only half of which is dirty splits at the byte (C2).
            let joined_dirty = pending_ranges(&p.dirty, &[]);
            let mut dirty = 0usize;
            for &(lo, hi) in &pending {
                let (lo, hi) = (lo.min(p.len), hi.min(p.len));
                if lo >= hi {
                    continue;
                }
                for &(c, d) in &joined_dirty {
                    let (from, to) = (lo.max(c), hi.min(d));
                    if from < to {
                        dirty += to - from;
                    }
                }
            }
            let excluded = p.len - in_bytes;
            a.pending_dirty += dirty.min(excluded) as u64;
            a.pending_sent += excluded.saturating_sub(dirty) as u64;
        }
        a
    }

    /// A word's page index of a copy, in the copy's own pieces: `start/PIECE +
    /// i`, the grid the take note (`copied.pages[card_piece_of(at)]`) and the
    /// card's compare share. **Not** `at / PIECE`: for a copy that does not
    /// begin on a 64 KiB boundary those differ at the first and last pieces
    /// (§4.3, F10).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn piece_index(span: (u64, u64), at: usize) -> usize {
        let start = span.0 as usize;
        (start + at) / PIECE - start / PIECE
    }

    /// `dirty ∪ sent`, joined. `Card::dirty` alone is not the pending set: a
    /// range a send took and no fetch after it has merged is pending too
    /// (§4.1, F5).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn pending_ranges(dirty: &[(usize, usize)], sent: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut all: Vec<(usize, usize)> = dirty.iter().chain(sent).copied().filter(|&(a, b)| a < b).collect();
        all.sort_unstable();
        let mut out: Vec<(usize, usize)> = Vec::with_capacity(all.len());
        for (a, b) in all {
            match out.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }

    /// One bit a copy-piece.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Default, Clone, PartialEq, Eq, Debug)]
    pub(crate) struct BitSet {
        bits: Vec<u64>,
    }

    impl BitSet {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn set_range(&mut self, r: std::ops::Range<usize>) {
            if r.start >= r.end {
                return;
            }
            self.bits.resize(self.bits.len().max(r.end.div_ceil(64)), 0);
            for i in r.start..r.end {
                self.bits[i / 64] |= 1 << (i % 64);
            }
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn get(&self, i: usize) -> bool {
            self.bits.get(i / 64).is_some_and(|w| w & (1 << (i % 64)) != 0)
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn count(&self) -> u64 {
            self.bits.iter().map(|w| u64::from(w.count_ones())).sum()
        }
    }

    /// What a copy's sends did, per piece, in two epochs (§4.3): `any`/`whole`
    /// answer the previous→current join and are cleared at every look
    /// ([`Knowns::clear_look`]); `anchor_any`/`anchor_whole` answer the
    /// anchor→confirm join, are cleared when the anchor look completes
    /// ([`Knowns::clear_anchor`]) and are read by [`Knowns::anchor`].
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Default, Clone)]
    pub(crate) struct Marks {
        pub any: BitSet,
        pub whole: BitSet,
        pub anchor_any: BitSet,
        pub anchor_whole: BitSet,
    }

    /// The most copy-pieces marked at once: four bitsets, one bit each, 8 MiB.
    pub(crate) const KNOWN_CAP: usize = 16 << 20;

    /// The `sent` attribute over the live population (§4.3). Marked from the
    /// submission's **whole** `dirty` list, before the at-send cap can drop a
    /// note; pruned to the copies still in `CARDED` at every look; cleared with
    /// `lost` counted when it outgrows its cap, so the attribute is either
    /// complete or the arm says so.
    ///
    /// The two epochs are the whole point of §4.5's `repaired`/`vanished`
    /// split: a send **between** the two looks is `repaired`; a word that stops
    /// differing with no send in that window is `vanished`, whatever a *later*
    /// landing did. A cumulative bit would mis-file the second as the first and
    /// turn the landing's INCONCLUSIVE into a PASS.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) struct Knowns {
        pub map: BTreeMap<u64, Marks>,
        pub lost: u64,
        cap: usize,
    }

    impl Default for Knowns {
        fn default() -> Knowns {
            Knowns::new(KNOWN_CAP)
        }
    }

    impl Knowns {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn new(cap: usize) -> Knowns {
            Knowns { map: BTreeMap::new(), lost: 0, cap }
        }

        /// The copy-pieces marked now, across copies.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn marked(&self) -> usize {
            self.map.values().map(|k| k.any.count() as usize).sum()
        }

        /// Marks `ranges` of the copy `id`, whose title-memory span is `span`,
        /// in **both** epochs. The epochs' windows are made by
        /// [`Knowns::clear_look`] and [`Knowns::clear_anchor`].
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn mark(&mut self, id: u64, span: (u64, u64), ranges: &[(usize, usize)]) {
            let len = span.1.saturating_sub(span.0) as usize;
            let (mut first, mut last) = (usize::MAX, 0);
            for &(a, b) in ranges {
                let b = b.min(len);
                if a >= b {
                    continue;
                }
                first = first.min(piece_index(span, a));
                last = last.max(piece_index(span, b - 1) + 1);
            }
            if first >= last {
                return;
            }
            if !self.map.contains_key(&id) {
                let marked = self.marked();
                if marked + (last - first) > self.cap {
                    // The map is cleared, and every piece that loses its mark is
                    // counted: `sent_ever_lost > 0` is INCONCLUSIVE (§10 V4).
                    self.lost += marked as u64;
                    self.map.clear();
                }
            }
            let start = span.0 as usize;
            let entry = self.map.entry(id).or_default();
            for &(a, b) in ranges {
                let b = b.min(len);
                if a >= b {
                    continue;
                }
                let any = piece_index(span, a)..piece_index(span, b - 1) + 1;
                entry.any.set_range(any.clone());
                entry.anchor_any.set_range(any);
                // Whole pieces: those fully inside `[a, b)`. The last clipped
                // piece counts whole when the range reaches the copy's end.
                let wa = (start + a).div_ceil(PIECE) - start / PIECE;
                let wb = if b == len {
                    (start + b).div_ceil(PIECE) - start / PIECE
                } else {
                    (start + b) / PIECE - start / PIECE
                };
                if wa < wb {
                    entry.whole.set_range(wa..wb);
                    entry.anchor_whole.set_range(wa..wb);
                }
            }
        }

        /// What the sends did with `piece` of `id` in the **look** epoch.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn sent(&self, id: u64, piece: usize) -> SentHow {
            match self.map.get(&id) {
                Some(k) if k.whole.get(piece) => SentHow::Whole,
                Some(k) if k.any.get(piece) => SentHow::Part,
                _ => SentHow::Never,
            }
        }

        /// The same, in the **anchor** epoch: sends after the anchor look.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn anchor(&self, id: u64, piece: usize) -> SentHow {
            match self.map.get(&id) {
                Some(k) if k.anchor_whole.get(piece) => SentHow::Whole,
                Some(k) if k.anchor_any.get(piece) => SentHow::Part,
                _ => SentHow::Never,
            }
        }

        /// A look is over: the previous→current epoch starts again.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn clear_look(&mut self) {
            for k in self.map.values_mut() {
                k.any = BitSet::default();
                k.whole = BitSet::default();
            }
        }

        /// The anchor look is over: the anchor→confirm epoch starts there, so a
        /// send made before it is not evidence for that join (§4.5).
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn clear_anchor(&mut self) {
            for k in self.map.values_mut() {
                k.anchor_any = BitSet::default();
                k.anchor_whole = BitSet::default();
            }
        }

        /// The live population changed: follows `CARDED` rather than growing
        /// with every copy the title ever made.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn prune(&mut self, live: impl Fn(u64) -> bool) {
            self.map.retain(|id, _| live(*id));
        }
    }

    /// Which join a ledger scores (§4.5): the look before it, or the anchor.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Join {
        Previous,
        Anchor,
    }

    impl Join {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn name(self) -> &'static str {
            match self {
                Join::Previous => "previous",
                Join::Anchor => "anchor",
            }
        }
    }

    /// One word of the older look's map: the cell it was in, the send
    /// attribute it carried, and what its page's take note said. The ingress
    /// of [`LookMap`], not its storage.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Before {
        pub id: u64,
        pub piece: u32,
        pub word: u32,
        pub cell: Cell,
        pub sent: SentHow,
        pub take: u64,
        pub late: bool,
    }

    /// The same word at this look.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Now {
        pub carded: bool,
        pub mapped: bool,
        pub take: u64,
        pub part_pending: bool,
        pub pending: Option<PendingCause>,
        /// A send covered the piece between the two looks.
        pub sent: bool,
        pub standing: Standing,
    }

    /// What became of a word of `W1` (§4.5). The discriminants are the order of
    /// its decision list.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Fate {
        GoneAbsent,
        Unmapped,
        LeftNever,
        LeftPartPending,
        LeftPending,
        Repaired,
        TitleMoved,
        Persisted,
        Moved,
        Vanished,
    }

    /// The number of fates, and the length of a ledger's counts.
    pub(crate) const FATES: usize = 10;

    /// §4.5's decision list, first match wins: every word of `W1` takes exactly
    /// one fate, and the order is the disjointness proof.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn fate(before: &Before, now: &Now) -> Fate {
        if !now.carded || now.standing == Standing::NoCardSide {
            return Fate::GoneAbsent;
        }
        if !now.mapped {
            return Fate::Unmapped;
        }
        if before.take > 0 && now.take == 0 {
            return Fate::LeftNever;
        }
        if now.part_pending {
            return Fate::LeftPartPending;
        }
        if now.pending.is_some() {
            return Fate::LeftPending;
        }
        if now.sent && now.standing == Standing::Same {
            return Fate::Repaired;
        }
        if now.standing == Standing::TitleMoved {
            return Fate::TitleMoved;
        }
        if let Standing::In(cell) = now.standing {
            return if cell == before.cell { Fate::Persisted } else { Fate::Moved };
        }
        Fate::Vanished
    }

    /// One run of words of a piece that share everything the join reads: the
    /// words `word .. word + words` of piece `piece` of copy `id`.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Run {
        pub word: u32,
        pub words: u32,
        pub cell: Cell,
        pub sent: SentHow,
        pub take: u64,
        pub late: bool,
    }

    /// One piece's runs at the older look.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct PieceCells {
        pub id: u64,
        pub piece: u32,
        pub runs: Vec<Run>,
    }

    /// The words in a cell at one look, **per piece and per run of words that
    /// share a cell**, not per word (§4.5). `Before` is 40 bytes a word: at
    /// run102's last look (42 663 936 words) a dense map is 1.7 GB, and the
    /// design's own estimate is "a few hundred records" for the anchor's 365
    /// differing pieces. A run is 24 bytes and covers as many words as the
    /// cell holds, so the anchor map is tens of KiB and the last look's is a
    /// few hundred KiB.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Default, Clone)]
    pub(crate) struct LookMap {
        pub frame: u64,
        pieces: Vec<PieceCells>,
        words: u64,
    }

    impl LookMap {
        /// An empty map of `frame`. A constructor rather than a struct literal:
        /// `pieces` and `words` are the map's own business, and a `..Default`
        /// outside this module could not read them.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn new(frame: u64) -> LookMap {
            LookMap { frame, pieces: Vec::new(), words: 0 }
        }

        /// Adds one word. Words must come in piece order and then word order
        /// (which is how `look()` enumerates a copy), so a word that continues
        /// the last run coalesces into it.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn add(&mut self, before: Before) {
            self.words += 1;
            let last = self.pieces.last_mut().filter(|p| p.id == before.id && p.piece == before.piece);
            if let Some(p) = last {
                if let Some(run) = p.runs.last_mut()
                    && run.word + run.words == before.word
                    && run.cell == before.cell
                    && run.sent == before.sent
                    && run.take == before.take
                    && run.late == before.late
                {
                    run.words += 1;
                    return;
                }
                p.runs.push(Run {
                    word: before.word,
                    words: 1,
                    cell: before.cell,
                    sent: before.sent,
                    take: before.take,
                    late: before.late,
                });
                return;
            }
            self.pieces.push(PieceCells {
                id: before.id,
                piece: before.piece,
                runs: vec![Run {
                    word: before.word,
                    words: 1,
                    cell: before.cell,
                    sent: before.sent,
                    take: before.take,
                    late: before.late,
                }],
            });
        }

        /// The words of the map, expanded: `W1`'s size and the join's input.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn len(&self) -> u64 {
            self.words
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn is_empty(&self) -> bool {
            self.words == 0
        }

        /// Every word, in the order it was added.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn iter(&self) -> impl Iterator<Item = Before> + '_ {
            self.pieces.iter().flat_map(|p| {
                p.runs.iter().flat_map(move |r| {
                    (0..r.words).map(move |k| Before {
                        id: p.id,
                        piece: p.piece,
                        word: r.word + k,
                        cell: r.cell,
                        sent: r.sent,
                        take: r.take,
                        late: r.late,
                    })
                })
            })
        }

        /// The runs, for a print that has to say how compact the map is.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn runs(&self) -> usize {
            self.pieces.iter().map(|p| p.runs.len()).sum()
        }

        /// The pieces the map holds, in the order they were added: what the join's
        /// sweep walks for the words a look did not meet.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn pieces(&self) -> &[PieceCells] {
            &self.pieces
        }

        /// The runs of one piece, or none when the map has nothing there. A linear
        /// scan: a look meets a few thousand pieces against a map of a few hundred.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn piece_runs(&self, id: u64, piece: u32) -> &[Run] {
            self.pieces.iter().find(|p| p.id == id && p.piece == piece).map_or(&[], |p| &p.runs)
        }

        /// The map's words by `(cell, send)`: the look's in-cell words — `len()`
        /// of them, by construction — and `appeared`'s subtrahend. Counted over
        /// runs, never over words.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn cells(&self) -> Cells9 {
            let mut cells = Cells9::default();
            for piece in &self.pieces {
                for run in &piece.runs {
                    cells.add(run.cell, run.sent, u64::from(run.words));
                }
            }
            cells
        }
    }

    /// What a counter or a print line says a map holds — kept only so that a
    /// disagreement with the map is printed (§4.5, the T036 rule: a drained
    /// total is not a tick).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct MapStamp {
        pub frame: u64,
        pub words: u64,
    }

    /// Whether the ledger's basis is the map's own.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Basis {
        Own,
        Drained,
    }

    /// What the look knows about itself, for the ledger's print and for the
    /// check that `appeared` is not bought by an under-count (S8).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Default, Debug)]
    pub(crate) struct LookFacts {
        /// Words in a cell at this look, over the whole population…
        pub in_cell: u64,
        /// …and in the copies first printed after the anchor.
        pub in_cell_late: u64,
        /// The look's at-send terms for the `repaired by …` clause.
        pub sent_mb: u64,
        pub sent_ranges: u64,
        /// Words inside a pending run at this look (`left scope for pending`
        /// prints it).
        pub pending_words: u64,
    }

    /// One join's ledger (§4.5).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct Ledger {
        pub join: Join,
        pub since_frame: u64,
        pub w1: u64,
        pub basis: Basis,
        pub fates: [u64; FATES],
        pub persisted_late: u64,
        pub moved_late: u64,
        pub appeared: u64,
        pub appeared_late: u64,
        /// Words in a cell at this look in the copies first printed after the
        /// anchor: §10's "a cell in a `late` copy", which can neither make a
        /// FAIL nor be the only obstacle to a PASS. It is the look's own fact
        /// (`LookFacts.in_cell_late`), carried here so that `Terms::of` reads it
        /// instead of a caller restating it — a look that reports 0 here while
        /// its join kept late words is the S1 hole with the late copies' names
        /// on it, and `population_ok` prints it.
        pub in_cell_late: u64,
        /// The residual: in a cell then, in none now, and no explained exit.
        /// Counted beside the fate table, so the two can disagree.
        pub anchor_only: u64,
        /// Words that left the population because their copy has no card side
        /// now. Expected 0 (every `CARDED` entry was pushed where
        /// `card.is_some()`); folded into `gone_absent` and given to the
        /// verdict, which refuses on it (§11.1 of the note).
        pub no_side: u64,
        /// `in_cell ≥ kept` (and the late split inside the whole): without it
        /// `appeared` is a number about nothing (S8).
        pub population_ok: bool,
        pub sent_mb: u64,
        pub sent_ranges: u64,
        pub pending_words: u64,
    }

    impl Ledger {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn scored(&self) -> u64 {
            self.fates.iter().sum()
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn closes(&self) -> bool {
            self.basis == Basis::Own && self.scored() == self.w1
        }

        /// `persisted + moved`, the late copies' words aside (§10's FAIL).
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn fail_count(&self) -> u64 {
            (self.fates[Fate::Persisted as usize] - self.persisted_late)
                + (self.fates[Fate::Moved as usize] - self.moved_late)
        }

        /// The two computations of one set must agree, and the arithmetic must
        /// close, before the identity means anything (§4.5, V4/V5).
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn identity_ok(&self) -> bool {
            self.closes() && self.anchor_only == self.fates[Fate::Vanished as usize]
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn line(&self) -> String {
            format!(
                "up-copy ledger at rest, since frame {} ({} join): {} words in a cell then; {} persisted ({} in late \
                 copies), {} moved cell ({} in late copies), fail-count {}; {} repaired by {} MB sent in {} ranges; {} \
                 left scope for pending ({} now pending), {} with a piece excluded whole, {} left scope for never-taken, \
                 {} gone with their copies ({} without a card side), {} unmapped now, {} title moved under the read, {} \
                 no longer differing with no send; sum {} closes {}; appeared {} words in a cell now that were not then \
                 ({} in late copies, population {}); anchor-only {} (must equal vanished {}: {})",
                self.since_frame,
                self.join.name(),
                self.w1,
                self.fates[Fate::Persisted as usize],
                self.persisted_late,
                self.fates[Fate::Moved as usize],
                self.moved_late,
                self.fail_count(),
                self.fates[Fate::Repaired as usize],
                self.sent_mb,
                self.sent_ranges,
                self.fates[Fate::LeftPending as usize],
                self.pending_words,
                self.fates[Fate::LeftPartPending as usize],
                self.fates[Fate::LeftNever as usize],
                self.fates[Fate::GoneAbsent as usize],
                self.no_side,
                self.fates[Fate::Unmapped as usize],
                self.fates[Fate::TitleMoved as usize],
                self.fates[Fate::Vanished as usize],
                self.scored(),
                if self.closes() { "yes" } else { "no" },
                self.appeared,
                self.appeared_late,
                if self.population_ok { "ok" } else { "MISMATCH" },
                self.anchor_only,
                self.fates[Fate::Vanished as usize],
                if self.identity_ok() { "identity_ok" } else { "MISMATCH" },
            )
        }
    }

    /// One look's ledger over the map it joins from. `now` answers for a word
    /// of the older map at this look; `facts` are what the look knows about
    /// itself — how many words are in a cell now (all copies, late copies), the
    /// at-send terms for the `repaired` clause, and how many words are pending
    /// now.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn ledger(
        join: Join,
        map: &LookMap,
        claimed: MapStamp,
        now: impl Fn(&Before) -> Now,
        facts: LookFacts,
    ) -> Ledger {
        // One implementation of §4.5's decision list, driven over the whole map:
        // the wiring meets the same words a piece at a time, through [`JoinTally`].
        let mut tally = JoinTally::new(join, map);
        for before in map.iter() {
            tally.word(&before, now(&before));
        }
        tally.finish(claimed, facts)
    }

    /// The one line a run prints for a join's verdict, beside that join's ledger
    /// line: what the gates allow and which join it is about. It carries no frame
    /// of its own — the print's `frame` field is the look's, as every other
    /// upcheck line's is. With `VICTORY_UPCOPY_GATES` unset this reads
    /// `Inconclusive`, never a PASS nobody asserted (note §14, S1).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn verdict_line(join: Join, v: Verdict) -> String {
        format!("up-copy verdict: {v:?} ({} join)", join.name())
    }

    /// The lines a look prints, in order (S1): the population line first, then
    /// each ledger's line with its verdict's **beside** it — one verdict a ledger,
    /// never none and never two. `look()` prints these with the look's `frame`
    /// field; being pure, a test can hold the count and the text to it without a
    /// device.
    ///
    /// This is [`printed_cells`] without the two print-only attribution lines, and
    /// is spelled that way so the two cannot drift: one ordering, one text, and
    /// the cells and spans lines are added between a ledger and its verdict, never
    /// in place of anything.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn printed(report: &LookReport) -> Vec<String> {
        printed_cells(report).into_iter().filter(|line| !attribution(line)).collect()
    }

    /// Whether a line is the print-only attribution (a ledger's cells or spans) —
    /// the two lines `printed` leaves out.
    #[cfg_attr(not(test), allow(dead_code))]
    fn attribution(line: &str) -> bool {
        line.starts_with("up-copy cells") || line.starts_with("up-copy spans")
    }

    /// What `look()` prints, in order: the population line first, then each
    /// ledger's line with **its cells line, its spans line and its verdict** beside
    /// it — one of each a ledger, in join order, no existing line moved or changed.
    /// Being pure, a test can hold the count, the order and the text to it without
    /// a device; `look()` calls this one and nothing else.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn printed_cells(report: &LookReport) -> Vec<String> {
        let mut out = Vec::with_capacity(report.lines.len() + report.cells.len() + report.spans.len() + report.verdicts.len());
        if let Some(population) = report.lines.first() {
            out.push(population.clone());
        }
        for (i, line) in report.lines.iter().skip(1).enumerate() {
            out.push(line.clone());
            if let Some(cells) = report.cells.get(i) {
                out.push(cells.clone());
            }
            if let Some(spans) = report.spans.get(i) {
                out.push(spans.clone());
            }
            if let Some(&(join, v)) = report.verdicts.get(i) {
                out.push(verdict_line(join, v));
            }
        }
        out
    }

    /// §10's verdict.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Verdict {
        Fail,
        Inconclusive,
        Pass,
    }

    /// The numbers §10's decision list reads. The ledger's own facts are
    /// carried, not the caller's summary of them: `basis`, `closes`,
    /// `identity_ok`, `population_ok`, `no_side`, the late split,
    /// `late_split_ok`, `late_cell` and `sent_ever_lost` are what the T036
    /// rule and V4/V5 are about, and `verdict` refuses on each of them
    /// itself. Build it with [`Terms::of`] from a ledger and a `Knowns`.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Default, Debug)]
    pub(crate) struct Terms {
        pub gates_ok: bool,
        /// The ledger's own `W1`: a ledger that scored no words is no claim
        /// (note §14), so `verdict` refuses it before anything else is read.
        pub w1: u64,
        pub persisted: u64,
        pub moved: u64,
        pub appeared: u64,
        pub anchor_only: u64,
        /// Words in a cell at this look in the copies printed after the anchor
        /// — the ledger's own `in_cell_late` (§10's step 5).
        pub late_cell: u64,
        /// The anchor join's late sub-counts, carried from the ledger. On that
        /// join a late copy has no anchor words, so a nonzero split is an
        /// instrument fault (V4) — not a fact about the layer.
        pub persisted_late: u64,
        pub moved_late: u64,
        /// …and its reading, so the `Default` (which has never seen a ledger)
        /// is INCONCLUSIVE rather than silently clean: `false` on the anchor
        /// join when the split is nonzero, `true` on the previous join, where
        /// the split is the attributable form and not a fault.
        pub late_split_ok: bool,
        pub basis: Basis,
        pub closes: bool,
        pub identity_ok: bool,
        pub population_ok: bool,
        pub no_side: u64,
        pub sent_ever_lost: u64,
    }

    impl Default for Basis {
        fn default() -> Basis {
            Basis::Drained
        }
    }

    impl Terms {
        /// A ledger's own terms, plus the one fact a ledger cannot know:
        /// whether V1-V7 passed. Everything else is read here — the late
        /// split, the late-cell count and the `sent_ever_lost` count included
        /// — because each of them is exactly what S1 was about: a caller that
        /// passes 0 for one of them reinstates the hole (lost marks zero every
        /// `sent` bit, the repairs read `vanished`, `identity_ok` still holds
        /// and the run PASSes).
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn of(ledger: &Ledger, gates_ok: bool, knowns: &Knowns) -> Terms {
            let (persisted_late, moved_late) = (ledger.persisted_late, ledger.moved_late);
            Terms {
                gates_ok,
                persisted: ledger.fates[Fate::Persisted as usize] - persisted_late,
                moved: ledger.fates[Fate::Moved as usize] - moved_late,
                appeared: ledger.appeared,
                anchor_only: ledger.anchor_only,
                late_cell: ledger.in_cell_late,
                persisted_late,
                moved_late,
                // V4: the anchor join cannot hold a late word at all, so a
                // nonzero split there is the instrument's fault. The previous
                // join is where the split does its work (§4.5), so it is not
                // a fault there.
                late_split_ok: ledger.join != Join::Anchor || persisted_late + moved_late == 0,
                basis: ledger.basis,
                closes: ledger.closes(),
                identity_ok: ledger.identity_ok(),
                population_ok: ledger.population_ok,
                no_side: ledger.no_side,
                sent_ever_lost: knowns.lost,
                w1: ledger.w1,
            }
        }
    }

    /// §10's one ordered list. The gates come first — a failed V1-V7 is no
    /// claim at all — then the instrument's own witnesses (`basis`, `closes`,
    /// `identity_ok`, `population_ok`, the late split, `no_side`,
    /// `sent_ever_lost`, and at least one word scored), so a drained basis, a lost
    /// mark, an anchor ledger carrying late words or a ledger of no words cannot
    /// reach a PASS by a caller forgetting to AND it in; then FAIL, which
    /// `appeared` can no longer veto.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn verdict(t: &Terms) -> Verdict {
        if !t.gates_ok {
            return Verdict::Inconclusive;
        }
        if t.basis != Basis::Own || !t.closes || !t.identity_ok || !t.population_ok || !t.late_split_ok {
            return Verdict::Inconclusive;
        }
        if t.w1 == 0 {
            // A ledger of no words closes on nothing: it is not evidence of a
            // clean layer, and a run that opens quiet must not PASS here.
            return Verdict::Inconclusive;
        }
        if t.sent_ever_lost > 0 || t.no_side > 0 {
            return Verdict::Inconclusive;
        }
        if t.persisted + t.moved > 0 {
            return Verdict::Fail;
        }
        if t.appeared > 0 || t.anchor_only > 0 || t.late_cell > 0 {
            return Verdict::Inconclusive;
        }
        Verdict::Pass
    }

    // ---- the wiring: the population, the marks, the joins, the prints ----

    /// One piece of a look's population, as `look()` read it (§4.1, §4.1a): the
    /// copy's own grid, the card side and the title mapping, whether the dispatch
    /// was made, what has not been settled in the piece (**piece-relative**
    /// offsets), and the take note of the page the piece starts on.
    ///
    /// The piece's own terms — `card_side`, `mapped`, the pending runs — are
    /// filled from here and never from a caller's [`Sample`], so a caller cannot
    /// declare a word out of scope, in a cell, or repaired.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct Looked {
        pub id: u64,
        pub piece: u32,
        pub len: usize,
        pub card_side: bool,
        pub mapped: bool,
        pub skipped: bool,
        pub dirty: Vec<(usize, usize)>,
        pub sent: Vec<(usize, usize)>,
        pub take: u64,
    }

    /// The look's population as its line prints it: the account, the copies it
    /// covers, and the words the same pass put in a cell (`in_cell` is the new
    /// map's own length — one enumeration, not two).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct Population {
        pub frame: u64,
        pub copies: u64,
        /// Copies first printed after the anchor that this look saw.
        pub late: u64,
        /// Words of a dispatched piece the pass classified.
        pub read: u64,
        pub in_cell: u64,
        pub in_cell_late: u64,
        pub pending_words: u64,
        pub account: Account,
    }

    /// What a look prints: the population line first, then one line per join, and
    /// the verdict of each — the anchor's labelled `Join::Anchor`, so V4's late
    /// split is read where it is a fault and not silently disabled by a
    /// `Previous` label.
    ///
    /// `cells` and `spans` are one line a ledger each, in the same join order and
    /// printed beside it by [`printed_cells`]: §4.4's nine buckets and the top of
    /// the failing spans. They are print-only — nothing reads them back.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct LookReport {
        pub anchor: bool,
        pub population: Population,
        /// The map this look filled: the next look's `W1`.
        pub map_words: u64,
        pub lines: Vec<String>,
        pub verdicts: Vec<(Join, Verdict)>,
        pub cells: Vec<String>,
        pub spans: Vec<String>,
    }

    /// §4.1c's population line: the terms that must sum to `carded`, the bytes
    /// actually compared against it (V2's numerator), the late sub-count, and the
    /// histogram that makes `MAXSPLIT` a measurement.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn population_line(p: &Population) -> String {
        let a = &p.account;
        format!(
            "up-copy population at rest, frame {}: {} copies ({} late); compared {}/{} bytes in {} pieces, {} dispatches \
             (reference {}, ceiling {}); {} words in a cell of {} read ({} in late copies), {} now pending; skipped {} bytes \
             in {} pieces, {} without a card side; closure {}+{}+{}+{} = {} closes {}; balances {}; hist {:?}",
            p.frame,
            p.copies,
            p.late,
            a.compared,
            a.carded,
            a.in_pieces,
            a.dispatches,
            a.dispatch_reference(),
            a.dispatch_ceiling(),
            p.in_cell,
            p.read,
            p.in_cell_late,
            p.pending_words,
            a.dispatch_skipped,
            a.skipped_pieces,
            a.no_card_side,
            a.compared,
            a.pending(),
            a.part_pending,
            a.no_card_side,
            a.carded,
            if a.closes() { "yes" } else { "no" },
            if a.balances() { "yes" } else { "no" },
            a.hist,
        )
    }

    /// One join's ledger, accumulated word by word as the look meets the older
    /// map's pieces (§4.5). The decision list is [`fate`]'s and nothing else:
    /// [`ledger`] is this, driven over a whole map, so the streamed join and the
    /// tested one cannot drift.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct JoinTally {
        join: Join,
        frame: u64,
        w1: u64,
        fates: [u64; FATES],
        persisted_late: u64,
        moved_late: u64,
        anchor_only: u64,
        no_side: u64,
        /// The FAIL set's nine, by the cell it stands in **now** and the send of
        /// **this join's** epoch: `persisted + moved` without the late copies'
        /// words, which is `fail_count()`.
        fails: Cells9,
        /// The kept words by this look's `(cell, sent)` — the map's own axis, and
        /// `appeared`'s subtrahend.
        kept_now: Cells9,
        /// The top spans of the same failing words.
        spans: SpanTop,
        /// The piece the tally is being asked about, print-only: the absolute
        /// address of the piece's own first word and the copy's start in title
        /// memory (both when the look declared one), and the two send attributes.
        /// Set by [`JoinTally::at`], one piece a call.
        origin: Option<(u64, u64)>,
        /// A word of it at this look — the axis the map's runs carry.
        sent: SentHow,
        /// A word of it in the **join's own** epoch (§4.4/§4.5): the look epoch
        /// for previous→current, the anchor epoch for anchor→confirm.
        sent_join: SentHow,
    }

    impl JoinTally {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn new(join: Join, map: &LookMap) -> JoinTally {
            JoinTally {
                join,
                frame: map.frame,
                w1: map.len(),
                fates: [0; FATES],
                persisted_late: 0,
                moved_late: 0,
                anchor_only: 0,
                no_side: 0,
                fails: Cells9::default(),
                kept_now: Cells9::default(),
                spans: SpanTop::new(),
                origin: None,
                sent: SentHow::Never,
                sent_join: SentHow::Never,
            }
        }

        /// The piece about to be met: its copy's start in title memory when the
        /// look declared one, its piece index, **this look's** send attribute (the
        /// map's axis) and **the join's own epoch** (§4.4's `sent` "for this join").
        /// Print-only state: no fate reads any of it.
        ///
        /// The piece's first word is addressed here, once a piece, on the copy's
        /// own grid: `piece_at`'s piece 0 is clipped at the copy's start and piece
        /// `p` begins at `(start / PIECE + p) * PIECE`, which is `start + p·PIECE`
        /// only for a copy that starts on a 64 KiB boundary. One division a piece,
        /// never a word.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn at(&mut self, copy: Option<u64>, piece: u32, sent: SentHow, sent_join: SentHow) {
            self.origin = copy.map(|start| {
                let grid = (start / PIECE as u64 + u64::from(piece)) * PIECE as u64;
                (grid.max(start), start)
            });
            self.sent = sent;
            self.sent_join = sent_join;
        }

        /// The FAIL matrix the cells line prints.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn fails(&self) -> Cells9 {
            self.fails
        }

        /// The persisted + moved words by this look's `(cell, sent)`.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn kept_now(&self) -> Cells9 {
            self.kept_now
        }

        /// The top spans of failing words.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn spans(&self) -> &SpanTop {
            &self.spans
        }

        /// One word of the older map, at this look: its fate, counted once.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn word(&mut self, before: &Before, now: Now) -> Fate {
            let f = fate(before, &now);
            self.fates[f as usize] += 1;
            if now.standing == Standing::NoCardSide {
                self.no_side += 1;
            }
            if before.late {
                match f {
                    Fate::Persisted => self.persisted_late += 1,
                    Fate::Moved => self.moved_late += 1,
                    _ => {}
                }
            }
            // The print-only attribution: a kept word is one in a cell now, so
            // `kept_now` is filed by this look's cell and send attribute — the map's
            // own axis — and the FAIL set by the same cell and **the join's** send
            // (§4.4's `sent` "for this join": a word one interval's send covered and
            // that still stands in a cell is `sent-part`/`sent-whole` here, never
            // the attribute the older map recorded). One bucket bump and, for a
            // failing word, one span word: nothing allocated, nothing read from
            // title memory, no second walk.
            if let (Fate::Persisted | Fate::Moved, Standing::In(cell)) = (f, now.standing) {
                self.kept_now.add(cell, self.sent, 1);
                if !before.late {
                    self.fails.add(cell, self.sent_join, 1);
                    match self.origin {
                        Some((base, copy)) => {
                            let at = base + u64::from(before.word) * 4;
                            self.spans.word(at, copy, cell, self.sent_join);
                        }
                        None => self.spans.unplace(),
                    }
                }
            }
            // The residual, computed apart from the fate table: no cell now, and
            // none of §4.5's explained exits.
            let explained = !now.carded
                || now.standing == Standing::NoCardSide
                || !now.mapped
                || (before.take > 0 && now.take == 0)
                || now.part_pending
                || now.pending.is_some()
                || now.sent
                || matches!(now.standing, Standing::TitleMoved | Standing::In(_));
            if !explained {
                self.anchor_only += 1;
            }
            f
        }

        /// The ledger of the words met. `claimed` is what a print line or a
        /// counter says the map holds: anything but the map's own frame and
        /// length is `Basis::Drained` (the T036 rule).
        ///
        /// Borrows the tally rather than consuming it, so the print-only
        /// attribution it counted on the way — [`JoinTally::fails`],
        /// [`JoinTally::kept_now`], [`JoinTally::spans`] — is still readable
        /// beside the ledger. The fate table is the same one line of code; no
        /// caller ever wanted the consuming form.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn finish(&self, claimed: MapStamp, facts: LookFacts) -> Ledger {
            let kept = self.fates[Fate::Persisted as usize] + self.fates[Fate::Moved as usize];
            let kept_late = self.persisted_late + self.moved_late;
            Ledger {
                join: self.join,
                since_frame: self.frame,
                w1: self.w1,
                basis: if claimed.frame == self.frame && claimed.words == self.w1 { Basis::Own } else { Basis::Drained },
                fates: self.fates,
                persisted_late: self.persisted_late,
                moved_late: self.moved_late,
                // Only meaningful under `population_ok`; printed with it.
                appeared: facts.in_cell.saturating_sub(kept),
                appeared_late: facts.in_cell_late.saturating_sub(kept_late),
                in_cell_late: facts.in_cell_late,
                anchor_only: self.anchor_only,
                no_side: self.no_side,
                population_ok: facts.in_cell >= kept && facts.in_cell_late >= kept_late && facts.in_cell_late <= facts.in_cell,
                sent_mb: facts.sent_mb,
                sent_ranges: facts.sent_ranges,
                pending_words: facts.pending_words,
            }
        }
    }

    // ---- the cells and the spans: the print-only attribution ----
    //
    // §4.4's nine cells on **both** sides of the join, and the top of the failing
    // spans — what run107 §4's row 3 needs to name a producer. Nothing here is
    // read by a fate, a gate, a counter or a verdict: `fate`, `Ledger`, `Terms`,
    // `verdict` and `Ledger::line` are untouched, and these two lines are printed
    // beside a ledger. Two names, and the tests use both: `Cells9` is the nine
    // buckets (the matrix), `Cells` is one ledger's print of it.

    /// The nine buckets of §4.4's two axes: rows are the cell, columns the send
    /// attribute, in the order the design names them (`CARD-ONLY`, `CPU-ONLY`,
    /// `NEITHER` × `sent-whole`, `sent-part`, `never-sent`). Nine `u64`s, no
    /// heap, `Copy` — a tally holds two of them.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
    pub(crate) struct Cells9 {
        at: [[u64; 3]; 3],
    }

    /// A cell's row in the matrix.
    fn row_of(cell: Cell) -> usize {
        match cell {
            Cell::CardOnly => 0,
            Cell::CpuOnly => 1,
            Cell::Neither => 2,
        }
    }

    /// A send attribute's column in the matrix.
    fn column_of(sent: SentHow) -> usize {
        match sent {
            SentHow::Whole => 0,
            SentHow::Part => 1,
            SentHow::Never => 2,
        }
    }

    impl Cells9 {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn add(&mut self, cell: Cell, sent: SentHow, words: u64) {
            self.at[row_of(cell)][column_of(sent)] += words;
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn at(&self, cell: Cell, sent: SentHow) -> u64 {
            self.at[row_of(cell)][column_of(sent)]
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn total(&self) -> u64 {
            self.at.iter().flatten().sum()
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn row(&self, cell: Cell) -> u64 {
            self.at[row_of(cell)].iter().sum()
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn column(&self, sent: SentHow) -> u64 {
            let column = column_of(sent);
            self.at.iter().map(|row| row[column]).sum()
        }

        /// `self - other`, bucket by bucket, and whether `other` exceeded `self`
        /// anywhere. A bucket that would go below zero is an **under-count** — an
        /// instrument fault — and is named as one, never silently zero.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn minus(&self, other: &Cells9) -> (Cells9, bool) {
            let mut out = Cells9::default();
            let mut under = false;
            for row in 0..3 {
                for column in 0..3 {
                    under |= other.at[row][column] > self.at[row][column];
                    out.at[row][column] = self.at[row][column].saturating_sub(other.at[row][column]);
                }
            }
            (out, under)
        }
    }

    /// The most spans the print carries: small enough that one line reads, large
    /// enough for the handful of regions the last four runs measured (run107 §5).
    pub(crate) const TOP_SPANS: usize = 8;

    /// One contiguous run of failing words: where it starts in title memory, how
    /// long it is, the 64 KiB pieces it covers, the cell it stands in and the send
    /// of the join's interval, and its copy's own start — so two looks can be
    /// compared for identity, and a copy told from a coincidence of addresses.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) struct SpanRow {
        pub at: u64,
        pub bytes: u64,
        pub words: u64,
        pub pieces: u64,
        pub cell: Cell,
        pub sent: SentHow,
        pub start: u64,
    }

    /// The 64 KiB pieces a span covers, by absolute address on the title's grid —
    /// the same grid `piece_at` cuts at, so a copy that does not begin on a 64 KiB
    /// boundary is counted right (its clipped first piece is a piece like any).
    fn pieces_of(at: u64, bytes: u64) -> u64 {
        if bytes == 0 {
            return 0;
        }
        let piece = PIECE as u64;
        (at + bytes - 1) / piece - at / piece + 1
    }

    /// The top [`TOP_SPANS`] spans of failing words: a fixed-capacity array plus
    /// the one span still open. Nothing here grows with the population, nothing
    /// allocates per word, and the only allocation is the rows the print sorts
    /// (at most `TOP_SPANS + 1`).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Default, Debug)]
    pub(crate) struct SpanTop {
        tops: [Option<SpanRow>; TOP_SPANS],
        open: Option<SpanRow>,
        found: u64,
        unplaced: u64,
    }

    impl SpanTop {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn new() -> SpanTop {
            SpanTop::default()
        }

        /// One failing word at absolute address `at`, of a copy starting at
        /// `start`. It continues the open span when it is the next word in
        /// address order of the same copy, cell and send attribute, and starts a
        /// new span otherwise — so a word that stops failing breaks the span it
        /// sits in.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn word(&mut self, at: u64, start: u64, cell: Cell, sent: SentHow) {
            if let Some(open) = self.open.as_mut()
                && open.start == start
                && open.cell == cell
                && open.sent == sent
                && open.at + open.bytes == at
            {
                open.bytes += 4;
                open.words += 1;
                open.pieces = pieces_of(open.at, open.bytes);
                return;
            }
            if let Some(row) = self.open.take() {
                self.offer(row);
            }
            self.found += 1;
            self.open = Some(SpanRow { at, bytes: 4, words: 1, pieces: 1, cell, sent, start });
        }

        /// A failing word the look could not place: its copy's start was never
        /// declared, so there is no address to print — counted, not invented.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn unplace(&mut self) {
            self.unplaced += 1;
        }

        /// The spans of failing words the look found, the open one included.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn found(&self) -> u64 {
            self.found
        }

        /// The failing words with no declared origin.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn unplaced(&self) -> u64 {
            self.unplaced
        }

        /// The best [`TOP_SPANS`], longest first and ties by address ascending.
        /// Allocated here, at print, over at most `TOP_SPANS + 1` rows.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn rows(&self) -> Vec<SpanRow> {
            let mut rows: Vec<SpanRow> = self.tops.iter().flatten().chain(self.open.iter()).copied().collect();
            rows.sort_by(|a, b| b.words.cmp(&a.words).then(a.at.cmp(&b.at)));
            rows.truncate(TOP_SPANS);
            rows
        }

        /// Keeps the best `TOP_SPANS` closed spans: the worst slot goes when this
        /// one is longer, or as long and lower.
        fn offer(&mut self, row: SpanRow) {
            let mut worst: Option<usize> = None;
            for i in 0..TOP_SPANS {
                if self.tops[i].is_none() {
                    self.tops[i] = Some(row);
                    return;
                }
                let held = self.tops[i].expect("a held slot");
                let is_worse = match worst {
                    None => true,
                    Some(w) => {
                        let w = self.tops[w].expect("a held slot");
                        held.words < w.words || (held.words == w.words && held.at > w.at)
                    }
                };
                if is_worse {
                    worst = Some(i);
                }
            }
            let w = worst.expect("a slot");
            let held = self.tops[w].expect("a held slot");
            if row.words > held.words || (row.words == held.words && row.at < held.at) {
                self.tops[w] = Some(row);
            }
        }
    }

    /// The nine, printed: `name` then the three rows of `whole/part/never`, the
    /// row and column sums, and the design's own names for the axes.
    fn cells_clause(name: &str, cells: &Cells9) -> String {
        let row = |cell: Cell| {
            format!(
                "{}/{}/{}",
                cells.at(cell, SentHow::Whole),
                cells.at(cell, SentHow::Part),
                cells.at(cell, SentHow::Never)
            )
        };
        format!(
            "{name} {} {}, {} {}, {} {} of sent-whole/sent-part/never-sent, rows {}/{}/{} (by cell), columns {}/{}/{} (by send)",
            Cell::CardOnly.name(),
            row(Cell::CardOnly),
            Cell::CpuOnly.name(),
            row(Cell::CpuOnly),
            Cell::Neither.name(),
            row(Cell::Neither),
            cells.row(Cell::CardOnly),
            cells.row(Cell::CpuOnly),
            cells.row(Cell::Neither),
            cells.column(SentHow::Whole),
            cells.column(SentHow::Part),
            cells.column(SentHow::Never),
        )
    }

    /// One ledger's cells print: the FAIL set's nine, `appeared`'s nine, the
    /// late copies' excluded count, and the two totals each matrix must equal.
    ///
    /// The FAIL matrix is bucketed by the cell each word stands in **now** and the
    /// send of **this join's** epoch — §4.4's `sent` "for this join", which is what
    /// §10's producer table reads (`sent-part` = a send that did not cover the whole
    /// piece; `never-sent` = no send to refuse) — and holds `persisted + moved`
    /// without the late copies' words: exactly `Ledger::fail_count()`, so the matrix
    /// is a partition of a printed number and the closure check has something to
    /// check. `appeared` is bucketed by the map's own `(cell, sent)` and built as
    /// `now - kept_now`, bucket by bucket.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct Cells<'a> {
        pub ledger: &'a Ledger,
        /// The FAIL set: the cell it stands in now, the send of the join's interval.
        pub fails: Cells9,
        /// The words in a cell at this look (`LookMap::cells()`).
        pub now: Cells9,
        /// The persisted + moved words, by this look's `(cell, sent)`.
        pub kept_now: Cells9,
        /// The late copies' kept words, which `fail_count` subtracts: named,
        /// never silently dropped.
        pub late_excluded: u64,
    }

    impl<'a> Cells<'a> {
        /// `appeared` per bucket, and whether the subtraction was an under-count.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn appeared(&self) -> (Cells9, bool) {
            self.now.minus(&self.kept_now)
        }

        /// Every matrix that does not close to its ledger, in the order the line
        /// names them. A refusal is a property of the print, not of a caller
        /// forgetting to check it (S1's lesson, at this line).
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn refusals(&self) -> Vec<&'static str> {
            let mut out = Vec::new();
            if self.fails.total() != self.ledger.fail_count() {
                out.push("fails");
            }
            let (appeared, under) = self.appeared();
            if under {
                out.push("appeared under-count");
            }
            if appeared.total() != self.ledger.appeared {
                out.push("appeared");
            }
            out
        }

        /// The first refusal, or `None` when both matrices close.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn refusal(&self) -> Option<&'static str> {
            self.refusals().first().copied()
        }

        /// One line, every bucket printed whether or not it is zero, the two
        /// epochs named in the header (`cell at this look, send since frame {f}`),
        /// and the closure word last: `closes yes` only when both matrices close.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn line(&self) -> String {
            let (appeared, under) = self.appeared();
            let fails_closes = self.fails.total() == self.ledger.fail_count();
            let appeared_closes = !under && appeared.total() == self.ledger.appeared;
            let mut out = format!(
                "up-copy cells at rest, since frame {} ({} join; cell at this look, send since frame {}): {}, ",
                self.ledger.since_frame,
                self.ledger.join.name(),
                self.ledger.since_frame,
                cells_clause("fails", &self.fails),
            );
            out.push_str(&if fails_closes {
                format!("total {} = fail-count {}", self.fails.total(), self.ledger.fail_count())
            } else {
                format!("total MISMATCH (matrix {}, fail-count {})", self.fails.total(), self.ledger.fail_count())
            });
            out.push_str(&format!("; {}, ", cells_clause("appeared", &appeared)));
            out.push_str(&if appeared_closes {
                format!("total {} = appeared {}", appeared.total(), self.ledger.appeared)
            } else {
                format!("total MISMATCH (matrix {}, appeared {})", appeared.total(), self.ledger.appeared)
            });
            out.push_str(&format!("; late excluded {}; ", self.late_excluded));
            let refusals = self.refusals();
            if refusals.is_empty() {
                out.push_str("closes yes");
            } else {
                out.push_str(&format!("closes MISMATCH; refuses: {}", refusals.join(", ")));
            }
            out
        }
    }

    /// The span line: `shown of found`, then one bounded token a span — address,
    /// length, words, pieces, cell, send attribute and the copy's start — longest
    /// first, so two consecutive looks can be compared by address. Nothing but
    /// the rows and the two counts is read.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn spans_line(ledger: &Ledger, spans: &SpanTop) -> String {
        let rows = spans.rows();
        let mut out = format!(
            "up-copy spans at rest, since frame {} ({} join): {} of {} spans of failing words, largest first",
            ledger.since_frame,
            ledger.join.name(),
            rows.len(),
            spans.found(),
        );
        for row in rows {
            out.push_str(&format!(
                "; 0x{:x}+{}B {}w {}pc {}/{} copy 0x{:x}",
                row.at,
                row.bytes,
                row.words,
                row.pieces,
                row.cell.name(),
                row.sent.name(),
                row.start,
            ));
        }
        out.push_str(&format!("; {} failing words without an origin", spans.unplaced()));
        out
    }

    /// One entry of a submission's dirty list, as `record()` receives it: the
    /// copy, its span, and the ranges a send took up.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Debug)]
    pub(crate) struct Dirty {
        pub id: u64,
        pub span: (u64, u64),
        pub ranges: Vec<(usize, usize)>,
    }

    /// What a marking covered: the copy-pieces now marked for the copies of the
    /// list, and the words the ranges hold. Both are the **whole** list's — the
    /// at-send cap never touches them (§4.3).
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Default, Clone, Copy, Debug)]
    pub(crate) struct Marked {
        pub pieces: u64,
        pub words: u64,
    }

    /// Marks every send of the dirty list in both epochs (§4.3), pruned to the
    /// copies still in `CARDED`. Takes ids and spans, not `Shadow`s, so the
    /// marking is testable without a device; called from `record()` before its
    /// at-send cap and before its early return.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn mark_sent(knowns: &mut Knowns, sends: &[Dirty], live: impl Fn(u64) -> bool) -> Marked {
        knowns.prune(&live);
        let mut marked = Marked::default();
        let mut ids: BTreeSet<u64> = BTreeSet::new();
        for send in sends {
            if !live(send.id) {
                continue;
            }
            knowns.mark(send.id, send.span, &send.ranges);
            ids.insert(send.id);
            let len = send.span.1.saturating_sub(send.span.0) as usize;
            for &(a, b) in &send.ranges {
                marked.words += (b.min(len).saturating_sub(a) / 4) as u64;
            }
        }
        // Per copy, not per send: a copy listed twice in one dirty list has one
        // set of pieces marked, and `any.count()` is cumulative, so summing it
        // once a send would over-count the line (N3).
        for id in &ids {
            marked.pieces += knowns.map.get(id).map_or(0, |k| k.any.count()) as u64;
        }
        marked
    }

    /// The at-send check's totals for one line (§4.3): what it looked at, what it
    /// found, how much of that stood on a piece a send wrote whole, what the cap
    /// dropped, and what the whole dirty list marked.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Default, Clone, Copy, Debug)]
    pub(crate) struct SendTally {
        pub looked: u64,
        pub bytes: u64,
        pub buffers: u64,
        pub sends: u64,
        pub words: u64,
        pub whole: u64,
        pub part: u64,
        pub dropped: u64,
        pub dropped_bytes: u64,
        pub noted_bytes: u64,
        pub marked: u64,
        pub marked_words: u64,
    }

    /// The at-send line (§4.3). `whole`/`part` are the words found on pieces the
    /// send covered whole or only in part; `dropped`/`noted` are the cap's cost;
    /// `marked` is the whole list's, before the cap.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn send_line(s: &SendTally) -> String {
        format!(
            "up-copy check: {} pieces ({} KB) sent up again in {} buffers; {} of them hold {} words the card's bytes differ \
             from the CPU side at, {} of those on pieces this send writes whole and {} on pieces it does not write whole; \
             {} pieces noted for it were not looked at ({} MB, the {} MB cap); {} MB were noted; {} pieces ({} words) marked \
             sent before the cap",
            s.looked,
            s.bytes >> 10,
            s.buffers,
            s.sends,
            s.words,
            s.whole,
            s.part,
            s.dropped,
            s.dropped_bytes >> 20,
            super::MOST >> 20,
            s.noted_bytes >> 20,
            s.marked,
            s.marked_words,
        )
    }

    /// The copies a look's `copies` must exceed the look before it by, to be the
    /// anchor (§5.1: run102's burst, 97 copies between two looks).
    pub(crate) const ANCHOR_JUMP: u64 = 90;

    /// The ledger across looks (§4.5, note §12's order): the previous look's map,
    /// the anchor's, the send marks and the at-send totals. One per run;
    /// `record()` marks it and `look()` closes each look on it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) struct Ledgers {
        knowns: Knowns,
        prev: Option<LookMap>,
        anchor: Option<LookMap>,
        /// The ids the anchor look's population named: a copy first printed after
        /// it is `late`, whatever its id (§5.1).
        anchor_ids: BTreeSet<u64>,
        /// The burst was seen and no anchor has been claimed from it yet: the
        /// claim is due, and [`Look::end`] makes it at the first look from the
        /// burst on whose in-cell count is nonzero. A burst look that already
        /// has cells claims at once, so the flag is armed and cleared in the
        /// same look there.
        anchor_due: bool,
        /// The previous look's copy count, for the anchor rule.
        last_copies: u64,
        /// The sends `record()` marked since the previous look: the `repaired by
        /// … MB sent in … ranges` clause's own numbers.
        sent_bytes: u64,
        sent_ranges: u64,
    }

    impl Ledgers {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn new() -> Ledgers {
            Ledgers::with_cap(KNOWN_CAP)
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn with_cap(cap: usize) -> Ledgers {
            Ledgers {
                knowns: Knowns::new(cap),
                prev: None,
                anchor: None,
                anchor_ids: BTreeSet::new(),
                anchor_due: false,
                last_copies: 0,
                sent_bytes: 0,
                sent_ranges: 0,
            }
        }

        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn knowns(&self) -> &Knowns {
            &self.knowns
        }

        /// `record()`'s door: the whole dirty list is marked before the at-send
        /// cap can drop a note, pruned to `CARDED`; the ranges are also counted
        /// for the line's `repaired by …` clause.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn sent(&mut self, sends: &[Dirty], live: impl Fn(u64) -> bool) -> Marked {
            let marked = mark_sent(&mut self.knowns, sends, live);
            for send in sends {
                let len = send.span.1.saturating_sub(send.span.0) as usize;
                for &(a, b) in &send.ranges {
                    let b = b.min(len);
                    if a < b {
                        self.sent_bytes += (b - a) as u64;
                        self.sent_ranges += 1;
                    }
                }
            }
            marked
        }

        /// A look begins: is it the burst (the first look whose copies exceed the
        /// look before it by [`ANCHOR_JUMP`]), and the joins it must answer. The
        /// burst **arms** the claim; it does not make it — [`Look::end`] does, at
        /// the first look from here on with cells (run107: the jump at frame 990
        /// had none, the mass showing at 1020).
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn begin(&mut self, frame: u64, copies: u64) -> Look<'_> {
            let anchor = self.anchor.is_none() && copies >= self.last_copies + ANCHOR_JUMP;
            // Armed by the burst and re-armed from it every look while no claim
            // has been made: `anchor` is false once `self.anchor` is `Some`, so
            // this is a one-shot flag the claim's end clears.
            self.anchor_due |= anchor;
            let mut tallies = [None, None];
            for join in [Join::Previous, Join::Anchor] {
                if let Some(map) = older(self, join) {
                    tallies[join_index(join)] = Some(JoinTally::new(join, map));
                }
            }
            Look {
                ledgers: self,
                frame,
                copies,
                anchor,
                late_ids: BTreeSet::new(),
                ids: BTreeSet::new(),
                pieces: Vec::new(),
                map: LookMap::new(frame),
                read: 0,
                in_cell: 0,
                in_cell_late: 0,
                pending_words: 0,
                tallies,
                met: [BTreeSet::new(), BTreeSet::new()],
                seen: BTreeMap::new(),
                origins: BTreeMap::new(),
            }
        }
    }

    /// The two joins, by index, so a look's tallies and the pieces it met are one
    /// lookup each.
    fn join_index(join: Join) -> usize {
        match join {
            Join::Previous => 0,
            Join::Anchor => 1,
        }
    }

    /// What this look's population said of one piece, for a word of an older map
    /// there that the pass did not answer: no card side, or a dispatch that was
    /// skipped.
    #[derive(Clone, Copy)]
    struct Seen {
        card_side: bool,
        skipped: bool,
    }

    /// A word of an older map whose copy is not in this look's population.
    fn gone() -> Now {
        Now { carded: false, mapped: false, take: 0, part_pending: false, pending: None, sent: false, standing: Standing::Unmapped }
    }

    /// A word of an older map whose piece this look found without a card side:
    /// the F-b fold — `gone_absent`, counted as `no_side`.
    fn lost_no_side() -> Now {
        Now { carded: true, mapped: false, take: 0, part_pending: false, pending: None, sent: false, standing: Standing::NoCardSide }
    }

    /// A word of an older map whose piece this look did not dispatch: no reading,
    /// so no reference — `unmapped`, and the population line's `dispatch_skipped`
    /// is what names the cause.
    fn lost_unmapped() -> Now {
        Now { carded: true, mapped: false, take: 0, part_pending: false, pending: None, sent: false, standing: Standing::Unmapped }
    }

    /// The reads of a word no run covered: its piece's pending set decides its
    /// scope, so the values are never read.
    pub(crate) const NIL: Sample = Sample { card: 0, cpu: 0, title: 0, title_again: 0, card_side: true, pending: None, mapped: true };

    /// Which pending list holds `at`, if one does: the union's run, split by cause
    /// at the byte (C2).
    fn cause_at(pending: &[(usize, usize)], dirty: &[(usize, usize)], at: usize) -> Option<PendingCause> {
        if !pending.iter().any(|&(a, b)| a <= at && at < b) {
            return None;
        }
        if dirty.iter().any(|&(a, b)| a <= at && at < b) { Some(PendingCause::Dirty) } else { Some(PendingCause::Sent) }
    }

    /// One look, driven piece by piece on [`Ledgers`]: the population's account,
    /// the map the next look joins from, the facts the ledger reads, and the two
    /// joins met **in the same pass** (§12). A dense map of this look's answers
    /// for the older map's words would be S9's 1.7 GB one look later, so each
    /// older map's words are answered as the pass walks their piece.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) struct Look<'a> {
        ledgers: &'a mut Ledgers,
        frame: u64,
        copies: u64,
        anchor: bool,
        late_ids: BTreeSet<u64>,
        ids: BTreeSet<u64>,
        pieces: Vec<LookPiece>,
        map: LookMap,
        read: u64,
        in_cell: u64,
        in_cell_late: u64,
        pending_words: u64,
        /// The joins this look answers, by `join_index`.
        tallies: [Option<JoinTally>; 2],
        /// The older maps' pieces this look met, by `join_index`.
        met: [BTreeSet<(u64, u32)>; 2],
        seen: BTreeMap<(u64, u32), Seen>,
        /// Where each copy starts in title memory, as `look()` declared it: a
        /// span's address is absolute only against it. Print-only.
        origins: BTreeMap<u64, u64>,
    }

    /// The older map a join scores, if there is one.
    fn older(ledgers: &Ledgers, join: Join) -> Option<&LookMap> {
        match join {
            Join::Previous => ledgers.prev.as_ref(),
            Join::Anchor => ledgers.anchor.as_ref(),
        }
    }

    impl<'a> Look<'a> {
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn anchor(&self) -> bool {
            self.anchor
        }

        /// A copy first printed after the anchor (§5.1). Nothing is late before
        /// the anchor, and nothing at it.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn late(&self, id: u64) -> bool {
            !self.ledgers.anchor_ids.is_empty() && !self.ledgers.anchor_ids.contains(&id)
        }

        /// Where copy `id` starts in title memory, declared once a copy as
        /// `look()` walks the population. Print-only: [`JoinTally::at`] turns it
        /// into a span's absolute address on the copy's own 64 KiB grid
        /// (`piece_at`), and a word whose copy was never declared here is counted
        /// (`SpanTop::unplaced`), never given an address of `0x0`.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn origin(&mut self, id: u64, start: u64) {
            self.origins.insert(id, start);
        }

        /// One piece of the population, and the older maps' words of it: the
        /// account's entry, the cell words of the new map, the facts, and both
        /// joins. `words` are the piece's word 0 on, one a 4 bytes of `len`; a
        /// piece the look did not dispatch has none, and its words are never
        /// classified (`Account` names it instead).
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn piece(&mut self, l: Looked, words: &[Sample]) {
            let pending = pending_ranges(&l.dirty, &l.sent);
            let joined_dirty = pending_ranges(&l.dirty, &[]);
            let part = in_scope_runs((0, l.len), &pending).is_none();
            let late = self.late(l.id);
            if late {
                self.late_ids.insert(l.id);
            }
            self.ids.insert(l.id);
            self.seen.insert((l.id, l.piece), Seen { card_side: l.card_side, skipped: l.skipped });
            // The send attribute a word of this piece carries at this look: the
            // map stores it, and the tallies' `kept_now` is filed by it, so it is
            // read once — the same call for both, and it is never a fate's input.
            let sent_how = self.ledgers.knowns.sent(l.id, l.piece as usize);
            // The cell words of the new map. A piece excluded whole, skipped, or
            // without a card side was not dispatched: its words are the account's,
            // never a cell's.
            if l.card_side && !l.skipped && !part {
                for (i, sample) in words.iter().enumerate() {
                    let at = i * 4;
                    let mut s = *sample;
                    s.card_side = true;
                    s.mapped = l.mapped;
                    s.pending = cause_at(&pending, &joined_dirty, at);
                    self.read += 1;
                    match standing(s) {
                        Standing::In(cell) => {
                            self.in_cell += 1;
                            if late {
                                self.in_cell_late += 1;
                            }
                            self.map.add(Before { id: l.id, piece: l.piece, word: i as u32, cell, sent: sent_how, take: l.take, late });
                        }
                        Standing::Pending(_) => self.pending_words += 1,
                        _ => {}
                    }
                }
            }
            // Both joins, met at this piece. The origin is the print-only
            // attribution's: it never reaches a fate.
            let origin = self.origins.get(&l.id).copied();
            for join in [Join::Previous, Join::Anchor] {
                let index = join_index(join);
                if self.tallies[index].is_none() {
                    continue;
                }
                let Some(map) = older(self.ledgers, join) else { continue };
                let runs = map.piece_runs(l.id, l.piece).to_vec();
                if runs.is_empty() {
                    continue;
                }
                self.met[index].insert((l.id, l.piece));
                // The join's own epoch (§4.4's `sent` "for this join"): the look
                // epoch answers previous→current, the anchor epoch answers
                // anchor→confirm, and a send made before the anchor is not evidence
                // for that join (§4.5). The same value is the fate table's `sent`.
                let join_sent = match join {
                    Join::Previous => sent_how,
                    Join::Anchor => self.ledgers.knowns.anchor(l.id, l.piece as usize),
                };
                let sent = join_sent != SentHow::Never;
                let tally = self.tallies[index].as_mut().expect("a map, a tally");
                // The attribution's piece: the piece's own first word and its copy's
                // start, this look's send (the map's axis) and the join's — one call
                // a piece, read by nothing but the print.
                tally.at(origin, l.piece, sent_how, join_sent);
                for run in &runs {
                    for word in run.word..run.word + run.words {
                        let now = match (l.card_side, l.skipped) {
                            (false, _) => Now { carded: true, take: l.take, part_pending: part, sent, ..lost_no_side() },
                            (true, true) => Now { carded: true, take: l.take, part_pending: part, sent, ..lost_unmapped() },
                            (true, false) => match words.get(word as usize) {
                                Some(sample) => {
                                    let mut s = *sample;
                                    s.card_side = true;
                                    s.mapped = l.mapped;
                                    s.pending = cause_at(&pending, &joined_dirty, word as usize * 4);
                                    Now { carded: true, mapped: l.mapped, take: l.take, part_pending: part, pending: s.pending, sent, standing: standing(s) }
                                }
                                // No reading for the word. A piece excluded
                                // whole was never dispatched, so the exclusion is
                                // its words' fate (`left_part_pending`); any other
                                // word with no reading has no reference and must
                                // not be scored as a difference (N1).
                                None if part => Now { carded: true, mapped: true, take: l.take, part_pending: true, pending: None, sent, standing: Standing::Unmapped },
                                None => lost_unmapped(),
                            },
                        };
                        let before = Before { id: l.id, piece: l.piece, word, cell: run.cell, sent: run.sent, take: run.take, late: run.late };
                        tally.word(&before, now);
                    }
                }
            }
            self.pieces.push(LookPiece { len: l.len, card_side: l.card_side, skipped: l.skipped, dirty: l.dirty, sent: l.sent });
        }

        /// The look is over: the population line, then each ledger with its cells
        /// line, its spans line and its verdict; the look epoch cleared **after**
        /// both joins read it, the anchor's cleared at the claim, the anchor map
        /// kept and the previous one replaced. The `Knowns` is never rebuilt:
        /// `lost` is the run's.
        #[cfg_attr(not(test), allow(dead_code))]
        pub(crate) fn end(mut self, gates_ok: bool) -> LookReport {
            let account = account(self.pieces);
            let population = Population {
                frame: self.frame,
                copies: self.copies,
                late: self.late_ids.len() as u64,
                read: self.read,
                in_cell: self.in_cell,
                in_cell_late: self.in_cell_late,
                pending_words: self.pending_words,
                account,
            };
            let facts = LookFacts {
                in_cell: self.in_cell,
                in_cell_late: self.in_cell_late,
                sent_mb: self.ledgers.sent_bytes >> 20,
                sent_ranges: self.ledgers.sent_ranges,
                pending_words: self.pending_words,
            };
            let mut lines = vec![population_line(&population)];
            let mut verdicts = Vec::new();
            // The print-only attribution, one line a ledger each: the map's own
            // cells are the same for both joins (`appeared` is about this look),
            // and each tally's own matrices are its join's.
            let now_cells = self.map.cells();
            let mut cells_lines = Vec::new();
            let mut span_lines = Vec::new();
            for join in [Join::Previous, Join::Anchor] {
                let index = join_index(join);
                if self.tallies[index].is_none() {
                    continue;
                }
                let Some(map) = older(self.ledgers, join) else { continue };
                {
                    let tally = self.tallies[index].as_mut().expect("a tally");
                    // The words of the older map whose piece this look did not
                    // answer: the copy left, its piece has no card side now, or
                    // its dispatch was skipped. Each is one fate, and the sum
                    // still closes. No `at()` here and none needed: every one of
                    // these fates is `gone_absent` or `unmapped`, so no word is
                    // `persisted` or `moved` and nothing print-only is counted for
                    // them.
                    for piece in map.pieces() {
                        if self.met[index].contains(&(piece.id, piece.piece)) {
                            continue;
                        }
                        let now = match self.seen.get(&(piece.id, piece.piece)) {
                            Some(Seen { card_side: false, .. }) => lost_no_side(),
                            Some(_) => lost_unmapped(),
                            None => gone(),
                        };
                        for run in &piece.runs {
                            for word in run.word..run.word + run.words {
                                let before = Before { id: piece.id, piece: piece.piece, word, cell: run.cell, sent: run.sent, take: run.take, late: run.late };
                                tally.word(&before, now);
                            }
                        }
                    }
                }
                let tally = self.tallies[index].take().expect("a tally");
                let claimed = MapStamp { frame: map.frame, words: map.len() };
                let l = tally.finish(claimed, facts);
                // The two attribution lines: built from the tally that just met
                // every word of the map, and read by nothing afterwards.
                let cells = Cells {
                    ledger: &l,
                    fails: tally.fails(),
                    now: now_cells,
                    kept_now: tally.kept_now(),
                    late_excluded: l.persisted_late + l.moved_late,
                };
                lines.push(l.line());
                cells_lines.push(cells.line());
                span_lines.push(spans_line(&l, tally.spans()));
                verdicts.push((join, verdict(&Terms::of(&l, gates_ok, &self.ledgers.knowns))));
            }
            // A look is over: the epoch starts again, after the joins read it.
            self.ledgers.knowns.clear_look();
            // The claim: `begin` armed it at the burst, and it is made here at the
            // first look from the burst on whose in-cell count is nonzero — which
            // is the burst look itself when that look already has cells (§5.1).
            // Run107 put the jump at frame 990, `0 words in a cell of 267273327
            // read`, and the mass at frame 1020, so claiming at the jump kept an
            // empty anchor map: every `(anchor join)` ledger read `w1 = 0` and
            // `verdict()` refused it. Claimed here, the map and the ids are the
            // claim look's, its end starts the anchor epoch (§4.5), and the flag
            // clears — with `anchor.is_none()` saying a later jump cannot claim.
            if self.ledgers.anchor_due && self.in_cell > 0 && self.ledgers.anchor.is_none() {
                self.ledgers.knowns.clear_anchor();
                self.ledgers.anchor_ids = self.ids;
                self.ledgers.anchor = Some(self.map.clone());
                self.ledgers.anchor_due = false;
            }
            let map_words = self.map.len();
            self.ledgers.prev = Some(self.map);
            self.ledgers.sent_bytes = 0;
            self.ledgers.sent_ranges = 0;
            self.ledgers.last_copies = self.copies;
            LookReport { anchor: self.anchor, population, map_words, lines, verdicts, cells: cells_lines, spans: span_lines }
        }
    }
}

pub(crate) use instrument::*;

#[cfg(test)]
mod tests {
    use super::*;

    use victory_shader::emit::store::StoreClass;

    #[test]
    fn notes_are_cut_to_whole_words() {
        // Bytes 5..18 of a copy: the words at 8 and 12.
        let (was, new): (Vec<u8>, Vec<u8>) = ((5..18).collect(), (105..118).collect());
        note(u64::MAX, 5, &was, &new);
        let noted = NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&u64::MAX).expect("noted");
        let [t] = &noted[..] else { panic!("one piece") };
        assert_eq!((t.at, &t.was[..], &t.new[..]), (8, &was[3..11], &new[3..11]));
    }

    /// The tests below want processes of their own with the relay on: each
    /// `VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 VICTORY_UPCOPY_CHECK=1 cargo
    /// test -p victory-gpu --lib upcheck -- --ignored --test-threads=1
    /// <name>`.
    const LEN: usize = 4 << 20;

    /// [`LEN`] less 4: a copy whose length is not a multiple of 16 — the shape
    /// of run93's (`0xB585AC`). Its last piece's hashed extent ends on the hash's
    /// step, which here is the card side's own end, 4 bytes past the copy
    /// (T038). Its own length, so the tests that copy [`LEN`] are untouched.
    const ODD: usize = (4 << 20) - 4;

    /// Title memory of our own (write-watched, or a view of a section, which
    /// is guarded), and the card copy of the title buffer it is.
    fn title(resource: usize, view: bool) -> (&'static mut [u8], usize, std::sync::Arc<Shadow>) {
        let all = title_of(resource, view, LEN);
        assert!(all.2.carded(), "the copy is in the card's memory");
        all
    }

    fn title_of(resource: usize, view: bool, len: usize) -> (&'static mut [u8], usize, std::sync::Arc<Shadow>) {
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MEM_COMMIT, MEM_RESERVE, MapViewOfFile, PAGE_READWRITE, VirtualAlloc,
        };
        const WRITE_WATCH: u32 = 0x20_0000;
        // SAFETY: memory of our own, never freed.
        let base = unsafe {
            if view {
                let section = CreateFileMappingW(-1isize as _, std::ptr::null(), PAGE_READWRITE, 0, len as u32, std::ptr::null());
                assert!(!section.is_null());
                MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, len).Value.cast::<u8>()
            } else {
                VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT | WRITE_WATCH, PAGE_READWRITE).cast::<u8>()
            }
        };
        assert!(!base.is_null());
        crate::shadow::register(resource, base as u64, len as u64);
        let shadow = crate::shadow::find(base as u64, 64).expect("a copy");
        assert!(super::super::relay_exact() && super::super::relay_copy(), "set VICTORY_RELAY=2 VICTORY_RELAY_COPY=1");
        // SAFETY: `len` bytes just committed.
        (unsafe { std::slice::from_raw_parts_mut(base, len) }, base as usize, shadow)
    }

    /// Work for the card that takes some milliseconds.
    struct Slow(ID3D12Resource, ID3D12Resource);

    impl Slow {
        fn new(host: &Host) -> Slow {
            Slow(host.uav_buffer(64 << 20).unwrap(), host.uav_buffer(64 << 20).unwrap())
        }

        fn record(&self, list: &HostList, times: usize) {
            // SAFETY: an open list; live buffers.
            unsafe {
                for _ in 0..times {
                    list.list.CopyBufferRegion(&self.1, 0, &self.0, 0, 64 << 20);
                    list.list.ResourceBarrier(&[
                        transition(&self.1, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON),
                    ]);
                }
            }
        }
    }

    /// A shader's stand-in: `bytes` go to offset `at` of the copy.
    fn write(host: &Host, list: &HostList, shadow: &Shadow, at: usize, bytes: &[u8]) {
        let (upload, data) = host.upload_buffer(bytes.len() as u64).unwrap();
        // SAFETY: the mapping; an open list and live buffers.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            list.list.CopyBufferRegion(&shadow.buffer, at as u64, &upload, 0, bytes.len() as u64);
            list.list
                .ResourceBarrier(&[transition(&shadow.buffer, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]);
        }
        list.keep(&upload);
    }

    /// What the card's side holds of `shadow`, `len` bytes from its start,
    /// nothing being in the air.
    fn card_of(host: &Host, shadow: &Shadow, len: usize) -> Vec<u8> {
        let (held, data) = host.shared_buffer(len as u64).unwrap();
        // SAFETY: an open list; live buffers.
        run(host, |list| unsafe { list.CopyBufferRegion(&held, 0, &shadow.buffer, 0, len as u64) }).unwrap();
        // SAFETY: the mapping; the copy has run.
        unsafe { std::slice::from_raw_parts(data, len) }.to_vec()
    }

    /// [`card_of`] at [`LEN`], for the tests that copy that much.
    fn card(host: &Host, shadow: &Shadow) -> Vec<u8> {
        card_of(host, shadow, LEN)
    }

    /// (e) of the list in `Host::relay_card_back`'s fetch: a flight's result
    /// is fetched while the next flight is at the same bytes, which ends with
    /// what it found. Without `VICTORY_FETCH_CHECK` title memory keeps what
    /// was in between, and the next refresh of the 64 KiB sends it up.
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 VICTORY_FETCH_CHECK=1 and a process of its own"]
    fn a_result_caught_in_between_is_put_right() {
        let Some(host) = host() else {
            return;
        };
        let (title, start, shadow) = title(0x3333, false);
        let slow = Slow::new(host);
        let (mut wrong, mut undone) = (0, 0);
        let mut lists = Vec::new();
        const ROUNDS: usize = 12;
        for round in 0..ROUNDS {
            let result: Vec<u8> = (0..256).map(|i| (round * 17 + i + 1) as u8).collect();
            let between = vec![0u8; 256];
            let a = host.new_list().unwrap();
            shadow.refresh(&a, start as u64, LEN as u64);
            shadow.gpu_writes(&a, start as u64, LEN as u64, StoreClass::NONE, None);
            write(host, &a, &shadow, 1024, &result);
            a.close();
            let b = host.new_list().unwrap();
            shadow.gpu_writes(&b, start as u64, LEN as u64, StoreClass::NONE, None);
            write(host, &b, &shadow, 1024, &between);
            slow.record(&b, 60);
            write(host, &b, &shadow, 1024, &result);
            b.close();
            host.execute_own(&a);
            host.execute_own(&b);
            settle_now(WHY_SYNC);
            wrong += usize::from(title[1024..1280] != result[..]);
            // The title writes beside it: the refresh takes the 64 KiB.
            title[4096] = round as u8 + 1;
            let c = host.new_list().unwrap();
            shadow.refresh(&c, start as u64, LEN as u64);
            c.close();
            host.execute_own(&c);
            settle_now(WHY_SYNC);
            let holds = card(host, &shadow);
            assert_eq!(holds[4096], round as u8 + 1, "the title's write is on the card");
            undone += usize::from(holds[1024..1280] != result[..]);
            lists.extend([a, b, c]);
        }
        eprintln!(
            "{wrong} of {ROUNDS} results wrong in title memory, {undone} undone on the card; pieces checked, suspect, put right: {:?}",
            super::torn::STATS.iter().map(|s| s.load(Ordering::Relaxed)).collect::<Vec<_>>()
        );
        assert_eq!(look(host), Some(0));
        assert_eq!((wrong, undone), (0, 0), "without VICTORY_FETCH_CHECK=1 most are wrong");
    }

    /// A copy whose length is not a multiple of 16: the last piece the compare
    /// hashes ends on the hash's 16-byte step, which is the card side's own end
    /// (`ODD.next_multiple_of(16) == 4 << 20`) and 4 bytes past the copy's
    /// length — run93's shape, without the copy's card side being read past
    /// itself. A write the compare flags in that piece lands it whole.
    ///
    /// Before T038's fix this dies in the guard of the fetch's record
    /// (`a fetch of ... reads past the copy's ...`), because the bound was the
    /// copy's unrounded length; after it, the piece lands and nothing past the
    /// copy's length is merged.
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 VICTORY_FETCH_CHECK=1 and a process of its own"]
    fn the_tail_piece_of_an_odd_copy_is_fetched_whole() {
        assert!(super::torn::on(), "set VICTORY_FETCH_CHECK=1: the fetch's guard is only reached with the check");
        let Some(host) = host() else {
            return;
        };
        let (title, start, shadow) = title_of(0x5555, false, ODD);
        assert!(shadow.carded(), "the copy is in the card's memory");
        assert_eq!(shadow.span().1, ODD as u64, "a copy whose length is not a multiple of 16");
        // The step and the card side end together: the piece's extent is inside
        // the allocation, and only its last 4 bytes are past the copy.
        let pad = ODD.next_multiple_of(16);
        assert_eq!(pad, 4 << 20, "the hash's step is the card side's end here");
        // What the merge must leave alone, as it stands before the flight.
        let before = card_of(host, &shadow, pad)[ODD..].to_vec();
        let result: Vec<u8> = (0..256).map(|i| (i + 1) as u8).collect();
        let a = host.new_list().unwrap();
        shadow.refresh(&a, start as u64, ODD as u64);
        shadow.gpu_writes(&a, start as u64, ODD as u64, StoreClass::NONE, None);
        write(host, &a, &shadow, ODD - 256, &result);
        a.close();
        host.execute_own(&a);
        settle_now(WHY_SYNC);
        // The piece came down and was merged: its bytes in title memory, its
        // extent's end untouched past the copy's length.
        assert_eq!(title[ODD - 256..ODD], result[..], "the last piece's bytes came back into title memory");
        let holds = card_of(host, &shadow, pad);
        assert_eq!(holds[ODD - 256..ODD], result[..], "and are on the card");
        assert_eq!(&holds[ODD..], &before[..], "the step past the copy's length is not merged");
        assert_eq!(look(host), Some(0), "the at-rest check finds nothing older");
    }

    /// What nobody declared: a shader writes a piece through a view that was
    /// not known. The title writes another byte of the piece: it goes up
    /// whole, with title memory's older bytes, and the check says so.
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 VICTORY_UPCOPY_CHECK=1 and a process of its own"]
    fn the_check_finds_an_undeclared_write_undone() {
        let Some(host) = host() else {
            return;
        };
        assert!(on(), "set VICTORY_UPCOPY_CHECK=1");
        let (title, start, shadow) = title(0x4444, false);
        let a = host.new_list().unwrap();
        shadow.refresh(&a, start as u64, LEN as u64);
        shadow.gpu_writes(&a, start as u64, 1 << 16, StoreClass::NONE, None);
        write(host, &a, &shadow, (5 << 16) + 512, &[0x77; 64]);
        a.close();
        host.execute_own(&a);
        settle_now(WHY_SYNC);
        assert_eq!(card(host, &shadow)[(5 << 16) + 512], 0x77);
        assert!(title[(5 << 16) + 512] == 0, "it never comes back");
        assert_eq!(look(host), Some(16), "the look at rest finds it");
        title[(5 << 16) + 9000] = 1;
        let b = host.new_list().unwrap();
        shadow.refresh(&b, start as u64, LEN as u64);
        b.close();
        host.execute_own(&b);
        settle_now(WHY_SYNC);
        let undone = card(host, &shadow)[(5 << 16) + 512] == 0;
        let stale = STALE.lock().unwrap_or_else(|e| e.into_inner());
        let found = stale.get(&shadow.span()).map_or(0, |s| s.words);
        eprintln!("undone on the card: {undone}; the check found {found} words");
        assert_eq!((undone, found), (true, 16));
    }

    /// A shader that writes through views it picks: its buffer is found when
    /// it comes to it in turn, and what it writes from then on is landed.
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 VICTORY_PICKED_WRITES=2 VICTORY_PICKED_MB=1 and a process of its own"]
    fn writes_through_picked_views_come_back() {
        let Some(host) = host() else {
            return;
        };
        assert!(crate::picked::on(), "set VICTORY_PICKED_WRITES=2");
        let (title, start, shadow) = title(0x6666, true);
        crate::picked::shown(vec![(shadow.clone(), start as u64, (start + LEN) as u64)], true);
        let at = (37 << 16) + 512;
        let mut lists = Vec::new();
        let mut back = Vec::new();
        for round in 0..12u8 {
            // Turns go by frames.
            crate::frame::test_advance();
            title[(37 << 16) + 9000] = round + 1;
            let list = host.new_list().unwrap();
            shadow.refresh(&list, start as u64, LEN as u64);
            crate::picked::runs_in(&list);
            write(host, &list, &shadow, at, &[0x40 + round; 64]);
            list.close();
            host.execute_own(&list);
            settle_now(WHY_SYNC);
            back.push(title[at..at + 64] == [0x40 + round; 64]);
            // The title's own write beside it is on the card, and the
            // shader's stays, once its buffer is known.
            let next = host.new_list().unwrap();
            shadow.refresh(&next, start as u64, LEN as u64);
            next.close();
            host.execute_own(&next);
            settle_now(WHY_SYNC);
            if *back.last().unwrap() {
                let holds = card(host, &shadow);
                assert_eq!((holds[(37 << 16) + 9000], holds[at]), (round + 1, 0x40 + round));
                assert_eq!(look(host), Some(0));
            }
            lists.extend([list, next]);
        }
        eprintln!("came back, by round: {back:?}");
        let first = back.iter().position(|b| *b).expect("it is found");
        assert!(first <= 6 && back[first..].iter().all(|b| *b), "{back:?}");
    }

    /// The title copies another value to the same bytes in each of three
    /// submissions, and each has a draw (a copy here) that reads them. The
    /// card is busy meanwhile, so all three are prepared before the first
    /// runs: each must read its own.
    fn each_reads_its_own(len: usize, resource: usize, carded: bool) {
        let Some(host) = host() else {
            return;
        };
        let (title, start, shadow) = title_of(resource, true, len);
        assert_eq!(shadow.carded(), carded, "where the copy is");
        let slow = Slow::new(host);
        let (out, out_data) = host.shared_buffer(1 << 16).unwrap();
        let mut lists = Vec::new();
        const AT: usize = 8192;
        // All there once.
        let all = host.new_list().unwrap();
        shadow.refresh(&all, start as u64, len as u64);
        all.close();
        host.execute_own(&all);
        settle_now(WHY_SYNC);
        lists.push(all);
        let mut wrong = Vec::new();
        for round in 0..6u8 {
            for v in 0..3u8 {
                title[65_536 + usize::from(v) * 256..][..256].fill(round * 16 + v + 1);
            }
            let busy = host.new_list().unwrap();
            slow.record(&busy, 40);
            busy.close();
            host.execute_own(&busy);
            lists.push(busy);
            for v in 0..3usize {
                let list = host.new_list().unwrap();
                list.defer_copy((start + AT) as *mut u8, (start + 65_536 + v * 256) as *const u8, 256);
                shadow.refresh(&list, (start + AT) as u64, 256);
                // SAFETY: an open list; live buffers.
                unsafe {
                    list.list.CopyBufferRegion(&out, (v * 256) as u64, &shadow.buffer, AT as u64, 256);
                }
                list.close();
                host.execute_own(&list);
                lists.push(list);
            }
            settle_now(WHY_SYNC);
            // SAFETY: a mapping of 64 KiB; the copies into it have run.
            let read = unsafe { std::slice::from_raw_parts(out_data, 768) };
            for v in 0..3u8 {
                let got = read[usize::from(v) * 256];
                if got != round * 16 + v + 1 {
                    wrong.push((round, v, got - round * 16));
                }
            }
        }
        eprintln!("read another submission's value (round, submission, whose + 1): {wrong:?}");
        let stale = STALE.lock().unwrap_or_else(|e| e.into_inner());
        let found = stale.get(&shadow.span()).map_or(0, |s| s.words);
        eprintln!("the check at sends found {found} words");
        assert!(wrong.is_empty());
        assert_eq!(found, 0);
        // With the debug layer (`VICTORY_D3D12_DEBUG=1`, diagnostics).
        assert_eq!(host.log_messages(), None);
    }

    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 and a process of its own"]
    fn each_submission_reads_its_own_copy_on_the_card() {
        each_reads_its_own(LEN, 0x7777, true);
    }

    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 VICTORY_CARD_ALL=1 and a process of its own"]
    fn each_submission_reads_its_own_copy_in_pc_memory() {
        each_reads_its_own(256 << 10, 0x8888, std::env::var_os("VICTORY_CARD_ALL").is_some_and(|v| v == "1"));
    }

    /// What a draw of `list` reads at `at`: comes to `out`.
    fn read_out(list: &HostList, shadow: &std::sync::Arc<Shadow>, at: usize, n: usize, out: (&ID3D12Resource, u64)) {
        shadow.refresh(list, shadow.span().0 + at as u64, n as u64);
        // SAFETY: an open list; live buffers.
        unsafe {
            list.list.CopyBufferRegion(out.0, out.1, &shadow.buffer, at as u64, n as u64);
            list.list
                .ResourceBarrier(&[transition(&shadow.buffer, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON)]);
        }
    }

    /// Copies, shader writes and reads in random order, within lists and
    /// across submissions in the air, the title's CPU writing sources in
    /// between: every read sees what stands before it, and in the end title
    /// memory and the copies hold the last of everything.
    fn in_order(resource: usize, sizes: [usize; 3]) {
        let Some(host) = host() else {
            return;
        };
        let buffers: Vec<_> = sizes.iter().enumerate().map(|(i, &n)| title_of(resource + i, i == 0, n)).collect();
        let slow = Slow::new(host);
        let (out, out_data) = host.shared_buffer(1 << 20).unwrap();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ resource as u64;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as usize % n
        };
        // Of each buffer: the first 4 KiB are the title's own (sources), the
        // next 12 are written by copies and shaders.
        const OWN: usize = 4096;
        const ALL: usize = 16384;
        // (Of the third only the first 4 KiB: shaders never write it.)
        let mut model = [vec![0u8; ALL], vec![0u8; ALL], vec![0u8; ALL]];
        let mut titles: Vec<&'static mut [u8]> = Vec::new();
        let mut made = Vec::new();
        for (title, start, shadow) in buffers {
            titles.push(title);
            made.push((start, shadow));
        }
        let mut lists = Vec::new();
        for (start, shadow) in &made {
            let all = host.new_list().unwrap();
            shadow.refresh(&all, *start as u64, ALL as u64);
            all.close();
            host.execute_own(&all);
            lists.push(all);
        }
        settle_now(WHY_SYNC);
        for round in 0..150 {
            // (offset in `out`, what was expected, where from)
            let mut expected: Vec<(usize, Vec<u8>, String)> = Vec::new();
            let mut told = String::new();
            for submission in 0..1 + next(5) {
                for _ in 0..next(6) {
                    let (b, at) = (next(3), next(OWN / 64) * 64);
                    let value = next(255) as u8 + 1;
                    // (A copy with one side is what submissions in the air
                    // read: the title's CPU waits for them, as it does.)
                    if !made[b].1.carded() {
                        settle_now(WHY_SYNC);
                    }
                    titles[b][at..at + 64].fill(value);
                    model[b][at..at + 64].fill(value);
                }
                let list = host.new_list().unwrap();
                if next(3) == 0 {
                    slow.record(&list, 4 + next(12));
                }
                for op in 0..1 + next(10) {
                    let word = |next: &mut dyn FnMut(usize) -> usize| OWN + next((ALL - OWN - 256) / 4) * 4;
                    match next(5) {
                        0 | 1 => {
                            let (d, s) = (next(2), next(3));
                            let n = 4 * (1 + next(64));
                            let to = word(&mut next);
                            let from = if s == 2 || next(2) == 0 { next((OWN - 256) / 4) * 4 } else { word(&mut next) };
                            if d == s && from < to + n && to < from + n {
                                continue;
                            }
                            assert!(list.place_copy(made[d].0 + to, made[s].0 + from, n), "done in the list");
                            let bytes = model[s][from..from + n].to_vec();
                            model[d][to..to + n].copy_from_slice(&bytes);
                            told += &format!("\n  s{submission} op{op}: copy {d}+{to:#x} <- {s}+{from:#x} {n:#x}");
                        }
                        2 => {
                            let (b, at, n) = (next(2), word(&mut next), 4 * (1 + next(32)));
                            let value = next(255) as u8 + 1;
                            let (start, shadow) = &made[b];
                            shadow.refresh(&list, (*start + at) as u64, n as u64);
                            shadow.gpu_writes(
                                &list,
                                (*start + at) as u64,
                                n as u64,
                                StoreClass::NONE,
                                None,
                            );
                            write(host, &list, shadow, at, &vec![value; n]);
                            model[b][at..at + n].fill(value);
                            told += &format!("\n  s{submission} op{op}: shader {b}+{at:#x} {n:#x} = {value:#x}");
                        }
                        _ => {
                            let (b, n) = (next(2), 256);
                            let at = if next(4) == 0 { next((OWN - 256) / 4) * 4 } else { word(&mut next) };
                            let place = expected.len() * 256;
                            read_out(&list, &made[b].1, at, n, (&out, place as u64));
                            expected.push((place, model[b][at..at + n].to_vec(), format!("s{submission} op{op}: read {b}+{at:#x}")));
                        }
                    }
                }
                list.close();
                host.execute_own(&list);
                lists.push(list);
            }
            settle_now(WHY_SYNC);
            for (at, bytes, what) in expected {
                // SAFETY: inside the mapping; the copies into it have run.
                let got = unsafe { std::slice::from_raw_parts(out_data.add(at), bytes.len()) };
                if let Some(k) = (0..bytes.len()).find(|&k| got[k] != bytes[k]) {
                    panic!("round {round}, {what}: at +{k:#x} {:#x}, not {:#x}{told}", got[k], bytes[k]);
                }
            }
            for (b, title) in titles.iter().enumerate() {
                if let Some(k) = (0..ALL).find(|&k| title[k] != model[b][k]) {
                    panic!("round {round}: title memory {b}+{k:#x} is {:#x}, not {:#x}{told}", title[k], model[b][k]);
                }
            }
            // Brought up to date by the next, the copies hold it too.
            let list = host.new_list().unwrap();
            for (b, (_, shadow)) in made.iter().enumerate() {
                read_out(&list, shadow, 0, ALL, (&out, (b * ALL) as u64));
            }
            list.close();
            host.execute_own(&list);
            lists.push(list);
            settle_now(WHY_SYNC);
            for (b, model) in model.iter().enumerate() {
                // SAFETY: as above.
                let got = unsafe { std::slice::from_raw_parts(out_data.add(b * ALL), ALL) };
                if let Some(k) = (0..ALL).find(|&k| got[k] != model[k]) {
                    panic!("round {round}: the copy {b}+{k:#x} is {:#x}, not {:#x}{told}", got[k], model[k]);
                }
            }
            if on() {
                assert_eq!(look(host), Some(0), "round {round}");
            }
        }
        eprintln!(
            "copies at their place, bytes, out of host copies, into textures: {:?}",
            super::place::STATS.iter().map(|s| s.load(Ordering::Relaxed)).collect::<Vec<_>>()
        );
    }

    /// Two buffers with two sides.
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 and a process of its own"]
    fn copies_stand_where_the_list_has_them_on_the_card() {
        in_order(0x9100, [LEN, LEN, LEN]);
    }

    /// One in the card's memory, one in the PC's (one side without
    /// `VICTORY_CARD_ALL`).
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 and a process of its own"]
    fn copies_stand_where_the_list_has_them_mixed() {
        in_order(0x9200, [LEN, 256 << 10, 256 << 10]);
    }

    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 and a process of its own"]
    fn copies_stand_where_the_list_has_them_in_pc_memory() {
        in_order(0x9300, [256 << 10, 256 << 10, LEN]);
    }

    /// As the title records it: copy, draw, copy, draw in one list; a source
    /// a shader writes first; a counter copied to zero and counted up.
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 and a process of its own"]
    fn copy_draw_copy_draw() {
        let Some(host) = host() else {
            return;
        };
        let (title, start, shadow) = title_of(0x9400, true, LEN);
        let (out, out_data) = host.shared_buffer(1 << 16).unwrap();
        let all = host.new_list().unwrap();
        shadow.refresh(&all, start as u64, LEN as u64);
        all.close();
        host.execute_own(&all);
        settle_now(WHY_SYNC);
        title[0..64].fill(1);
        title[64..128].fill(2);
        title[128..192].fill(0);
        let list = host.new_list().unwrap();
        const D: usize = 0x10000;
        const S: usize = 0x20000;
        assert!(list.place_copy(start + D, start, 64));
        read_out(&list, &shadow, D, 64, (&out, 0));
        assert!(list.place_copy(start + D, start + 64, 64));
        read_out(&list, &shadow, D, 64, (&out, 64));
        // A shader writes S, and it is copied on.
        shadow.gpu_writes(&list, (start + S) as u64, 64, StoreClass::NONE, None);
        write(host, &list, &shadow, S, &[7; 64]);
        assert!(list.place_copy(start + D + 64, start + S, 64));
        read_out(&list, &shadow, D + 64, 64, (&out, 128));
        // Zero, counted up, taken away.
        assert!(list.place_copy(start + D + 128, start + 128, 64));
        shadow.gpu_writes(&list, (start + D + 128) as u64, 64, StoreClass::NONE, None);
        write(host, &list, &shadow, D + 128, &[5; 64]);
        assert!(list.place_copy(start + D + 192, start + D + 128, 64));
        read_out(&list, &shadow, D + 192, 64, (&out, 192));
        // What a copy into a texture takes of S here.
        let between = list.place_source(start + S, 64).expect("shaders write it");
        shadow.gpu_writes(&list, (start + S) as u64, 64, StoreClass::NONE, None);
        write(host, &list, &shadow, S, &[9; 64]);
        // SAFETY: an open list; live buffers.
        unsafe { list.list.CopyBufferRegion(&out, 256, &between, 0, 64) };
        assert!(list.place_source(start + (1 << 20), 64).is_some(), "the buffer is written");
        // And zero for the next frame.
        assert!(list.place_copy(start + D + 128, start + 128, 64));
        list.close();
        host.execute_own(&list);
        settle_now(WHY_SYNC);
        // SAFETY: the mapping; the copies into it have run.
        let read = unsafe { std::slice::from_raw_parts(out_data, 320) };
        assert_eq!(read[256], 7, "what a texture takes");
        assert_eq!([read[0], read[64], read[128], read[192]], [1, 2, 7, 5], "what the draws read");
        assert_eq!(
            [title[D], title[D + 64], title[D + 128], title[D + 192], title[S]],
            [2, 7, 0, 5, 9],
            "title memory"
        );
        let holds = card(host, &shadow);
        assert_eq!([holds[D], holds[D + 64], holds[D + 128], holds[D + 192], holds[S]], [2, 7, 0, 5, 9], "the card");
        assert_eq!(look(host), Some(0));
        // With the debug layer.
        if let Some(said) = host.log_messages() {
            eprintln!("{said}");
        }
    }

    /// Declared writes beside the title's own, in the same 64 KiB pieces and
    /// dword by dword, flights landing while later ones are in the air: in
    /// the end title memory and the card hold what each wrote last. (A byte
    /// is written by flights or by the title, not both at a time.)
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_RELAY_COPY=1 and a process of its own"]
    fn declared_writes_beside_the_titles_own_stay() {
        let Some(host) = host() else {
            return;
        };
        for view in [false, true] {
            beside(host, 0x5555 + usize::from(view), view);
        }
    }

    fn beside(host: &Host, resource: usize, view: bool) {
        let (title, start, shadow) = title(resource, view);
        let slow = Slow::new(host);
        // A small generator: the runs are the same each time.
        let mut seed = 0x1234_5678_9abc_def1u64;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as usize % n
        };
        // What memory should hold: pieces 0..8 are used, words of them by
        // turns the title's (even) and the shaders' (odd).
        const USED: usize = 8 << 16;
        let mut model = vec![0u8; USED];
        let mut lists = Vec::new();
        for round in 0..800usize {
            // The title writes some of its words, flights in the air or not.
            for _ in 0..next(24) {
                let at = next(USED / 8) * 8;
                let value = ((round as u32) << 8 | next(256) as u32).to_le_bytes();
                title[at..at + 4].copy_from_slice(&value);
                model[at..at + 4].copy_from_slice(&value);
            }
            // A submission: reads all or a part, writes a declared part.
            let list = host.new_list().unwrap();
            let (from, to) = match next(4) {
                0 => (0, LEN),
                1 => {
                    let a = next(8) << 16;
                    (a, a + (1 << 16))
                }
                _ => {
                    let a = next(USED - 4096) & !255;
                    (a, a + 256 * (1 + next(16)))
                }
            };
            shadow.refresh(&list, (start + from) as u64, (to - from) as u64);
            if next(5) > 0 {
                shadow.gpu_writes(
                    &list,
                    (start + from) as u64,
                    (to - from) as u64,
                    StoreClass::NONE,
                    None,
                );
                if next(3) == 0 {
                    slow.record(&list, 1 + next(3));
                }
                for _ in 0..1 + next(6) {
                    let words = (to.min(USED) - from) / 8;
                    let at = from + next(words) * 8 + 4;
                    // Now and then something in between first.
                    if next(4) == 0 {
                        write(host, &list, &shadow, at, &[0xEE; 4]);
                        slow.record(&list, 1);
                    }
                    let value = if next(3) == 0 { [7, 7, 7, 7] } else { (0x8000_0000 | (round as u32) << 8 | next(256) as u32).to_le_bytes() };
                    write(host, &list, &shadow, at, &value);
                    model[at..at + 4].copy_from_slice(&value);
                }
            }
            list.close();
            host.execute_own(&list);
            lists.push(list);
            if round % 40 == 39 {
                // Everything refreshed, landed and looked at.
                let all = host.new_list().unwrap();
                shadow.refresh(&all, start as u64, LEN as u64);
                all.close();
                host.execute_own(&all);
                settle_now(WHY_SYNC);
                let all = host.new_list().unwrap();
                shadow.refresh(&all, start as u64, LEN as u64);
                all.close();
                host.execute_own(&all);
                settle_now(WHY_SYNC);
                lists.push(all);
                assert_eq!(look(host), Some(0), "round {round}: the card's side is the CPU's side");
                let holds = card(host, &shadow);
                let wrong = |held: &[u8]| (0..USED / 4).filter(|w| held[w * 4..w * 4 + 4] != model[w * 4..w * 4 + 4]).collect::<Vec<_>>();
                let (on_card, in_title) = (wrong(&holds), wrong(title));
                assert!(
                    on_card.is_empty() && in_title.is_empty(),
                    "round {round}: words {on_card:x?} on the card and {in_title:x?} in title memory are not what was written last"
                );
                assert_eq!(host.log_messages(), None);
            }
        }
    }

    // ---- the ledger: the cell, the population, the fates, the verdict ----
    //
    // The API these tests name is the contract of §4.1/§4.3/§4.4/§4.5; what
    // each test asserts is in its doc comment, so the gate can tell "the seam
    // is missing" from "the ledger is wrong".

    fn was(id: u64, piece: u32, word: u32, cell: Cell, take: u64) -> Before {
        Before { id, piece, word, cell, sent: SentHow::Never, take, late: false }
    }

    /// The word at this look, in scope, mapped, nothing pending, still
    /// differing in `standing`'s cell.
    fn now_at(standing: Standing, take: u64) -> Now {
        Now { carded: true, mapped: true, take, part_pending: false, pending: None, sent: false, standing }
    }

    /// An older look's map, built the way `look()` builds one: word by word,
    /// in piece then word order, coalesced into runs.
    fn map_of(frame: u64, words: impl IntoIterator<Item = Before>) -> LookMap {
        let mut map = LookMap::new(frame);
        for word in words {
            map.add(word);
        }
        map
    }

    fn stamp(frame: u64, words: u64) -> MapStamp {
        MapStamp { frame, words }
    }

    /// §4.4's decision list is total and ordered over the whole grid: five
    /// equality classes of `(card, cpu, title)` — all equal, `card == cpu`,
    /// `card == title`, `cpu == title`, all apart — times sent (whole/part)
    /// times taken (taken/never) times pending times unmapped (2⁴), plus the
    /// no-card-side case, each run with §4.4's title guard agreeing and
    /// disagreeing: 162 cases, every one landing in exactly one bucket.
    #[test]
    fn the_two_axes_cover_every_word_once() {
        let values: [(u32, u32, u32); 5] = [
            (7, 7, 7),   // all equal: not diverged, whatever the look counted
            (7, 7, 9),   // card == cpu side: not diverged
            (7, 9, 7),   // title == card: CPU-ONLY
            (9, 7, 7),   // title == cpu side: CARD-ONLY
            (7, 9, 11),  // all apart: NEITHER, or TITLE-MOVED under the guard
        ];
        let (mut same, mut card_only, mut cpu_only, mut neither, mut moved_title) = (0, 0, 0, 0, 0);
        let (mut no_side, mut pending, mut unmapped, mut cases) = (0, 0, 0, 0);
        for (card, cpu, title) in values {
            for cause in [None, Some(PendingCause::Dirty)] {
                for mapped in [true, false] {
                    for again in [title, title ^ 0x10] {
                        // Same equality class, same scope, same guard: `sent`
                        // and `taken` are carried, never scored, so all four
                        // combinations must land in the same place.
                        let mut by_attribute: Option<Standing> = None;
                        for sent in [SentHow::Whole, SentHow::Part] {
                            for taken in [Taken::Taken, Taken::NeverTaken] {
                                let sample = Sample { card, cpu, title, title_again: again, card_side: true, pending: cause, mapped };
                                let got = standing(sample);
                                cases += 1;
                                match got {
                                    Standing::NoCardSide => no_side += 1,
                                    Standing::Pending(_) => pending += 1,
                                    Standing::Unmapped => unmapped += 1,
                                    Standing::Same => same += 1,
                                    Standing::TitleMoved => moved_title += 1,
                                    Standing::In(Cell::CardOnly) => card_only += 1,
                                    Standing::In(Cell::CpuOnly) => cpu_only += 1,
                                    Standing::In(Cell::Neither) => neither += 1,
                                }
                                match by_attribute {
                                    Some(first) => assert_eq!(first, got, "{sent:?}/{taken:?} decided a cell"),
                                    None => by_attribute = Some(got),
                                }
                            }
                        }
                    }
                }
            }
        }
        // The no-card-side case, once per guard state: validity, not scope.
        for again in [7, 0x17u32] {
            let sample = Sample { card: 7, cpu: 7, title: 7, title_again: again, card_side: false, pending: Some(PendingCause::Dirty), mapped: false };
            assert_eq!(standing(sample), Standing::NoCardSide, "no CPU side, so no comparison at all");
            cases += 1;
            no_side += 1;
        }
        assert_eq!(cases, 162, "5 classes × 16 attribute cases × 2 guards, plus the no-side case");
        assert_eq!((pending, unmapped), (80, 40));
        assert_eq!((same, card_only, cpu_only, neither, moved_title), (16, 8, 8, 4, 4));
        assert_eq!(same + card_only + cpu_only + neither + moved_title, 40, "the in-scope population");
        assert_eq!(no_side, 2);
        assert_eq!(no_side + pending + unmapped + 40, 162);
        // Order: a word with no card side and a pending run is NO-CARD-SIDE
        // (validity first); a pending word whose piece did not map is PENDING.
        assert_eq!(
            standing(Sample { card: 7, cpu: 7, title: 7, title_again: 7, card_side: true, pending: Some(PendingCause::Sent), mapped: false }),
            Standing::Pending(PendingCause::Sent)
        );
    }

    /// §4.1c: `compared + pending + part_pending + no_card_side == carded`,
    /// exactly, with a split piece counted once and a piece excluded whole for
    /// `MAXSPLIT` in `part_pending` and in no other term. A piece whose
    /// dispatch was skipped is *not* `compared` — it is the fifth term, and it
    /// breaks the four-term witness by design (S3). The excluded bytes are
    /// split by cause at the byte, not at the run (C2).
    #[test]
    fn the_look_line_accounts_for_every_byte() {
        let whole = LookPiece { len: PIECE, card_side: true, skipped: false, dirty: Vec::new(), sent: Vec::new() };
        let split = LookPiece { len: PIECE, card_side: true, skipped: false, dirty: vec![(4096, 8192)], sent: Vec::new() };
        let many = LookPiece {
            len: PIECE,
            card_side: true,
            skipped: false,
            dirty: vec![(0, 4096), (8192, 12288), (16384, 20480), (24576, 28672), (32768, 36864)],
            sent: Vec::new(),
        };
        let no_card = LookPiece { len: PIECE / 2, card_side: false, skipped: false, dirty: Vec::new(), sent: Vec::new() };
        // Half of the union is dirty, half only sent: the cause is exact.
        let half = LookPiece {
            len: PIECE,
            card_side: true,
            skipped: false,
            dirty: vec![(8192, 12288)],
            sent: vec![(8192, 16384)],
        };
        // The exclusion is exact within the piece: one run leaves two.
        assert_eq!(
            in_scope_runs((0, PIECE), &[(4096, 8192)]),
            Some(vec![(0, 4096), (8192, PIECE)]),
            "a run is a smaller piece, and the shader takes it as one"
        );
        assert_eq!(in_scope_runs((0, PIECE), &many.dirty), None, "more pending runs than MAXSPLIT: excluded whole");
        // Four excluded *interior* runs leave five in scope — the case the
        // dispatch ceiling (MAXSPLIT + 1) is sized for, and the boundary of
        // V3. A run at the piece's own start leaves four: the ceiling counts
        // in-scope runs, and a pending run touching an end collapses one.
        let interior = [(4096, 8192), (16384, 20480), (24576, 28672), (32768, 36864)];
        assert_eq!(
            in_scope_runs((0, PIECE), &interior).map(|r| r.len()),
            Some(5),
            "four pending runs are allowed; five are not"
        );
        let a = account(vec![whole, split, many, no_card, half]);
        assert_eq!(a.carded, 4 * PIECE as u64 + (PIECE / 2) as u64);
        assert_eq!(a.compared, (PIECE + (PIECE - 4096) + (PIECE - 8192)) as u64);
        assert_eq!(a.pending_dirty, 8192, "4096 in the split piece, 4096 of the half-dirty piece");
        assert_eq!(a.pending_sent, 4096, "the half-dirty piece's other half");
        assert_eq!(a.part_pending, PIECE as u64);
        assert_eq!(a.no_card_side, (PIECE / 2) as u64);
        assert_eq!(a.dispatch_skipped, 0);
        assert!(a.closes(), "compared + pending + part_pending + no card side = carded");
        assert!(a.balances());
        // The three 64 KiB card-side pieces that were dispatched whole or in
        // part are counted once each, not once per run.
        assert_eq!(a.compared + a.pending(), 3 * PIECE as u64, "the split pieces' bytes are counted once");
        assert_eq!(a.dispatches, 5, "one run a dispatch: 1 + 2 + 2");
        assert_eq!(a.in_pieces, 3, "the pieces that were dispatched");
        assert_eq!(a.dispatch_reference(), 6);
        assert_eq!(a.dispatch_ceiling(), 15);
        assert_eq!(a.hist, [1, 2, 0, 0, 0, 1], "pieces by pending runs, card-side pieces only");
        // A skipped dispatch is a fifth term: every byte accounted for, and the
        // four-term witness says `no` rather than claiming bytes nobody looked at.
        let skipped = LookPiece { len: PIECE, card_side: true, skipped: true, dirty: Vec::new(), sent: Vec::new() };
        let s = account(vec![
            LookPiece { len: PIECE, card_side: true, skipped: false, dirty: Vec::new(), sent: Vec::new() },
            skipped,
        ]);
        assert_eq!(s.compared, PIECE as u64, "only the piece that was dispatched");
        assert_eq!(s.dispatch_skipped, PIECE as u64);
        assert_eq!(s.skipped_pieces, 1);
        assert!(s.balances(), "five terms still sum to carded");
        assert!(!s.closes(), "a skipped dispatch is not a closed population");
        assert_eq!((s.in_pieces, s.dispatches), (1, 1));
    }

    /// §4.3/§4.6: a word's page index is the copy's own (`card_piece_of`,
    /// `start/PIECE + i`), never `at / PIECE`, and every piece of a `dirty`
    /// list is marked **before** the at-send cap can drop the note. A mark the
    /// cap evicts is counted in `lost`, never silently forgotten.
    #[test]
    fn sent_ever_sees_ranges_the_cap_dropped() {
        // A copy that does not begin on a 64 KiB boundary: its first piece is
        // clipped, and the boundary is at copy offset 32768, not at 65536.
        let span = (0x8000u64, 0x8000 + (8 << 20));
        assert_eq!(piece_index(span, 0), 0);
        assert_eq!(piece_index(span, 32767), 0, "still the clipped first piece");
        assert_eq!(piece_index(span, 32768), 1, "the copy's grid: `at / PIECE` would say 0");
        assert_eq!(piece_index(span, (8 << 20) - 1), 128, "the clipped last piece");
        let mut known = Knowns::new(1 << 20);
        known.mark(7, span, &[(0, 8 << 20)]);
        let k = known.map.get(&7).expect("marked");
        assert_eq!(k.any.count(), 129, "every piece of the dirty list, cap or no cap");
        assert_eq!(k.whole.count(), 128, "the clipped first piece was sent, not sent whole");
        assert_eq!(known.sent(7, 0), SentHow::Part);
        assert_eq!(known.sent(7, 1), SentHow::Whole);
        assert_eq!(known.sent(7, 129), SentHow::Never, "past the copy");
        // The cap: 128 MiB of notes, of which the at-send look sees 64 MiB
        // (MOST/2). `mark_sent` runs on the whole list first, so 2048 pieces
        // are marked where the look looked at 1024.
        let big = (0x1_0000u64, 0x1_0000 + (128 << 20));
        let mut known = Knowns::new(1 << 20);
        known.mark(8, big, &[(0, 128 << 20)]);
        assert_eq!(known.map.get(&8).expect("marked").any.count(), 2048, "marked: the cap dropped 1024 of them");
        // A map cap too small for two copies: the second clears the first, and
        // the pieces that lose their mark are named.
        let mut known = Knowns::new(200);
        known.mark(7, span, &[(0, 8 << 20)]);
        assert_eq!(known.lost, 0);
        assert!(!known.map.contains_key(&8));
        known.mark(8, span, &[(0, 8 << 20)]);
        assert_eq!(known.lost, 129, "the first copy's 129 pieces lost their mark");
        assert!(!known.map.contains_key(&7), "the map was cleared");
        assert_eq!(known.map.get(&8).expect("the second copy").any.count(), 129);
    }

    /// §4.4: `pages[i] == 0` means no refresh took the page, not that the card
    /// never received it — `fill_copy` puts the bytes there — so a divergence
    /// on it is a live violation and is **scored**, with `never-taken` as an
    /// attribute. A word on such a page is in the population, not out of scope.
    #[test]
    fn a_page_never_taken_is_scored_not_skipped() {
        assert_eq!(takenness(0), Taken::NeverTaken);
        assert_eq!(takenness(41), Taken::Taken);
        assert_eq!(Taken::NeverTaken.name(), "never-taken");
        assert_eq!(SentHow::Never.name(), "never-sent");
        assert_eq!(Cell::CardOnly.name(), "CARD-ONLY");
        // The card holds another value, title memory agrees with the CPU side,
        // no send covered the piece: decision 5, CARD-ONLY, never-sent.
        let word = Sample { card: 0xdead_beef, cpu: 0, title: 0, title_again: 0, card_side: true, pending: None, mapped: true };
        assert_eq!(standing(word), Standing::In(Cell::CardOnly), "scored, not skipped");
        // It is not an exclusion: nothing about the page's take count puts it
        // in a validity bucket.
        assert_ne!(standing(word), Standing::NoCardSide);
        assert_ne!(standing(word), Standing::Unmapped);
    }

    /// §4.5: the ten fates are ordered and total — every word of `W1` takes
    /// exactly the first test it satisfies, and the ledger's sum is its own
    /// `W1`, printed with its `closes` witness and the design's clauses.
    #[test]
    fn the_ledger_gives_every_word_one_fate() {
        let b = was(7, 3, 9, Cell::CardOnly, 41);
        let base = now_at(Standing::In(Cell::CardOnly), 41);
        let cases = [
            (Now { carded: false, ..base }, Fate::GoneAbsent),
            (Now { mapped: false, ..base }, Fate::Unmapped),
            (Now { take: 0, ..base }, Fate::LeftNever),
            (Now { part_pending: true, ..base }, Fate::LeftPartPending),
            (Now { pending: Some(PendingCause::Sent), ..base }, Fate::LeftPending),
            (Now { sent: true, standing: Standing::Same, ..base }, Fate::Repaired),
            (Now { standing: Standing::TitleMoved, ..base }, Fate::TitleMoved),
            (base, Fate::Persisted),
            (Now { standing: Standing::In(Cell::CpuOnly), ..base }, Fate::Moved),
            (Now { standing: Standing::Same, ..base }, Fate::Vanished),
        ];
        for (now, want) in cases {
            assert_eq!(fate(&b, &now), want, "{want:?}");
        }
        // The order *is* the disjointness proof: each of these satisfies two
        // tests and must take the earlier one.
        assert_eq!(fate(&b, &Now { carded: false, pending: Some(PendingCause::Dirty), ..base }), Fate::GoneAbsent);
        assert_eq!(fate(&b, &Now { take: 0, pending: Some(PendingCause::Dirty), ..base }), Fate::LeftNever);
        assert_eq!(fate(&b, &Now { part_pending: true, pending: Some(PendingCause::Dirty), ..base }), Fate::LeftPartPending);
        assert_eq!(fate(&b, &Now { sent: true, ..base }), Fate::Persisted, "a send alone repairs nothing");
        assert_eq!(fate(&b, &Now { sent: false, standing: Standing::Same, ..base }), Fate::Vanished, "no send, no difference");
        // One word a fate, ten words: the ledger closes on its own count.
        let map = map_of(100, (0..10).map(|i| was(7, i, 0, Cell::CardOnly, 41)));
        let facts = LookFacts { in_cell: 2, sent_mb: 7, sent_ranges: 3, pending_words: 11, ..Default::default() };
        let l = ledger(Join::Anchor, &map, stamp(100, 10), |w| cases[w.piece as usize].0, facts);
        assert_eq!(l.w1, 10);
        assert_eq!(l.scored(), 10);
        assert!(l.closes());
        assert!(l.population_ok);
        assert_eq!(l.fates[Fate::Persisted as usize], 1);
        assert_eq!(l.fates[Fate::Moved as usize], 1);
        assert_eq!(l.fail_count(), 2, "persisted + moved, the late copies aside");
        assert!(l.identity_ok());
        let line = l.line();
        assert!(line.contains("since frame 100 (anchor join)"), "{line}");
        assert!(line.contains("closes yes"), "{line}");
        assert!(line.contains("identity_ok"), "{line}");
        assert!(line.contains("fail-count 2"), "{line}");
        assert!(line.contains("repaired by 7 MB sent in 3 ranges"), "{line}");
        assert!(line.contains("(11 now pending)"), "{line}");
        assert!(line.contains("population ok"), "{line}");
        assert!(line.contains("(0 without a card side)"), "{line}");
        // The map is runs, not words (S9), and this is the only place the
        // coalescer runs: every other fixture adds one word per piece, so a
        // mutation that dropped one of the five attributes from the comparison
        // would change no other assertion. Three contiguous words of one piece
        // that agree on all five are one run; each word after them changes
        // exactly one of the five, so each clause of the comparison has its own
        // kill, and a word past the run's end is not joined to it.
        fn word(word: u32, cell: Cell, sent: SentHow, take: u64, late: bool) -> Before {
            Before { id: 9, piece: 0, word, cell, sent, take, late }
        }
        let mut coalesced = map_of(200, (0..3).map(|w| word(w, Cell::CardOnly, SentHow::Never, 41, false)));
        assert_eq!((coalesced.len(), coalesced.runs()), (3, 1), "three words of one piece, one run");
        for (next, runs, what) in [
            (word(3, Cell::CpuOnly, SentHow::Never, 41, false), 2, "the cell"),
            (word(4, Cell::CpuOnly, SentHow::Whole, 41, false), 3, "the send attribute"),
            (word(5, Cell::CpuOnly, SentHow::Whole, 42, false), 4, "the take note"),
            (word(6, Cell::CpuOnly, SentHow::Whole, 42, true), 5, "the late bit"),
            (word(8, Cell::CpuOnly, SentHow::Whole, 42, true), 6, "the word gap"),
        ] {
            coalesced.add(next);
            assert_eq!(coalesced.runs(), runs, "{what} starts a run");
        }
        assert_eq!(coalesced.len(), 8, "every word counted, however it was stored");
        assert_eq!(
            coalesced.iter().take(3).map(|b| b.word).collect::<Vec<_>>(),
            vec![0, 1, 2],
            "a run expands back to the words it covers"
        );
    }

    /// The T036 lesson, at the ledger: a total drained on another cadence is
    /// not a basis. The ledger's `W1` is the map's own length and its `since
    /// frame` the map's own frame; a stamp that disagrees (a five-second drain
    /// read as a tick) prints `closes no` and the verdict is INCONCLUSIVE. Both
    /// halves of the stamp are checked, alone and together (C3).
    #[test]
    fn the_ledger_refuses_a_drained_basis() {
        let map = map_of(
            100,
            vec![was(7, 0, 0, Cell::CardOnly, 1), was(7, 1, 0, Cell::CardOnly, 1), was(7, 2, 0, Cell::CardOnly, 1)],
        );
        let same = |_: &Before| now_at(Standing::Same, 1);
        let own = ledger(Join::Anchor, &map, stamp(100, 3), same, LookFacts::default());
        assert_eq!((own.since_frame, own.w1), (100, 3));
        assert_eq!(own.basis, Basis::Own);
        assert!(own.closes());
        assert!(own.line().contains("since frame 100 (anchor join)"), "{}", own.line());
        // A frame that is not the map's (a five-second drain read as a tick),
        // and the words the stamp says, alone and together.
        for (frame, words) in [(99, 3), (100, 5), (99, 5)] {
            let drained = ledger(Join::Anchor, &map, stamp(frame, words), same, LookFacts::default());
            assert_eq!(drained.basis, Basis::Drained, "stamp {frame}/{words}");
            assert!(!drained.closes(), "a drained basis is not a basis");
            assert!(drained.line().contains("closes no"), "{}", drained.line());
            assert_eq!(drained.since_frame, 100, "the basis is the map's frame, not the caller's");
            assert_eq!(drained.w1, 3, "and its own length");
            assert_eq!(drained.scored(), 3, "the words count for nothing when the basis is drained");
        }
    }

    /// §4.5's identity: `anchor_only` is a **residual**, counted beside the
    /// fate table rather than out of it, and `vanished` is the fate. They must
    /// be equal on the anchor join, and a ledger where they are not is
    /// INCONCLUSIVE — never a PASS.
    #[test]
    fn anchor_only_is_vanished() {
        let map = map_of(100, (0..10).map(|i| was(7, i, 0, Cell::CardOnly, 41)));
        let base = now_at(Standing::In(Cell::CardOnly), 41);
        let gone = Now { standing: Standing::Same, ..base };
        let nows = [gone, gone, gone, gone, gone, gone, base, base, base, base];
        let facts = LookFacts { in_cell: 4, ..Default::default() };
        let l = ledger(Join::Anchor, &map, stamp(100, 10), |b| nows[b.piece as usize], facts);
        assert_eq!(l.fates[Fate::Vanished as usize], 6);
        assert_eq!(l.fates[Fate::Persisted as usize], 4);
        assert_eq!(l.anchor_only, 6, "the residual: in a cell then, in none now, no explained exit");
        assert!(l.identity_ok(), "anchor-only == vanished");
        assert!(l.line().contains("identity_ok"), "{}", l.line());
        // The two computations drifting by one is an instrument fault, and the
        // ledger says so rather than letting the verdict read a PASS.
        let mut bad = l.clone();
        bad.fates[Fate::Vanished as usize] -= 1;
        bad.fates[Fate::GoneAbsent as usize] += 1;
        assert_eq!(bad.scored(), 10, "the arithmetic still closes");
        assert!(bad.closes());
        assert!(!bad.identity_ok(), "anchor-only 6, vanished 5");
        assert!(bad.line().contains("MISMATCH"), "{}", bad.line());
    }

    /// §10: one ordered decision list, FAIL first. All 32 cases of the five
    /// booleans (persisted, moved, appeared, anchor-only, a late cell) take
    /// exactly one verdict, `appeared` cannot veto a FAIL, and a failed gate is
    /// no claim whatever the rest says.
    #[test]
    fn the_verdict_is_fail_first() {
        fn terms(persisted: u64, moved: u64, appeared: u64, anchor_only: u64, late_cell: u64) -> Terms {
            Terms {
                gates_ok: true,
                persisted,
                moved,
                appeared,
                anchor_only,
                late_cell,
                // A ledger of at least one word: `w1 == 0` is its own refusal
                // (step 5), and it is `a_zero_word_ledger_does_not_pass`'s.
                w1: 1,
                persisted_late: 0,
                moved_late: 0,
                late_split_ok: true,
                basis: Basis::Own,
                closes: true,
                identity_ok: true,
                population_ok: true,
                no_side: 0,
                sent_ever_lost: 0,
            }
        }
        let mut seen = [0u8; 32];
        for bits in 0..32u32 {
            let b = |i: u32| u64::from(bits >> i & 1);
            let t = terms(b(0), b(1), b(2), b(3), b(4));
            let want = if t.persisted + t.moved > 0 {
                Verdict::Fail
            } else if t.appeared > 0 || t.anchor_only > 0 || t.late_cell > 0 {
                Verdict::Inconclusive
            } else {
                Verdict::Pass
            };
            assert_eq!(verdict(&t), want, "case {bits:05b}");
            seen[bits as usize] = 1;
        }
        assert_eq!(seen.iter().sum::<u8>(), 32, "every case has a verdict");
        // The case that made the old trichotomy unreachable: run102's growth,
        // 12 751 750 words entering a cell between the looks, with a FAIL in
        // hand. FAIL comes first and the count is a floor.
        let big = terms(1_400_300, 13_700, 12_751_750, 1, 1);
        assert_eq!(verdict(&big), Verdict::Fail, "appeared cannot veto a FAIL");
        // A late-only cell is INCONCLUSIVE: never PASS, never a FAIL.
        assert_eq!(verdict(&terms(0, 0, 0, 0, 1)), Verdict::Inconclusive);
        // Gates before everything, a FAIL included: a closing failure is no
        // claim about the layer.
        let gated = Terms { gates_ok: false, ..terms(1, 0, 0, 0, 0) };
        assert_eq!(verdict(&gated), Verdict::Inconclusive);
        assert_eq!(verdict(&Terms { gates_ok: false, ..Default::default() }), Verdict::Inconclusive);
        assert_eq!(verdict(&terms(0, 0, 0, 0, 0)), Verdict::Pass);
    }

    /// S1: the verdict reads the instrument's own witnesses — and the witnesses
    /// are the ledger's and the `Knowns`', never a zero the caller wrote down.
    /// A drained basis, an identity that does not hold, a lost mark, a copy
    /// without a card side, a population that does not cover its cells and an
    /// **anchor ledger carrying late words** are each INCONCLUSIVE **through
    /// `verdict`**, not through a caller's `gates_ok`.
    #[test]
    fn the_verdict_refuses_what_the_ledger_knows() {
        let map = map_of(100, (0..4).map(|i| was(7, i, 0, Cell::CardOnly, 1)));
        // Every word repaired by a send between the looks: nothing in a cell
        // now, nothing unexplained, no fail — a PASS.
        let repaired = |_: &Before| Now { sent: true, ..now_at(Standing::Same, 1) };
        let facts = LookFacts::default();
        let intact = Knowns::default();
        let l = ledger(Join::Anchor, &map, stamp(100, 4), repaired, facts);
        assert_eq!(l.fates[Fate::Repaired as usize], 4);
        assert!(l.closes() && l.identity_ok() && l.population_ok);
        assert_eq!(verdict(&Terms::of(&l, true, &intact)), Verdict::Pass);
        // A basis that is not the map's.
        let drained = ledger(Join::Anchor, &map, stamp(99, 4), repaired, facts);
        assert_eq!(verdict(&Terms::of(&drained, true, &intact)), Verdict::Inconclusive, "drained basis");
        // An identity that does not hold.
        let mut bad = l.clone();
        bad.anchor_only = 1;
        assert_eq!(verdict(&Terms::of(&bad, true, &intact)), Verdict::Inconclusive, "anchor-only != vanished");
        // A mark the cap took. The lost marks zero every `sent` bit, so the
        // words a send repaired read `vanished` and the residual moves with
        // them — the ledger's own numbers cannot tell that from a landing.
        let mut lost = Knowns::new(1);
        let span = (0u64, 2 * PIECE as u64);
        lost.mark(7, span, &[(0, 2 * PIECE)]);
        lost.mark(8, span, &[(0, 2 * PIECE)]);
        assert_eq!(lost.lost, 2, "the second mark cleared the first: two pieces lost their mark");
        let vanished = |_: &Before| now_at(Standing::Same, 1);
        let blind = ledger(Join::Anchor, &map, stamp(100, 4), vanished, facts);
        assert_eq!(
            (blind.fates[Fate::Repaired as usize], blind.fates[Fate::Vanished as usize]),
            (0, 4),
            "repaired by a send, filed vanished: the two are the same shape without the bit"
        );
        assert!(blind.identity_ok(), "identity still holds — 4 vanished, 4 anchor-only");
        // And the count is what refuses: the PASS-clean ledger above is a PASS
        // only while nothing was lost.
        assert_eq!(verdict(&Terms::of(&l, true, &lost)), Verdict::Inconclusive, "sent_ever_lost");
        assert_eq!(verdict(&Terms::of(&blind, true, &lost)), Verdict::Inconclusive);
        // An anchor ledger with a nonzero late split. A late copy has no anchor
        // words, so the split is the instrument's fault (V4) — and the FAIL set
        // is empty because the late exclusion took it, so a `Terms` that
        // subtracted the split and forgot it would read PASS.
        let keep = |_: &Before| now_at(Standing::In(Cell::CardOnly), 1);
        let late = map_of(100, (0..4).map(|i| Before { late: true, ..was(7, i, 0, Cell::CardOnly, 1) }));
        let in_cell = LookFacts { in_cell: 4, in_cell_late: 4, ..Default::default() };
        let el = ledger(Join::Anchor, &late, stamp(100, 4), keep, in_cell);
        assert_eq!((el.persisted_late, el.moved_late), (4, 0));
        assert_eq!(el.fail_count(), 0, "the late exclusion empties the FAIL set");
        assert_eq!(verdict(&Terms::of(&el, true, &intact)), Verdict::Inconclusive, "late words on the anchor join");
        // The same split on the previous join is where §4.5 says it does its
        // work: V4 asks for the zero only on the anchor, so the split is not a
        // fault there (the verdict still refuses that look for its late *cell*).
        let ep = ledger(Join::Previous, &late, stamp(100, 4), keep, in_cell);
        assert_eq!(ep.fail_count(), 0);
        assert!(Terms::of(&ep, true, &intact).late_split_ok, "attributable, not a fault");
        assert!(!Terms::of(&el, true, &intact).late_split_ok, "the anchor join: a fault");
        // The split is the *map's* fact, not the look's count, so it refuses on
        // its own: with the late cell taken out of the terms, the split is what
        // is left, and it is enough (V4).
        let mut split_only = Terms::of(&el, true, &intact);
        split_only.late_cell = 0;
        assert_eq!(verdict(&split_only), Verdict::Inconclusive, "the split alone");
        assert_eq!((split_only.persisted_late, split_only.moved_late), (4, 0), "carried, not subtracted and forgotten");
        // A word that left the population with its copy's card side.
        let mut side = l.clone();
        side.no_side = 1;
        assert_eq!(verdict(&Terms::of(&side, true, &intact)), Verdict::Inconclusive, "no card side now");
        // And the gates still come first: a FAIL is no claim if a gate failed.
        let mut fail = l.clone();
        fail.fates[Fate::Persisted as usize] = 1;
        fail.fates[Fate::Repaired as usize] = 3;
        assert_eq!(verdict(&Terms::of(&fail, true, &intact)), Verdict::Fail);
        assert_eq!(verdict(&Terms::of(&fail, false, &intact)), Verdict::Inconclusive);
    }

    /// S4: the two epochs are two windows. A send **before** the anchor is not
    /// evidence for the anchor→confirm join, so a word a later landing repaired
    /// is `vanished`, not `repaired`; a send after the anchor makes it
    /// `repaired`. A cumulative bit would file the landing's repair as the
    /// send's and turn INCONCLUSIVE into PASS.
    #[test]
    fn the_anchor_epoch_is_not_the_look_epoch() {
        let span = (0x8000u64, 0x8000 + (8 << 20));
        let mut known = Knowns::default();
        known.mark(7, span, &[(0, 8 << 20)]);
        assert_eq!(known.sent(7, 1), SentHow::Whole);
        // The anchor look completes: its epoch starts there.
        known.clear_anchor();
        assert_eq!(known.anchor(7, 1), SentHow::Never, "a send before the anchor is not between the looks");
        let before = was(7, 1, 0, Cell::CardOnly, 41);
        let repaired_by_landing = now_at(Standing::Same, 41);
        assert_eq!(fate(&before, &repaired_by_landing), Fate::Vanished, "no send between the looks: a landing");
        // A send after the anchor covering the piece is evidence, and the same
        // word is then `repaired`.
        known.mark(7, span, &[(0, 8 << 20)]);
        assert_eq!(known.anchor(7, 1), SentHow::Whole);
        let now = Now { sent: known.anchor(7, 1) != SentHow::Never, ..repaired_by_landing };
        assert_eq!(fate(&before, &now), Fate::Repaired);
        // The look epoch is cleared at every look; the anchor epoch is not.
        known.clear_look();
        assert_eq!(known.sent(7, 1), SentHow::Never);
        assert_eq!(known.anchor(7, 1), SentHow::Whole);
        // Pruned to the live population, a dead copy leaves nothing behind.
        known.prune(|id| id != 7);
        assert!(known.map.is_empty());
    }

    /// S8: `appeared` is `in_cell − kept`, and it is a number about nothing
    /// unless the look counted at least the words the join kept. An
    /// under-count saturates to `appeared 0`, prints `population MISMATCH` and
    /// the verdict refuses it; the late split is bounded by the whole.
    ///
    /// The fixture is built so that the population witness is the **only** term
    /// that can refuse (S-C): with both words `Persisted` a mutated gate would
    /// read FAIL and the assertion would hold for the wrong reason. The
    /// under-count is therefore shown on the previous→current ledger, where a
    /// late word can be in `kept` and out of the FAIL set — on the anchor join
    /// a late word is an instrument fault before it is anything else (test 13).
    #[test]
    fn appeared_cannot_be_bought_by_an_under_count() {
        let map = map_of(100, (0..2).map(|i| was(7, i, 0, Cell::CardOnly, 1)));
        let keep = |_: &Before| now_at(Standing::In(Cell::CardOnly), 1);
        let intact = Knowns::default();
        // Three words in a cell now, two of them W1's: one appeared.
        let up = ledger(Join::Anchor, &map, stamp(100, 2), keep, LookFacts { in_cell: 3, ..Default::default() });
        assert!(up.population_ok);
        assert_eq!(up.appeared, 1);
        assert!(up.line().contains("population ok"), "{}", up.line());
        // Two late words, both still in their cell; the look counted one word
        // in a cell and none of them late. `kept` is 2 and all of it late, so
        // the FAIL set is empty, `appeared` saturates to 0 and every other term
        // is clean — a PASS, unless the population witness refuses it.
        let late = map_of(100, (0..2).map(|i| Before { late: true, ..was(7, i, 0, Cell::CardOnly, 1) }));
        let under = ledger(Join::Previous, &late, stamp(100, 2), keep, LookFacts { in_cell: 1, ..Default::default() });
        assert_eq!(
            (under.fail_count(), under.appeared, under.anchor_only, under.in_cell_late),
            (0, 0, 0, 0),
            "every other term is PASS-clean: the population witness is the only one left"
        );
        assert!(under.closes() && under.identity_ok());
        assert!(!under.population_ok, "two words kept, one counted");
        assert!(under.line().contains("population MISMATCH"), "{}", under.line());
        assert_eq!(verdict(&Terms::of(&under, true, &intact)), Verdict::Inconclusive, "an under-count buys nothing");
        // The late split cannot exceed the whole: the same fault the other way
        // round. (The late-cell term refuses this look as well — the printed
        // bound is the witness, not the only one.)
        let repaired = |_: &Before| Now { sent: true, ..now_at(Standing::Same, 1) };
        let over = ledger(Join::Anchor, &map, stamp(100, 2), repaired, LookFacts { in_cell: 0, in_cell_late: 1, ..Default::default() });
        assert!(!over.population_ok);
        assert_eq!(over.appeared, 0);
        assert_eq!(verdict(&Terms::of(&over, true, &intact)), Verdict::Inconclusive);
    }

    // ---- the wiring (note §12's order, one test a step) ----
    //
    // The population first — a ledger over a population whose closure is not
    // printed is the failure this instrument exists to avoid — then the marks
    // before the cap, then the map and its two epochs, then the prints and the
    // verdict, then the zero-word refusal. Every one of these drives the same
    // state the production round wires into `look()` and `record()`, with no
    // device and no card: the pieces, the words and the sends are given.

    /// One word's three reads, with the piece's own terms left for `Look::piece`
    /// to fill from the [`Looked`] (`card_side`, `mapped`, `pending`): a caller
    /// cannot declare a word out of scope, or a cell it is not in.
    fn sample(card: u32, cpu: u32, title: u32) -> Sample {
        Sample { card, cpu, title, title_again: title, card_side: true, pending: None, mapped: true }
    }

    /// Title memory agrees with the CPU side and the card holds another value:
    /// `CARD-ONLY`, in a cell.
    fn card_only() -> Sample {
        sample(0xdead_beef, 0, 0)
    }

    /// The card and the CPU side agree: whatever the pass counted, not a cell.
    fn alike() -> Sample {
        sample(0, 0, 0)
    }

    /// One piece of a look's population, dispatched whole and mapped.
    fn looked(id: u64, piece: u32, len: usize) -> Looked {
        Looked { id, piece, len, card_side: true, mapped: true, skipped: false, dirty: Vec::new(), sent: Vec::new(), take: 41 }
    }

    /// One entry of a submission's dirty list: a copy, its span, the ranges a
    /// send took up.
    fn dirty(id: u64, span: (u64, u64), ranges: Vec<(usize, usize)>) -> Dirty {
        Dirty { id, span, ranges }
    }

    /// Step 1: the population line, from the pass that fills the map.
    ///
    /// The account's four terms close on `carded` and the line prints
    /// `compared/carded` — V2's numerator — and `in_cell` **is** the map's own
    /// length: one enumeration, not two. The late copies are a sub-count of it,
    /// a piece excluded whole is `part_pending` and in no other term, a piece
    /// without a card side is `no_card_side`, and a skipped dispatch is the fifth
    /// term — `closes no`, `balances yes` — whose words are in no map at all.
    #[test]
    fn population_line_accounts_for_every_byte_it_prints() {
        let mut ledgers = Ledgers::new();
        // A burst makes the first look the anchor (design §5.1): one copy, four
        // words in a cell, so the look below has a previous map and copy 8 is
        // first printed after the anchor.
        let mut anchor = ledgers.begin(50, ANCHOR_JUMP);
        assert!(anchor.anchor(), "the first look at a burst of copies is the anchor");
        anchor.piece(looked(7, 0, 16), &[card_only(); 4]);
        anchor.end(true);

        let mut look = ledgers.begin(100, 2);
        assert!(!look.anchor(), "the anchor is the first one only");
        assert!(!look.late(7) && look.late(8), "a copy first printed after the anchor is late");
        // 16 words in a cell; 12 in a cell and 4 not diverged, on a late copy;
        // 8 on a late copy with half its bytes pending; 5 pending runs on a late
        // copy (excluded whole); a piece of the late copy with no card side.
        look.piece(looked(7, 0, 64), &[card_only(); 16]);
        let mut mixed = vec![card_only(); 16];
        mixed[12..].fill(alike());
        look.piece(looked(8, 0, 64), &mixed);
        look.piece(Looked { dirty: vec![(0, 16)], ..looked(8, 1, 32) }, &[card_only(); 8]);
        let many = Looked {
            dirty: vec![(0, 4), (8, 12), (16, 20), (24, 28), (32, 36)],
            ..looked(8, 2, 64)
        };
        look.piece(many, &[card_only(); 16]);
        look.piece(Looked { card_side: false, ..looked(8, 3, 64) }, &[card_only(); 16]);
        let report = look.end(true);
        let p = &report.population;
        assert_eq!((p.copies, p.late), (2, 1));
        assert_eq!(p.account.carded, 288);
        assert_eq!(p.account.compared, 144);
        assert_eq!(p.account.pending(), 16);
        assert_eq!(p.account.part_pending, 64);
        assert_eq!(p.account.no_card_side, 64);
        assert_eq!((p.account.in_pieces, p.account.dispatches), (3, 3));
        assert_eq!(p.account.hist, [2, 1, 0, 0, 0, 1], "pieces by pending runs, card-side pieces only");
        assert!(p.account.closes() && p.account.balances());
        assert_eq!((p.in_cell, p.in_cell_late, p.pending_words, p.read), (32, 16, 4, 40));
        assert_eq!(report.map_words, p.in_cell, "the ledger's numerator is the map's own length");
        let line = population_line(p);
        assert!(line.contains("2 copies (1 late)"), "{line}");
        assert!(line.contains("compared 144/288 bytes"), "{line}");
        assert!(line.contains("32 words in a cell of 40 read (16 in late copies)"), "{line}");
        assert!(line.contains("closure 144+16+64+64 = 288 closes yes"), "{line}");
        assert!(line.contains("balances yes"), "{line}");
        assert!(line.contains("64 without a card side"), "{line}");

        // A skipped dispatch: the fifth term, and the four-term witness says no
        // rather than claiming bytes nobody looked at. Its words are ignored, not
        // classified — the look did not read them.
        let mut ledgers = Ledgers::new();
        let mut look = ledgers.begin(200, 1);
        look.piece(looked(7, 0, 64), &[card_only(); 16]);
        look.piece(Looked { skipped: true, ..looked(7, 1, 64) }, &[card_only(); 16]);
        let report = look.end(true);
        let p = &report.population;
        assert_eq!((p.account.dispatch_skipped, p.account.skipped_pieces), (64, 1));
        assert!(p.account.balances(), "five terms still sum to carded");
        assert!(!p.account.closes(), "a skipped dispatch is not a closed population");
        assert_eq!(report.map_words, 16, "words nobody read are in no map");
        let line = population_line(p);
        assert!(line.contains("closes no"), "{line}");
        assert!(line.contains("skipped 64 bytes in 1 pieces"), "{line}");
    }

    /// Step 2, the print: the at-send line says how much of what it found stood
    /// on a piece the send wrote whole, what the 128 MB cap dropped, and how much
    /// the **whole** dirty list marked — which the cap never touches.
    #[test]
    fn send_line_splits_whole_from_part() {
        let tally = SendTally {
            looked: 3,
            bytes: 3 << 20,
            buffers: 2,
            sends: 2,
            words: 9,
            whole: 5,
            part: 4,
            dropped: 4,
            dropped_bytes: 8 << 20,
            noted_bytes: 140 << 20,
            marked: 2048,
            marked_words: 33_554_432,
        };
        let line = send_line(&tally);
        assert!(line.contains("3 pieces (3072 KB) sent up again in 2 buffers"), "{line}");
        assert!(line.contains("2 of them hold 9 words"), "{line}");
        assert!(line.contains("5 of those on pieces this send writes whole and 4 on pieces it does not write whole"), "{line}");
        assert!(line.contains("4 pieces noted for it were not looked at (8 MB, the 128 MB cap)"), "{line}");
        assert!(line.contains("140 MB were noted"), "{line}");
        assert!(line.contains("2048 pieces (33554432 words) marked sent before the cap"), "{line}");
    }

    /// Step 2: `record()`'s marking, from the submission's **whole** dirty list
    /// and before the at-send cap can drop a note — a submission with no notes
    /// must still mark, which is why the call is ahead of `record()`'s early
    /// return. Pruned to `CARDED`, and a cap that clears the map counts what it
    /// lost instead of forgetting it.
    #[test]
    fn marks_are_made_from_the_whole_dirty_list_before_the_cap() {
        let span = (0x1_0000u64, 0x1_0000 + (128 << 20));
        let mut knowns = Knowns::new(1 << 20);
        let marked = mark_sent(&mut knowns, &[dirty(8, span, vec![(0, 128 << 20)])], |_| true);
        assert_eq!(
            (marked.pieces, marked.words),
            (2048, 33_554_432),
            "the whole list is marked: the at-send look sees half of it under the cap"
        );
        assert_eq!(knowns.marked(), 2048);
        assert_eq!(knowns.sent(8, 0), SentHow::Whole);
        // Marking the same ranges again marks nothing new.
        let again = mark_sent(&mut knowns, &[dirty(8, span, vec![(0, 128 << 20)])], |_| true);
        assert_eq!((again.pieces, knowns.marked()), (2048, 2048));
        // Pruned to `CARDED`: a copy that left the population is not marked, and
        // one that is still in it keeps what it had.
        let gone = (0x2_0000, 0x2_0000 + (1 << 16));
        let dead = mark_sent(&mut knowns, &[dirty(9, gone, vec![(0, 1 << 16)])], |id| id == 8);
        assert_eq!(dead.pieces, 0, "not in the population, not marked");
        assert!(!knowns.map.contains_key(&9));
        assert!(knowns.map.contains_key(&8));
        // The same marking through the wiring's own door: a cap that cannot hold
        // two copies counts the lost marks.
        let mut ledgers = Ledgers::with_cap(200);
        ledgers.sent(&[dirty(7, (0x8000, 0x8000 + (8 << 20)), vec![(0, 8 << 20)])], |_| true);
        assert_eq!(ledgers.knowns().lost, 0);
        ledgers.sent(&[dirty(8, (0x8000, 0x8000 + (8 << 20)), vec![(0, 8 << 20)])], |_| true);
        assert_eq!(ledgers.knowns().lost, 129, "the first copy's 129 pieces lost their mark");
    }

    /// Step 3's seam: the join is met word by word as the pass walks the pieces,
    /// and a stream that meets every word of the map once **is** the ledger these
    /// tests pin — the wiring does not keep a second, dense map of this look's
    /// answers (S9). A word met twice does not close.
    #[test]
    fn streamed_join_is_the_ledger_the_seams_pin() {
        let map = map_of(100, (0..6u32).map(|i| was(7, i / 3, i % 3, Cell::CardOnly, 41)));
        let base = now_at(Standing::In(Cell::CardOnly), 41);
        let nows = [
            base,
            Now { standing: Standing::Same, ..base },
            base,
            base,
            base,
            Now { standing: Standing::In(Cell::CpuOnly), ..base },
        ];
        let at = |b: &Before| nows[(b.piece as usize) * 3 + b.word as usize];
        let facts = LookFacts { in_cell: 5, ..Default::default() };
        let whole = ledger(Join::Anchor, &map, stamp(100, 6), &at, facts);
        let mut tally = JoinTally::new(Join::Anchor, &map);
        for b in map.iter() {
            tally.word(&b, at(&b));
        }
        let streamed = tally.finish(stamp(100, 6), facts);
        assert_eq!(streamed.fates, whole.fates, "one decision list, met in another order");
        assert_eq!(streamed.line(), whole.line());
        assert!(streamed.closes() && streamed.identity_ok());
        // The same map, with one word met twice: the sum is against the map's own
        // length, so it cannot close.
        let mut twice = JoinTally::new(Join::Anchor, &map);
        for b in map.iter().chain(map.iter().take(1)) {
            twice.word(&b, base);
        }
        let over = twice.finish(stamp(100, 6), facts);
        assert_eq!(over.scored(), 7);
        assert!(!over.closes(), "a word met twice is not a map met once");
        assert!(over.line().contains("closes no"), "{}", over.line());
    }

    /// Step 3: the map is filled at a look's end and joined at the next, the
    /// population line first. A copy that leaves `CARDED` is `gone_absent` and the
    /// ledger still closes; a send between the looks — marked by `record()`, its
    /// MB and ranges printed — is what makes a word `repaired`, and a repair is
    /// not a fault.
    #[test]
    fn a_look_fills_the_map_and_the_next_joins_it() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 2);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.piece(looked(8, 0, 16), &[card_only(); 4]);
        let r1 = first.end(true);
        assert_eq!(r1.lines.len(), 1, "the first look has nothing to join");
        assert!(r1.lines[0].starts_with("up-copy population"), "{}", r1.lines[0]);
        assert!(r1.verdicts.is_empty());
        assert_eq!(r1.map_words, 8);

        // Copy 8 is gone; copy 7's four words are still in their cell.
        let mut second = ledgers.begin(200, 1);
        second.piece(looked(7, 0, 16), &[card_only(); 4]);
        let r2 = second.end(true);
        assert_eq!(r2.lines.len(), 2, "{:?}", r2.lines);
        assert!(r2.lines[0].starts_with("up-copy population"), "the population is printed first");
        assert!(r2.lines[1].contains("since frame 100 (previous join)"), "{}", r2.lines[1]);
        assert!(r2.lines[1].contains("8 words in a cell then"), "{}", r2.lines[1]);
        assert!(r2.lines[1].contains("4 gone with their copies"), "{}", r2.lines[1]);
        assert!(r2.lines[1].contains("closes yes"), "{}", r2.lines[1]);
        assert!(r2.lines[1].contains("identity_ok"), "{}", r2.lines[1]);
        assert_eq!(r2.verdicts, vec![(Join::Previous, Verdict::Fail)], "four words still diverged");

        // A send between the looks, in two ranges: the same four words are
        // `repaired`, and the clause's numbers are the record()'s own.
        ledgers.sent(&[dirty(7, (0, 16), vec![(0, 8), (8, 16)])], |_| true);
        let mut third = ledgers.begin(300, 1);
        third.piece(looked(7, 0, 16), &[alike(); 4]);
        let r3 = third.end(true);
        assert!(r3.lines[1].contains("4 repaired by 0 MB sent in 2 ranges"), "{}", r3.lines[1]);
        assert!(r3.lines[1].contains("fail-count 0"), "{}", r3.lines[1]);
        assert!(r3.lines[1].contains("identity_ok"), "{}", r3.lines[1]);
        assert_eq!(r3.verdicts, vec![(Join::Previous, Verdict::Pass)], "a send that repaired is not a fault");
    }

    /// Steps 3 and 4: the anchor map is kept, never drained, and its join is
    /// labelled `Anchor` — a `Previous` label would silently disable V4's
    /// late-split fault and the line would claim the wrong interval. A copy first
    /// printed after the anchor is `late`: its words can empty the FAIL set, and
    /// the late cell is then what refuses the look.
    #[test]
    fn anchor_join_is_kept_and_labelled() {
        let mut ledgers = Ledgers::new();
        let mut quiet = ledgers.begin(10, 1);
        assert!(!quiet.anchor(), "one copy is not a burst");
        quiet.piece(looked(7, 0, 16), &[card_only(); 4]);
        quiet.end(true);

        // The burst: ANCHOR_JUMP more copies than the look before (design §5.1).
        let mut burst = ledgers.begin(20, 1 + ANCHOR_JUMP);
        assert!(burst.anchor(), "the first look whose copies exceed the last by ANCHOR_JUMP");
        assert!(!burst.late(8), "nothing is late at the anchor");
        burst.piece(looked(7, 0, 16), &[card_only(); 4]);
        burst.piece(looked(8, 0, 16), &[card_only(); 4]);
        let r2 = burst.end(true);
        assert_eq!(
            r2.verdicts.iter().map(|&(j, _)| j).collect::<Vec<_>>(),
            vec![Join::Previous],
            "the anchor look is not joined to itself"
        );

        // A copy first printed after the anchor is late, and its words are in a
        // cell now: the previous join keeps them, the anchor join never saw them.
        let mut third = ledgers.begin(30, 3);
        assert!(!third.late(7) && !third.late(8) && third.late(9));
        third.piece(looked(7, 0, 16), &[card_only(); 4]);
        third.piece(looked(8, 0, 16), &[card_only(); 4]);
        third.piece(looked(9, 0, 16), &[card_only(); 4]);
        let r3 = third.end(true);
        assert_eq!(
            r3.verdicts,
            vec![(Join::Previous, Verdict::Fail), (Join::Anchor, Verdict::Fail)],
            "the previous join keeps eight words, the anchor's eight are still there"
        );
        assert!(r3.lines[1].contains("(previous join)"), "{}", r3.lines[1]);
        assert!(r3.lines[1].contains("8 words in a cell then"), "{}", r3.lines[1]);
        assert!(r3.lines[1].contains("appeared 4 words"), "{}", r3.lines[1]);
        assert!(r3.lines[2].contains("since frame 20 (anchor join)"), "{}", r3.lines[2]);
        assert!(r3.lines[2].contains("8 words in a cell then"), "{}", r3.lines[2]);

        // The anchor survives the next look's map — the fourth look joins the
        // third's twelve words on the previous join and the anchor's eight on the
        // other — and only the late copy is left diverged: the late exclusion
        // empties the FAIL set and the late cell refuses the look, never a PASS.
        let mut fourth = ledgers.begin(40, 1);
        assert!(fourth.late(9));
        fourth.piece(looked(9, 0, 16), &[card_only(); 4]);
        let r4 = fourth.end(true);
        assert!(r4.lines[1].contains("since frame 30 (previous join)"), "{}", r4.lines[1]);
        assert!(r4.lines[1].contains("12 words in a cell then"), "{}", r4.lines[1]);
        assert!(r4.lines[1].contains("fail-count 0"), "{}", r4.lines[1]);
        assert!(r4.lines[1].contains("4 in late copies"), "{}", r4.lines[1]);
        assert!(r4.lines[1].contains("8 gone with their copies"), "{}", r4.lines[1]);
        assert!(r4.lines[2].contains("since frame 20 (anchor join)"), "{}", r4.lines[2]);
        assert!(r4.lines[2].contains("8 words in a cell then"), "{}", r4.lines[2]);
        assert!(r4.lines[2].contains("appeared 4 words"), "{}", r4.lines[2]);
        assert_eq!(
            r4.verdicts,
            vec![(Join::Previous, Verdict::Inconclusive), (Join::Anchor, Verdict::Inconclusive)],
            "a divergence confined to the late copy is no claim on either join"
        );
    }

    /// Step 5: a ledger of no words is no claim. The instrument refuses it in
    /// `verdict`, from the ledger's own `w1` — not from a caller's boolean — so a
    /// run that opens quiet cannot PASS on a join that scored nothing.
    #[test]
    fn a_zero_word_ledger_does_not_pass() {
        let none = Terms { gates_ok: true, ..Default::default() };
        assert_eq!(none.w1, 0);
        assert_eq!(verdict(&none), Verdict::Inconclusive, "no words scored, no claim");
        // And through the wiring: a quiet first look fills an empty map, and the
        // next look's join is over zero words — `closes yes`, nothing in a cell
        // now, every other term clean — and still not a PASS.
        let mut ledgers = Ledgers::new();
        let quiet = Looked { dirty: vec![(0, 16)], ..looked(7, 0, 16) };
        let mut first = ledgers.begin(10, 1);
        first.piece(quiet.clone(), &[card_only(); 4]);
        let r1 = first.end(true);
        assert_eq!((r1.population.in_cell, r1.map_words), (0, 0), "every word is in a pending run");
        let mut second = ledgers.begin(20, 1);
        second.piece(quiet, &[card_only(); 4]);
        let r2 = second.end(true);
        assert!(r2.lines[1].contains("0 words in a cell then"), "{}", r2.lines[1]);
        assert!(r2.lines[1].contains("closes yes"), "{}", r2.lines[1]);
        assert_eq!(
            r2.verdicts,
            vec![(Join::Previous, Verdict::Inconclusive)],
            "a zero-word ledger has nothing to pass on"
        );
    }

    /// S1: the verdict is **printed**, not merely computed. The six pairs of
    /// join × verdict are the exact text a run greps for — the join's word and
    /// the verdict's — and a look's print holds one verdict line per ledger,
    /// beside it, in order: with the gates off it reads `Inconclusive`, with them
    /// on it reads what the ledger says.
    #[test]
    fn the_verdict_line_is_printed_beside_its_ledger() {
        for (join, named) in [(Join::Previous, "previous"), (Join::Anchor, "anchor")] {
            for (verdict, word) in [(Verdict::Pass, "Pass"), (Verdict::Fail, "Fail"), (Verdict::Inconclusive, "Inconclusive")] {
                assert_eq!(verdict_line(join, verdict), format!("up-copy verdict: {word} ({named} join)"));
            }
        }
        // A look's print, in order: the population line, then the ledger and its
        // verdict. No device: the report is the seam the wiring already has.
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        let mut second = ledgers.begin(200, 1);
        second.piece(looked(7, 0, 16), &[card_only(); 4]);
        let gated_off = second.end(false);
        let lines = printed(&gated_off);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].starts_with("up-copy population"), "{}", lines[0]);
        assert!(lines[1].contains("(previous join)"), "{}", lines[1]);
        assert_eq!(lines[2], "up-copy verdict: Inconclusive (previous join)", "the gates are off: it says so");
        assert_eq!(
            lines.iter().filter(|line| line.starts_with("up-copy verdict:")).count(),
            gated_off.verdicts.len(),
            "one verdict a ledger"
        );
        // The same join with the gates asserted: four words still diverged is a
        // FAIL, and the line says that.
        let mut third = ledgers.begin(300, 1);
        third.piece(looked(7, 0, 16), &[card_only(); 4]);
        let gated_on = third.end(true);
        assert_eq!(printed(&gated_on)[2], "up-copy verdict: Fail (previous join)");
    }

    /// Step 4: the `Knowns` `Terms::of` is handed is the one the marks were made
    /// in, and its `lost` count is cumulative for the run. Reset it — or build a
    /// fresh one per look — and a run whose marks were evicted PASSes on a join it
    /// cannot see.
    #[test]
    fn lost_marks_are_never_reset() {
        let mut ledgers = Ledgers::with_cap(200);
        ledgers.sent(&[dirty(7, (0x8000, 0x8000 + (8 << 20)), vec![(0, 8 << 20)])], |_| true);
        ledgers.sent(&[dirty(8, (0x8000, 0x8000 + (8 << 20)), vec![(0, 8 << 20)])], |_| true);
        assert_eq!(ledgers.knowns().lost, 129);
        let mut first = ledgers.begin(100, 2);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.piece(looked(8, 0, 16), &[card_only(); 4]);
        assert!(first.end(true).verdicts.is_empty());
        // Every word leaves its cell for a pending run: no FAIL, no appeared, no
        // vanish, no late cell. The lost marks are the only term left, and they
        // are still there after the second look.
        let quiet = Looked { dirty: vec![(0, 16)], ..looked(7, 0, 16) };
        let mut second = ledgers.begin(200, 2);
        second.piece(quiet.clone(), &[card_only(); 4]);
        second.piece(Looked { id: 8, ..quiet }, &[card_only(); 4]);
        let r2 = second.end(true);
        assert!(r2.lines[1].contains("fail-count 0"), "{}", r2.lines[1]);
        assert!(r2.lines[1].contains("closes yes"), "{}", r2.lines[1]);
        assert_eq!(
            r2.verdicts,
            vec![(Join::Previous, Verdict::Inconclusive)],
            "the marks were evicted: the repairs this join cannot see are its own fault"
        );
        assert_eq!(ledgers.knowns().lost, 129, "cumulative across looks, never reset");
    }

    // ---- the cells and the spans (t017 cells): print-only attribution ----
    //
    // §4.4's nine cells at the look being scored — the cell a FAIL-set word
    // stands in **now** with the send of **this join's** interval — the same nine
    // for `appeared` (the cell and send a word arrived in), and the top of the
    // failing spans. **None of it decides anything**: a fate, a gate, a verdict
    // and the ledger's own line are what they were, and these two lines are
    // printed beside them (design §4.4/§10, run107 §4 row 3).
    //
    // The seam names here are the production round's contract:
    //
    // - `Cells9`: the nine buckets, `add` / `at` / `total` / `row` / `column` /
    //   `minus` (`(difference, under-counted)`, bucket by bucket). `Copy +
    //   Default + PartialEq + Debug` — three fixtures pass one matrix twice, and
    //   `JoinTally` derives `Clone + Debug`, so its fields must too.
    // - `JoinTally::at(Option<u64>, u32, SentHow, SentHow)`: the piece about to be
    //   asked about — its copy's start in title memory when the look declared one,
    //   its piece index (a span's address is that piece's own first word on the
    //   title's grid, `piece_at`, never `start + piece·64 KiB`), **this look's**
    //   send attribute (the map's axis) and **this join's** epoch (the look epoch
    //   for previous→current, the anchor epoch for anchor→confirm). `fails()` and
    //   `kept_now()` are the two matrices the tally counts as it walks:
    //   `fails` is the FAIL set (`persisted + moved`, no late word — the ledger's
    //   `fail_count`) bucketed by the cell it stands in now and the join's send;
    //   `kept_now` is the persisted + moved words bucketed by this look's
    //   `(cell, sent)` — the map's own axis — so `now - kept_now` is `appeared`
    //   per bucket.
    // - `LookMap::cells()`: the map's own words by `(cell, sent)` — the look's
    //   in-cell words, and `appeared`'s subtrahend.
    // - `Cells { ledger, fails, now, kept_now, late_excluded }`: `appeared()`,
    //   `refusal()` (`Some("fails")` / `Some("appeared")` /
    //   `Some("appeared under-count")`) and `line()`.
    // - `Look::origin(id, start)`: where a copy starts in title memory, so a
    //   span's address is absolute. A word with no declared origin is **counted**
    //   (`SpanTop::unplaced()`), never given an address.
    // - `TOP_SPANS`, `SpanTop`, `SpanRow`, `spans_line`, `printed_cells`, and
    //   `LookReport::{cells, spans}`: one line per ledger each, in join order.

    /// One word of an older map at a chosen cell and send attribute.
    fn celled(id: u64, piece: u32, word: u32, cell: Cell, sent: SentHow) -> Before {
        Before { id, piece, word, cell, sent, take: 41, late: false }
    }

    /// One look's join, driven through the seam the wiring uses: every word of
    /// the map met once, at the piece the tally was told about. `in_cell` is the
    /// map's own length, which is what `appeared` is subtracted from.
    ///
    /// The send attribute handed to `at` is the word's own: this helper stands for
    /// the one-look identity case, where the interval that just closed carried the
    /// same sends the map recorded then (`Look::piece` reads both epochs; a test
    /// that needs them apart drives [`Ledgers`] itself — see
    /// `fails_send_axis_is_the_joins_interval`).
    fn counted(map: &LookMap, at: Option<u64>, now: impl Fn(&Before) -> Now) -> (Ledger, JoinTally) {
        let mut tally = JoinTally::new(Join::Previous, map);
        for b in map.iter() {
            tally.at(at, b.piece, b.sent, b.sent);
            tally.word(&b, now(&b));
        }
        let l = tally.finish(stamp(map.frame, map.len()), LookFacts { in_cell: map.len(), ..Default::default() });
        (l, tally)
    }

    /// The arithmetic is the test's first assertion: the nine buckets of the
    /// FAIL set sum to the ledger's own `fail_count`, the nine of `appeared` to
    /// its own `appeared`, and each matrix's rows and columns to its total. A
    /// fixture with words in three cells, three send attributes, a moved word,
    /// a vanished word and two that appear is what makes the sums mean
    /// something: a bucket dropped, doubled or swapped cannot close.
    #[test]
    fn cells_matrix_closes_to_the_ledgers_own_sets() {
        // Three copies, one a cell, one send attribute each: the older look's
        // map is twelve words in three of the nine.
        let mut ledgers = Ledgers::new();
        ledgers.sent(&[dirty(7, (0, 16), vec![(0, 16)]), dirty(8, (0, 16), vec![(0, 8)])], |_| true);
        let mut first = ledgers.begin(100, 3);
        first.origin(7, 0x1_0000_0000);
        first.origin(8, 0x1_0001_0000);
        first.origin(9, 0x1_0002_0000);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.piece(looked(8, 0, 16), &[sample(1, 0, 1); 4]);
        first.piece(looked(9, 0, 16), &[sample(1, 0, 2); 4]);
        let r1 = first.end(true);
        assert!(r1.cells.is_empty(), "no join, no cells matrix: {:?}", r1.cells);
        assert!(r1.spans.is_empty(), "and no spans: {:?}", r1.spans);

        // The next look: 7's four persist in CARD-ONLY and 8's in CPU-ONLY, 9's
        // four vanish, and copy 10's two arrive in a cell — the appeared side.
        // Copy 7 is sent again, but only half the piece, and 8 is not sent at
        // all, so the two axes differ: the fails matrix is the cell the word
        // stands in **now** with the send of the interval that just closed
        // (§4.4's `sent` "for this join"), not the attributes the older look
        // recorded.
        ledgers.sent(&[dirty(7, (0, 16), vec![(0, 8)])], |_| true);
        let mut second = ledgers.begin(200, 4 + ANCHOR_JUMP);
        for id in [7u64, 8, 9, 10] {
            second.origin(id, 0x1_0000_0000 + (id - 7) * 0x1_0000);
        }
        second.piece(looked(7, 0, 16), &[card_only(); 4]);
        second.piece(looked(8, 0, 16), &[sample(1, 0, 1); 4]);
        second.piece(looked(9, 0, 16), &[alike(); 4]);
        second.piece(looked(10, 0, 16), &[card_only(); 2]);
        let r2 = second.end(true);
        assert_eq!(r2.cells.len(), 1, "one ledger, one cells line: {:?}", r2.cells);
        assert_eq!(r2.spans.len(), 1, "one ledger, one spans line: {:?}", r2.spans);
        let line = &r2.cells[0];
        // The FAIL set: eight words, bucketed by the cell they are in now and the
        // send this interval carried — 7's four CARD-ONLY after a send that
        // covered half the piece (sent-part, and *not* the sent-whole the older
        // look recorded), 8's four CPU-ONLY with no send (never-sent), nothing
        // in NEITHER.
        assert!(line.contains("fails CARD-ONLY 0/4/0, CPU-ONLY 0/0/4, NEITHER 0/0/0"), "{line}");
        assert!(line.contains("rows 4/4/0"), "{line}");
        assert!(line.contains("columns 0/4/4"), "{line}");
        assert!(line.contains("total 8 = fail-count 8"), "{line}");
        // `appeared`: two words, and they are bucketed by the cell and send
        // attribute they are in **now** — CARD-ONLY, never sent.
        assert!(line.contains("appeared CARD-ONLY 0/0/2, CPU-ONLY 0/0/0, NEITHER 0/0/0"), "{line}");
        assert!(line.contains("total 2 = appeared 2"), "{line}");
        assert!(line.contains("late excluded 0"), "{line}");
        assert!(line.contains("closes yes"), "{line}");
        // The matrix is a partition of the FAIL set, so its total is the
        // ledger's own number on any fixture: the identity is checked, not
        // asserted.
        let mut spanned = Cells9::default();
        spanned.add(Cell::CardOnly, SentHow::Part, 4);
        spanned.add(Cell::CpuOnly, SentHow::Never, 4);
        assert_eq!(spanned.total(), 8, "the same nine, summed by hand");
        assert_eq!(spanned.row(Cell::CardOnly), 4);
        assert_eq!(spanned.column(SentHow::Part), 4);
    }

    /// A word is counted in exactly one of the nine, and its fate only decides
    /// **which side** of the join it is counted on: on the FAIL side a word goes
    /// to the bucket of the cell it stands in **now** and the send of the join's
    /// own interval, and a late copy's word to neither side — it is named beside
    /// it.
    #[test]
    fn a_failing_word_lands_in_exactly_its_nine_bucket() {
        let cells = [Cell::CardOnly, Cell::CpuOnly, Cell::Neither];
        let sents = [SentHow::Whole, SentHow::Part, SentHow::Never];
        let mut words = Vec::new();
        for (c, &cell) in cells.iter().enumerate() {
            for (s, &sent) in sents.iter().enumerate() {
                words.push(celled(7, (c * 3 + s) as u32, 0, cell, sent));
            }
        }
        let map = map_of(100, words);
        let (l, tally) = counted(&map, Some(0x1_0000_0000), |b| now_at(Standing::In(b.cell), 41));
        assert_eq!(l.fail_count(), 9, "nine words in a cell then and still");
        // Swap two of these buckets in the bump and two of the nine fail, each
        // naming its own cell and send attribute.
        for &cell in &cells {
            for &sent in &sents {
                assert_eq!(tally.fails().at(cell, sent), 1, "one word in {}/{}", cell.name(), sent.name());
            }
            assert_eq!(tally.fails().row(cell), 3, "{}'s row", cell.name());
        }
        for &sent in &sents {
            assert_eq!(tally.fails().column(sent), 3, "{}'s column", sent.name());
        }
        assert_eq!(tally.fails().total(), 9, "one word a bucket, nine in all");

        // A word that changes cell: `moved`, and filed under the cell it stands
        // in now, with the send it carries in this interval (the older look's
        // cell and send are in the map, and are not what §10 reads).
        let map = map_of(100, vec![celled(7, 0, 0, Cell::CardOnly, SentHow::Part)]);
        let (l, tally) = counted(&map, Some(0x1_0000_0000), |_| now_at(Standing::In(Cell::CpuOnly), 41));
        assert_eq!(l.fates[Fate::Moved as usize], 1);
        assert_eq!(tally.fails().at(Cell::CpuOnly, SentHow::Part), 1, "the cell it is in now");
        assert_eq!(tally.fails().at(Cell::CardOnly, SentHow::Part), 0, "not the one it came from");
        assert_eq!(tally.fails().total(), 1);

        // A late copy's word that persists: in the ledger's persisted count, out
        // of the FAIL set (§10 excludes it), and printed as excluded.
        let map = map_of(100, vec![Before { late: true, ..celled(7, 0, 0, Cell::CpuOnly, SentHow::Never) }]);
        let (l, tally) = counted(&map, Some(0x1_0000_0000), |_| now_at(Standing::In(Cell::CpuOnly), 41));
        assert_eq!((l.persisted_late, l.fail_count()), (1, 0));
        assert_eq!(tally.fails().total(), 0, "a late word is not the FAIL set's");
        let now = tally.kept_now();
        let cells = Cells { ledger: &l, fails: tally.fails(), now, kept_now: now, late_excluded: l.persisted_late + l.moved_late };
        assert_eq!(cells.refusal(), None, "{:?}", cells.refusal());
        assert!(cells.line().contains("late excluded 1"), "{}", cells.line());
        assert!(cells.line().contains("total 0 = fail-count 0"), "{}", cells.line());
    }

    /// Every one of the nine prints, zeros included, under the design's names —
    /// `CARD-ONLY`/`CPU-ONLY`/`NEITHER` by `sent-whole`/`sent-part`/`never-sent`
    /// — with the row and column sums and the total of each matrix. A quiet
    /// ledger has nine buckets on each side and closes on zero.
    #[test]
    fn nine_buckets_print_even_when_empty() {
        let map = map_of(100, Vec::new());
        let l = ledger(Join::Anchor, &map, stamp(100, 0), |_| now_at(Standing::Same, 1), LookFacts::default());
        let empty = Cells9::default();
        let cells = Cells { ledger: &l, fails: empty, now: empty, kept_now: empty, late_excluded: 0 };
        for cell in [Cell::CardOnly, Cell::CpuOnly, Cell::Neither] {
            for sent in [SentHow::Whole, SentHow::Part, SentHow::Never] {
                assert_eq!(cells.fails.at(cell, sent), 0, "{}/{}", cell.name(), sent.name());
                assert_eq!(cells.appeared().0.at(cell, sent), 0, "appeared {}/{}", cell.name(), sent.name());
            }
        }
        assert_eq!((cells.fails.total(), cells.appeared().0.total()), (0, 0));
        assert_eq!(cells.refusal(), None);
        let line = cells.line();
        assert!(
            line.starts_with("up-copy cells at rest, since frame 100 (anchor join; cell at this look, send since frame 100): "),
            "{line}"
        );
        assert!(line.contains("fails CARD-ONLY 0/0/0, CPU-ONLY 0/0/0, NEITHER 0/0/0"), "{line}");
        assert!(line.contains("appeared CARD-ONLY 0/0/0, CPU-ONLY 0/0/0, NEITHER 0/0/0"), "{line}");
        assert_eq!(
            line.matches("of sent-whole/sent-part/never-sent").count(),
            2,
            "the nine of each side carry the design's send labels: {line}"
        );
        assert_eq!(line.matches("rows 0/0/0").count(), 2, "{line}");
        assert_eq!(line.matches("columns 0/0/0").count(), 2, "{line}");
        assert!(line.contains("total 0 = fail-count 0"), "{line}");
        assert!(line.contains("total 0 = appeared 0"), "{line}");
        assert!(line.contains("late excluded 0"), "{line}");
        assert!(line.ends_with("closes yes"), "{line}");
    }

    /// The span line is the top of the failing words, bounded and deterministic:
    /// at most `TOP_SPANS` rows, longest first, ties by address ascending, so two
    /// consecutive looks can be compared for identity by address. An address gap
    /// — a word that stops failing — starts a new span, and a word whose copy's
    /// origin the look never declared is counted, never address
    /// `0x0`.
    #[test]
    fn span_line_is_sorted_capped_and_broken_by_a_gap() {
        const START: u64 = 0x1_0000_0000;
        assert_eq!(TOP_SPANS, 8, "a named constant, small enough that a run reads");
        // Ten spans, one a piece, lengths 10, 10, 9 … 2: the two longest share
        // their length, so the tie is decided by address.
        let lens = [10u32, 10, 9, 8, 7, 6, 5, 4, 3, 2];
        let mut words = Vec::new();
        for (piece, k) in lens.iter().enumerate() {
            for word in 0..*k {
                words.push(celled(7, piece as u32, word, Cell::CardOnly, SentHow::Never));
            }
        }
        let map = map_of(100, words);
        let (l, tally) = counted(&map, Some(START), |_| now_at(Standing::In(Cell::CardOnly), 41));
        assert_eq!(l.fail_count(), 64, "10 + 10 + 9 + … + 2");
        let spans = tally.spans();
        assert_eq!(spans.found(), 10, "ten spans of failing words");
        assert_eq!(spans.unplaced(), 0, "every copy's origin was declared");
        let rows = spans.rows();
        assert_eq!(rows.len(), TOP_SPANS, "N+2 spans print N");
        assert_eq!(rows.iter().map(|r| r.words).collect::<Vec<_>>(), vec![10, 10, 9, 8, 7, 6, 5, 4]);
        assert_eq!(rows[0].at, START, "the longer of the two tens is the lower address's");
        assert_eq!(rows[1].at, START + PIECE as u64);
        assert!(rows.iter().all(|r| r.pieces == 1 && r.bytes == r.words * 4 && r.start == START), "{rows:?}");
        assert_eq!((rows[0].cell, rows[0].sent), (Cell::CardOnly, SentHow::Never));
        let line = spans_line(&l, spans);
        assert!(line.contains("8 of 10 spans"), "{line}");
        assert!(line.contains("0x100000000+40B 10w 1pc CARD-ONLY/never-sent copy 0x100000000"), "{line}");
        let at = |piece: u64| line.find(&format!("0x{:x}+", START + piece * PIECE as u64)).expect("an address in the line");
        assert!(at(0) < at(1) && at(1) < at(2) && at(2) < at(7), "longest first: {line}");
        assert!(!line.contains(&format!("0x{:x}+", START + 8 * PIECE as u64)), "the ninth span is out: {line}");
        assert!(!line.contains(&format!("0x{:x}+", START + 9 * PIECE as u64)), "the tenth span is out: {line}");

        // The words at 0 and 4 fail, the one at 8 does not, and 12 and 16 fail:
        // two spans of two, not one of four, and not four of one.
        let mut top = SpanTop::new();
        for offset in [0u64, 4, 12, 16] {
            top.word(START + offset, START, Cell::CardOnly, SentHow::Never);
        }
        let rows = top.rows();
        assert_eq!(rows.len(), 2, "the gap starts a second span: {rows:?}");
        assert_eq!((rows[0].at, rows[0].words), (START, 2));
        assert_eq!((rows[1].at, rows[1].words), (START + 12, 2));
        assert_eq!(top.found(), 2);

        // A copy that does not begin on a 64 KiB boundary: its piece 1 begins at
        // the title's own 64 KiB line, not at `start + PIECE` (`piece_at`: piece 0
        // is clipped at the copy's start), and the piece count follows the
        // addresses. Eight words of piece 1 of a copy at 0x1_0000_1234.
        const SKEWED: u64 = 0x1_0000_1234;
        let words: Vec<Before> = (0..8u32).map(|w| celled(7, 1, w, Cell::CardOnly, SentHow::Never)).collect();
        let map = map_of(100, words);
        let (l, tally) = counted(&map, Some(SKEWED), |_| now_at(Standing::In(Cell::CardOnly), 41));
        assert_eq!(l.fail_count(), 8);
        let row = tally.spans().rows()[0];
        assert_eq!(row.at, 0x1_0001_0000, "piece 1 begins at the title's 64 KiB line, not at start + PIECE");
        assert_eq!((row.words, row.pieces, row.start), (8, 1, SKEWED));
        let line = spans_line(&l, tally.spans());
        assert!(line.contains("0x100010000+32B 8w 1pc CARD-ONLY/never-sent copy 0x100001234"), "{line}");

        // A copy whose origin the look never declared: no address is invented.
        let mut lost = SpanTop::new();
        lost.unplace();
        assert!(lost.rows().is_empty());
        assert_eq!((lost.found(), lost.unplaced()), (0, 1));
    }

    /// A matrix that does not close to its ledger is an instrument fault and it
    /// says so: `MISMATCH`, the two numbers it was asked to reconcile, and the
    /// name of the matrix that refused — never a total that reads like a
    /// closing one.
    #[test]
    fn a_cells_line_that_does_not_close_prints_mismatch_and_refuses() {
        let map = map_of(100, (0..3).map(|i| celled(7, i, 0, Cell::CardOnly, SentHow::Never)));
        let l = ledger(
            Join::Previous,
            &map,
            stamp(100, 3),
            |_| now_at(Standing::In(Cell::CardOnly), 41),
            LookFacts { in_cell: 3, ..Default::default() },
        );
        assert_eq!(l.fail_count(), 3);
        let mut kept = Cells9::default();
        kept.add(Cell::CardOnly, SentHow::Never, 3);

        // The FAIL matrix short by one.
        let mut fails = Cells9::default();
        fails.add(Cell::CardOnly, SentHow::Never, 2);
        let cells = Cells { ledger: &l, fails, now: kept, kept_now: kept, late_excluded: 0 };
        assert_eq!(cells.refusal(), Some("fails"));
        let line = cells.line();
        assert!(line.contains("MISMATCH"), "{line}");
        assert!(line.contains("total MISMATCH (matrix 2, fail-count 3)"), "{line}");
        assert!(!line.contains("total 2 ="), "no total claims to close: {line}");
        assert!(line.contains("refuses: fails"), "{line}");
        assert!(!line.contains("closes yes"), "{line}");

        // `appeared` short by two: the map has five words in a cell, three of
        // them were in one then.
        let mut now = Cells9::default();
        now.add(Cell::CardOnly, SentHow::Never, 5);
        let cells = Cells { ledger: &l, fails: kept, now, kept_now: kept, late_excluded: 0 };
        assert_eq!(cells.refusal(), Some("appeared"), "{:?}", cells.refusal());
        assert!(cells.line().contains("total MISMATCH (matrix 2, appeared 0)"), "{}", cells.line());
        assert!(cells.line().contains("refuses: appeared"), "{}", cells.line());

        // An under-count — more kept words than the map holds — is the same
        // refusal and a different name: the subtraction would have been invented.
        let mut more = Cells9::default();
        more.add(Cell::CardOnly, SentHow::Never, 4);
        let cells = Cells { ledger: &l, fails: kept, now: kept, kept_now: more, late_excluded: 0 };
        assert_eq!(cells.refusal(), Some("appeared under-count"), "{:?}", cells.refusal());
        assert!(cells.line().contains("refuses: appeared under-count"), "{}", cells.line());
        // Even when the two totals would *coincide*: three words in the map and
        // four kept leaves `appeared` at 0 on both sides, and a `total 0 = …`
        // there would read like a closing equation beside a refusal.
        let mut three = Cells9::default();
        three.add(Cell::CardOnly, SentHow::Never, 3);
        let cells = Cells { ledger: &l, fails: three, now: three, kept_now: more, late_excluded: 0 };
        assert_eq!(cells.refusal(), Some("appeared under-count"), "{:?}", cells.refusal());
        let line = cells.line();
        assert!(line.contains("total MISMATCH (matrix 0, appeared 0)"), "{line}");
        assert!(!line.contains("total 0 = appeared 0"), "no equation where it refuses: {line}");
        assert!(!line.contains("closes yes"), "{line}");
    }

    /// The attribution is printed **beside** the ledger, never in its place: one
    /// cells line and one spans line a ledger, between its line and its verdict,
    /// and the print without them is the print that was there before — the same
    /// lines, the same fates, the same verdict.
    #[test]
    fn cells_lines_sit_beside_their_ledgers_and_change_no_fate() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        let mut second = ledgers.begin(200, 1);
        second.origin(7, 0x1_0000_0000);
        second.piece(looked(7, 0, 16), &[card_only(); 4]);
        let r2 = second.end(true);
        let lines = printed_cells(&r2);
        assert_eq!(lines.len(), 5, "population, ledger, cells, spans, verdict: {lines:?}");
        assert!(lines[0].starts_with("up-copy population"), "{}", lines[0]);
        assert!(lines[1].contains("(previous join)"), "{}", lines[1]);
        assert!(lines[2].starts_with("up-copy cells at rest, since frame 100 (previous join; cell at this look, send since frame 100): "), "{}", lines[2]);
        assert!(lines[3].starts_with("up-copy spans at rest, since frame 100 (previous join): "), "{}", lines[3]);
        // The spans line is the production wiring's, not the tally seam's: four
        // failing words on a copy whose origin was declared get one span at the
        // declared address, and **no** word is left unplaced. Drop either
        // `look.origin(...)` call and this reads `0 of 0 spans … 4 failing words
        // without an origin` — a line that still closes and still counts, which is
        // why the content is asserted and not only the prefix.
        assert!(lines[3].contains("1 of 1 spans of failing words"), "{}", lines[3]);
        assert!(lines[3].contains("0 failing words without an origin"), "{}", lines[3]);
        assert!(lines[3].contains("0x100000000+16B 4w 1pc CARD-ONLY/never-sent copy 0x100000000"), "{}", lines[3]);
        assert_eq!(lines[4], "up-copy verdict: Fail (previous join)");
        // The ledger's line, its fates and its verdict are untouched.
        assert!(!r2.lines[1].contains("up-copy cells") && !r2.lines[1].contains("up-copy spans"));
        assert!(r2.lines[1].contains("4 persisted (0 in late copies)"), "{}", r2.lines[1]);
        assert!(r2.lines[1].contains("fail-count 4"), "{}", r2.lines[1]);
        assert_eq!(r2.verdicts, vec![(Join::Previous, Verdict::Fail)]);
        // And `printed` is the whole of `printed_cells` minus the attribution —
        // the old print path, line for line.
        let plain: Vec<String> = lines
            .iter()
            .filter(|line| !line.starts_with("up-copy cells") && !line.starts_with("up-copy spans"))
            .cloned()
            .collect();
        assert_eq!(plain, printed(&r2));
        assert_eq!(printed(&r2).len(), 3, "{:?}", printed(&r2));
        // Two joins, two of each: the anchor's lines follow its ledger's.
        // The look at 300 copies beyond the last is the anchor, and the one after
        // it answers both joins (§5.1).
        let mut third = ledgers.begin(300, 1 + ANCHOR_JUMP);
        third.origin(7, 0x1_0000_0000);
        third.piece(looked(7, 0, 16), &[card_only(); 4]);
        assert!(third.anchor(), "the burst is the anchor");
        let r3 = third.end(true);
        assert_eq!(printed_cells(&r3).len(), 5, "the anchor look has one join: {:?}", printed_cells(&r3));
        let mut fourth = ledgers.begin(400, 1 + ANCHOR_JUMP);
        fourth.origin(7, 0x1_0000_0000);
        fourth.piece(looked(7, 0, 16), &[card_only(); 4]);
        let r4 = fourth.end(true);
        let lines = printed_cells(&r4);
        assert_eq!(lines.len(), 9, "two ledgers, two cells lines, two spans lines: {lines:?}");
        assert_eq!(lines.iter().filter(|line| line.starts_with("up-copy cells")).count(), 2);
        assert_eq!(lines.iter().filter(|line| line.starts_with("up-copy spans")).count(), 2);
        assert!(lines[1].starts_with("up-copy ledger at rest, since frame 300 (previous join): "), "{}", lines[1]);
        assert!(lines[2].starts_with("up-copy cells at rest, since frame 300 (previous join; cell at this look, send since frame 300): "), "{}", lines[2]);
        assert!(lines[5].starts_with("up-copy ledger at rest, since frame 300 (anchor join): "), "{}", lines[5]);
        assert!(lines[6].starts_with("up-copy cells at rest, since frame 300 (anchor join; cell at this look, send since frame 300): "), "{}", lines[6]);
        assert_eq!(lines[4], "up-copy verdict: Fail (previous join)");
        assert_eq!(lines[8], "up-copy verdict: Fail (anchor join)");
    }

    /// The FAIL matrix's send axis is **the join's own interval**, not the one the
    /// older look recorded: §4.4's `sent` "for this join", which is the axis §10's
    /// `sent-part` (a send that did not cover the whole piece — dig-H2) and
    /// `never-sent` ("no send to refuse" — not H1/H2) are read on. Drive it through
    /// [`Ledgers`], because only the look seam knows the two epochs apart.
    #[test]
    fn fails_send_axis_is_the_joins_interval() {
        // A send in the interval that just closed, across half the piece: the
        // older look's map recorded `never-sent`, and the line must not say so.
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        ledgers.sent(&[dirty(7, (0, 16), vec![(0, 8)])], |_| true);
        let mut second = ledgers.begin(200, 1);
        second.origin(7, 0x1_0000_0000);
        second.piece(looked(7, 0, 16), &[card_only(); 4]);
        let r = second.end(true);
        let line = &r.cells[0];
        assert!(line.contains("fails CARD-ONLY 0/4/0"), "the interval's send, half the piece: {line}");
        assert!(!line.contains("fails CARD-ONLY 0/0/4"), "not the older look's never-sent: {line}");
        assert!(line.contains("total 4 = fail-count 4"), "{line}");
        assert!(line.contains("closes yes"), "{line}");

        // The reverse: sent whole *before* the older look and nothing in the
        // interval since — `never-sent`, though the older map says whole.
        let mut ledgers = Ledgers::new();
        ledgers.sent(&[dirty(7, (0, 16), vec![(0, 16)])], |_| true);
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        let mut second = ledgers.begin(200, 1);
        second.origin(7, 0x1_0000_0000);
        second.piece(looked(7, 0, 16), &[card_only(); 4]);
        let r = second.end(true);
        let line = &r.cells[0];
        assert!(line.contains("fails CARD-ONLY 0/0/4"), "no send in this interval: {line}");
        assert!(!line.contains("fails CARD-ONLY 4/0/0"), "not the older look's sent-whole: {line}");
        assert!(line.contains("total 4 = fail-count 4"), "{line}");
    }

    /// The anchor→confirm send axis: the anchor epoch is the only place it
    /// differs from the look epoch, and the FAIL matrix must file by it. A send
    /// after the anchor and before the first accept look is in both epochs
    /// there; that look's end clears only the look's, so the second accept look
    /// has `never-sent` in its own interval and `sent-part` in the anchor's.
    /// The two ledgers beside the same words must print `0/0/4` and `0/4/0` —
    /// the assertion a swap of the two epochs, or a FAIL set filed by
    /// `kept_now`'s epoch, dies on.
    #[test]
    fn anchor_join_send_axis_is_the_anchor_epoch() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.origin(7, 0x1_0000_0000);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        // The burst: the anchor map is this look's, taken at frame 200.
        let mut burst = ledgers.begin(200, 1 + ANCHOR_JUMP);
        assert!(burst.anchor(), "the first look past the jump is the anchor");
        burst.origin(7, 0x1_0000_0000);
        burst.piece(looked(7, 0, 16), &[card_only(); 4]);
        burst.end(true);
        // A send after the anchor, half the piece: `sent-part` in the anchor
        // epoch from here to the end of the run.
        ledgers.sent(&[dirty(7, (0, 16), vec![(0, 8)])], |_| true);
        // The first accept look sees the send in both epochs.
        let mut accept = ledgers.begin(300, 1 + ANCHOR_JUMP);
        accept.origin(7, 0x1_0000_0000);
        accept.piece(looked(7, 0, 16), &[card_only(); 4]);
        let r1 = accept.end(true);
        assert_eq!(r1.cells.len(), 2, "both joins answer after the anchor: {:?}", r1.cells);
        assert!(r1.cells[1].contains("fails CARD-ONLY 0/4/0"), "the anchor epoch's send: {}", r1.cells[1]);
        // Its end clears only the look epoch: the second accept look has no send
        // in its own interval, and the anchor's is still there.
        let mut confirm = ledgers.begin(400, 1 + ANCHOR_JUMP);
        confirm.origin(7, 0x1_0000_0000);
        confirm.piece(looked(7, 0, 16), &[card_only(); 4]);
        let r2 = confirm.end(true);
        assert_eq!(r2.cells.len(), 2, "both joins answer: {:?}", r2.cells);
        assert!(
            r2.cells[0].starts_with(
                "up-copy cells at rest, since frame 300 (previous join; cell at this look, send since frame 300): "
            ),
            "{}",
            r2.cells[0]
        );
        assert!(
            r2.cells[1].starts_with(
                "up-copy cells at rest, since frame 200 (anchor join; cell at this look, send since frame 200): "
            ),
            "{}",
            r2.cells[1]
        );
        assert!(r2.cells[0].contains("fails CARD-ONLY 0/0/4"), "no send in the previous join's interval: {}", r2.cells[0]);
        assert!(r2.cells[1].contains("fails CARD-ONLY 0/4/0"), "the anchor epoch still holds the send: {}", r2.cells[1]);
        assert!(!r2.cells[1].contains("fails CARD-ONLY 0/0/4"), "not the look epoch's never-sent: {}", r2.cells[1]);
        for line in &r2.cells {
            assert!(line.contains("closes yes"), "both matrices close on the same words: {line}");
        }
    }

    /// The span's grid at the two places the address arithmetic is easiest to
    /// get wrong: piece 0 of a copy that does not begin on a 64 KiB line (the
    /// clip at the copy's start — the shape of every unaligned single-piece
    /// copy), and a span that crosses the line into the next piece (the count on
    /// absolute addresses, not on the copy's own start).
    #[test]
    fn span_grid_clips_the_first_piece_and_counts_a_crossing() {
        const SKEWED: u64 = 0x1_0000_1234;
        // Piece 0 of a copy at SKEWED: the piece starts at the copy, not at the
        // 64 KiB line below it (`0x1_0000_0000`).
        let head = map_of(100, (0..4u32).map(|w| celled(7, 0, w, Cell::CardOnly, SentHow::Never)));
        let (l, tally) = counted(&head, Some(SKEWED), |_| now_at(Standing::In(Cell::CardOnly), 41));
        let row = tally.spans().rows()[0];
        assert_eq!(
            (row.at, row.bytes, row.words, row.pieces),
            (SKEWED, 16, 4, 1),
            "piece 0 is clipped at the copy's start: {row:?}"
        );
        let line = spans_line(&l, tally.spans());
        assert!(line.contains("0x100001234+16B 4w 1pc CARD-ONLY/never-sent copy 0x100001234"), "{line}");

        // The last word of piece 0 (SKEWED + 0xEDC8 = 0x1_0000_FFFC) and the
        // first word of piece 1 (0x1_0001_0000) are contiguous across the line:
        // one span of two words, and two pieces when the count is on the
        // absolute addresses.
        let cross = map_of(
            100,
            [
                celled(7, 0, 0xEDC8 / 4, Cell::CardOnly, SentHow::Never),
                celled(7, 1, 0, Cell::CardOnly, SentHow::Never),
            ],
        );
        let (l, tally) = counted(&cross, Some(SKEWED), |_| now_at(Standing::In(Cell::CardOnly), 41));
        assert_eq!(l.fail_count(), 2);
        assert_eq!(tally.spans().found(), 1, "the two words are one span: {:?}", tally.spans().rows());
        let row = tally.spans().rows()[0];
        assert_eq!(
            (row.at, row.bytes, row.words, row.pieces),
            (0x1_0000_FFFC, 8, 2, 2),
            "a span across the line is two pieces: {row:?}"
        );
        let line = spans_line(&l, tally.spans());
        assert!(line.contains("0x10000fffc+8B 2w 2pc CARD-ONLY/never-sent copy 0x100001234"), "{line}");
    }

    /// The **start** of the anchor epoch: a send made before the anchor is not
    /// evidence for the anchor join (§4.5), however long the run goes on. The
    /// look epoch has no say here — a send that old is `never-sent` for both
    /// joins at the first look past the anchor — so what the assertion pins is
    /// the one call that makes the epoch start there, `Knowns::clear_anchor` in
    /// [`Look::end`]. Delete it and the anchor line prints the pre-anchor send
    /// (`fails CARD-ONLY 4/0/0`) where `0/0/4` is required, while both totals
    /// still close: only the token says so.
    #[test]
    fn anchor_join_send_axis_starts_at_the_anchor() {
        // A send before the first look, of the whole piece: in the look epoch at
        // frame 100, and — if the anchor's epoch were never started — in the
        // anchor's from frame 200.
        let mut ledgers = Ledgers::new();
        ledgers.sent(&[dirty(7, (0, 16), vec![(0, 16)])], |_| true);
        let mut first = ledgers.begin(100, 1);
        first.origin(7, 0x1_0000_0000);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        // The burst: the anchor map is this look's, and its end is where the
        // anchor epoch starts (§4.5).
        let mut burst = ledgers.begin(200, 1 + ANCHOR_JUMP);
        assert!(burst.anchor(), "the first look past the jump is the anchor");
        burst.origin(7, 0x1_0000_0000);
        burst.piece(looked(7, 0, 16), &[card_only(); 4]);
        burst.end(true);
        // The first look past the anchor answers both joins over the same four
        // words, and neither may read the send that pre-dates it.
        let mut accept = ledgers.begin(300, 1 + ANCHOR_JUMP);
        accept.origin(7, 0x1_0000_0000);
        accept.piece(looked(7, 0, 16), &[card_only(); 4]);
        let r = accept.end(true);
        assert_eq!(r.cells.len(), 2, "both joins answer: {:?}", r.cells);
        assert!(
            r.cells[0].starts_with(
                "up-copy cells at rest, since frame 200 (previous join; cell at this look, send since frame 200): "
            ),
            "{}",
            r.cells[0]
        );
        assert!(
            r.cells[1].starts_with(
                "up-copy cells at rest, since frame 200 (anchor join; cell at this look, send since frame 200): "
            ),
            "{}",
            r.cells[1]
        );
        assert!(r.cells[0].contains("fails CARD-ONLY 0/0/4"), "no send in the previous join's interval: {}", r.cells[0]);
        // The assertion the missing `clear_anchor` dies on: a whole send before
        // the anchor is not evidence for it, so the anchor line reads
        // `never-sent` like the previous one — not the `4/0/0` it would inherit.
        assert!(r.cells[1].contains("fails CARD-ONLY 0/0/4"), "a send before the anchor is not the anchor's: {}", r.cells[1]);
        assert!(!r.cells[1].contains("fails CARD-ONLY 4/0/0"), "not the send that pre-dates the anchor: {}", r.cells[1]);
        for line in &r.cells {
            assert!(line.contains("closes yes"), "both matrices close on the same words: {line}");
        }
    }

    // ---- the anchor claim (t017 anchor claim): the claim follows the burst ----
    //
    // A burst is **detected** in `Look::begin` — the first look whose copies
    // exceed the look before it by `ANCHOR_JUMP` — and **claimed** at a look's
    // end, where `Knowns::clear_anchor` starts the anchor epoch, `anchor_ids`
    // fixes the late bound and `Ledgers::anchor` keeps the map every
    // `(anchor join)` ledger scores. Run107 (5ca9e567) put the jump at frame
    // 990, the population 1 -> 102 copies, and that look printed `0 words in a
    // cell of 267273327 read`; the divergence first shows at frame 1020,
    // 12,689,121 words. Claimed at the jump, the anchor map held no in-cell word
    // at all, so every `(anchor join)` ledger read `w1 = 0`, `verdict()` refused
    // it (§10's "a ledger of no words is no claim"), and the judged join was
    // Inconclusive for the whole run while the previous join carried a clean
    // seven-look Fail.
    //
    // The rule these six pin: the claim is made at the end of the first look
    // **after** the burst whose in-cell count is nonzero — and at the burst
    // itself when that look already has cells, which is today's shape — and it
    // is made once. A run whose every look after the burst is empty claims no
    // anchor, and its anchor join is absent: INCONCLUSIVE is the honest outcome.

    /// One look of a run whose divergence has not started: four words read and
    /// none of them in a cell — run107's `0 words in a cell of N read`, at a
    /// piece that was dispatched and compared.
    fn empty_piece(id: u64, piece: u32) -> (Looked, Vec<Sample>) {
        (looked(id, piece, 16), vec![alike(); 4])
    }

    /// A whole piece of one copy, four words, all in a cell: the mass a burst
    /// look carries once the divergence has started, and the anchor map the
    /// claim keeps.
    fn celled_piece(id: u64, piece: u32) -> (Looked, Vec<Sample>) {
        (looked(id, piece, 16), vec![card_only(); 4])
    }

    /// A burst look with nothing in a cell claims nothing: the look after it
    /// answers the previous join only — one ledger, no `(anchor join)` line, one
    /// cells line, one spans line — and nothing is late, because nothing has
    /// been claimed for the late bound to be read against. (The absence of the
    /// anchor ledger **is** `Ledgers::anchor` being unset: `begin` builds an
    /// anchor tally exactly when `older(.., Join::Anchor)` is `Some`.)
    #[test]
    fn a_burst_look_with_no_cells_claims_no_anchor() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        // The burst: ANCHOR_JUMP more copies, and not one word in a cell.
        let mut burst = ledgers.begin(200, 1 + ANCHOR_JUMP);
        assert!(burst.anchor(), "the burst is still detected where it is");
        let (piece, words) = empty_piece(7, 0);
        burst.piece(piece, &words);
        let r = burst.end(true);
        assert_eq!(
            (r.population.in_cell, r.map_words),
            (0, 0),
            "the shape of run107's frame 990: {:?}",
            r.population
        );
        // The look after it: no anchor to join, and nothing late. `late` is read
        // before `end` consumes the look; the assertion waits for the report so
        // the first thing that fails is the absent ledger.
        let mut after = ledgers.begin(300, 2);
        let late = after.late(8);
        let (piece, words) = empty_piece(7, 0);
        after.piece(piece, &words);
        let r = after.end(true);
        assert_eq!(r.lines.len(), 2, "the population and one ledger: {:?}", r.lines);
        assert_eq!(
            r.verdicts.iter().map(|&(join, _)| join).collect::<Vec<_>>(),
            vec![Join::Previous],
            "the anchor join is absent, not zero: {:?}",
            r.verdicts
        );
        assert_eq!((r.cells.len(), r.spans.len()), (1, 1), "one ledger, one of each: {:?}", r.cells);
        assert!(!r.lines[1].contains("(anchor join)"), "{}", r.lines[1]);
        assert_eq!(r.population.in_cell, 0, "and the look itself is still empty: {:?}", r.population);
        assert!(!late, "nothing is late: no anchor has been claimed");
    }

    /// The first look with cells after the burst makes the claim, and the anchor
    /// join then scores the burst mass: the next look prints an `(anchor join)`
    /// ledger whose header names the **claim** frame, not the burst's, and whose
    /// `w1` is the claim look's in-cell words — a Fail on the gates, where
    /// run107 read a zero-word Inconclusive on every look.
    #[test]
    fn claim_is_the_first_look_after_the_burst_with_cells() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        let mut burst = ledgers.begin(200, 1 + ANCHOR_JUMP);
        let (piece, words) = empty_piece(7, 0);
        burst.piece(piece, &words);
        assert_eq!(burst.end(true).population.in_cell, 0, "the burst look has no cells");

        // The first look with cells: the claim is made at this look's end, so it
        // still answers the previous join only.
        let mut claim = ledgers.begin(300, 2);
        claim.origin(7, 0x1_0000_0000);
        let (piece, words) = celled_piece(7, 0);
        claim.piece(piece, &words);
        let r = claim.end(true);
        assert_eq!(r.population.in_cell, 4, "{:?}", r.population);
        assert_eq!(
            r.verdicts.iter().map(|&(join, _)| join).collect::<Vec<_>>(),
            vec![Join::Previous],
            "the claim is made at the look's end, not before it: {:?}",
            r.verdicts
        );

        // The next look answers both joins. Both score the claim look's map, so
        // the anchor's header names frame 300 — the burst was 200 — and its `w1`
        // is that look's four in-cell words.
        let mut next = ledgers.begin(400, 2);
        next.origin(7, 0x1_0000_0000);
        let (piece, words) = celled_piece(7, 0);
        next.piece(piece, &words);
        let r = next.end(true);
        assert_eq!(r.cells.len(), 2, "both joins answer after the claim: {:?}", r.cells);
        assert!(
            r.cells[1].starts_with(
                "up-copy cells at rest, since frame 300 (anchor join; cell at this look, send since frame 300): "
            ),
            "the anchor's epoch starts at the claim, not the burst: {}",
            r.cells[1]
        );
        assert!(r.lines[2].contains("since frame 300 (anchor join)"), "{}", r.lines[2]);
        assert!(r.lines[2].contains("4 words in a cell then"), "the claim look's in-cell mass: {}", r.lines[2]);
        assert!(r.lines[2].contains("fail-count 4"), "{}", r.lines[2]);
        assert_eq!(
            r.verdicts,
            vec![(Join::Previous, Verdict::Fail), (Join::Anchor, Verdict::Fail)],
            "the anchor join scores the burst mass and fails on it, the gates asserted: {:?}",
            r.verdicts
        );

        // And it stays claimed, at the claim's numbers.
        let mut third = ledgers.begin(500, 2);
        third.origin(7, 0x1_0000_0000);
        let (piece, words) = celled_piece(7, 0);
        third.piece(piece, &words);
        let r = third.end(true);
        assert!(r.lines[2].contains("since frame 300 (anchor join)"), "{}", r.lines[2]);
        assert_eq!(r.verdicts[1], (Join::Anchor, Verdict::Fail), "{:?}", r.verdicts);
    }

    /// A burst look that already has cells is claimed at the burst, exactly as
    /// today: the deferral is for the empty look, not a rule that always waits a
    /// look.
    #[test]
    fn a_burst_look_with_cells_is_claimed_at_the_burst() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        // The burst, with four words in a cell already: the anchor is this look.
        let mut burst = ledgers.begin(200, 1 + ANCHOR_JUMP);
        assert!(burst.anchor(), "the first look past the jump is the burst");
        burst.origin(7, 0x1_0000_0000);
        let (piece, words) = celled_piece(7, 0);
        burst.piece(piece, &words);
        assert_eq!(burst.end(true).population.in_cell, 4, "the burst look has cells");
        // The very next look answers both joins, over the burst's own four words.
        let mut next = ledgers.begin(300, 2);
        next.origin(7, 0x1_0000_0000);
        let (piece, words) = celled_piece(7, 0);
        next.piece(piece, &words);
        let r = next.end(true);
        assert_eq!(r.cells.len(), 2, "no deferral: the burst's own cells are the anchor's: {:?}", r.cells);
        assert!(r.lines[2].contains("since frame 200 (anchor join)"), "{}", r.lines[2]);
        assert!(r.lines[2].contains("4 words in a cell then"), "{}", r.lines[2]);
        assert_eq!(
            r.verdicts,
            vec![(Join::Previous, Verdict::Fail), (Join::Anchor, Verdict::Fail)],
            "{:?}",
            r.verdicts
        );
    }

    /// The anchor epoch starts at the **claim**, not at the burst: a send made
    /// between the two is not evidence for the anchor join (§4.5), because the
    /// claim look's end is where `Knowns::clear_anchor` runs. The send is marked
    /// before the claim look, so it is in the look epoch there and in no anchor
    /// epoch after it.
    #[test]
    fn anchor_epoch_starts_at_the_claim() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.origin(7, 0x1_0000_0000);
        let (piece, words) = celled_piece(7, 0);
        first.piece(piece, &words);
        first.end(true);
        // The burst, empty; then a send of the whole piece, after it and before
        // any claim.
        let mut burst = ledgers.begin(200, 1 + ANCHOR_JUMP);
        let (piece, words) = empty_piece(7, 0);
        burst.piece(piece, &words);
        assert_eq!(burst.end(true).population.in_cell, 0);
        ledgers.sent(&[dirty(7, (0, 16), vec![(0, 16)])], |_| true);
        // The first look with cells claims; its end starts the epoch.
        let mut claim = ledgers.begin(300, 2);
        claim.origin(7, 0x1_0000_0000);
        let (piece, words) = celled_piece(7, 0);
        claim.piece(piece, &words);
        claim.end(true);
        assert_eq!(
            ledgers.knowns().anchor(7, 0),
            SentHow::Never,
            "the claim look's end starts the anchor epoch: a send before it is not the anchor's"
        );
        // The look after the claim: the anchor line's send columns are the
        // epoch's, and the epoch holds nothing.
        let mut next = ledgers.begin(400, 2);
        next.origin(7, 0x1_0000_0000);
        let (piece, words) = celled_piece(7, 0);
        next.piece(piece, &words);
        let r = next.end(true);
        assert_eq!(r.cells.len(), 2, "{:?}", r.cells);
        assert!(
            r.cells[1].contains("fails CARD-ONLY 0/0/4"),
            "a send between burst and claim is not the anchor's: {}",
            r.cells[1]
        );
        assert!(
            !r.cells[1].contains("fails CARD-ONLY 4/0/0"),
            "not the send that pre-dates the claim: {}",
            r.cells[1]
        );
        assert!(r.cells[1].contains("closes yes"), "{}", r.cells[1]);
    }

    /// Claimed once: a second population jump after the claim neither re-claims
    /// nor moves the anchor's `since frame`, and the anchor map stays the claim
    /// look's — the eight words the second jump's look had in a cell are the
    /// previous join's, not the anchor's.
    #[test]
    fn a_second_jump_after_the_claim_does_not_re_claim() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        let mut burst = ledgers.begin(200, 1 + ANCHOR_JUMP);
        let (piece, words) = empty_piece(7, 0);
        burst.piece(piece, &words);
        burst.end(true);
        // The claim, at four words in one cell.
        let mut claim = ledgers.begin(300, 2);
        let (piece, words) = celled_piece(7, 0);
        claim.piece(piece, &words);
        assert_eq!(claim.end(true).population.in_cell, 4);
        // A second jump — ANCHOR_JUMP more copies again — with eight words in a
        // cell: a burst by the rule, and not a re-claim, because the anchor is
        // claimed already.
        let mut second = ledgers.begin(400, 4 + ANCHOR_JUMP);
        assert!(!second.anchor(), "the anchor is claimed once: a second jump is not a second anchor");
        let (piece, words) = celled_piece(7, 0);
        second.piece(piece, &words);
        let (piece, words) = celled_piece(7, 1);
        second.piece(piece, &words);
        let r = second.end(true);
        assert_eq!(r.population.in_cell, 8, "{:?}", r.population);
        assert_eq!(r.cells.len(), 2, "{:?}", r.cells);
        assert!(r.lines[2].contains("since frame 300 (anchor join)"), "{}", r.lines[2]);
        // And at the next look the two joins are told apart by their own maps:
        // the previous join's eight words, the anchor's four.
        let mut after = ledgers.begin(500, 5);
        let (piece, words) = celled_piece(7, 0);
        after.piece(piece, &words);
        let (piece, words) = celled_piece(7, 1);
        after.piece(piece, &words);
        let r = after.end(true);
        assert!(r.lines[1].contains("since frame 400 (previous join)"), "{}", r.lines[1]);
        assert!(r.lines[1].contains("8 words in a cell then"), "{}", r.lines[1]);
        assert!(r.lines[2].contains("since frame 300 (anchor join)"), "the claim did not move: {}", r.lines[2]);
        assert!(r.lines[2].contains("4 words in a cell then"), "the claim look's map, not the second jump's: {}", r.lines[2]);
    }

    /// The late bound follows the claim: a copy first printed **between** the
    /// burst and the claim is not late (there is no anchor population to be late
    /// against), and one first printed after the claim is. Run107's late bound
    /// was the burst look's population, which in the empty-look case is nothing.
    #[test]
    fn late_bound_is_the_claim_looks_population() {
        let mut ledgers = Ledgers::new();
        let mut first = ledgers.begin(100, 1);
        first.piece(looked(7, 0, 16), &[card_only(); 4]);
        first.end(true);
        let mut burst = ledgers.begin(200, 1 + ANCHOR_JUMP);
        let (piece, words) = empty_piece(7, 0);
        burst.piece(piece, &words);
        burst.end(true);
        // Between burst and claim: copy 8 is first printed, and nothing is late.
        let mut between = ledgers.begin(250, 2);
        assert!(!between.late(7) && !between.late(8), "nothing is late before the claim");
        let (piece, words) = empty_piece(7, 0);
        between.piece(piece, &words);
        let (piece, words) = empty_piece(8, 0);
        between.piece(piece, &words);
        let r = between.end(true);
        assert_eq!(r.population.in_cell, 0, "{:?}", r.population);
        assert!(r.lines[0].contains("2 copies (0 late)"), "a look between burst and claim adds no late copies: {}", r.lines[0]);
        // The claim: copy 7's four words are in a cell, so 7 is the anchor's
        // population and 8 — printed before the claim — is not in it either.
        let mut claim = ledgers.begin(300, 2);
        let (piece, words) = celled_piece(7, 0);
        claim.piece(piece, &words);
        assert_eq!(claim.end(true).population.in_cell, 4);
        // After the claim: 7 is the anchor's, 8 is late, and the anchor join's
        // own words carry no late split (8 has no words in the anchor map).
        let mut after = ledgers.begin(400, 2);
        assert!(!after.late(7) && after.late(8), "a copy the claim did not include is late (8 predates the claim; the claim look's population is 7 alone)");
        let (piece, words) = celled_piece(7, 0);
        after.piece(piece, &words);
        let (piece, words) = empty_piece(8, 0);
        after.piece(piece, &words);
        let r = after.end(true);
        assert!(r.lines[0].contains("2 copies (1 late)"), "{}", r.lines[0]);
        assert_eq!(r.cells.len(), 2, "{:?}", r.cells);
        assert!(r.lines[2].contains("4 persisted (0 in late copies)"), "{}", r.lines[2]);
        assert_eq!(r.verdicts[1], (Join::Anchor, Verdict::Fail), "{:?}", r.verdicts);
    }
}
