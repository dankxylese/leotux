//! The page-ask probe: is `QueryWorkingSetEx` for one page cheaper than
//! `VirtualQuery`, which walks to the end of the run of alike pages around the
//! address to report the run's length?
//!
//! El1xr answers its write faults with the one-page ask (`watch/page_ask.rs`)
//! and records 12.8 ms/frame of `VirtualQuery` and 8,800 of them a frame in the
//! handler, 15.5-17.3 → 2.8-3.3 ms of title fault time. Whether that transfers
//! here is a question about the *run length at the page a fault asks about*:
//! the walk is bounded by the run, so the page ask can only win where the run
//! is long. This probe measures both calls in the shapes the guards leave
//! behind, and prints where they cross over.
//!
//! What it measures (`docs/page-ask-probe.md`):
//!
//! 1. a page in a 64 MiB read-only run inside a private allocation;
//! 2. a page in a lone read-only 64 KiB block (which is what a guarded page is:
//!    `watch.rs`'s `BLOCK` is `PAGE`, so the run around one is itself);
//! 3. a committed, never-touched page — outside the working set, which is the
//!    case the page ask must fall back on;
//! 4. a pagefile-backed `SEC_COMMIT` view, which is what title memory is under
//!    Wine (`victory-hle` xmem's `on_wine()` branch);
//! 5. the run walk against run length, 4 KiB to 1 GiB, at the run's start;
//! 6. one `VirtualProtect` of one 4 KiB page — the call the guarded fault path
//!    really makes — for scale;
//! 7. whether the two answers agree over a spread of pages.
//!
//! Build and run (from `victory-7900xtx/`):
//!
//! ```sh
//! cargo build --profile diag -p pageask-probe --target x86_64-pc-windows-msvc
//! WINEPREFIX=<a scratch prefix> wine target/x86_64-pc-windows-msvc/diag/pageask-probe.exe
//! ```

#[cfg(windows)]
mod probe;

#[cfg(windows)]
fn main() {
    probe::run();
}

/// Every call this asks about is Win32's; on Linux there is nothing to ask.
#[cfg(not(windows))]
fn main() {
    println!(
        "the page-ask probe asks Win32 about a page: build it for the Windows target and run it \
         under Wine, as this crate's header says"
    );
}
