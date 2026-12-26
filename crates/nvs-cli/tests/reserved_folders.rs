//! `rule:config/a-reload-command-checks-now-and-waits`'s reserved folders, through the built
//! binary: a command-line program may use every file, and still none of `Core\IO`'s members reads,
//! writes, moves or deletes the compile cache, in the data folder or where
//! `[opcache] file_cache_dir` puts it. An extension's calls are tested beside
//! `crates/nvs-cli/src/extensions.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// `path` as a program writes it, with `/` on every platform.
fn written(path: &Path) -> String {
    let text = path.display().to_string().replace('\\', "/");
    assert!(!text.contains('\''), "the path {text} has a quote");
    text
}

/// Runs a program that tries each of `calls` in turn, under a configuration that caches into
/// `cache`, with `data` as its data folder. Each call that returns prints `<index> ran`.
fn refused(base: &Path, data: &Path, cache: &Path, calls: &[String]) -> String {
    let config = base.join("nvs.toml");
    std::fs::write(
        &config,
        format!("[opcache]\nfile_cache_dir = '{}'\n", cache.display()),
    )
    .expect("the configuration is written");
    let mut program = String::from("<?nvs\n");
    for (index, call) in calls.iter().enumerate() {
        program.push_str(&format!(
            "try {{\n    {call};\n    echo \"{index} ran\\n\";\n}} catch (RuntimeError $error) {{\n    \
             echo \"{index} refused: \", $error->message, \"\\n\";\n}}\n"
        ));
    }
    let app = base.join("app.nvs");
    std::fs::write(&app, program).expect("the program is written");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(data)
        .arg("--no-init")
        .arg("--config")
        .arg(&config)
        .arg("run")
        .arg(&app)
        .env_remove("NOVIS_NO_FILE_CACHE")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let errors = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "the program ends normally: {errors}");
    assert!(
        !errors.contains("is not used"),
        "the cache is used: {errors}"
    );
    String::from_utf8(out.stdout).expect("the output is UTF-8")
}

/// The calls that would plant, read or replace an entry of the folder `folder`, whose name can be
/// written in capitals too.
fn calls_on(folder: &Path) -> Vec<String> {
    let parent = folder.parent().expect("a folder above");
    let away = written(&parent.with_file_name("away"));
    let capitals = parent.join(
        folder
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .to_uppercase(),
    );
    let mut calls = vec![
        format!("Core\\IO::write('{}/planted', 'x')", written(folder)),
        format!("Core\\IO::makeDirectory('{}/aa')", written(folder)),
        format!("Core\\IO::list('{}')", written(folder)),
    ];
    // Where names ignore case, this is the same folder.
    if cfg!(any(windows, target_os = "macos")) {
        calls.push(format!(
            "Core\\IO::move('{}', '{away}')",
            written(&capitals)
        ));
        calls.push(format!(
            "Core\\IO::write('{}/planted', 'x')",
            written(&capitals)
        ));
    }
    calls.push(format!("Core\\IO::move('{}', '{away}')", written(folder)));
    // The folder above moves with the cache in it.
    calls.push(format!("Core\\IO::move('{}', '{away}')", written(parent)));
    calls
}

/// A private scratch folder with a data folder two levels down, so a program can move the folder
/// above it: `(scratch, data)`.
fn laid_out(name: &str) -> (nvs_repo::Scratch, PathBuf) {
    let base = nvs_repo::scratch_private(name);
    let data = base.path().join("state").join("data");
    std::fs::create_dir_all(&data).expect("the data folder");
    (base, data)
}

fn all_refused(calls: &[String], output: &str) {
    for (index, call) in calls.iter().enumerate() {
        assert!(
            output
                .lines()
                .any(|line| line.starts_with(&format!("{index} refused: "))
                    && line.contains("whatever its grants say")),
            "`{call}` was not refused for the reserved folder:\n{output}"
        );
    }
}

/// The compile cache in the data folder, under a grant that covers every file.
// covers: tools:cli/the-compile-cache
#[test]
fn no_program_reaches_the_compile_cache_of_the_data_folder() {
    let (base, data) = laid_out("reserved-data");
    let calls = calls_on(&data.join("cache"));
    let output = refused(base.path(), &data, &base.path().join("elsewhere"), &calls);
    all_refused(&calls, &output);
}

/// The compile cache where `[opcache] file_cache_dir` puts it, outside the data folder.
// covers: directive:opcache.file_cache_dir
#[test]
fn no_program_reaches_the_compile_cache_that_the_configuration_names() {
    let (base, data) = laid_out("reserved-configured");
    let above = base.path().join("compiled");
    std::fs::create_dir(&above).expect("the folder above the cache");
    let cache = above.join("artifacts");
    let calls = calls_on(&cache);
    let output = refused(base.path(), &data, &cache, &calls);
    all_refused(&calls, &output);
}

/// A link on the way to the cache is a name the server follows at its next start, so a program that
/// replaced it would choose the folder the compiled code is read from.
#[test]
fn no_program_replaces_a_link_that_leads_to_the_compile_cache() {
    let (base, data) = laid_out("reserved-link");
    let real = base.path().join("releases").join("one");
    std::fs::create_dir_all(&real).expect("the folder behind the link");
    let link = base.path().join("current");
    nvs_repo::link_dir(&real, &link);
    let calls = vec![
        format!(
            "Core\\IO::move('{}', '{}')",
            written(&link),
            written(&base.path().join("away"))
        ),
        format!(
            "Core\\IO::write('{}/artifacts/planted', 'x')",
            written(&real)
        ),
    ];
    let output = refused(base.path(), &data, &link.join("artifacts"), &calls);
    if link.symlink_metadata().is_ok() {
        nvs_repo::unlink_dir(&link);
    }
    all_refused(&calls, &output);
}
