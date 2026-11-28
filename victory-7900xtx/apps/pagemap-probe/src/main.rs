//! The P-probe: can the kernel say what title memory changed **for free**?
//!
//! The write-guards make title memory read-only and catch the write fault; each
//! refresh re-protects the blocks it read, and that churn is the frame. The
//! kernel, though, is said to track a written bit on every page, so the question
//! this probe asks is whether `PAGEMAP_SCAN` (the ioctl Proton's write-watch uses
//! under Wine) answers "was this ordinary page written since I last asked, and
//! reset it" for memory the runtime never made `MEM_WRITE_WATCH` — private
//! `VirtualAlloc` memory and a `SEC_COMMIT` section's view, which is what the
//! title's blocks are.
//!
//! What it checks, per kind of memory (`docs/kernel-watch-probe.md`):
//!
//! 1. the ioctl answers at all on ordinary (not write-watched) pages;
//! 2. `PAGE_IS_WRITTEN` is set by a CPU store;
//! 3. it is cleared by the kernel's reset (`PM_SCAN_WP_MATCHING`) — and, where
//!    that is not on offer, by making the page read-only and writable again;
//! 4. a second store after the reset sets it again;
//! 5. the same on a section view (`SEC_COMMIT`), and on private memory;
//! 6. what it costs per 4 KiB page and per 64 KiB block, against
//!    `VirtualProtect`'s ~138 µs a block under Wine.
//!
//! Under Wine the ioctl can only be made through the native-call bridge
//! (`WINE_HACK_NATIVE_SYSCALLS=1`, a stub above 0x7001_0000_0000: the same idiom
//! as `victory-gpu`'s `wine.rs`), so the probe first asks whether that bridge can
//! be brought up at all, in a child process (a `syscall` Wine does not expect
//! takes the process down).
//!
//! Build and run (from `victory-7900xtx/`):
//!
//! ```sh
//! # under the launcher's Wine, as the layer runs:
//! cargo build --profile diag -p pagemap-probe --target x86_64-pc-windows-msvc
//! WINEPREFIX=/home/manse/A.Projects/GTA6-Emulation/victory-proton-umu/pfx \
//! WINE_HACK_NATIVE_SYSCALLS=1 VICTORY_LINUX_SYSCALLS=1 \
//! wine target/x86_64-pc-windows-msvc/diag/pagemap-probe.exe
//!
//! # and natively, which is where the ioctl is reachable on this host:
//! cargo run --profile diag -p pagemap-probe
//! ```

mod probe;

#[cfg(windows)]
mod platform_win;
#[cfg(windows)]
use platform_win as platform;

#[cfg(not(windows))]
mod platform_linux;
#[cfg(not(windows))]
use platform_linux as platform;

fn main() {
    // The child a `syscall` Wine does not expect may take down: it says which
    // number came back through the stub and exits.
    if std::env::args().any(|a| a == "--bridge-child") {
        platform::bridge_child();
        return;
    }
    probe::run();
}
