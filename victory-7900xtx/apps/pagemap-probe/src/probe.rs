//! The battery of questions, asked the same way on either platform.

use crate::platform;

/// A run of pages the kernel matched, as `PAGEMAP_SCAN` returns it.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Region {
    pub start: u64,
    pub end: u64,
    pub categories: u64,
}

/// `PAGE_IS_*` categories (`linux/fs.h`).
pub const PAGE_IS_WPALLOWED: u64 = 1 << 0;
pub const PAGE_IS_WRITTEN: u64 = 1 << 1;
pub const PAGE_IS_FILE: u64 = 1 << 2;
pub const PAGE_IS_PRESENT: u64 = 1 << 3;
pub const PAGE_IS_SOFT_DIRTY: u64 = 1 << 7;
/// Every category this kernel defines.
pub const ANY: u64 = 0x1ff;
/// `PM_SCAN_WP_MATCHING`: write-protect the pages matched, which is the only
/// reset `PAGEMAP_SCAN` has.
pub const WP_MATCHING: u64 = 1 << 0;
/// `PM_SCAN_CHECK_WPASYNC`: refuse rather than pass over a page that cannot be
/// write-protected asynchronously.
pub const CHECK_WPASYNC: u64 = 1 << 1;

pub const PAGE: usize = 4096;
pub const BLOCK: usize = 64 << 10;

/// The pages of `[start, end)` matching `cat`, or the errno.
fn pages(start: usize, end: usize, flags: u64, cat: u64) -> Result<Vec<usize>, i64> {
    let found = platform::scan(start, end, flags, cat, ANY)?;
    let mut pages = Vec::new();
    for r in found {
        let mut at = r.start as usize;
        while at < r.end as usize {
            pages.push(at);
            at += PAGE;
        }
    }
    Ok(pages)
}

/// `7 pages` (and where they start, if few), for a line.
fn shown(pages: &[usize], base: usize) -> String {
    if pages.is_empty() {
        return "none".to_owned();
    }
    if pages.len() <= 4 {
        let at: Vec<String> = pages.iter().map(|&p| format!("+{}", (p.saturating_sub(base)) / PAGE)).collect();
        format!("{} page(s) at page {}", pages.len(), at.join(", "))
    } else {
        format!("{} page(s)", pages.len())
    }
}

fn ms_of(f: impl FnOnce()) -> f64 {
    let began = std::time::Instant::now();
    f();
    began.elapsed().as_secs_f64() * 1000.0
}

/// One kind of memory, its battery, and the verdict for it.
fn ask(name: &str, at: usize, len: usize) {
    println!("== {name} at {at:#x}, {} KiB", len >> 10);
    let store = |page: usize, value: u8| {
        // SAFETY: the caller's own committed memory, `page` of it.
        unsafe { ((at + page * PAGE + 7) as *mut u8).write_volatile(value) }
    };
    // Every page touched, so that the kernel has page tables to walk and the
    // questions are about memory that exists.
    for page in 0..len / PAGE {
        store(page, 0);
    }

    // 1. Does the ioctl answer at all for ordinary memory?
    match platform::scan(at, at + len, 0, PAGE_IS_PRESENT, ANY) {
        Ok(found) => {
            let pages: usize = found.iter().map(|r| ((r.end - r.start) as usize) / PAGE).sum();
            println!("   1. the ioctl answers for ordinary memory      : YES, {pages} page(s) present, {} region(s)", found.len());
            if let Some(first) = found.first() {
                println!("      what the kernel says of it                 : {}", decode(first.categories));
            }
        }
        Err(e) => println!("   1. the ioctl answers for ordinary memory      : NO, errno {e} ({})", errname(e)),
    }

    // 2. A CPU store, then the written bit.
    let before = pages(at, at + len, 0, PAGE_IS_WRITTEN);
    store(0, 1);
    let after = pages(at, at + len, 0, PAGE_IS_WRITTEN);
    println!(
        "   2. PAGE_IS_WRITTEN set by a CPU store         : {} (before the store: {})",
        match (&before, &after) {
            (Ok(b), Ok(a)) if b.is_empty() && a.len() == 1 => "YES".to_owned(),
            (Ok(_), Ok(a)) => format!("NO, {}", shown(a, at)),
            (_, Err(e)) | (Err(e), _) => format!("the ioctl refused, errno {e} ({})", errname(*e)),
        },
        match &before {
            Ok(b) => shown(b, at),
            Err(e) => format!("errno {e}"),
        }
    );
    // The same ask again, with no reset: is the bit sticky?
    println!(
        "      asked again with no reset                  : {}",
        match pages(at, at + len, 0, PAGE_IS_WRITTEN) {
            Ok(a) => shown(&a, at),
            Err(e) => format!("errno {e}"),
        }
    );

    // 3. The kernel's own reset, and the protection reset.
    let kernel_reset = platform::scan(at, at + len, WP_MATCHING, PAGE_IS_WRITTEN, ANY);
    match &kernel_reset {
        Ok(_) => println!(
            "   3a. reset by PM_SCAN_WP_MATCHING              : taken; written now {}",
            match pages(at, at + len, 0, PAGE_IS_WRITTEN) {
                Ok(a) => shown(&a, at),
                Err(e) => format!("errno {e}"),
            }
        ),
        Err(e) => println!("   3a. reset by PM_SCAN_WP_MATCHING              : REFUSED, errno {e} ({})", errname(*e)),
    }
    match platform::scan(at, at + len, WP_MATCHING | CHECK_WPASYNC, PAGE_IS_WRITTEN, ANY) {
        Ok(n) => println!("       the same with PM_SCAN_CHECK_WPASYNC        : taken, {} region(s)", n.len()),
        Err(e) => println!("       the same with PM_SCAN_CHECK_WPASYNC        : REFUSED, errno {e} ({})", errname(e)),
    }
    match platform::reset_protect(at, len) {
        Ok(()) => println!(
            "   3b. reset by read-only then writable again    : taken; written now {}",
            match pages(at, at + len, 0, PAGE_IS_WRITTEN) {
                Ok(a) => shown(&a, at),
                Err(e) => format!("errno {e}"),
            }
        ),
        Err(e) => println!("   3b. reset by read-only then writable again    : REFUSED, errno {e} ({})", errname(e)),
    }

    // 4. A second store after each reset.
    store(0, 2);
    println!(
        "   4. a second store after both resets           : written now {}",
        match pages(at, at + len, 0, PAGE_IS_WRITTEN) {
            Ok(a) => shown(&a, at),
            Err(e) => format!("errno {e}"),
        }
    );

    // 5. Soft-dirty: the one per-page written bit this kernel does report for
    //    ordinary memory, and `clear_refs` the one reset it has.
    match platform::reset_clear_refs() {
        Ok(()) => {
            let clean = pages(at, at + len, 0, PAGE_IS_SOFT_DIRTY);
            store(5, 3);
            let dirty = pages(at, at + len, 0, PAGE_IS_SOFT_DIRTY);
            println!(
                "   5. soft-dirty: reset by clear_refs(4)         : after the reset {}, after one store {}",
                match &clean {
                    Ok(a) => shown(a, at),
                    Err(e) => format!("errno {e}"),
                },
                match &dirty {
                    Ok(a) => shown(a, at),
                    Err(e) => format!("errno {e}"),
                }
            );
            platform::reset_clear_refs().ok();
            store(6, 4);
            let again = pages(at, at + len, 0, PAGE_IS_SOFT_DIRTY);
            println!(
                "      reset again, one more store                : {}",
                match &again {
                    Ok(a) => shown(a, at),
                    Err(e) => format!("errno {e}"),
                }
            );
        }
        Err(e) => println!("   5. soft-dirty: reset by clear_refs(4)         : REFUSED, errno {e} ({})", errname(e)),
    }
    println!();
}

/// `present, file, soft-dirty`, for a line about what the kernel says.
fn decode(categories: u64) -> String {
    let names = [
        (PAGE_IS_WPALLOWED, "wpallowed"),
        (PAGE_IS_WRITTEN, "written"),
        (PAGE_IS_FILE, "file"),
        (PAGE_IS_PRESENT, "present"),
        (PAGE_IS_SOFT_DIRTY, "soft-dirty"),
    ];
    let said: Vec<&str> = names.iter().filter(|(bit, _)| categories & bit != 0).map(|(_, name)| *name).collect();
    if said.is_empty() {
        format!("nothing it names ({categories:#x})")
    } else {
        said.join(", ")
    }
}

/// `EINVAL`, `EPERM`, `EFAULT`, … or the number.
fn errname(e: i64) -> &'static str {
    match e {
        1 => "EPERM",
        12 => "ENOMEM",
        13 => "EACCES",
        14 => "EFAULT",
        16 => "EBUSY",
        22 => "EINVAL",
        25 => "ENOTTY",
        _ => "?",
    }
}

pub fn run() {
    println!("P-probe: PAGEMAP_SCAN on title memory, {}.", platform::describe());
    println!();

    // Under Wine the ioctl is only reachable through the native-call bridge, so
    // that is asked first — in a child, since a `syscall` Wine does not expect
    // takes the process down.
    match platform::bridge() {
        Ok(how) => println!("native-call bridge: {how}"),
        Err(why) => println!("native-call bridge: NOT AVAILABLE ({why})"),
    }
    println!();

    let len = 1 << 20;
    if let Some((at, what)) = platform::private(len) {
        ask(what, at, len);
    } else {
        println!("no private memory to ask about ({} KiB)", len >> 10);
    }
    if let Some((at, what)) = platform::shared(len) {
        ask(what, at, len);
    } else {
        println!("no section view to ask about ({} KiB)", len >> 10);
    }

    // What a change of protection costs: the guards' unit, and it needs no
    // ioctl, so it is measured wherever the probe runs.
    println!("== the guards' unit: read-only and writable again (two calls)");
    if let Some((at, _)) = platform::private(8 << 20) {
        let ms = platform::protect_pairs(at, 4 << 20, BLOCK);
        println!("   64 KiB blocks of private memory (64 pairs)     : {:.2} us per block", ms * 1000.0 / 64.0);
    }
    if let Some((view, what)) = platform::shared(8 << 20) {
        let ms = platform::protect_pairs(view, 4 << 20, BLOCK);
        println!("   64 KiB blocks of {what}: {:.2} us per block", ms * 1000.0 / 64.0);
        let range = platform::protect_range(view, 4 << 20);
        println!("   the same 4 MiB in one call each way            : {range:.3} ms");
    }
    println!();

    let can_scan = platform::private(PAGE).is_some_and(|(p, _)| platform::scan(p, p + PAGE, 0, PAGE_IS_PRESENT, ANY).is_ok());
    if !can_scan {
        println!("the ioctl cannot be asked from here, so the scan's costs cannot be had (the native run has them)");
        return;
    }
    let big = 2usize << 30;
    let Some((at, _)) = platform::private(big) else {
        println!("no memory for the costs");
        return;
    };
    let mut seeded = 0usize;
    let mut page = 0;
    while page < big {
        // SAFETY: our own memory, `page` of it.
        unsafe { ((at + page + 7) as *mut u8).write_volatile(1) };
        page += PAGE;
        seeded += 1;
    }
    println!("== costs, over {} MiB of private memory ({seeded} pages touched)", big >> 20);
    let written = 512usize;
    let at_page = |k: usize| at + k * (big / written) + 5;
    platform::reset_clear_refs().ok();
    for k in 0..written {
        // SAFETY: our own memory.
        unsafe { (at_page(k) as *mut u8).write_volatile(2) };
    }
    let scan_ms = ms_of(|| {
        platform::scan(at, at + big, 0, PAGE_IS_SOFT_DIRTY, ANY).ok();
    });
    let regions = platform::scan(at, at + big, 0, PAGE_IS_SOFT_DIRTY, ANY).map(|r| r.len()).unwrap_or(0);
    println!(
        "   one scan of the whole range, {written} pages written since the reset: {scan_ms:.3} ms, {regions} region(s) -> {:.2} us per 64 KiB block of the range",
        scan_ms * 1000.0 / (big / BLOCK) as f64
    );
    let per_block = 512;
    let blocks_ms = ms_of(|| {
        for k in 0..per_block {
            let from = at + k * BLOCK;
            platform::scan(from, from + BLOCK, 0, PAGE_IS_SOFT_DIRTY, ANY).ok();
        }
    });
    println!("   one scan per 64 KiB block ({per_block} of them)          : {:.2} us per block", blocks_ms * 1000.0 / per_block as f64);
    let mut best = f64::MAX;
    for _ in 0..5 {
        best = best.min(ms_of(|| {
            platform::reset_clear_refs().ok();
        }));
    }
    println!("   clear_refs(4): the soft-dirty reset of everything ({seeded} pages): {best:.3} ms");
    let stores = 1024usize;
    let at_one = |k: usize| at + k * (big / stores) + 5;
    platform::reset_clear_refs().ok();
    let store_ms = ms_of(|| {
        for k in 0..stores {
            // SAFETY: our own memory.
            unsafe { (at_one(k) as *mut u8).write_volatile(3) };
        }
    });
    println!("   a store in a page clean since the reset ({stores} of them)  : {:.2} us each", store_ms * 1000.0 / stores as f64);
    let store_ms2 = ms_of(|| {
        for k in 0..stores {
            // SAFETY: our own memory.
            unsafe { (at_one(k) as *mut u8).write_volatile(4) };
        }
    });
    println!("   the same stores again                        : {:.3} us each", store_ms2 * 1000.0 / stores as f64);
    // The same reset where the pages are 4 KiB ones (a heap split by 64 KiB
    // protections is this kind of memory, not huge pages).
    let small = 1usize << 30;
    if let Some((small_at, what)) = platform::small_pages(small) {
        let mut page = 0;
        while page < small {
            // SAFETY: our own memory.
            unsafe { ((small_at + page + 7) as *mut u8).write_volatile(1) };
            page += PAGE;
        }
        let mut best = f64::MAX;
        for _ in 0..5 {
            best = best.min(ms_of(|| {
                platform::reset_clear_refs().ok();
            }));
        }
        println!("   clear_refs(4) with {} of {what}: {best:.3} ms per GiB", small >> 20);
    }
    println!();
    println!("VERDICT is the report's to draw (docs/kernel-watch-probe.md): the probe only asks.");
}
