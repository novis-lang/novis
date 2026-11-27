//! `rule:core-classes/io-a-listing-shows-what-the-program-may-read`'s claims, as tests: a listing is
//! in byte order on every platform, a server listing leaves out what its grant does not cover, a
//! written grant of the app folder lists dot names, a walk never enters a folder it may not read, and
//! a start folder the program may not read still throws.
//!
//! `rule:core-classes/path-matches-is-one-pattern-syntax`'s claims follow: where a pattern is
//! compared, what each wildcard matches, that the comparison is exact, that a bad pattern throws
//! naming its position, and that a hostile pattern's work is bounded by the pattern times the
//! path. Those cases touch no disk.
//!
//! Each case builds a tree in a scratch folder of its own and a context the way
//! `tests/capability.rs` builds one. A server case marks the context's run as server work and sets
//! its app folder, which is what the default grant reads.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nvs_config::resolve::{Disk, Files};
use nvs_config::tree::{CapFs, Capabilities, Setting};

/// The canonical spelling of `path`, as a grant root is written.
fn canonical(path: &Path) -> PathBuf {
    Disk.canonical(path).expect("the scratch folder exists")
}

/// A CLI context granting `fs.read` under `root` alone.
fn cli_reading(root: &Path) -> nvs_runtime::Ctx {
    let mut caps = Capabilities {
        fs: Some(CapFs {
            read: Some(Setting::List(vec![
                canonical(root).to_string_lossy().into_owned(),
            ])),
            write: Some(Setting::List(Vec::new())),
        }),
        ..Capabilities::default()
    };
    caps.canonicalize(&Disk);
    context(Some(caps))
}

/// A context whose configuration writes `caps`, or no `[capabilities]` at all for `None`.
fn context(caps: Option<Capabilities>) -> nvs_runtime::Ctx {
    let mut ctx = nvs_runtime::Ctx::buffered();
    ctx.set_config(Arc::new(nvs_config::Snapshot {
        config: nvs_config::tree::Config {
            capabilities: caps,
            ..nvs_config::tree::Config::default()
        },
        ..nvs_config::Snapshot::default()
    }));
    ctx
}

/// `ctx`, made server work whose app folder is `app`.
fn serving(mut ctx: nvs_runtime::Ctx, app: &Path) -> nvs_runtime::Ctx {
    let config = ctx.config_mut().expect("the config was just set");
    config.serve();
    config.set_folder(Arc::from(canonical(app).as_path()));
    ctx
}

/// An app folder with a source file, a sub-folder and the three names a server's default grant
/// keeps from requests: `.env`, `.git/` and `nvs.toml`.
fn app_folder(name: &str) -> nvs_repo::Scratch {
    let app = nvs_repo::scratch(name);
    std::fs::create_dir_all(app.join(".git").join("objects")).expect("a `.git` folder");
    std::fs::write(app.join(".git").join("HEAD"), b"ref\n").expect("a file inside `.git`");
    std::fs::create_dir_all(app.join("src")).expect("a source folder");
    std::fs::write(app.join("src").join("main.nvs"), b"").expect("a source file");
    std::fs::write(app.join(".env"), b"KEY=1\n").expect("a `.env` file");
    std::fs::write(app.join("nvs.toml"), b"").expect("an `nvs.toml` file");
    std::fs::write(app.join("index.nvs"), b"").expect("an entry file");
    app
}

/// Frees a value a member returned to the test.
fn release(value: nvs_runtime::Value) {
    #[expect(
        unsafe_code,
        reason = "the test owns the one reference the member returned"
    )]
    // SAFETY: `value` is the member's answer, and the test releases it once.
    unsafe {
        nvs_runtime::nvs_value_release(u64::from(value.tag_byte()), value.bits());
    }
}

/// What `Core\IO::list(path)` returned under `ctx`, in its order, or the message of its throw.
fn listed(ctx: &mut nvs_runtime::Ctx, path: &Path) -> Result<Vec<String>, String> {
    let argument = nvs_runtime::Value::text(&path.to_string_lossy());
    let answer = call(nvs_stdlib::io::nvs_core_io_list, ctx, argument)?;
    let names = {
        let array = answer.as_array().expect("`list` returns an array");
        (0..array.count())
            .map(|at| {
                let at = i64::try_from(at).expect("a listing fits an index");
                array
                    .get_index(at)
                    .and_then(|name| name.as_text().map(str::to_owned))
                    .expect("each entry is a string")
            })
            .collect()
    };
    release(answer);
    Ok(names)
}

/// `member(argument)` under `ctx`: its answer, or the message a throw left.
fn call(
    member: nvs_runtime::NvsFn,
    ctx: &mut nvs_runtime::Ctx,
    argument: nvs_runtime::Value,
) -> Result<nvs_runtime::Value, String> {
    let answer = nvs_runtime::call(member, ctx, &[argument]);
    release(argument);
    answer.map_err(|status| {
        assert_eq!(status, nvs_runtime::THROWN, "a refusal here is catchable");
        ctx.take_pending()
            .expect("a throw leaves its message on the context")
            .into_owned()
    })
}

/// The names come in the order of their UTF-8 bytes: a digit before an upper-case letter, that
/// before `_`, that before a lower-case letter, and a name that starts with a non-ASCII letter
/// last. The door and `list` give the same order.
// covers: Core\IO::list
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_listing_is_in_byte_order_on_every_platform() {
    let root = nvs_repo::scratch("file-scan-order");
    for name in ["a.txt", "\u{c4}.txt", "_x", "B.txt", "9", "10"] {
        std::fs::write(root.join(name), b"").expect("a file to list");
    }
    let expected = ["10", "9", "B.txt", "_x", "a.txt", "\u{c4}.txt"];
    let mut ctx = cli_reading(&root);
    let door: Vec<String> = nvs_runtime::capability::read_dir(&ctx, &root, "Core\\IO::list")
        .expect("a granted folder lists")
        .into_iter()
        .map(|entry| entry.name.to_string_lossy().into_owned())
        .collect();
    assert_eq!(door, expected, "the door sorts by the bytes of each name");
    assert_eq!(
        listed(&mut ctx, &root).expect("a granted folder lists"),
        expected,
        "`list` gives the door's order"
    );
}

/// Under the default grant of server work, the app folder lists its code and leaves out `.env`,
/// `.git` and `nvs.toml`, which the program may not read.
// covers: Core\IO::list
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_server_listing_leaves_out_dot_names_and_nvs_toml_under_the_default_grant() {
    let app = app_folder("file-scan-default");
    let mut ctx = serving(context(None), &app);
    assert_eq!(
        listed(&mut ctx, &app).expect("the app folder is readable by default"),
        ["index.nvs", "src"],
        "only the entries the default grant covers"
    );
}

/// A written `fs.read` grant of the app folder replaces the default whole, and lists every name in
/// it, the dot names and `nvs.toml` included.
// covers: Core\IO::list
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_written_grant_of_the_app_folder_lists_dot_names() {
    let app = app_folder("file-scan-written");
    let mut ctx = serving(cli_reading(&app), &app);
    assert_eq!(
        listed(&mut ctx, &app).expect("the written grant covers the app folder"),
        [".env", ".git", "index.nvs", "nvs.toml", "src"],
        "a written grant lists what it covers"
    );
}

/// A server walk of the app folder under the default grant does not list `.git` and never opens
/// it. Opening it would meet the door's refusal and throw.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_server_walk_of_the_app_folder_does_not_enter_dot_git() {
    let app = app_folder("file-scan-walk");
    let mut ctx = serving(context(None), &app);
    let argument = nvs_runtime::Value::text(&app.to_string_lossy());
    let walk = call(nvs_stdlib::io::nvs_core_io_walk, &mut ctx, argument)
        .expect("the walk reads only what the program may read, and does not throw");
    release(walk);
    // The same walk through the door, one folder at a time, so its folders can be named.
    let mut folders = vec![app.to_path_buf()];
    let mut seen = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in nvs_runtime::capability::read_dir(&ctx, &folder, "Core\\IO::walk")
            .expect("every folder the listing gave is readable")
        {
            let path = folder.join(&entry.name);
            seen.push(entry.name.to_string_lossy().into_owned());
            if entry.kind == nvs_runtime::capability::Kind::Dir {
                folders.push(path);
            }
        }
    }
    seen.sort();
    assert_eq!(seen, ["index.nvs", "main.nvs", "src"], "no `.git` entry");
}

/// A start folder the program may not read throws a `RuntimeError` naming `fs.read`, for `list`
/// and for `walk`: `.git` inside the app folder under the default grant, and a folder outside it.
// covers: Core\IO::list, Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_start_folder_the_program_may_not_read_still_throws() {
    let app = app_folder("file-scan-refused");
    let outside = nvs_repo::scratch("file-scan-outside");
    let mut ctx = serving(context(None), &app);
    for folder in [app.join(".git"), outside.to_path_buf()] {
        let listing = listed(&mut ctx, &folder).expect_err("the folder is not granted");
        assert!(listing.contains("fs.read"), "{listing}");
        let argument = nvs_runtime::Value::text(&folder.to_string_lossy());
        let walk = call(nvs_stdlib::io::nvs_core_io_walk, &mut ctx, argument)
            .expect_err("the walk's start folder is not granted");
        assert!(walk.contains("fs.read"), "{walk}");
    }
}

/// Whether `path` matches `pattern`, which must parse.
fn matched(pattern: &str, path: &str) -> bool {
    nvs_stdlib::path::pattern::Pattern::parse(pattern)
        .unwrap_or_else(|err| panic!("`{pattern}` parses: {err}"))
        .matches(path)
}

/// `Core\Path::matches(pattern, path)` through the member: its answer, or the message of its throw.
fn matches_member(pattern: &str, path: &str) -> Result<bool, String> {
    let mut ctx = nvs_runtime::Ctx::buffered();
    let arguments = [
        nvs_runtime::Value::text(pattern),
        nvs_runtime::Value::text(path),
    ];
    let answer = nvs_runtime::call(nvs_stdlib::path::nvs_core_path_matches, &mut ctx, &arguments);
    for argument in arguments {
        release(argument);
    }
    match answer {
        Ok(value) => Ok(value.as_bool().expect("`matches` returns a bool")),
        Err(status) => {
            assert_eq!(status, nvs_runtime::THROWN, "a bad pattern is catchable");
            Err(ctx
                .take_pending()
                .expect("a throw leaves its message on the context")
                .into_owned())
        }
    }
}

/// A pattern with no separator is compared with the name alone, at any depth.
// covers: Core\Path::matches
#[test]
fn a_pattern_without_a_separator_matches_the_name_at_any_depth() {
    for path in ["c.jpg", "a/c.jpg", "a/b/c.jpg", "/srv/photos/c.jpg"] {
        assert!(matched("*.jpg", path), "{path}");
    }
    assert!(
        !matched("*.jpg", "c.jpg/notes.txt"),
        "a folder's name is not the last part"
    );
    assert!(matched("node_modules", "app/node_modules"), "a folder's own path");
    assert!(!matched("*.jpg", ""), "the empty path has no name");
    assert_eq!(
        matches_member("*.jpg", "a/b/c.jpg"),
        Ok(true),
        "the member agrees"
    );
}

/// A pattern with a separator is compared from the first part, and a leading separator anchors a
/// one-part pattern.
// covers: Core\Path::matches
#[test]
fn a_pattern_with_a_separator_matches_from_the_start() {
    assert!(matched("src/*.nvs", "src/a.nvs"));
    assert!(!matched("src/*.nvs", "lib/src/a.nvs"), "not from a later part");
    assert!(!matched("src/*.nvs", "src/a/b.nvs"), "`*` is one part");
    assert!(matched("/build", "build"));
    assert!(
        !matched("/build", "a/build"),
        "a leading separator anchors the one part"
    );
    assert!(
        !matched("src/x", "src/x/a.nvs"),
        "a whole pattern matches the whole path"
    );
}

/// A root, a drive or a network share at the start of the path is not compared.
// covers: Core\Path::matches
#[test]
fn a_root_or_drive_never_takes_part_in_a_match() {
    for path in [
        "build/x",
        "/build/x",
        "C:\\build\\x",
        "\\\\server\\share\\build\\x",
    ] {
        assert!(matched("build/*", path), "{path}");
    }
    assert!(!matched("C:/*", "C:/x"), "a drive in a pattern is only text");
}

/// `**` as a whole part matches zero or more parts, at the start, in the middle and at the end.
// covers: Core\Path::matches
#[test]
fn double_star_matches_zero_or_more_folders() {
    for path in ["a.nvs", "x/a.nvs", "x/y/z/a.nvs"] {
        assert!(matched("**/a.nvs", path), "{path}");
    }
    for path in ["src/t.nvs", "src/a/t.nvs", "src/a/b/t.nvs"] {
        assert!(matched("src/**/t.nvs", path), "{path}");
    }
    assert!(!matched("src/**/t.nvs", "lib/t.nvs"));
    assert!(matched("src/**", "src"), "zero parts after `src`");
    assert!(matched("src/**", "src/a/b"));
    assert!(matched("**", ""), "`**` alone matches every path");
    assert!(matched(
        "**/node_modules/**",
        "app/node_modules/pkg/index.js"
    ));
}

/// `*` matches any run inside one part, the empty run included, and `?` matches one grapheme.
/// Neither treats a leading `.` specially.
// covers: Core\Path::matches
#[test]
fn star_and_question_mark_stay_inside_one_part() {
    assert!(matched("*", ".env"), "a leading dot is an ordinary character");
    assert!(matched(".*", ".git"));
    assert!(matched("a*b", "ab"), "the empty run");
    assert!(matched("a*b", "a-x-b"));
    assert!(!matched("a*b", "a/b"), "`*` stops at a separator");
    assert!(matched("?.txt", "\u{e9}.txt"), "one code point");
    assert!(
        matched("?.txt", "e\u{301}.txt"),
        "one grapheme of two code points"
    );
    assert!(
        matched("?.txt", "\u{1f468}\u{200d}\u{1f469}.txt"),
        "one emoji sequence"
    );
    assert!(!matched("?.txt", "ab.txt"));
    assert!(!matched("a?b", "a/b"), "`?` never matches a separator");
}

/// `[…]`, `[a-z]`, `[!…]` and `{…}` match their sets, and a special character in brackets is
/// itself.
// covers: Core\Path::matches
#[test]
fn brackets_and_braces_match_their_sets() {
    assert!(matched("[abc].txt", "b.txt"));
    assert!(!matched("[abc].txt", "d.txt"));
    assert!(matched("img[0-9].png", "img7.png"));
    assert!(!matched("img[0-9].png", "imgx.png"));
    assert!(matched("[!0-9]*", "a1"));
    assert!(!matched("[!0-9]*", "1a"));
    assert!(matched("[a-]", "-"), "a `-` at the end is itself");
    assert!(matched("*.{jpg,png}", "a.png"));
    assert!(!matched("*.{jpg,png}", "a.gif"));
    assert!(matched("a{,b}c", "ac"), "an empty alternative");
    assert!(matched("{*.jpg,raw?}", "raw1"), "wildcards inside braces");
    assert!(matched("{a,b}{c,d}", "bd"));
    for (pattern, name) in [("[*]", "*"), ("[?]", "?"), ("[[]", "["), ("[{]", "{")] {
        assert!(matched(pattern, name), "{pattern}");
        assert!(!matched(pattern, "x"), "{pattern} is only its character");
    }
}

/// The comparison is exact: upper and lower case differ, and no Unicode normalization is done.
// covers: Core\Path::matches
#[test]
fn matching_is_exact_and_case_sensitive_on_every_platform() {
    assert!(!matched("*.jpg", "A.JPG"));
    assert!(matched("*.{jpg,JPG}", "A.JPG"));
    assert!(!matched("[a-z]", "A"));
    assert!(
        !matched("caf\u{e9}", "cafe\u{301}"),
        "the composed and decomposed forms differ"
    );
    assert!(matched("caf\u{e9}", "caf\u{e9}"));
}

/// `/` and `\` both split the pattern and the path, and a repeated or trailing separator is
/// nothing.
// covers: Core\Path::matches
#[test]
fn both_separators_split_a_path_and_a_pattern() {
    for pattern in ["src/*.nvs", "src\\*.nvs", "src//*.nvs"] {
        for path in ["src/a.nvs", "src\\a.nvs", "src//a.nvs/"] {
            assert!(matched(pattern, path), "{pattern} against {path}");
        }
    }
    assert!(matched("\\build", "build"), "a leading `\\` anchors too");
    assert!(!matched("\\build", "a\\build"));
}

/// A pattern that does not parse throws, and the message names the position of the problem.
// covers: Core\Path::matches
#[test]
fn a_bad_pattern_throws_naming_its_position() {
    for (pattern, position, words) in [
        ("ab[cd", "character 3", "no closing `]`"),
        ("a{b,c", "character 2", "no closing `}`"),
        ("a**", "character 2", "whole part"),
        ("x/**b", "character 3", "whole part"),
        ("{a,{b}}", "character 4", "do not nest"),
        ("{a,b/c}", "character 5", "inside braces"),
        ("[a/]", "character 3", "inside brackets"),
        ("[]", "character 1", "empty"),
        ("[z-a]", "character 2", "ends before it starts"),
    ] {
        let message = matches_member(pattern, "a").expect_err(pattern);
        assert!(message.contains(position), "{pattern}: {message}");
        assert!(message.contains(words), "{pattern}: {message}");
        assert!(message.contains("Core\\Path::matches"), "{message}");
    }
    for pattern in ["", "//"] {
        assert!(
            matches_member(pattern, "a").is_err(),
            "`{pattern}` has no parts"
        );
    }
}

/// A pattern that makes a backtracking matcher take exponential time takes steps bounded by the
/// pattern's length times the path's: doubling both at most quadruples the steps, within rounding.
// covers: Core\Path::matches
#[test]
fn a_hostile_pattern_takes_steps_bounded_by_pattern_times_path() {
    let bounded = |pattern: &str, path: &str| {
        let parsed = nvs_stdlib::path::pattern::Pattern::parse(pattern).expect("it parses");
        let (hit, steps) = parsed.matches_counting(path);
        assert!(!hit, "the path does not match");
        let bound = 16 * (pattern.len() + 1) * (path.len() + 1);
        assert!(steps <= bound, "{steps} steps over {bound}");
        steps
    };
    let name = |stars: usize, length: usize| {
        bounded(
            &format!("{}b", "*a".repeat(stars)),
            &format!("{}{}", "a/".repeat(length), "a".repeat(length)),
        )
    };
    let small = name(20, 200);
    let large = name(40, 400);
    assert!(large <= small * 9 / 2, "{small} grew to {large}");
    // The anchored form compares each pair of parts once.
    let parts = |count: usize, length: usize| {
        bounded(
            &format!("{}x", "**/a*/".repeat(count)),
            &"a/".repeat(length),
        )
    };
    let small = parts(15, 150);
    let large = parts(30, 300);
    assert!(large <= small * 9 / 2, "{small} grew to {large}");
}
