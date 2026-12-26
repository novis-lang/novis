//! `rule:security/writes-open-beneath-a-handle` for the files SQLite opens itself: the grant is
//! checked on the resolved path of a database, and SQLite opens the journal and the write-ahead log
//! by name, some of them long after that check.
//!
//! Each case plants a link where one of those names leads, and looks at a file outside the folder.

use std::fs;
use std::path::{Path, PathBuf};

use nvs_config::tree::Database;
use nvs_db::{DbErrorKind, ServerError, SqliteTarget};

/// What the file outside the granted folder has in it.
const KEPT: &[u8] = b"this file is outside the granted folder";

/// The folder the program was granted, with `app.db` in it, and a folder it was not granted.
struct Folders {
    granted: PathBuf,
    outside: PathBuf,
    /// Deletes both folders when the case ends.
    _root: nvs_repo::Scratch,
}

impl Folders {
    fn new(case: &str) -> Self {
        let root = nvs_repo::scratch(&format!("sqlite-links-{case}"));
        // The path a grant is checked on, which has no link in it.
        let at = nvs_config::capability::resolved(&root, &nvs_config::resolve::Disk)
            .expect("the scratch folder resolves");
        let folders = Self {
            granted: at.join("granted"),
            outside: at.join("outside"),
            _root: root,
        };
        fs::create_dir(&folders.granted).expect("the granted folder is made");
        fs::create_dir(&folders.outside).expect("the outside folder is made");
        rusqlite::Connection::open(folders.granted.join("app.db"))
            .and_then(|db| db.execute_batch("create table t (n int); insert into t values (1)"))
            .expect("the database is made");
        folders
    }

    /// Opens the database as `Core\Db::open` does.
    fn open(&self, mode: &str) -> std::io::Result<nvs_db::SqliteConn> {
        let path = self.granted.join("app.db");
        let block = Database {
            driver: Some(String::from("sqlite")),
            path: Some(path.to_str().expect("the path is text").to_owned()),
            journal_mode: Some(String::from(mode)),
            ..Database::default()
        };
        let mut target = SqliteTarget::resolve(&block).expect("the block resolves to a path");
        target.no_links = true;
        nvs_db::sqlite::open(&target)
    }
}

/// A symbolic link to the file `target` at `at`, or `false` where this account may not make one.
fn link_file(target: &Path, at: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, at).expect("the link is planted");
        true
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, at).is_ok()
    }
}

/// A link to the folder `target` at `at`. Where Windows does not let this account make a symbolic
/// link, it is a junction.
fn link_folder(target: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, at).expect("the link is planted");
    #[cfg(windows)]
    if std::os::windows::fs::symlink_dir(target, at).is_err() {
        let made = nvs_repo::spawn("cmd", &[])
            .args(["/C", "mklink", "/J"])
            .arg(at)
            .arg(target)
            .output()
            .expect("`mklink` runs");
        assert!(made.status.success(), "the junction is planted: {made:?}");
    }
}

/// The journal's name is a link to a file outside the folder. That file is not read, changed or
/// deleted, and the statement throws.
#[test]
fn a_link_at_a_journals_name_is_not_followed() {
    for (mode, suffix) in [("delete", "-journal"), ("wal", "-wal"), ("wal", "-shm")] {
        let folders = Folders::new(&format!("name{suffix}"));
        let victim = folders.outside.join("victim");
        fs::write(&victim, KEPT).expect("the file outside is written");
        if !link_file(&victim, &folders.granted.join(format!("app.db{suffix}"))) {
            // Only a Windows account without the right to make symbolic links gets here.
            return;
        }
        let written = folders
            .open(mode)
            .and_then(|conn| conn.query("insert into t values (2)", Vec::new()).map(drop));
        assert_eq!(
            fs::read(&victim).ok().as_deref(),
            Some(KEPT),
            "`app.db{suffix}` was followed out of the folder: {written:?}"
        );
        assert!(written.is_err(), "`app.db{suffix}` is a link");
    }
}

/// A link replaces the folder after the grant was checked and before the open. The database behind
/// the link is not opened.
#[test]
fn a_folder_replaced_before_the_open_is_not_followed() {
    for mode in ["delete", "wal"] {
        let folders = Folders::new(&format!("before-{mode}"));
        fs::rename(
            folders.granted.join("app.db"),
            folders.outside.join("app.db"),
        )
        .expect("the database is moved outside");
        fs::remove_dir(&folders.granted).expect("the folder is removed");
        link_folder(&folders.outside, &folders.granted);

        let error = folders
            .open(mode)
            .expect_err("the database behind the link was opened");
        let server = ServerError::of(&error).expect("the refusal has a kind");
        assert_eq!(server.kind, DbErrorKind::Permission, "{error}");
        assert!(server.message.contains("a link"), "{}", server.message);
    }
}

/// A link replaces the folder while the connection is open. SQLite then opens or deletes a journal
/// by the old name, and no file of the folder behind the link changes.
///
/// Windows does not rename a folder with an open file in it, so nobody can replace it there.
#[cfg(unix)]
#[test]
fn a_folder_replaced_after_the_open_is_not_followed() {
    for (mode, suffix) in [("delete", "-journal"), ("wal", "-wal")] {
        let folders = Folders::new(&format!("folder{suffix}"));
        let conn = folders.open(mode).expect("the database opens");
        conn.query("insert into t values (2)", Vec::new())
            .map(drop)
            .expect("the first row is written");

        let victim = folders.outside.join(format!("app.db{suffix}"));
        fs::write(&victim, KEPT).expect("the file outside is written");
        fs::rename(&folders.granted, folders.granted.with_extension("moved"))
            .expect("the folder is moved");
        std::os::unix::fs::symlink(&folders.outside, &folders.granted)
            .expect("the link is planted");

        let written = conn.query("insert into t values (3)", Vec::new()).map(drop);
        drop(conn);
        assert_eq!(
            fs::read(&victim).ok().as_deref(),
            Some(KEPT),
            "`app.db{suffix}` behind the link was changed: {written:?}"
        );
    }
}
