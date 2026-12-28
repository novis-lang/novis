//! How many descriptors the system lets this process open, and how a server
//! raises that number.
//!
//! Unix gives a process two limits: a soft one, which `open` and `accept` stop
//! at, and a hard one, which the process may raise the soft one to. The soft
//! one is often 1,024, also under systemd, because a program that calls
//! `select` breaks past that number. `nvs` calls no `select`. A server takes
//! one descriptor per connection, so 1,024 is far below what `[server]
//! max_in_flight` admits, and a few requests together could fill it.
//!
//! So `nvs serve` calls [`raise`] at the top of its boot. The hard limit stays
//! the operator's, and it is what [`crate::Ctx::room_for_handle`]'s share is
//! counted from.
//!
//! A child process inherits the soft limit, and a child may be a program that
//! calls `select`. `give_back` sets the old one on each child of
//! `Core\Process` on Linux, right after it starts. The child may run for a
//! moment with the raised one, which matters only to a program that reads its
//! limit first of all. macOS has no call that sets another process's limit, and
//! a hook in the child would make each start a fork
//! ([`crate::child_start`]), so a child keeps the raised one there.
//!
//! Windows has no such limit per process.
//!
//! **What it spends:** two calls per server start, and one per child start on
//! Linux.

#[cfg(unix)]
use std::sync::OnceLock;

/// The two limits this process had before [`raise`] changed the soft one.
#[cfg(unix)]
static BEFORE: OnceLock<libc::rlimit> = OnceLock::new();

/// The most descriptors macOS lets a process ask for, `OPEN_MAX` of its
/// `sys/syslimits.h`. The `libc` crate does not have it.
#[cfg(target_os = "macos")]
const OPEN_MAX: libc::rlim_t = 10_240;

/// Raises this process's soft limit to its hard one, and on macOS to
/// `OPEN_MAX` at most, because the system refuses more there.
///
/// A limit the system does not let this process change stays as it is: the
/// server then runs as it does under a low hard limit.
#[cfg(unix)]
pub fn raise() {
    let Some(before) = read() else {
        return;
    };
    #[cfg(target_os = "macos")]
    let most = before.rlim_max.min(OPEN_MAX);
    #[cfg(not(target_os = "macos"))]
    let most = before.rlim_max;
    if before.rlim_cur >= most {
        return;
    }
    let raised = libc::rlimit {
        rlim_cur: most,
        rlim_max: before.rlim_max,
    };
    #[expect(
        unsafe_code,
        reason = "`std` does not set the limit. The argument is a `rlimit` on this stack"
    )]
    // SAFETY: the call reads one `rlimit` through a pointer that is valid for it.
    let set = unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const raised) };
    if set == 0 {
        let _ = BEFORE.set(before);
    }
}

/// [`raise`] on Windows, which has no such limit.
#[cfg(not(unix))]
pub fn raise() {}

/// How many descriptors the system lets this process open, or `None` where it
/// names no limit.
#[cfg(unix)]
pub(crate) fn limit() -> Option<u64> {
    read()
        .map(|limit| limit.rlim_cur)
        .filter(|&soft| soft != libc::RLIM_INFINITY)
}

/// [`limit`] on Windows, which has no such limit per process.
#[cfg(not(unix))]
pub(crate) fn limit() -> Option<u64> {
    None
}

/// Both limits of this process, or `None` where the system does not say.
#[cfg(unix)]
fn read() -> Option<libc::rlimit> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    #[expect(
        unsafe_code,
        reason = "`std` does not read the limit. The out-parameter is a `rlimit` on this stack"
    )]
    // SAFETY: the call writes one `rlimit` through a pointer that is valid for it.
    let read = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) };
    (read == 0).then_some(limit)
}

/// Sets the limits this process had before [`raise`] on `child`, which has not
/// been waited for, so its process id is still its own.
///
/// A child the system does not let this process change, such as a set-user-ID
/// program, keeps the raised limit.
#[cfg(target_os = "linux")]
pub(crate) fn give_back(child: &std::process::Child) {
    let (Some(before), Ok(pid)) = (BEFORE.get(), libc::pid_t::try_from(child.id())) else {
        return;
    };
    #[expect(
        unsafe_code,
        reason = "`std` has no call for another process's limit. The new limit is a `rlimit` in \
                  a static, and no old one is asked for"
    )]
    // SAFETY: the call reads one `rlimit` through a pointer that is valid for it, and a null
    // out-pointer asks it to write nothing.
    let _ = unsafe { libc::prlimit(pid, libc::RLIMIT_NOFILE, before, std::ptr::null_mut()) };
}

#[cfg(all(test, unix))]
mod tests {
    use std::process::Stdio;

    /// A server's process gets the hard limit, and on Linux a child it starts
    /// gets the old soft one back. The limit is the whole process's, so a copy
    /// of this test runs it, started with a soft limit of 256.
    #[test]
    #[cfg_attr(miri, ignore = "it starts a process")]
    fn a_server_raises_its_limit_and_its_children_keep_the_old_one() {
        const CHILD: &str = "NVS_TEST_RAISED_DESCRIPTORS";
        if std::env::var_os(CHILD).is_some() {
            assert_eq!(super::limit(), Some(256));
            super::raise();
            assert!(super::limit().is_none_or(|soft| soft > 256));
            #[cfg(target_os = "linux")]
            assert_eq!(limit_of_a_child(), "256");
            return;
        }
        let ended = nvs_repo::spawn("sh", &[])
            .args(["-c", "ulimit -Sn 256 && exec \"$0\" \"$@\""])
            .arg(std::env::current_exe().expect("this test's path"))
            .args([
                "--exact",
                "descriptors::tests::a_server_raises_its_limit_and_its_children_keep_the_old_one",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::null())
            .output()
            .expect("the copy starts");
        let printed = String::from_utf8_lossy(&ended.stdout);
        let reported = String::from_utf8_lossy(&ended.stderr);
        assert!(ended.status.success(), "{printed}{reported}");
        assert!(printed.contains("1 passed"), "{printed}{reported}");
    }

    /// The soft limit a child of `Core\Process` reads. It waits for a line
    /// first, which is written once the start has returned.
    #[cfg(target_os = "linux")]
    fn limit_of_a_child() -> String {
        use std::io::Write as _;

        let mut command = nvs_repo::spawn("sh", &[]);
        command
            .args(["-c", "read -r line; ulimit -Sn"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let (mut child, _) = crate::child_start::spawn(&mut command).expect("the child starts");
        child
            .stdin
            .take()
            .expect("the input is a pipe")
            .write_all(b"go\n")
            .expect("the child reads");
        let ended = child.wait_with_output().expect("the child ends");
        String::from_utf8_lossy(&ended.stdout).trim().to_owned()
    }
}
