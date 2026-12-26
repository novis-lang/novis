//! `rule:core-classes/db-capabilities`: a SQLite connection reaches the files of its own database
//! and no other file, also where a journal beside the database names one.
//!
//! SQLite's rollback journal may end with the path of a super-journal, and a super-journal lists
//! the paths of more journals. A program that may write in the database's folder can write both.
//! Each case here writes them by hand and looks at a folder beside the database's own.

use std::fs;
use std::path::{Path, PathBuf};

use nvs_config::tree::Database;
use nvs_db::{DbErrorKind, ServerError, SqliteTarget, SqliteValue};

/// The eight bytes that end a journal with a super-journal's name, and start every journal.
const MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];

/// A name SQLite accepts as the name of a super-journal of `app.db`.
const SUPER: &str = "app.db-mj00000090A";

/// The folder the program was granted, with `app.db` in it, and a folder it was not granted.
struct Folders {
    granted: PathBuf,
    outside: PathBuf,
    /// Deletes both folders when the case ends.
    _root: nvs_repo::Scratch,
}

impl Folders {
    /// Makes both folders, and a database with one row whose journal mode is `delete`.
    fn new(case: &str) -> Self {
        let root = nvs_repo::scratch(&format!("sqlite-journal-names-{case}"));
        let folders = Self {
            granted: root.join("granted"),
            outside: root.join("outside"),
            _root: root,
        };
        fs::create_dir(&folders.granted).expect("the granted folder is made");
        fs::create_dir(&folders.outside).expect("the outside folder is made");
        rusqlite::Connection::open(folders.database())
            .and_then(|db| db.execute_batch("create table t (n int); insert into t values (1)"))
            .expect("the database is made");
        folders
    }

    fn database(&self) -> PathBuf {
        self.granted.join("app.db")
    }

    fn journal(&self) -> PathBuf {
        self.granted.join("app.db-journal")
    }

    /// Writes a journal beside the database that names `super_journal`.
    fn name_super_journal(&self, super_journal: &Path) {
        fs::write(self.journal(), naming(super_journal)).expect("the journal is written");
    }

    /// Opens the database in the journal mode `mode` and reads its first row, as `Core\Db::open`
    /// and a query do.
    fn read(&self, mode: &str) -> std::io::Result<Vec<SqliteValue>> {
        let block = Database {
            driver: Some(String::from("sqlite")),
            path: Some(text(&self.database())),
            journal_mode: Some(String::from(mode)),
            ..Database::default()
        };
        let target = SqliteTarget::resolve(&block).expect("the block resolves to a path");
        let conn = nvs_db::sqlite::open(&target)?;
        let mut rows = conn.query("select n from t order by rowid limit 1", Vec::new())?;
        Ok(rows.next_row().expect("the table has a row"))
    }
}

/// A journal with no pages that ends with the name of `super_journal`.
fn naming(super_journal: &Path) -> Vec<u8> {
    let name = text(super_journal);
    let sum: u32 = name.bytes().map(u32::from).sum();
    let mut journal = vec![b'x'; 512];
    journal.extend_from_slice(name.as_bytes());
    journal.extend_from_slice(
        &u32::try_from(name.len())
            .expect("a short path")
            .to_be_bytes(),
    );
    journal.extend_from_slice(&sum.to_be_bytes());
    journal.extend_from_slice(&MAGIC);
    journal
}

/// `path` as the text SQLite is given.
fn text(path: &Path) -> String {
    path.to_str()
        .expect("the scratch folder's path is text")
        .to_owned()
}

/// A super-journal in the granted folder lists a path outside it. Whether that path exists does
/// not change what the program gets.
#[test]
fn a_path_a_super_journal_lists_is_never_looked_at() {
    for mode in ["delete", "wal"] {
        let results = [true, false].map(|exists| {
            let folders = Folders::new(&format!("lists-{mode}-{exists}"));
            let listed = folders.outside.join("listed");
            let super_journal = folders.granted.join(SUPER);
            if exists {
                fs::write(&listed, naming(&super_journal)).expect("the listed file is written");
            }
            let list = format!("{}\0{}\0", text(&listed), text(&folders.journal()));
            fs::write(&super_journal, list).expect("the super-journal is written");
            folders.name_super_journal(&super_journal);
            let read = folders.read(mode).map_err(|_| "failed");
            format!("{read:?}, super-journal kept: {}", super_journal.exists())
        });
        assert_eq!(
            results[0], results[1],
            "with `journal_mode = \"{mode}\"`, the result tells whether a path outside exists"
        );
    }
}

/// A journal names a super-journal outside the granted folder. That file is not deleted, and the
/// open throws an error that says why.
#[test]
fn a_super_journal_outside_the_folder_is_not_deleted() {
    for mode in ["delete", "wal"] {
        let folders = Folders::new(&format!("deletes-{mode}"));
        let victim = folders.outside.join(SUPER);
        fs::write(&victim, format!("{}\0", text(&folders.journal())))
            .expect("the file outside is written");
        folders.name_super_journal(&victim);
        let read = folders.read(mode);
        assert!(
            victim.exists(),
            "with `journal_mode = \"{mode}\"`, a file outside the folder was deleted: {read:?}"
        );
        let error = read.expect_err("a journal that names another file stops the read");
        let server = ServerError::of(&error).expect("the refusal has a kind");
        assert_eq!(server.kind, DbErrorKind::Permission, "{error}");
        assert!(
            server.message.contains("super-journal"),
            "{}",
            server.message
        );
        assert!(
            folders.journal().exists(),
            "the journal stays, so another tool can still recover the database"
        );
    }
}

/// A journal a crashed writer left names no super-journal, and the next open still rolls it back.
#[test]
fn a_journal_that_names_no_other_file_is_rolled_back() {
    for mode in ["delete", "wal"] {
        let folders = Folders::new(&format!("recovers-{mode}"));
        let crashed = folders.outside.join("app.db");
        let writer = rusqlite::Connection::open(&crashed).expect("the second database is made");
        // One page of cache, so the update writes changed pages to the file before it commits.
        writer
            .execute_batch(
                "pragma cache_size = 1; create table t (n int, pad text); \
                 with recursive s (i) as (select 1 union all select i + 1 from s where i < 2000) \
                 insert into t select i, hex(zeroblob(200)) from s; \
                 begin; update t set n = -n",
            )
            .expect("the update runs");
        fs::copy(&crashed, folders.database()).expect("the database is copied");
        fs::copy(folders.outside.join("app.db-journal"), folders.journal())
            .expect("the journal is copied");
        let row = folders.read(mode).expect("the database recovers");
        assert!(
            matches!(row.as_slice(), [SqliteValue::Int(1)]),
            "the unfinished update was not rolled back: {row:?}"
        );
        assert!(!folders.journal().exists(), "the journal was used");
    }
}
