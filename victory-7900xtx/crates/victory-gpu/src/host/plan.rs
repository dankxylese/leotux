//! A submission's refreshes ahead of its steps, as T003 specifies them: one slot
//! a host copy, a slot's runs done one after another in one job, and a point of
//! use that joins the copy's whole slot before it claims anything
//! (`docs/knowledge-base/t003-refresh-readiness.md` §6, §7, §10 R1–R6, §11).
//!
//! The plan is made by `Batch::refresh_ahead_plan` (the planning half of
//! `Batch::refresh_ahead`: it touches no copy and writes no memo), run by the
//! `victory-plan` thread (`host/beside.rs`), and resolved at each point of use
//! by `Batch::resolve` — the flush of one copy, the flush of all, or the
//! end-of-walk net (`Batch::resolve_all`).
//!
//! - **Publication is per run:** a slot's `done` is release-stored after each
//!   run returns, and every waiter is woken then (§6).
//! - **Consumption is per copy:** a point of use joins the copy's **whole**
//!   slot, never a prefix of it (§10, R1) — slots run on several threads, and a
//!   second `Shadow::update` of one copy must never be in the air (§10, R3;
//!   run27's freeze, `runs-hang.md`).
//! - **A departure is repaired, not validated:** each slot records the copy's
//!   `pending_epoch` when the plan is made; a point of use that finds it moved
//!   claims nothing, and the caller's plain `Shadow::update` copies the bytes
//!   the landing left (§10, R2).
//! - **A run that panics fails the plan,** and the submission fails loudly
//!   rather than use a copy whose notes may have been raised for bytes it did
//!   not take (§5, fact 2; §9).

use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use super::Runs;
use crate::shadow::Shadow;

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a plan is doing (§11.1: `Queued | Running | Done | Failed | Voided`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PlanState {
    /// Made, not begun: the worker has not popped it, or could not be made.
    Queued,
    /// A worker is doing its slots.
    Running,
    /// Every slot's runs completed.
    Done,
    /// A run (or the plan's own bookkeeping) panicked: the slots that had not
    /// finished are failed, and every waiter was woken (§9).
    Failed,
    /// The submission's steps write title memory, which no claim survives
    /// (`Batch::title_written`): voided **and joined** (§10, R1).
    Voided,
}

/// What a point of use found for a copy (§10, R1–R2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Resolved {
    /// Every run of the copy is over and its declared set did not move since
    /// the plan: the spans `Runs::holds` covers were refreshed ahead.
    Claimed,
    /// The copy's declared set moved since the plan, or a run of it did not
    /// finish: claim nothing of it, and let the caller's plain
    /// `Shadow::update` refresh its spans (§10, R2).
    Refused,
    /// The plan holds no run of the copy.
    Absent,
}

impl Resolved {
    /// The slot's record of this answer (0: not resolved yet).
    fn code(self) -> u8 {
        match self {
            Resolved::Claimed => 1,
            Resolved::Refused => 2,
            Resolved::Absent => 0,
        }
    }

    fn of(code: u8) -> Resolved {
        match code {
            1 => Resolved::Claimed,
            2 => Resolved::Refused,
            _ => Resolved::Absent,
        }
    }
}

/// One copy's runs in a plan: the unit of publication (§6) and of a claim.
pub(crate) struct Slot {
    shadow: Arc<Shadow>,
    /// The copy's runs, in address order and disjoint, done one after another
    /// in one job (§7).
    runs: Runs,
    /// Runs of this slot completed, monotone: a release store after each run,
    /// so a reader that sees this many has seen that many runs' bytes.
    done: AtomicU32,
    /// The copy's `pending_epoch` when the plan was made (§10, R2): the run
    /// describes the copy it ran on only while this still matches.
    pending_epoch: u32,
    /// What this slot's point of use decided, once: a second use is answered as
    /// the first was, and the net counts only the slots nothing reached.
    resolved: AtomicU8,
}

impl Slot {
    /// The copy this slot refreshes.
    pub(crate) fn shadow(&self) -> &Arc<Shadow> {
        &self.shadow
    }

    /// The copy's runs, in address order.
    pub(crate) fn runs(&self) -> &Runs {
        &self.runs
    }

    /// Runs of the slot that have completed.
    pub(crate) fn done(&self) -> u32 {
        self.done.load(Ordering::Acquire)
    }

    /// The copy's declared set's generation when the plan was made.
    pub(crate) fn pending_epoch(&self) -> u32 {
        self.pending_epoch
    }

    /// Every run of the copy is over.
    fn complete(&self) -> bool {
        self.done() as usize >= self.runs.0.len()
    }
}

/// A submission's refreshes ahead of its steps: one slot a copy, one job a
/// slot, and a join and a claim a copy (§11.1).
pub(crate) struct Plan {
    /// One slot a copy, in the order `Batch::by_copy` gives them: that of each
    /// copy's first touch.
    slots: Vec<Slot>,
    /// Each copy (by `Arc` address) to its slot: a submission's steps ask for
    /// a copy thousands of times, and a plan holds the copies its shaders
    /// write.
    at: super::ByCopy<u32>,
    state: Mutex<PlanState>,
    /// Signalled when a slot's run completes and when the plan ends: a waiter
    /// that joined a slot is woken by either, and a failed plan wakes every
    /// waiter (§9). Always told with `state`'s lock held, so a waiter that
    /// looked and found its slot unfinished cannot miss the wake.
    ended: Condvar,
}

impl Plan {
    /// A plan of `entries`, one slot a copy. `entries` must hold a copy once —
    /// as `Batch::by_copy` gives them: two slots of one copy would be two
    /// `Shadow::update`s of it, which R3 forbids (§7).
    pub(crate) fn of(entries: Vec<(Arc<Shadow>, Runs)>) -> Arc<Plan> {
        let mut at: super::ByCopy<u32> = super::ByCopy::default();
        for (i, (shadow, _)) in entries.iter().enumerate() {
            let fresh = at.insert(Arc::as_ptr(shadow) as usize, i as u32).is_none();
            debug_assert!(fresh, "a plan holds one slot a copy (§7, R3)");
        }
        crate::host::plan_count(0, entries.len() as u64);
        Arc::new(Plan {
            slots: entries
                .into_iter()
                .map(|(shadow, runs)| Slot {
                    pending_epoch: shadow.pending_epoch(),
                    done: AtomicU32::new(0),
                    resolved: AtomicU8::new(0),
                    shadow,
                    runs,
                })
                .collect(),
            at,
            state: Mutex::new(PlanState::Queued),
            ended: Condvar::new(),
        })
    }

    /// How many copies the plan holds.
    pub(crate) fn slots(&self) -> usize {
        self.slots.len()
    }

    /// What the plan is doing.
    pub(crate) fn state(&self) -> PlanState {
        *lock(&self.state)
    }

    /// The slot of `shadow`, if the plan holds one.
    pub(crate) fn slot(&self, shadow: &Arc<Shadow>) -> Option<&Slot> {
        self.at.get(&(Arc::as_ptr(shadow) as usize)).map(|&i| &self.slots[i as usize])
    }

    /// Runs of `shadow`'s slot that have completed, if the plan holds one.
    pub(crate) fn done_runs(&self, shadow: &Arc<Shadow>) -> Option<u32> {
        self.slot(shadow).map(Slot::done)
    }

    /// Does the plan's work: each slot's runs in order, one number a slot on
    /// `crate::shadow::wide_each`, each run behind its own `catch_unwind` so a
    /// panicking run fails the plan and wakes every waiter instead of hanging
    /// the joiner (§9); `Running`, then `Done` or `Failed`.
    ///
    /// Called by the plan worker, or where a plan nobody began is joined (§9);
    /// only the caller that moved `Queued` to `Running` does the work.
    pub(crate) fn run(self: &Arc<Self>) {
        {
            let mut state = lock(&self.state);
            if *state != PlanState::Queued {
                return;
            }
            *state = PlanState::Running;
        }
        #[cfg(feature = "diagnostics")]
        let began = std::time::Instant::now();
        let started = std::time::Instant::now();
        let before = crate::host::PREPARING[0].load(Ordering::Relaxed);
        // Keep the plan alive until every number handed out has completed.
        // One number is one slot, and a slot's runs are one job: nothing here
        // touches one copy twice at once (§7, R3).
        let me = self.clone();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::shadow::wide_each(self.slots.len(), move |i| me.slot_runs(i));
        }));
        #[cfg(feature = "diagnostics")]
        crate::host::plan_work(began.elapsed().as_nanos() as u64);
        // (The slots' updates counted their own time, across threads: what is
        // counted here is the wall time the plan took, as `Batch::refresh_ahead`
        // does for its spread — the frame line's refresh term is one thread's.)
        let took = started.elapsed();
        let summed = crate::host::PREPARING[0].load(Ordering::Relaxed).saturating_sub(before);
        crate::host::PREPARING[0].fetch_sub(summed.saturating_sub(took.as_micros() as u64), Ordering::Relaxed);
        let mut state = lock(&self.state);
        if ran.is_err() {
            // (The plan's own bookkeeping went: nothing of it may be claimed.)
            *state = PlanState::Failed;
        } else if *state == PlanState::Running {
            *state = PlanState::Done;
        }
        if *state == PlanState::Failed {
            // (One a **plan**, however many of its runs panicked — `slot_runs`
            // fails the plan too, and counting there told a two-slot plan's one
            // failure as two.)
            crate::host::plan_count(3, 1);
        }
        self.ended.notify_all();
    }

    /// One slot's runs, in order, on the thread that took the slot's number: a
    /// run that panics fails the plan — there is nothing to be claimed of a copy
    /// whose notes may have been raised for bytes it did not take (§5, fact 2) —
    /// and stops the slot's later runs.
    fn slot_runs(&self, i: usize) {
        let slot = &self.slots[i];
        for (n, (from, to)) in slot.runs.iter().enumerate() {
            if *lock(&self.state) != PlanState::Running {
                return;
            }
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // (Test builds: a test may hold this run, or make it panic.)
                #[cfg(test)]
                gate::at(slot, n);
                super::Batch::update(&slot.shadow, from, to);
            }));
            if ran.is_err() {
                *lock(&self.state) = PlanState::Failed;
                self.tell();
                return;
            }
            slot.done.store((n + 1) as u32, Ordering::Release);
            self.tell();
        }
    }

    /// Wakes every waiter: taken with `state`'s lock, so a waiter that looked
    /// and found the slot unfinished cannot miss it.
    fn tell(&self) {
        let _state = lock(&self.state);
        self.ended.notify_all();
    }

    /// Joins `shadow`'s **whole** slot (§10, R1) and resolves its claim: every
    /// run of the copy has finished or failed first — never only the runs the
    /// caller needs — and then the copy's declared set's generation decides
    /// between `Claimed` and `Refused` (§10, R2).
    pub(crate) fn resolve(self: &Arc<Self>, shadow: &Arc<Shadow>) -> Resolved {
        let Some(&i) = self.at.get(&(Arc::as_ptr(shadow) as usize)) else {
            return Resolved::Absent;
        };
        let i = i as usize;
        let recorded = self.slots[i].resolved.load(Ordering::Acquire);
        if recorded != 0 {
            // (A second use of the copy is answered as the first was.)
            return Resolved::of(recorded);
        }
        #[cfg(feature = "diagnostics")]
        let began = std::time::Instant::now();
        #[cfg(feature = "diagnostics")]
        let left = (self.slots[i].runs.0.len() as u32).saturating_sub(self.slots[i].done());
        self.join(i);
        #[cfg(feature = "diagnostics")]
        {
            crate::host::plan_count(6, 1);
            crate::host::plan_count(7, began.elapsed().as_nanos() as u64);
            if left != 0 {
                // (The runs still to do when a caller first resolved the copy:
                // how much of the plan's work a use really had to wait for.)
                crate::host::plan_count(8, left as u64);
            }
        }
        let slot = &self.slots[i];
        let resolved = if slot.complete() && shadow.pending_epoch() == slot.pending_epoch {
            Resolved::Claimed
        } else {
            Resolved::Refused
        };
        slot.resolved.store(resolved.code(), Ordering::Release);
        crate::host::plan_count(resolved.code() as usize, 1);
        resolved
    }

    /// Waits until `i`'s runs are all over, the plan ended, or its work is done:
    /// a plan nobody began is run where it is joined (§9).
    fn join(self: &Arc<Self>, i: usize) {
        let mut state = lock(&self.state);
        loop {
            if self.slots[i].complete() || matches!(*state, PlanState::Done | PlanState::Failed | PlanState::Voided) {
                return;
            }
            if *state == PlanState::Queued {
                drop(state);
                self.run();
                state = lock(&self.state);
                continue;
            }
            state = self.ended.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Joins every slot no point of use reached and returns how many: the net
    /// that keeps a plan from outliving its submission (§11.2 step 9). On a
    /// normal submission this is 0, and `Host::submit` asserts it.
    pub(crate) fn resolve_all(self: &Arc<Self>) -> usize {
        let mut joined = 0;
        for slot in &self.slots {
            if slot.resolved.load(Ordering::Acquire) != 0 {
                continue;
            }
            let _ = self.resolve(&slot.shadow);
            crate::host::plan_count(5, 1);
            joined += 1;
        }
        joined
    }

    /// Voids the plan and joins it: a void cannot cancel work already running,
    /// so nothing of any copy may be left in the air (§10, R1; §11.2 step 4).
    pub(crate) fn void_and_join(self: &Arc<Self>) {
        {
            let mut state = lock(&self.state);
            match *state {
                // (Never begun: there is nothing in the air to wait for.)
                PlanState::Queued => {
                    *state = PlanState::Voided;
                    self.ended.notify_all();
                    return;
                }
                PlanState::Running => {}
                PlanState::Done => {
                    *state = PlanState::Voided;
                    self.ended.notify_all();
                    return;
                }
                PlanState::Failed | PlanState::Voided => return,
            }
        }
        for i in 0..self.slots.len() {
            self.join(i);
        }
        let mut state = lock(&self.state);
        if *state != PlanState::Failed {
            *state = PlanState::Voided;
        }
        self.ended.notify_all();
    }
}

/// A rendezvous a test holds one of a plan's runs at — T003 §12's "one
/// artificially slow" copy, and its panicking run. Compiled only into test
/// builds, and consulted by `Plan::slot_runs` before each run; not armed, [`at`]
/// does nothing.
#[cfg(test)]
pub(crate) mod gate {
    use std::sync::{Condvar, Mutex, OnceLock};

    use super::Slot;
    use crate::shadow::Shadow;

    /// What a held run does when the test lets it go.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Hold {
        /// Waits at the gate until `Held::release`, then goes on with its run.
        Block,
        /// Waits at the gate until `Held::release`, then panics where it
        /// stands: the thread that took the run dies out of `Plan::slot_runs`,
        /// as one whose `Shadow::update` fails does. Only the plan's per-run
        /// guard stops that from taking `wide`'s job count with it.
        Panic,
    }

    struct Armed {
        copy: usize,
        run: usize,
        hold: Hold,
        reached: bool,
        released: bool,
        /// The thread that took the run, once one is at the gate: what tells a
        /// pooled job apart from the plan's own thread.
        by: Option<std::thread::ThreadId>,
    }

    struct Gates {
        armed: Mutex<Vec<Armed>>,
        /// Signalled when a run reaches a gate and when one is released.
        moved: Condvar,
    }

    fn gates() -> &'static Gates {
        static GATES: OnceLock<Gates> = OnceLock::new();
        GATES.get_or_init(|| Gates { armed: Mutex::new(Vec::new()), moved: Condvar::new() })
    }

    /// The test's end of one held run.
    pub(crate) struct Held {
        copy: usize,
        run: usize,
    }

    impl Held {
        /// Whether the run is at its gate.
        pub(crate) fn reached(&self) -> bool {
            let gates = gates();
            let armed = gates.armed.lock().unwrap_or_else(|e| e.into_inner());
            armed.iter().any(|a| a.copy == self.copy && a.run == self.run && (a.reached || a.released))
        }

        /// The thread the run reached its gate on, once it has: a plan runs its
        /// slots on `wide`'s kept threads and on the thread that called it, so a
        /// test that must know which one holds a run asks this.
        pub(crate) fn reached_by(&self) -> Option<std::thread::ThreadId> {
            let gates = gates();
            let armed = gates.armed.lock().unwrap_or_else(|e| e.into_inner());
            armed.iter().find(|a| a.copy == self.copy && a.run == self.run).and_then(|a| a.by)
        }

        /// Lets the run go; a run that has not reached the gate goes on when it
        /// gets there.
        pub(crate) fn release(&self) {
            let gates = gates();
            let mut armed = gates.armed.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(at) = armed.iter_mut().find(|a| a.copy == self.copy && a.run == self.run) {
                at.released = true;
            }
            gates.moved.notify_all();
        }
    }

    /// Arms `run` of `shadow`'s slot: the test's end of it comes back.
    pub(crate) fn hold_at(shadow: &std::sync::Arc<Shadow>, run: usize, hold: Hold) -> Held {
        let copy = std::sync::Arc::as_ptr(shadow) as usize;
        let gates = gates();
        let mut armed = gates.armed.lock().unwrap_or_else(|e| e.into_inner());
        armed.push(Armed { copy, run, hold, reached: false, released: false, by: None });
        drop(armed);
        Held { copy, run }
    }

    /// Before `run` of `slot`'s copy, in `Plan::slot_runs`: waits where a test
    /// armed this run, and panics where it armed a `Hold::Panic` and let it go;
    /// nothing otherwise.
    pub(crate) fn at(slot: &Slot, run: usize) {
        let copy = std::sync::Arc::as_ptr(slot.shadow()) as usize;
        let gates = gates();
        let mut armed = gates.armed.lock().unwrap_or_else(|e| e.into_inner());
        let Some(i) = armed.iter().position(|a| a.copy == copy && a.run == run) else {
            return;
        };
        let hold = armed[i].hold;
        armed[i].reached = true;
        armed[i].by = Some(std::thread::current().id());
        gates.moved.notify_all();
        let held = loop {
            if armed[i].released {
                break hold;
            }
            armed = gates.moved.wait(armed).unwrap_or_else(|e| e.into_inner());
        };
        if held == Hold::Panic {
            drop(armed);
            panic!("a run of the plan panicked at the test's gate");
        }
    }
}
