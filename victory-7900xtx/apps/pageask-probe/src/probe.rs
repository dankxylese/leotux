//! The two calls, in the shapes the guards leave behind, and the run lengths
//! they cross over at.

use std::time::Instant;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE,
    MEMORY_BASIC_INFORMATION, MapViewOfFile, PAGE_READONLY, PAGE_READWRITE, VirtualAlloc,
    VirtualFree, VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const PAGE: usize = 4096;
const BLOCK: usize = 64 * 1024;

/// What `VirtualQuery` says about the page `at` lies in: the run's length, the
/// page's state, its protection.
fn query(at: usize) -> (usize, u32, u32) {
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, std::mem::size_of_val(&info)) };
    if n == 0 {
        return (0, 0, 0);
    }
    (info.RegionSize, info.State, info.Protect)
}

/// The Win32 protection of the page `at` lies in, where the page is in the
/// working set (`None`: it is not, and the caller must ask `VirtualQuery`).
fn working_set(at: usize) -> Option<u32> {
    // SAFETY: plain data; the address asked about is set in it.
    let mut info: PSAPI_WORKING_SET_EX_INFORMATION = unsafe { std::mem::zeroed() };
    info.VirtualAddress = at as *mut _;
    // SAFETY: our own process; an array of one record of the size given.
    let ok = unsafe {
        K32QueryWorkingSetEx(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    } != 0;
    // SAFETY: every form of the answer is these bits.
    let flags = unsafe { info.VirtualAttributes.Flags };
    // Bit 0: the page is valid (in the working set); bits 4..15: its protection.
    (ok && flags & 1 != 0).then_some(((flags >> 4) & 0x7ff) as u32)
}

/// Nanoseconds for one `f()`, best of 5, over `n` calls each.
fn ns_of(n: usize, mut f: impl FnMut()) -> f64 {
    for _ in 0..n.min(64) {
        f();
    }
    let mut best = f64::MAX;
    for _ in 0..5 {
        let started = Instant::now();
        for _ in 0..n {
            f();
        }
        let ns = started.elapsed().as_nanos() as f64 / n as f64;
        best = best.min(ns);
    }
    best
}

fn compare(name: &str, pages: &[usize]) {
    let per = pages.len() as f64;
    let q = ns_of(2000, || {
        for &p in pages {
            std::hint::black_box(query(p));
        }
    }) / per;
    let w = ns_of(2000, || {
        for &p in pages {
            std::hint::black_box(working_set(p));
        }
    }) / per;
    println!("{name}: VirtualQuery {q:.0} ns/ask, QueryWorkingSetEx {w:.0} ns/ask");
}

/// Touched page by page, so every page is in the working set.
fn touch(base: *mut u8, len: usize) {
    for i in (0..len).step_by(PAGE) {
        // SAFETY: committed memory of ours.
        unsafe { std::ptr::write_volatile(base.add(i), 1) };
    }
}

pub fn run() {
    println!("== private allocation, 256 MiB touched; the middle 64 MiB read-only");
    let len = 256 << 20;
    // SAFETY: a fresh allocation of our own, freed at the end.
    let base = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            len,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        ) as *mut u8
    };
    assert!(!base.is_null());
    touch(base, len);
    let mid = len / 2;
    let mut old = 0;
    // SAFETY: our own committed memory; only its protection changes.
    assert_ne!(
        unsafe { VirtualProtect(base.add(mid) as _, 64 << 20, PAGE_READONLY, &mut old) },
        0
    );
    let at = base as usize + mid + 12345;
    let (run, state, protect) = query(at);
    println!(
        "  at the run's start: run {run:#x} bytes, state {state:#x}, protect {protect:#x}, \
         page ask {:?}",
        working_set(at)
    );
    let ro: Vec<usize> = (0..64)
        .map(|i| base as usize + mid + i * (1 << 20))
        .collect();
    let rw: Vec<usize> = (0..64).map(|i| base as usize + i * (1 << 20)).collect();
    compare("  page in the 64 MiB read-only run", &ro);
    compare("  page in the read-write part (run: 128 MiB)", &rw);

    println!();
    println!("== every other 64 KiB block read-only (run = the block, 16 pages)");
    for b in (0..len / BLOCK).step_by(2) {
        // SAFETY: our own committed memory; only its protection changes.
        assert_ne!(
            unsafe { VirtualProtect(base.add(b * BLOCK) as _, BLOCK, PAGE_READONLY, &mut old) },
            0
        );
    }
    let lone: Vec<usize> = (0..64).map(|i| base as usize + i * 2 * BLOCK).collect();
    let (run, _, protect) = query(lone[0]);
    println!("  a lone read-only block: run {run:#x} bytes, protect {protect:#x}");
    compare("  page in a lone 64 KiB read-only block", &lone);

    println!();
    println!("== committed, never touched: not in the working set (the fallback)");
    // SAFETY: a fresh allocation of our own, freed at the end.
    let cold = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            64 << 20,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        ) as *mut u8
    };
    assert!(!cold.is_null());
    let (_, state, protect) = query(cold as usize + 7 * PAGE);
    println!(
        "  state {state:#x}, protect {protect:#x}, page ask {:?}",
        working_set(cold as usize + 7 * PAGE)
    );
    compare(
        "  cold committed page",
        &(0..16)
            .map(|i| cold as usize + i * (1 << 20))
            .collect::<Vec<_>>(),
    );

    println!();
    println!("== pagefile-backed SEC_COMMIT view, 512 MiB (what title memory is under Wine)");
    let slen = 512usize << 20;
    // SAFETY: a pagefile-backed section of our own.
    let map = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE as _,
            std::ptr::null(),
            PAGE_READWRITE,
            (slen >> 32) as u32,
            slen as u32,
            std::ptr::null(),
        )
    };
    assert!(!map.is_null());
    // SAFETY: the section made above.
    let view = unsafe { MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, slen) }.Value as *mut u8;
    assert!(!view.is_null());
    touch(view, slen);
    let smid = slen / 2;
    // SAFETY: our own view; only its protection changes.
    assert_ne!(
        unsafe { VirtualProtect(view.add(smid) as _, 64 << 20, PAGE_READONLY, &mut old) },
        0
    );
    let (run, state, protect) = query(view as usize + smid);
    println!(
        "  a view's read-only run: run {run:#x} bytes, state {state:#x}, protect {protect:#x}, \
         page ask {:?}",
        working_set(view as usize + smid)
    );
    let sro: Vec<usize> = (0..64)
        .map(|i| view as usize + smid + i * (1 << 20))
        .collect();
    let srw: Vec<usize> = (0..64).map(|i| view as usize + i * (1 << 20)).collect();
    compare("  page in the view's 64 MiB read-only run", &sro);
    compare("  page in the view's read-write part", &srw);

    println!();
    println!("== agreement over 128 pages of the view (what a guard would act on)");
    let (mut agree, mut disagree, mut outside) = (0, 0, 0);
    for &p in sro.iter().chain(srw.iter()) {
        let (_, state, protect) = query(p);
        let want = state == MEM_COMMIT && protect == PAGE_READWRITE;
        match working_set(p) {
            Some(protection) => {
                if (protection == PAGE_READWRITE) == want {
                    agree += 1;
                } else {
                    disagree += 1;
                }
            }
            None => outside += 1,
        }
    }
    println!("  agree {agree}, disagree {disagree}, outside the working set {outside}");

    println!();
    println!("== the run walk against run length, asked at the run's start");
    let big = 2usize << 30;
    // SAFETY: a fresh allocation of our own, freed at the end.
    let runs = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            big,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        ) as *mut u8
    };
    assert!(!runs.is_null());
    touch(runs, big);
    println!("  run      VirtualQuery   QueryWorkingSetEx   run it reports");
    let mut at = 0;
    for run in [
        PAGE,
        16 * PAGE,
        256 * PAGE,
        1024 * PAGE,
        16384 * PAGE,
        262144 * PAGE,
        1 << 30,
    ] {
        if at + run > big {
            break;
        }
        // SAFETY: our own committed memory; only its protection changes.
        assert_ne!(
            unsafe { VirtualProtect(runs.add(at) as _, run, PAGE_READONLY, &mut old) },
            0
        );
        let page = runs as usize + at + 64;
        let (reported, _, _) = query(page);
        let q = ns_of(2000, || {
            std::hint::black_box(query(page));
        });
        let w = ns_of(2000, || {
            std::hint::black_box(working_set(page));
        });
        println!(
            "  {:>9}  {q:>9.0} ns  {w:>14.0} ns  {reported:#x}",
            format!("{run:#x}")
        );
        // SAFETY: as above, back.
        assert_ne!(
            unsafe { VirtualProtect(runs.add(at) as _, run, PAGE_READWRITE, &mut old) },
            0
        );
        at += run + PAGE;
    }

    println!();
    println!("== the call the guarded fault path makes: one VirtualProtect");
    let block = runs as usize + 2000 * PAGE;
    let pair = ns_of(2000, || {
        let mut old = 0;
        // SAFETY: our own committed memory; only its protection changes.
        unsafe {
            VirtualProtect(block as *const _, PAGE, PAGE_READONLY, &mut old);
            VirtualProtect(block as *const _, PAGE, PAGE_READWRITE, &mut old);
        }
    });
    println!(
        "  one 4 KiB page, read-only then writable: {:.0} ns for the pair",
        pair
    );

    // SAFETY: the allocations made above.
    unsafe {
        VirtualFree(cold as _, 0, MEM_RELEASE);
        VirtualFree(runs as _, 0, MEM_RELEASE);
        VirtualFree(base as _, 0, MEM_RELEASE);
    }
}
