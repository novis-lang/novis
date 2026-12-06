//! `rule:tooling/echo-always-has-a-sink`'s last row under `nvs run`, driven
//! through the built binary: a CLI program has no response, so what its
//! after-response work echoes goes to stdout, after the program's own output.
//! `nvs-host`'s `tests/deferred.rs` pins the server's half, where that output
//! is logged.

use std::process::{Command, Stdio};

/// Registers two pieces of after-response work, one of which echoes nothing,
/// then echoes its own line.
const PROGRAM: &str = "<?nvs
Core\\Task::runAfterResponse(fn (): void => {
    echo \"receipt sent\\n\";
});
Core\\Task::runAfterResponse(fn (): void => {});
echo \"response written\\n\";
";

#[test]
fn nvs_run_prints_after_response_output_after_the_programs_own() {
    let dir = nvs_repo::scratch("deferred-output-run");
    std::fs::write(dir.join("main.nvs"), PROGRAM).expect("the program is written");
    let data = nvs_repo::scratch_private("nvsdata");
    let ran = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["run", "main.nvs"])
        .current_dir(&*dir)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stdout = String::from_utf8_lossy(&ran.stdout);
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "the program failed: {stdout}{stderr}");
    assert_eq!(
        stdout, "response written\nreceipt sent\n",
        "after-response output did not follow the program's on stdout"
    );
    assert!(
        !stderr.contains("after-response output"),
        "`nvs run` logged after-response output: {stderr}"
    );
}
