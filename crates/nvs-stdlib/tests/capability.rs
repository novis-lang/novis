//! `rule:security/capability-check-at-the-door`'s claims, as tests: the refusal names the capability, a path escape does not match a
//! granted root, the declaration table names real members, every member of a class that bears one
//! declares its own, no member reaches the operating system except through the door, and no member
//! reads a URI scheme off a path.
//!
//! The middle two are `rule:testing/capability-completeness-test`'s two halves, and neither
//! subsumes the other: the first catches a member that goes through a door without being declared
//! as doing so, the second a member that reaches the operating system with no door at all. The
//! last is `rule:security/a-path-is-not-a-url`'s rather than a capability rule's, and sits here
//! because it is the same question one layer up: a door that asks about the path it was handed is
//! no protection if the path the caller wrote names somewhere else entirely.
//!
//! One claim here is not a door's at all. `Core\Cap::has` is the one member that *reports* a grant
//! instead of meeting one (`rule:security/optional-capability-degrades`), and it is swept over the
//! whole roster from this side because that roster is a Rust table: a Novis case can only name the
//! rows one literal at a time, and a written name outside them never reaches run time.
//!
//! The path cases split deliberately. The `..` half runs against the **real** filesystem, because the
//! path that is checked and the path that is opened have to be one path there, and a fake would hide
//! a difference. The symlink half runs against a fake canonicalizer, for
//! a reason that is about the host and not about the rule: creating a symlink on Windows needs a
//! privilege CI does not have, and skipping the case there would leave the claim untested on the
//! platform the loop runs on. What the fake asserts is the same thing the symlink would — that
//! `allows` compares the canonicalizer's *answer* and never the argument it was handed.
//!

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use nvs_config::capability::{Cap, Scope};
use nvs_config::resolve::{Disk, Files};
use nvs_config::tree::{CapFs, CapNet, CapProcess, CapScript, Capabilities, Setting};

/// The capabilities a test grants: `fs.read` under `roots` and nothing else at all. `write` is
/// written empty, because a context with a configuration and no run kind writes every file when
/// the key is not written.
fn reading(roots: &[&str]) -> Capabilities {
    Capabilities {
        fs: Some(CapFs {
            read: Some(Setting::List(roots.iter().map(|&r| r.to_owned()).collect())),
            write: Some(Setting::List(Vec::new())),
        }),
        ..Capabilities::default()
    }
}

/// This crate's directory. Every path these tests open is inside it, and `nvs_repo` records it
/// as what the binary reads.
fn package() -> PathBuf {
    nvs_repo::path("crates/nvs-stdlib")
}

fn canonical(path: &Path) -> String {
    Disk.canonical(path)
        .expect("the crate's own directories exist")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn an_ungranted_capability_throws_naming_the_capability() {
    // The grant side of `rule:security/capability-question-is-grant-and-scope`, on a configuration
    // that says yes to one capability and nothing about its neighbour: `fs.read` is granted,
    // `fs.write` shares the block and is not.
    let caps = reading(&["/srv/www"]);
    assert!(caps.allows(Cap::FsRead, Scope::Unscoped, &Disk));
    assert!(!caps.allows(Cap::FsWrite, Scope::Unscoped, &Disk));
    // Deny by default at every step: an absent block grants nothing either.
    assert!(!Capabilities::default().allows(Cap::ScriptSpawn, Scope::Unscoped, &Disk));

    // `rule:security/denial-is-a-runtime-error`'s refusal, on a context with no configuration — the
    // same deny-by-default an absent block gets, and the message an operator reads.
    let ctx = nvs_runtime::Ctx::buffered();
    let path = Path::new("/var/tmp/x");
    let denied =
        nvs_runtime::capability::require(&ctx, Cap::FsWrite, Scope::Path(path), "Core\\IO::write")
            .expect_err("an unconfigured context grants nothing");
    let nvs_runtime::Fault::Thrown(class, message) = denied else {
        panic!(
            "a denial is a throw, never a fatal or a pending status — `rule:security/denial-is-a-runtime-error`"
        );
    };
    assert_eq!(class, nvs_runtime::ThrownClass::Runtime);
    assert!(
        message.contains("fs.write"),
        "the message names the capability in the spelling `nvs.toml` grants it under: {message}"
    );
    assert!(
        message.contains("Core\\IO::write") && message.contains("/var/tmp/x"),
        "and names who wanted it and what for: {message}"
    );
}

#[test]
fn a_path_reaching_a_granted_root_through_dotdot_or_a_symlink_does_not_match() {
    let manifest = &package();
    let src = manifest.join("src");
    let caps = reading(&[&canonical(&src)]);

    // The positive control, without which every assertion below passes vacuously.
    assert!(caps.allows(Cap::FsRead, Scope::Path(&src.join("registry.rs")), &Disk));

    // `rule:security/path-scope-canonicalise-then-prefix`, on the real filesystem: `..` is resolved
    // by the OS before the comparison, so a path that spells its way back out of the granted root
    // does not reach anything under it.
    let escaped = src.join("..").join("tests").join("capability.rs");
    assert!(
        !caps.allows(Cap::FsRead, Scope::Path(&escaped), &Disk),
        "a granted root is not a prefix of what `..` walks out to"
    );

    // The symlink half, and the component-wise half, against a canonicalizer that resolves what a
    // real one would. `/granted/link` is the symlink; `/grantedmore` is the sibling whose name
    // merely starts the same way, which a byte-wise prefix test would accept.
    let fake = Fake;
    let caps = reading(&["/granted"]);
    assert!(caps.allows(Cap::FsRead, Scope::Path(Path::new("/granted/own")), &fake));
    assert!(
        !caps.allows(Cap::FsRead, Scope::Path(Path::new("/granted/link")), &fake),
        "a symlink under a granted root does not carry the grant to its target"
    );
    assert!(
        !caps.allows(Cap::FsRead, Scope::Path(Path::new("/grantedmore/x")), &fake),
        "`starts_with` compares whole components, so a name prefix is not a path prefix"
    );

    // `rule:security/path-scope-canonicalise-then-prefix`'s write case: a file that does not exist
    // yet resolves through its deepest existing ancestor, so a create inside the root is allowed and
    // one that `..` walks out of is not — without either path having to exist first.
    let caps = reading(&[&canonical(&src)]);
    assert!(caps.allows(
        Cap::FsRead,
        Scope::Path(&src.join("not-written-yet.rs")),
        &Disk
    ));
    assert!(!caps.allows(
        Cap::FsRead,
        Scope::Path(&src.join("..").join("not-written-yet.rs")),
        &Disk
    ));
}

/// A context granting `fs.read` under `roots` and nothing else, with the roots canonicalized the
/// way [`nvs_config::tree::Capabilities::canonicalize`] does when a real snapshot is built — a root
/// still spelled the way this file typed it is a comparison against the wrong thing.
fn ctx_reading(roots: &[&str]) -> nvs_runtime::Ctx {
    ctx_with(reading(roots))
}

/// A context granting `caps`, canonicalized as [`ctx_reading`] says.
fn ctx_with(mut caps: Capabilities) -> nvs_runtime::Ctx {
    caps.canonicalize(&Disk);
    let mut ctx = nvs_runtime::Ctx::buffered();
    ctx.set_config(std::sync::Arc::new(nvs_config::Snapshot {
        config: nvs_config::tree::Config {
            capabilities: Some(caps),
            ..nvs_config::tree::Config::default()
        },
        ..nvs_config::Snapshot::default()
    }));
    ctx
}

/// Releases `values`, references this test owns and reads no more.
fn release_all<const N: usize>(values: [nvs_runtime::Value; N]) {
    for value in values {
        #[expect(
            unsafe_code,
            reason = "every caller passes references it owns and never reads them again"
        )]
        // SAFETY: the caller owns exactly this one reference, and the handle frees it here.
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }
}

/// `Core\IO::within($base, $path)` as the member itself, not as a re-derivation of it: the answer,
/// or the message the refusal carried.
fn within(ctx: &mut nvs_runtime::Ctx, base: &Path, path: &str) -> Result<String, String> {
    let args = [
        nvs_runtime::Value::text(&base.to_string_lossy()),
        nvs_runtime::Value::text(path),
    ];
    let result = nvs_runtime::call(nvs_stdlib::io::nvs_core_io_within::HELPER, ctx, &args);
    release_all(args);
    match result {
        Ok(answer) => {
            let text = answer
                .as_text()
                .expect("`within` answers a `string` or throws")
                .to_owned();
            release_all([answer]);
            Ok(text)
        }
        Err(status) => {
            assert_eq!(
                status,
                nvs_runtime::THROWN,
                "every refusal `within` makes is catchable — `rule:security/denial-is-a-runtime-error` for the capability half, \
                 `rule:security/launderers-are-sink-named` for the containment half"
            );
            Err(ctx
                .take_pending()
                .expect("a throw leaves its message on the context")
                .into_owned())
        }
    }
}

#[test]
fn within_resolves_and_then_proves_containment() {
    // `Core\IO::within` under `rule:security/launderers-are-sink-named`: the launderer answers a path that is
    // resolved — every `..` and every symlink already gone — and proved to be under the base. Both
    // halves matter, and the order is what separates this from `Core\Path::normalize`.
    let manifest = &package();
    let src = manifest.join("src");
    let mut ctx = ctx_reading(&[&canonical(manifest)]);

    // Resolved: the answer is the canonical spelling and not the argument re-joined. That is the
    // property a caller relies on when it hands the result to a door.
    let answer = within(&mut ctx, &src, "registry.rs").expect("a name inside the base");
    assert_eq!(answer, canonical(&src.join("registry.rs")));

    // And resolved through a `..` that stays inside, which is the case a member refusing every `..`
    // textually would get wrong in the safe direction and still get wrong.
    let inside = within(&mut ctx, &src, "../src/registry.rs").expect("a detour that comes back");
    assert_eq!(inside, answer);

    // A name that does not exist yet resolves through its deepest existing ancestor, so `within`
    // answers for a path a program is about to create rather than only for one it can already open.
    let fresh = within(&mut ctx, &src, "not-written-yet.rs").expect("a name inside the base");
    assert!(
        fresh.starts_with(&canonical(&src)),
        "{fresh} is not under {}",
        canonical(&src)
    );
}

#[test]
fn within_refuses_a_path_that_escapes_through_dotdot_or_a_symlink() {
    let manifest = &package();
    let src = manifest.join("src");

    // Granted wide enough that every refusal below is about *containment* and not about the grant —
    // the two are both `RuntimeError` and a case that could not tell them apart would pass on the
    // wrong one.
    let mut ctx = ctx_reading(&[&canonical(manifest)]);
    let refused = |ctx: &mut nvs_runtime::Ctx, path: &str| {
        let message = within(ctx, &src, path).expect_err("this path leaves the base");
        assert!(
            message.contains("a path must stay inside the base it is resolved against"),
            "the refusal is the containment one: {message}"
        );
        message
    };

    // The `..` escape, resolved by the operating system before the comparison.
    let message = refused(&mut ctx, "../tests/capability.rs");
    assert!(
        !message.contains(&canonical(&manifest.join("tests").join("capability.rs"))),
        "the message names the base and the caller's own argument, never the path that argument \
         resolved to — where a symlink pointed is exactly what a refusal must not disclose: \
         {message}"
    );

    // An absolute path is not an escape hatch. It replaces the base when it is joined, resolves,
    // and then fails the same check.
    refused(&mut ctx, &manifest.to_string_lossy());

    // Containment is component-wise, so a sibling whose name merely starts the same way is out.
    // (The symlink half of this claim is asserted one layer down, against the `Fake` canonicalizer
    // in `a_path_reaching_a_granted_root_through_dotdot_or_a_symlink_does_not_match`: `within` and
    // the grant check resolve through the same `nvs_config::capability::resolved`, and creating a
    // real symlink needs a privilege CI does not have on Windows.)
    refused(&mut ctx, "../srcmore/thing.rs");

    // And with the grant narrowed to the base itself, the capability refusal arrives *first* — a
    // path outside the grant is refused whether or not it would also have escaped, so `within` is
    // not a way to learn what is outside a granted root.
    let mut narrow = ctx_reading(&[&canonical(&src)]);
    let message = within(&mut narrow, &src, "../tests/capability.rs")
        .expect_err("outside the grant as well as outside the base");
    assert!(
        message.contains("fs.read"),
        "the earlier refusal names the capability an operator would have to grant: {message}"
    );
}

#[test]
fn every_capability_entry_names_a_member() {
    for (class_name, member, cap) in nvs_stdlib::registry::CAPABILITIES {
        let class = nvs_stdlib::registry::CLASSES
            .iter()
            .find(|class| class.name == *class_name)
            .unwrap_or_else(|| {
                let declares = cap.map_or("no capability", |declared| declared.name());
                panic!("`{class_name}` (for `{declares}`) is not a Core class")
            });
        assert!(
            class.members().any(|found| found.name == *member),
            "`{class_name}::{member}` is not a member of that class"
        );
    }
}

/// A capability on no table is one the checker never asks of a namespace, so a package would use
/// the application's grant of it. Each is on a member's row, on a construct's or on an option's.
///
/// An option's row is held to the registry too: some member has an option or a settings field of
/// that name, and the value the row calls free is the one a call gets by leaving it out.
#[test]
fn every_capability_is_asked_of_a_namespace_or_has_a_reason() {
    use nvs_stdlib::registry::{
        CAPABILITIES, CLASSES, CONSTRUCT_CAPABILITIES, Const, CoreTy, FreeValue,
        OPTION_CAPABILITIES,
    };
    let unasked: Vec<&str> = Cap::ALL
        .iter()
        .filter(|cap| {
            !CAPABILITIES.iter().any(|(_, _, row)| row == &Some(**cap))
                && !CONSTRUCT_CAPABILITIES
                    .iter()
                    .any(|(_, row)| row == &Some(**cap))
                && !OPTION_CAPABILITIES.iter().any(|(_, _, row)| row == *cap)
        })
        .map(|cap| cap.name())
        .collect();
    assert!(
        unasked.is_empty(),
        "no table names these capabilities, so a package needs no grant for them: {unasked:?}"
    );

    let mut written: Vec<(&str, Option<Const>)> = Vec::new();
    for member in CLASSES.iter().flat_map(|class| class.members()) {
        for param in member.params {
            match param {
                CoreTy::Options(options) => {
                    written.extend(options.iter().map(|each| (each.name, Some(each.default))));
                }
                CoreTy::Shape(arms) => written.extend(
                    arms.iter()
                        .flat_map(|arm| arm.iter())
                        .map(|each| (each.name, each.default)),
                ),
                _ => {}
            }
        }
    }
    for (option, free, _) in OPTION_CAPABILITIES {
        let defaults: Vec<_> = written.iter().filter(|(name, _)| name == option).collect();
        assert!(!defaults.is_empty(), "no member has an option `{option}`");
        for (_, default) in defaults {
            let left_out = match free {
                FreeValue::Bool(free) => matches!(default, Some(Const::Bool(is)) if is == free),
                FreeValue::Absent | FreeValue::Case(..) => matches!(default, Some(Const::Null)),
            };
            assert!(left_out, "leaving out `{option}` is not its free value");
        }
    }
}

/// `rule:testing/capability-completeness-test`'s completeness check, and it has no exception list to read: a member of a capability-bearing
/// class that genuinely needs none declares `None` in `registry::CAPABILITIES`, in the same table
/// under the same review as one that needs `fs.read`.
///
/// **The allowlist that used to sit here is gone rather than frozen.** The rule forbids growing one
/// to make a run go green — a member that is hard to classify is a member whose capability has not
/// been thought about — and `Core\RateLimit::consumeLocally` was the sibling that had no other spelling: it reaches
/// nothing, and its class is a door because `consume` is. A list of two would have been a set claim
/// with a growable hole in it; a `None` row costs the would-be exemption exactly what a declaration
/// costs and leaves the claim below total. What the two rows say is in the table beside them, which
/// is the one home for a member's reason.
#[test]
fn every_capability_bearing_member_declares_its_capability() {
    // `rule:testing/capability-completeness-test`'s direction: not "does every entry name a member" — that is
    // `every_capability_entry_names_a_member` above — but "does every member of a class that reaches
    // the operating system at all say so". A class is capability-bearing when any one of its members
    // is declared, because that is the evidence that the class is a door and not a calculator.
    let bearing: Vec<_> = nvs_stdlib::registry::CLASSES
        .iter()
        .filter(|class| {
            nvs_stdlib::registry::CAPABILITIES
                .iter()
                .any(|(declared, _, _)| *declared == class.name)
        })
        .collect();

    // The positive control, without which the whole set claim below passes by finding nothing to
    // check. `Core\IO` is the class that made `rule:security/capability-declaration-is-one-table`
    // necessary.
    assert!(
        bearing.iter().any(|class| class.name == "Core\\IO"),
        "`Core\\IO` reaches the filesystem, so it is capability-bearing by construction; \
         a run where it is not means the declaration table has lost its entries"
    );

    for class in bearing {
        for member in class.members() {
            let rows: Vec<_> = nvs_stdlib::registry::CAPABILITIES
                .iter()
                .filter(|(name, found, _)| *name == class.name && *found == member.name)
                .map(|(_, _, cap)| *cap)
                .collect();
            assert!(
                !rows.is_empty(),
                "`{}::{}` is a member of a capability-bearing class, so it owes a row in \
                 `registry::CAPABILITIES` — the capability it needs, or `None` beside the comment \
                 saying what it reaches instead. There is no allowlist to add it to \
                 (rule:testing/capability-completeness-test): a member that is hard to classify \
                 is a member whose capability has not been thought about",
                class.name,
                member.name,
            );
            assert!(
                rows.len() == 1 || rows.iter().all(Option::is_some),
                "`{}::{}` has a `None` row beside others. A member that needs nothing has that \
                 one row, and a member that needs several has a row naming each",
                class.name,
                member.name,
            );
            for (at, cap) in rows.iter().enumerate() {
                assert!(
                    !rows[..at].contains(cap),
                    "`{}::{}` names {cap:?} twice",
                    class.name,
                    member.name,
                );
            }
        }
    }
}

/// `rule:testing/capability-completeness-test` closed over the classes: every class in `CLASSES` is
/// in exactly one of `registry::CAPABILITIES` and `registry::NEEDS_NONE`, and its `NEEDS_NONE` row
/// says why in a reason that is not empty. A new class fails here until somebody decides which list
/// it belongs to, and there is no third list to put it on.
#[test]
fn every_core_class_has_capability_rows_or_a_reason_for_none() {
    use nvs_stdlib::registry::{CAPABILITIES, CLASSES, NEEDS_NONE};
    let mut wrong = Vec::new();
    for class in CLASSES {
        let rows = CAPABILITIES.iter().any(|(name, _, _)| *name == class.name);
        let reasons: Vec<&str> = NEEDS_NONE
            .iter()
            .filter(|(name, _)| *name == class.name)
            .map(|(_, reason)| *reason)
            .collect();
        match (rows, reasons.len()) {
            (false, 0) => wrong.push(format!(
                "`{}` has no row in `CAPABILITIES` and none in `NEEDS_NONE`",
                class.name
            )),
            (true, 1..) => wrong.push(format!(
                "`{}` has rows in `CAPABILITIES` and a row in `NEEDS_NONE`",
                class.name
            )),
            (false, 2..) => wrong.push(format!("`{}` has two rows in `NEEDS_NONE`", class.name)),
            _ => {}
        }
        if reasons.iter().any(|reason| reason.trim().is_empty()) {
            wrong.push(format!(
                "`{}` has an empty reason in `NEEDS_NONE`",
                class.name
            ));
        }
    }
    for (name, _) in NEEDS_NONE {
        if !CLASSES.iter().any(|class| class.name == *name) {
            wrong.push(format!(
                "`{name}` is in `NEEDS_NONE` and is not a Core class"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "every Core class needs member rows in `registry::CAPABILITIES`, or one row with a reason \
         in `registry::NEEDS_NONE` when none of its members reaches a door \
         (rule:testing/capability-completeness-test):\n{}",
        wrong.join("\n"),
    );
    // The positive controls: one class from each list. A run where either list lost its rows
    // would otherwise pass for a class that moved.
    assert!(NEEDS_NONE.iter().any(|(name, _)| *name == r"Core\Str"));
    assert!(CAPABILITIES.iter().any(|(name, _, _)| *name == r"Core\IO"));
}

#[test]
fn nvs_stdlib_reaches_the_os_only_through_the_gate() {
    // `rule:security/capability-check-at-the-door`: a `Core` member cannot forget the check, because the only way to perform the
    // effect is a door in `nvs_runtime` that has already asked. This is what holds that door shut.
    //
    // The list is the effect-performing spellings, not the modules: `std::net::IpAddr` is a parser
    // (`Core\Validate::isIp` uses it and touches no socket) and `std::process::abort` is the bottom
    // of the fatal ladder rather than a way out to the operating system.
    const FORBIDDEN: &[&str] = &[
        "std::fs",
        "std::net::TcpStream",
        "std::net::TcpListener",
        "std::net::UdpSocket",
        "std::process::Command",
        "std::env::var",
        "std::env::args",
        "std::env::set_var",
        "std::env::current_dir",
        "std::env::current_exe",
        "std::env::home_dir",
        "std::env::remove_var",
        "std::env::temp_dir",
        "std::os::",
        // An import that leaves the call below it with no `std::` in its line.
        "use std::env;",
        "use std::net;",
        "use std::process;",
        "OpenOptions",
        "TcpListener",
        "TcpStream",
        "UdpSocket",
        // The methods of `Path` that reach the disk and name no module. `metadata`, `is_dir` and
        // `is_file` are also methods of what a door returned, so `REACHES` lists their files.
        ".canonicalize()",
        ".exists()",
        ".read_dir()",
        ".read_link()",
        ".symlink_metadata()",
        ".try_exists()",
    ];
    let src = package().join("src");
    let files = sources(&src);
    let test_files = test_module_files(&files);
    for file in files {
        if test_files.contains(&file) {
            continue;
        }
        let text = std::fs::read_to_string(&file).expect("a source file this crate compiled");

        // The rule is about what a `Core` member can do at run time, and a `#[cfg(test)]` module is
        // not in a released binary for one to reach: `crate::http::transport`'s cases drive a whole
        // exchange against a listener they open themselves, which is the only way to test a
        // transport at all. So the scan stops at the test module: a `#[cfg(test)]` whose next line
        // opens a `mod`. One on a single field or block hides nothing and is scanned like the code
        // around it, and so does one on a `mod name;` declaration. That module's code is in a file
        // of its own, which [`test_module_files`] names and the loop above skips whole, for the
        // same reason: `crate::markdown`'s cases read the spec files. The scan asserts there is at most one test
        // module per file, since a second one higher up would hide everything under it rather than
        // just the tests.
        let lines: Vec<&str> = text.lines().collect();
        let opens_tests = |at: usize| {
            lines[at].trim_start() == "#[cfg(test)]"
                && lines.get(at + 1).is_some_and(|next| {
                    let next = next.trim_start();
                    let next = without_visibility(next);
                    next.starts_with("mod ") && !next.trim_end().ends_with(';')
                })
        };
        assert!(
            (0..lines.len()).filter(|&at| opens_tests(at)).count() <= 1,
            "{} has more than one `#[cfg(test)]` module, so this scan can no longer stop at the first one",
            file.display()
        );
        let end = (0..lines.len())
            .find(|&at| opens_tests(at))
            .unwrap_or(lines.len());
        let shipped = lines[..end].iter();

        for (number, line) in shipped.enumerate() {
            // A comment may name one — telling an author what to use *instead* is this rule's own
            // documentation, and it is the line below that matters.
            if line.trim_start().starts_with("//") {
                continue;
            }
            for spelling in FORBIDDEN {
                assert!(
                    !line.contains(spelling),
                    "{}:{} reaches the operating system directly (`{spelling}`); \
                     `rule:security/capability-check-at-the-door` puts that behind a door in `nvs_runtime::capability`",
                    file.display(),
                    number + 1
                );
            }
        }
    }
}

/// Each function of another crate that opens a socket, a database or a file, looks up a name or asks
/// the terminal with no grant check of its own, and the files of `src` that call it, sorted. The
/// value it gets there is one a door has checked: an address `pin_host` approved, a path
/// `resolve_for` resolved, or what an operator wrote in a configuration block. Where the program
/// names no target at all, such as the terminal or the host's own time zone, there is none to check.
const REACHES: &[(&str, &[&str])] = &[
    (
        "NvsTcp::connect",
        &[
            "cache/redis.rs",
            "file_transfer/ftp.rs",
            "file_transfer/sftp.rs",
            "http/transport.rs",
            "imap/session.rs",
            "mail/oauth.rs",
            "mail/smtp.rs",
            "net.rs",
        ],
    ),
    ("NvsUnix::connect", &["cache/redis.rs", "net.rs"]),
    ("NvsListener::bind", &["net.rs"]),
    ("NvsUnixListener::bind", &["net.rs"]),
    ("NvsUdp::bind", &["net.rs"]),
    ("to_socket_addrs(", &["http.rs"]),
    (
        "nvs_db::sqlite::open(",
        &["db/open.rs", "session/sqlite.rs"],
    ),
    ("MySqlConn::connect", &["db/open.rs"]),
    ("MariaConn::connect", &["db/open.rs"]),
    ("PgConn::connect", &["db/open.rs"]),
    ("TdsConn::connect", &["db/open.rs"]),
    ("nvs_ldap::Connection::open", &["ldap/mod.rs"]),
    ("key_file_bytes(", &["file_transfer/sftp.rs"]),
    ("prepare_private_file(", &["session/sqlite.rs"]),
    (
        "resolve_host(",
        &[
            "cache.rs",
            "db/open.rs",
            "file_transfer/ftp.rs",
            "file_transfer/sftp.rs",
            "http/transport.rs",
            "imap/mod.rs",
            "mail/mod.rs",
        ],
    ),
    ("resolve_addresses(", &["ldap/mod.rs", "mail/oauth.rs"]),
    ("pinned_address(", &["db/open.rs", "ldap/mod.rs"]),
    ("pinned_addresses(", &["http.rs"]),
    (".send_to(", &["net.rs"]),
    (
        "NvsTls::over_",
        &[
            "cache/redis.rs",
            "file_transfer/ftp.rs",
            "http/transport.rs",
            "imap/session.rs",
            "mail/oauth.rs",
            "mail/smtp.rs",
        ],
    ),
    ("TraceSink::create(", &["debug.rs"]),
    ("Profiler::create(", &["debug.rs"]),
    ("known_hosts_in_file(", &["file_transfer/sftp.rs"]),
    ("dkim_key_stamp(", &["mail/dkim.rs"]),
    ("dkim_key_text(", &["mail/dkim.rs"]),
    ("read_file_body(", &["test.rs"]),
    ("terminal::prompt(", &["cli.rs"]),
    ("working_dir(", &["path.rs"]),
    ("TimeZone::system(", &["time.rs"]),
    ("tz::db(", &["time.rs"]),
    (
        ".metadata()",
        &["byte_source.rs", "http.rs", "imap/directory.rs"],
    ),
    (
        ".is_dir()",
        &[
            "file_transfer/directory.rs",
            "imap/directory.rs",
            "imap/mod.rs",
            "io.rs",
        ],
    ),
    (
        ".is_file()",
        &[
            "file_transfer/directory.rs",
            "imap/directory.rs",
            "io.rs",
            "response.rs",
        ],
    ),
];

/// The half [`nvs_stdlib_reaches_the_os_only_through_the_gate`] cannot see. A socket type of
/// `nvs-host` or a driver reaches the operating system under a name that is not `std`'s, so each
/// such call is on [`REACHES`] with its file, and one in a new file fails here until somebody
/// reads which door checked its value. An import that hides a name from the scans fails too: a
/// braced `use std::{fs, ...}`, and a door taken from `nvs_runtime::capability` by its bare name.
#[test]
fn every_reach_past_std_is_in_a_file_this_list_names() {
    let src = package().join("src");
    let files = sources(&src);
    let test_files = test_module_files(&files);
    let mut found: Vec<Vec<String>> = vec![Vec::new(); REACHES.len()];
    for file in files.iter().filter(|file| !test_files.contains(file)) {
        let text = std::fs::read_to_string(file).expect("a source file this crate compiled");
        let name = file
            .strip_prefix(&src)
            .expect("a file under the source directory")
            .to_string_lossy()
            .replace('\\', "/");
        let lines = shipped_lines(&text);
        for (at, (number, line)) in lines.iter().enumerate() {
            for ((spelling, _), files) in REACHES.iter().zip(&mut found) {
                if line.contains(spelling) && !files.contains(&name) {
                    files.push(name.clone());
                }
            }
            let line = line.trim_start();
            let hides = |prefix: &str, hidden: &dyn Fn(&str) -> bool| {
                let imported = without_visibility(line).strip_prefix(prefix)?;
                let rest = std::iter::once(imported)
                    .chain(lines[at + 1..].iter().map(|(_, line)| *line))
                    .collect::<Vec<_>>()
                    .join(" ");
                let statement = rest.split(';').next().unwrap_or_default().to_owned();
                statement
                    .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                    .find(|word| hidden(word))
                    .map(str::to_owned)
            };
            let of_std = |word: &str| matches!(word, "fs" | "env" | "net" | "process");
            let of_doors = |word: &str| {
                DOORS.iter().any(|(door, _)| *door == word) || NOT_DOORS.contains(&word)
            };
            let hidden = hides("use std::{", &of_std)
                .or_else(|| hides("use nvs_runtime::{", &of_doors))
                .or_else(|| hides("use nvs_runtime::capability::", &of_doors));
            assert!(
                hidden.is_none(),
                "{name}:{number} imports {hidden:?} in a form the scans of this file do not read. \
                 Write its path where it is used"
            );
        }
    }
    for ((spelling, listed), mut files) in REACHES.iter().zip(found) {
        files.sort();
        assert_eq!(
            files, *listed,
            "`{spelling}` checks no grant, and the files that call it are not the ones in \
             `REACHES`. Read which door checked the value of the new call, then list its file"
        );
    }
}

/// What each `nvs_runtime::capability` door asks, by its name. `open` asks whichever of the two its
/// `Access` names, and `copy` asks both, so a row naming either one agrees with them.
const DOORS: &[(&str, &[Cap])] = &[
    ("open_read", &[Cap::FsRead]),
    ("open", &[Cap::FsRead, Cap::FsWrite]),
    ("create", &[Cap::FsWrite]),
    ("write", &[Cap::FsWrite]),
    ("copy", &[Cap::FsRead, Cap::FsWrite]),
    ("rename", &[Cap::FsWrite]),
    ("rename_new", &[Cap::FsWrite]),
    ("create_dir", &[Cap::FsWrite]),
    ("metadata", &[Cap::FsRead]),
    ("metadata_if_present", &[Cap::FsRead]),
    ("resolve_existing", &[Cap::FsRead]),
    ("file_to_send", &[Cap::FsRead]),
    ("exists", &[Cap::FsRead]),
    ("readable", &[Cap::FsRead]),
    ("writable", &[Cap::FsWrite]),
    ("canonicalize", &[Cap::FsRead]),
    ("read_dir", &[Cap::FsRead]),
    ("remove_file", &[Cap::FsWrite]),
    ("remove_dir", &[Cap::FsWrite]),
    ("set_attributes", &[Cap::FsWrite]),
    ("temp_dir", &[Cap::FsWrite]),
    ("exec", &[Cap::ProcessExec]),
    ("exec_with", &[Cap::ProcessExec]),
    ("exec_judged", &[Cap::ProcessExec]),
    ("pin_host", &[Cap::NetConnect]),
    ("pin_host_addresses", &[Cap::NetConnect]),
    ("env_var", &[Cap::Env]),
    ("env_vars", &[Cap::Env]),
];

/// The functions of `nvs_runtime::capability` that take a member and are not a door: `require`,
/// `resolve_for` and `require_as` take the capability as an argument, which the scan below reads
/// off the call, and
/// the rest name the member in a refusal or a lookup and ask no grant. `require_as` is left out of
/// the scan, because its one caller asks a relaxation of a member that already needs `net.connect`
/// (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`), and a row names the ability.
const NOT_DOORS: &[&str] = &[
    "require",
    "resolve_for",
    "require_as",
    "alias_refusal",
    "relative",
    "working_dir",
    "refusal",
    "resolve_host",
    "resolve_addresses",
    "pinned_addresses",
    "pinned_address",
    "io_failure",
];

/// The calls that reach `script.spawn`'s door, `nvs_runtime::script::resolve`, each with the name
/// a failure gives it. `socket::entry_program` forwards its member to `resolve`, so a call to it
/// is read as that door with the member written at the call.
const SPAWN_DOORS: &[(&str, &str)] = &[
    ("script::resolve(", "nvs_runtime::script::resolve"),
    ("entry_program(", "socket::entry_program"),
];

/// The functions of this crate that ask a door for a capability their caller names, each with the
/// class whose members call it. A call to one is read as a door: its arguments name the `Cap`, and the
/// last one is the member's name without its class.
const FORWARDERS: &[(&str, &str)] = &[("start_sink", r"Core\Debug")];

/// Why a door asks a capability that the member's own rows do not name.
enum Instead {
    /// Another member opened the value, and its rows name what the door asks. A namespace without
    /// the grant cannot make such a value. A value handed to another namespace carries its
    /// authority, as a `Core\IO\File` opened for writing does.
    Opened(&'static str, &'static str),
    /// The operator's configuration names what is reached, and the program chooses only a name
    /// below it. The door still asks the operator's grant for these capabilities.
    Operator(&'static [Cap]),
}

/// The door calls that ask a capability the member's rows do not name: the file under `src`, with
/// `::` and a function where the file has other calls too, the class of the member, and what
/// asked in its place. An entry no call needs fails the scan.
const ASKED_ELSEWHERE: &[(&str, &str, Instead)] = &[
    // `finish` renames the part file `createForFile` made, and a writer that fails deletes it. A
    // writer from `createForDownload` reaches no door.
    (
        "zip/write.rs",
        r"Core\Zip\Writer",
        Instead::Opened(r"Core\Zip", "createForFile"),
    ),
    (
        "cache.rs::on_configured",
        r"Core\Cache\Store",
        Instead::Opened(r"Core\Cache", "shared"),
    ),
    // A part that `Core\Http\Part::file` made, sent by a client or by a test's request.
    (
        "http.rs::part_of",
        r"Core\Http\Client",
        Instead::Opened(r"Core\Http\Part", "file"),
    ),
    (
        "http.rs::part_of",
        r"Core\Test",
        Instead::Opened(r"Core\Http\Part", "file"),
    ),
    // The `shared` store of `[session]`. A row would ask `cache.shared` on the file store too.
    (
        "cache.rs::open_configured",
        r"Core\Session",
        Instead::Operator(&[Cap::CacheShared]),
    ),
    (
        "cache.rs::open_configured",
        r"Core\Csrf",
        Instead::Operator(&[Cap::CacheShared]),
    ),
    (
        "cache.rs::open_configured",
        r"Core\Passkey",
        Instead::Operator(&[Cap::CacheShared]),
    ),
    // A `directory` block of `[file_transfer]` or `[imap]`. A row would ask the file grants of
    // every namespace that opens a server.
    (
        "file_transfer/directory.rs",
        r"Core\FileTransfer",
        Instead::Operator(&[Cap::FsRead]),
    ),
    (
        "file_transfer/directory.rs",
        r"Core\FileTransfer\Connection",
        Instead::Operator(&[Cap::FsRead, Cap::FsWrite]),
    ),
    (
        "imap/mod.rs",
        r"Core\Imap",
        Instead::Operator(&[Cap::FsRead]),
    ),
    (
        "imap/mod.rs",
        r"Core\Imap\Folder",
        Instead::Operator(&[Cap::FsWrite]),
    ),
    (
        "imap/directory.rs",
        r"Core\Imap\Mailbox",
        Instead::Operator(&[Cap::FsRead]),
    ),
    (
        "imap/directory.rs",
        r"Core\Imap\Folder",
        Instead::Operator(&[Cap::FsRead, Cap::FsWrite]),
    ),
];

/// The functions where the member a door gets is in no form [`Forwarding`] reads, each with the
/// reason its calls agree with the rows. An entry no call needs fails the scan.
const UNREAD: &[(&str, &str)] = &[
    (
        "cache.rs::seal_and_store",
        "a field of `Sealing`, and the label is always one of `Core\\Cache\\Store`",
    ),
    (
        "cache.rs::opened",
        "a field of `Sealing`, and the label is always one of `Core\\Cache\\Store`",
    ),
    (
        "file_transfer/mod.rs::walk_next",
        "`advance` calls it as a value, for a listing or a walk of a connection",
    ),
    (
        "http.rs::extension_send",
        "an extension's request, which is held to the grants of its `[[extension]]` block",
    ),
];

/// The lines of `text` a release build compiles: everything above its inline `#[cfg(test)]`
/// module, with each line's number. A `#[cfg(test)] mod name;` declaration ends nothing, because
/// its module is a file of its own. A comment line is left out, because it names a door without calling one.
fn shipped_lines(text: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = text.lines().collect();
    let end = (0..lines.len())
        .find(|&at| {
            lines[at].trim_start() == "#[cfg(test)]"
                && lines.get(at + 1).is_some_and(|next| {
                    let next = next.trim_start();
                    let next = without_visibility(next);
                    next.starts_with("mod ") && !next.trim_end().ends_with(';')
                })
        })
        .unwrap_or(lines.len());
    lines[..end]
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .map(|(at, line)| (at + 1, *line))
        .collect()
}

/// Where the line with this number ends in `text`, in bytes.
fn end_of_line(text: &str, number: usize) -> usize {
    text.split_inclusive('\n').take(number).map(str::len).sum()
}

/// The arguments of a call, split at its top-level commas, from `rest`, the text after its `(`.
/// `None` when the call does not close.
fn call_arguments(rest: &str) -> Option<Vec<String>> {
    let (mut depth, mut quoted, mut escaped) = (0_usize, false, false);
    let (mut args, mut current) = (Vec::new(), String::new());
    for ch in rest.chars() {
        if quoted {
            current.push(ch);
            match (escaped, ch) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => quoted = false,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => {
                // A trailing comma, as rustfmt writes on a call it splits over lines, ends
                // no argument: the last argument is the one before it.
                if args.is_empty() || !current.trim().is_empty() {
                    args.push(current.trim().to_owned());
                }
                return Some(args);
            }
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                args.push(std::mem::take(&mut current).trim().to_owned());
                continue;
            }
            _ => {}
        }
        current.push(ch);
    }
    None
}

/// The label an argument names, read off a string literal or off the `&str` const of that name
/// declared last in the first `above` bytes of `text`, the file's text up to the call: a helper
/// body declares its own `MEMBER`, so the same name means another member in the next function.
/// Where none is above, it is the first one below that is declared outside every function.
/// `None` for anything else: a parameter forwarded from a caller, or a `format!`.
fn label_named(argument: &str, text: &str, above: usize) -> Option<String> {
    let literal = |text: &str| -> Option<String> {
        let text = text.trim().trim_end_matches(';').trim();
        if let Some(raw) = text.strip_prefix("r\"") {
            return raw.strip_suffix('"').map(str::to_owned);
        }
        let plain = text.strip_prefix('"')?.strip_suffix('"')?;
        Some(plain.replace("\\\\", "\\"))
    };
    literal(argument).or_else(|| {
        let ident = argument.trim();
        let of_const = |ch: char| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_';
        if ident.is_empty() || !ident.chars().all(of_const) {
            return None;
        }
        let declared = format!("const {ident}: &str =");
        let (before, after) = text.split_at(above);
        let at = before.rfind(&declared).or_else(|| {
            let outside = |at: &usize| {
                let line = after[..*at].rsplit('\n').next().unwrap_or("");
                line.is_empty() || line.starts_with("pub")
            };
            let mut found = after.match_indices(&declared).map(|(at, _)| at);
            found.find(outside).map(|at| above + at)
        })?;
        literal(text[at + declared.len()..].split(';').next()?)
    })
}

/// The `Core\Class::member` a label names, or `None` for a label that is not a `Core` member,
/// such as `spawn script`.
fn member_of(label: &str) -> Option<(String, String)> {
    if !label.starts_with("Core\\") {
        return None;
    }
    let (class, member) = label.rsplit_once("::")?;
    Some((class.to_owned(), member.to_owned()))
}

/// One call to a door in shipped source: where it is, the name a failure gives the door, what it
/// asks, and the label its last argument names, when that is written on the call.
struct DoorCall {
    file: PathBuf,
    line: usize,
    door: String,
    asked: Vec<Cap>,
    label: Option<String>,
    /// The last argument as it is written, which is the member.
    member: Option<String>,
}

impl DoorCall {
    fn at(&self) -> String {
        format!("{}:{}", self.file.display(), self.line)
    }
}

/// Every call to a door in the shipped source under `dir`: a `capability::` function on `DOORS`,
/// `capability::require` and `capability::resolve_for` with the `Cap` they name, and each call on
/// `SPAWN_DOORS` and on `FORWARDERS`.
///
/// # Panics
///
/// For a call of those two whose capability is not written as `Cap::` on the call, outside a function
/// on `FORWARDERS`: nothing there says what it asks, so the scan would pass over it.
fn door_calls(dir: &Path) -> Vec<DoorCall> {
    let mut calls = Vec::new();
    for file in sources(dir) {
        let text = std::fs::read_to_string(&file).expect("a source file this crate compiled");
        let lines = shipped_lines(&text);
        for (index, (number, line)) in lines.iter().enumerate() {
            let rest_after = |open: usize| {
                std::iter::once(&line[open..])
                    .chain(lines[index + 1..].iter().map(|(_, line)| *line))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let above = || end_of_line(&text, *number);
            let mut from = 0;
            while let Some(found) = line[from..].find("capability::") {
                let start = from + found;
                from = start + "capability::".len();
                let name: String = line[from..]
                    .chars()
                    .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                    .collect();
                let open = from + name.len();
                if !line[open..].starts_with('(') {
                    continue;
                }
                let Some(args) = call_arguments(&rest_after(open + 1)) else {
                    continue;
                };
                let asked: Vec<Cap> = if name == "require" || name == "resolve_for" {
                    let named = args.get(1).and_then(|cap| cap.rsplit_once("Cap::"));
                    let Some(cap) = named.and_then(|(_, variant)| {
                        Cap::ALL
                            .iter()
                            .copied()
                            .find(|cap| format!("{cap:?}") == variant)
                    }) else {
                        let before = &text[..above()];
                        let inside = before.rfind("fn ").map_or("", |at| &before[at + 3..]);
                        assert!(
                            FORWARDERS.iter().any(|(forwarder, _)| {
                                inside
                                    .strip_prefix(forwarder)
                                    .is_some_and(|rest| rest.starts_with('('))
                            }),
                            "{}:{number}: `{name}` is called with a capability that is not written \
                             as `Cap::` here. Write it on the call, or add the function to \
                             `FORWARDERS`",
                            file.display(),
                        );
                        continue;
                    };
                    vec![cap]
                } else if let Some((_, caps)) = DOORS.iter().find(|(door, _)| *door == name) {
                    let access = args.get(2).map_or("", String::as_str);
                    match name.as_str() {
                        "open" if access.ends_with("Access::Read") => vec![Cap::FsRead],
                        "open"
                            if access.ends_with("Access::Write")
                                || access.ends_with("Access::Append") =>
                        {
                            vec![Cap::FsWrite]
                        }
                        _ => caps.to_vec(),
                    }
                } else {
                    continue;
                };
                calls.push(DoorCall {
                    file: file.clone(),
                    line: *number,
                    door: format!("the `{name}` door"),
                    asked,
                    label: args
                        .last()
                        .and_then(|last| label_named(last, &text, above())),
                    member: args.last().cloned(),
                });
            }
            for (forwarder, class) in FORWARDERS {
                let call = format!("{forwarder}(");
                let Some(found) = line.find(&call) else {
                    continue;
                };
                if line[..found].ends_with("fn ") {
                    continue;
                }
                let args = call_arguments(&rest_after(found + call.len()))
                    .expect("a call that closes in its file");
                let asked: Vec<Cap> = Cap::ALL
                    .iter()
                    .copied()
                    .filter(|cap| {
                        args.iter().any(|arg| {
                            arg.split(|ch: char| !ch.is_alphanumeric() && ch != ':')
                                .any(|word| word.ends_with(&format!("Cap::{cap:?}")))
                        })
                    })
                    .collect();
                let member = args
                    .last()
                    .and_then(|last| label_named(last, &text, above()));
                assert!(
                    !asked.is_empty() && member.is_some(),
                    "{}:{number}: a call to `{forwarder}` names its `Cap::` and its member",
                    file.display(),
                );
                calls.push(DoorCall {
                    file: file.clone(),
                    line: *number,
                    door: format!("`{forwarder}`"),
                    asked,
                    label: member.map(|member| format!("{class}::{member}")),
                    member: args.last().cloned(),
                });
            }
            for (door, name) in SPAWN_DOORS {
                let Some(found) = line.find(door) else {
                    continue;
                };
                if line[..found].ends_with("fn ") {
                    continue;
                }
                let Some(args) = call_arguments(&rest_after(found + door.len())) else {
                    continue;
                };
                calls.push(DoorCall {
                    file: file.clone(),
                    line: *number,
                    door: format!("`{name}`"),
                    asked: vec![Cap::ScriptSpawn],
                    label: args
                        .last()
                        .and_then(|last| label_named(last, &text, above())),
                    member: args.last().cloned(),
                });
            }
        }
    }
    calls
}

/// One function of the shipped source, as [`Forwarding`] reads it.
struct Function {
    /// The index of its file in [`Forwarding::files`].
    file: usize,
    /// The index of its first line in that file's lines.
    line: usize,
    name: String,
    /// The name of each parameter, `self` included.
    params: Vec<String>,
}

/// One file of the shipped source.
struct Source {
    path: PathBuf,
    module: String,
    text: String,
    lines: Vec<(usize, String)>,
}

/// Every function of a source tree and the calls between them, so the member a function takes from
/// its caller can be read at the calls that write it.
struct Forwarding {
    src: PathBuf,
    files: Vec<Source>,
    functions: Vec<Function>,
    /// Each name with a `(` after it: the file, the line and the column where the name starts.
    calls: HashMap<String, Vec<(usize, usize, usize)>>,
}

/// The name of the function a line declares, or `None` for a line that declares none.
fn declared_function(line: &str) -> Option<&str> {
    let (before, after) = line.split_once("fn ")?;
    let modifiers = before.split_whitespace().all(|word| {
        word.starts_with("pub")
            || word.ends_with(')')
            || matches!(
                word,
                "const" | "async" | "unsafe" | "extern" | "\"C\"" | "\"C-unwind\""
            )
    });
    let end = after.find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))?;
    (modifiers && end > 0).then(|| &after[..end])
}

/// The parameter names of a signature, from the text after the function's name. A comma inside
/// `<` and `>` parts no parameters, so the pieces of such a type are read as one.
fn parameter_names(signature: &str) -> Vec<String> {
    let mut angles = 0_i32;
    let mut previous = ' ';
    let open = signature.char_indices().find_map(|(at, ch)| {
        match ch {
            '<' => angles += 1,
            '>' if previous != '-' => angles -= 1,
            '(' if angles == 0 => return Some(at),
            _ => {}
        }
        previous = ch;
        None
    });
    let pieces = open
        .and_then(|open| call_arguments(&signature[open + 1..]))
        .unwrap_or_default();
    let (mut names, mut angles) = (Vec::new(), 0_i32);
    for piece in pieces {
        if angles == 0 {
            let name = piece.split(':').next().unwrap_or("").trim();
            let name = name.trim_start_matches(['&', ' ']);
            let name = name.rsplit(' ').next().unwrap_or(name);
            if !name.is_empty() {
                names.push(name.to_owned());
            }
        }
        for (at, ch) in piece.char_indices() {
            match ch {
                '<' => angles += 1,
                '>' if !piece[..at].ends_with('-') => angles -= 1,
                _ => {}
            }
        }
    }
    names
}

/// Every string literal in `text`, unescaped.
fn literals_in(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('"') {
        let raw = rest[..open].ends_with('r');
        let body = &rest[open + 1..];
        let mut escaped = false;
        let Some(close) = body.find(|ch: char| {
            let ends = ch == '"' && !escaped;
            escaped = ch == '\\' && !escaped && !raw;
            ends
        }) else {
            break;
        };
        found.push(if raw {
            body[..close].to_owned()
        } else {
            body[..close].replace("\\\\", "\\")
        });
        rest = &body[close + 1..];
    }
    found
}

impl Forwarding {
    fn of(src: &Path) -> Self {
        let all = sources(src);
        let tests = test_module_files(&all);
        let files: Vec<Source> = all
            .into_iter()
            .filter(|path| !tests.contains(path))
            .map(|path| {
                let text = std::fs::read_to_string(&path).expect("a source file of the crate");
                let lines = shipped_lines(&text)
                    .into_iter()
                    .map(|(number, line)| (number, line.to_owned()))
                    .collect();
                let module = module_of(&path, src);
                Source {
                    path,
                    module,
                    text,
                    lines,
                }
            })
            .collect();
        let mut functions = Vec::new();
        for (file, source) in files.iter().enumerate() {
            for (line, (_, text)) in source.lines.iter().enumerate() {
                let Some(name) = declared_function(text) else {
                    continue;
                };
                let at = text.find("fn ").expect("a declared function") + "fn ".len() + name.len();
                functions.push(Function {
                    file,
                    line,
                    name: name.to_owned(),
                    params: parameter_names(&Self::from_here(&source.lines, line, at)),
                });
            }
        }
        let mut calls: HashMap<String, Vec<(usize, usize, usize)>> = HashMap::new();
        for (file, source) in files.iter().enumerate() {
            for (line, (_, text)) in source.lines.iter().enumerate() {
                for (open, _) in text.match_indices('(') {
                    let name = text[..open]
                        .rsplit(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                        .next()
                        .unwrap_or("");
                    if !name.is_empty() {
                        let at = (file, line, open - name.len());
                        calls.entry(name.to_owned()).or_default().push(at);
                    }
                }
            }
        }
        Self {
            src: src.to_path_buf(),
            files,
            functions,
            calls,
        }
    }

    /// The function a line of a file is in, as `http/mod.rs::send`.
    fn place(&self, file: usize, line: usize) -> String {
        let path = self.files[file].path.strip_prefix(&self.src);
        let path = path.expect("a file under the source directory");
        let function = self.around(file, line).map_or("", |found| &found.name);
        format!("{}::{function}", path.to_string_lossy().replace('\\', "/"))
    }

    /// The file and the line of a door call.
    fn line_of(&self, call: &DoorCall) -> (usize, usize) {
        let mut files = self.files.iter();
        let file = files.position(|source| source.path == call.file);
        let file = file.expect("a door call in a shipped file");
        let mut lines = self.files[file].lines.iter();
        let line = lines.position(|(number, _)| *number == call.line);
        (file, line.expect("a door call on a shipped line"))
    }

    /// The text from the column `at` of a line on, 60 lines of it at most.
    fn from_here(lines: &[(usize, String)], line: usize, at: usize) -> String {
        std::iter::once(&lines[line].1[at..])
            .chain(
                lines[line + 1..]
                    .iter()
                    .take(60)
                    .map(|(_, text)| text.as_str()),
            )
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The function around a line of a file, or `None` for a line above the first one.
    fn around(&self, file: usize, line: usize) -> Option<&Function> {
        self.functions
            .iter()
            .filter(|function| function.file == file && function.line <= line)
            .max_by_key(|function| function.line)
    }

    /// Each call to `function`: its file, its line and its arguments, with one for `self` first
    /// where the function is a method called with a dot. A bare name counts in the function's own
    /// file and where a `use` line of the caller's file has it. A name behind `x::` counts where
    /// `x` is the function's module, `Self` or a type the function's file names. A name behind a
    /// dot counts in a file that names the function's top module or is in it. Two methods of one
    /// name and one number of parameters are not told apart there, so a caller of either counts
    /// for both.
    fn calls_to(&self, function: &Function) -> Vec<(usize, usize, Vec<String>)> {
        let home = &self.files[function.file];
        let own = home.module.rsplit("::").next().unwrap_or(&home.module);
        let top = home.module.split("::").next().unwrap_or(&home.module);
        let method = function.params.first().is_some_and(|first| first == "self");
        let mut found = Vec::new();
        for &(file, line, at) in self.calls.get(&function.name).into_iter().flatten() {
            let source = &self.files[file];
            let text = &source.lines[line].1;
            let before = &text[..at];
            let imported = || {
                source.text.split("use ").skip(1).any(|rest| {
                    rest.split(';').next().is_some_and(|path| {
                        let mut words = path.split(|ch: char| !(ch.is_alphanumeric() || ch == '_'));
                        let below =
                            source.module.starts_with(&home.module) && path.contains("super::");
                        (below || path.contains(&format!("{own}::")))
                            && words.any(|word| word == function.name)
                    })
                })
            };
            let dotted = before.ends_with('.');
            let counts = if dotted {
                let near = source.module.split("::").next() == Some(top);
                method && (near || source.text.contains(&format!("{top}::")))
            } else if let Some(path) = before.strip_suffix("::") {
                let owner = path
                    .rsplit(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                    .next()
                    .unwrap_or("");
                match owner {
                    "Self" | "self" => file == function.file,
                    "super" => source.module.starts_with(&home.module),
                    _ if owner.starts_with(char::is_uppercase) => {
                        ["struct ", "enum ", "trait ", "impl ", "for "]
                            .iter()
                            .any(|word| home.text.contains(&format!("{word}{owner}")))
                    }
                    _ => owner == own,
                }
            } else {
                !before.ends_with("fn ") && (file == function.file || imported())
            };
            if !counts {
                continue;
            }
            let rest = Self::from_here(&source.lines, line, at + function.name.len() + 1);
            let mut args = call_arguments(&rest).unwrap_or_default();
            if dotted {
                args.insert(0, "self".to_owned());
            }
            if args.len() == function.params.len() {
                found.push((file, line, args));
            }
        }
        found
    }

    /// Every label the expression `argument` can be at a line of a file. A parameter is read at
    /// each call of its function, a local variable at its `let`, `format!` with its names filled
    /// in, and a call of a function in the same file as every label that function writes. `seen`
    /// has the parameters being read, so a function that calls itself ends. An `Err` is a place
    /// where nothing written was found: its function, and what is there.
    fn labels(
        &self,
        file: usize,
        line: usize,
        argument: &str,
        seen: &mut Vec<(usize, usize, String)>,
    ) -> Vec<Result<String, (String, String)>> {
        let source = &self.files[file];
        let number = source.lines[line].0;
        let argument = argument.trim().trim_start_matches(['&', '*']).trim();
        let argument = argument.strip_suffix(".as_str()").unwrap_or(argument);
        let above = end_of_line(&source.text, number);
        if let Some(label) = label_named(argument, &source.text, above) {
            return vec![Ok(label)];
        }
        let unread = || {
            let short: String = argument.chars().take(60).collect();
            let at = format!("{}:{number}: `{short}`", source.path.display());
            vec![Err((self.place(file, line), at))]
        };
        if let Some(body) = argument.strip_prefix("format!(") {
            let Some(template) = literals_in(body).into_iter().next() else {
                return unread();
            };
            let mut labels = vec![Ok(template.clone())];
            for piece in template.split('{').skip(1) {
                let Some((name, _)) = piece.split_once('}') else {
                    continue;
                };
                let hole = format!("{{{name}}}");
                let values = self.labels(file, line, name, seen);
                labels = labels
                    .into_iter()
                    .flat_map(|label| match label {
                        Ok(label) if label.contains(&hole) => values
                            .iter()
                            .map(|value| value.clone().map(|value| label.replace(&hole, &value)))
                            .collect(),
                        other => vec![other],
                    })
                    .collect();
            }
            return labels;
        }
        let Some(function) = self.around(file, line) else {
            return unread();
        };
        if argument.contains(|ch: char| !(ch.is_alphanumeric() || ch == '_')) {
            let labels_in = |text: &str| -> Vec<_> {
                let written = literals_in(text).into_iter();
                let labels = written.filter(|label| member_of(label).is_some());
                labels.map(Ok).collect()
            };
            let mut written = labels_in(argument);
            let called = argument.split('(').next().unwrap_or("");
            if written.is_empty()
                && let Some(writes) = self
                    .functions
                    .iter()
                    .find(|found| found.file == file && found.name == called)
            {
                let body = Self::from_here(&source.lines, writes.line, 0);
                written = labels_in(body.split("\n}").next().unwrap_or(""));
            }
            return if written.is_empty() {
                unread()
            } else {
                written
            };
        }
        // The nearest `let` of the name above the line, inside the function.
        let written = format!("let {argument} = ");
        for at in (function.line..=line).rev() {
            let Some(found) = source.lines[at].1.find(&written) else {
                continue;
            };
            let value = Self::from_here(&source.lines, at, found + written.len());
            let value = value.split(";\n").next().unwrap_or("");
            return self.labels(file, at, value, seen);
        }
        let Some(position) = function.params.iter().position(|name| name == argument) else {
            return unread();
        };
        let key = (function.file, function.line, argument.to_owned());
        if seen.contains(&key) {
            return Vec::new();
        }
        let calls = self.calls_to(function);
        if calls.is_empty() {
            let at = format!(
                "{}:{}: nothing calls `{}` in a form this scan reads",
                source.path.display(),
                source.lines[function.line].0,
                function.name,
            );
            return vec![Err((self.place(file, function.line), at))];
        }
        seen.push(key);
        let labels = calls
            .into_iter()
            .flat_map(|(file, line, args)| self.labels(file, line, &args[position], seen))
            .collect();
        seen.pop();
        labels
    }
}

/// What a label says of the call it names: its class, its member where it has one, and the option
/// in a label such as `Core\X::y's` with the option behind it.
struct Named<'a> {
    class: &'a str,
    member: Option<&'a str>,
    option: Option<&'a str>,
}

/// Reads a label, or gives `None` for one that is not of `Core`, such as `spawn script`.
fn named(label: &str) -> Option<Named<'_>> {
    if !label.starts_with("Core\\") {
        return None;
    }
    let end = label
        .find(|ch: char| !(ch.is_alphanumeric() || ch == '\\'))
        .unwrap_or(label.len());
    let (class, rest) = label.split_at(end);
    let member = rest
        .strip_prefix("::")
        .and_then(|rest| rest.split(|ch: char| !ch.is_alphanumeric()).next());
    let option = rest
        .split_once("'s `")
        .and_then(|(_, option)| option.split('`').next());
    Some(Named {
        class,
        member,
        option,
    })
}

/// `rule:security/authority-is-the-enclosing-namespace`'s check is made while compiling, from the
/// row [`nvs_stdlib::cap::needs`] reads, and the door is made at run time, from the capability its
/// call names. The two have to agree: a door asking `fs.write` behind a member whose row says
/// `fs.read` would let a namespace granted only `fs.read` compile a call that writes, and the
/// operator's grant, which the door still asks, is the application's and not the namespace's.
///
/// The scan reads every call to a door in `nvs-stdlib`'s shipped source, and checks each member it
/// can be called for against that member's rows. A member forwarded from a caller, such as the one
/// of `http.rs`'s `pin`, is read by [`Forwarding`] at each call that writes it. A door that asks
/// for an option of the call is checked against `registry::OPTION_CAPABILITIES`. A call on
/// `ASKED_ELSEWHERE` is checked against what asked in the member's place, and a member the scan
/// cannot read fails unless `UNREAD` has its function.
///
/// `DOORS` and `NOT_DOORS` together are every function of `nvs_runtime::capability` that takes a
/// member, so a door added there fails here until it says what it asks.
#[test]
fn every_door_names_the_capability_its_member_declares() {
    let runtime = nvs_repo::path("crates/nvs-runtime/src/capability.rs");
    let runtime = std::fs::read_to_string(&runtime).expect("nvs-runtime's capability module");
    let shipped = shipped_lines(&runtime);
    for (at, line) in &shipped {
        let Some(name) = line.strip_prefix("pub fn ") else {
            continue;
        };
        let name: String = name
            .chars()
            .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
            .collect();
        let after = shipped
            .iter()
            .skip_while(|(number, _)| number < at)
            .map(|(_, line)| *line)
            .collect::<Vec<_>>()
            .join(" ");
        let signature = after.split('{').next().unwrap_or(&after);
        if signature.contains("member: &str") {
            assert!(
                DOORS.iter().any(|(door, _)| *door == name) || NOT_DOORS.contains(&name.as_str()),
                "`nvs_runtime::capability::{name}` takes a member and is in neither `DOORS` nor \
                 `NOT_DOORS`: say which capability it asks, or that it asks none"
            );
        }
    }

    let src = package().join("src");
    let forwarding = Forwarding::of(&src);
    let (mut checked, mut disagreeing) = (Vec::new(), Vec::new());
    let mut needed = vec![false; ASKED_ELSEWHERE.len()];
    let mut unread = vec![false; UNREAD.len()];
    for call in door_calls(&src) {
        let (file, line) = forwarding.line_of(&call);
        let place = forwarding.place(file, line);
        let labels = match (&call.label, &call.member) {
            (Some(label), _) => vec![Ok(label.clone())],
            (None, Some(member)) => forwarding.labels(file, line, member, &mut Vec::new()),
            (None, None) => Vec::new(),
        };
        let mut read = BTreeSet::new();
        for label in labels {
            match label {
                Ok(label) => {
                    read.insert(label);
                }
                Err((function, at)) => {
                    match UNREAD.iter().position(|(place, _)| *place == function) {
                        Some(entry) => unread[entry] = true,
                        None => disagreeing.push(format!(
                            "{}: {} is called with a member this scan cannot read, at {at}",
                            call.at(),
                            call.door,
                        )),
                    }
                }
            }
        }
        for label in read {
            let Some(name) = named(&label) else {
                continue;
            };
            let mut rows: Vec<Cap> = name.member.map_or_else(Vec::new, |member| {
                nvs_stdlib::cap::needs(name.class, member).collect()
            });
            rows.extend(
                nvs_stdlib::registry::OPTION_CAPABILITIES
                    .iter()
                    .filter(|(option, _, _)| name.option == Some(*option))
                    .map(|(_, _, cap)| *cap),
            );
            for cap in call.asked.iter().filter(|cap| !rows.contains(cap)) {
                let elsewhere = ASKED_ELSEWHERE.iter().position(|(at, class, instead)| {
                    let here = place == *at || place.starts_with(&format!("{at}::"));
                    here && *class == name.class
                        && match instead {
                            Instead::Opened(class, member) => {
                                nvs_stdlib::cap::needs(class, member).any(|row| row == *cap)
                            }
                            Instead::Operator(caps) => caps.contains(cap),
                        }
                });
                if let Some(entry) = elsewhere {
                    needed[entry] = true;
                    continue;
                }
                let declared = rows
                    .iter()
                    .map(|row| format!("`{}`", row.name()))
                    .collect::<Vec<_>>()
                    .join(", ");
                disagreeing.push(format!(
                    "{}: {} asks `{}` for `{label}`, and its rows say {}",
                    call.at(),
                    call.door,
                    cap.name(),
                    if declared.is_empty() {
                        "none"
                    } else {
                        &declared
                    },
                ));
            }
            checked.push(label);
        }
    }

    assert!(
        disagreeing.is_empty(),
        "a door asks a capability its member's rows in `registry::CAPABILITIES` do not name. The \
         checker reads the rows, so a namespace without that grant would compile the call \
         (rule:security/authority-is-the-enclosing-namespace). Add a row for it:\n{}",
        disagreeing.join("\n"),
    );

    let stale: Vec<&str> = ASKED_ELSEWHERE
        .iter()
        .map(|(place, _, _)| *place)
        .zip(needed)
        .chain(UNREAD.iter().map(|(place, _)| *place).zip(unread))
        .filter_map(|(place, used)| (!used).then_some(place))
        .collect();
    assert!(
        stale.is_empty(),
        "no door call needs these entries of `ASKED_ELSEWHERE` or `UNREAD`, so remove them: {stale:?}"
    );

    // The positive controls: a door with a literal member, one with a `const` one, one from a
    // directory module, and members read through one function, through several, through a `format!`
    // and through a function that writes the label. A scan that resolved none of them would pass by
    // checking nothing.
    for member in [
        r"Core\IO::open",
        r"Core\Net::listen",
        r"Core\Db::open",
        r"Core\Socket::upgrade",
        r"Core\Sse::upgrade",
        r"Core\Debug::startTrace",
        r"Core\Debug::startProfile",
        r"Core\Zip\Writer::finish",
        r"Core\IO::lines",
        r"Core\IO::writeStream",
        r"Core\Http\Client::get",
        r"Core\Http\Client::get's `connectTo`",
        r"Core\Imap\Folder::move",
        r"Core\Cache\Store::put",
        r"Core\Passkey::verifySignIn()",
    ] {
        assert!(
            checked.iter().any(|found| found == member),
            "the scan found no door call for `{member}`, so it no longer reads the calls it checks"
        );
    }
}

/// Each class in `CLASSES` with the path of the module that declares it, read off `classes.rs`.
/// `bun nv render` writes that file as one `crate::<module>::<CONST>,` line per class, in the
/// order of `CLASSES`.
fn class_modules() -> Vec<(&'static str, String)> {
    let text = std::fs::read_to_string(package().join("src").join("classes.rs"))
        .expect("the rendered class list");
    let modules: Vec<String> = text
        .lines()
        .filter_map(|line| {
            let path = line.trim().strip_prefix("crate::")?.strip_suffix(',')?;
            path.rsplit_once("::").map(|(module, _)| module.to_owned())
        })
        .collect();
    assert_eq!(
        modules.len(),
        nvs_stdlib::registry::CLASSES.len(),
        "`classes.rs` no longer has one `crate::<module>::<CONST>,` line per class"
    );
    nvs_stdlib::registry::CLASSES
        .iter()
        .map(|class| class.name)
        .zip(modules)
        .collect()
}

/// The module path of a source file under `src`: `http/stream.rs` and `http/stream/mod.rs` are
/// both `http::stream`.
fn module_of(file: &Path, src: &Path) -> String {
    let relative = file
        .strip_prefix(src)
        .expect("a file under the source directory")
        .with_extension("");
    let mut parts: Vec<String> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.last().is_some_and(|last| last == "mod") {
        parts.pop();
    }
    parts.join("::")
}

/// A reason for none in `registry::NEEDS_NONE` is checked, not trusted. The scan of
/// `every_door_names_the_capability_its_member_declares` fails here on two shapes of door call.
/// One names a member of a `NEEDS_NONE` class on the call. The other forwards its member from a
/// caller, in a module whose every class is in `NEEDS_NONE`. The label on the call's last argument
/// decides whose call it is. A `Core\X::y` label is that member's. Any other written label is a
/// construct's, such as `spawn script`, held to `CONSTRUCT_CAPABILITIES` with its backticks
/// trimmed, and not its module's classes'. A module counts the classes it
/// declares and those of the modules above it, so `http::socket` counts `Core\Http`. A forwarded
/// call in a module with a capability-bearing class is that class's, and the door test holds it
/// to that class's rows.
///
/// What this does not see is a door reached through a helper in another module, which is the
/// door test's: the helper's call names its member or sits in that module.
#[test]
fn no_class_with_a_reason_for_none_calls_a_door() {
    let src = package().join("src");
    let modules = class_modules();
    let none = |class: &str| {
        nvs_stdlib::registry::NEEDS_NONE
            .iter()
            .any(|(name, _)| *name == class)
    };
    let (mut calling, mut attributed) = (Vec::new(), 0_usize);
    for call in door_calls(&src) {
        // A label that is not a `Core` member is a construct's, such as `spawn script` in
        // `script.rs`, and `every_construct_that_reaches_a_door_names_its_capability` holds it.
        if call
            .label
            .as_deref()
            .is_some_and(|label| member_of(label).is_none())
        {
            continue;
        }
        if let Some((class, member)) = call.label.as_deref().and_then(member_of) {
            if none(&class) {
                calling.push(format!(
                    "{}: {} is called for `{class}::{member}`, and `{class}` is in `NEEDS_NONE`",
                    call.at(),
                    call.door,
                ));
            }
            continue;
        }
        let module = module_of(&call.file, &src);
        let owners: Vec<&str> = modules
            .iter()
            .filter(|(_, owner)| module == *owner || module.starts_with(&format!("{owner}::")))
            .map(|(class, _)| *class)
            .collect();
        if owners.is_empty() {
            continue;
        }
        attributed += 1;
        if owners.iter().all(|class| none(class)) {
            calling.push(format!(
                "{}: {} is called with a member from its caller, in module `{module}`, and every \
                 class it declares is in `NEEDS_NONE`: {}",
                call.at(),
                call.door,
                owners.join(", "),
            ));
        }
    }
    assert!(
        calling.is_empty(),
        "a class in `registry::NEEDS_NONE` reaches a door. Give its members rows in \
         `registry::CAPABILITIES` in place of the `NEEDS_NONE` row:\n{}",
        calling.join("\n"),
    );
    // The positive control: forwarded calls such as `http.rs`'s `pin` were placed in a module.
    // A scan that placed none would pass by checking nothing.
    assert!(
        attributed > 0,
        "no forwarded door call was placed in a class's module, so this scan checks nothing"
    );
}

/// A door call whose label is not a `Core` member is a language construct's, such as
/// `spawn script` in `nvs_runtime::host`. `registry::CONSTRUCT_CAPABILITIES` is where the checker
/// reads what it needs, so each such label has a row there naming every capability its door asks.
/// Without one, the construct compiles in a namespace that was never granted it. The scan reads
/// `nvs-stdlib` and `nvs-runtime`, the two crates a program's code runs in.
#[test]
fn every_construct_that_reaches_a_door_names_its_capability() {
    let mut calls = door_calls(&package().join("src"));
    calls.extend(door_calls(&nvs_repo::path("crates/nvs-runtime/src")));
    let (mut missing, mut found) = (Vec::new(), Vec::new());
    for call in &calls {
        let Some(label) = call.label.as_deref() else {
            continue;
        };
        if member_of(label).is_some() {
            continue;
        }
        // A refusal may print the construct as code, so `script.rs` passes it in backticks.
        let label = label.trim_matches('`');
        let needs: Vec<Cap> = nvs_stdlib::cap::construct_needs(label).collect();
        for cap in call.asked.iter().filter(|cap| !needs.contains(cap)) {
            missing.push(format!(
                "{}: {} asks `{}` for `{label}`, and `CONSTRUCT_CAPABILITIES` does not name it",
                call.at(),
                call.door,
                cap.name(),
            ));
        }
        found.push(label.to_owned());
    }
    assert!(
        missing.is_empty(),
        "a construct reaches a door with no row in `registry::CONSTRUCT_CAPABILITIES`, so the \
         checker holds it to no grant line (rule:security/authority-is-the-enclosing-namespace):\n{}",
        missing.join("\n"),
    );
    assert!(
        found.iter().any(|label| label == "spawn script"),
        "the scan found no door call for `spawn script`, so it no longer reads the calls it checks"
    );
}

/// `rule:security/a-path-is-not-a-url`'s closed door — a path is a filesystem path — asserted **by construction** rather
/// than by a blocklist of the schemes PHP shipped. `phar://` is not named as forbidden anywhere
/// below, because a rule that refused a roster of scheme names would be exactly the registry the
/// rule refuses to have: what is asserted is that nothing reads a scheme off a path at all.
///
/// Three claims, each total over what it sweeps. **The signature half:** a member that dispatched
/// on a scheme would have to take one, and no member of a path-taking class names a scheme, a
/// wrapper, a protocol or a URL in its signature column. **The implementation half:** those
/// classes' modules contain no `://` on any line a release build compiles. **The behavioural
/// half:** `php://filter/resource=registry.rs` names no file this crate has, at the launderer and
/// at the door alike.
///
/// What is path-taking is *derived*, not listed, and the **member** is the unit: a member with an
/// `fs.read`/`fs.write` row in [`nvs_stdlib::registry::CAPABILITIES`], plus all of `Core\Path`'s,
/// which has no row precisely because it touches nothing. Pure string algebra over paths is where a
/// textual scheme parse would hide, and no capability row can find it. A class is the unit for the
/// implementation half alone, where the subject is a module and not a signature.
///
/// The member rather than its class, because one class holds both: `Core\Response::sendFile`
/// reaches the filesystem and `Core\Response::redirect` names a destination the *peer* fetches,
/// which is a URL by `rule:security/a-path-is-not-a-url`'s own reading and carries the spelling
/// legitimately. Sweeping the class would refuse the one member on the other one's account.
///
/// The spellings this refuses are legitimate one class over, which is what makes the sweep a claim
/// about *paths* rather than a ban on a word: `Core\Uri` has a `scheme` member because a URI is its
/// subject, and `Core\Http::allowUrl` takes a URL because `rule:http-server/allow-url-pins-the-address`'s outbound door is where a URL
/// belongs. Neither takes a path.
///
#[test]
fn no_member_dispatches_on_a_uri_scheme() {
    const SPELLINGS: &[&str] = &["scheme", "wrapper", "protocol", "url", "uri"];

    /// Whether this member is one that opens a name — the row it has in the roster, which is the
    /// only machine-readable statement that a parameter of it is a path.
    fn opens_a_name(class: &str, member: &str) -> bool {
        nvs_stdlib::registry::CAPABILITIES
            .iter()
            .any(|(name, row, cap)| {
                *name == class && *row == member && matches!(cap, Some(Cap::FsRead | Cap::FsWrite))
            })
    }

    /// Whether this member's signature is swept — `Core\Path`'s whole roster is paths, and
    /// everywhere else the row is what says so.
    fn takes_a_path(class: &str, member: &str) -> bool {
        class == "Core\\Path" || opens_a_name(class, member)
    }

    let path_taking: Vec<_> = nvs_stdlib::registry::CLASSES
        .iter()
        .filter(|class| {
            class
                .members()
                .any(|member| takes_a_path(class.name, member.name))
        })
        .collect();

    // The positive control on the derivation itself: the class that reaches the filesystem and the
    // class that is nothing but paths are both in it, so neither half below sweeps an empty set.
    for expected in ["Core\\IO", "Core\\Path"] {
        assert!(
            path_taking.iter().any(|class| class.name == expected),
            "`{expected}` takes a path, so it is what this test is about; a run where it is not in \
             the derived set means the derivation has stopped finding the classes it is a claim over"
        );
    }

    // And the control on the unit, which is the half a class-wide sweep cannot state: the one class
    // holding a member of each kind has exactly one of them in the derived set.
    assert!(
        opens_a_name("Core\\Response", "sendFile"),
        "`Core\\Response::sendFile` is the body member that opens a file, so it is swept here; a \
         run where it is not means its `fs.read` row has gone and the sweep is no longer a claim \
         about it"
    );
    assert!(
        !opens_a_name("Core\\Response", "redirect"),
        "`redirect` names a destination the peer fetches and opens nothing, which is why it may \
         spell a URL; a row granting it the filesystem would make it a path member with a `url` \
         parameter, which is the shape this test exists to refuse"
    );

    for class in &path_taking {
        for member in class.members() {
            if !takes_a_path(class.name, member.name) {
                continue;
            }
            let names = std::iter::once(member.name).chain(member.names.iter().copied());
            for name in names {
                let lowered = name.to_ascii_lowercase();
                for spelling in SPELLINGS {
                    assert!(
                        !lowered.contains(spelling),
                        "`{}::{}` takes a path, and `{name}` names a {spelling}; `rule:security/a-path-is-not-a-url` \
                         refuses dispatch on the textual content of a path, so there is no \
                         argument for a member like this to read one from",
                        class.name,
                        member.name
                    );
                }
            }
        }
    }

    // And the contrast that keeps the sweep from being a ban on a word nobody writes: `Core\Uri`
    // holds the spelling, on the class whose subject is a URI and which touches no disk.
    let uri = nvs_stdlib::registry::CLASSES
        .iter()
        .find(|class| class.name == "Core\\Uri")
        .expect("`Core\\Uri` is the class a scheme belongs to");
    assert!(
        uri.members().any(|member| member.name == "scheme"),
        "a scheme is a URI's component and `Core\\Uri` is where it is read; a run where it is not \
         means the sweep above forbids a spelling the roster no longer contains"
    );

    // The implementation half. `://` is the structural spelling of a scheme prefix and not one
    // scheme's name — a bare `:` is not the pattern, because `Core\Path` parses a Windows drive
    // letter on every platform (see its module doc) and reads one legitimately.
    let src = package().join("src");

    /// The file under `src` that implements `class`.
    ///
    /// A nested class is written in one of three places and this scan has to
    /// read whichever it is: its own module under its parent's directory, its
    /// own module at the top, or its parent's module — which is where a class
    /// that is a *value* of another one usually lives, `Core\Http\Part` in
    /// `http.rs` being the case in hand. The first candidate that is there is
    /// the answer, and the first one named is what a failure reports.
    fn module_of(src: &Path, class: &str) -> std::path::PathBuf {
        let mut segments = class.split('\\').skip(1).map(str::to_ascii_lowercase);
        let first = segments.next().expect("a class name has a segment");
        let mut candidates = vec![
            src.join(format!("{first}.rs")),
            src.join(&first).join("mod.rs"),
        ];
        let mut directory = src.join(&first);
        for segment in segments {
            candidates.insert(0, directory.join(format!("{segment}.rs")));
            candidates.insert(1, src.join(format!("{segment}.rs")));
            directory = directory.join(&segment);
        }
        candidates
            .iter()
            .find(|candidate| candidate.is_file())
            .unwrap_or(&candidates[0])
            .clone()
    }

    for class in &path_taking {
        let file = module_of(&src, class.name);
        let text = std::fs::read_to_string(&file).unwrap_or_else(|error| {
            panic!(
                "`{}` is implemented by `{}`, which this scan has to read: {error}",
                class.name,
                file.display()
            )
        });
        // The same two conventions as `nvs_stdlib_reaches_the_os_only_through_the_gate` above, for
        // the same reasons: a `#[cfg(test)]` module is not in a released binary, and a comment
        // naming what is refused is this rule's own documentation.
        let shipped = text
            .lines()
            .take_while(|line| line.trim_start() != "#[cfg(test)]");
        for (number, line) in shipped.enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            assert!(
                !line.contains("://"),
                "{}:{} spells a URI scheme in a module whose subject is a path; `rule:security/a-path-is-not-a-url` is \
                 that a path naming one is a file with that name and nothing more",
                file.display(),
                number + 1
            );
        }
    }

    // The behavioural half, at the launderer every supplied path goes through. The pair is the
    // whole claim: the same trailing name resolves when it is a name, and does not when a scheme
    // is glued in front of it.
    let manifest = &package();
    let base = manifest.join("src");
    let mut ctx = ctx_reading(&[&canonical(manifest)]);
    let plain = within(&mut ctx, &base, "registry.rs").expect("a name inside the base");
    let dispatched = within(&mut ctx, &base, "php://filter/resource=registry.rs").ok();
    assert_ne!(
        dispatched.as_deref(),
        Some(plain.as_str()),
        "a member that read the scheme off `php://filter/resource=registry.rs` would have found \
         `registry.rs` behind the filter, which is the `php://filter` chain `rule:security/a-path-is-not-a-url` names. \
         Whether the odd file name is refused or resolved as the name it is, what it must never \
         resolve to is the file spelled after the scheme"
    );

    // And at the door, where the grant is compared: a granted root spelled inside a URL is text in
    // a file name, so it carries none of the grant it quotes.
    let caps = reading(&["/granted"]);
    assert!(caps.allows(Cap::FsRead, Scope::Path(Path::new("/granted/own")), &Fake));
    assert!(
        !caps.allows(
            Cap::FsRead,
            Scope::Path(Path::new("php://filter/resource=/granted/own")),
            &Fake
        ),
        "the grant is a prefix of a resolved path and never a substring of the argument; a URL \
         quoting a granted root is a relative name under whatever the process's directory is"
    );
}

fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).expect("this crate's own source directory") {
        let path = entry.expect("a readable directory entry").path();
        if path.is_dir() {
            found.extend(sources(&path));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
    found
}

/// `line` without the visibility in front of it: `pub`, or `pub(` with whatever scope it names, so a
/// `pub(super) mod tests;` is read as a test module just as a `pub(crate)` one is.
fn without_visibility(line: &str) -> &str {
    if let Some(scoped) = line.strip_prefix("pub(") {
        return scoped.split_once(") ").map_or(line, |(_, rest)| rest);
    }
    line.strip_prefix("pub ").unwrap_or(line)
}

/// The files among `files` that hold a test module declared as `#[cfg(test)]` and then
/// `mod name;`, which only a test build compiles. `a.rs` declares `a/name.rs`, and `lib.rs` or
/// `mod.rs` declares `name.rs` beside it, or `name/mod.rs` in either case. A file such a module
/// declares in turn is still scanned.
///
/// A test module written inline, `#[cfg(test)]` and then `mod tests {`, may declare files of its
/// own with `mod child;`. Each is in `tests/` under the same base, and only a test build compiles
/// it, so it is named too. The scan stops at that module, so every `mod child;` after its first
/// line is inside it.
fn test_module_files(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(file).expect("a source file this crate compiled");
        let lines: Vec<&str> = text.lines().collect();
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let dir = file.parent().expect("a source file has a directory");
        let base = if stem == "lib" || stem == "mod" {
            dir.to_path_buf()
        } else {
            dir.join(stem)
        };
        let declared = |line: &str| -> Option<String> {
            let line = without_visibility(line.trim());
            line.strip_prefix("mod ")
                .and_then(|n| n.strip_suffix(';'))
                .map(str::to_owned)
        };
        for at in 0..lines.len().saturating_sub(1) {
            if lines[at].trim_start() != "#[cfg(test)]" {
                continue;
            }
            if let Some(name) = declared(lines[at + 1]) {
                found.push(base.join(format!("{name}.rs")));
                found.push(base.join(&name).join("mod.rs"));
                continue;
            }
            let opening = without_visibility(lines[at + 1].trim());
            let Some(inline) = opening
                .strip_prefix("mod ")
                .and_then(|n| n.strip_suffix(" {"))
            else {
                continue;
            };
            for line in &lines[at + 2..] {
                if let Some(child) = declared(line) {
                    found.push(base.join(inline).join(format!("{child}.rs")));
                    found.push(base.join(inline).join(&child).join("mod.rs"));
                }
            }
        }
    }
    found
}

/// A canonicalizer with one symlink in it, and nothing else — see this file's own module doc for
/// why the symlink half of `rule:security/path-scope-canonicalise-then-prefix` is asserted against
/// a fake and the `..` half is not.
struct Fake;

impl Files for Fake {
    fn canonical(&self, path: &Path) -> Result<PathBuf, String> {
        if path == Path::new("/granted/link") {
            return Ok(PathBuf::from("/elsewhere/secret"));
        }
        Ok(path.to_path_buf())
    }

    fn trust(&self, _path: &Path) -> Result<PathBuf, nvs_config::trust::Untrusted> {
        unreachable!("a capability check canonicalizes and never asks about ownership")
    }

    fn read(&self, _path: &Path) -> Result<String, String> {
        unreachable!("a capability check reads no bytes")
    }

    fn read_bytes(&self, _path: &Path) -> Result<Vec<u8>, String> {
        unreachable!("a capability check reads no bytes")
    }

    fn exposure(&self, _path: &Path) -> Option<String> {
        unreachable!("a capability check reads no bytes")
    }

    fn list(&self, _dir: &Path) -> Result<Vec<PathBuf>, String> {
        unreachable!("a capability check lists no directory")
    }

    fn exists(&self, _path: &Path) -> bool {
        unreachable!("a capability check asks the canonicalizer, which answers for absence too")
    }
}

/// `Core\IO\File`, as the registry spells it. The constant itself is
/// `pub(crate)`, so a test outside the crate names it the way a program does.
const FILE: &str = r"Core\IO\File";

/// `Core\IO::FileMode`, likewise.
const FILE_MODE: &str = r"Core\IO::FileMode";

#[test]
fn an_open_file_is_an_object_and_never_a_resource() {
    // What separates an object from a `resource` is not that
    // `open` answers something with a name — a `resource` has a type name too —
    // but that every operation on it is reached *through* it. PHP's handle is
    // an integer passed back to `fread`, `fgets`, `fwrite`, `fseek` and
    // `flock`, each of which re-checks it, and each of which will take any
    // other resource just as happily.
    let io = nvs_stdlib::registry::class(r"Core\IO").expect("`Core\\IO` is registered");
    let open = io
        .methods
        .iter()
        .find(|method| method.name == "open")
        .expect("the handle's opener is a member");
    assert!(
        matches!(open.return_ty, nvs_stdlib::registry::CoreTy::Instance(name) if name == FILE),
        "`open` answers a named class rather than an integer with a tag on it"
    );

    let file = nvs_stdlib::registry::class(FILE).expect("`Core\\IO\\File` is registered");
    assert!(
        !file.slots.is_empty() && !file.instance.is_empty(),
        "an open file has state and members over it — {} slot(s), {} member(s)",
        file.slots.len(),
        file.instance.len()
    );
    assert!(
        file.methods.is_empty(),
        "every member of this class takes the handle as its receiver, so none of them is static"
    );

    // The invariant the sweep is for, and the one a member added later would
    // break without any single row looking wrong: **an operation on an open
    // file is reached through it.** That is `fread($handle, 8)` refused as a
    // shape, across the whole library rather than at the one place a reviewer
    // thought to look.
    //
    // `rule:core-api/a-lifetime-is-an-object` admits a reader that neither
    // opens nor closes the handle and lives on the class owning a *grammar*,
    // and this is the roster of them: `crates/nvs-stdlib/src/csv.rs`'s own
    // decision section argues the one entry, and a second format that reads
    // incrementally joins it here rather than growing a member on
    // `Core\IO\File`. Nothing on this list may open, close or position a
    // handle — those are members of the object, which is what the rest of this
    // case pins.
    const READERS: &[&str] = &[r"Core\Csv::rows"];

    let mut takers = Vec::new();
    for class in nvs_stdlib::registry::CLASSES {
        for method in class.methods.iter().chain(class.instance) {
            let takes_a_handle = method.params.iter().any(|param| {
                matches!(param, nvs_stdlib::registry::CoreTy::Instance(name) if *name == FILE)
            });
            let named = format!("{}::{}", class.name, method.name);
            if takes_a_handle && !READERS.contains(&named.as_str()) {
                takers.push(named);
            }
        }
    }
    assert!(
        takers.is_empty(),
        "an open file is operated on through its own members, never handed to one: {takers:?}"
    );

    // And a program cannot fabricate one: there is no constructor, so the only
    // thing that produces a handle is the door that checked the capability.
    assert!(
        nvs_stdlib::registry::constructor_of(FILE).is_none(),
        "`new Core\\IO\\File()` would be a handle nothing had granted"
    );
}

#[test]
fn a_file_mode_is_an_enum_and_never_a_string() {
    // The registry half first: `open`'s second parameter is
    // the enum, so `Core\IO::open($p, "r+b")` is refused by `E0401` before the
    // program runs rather than by a parser inside the member.
    let io = nvs_stdlib::registry::class(r"Core\IO").expect("`Core\\IO` is registered");
    let open = io
        .methods
        .iter()
        .find(|method| method.name == "open")
        .expect("the handle's opener is a member");
    assert!(
        matches!(open.params[1], nvs_stdlib::registry::CoreTy::Enum(name) if name == FILE_MODE),
        "the mode is a case of a closed enum and not text of any classification"
    );

    let mode = nvs_stdlib::registry::ENUMS
        .iter()
        .find(|declared| declared.name == FILE_MODE)
        .expect("`Core\\IO::FileMode` is registered");
    let names: Vec<&str> = mode.cases.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        ["Read", "Write", "Append", "ReadWrite"],
        "four cases replace `fopen`'s twelve spellings, and `b`/`t` is not an axis at all"
    );

    // The half a registry assertion cannot reach: each case has to *do*
    // something different to the file, or the enum would be four names for one
    // behaviour. Asserted at the door rather than through the member, because
    // what the case selects is a `capability::Access` and the member adds
    // nothing to it.
    let dir = nvs_repo::scratch("file-mode-cases");
    let path = dir.join("note.txt");
    std::fs::write(&path, b"first\n").expect("the starting content");
    let ctx = ctx_reading_and_writing(&[&canonical(&dir)]);
    let opened = |access| {
        nvs_runtime::capability::open(&ctx, &path, access, "Core\\IO::open")
            .expect("both capabilities are granted under this root")
    };

    // `Append` keeps what is there and writes past it.
    {
        use std::io::Write;
        let mut handle = opened(nvs_runtime::capability::Access::Append);
        handle.write_all(b"second\n").expect("the append");
    }
    assert_eq!(
        std::fs::read(&path).expect("the file"),
        b"first\nsecond\n",
        "`Append` adds and never replaces"
    );

    // `ReadWrite` creates nothing here and empties nothing either — it is
    // `fopen`'s `c+` and not its `w+`, which is the whole reason the other `+`
    // forms are not cases.
    drop(opened(nvs_runtime::capability::Access::ReadWrite));
    assert_eq!(
        std::fs::read(&path).expect("the file"),
        b"first\nsecond\n",
        "`ReadWrite` truncates nothing"
    );

    // `Write` empties it, and does so on the open rather than on the first
    // write — a caller that opened and then decided not to write has already
    // changed the file.
    drop(opened(nvs_runtime::capability::Access::Write));
    assert!(
        std::fs::read(&path).expect("the file").is_empty(),
        "`Write` truncates when the handle is made"
    );

    // `Read` on a name that is not there is the one case that refuses rather
    // than creating, which is what makes it different from the three above.
    let missing = dir.join("never-written.txt");
    let _ = std::fs::remove_file(&missing);
    nvs_runtime::capability::open(
        &ctx,
        &missing,
        nvs_runtime::capability::Access::Read,
        "Core\\IO::open",
    )
    .expect_err("`Read` opens what is there and creates nothing");

    // And `ReadWrite` on the same name does create it, which is the pair of
    // that refusal asserted from the other side.
    drop(
        nvs_runtime::capability::open(
            &ctx,
            &missing,
            nvs_runtime::capability::Access::ReadWrite,
            "Core\\IO::open",
        )
        .expect("`ReadWrite` creates what is not there"),
    );
    assert!(missing.exists(), "`ReadWrite` created it");
    let _ = std::fs::remove_file(&missing);
}

/// A context granting `fs.read` **and** `fs.write` under `roots`, which is what
/// a mode-by-mode test needs: [`ctx_reading`] would make every writing case
/// refuse for the wrong reason.
fn ctx_reading_and_writing(roots: &[&str]) -> nvs_runtime::Ctx {
    let listed: Vec<String> = roots.iter().map(|&root| root.to_owned()).collect();
    let mut caps = Capabilities {
        fs: Some(CapFs {
            read: Some(Setting::List(listed.clone())),
            write: Some(Setting::List(listed)),
        }),
        ..Capabilities::default()
    };
    caps.canonicalize(&Disk);
    let mut ctx = nvs_runtime::Ctx::buffered();
    ctx.set_config(std::sync::Arc::new(nvs_config::Snapshot {
        config: nvs_config::tree::Config {
            capabilities: Some(caps),
            ..nvs_config::tree::Config::default()
        },
        ..nvs_config::Snapshot::default()
    }));
    ctx
}

/// `Core\Cap::has($capability)` as the member itself rather than as a re-derivation of it, driven
/// the way a program drives it — [`within`] above takes the same route for the same reason.
/// Its prepared word lists every capability, which is what a call in the application's own code
/// is handed.
fn has(ctx: &mut nvs_runtime::Ctx, capability: &str) -> bool {
    let word = nvs_stdlib::cap::PREPARED_GRANTS
        | i64::from(nvs_stdlib::cap::grants_mask(Cap::ALL.iter().copied()));
    let args = [
        nvs_runtime::Value::int(word),
        nvs_runtime::Value::text(capability),
    ];
    let held = nvs_runtime::call(nvs_stdlib::cap::nvs_core_cap_has::HELPER, ctx, &args)
        .expect("the query reports and never throws, whatever it is handed")
        .as_bool()
        .expect("`Core\\Cap::has` answers a `bool`");
    release_all(args);
    held
}

/// The query answers `true` for exactly the names the grant table holds, counted over the whole
/// roster rather than read off one line: a member reporting the *block* rather than the key, or
/// falling back to a default, agrees with one line here and with no arrangement of all of them.
/// The keys a default opens with nothing written (`script.spawn`, `net.connect`, `process.exec`
/// and `env`) are written empty or `false`, so the one written grant is the only `true`.
///
/// The second half is the arm no `.nvst` case can reach. A **written** name outside the roster is
/// `E0616` before the program runs, so what arrives at run time is a computed one, and a program
/// branching on it is deciding whether it may proceed — where a throw is the wrong shape and `true`
/// the wrong answer. The third is the agreement between those two halves: every name the compiler
/// admits is a name this member knows, so neither gate is wider than the other.
// covers: Core\Cap::has
#[test]
fn a_capability_query_answers_true_for_exactly_the_granted_names() {
    let none = || Some(Setting::List(Vec::new()));
    let mut ctx = ctx_with(Capabilities {
        script: Some(CapScript { spawn: none() }),
        net: Some(CapNet {
            connect: none(),
            ..CapNet::default()
        }),
        process: Some(CapProcess { exec: none() }),
        env: Some(Setting::Bool(false)),
        ..reading(&["."])
    });
    let granted: Vec<&str> = Cap::ALL
        .iter()
        .filter(|cap| has(&mut ctx, cap.name()))
        .map(|cap| cap.name())
        .collect();
    assert_eq!(
        granted,
        ["fs.read"],
        "one grant is written, so one of the {} roster names may answer `true`",
        Cap::ALL.len()
    );

    for name in ["", "fs.delete", "network.connect", "FS.READ", "fs.read "] {
        assert!(
            !has(&mut ctx, name),
            "`{name}` is not a capability, so nothing holds it"
        );
    }

    for cap in Cap::ALL {
        assert!(
            nvs_stdlib::cap::is_capability(cap.name()),
            "`{}` is granted in a configuration file, so a program may name it",
            cap.name()
        );
    }
}
