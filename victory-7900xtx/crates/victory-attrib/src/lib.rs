//! The card's time in a submission, by operation.
//!
//! `VICTORY_GPU_ATTRIB` answers what a frame's GPU time is made of without
//! changing what the title's submission is: one pre-recorded timestamp list is
//! placed at each boundary between the segments a submission's command lists
//! fall into (a run's prelude, the title's list, our steps in front, the
//! compare behind, other lists of ours), the same `ExecuteCommandLists` calls
//! are sent, and the results are read once, when the submission's own fence
//! says it ran.
//!
//! This crate is that part and only that part — the plan (which probe goes
//! where, and where the calls then cut), the pool of probes, which a submission
//! owns until its numbers have been read, and the arithmetic from ticks to time
//! by [`Role`]. There is no D3D12 here and no submission: `victory-gpu` records
//! the probe lists and calls these under its own submission lock. Keeping them
//! out of it is what lets the arithmetic be checked on a machine with no GPU,
//! which is the only deterministic check this can have.
//!
//! What the numbers may and may not say is part of the contract, so it is here
//! rather than in a report: zero and unwritten stamps are *lost*, never zero
//! cost ([`Totals`]); work that runs outside the measured submission (the copy
//! queue, upload-ahead, our own fetch and present lists) is counted as
//! [`Unmeasured`] and never enters a [`Role`]; and a submission whose probes
//! could not be taken is counted under its [`Refusal`], not passed over in
//! silence.
#![forbid(unsafe_code)]

use std::ops::Range;

/// What a segment of a submission is: one for one with `copystat::Timed`
/// (`Prelude`, `Title(_)`, `Steps`, `Compare`, `Other`) and in its order, so
/// that a number and the thing it measures can never be read off different
/// scales.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// A run's prelude: the refreshes, twin copies and texture uploads of the
    /// copies its commands read, recorded into a list of their own.
    Prelude,
    /// The title's own list: the run of that place in the submission.
    Title,
    /// Ours in front of the lists: the steps done on the card, fills included
    /// (a fill that runs on the CPU has no GPU time to find).
    Steps,
    /// The compare of copies in the card's memory, behind the lists.
    Compare,
    /// Another of ours: the timeline's stamp lists, a present's copy.
    Other,
}

impl Role {
    /// How many roles there are ([`Role::ALL`]'s length).
    pub const COUNT: usize = 5;

    /// In `copystat::Timed::index`'s order.
    pub const ALL: [Role; Role::COUNT] = [
        Role::Prelude,
        Role::Title,
        Role::Steps,
        Role::Compare,
        Role::Other,
    ];

    /// Its place in a per-role array (`Timed::index`'s).
    pub fn index(self) -> usize {
        match self {
            Role::Prelude => 0,
            Role::Title => 1,
            Role::Steps => 2,
            Role::Compare => 3,
            Role::Other => 4,
        }
    }

    /// The role at `index`, if there is one.
    pub fn of_index(index: usize) -> Option<Role> {
        Role::ALL.get(index).copied()
    }

    /// What a line calls it.
    pub fn name(self) -> &'static str {
        match self {
            Role::Prelude => "preludes (copies and uploads)",
            Role::Title => "title lists",
            Role::Steps => "steps and fills",
            Role::Compare => "compares",
            Role::Other => "other lists of ours",
        }
    }
}

/// Work the drawing queue's own intervals cannot see: it runs on another
/// queue, or in a submission of its own. Counted apart (never added to a
/// [`Role`], never reported as idle, never folded into the operation next to
/// it), because an interval that is not measured is not an interval of zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmeasured {
    /// The copy queue and the upload-ahead worker.
    CopyQueue,
    /// Upload-ahead's own execution of its recorded copies.
    UploadAhead,
    /// The fetch/landing lists of a compare, sent as a submission of their own.
    Fetch,
    /// The present's copy, sent as a submission of its own.
    Present,
}

impl Unmeasured {
    /// How many there are ([`Unmeasured::ALL`]'s length).
    pub const COUNT: usize = 4;

    /// Every one of them, for a line that has to print the coverage.
    pub const ALL: [Unmeasured; Unmeasured::COUNT] = [
        Unmeasured::CopyQueue,
        Unmeasured::UploadAhead,
        Unmeasured::Fetch,
        Unmeasured::Present,
    ];

    /// Its place in a per-kind array.
    pub fn index(self) -> usize {
        match self {
            Unmeasured::CopyQueue => 0,
            Unmeasured::UploadAhead => 1,
            Unmeasured::Fetch => 2,
            Unmeasured::Present => 3,
        }
    }

    /// What a line calls it.
    pub fn name(self) -> &'static str {
        match self {
            Unmeasured::CopyQueue => "the copy queue",
            Unmeasured::UploadAhead => "uploads sent ahead",
            Unmeasured::Fetch => "fetches of compares",
            Unmeasured::Present => "the present's copy",
        }
    }
}

/// Why a submission carries no probes, and is measured by nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The switch is not on.
    Off,
    /// `VICTORY_CARD_SPANS` is on. It inserts two lists of its own at the ends
    /// of the array and shifts `firsts`, but does not tell `marks`: a plan
    /// built from `marks` would then name segments that no longer begin where
    /// it thinks. The two cannot run together; this one keeps its hands off.
    CardSpans,
    /// `VICTORY_GPU_TIMING` is on. It re-groups the submission by `marks` and
    /// sends and waits for each group on its own, so the array it sends is not
    /// the order this plan describes; applying a single-group plan to it would
    /// put probes between lists that are no longer neighbours. Its own path
    /// stays exactly as it is.
    Timing,
    /// Nothing to attribute: a submission of no lists.
    Empty,
    /// The segments do not cover the array from its first list (a leading
    /// region with no role): attributing it to the first segment would be a
    /// guess, so nothing is measured.
    Uncovered,
    /// The segments, `firsts` or `parts` are not usable as given (out of
    /// order, or past the end): the plan would misattribute, so there is none.
    Malformed,
    /// Fewer free probes than this submission would take.
    Unfunded,
    /// The device is gone: results after it are undefined.
    DeviceLost,
    /// No signal to wait for: a fence target of 0, or of the device-lost value.
    NoFence,
}

impl Refusal {
    /// How many there are ([`Refusal::ALL`]'s length).
    pub const COUNT: usize = 9;

    /// Every one of them, for a line that has to print why it measured nothing.
    pub const ALL: [Refusal; Refusal::COUNT] = [
        Refusal::Off,
        Refusal::CardSpans,
        Refusal::Timing,
        Refusal::Empty,
        Refusal::Uncovered,
        Refusal::Malformed,
        Refusal::Unfunded,
        Refusal::DeviceLost,
        Refusal::NoFence,
    ];

    /// Its place in a per-reason array.
    pub fn index(self) -> usize {
        match self {
            Refusal::Off => 0,
            Refusal::CardSpans => 1,
            Refusal::Timing => 2,
            Refusal::Empty => 3,
            Refusal::Uncovered => 4,
            Refusal::Malformed => 5,
            Refusal::Unfunded => 6,
            Refusal::DeviceLost => 7,
            Refusal::NoFence => 8,
        }
    }

    /// What a line calls it: short, and distinct from every other reason.
    pub fn why(self) -> &'static str {
        match self {
            Refusal::Off => "the switch is off",
            Refusal::CardSpans => "card spans are on",
            Refusal::Timing => "the timing run is on",
            Refusal::Empty => "nothing was sent",
            Refusal::Uncovered => "the lists are not all in a segment",
            Refusal::Malformed => "the segments do not describe the lists",
            Refusal::Unfunded => "no free probe",
            Refusal::DeviceLost => "the device is gone",
            Refusal::NoFence => "no fence to read after",
        }
    }
}

/// Why a sample that was taken was not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The submission's fence has not reached the target its probes wait for.
    Pending,
    /// Read already: a submission is counted once, however many runs and
    /// landing paths walk its flight.
    AlreadyRead,
    /// Fewer ticks than the probes they belong to.
    Short,
    /// The device was lost: the values are undefined.
    DeviceLost,
    /// The ticks do not belong to these roles (one more tick than roles, by
    /// construction).
    Mismatch,
}

/// Where a segment of the submission's array begins, and what it is: one entry
/// of the marks `victory-gpu` keeps while it fills that array. A segment ends
/// where the next one begins; the last ends at the end of the array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    /// The index into the array at which it begins.
    pub at: usize,
    /// What the lists from here to the next segment are.
    pub role: Role,
}

/// The submission as `victory-gpu` has built it, before anything is inserted.
#[derive(Clone, Copy, Debug)]
pub struct Shape<'a> {
    /// How many lists the array holds.
    pub lists: usize,
    /// The segment starts, in order (`marks`).
    pub segments: &'a [Segment],
    /// Where each run's lists begin (`firsts`).
    pub firsts: &'a [usize],
    /// The run indices at which another part, and so another
    /// `ExecuteCommandLists` call, begins (`parts`).
    pub parts: &'a [usize],
}

/// Where the submission's calls cut the array as it is today: one call from
/// each cut to the next, the last to the end.
pub fn cuts_of(shape: &Shape) -> Vec<usize> {
    shape
        .parts
        .iter()
        .filter_map(|&n| shape.firsts.get(n).copied())
        .collect()
}

/// What a submission is allowed: the switch, the two switches it will not run
/// beside, and how many probes the pool has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    /// `VICTORY_GPU_ATTRIB` is on.
    pub enabled: bool,
    /// `VICTORY_CARD_SPANS` is on (the two are mutually exclusive).
    pub card_spans: bool,
    /// `VICTORY_GPU_TIMING` is on (it re-groups the submission; mutually
    /// exclusive too).
    pub timing: bool,
    /// Free probes the pool has for this submission: never used, or read and
    /// given back.
    pub budget: usize,
}

/// One item of the array that goes to the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The list at this index of the submission's own array.
    Real(usize),
    /// A probe: a pre-recorded list of one timestamp and its resolve.
    Probe,
}

/// The array to send, and what it is made of: what [`plan`] returns when it
/// decides to measure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    slots: Vec<Slot>,
    /// The index of the submission's own array each probe is placed before
    /// (`lists` for the one at the end).
    before: Vec<usize>,
    /// The role of the interval between probe `k` and probe `k + 1`: one fewer
    /// than there are probes, by construction.
    roles: Vec<Role>,
    firsts: Vec<usize>,
    cuts: Vec<usize>,
}

impl Plan {
    /// The array as it is today: nothing inserted, nothing moved.
    pub fn identity(lists: usize, firsts: &[usize], cuts: Vec<usize>) -> Plan {
        Plan {
            slots: (0..lists).map(Slot::Real).collect(),
            before: Vec::new(),
            roles: Vec::new(),
            firsts: firsts.to_vec(),
            cuts,
        }
    }

    /// Every item of the array, in order.
    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    /// The role of every interval between two probes.
    pub fn roles(&self) -> &[Role] {
        &self.roles
    }

    /// Where each run's lists begin, after the insertion.
    pub fn firsts(&self) -> &[usize] {
        &self.firsts
    }

    /// Where the calls cut the array, after the insertion: one per call but
    /// the last, which runs to the end.
    pub fn cuts(&self) -> &[usize] {
        &self.cuts
    }

    /// The index of the submission's own array each probe is placed before.
    pub fn before(&self) -> &[usize] {
        &self.before
    }

    /// How many probes the plan places.
    pub fn probes(&self) -> usize {
        self.before.len()
    }

    /// Whether it inserts nothing, which is what a submission sends when the
    /// counters are off or unfunded.
    pub fn is_identity(&self) -> bool {
        self.slots.iter().all(|s| matches!(s, Slot::Real(_)))
    }

    /// The submission's own list indices, in the order they are sent.
    pub fn real_order(&self) -> Vec<usize> {
        self.slots
            .iter()
            .filter_map(|s| match s {
                Slot::Real(i) => Some(*i),
                Slot::Probe => None,
            })
            .collect()
    }

    /// Each `ExecuteCommandLists` call as the range of `slots` it carries:
    /// what the number of calls, their emptiness and their contents are read
    /// from.
    pub fn calls(&self) -> Vec<Range<usize>> {
        let mut from = 0;
        let mut out = Vec::with_capacity(self.cuts.len() + 1);
        for to in self
            .cuts
            .iter()
            .copied()
            .chain(std::iter::once(self.slots.len()))
        {
            out.push(from..to);
            from = to;
        }
        out
    }
}

/// What [`plan`] decided: the array to send, and why it carries no probes if
/// it does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    plan: Plan,
    refusal: Option<Refusal>,
}

impl Decision {
    /// The array to send, with the probes where they go.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Why no probes, if none.
    pub fn refusal(&self) -> Option<Refusal> {
        self.refusal
    }

    /// Whether this submission will be measured.
    pub fn probed(&self) -> bool {
        self.refusal.is_none() && !self.plan.is_identity()
    }

    /// The plan, for a caller that has no more use for the reason.
    pub fn into_plan(self) -> Plan {
        self.plan
    }
}

/// The plan for one submission: one shared probe at each boundary between
/// nonempty role segments (`S + 1` probes for `S` segments), the submission's
/// own lists in their order, and `firsts` and the calls' cuts moved with them.
///
/// Nothing else changes: the number of calls, the lists each call carries and
/// the order of the real lists are what they were, a probe is never adjacent to
/// another, and a call is never made empty by the insertion.
///
/// Off, unfunded, or beside card spans, the plan is the identity: what the
/// submission sends is exactly what it sends today.
pub fn plan(shape: &Shape, offer: Offer) -> Decision {
    let identity = |why: Refusal| Decision {
        plan: Plan::identity(shape.lists, shape.firsts, cuts_of(shape)),
        refusal: Some(why),
    };

    if !offer.enabled {
        return identity(Refusal::Off);
    }
    if offer.card_spans {
        return identity(Refusal::CardSpans);
    }
    if offer.timing {
        return identity(Refusal::Timing);
    }
    if shape.lists == 0 {
        return identity(Refusal::Empty);
    }
    let Some(first) = shape.segments.first() else {
        return identity(Refusal::Uncovered);
    };
    // Marks that do not describe the array (or runs that begin in no
    // particular order) would put a probe in a place whose lists it does not
    // time: nothing is measured rather than something misattributed. A broken
    // mark list is reported as broken before it is reported as uncovered.
    if shape
        .segments
        .windows(2)
        .any(|pair| pair[0].at > pair[1].at)
        || shape
            .segments
            .iter()
            .any(|segment| segment.at > shape.lists)
        || shape.firsts.windows(2).any(|pair| pair[0] > pair[1])
        || shape.firsts.iter().any(|&first| first > shape.lists)
    {
        return identity(Refusal::Malformed);
    }
    if first.at != 0 {
        return identity(Refusal::Uncovered);
    }

    // The segments that hold at least one list, in order. A segment of no
    // lists gets no interval, so it is not counted and claims no time.
    let mut runs: Vec<(usize, Role)> = Vec::with_capacity(shape.segments.len());
    for (i, segment) in shape.segments.iter().enumerate() {
        let end = shape
            .segments
            .get(i + 1)
            .map_or(shape.lists, |next| next.at);
        if segment.at < end {
            runs.push((segment.at, segment.role));
        }
    }
    if runs.is_empty() {
        return identity(Refusal::Uncovered);
    }
    if runs.len() + 1 > offer.budget {
        return identity(Refusal::Unfunded);
    }

    let mut slots = Vec::with_capacity(shape.lists + runs.len() + 1);
    let mut before = Vec::with_capacity(runs.len() + 1);
    let mut roles = Vec::with_capacity(runs.len());
    // Where each old list lands; `shift[lists]` is where the end is.
    let mut shift = vec![0usize; shape.lists + 1];

    // The submission's start stamp, before everything it sends.
    slots.push(Slot::Probe);
    before.push(0);
    shift[0] = 1;
    let mut next = 1;
    for old in 0..shape.lists {
        // The boundary between the segment that ends here and the one that
        // begins: one probe, shared by both.
        if next < runs.len() && runs[next].0 == old {
            slots.push(Slot::Probe);
            before.push(old);
            roles.push(runs[next - 1].1);
            next += 1;
        }
        shift[old] = slots.len();
        slots.push(Slot::Real(old));
    }
    // And the last segment's end.
    slots.push(Slot::Probe);
    before.push(shape.lists);
    roles.push(runs[runs.len() - 1].1);
    shift[shape.lists] = slots.len();

    let firsts: Vec<usize> = shape.firsts.iter().map(|&first| shift[first]).collect();
    // A cut of 0 stays 0: the first call is empty today and stays so.
    let cuts: Vec<usize> = cuts_of(shape)
        .into_iter()
        .map(|cut| if cut == 0 { 0 } else { shift[cut] })
        .collect();
    Decision {
        plan: Plan {
            slots,
            before,
            roles,
            firsts,
            cuts,
        },
        refusal: None,
    }
}

/// The fence value a submission's last signal will carry. The late path
/// signals once; the sync path once per `ExecuteCommandLists` group, so its
/// target is `submitted + groups`, never `submitted + 1` (a probe read at `+1`
/// could be reused while a later group of the same submission had not run).
///
/// `None` when there is no signal to read after: no groups, or a value that
/// would leave the fence's own range (0 and `u64::MAX` are not targets).
pub fn final_target(submitted: u64, signals: u64) -> Option<u64> {
    if signals == 0 {
        return None;
    }
    let target = submitted.checked_add(signals)?;
    (target != 0 && target != u64::MAX).then_some(target)
}

/// Whether a target can be reserved at all: a real fence value (not 0, not the
/// device-lost one), on a device that is still there.
pub fn fenced(completed: u64, target: u64) -> bool {
    completed != u64::MAX && target != 0 && target != u64::MAX
}

/// The fence of each pre-recorded probe list: the submission it was last
/// handed to, 0 if none.
///
/// A probe is free only while it has never been used or after its results were
/// read and given back ([`Pool::give_back`]); a fence that has passed is not a
/// release. `spans.rs` may take a slot again as soon as the fence passes
/// because it reads that slot's results in the same call that takes it; a
/// reading made at landing, as `VICTORY_GPU_ATTRIB`'s is, has no such pairing,
/// and a slot handed out again between its fence and its read would give the
/// older submission the newer one's ticks. Nothing is handed out while the
/// device is gone, and taking is all or nothing: a plan of five probes that
/// finds four leaves the pool exactly as it was, so no submission ever sends a
/// probe it did not reserve or takes one another submission still owns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pool {
    last_fence: Vec<u64>,
}

impl Pool {
    /// A pool of `probes` pre-recorded lists, none of them used yet.
    pub fn new(probes: usize) -> Pool {
        Pool {
            last_fence: vec![0; probes],
        }
    }

    /// How many probes it has.
    pub fn len(&self) -> usize {
        self.last_fence.len()
    }

    /// Whether it has none (a pool that cannot measure anything).
    pub fn is_empty(&self) -> bool {
        self.last_fence.is_empty()
    }

    /// The submission `slot` is owned by; 0 when it is free (never used, or
    /// given back after its results were read).
    pub fn fence(&self, slot: usize) -> u64 {
        self.last_fence[slot]
    }

    /// How many probes are free for `target` now, without taking them: never
    /// used, or read and given back. What a caller asks before it plans;
    /// `completed` and `target` still have to be real, so a lost device frees
    /// nothing.
    pub fn budget(&self, completed: u64, target: u64) -> usize {
        if !fenced(completed, target) {
            return 0;
        }
        // A slot is free when nothing owns it. A fence that has passed is not
        // a release: the submission that used the probe may not have read it
        // yet, and handing it on would give that reading another
        // submission's ticks.
        self.last_fence.iter().filter(|&&fence| fence == 0).count()
    }

    /// Exactly `n` free probes, or none and no change: the slots of this
    /// submission, in order, each stamped with the fence their results come
    /// after. A probe another submission has not read is not free, whatever
    /// its fence says.
    pub fn take(&mut self, n: usize, completed: u64, target: u64) -> Result<Vec<usize>, Refusal> {
        if completed == u64::MAX {
            return Err(Refusal::DeviceLost);
        }
        if target == 0 || target == u64::MAX {
            return Err(Refusal::NoFence);
        }
        // The free slots, in order, found before any of them is stamped: a
        // plan that cannot be covered takes nothing at all. Only a slot
        // nothing owns is free, so a probe whose fence has passed but whose
        // results are still to be read is not taken.
        let mut free = Vec::with_capacity(n);
        for (slot, &fence) in self.last_fence.iter().enumerate() {
            if free.len() == n {
                break;
            }
            if fence == 0 {
                free.push(slot);
            }
        }
        if free.len() < n {
            return Err(Refusal::Unfunded);
        }
        for &slot in &free {
            self.last_fence[slot] = target;
        }
        Ok(free)
    }

    /// Puts probes back after their results were read: the one release.
    /// Nothing else frees a probe, so the caller that reads is the caller that
    /// gives back.
    pub fn give_back(&mut self, probes: &[usize]) {
        for &slot in probes {
            if let Some(fence) = self.last_fence.get_mut(slot) {
                *fence = 0;
            }
        }
    }
}

/// The probes one submission took at send time, the role of every interval
/// between them, and the fence its results come after.
///
/// This is the submission's own, held with its `Sent` and then its `Flight`,
/// and taken once when the card has run it: a submission fans out into runs and
/// landing paths, not into readings. [`Reserved::read`] is the only way its
/// numbers enter a [`Totals`], and it can happen once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reserved {
    probes: Vec<usize>,
    roles: Vec<Role>,
    target: u64,
    taken: bool,
}

impl Reserved {
    /// `probes` slots and the role of the interval after each but the last
    /// (so one more probe than roles).
    pub fn new(probes: Vec<usize>, roles: Vec<Role>, target: u64) -> Reserved {
        Reserved {
            probes,
            roles,
            target,
            taken: false,
        }
    }

    /// The pool slots whose stamps this submission's intervals lie between.
    pub fn probes(&self) -> &[usize] {
        &self.probes
    }

    /// The role of every interval, in probe order.
    pub fn roles(&self) -> &[Role] {
        &self.roles
    }

    /// The fence value its last signal carries: the read is refused until the
    /// fence has reached it.
    pub fn target(&self) -> u64 {
        self.target
    }

    /// Whether its numbers have been read (and it can never be again).
    pub fn is_taken(&self) -> bool {
        self.taken
    }

    /// Reads the ticks the probes wrote, in probe order, once the fence says
    /// the submission ran, and adds them to `book`. Returns the slots to give
    /// back to the pool — the only thing that makes them free again.
    ///
    /// Refused — and consuming nothing — while the fence is short of the
    /// target (`Pending`), on a lost device, on a second read (`AlreadyRead`,
    /// whatever the fence now says), and on fewer ticks than probes (`Short`).
    pub fn read<'a>(
        &'a mut self,
        completed: u64,
        ticks: &[u64],
        book: &mut Book,
    ) -> Result<&'a [usize], Why> {
        if self.taken {
            return Err(Why::AlreadyRead);
        }
        if completed == u64::MAX {
            return Err(Why::DeviceLost);
        }
        if completed < self.target {
            return Err(Why::Pending);
        }
        if ticks.len() != self.probes.len() {
            return Err(Why::Short);
        }
        book.totals.add(&self.roles, ticks)?;
        self.taken = true;
        Ok(&self.probes)
    }
}

/// Ticks the card spent, by role, over the submissions that were measured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    segments: [u64; Role::COUNT],
    ticks: [u64; Role::COUNT],
    measured: u64,
    lost: u64,
    whole: u64,
    between: u64,
    last_end: u64,
}

impl Totals {
    /// Intervals counted for `role`.
    pub fn segments(&self, role: Role) -> u64 {
        self.segments[role.index()]
    }

    /// Ticks counted for `role`.
    pub fn ticks(&self, role: Role) -> u64 {
        self.ticks[role.index()]
    }

    /// Submissions whose probes were read.
    pub fn measured(&self) -> u64 {
        self.measured
    }

    /// Intervals whose stamps were not written, or went backwards: not zero
    /// cost, and never in a role's ticks.
    pub fn lost(&self) -> u64 {
        self.lost
    }

    /// Ticks from the first stamp of a measured submission to its last, each
    /// submission clamped up to the end of the one before it (the card's clock
    /// does not go backwards; an interval that began before the last one ended
    /// counts the part after that end).
    pub fn whole(&self) -> u64 {
        self.whole
    }

    /// Ticks between measured submissions: idle *and* the work of other
    /// queues, which is why the line must print it beside the unmeasured
    /// counts rather than call it idle.
    pub fn between(&self) -> u64 {
        self.between
    }

    /// Ticks of measured submissions that no role names — the residual the
    /// line reports instead of spreading it over the roles.
    pub fn unaccounted(&self) -> u64 {
        let roles: u64 = Role::ALL.iter().map(|&role| self.ticks(role)).sum();
        self.whole.saturating_sub(roles)
    }

    /// Adds one submission: `roles[k]` is the role of the interval between
    /// `ticks[k]` and `ticks[k + 1]`.
    ///
    /// An interval with an unwritten stamp (0 is "not written": D3D12 has no
    /// availability flag), or whose end is before its start, is `lost` and adds
    /// nothing to its role. A submission whose ticks do not belong to its roles
    /// (`roles.len() + 1 != ticks.len()`) changes nothing at all.
    pub fn add(&mut self, roles: &[Role], ticks: &[u64]) -> Result<(), Why> {
        if roles.len() + 1 != ticks.len() {
            return Err(Why::Mismatch);
        }
        self.measured += 1;
        for (role, pair) in roles.iter().zip(ticks.windows(2)) {
            let (start, end) = (pair[0], pair[1]);
            // 0 is "not written" (D3D12 has no availability flag), and a pair
            // that goes backwards cannot be a duration: both are losses, and
            // neither is a role's zero.
            if start == 0 || end == 0 || end < start {
                self.lost += 1;
                continue;
            }
            let role = role.index();
            self.ticks[role] += end - start;
            self.segments[role] += 1;
        }
        // The submission's own span: from its first written stamp to its last,
        // of which the part before the last one's end is the last one's.
        let first = ticks.iter().position(|&tick| tick != 0);
        let last = ticks.iter().rposition(|&tick| tick != 0);
        if let (Some(first), Some(last)) = (first, last) {
            let (start, end) = (ticks[first], ticks[last]);
            let start = start.max(self.last_end);
            if start < end {
                self.whole += end - start;
                if self.last_end != 0 {
                    self.between += start - self.last_end;
                }
                self.last_end = end;
            }
        }
        Ok(())
    }

    /// Zeroes the window for the next line, keeping the last end so that the
    /// first submission after it still knows what it may not count twice.
    pub fn restart(&mut self) {
        let last_end = self.last_end;
        *self = Totals {
            last_end,
            ..Totals::default()
        };
    }
}

/// The counters a line prints: what was measured by role, and what was not
/// measured at all.
#[derive(Clone, Debug, Default)]
pub struct Book {
    totals: Totals,
    offered: u64,
    probed: u64,
    refused: [u64; Refusal::COUNT],
    unmeasured: [u64; Unmeasured::COUNT],
}

impl Book {
    /// A submission about to be sent, and what was decided of it: counted as
    /// probed or as refused with its reason, so that the line can say how much
    /// of the frame's submissions it describes.
    pub fn note(&mut self, decision: &Decision) {
        match decision.refusal() {
            Some(why) => self.note_refused(why),
            None => self.note_probed(),
        }
    }

    /// A submission that will carry probes. Counted apart from [`Book::note`]
    /// so that a caller which reserves after planning still counts each
    /// submission exactly once, whichever step decides it.
    pub fn note_probed(&mut self) {
        self.offered += 1;
        self.probed += 1;
    }

    /// A submission that carries none, and why.
    pub fn note_refused(&mut self, why: Refusal) {
        self.offered += 1;
        self.refused[why.index()] += 1;
    }

    /// Submissions offered to the counters.
    pub fn offered(&self) -> u64 {
        self.offered
    }

    /// Submissions that went with probes.
    pub fn probed(&self) -> u64 {
        self.probed
    }

    /// Submissions refused for `why`.
    pub fn refused(&self, why: Refusal) -> u64 {
        self.refused[why.index()]
    }

    /// Submissions refused for any reason.
    pub fn refused_total(&self) -> u64 {
        self.refused.iter().sum()
    }

    /// Counts work that ran outside a measured submission. It cannot reach a
    /// role's ticks: this is the only place such work is added, and it adds to
    /// nothing else.
    pub fn unclear(&mut self, what: Unmeasured) {
        self.unmeasured[what.index()] += 1;
    }

    /// How many such pieces of work were counted.
    pub fn unmeasured(&self, what: Unmeasured) -> u64 {
        self.unmeasured[what.index()]
    }

    /// The ticks read so far.
    pub fn totals(&self) -> &Totals {
        &self.totals
    }

    /// Zeroes the window for the next line: every counter, and the role sums,
    /// but not the last end the totals clamp against.
    pub fn restart(&mut self) {
        self.totals.restart();
        self.offered = 0;
        self.probed = 0;
        self.refused = [0; Refusal::COUNT];
        self.unmeasured = [0; Unmeasured::COUNT];
    }
}

/// The line the frame-rate meter prints for a window of these counters, or
/// `None` when the window has nothing to say.
///
/// `ticks_per_ms` is the drawing queue's own `GetTimestampFrequency() / 1000`
/// — never the title-facing synthetic 100 MHz — and `frames` the frames the
/// window counted, so every figure is per frame. `dropped` is the submissions
/// that landed with their probes unread: counted and said, never quietly
/// counted as measured.
///
/// What the line must not do is as much a part of it as what it says: work
/// that ran elsewhere (the copy queue, uploads sent ahead, fetches of compares,
/// the present's copy) is named as not measured instead of being left out, is
/// never called idle, and no figure here is a frame rate.
pub fn line(book: &Book, ticks_per_ms: f64, frames: f64, dropped: u64) -> Option<String> {
    let frames = if frames > 0.0 { frames } else { 1.0 };
    let totals = book.totals();
    if totals.measured() == 0 && book.refused_total() == 0 && dropped == 0 {
        return None;
    }
    let per_frame = |ticks: u64| ticks as f64 / ticks_per_ms / frames;
    let mut text = String::from("the card's time by operation (VICTORY_GPU_ATTRIB): ");
    for (i, role) in Role::ALL.iter().enumerate() {
        if i > 0 {
            text.push_str(", ");
        }
        text.push_str(&format!(
            "{} {:.2} ms/frame in {} segments",
            role.name(),
            per_frame(totals.ticks(*role)),
            totals.segments(*role)
        ));
    }
    text.push_str(&format!(
        "; between submissions {:.2} ms/frame (gaps: idle time, and other queues' work that is in no role)",
        per_frame(totals.between())
    ));
    text.push_str(&format!(
        "; unaccounted {:.2} ms/frame of {:.2} measured; {} submissions measured, {} not attributed ({}); \
         {} samples not read; {} landed with their probes unread",
        per_frame(totals.unaccounted()),
        per_frame(totals.whole()),
        totals.measured(),
        book.refused_total(),
        reasons(book),
        totals.lost(),
        dropped
    ));
    let coverage: Vec<&str> = Unmeasured::ALL.iter().map(|what| what.name()).collect();
    text.push_str(&format!(
        "; not measured here: {} — their time is in none of the figures above",
        coverage.join(", ")
    ));
    Some(text)
}

/// The refusals a line names, with how many, or `none`.
fn reasons(book: &Book) -> String {
    let named: Vec<String> = Refusal::ALL
        .iter()
        .filter(|why| book.refused(**why) > 0)
        .map(|why| format!("{} {}", why.why(), book.refused(*why)))
        .collect();
    if named.is_empty() {
        "none".to_string()
    } else {
        named.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another role.
    use Role::{Compare, Other, Prelude, Steps, Title};

    /// What a submission is offered with when the switch is on and the pool is
    /// not the constraint.
    fn on() -> Offer {
        Offer {
            enabled: true,
            card_spans: false,
            timing: false,
            budget: 64,
        }
    }

    fn seg(at: usize, role: Role) -> Segment {
        Segment { at, role }
    }

    fn shape<'a>(
        lists: usize,
        segments: &'a [Segment],
        firsts: &'a [usize],
        parts: &'a [usize],
    ) -> Shape<'a> {
        Shape {
            lists,
            segments,
            firsts,
            parts,
        }
    }

    /// Four lists: our steps, a run's prelude, its title list, the compare.
    const FOUR: [Segment; 4] = [
        Segment {
            at: 0,
            role: Role::Steps,
        },
        Segment {
            at: 1,
            role: Role::Prelude,
        },
        Segment {
            at: 2,
            role: Role::Title,
        },
        Segment {
            at: 3,
            role: Role::Compare,
        },
    ];

    #[test]
    fn off_is_the_identity() {
        let firsts = [1usize, 3];
        let parts = [1usize];
        let s = shape(4, &FOUR, &firsts, &parts);
        let d = plan(
            &s,
            Offer {
                enabled: false,
                ..on()
            },
        );
        assert_eq!(d.refusal(), Some(Refusal::Off));
        assert!(!d.probed(), "the switch being off is not a measurement");
        let p = d.plan();
        assert!(p.is_identity());
        assert_eq!(p.slots().len(), 4);
        assert_eq!(p.probes(), 0);
        assert_eq!(p.firsts(), firsts.as_slice());
        assert_eq!(p.cuts(), cuts_of(&s).as_slice());
    }

    #[test]
    fn card_spans_is_never_attributed() {
        // `spans.rs` puts a list in front and one behind and shifts `firsts`
        // without a mark: a plan made from the marks afterwards would name
        // segments that no longer begin where it thinks.
        let firsts = [1usize, 3];
        let s = shape(4, &FOUR, &firsts, &[]);
        let d = plan(
            &s,
            Offer {
                card_spans: true,
                ..on()
            },
        );
        assert_eq!(d.refusal(), Some(Refusal::CardSpans));
        let p = d.plan();
        assert!(p.is_identity());
        assert_eq!(
            p.firsts(),
            firsts.as_slice(),
            "card spans' own shift stands as it is"
        );
        assert_eq!(p.cuts(), &[] as &[usize]);
    }

    #[test]
    fn one_probe_at_every_segment_boundary() {
        // A submission of the shape `host.rs` builds: the timeline's stamp
        // list, our steps, a prelude, the title's list, the compare, the
        // timeline's other list.
        let segments = [
            seg(0, Other),
            seg(1, Steps),
            seg(2, Prelude),
            seg(3, Title),
            seg(4, Compare),
            seg(5, Other),
        ];
        let firsts = [2usize];
        let s = shape(6, &segments, &firsts, &[]);
        let d = plan(&s, on());
        assert_eq!(d.refusal(), None);
        let p = d.plan();
        assert!(d.probed());
        // S + 1 probes for S segments, one shared at each boundary.
        assert_eq!(p.roles().len(), 6);
        assert_eq!(p.probes(), 7);
        assert_eq!(
            p.slots(),
            [
                Slot::Probe,
                Slot::Real(0),
                Slot::Probe,
                Slot::Real(1),
                Slot::Probe,
                Slot::Real(2),
                Slot::Probe,
                Slot::Real(3),
                Slot::Probe,
                Slot::Real(4),
                Slot::Probe,
                Slot::Real(5),
                Slot::Probe
            ]
            .as_slice()
        );
        assert_eq!(
            p.roles(),
            [Other, Steps, Prelude, Title, Compare, Other].as_slice()
        );
        assert_eq!(p.before(), [0usize, 1, 2, 3, 4, 5, 6].as_slice());
    }

    #[test]
    fn real_lists_keep_their_order_and_every_cut() {
        // Four runs, each a prelude and its title's list, cut before run 2.
        let segments: Vec<Segment> = (0..8)
            .map(|i| seg(i, if i % 2 == 0 { Prelude } else { Title }))
            .collect();
        let firsts = [0usize, 2, 4, 6];
        let parts = [2usize];
        let s = shape(8, &segments, &firsts, &parts);
        let today = cuts_of(&s);
        assert_eq!(today, vec![4], "the cut as the submission makes it today");
        let d = plan(&s, on());
        let p = d.plan();
        assert_eq!(p.probes(), 9);
        assert_eq!(
            p.real_order(),
            (0..8).collect::<Vec<_>>(),
            "the real lists are in the order they were"
        );
        assert_eq!(
            p.cuts().len(),
            today.len(),
            "one cut, so two calls, as today"
        );
        let calls = p.calls();
        assert_eq!(calls.len(), 2);
        assert!(
            calls.iter().all(|call| !call.is_empty()),
            "no call is empty"
        );
        let real_in = |call: &Range<usize>| {
            p.slots()[call.clone()]
                .iter()
                .filter_map(|s| match s {
                    Slot::Real(i) => Some(*i),
                    Slot::Probe => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            real_in(&calls[0]),
            vec![0, 1, 2, 3],
            "the first call carries what it carried"
        );
        assert_eq!(real_in(&calls[1]), vec![4, 5, 6, 7], "and the second");
        assert!(
            !p.slots()
                .windows(2)
                .any(|w| w[0] == Slot::Probe && w[1] == Slot::Probe),
            "two probes are never adjacent: neither could time anything"
        );
        assert_eq!(
            p.roles().len() + 1,
            p.probes(),
            "S + 1 probes bound S intervals"
        );
    }

    #[test]
    fn firsts_shift_by_the_probes_before_them() {
        let firsts = [1usize, 3];
        let s = shape(4, &FOUR, &firsts, &[]);
        let p = plan(&s, on()).into_plan();
        // 0 P, 1 R0, 2 P, 3 R1, 4 P, 5 R2, 6 P, 7 R3, 8 P.
        assert_eq!(p.firsts(), [3usize, 7].as_slice());
        // A run whose lists begin at the first list sits behind the front probe.
        let at_start = [0usize, 2];
        let s = shape(4, &FOUR, &at_start, &[]);
        assert_eq!(plan(&s, on()).plan().firsts(), [1usize, 5].as_slice());
    }

    #[test]
    fn a_cut_keeps_the_probe_that_closes_it() {
        // Two runs of a prelude and a list each, cut before the second: the
        // probe that ends the first run's list belongs to the first call.
        let segments: Vec<Segment> = (0..4)
            .map(|i| seg(i, if i % 2 == 0 { Prelude } else { Title }))
            .collect();
        let firsts = [0usize, 2];
        let parts = [1usize];
        let s = shape(4, &segments, &firsts, &parts);
        let p = plan(&s, on()).into_plan();
        let calls = p.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            p.slots()[calls[0].clone()].last(),
            Some(&Slot::Probe),
            "the closing probe stays in the call it closes"
        );
        assert_eq!(
            p.slots()[calls[1].start],
            Slot::Real(2),
            "and the next call begins with the real list"
        );
    }

    #[test]
    fn empty_segments_share_one_probe_and_are_not_counted() {
        // A title list and the compare at the same place: the title's segment
        // holds no list, so it gets no interval (and no zero-cost claim).
        let segments = [seg(0, Steps), seg(2, Title), seg(2, Compare)];
        let s = shape(3, &segments, &[0usize], &[]);
        let p = plan(&s, on()).into_plan();
        assert_eq!(
            p.slots(),
            [
                Slot::Probe,
                Slot::Real(0),
                Slot::Real(1),
                Slot::Probe,
                Slot::Real(2),
                Slot::Probe
            ]
            .as_slice()
        );
        assert_eq!(p.roles(), [Steps, Compare].as_slice());
        assert_eq!(p.probes(), 3);
    }

    #[test]
    fn marks_that_do_not_cover_the_lists_refuse() {
        // A leading region with no role: attributing it to the first segment
        // would be a guess.
        let gap = [seg(1, Title)];
        let s = shape(3, &gap, &[0usize], &[]);
        let d = plan(&s, on());
        assert_eq!(d.refusal(), Some(Refusal::Uncovered));
        assert!(d.plan().is_identity());

        let none: [Segment; 0] = [];
        let s = shape(3, &none, &[0usize], &[]);
        assert_eq!(plan(&s, on()).refusal(), Some(Refusal::Uncovered));

        // Out of order, or past the end.
        let descending = [seg(2, Title), seg(1, Steps)];
        let past_end = [seg(0, Steps), seg(5, Compare)];
        for segments in [descending.as_slice(), past_end.as_slice()] {
            let s = shape(3, segments, &[0usize], &[]);
            assert_eq!(
                plan(&s, on()).refusal(),
                Some(Refusal::Malformed),
                "{segments:?}"
            );
        }
        // A run that begins past the end.
        let four = [seg(0, Title)];
        let s = shape(3, &four, &[9usize], &[]);
        assert_eq!(plan(&s, on()).refusal(), Some(Refusal::Malformed));
    }

    #[test]
    fn nothing_to_attribute_is_its_own_refusal() {
        let none: [Segment; 0] = [];
        let s = shape(0, &none, &[], &[]);
        let d = plan(&s, on());
        assert_eq!(d.refusal(), Some(Refusal::Empty));
        assert!(d.plan().is_identity());
    }

    #[test]
    fn an_unfunded_plan_is_the_identity() {
        let firsts = [1usize, 3];
        let parts = [1usize];
        let s = shape(4, &FOUR, &firsts, &parts);
        // Four segments want five probes.
        let d = plan(&s, Offer { budget: 4, ..on() });
        assert_eq!(d.refusal(), Some(Refusal::Unfunded));
        let p = d.plan();
        assert!(p.is_identity());
        assert_eq!(p.firsts(), firsts.as_slice());
        assert_eq!(p.cuts(), [3usize].as_slice());
    }

    #[test]
    fn a_short_pool_takes_nothing() {
        let mut pool = Pool::new(4);
        assert_eq!(pool.take(3, 0, 10), Ok(vec![0, 1, 2]));
        let before = pool.clone();
        assert_eq!(pool.take(2, 0, 11), Err(Refusal::Unfunded));
        assert_eq!(pool, before, "a refused take stamps no slot");
        assert_eq!(pool.budget(0, 11), 1, "the one free slot is still counted");
        assert_eq!(pool.take(1, 0, 11), Ok(vec![3]));
    }

    #[test]
    fn a_probe_is_only_free_after_its_results_are_read() {
        // The card's fence passing is not the release. Until the
        // submission's numbers have been read it still owns its probe, and
        // handing that probe to another submission would make the first read
        // the second's ticks — a wrong number, not a lost one.
        let mut pool = Pool::new(1);
        assert_eq!(pool.take(1, 0, 10), Ok(vec![0]));
        assert_eq!(pool.fence(0), 10);
        for completed in [0, 8, 9, 10, 11, u64::MAX - 1] {
            assert_eq!(
                pool.take(1, completed, 12),
                Err(Refusal::Unfunded),
                "completed {completed}"
            );
            assert_eq!(
                pool.budget(completed, 12),
                0,
                "an unread probe is not free at completed {completed}"
            );
            assert_eq!(pool.fence(0), 10, "an unread slot keeps its fence");
        }
        // Read, then given back: free at once, and nothing else was.
        pool.give_back(&[0]);
        assert_eq!(pool.fence(0), 0);
        assert_eq!(pool.budget(0, 12), 1);
        assert_eq!(pool.take(1, 0, 12), Ok(vec![0]));
    }

    #[test]
    fn device_loss_never_authorizes_a_probe() {
        let mut pool = Pool::new(2);
        assert_eq!(pool.take(2, 0, 10), Ok(vec![0, 1]));
        let before = pool.clone();
        assert_eq!(pool.budget(u64::MAX, 11), 0);
        assert_eq!(pool.take(1, u64::MAX, 11), Err(Refusal::DeviceLost));
        assert_eq!(pool, before);
        // Nor is a target that is not a fence value reservable.
        assert_eq!(pool.take(1, 10, 0), Err(Refusal::NoFence));
        assert_eq!(pool.take(1, 10, u64::MAX), Err(Refusal::NoFence));
        assert_eq!(pool, before);
    }

    #[test]
    fn the_target_is_the_last_signal_of_the_submission() {
        // Late: one signal behind everything.
        assert_eq!(final_target(41, 1), Some(42));
        // Sync: one signal per call, so the last of three.
        assert_eq!(final_target(41, 3), Some(44));
        assert_ne!(
            final_target(41, 3),
            Some(42),
            "never submitted + 1 on the sync path"
        );
        // A submission with no call to signal has no fence to read after.
        assert_eq!(final_target(41, 0), None);
        assert_eq!(final_target(u64::MAX - 1, 2), None);
        assert_eq!(final_target(0, 0), None);
    }

    #[test]
    fn an_unread_probe_stays_owned_whatever_the_fence_says() {
        // Two submissions sent at ten, the first signalled at 11 and the
        // second, of three calls, at 13. Neither probe is free once its fence
        // passes: each is still its submission's until that submission has
        // read it.
        let mut pool = Pool::new(2);
        let one = final_target(10, 1).expect("late");
        let three = final_target(10, 3).expect("sync");
        assert_eq!((one, three), (11, 13));
        assert_eq!(pool.take(1, 10, one), Ok(vec![0]));
        assert_eq!(pool.take(1, 10, three), Ok(vec![1]));
        for completed in [10, one, 12, three, 14, u64::MAX - 1] {
            assert_eq!(pool.budget(completed, 15), 0, "completed {completed}");
            assert_eq!(
                pool.take(2, completed, 15),
                Err(Refusal::Unfunded),
                "completed {completed}"
            );
        }
        // One of them read and given back: exactly that one comes back, and
        // the other stays where its submission left it.
        pool.give_back(&[0]);
        assert_eq!(pool.budget(14, 15), 1);
        assert_eq!(pool.take(1, 14, 15), Ok(vec![0]));
        assert_eq!(pool.take(1, 14, 16), Err(Refusal::Unfunded));
        assert_eq!(
            pool.fence(1),
            three,
            "the unread probe is still the second submission's"
        );
    }

    #[test]
    fn the_planner_and_the_pool_agree_on_s_plus_one() {
        let segments = [
            seg(0, Steps),
            seg(1, Prelude),
            seg(2, Title),
            seg(3, Compare),
        ];
        let s = shape(4, &segments, &[1usize], &[]);
        let mut pool = Pool::new(8);
        let target = final_target(0, 1).expect("late");
        let d = plan(
            &s,
            Offer {
                budget: pool.budget(0, target),
                ..on()
            },
        );
        assert!(d.probed());
        assert_eq!(d.plan().probes(), 5);
        assert_eq!(
            pool.take(d.plan().probes(), 0, target),
            Ok(vec![0, 1, 2, 3, 4])
        );
        // The next submission cannot be planned: three free is not five.
        let next = final_target(1, 1).expect("late");
        let d = plan(
            &s,
            Offer {
                budget: pool.budget(target, next),
                ..on()
            },
        );
        assert_eq!(d.refusal(), Some(Refusal::Unfunded));
        // Given back, the first five are free again.
        pool.give_back(&[0, 1, 2, 3, 4]);
        let d = plan(
            &s,
            Offer {
                budget: pool.budget(target, next),
                ..on()
            },
        );
        assert!(d.probed());
    }

    #[test]
    fn intervals_add_up_per_role() {
        let mut t = Totals::default();
        t.add(&[Title, Prelude, Compare], &[1000, 1100, 1150, 1200])
            .expect("three intervals");
        assert_eq!(
            (t.ticks(Title), t.ticks(Prelude), t.ticks(Compare)),
            (100, 50, 50)
        );
        assert_eq!(
            (t.segments(Title), t.segments(Prelude), t.segments(Compare)),
            (1, 1, 1)
        );
        assert_eq!(
            (t.measured(), t.lost(), t.whole(), t.between()),
            (1, 0, 200, 0)
        );
        assert_eq!(t.unaccounted(), 0);
        // A submission that began before the last one ended: the part before
        // that end is the last one's, as `spans.rs` counts it.
        t.add(&[Title], &[1180, 1250]).expect("one interval");
        assert_eq!(t.ticks(Title), 170);
        assert_eq!((t.whole(), t.between(), t.lost()), (250, 0, 0));
        // With nothing overlapping, the roles are the measured time, and the
        // gap between two submissions is outside it (neither a role's nor
        // hidden in one).
        let mut u = Totals::default();
        u.add(&[Title, Prelude], &[10, 20, 30])
            .expect("two intervals");
        u.add(&[Compare], &[40, 80]).expect("one interval");
        let roles = u.ticks(Title) + u.ticks(Prelude) + u.ticks(Compare);
        assert_eq!(roles, u.whole());
        assert_eq!(u.between(), 10);
        assert_eq!(u.unaccounted(), 0);
    }

    #[test]
    fn a_submission_wholly_inside_the_last_one_adds_no_whole_time() {
        let mut t = Totals::default();
        t.add(&[Title], &[100, 200]).expect("the first span");
        t.add(&[Title], &[120, 140]).expect("wholly inside it");
        assert_eq!((t.whole(), t.between(), t.last_end), (100, 0, 200));
        assert_eq!(t.ticks(Title), 120, "the role still counts its queue intervals");
    }

    #[test]
    fn unwritten_and_backwards_samples_are_lost_not_zero_cost() {
        let mut t = Totals::default();
        // A probe the card did not write.
        t.add(&[Title], &[0, 0]).expect("one interval");
        assert_eq!((t.ticks(Title), t.segments(Title), t.lost()), (0, 0, 1));
        assert_eq!((t.measured(), t.whole()), (1, 0));
        // One interval lost between two good ones: the residual is visible,
        // not spread over the roles.
        t.add(&[Title, Prelude], &[100, 0, 140])
            .expect("two intervals");
        assert_eq!((t.ticks(Title), t.ticks(Prelude)), (0, 0));
        assert_eq!(t.lost(), 3);
        assert_eq!(t.whole(), 40);
        assert_eq!(
            t.unaccounted(),
            40,
            "the interval nobody could read is shown, not given to a role"
        );
        // End before start.
        t.add(&[Compare], &[300, 200]).expect("one interval");
        assert_eq!((t.ticks(Compare), t.lost()), (0, 4));
        assert_eq!(t.whole(), 40, "a backwards pair adds no time");
    }

    #[test]
    fn a_sample_that_does_not_match_its_roles_changes_nothing() {
        let mut t = Totals::default();
        let before = t;
        assert_eq!(t.add(&[Title, Prelude], &[10, 20]), Err(Why::Mismatch));
        assert_eq!(t, before);
        assert_eq!(t.add(&[Title], &[10, 20, 30]), Err(Why::Mismatch));
        assert_eq!(t, before);
    }

    #[test]
    fn a_submission_is_consumed_once_not_once_per_run() {
        // One submission of two title runs: one set of probes, two intervals of
        // the same role — not one reading per run.
        let mut reserved = Reserved::new(vec![0, 1, 2], vec![Title, Title], 11);
        let mut book = Book::default();
        assert_eq!(
            reserved
                .read(11, &[100, 150, 400], &mut book)
                .map(<[usize]>::to_vec),
            Ok(vec![0, 1, 2])
        );
        assert_eq!(book.totals().ticks(Title), 300);
        assert_eq!(book.totals().segments(Title), 2);
        assert_eq!(book.totals().measured(), 1);
        assert!(reserved.is_taken());
        // However many landing paths walk the flight, the second read has
        // nothing to add.
        for completed in [11, 12] {
            assert_eq!(
                reserved.read(completed, &[100, 150, 400], &mut book),
                Err(Why::AlreadyRead)
            );
        }
        assert_eq!(book.totals().ticks(Title), 300);
        assert_eq!(book.totals().measured(), 1);
    }

    #[test]
    fn a_read_waits_for_the_submissions_own_fence() {
        let mut reserved = Reserved::new(vec![0, 1], vec![Title], 11);
        let mut book = Book::default();
        assert_eq!(reserved.read(10, &[100, 200], &mut book), Err(Why::Pending));
        assert!(
            !reserved.is_taken(),
            "a read refused for its fence consumes nothing"
        );
        assert_eq!(book.totals().measured(), 0);
        assert_eq!(reserved.read(11, &[100], &mut book), Err(Why::Short));
        assert!(!reserved.is_taken(), "nor does one given too few ticks");
        assert_eq!(
            reserved
                .read(11, &[100, 200], &mut book)
                .map(<[usize]>::to_vec),
            Ok(vec![0, 1])
        );
        assert_eq!(book.totals().ticks(Title), 100);
    }

    #[test]
    fn a_submission_without_probes_is_unmeasured_and_never_a_role() {
        let segments = [seg(0, Steps), seg(1, Title)];
        let s = shape(2, &segments, &[1usize], &[]);
        let mut book = Book::default();
        let d = plan(&s, Offer { budget: 0, ..on() });
        book.note(&d);
        assert_eq!(d.refusal(), Some(Refusal::Unfunded));
        assert_eq!(
            (book.offered(), book.probed(), book.refused_total()),
            (1, 0, 1)
        );
        assert_eq!(book.refused(Refusal::Unfunded), 1);
        // The work the drawing queue's intervals cannot see is counted apart.
        book.unclear(Unmeasured::CopyQueue);
        book.unclear(Unmeasured::Present);
        for role in Role::ALL {
            assert_eq!(
                book.totals().ticks(role),
                0,
                "{} is never guessed",
                role.name()
            );
            assert_eq!(book.totals().segments(role), 0);
        }
        assert_eq!(book.totals().measured(), 0);
        assert_eq!(book.unmeasured(Unmeasured::CopyQueue), 1);
        assert_eq!(book.unmeasured(Unmeasured::Present), 1);
        assert_eq!(book.unmeasured(Unmeasured::Fetch), 0);
        assert_eq!(book.probed() + book.refused_total(), book.offered());
    }

    #[test]
    fn roles_keep_the_order_of_the_lists_timed() {
        // `copystat::Timed::index`: Prelude 0, Title 1, Steps 2, Compare 3,
        // Other 4 — the arrays on both sides must agree.
        for (i, role) in Role::ALL.iter().enumerate() {
            assert_eq!(role.index(), i, "{}", role.name());
            assert_eq!(Role::of_index(i), Some(*role));
        }
        assert_eq!(Role::of_index(Role::COUNT), None);
    }

    #[test]
    fn the_timing_run_is_refused_rather_than_regrouped() {
        // `VICTORY_GPU_TIMING` sends each mark's group on its own: the array it
        // sends is not the order a plan describes, so nothing is inserted and
        // its grouping stays exactly as it is.
        let firsts = [1usize, 3];
        let s = shape(4, &FOUR, &firsts, &[]);
        let d = plan(
            &s,
            Offer {
                timing: true,
                ..on()
            },
        );
        assert_eq!(d.refusal(), Some(Refusal::Timing));
        assert!(!d.probed());
        assert!(d.plan().is_identity());
        assert_eq!(d.plan().firsts(), firsts.as_slice());
        // Card spans wins when both are on: it changes the array itself, so
        // that is the one to name.
        let d = plan(
            &s,
            Offer {
                timing: true,
                card_spans: true,
                ..on()
            },
        );
        assert_eq!(d.refusal(), Some(Refusal::CardSpans));
    }

    #[test]
    fn feeding_the_book_directly_keeps_it_adding_up() {
        // A caller that reserves after planning counts each submission once,
        // through the same two doors `note` uses.
        let s = shape(4, &FOUR, &[1usize, 3], &[]);
        let mut book = Book::default();
        book.note(&plan(&s, on()));
        book.note_refused(Refusal::Unfunded);
        book.note_probed();
        assert_eq!(
            (book.offered(), book.probed(), book.refused_total()),
            (3, 2, 1)
        );
        assert_eq!(book.refused(Refusal::Unfunded), 1);
        assert_eq!(book.refused(Refusal::DeviceLost), 0);
    }

    #[test]
    fn the_line_names_every_role_and_says_what_it_does_not_measure() {
        // 1000 ticks a millisecond, two frames: 2000 ticks of one title
        // interval is 1.00 ms a frame.
        let mut book = Book::default();
        book.note_probed();
        book.totals
            .add(&[Title], &[1000, 3000])
            .expect("one interval");
        let text = line(&book, 1000.0, 2.0, 0).expect("something was measured");
        assert!(
            text.contains("title lists 1.00 ms/frame in 1 segments"),
            "{text}"
        );
        assert!(
            text.contains("compares 0.00 ms/frame in 0 segments"),
            "{text}"
        );
        assert!(
            text.contains("1 submissions measured, 0 not attributed (none)"),
            "{text}"
        );
        assert!(text.contains("unaccounted 0.00 ms/frame of 1.00"), "{text}");
        assert!(text.contains("0 samples not read"), "{text}");
        assert!(text.contains("0 landed with their probes unread"), "{text}");
        // The work it cannot see is named, not left out.
        assert!(text.contains("not measured here:"), "{text}");
        for what in Unmeasured::ALL {
            assert!(
                text.contains(what.name()),
                "{} missing: {text}",
                what.name()
            );
        }
        // And in that clause only: no "idle", no "zero", no rate.
        let coverage = text.split("not measured here:").nth(1).expect("coverage");
        for word in ["idle", "zero", "fps", "FPS", "frame rate"] {
            assert!(!coverage.contains(word), "{word} in {coverage}");
        }
        assert!(!text.contains("fps") && !text.contains("FPS"));
    }

    #[test]
    fn the_line_shows_the_residual_rather_than_spreading_it() {
        // A probe the card did not write between two it did: two losses, no
        // role's time, and the span still counted (as unaccounted).
        let mut book = Book::default();
        book.note_probed();
        book.totals
            .add(&[Title, Title], &[1000, 0, 3000])
            .expect("two intervals");
        let text = line(&book, 1000.0, 1.0, 0).expect("measured");
        assert!(text.contains("2 samples not read"), "{text}");
        assert!(
            text.contains("unaccounted 2.00 ms/frame of 2.00 measured"),
            "{text}"
        );
        assert!(
            text.contains("title lists 0.00 ms/frame in 0 segments"),
            "{text}"
        );
    }

    #[test]
    fn a_window_with_nothing_to_say_is_silent() {
        let book = Book::default();
        assert_eq!(line(&book, 1000.0, 2.0, 0), None);
        // A submission that landed with its probes unread is worth a line even
        // when nothing was measured.
        let text = line(&book, 1000.0, 2.0, 1).expect("a drop is said");
        assert!(text.contains("1 landed with their probes unread"), "{text}");
    }

    #[test]
    fn every_reason_says_why_distinctly() {
        for (i, what) in Refusal::ALL.iter().enumerate() {
            assert_eq!(what.index(), i);
            assert!(!what.why().is_empty());
            for other in &Refusal::ALL[i + 1..] {
                assert_ne!(what.why(), other.why(), "two reasons read the same");
            }
        }
        for (i, what) in Unmeasured::ALL.iter().enumerate() {
            assert_eq!(what.index(), i);
            assert!(!what.name().is_empty());
        }
    }
}
