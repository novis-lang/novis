//! `nvs debug key` and `nvs debug fingerprint`, the two halves a team commits for a remote debug
//! connection (`rule:testing/a-server-is-reached-by-listed-keys-only`).
//!
//! Each test runs the built binary with its own developer folder and data folder, and names every
//! environment variable the folder is read from, so no test reads the account it runs under.

use std::path::Path;
use std::process::{Command, Output, Stdio};

use base64::Engine as _;

/// `nvs` with the developer folder under `home` on every platform, and the data folder `data`.
fn nvs(home: &Path, data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(data)
        .env("APPDATA", home)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .arg("--data")
        .arg(data)
        .arg("--no-init")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The 32 bytes after `prefix` in `spelled`, which must be standard base64.
fn decoded(spelled: &str, prefix: &str) -> Vec<u8> {
    let encoded = spelled
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("`{spelled}` starts with `{prefix}`"));
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("standard base64")
}

// covers: directive:debug.remote
#[test]
fn debug_remote_config_key_prints_the_same_public_key_on_every_run() {
    let home = nvs_repo::scratch_private("debug-key-home");
    let data = nvs_repo::scratch_private("debug-key-data");
    let first = nvs(&home, &data, &["debug", "key"]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let key = text(&first.stdout).trim().to_owned();
    assert_eq!(decoded(&key, "ed25519:").len(), 32, "{key}");
    assert!(
        text(&first.stderr).contains("[debug.remote] keys"),
        "{}",
        text(&first.stderr)
    );
    let second = nvs(&home, &data, &["debug", "key"]);
    assert!(second.status.success(), "{}", text(&second.stderr));
    assert_eq!(
        text(&second.stdout).trim(),
        key,
        "a second run prints the same key"
    );
    assert!(
        second.stderr.is_empty(),
        "a second run creates nothing: {}",
        text(&second.stderr)
    );
    let file = home.join("nvs").join("debug-key.pem");
    assert!(file.is_file(), "the key is in the developer's folder");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&file)
            .expect("the key file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "only the account reads the key: {mode:o}");
    }
}

// covers: directive:debug.server
#[test]
fn debug_remote_config_fingerprint_prints_the_same_line_on_every_run() {
    let home = nvs_repo::scratch_private("debug-fingerprint-home");
    let data = nvs_repo::scratch_private("debug-fingerprint-data");
    let first = nvs(&home, &data, &["debug", "fingerprint"]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let line = text(&first.stdout).trim().to_owned();
    let value = line
        .strip_prefix("fingerprint = \"")
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or_else(|| panic!("`{line}` is a fingerprint line"));
    assert_eq!(decoded(value, "sha256:").len(), 32, "{line}");
    let again = nvs(&home, &data, &["debug", "fingerprint"]);
    assert_eq!(text(&again.stdout).trim(), line, "the certificate is kept");
    let cert = data.join("debug").join("remote.crt");
    let named = nvs(
        &home,
        &data,
        &["debug", "fingerprint", "--cert", &cert.to_string_lossy()],
    );
    assert!(named.status.success(), "{}", text(&named.stderr));
    assert_eq!(
        text(&named.stdout).trim(),
        line,
        "`--cert` reads the same certificate"
    );
}

// covers: directive:debug.remote
#[test]
fn debug_remote_config_stops_a_command_at_a_malformed_key_and_sends_app_to_cert() {
    let home = nvs_repo::scratch_private("debug-remote-home");
    let data = nvs_repo::scratch_private("debug-remote-data");
    let config = data.join("bad.toml");
    std::fs::write(
        &config,
        "[debug.remote]\nlisten = \"app\"\nkeys = [{ name = \"ana\", key = \"ed25519:AAAA\" }]\n",
    )
    .expect("the configuration is written");
    let config = config.to_string_lossy().into_owned();
    let bad = nvs(&home, &data, &["--config", &config, "debug", "fingerprint"]);
    assert!(!bad.status.success(), "a malformed key stops the command");
    let err = text(&bad.stderr);
    assert!(
        err.contains("the key `ana`") && err.contains("bad.toml"),
        "{err}"
    );

    let app = data.join("app.toml");
    std::fs::write(&app, "[debug.remote]\nlisten = \"app\"\n")
        .expect("the configuration is written");
    let app = app.to_string_lossy().into_owned();
    let out = nvs(&home, &data, &["--config", &app, "debug", "fingerprint"]);
    assert!(!out.status.success(), "`app` has no certificate of its own");
    assert!(
        text(&out.stderr).contains("--cert"),
        "{}",
        text(&out.stderr)
    );
}
