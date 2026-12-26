//! The compile cache's hygiene, driven through the built binary on a store in a
//! scratch folder: `nvs cache gc` and `nvs cache clear` delete a temporary file a
//! stopped writer left, a read entry keeps its place in eviction's order, an entry
//! past the cap is a miss before it is read, and a compile rolls for eviction after
//! its last write. Each test sets a file's time with the standard library and waits
//! on nothing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

/// A fresh directory under this test binary's scratch space, writable by this
/// account alone: `[opcache] file_cache_dir` is not used when it, or the
/// directory holding it, is writable by others.
fn private_scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cache-store-{name}"));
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

/// A scratch folder named `name` with an `artifacts` cache folder and an
/// `nvs.toml` that caches into it, with `extra` added under `[opcache]`:
/// `(dir, config, cache)`.
fn store(name: &str, extra: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = private_scratch(name);
    let cache = dir.join("artifacts");
    std::fs::create_dir(&cache).expect("the cache directory");
    let config = dir.join("nvs.toml");
    write_config(&config, &cache, extra);
    (dir, config, cache)
}

/// Writes `config` to cache into `cache`, with `extra` under `[opcache]`.
fn write_config(config: &Path, cache: &Path, extra: &str) {
    std::fs::write(
        config,
        format!("[opcache]\nfile_cache_dir = '{}'\n{extra}", cache.display()),
    )
    .expect("the configuration is written");
}

/// `nvs --config <config>` with `args`, asserting that it succeeds: its stdout.
fn nvs(config: &Path, args: &[&str], program: Option<&Path>) -> String {
    let data = nvs_repo::scratch_private("nvsdata");
    let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
    command
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("--config")
        .arg(config)
        .args(args)
        // A recorded run of this test binary sets the switch, and these cases are
        // about what happens without it.
        .env_remove("NOVIS_NO_FILE_CACHE");
    if let Some(program) = program {
        command.arg(program);
    }
    let out = command
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "`nvs {args:?}` succeeds: {stderr}");
    String::from_utf8(out.stdout).expect("the output is UTF-8")
}

/// `nvs cache <command> --json`'s `removed` count.
fn sweep(config: &Path, command: &str) -> u64 {
    let out = nvs(config, &["cache", command, "--json"], None);
    let document: serde_json::Value = serde_json::from_str(&out).expect("one JSON document");
    document["removed"]
        .as_u64()
        .expect("a count of removed files")
}

/// What `nvs run --count` printed and its `compile:` line's `functions=`.
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn counted(config: &Path, program: &Path) -> (String, usize) {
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
    let compiled = line
        .split_whitespace()
        .find_map(|part| part.strip_prefix("functions="))
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("the `compile:` line has `functions=`: {line}"));
    let stdout = String::from_utf8(out.stdout).expect("the output is UTF-8");
    (stdout, compiled)
}

/// Every published `*.nvsc` file under `cache`, sorted.
fn artifacts(cache: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(shards) = std::fs::read_dir(cache) else {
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

/// The header every artifact opens with, before its payload's magic.
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
const HEADER_LEN: usize = 4 + 2 + 32 + 8 + 32;

/// The magic the payload at `path` opens with: `NVSE` for a source file's
/// entry, `NVSL` for a program list.
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn magic(path: &Path) -> [u8; 4] {
    let bytes = std::fs::read(path).expect("a readable artifact");
    bytes
        .get(HEADER_LEN..HEADER_LEN + 4)
        .and_then(|magic| magic.try_into().ok())
        .unwrap_or_default()
}

/// Sets the modification time of `path` to `age` ago.
fn age(path: &Path, age: Duration) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now() - age))
        .expect("the test sets the file's time");
}

/// How long ago `path` was last modified.
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn modified_ago(path: &Path) -> Duration {
    let modified = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .expect("the file has a time");
    SystemTime::now()
        .duration_since(modified)
        .unwrap_or_default()
}

/// The length of every file in `files`, summed.
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn size(files: &[PathBuf]) -> u64 {
    files
        .iter()
        .map(|path| std::fs::metadata(path).expect("an artifact").len())
        .sum()
}

const HOUR: Duration = Duration::from_secs(60 * 60);
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// A program of four functions in one file. It prints `10`.
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
const SUMS: &str = "<?nvs
class Sums {
    public static function f0(int $x): int { return $x + 0; }
    public static function f1(int $x): int { return $x + 1; }
    public static function f2(int $x): int { return $x + 2; }
    public static function f3(int $x): int { return $x + 3; }
}
echo Sums::f0(1) + Sums::f1(1) + Sums::f2(1) + Sums::f3(1), \"\\n\";
";

/// [`SUMS`] as `<dir>/<folder>/main.nvs`.
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn program(dir: &Path, folder: &str) -> PathBuf {
    let folder = dir.join(folder);
    std::fs::create_dir(&folder).expect("the program's folder");
    let program = folder.join("main.nvs");
    std::fs::write(&program, SUMS).expect("the program is written");
    program
}

/// A writer that stops between its write and its rename leaves a `.tmp-` file.
/// `nvs cache gc` and `nvs cache clear` delete one older than an hour, and keep a
/// younger one, which a compile may still be writing.
// covers: tools:cli/nvs-cache
#[test]
fn a_temporary_file_older_than_an_hour_is_deleted() {
    let (dir, config, cache) = store("temps", "");
    let shard = cache.join("ab");
    std::fs::create_dir(&shard).expect("a shard");
    let old = shard.join(".tmp-0123456789abcdef0123456789abcdef");
    let young = shard.join(".tmp-fedcba9876543210fedcba9876543210");

    for command in ["gc", "clear"] {
        std::fs::write(&old, b"half a write").expect("the old temporary file");
        std::fs::write(&young, b"a write in progress").expect("the young one");
        age(&old, 2 * HOUR);
        age(&young, HOUR / 2);

        assert_eq!(sweep(&config, command), 1, "`{command}` removes one file");
        assert!(!old.exists(), "`{command}` deletes the old temporary file");
        assert!(young.exists(), "`{command}` keeps the young one");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// Eviction deletes the oldest modification time first, and a run that reads an
/// entry moves its time to now when it is older than a day. A program written
/// three days ago and read today keeps its entries, and the one written two days
/// ago and never read since goes first.
// covers: tools:cli/nvs-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn a_loaded_entry_is_not_the_first_evicted() {
    // No run walks: only the `gc` below evicts.
    let (dir, config, cache) = store("loaded", "file_cache_gc_probability = 0\n");
    let read = program(&dir, "aaaa");
    let unread = program(&dir, "bbbb");

    nvs(&config, &["run"], Some(&read));
    let read_files = artifacts(&cache);
    nvs(&config, &["run"], Some(&unread));
    let unread_files: Vec<PathBuf> = artifacts(&cache)
        .into_iter()
        .filter(|path| !read_files.contains(path))
        .collect();
    assert!(!unread_files.is_empty(), "the second program stored files");
    for path in &read_files {
        age(path, 3 * DAY);
    }
    for path in &unread_files {
        age(path, 2 * DAY);
    }

    let (out, compiled) = counted(&config, &read);
    assert_eq!(out, "10\n");
    assert_eq!(compiled, 0, "the run loads the stored program");
    let loaded: Vec<PathBuf> = read_files
        .iter()
        .filter(|path| modified_ago(path) < DAY)
        .cloned()
        .collect();
    assert!(
        loaded.iter().any(|path| &magic(path) == b"NVSL")
            && loaded.iter().any(|path| &magic(path) == b"NVSE"),
        "the run moved the time of the list and the entries it read: {loaded:?}"
    );

    // A cap whose floor holds every file the run read, and not both programs.
    let kept: Vec<PathBuf> = artifacts(&cache)
        .into_iter()
        .filter(|path| !unread_files.contains(path))
        .collect();
    let kept_size = size(&kept);
    let cap_kib = (kept_size + 1024) * 100 / 80 / 1024 + 1;
    assert!(
        cap_kib * 1024 < kept_size + size(&unread_files),
        "both programs together are over the cap"
    );
    write_config(
        &config,
        &cache,
        &format!("file_cache_gc_probability = 0\nfile_cache_max_size = \"{cap_kib}K\"\n"),
    );
    assert!(sweep(&config, "gc") > 0, "the store was over its cap");
    assert!(
        loaded.iter().all(|path| path.exists()),
        "every file the run read stays"
    );
    assert!(
        unread_files.iter().any(|path| !path.exists()),
        "the program nobody read loses files first"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// An entry larger than `opcache.file_cache_max_size` is a miss, and nothing of it
/// is read. A read would find its length does not match its header and delete it,
/// so the file is still there afterwards, as long as it was.
// covers: tools:cli/the-compile-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn an_entry_past_the_cap_is_a_miss_before_it_is_read() {
    let (dir, config, cache) = store(
        "past-cap",
        "file_cache_gc_probability = 0\nfile_cache_max_size = \"1M\"\n",
    );
    let program = program(&dir, "main");
    nvs(&config, &["run"], Some(&program));
    let list = artifacts(&cache)
        .into_iter()
        .find(|path| &magic(path) == b"NVSL")
        .expect("the run stored its program list");
    let past = 2 * 1024 * 1024;
    std::fs::File::options()
        .write(true)
        .open(&list)
        .and_then(|file| file.set_len(past))
        .expect("the test makes the list larger than the cap");

    let (out, _) = counted(&config, &program);
    assert_eq!(out, "10\n", "the run compiles what it did not load");
    assert_eq!(
        std::fs::metadata(&list).map(|meta| meta.len()).ok(),
        Some(past),
        "the entry past the cap was not read, so it was not found corrupt"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `file_cache_gc_probability = 0` never walks. With a divisor of 1 any other
/// probability always does, so only the 0 keeps the old temporary file.
// covers: tools:cli/the-compile-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn a_gc_probability_of_zero_never_walks_the_store() {
    let (dir, config, cache) = store(
        "no-roll",
        "file_cache_gc_probability = 0\nfile_cache_gc_divisor = 1\n",
    );
    let shard = cache.join("ab");
    std::fs::create_dir(&shard).expect("a shard");
    let old = shard.join(".tmp-0123456789abcdef0123456789abcdef");
    std::fs::write(&old, b"half a write").expect("the old temporary file");
    age(&old, 2 * HOUR);

    let (out, compiled) = counted(&config, &program(&dir, "main"));
    assert_eq!(out, "10\n");
    assert!(compiled > 0, "the run compiles the program");
    assert!(old.exists(), "no walk ran");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A compile rolls for eviction once, after its last write. With a roll that
/// always walks, the walk deletes an old temporary file, so the compile rolled.
/// It deletes no entry, so the roll came after the program list that names them:
/// a walk between the entries and the list deletes every entry no list names.
// covers: tools:cli/the-compile-cache
#[test]
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]
fn one_compile_rolls_for_gc_once() {
    let (dir, config, cache) = store(
        "one-roll",
        "file_cache_gc_probability = 1\nfile_cache_gc_divisor = 1\n",
    );
    let shard = cache.join("ab");
    std::fs::create_dir(&shard).expect("a shard");
    let old = shard.join(".tmp-0123456789abcdef0123456789abcdef");
    std::fs::write(&old, b"half a write").expect("the old temporary file");
    age(&old, 2 * HOUR);

    let program = program(&dir, "main");
    let (out, compiled) = counted(&config, &program);
    assert_eq!(out, "10\n");
    assert!(compiled > 0, "the first run compiles the program");
    assert!(!old.exists(), "the compile rolled, and the walk ran");
    assert!(
        artifacts(&cache).iter().any(|path| &magic(path) == b"NVSE"),
        "the walk deleted no entry the compile wrote"
    );

    let (again, compiled) = counted(&config, &program);
    assert_eq!(again, out);
    assert_eq!(compiled, 0, "the second run loads every entry");

    let _ = std::fs::remove_dir_all(&dir);
}
