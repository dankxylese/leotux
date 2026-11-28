//! The Windows half: the same questions, asked from a Windows program under the
//! launcher's Wine, with the ioctl made through the native-call bridge (the same
//! stub `victory-gpu`'s `wine.rs` copies into a page at 0x7001_0000_0000, which
//! Proton lets make native calls when `WINE_HACK_NATIVE_SYSCALLS=1`).
//!
//! The memory kinds are the title's: private `VirtualAlloc` memory and the view
//! of a `SEC_COMMIT` section. Neither is `MEM_WRITE_WATCH`, which is the point.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, MEMORY_MAPPED_VIEW_ADDRESS,
    MapViewOfFile, PAGE_EXECUTE_READ, PAGE_READONLY, PAGE_READWRITE, SEC_COMMIT, UnmapViewOfFile, VirtualAlloc,
    VirtualFree, VirtualProtect,
};

use crate::probe::Region;

const SYS_GETPID: usize = 39;
const SYS_OPENAT: usize = 257;
const SYS_IOCTL: usize = 16;
const AT_FDCWD: usize = -100isize as usize;
const O_CLOEXEC: usize = 0o2000000;
const O_RDONLY: usize = 0;
const O_WRONLY: usize = 1;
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

// The stub: Windows x64 arguments (nr, a1..a6 in rcx, rdx, r8, r9, then the
// stack) to Linux ones (rax; rdi, rsi, rdx, r10, r8, r9). A copy of
// `victory-gpu`'s, kept here so that the probe asks its own way.
core::arch::global_asm!(
    ".globl probe_linux_syscall_stub",
    ".globl probe_linux_syscall_stub_end",
    "probe_linux_syscall_stub:",
    "push rdi",
    "push rsi",
    "mov rax, rcx",
    "mov rdi, rdx",
    "mov rsi, r8",
    "mov rdx, r9",
    "mov r10, [rsp + 0x38]",
    "mov r8, [rsp + 0x40]",
    "mov r9, [rsp + 0x48]",
    "syscall",
    "pop rsi",
    "pop rdi",
    "ret",
    "probe_linux_syscall_stub_end:",
);

unsafe extern "C" {
    static probe_linux_syscall_stub: u8;
    static probe_linux_syscall_stub_end: u8;
}

type Syscall = unsafe extern "system" fn(usize, usize, usize, usize, usize, usize, usize) -> isize;

fn on_wine() -> bool {
    // SAFETY: plain lookups in ntdll, always loaded.
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
    }
}

/// The stub, copied into a fresh page above 0x7001_0000_0000 and made
/// executable; `None` where Proton's switch is not set or the page cannot be
/// had.
fn make_stub() -> Result<usize, String> {
    if !on_wine() {
        return Err("not under Wine".to_owned());
    }
    if std::env::var_os("WINE_HACK_NATIVE_SYSCALLS").is_none_or(|v| v != "1") {
        return Err("WINE_HACK_NATIVE_SYSCALLS=1 is not set".to_owned());
    }
    // SAFETY: the two symbols bound the stub's bytes in our image.
    let (from, to) = (&raw const probe_linux_syscall_stub as usize, &raw const probe_linux_syscall_stub_end as usize);
    let len = to - from;
    let mut at = 0usize;
    for k in 0..64usize {
        let want = 0x7001_0000_0000usize + k * 0x10_0000_0000;
        // SAFETY: a fresh page at an address of our choosing, or nothing.
        let got = unsafe { VirtualAlloc(want as *const c_void, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        if got >= 0x7001_0000_0000 {
            at = got;
            break;
        }
    }
    if at == 0 {
        return Err("no page at 0x7001_0000_0000 or above".to_owned());
    }
    // SAFETY: `len` bytes of the stub into our fresh page, then made executable.
    unsafe {
        std::ptr::copy_nonoverlapping(from as *const u8, at as *mut u8, len);
        let mut old = 0;
        if VirtualProtect(at as *const c_void, 4096, PAGE_EXECUTE_READ, &mut old) == 0 {
            return Err("the page could not be made executable".to_owned());
        }
    }
    Ok(at)
}

/// The stub, once proved: a `getpid` that comes back as a process id (a
/// `syscall` Wine does not expect comes back as an NT status in `rax`, which is
/// what "no native calls" looks like from here).
fn stub() -> Option<Syscall> {
    static AT: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let at = (*AT.get_or_init(|| {
        let at = make_stub().ok()?;
        // SAFETY: a copy of the stub, made executable.
        let f: Syscall = unsafe { std::mem::transmute::<usize, Syscall>(at) };
        let pid = unsafe { f(SYS_GETPID, 0, 0, 0, 0, 0, 0) };
        if !(0..4_194_304).contains(&pid) {
            eprintln!(
                "   (a native getpid came back as {pid} ({:#x}): not a native call)",
                pid as u64 & 0xffff_ffff
            );
            return None;
        }
        Some(at)
    }))?;
    // SAFETY: a copy of the stub, made executable, and proved above.
    Some(unsafe { std::mem::transmute::<usize, Syscall>(at) })
}

fn sys(nr: usize, args: [usize; 6]) -> Option<isize> {
    let f = stub()?;
    // SAFETY: the caller's arguments for system call `nr`.
    Some(unsafe { f(nr, args[0], args[1], args[2], args[3], args[4], args[5]) })
}

pub fn describe() -> String {
    "under Wine (the launcher's), x86_64-pc-windows-msvc".to_owned()
}

/// Whether the bridge can be brought up, asked in a child process: a `syscall`
/// Wine does not expect takes the process down, and the parent must live to say
/// so.
pub fn bridge() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("no current_exe: {e}"))?;
    let child = std::process::Command::new(exe).arg("--bridge-child").output();
    match child {
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            let loud = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            if out.status.success() && said.contains("bridge ok") {
                Ok(format!("up: the stub answers as Linux does ({said})"))
            } else {
                Err(format!("{}{}", if said.is_empty() { String::new() } else { format!("{said}; ") }, loud))
            }
        }
        Err(e) => Err(format!("the child could not be run: {e}")),
    }
}

/// The child's half: one native call, and /proc/self/stat read natively, which
/// must name the same process.
pub fn bridge_child() {
    let at = match make_stub() {
        Ok(at) => at,
        Err(why) => {
            println!("no bridge: {why}");
            return;
        }
    };
    // SAFETY: the stub just copied; getpid takes no arguments.
    let f: Syscall = unsafe { std::mem::transmute::<usize, Syscall>(at) };
    let pid = unsafe { f(SYS_GETPID, 0, 0, 0, 0, 0, 0) };
    if !(0..4_194_304).contains(&pid) {
        println!(
            "no bridge: a native getpid came back as {pid} ({:#x}), an NT status, not a process id",
            pid as u64 & 0xffff_ffff
        );
        return;
    }
    // The same pid from /proc/self/stat, read with the same stub.
    // SAFETY: a NUL-terminated path and a buffer of ours.
    let stat_pid = unsafe {
        let fd = f(SYS_OPENAT, AT_FDCWD, c"/proc/self/stat".as_ptr() as usize, O_RDONLY | O_CLOEXEC, 0, 0, 0);
        if fd < 0 {
            println!("no bridge: /proc/self/stat could not be opened natively ({fd})");
            return;
        }
        let mut buf = [0u8; 512];
        let n = f(0, fd as usize, buf.as_mut_ptr() as usize, buf.len(), 0, 0, 0);
        if !(0..=512).contains(&n) {
            println!("no bridge: the native read said {n}");
            return;
        }
        String::from_utf8_lossy(&buf[..n as usize]).split(' ').next().unwrap_or("").trim().to_owned()
    };
    if stat_pid.parse::<isize>().ok() != Some(pid) {
        println!("no bridge: getpid {pid} but /proc/self/stat says {stat_pid:?}");
        return;
    }
    println!("bridge ok: getpid {pid} is /proc/self/stat's");
}

pub fn private(len: usize) -> Option<(usize, &'static str)> {
    // SAFETY: fresh memory, not `MEM_WRITE_WATCH`.
    let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
    (!at.is_null()).then_some((at as usize, "private VirtualAlloc memory (MEM_COMMIT, no MEM_WRITE_WATCH)"))
}

/// The 4 KiB-page case: under Wine there is no `madvise` to ask of a Windows
/// program, so the report has the native half's number for it.
pub fn small_pages(_len: usize) -> Option<(usize, &'static str)> {
    None
}

pub fn shared(len: usize) -> Option<(usize, &'static str)> {
    // SAFETY: a section of our own, and a view of it.
    unsafe {
        let handle: HANDLE = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE | SEC_COMMIT, 0, len as u32, std::ptr::null());
        if handle.is_null() {
            return None;
        }
        let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, len);
        let _ = CloseHandle(handle);
        (!view.Value.is_null()).then_some((view.Value as usize, "a SEC_COMMIT section's view (the title's kind of memory)"))
    }
}

pub fn scan(start: usize, end: usize, flags: u64, cat: u64, ret: u64) -> Result<Vec<Region>, i64> {
    let fd = sys(SYS_OPENAT, [AT_FDCWD, c"/proc/self/pagemap".as_ptr() as usize, O_RDONLY | O_CLOEXEC, 0, 0, 0])
        .ok_or(25i64)?; // ENOTTY: no native calls, so no ioctl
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
        let n = sys(SYS_IOCTL, [fd as usize, PAGEMAP_SCAN, (&raw mut arg) as usize, 0, 0, 0]).ok_or(25i64)?;
        if n < 0 {
            break Err(-n as i64);
        }
        if n as usize > regions.len() {
            break Err(1);
        }
        out.extend_from_slice(&regions[..n as usize]);
        if arg.walk_end as usize <= at || arg.walk_end as usize >= end {
            break Ok(());
        }
        at = arg.walk_end as usize;
    };
    why.map(|()| out)
}

pub fn reset_protect(start: usize, len: usize) -> Result<(), i64> {
    let mut old = 0;
    // SAFETY: our own memory; only its protection changes.
    unsafe {
        if VirtualProtect(start as *const c_void, len, PAGE_READONLY, &mut old) == 0 {
            return Err(13); // EACCES
        }
        if VirtualProtect(start as *const c_void, len, PAGE_READWRITE, &mut old) == 0 {
            return Err(13);
        }
    }
    Ok(())
}

pub fn reset_clear_refs() -> Result<(), i64> {
    let fd = sys(SYS_OPENAT, [AT_FDCWD, c"/proc/self/clear_refs".as_ptr() as usize, O_WRONLY | O_CLOEXEC, 0, 0, 0])
        .ok_or(25i64)?;
    if fd < 0 {
        return Err(-fd as i64);
    }
    let w = sys(1, [fd as usize, b"4".as_ptr() as usize, 1, 0, 0, 0]).ok_or(25i64)?;
    sys(3, [fd as usize, 0, 0, 0, 0, 0]);
    if w < 0 {
        return Err(-w as i64);
    }
    Ok(())
}

pub fn protect_pairs(start: usize, len: usize, block: usize) -> f64 {
    let began = std::time::Instant::now();
    let mut at = start;
    while at + block <= start + len {
        reset_protect(at, block).ok();
        at += block;
    }
    began.elapsed().as_secs_f64() * 1000.0
}

pub fn protect_range(start: usize, len: usize) -> f64 {
    let began = std::time::Instant::now();
    reset_protect(start, len).ok();
    began.elapsed().as_secs_f64() * 1000.0
}

/// (Kept so that the Linux half's `unmap` is not needed here: the probe is one
/// run.)
#[allow(dead_code)]
fn release(at: usize) {
    // SAFETY: our own reservation.
    unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) };
}

#[allow(dead_code)]
fn unmap(at: usize) {
    // SAFETY: our own view.
    unsafe {
        let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: at as *mut c_void });
    }
}
