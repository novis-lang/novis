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
//! `rule:core-classes/io-walk-reads-while-the-loop-runs`'s claims close it: a walk is depth-first
//! in name order, an entry knows its paths, name and kind, a link is never entered, a folder is
//! read at the step after the one that gave it, a missing start throws at the call and a failing
//! folder inside the loop, a second loop goes on where the first stopped, and a tree larger than
//! the memory limit walks under it. Those cases drive the walk's `advance()` and `current()` as a
//! `foreach` does. Its `skip` cases follow: a matching entry is left out, a matching folder is
//! never opened, and a bad pattern throws at the call.
//!
//! `rule:core-classes/io-lines-reads-while-the-loop-runs`'s claims end it: `lines` opens its file
//! at the call, reads it while the loop runs, closes it at the end and after a `break`, reads a file
//! larger than the memory limit under it, and throws at the line that is not UTF-8.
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
    let answer = call(nvs_stdlib::io::nvs_core_io_list::HELPER, ctx, argument)?;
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
    member: nvs_runtime::Helper,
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
    let walked = walk(&mut ctx, &app).expect("the start folder is readable by default");
    assert_eq!(
        rest(&mut ctx, walked)
            .expect("the walk reads only what the program may read, and does not throw"),
        ["index.nvs", "src", "src/main.nvs"],
        "no `.git` entry"
    );
    release(walked);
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
        let refused = walk(&mut ctx, &folder).expect_err("the walk's start folder is not granted");
        assert!(refused.contains("fs.read"), "{refused}");
    }
}

/// Whether `path` matches `pattern`, which must parse.
fn matched(pattern: &str, path: &str) -> bool {
    nvs_stdlib::path::pattern::Pattern::parse(pattern)
        .unwrap_or_else(|err| panic!("`{pattern}` parses: {err}"))
        .matches_counting(path)
        .0
}

/// `Core\Path::matches(pattern, path)` through the member: its answer, or the message of its throw.
fn matches_member(pattern: &str, path: &str) -> Result<bool, String> {
    let mut ctx = nvs_runtime::Ctx::buffered();
    let arguments = [
        nvs_runtime::Value::text(pattern),
        nvs_runtime::Value::text(path),
    ];
    let answer = nvs_runtime::call(
        nvs_stdlib::path::nvs_core_path_matches::HELPER,
        &mut ctx,
        &arguments,
    );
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
    assert!(
        matched("node_modules", "app/node_modules"),
        "a folder's own path"
    );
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
    assert!(
        !matched("src/*.nvs", "lib/src/a.nvs"),
        "not from a later part"
    );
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
    assert!(
        !matched("C:/*", "C:/x"),
        "a drive in a pattern is only text"
    );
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
    assert!(
        matched("*", ".env"),
        "a leading dot is an ordinary character"
    );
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

/// `Core\Path::matches` and a walk's `skip` stop inside one long match when the request's deadline
/// has passed, and an answer of a short match is not used after it either.
// covers: Core\Path::matches
#[test]
fn a_match_stops_at_an_expired_deadline() {
    let length = if cfg!(miri) { 64 } else { 4096 };
    let names = format!("{}b", "*a".repeat(length));
    let parts = format!("{}b", "**/a/".repeat(length));
    let sets = format!("{}b", "[a-z]*".repeat(length));
    let path = "a".repeat(length);
    let deep = "a/".repeat(length);
    for (pattern, path) in [
        (names.as_str(), path.as_str()),
        (parts.as_str(), deep.as_str()),
        (sets.as_str(), path.as_str()),
        ("a", "a"),
    ] {
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.expire_deadline();
        let arguments = [
            nvs_runtime::Value::text(pattern),
            nvs_runtime::Value::text(path),
        ];
        let status = nvs_runtime::call(
            nvs_stdlib::path::nvs_core_path_matches::HELPER,
            &mut ctx,
            &arguments,
        )
        .expect_err("the deadline has passed");
        assert_eq!(status, nvs_runtime::FATAL);
        for argument in arguments {
            release(argument);
        }
        // Past the deadline the match itself does at most one poll's work.
        let parsed = nvs_stdlib::path::pattern::Pattern::parse(pattern).expect("it parses");
        let mut deadline = nvs_runtime::DeadlineBatch::new(&ctx);
        if pattern.len() > 1 && !cfg!(miri) {
            assert!(!parsed.matches(path, &mut deadline));
            assert!(deadline.finish(&ctx, "Core\\Path::matches").is_err());
        }
    }
}

/// One entry a walk gave, read through its six members.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    /// `path()`, spelled with `/`.
    path: String,
    /// `relativePath()`, spelled with `/`.
    relative: String,
    /// `name()`.
    name: String,
    /// `isFile()`, `isDirectory()` and `isLink()`, in that order.
    kind: [bool; 3],
}

/// `Core\IO::walk(path)` under `ctx`: the walk value, or the message of the call's throw.
fn walk(ctx: &mut nvs_runtime::Ctx, path: &Path) -> Result<nvs_runtime::Value, String> {
    walk_with(ctx, path, &[])
}

/// `Core\IO::walk(path, { skip: skip })` under `ctx`: the walk value, or the message of the
/// call's throw.
fn walk_with(
    ctx: &mut nvs_runtime::Ctx,
    path: &Path,
    skip: &[&str],
) -> Result<nvs_runtime::Value, String> {
    let mut patterns = nvs_runtime::NvsArray::new();
    for pattern in skip {
        patterns.append(nvs_runtime::Value::text(pattern));
    }
    let arguments = [
        nvs_runtime::Value::text(&path.to_string_lossy()),
        nvs_runtime::Value::array(patterns),
    ];
    let answer = nvs_runtime::call(nvs_stdlib::io::nvs_core_io_walk::HELPER, ctx, &arguments);
    for argument in arguments {
        release(argument);
    }
    answer.map_err(|status| {
        assert_eq!(status, nvs_runtime::THROWN, "a refusal here is catchable");
        ctx.take_pending()
            .expect("a throw leaves its message on the context")
            .into_owned()
    })
}

/// `member(walk)` for one of the walk's iteration trio, which takes over the reference it is
/// handed, as a virtual call does. The test keeps its own.
fn trio(
    member: nvs_runtime::NvsFn,
    ctx: &mut nvs_runtime::Ctx,
    walk: nvs_runtime::Value,
) -> Result<nvs_runtime::Value, String> {
    #[expect(
        unsafe_code,
        reason = "the member takes over one reference, and the test keeps the one it has"
    )]
    // SAFETY: `walk` is live for the length of the call, because the test still holds its
    // reference. The new reference goes to the member.
    let handed = unsafe { nvs_runtime::OwnedValue::retained(walk) }.into_raw();
    #[expect(
        unsafe_code,
        reason = "each caller passes a member of a walk, which reads one slot"
    )]
    // SAFETY: the member reads the one slot, and takes the reference made for it above.
    let answer = unsafe { nvs_runtime::call_unchecked(member, ctx, &[handed]) };
    answer.map_err(|status| {
        assert_eq!(
            status,
            nvs_runtime::THROWN,
            "a failure here is catchable: {:?}",
            ctx.pending()
        );
        ctx.take_pending()
            .expect("a throw leaves its message on the context")
            .into_owned()
    })
}

/// One `advance()` and, when it gave an entry, `current()`: the entry, `None` at the end, or the
/// message of a throw.
fn next(
    ctx: &mut nvs_runtime::Ctx,
    walk: nvs_runtime::Value,
) -> Result<Option<nvs_runtime::Value>, String> {
    let more = trio(nvs_stdlib::io::nvs_core_io_walk_advance, ctx, walk)?;
    if more.as_bool() != Some(true) {
        return Ok(None);
    }
    trio(nvs_stdlib::io::nvs_core_io_walk_current, ctx, walk).map(Some)
}

/// The `string` an entry member returns.
fn entry_text(
    member: nvs_runtime::Helper,
    ctx: &mut nvs_runtime::Ctx,
    entry: nvs_runtime::Value,
) -> String {
    let answer = nvs_runtime::call(member, ctx, &[entry]).expect("an entry member never throws");
    let text = answer
        .as_text()
        .expect("the member returns a string")
        .replace('\\', "/");
    release(answer);
    text
}

/// The `bool` an entry member returns.
fn entry_bool(
    member: nvs_runtime::Helper,
    ctx: &mut nvs_runtime::Ctx,
    entry: nvs_runtime::Value,
) -> bool {
    let answer = nvs_runtime::call(member, ctx, &[entry]).expect("an entry member never throws");
    answer.as_bool().expect("the member returns a bool")
}

/// `entry` read through its six members, and released.
fn seen(ctx: &mut nvs_runtime::Ctx, entry: nvs_runtime::Value) -> Seen {
    use nvs_stdlib::io;
    let read = Seen {
        path: entry_text(io::nvs_core_io_entry_path::HELPER, ctx, entry),
        relative: entry_text(io::nvs_core_io_entry_relative_path::HELPER, ctx, entry),
        name: entry_text(io::nvs_core_io_entry_name::HELPER, ctx, entry),
        kind: [
            entry_bool(io::nvs_core_io_entry_is_file::HELPER, ctx, entry),
            entry_bool(io::nvs_core_io_entry_is_directory::HELPER, ctx, entry),
            entry_bool(io::nvs_core_io_entry_is_link::HELPER, ctx, entry),
        ],
    };
    release(entry);
    read
}

/// Every relative path the rest of `walk` gives, or the message of a throw inside the loop.
fn rest(ctx: &mut nvs_runtime::Ctx, walk: nvs_runtime::Value) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    while let Some(entry) = next(ctx, walk)? {
        out.push(seen(ctx, entry).relative);
    }
    Ok(out)
}

/// A CLI context granting `fs.read` everywhere, under a memory limit of `bytes`, or of the
/// default when `None`.
fn cli_everything(bytes: Option<usize>) -> nvs_runtime::Ctx {
    let mut ctx = context(None);
    if let Some(bytes) = bytes {
        ctx.set_memory_limit(bytes);
    }
    ctx
}

/// The walk gives an entry, then everything under it if it is a folder, then its next sibling.
/// The siblings of each folder come in the order of their bytes.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_walk_is_depth_first_in_name_order() {
    let root = nvs_repo::scratch("file-scan-depth");
    std::fs::create_dir_all(root.join("a").join("deep")).expect("a tree");
    std::fs::create_dir_all(root.join("B")).expect("a folder");
    std::fs::write(root.join("a").join("deep").join("x.txt"), b"").expect("a deep file");
    std::fs::write(root.join("a").join("1.txt"), b"").expect("a file");
    std::fs::write(root.join("B").join("b.txt"), b"").expect("a file");
    std::fs::write(root.join("z.txt"), b"").expect("a last file");
    let mut ctx = cli_reading(&root);
    let walked = walk(&mut ctx, &root).expect("a granted folder walks");
    assert_eq!(
        rest(&mut ctx, walked).expect("every folder reads"),
        [
            "B",
            "B/b.txt",
            "a",
            "a/1.txt",
            "a/deep",
            "a/deep/x.txt",
            "z.txt"
        ],
        "depth-first, each folder's names in byte order"
    );
    release(walked);
}

/// An entry's `path()` is the start folder as written joined to its `relativePath()`, its
/// `name()` is the last part, and its kind comes from the listing.
// covers: Core\IO\Entry::path, Core\IO\Entry::relativePath, Core\IO\Entry::name, Core\IO\Entry::isFile, Core\IO\Entry::isDirectory, Core\IO\Entry::isLink
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn an_entry_knows_its_paths_name_and_kind() {
    let root = nvs_repo::scratch("file-scan-entry");
    std::fs::create_dir_all(root.join("2024")).expect("a folder");
    std::fs::write(root.join("2024").join("a.jpg"), b"").expect("a photo");
    let mut ctx = cli_reading(&root);
    let walked = walk(&mut ctx, &root).expect("a granted folder walks");
    let start = root.to_string_lossy().replace('\\', "/");
    let folder = next(&mut ctx, walked)
        .expect("the folder reads")
        .expect("a first entry");
    assert_eq!(
        seen(&mut ctx, folder),
        Seen {
            path: format!("{start}/2024"),
            relative: "2024".to_owned(),
            name: "2024".to_owned(),
            kind: [false, true, false],
        }
    );
    let photo = next(&mut ctx, walked)
        .expect("the folder reads")
        .expect("a second entry");
    assert_eq!(
        seen(&mut ctx, photo),
        Seen {
            path: format!("{start}/2024/a.jpg"),
            relative: "2024/a.jpg".to_owned(),
            name: "a.jpg".to_owned(),
            kind: [true, false, false],
        }
    );
    assert!(
        matches!(next(&mut ctx, walked), Ok(None)),
        "two entries in all"
    );
    release(walked);
}

/// Makes `link` a symbolic link to the folder `target` on Unix, and a junction on Windows, which
/// needs no privilege.
fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("a symbolic link");
    #[cfg(windows)]
    {
        let made = nvs_repo::spawn("cmd", &[])
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .output()
            .expect("`mklink` runs");
        assert!(made.status.success(), "{made:?}");
    }
}

/// A link to a folder, a symbolic link on Unix and a junction on Windows, is an entry with
/// `isLink()`, neither a file nor a folder, and the walk never gives what is behind it.
// covers: Core\IO::walk, Core\IO\Entry::isLink
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_link_is_an_entry_with_is_link_and_is_never_entered() {
    let root = nvs_repo::scratch("file-scan-link");
    std::fs::create_dir_all(root.join("real")).expect("a folder");
    std::fs::write(root.join("real").join("inside.txt"), b"").expect("a file in it");
    link_folder(&root.join("real"), &root.join("view"));
    let mut ctx = cli_reading(&root);
    let walked = walk(&mut ctx, &root).expect("a granted folder walks");
    let mut entries = Vec::new();
    while let Some(entry) = next(&mut ctx, walked).expect("every folder reads") {
        let read = seen(&mut ctx, entry);
        entries.push((read.relative, read.kind));
    }
    assert_eq!(
        entries,
        [
            ("real".to_owned(), [false, true, false]),
            ("real/inside.txt".to_owned(), [true, false, false]),
            ("view".to_owned(), [false, false, true]),
        ],
        "the link is one entry, and nothing under it is given"
    );
    release(walked);
}

/// The walk reads a folder at the step after the one that gave it. So a folder that is gone
/// after its entry was given breaks nothing when the program stops there.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_break_reads_no_further_folder() {
    let root = nvs_repo::scratch("file-scan-break");
    std::fs::create_dir_all(root.join("a")).expect("a folder");
    std::fs::write(root.join("a").join("x.txt"), b"").expect("a file in it");
    let mut ctx = cli_reading(&root);
    let walked = walk(&mut ctx, &root).expect("a granted folder walks");
    let first = next(&mut ctx, walked)
        .expect("the start folder was read at the call")
        .expect("a first entry");
    assert_eq!(seen(&mut ctx, first).relative, "a");
    std::fs::remove_dir_all(root.join("a")).expect("the folder is removed");
    // The program stops here. Freeing the walk reads nothing and throws nothing.
    release(walked);
    assert_eq!(ctx.take_pending(), None, "nothing was thrown");
}

/// A start folder that is not there throws at the call, before any loop.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_missing_start_folder_throws_at_the_call() {
    let root = nvs_repo::scratch("file-scan-missing");
    let mut ctx = cli_reading(&root);
    let missing = walk(&mut ctx, &root.join("missing")).expect_err("nothing to walk");
    assert!(missing.contains("Core\\IO::walk"), "{missing}");
    let file = root.join("file.txt");
    std::fs::write(&file, b"").expect("a file");
    let not_a_folder = walk(&mut ctx, &file).expect_err("a file is not a folder");
    assert!(not_a_folder.contains("Core\\IO::walk"), "{not_a_folder}");
}

/// A folder that cannot be read when the walk reaches it throws at that step, inside the loop.
/// After the throw the walk gives nothing more.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_folder_that_fails_mid_walk_throws_inside_the_loop() {
    let root = nvs_repo::scratch("file-scan-fails");
    std::fs::create_dir_all(root.join("a")).expect("a folder");
    std::fs::write(root.join("b.txt"), b"").expect("a file after it");
    let mut ctx = cli_reading(&root);
    let walked = walk(&mut ctx, &root).expect("a granted folder walks");
    let first = next(&mut ctx, walked)
        .expect("the start folder was read at the call")
        .expect("a first entry");
    assert_eq!(seen(&mut ctx, first).relative, "a");
    std::fs::remove_dir_all(root.join("a")).expect("the folder is removed");
    let thrown = next(&mut ctx, walked).expect_err("the folder is gone when the walk reaches it");
    assert!(thrown.contains("Core\\IO::walk"), "{thrown}");
    assert!(
        matches!(next(&mut ctx, walked), Ok(None)),
        "a failed walk gives nothing more"
    );
    release(walked);
}

/// `iterate()` gives the walk itself, so a second loop goes on where the first stopped. After the
/// end, a loop gives nothing.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_second_loop_goes_on_where_the_first_stopped() {
    let root = nvs_repo::scratch("file-scan-twice");
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(root.join(name), b"").expect("a file");
    }
    let mut ctx = cli_reading(&root);
    let walked = walk(&mut ctx, &root).expect("a granted folder walks");
    let loop_over = |ctx: &mut nvs_runtime::Ctx| {
        let cursor = trio(nvs_stdlib::io::nvs_core_io_walk_iterate, ctx, walked)
            .expect("`iterate` never throws");
        assert_eq!(cursor.bits(), walked.bits(), "the walk is its own iterator");
        release(cursor);
    };
    loop_over(&mut ctx);
    let first = next(&mut ctx, walked)
        .expect("nothing to read")
        .expect("a first entry");
    assert_eq!(seen(&mut ctx, first).relative, "a.txt");
    // A `break`, and a second loop over the same value.
    loop_over(&mut ctx);
    assert_eq!(
        rest(&mut ctx, walked),
        Ok(vec!["b.txt".to_owned(), "c.txt".to_owned()])
    );
    loop_over(&mut ctx);
    assert_eq!(rest(&mut ctx, walked), Ok(Vec::new()), "the walk has ended");
    release(walked);
}

/// A tree whose relative paths alone are more than the request's memory limit walks to its end
/// under that limit, because the walk keeps only the listings on its current path.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_tree_larger_than_the_memory_limit_walks_under_it() {
    /// The request's memory limit.
    const LIMIT: usize = 256 * 1024;
    /// Folders, and files in each.
    const FOLDERS: usize = 32;
    const FILES: usize = 100;
    let root = nvs_repo::scratch("file-scan-large");
    let mut paths = 0usize;
    for folder in 0..FOLDERS {
        let folder = format!("{folder:03}-{}", "f".repeat(40));
        std::fs::create_dir_all(root.join(&folder)).expect("a folder");
        paths += folder.len();
        for file in 0..FILES {
            let file = format!("{file:03}-{}", "n".repeat(96));
            std::fs::write(root.join(&folder).join(&file), b"").expect("a file");
            paths += folder.len() + 1 + file.len();
        }
    }
    assert!(
        paths > LIMIT,
        "the relative paths, {paths} bytes, are more than the limit"
    );
    let mut ctx = cli_everything(Some(LIMIT));
    let walked = walk(&mut ctx, &root).expect("the start folder fits");
    let mut count = 0usize;
    while let Some(entry) = next(&mut ctx, walked).expect("each folder fits the limit") {
        release(entry);
        count += 1;
    }
    assert_eq!(count, FOLDERS * (FILES + 1), "every entry, to the end");
    release(walked);
}

/// A `skip` pattern leaves out the files it matches, by name at any depth or by a path from the
/// start folder, and the rest of the walk is unchanged.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn skip_leaves_out_a_matching_file() {
    let root = nvs_repo::scratch("file-scan-skip-file");
    std::fs::create_dir_all(root.join("photos")).expect("a folder");
    for file in [
        "a.jpg",
        "b.tmp",
        "photos/c.jpg",
        "photos/d.tmp",
        "photos/e.jpg",
    ] {
        std::fs::write(root.join(file), b"").expect("a file");
    }
    let mut ctx = cli_reading(&root);
    let walked = walk_with(&mut ctx, &root, &["*.tmp", "photos/e.jpg"]).expect("the start folder");
    assert_eq!(
        rest(&mut ctx, walked).expect("the walk ends"),
        ["a.jpg", "photos", "photos/c.jpg"]
    );
    release(walked);
}

/// A folder that matches a `skip` pattern is never opened. Its listing is larger than the
/// request's memory limit, so the walk without `skip` stops with the memory `FATAL` when it
/// reaches it, and the walk with `skip` reads to the end.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn skip_never_opens_a_matching_folder() {
    /// The request's memory limit.
    const LIMIT: usize = 256 * 1024;
    /// Files in the folder `skip` leaves out, each with a long name.
    const FILES: usize = 2500;
    let root = nvs_repo::scratch("file-scan-skip-folder");
    let modules = root.join("node_modules");
    std::fs::create_dir_all(&modules).expect("a folder");
    for file in 0..FILES {
        let file = format!("{file:04}-{}", "m".repeat(120));
        std::fs::write(modules.join(file), b"").expect("a file");
    }
    std::fs::write(root.join("index.nvs"), b"").expect("a file");

    const {
        assert!(
            FILES * 125 > LIMIT,
            "the folder's names are more than the limit"
        )
    };
    let mut ctx = cli_everything(Some(LIMIT));
    let whole = walk(&mut ctx, &root).expect("the start folder fits");
    let opened = loop {
        #[expect(
            unsafe_code,
            reason = "`advance` takes over one reference, and the test keeps the one it has"
        )]
        // SAFETY: `whole` is live for the length of the call, because the test still holds its
        // reference. The new reference goes to `advance`.
        let handed = unsafe { nvs_runtime::OwnedValue::retained(whole) }.into_raw();
        #[expect(unsafe_code, reason = "`advance` reads one slot")]
        // SAFETY: `advance` reads the one slot, and takes the reference made for it above.
        let stepped = unsafe {
            nvs_runtime::call_unchecked(
                nvs_stdlib::io::nvs_core_io_walk_advance,
                &mut ctx,
                &[handed],
            )
        };
        match stepped {
            Ok(more) if more.as_bool() == Some(true) => {}
            Ok(_) => break Ok(()),
            Err(status) => break Err(status),
        }
    };
    release(whole);
    assert_eq!(
        opened,
        Err(nvs_runtime::FATAL),
        "the folder's listing is larger than the limit, so reading it stops the request"
    );

    let mut ctx = cli_everything(Some(LIMIT));
    let skipped = walk_with(&mut ctx, &root, &["node_modules"]).expect("the start folder fits");
    assert_eq!(
        rest(&mut ctx, skipped).expect("the matching folder is never read"),
        ["index.nvs"]
    );
    release(skipped);
}

/// A `skip` pattern that does not parse throws at the call, with the position `matches` names,
/// and before the start folder is read.
// covers: Core\IO::walk
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_bad_skip_pattern_throws_at_the_call() {
    let root = nvs_repo::scratch("file-scan-skip-bad");
    let mut ctx = cli_reading(&root);
    let bad = walk_with(&mut ctx, &root, &["*.jpg", "[abc"]).expect_err("the pattern is bad");
    assert!(bad.contains("Core\\IO::walk"), "{bad}");
    assert!(bad.contains("character 1"), "{bad}");
    assert!(bad.contains("no closing `]`"), "{bad}");
    let missing =
        walk_with(&mut ctx, &root.join("missing"), &["a**b"]).expect_err("the pattern is bad");
    assert!(
        missing.contains("whole part"),
        "the pattern is judged first: {missing}"
    );
}

/// `Core\IO::lines(path)` under `ctx`: the lines value, or the message of the call's throw.
fn lines(ctx: &mut nvs_runtime::Ctx, path: &Path) -> Result<nvs_runtime::Value, String> {
    let arguments = [
        nvs_runtime::Value::int(0),
        nvs_runtime::Value::text(&path.to_string_lossy()),
        nvs_runtime::Value::int(0),
    ];
    let answer = nvs_runtime::call(nvs_stdlib::io::nvs_core_io_lines::HELPER, ctx, &arguments);
    release(arguments[1]);
    answer.map_err(|status| {
        assert_eq!(status, nvs_runtime::THROWN, "a refusal here is catchable");
        ctx.take_pending()
            .expect("a throw leaves its message on the context")
            .into_owned()
    })
}

/// One `advance()` of `lines` and, when it gave a line, `current()`: the line, `None` at the
/// end, or the message of a throw.
fn line(ctx: &mut nvs_runtime::Ctx, lines: nvs_runtime::Value) -> Result<Option<String>, String> {
    let more = trio(nvs_stdlib::io::nvs_core_io_lines_advance, ctx, lines)?;
    if more.as_bool() != Some(true) {
        return Ok(None);
    }
    let current = trio(nvs_stdlib::io::nvs_core_io_lines_current, ctx, lines)?;
    let text = current.as_text().expect("a line is a string").to_owned();
    release(current);
    Ok(Some(text))
}

/// Whether the file of `lines` is still open on `ctx`.
fn is_open(ctx: &mut nvs_runtime::Ctx, key: u64) -> bool {
    key != 0 && ctx.open_reader_mut(key).is_some()
}

/// `path`, with `text` added at its end.
fn append(path: &Path, text: &str) {
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .expect("the case appends to its file");
}

/// The call opens the file, so a missing file throws at the call and names the member. A file
/// that is there is open once the call returns, before any line is read.
// covers: Core\IO::lines
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn lines_opens_the_file_at_the_call_and_a_missing_file_throws_there() {
    let root = nvs_repo::scratch("file-scan-lines-open");
    let mut ctx = cli_reading(&root);
    let missing = lines(&mut ctx, &root.join("missing.txt")).expect_err("there is no file");
    assert!(missing.contains("Core\\IO::lines"), "{missing}");

    let path = root.join("notes.txt");
    std::fs::write(&path, b"one\n").expect("a file");
    let opened = lines(&mut ctx, &path).expect("the file is there");
    let key = nvs_stdlib::io::lines_reader_key(opened);
    assert!(is_open(&mut ctx, key), "the call opened the file");
    ctx.enter(|| release(opened));
}

/// Each step reads the file up to the next line ending. A line added to the file after the call,
/// and after the first step, is still given.
// covers: Core\IO::lines
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn lines_reads_the_file_while_the_loop_runs() {
    let root = nvs_repo::scratch("file-scan-lines-read");
    let path = root.join("log.txt");
    std::fs::write(&path, b"a\n").expect("a file");
    let mut ctx = cli_reading(&root);
    let read = lines(&mut ctx, &path).expect("the file is there");
    append(&path, "b\r");
    assert_eq!(line(&mut ctx, read), Ok(Some("a".to_owned())));
    // The `\r` ends the bytes read so far, so the step waits for the next read.
    append(&path, "\nc\n");
    assert_eq!(line(&mut ctx, read), Ok(Some("b".to_owned())));
    assert_eq!(line(&mut ctx, read), Ok(Some("c".to_owned())));
    assert_eq!(line(&mut ctx, read), Ok(None));
    ctx.enter(|| release(read));
}

/// The file closes at the end of the loop, and when the program lets go of the value after a
/// `break`. A second loop after the end gives nothing.
// covers: Core\IO::lines
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn lines_closes_the_file_when_the_loop_ends_or_breaks() {
    let root = nvs_repo::scratch("file-scan-lines-close");
    let path = root.join("list.txt");
    std::fs::write(&path, b"one\ntwo\nthree\n").expect("a file");
    let mut ctx = cli_reading(&root);

    let whole = lines(&mut ctx, &path).expect("the file is there");
    let key = nvs_stdlib::io::lines_reader_key(whole);
    let mut read = Vec::new();
    while let Some(text) = line(&mut ctx, whole).expect("each line is text") {
        read.push(text);
    }
    assert_eq!(read, ["one", "two", "three"]);
    assert!(
        !is_open(&mut ctx, key),
        "the end of the loop closed the file"
    );
    assert_eq!(
        line(&mut ctx, whole),
        Ok(None),
        "a second loop gives nothing"
    );
    ctx.enter(|| release(whole));

    let broken = lines(&mut ctx, &path).expect("the file is there");
    let key = nvs_stdlib::io::lines_reader_key(broken);
    assert_eq!(line(&mut ctx, broken), Ok(Some("one".to_owned())));
    assert!(is_open(&mut ctx, key), "the loop has not ended");
    ctx.enter(|| release(broken));
    assert!(
        !is_open(&mut ctx, key),
        "letting go of the value closed the file"
    );
}

/// A file larger than the request's memory limit reads to the end, one line at a time, because
/// only the buffer and the current line are held.
// covers: Core\IO::lines
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_file_larger_than_the_memory_limit_reads_line_by_line_under_it() {
    /// The request's memory limit.
    const LIMIT: usize = 256 * 1024;
    /// Lines in the file, each 100 bytes with its ending.
    const LINES: usize = 10_000;
    let root = nvs_repo::scratch("file-scan-lines-large");
    let path = root.join("big.txt");
    let row = format!("{}\n", "x".repeat(99));
    std::fs::write(&path, row.repeat(LINES)).expect("a file");
    assert!(
        LINES * row.len() > 2 * LIMIT,
        "the file is larger than the limit"
    );

    let mut ctx = cli_everything(Some(LIMIT));
    let read = lines(&mut ctx, &path).expect("the file is there");
    let mut count = 0usize;
    while let Some(text) = line(&mut ctx, read).expect("each line fits the limit") {
        assert_eq!(text.len(), 99);
        count += 1;
    }
    assert_eq!(count, LINES, "every line, to the end");
    ctx.enter(|| release(read));
}

/// The lines before a byte that is not UTF-8 are given. The step that reaches it throws, and
/// the message names the byte where that line starts to be wrong. The file is closed after it.
// covers: Core\IO::lines
#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn a_line_that_is_not_utf8_throws_at_that_line() {
    let root = nvs_repo::scratch("file-scan-lines-bad");
    let path = root.join("mixed.txt");
    std::fs::write(&path, b"one\ntwo\nth\xffree\nfour\n").expect("a file");
    let mut ctx = cli_reading(&root);
    let read = lines(&mut ctx, &path).expect("the file is there");
    let key = nvs_stdlib::io::lines_reader_key(read);
    assert_eq!(line(&mut ctx, read), Ok(Some("one".to_owned())));
    assert_eq!(line(&mut ctx, read), Ok(Some("two".to_owned())));
    let bad = line(&mut ctx, read).expect_err("the third line is not text");
    assert!(bad.contains("not valid UTF-8 from byte 10"), "{bad}");
    assert!(bad.contains("Core\\IO::lines"), "{bad}");
    assert!(!is_open(&mut ctx, key), "the throw closed the file");
    assert_eq!(line(&mut ctx, read), Ok(None));
    ctx.enter(|| release(read));
}
