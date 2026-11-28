//! The Linux half: the same questions asked natively, which is where the ioctl
//! is reachable on a host whose Wine has no native-call bridge.
//!
//! The memory kinds are the ones Wine's are made of: private anonymous memory
//! (what `VirtualAlloc(MEM_COMMIT)` gets) and a shared mapping of a `memfd`
//! (what a `SEC_COMMIT` section's view gets).

use crate::probe::Region;


const SYS_WRITE: usize = 1;
const SYS_CLOSE: usize = 3;
const SYS_MMAP: usize = 9;
const SYS_MPROTECT: usize = 10;
const SYS_IOCTL: usize = 16;
const SYS_UNAME: usize = 63;
const SYS_FTRUNCATE: usize = 77;
const SYS_OPENAT: usize = 257;
const SYS_MEMFD_CREATE: usize = 319;
const AT_FDCWD: isize = -100;
const O_RDONLY: usize = 0;
const O_WRONLY: usize = 1;
const O_CLOEXEC: usize = 0o2000000;
const PROT_READ: usize = 1;
const PROT_WRITE: usize = 2;
const MAP_PRIVATE: usize = 0x02;
const MAP_SHARED: usize = 0x01;
const MAP_ANONYMOUS: usize = 0x20;
const MAP_FAILED: isize = -1;
const MFD_CLOEXEC: usize = 1;
const SYS_MADVISE: usize = 28;
const MADV_NOHUGEPAGE: usize = 15;

const PAGEMAP_SCAN: usize = 0xc060_6610;

/// `struct pm_scan_arg` (`linux/fs.h`).
#[repr(C)]
struct ScanArg {
    size: u64,
    flags: u64,
    start: u64,
    end: u64,
    walk_end: u64,
    vec: u64,
    vec_len: u64,
    max_pages: u64,
    category_inverted: u64,
    category_mask: u64,
    category_anyof_mask: u64,
    return_mask: u64,
}

/// A Linux system call, as glibc makes it (`-errno` on failure).
fn sys(nr: usize, a1: usize, a2: usize, a3: usize, a4: usize, a5: usize, a6: usize) -> isize {
    let rax = nr as isize;
    let ret: isize;
    // SAFETY: the caller's arguments for system call `nr`; the kernel's ABI.
    unsafe {
        core::arch::asm!(
            "syscall",
            inlateout("rax") rax => ret,
            in("rdi") a1,
            in("rsi") a2,
            in("rdx") a3,
            in("r10") a4,
            in("r8") a5,
            in("r9") a6,
            out("rcx") _,
            out("r11") _,
            options(nostack),
        );
    }
    ret
}

fn open(path: &std::ffi::CStr, flags: usize) -> isize {
    sys(SYS_OPENAT, AT_FDCWD as usize, path.as_ptr() as usize, flags, 0, 0, 0)
}

fn write_all(fd: isize, bytes: &[u8]) -> isize {
    sys(SYS_WRITE, fd as usize, bytes.as_ptr() as usize, bytes.len(), 0, 0, 0)
}

pub fn describe() -> String {
    let mut uts = [0u8; 390];
    if sys(SYS_UNAME, uts.as_mut_ptr() as usize, 0, 0, 0, 0, 0) != 0 {
        return "natively on Linux".to_owned();
    }
    // `struct utsname`: release is the third field of 65 bytes.
    let rel = &uts[130..195];
    let rel = &rel[..rel.iter().position(|&b| b == 0).unwrap_or(rel.len())];
    format!("natively on Linux {}", String::from_utf8_lossy(rel))
}

pub fn private(len: usize) -> Option<(usize, &'static str)> {
    let at = sys(SYS_MMAP, 0, len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, usize::MAX, 0);
    (at != MAP_FAILED && at != 0).then_some((at as usize, "private anonymous memory (MAP_PRIVATE|MAP_ANONYMOUS)"))
}

/// Private memory whose pages are 4 KiB ones (no huge pages), which is what a
/// heap the guards split into 64 KiB protections is made of.
pub fn small_pages(len: usize) -> Option<(usize, &'static str)> {
    let at = sys(SYS_MMAP, 0, len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, usize::MAX, 0);
    if at == MAP_FAILED || at == 0 {
        return None;
    }
    if sys(SYS_MADVISE, at as usize, len, MADV_NOHUGEPAGE, 0, 0, 0) != 0 {
        return None;
    }
    Some((at as usize, "4 KiB pages (MADV_NOHUGEPAGE)"))
}

pub fn shared(len: usize) -> Option<(usize, &'static str)> {
    let fd = sys(SYS_MEMFD_CREATE, c"pagemap-probe".as_ptr() as usize, MFD_CLOEXEC, 0, 0, 0, 0);
    if fd < 0 {
        return None;
    }
    // (A memfd of no length has no pages to write: made `len` before the map.)
    if sys(SYS_FTRUNCATE, fd as usize, len, 0, 0, 0, 0) != 0 {
        return None;
    }
    let at = sys(SYS_MMAP, 0, len, PROT_READ | PROT_WRITE, MAP_SHARED, fd as usize, 0);
    if at == MAP_FAILED || at == 0 {
        return None;
    }
    Some((at as usize, "a shared file mapping (memfd, MAP_SHARED: what a SEC_COMMIT view is)"))
}

/// The pages of `[start, end)` matching `cat`, as `PAGEMAP_SCAN` returns them.
pub fn scan(start: usize, end: usize, flags: u64, cat: u64, ret: u64) -> Result<Vec<Region>, i64> {
    let fd = open(c"/proc/self/pagemap", O_RDONLY | O_CLOEXEC);
    if fd < 0 {
        return Err(-fd as i64);
    }
    let mut out = Vec::new();
    let mut regions = [Region::default(); 1024];
    let mut at = start;
    let why = loop {
        let mut arg = ScanArg {
            size: size_of::<ScanArg>() as u64,
            flags,
            start: at as u64,
            end: end as u64,
            walk_end: 0,
            vec: regions.as_mut_ptr() as u64,
            vec_len: regions.len() as u64,
            max_pages: 0,
            category_inverted: 0,
            category_mask: cat,
            category_anyof_mask: 0,
            return_mask: ret,
        };
        let n = sys(SYS_IOCTL, fd as usize, PAGEMAP_SCAN, (&raw mut arg) as usize, 0, 0, 0);
        if n < 0 {
            break Err(-n as i64);
        }
        if n as usize > regions.len() {
            break Err(1);
        }
        out.extend_from_slice(&regions[..n as usize]);
        if arg.walk_end as usize <= at {
            break Ok(());
        }
        at = arg.walk_end as usize;
        if at >= end {
            break Ok(());
        }
    };
    sys(SYS_CLOSE, fd as usize, 0, 0, 0, 0, 0);
    why.map(|()| out)
}

/// Read-only and writable again, one call each: what clears a hardware dirty
/// bit without leaving the page protected.
pub fn reset_protect(start: usize, len: usize) -> Result<(), i64> {
    let ro = sys(SYS_MPROTECT, start, len, PROT_READ, 0, 0, 0);
    if ro != 0 {
        return Err(-ro as i64);
    }
    let rw = sys(SYS_MPROTECT, start, len, PROT_READ | PROT_WRITE, 0, 0, 0);
    if rw != 0 {
        return Err(-rw as i64);
    }
    Ok(())
}

pub fn reset_clear_refs() -> Result<(), i64> {
    let fd = open(c"/proc/self/clear_refs", O_WRONLY | O_CLOEXEC);
    if fd < 0 {
        return Err(-fd as i64);
    }
    let w = write_all(fd, b"4");
    sys(SYS_CLOSE, fd as usize, 0, 0, 0, 0, 0);
    if w < 0 {
        return Err(-w as i64);
    }
    Ok(())
}

pub fn bridge() -> Result<String, String> {
    Ok("not needed here: a Linux process makes the syscalls itself".to_owned())
}

pub fn bridge_child() {}

/// How long `n` blocks take to make read-only and writable again, one at a time.
pub fn protect_pairs(start: usize, len: usize, block: usize) -> f64 {
    let began = std::time::Instant::now();
    let mut at = start;
    while at + block <= start + len {
        reset_protect(at, block).ok();
        at += block;
    }
    began.elapsed().as_secs_f64() * 1000.0
}

/// The same over the whole range in one call each way.
pub fn protect_range(start: usize, len: usize) -> f64 {
    let began = std::time::Instant::now();
    reset_protect(start, len).ok();
    began.elapsed().as_secs_f64() * 1000.0
}
