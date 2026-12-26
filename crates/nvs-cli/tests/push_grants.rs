//! `rule:security/script-spawn-capability`: a job is a script the program starts, so an isolate
//! that may start no script pushes none either.
//!
//! The queue is a SQLite file of the case's own, and the rows in it are what a worker would run.

use std::fs;
use std::process::Command;

/// Runs a parent that starts a child with only the capabilities `grants` lists. The child pushes one
/// job. Returns what the run printed and how many jobs reached the queue, finished ones included.
fn pushed_with(case: &str, grants: &str) -> (String, i64) {
    let dir = nvs_repo::scratch_private(&format!("push-grants-{case}"));
    let write = |name: &str, text: &str| {
        fs::write(dir.join(name), text).unwrap_or_else(|error| panic!("{name}: {error}"));
    };
    write(
        "nvs.toml",
        "[db.jobs]\ndriver = \"sqlite\"\npath = \"jobs.db\"\n\n[queue]\nconnection = \"jobs\"\n",
    );
    write(
        "main.nvs",
        &format!(
            "<?nvs\nvar $ran = await spawn script \"child.nvs\" with(grants: {grants}, \
             output: \"capture\");\necho $ran->output;\n"
        ),
    );
    write(
        "child.nvs",
        "<?nvs\ntry {\n    Core\\Queue::push(\"job.nvs\");\n    echo \"pushed\\n\";\n\
         } catch (Throwable $error) {\n    echo \"push: \", $error->message, \"\\n\";\n}\n",
    );
    write("job.nvs", "<?nvs\necho \"the job ran\";\n");
    run(&dir, &["queue", "migrate"]);
    let out = run(&dir, &["run", "main.nvs"]);
    let queue = rusqlite::Connection::open(dir.join("jobs.db")).expect("the queue opens");
    // The key counts every row the table ever had, also one a worker has finished and deleted.
    let jobs = queue
        .query_row("select coalesce(max(id), 0) from nvs_jobs", [], |row| {
            row.get(0)
        })
        .expect("the queue has its table");
    (out, jobs)
}

/// Runs `nvs` with `args` in `dir`, and returns everything it printed.
fn run(dir: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(dir.join(".nvsdata"))
        .args(args)
        .current_dir(dir)
        .env_remove("NOVIS_NO_INIT")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// A child without `script.spawn` pushes no job: the call throws and the queue has no row.
#[test]
fn a_child_without_script_spawn_pushes_no_job() {
    let (out, jobs) = pushed_with("without", "[\"fs.read\"]");
    assert!(
        out.contains("push: ") && out.contains("needs the capability `script.spawn`"),
        "{jobs} job(s) in the queue, and the run printed:\n{out}"
    );
    assert_eq!(jobs, 0, "{out}");
}

/// The same child with the grant pushes one, so the refusal above is about the grant alone.
#[test]
fn a_child_with_script_spawn_pushes_a_job() {
    let (out, jobs) = pushed_with("with", "[\"script.spawn\"]");
    assert!(out.contains("pushed"), "{out}");
    assert_eq!(jobs, 1, "{out}");
}
