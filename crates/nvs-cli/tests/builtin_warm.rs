//! `rule:packaging/the-first-party-components-are-built-in`, through the built binary.
//!
//! In `nvs serve`, a served program's built-in components are loaded before the server accepts.
//! The server prints one line per component it loaded, and every such line comes before its first
//! `listening on` line, which it prints once its sockets are bound.
//!
//! In `nvs check`, a program that names every class of every component's Novis source reports
//! nothing, so no program that uses a component prints a diagnostic about the component's own code.

use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::thread;
use std::time::Duration;

/// How long `nvs serve` has to compile its program, load the component, and bind its port. A
/// cold cache compiles the spreadsheet component in a debug build.
const BOOT: Duration = Duration::from_secs(180);

/// A program that calls the spreadsheet component and no other.
const PROGRAM: &str = "<?nvs\nuse Novis\\Spreadsheet\\Workbook;\n\necho Workbook::fromRows([['a' => 1]], { format: 'csv' })->bytes() as string;\n";

#[test]
fn a_served_program_loads_the_built_in_components_it_calls_before_it_accepts() {
    let dir = nvs_repo::scratch_private("builtin-warm");
    std::fs::write(dir.join("app.nvs"), PROGRAM).expect("the program is written");
    let data = nvs_repo::scratch_private("builtin-warm-data");
    let mut child = nvs_repo::spawn(env!("CARGO_BIN_EXE_nvs"), &[])
        .arg("--data")
        .arg(&*data)
        .args(["serve", "app.nvs", "--listen", "127.0.0.1:0"])
        .current_dir(&*dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("the `nvs` binary this test was built beside starts");
    let out = child.stdout.take().expect("standard output is piped");
    let (sent, lines) = crossbeam_channel::unbounded();
    thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if sent.send(line).is_err() {
                break;
            }
        }
    });
    let mut before = Vec::new();
    let listening = loop {
        match lines.recv_timeout(BOOT) {
            Ok(line) if line.starts_with("listening on ") => break Some(line),
            Ok(line) => before.push(line),
            Err(_) => break None,
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        listening.is_some(),
        "the server never listened; it printed {before:?}"
    );
    assert_eq!(
        before
            .iter()
            .filter(|line| line.starts_with("loaded the built-in component "))
            .collect::<Vec<_>>(),
        ["loaded the built-in component `spreadsheet`"],
        "the server printed {before:?} before it listened"
    );
}

/// One `echo <class>::class;` line for each `.nvs` file of each component's `nvs/` folder under
/// `extensions/`, named by the file's `namespace` line and its file name.
fn every_component_class() -> String {
    let mut program = String::from("<?nvs\n");
    let extensions = nvs_repo::path("extensions");
    let mut components: Vec<_> = std::fs::read_dir(&extensions)
        .expect("the extensions folder is listed")
        .map(|entry| entry.expect("a directory entry").path().join("nvs"))
        .filter(|folder| folder.is_dir())
        .collect();
    components.sort();
    for folder in components {
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .expect("a component's nvs folder is listed")
            .map(|entry| entry.expect("a directory entry").path())
            .filter(|file| file.extension().is_some_and(|ext| ext == "nvs"))
            .collect();
        files.sort();
        for file in files {
            let text = std::fs::read_to_string(&file).expect("a component source file is read");
            let namespace = text
                .lines()
                .find_map(|line| line.strip_prefix("namespace "))
                .and_then(|rest| rest.strip_suffix(';'))
                .expect("a component source file has a namespace line");
            let class = file
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a file name");
            program.push_str(&format!("echo {namespace}\\{class}::class;\n"));
        }
    }
    program
}

#[test]
fn a_program_that_names_every_component_class_checks_with_no_diagnostic() {
    let program = every_component_class();
    assert!(
        program.contains("Novis\\Pdf\\Document::class"),
        "the walk found the components: {program}"
    );
    let dir = nvs_repo::scratch_private("builtin-clean");
    std::fs::write(dir.join("every.nvs"), &program).expect("the program is written");
    let data = nvs_repo::scratch_private("builtin-clean-data");
    let out = nvs_repo::spawn(env!("CARGO_BIN_EXE_nvs"), &[])
        .arg("--data")
        .arg(&*data)
        .args(["--no-init", "check", "every.nvs"])
        .current_dir(&*dir)
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(
        !err.contains("warning[") && !err.contains("error["),
        "a component's own source reports nothing: {err}"
    );
}
