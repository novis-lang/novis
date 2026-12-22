//! Generated projects, run by the built `nvs`: each gives one result however it
//! is compiled.
//!
//! `nvs_fuzz_checks::Project` draws each project from a fixed seed: a program of
//! two to five files, an edit of it, and a second program over the same library
//! files. **The reference is a run on an empty cache.** Every other run of the
//! same files must give its exit status, its output and its standard error: from
//! the cache, on the cache of the files before the edit, on the cache of the
//! second program, without optimisation, and with a type test after each read.
//!
//! The switches of code generation are one-way for a process, so each run is a
//! process of its own.
//!
//! A failure names the seed and keeps its folder, which has the files and the
//! caches.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use nvs_fuzz_checks::Project;

/// How many fixed seeds each test draws a project from.
const SEEDS: u64 = 12;

/// The variable that makes each test draw from other seeds, for a search by
/// hand: `NVS_PROJECT_SEEDS=1000..1400`.
const SEARCHED: &str = "NVS_PROJECT_SEEDS";

/// The seeds of this run: those [`SEARCHED`] names, or the fixed ones.
fn seeds() -> std::ops::Range<u64> {
    let Ok(range) = std::env::var(SEARCHED) else {
        return 0..SEEDS;
    };
    range
        .split_once("..")
        .and_then(|(from, to)| Some(from.parse().ok()?..to.parse().ok()?))
        .unwrap_or_else(|| panic!("`{SEARCHED}` is `<from>..<to>`, not `{range}`"))
}

/// How many projects one test runs at once.
const AT_ONCE: u64 = 4;

/// A fresh directory for the test `name`. The cache is used only in a folder no
/// other account can write to.
fn private_scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("generated-projects-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the scratch directory");
    #[cfg(windows)]
    {
        let me = nvs_repo::spawn("whoami", &[])
            .output()
            .expect("`whoami` starts");
        let me = String::from_utf8_lossy(&me.stdout).trim().to_owned();
        let ran = nvs_repo::spawn("icacls", &[])
            .arg(&dir)
            .args(["/inheritance:r", "/grant:r", &format!("{me}:(OI)(CI)F")])
            .output()
            .expect("`icacls` starts");
        assert!(
            ran.status.success(),
            "`icacls` could not make the scratch private"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .expect("the scratch directory can be made private");
    }
    dir
}

/// What one run gave.
#[derive(Debug, PartialEq, Eq)]
struct Ran {
    status: Option<i32>,
    output: String,
    errors: String,
}

/// The folder of one project: its files under `src`, its caches beside it.
struct Home(PathBuf);

impl Home {
    fn new(dir: &Path, seed: u64) -> Self {
        let home = dir.join(seed.to_string());
        std::fs::create_dir_all(home.join("src")).expect("the project's folder");
        Self(home)
    }

    /// Replaces the project's files by `files`.
    fn write(&self, files: &[(String, String)]) {
        let src = self.0.join("src");
        for entry in std::fs::read_dir(&src).expect("the project's folder") {
            let path = entry.expect("a readable entry").path();
            if path.extension().is_some_and(|ext| ext == "nvs") {
                std::fs::remove_file(path).expect("an old file is removed");
            }
        }
        for (name, text) in files {
            std::fs::write(src.join(name), text).expect("a file is written");
        }
    }

    /// Runs `entry` on the cache `cache`, which is made where it is missing.
    /// `None` is a run that neither reads nor stores a compiled program.
    ///
    /// Panics where the run does not end as a generated program does: with 0, or
    /// with the 1 of an uncaught error. A compile error is a bug of the generator
    /// or of the compiler, and any other status is a crash.
    fn run(&self, entry: &str, cache: Option<&str>, env: &[(&str, &str)]) -> Ran {
        let config = self.0.join(format!("{}.toml", cache.unwrap_or("none")));
        let text = match cache {
            Some(cache) => {
                let dir = self.0.join(cache);
                std::fs::create_dir_all(&dir).expect("the cache directory");
                format!("[opcache]\nfile_cache_dir = '{}'\n", dir.display())
            }
            None => "[opcache]\nfile_cache = false\n".to_owned(),
        };
        std::fs::write(&config, text).expect("the configuration is written");
        let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(self.0.join("data"))
            .arg("--no-init")
            .arg("--config")
            .arg(&config)
            .arg("run")
            .arg(entry)
            .current_dir(self.0.join("src"))
            // A recorded run of this test binary sets the first, and the others
            // are what a test here compares.
            .env_remove("NOVIS_NO_FILE_CACHE")
            .env_remove("NOVIS_OPT_LEVEL")
            .env_remove("NOVIS_CHECK_TYPES")
            .envs(env.iter().copied())
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        let ran = Ran {
            status: out.status.code(),
            output: String::from_utf8_lossy(&out.stdout).into_owned(),
            errors: String::from_utf8_lossy(&out.stderr).into_owned(),
        };
        assert!(
            matches!(ran.status, Some(0 | 1)),
            "`{entry}` ends with {:?}:\n{}",
            out.status,
            ran.errors
        );
        assert!(
            !ran.errors.contains("error[") && !ran.errors.contains("file_cache_dir"),
            "`{entry}` does not compile or has no cache:\n{}",
            ran.errors
        );
        ran
    }

    /// Whether the cache `cache` has a file.
    fn stored(&self, cache: &str) -> bool {
        std::fs::read_dir(self.0.join(cache)).is_ok_and(|mut entries| entries.next().is_some())
    }
}

/// Fails with the first line in which `ran` differs from `reference`.
fn same(what: &str, ran: &Ran, reference: &Ran) {
    if ran == reference {
        return;
    }
    let mut text = format!(
        "{what} differs from the reference: status {:?}, not {:?}",
        ran.status, reference.status
    );
    for (stream, one, two) in [
        ("output", &ran.output, &reference.output),
        ("standard error", &ran.errors, &reference.errors),
    ] {
        let (mut one, mut two) = (one.lines(), two.lines());
        for at in 1.. {
            let (left, right) = (one.next(), two.next());
            if left != right {
                let _ = write!(text, "\n{stream} line {at}: {left:?}, not {right:?}");
                break;
            }
            if left.is_none() {
                break;
            }
        }
    }
    panic!("{text}");
}

/// Runs `check` over the projects of the fixed seeds, and fails with every seed
/// that panicked and its message.
fn every_project(name: &str, check: fn(&Home, &Project)) {
    let dir = private_scratch(name);
    let seeds = seeds();
    let failed: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..AT_ONCE)
            .map(|worker| {
                let (dir, seeds) = (&dir, seeds.clone());
                scope.spawn(move || {
                    (seeds.start + worker..seeds.end)
                        .step_by(usize::try_from(AT_ONCE).expect("a small number"))
                        .filter_map(|seed| {
                            let project = Project::fixed(seed);
                            let home = Home::new(dir, seed);
                            let ran = std::panic::catch_unwind(|| check(&home, &project));
                            let Err(cause) = ran else {
                                let _ = std::fs::remove_dir_all(&home.0);
                                return None;
                            };
                            let why = cause
                                .downcast_ref::<String>()
                                .map(String::as_str)
                                .or_else(|| cause.downcast_ref::<&str>().copied())
                                .unwrap_or("a panic with no message");
                            Some(format!(
                                "seed {seed} ({:?}, {}): {why}",
                                project.edit,
                                home.0.display()
                            ))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("each check's panic is caught"))
            .collect()
    });
    assert!(
        failed.is_empty(),
        "{} of the projects {seeds:?} fail:\n{}",
        failed.len(),
        failed.join("\n")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A run from the cache, and a run of the edited files on the cache of the files
/// before, each equal a run on an empty cache.
// covers: tools:cli/the-compile-cache
#[test]
fn a_generated_project_gives_one_result_from_the_cache() {
    every_project("cache", |home, project| {
        home.write(&project.files);
        let fresh = home.run("main.nvs", Some("old"), &[]);
        assert!(home.stored("old"), "the first run stores the program");
        let again = home.run("main.nvs", Some("old"), &[]);
        same("the run from the cache", &again, &fresh);

        home.write(&project.edited);
        let edited = home.run("main.nvs", Some("old"), &[]);
        let fresh = home.run("main.nvs", Some("new"), &[]);
        same("the edited project on the old cache", &edited, &fresh);
        assert_ne!(
            fresh.output, again.output,
            "the edit changes no output, so a stale file would not be noticed"
        );
    });
}

/// `main.nvs` and `other.nvs` require the same library files. Each gives the
/// result of a run on a cache of its own, whichever ran first on a shared one.
// covers: tools:cli/the-compile-cache
#[test]
fn two_generated_programs_that_share_a_file_agree_with_their_own_run() {
    every_project("shared", |home, project| {
        // Each program sees its own `kin.nvs` alone, or the same one.
        let mut files = project.other.clone();
        for file in &project.files {
            if !files.contains(file) {
                files.push(file.clone());
            }
        }
        home.write(&files);
        let main = home.run("main.nvs", Some("main"), &[]);
        let other = home.run("other.nvs", Some("other"), &[]);
        // Each cache now has one program, so the second one joins it.
        let second = home.run("other.nvs", Some("main"), &[]);
        same("`other.nvs` after `main.nvs`", &second, &other);
        let second = home.run("main.nvs", Some("other"), &[]);
        same("`main.nvs` after `other.nvs`", &second, &main);
    });
}

/// The project as a `.nvst` case that expects what `ran` gave.
fn case(project: &Project, ran: &Ran) -> String {
    let mut text = String::from("--TEST--\na generated project\n");
    for (at, (name, file)) in project.files.iter().enumerate() {
        let header = if at == 0 {
            "--FILE--".to_owned()
        } else {
            format!("--FILE {name}--")
        };
        let _ = writeln!(text, "{header}\n{file}");
    }
    let _ = writeln!(text, "--EXPECT--\n{}", ran.output);
    if ran.status != Some(0) {
        // The report has the path of the case's own folder.
        text.push_str("--EXPECTF-ERROR--\n%a\n");
    }
    text
}

/// `nvs test --opt-level none` over each project as a case, which expects the
/// output of a run at the default level.
// covers: tools:cli/test
#[test]
fn a_generated_project_gives_one_result_without_optimisation() {
    every_project("level", |home, project| {
        home.write(&project.files);
        let reference = home.run("main.nvs", None, &[]);
        let path = home.0.join("project.nvst");
        std::fs::write(&path, case(project, &reference)).expect("the case is written");
        let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(home.0.join("data"))
            .arg("--no-init")
            .args(["test", "--opt-level", "none"])
            .arg(&path)
            .env_remove("NOVIS_OPT_LEVEL")
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        assert!(
            out.status.success(),
            "the case fails without optimisation:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    });
}

/// A run with a type test after each typed read stops at no value, and gives the
/// result of the run without the tests.
#[test]
fn a_generated_project_gives_one_result_with_checked_types() {
    every_project("types", |home, project| {
        home.write(&project.files);
        let reference = home.run("main.nvs", None, &[]);
        let checked = home.run("main.nvs", None, &[("NOVIS_CHECK_TYPES", "1")]);
        same("the run with checked types", &checked, &reference);
    });
}
