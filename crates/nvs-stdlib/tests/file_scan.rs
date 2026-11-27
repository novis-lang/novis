//! `rule:core-classes/io-a-listing-shows-what-the-program-may-read`'s claims, as tests: a listing is
//! in byte order on every platform, a server listing leaves out what its grant does not cover, a
//! written grant of the app folder lists dot names, a walk never enters a folder it may not read, and
//! a start folder the program may not read still throws.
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
