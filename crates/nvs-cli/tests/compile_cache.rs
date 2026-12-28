//! The compile cache, driven through the built binary: `nvs run` with an
//! `[opcache] file_cache_dir` stores the compiled program on its first start
//! and loads it on the next, and the unit tests in `src/cache.rs` pin each
//! half of that on its own.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A fresh directory under this test binary's scratch space, writable by
/// this account alone: `[opcache] file_cache_dir` is not used when it, or the
/// directory holding it, is writable by others.
fn private_scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("compile-cache-{name}"));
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

/// `nvs --config <config> run <program>`, as `(stdout, stderr)`, asserting
/// that it succeeds.
fn run(config: &Path, program: &Path) -> (String, String) {
    let data = nvs_repo::scratch_private("nvsdata");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("--config")
        .arg(config)
        .arg("run")
        .arg(program)
        // A recorded run of this test binary sets the switch, and this case
        // is about what happens without it.
        .env_remove("NOVIS_NO_FILE_CACHE")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stdout = String::from_utf8(out.stdout).expect("the output is UTF-8");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "`nvs run` succeeds: {stderr}");
    (stdout, stderr)
}

/// Every `*.nvsc` file under `dir`, sorted.
fn artifacts(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(shards) = std::fs::read_dir(dir) else {
        return out;
    };
    for shard in shards {
        let shard = shard.expect("a readable shard").path();
        for entry in std::fs::read_dir(&shard).expect("a shard is a directory") {
            let path = entry.expect("a readable entry").path();
            if path.extension().is_some_and(|ext| ext == "nvsc") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// The bytes of an artifact's header, before its payload.
const HEADER_LEN: usize = 78;

/// The magic a payload opens with: `NVSE` for a source file's entry, `NVSL`
/// for a program list, `NVSH` for a hint, `NVSC` for a program's code records,
/// `NVSR` for a source file's record or a lowered part, `NVSK` for the list
/// of a source file's records, and `NVSM` for a program's manifest.
fn magic(path: &Path) -> [u8; 4] {
    let bytes = std::fs::read(path).expect("a readable artifact");
    bytes
        .get(HEADER_LEN..HEADER_LEN + 4)
        .and_then(|magic| magic.try_into().ok())
        .unwrap_or_default()
}

/// Every artifact under `dir` that stands for one compiled unit: a program
/// list, or a whole object. A source file's entry, a hint, the code records
/// stored beside a program list, a source file's record and the list of its
/// records, a lowered part, a manifest and a program's warnings are left out.
fn units(dir: &Path) -> Vec<PathBuf> {
    artifacts(dir)
        .into_iter()
        .filter(|path| {
            !matches!(
                &magic(path),
                b"NVSE" | b"NVSH" | b"NVSC" | b"NVSR" | b"NVSK" | b"NVSM"
            )
        })
        .collect()
}

/// Every source file's entry under `dir`.
fn entries(dir: &Path) -> Vec<PathBuf> {
    artifacts(dir)
        .into_iter()
        .filter(|path| &magic(path) == b"NVSE")
        .collect()
}

/// The attack written against the cache, run twice over one cache directory:
/// the first start writes one artifact per compiled unit, the second finds
/// them and writes nothing, and both print the same lines — a program loaded
/// from the cache behaves as the one compiled for it.
// covers: tools:cli/the-compile-cache
#[test]
fn a_program_loaded_from_the_cache_prints_what_the_compiled_one_printed() {
    let program = nvs_repo::path("tests")
        .join("hostile")
        .join("tools")
        .join("cli")
        .join("the-compile-cache")
        .join("01-a-program-that-is-hard-to-store.nvs");
    let dir = private_scratch("warm");
    let cache = dir.join("artifacts");
    // Created here, so the check reaches the private directory above it and
    // no further: a cache directory that does not exist yet is checked at
    // its nearest ancestor, and that ancestor's own parent is checked too.
    std::fs::create_dir(&cache).expect("the cache directory");
    let config = dir.join("nvs.toml");
    // A TOML literal string, since a Windows path is mostly backslashes.
    std::fs::write(
        &config,
        format!("[opcache]\nfile_cache_dir = '{}'\n", cache.display()),
    )
    .expect("the configuration is written");

    let (cold, err) = run(&config, &program);
    assert!(
        !err.contains("file_cache_dir"),
        "the private directory is not refused: {err}"
    );
    let stored = artifacts(&cache);
    assert!(
        !stored.is_empty(),
        "the first start stored the compiled program"
    );

    let (warm, _) = run(&config, &program);
    assert_eq!(
        warm, cold,
        "the loaded program prints what the compiled one did"
    );
    assert_eq!(
        artifacts(&cache),
        stored,
        "the second start loaded the artifact and wrote no other"
    );
    assert!(
        cold.lines()
            .any(|line| line == "abcdefghijklmnopqrstuvwxyz"),
        "the program ran to its last steps: {cold}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// One program, the same name and the same text, in two folders: each run
/// prints the path its own folder gives, because a relative path given as a
/// string literal compiles to an absolute path joined to the file's folder
/// (`rule:programs/relative-paths-resolve-from-their-file`). Each is run as
/// `nvs run main.nvs` from inside its folder, so the name a diagnostic prints
/// is the same for both and only the folder tells the two compiles apart.
// covers: tools:cli/the-compile-cache
#[test]
fn the_same_file_in_two_folders_is_two_cache_entries() {
    let dir = private_scratch("moved");
    let cache = dir.join("artifacts");
    std::fs::create_dir(&cache).expect("the cache directory");
    let config = dir.join("nvs.toml");
    std::fs::write(
        &config,
        format!("[opcache]\nfile_cache_dir = '{}'\n", cache.display()),
    )
    .expect("the configuration is written");
    let text = "<?nvs\nclass Here {\n    public static function path(#[Core\\Path] string $path): string {\n        return $path;\n    }\n}\necho Here::path('data.txt'), \"\\n\";\n";

    let mut printed = Vec::new();
    for folder in ["one", "two"] {
        let home = dir.join(folder);
        std::fs::create_dir(&home).expect("the program's folder");
        std::fs::write(home.join("main.nvs"), text).expect("the program is written");
        let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(home.join(".nvsdata"))
            .arg("--config")
            .arg(&config)
            .arg("run")
            .arg("main.nvs")
            .current_dir(&home)
            .env_remove("NOVIS_NO_FILE_CACHE")
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "`nvs run` succeeds: {stderr}");
        let stdout = String::from_utf8(out.stdout).expect("the output is UTF-8");
        let expected = std::path::absolute(home.join("data.txt")).expect("an absolute path");
        assert_eq!(
            Path::new(stdout.trim_end()),
            expected,
            "the program in `{folder}` prints its own folder's path"
        );
        printed.push(stdout);
    }
    assert_ne!(printed[0], printed[1]);
    assert_eq!(
        units(&cache).len(),
        2,
        "each folder stored its own compiled program"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `[opcache] file_cache = false` turns the cache off: the directory is never
/// created, and the program still runs.
// covers: tools:cli/the-compile-cache
#[test]
fn file_cache_false_stores_nothing() {
    let dir = private_scratch("off");
    let cache = dir.join("artifacts");
    let config = dir.join("nvs.toml");
    std::fs::write(
        &config,
        format!(
            "[opcache]\nfile_cache = false\nfile_cache_dir = '{}'\n",
            cache.display()
        ),
    )
    .expect("the configuration is written");
    let program = dir.join("main.nvs");
    std::fs::write(&program, "<?nvs\necho 'ran', \"\\n\";\n").expect("the program is written");

    let (out, _) = run(&config, &program);
    assert_eq!(out, "ran\n");
    assert!(!cache.exists(), "nothing was stored: {}", cache.display());

    let _ = std::fs::remove_dir_all(&dir);
}

/// A built-in component compiled cold, inside the request that first calls
/// it, leaves that request's memory ceiling where it was. The compile
/// allocates on the engine's worker threads and frees on the request's
/// thread, and before its bracket that gave the request hundreds of
/// megabytes the ceiling never granted, so a 100 MB string fit under 64M.
#[test]
fn a_cold_compile_of_a_built_in_component_buys_its_request_no_memory() {
    let dir = private_scratch("cold-built-in");
    let config = dir.join("nvs.toml");
    std::fs::write(&config, "[limits]\nmemory = \"64M\"\n").expect("the configuration is written");
    let program = dir.join("main.nvs");
    std::fs::write(
        &program,
        "<?nvs\nvar $pdf = Novis\\Pdf\\Document::fromHtml('<p>Shop</p>')->render()->bytes;\n\
         echo 'compiled', \"\\n\";\nstring $big = Core\\Str::repeat('x', 100000000);\n\
         echo Core\\Str::length($big), \"\\n\";\n",
    )
    .expect("the program is written");
    let data = nvs_repo::scratch_private("nvsdata");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("--config")
        .arg(&config)
        .arg("run")
        .arg(&program)
        .env("NOVIS_NO_FILE_CACHE", "1")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stdout, "compiled\n",
        "the string past the ceiling was never made: {stderr}"
    );
    assert!(!out.status.success(), "the run stops at its ceiling");

    let _ = std::fs::remove_dir_all(&dir);
}

/// One program run under two configurations that differ only in their
/// `[[extension]]` array: each writes its own artifact, and a run under either
/// one again writes nothing. A unit compiled under one set of extensions is
/// never loaded under another (`rule:config/the-extension-set-is-in-every-unit-key`).
/// The entry is the conformance fixture `ledger`, under its real pin, because
/// `nvs run` reads the manifest of every entry before it compiles.
// covers: tools:cli/the-compile-cache
#[test]
fn a_unit_compiled_under_one_extension_set_is_never_reused_under_another() {
    let dir = private_scratch("extension-set");
    let cache = dir.join("artifacts");
    std::fs::create_dir(&cache).expect("the cache directory");
    let opcache = format!("[opcache]\nfile_cache_dir = '{}'\n", cache.display());
    let plain = dir.join("plain.toml");
    std::fs::write(&plain, &opcache).expect("the configuration is written");
    let fixtures = nvs_repo::path("tests/conformance/ext/fixtures");
    std::fs::copy(fixtures.join("ledger.nvsx"), dir.join("shop.nvsx"))
        .expect("the fixture is copied");
    let pin = std::fs::read_to_string(fixtures.join("ledger.sha256")).expect("the fixture's pin");
    let shop = dir.join("shop.toml");
    std::fs::write(
        &shop,
        format!(
            "{opcache}\n[[extension]]\npath = 'shop.nvsx'\nsha256 = \"{}\"\n",
            pin.trim()
        ),
    )
    .expect("the configuration is written");
    let program = dir.join("main.nvs");
    std::fs::write(&program, "<?nvs\necho 'ran', \"\\n\";\n").expect("the program is written");

    assert_eq!(run(&plain, &program).0, "ran\n");
    let first = units(&cache);
    assert_eq!(first.len(), 1, "the first run stored its program");

    assert_eq!(run(&shop, &program).0, "ran\n");
    let both = artifacts(&cache);
    // Two more units: the program compiled again, and the extension's
    // compiled component, which the same cache keeps.
    assert_eq!(
        units(&cache).len(),
        3,
        "the run with an extension compiled the program again"
    );

    run(&plain, &program);
    run(&shop, &program);
    assert_eq!(
        artifacts(&cache),
        both,
        "each configuration loaded its own artifact and wrote no other"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The `compile:` line of `nvs --config <config> run --count <program>`,
/// asserting that the run succeeds.
fn counted_run(config: &Path, program: &Path) -> String {
    let data = nvs_repo::scratch_private("nvsdata");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("--config")
        .arg(config)
        .args(["run", "--count"])
        .arg(program)
        .env_remove("NOVIS_NO_FILE_CACHE")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "`nvs run --count` succeeds: {stderr}");
    stderr
        .lines()
        .find(|line| line.starts_with("compile: "))
        .unwrap_or_else(|| panic!("`--count` prints a `compile:` line: {stderr}"))
        .to_owned()
}

/// A program of 8,000 functions, each with its own string literal, is stored
/// on its first run and loaded on its second: the second run's `compile:` line
/// reports every function reused and none compiled.
///
/// An object compiled with `is_pic` on gave each literal and each function a
/// section of its own on Windows, about 72,000 for this program. A COFF object
/// counts its sections in 16 bits, so that cache file could never load. The
/// test runs on every platform the writer publishes on, because the object
/// format is the host's.
// covers: tools:cli/the-compile-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn a_unit_past_the_section_limit_loads_warm() {
    const FUNCTIONS: usize = 8_000;
    let dir = private_scratch("sections");
    let cache = dir.join("artifacts");
    std::fs::create_dir(&cache).expect("the cache directory");
    let config = dir.join("nvs.toml");
    std::fs::write(
        &config,
        format!("[opcache]\nfile_cache_dir = '{}'\n", cache.display()),
    )
    .expect("the configuration is written");
    let mut source = String::from("<?nvs\nclass Many {\n");
    for i in 0..FUNCTIONS {
        source.push_str(&format!(
            "    public static function f{i}(int $x): int {{ echo \"s{i}\"; return $x + {i}; }}\n"
        ));
    }
    source.push_str("}\n\nint $total = 0;\n");
    for i in 0..FUNCTIONS {
        source.push_str(&format!("$total = Many::f{i}($total);\n"));
    }
    source.push_str("echo \"\\n\", $total, \"\\n\";\n");
    let program = dir.join("main.nvs");
    std::fs::write(&program, source).expect("the program is written");

    let cold = counted_run(&config, &program);
    assert!(
        cold.contains(" reused=0"),
        "the first run compiles the program: {cold}"
    );
    assert_eq!(units(&cache).len(), 1, "the first run stored the program");

    let warm = counted_run(&config, &program);
    assert!(
        warm.contains(" functions=0 "),
        "the second run loads the program and compiles no function: {warm}"
    );
    assert!(
        !warm.contains(" reused=0"),
        "the second run reuses the stored functions: {warm}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The attack under `tests/hostile/tools/cli/nvs-cache/`: each line its program prints is a file or
/// a folder that looks like a cache entry. Running the program stores its own entry, and the test
/// creates every forged path beside it. `nvs cache clear` exits `0`, deletes the real entry and the
/// forged one in a subfolder, counts the folder as skipped, and leaves every other path in place.
// covers: tools:cli/nvs-cache
#[test]
fn cache_clear_deletes_only_entries_from_a_folder_with_forged_ones() {
    let program = nvs_repo::path("tests")
        .join("hostile")
        .join("tools")
        .join("cli")
        .join("nvs-cache")
        .join("01-a-cache-folder-with-forged-entries.nvs");
    let dir = private_scratch("forged");
    let cache = dir.join("artifacts");
    std::fs::create_dir(&cache).expect("the cache directory");
    let config = dir.join("nvs.toml");
    std::fs::write(
        &config,
        format!("[opcache]\nfile_cache_dir = '{}'\n", cache.display()),
    )
    .expect("the configuration is written");

    let (printed, _) = run(&config, &program);
    let stored = artifacts(&cache);
    assert_eq!(units(&cache).len(), 1, "the run stored its program");

    let mut kept = Vec::new();
    let mut forged = Vec::new();
    for line in printed.lines() {
        let (kind, relative) = line.split_once(' ').expect("`<kind> <path>`");
        let path = cache.join(relative);
        std::fs::create_dir_all(path.parent().expect("a path inside the cache"))
            .expect("the folder of a forged path");
        match kind {
            "dir" => std::fs::create_dir(&path).expect("a forged folder"),
            "file" | "entry" => std::fs::write(&path, b"NVSC").expect("a forged file"),
            other => panic!("unknown kind `{other}` in `{line}`"),
        }
        if kind == "entry" {
            forged.push(path);
        } else {
            kept.push(path);
        }
    }
    assert_eq!(kept.len(), 6, "the program printed every step: {printed}");

    let data = nvs_repo::scratch_private("nvsdata");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("--config")
        .arg(&config)
        .args(["cache", "clear", "--json"])
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "`nvs cache clear` succeeds: {stderr}");
    let document: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("one JSON document");
    assert_eq!(document["removed"], stored.len() + 1, "{document}");
    assert_eq!(document["skipped"], 1, "the folder named like an entry");
    assert!(
        stored.iter().chain(&forged).all(|path| !path.exists()),
        "every entry in a subfolder is deleted"
    );
    assert!(
        kept.iter().all(|path| path.exists()),
        "every path that is not an entry is kept"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// One function's body in [`SUMS`], which a test edits without moving a line.
const F2: &str = "return $x + 2;";

/// A program of four functions in one file. It prints `10`.
const SUMS: &str = "<?nvs
class Sums {
    public static function f0(int $x): int { return $x + 0; }
    public static function f1(int $x): int { return $x + 1; }
    public static function f2(int $x): int { return $x + 2; }
    public static function f3(int $x): int { return $x + 3; }
}
echo Sums::f0(1) + Sums::f1(1) + Sums::f2(1) + Sums::f3(1), \"\\n\";
";

/// A scratch folder named `name` with an `nvs.toml` that caches into its
/// `artifacts` folder, and [`SUMS`] as `main.nvs`: `(dir, config, cache,
/// program)`.
fn sums(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let dir = private_scratch(name);
    let cache = dir.join("artifacts");
    std::fs::create_dir(&cache).expect("the cache directory");
    let config = dir.join("nvs.toml");
    std::fs::write(
        &config,
        format!("[opcache]\nfile_cache_dir = '{}'\n", cache.display()),
    )
    .expect("the configuration is written");
    let program = dir.join("main.nvs");
    std::fs::write(&program, SUMS).expect("the program is written");
    (dir, config, cache, program)
}

/// What `nvs run --count` printed and its `compile:` line's `functions=` and
/// `reused=`: `(stdout, compiled, reused)`.
fn counted(config: &Path, program: &Path) -> (String, usize, usize) {
    let data = nvs_repo::scratch_private("nvsdata");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("--config")
        .arg(config)
        .args(["run", "--count"])
        .arg(program)
        .env_remove("NOVIS_NO_FILE_CACHE")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "`nvs run --count` succeeds: {stderr}");
    let line = stderr
        .lines()
        .find(|line| line.starts_with("compile: "))
        .unwrap_or_else(|| panic!("`--count` prints a `compile:` line: {stderr}"));
    let field = |name: &str| -> usize {
        line.split_whitespace()
            .find_map(|part| part.strip_prefix(name))
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| panic!("the `compile:` line has `{name}`: {line}"))
    };
    let stdout = String::from_utf8(out.stdout).expect("the output is UTF-8");
    (stdout, field("functions="), field("reused="))
}

/// A second run of an unchanged program compiles no function and places every
/// function the first run compiled.
// covers: tools:cli/the-compile-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn an_unchanged_program_compiles_no_function() {
    let (dir, config, _, program) = sums("unchanged");
    let (cold, compiled, reused) = counted(&config, &program);
    assert_eq!(cold, "10\n");
    assert!(compiled > 0, "the first run compiles the program");
    assert_eq!(reused, 0, "the first run finds nothing to reuse");

    let (warm, again, placed) = counted(&config, &program);
    assert_eq!(
        warm, cold,
        "the loaded program prints what the compiled one did"
    );
    assert_eq!(again, 0, "the second run compiles no function");
    assert_eq!(placed, compiled, "the second run places every function");

    let _ = std::fs::remove_dir_all(&dir);
}

/// An edit inside one function's body, on the same line, compiles that
/// function and reuses every other one. The source file gets a new entry,
/// and the old entry stays for the list that still names it.
// covers: tools:cli/the-compile-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn a_body_edit_compiles_one_function() {
    let (dir, config, cache, program) = sums("body-edit");
    let (_, compiled, _) = counted(&config, &program);
    // The functions the compiler adds without a statement of their own have
    // an entry beside the file's.
    let stored = entries(&cache).len();

    std::fs::write(&program, SUMS.replace(F2, "return $x + 7;")).expect("the edit is written");
    let (edited, again, reused) = counted(&config, &program);
    assert_eq!(edited, "15\n", "what runs is the edited program");
    assert_eq!(again, 1, "the edit compiles the one function it changed");
    assert_eq!(reused, compiled - 1, "every other function is reused");
    assert_eq!(
        entries(&cache).len(),
        stored + 1,
        "the edited file has a new entry"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A cold compile with a cache compiles as many functions as a run without
/// one. The code that runs is the code that is stored, so no function is
/// compiled a second time.
// covers: tools:cli/the-compile-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn a_cold_compile_generates_each_function_once() {
    let (dir, config, _, program) = sums("once");
    let uncached = dir.join("uncached.toml");
    std::fs::write(&uncached, "[opcache]\nfile_cache = false\n")
        .expect("the configuration is written");
    let (_, without, _) = counted(&uncached, &program);
    let (out, with, reused) = counted(&config, &program);
    assert_eq!(out, "10\n");
    assert_eq!(reused, 0);
    assert_eq!(
        with, without,
        "a cold compile that stores the program compiles each function once"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A source file's entry with one byte changed fails its checksum. The next
/// run deletes it, compiles that file's functions again, prints the same
/// output and stores the entry again.
// covers: tools:cli/the-compile-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn a_corrupt_source_file_entry_is_a_miss() {
    let (dir, config, cache, program) = sums("corrupt-entry");
    let (cold, compiled, _) = counted(&config, &program);
    let entry = entries(&cache).pop().expect("the run stored an entry");
    let mut bytes = std::fs::read(&entry).expect("the entry is readable");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    std::fs::write(&entry, bytes).expect("the entry is changed");

    let (again, recompiled, _) = counted(&config, &program);
    assert_eq!(again, cold, "the run prints what it printed before");
    assert!(
        recompiled > 0 && recompiled <= compiled,
        "the entry's functions are compiled again: {recompiled} of {compiled}"
    );
    let (_, none, _) = counted(&config, &program);
    assert_eq!(none, 0, "the entry was stored again");

    let _ = std::fs::remove_dir_all(&dir);
}

/// `nvs cache gc --json` with `config`, as the number of artifacts it removed.
fn gc(config: &Path) -> u64 {
    let data = nvs_repo::scratch_private("nvsdata");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("--config")
        .arg(config)
        .args(["cache", "gc", "--json"])
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "`nvs cache gc` succeeds: {stderr}");
    let document: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("one JSON document");
    document["removed"]
        .as_u64()
        .expect("a count of removed artifacts")
}

/// `nvs cache gc` keeps an entry a program list names, and removes an entry
/// once no list names it, under any size limit.
// covers: tools:cli/nvs-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn eviction_removes_entries_no_program_list_names() {
    let (dir, config, cache, program) = sums("unnamed");
    counted(&config, &program);
    let stored = entries(&cache).len();
    assert!(stored > 0, "the run stored its entries");
    assert_eq!(gc(&config), 0, "a named entry is kept");
    assert_eq!(entries(&cache).len(), stored);

    for list in units(&cache) {
        std::fs::remove_file(list).expect("the list is deleted");
    }
    assert_eq!(
        gc(&config),
        u64::try_from(stored).expect("a small count"),
        "every entry no list names is removed"
    );
    assert!(entries(&cache).is_empty(), "no entry is left");

    let (out, _, _) = counted(&config, &program);
    assert_eq!(out, "10\n", "the program compiles again");

    let _ = std::fs::remove_dir_all(&dir);
}

/// With neither `[io] temp_root` nor `[opcache] file_cache_dir` written, a temporary directory is
/// under `tmp` of the data folder and the compiled program is under its `cache`.
#[test]
fn a_temporary_directory_and_the_cache_are_in_the_data_folder_by_default() {
    let dir = private_scratch("default-folders");
    let data = dir.join("data");
    let program = dir.join("main.nvs");
    std::fs::write(
        &program,
        "<?nvs\necho Core\\IO::createTemporaryDirectory();\n",
    )
    .expect("the program");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&data)
        .arg("--no-init")
        .arg("run")
        .arg(&program)
        .env_remove("NOVIS_NO_FILE_CACHE")
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stdout = String::from_utf8_lossy(&out.stdout).replace('\\', "/");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "`nvs run` succeeds: {stderr}");
    assert!(
        stdout.contains("compile-cache-default-folders/data/tmp/"),
        "{stdout}"
    );
    assert!(
        !artifacts(&data.join("cache")).is_empty(),
        "no artifact is in the data folder's `cache`: {stderr}"
    );
}
