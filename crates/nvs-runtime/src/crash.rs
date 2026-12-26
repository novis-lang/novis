//! The crash report: what a process writes to standard error when it dies of a
//! fault, before it ends the way it would have ended anyway.
//!
//! `rule:observability/a-crash-writes-a-report-to-stderr` is the home of the
//! decision. [`install`] runs once, first thing in `nvs`'s `main`, beside
//! [`crate::budget::stop_on_heap_errors`].
//!
//! # What it writes
//!
//! ```text
//! nvs crashed: SIGSEGV (invalid memory access) at address 0x10
//! thread: 41872 "worker-3"
//! nvs 0.0.8, loaded at 0x5612a0000000
//! stack, newest call first:
//!   0x5612a1c3e4f1
//!   ...
//! To find a source line, subtract the load address and run: addr2line -e nvs <result>
//! ```
//!
//! The signal and the fault address, the thread's id and name, the version and
//! the main module's load address, and up to [`MAX_FRAMES`] return addresses.
//! An abort is reported as `SIGABRT` with no address. On Windows the first line
//! names the exception code, and the hint names `llvm-symbolizer --obj nvs.exe`,
//! which reads the PDB.
//!
//! # The stack is raw addresses
//!
//! Turning an address into a file and a line reads files and allocates, and a
//! signal handler may do neither: the fault may have happened inside the
//! allocator, with its lock held. So the report prints addresses, and the
//! release profile keeps line tables (the workspace `Cargo.toml`'s
//! `[profile.release]`), so `addr2line -e nvs <address - load address>` names
//! the file and line afterwards.
//!
//! **The walk is the unwinder `std` already links**, `_Unwind_Backtrace` on
//! Unix and `RtlCaptureStackBackTrace` on Windows, not a frame-pointer walk. A
//! release build on x86_64 Linux and on Windows keeps no frame pointers, so a
//! frame-pointer walk there prints whatever the frame register held. The Unix
//! unwinder is called once at [`install`], so the handler finds its state ready
//! and allocates nothing. The frames of the handler itself are skipped up to
//! the faulting instruction when the platform's signal context gives it.
//!
//! # It ends the process as before
//!
//! **On Unix** it handles `SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE` and `SIGABRT`
//! with `SA_SIGINFO | SA_ONSTACK`, and keeps each signal's previous action. Once
//! the report is written it calls the previous handler, such as the one `std`
//! installs to print `thread '...' has overflowed its stack`. If the previous
//! action was the default, it restores the default and raises the signal again,
//! so the exit status and the core dump are what they were. A second fault,
//! inside the handler or on another thread while one report is being written,
//! goes straight to the default action.
//!
//! A handler installed later, such as wasmtime's for a guest's trap, runs first
//! and calls this one only for a fault that is not its own, so a trap a guest
//! program expects writes no report.
//!
//! **On Windows** it is an unhandled-exception filter, not a vectored handler.
//! A vectored handler runs on every first-chance exception, also one a handler
//! further up the stack would handle. The filter reports
//! `EXCEPTION_ACCESS_VIOLATION`, `EXCEPTION_ILLEGAL_INSTRUCTION`,
//! `EXCEPTION_INT_DIVIDE_BY_ZERO` and `EXCEPTION_STACK_OVERFLOW`, then calls the
//! filter it replaced or continues the search, so the exit code is what it
//! was. `std::process::abort` on Windows is a fast fail, which runs no filter,
//! so an abort there writes only the line its caller wrote before it.
//!
//! # What it spends
//!
//! Per `rule:programs/memory-priority`'s *Say what you spend*: a few statics,
//! one unwinder walk at install, and a 64 KiB alternate signal stack for the
//! installing thread if it has none. `std` gives the main thread and every
//! thread it spawns one already, so `nvs` allocates none. Nothing per request
//! and nothing on the request path.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The most return addresses a report prints.
pub const MAX_FRAMES: usize = 64;

/// How many frames the walk collects, so that the handler's own frames can be
/// skipped and [`MAX_FRAMES`] still remain.
const WALKED: usize = MAX_FRAMES + 16;

/// Whether [`install`] has run.
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// Whether a report is being written. A fault while it is set takes the
/// default action at once.
static REPORTING: AtomicBool = AtomicBool::new(false);

/// The main module's load address, read once at [`install`].
static BASE: AtomicUsize = AtomicUsize::new(0);

/// Installs the crash report for this process. A second call does nothing.
///
/// Call it on the main thread before another thread starts. The handlers are
/// process-wide, and the alternate signal stack this gives a thread without one
/// is that thread's. The handler that stood before is stored after the new one
/// is in place, so a fault on another thread in between would not reach it.
pub fn install() {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    BASE.store(platform::load_address(), Ordering::Relaxed);
    platform::install();
}

/// Writes `bytes` to standard error with one raw write, which takes no lock
/// and allocates nothing. A failed write is ignored: there is nowhere left to
/// say so.
#[cfg(unix)]
pub(crate) fn write_stderr(bytes: &[u8]) {
    #[expect(
        unsafe_code,
        reason = "`write` reads at most `bytes.len()` bytes from a live slice"
    )]
    unsafe {
        libc::write(2, bytes.as_ptr().cast(), bytes.len());
    }
}

/// Writes `bytes` to standard error with one raw write, which takes no lock
/// and allocates nothing. A failed write is ignored: there is nowhere left to
/// say so.
#[cfg(windows)]
pub(crate) fn write_stderr(bytes: &[u8]) {
    use windows_sys::Win32::Storage::FileSystem::WriteFile;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    let mut written = 0u32;
    #[expect(
        unsafe_code,
        reason = "`WriteFile` reads at most `len` bytes from a live slice of that \
                  length, and an invalid handle makes it fail, which is ignored"
    )]
    unsafe {
        WriteFile(
            GetStdHandle(STD_ERROR_HANDLE),
            bytes.as_ptr(),
            len,
            &raw mut written,
            std::ptr::null_mut(),
        );
    }
}

/// Writes nothing: a target with neither call has no report.
#[cfg(not(any(unix, windows)))]
pub(crate) fn write_stderr(_: &[u8]) {}

/// One line of the report, formatted on the stack.
struct Line {
    buf: [u8; 160],
    len: usize,
}

impl Line {
    const fn new() -> Self {
        Self {
            buf: [0; 160],
            len: 0,
        }
    }

    /// Appends `bytes`, cut at the end of the buffer.
    fn text(&mut self, bytes: &[u8]) -> &mut Self {
        for &byte in bytes {
            let Some(slot) = self.buf.get_mut(self.len) else {
                break;
            };
            *slot = byte;
            self.len += 1;
        }
        self
    }

    /// Appends `value` as `0x` and lowercase hex digits, with no leading zeros.
    fn hex(&mut self, value: usize) -> &mut Self {
        let mut digits = [0u8; 2 * size_of::<usize>()];
        let mut at = digits.len();
        let mut rest = value;
        loop {
            at -= 1;
            if let Some(slot) = digits.get_mut(at) {
                *slot = b"0123456789abcdef".get(rest & 0xf).copied().unwrap_or(b'0');
            }
            rest >>= 4;
            if rest == 0 || at == 0 {
                break;
            }
        }
        self.text(b"0x").text(digits.get(at..).unwrap_or(&[]))
    }

    /// Appends `value` in decimal.
    fn dec(&mut self, value: u64) -> &mut Self {
        let mut digits = [0u8; 20];
        let mut at = digits.len();
        let mut rest = value;
        loop {
            at -= 1;
            if let Some(slot) = digits.get_mut(at) {
                // `rest % 10` is below 10, so it fits a byte.
                *slot = b'0' + u8::try_from(rest % 10).unwrap_or(0);
            }
            rest /= 10;
            if rest == 0 || at == 0 {
                break;
            }
        }
        self.text(digits.get(at..).unwrap_or(&[]))
    }

    /// Appends a thread name in quotes. A byte outside printable ASCII is
    /// written as `?`, so a name cannot move the terminal's cursor.
    fn name(&mut self, name: &[u8]) -> &mut Self {
        self.text(b"\"");
        for &byte in name {
            let shown = if (0x20..0x7f).contains(&byte) && byte != b'"' {
                byte
            } else {
                b'?'
            };
            self.text(&[shown]);
        }
        self.text(b"\"")
    }

    /// Ends the line, writes it and empties the buffer.
    fn end(&mut self) {
        if self.len == self.buf.len() {
            self.len -= 1;
        }
        self.text(b"\n");
        write_stderr(self.buf.get(..self.len).unwrap_or(&[]));
        self.len = 0;
    }
}

/// Writes the lines every platform shares after the first two: the version and
/// load address, the stack from the faulting instruction on, and how to read it.
fn write_tail(line: &mut Line, frames: &[usize], pc: Option<usize>) {
    line.text(b"nvs ")
        .text(env!("CARGO_PKG_VERSION").as_bytes())
        .text(b", loaded at ")
        .hex(BASE.load(Ordering::Relaxed))
        .end();
    // The first frames are the handler's own. Start at the faulting
    // instruction when the walk found it, and print every frame when not.
    let from = pc
        .and_then(|pc| frames.iter().position(|&frame| frame == pc))
        .unwrap_or(0);
    line.text(b"stack, newest call first:").end();
    for &frame in frames.iter().skip(from).take(MAX_FRAMES) {
        line.text(b"  ").hex(frame).end();
    }
    line.text(platform::HINT).end();
}

#[cfg(unix)]
mod platform {
    use super::{Line, REPORTING, WALKED, write_tail};
    use core::ffi::{c_int, c_void};
    use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

    pub(super) const HINT: &[u8] =
        b"To find a source line, subtract the load address and run: addr2line -e nvs <result>";

    /// The signals a report is written for, with the words the first line uses.
    const SIGNALS: [(c_int, &[u8], &[u8]); 5] = [
        (libc::SIGSEGV, b"SIGSEGV", b"invalid memory access"),
        (libc::SIGBUS, b"SIGBUS", b"invalid memory access"),
        (libc::SIGILL, b"SIGILL", b"illegal instruction"),
        (libc::SIGFPE, b"SIGFPE", b"arithmetic error"),
        (libc::SIGABRT, b"SIGABRT", b"abort"),
    ];

    /// Each signal's previous handler, in [`SIGNALS`]'s order. Zero is the
    /// default action, which is `SIG_DFL` on every Unix.
    static PREVIOUS: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];

    /// Each signal's previous `sa_flags`, in [`SIGNALS`]'s order.
    static PREVIOUS_FLAGS: [AtomicI32; 5] = [const { AtomicI32::new(0) }; 5];

    /// The size of the alternate signal stack given to a thread without one.
    const ALT_STACK: usize = 64 * 1024;

    /// The opaque context `_Unwind_Backtrace` passes to its callback.
    #[repr(C)]
    struct UnwindContext {
        _private: [u8; 0],
    }

    /// `_URC_NO_REASON`: the walk goes on.
    const URC_NO_REASON: c_int = 0;
    /// `_URC_NORMAL_STOP`: the walk stops here.
    const URC_NORMAL_STOP: c_int = 4;

    #[expect(
        unsafe_code,
        reason = "the unwinder `std` links on every Unix target; the signatures \
                  are the Itanium C++ ABI's"
    )]
    unsafe extern "C" {
        fn _Unwind_Backtrace(
            trace: extern "C" fn(*mut UnwindContext, *mut c_void) -> c_int,
            state: *mut c_void,
        ) -> c_int;
        fn _Unwind_GetIP(context: *mut UnwindContext) -> usize;
    }

    /// What a walk has collected so far.
    struct Walk {
        frames: [usize; WALKED],
        count: usize,
    }

    extern "C" fn record(context: *mut UnwindContext, state: *mut c_void) -> c_int {
        #[expect(
            unsafe_code,
            reason = "`state` is the `Walk` `walk` passed, alive for the whole \
                      call, and `context` is the unwinder's own for this frame"
        )]
        let (walk, ip) = unsafe { (&mut *state.cast::<Walk>(), _Unwind_GetIP(context)) };
        let Some(slot) = walk.frames.get_mut(walk.count) else {
            return URC_NORMAL_STOP;
        };
        *slot = ip;
        walk.count += 1;
        URC_NO_REASON
    }

    /// Walks the current thread's stack, newest frame first.
    fn walk() -> Walk {
        let mut walk = Walk {
            frames: [0; WALKED],
            count: 0,
        };
        #[expect(
            unsafe_code,
            reason = "`record` only writes into `walk`, which outlives the call"
        )]
        unsafe {
            _Unwind_Backtrace(record, (&raw mut walk).cast());
        }
        walk
    }

    pub(super) fn load_address() -> usize {
        // SAFETY: zeroed is a valid `Dl_info`: every field is a pointer.
        #[expect(
            unsafe_code,
            reason = "`dladdr` reads an address of this binary's code and fills \
                      the `Dl_info` it is given"
        )]
        unsafe {
            let mut info: libc::Dl_info = core::mem::zeroed();
            let here = super::install as fn() as *const c_void;
            if libc::dladdr(here, &raw mut info) == 0 {
                return 0;
            }
            info.dli_fbase as usize
        }
    }

    pub(super) fn install() {
        give_alt_stack();
        // The unwinder finds and caches what it needs on its first walk, which
        // may allocate. This walk is that one, so the handler's walk does not.
        let _ = walk();
        let handler: extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void) = on_signal;
        for (index, &(signal, _, _)) in SIGNALS.iter().enumerate() {
            #[expect(
                unsafe_code,
                reason = "`sigaction` reads the action it is given and writes the \
                          previous one; zeroed is a valid empty `sigaction`"
            )]
            unsafe {
                let mut action: libc::sigaction = core::mem::zeroed();
                action.sa_sigaction = handler as usize;
                action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
                libc::sigemptyset(&raw mut action.sa_mask);
                let mut previous: libc::sigaction = core::mem::zeroed();
                if libc::sigaction(signal, &raw const action, &raw mut previous) == 0
                    && let (Some(handler), Some(flags)) =
                        (PREVIOUS.get(index), PREVIOUS_FLAGS.get(index))
                {
                    handler.store(previous.sa_sigaction, Ordering::Release);
                    flags.store(previous.sa_flags, Ordering::Release);
                }
            }
        }
    }

    /// Gives this thread an alternate signal stack if it has none, so that a
    /// stack overflow can still be reported.
    fn give_alt_stack() {
        #[expect(
            unsafe_code,
            reason = "`sigaltstack` reads and writes `stack_t`s on this stack; the \
                      new stack is leaked, so it lives as long as the thread"
        )]
        unsafe {
            let mut current: libc::stack_t = core::mem::zeroed();
            if libc::sigaltstack(core::ptr::null(), &raw mut current) == 0
                && current.ss_flags & libc::SS_DISABLE == 0
            {
                return;
            }
            let stack: &'static mut [u8] = Box::leak(vec![0u8; ALT_STACK].into_boxed_slice());
            let mut new: libc::stack_t = core::mem::zeroed();
            new.ss_sp = stack.as_mut_ptr().cast();
            new.ss_size = ALT_STACK;
            new.ss_flags = 0;
            libc::sigaltstack(&raw const new, core::ptr::null_mut());
        }
    }

    extern "C" fn on_signal(signal: c_int, info: *mut libc::siginfo_t, context: *mut c_void) {
        let index = SIGNALS.iter().position(|&(known, _, _)| known == signal);
        if REPORTING.swap(true, Ordering::AcqRel) {
            to_default(signal);
            return;
        }
        if let Some(&(_, name, what)) = index.and_then(|index| SIGNALS.get(index)) {
            report(signal, name, what, info, context);
        }
        chain(index, signal, info, context);
    }

    fn report(
        signal: c_int,
        name: &[u8],
        what: &[u8],
        info: *mut libc::siginfo_t,
        context: *mut c_void,
    ) {
        let mut line = Line::new();
        line.text(b"nvs crashed: ")
            .text(name)
            .text(b" (")
            .text(what)
            .text(b")");
        if signal != libc::SIGABRT && !info.is_null() {
            #[expect(
                unsafe_code,
                reason = "the kernel passed `info` for this signal, and it is \
                          live for the handler's whole run"
            )]
            let address = unsafe { (*info).si_addr() } as usize;
            line.text(b" at address ").hex(address);
        }
        line.end();
        line.text(b"thread: ");
        thread(&mut line);
        line.end();
        let walk = walk();
        let frames = walk.frames.get(..walk.count).unwrap_or(&[]);
        write_tail(&mut line, frames, pc(context));
    }

    /// Appends the thread's id and name.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn thread(line: &mut Line) {
        let mut name = [0u8; 16];
        #[expect(
            unsafe_code,
            reason = "`gettid` takes nothing; `PR_GET_NAME` writes at most 16 \
                      bytes, the length of `name`"
        )]
        let id = unsafe {
            libc::prctl(libc::PR_GET_NAME, name.as_mut_ptr());
            libc::syscall(libc::SYS_gettid)
        };
        let end = name
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(name.len());
        line.dec(u64::try_from(id).unwrap_or(0))
            .text(b" ")
            .name(name.get(..end).unwrap_or(&[]));
    }

    /// Appends the thread's id and name.
    #[cfg(target_os = "macos")]
    fn thread(line: &mut Line) {
        let mut name = [0u8; 64];
        let mut id = 0u64;
        #[expect(
            unsafe_code,
            reason = "both calls read the calling thread; the name is at most \
                      `name.len()` bytes, the id one `u64`"
        )]
        unsafe {
            libc::pthread_threadid_np(libc::pthread_self(), &raw mut id);
            libc::pthread_getname_np(libc::pthread_self(), name.as_mut_ptr().cast(), name.len());
        }
        let end = name
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(name.len());
        line.dec(id).text(b" ").name(name.get(..end).unwrap_or(&[]));
    }

    /// Appends nothing a target without a known call can read.
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
    fn thread(line: &mut Line) {
        line.text(b"?");
    }

    /// The faulting instruction's address, from the signal's context.
    #[allow(
        unsafe_code,
        reason = "the kernel passed `context` as this signal's `ucontext_t`, \
                  live for the handler's whole run"
    )]
    fn pc(context: *mut c_void) -> Option<usize> {
        if context.is_null() {
            return None;
        }
        let context = context.cast::<libc::ucontext_t>();
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let pc = unsafe {
            let at = usize::try_from(libc::REG_RIP).unwrap_or(0);
            (*context)
                .uc_mcontext
                .gregs
                .get(at)
                .and_then(|&pc| usize::try_from(pc).ok())
        };
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        let pc = unsafe { usize::try_from((*context).uc_mcontext.pc).ok() };
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let pc = unsafe {
            let machine = (*context).uc_mcontext;
            if machine.is_null() {
                None
            } else {
                usize::try_from((*machine).__ss.__pc).ok()
            }
        };
        #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
        let pc = unsafe {
            let machine = (*context).uc_mcontext;
            if machine.is_null() {
                None
            } else {
                usize::try_from((*machine).__ss.__rip).ok()
            }
        };
        #[cfg(not(any(
            all(
                target_os = "linux",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ),
            all(
                target_os = "macos",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ),
        )))]
        let pc = {
            let _ = context;
            None
        };
        pc
    }

    /// Calls the handler that was there before, or takes the default action.
    fn chain(
        index: Option<usize>,
        signal: c_int,
        info: *mut libc::siginfo_t,
        context: *mut c_void,
    ) {
        let handler = index
            .and_then(|index| PREVIOUS.get(index))
            .map_or(libc::SIG_DFL, |handler| handler.load(Ordering::Acquire));
        let flags = index
            .and_then(|index| PREVIOUS_FLAGS.get(index))
            .map_or(0, |flags| flags.load(Ordering::Acquire));
        if handler == libc::SIG_DFL || handler == libc::SIG_IGN {
            to_default(signal);
            return;
        }
        #[expect(
            unsafe_code,
            reason = "`handler` is the action `sigaction` returned for this \
                      signal, and `SA_SIGINFO` says which of the two shapes it has"
        )]
        unsafe {
            if flags & libc::SA_SIGINFO != 0 {
                let previous: extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void) =
                    core::mem::transmute(handler);
                previous(signal, info, context);
            } else {
                let previous: extern "C" fn(c_int) = core::mem::transmute(handler);
                previous(signal);
            }
        }
    }

    /// Restores the default action and raises the signal again. The signal is
    /// blocked while its handler runs, so it ends the process as soon as the
    /// handler returns, with the status and core dump the default gives.
    fn to_default(signal: c_int) {
        #[expect(
            unsafe_code,
            reason = "`signal` and `raise` take a signal number and no memory"
        )]
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::{Line, REPORTING, WALKED, write_tail};
    use core::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::Foundation::{
        EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_INT_DIVIDE_BY_ZERO,
        EXCEPTION_STACK_OVERFLOW, LocalFree,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, RtlCaptureStackBackTrace,
        SetUnhandledExceptionFilter,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetCurrentThreadId, GetThreadDescription,
    };

    pub(super) const HINT: &[u8] = b"To find a source line, subtract the load address and run: llvm-symbolizer --obj nvs.exe <result>";

    /// The filter that was there before, or zero.
    static PREVIOUS_FILTER: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn load_address() -> usize {
        #[expect(
            unsafe_code,
            reason = "`GetModuleHandleW(null)` names the process's own image and \
                      reads no memory"
        )]
        unsafe {
            GetModuleHandleW(core::ptr::null()) as usize
        }
    }

    pub(super) fn install() {
        #[expect(
            unsafe_code,
            reason = "`SetUnhandledExceptionFilter` swaps one process-wide function \
                      pointer and returns the old one"
        )]
        let previous = unsafe {
            SetUnhandledExceptionFilter(Some(
                on_exception as unsafe extern "system" fn(*const EXCEPTION_POINTERS) -> i32,
            ))
        };
        PREVIOUS_FILTER.store(
            previous.map_or(0, |filter| filter as usize),
            Ordering::Release,
        );
    }

    extern "system" fn on_exception(pointers: *const EXCEPTION_POINTERS) -> i32 {
        #[expect(
            unsafe_code,
            reason = "Windows passes live exception pointers to a filter for the \
                      whole call, and the filter it replaced takes the same ones"
        )]
        unsafe {
            let record = if pointers.is_null() {
                core::ptr::null_mut()
            } else {
                (*pointers).ExceptionRecord
            };
            if !record.is_null() && !REPORTING.swap(true, Ordering::AcqRel) {
                let record = &*record;
                if let Some((name, what)) = describe(record.ExceptionCode) {
                    let address = if record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION {
                        record.ExceptionInformation.get(1).copied().unwrap_or(0)
                    } else {
                        record.ExceptionAddress as usize
                    };
                    report(name, what, address, record.ExceptionAddress as usize);
                }
            }
            let previous = PREVIOUS_FILTER.load(Ordering::Acquire);
            if previous == 0 {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let previous: unsafe extern "system" fn(*const EXCEPTION_POINTERS) -> i32 =
                core::mem::transmute(previous);
            previous(pointers)
        }
    }

    /// The exception codes a report is written for, with the words the first
    /// line uses.
    fn describe(code: i32) -> Option<(&'static [u8], &'static [u8])> {
        match code {
            EXCEPTION_ACCESS_VIOLATION => {
                Some((b"EXCEPTION_ACCESS_VIOLATION", b"invalid memory access"))
            }
            EXCEPTION_ILLEGAL_INSTRUCTION => {
                Some((b"EXCEPTION_ILLEGAL_INSTRUCTION", b"illegal instruction"))
            }
            EXCEPTION_INT_DIVIDE_BY_ZERO => {
                Some((b"EXCEPTION_INT_DIVIDE_BY_ZERO", b"integer division by zero"))
            }
            EXCEPTION_STACK_OVERFLOW => Some((b"EXCEPTION_STACK_OVERFLOW", b"stack overflow")),
            _ => None,
        }
    }

    fn report(name: &[u8], what: &[u8], address: usize, pc: usize) {
        let mut line = Line::new();
        line.text(b"nvs crashed: ")
            .text(name)
            .text(b" (")
            .text(what)
            .text(b") at address ")
            .hex(address)
            .end();
        line.text(b"thread: ");
        thread(&mut line);
        line.end();
        let mut frames = [0usize; WALKED];
        let capacity = u32::try_from(frames.len()).unwrap_or(0);
        #[expect(
            unsafe_code,
            reason = "`RtlCaptureStackBackTrace` writes at most `capacity` \
                      addresses into `frames`, which has that many"
        )]
        let count = unsafe {
            RtlCaptureStackBackTrace(
                0,
                capacity,
                frames.as_mut_ptr().cast::<*mut c_void>(),
                core::ptr::null_mut(),
            )
        };
        let frames = frames.get(..usize::from(count)).unwrap_or(&[]);
        write_tail(&mut line, frames, Some(pc));
    }

    /// Appends the thread's id and its description, which `std` sets for a
    /// named thread. The description is the one thing the report allocates,
    /// from the process heap Windows keeps, not from the heap Novis uses.
    fn thread(line: &mut Line) {
        let mut text: *mut u16 = core::ptr::null_mut();
        #[expect(
            unsafe_code,
            reason = "`GetThreadDescription` writes one pointer to a string it \
                      allocated, which is read up to its zero and freed once"
        )]
        unsafe {
            line.dec(u64::from(GetCurrentThreadId())).text(b" ");
            if GetThreadDescription(GetCurrentThread(), &raw mut text) < 0 || text.is_null() {
                line.name(b"");
                return;
            }
            let mut name = [0u8; 64];
            let mut len = 0;
            while let Some(slot) = name.get_mut(len) {
                let unit = *text.add(len);
                if unit == 0 {
                    break;
                }
                *slot = u8::try_from(unit).unwrap_or(b'?');
                len += 1;
            }
            line.name(name.get(..len).unwrap_or(&[]));
            LocalFree(text.cast());
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    pub(super) const HINT: &[u8] = b"";

    pub(super) fn load_address() -> usize {
        0
    }

    pub(super) fn install() {}
}
