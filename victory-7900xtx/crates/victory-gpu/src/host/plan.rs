//! A submission's refreshes ahead of its steps, as T003 specifies them: one slot
//! a host copy, a slot's runs done one after another in one job, and a point of
//! use that joins the copy's whole slot before it claims anything
//! (`docs/knowledge-base/t003-refresh-readiness.md` §6, §7, §10 R1–R6, §11).
//!
//! **The tests-ready seam (T004).** This file is the contract the production
//! stage fills in: the types, the fields and the signatures the tests and the
//! safety argument name. Nothing outside `#[cfg(test)]` makes a `Plan` or calls
//! one, and every operation that would change what a copy holds panics with
//! `todo!` until then — so no submission's behaviour changes because of it. It
//! is committed on its own (`parallel-development.md`, step 1) so the tests
//! that name these operations can be read and measured as RED before any of it
//! is real.
//!
//! What the production stage must make of them, in the design's words:
//!
//! - [`Plan::run`] — `Running`, then one `wide_each` number a slot: the slot's
//!   runs in order, each behind its own `catch_unwind`, a release-store of the
//!   slot's `done` and a wake of the waiters after each run; then `Done`, or
//!   `Failed` for the slots that had not finished (§11.1; §9's panic rows). It
//!   must consult `gate::at` before each run — in test builds only — or the
//!   gate's tests never see their run.
//! - [`Plan::resolve`] — join `shadow`'s **whole** slot (§10, R1), then put the
//!   copy's `pending_epoch` against the slot's: `Claimed` or `Refused` (§10,
//!   R2). A joiner of a plan nobody began runs it where it stands (§9).
//! - [`Plan::resolve_all`] — the same for every slot no point of use reached,
//!   and counts them (§11.2 step 9).
//! - [`Plan::void_and_join`] — `Voided`, and every run of every slot over before
//!   it returns: a void cannot cancel work already running (§10, R1).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use super::Runs;
use crate::shadow::Shadow;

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
    /// The copy's declared set moved since the plan: claim nothing of it, and
    /// let the caller's plain `Shadow::update` repair the spans that moved
    /// (§10, R2).
    Refused,
    /// The plan holds no run of the copy.
    Absent,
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
}

/// A submission's refreshes ahead of its steps: one slot a copy, one job a
/// slot, and a join and a claim a copy (§11.1).
pub(crate) struct Plan {
    /// One slot a copy, in the order `Batch::by_copy` gives them: that of each
    /// copy's first touch.
    slots: Vec<Slot>,
    state: Mutex<PlanState>,
    /// Signalled when a slot's run completes and when the plan ends: a waiter
    /// that joined a slot is woken by either, and a failed plan wakes every
    /// waiter (§9).
    ended: Condvar,
}

impl Plan {
    /// A plan of `entries`, one slot a copy. `entries` must hold a copy once —
    /// as `Batch::by_copy` gives them: two slots of one copy would be two
    /// `Shadow::update`s of it, which R3 forbids (§7).
    pub(crate) fn of(entries: Vec<(Arc<Shadow>, Runs)>) -> Arc<Plan> {
        debug_assert!(
            {
                let mut keys: Vec<usize> = entries.iter().map(|(shadow, _)| Arc::as_ptr(shadow) as usize).collect();
                keys.sort_unstable();
                keys.windows(2).all(|pair| pair[0] != pair[1])
            },
            "a plan holds one slot a copy (§7, R3)"
        );
        Arc::new(Plan {
            slots: entries
                .into_iter()
                .map(|(shadow, runs)| Slot {
                    pending_epoch: shadow.pending_epoch(),
                    done: AtomicU32::new(0),
                    shadow,
                    runs,
                })
                .collect(),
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
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The slot of `shadow`, if the plan holds one.
    pub(crate) fn slot(&self, shadow: &Arc<Shadow>) -> Option<&Slot> {
        self.slots.iter().find(|slot| Arc::ptr_eq(&slot.shadow, shadow))
    }

    /// Runs of `shadow`'s slot that have completed, if the plan holds one.
    pub(crate) fn done_runs(&self, shadow: &Arc<Shadow>) -> Option<u32> {
        self.slot(shadow).map(Slot::done)
    }

    /// Does the plan's work: each slot's runs in order, one number a slot on
    /// `crate::shadow::wide_each`, each run behind its own `catch_unwind` so a
    /// panicking run fails its slot and wakes every waiter instead of hanging
    /// the joiner (§9); `Running`, then `Done` or `Failed`.
    pub(crate) fn run(&self) {
        todo!("T004 production: run the plan's slots over wide_each, per-run catch_unwind (t003-refresh-readiness.md §11.1)")
    }

    /// Joins `shadow`'s whole slot and resolves its claim (§10, R1–R2): every
    /// run of the copy has finished or failed first — never only the runs the
    /// caller needs — and then the copy's declared set's generation decides
    /// between `Claimed` and `Refused`.
    pub(crate) fn resolve(&self, shadow: &Arc<Shadow>) -> Resolved {
        let _ = shadow;
        todo!("T004 production: join the copy's whole slot, then claim or refuse it (t003-refresh-readiness.md §10, R1–R2)")
    }

    /// Joins every slot no point of use reached and returns how many it joined:
    /// the net that keeps a plan from outliving its submission (§11.2 step 9).
    /// On a normal submission this is 0, and the production stage asserts it.
    pub(crate) fn resolve_all(&self) -> usize {
        todo!("T004 production: join the slots no point of use reached, and count them (t003-refresh-readiness.md §11.2 step 9)")
    }

    /// Voids the plan and joins it: a void cannot cancel work already running,
    /// so nothing of any copy may be left in the air (§10, R1; §11.2 step 4).
    pub(crate) fn void_and_join(&self) {
        todo!("T004 production: void the plan and join every slot (t003-refresh-readiness.md §10, R1)")
    }
}

/// A rendezvous a test holds one of a plan's runs at — T003 §12's "one
/// artificially slow" copy, and its panicking run. Compiled only into test
/// builds, and consulted by [`Plan::run`] before each run (the production
/// stage adds that call); not armed, [`at`] does nothing.
#[cfg(test)]
pub(crate) mod gate {
    use std::sync::{Condvar, Mutex, OnceLock};

    use super::Slot;
    use crate::shadow::Shadow;

    /// What a held run does when the test lets it go.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Hold {
        /// Waits at the gate until `Held::release`.
        Block,
        /// Panics where it stands: the plan's per-run guard fails the slot.
        Panic,
    }

    struct Armed {
        copy: usize,
        run: usize,
        hold: Hold,
        reached: bool,
        released: bool,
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
        armed.push(Armed { copy, run, hold, reached: false, released: false });
        drop(armed);
        Held { copy, run }
    }

    /// Before `run` of `slot`'s copy, in [`super::Plan::run`]: waits, or
    /// panics, where a test armed this run; nothing otherwise.
    pub(crate) fn at(slot: &Slot, run: usize) {
        let copy = std::sync::Arc::as_ptr(slot.shadow()) as usize;
        let gates = gates();
        let mut armed = gates.armed.lock().unwrap_or_else(|e| e.into_inner());
        let Some(hold) = armed.iter().find(|a| a.copy == copy && a.run == run).map(|a| a.hold) else {
            return;
        };
        if let Some(at) = armed.iter_mut().find(|a| a.copy == copy && a.run == run) {
            at.reached = true;
        }
        gates.moved.notify_all();
        if hold == Hold::Panic {
            drop(armed);
            panic!("a run of the plan panicked at the test's gate");
        }
        loop {
            if armed.iter().any(|a| a.copy == copy && a.run == run && a.released) {
                return;
            }
            armed = gates.moved.wait(armed).unwrap_or_else(|e| e.into_inner());
        }
    }
}
