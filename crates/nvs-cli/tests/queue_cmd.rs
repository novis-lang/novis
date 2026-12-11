//! `nvs queue list` and `nvs queue retry` against a real database: the list prints one line per
//! job in the state it names, and a retry moves a dead job back to waiting
//! (`rule:concurrency/queue-members`).
//!
//! Through the built binary, because the command is the whole of what an operator runs. Each case
//! runs on a SQLite file of its own, built by `nvs queue migrate` and seeded with plain SQL, so a
//! shared server is never changed.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Runs `nvs` with `args` from `dir`, with the data folder `dir/.nvsdata`.
fn nvs(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(dir.join(".nvsdata"))
        .args(args)
        .current_dir(dir)
        .env_remove("NOVIS_NO_INIT")
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

/// `value` as a TOML basic string.
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A scratch directory whose `nvs.toml` names a SQLite queue in `jobs.db`, with both tables
/// built. Returns the directory and the database file.
fn migrated(case: &str) -> (nvs_repo::Scratch, PathBuf) {
    let dir = nvs_repo::scratch_private(case);
    let file = dir.join("jobs.db");
    std::fs::write(
        dir.join("nvs.toml"),
        format!(
            "[db.jobs]\ndriver = \"sqlite\"\npath = {}\n\n[queue]\nconnection = \"jobs\"\n",
            quoted(&file.display().to_string())
        ),
    )
    .unwrap();
    let run = nvs(&dir, &["queue", "migrate", "nvs.toml"]);
    assert_eq!(
        run.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    (dir, file)
}

/// Runs each of `statements` on the SQLite file at `path`, and returns how many rows the last one
/// gave.
fn on_sqlite_file(path: &Path, statements: &[&str]) -> usize {
    let database = nvs_config::tree::Database {
        driver: Some(String::from("sqlite")),
        path: Some(path.display().to_string()),
        ..nvs_config::tree::Database::default()
    };
    let target = nvs_db::SqliteTarget::resolve(&database).expect("the block resolves to a path");
    let conn = nvs_db::sqlite::open(&target).expect("the scratch database opens");
    let mut given = 0;
    for sql in statements {
        let mut answered = conn
            .query(sql, Vec::new())
            .unwrap_or_else(|refused| panic!("`{sql}` runs: {refused}"));
        given = 0;
        while answered.next_row().is_some() {
            given += 1;
        }
    }
    given
}

/// An insert of one dead job of the `mail` queue with the id `id`, whose last error has the
/// message `message`. `message` is a JSON string body, so `\u001b` is an escape character.
fn dead_job(id: u32, message: &str) -> String {
    format!(
        "insert into nvs_dead_jobs (id, queue, script, attempts, max_attempts, backoff_ms, \
         run_at, created_at, failed_at, errors, token) values ({id}, 'mail', \
         '/app/jobs/send.nvs', 3, 3, 1000, 1, 1, 2, \
         '[{{\"at\":1,\"class\":\"RuntimeError\",\"message\":\"first\"}},\
         {{\"at\":2,\"class\":\"RuntimeError\",\"message\":\"{message}\"}}]', 'token-{id}')"
    )
}

/// Two dead jobs and one pending job: `list --state dead` prints the two dead ones, newest first,
/// each with its id, its attempts and its last error, and escapes the control character a
/// program wrote into one message. `--state pending` prints the pending one alone.
// covers: tools:cli/nvs-queue-migrate-nvs-queue-list-and-nvs-queue-retry
#[test]
fn queue_list_prints_one_line_per_job_in_the_state() {
    let (dir, file) = migrated("queue-cmd-list");
    let _ = on_sqlite_file(
        &file,
        &[
            &dead_job(7, "the shop API is busy"),
            &dead_job(9, "red\\u001b[31m text"),
            "insert into nvs_jobs (queue, script, state, attempts, max_attempts, backoff_ms, \
             run_at, created_at, token) values ('mail', '/app/jobs/send.nvs', 0, 0, 3, 1000, 1, \
             1, 'token-p')",
        ],
    );

    let run = nvs(
        &dir,
        &[
            "queue", "list", "--state", "dead", "--queue", "mail", "nvs.toml",
        ],
    );
    let said = String::from_utf8_lossy(&run.stdout).into_owned();
    assert_eq!(
        run.status.code(),
        Some(0),
        "{said}{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(
        lines,
        [
            "9  3/3  RuntimeError: red\\u{1b}[31m text",
            "7  3/3  RuntimeError: the shop API is busy",
        ],
        "one line per dead job, newest first:\n{said}"
    );

    let pending = nvs(
        &dir,
        &[
            "queue", "list", "--state", "Pending", "--queue", "mail", "nvs.toml",
        ],
    );
    let said = String::from_utf8_lossy(&pending.stdout).into_owned();
    assert_eq!(pending.status.code(), Some(0), "{said}");
    assert_eq!(said.lines().count(), 1, "one pending job:\n{said}");
    assert!(
        said.ends_with("0/3  \n"),
        "a job with no error ends its line empty:\n{said}"
    );

    let wrong = nvs(&dir, &["queue", "list", "--state", "lost", "nvs.toml"]);
    assert_eq!(wrong.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&wrong.stderr).contains("`lost` is not a job state"),
        "{}",
        String::from_utf8_lossy(&wrong.stderr)
    );
}

/// `retry` with a dead job's id moves it back to waiting with its attempts at zero, and a second
/// `retry` of the same id fails because no dead job has it.
// covers: tools:cli/nvs-queue-migrate-nvs-queue-list-and-nvs-queue-retry
#[test]
fn queue_retry_moves_a_dead_job_back() {
    let (dir, file) = migrated("queue-cmd-retry");
    let _ = on_sqlite_file(&file, &[&dead_job(4, "the shop API is busy")]);

    let run = nvs(
        &dir,
        &["queue", "retry", "4", "--queue", "mail", "nvs.toml"],
    );
    assert_eq!(
        run.status.code(),
        Some(0),
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        on_sqlite_file(
            &file,
            &[
                "select id from nvs_jobs where id = 4 and state = 0 and attempts = 0 \
               and token = 'token-4'"
            ],
        ),
        1,
        "the job waits again with its attempts at zero and its token kept"
    );
    assert_eq!(
        on_sqlite_file(&file, &["select id from nvs_dead_jobs where id = 4"]),
        0,
        "the job left the dead-letter table"
    );

    let again = nvs(
        &dir,
        &["queue", "retry", "4", "--queue", "mail", "nvs.toml"],
    );
    assert_eq!(again.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("has no dead job with the id 4"),
        "{}",
        String::from_utf8_lossy(&again.stderr)
    );
}
