//! The `RUSTC_WORKSPACE_WRAPPER` of the `covws` build, which `tools/nv/lib/covws.ts` drives.
//!
//! Cargo runs a workspace wrapper as `<wrapper> <rustc> <args...>` for the workspace's own crates
//! and never for a dependency, so dependencies build exactly as they do without coverage and write
//! no counters. This adds `-C instrument-coverage` and `--cfg nvs_coverage` only when the invocation
//! compiles for an explicit target (`--target` is among its arguments). `covws.ts` always passes `--target <host triple>`,
//! and cargo then leaves `--target` off the build scripts and proc-macros it compiles for the host,
//! so those stay uninstrumented too. Everything else is passed to `rustc` unchanged, and `rustc`'s
//! exit status is this program's.
//!
//! A command line longer than Windows takes reaches the wrapper as `<rustc> @<file>`: cargo writes
//! the arguments into that file, one per line, and `rustc` reads them from it. Cargo's build
//! directory gives each dependency a folder of its own, so a crate with many dependencies passes
//! one long `-L` and `--extern` path per dependency, and `nvs-cli` and the crates under it take
//! that form. The wrapper reads `--target` in such a file too, and adds its flags after it.

use std::ffi::OsString;
use std::process::{Command, exit};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(rustc) = args.next() else {
        eprintln!("covwrap: cargo runs this as `covwrap <rustc> <args...>`");
        exit(2);
    };
    let rest: Vec<OsString> = args.collect();
    let status = Command::new(&rustc).args(with_coverage(rest)).status();
    match status {
        Ok(status) => exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!(
                "covwrap: could not run {}: {error}",
                rustc.to_string_lossy()
            );
            exit(1);
        }
    }
}

/// `rustc`'s arguments with `-C instrument-coverage` and `--cfg nvs_coverage` added when they
/// compile for an explicit target. `nvs_runtime::capability::keep_coverage_counters` reads the cfg,
/// so a child process of this build keeps `LLVM_PROFILE_FILE` and writes no `default_*.profraw`
/// into the folder it runs in.
fn with_coverage(mut args: Vec<OsString>) -> Vec<OsString> {
    if args.iter().any(|a| names_target(&a.to_string_lossy())) {
        args.push("-C".into());
        args.push("instrument-coverage".into());
        args.push("--cfg".into());
        args.push("nvs_coverage".into());
    }
    args
}

/// Whether one argument says the compile is for an explicit target: `--target`, `--target=<t>`, or
/// an `@<file>` of arguments that holds either. A file that cannot be read says nothing, and `rustc`
/// then fails on it with its own message.
fn names_target(arg: &str) -> bool {
    let is_target = |a: &str| a == "--target" || a.starts_with("--target=");
    match arg.strip_prefix('@') {
        Some(file) => std::fs::read_to_string(file).is_ok_and(|text| text.lines().any(is_target)),
        None => is_target(arg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    fn added() -> Vec<OsString> {
        args(&["-C", "instrument-coverage", "--cfg", "nvs_coverage"])
    }

    #[test]
    fn a_crate_compiled_for_the_target_is_instrumented() {
        let got = with_coverage(args(&[
            "--crate-name",
            "nvs_cli",
            "--target",
            "x86_64-pc-windows-msvc",
        ]));
        assert_eq!(got[got.len() - 4..], added());
        let joined = with_coverage(args(&["--target=x86_64-unknown-linux-gnu", "src/lib.rs"]));
        assert_eq!(joined[joined.len() - 4..], added());
    }

    #[test]
    fn a_build_script_or_proc_macro_compiled_for_the_host_is_left_alone() {
        let host = args(&["--crate-name", "build_script_build", "build.rs"]);
        assert_eq!(with_coverage(host.clone()), host);
    }

    /// The arguments cargo writes into a file when the command line is too long: the flags go after
    /// the file only when it compiles for the target.
    #[test]
    fn an_argument_file_is_read_for_the_target() {
        let dir = std::env::temp_dir().join(format!("covwrap-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target-args");
        std::fs::write(
            &target,
            "--crate-name\r\nnvs_cli\r\n--target\r\nx86_64-pc-windows-msvc\r\n",
        )
        .unwrap();
        let host = dir.join("host-args");
        std::fs::write(&host, "--crate-name\nbuild_script_build\nbuild.rs\n").unwrap();
        let at = |p: &std::path::Path| format!("@{}", p.display());
        let got = with_coverage(args(&[&at(&target)]));
        let host_args = args(&[&at(&host)]);
        let left = with_coverage(host_args.clone());
        let missing = args(&[&at(&dir.join("missing"))]);
        let unread = with_coverage(missing.clone());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(got[1..], added());
        assert_eq!(left, host_args);
        assert_eq!(unread, missing);
    }
}
