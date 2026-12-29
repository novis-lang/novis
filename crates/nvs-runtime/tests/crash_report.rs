//! `rule:observability/a-crash-writes-a-report-to-stderr`: a crash writes its
//! report to stderr and ends the process with the status it had before.
//!
//! Each test runs this test binary again as a child, with `NVS_CRASH_CASE`
//! naming the crash to cause, and reads the child's stderr and exit status. A
//! second child causes the same crash with no report installed, and the two
//! statuses must be equal. The same test, run in the child, sees the variable
//! and crashes instead of spawning.

use std::process::Output;

/// The variable that names the crash a child causes.
const CASE: &str = "NVS_CRASH_CASE";
/// Set in a child that installs the report. Without it the child crashes bare.
const INSTALL: &str = "NVS_CRASH_INSTALL";
/// The line the earlier handler writes.
const EARLIER: &str = "the earlier handler ran";

/// Runs `test` again as a child that causes `case`, and returns what it wrote.
fn child(test: &str, case: &str, install: bool) -> Output {
    // The child is this test binary, and it reads no file in the tree.
    let mut command = nvs_repo::spawn(
        std::env::current_exe().expect("the test binary's path"),
        &[],
    );
    command
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(CASE, case);
    if install {
        command.env(INSTALL, "1");
    } else {
        command.env_remove(INSTALL);
    }
    command.output().expect("the child runs")
}

/// The child's half: when this process is a child, cause the crash and never
/// return.
fn crash_if_asked() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    quiet_error_box();
    if case == "earlier" {
        install_earlier_handler();
    }
    if std::env::var_os(INSTALL).is_some() {
        nvs_runtime::crash::install();
    }
    match case.as_str() {
        "fault" | "earlier" => fault(),
        "abort" => std::process::abort(),
        "overflow" => {
            overflow(0);
        }
        "thread" => {
            let probe = std::thread::Builder::new()
                .name("crash-probe".to_owned())
                .spawn(fault)
                .expect("the thread starts");
            let _ = probe.join();
        }
        other => panic!("no crash case is named {other}"),
    }
    unreachable!("the crash ended the child");
}

/// Writes to an address no process maps.
fn fault() {
    #[expect(
        unsafe_code,
        reason = "the write is the crash under test: address 0x10 is in the \
                  page every platform leaves unmapped"
    )]
    unsafe {
        std::ptr::write_volatile(std::ptr::without_provenance_mut::<u8>(0x10), 1);
    }
}

/// Calls itself until the thread's stack is full.
#[expect(
    unconditional_recursion,
    reason = "the stack that ends is the crash under test"
)]
fn overflow(depth: u64) -> u64 {
    let frame = std::hint::black_box([depth; 64]);
    overflow(depth + 1) + frame[0]
}

/// Keeps Windows Error Reporting from opening a dialog for the child's crash.
#[cfg(windows)]
fn quiet_error_box() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
    };
    #[expect(unsafe_code, reason = "`SetErrorMode` sets one process flag")]
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
}

#[cfg(not(windows))]
fn quiet_error_box() {}

/// Installs a handler of the child's own for the fault, before the report's.
#[cfg(unix)]
fn install_earlier_handler() {
    extern "C" fn earlier(_: libc::c_int, _: *mut libc::siginfo_t, _: *mut core::ffi::c_void) {
        let line = b"the earlier handler ran\n";
        #[expect(
            unsafe_code,
            reason = "a raw write of a static line, and the default action back"
        )]
        unsafe {
            libc::write(2, line.as_ptr().cast(), line.len());
            libc::signal(libc::SIGSEGV, libc::SIG_DFL);
            libc::signal(libc::SIGBUS, libc::SIG_DFL);
        }
    }
    let handler: extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut core::ffi::c_void) = earlier;
    for signal in [libc::SIGSEGV, libc::SIGBUS] {
        #[expect(unsafe_code, reason = "`sigaction` reads one action from this stack")]
        unsafe {
            let mut action: libc::sigaction = core::mem::zeroed();
            action.sa_sigaction = handler as usize;
            action.sa_flags = libc::SA_SIGINFO;
            libc::sigemptyset(&raw mut action.sa_mask);
            libc::sigaction(signal, &raw const action, core::ptr::null_mut());
        }
    }
}

/// Installs an unhandled-exception filter of the child's own, before the
/// report's.
#[cfg(windows)]
fn install_earlier_handler() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
    };
    extern "system" fn earlier(_: *const EXCEPTION_POINTERS) -> i32 {
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "{EARLIER}");
        EXCEPTION_CONTINUE_SEARCH
    }
    #[expect(unsafe_code, reason = "swaps one process-wide function pointer")]
    unsafe {
        SetUnhandledExceptionFilter(Some(
            earlier as unsafe extern "system" fn(*const EXCEPTION_POINTERS) -> i32,
        ));
    }
}

#[cfg(not(any(unix, windows)))]
fn install_earlier_handler() {}

/// How a child ended: its exit code, or on Unix the signal that ended it.
fn ending(output: &Output) -> (Option<i32>, Option<i32>) {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&output.status);
    #[cfg(not(unix))]
    let signal = None;
    (output.status.code(), signal)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Runs `case` bare and with the report, checks that both end the same way and
/// that the bare one failed, and returns the reported child's stderr. A stack
/// overflow under a sanitizer only has to fail in both.
fn crash_both_ways(test: &str, case: &str) -> String {
    let bare = child(test, case, false);
    let reported = child(test, case, true);
    assert!(
        !bare.status.success(),
        "the bare child crashed: {}",
        stderr(&bare)
    );
    if case == "overflow" && cfg!(feature = "sanitizer") {
        // A sanitizer's own handler ends a process with an exit code. The bare child's thread has
        // no signal stack to run it on, so the signal ends that child, and the report's stack lets
        // the handler run in the other.
        assert!(
            !reported.status.success(),
            "the child with a report ended well: {}",
            stderr(&reported)
        );
    } else {
        assert_eq!(
            ending(&reported),
            ending(&bare),
            "the report changed how the process ended; its stderr: {}",
            stderr(&reported)
        );
    }
    let text = stderr(&reported);
    assert!(
        !stderr(&bare).contains("nvs crashed:"),
        "a child with no report installed wrote one"
    );
    text
}

/// A fault writes the first line, the version line and a stack, and the
/// process ends with the signal or exception code it had before.
#[test]
fn a_fault_writes_its_report_and_ends_as_before() {
    crash_if_asked();
    let text = crash_both_ways("a_fault_writes_its_report_and_ends_as_before", "fault");
    assert!(text.contains("nvs crashed: "), "no report in: {text}");
    assert!(
        text.contains("at address 0x10"),
        "no fault address in: {text}"
    );
    assert!(
        text.contains(", loaded at 0x"),
        "no load address in: {text}"
    );
    assert!(
        text.contains("stack, newest call first:\n  0x"),
        "no stack in: {text}"
    );
    assert!(text.contains("To find a source line"), "no hint in: {text}");
}

/// An abort writes the report on Unix and ends with `SIGABRT` as before. On
/// Windows `std::process::abort` is a fast fail, which runs no handler, so
/// the child writes nothing and still ends as before.
#[test]
fn an_abort_writes_its_report_and_ends_as_before() {
    crash_if_asked();
    let text = crash_both_ways("an_abort_writes_its_report_and_ends_as_before", "abort");
    if cfg!(unix) {
        assert!(
            text.contains("nvs crashed: SIGABRT (abort)\n"),
            "no abort report in: {text}"
        );
        assert!(
            text.contains("stack, newest call first:"),
            "no stack in: {text}"
        );
    } else {
        assert!(
            !text.contains("nvs crashed:"),
            "a fast fail ran a handler: {text}"
        );
    }
}

/// The report's second line names the thread that faulted, not the main one.
#[test]
fn a_report_names_the_thread_that_faulted() {
    crash_if_asked();
    let text = crash_both_ways("a_report_names_the_thread_that_faulted", "thread");
    let thread = text
        .lines()
        .find(|line| line.starts_with("thread: "))
        .unwrap_or_else(|| panic!("no thread line in: {text}"));
    assert!(
        thread.ends_with(" \"crash-probe\""),
        "the thread line names another thread: {thread}"
    );
}

/// A full stack still gets its report. The handler of a Unix signal then needs a stack of its own,
/// because the thread's has no room for a call.
#[test]
fn a_stack_overflow_writes_its_report_and_ends_as_before() {
    crash_if_asked();
    let text = crash_both_ways(
        "a_stack_overflow_writes_its_report_and_ends_as_before",
        "overflow",
    );
    assert!(text.contains("nvs crashed: "), "no report in: {text}");
}

/// A handler installed before the report still runs after it, and the process
/// ends as that handler ends it.
#[test]
fn a_handler_installed_before_still_runs() {
    crash_if_asked();
    let text = crash_both_ways("a_handler_installed_before_still_runs", "earlier");
    let report = text
        .find("nvs crashed: ")
        .unwrap_or_else(|| panic!("no report in: {text}"));
    let earlier = text
        .find(EARLIER)
        .unwrap_or_else(|| panic!("the earlier handler did not run: {text}"));
    assert!(
        report < earlier,
        "the earlier handler ran before the report: {text}"
    );
}
