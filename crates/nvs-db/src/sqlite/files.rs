//! The files one SQLite connection may reach: its database, that database's journal and its
//! write-ahead log.
//!
//! **A journal can name another file.** When SQLite finds a rollback journal beside a database, it
//! reads the name of a super-journal from the journal's end. It checks whether that file exists,
//! reads the paths the file lists, opens each of them, and may delete the super-journal. SQLite
//! writes such a journal only for a transaction over attached databases, which no connection here
//! can have. But a program with `fs.write` for the database's folder can write one, and every path
//! in it would be reached without a grant. On Windows a path such as `\\host\share` is a network
//! connection.
//!
//! So a connection to a file gets a file system of its own ([`OwnFiles`]), which passes each call to
//! the platform's and stops one that names another file. The error is SQLite's `SQLITE_AUTH`. The
//! journal stays as it is, because a rollback without its super-journal could leave a real
//! database half written.
//!
//! **A link can lead out of the folder a grant was checked on.** A program's path is resolved and its
//! grant is checked on the result, and SQLite then opens that text by name. So a connection whose
//! path was checked ([`Vfs::granted`]) opens that database alone, and each file is opened, looked for
//! or deleted only where its path has no link in it at that moment ([`has_no_link`]). After the
//! database is open, both the path and the open file are compared once more, because the folder may
//! change during the open. SQLite takes no open handle, so somebody who swaps the folder twice within
//! that one open, at the right two moments, is not stopped.
//!
//! **What it spends:** one allocation of about 300 bytes and two short locks of SQLite's list of
//! file systems per open, and one or two compares of a path per file SQLite opens, looks for or
//! deletes. A path whose grant was checked costs two copies of it per open, and one resolution of its
//! folder and one look at the name for each such file. In the `delete` journal mode that is a few per
//! transaction that writes. A read or a write of an open file does not pass here.
//!
//! **Declined:**
//! - **A look at the journal before the open.** A program can write the journal after it, and a
//!   connection in the `delete` journal mode looks for one at the start of each transaction.
//! - **One file system for the whole process.** SQLite does not pass the connection to a call, so the
//!   call could not know which database's journal it may read.

use std::ffi::{CStr, CString, c_char, c_int};
use std::ops::Deref;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::hooks::Action;
use rusqlite::{Connection, OpenFlags, ffi};

/// An open SQLite connection, with the file system it reaches its files through.
///
/// It gives out `&Connection` and never `&mut Connection`. A caller with the second could move the
/// connection out, and it would then outlive its file system.
#[derive(Debug)]
pub(crate) struct Opened {
    /// Declared first, so it is closed before [`Self::_files`] is freed.
    connection: Connection,
    /// `None` for a database with no file.
    _files: Option<OwnFiles>,
}

impl Opened {
    /// Opens `path` with `flags`. A `path` that names a file reaches that database's files alone.
    /// `no_links` is [`super::SqliteTarget::no_links`].
    ///
    /// # Errors
    ///
    /// What SQLite returned for the open.
    pub(super) fn open(path: &Path, flags: OpenFlags, no_links: bool) -> rusqlite::Result<Self> {
        if in_memory(path) {
            return Connection::open_with_flags(path, flags).map(Self::without_files);
        }
        let granted = if no_links {
            Some(CString::new(path.to_string_lossy().as_bytes())?)
        } else {
            None
        };
        let files = OwnFiles::register(granted)?;
        let connection = Connection::open_with_flags_and_vfs(path, flags, files.name.as_c_str())?;
        files.unlist();
        Ok(Self {
            connection,
            _files: Some(files),
        })
    }

    /// Installs the connection's authorizer, calls `changed` with the action and the key of each
    /// row a statement changes, and interrupts a statement once `passed` gives `true`.
    ///
    /// # Errors
    ///
    /// What SQLite returned for one of the three.
    pub(super) fn hook(
        &mut self,
        mut changed: impl FnMut(Action, i64) + Send + 'static,
        passed: impl FnMut() -> bool + Send + 'static,
    ) -> rusqlite::Result<()> {
        self.connection.authorizer(Some(super::authorize))?;
        self.connection.update_hook(Some(
            move |action, _database: &str, _table: &str, rowid: i64| changed(action, rowid),
        ))?;
        self.connection
            .progress_handler(super::INTERRUPT_EVERY, Some(passed))
    }

    /// `connection`, which reaches its files through the platform's own file system.
    pub(crate) const fn without_files(connection: Connection) -> Self {
        Self {
            connection,
            _files: None,
        }
    }
}

impl Deref for Opened {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

/// Whether `path` is a database with no file. A URI with `mode=memory` may also be shared by
/// several connections, and SQLite shares one only between connections with the same file system.
///
/// Only a configuration block's `path` may be a URI. One that is read wrong here gets a private
/// file system, which is the stricter side.
fn in_memory(path: &Path) -> bool {
    let path = path.to_string_lossy();
    path.is_empty()
        || path == ":memory:"
        || path.starts_with("file::memory:")
        || (path.starts_with("file:") && path.contains("mode=memory"))
}

/// What SQLite's calls get back as their first argument.
///
/// `repr(C)` with [`Self::base`] first, so a pointer to it is a pointer to the whole.
#[repr(C)]
struct Vfs {
    /// SQLite's record. SQLite writes its `pNext` while the record is on its list, so nothing here
    /// makes a reference to it.
    base: ffi::sqlite3_vfs,
    /// The platform's file system, which SQLite never frees.
    system: *mut ffi::sqlite3_vfs,
    /// The path of the database, as SQLite resolved it. Set by the first open of a main database.
    database: OnceLock<CString>,
    /// The resolved path a grant was checked on, which is the only database this may open. `None`
    /// for a path no grant was checked on.
    granted: Option<CString>,
}

/// One [`Vfs`], freed when this is dropped.
///
/// The connection that was opened with it must be closed first, which [`Opened`]'s field order
/// does.
#[derive(Debug)]
struct OwnFiles {
    vfs: NonNull<Vfs>,
    /// The name SQLite finds it by, which `base` points into.
    name: CString,
}

// SAFETY: this is the only owner of `vfs` beside the connection, which crosses threads with it and
// is used by one thread at a time. `system` points at a record of the whole process, and every
// function in it may be called from any thread.
#[expect(
    unsafe_code,
    reason = "a raw pointer is not `Send`; this one is owned here and points at nothing of a thread"
)]
unsafe impl Send for OwnFiles {}

impl OwnFiles {
    /// Makes a file system and puts it on SQLite's list, under a name no other one has.
    /// `granted` is [`Vfs::granted`].
    fn register(granted: Option<CString>) -> rusqlite::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        let name = CString::new(format!("nvs-{}", NEXT.fetch_add(1, Ordering::Relaxed)))?;
        // SAFETY: a null name asks for the default file system, and the call initializes SQLite
        // itself where nothing has yet.
        #[expect(
            unsafe_code,
            reason = "`rusqlite` has no safe call for the default file system"
        )]
        let system = unsafe { ffi::sqlite3_vfs_find(ptr::null()) };
        if system.is_null() {
            return Err(failed(ffi::SQLITE_ERROR));
        }
        // SAFETY: `system` is a live record of SQLite's. Each field read here is constant from its
        // registration on. `pNext`, which SQLite changes under its own lock, is not read. `name`'s
        // text is on the heap, so it stays in place when `name` moves into the result. SQLite calls
        // the copied functions with this record and not with `system`. In the bundled source they
        // read `pAppData`, `mxPathname`, `zName` and `xOpen` of it, and all four are set here.
        #[expect(
            unsafe_code,
            reason = "the platform's record is reached through the pointer SQLite returned"
        )]
        let base = unsafe {
            ffi::sqlite3_vfs {
                // Version 3 adds the calls that replace system calls, which only SQLite's own
                // tests use.
                iVersion: (*system).iVersion.min(2),
                szOsFile: (*system).szOsFile,
                mxPathname: (*system).mxPathname,
                pNext: ptr::null_mut(),
                zName: name.as_ptr(),
                pAppData: (*system).pAppData,
                xOpen: Some(open),
                xDelete: Some(delete),
                xAccess: Some(access),
                xFullPathname: (*system).xFullPathname,
                xDlOpen: (*system).xDlOpen,
                xDlError: (*system).xDlError,
                xDlSym: (*system).xDlSym,
                xDlClose: (*system).xDlClose,
                xRandomness: (*system).xRandomness,
                xSleep: (*system).xSleep,
                xCurrentTime: (*system).xCurrentTime,
                xGetLastError: (*system).xGetLastError,
                xCurrentTimeInt64: (*system).xCurrentTimeInt64,
                xSetSystemCall: None,
                xGetSystemCall: None,
                xNextSystemCall: None,
            }
        };
        let vfs = NonNull::from(Box::leak(Box::new(Vfs {
            base,
            system,
            database: OnceLock::new(),
            granted,
        })));
        let files = Self { vfs, name };
        // SAFETY: the record is complete, and it stays in place until `Drop` takes it off the list.
        // The `0` keeps the platform's file system the default.
        #[expect(
            unsafe_code,
            reason = "`rusqlite` has no safe call that registers a file system"
        )]
        let registered = unsafe { ffi::sqlite3_vfs_register(files.vfs.as_ptr().cast(), 0) };
        if registered == ffi::SQLITE_OK {
            Ok(files)
        } else {
            Err(failed(registered))
        }
    }

    /// Takes it off SQLite's list, where only an open looks. The open connection has its own
    /// pointer to it. A second call changes nothing.
    fn unlist(&self) {
        // SAFETY: the record is live, and SQLite only compares its address with those on the list.
        #[expect(
            unsafe_code,
            reason = "`rusqlite` has no safe call that unregisters a file system"
        )]
        unsafe {
            ffi::sqlite3_vfs_unregister(self.vfs.as_ptr().cast());
        }
    }
}

impl Drop for OwnFiles {
    fn drop(&mut self) {
        self.unlist();
        // SAFETY: `register` leaked this box and nothing else frees it. It is off SQLite's list, and
        // the connection that had a pointer to it is closed, which `Opened`'s field order gives.
        #[expect(
            unsafe_code,
            reason = "the record was leaked so that SQLite could hold its address"
        )]
        unsafe {
            drop(Box::from_raw(self.vfs.as_ptr()));
        }
    }
}

/// The error of an SQLite result code.
fn failed(code: c_int) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(ffi::Error::new(code), None)
}

/// Whether `name` is the database of `vfs`, its journal or its write-ahead log.
///
/// # Safety
///
/// `vfs` is the first field of a live [`Vfs`], and `name` is a string that ends with a zero byte.
#[expect(
    unsafe_code,
    reason = "both arguments are pointers SQLite passed to a call of the file system"
)]
unsafe fn is_own(vfs: *mut ffi::sqlite3_vfs, name: *const c_char) -> bool {
    // SAFETY: the caller's. Only `database` is borrowed, never the record SQLite may write to.
    let (database, name) = unsafe {
        (
            &(*vfs.cast::<Vfs>()).database,
            CStr::from_ptr(name).to_bytes(),
        )
    };
    database
        .get()
        .and_then(|database| name.strip_prefix(database.to_bytes()))
        .is_some_and(|rest| matches!(rest, b"" | b"-journal" | b"-wal"))
}

/// Files the refusal of `name` for the error a program reads, and returns its result code.
///
/// # Safety
///
/// `name` is a string that ends with a zero byte.
#[expect(unsafe_code, reason = "`name` is a pointer SQLite passed")]
unsafe fn refuse(name: *const c_char) -> c_int {
    // SAFETY: the caller's.
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    super::name_refusal(format!(
        "recovery from a journal that names the super-journal `{name}`"
    ));
    ffi::SQLITE_AUTH
}

/// Whether `path` has no link in it now: its folder resolves to itself, and its last name is not a
/// link, also not one that leads nowhere.
fn has_no_link(path: &Path) -> bool {
    path.parent().is_some_and(|folder| {
        nvs_config::capability::resolved(folder, &nvs_config::resolve::Disk).as_deref()
            == Some(folder)
    }) && !path
        .symlink_metadata()
        .is_ok_and(|entry| entry.file_type().is_symlink())
}

/// Whether `vfs` may reach `name`, one of its own files: always for a path no grant was checked on,
/// and otherwise while the path has no link in it. The refusal is filed as [`refuse`] files its own.
///
/// The index of a write-ahead log is opened by the platform's file system itself, so its name is
/// looked at with the log's.
///
/// # Safety
///
/// [`is_own`]'s.
#[expect(
    unsafe_code,
    reason = "both arguments are pointers SQLite passed to a call of the file system"
)]
unsafe fn reaches(vfs: *mut ffi::sqlite3_vfs, name: *const c_char) -> bool {
    // SAFETY: the caller's. Only `granted` is borrowed, never the record SQLite may write to.
    let (granted, name) = unsafe { (&(*vfs.cast::<Vfs>()).granted, CStr::from_ptr(name)) };
    if granted.is_none() {
        return true;
    }
    let name = name.to_string_lossy();
    let index = name.strip_suffix("-wal").map(|base| format!("{base}-shm"));
    let free =
        has_no_link(Path::new(&*name)) && index.is_none_or(|index| has_no_link(Path::new(&index)));
    if !free {
        super::name_refusal(format!("`{name}`, whose path has a link in it now,"));
    }
    free
}

/// Whether the database `file` is not the file its path names any more. Only SQLite's Unix file
/// system can tell. On Windows an open file keeps its folders in place, so the path is enough.
///
/// # Safety
///
/// `file` is a file the platform's `xOpen` opened.
#[expect(unsafe_code, reason = "`file` is a pointer SQLite passed")]
unsafe fn has_moved(file: *mut ffi::sqlite3_file) -> bool {
    let mut moved: c_int = 0;
    // SAFETY: the caller's. `SQLITE_FCNTL_HAS_MOVED` writes one `int`.
    unsafe {
        if let Some(control) = (*file)
            .pMethods
            .as_ref()
            .and_then(|calls| calls.xFileControl)
        {
            control(
                file,
                ffi::SQLITE_FCNTL_HAS_MOVED,
                ptr::from_mut(&mut moved).cast(),
            );
        }
    }
    moved != 0
}

/// `xOpen`: opens a file of the database, or a temporary file, which has no name.
///
/// # Safety
///
/// SQLite's contract for `xOpen`: `vfs` is the record it was registered with, `name` is null or a
/// string, and `file` has room for the platform's file.
#[expect(unsafe_code, reason = "SQLite calls it through the C interface")]
unsafe extern "C" fn open(
    vfs: *mut ffi::sqlite3_vfs,
    name: ffi::sqlite3_filename,
    file: *mut ffi::sqlite3_file,
    flags: c_int,
    out: *mut c_int,
) -> c_int {
    // SAFETY: `vfs` is `Vfs::base`, so the cast reaches the whole record. A name that is not null is
    // a string. `system` and its `xOpen` are SQLite's own, called with SQLite's own arguments.
    unsafe {
        let own = vfs.cast::<Vfs>();
        let main = !name.is_null() && flags & ffi::SQLITE_OPEN_MAIN_DB != 0;
        if !name.is_null() {
            if main {
                // SQLite resolved the path itself, so a link gives another name here.
                let granted = &(*own).granted;
                if granted
                    .as_deref()
                    .is_some_and(|granted| granted != CStr::from_ptr(name))
                {
                    (*file).pMethods = ptr::null();
                    super::name_refusal(String::from("a database whose path has a link in it now"));
                    return ffi::SQLITE_AUTH;
                }
                (*own)
                    .database
                    .get_or_init(|| CStr::from_ptr(name).to_owned());
            }
            if flags & ffi::SQLITE_OPEN_SUPER_JOURNAL != 0 || !is_own(vfs, name) {
                // SQLite closes a file whose methods are set, also after a failed open.
                (*file).pMethods = ptr::null();
                return refuse(name);
            }
            if !reaches(vfs, name) {
                (*file).pMethods = ptr::null();
                return ffi::SQLITE_AUTH;
            }
        }
        let system = (*own).system;
        let opened = match (*system).xOpen {
            Some(open) => open(system, name, file, flags, out),
            None => ffi::SQLITE_CANTOPEN,
        };
        // The folder may have changed during the open. SQLite closes the file on this error, because
        // its methods are set.
        if opened == ffi::SQLITE_OK && main && (*own).granted.is_some() {
            if has_moved(file) {
                super::name_refusal(String::from("a database that was replaced during the open"));
                return ffi::SQLITE_AUTH;
            }
            if !reaches(vfs, name) {
                return ffi::SQLITE_AUTH;
            }
        }
        opened
    }
}

/// `xDelete`: deletes the database's journal or its write-ahead log.
///
/// # Safety
///
/// SQLite's contract for `xDelete`: `vfs` is the record it was registered with, and `name` is a
/// string.
#[expect(unsafe_code, reason = "SQLite calls it through the C interface")]
unsafe extern "C" fn delete(vfs: *mut ffi::sqlite3_vfs, name: *const c_char, sync: c_int) -> c_int {
    // SAFETY: as in `open`.
    unsafe {
        if !is_own(vfs, name) {
            return refuse(name);
        }
        if !reaches(vfs, name) {
            return ffi::SQLITE_AUTH;
        }
        let system = (*vfs.cast::<Vfs>()).system;
        match (*system).xDelete {
            Some(delete) => delete(system, name, sync),
            None => ffi::SQLITE_IOERR_DELETE,
        }
    }
}

/// `xAccess`: tells whether a file of the database exists. For any other path it is an error, so the
/// answer never depends on that path.
///
/// # Safety
///
/// SQLite's contract for `xAccess`: `vfs` is the record it was registered with, `name` is a string,
/// and `out` takes the answer.
#[expect(unsafe_code, reason = "SQLite calls it through the C interface")]
unsafe extern "C" fn access(
    vfs: *mut ffi::sqlite3_vfs,
    name: *const c_char,
    flags: c_int,
    out: *mut c_int,
) -> c_int {
    // SAFETY: as in `open`.
    unsafe {
        if !is_own(vfs, name) {
            *out = 0;
            return refuse(name);
        }
        if !reaches(vfs, name) {
            *out = 0;
            return ffi::SQLITE_AUTH;
        }
        let system = (*vfs.cast::<Vfs>()).system;
        match (*system).xAccess {
            Some(access) => access(system, name, flags, out),
            None => ffi::SQLITE_IOERR_ACCESS,
        }
    }
}
