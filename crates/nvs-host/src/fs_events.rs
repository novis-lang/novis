//! Whether a directory's file system sends change events at all.
//!
//! A development server's file watcher (`crates/nvs-cli/src/watcher.rs`) sets one watch per
//! directory. On a network or user-space file system the watch is set without an error and no
//! event ever comes, because the change happened on another machine or in another process the
//! kernel does not see. [`without_events`] names such a file system before the watch is set, so
//! the server logs once that its timed check finds those changes
//! (`rule:config/an-edit-reaches-the-next-request-without-a-restart`).
//!
//! - **Linux:** `statfs`'s `f_type` names NFS, CIFS, SMB, 9p (WSL's `/mnt/<drive>`), FUSE, Ceph
//!   and AFS.
//! - **macOS:** `statfs`'s `f_fstypename` names `nfs`, `smbfs` and `webdav`.
//! - **Windows:** `GetDriveTypeW` on the path's volume names a network drive.
//!
//! A path the call cannot read gives `None`: the watch is then tried, and a watch that fails has
//! its own line. The answer is a hint, like the events: a file system missing from these lists
//! costs a delay up to `revalidate_freq`, never stale code.
//!
//! Cost: one system call per new watched directory, off the request path.

use std::path::Path;

/// The file system `dir` is on, such as `"an NFS file system"`, when it sends no change events,
/// or `None` when it does or when the call fails.
#[must_use]
pub fn without_events(dir: &Path) -> Option<&'static str> {
    platform::without_events(dir)
}

#[cfg(target_os = "linux")]
mod platform {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;

    /// `f_type` values from `linux/magic.h` and the file systems' own headers.
    ///
    /// Ceph and both AFS numbers were read from `/usr/include/linux/magic.h` of the 6.18 kernel
    /// headers: `CEPH_SUPER_MAGIC`, `AFS_SUPER_MAGIC` (OpenAFS) and `AFS_FS_MAGIC` (the kernel's
    /// own AFS client).
    const KINDS: [(i128, &str); 9] = [
        (0x6969, "an NFS file system"),
        (0xFF53_4D42, "a CIFS file system"),
        (0x517B, "an SMB file system"),
        (0xFE53_4D42, "an SMB file system"),
        (0x0102_1997, "a 9p file system"),
        (0x6573_5546, "a FUSE file system"),
        (0x00C3_6400, "a Ceph file system"),
        (0x5346_414F, "an AFS file system"),
        (0x6B41_4653, "an AFS file system"),
    ];

    pub(super) fn without_events(dir: &Path) -> Option<&'static str> {
        let path = CString::new(dir.as_os_str().as_bytes()).ok()?;
        #[allow(
            unsafe_code,
            reason = "`statfs` reads a NUL-terminated path this function owns for the whole call, \
                      and writes into a stack `statfs` it owns exclusively. The struct is plain \
                      data with no invalid bit pattern, so a zeroed one is a valid value, and it \
                      is read only when the call succeeded."
        )]
        let kind = unsafe {
            let mut stat: libc::statfs = std::mem::zeroed();
            (libc::statfs(path.as_ptr(), &raw mut stat) == 0).then_some(stat.f_type)
        }?;
        let kind = i128::from(kind);
        KINDS
            .iter()
            .find(|(magic, _)| *magic == kind)
            .map(|(_, name)| *name)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::{CStr, CString};
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;

    /// `f_fstypename` values of the network file systems macOS ships.
    const KINDS: [(&str, &str); 3] = [
        ("nfs", "an NFS file system"),
        ("smbfs", "an SMB file system"),
        ("webdav", "a WebDAV file system"),
    ];

    pub(super) fn without_events(dir: &Path) -> Option<&'static str> {
        let path = CString::new(dir.as_os_str().as_bytes()).ok()?;
        #[allow(
            unsafe_code,
            reason = "`statfs` reads a NUL-terminated path this function owns for the whole call, \
                      and writes into a stack `statfs` it owns exclusively. The struct is plain \
                      data with no invalid bit pattern, so a zeroed one is a valid value, and it \
                      is read only when the call succeeded. The kernel NUL-terminates \
                      `f_fstypename` inside its 16 bytes, and `CStr::from_bytes_until_nul` \
                      checks that again without reading past the array."
        )]
        let name = unsafe {
            let mut stat: libc::statfs = std::mem::zeroed();
            (libc::statfs(path.as_ptr(), &raw mut stat) == 0).then_some(stat.f_fstypename)
        }?;
        let bytes: Vec<u8> = name.iter().map(|&c| c.to_ne_bytes()[0]).collect();
        let name = CStr::from_bytes_until_nul(&bytes).ok()?.to_str().ok()?;
        KINDS
            .iter()
            .find(|(kind, _)| *kind == name)
            .map(|(_, label)| *label)
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::ffi::OsStrExt as _;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW};

    /// `GetDriveTypeW`'s answer for a network drive. `windows-sys` names it under
    /// `Win32_System_WindowsProgramming`, a feature this tree does not otherwise take.
    const DRIVE_REMOTE: u32 = 4;

    /// The longest volume path read back: a `\\?\` path's limit.
    const ROOT: usize = 32_768;

    pub(super) fn without_events(dir: &Path) -> Option<&'static str> {
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut root = vec![0_u16; ROOT];
        let length = u32::try_from(root.len()).ok()?;
        #[allow(
            unsafe_code,
            reason = "`GetVolumePathNameW` reads a NUL-terminated path this function owns for the \
                      whole call, and writes at most `length` UTF-16 units, NUL included, into a \
                      buffer of exactly that length it owns exclusively. `GetDriveTypeW` reads \
                      the NUL-terminated root that call wrote, and is called only when it \
                      succeeded."
        )]
        let kind = unsafe {
            (GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), length) != 0)
                .then(|| GetDriveTypeW(root.as_ptr()))
        }?;
        (kind == DRIVE_REMOTE).then_some("a network drive")
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use std::path::Path;

    pub(super) fn without_events(_dir: &Path) -> Option<&'static str> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg_attr(miri, ignore = "Miri cannot call statfs or GetDriveTypeW")]
    fn a_local_directory_sends_events() {
        // The build directory is on a local disk on every CI runner.
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(without_events(here), None);
    }
}
