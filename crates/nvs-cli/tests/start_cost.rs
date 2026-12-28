//! The fixed cost of one start, counted by phase: what a debug `nvs check --count` prints on its
//! `phases:` line for a one-line program, bounded per phase (`rule:testing/perf-two-mechanisms`).
//!
//! The bounds are counts, so they hold on any machine however loaded. Each is the figure
//! `bun nv start-cost` measured, plus 10%, rounded up to the next hundred. `grants` is the
//! exception: its count follows the length of the directory's path, 25 from `.agent-tmp/` and 33
//! from this test's scratch directory, so its bound is 60. A change that adds work to a start phase
//! past its bound fails here, and a change that removes work lowers the bound in the same commit.
//!
//! The large program's cases bound every command of the sweep (`docs/goals/fast-commands.md`
//! § *The sweep*) on `large::write`'s program, warm and after a one-file body edit. Each bound is
//! what the command must read, as a count of the program's files `n`, never a measured figure:
//! the `work:` line a debug `nvs` prints under `NOVIS_COUNT_WORK` (every thread's files read,
//! parsed and walked by the type check), and for the commands that have it, `--count`'s
//! `compile:` line. A server's start and reload are bounded by `warm_start.rs` and `whole_hit.rs`
//! from its `program loaded` record, and the language server's start by `bun nv lsp-start`.
//!
//! Two more cases bound a cold run on the large program by the size of the program itself: a
//! cold `nvs code refs` and a whole-program `nvs check`, each by its highest live heap per
//! source byte, its allocations per token, and its parses and loads per file. The heap and the
//! allocations are the `work:` line's `peak_heap=` and `allocations=`, which count every thread
//! of the process (`docs/goals/lean-front-end.md` § *Standing decisions*).

mod large;

use std::path::Path;
use std::process::{Command, Output, Stdio};

/// Each phase's allocation bound, in the order the line prints them. The measured figures on
/// Windows are 506, 63, 5,811, 27, 6,853, 1,303 and 9,751. `configuration` creates the data
/// folder and its six folders on this first start, which is 80 of its 506, about 12 for each
/// folder. `sessions/` is one of them, so that no other account reads a session id. A later start
/// makes 426.
/// `store` opens the store `--data` places and checks the owner of its folder.
/// `core` reads every `Core` class's signatures, so
/// each class added to `Core` adds to it, and its bound is measured again then. `collection`
/// resolves the entry through a lean language-server session, which keys the file, copies its
/// text and keeps its parse and rows. The store seeds the next warm start from that session, so
/// its cost is O(files), never O(requests).
const ALLOCATIONS: [(&str, u64); 7] = [
    ("configuration", 600),
    ("store", 100),
    ("built_in", 6_300),
    ("grants", 60),
    ("core", 7_600),
    ("collection", 1_500),
    ("check", 10_500),
];

/// The figures on a `phases:` line, by name, such as `core.allocations`.
fn phase_counts(stderr: &str) -> Vec<(String, u64)> {
    let line = stderr
        .lines()
        .find_map(|line| line.strip_prefix("phases: "))
        .unwrap_or_else(|| panic!("a debug `--count` prints a `phases:` line: {stderr}"));
    line.split(' ')
        .map(|pair| {
            let (name, value) = pair.split_once('=').expect("`name=value`");
            (name.to_owned(), value.parse().expect("a whole number"))
        })
        .collect()
}

/// `NOVIS_STEP_TIMES` prints one `steps:` line per compile, naming the entry and every step.
/// Without it, nothing prints. The times are never on the `compile:` line.
#[test]
fn step_times_print_only_when_asked() {
    let dir = nvs_repo::scratch_private("step-times");
    std::fs::write(dir.join("small.nvs"), "<?nvs\necho \"hi\\n\";\n").expect("a scratch file");
    let data = nvs_repo::scratch_private("step-times-data");
    let run = |asked: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
        command
            .arg("--data")
            .arg(&*data)
            .args(["run", "--count", "small.nvs"])
            .current_dir(&*dir)
            .env_remove("NOVIS_STEP_TIMES")
            .stdin(Stdio::null());
        if asked {
            command.env("NOVIS_STEP_TIMES", "1");
        }
        let output = command
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(0), "{stderr}");
        stderr
    };
    let unasked = run(false);
    assert!(!unasked.contains("steps:"), "{unasked}");
    let asked = run(true);
    let steps: Vec<&str> = asked
        .lines()
        .filter(|line| line.starts_with("steps: "))
        .collect();
    assert_eq!(steps.len(), 1, "one line for one compile: {asked}");
    assert!(steps[0].contains("entry=small.nvs"), "{asked}");
    for step in ["front", "check", "lower", "codegen", "place", "store"] {
        assert!(steps[0].contains(&format!(" {step}=")), "`{step}`: {asked}");
    }
    let compile = asked
        .lines()
        .find(|line| line.starts_with("compile: "))
        .unwrap_or_else(|| panic!("a `compile:` line: {asked}"));
    assert!(!compile.contains("front="), "{compile}");
}

/// A one-line program's start stays within each phase's counted bound: its allocations, one
/// configuration file read, and no source file read by any phase after the entry.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` prints no `phases:` line"
)]
fn a_small_program_starts_within_its_counted_work() {
    let dir = nvs_repo::scratch_private("start-cost");
    std::fs::write(dir.join("small.nvs"), "<?nvs\necho \"hi\\n\";\n").expect("a scratch file");
    let data = nvs_repo::scratch_private("nvsdata");
    let output = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["check", "--count", "small.nvs"])
        .current_dir(&*dir)
        // Removed, as every counted run here removes it (`counted`).
        .env_remove("NVS_FOOTPRINT_LOG")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let counts = phase_counts(&stderr);
    let count = |name: &str| {
        counts
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, value)| *value)
            .unwrap_or_else(|| panic!("the `phases:` line has `{name}`: {stderr}"))
    };

    for (phase, bound) in ALLOCATIONS {
        let allocations = count(&format!("{phase}.allocations"));
        assert!(
            allocations <= bound,
            "`{phase}` made {allocations} allocations, over its bound of {bound}: {stderr}"
        );
    }
    assert!(count("configuration.settings") <= 1, "{stderr}");
    for (phase, _) in ALLOCATIONS {
        assert_eq!(
            count(&format!("{phase}.read")),
            0,
            "`{phase}` read a source file: {stderr}"
        );
        if phase != "configuration" {
            assert_eq!(count(&format!("{phase}.settings")), 0, "{stderr}");
            assert_eq!(count(&format!("{phase}.listed")), 0, "{stderr}");
        }
    }
    assert!(count("collection.resolved") <= 1, "{stderr}");
}

/// The `Novis\` components' source files `nvs meta --json` and `nvs doc` parse on every start,
/// whatever the program: `nvs meta --json` with no entry parses them and nothing else.
fn component_sources(dir: &Path, data: &Path) -> usize {
    let out = counted(dir, data, &["meta", "--json"]);
    counts(&out)
        .iter()
        .find(|(name, _)| name == "parsed")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or_else(|| panic!("`nvs meta --json` prints a `work:` line: {out:?}"))
}

/// One command of the sweep: its arguments, the exit codes it may end with, whether a warm run
/// of it is a whole hit, and the largest value each count may have, warm and after an edit.
struct Swept {
    name: &'static str,
    args: Vec<String>,
    exits: &'static [i32],
    hit: bool,
    warm: Vec<(&'static str, usize)>,
    edited: Vec<(&'static str, usize)>,
}

/// The large program's folder and data folder for `case`, with `n`, the number of its files.
fn large_program(case: &str) -> (nvs_repo::Scratch, nvs_repo::Scratch, usize) {
    let dir = nvs_repo::scratch_private(&format!("cost-{case}"));
    let n = large::write(&dir, large::COPIES);
    std::fs::write(dir.join("nvs.toml"), "").expect("the project's configuration is written");
    std::fs::create_dir_all(dir.join("out")).expect("the folder for what a command writes");
    let data = nvs_repo::scratch_private(&format!("cost-{case}-data"));
    (dir, data, n)
}

/// Every command of the sweep on a program of `n` files, with `c` component sources. A body edit
/// changes `Shop3/Book.nvs`, so a bound after it allows that one file to be checked again.
fn sweep(dir: &Path, n: usize, c: usize) -> Vec<Swept> {
    // What a command writes goes under `out/`, where no command of the sweep reads.
    let out = |name: &str| dir.join("out").join(name).display().to_string();
    let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    // What a command that reads the whole program must do: read and parse every file once.
    let whole = |walked: usize| vec![("read", n), ("parsed", n), ("walked", walked)];
    // A whole hit reads no source file, and parses and checks none.
    let hit = vec![("read", 0), ("parsed", 0), ("walked", 0)];
    // The one file the command is about, read and parsed once.
    let one = vec![("read", 1), ("parsed", 1), ("walked", 0)];
    let with = |mut bounds: Vec<(&'static str, usize)>, more: &[(&'static str, usize)]| {
        bounds.extend_from_slice(more);
        bounds
    };
    // The files the check of the edited `Book` reads: `Book`, `Product`, `Item`, `Priced` and
    // `Sku`, in its own copy and, through each copy's `Book` naming the next copy's, in every
    // copy. The editor's index analyses the edited file again, and its check parses each file its
    // declarations reach.
    let reach = 5 * large::COPIES;
    // After an edit, a `code` command hashes the edited file to find it moved, then analyses it.
    // The index file keeps the lenders, so no program is walked again.
    let analysed = vec![("read", 1 + reach), ("parsed", reach), ("walked", 1)];
    vec![
        Swept {
            name: "run",
            args: args(&["run", "--count", "app.nvs"]),
            exits: &[0],
            hit: true,
            warm: hit.clone(),
            edited: with(whole(1), &[("compile.checked", 1), ("compile.lowered", 1)]),
        },
        Swept {
            name: "check <file>",
            args: args(&["check", "--count", "app.nvs"]),
            exits: &[0],
            hit: false,
            warm: with(whole(0), &[("compile.lowered", 0), ("compile.facts", 0)]),
            // The copy and form warnings lower the whole program after any edit (§ *`nvs
            // check`'s copy and form warnings are one store entry per program*).
            edited: with(whole(1), &[("compile.checked", 1), ("compile.lowered", n)]),
        },
        // A folder is one program with no lender, so one copy's folder does not check alone: its
        // classes name the next copy's. The program's own folder does, with the entry's map.
        Swept {
            name: "check <folder>",
            args: args(&["check", "."]),
            exits: &[0],
            hit: false,
            warm: vec![("walked", 0)],
            edited: vec![("walked", 1)],
        },
        Swept {
            name: "test",
            args: args(&["test", "--count", "app.nvs"]),
            exits: &[0],
            hit: true,
            warm: hit.clone(),
            edited: with(whole(1), &[("compile.checked", 1)]),
        },
        Swept {
            name: "build --openapi",
            args: args(&["build", "--openapi", "app.nvs"]),
            exits: &[0],
            hit: false,
            warm: whole(0),
            edited: whole(1),
        },
        Swept {
            name: "build --compile",
            args: args(&[
                "build",
                "--compile",
                "--count",
                "-o",
                &out("exe"),
                "app.nvs",
            ]),
            exits: &[0],
            hit: true,
            // A hit has each file's canonical path in its manifest, so it resolves a few paths
            // of its own, as a run's hit does.
            warm: with(hit.clone(), &[("resolved", 10)]),
            // A build lowers nothing, so it decodes no file's expression facts.
            edited: with(whole(1), &[("compile.checked", 1), ("compile.facts", 0)]),
        },
        Swept {
            name: "fmt --check <file>",
            args: args(&["fmt", "--check", "Shop3/Book.nvs"]),
            exits: &[0],
            hit: false,
            warm: one.clone(),
            edited: one.clone(),
        },
        Swept {
            name: "fmt --check <folder>",
            args: args(&["fmt", "--check", "."]),
            // `1` is a file that would change, and the generated entry is not in layout.
            exits: &[0, 1],
            hit: false,
            warm: whole(0),
            edited: whole(0),
        },
        Swept {
            name: "fmt <file>",
            args: args(&["fmt", "Shop3/Book.nvs"]),
            exits: &[0],
            hit: false,
            warm: one.clone(),
            edited: one.clone(),
        },
        Swept {
            name: "code outline",
            args: args(&["code", "outline", "Shop3/Book.nvs"]),
            exits: &[0],
            hit: false,
            // An outline reads and parses its one file, and builds no index.
            warm: one.clone(),
            edited: one.clone(),
        },
        Swept {
            name: "code show",
            args: args(&["code", "show", "Shop3\\Book"]),
            exits: &[0],
            hit: false,
            warm: one.clone(),
            // `show` reads and parses the declaring file once more, for its doc and signature.
            edited: vec![("read", 2 + reach), ("parsed", 1 + reach), ("walked", 1)],
        },
        Swept {
            name: "code refs",
            args: args(&["code", "refs", "Shop3\\Book"]),
            exits: &[0],
            hit: false,
            warm: vec![("read", 0), ("parsed", 0), ("walked", 0)],
            edited: analysed,
        },
        Swept {
            name: "doc",
            args: args(&["doc", "--out", &out("doc"), "app.nvs"]),
            exits: &[0],
            hit: false,
            warm: vec![("read", n), ("parsed", n + c), ("walked", 0)],
            edited: vec![("read", n), ("parsed", n + c), ("walked", 1)],
        },
        Swept {
            name: "meta <entry>",
            args: args(&["meta", "--json", "app.nvs"]),
            exits: &[0],
            hit: false,
            warm: vec![("read", n), ("parsed", n + c), ("walked", 0)],
            edited: vec![("read", n), ("parsed", n + c), ("walked", 1)],
        },
        Swept {
            name: "ast",
            args: args(&["ast", "Shop3/Book.nvs"]),
            exits: &[0],
            hit: false,
            warm: one.clone(),
            edited: one,
        },
        Swept {
            name: "config check",
            args: args(&["config", "check"]),
            exits: &[0],
            hit: false,
            warm: vec![("read", 0), ("parsed", 0), ("settings", 1)],
            edited: vec![("read", 0), ("parsed", 0), ("settings", 1)],
        },
    ]
}

/// `nvs` with `args` in `dir` over `data`, printing its `work:` line.
///
/// Every counted run here removes the footprint log. A recorded run of this test binary sets it, and
/// its recorder allocates for each line it keeps. That added 640 allocations to a cold `nvs code
/// refs`, which put the run over its bound at a gate and nowhere else.
fn counted(dir: &Path, data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(data)
        .args(args)
        .current_dir(dir)
        .env("NOVIS_COUNT_WORK", "1")
        .env_remove("NVS_FOOTPRINT_LOG")
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

/// Every `name=value` of the `work:` line, then each of the `compile:` line as `compile.name`.
fn counts(out: &Output) -> Vec<(String, String)> {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut counts = Vec::new();
    for line in stderr.lines() {
        let (prefix, rest) = if let Some(rest) = line.strip_prefix("work: ") {
            ("", rest)
        } else if let Some(rest) = line.strip_prefix("compile: ") {
            ("compile.", rest)
        } else {
            continue;
        };
        for pair in rest.split(' ') {
            if let Some((name, value)) = pair.split_once('=') {
                counts.push((format!("{prefix}{name}"), value.to_owned()));
            }
        }
    }
    counts
}

/// Each way `swept`'s run in `dir` exceeded `bounds`, as one line per count.
fn over(swept: &Swept, out: &Output, bounds: &[(&str, usize)], hit: bool) -> Vec<String> {
    let found = counts(out);
    let value = |name: &str| {
        found
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let mut over = Vec::new();
    let code = out.status.code().unwrap_or(-1);
    if !swept.exits.contains(&code) {
        over.push(format!(
            "`{}` exited {code}: {}",
            swept.name,
            String::from_utf8_lossy(&out.stderr)
        ));
        return over;
    }
    if hit && value("compile.whole") != Some("hit") {
        over.push(format!("`{}` is not a whole hit", swept.name));
    }
    for (name, bound) in bounds {
        match value(name).and_then(|v| v.parse::<usize>().ok()) {
            Some(count) if count <= *bound => {}
            Some(count) => over.push(format!(
                "`{}`: {name}={count}, over its bound of {bound}",
                swept.name
            )),
            None => over.push(format!("`{}` printed no `{name}`", swept.name)),
        }
    }
    over
}

/// Runs every command once, so the store, the index and the manifests hold what it wrote.
fn prime(dir: &Path, data: &Path, sweep: &[Swept]) {
    for swept in sweep {
        let args: Vec<&str> = swept.args.iter().map(String::as_str).collect();
        let out = counted(dir, data, &args);
        assert!(
            swept.exits.contains(&out.status.code().unwrap_or(-1)),
            "`{}` runs on the large program: {}",
            swept.name,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// On an unchanged large program, a second run of each command reads what it must and no more:
/// a whole hit reads no source file, and nothing checks a file a record already proved.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` prints no `work:` line"
)]
fn every_command_on_a_large_program_stays_within_its_counted_work() {
    let (dir, data, n) = large_program("warm");
    let c = component_sources(&dir, &data);
    let sweep = sweep(&dir, n, c);
    prime(&dir, &data, &sweep);
    let mut over_bound = Vec::new();
    for swept in &sweep {
        let args: Vec<&str> = swept.args.iter().map(String::as_str).collect();
        let out = counted(&dir, &data, &args);
        over_bound.extend(over(swept, &out, &swept.warm, swept.hit));
    }
    assert!(over_bound.is_empty(), "{}", over_bound.join("\n"));
}

/// The bounds of one cold command on the large program, each a ratio of the program's own size
/// (`docs/goals/lean-front-end.md` § *Standing decisions*): its highest live heap per source
/// byte, its allocations per token, and its parses and loads per file. A command makes about 4
/// allocations per token, parses each file once, and loads each file once, or at most 1.1 times
/// in the language server's index, where a lent file may be resolved once per lender. Each peak
/// is its measured figure plus 10%, because a peak moves a little with thread timing. A bound is
/// never raised, and a change that does less work lowers it in the same commit.
struct Ratios {
    peak_per_byte: f64,
    allocations_per_token: f64,
    parses_per_file: f64,
    loads_per_file: f64,
}

/// A cold `nvs code refs` at one worker measured 54.19 to 54.95 bytes per source byte and 3.99
/// to 4.00 allocations per token, 159,668 to 160,019 on Windows, with 1 parse and 1 load per file.
/// Each `Owner::member` name the check, the surfaces' fold and the index spell is one allocation
/// per thread, which brought the call to 159,196, 3.98 per token.
/// The capability sites a file's check records for the grant pass add about 40 allocations, and a
/// call that needs no capability allocates nothing.
///
/// Each read a file's check records goes into its record, and a later command or the editor
/// trusts that record only if it names every read. `de8ac0986f` records each table read and
/// `bf7e8f0a04` each alias an expansion passes through and each attribute row. Together they
/// took the call to 164,560 allocations, 4.11 per token, and the peak to 62.05 bytes per source
/// byte on Windows and 61.68 on macOS. A deprecation read that copies no name and a class name
/// shared once per thread brought the call back to 161,454, 4.03 per token, at a peak of 62.00.
/// The reads left are needed, so the bounds are those figures: the allocations plus 2%, which
/// keeps the call near 4 per token, and the higher peak plus 10%.
/// A path of an autoloaded class and of a walked entry is one allocation at any folder depth, so
/// the call makes 155,185 on Windows, 3.87 per token.
const CODE_ONE_WORKER: Ratios = Ratios {
    peak_per_byte: 68.3,
    allocations_per_token: 4.1,
    parses_per_file: 1.0,
    loads_per_file: 1.1,
};

/// The same call at every core measured, at 15 workers, 59.69 to 65.86 bytes per source byte
/// and 4.49 to 4.53 allocations per token, 179,923 to 180,535, with 1 parse and 1 load per
/// file. Each part of the index walks its own files with a table of its own, so a part's fixed
/// cost is paid once per worker, and its allocations stay over 4 per token. Both bounds are the
/// higher figure plus 10%. The peak is 1.10 to 1.20 times the peak at one worker, which
/// [`a_cold_index_peak_does_not_grow_with_its_workers`] bounds.
const CODE_EVERY_CORE: Ratios = Ratios {
    peak_per_byte: 72.4,
    allocations_per_token: 5.0,
    parses_per_file: 1.0,
    loads_per_file: 1.1,
};

/// A cold whole-program `nvs check` measured 100.43 bytes per source byte and 4.58 allocations
/// per token, 183,519, with 1 parse and 1 load per file, in a run without `--count`. The session
/// writes each file's record to the store as its walk ends. Its warnings lower the whole program
/// once and store each file's check part, so a check after an edit lowers only the files the
/// edit reached. That holds the whole program's IR at once: 44 bytes per source byte more than
/// the 56.46 of a lowering one file at a time, which a check with no store still does
/// ([`a_whole_program_check_holds_one_files_ir_at_a_time`]). The check is not on the request
/// path, so the latency after an edit is worth the memory.
const CHECK: Ratios = Ratios {
    peak_per_byte: 110.5,
    allocations_per_token: 5.1,
    parses_per_file: 1.0,
    loads_per_file: 1.0,
};

/// The bytes of every `.nvs` file under `dir`, the large program's source size.
fn source_bytes(dir: &Path) -> u64 {
    let mut bytes = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).expect("the program's folder lists") {
            let entry = entry.expect("an entry of the program's folder");
            let path = entry.path();
            let meta = entry.metadata().expect("an entry's metadata");
            if meta.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "nvs") {
                bytes += meta.len();
            }
        }
    }
    bytes
}

/// One count of `out`'s `work:` or `compile:` line, as a number.
fn count_of(out: &Output, name: &str) -> f64 {
    counts(out)
        .iter()
        .find(|(n, _)| n == name)
        .and_then(|(_, value)| value.parse::<u64>().ok())
        .map(|value| value as f64)
        .unwrap_or_else(|| {
            panic!(
                "the run printed `{name}`: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        })
}

/// Each ratio of `out` over its bound in `ratios`, as one line each. `what` names the run.
#[allow(
    clippy::print_stderr,
    reason = "a green run prints its figures, so a session lowers a bound without a second run"
)]
fn over_ratios(what: &str, out: &Output, ratios: &Ratios, size: (f64, f64, f64)) -> Vec<String> {
    let (bytes, tokens, files) = size;
    assert_eq!(
        out.status.code(),
        Some(0),
        "{what} runs: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let measured = [
        (
            "peak heap per source byte",
            count_of(out, "peak_heap") / bytes,
            ratios.peak_per_byte,
        ),
        (
            "allocations per token",
            count_of(out, "allocations") / tokens,
            ratios.allocations_per_token,
        ),
        (
            "parses per file",
            count_of(out, "parsed") / files,
            ratios.parses_per_file,
        ),
        (
            "loads per file",
            count_of(out, "loaded") / files,
            ratios.loads_per_file,
        ),
    ];
    // Every figure is printed, so `--nocapture` shows what to write into a bound's doc comment.
    for (name, figure, bound) in &measured {
        eprintln!("{what}: {name} is {figure:.2}, bound {bound}");
    }
    // The raw counts too: a ratio's two decimals hide a change of a few hundred allocations.
    eprintln!(
        "{what}: {} allocations over {tokens} tokens, peak {} bytes over {bytes} source bytes",
        count_of(out, "allocations"),
        count_of(out, "peak_heap"),
    );
    measured
        .iter()
        .filter(|(_, figure, bound)| figure > bound)
        .map(|(name, figure, bound)| format!("{what}: {name} is {figure:.2}, over {bound}"))
        .collect()
}

/// The large program's size for the ratios: its source bytes, the tokens a cold whole-program
/// check counts on its `compile:` line, and its files. The check runs on a data folder of its
/// own, so the caller's stays cold.
fn sized(dir: &Path, n: usize, case: &str) -> ((f64, f64, f64), Output) {
    let data = nvs_repo::scratch_private(&format!("cost-{case}-size"));
    let check = counted(dir, &data, &["check", "--count", "app.nvs"]);
    let tokens = count_of(&check, "compile.tokens");
    ((source_bytes(dir) as f64, tokens, n as f64), check)
}

/// A cold `nvs code refs` on the large program, at one worker and at every core, stays within
/// its counted peak heap, allocations, parses and loads, each a ratio of the program's size.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` prints no `work:` line"
)]
fn a_cold_code_call_on_a_large_program_stays_within_its_counted_work() {
    let (dir, _, n) = large_program("cold-code");
    let (size, _) = sized(&dir, n, "cold-code");
    let mut over_bound = Vec::new();
    for (workers, ratios) in [(Some("1"), &CODE_ONE_WORKER), (None, &CODE_EVERY_CORE)] {
        let (what, out) = cold_refs(&dir, workers);
        over_bound.extend(over_ratios(&what, &out, ratios, size));
    }
    assert!(over_bound.is_empty(), "{}", over_bound.join("\n"));
}

/// A cold `nvs code refs` on the large program at `workers` index workers, or at every core, on a
/// data folder of its own, with the name of the run.
fn cold_refs(dir: &Path, workers: Option<&str>) -> (String, Output) {
    let data = nvs_repo::scratch_private("cost-cold-code-index");
    let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
    command
        .arg("--data")
        .arg(&*data)
        .args(["code", "refs", "Shop3\\Book"])
        .current_dir(dir)
        .env("NOVIS_COUNT_WORK", "1")
        .env_remove("NVS_FOOTPRINT_LOG")
        .stdin(Stdio::null());
    match workers {
        Some(count) => command.env("NOVIS_INDEX_WORKERS", count),
        None => command.env_remove("NOVIS_INDEX_WORKERS"),
    };
    let out = command
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let what = format!(
        "`code refs` at {} worker(s)",
        workers.unwrap_or("every core's")
    );
    (what, out)
}

/// A cold index parses each file under the root once, at one worker and at every core: the
/// survey that finds the programs declaring `autoload` parses through the index's own cache, so
/// the analyses read the survey's parses.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` prints no `work:` line"
)]
fn a_cold_index_parses_each_file_once() {
    let (dir, _, n) = large_program("one-parse");
    for workers in [Some("1"), None] {
        let (what, out) = cold_refs(&dir, workers);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{what} runs: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            count_of(&out, "parsed"),
            n as f64,
            "{what} parses each of the {n} files once"
        );
    }
}

/// A cold index loads each file under the root into a resolution once, within 1.1 times the
/// files, at one worker and at every core. The survey's walk of a program loads only its
/// `require` chain, the program's own analysis loads the rest, and its turn comes before the
/// class files it lends its map to. A file lent by a map is loaded once per lender, which is
/// what the room above 1 is for. It measured 4.52 loads per file before the lender's turn moved
/// first, and 2 before the survey's walk stopped at the chain.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` prints no `work:` line"
)]
fn a_cold_index_loads_each_file_once() {
    let (dir, _, n) = large_program("one-load");
    for workers in [Some("1"), None] {
        let (what, out) = cold_refs(&dir, workers);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{what} runs: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let loaded = count_of(&out, "loaded");
        assert!(
            loaded <= n as f64 * 1.1,
            "{what} loads {loaded} times over its {n} files, over 1.1 per file"
        );
    }
}

/// A cold index's peak heap at every core stays within 1.25 times its peak at one worker, so
/// what the workers hold together is the graphs of the jobs in flight, never a copy of the
/// tree each. It measured 4.44 times at 15 workers when each part resolved its entry's whole
/// graph again, 4.09 times once a part checks against its plan's resolution, 1.72 times
/// once a part also starts from its plan's signatures, 1.24 to 1.28 times once the parts of
/// a plan share their interner and their list of the files the plan read, and 1.22 to 1.24
/// times once the check cache boxes each output and a worker forgets a part's outputs.
#[test]
#[allow(
    clippy::print_stderr,
    reason = "a run prints its ratio, so a session judges a change by three runs"
)]
fn a_cold_index_peak_does_not_grow_with_its_workers() {
    let (dir, _, _) = large_program("flat-in-workers");
    let peaks: Vec<f64> = [Some("1"), None]
        .into_iter()
        .map(|workers| {
            let (what, out) = cold_refs(&dir, workers);
            assert_eq!(
                out.status.code(),
                Some(0),
                "{what} runs: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            count_of(&out, "peak_heap")
        })
        .collect();
    let (one, every) = (peaks[0], peaks[1]);
    eprintln!(
        "the peak at every core is {every} bytes, {:.2} times the {one} at one worker",
        every / one
    );
    assert!(
        every <= one * 1.25,
        "the peak at every core is {every} bytes, {:.2} times the {one} at one worker",
        every / one
    );
}

/// A cold whole-program `nvs check` on the large program stays within its counted peak heap,
/// allocations, parses and loads, each a ratio of the program's size.
///
/// The figures come from a run without `--count`, on a data folder of its own. `--count` lexes
/// every file again and builds its whole node tree to print the `compile:` line, and the
/// `work:` line is printed at the process's exit, so that run's figures would count the
/// counting too. It made 0.33 allocations per token.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` prints no `work:` line"
)]
fn a_whole_program_check_on_a_large_program_stays_within_its_counted_work() {
    let (dir, _, n) = large_program("cold-check");
    let (size, _) = sized(&dir, n, "cold-check");
    let data = nvs_repo::scratch_private("cost-cold-check");
    let check = counted(&dir, &data, &["check", "app.nvs"]);
    let over_bound = over_ratios("`check app.nvs`", &check, &CHECK, size);
    assert!(over_bound.is_empty(), "{}", over_bound.join("\n"));
}

/// A program whose warnings read across its files: a slot lent to a callee in another file
/// that can fail after its change, a slot read after the change in the same file, and two
/// filters whose callbacks call a function in another file.
const WARNED_FILES: [(&str, &str); 5] = [
    (
        "app.nvs",
        "<?nvs\nrequire './lists.nvs';\nrequire './cart.nvs';\nrequire './prices.nvs';\n\
         require './shop.nvs';\n\nvar $cart = new Cart();\n$cart->put(3);\n$cart->note(4);\n\
         echo Shop::firstLarge([1, 2, 30]);\necho Shop::firstSmall([1, 2, 30]);\n\
         echo Shop::firstCheap([1, 2, 30]);\n",
    ),
    (
        "lists.nvs",
        "<?nvs\nfinal class Lists {\n    public static function add(array<int> $items, int $x): \
         array<int> {\n        $items[] = $x;\n        Lists::check($x);\n        return $items;\n\
         \x20   }\n\n    private static function check(int $x): void {\n        if ($x > 5) {\n\
         \x20           throw new LogicError('too big');\n        }\n    }\n}\n",
    ),
    (
        "cart.nvs",
        "<?nvs\nfinal class Cart {\n    public array<int> $items = [];\n    public array<int> \
         $notes = [];\n\n    public function put(int $x): void {\n        $this->items = \
         Lists::add($this->items, $x);\n    }\n\n    public function note(int $x): void {\n\
         \x20       $this->notes = $this->noted($this->notes, $x);\n    }\n\n    public function \
         noted(array<int> $notes, int $x): array<int> {\n        $notes[] = $x;\n        echo \
         Core\\Arr::count($this->notes);\n        return $notes;\n    }\n}\n",
    ),
    (
        "prices.nvs",
        "<?nvs\nfinal class Prices {\n    public static function double(int $price): int {\n\
         \x20       return $price * 2;\n    }\n\n    public static function isSmall(int $price): \
         bool {\n        return $price < 10;\n    }\n}\n",
    ),
    (
        "shop.nvs",
        "<?nvs\nfinal class Shop {\n    public static function firstLarge(array<int> $prices): \
         int {\n        return Core\\Arr::first(Core\\Arr::filter($prices, fn(int $price): bool \
         => Prices::double($price) > 10)) ?? 0;\n    }\n\n    public static function \
         firstSmall(array<int> $prices): int {\n        return Core\\Arr::first(Core\\Arr::\
         filter($prices, fn(int $price): bool => Prices::isSmall($price))) ?? 0;\n    }\n\n\
         \x20   public static function firstCheap(array<int> $prices): int {\n        return \
         Core\\Arr::first(Core\\Arr::filter($prices, fn(int $price): bool => $price < 10)) ?? \
         0;\n    }\n}\n",
    ),
];

/// How `nvs check` lowers a program for its copy and form warnings.
#[derive(Clone, Copy)]
enum Lowering {
    /// With a store: each file whose check part the store lacks, linked with the others.
    Parts,
    /// With no store: one file at a time.
    ByFile,
    /// The whole program at once, as `nvs run` does, keeping nothing.
    Whole,
}

/// `nvs check app.nvs` in `dir` on a data folder of its own, so no stored part is read.
fn check_lowering(dir: &Path, case: &str, lowering: Lowering) -> Output {
    let data = nvs_repo::scratch_private(&format!("cost-{case}-data"));
    check_in(dir, &data, lowering)
}

/// `nvs check --count app.nvs` in `dir` on the data folder `data`, lowered as `lowering` says.
fn check_in(dir: &Path, data: &Path, lowering: Lowering) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
    command
        .arg("--data")
        .arg(data)
        .args(["check", "app.nvs"])
        .current_dir(dir)
        .env("NOVIS_COUNT_WORK", "1")
        .env_remove("NVS_FOOTPRINT_LOG")
        .env_remove("NOVIS_CHECK_LOWERS_WHOLE")
        .env_remove("NOVIS_NO_FILE_CACHE")
        .stdin(Stdio::null());
    match lowering {
        Lowering::Parts => {}
        Lowering::ByFile => {
            command.env("NOVIS_NO_FILE_CACHE", "1");
        }
        Lowering::Whole => {
            command.env("NOVIS_CHECK_LOWERS_WHOLE", "1");
        }
    }
    command
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

/// The files a check lowered for its warnings: the `lowered=` of its `--count` line.
fn lowered_by(dir: &Path, data: &Path) -> (usize, Output) {
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(data)
        .args(["check", "--count", "app.nvs"])
        .current_dir(dir)
        .env_remove("NOVIS_CHECK_LOWERS_WHOLE")
        .env_remove("NOVIS_NO_FILE_CACHE")
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let lowered = stderr
        .split_whitespace()
        .find_map(|word| word.strip_prefix("lowered="))
        .and_then(|count| count.parse().ok())
        .unwrap_or_else(|| panic!("the check prints `lowered=`: {stderr}"));
    (lowered, out)
}

/// [`WARNED_FILES`] and one file whose function nothing lends to and no form reads, so an edit
/// to its body reaches that file alone.
fn warned_program(case: &str) -> nvs_repo::Scratch {
    let dir = nvs_repo::scratch_private(case);
    for (name, text) in WARNED_FILES {
        let text = if name == "app.nvs" {
            text.replacen("<?nvs\n", "<?nvs\nrequire './labels.nvs';\n", 1)
                + "echo Labels::title();\n"
        } else {
            text.to_owned()
        };
        std::fs::write(dir.join(name), text).expect("a file of the warned program is written");
    }
    std::fs::write(
        dir.join("labels.nvs"),
        "<?nvs\nfinal class Labels {\n    public static function title(): string {\n\
         \x20       return 'shop';\n    }\n}\n",
    )
    .expect("the labels file is written");
    dir
}

/// A data folder for `dir`'s checks, set up by a check of one file. The first command on a new
/// data folder writes its `nvs.toml`, and every later command reads it, so the keys of the
/// first command's records and parts are not the later ones'.
fn set_up_data(case: &str, dir: &Path) -> nvs_repo::Scratch {
    let data = nvs_repo::scratch_private(case);
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["check", "labels.nvs"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    assert!(
        out.status.success(),
        "the first check runs: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    data
}

/// `rule:types/a-replaced-value-is-changed-in-place`: after a body edit to one file, `nvs check`
/// lowers that file alone for its copy and form warnings, and links every other file's stored
/// check part. A second check of the unchanged program lowers no file.
#[test]
fn a_check_after_a_body_edit_lowers_one_file_for_its_warnings() {
    let dir = warned_program("cost-check-edit");
    let data = set_up_data("cost-check-edit-data", &dir);
    let (cold, first) = lowered_by(&dir, &data);
    assert_eq!(cold, 6, "every file, cold: {}", printed(&first));
    let (warm, second) = lowered_by(&dir, &data);
    assert_eq!(
        warm,
        0,
        "no file of an unchanged program: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    std::fs::write(
        dir.join("labels.nvs"),
        "<?nvs\nfinal class Labels {\n    public static function title(): string {\n\
         \x20       return 'the shop';\n    }\n}\n",
    )
    .expect("the labels file is edited");
    let (edited, out) = lowered_by(&dir, &data);
    assert_eq!(edited, 1, "the edited file alone: {}", printed(&out));
    assert_eq!(
        printed(&out),
        printed(&first),
        "the same warnings after the edit"
    );
}

/// `rule:types/a-replaced-value-is-changed-in-place`: after every kind of edit, the warnings a
/// check gives from its stored parts are the ones a lowering of the whole program gives.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` has no switch to lower the whole program"
)]
fn the_check_warnings_from_parts_equal_a_whole_lowering_after_every_kind_of_edit() {
    let dir = warned_program("cost-check-kinds");
    let data = set_up_data("cost-check-kinds-data", &dir);
    let edits: [(&str, &str, &str); 7] = [
        ("labels.nvs", "'shop'", "'the shop'"),
        ("prices.nvs", "$price * 2", "$price * 3"),
        (
            "prices.nvs",
            "final class Prices {",
            "final class Prices {\n    // Prices.",
        ),
        ("lists.nvs", "$x > 5", "$x > 50"),
        ("shop.nvs", "$price < 10)) ?? 0", "$price < 20)) ?? 0"),
        (
            "cart.nvs",
            "$notes[] = $x;\n",
            "$notes[] = $x;\n        $notes[] = $x;\n",
        ),
        (
            "prices.nvs",
            "    public static function isSmall",
            "    public static function triple(int $price): int {\n        return $price * 3;\n\
             \x20   }\n\n    public static function isSmall",
        ),
    ];
    check_in(&dir, &data, Lowering::Parts);
    for (at, (file, from, to)) in edits.into_iter().enumerate() {
        let path = dir.join(file);
        let text = std::fs::read_to_string(&path).expect("the file to edit reads");
        assert!(text.contains(from), "edit {at} finds `{from}` in {file}");
        std::fs::write(&path, text.replacen(from, to, 1)).expect("the edit is written");
        let parts = printed(&check_in(&dir, &data, Lowering::Parts));
        let whole = printed(&check_lowering(
            &dir,
            &format!("kinds-whole-{at}"),
            Lowering::Whole,
        ));
        assert_eq!(
            parts, whole,
            "edit {at} to {file} warns as a whole lowering"
        );
    }
}

/// What a check prints, with the `work:`, `compile:` and `phases:` lines left out: their counts
/// differ between two lowerings, and its diagnostics must not.
fn printed(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let kept: Vec<&str> = stderr
        .lines()
        .filter(|line| {
            !["work: ", "compile: ", "phases: "]
                .iter()
                .any(|counts| line.starts_with(counts))
        })
        .collect();
    format!(
        "exit {:?}\n{}\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        kept.join("\n")
    )
}

/// A whole-program check with no store lowers one file at a time, and a cold one with a store
/// lowers and stores its parts. Both warn exactly as the lowering of the whole program at once
/// does: on a program whose warnings read across its files, and on the large program.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` has no switch to lower the whole program"
)]
fn a_whole_program_check_warns_as_the_whole_program_lowering_does() {
    let warned = nvs_repo::scratch_private("cost-warned");
    for (name, text) in WARNED_FILES {
        std::fs::write(warned.join(name), text).expect("a file of the warned program is written");
    }
    let by_file = printed(&check_lowering(&warned, "warned-by-file", Lowering::ByFile));
    for code in ["W1032", "W1033", "W1034"] {
        assert!(by_file.contains(code), "the check warns {code}: {by_file}");
    }
    let whole = printed(&check_lowering(&warned, "warned-whole", Lowering::Whole));
    assert_eq!(by_file, whole, "the two lowerings warn alike");
    let parts = printed(&check_lowering(&warned, "warned-parts", Lowering::Parts));
    assert_eq!(parts, whole, "a check that stores its parts warns alike");

    let (dir, _, _) = large_program("warns-alike");
    let by_file = printed(&check_lowering(&dir, "large-by-file", Lowering::ByFile));
    let whole = printed(&check_lowering(&dir, "large-whole", Lowering::Whole));
    assert_eq!(
        by_file, whole,
        "the two lowerings warn alike on the large program"
    );
    let parts = printed(&check_lowering(&dir, "large-parts", Lowering::Parts));
    assert_eq!(
        parts, whole,
        "a check that stores its parts warns alike on the large program"
    );
}

/// A whole-program check with no store holds one file's IR at a time: its peak heap on the
/// large program is lower than the peak of the lowering of the whole program at once by most
/// of the whole program's IR. That IR measured 8.4 MB, 44 bytes per source byte. The check
/// peaked at 178.3 bytes per source byte when it lowered the whole program, and at 126.3 one
/// file at a time. A check with a store lowers the whole program when it is cold, to store its
/// parts, so this holds with no store alone.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` prints no `work:` line"
)]
fn a_whole_program_check_holds_one_files_ir_at_a_time() {
    let (dir, _, _) = large_program("one-files-ir");
    let bytes = source_bytes(&dir) as f64;
    let peak = |lowering: Lowering, case: &str| {
        let out = check_lowering(&dir, case, lowering);
        assert_eq!(
            out.status.code(),
            Some(0),
            "the check runs: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        count_of(&out, "peak_heap") / bytes
    };
    let by_file = peak(Lowering::ByFile, "ir-by-file");
    let whole = peak(Lowering::Whole, "ir-whole");
    assert!(
        whole - by_file >= 30.0,
        "the check peaks at {by_file:.1} bytes per source byte, and the whole program's \
         lowering at {whole:.1}: the whole program's IR is live at once"
    );
}

/// After a body edit to one file, each command checks that file again and no other.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release `nvs` prints no `work:` line"
)]
fn an_edit_to_a_large_program_stays_within_its_counted_work() {
    let (dir, data, n) = large_program("edit");
    let c = component_sources(&dir, &data);
    let sweep = sweep(&dir, n, c);
    prime(&dir, &data, &sweep);
    let mut over_bound = Vec::new();
    for (i, swept) in sweep.iter().enumerate() {
        // A new body for each command, so each one meets an edit no earlier command checked.
        let book = large::copied("Book.nvs", 3).replace("'book'", &format!("'novel{i}'"));
        std::fs::write(dir.join("Shop3/Book.nvs"), book).expect("the edit is written");
        let args: Vec<&str> = swept.args.iter().map(String::as_str).collect();
        let out = counted(&dir, &data, &args);
        over_bound.extend(over(swept, &out, &swept.edited, false));
    }
    assert!(over_bound.is_empty(), "{}", over_bound.join("\n"));
}
