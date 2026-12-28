//! `rule:config/ini-set-is-core-config-set` and `rule:config/set-changes-only-listed-keys`: what one request may move, how far, and how far that move reaches.
//!
//! The cases `rule:config/ini-set-is-core-config-set` names in one sentence are here under its own words, because
//! invisibility to the next request on the same core is the one a shared mutable registry passes
//! every other test while getting wrong. It is asked of two `Request`s built from **one**
//! `Arc<Snapshot>`, which is exactly what two requests on a core hold.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use nvs_config::capability::{Cap, Scope};
use nvs_config::directive::DIRECTIVES;
use nvs_config::resolve::{Files, Roots, resolve};
use nvs_config::settable::{How, SETTABLE};
use nvs_config::snapshot::Snapshot;
use nvs_config::trust::Untrusted;
use nvs_config::{Request, Setting};
use nvs_diagnostics::SourceMap;

/// A path written with `/` separators, the way a rule writes one, as a path the host spells its own way.
fn p(path: &str) -> PathBuf {
    path.split('/').collect()
}

/// One `nvs.toml` and nothing else — every case here is about what a request does with a tree,
/// never about how the tree was assembled.
struct One(String);

impl Files for One {
    fn trust(&self, path: &Path) -> Result<PathBuf, Untrusted> {
        self.canonical(path).map_err(Untrusted::Unreadable)
    }

    fn canonical(&self, path: &Path) -> Result<PathBuf, String> {
        let mut out = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                other => out.push(other.as_os_str()),
            }
        }
        if out == p("nvs.toml") {
            Ok(out)
        } else {
            Err("no such file".to_string())
        }
    }

    fn read(&self, path: &Path) -> Result<String, String> {
        self.canonical(path).map(|_| self.0.clone())
    }

    fn read_bytes(&self, path: &Path) -> Result<Vec<u8>, String> {
        self.read(path).map(String::into_bytes)
    }

    fn exposure(&self, _path: &Path) -> Option<String> {
        None
    }

    fn list(&self, _dir: &Path) -> Result<Vec<PathBuf>, String> {
        Ok(vec![p("nvs.toml")])
    }

    fn exists(&self, path: &Path) -> bool {
        self.canonical(path).is_ok()
    }
}

/// The snapshot `text` produces for `nvs.toml` itself, panicking with the refusal when there is
/// none.
fn snapshot_of(text: &str) -> Arc<Snapshot> {
    let files = One(text.to_string());
    let mut sources = SourceMap::new();
    let resolved = resolve(&Roots::Files(vec![p("nvs.toml")]), &mut sources, &files)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes));
    Snapshot::build(&resolved, &p("nvs.toml"), &files)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes))
}

/// `examples/config.nvs`'s own bound, and the repository's own `nvs.toml` in miniature: a default
/// the request starts at and a ceiling the operator kept above it.
const BOUNDED: &str = "\
[limits]
memory = \"256M\"

[limits.hard]
memory = \"512M\"
";

/// `rule:config/set-changes-only-listed-keys`: `[limits]` states the **default**, and a request may move above it for itself as far
/// as the ceiling.
#[test]
fn config_set_above_the_default_takes_effect() {
    let mut request = Request::new(snapshot_of(BOUNDED));

    assert_eq!(request.get("memory").as_deref(), Some("256M"));
    assert!(request.set("memory", "512M"));
    assert_eq!(request.get("memory").as_deref(), Some("512M"));
}

/// The second clause: above the `[limits.hard]` ceiling it is `false` **and the previous value is
/// still there** — a refusal that half-applied would pass a test asserting only the `false`.
#[test]
fn config_set_above_the_hard_ceiling_returns_false_with_the_previous_value_intact() {
    let mut request = Request::new(snapshot_of(BOUNDED));

    assert!(request.set("memory", "512M"));
    assert!(!request.set("memory", "1G"));
    assert_eq!(request.get("memory").as_deref(), Some("512M"));

    // And from the file's own value, so the "previous" that survives is whatever was in force and
    // not just the one an earlier `set` wrote.
    let mut fresh = Request::new(snapshot_of(BOUNDED));
    assert!(!fresh.set("memory", "1G"));
    assert_eq!(fresh.get("memory").as_deref(), Some("256M"));
}

/// Every key of `[limits.hard]` bounds its own limit: `set` takes a value at the written ceiling and
/// refuses the first one above it, which leaves the value from before.
#[test]
fn every_written_hard_ceiling_bounds_its_own_key() {
    // (the key, the value in force, the ceiling, the first value above it)
    let bounded = [
        ("memory", "256M", "512M", "513M"),
        ("cpu_time", "1s", "3s", "4s"),
        ("wall_time", "2s", "5s", "6s"),
        ("max_tasks", "8", "16", "17"),
        ("max_output", "1M", "2M", "3M"),
        ("request_body", "4M", "6M", "7M"),
        ("upload_total", "10M", "20M", "21M"),
        ("max_multipart_parts", "30", "40", "41"),
        ("max_regex_steps", "1000", "2000", "2001"),
    ];
    // A count is a TOML integer, and a size or a time is a string.
    let line = |key: &str, value: &str| {
        if value.bytes().all(|byte| byte.is_ascii_digit()) {
            format!("{key} = {value}\n")
        } else {
            format!("{key} = \"{value}\"\n")
        }
    };
    let mut text = String::from("[limits]\n");
    for (key, value, _, _) in bounded {
        text.push_str(&line(key, value));
    }
    text.push_str("\n[limits.hard]\n");
    for (key, _, ceiling, _) in bounded {
        text.push_str(&line(key, ceiling));
    }

    let mut request = Request::new(snapshot_of(&text));
    for (key, value, ceiling, above) in bounded {
        assert!(!request.set(key, above), "`{key}` took `{above}`");
        assert_eq!(request.get(key).as_deref(), Some(value), "`{key}`");
        assert!(request.set(key, ceiling), "`{key}` refused `{ceiling}`");
        assert!(!request.set(key, above), "`{key}` took `{above}`");
        assert_eq!(request.get(key).as_deref(), Some(ceiling), "`{key}`");
    }

    for row in nvs_config::defaults::DEFAULTS {
        if let Some(key) = row.key.strip_prefix("limits.hard.") {
            assert!(
                bounded.iter().any(|(bounded, ..)| *bounded == key),
                "`{}` has no row above",
                row.key
            );
        }
    }
}

/// The third clause, and the one the shape has to answer rather than the code: two requests on one
/// core hold two [`Request`]s over **one** `Arc<Snapshot>`, so a `set` that reached the snapshot
/// would be visible here.
#[test]
fn config_set_is_invisible_to_the_next_request_on_the_same_core() {
    let published = snapshot_of(BOUNDED);
    let mut first = Request::new(Arc::clone(&published));
    let next = Request::new(Arc::clone(&published));

    assert!(first.set("memory", "512M"));

    assert_eq!(first.get("memory").as_deref(), Some("512M"));
    assert_eq!(next.get("memory").as_deref(), Some("256M"));
    assert_eq!(
        published
            .config
            .limits
            .as_ref()
            .and_then(|l| l.memory.clone()),
        Some(Setting::Text("256M".to_string())),
    );
}

/// `restore` is `ini_restore`: it drops what this request set and leaves the file's value, and a
/// name never set is not an error.
#[test]
fn restore_drops_only_what_this_request_set() {
    let mut request = Request::new(snapshot_of(BOUNDED));

    assert!(request.set("memory", "512M"));
    request.restore("memory");
    assert_eq!(request.get("memory").as_deref(), Some("256M"));

    request.restore("wall_time");
    assert_eq!(request.get("wall_time"), None);
}

/// A key `SETTABLE` does not list is refused whatever its value (`rule:config/set-changes-only-listed-keys`): the allowlist
/// answers *who may set it* before any ceiling is consulted, so the ceiling of the ceiling is not a question.
#[test]
fn an_unlisted_key_is_not_settable_by_a_request() {
    let mut request = Request::new(snapshot_of(BOUNDED));

    assert!(!request.set("limits.hard.memory", "16M"));
    assert!(!request.set("opcache.file_cache_dir", "/tmp"));
    assert_eq!(request.get("limits.hard.memory").as_deref(), Some("512M"));
}

/// A value that does not spell its unit is refused even where no ceiling bounds it — `get` would
/// otherwise answer with something the boot path would have refused out of the file.
#[test]
fn a_value_that_is_not_a_quantity_is_refused() {
    let mut request = Request::new(snapshot_of(
        "[limits]\nmemory = \"256M\"\n\n[limits.hard]\nmemory = false\n",
    ));

    assert!(!request.set("memory", "later"));
    assert!(request.set("memory", "1G"), "no ceiling bounds this tree");
    assert_eq!(request.get("memory").as_deref(), Some("1G"));
}

/// `rule:errors/debug-dump` and `rule:testing/writing-a-debug-record-to-disk-is-its-own-gate`: a
/// request may turn `[debug] inline` and `[debug] store` off for itself and never on, so `false`
/// is taken under a file that writes `true`, and `true` is refused even after it, which leaves the
/// flag off until `restore`.
#[test]
fn a_tightening_flag_takes_false_and_never_true() {
    let flags: Vec<&str> = SETTABLE
        .iter()
        .filter(|row| row.how == How::OffOnly)
        .map(|row| row.key)
        .collect();
    assert_eq!(flags, ["debug.inline", "debug.store"]);
    for key in flags {
        let (block, leaf) = key.split_once('.').expect("a dotted key");
        let mut request = Request::new(snapshot_of(&format!("[{block}]\n{leaf} = true\n")));

        for widening in ["true", "True", "1", "on", "yes", "0", "off", ""] {
            assert!(!request.set(key, widening), "`{key}` took `{widening}`");
        }
        assert_eq!(request.get(key).as_deref(), Some("true"), "`{key}`");
        assert!(request.set(key, "false"), "`{key}` refused `false`");
        assert_eq!(request.get(key).as_deref(), Some("false"), "`{key}`");
        assert!(!request.set(key, "true"), "`{key}` was turned back on");
        assert_eq!(request.get(key).as_deref(), Some("false"), "`{key}`");
        request.restore(key);
        assert_eq!(request.get(key).as_deref(), Some("true"), "`{key}`");
    }
    let mut request = Request::new(snapshot_of("[debug]\nstore = true\n"));
    assert!(request.debug_store());
    assert!(request.set("debug.store", "false"));
    assert!(!request.debug_store());
}

/// A name no registry row governs is refused rather than stored: `Core\Config` is the directive
/// registry's surface and not a per-request string map.
#[test]
fn a_name_no_directive_governs_is_refused() {
    let mut request = Request::new(snapshot_of(BOUNDED));

    assert!(!request.set("nothing.like.this", "1"));
    assert_eq!(request.get("nothing.like.this"), None);
}

/// A name a request-settable row governs is refused when it is not a leaf key the file may write:
/// the row's block itself, a key the block does not have, and a key one segment past a real one.
/// No reader asks for any of them, so storing one would change nothing and still answer `true`.
#[test]
fn a_name_a_settable_row_governs_that_is_not_a_key_is_refused() {
    let mut request = Request::new(snapshot_of(BOUNDED));

    for name in [
        "log",
        "log.x",
        "log.target\0",
        "limits",
        "limits.bogus",
        "limits..memory",
        "http",
        "http.bogus",
        "http.client.socket.bogus",
        "deferred.deadline.x",
        "mode.default.x",
    ] {
        assert!(!request.set(name, "/"), "`{name}` is not a key");
        assert_eq!(request.get(name), None, "`{name}` was stored");
    }
    assert!(
        request.set("log.format", "text"),
        "a key in a settable block"
    );
    assert_eq!(request.get("log.format").as_deref(), Some("text"));
}

/// `Core\Config::all()`: every leaf by dotted name, with the overlay folded over it — and the bare name a
/// `set` used resolving to the same `limits.memory` the file wrote.
#[test]
fn all_is_every_leaf_by_dotted_name_with_the_overlay_over_it() {
    let mut request = Request::new(snapshot_of(BOUNDED));
    assert!(request.set("memory", "384M"));

    let all = request.all();
    assert_eq!(all.get("limits.memory").map(String::as_str), Some("384M"));
    assert_eq!(
        all.get("limits.hard.memory").map(String::as_str),
        Some("512M"),
    );
}

/// Values cross as text however the file typed them (`rule:config/ini-set-is-core-config-set`), so
/// an integer directive answers with
/// the way TOML spells it rather than with nothing.
#[test]
fn a_typed_directive_crosses_as_the_text_it_was_written_as() {
    let request = Request::new(snapshot_of(
        "[limits]\nmax_tasks = 64\n\n[log]\nlevel = \"warn\"\n",
    ));

    assert_eq!(request.get("max_tasks").as_deref(), Some("64"));
    assert_eq!(request.get("log.level").as_deref(), Some("warn"));
}

/// Whether `text` is refused as a whole configuration, without panicking when it is.
fn boot_refuses(text: &str) -> bool {
    let files = One(text.to_string());
    let mut sources = SourceMap::new();
    resolve(&Roots::Files(vec![p("nvs.toml")]), &mut sources, &files).is_err()
}

/// `rule:http-server/cors-is-closed-until-origins-are-named` and `rule:http-server/cookies-are-secure-httponly-and-lax`, as the **agreement**
/// `rule:http-server/a-wildcard-origin-with-credentials-is-refused` asks for: each pair is refused at
/// boot with the line named and at runtime by `Core\Config::set` returning `false`.
///
/// This is the case that needs one implementation rather than two. It never asserts what either
/// mechanism answered — it asserts they answered the **same**, over a table of assignments, so a
/// second copy of the condition that drifts in either direction fails here while each half still
/// looks right on its own. Each row is a tree that boots, the key a request then moves, and the
/// value that makes the pair meaningless; the same value written into the file must refuse the boot
/// exactly when `set` refuses it.
#[test]
fn the_same_two_refusals_come_from_config_set_as_from_the_boot() {
    // The row's own line is written out twice rather than appended to the block, because `rule:config/a-duplicate-key-is-an-error-and-so-is-an-unknown-one`
    // still refuses a key set twice **in one file**: an appended override would refuse the boot
    // as a duplicate and the two mechanisms would agree for a reason that has nothing to do with
    // `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`.
    //
    // (the block without the key, the line it starts at, the key, the value moved to, that line)
    let moves = [
        // `rule:http-server/a-wildcard-origin-with-credentials-is-refused`. The wildcard is in the
        // block, because a request cannot set a list.
        (
            "[http.cors]\norigins = [\"*\"]\n",
            "credentials = false",
            "http.cors.credentials",
            "true",
            "credentials = true",
        ),
        (
            "[http.cors]\norigins = [\"https://app.example\"]\n",
            "credentials = true",
            "http.cors.credentials",
            "false",
            "credentials = false",
        ),
        (
            "[http.cors]\norigins = [\"https://app.example\"]\n",
            "credentials = false",
            "http.cors.credentials",
            "true",
            "credentials = true",
        ),
        // The origin a sandboxed frame of any site sends, from either key.
        (
            "[http.cors]\norigins = [\"null\"]\n",
            "credentials = false",
            "http.cors.credentials",
            "true",
            "credentials = true",
        ),
        (
            "[http.cors]\ncredentials = true\n",
            "origins = [\"https://app.example\"]",
            "http.cors.origins",
            "null",
            "origins = [\"null\"]",
        ),
        // A `;` would add an attribute to every cookie, the session cookie too.
        (
            "[http.cookies]\n",
            "path = \"/\"",
            "http.cookies.path",
            "/; Domain=example.com",
            "path = \"/; Domain=example.com\"",
        ),
        (
            "[http.cookies]\n",
            "path = \"/\"",
            "http.cookies.path",
            "/shop",
            "path = \"/shop\"",
        ),
        // `rule:http-server/cookies-are-secure-httponly-and-lax`, where the pair breaks from either
        // of its two keys.
        (
            "[http.cookies]\nsame_site = \"None\"\n",
            "secure = true",
            "http.cookies.secure",
            "false",
            "secure = false",
        ),
        (
            "[http.cookies]\nsecure = false\n",
            "same_site = \"Lax\"",
            "http.cookies.same_site",
            "None",
            "same_site = \"None\"",
        ),
        (
            "[http.cookies]\nsecure = false\n",
            "same_site = \"Lax\"",
            "http.cookies.same_site",
            "Strict",
            "same_site = \"Strict\"",
        ),
    ];

    let mut agreed = 0;
    let mut refused = 0;
    for (block, from, key, value, line) in moves {
        // The starting tree boots, so what either mechanism then refuses is the move and never the
        // ground it was made from.
        let mut request = Request::new(snapshot_of(&format!("{block}{from}\n")));
        let before = request.get(key);

        let by_set = !request.set(key, value);
        // The same assignment written into the file instead.
        let by_boot = boot_refuses(&format!("{block}{line}\n"));

        assert_eq!(
            by_set, by_boot,
            "`{key} = {value}` over `{block}` is refused by the boot ({by_boot}) and by \
             `Core\\Config::set` ({by_set}); `rule:http-server/cors-is-closed-until-origins-are-named` and `rule:http-server/cookies-are-secure-httponly-and-lax` make those one rule",
        );
        agreed += 1;
        refused += usize::from(by_set);

        if by_set {
            assert_eq!(
                request.get(key),
                before,
                "a refused `set` leaves the previous value in force (`rule:config/set-changes-only-listed-keys`)",
            );
        } else {
            assert_eq!(request.get(key).as_deref(), Some(value));
        }
    }

    assert_eq!(agreed, moves.len());
    // The positive control: without it a `set` that accepted everything and a boot that refused
    // nothing would agree perfectly and this case would pass having tested nothing.
    assert_eq!(
        refused, 6,
        "six of the ten moves are refused; the other four are the controls",
    );
}

/// `rule:config/set-changes-only-listed-keys`, adversarially: **every** unlisted row is refused, counted over the registry
/// rather than asked of one key.
///
/// `an_unlisted_key_is_not_settable_by_a_request` above pins the allowlist on the keys it names.
/// What this adds is that no row escapes it: every [`DIRECTIVES`] row whose key `SETTABLE` does
/// not list is swept, with several values, and a `set` that grew a special case for one block
/// fails here while still passing every case above it. Both spellings of a row are asked — the
/// key itself and a key beneath it — because a block row names every key inside it.
#[test]
fn a_script_attempting_to_set_an_unlisted_key_fails() {
    let mut request = Request::new(snapshot_of(BOUNDED));
    let before = request.all();

    let unlisted: Vec<&'static str> = DIRECTIVES
        .iter()
        .map(|row| row.key)
        .filter(|key| nvs_config::settable::how(key).is_none())
        .collect();
    // A floor, not a census. What it buys here is that a sweep which found nothing to sweep cannot
    // pass as a sweep that refused everything.
    assert!(
        unlisted.len() > 10,
        "the sweep is the registry's unlisted rows and there are {}",
        unlisted.len(),
    );

    let mut accepted: Vec<String> = Vec::new();
    for key in &unlisted {
        for spelling in [(*key).to_string(), format!("{key}.memory")] {
            // `limits` + `.memory` is the listed `limits.memory`, which is not this sweep's question.
            if nvs_config::settable::how(&spelling).is_some() {
                continue;
            }
            for value in ["1G", "true", "/"] {
                if request.set(&spelling, value) {
                    accepted.push(format!("{spelling} = {value}"));
                }
            }
        }
    }

    assert!(
        accepted.is_empty(),
        "a request set a key `SETTABLE` does not list: {accepted:?}",
    );
    // Not one of them left anything behind either — a `set` that returned `false` after writing the
    // overlay would pass every assertion above.
    assert_eq!(
        request.all(),
        before,
        "a refused `set` changes nothing about what is in force (`rule:config/set-changes-only-listed-keys`)",
    );

    // The control: a listed key beside them takes the same value. Without it a `set`
    // that refused everything would pass this case having tested nothing.
    assert!(request.set("memory", "512M"));
}

/// `rule:config/set-changes-only-listed-keys`, adversarially: a request cannot widen **any** capability, asked
/// once per row of [`Cap::ALL`] rather than of the one grant this tree happens to hold.
///
/// No `capabilities` key is on `SETTABLE`, so each is refused whether a grant is in force
/// (`capabilities.fs.read` in the fixture) or not. The refusal is not the value's: `log.level` is
/// the same unquantifiable shape, is listed, and is accepted, so what refuses above is the
/// allowlist, which is the claim.
#[test]
fn a_script_attempting_to_widen_a_capability_fails() {
    const GRANTED: &str = "\
[limits]
memory = \"256M\"

[capabilities.fs]
read = [\"nvs.toml\"]
";
    let files = One(GRANTED.to_string());
    let mut request = Request::new(snapshot_of(GRANTED));

    assert!(
        !Cap::ALL.is_empty(),
        "the sweep is the capability roster, and an empty roster sweeps nothing",
    );
    let mut widened: Vec<String> = Vec::new();
    for cap in Cap::ALL {
        // The grant's own key and the block above it, against the widest value `rule:security/capability-check-at-the-door` spells and
        // against narrower widenings — a root outside what was granted, and the one inside it,
        // which is not narrowing either once it is the whole grant.
        for key in [
            format!("capabilities.{}", cap.name()),
            "capabilities".to_string(),
        ] {
            for value in ["true", "/", "nvs.toml"] {
                if request.set(&key, value) {
                    widened.push(format!("{key} = {value}"));
                }
            }
        }
    }
    assert!(
        widened.is_empty(),
        "a request widened a capability: {widened:?}",
    );

    // What the file granted is still exactly what is in force, asked of `capability.rs` itself
    // rather than of `get`: a list has no rendering `get` answers with, so the sweep's effect has to
    // be read where the runtime reads it.
    let granted = request
        .snapshot()
        .config
        .capabilities
        .clone()
        .unwrap_or_default();
    let root = p("nvs.toml");
    assert!(granted.allows(Cap::FsRead, Scope::Path(root.as_path()), &files));
    assert!(!granted.allows(Cap::FsWrite, Scope::Path(root.as_path()), &files));
    assert!(!granted.allows(Cap::NetConnect, Scope::Host("evil.example"), &files));

    assert!(request.set("log.level", "debug"));
}

/// `rule:config/a-mode-is-five-defaults`'s table is **closed**, and this is what makes that word mean something.
///
/// The section's second property is that *what exactly does development mode change?* has a
/// complete, mechanical answer at any moment; a sixth row added without changing that rule would take
/// that away silently, and every other case here would still pass. Asserting the key set — rather
/// than the count — also fails a row renamed to a directive nobody spelled.
#[test]
fn the_mode_table_is_exactly_the_five_directives_the_rule_lists() {
    let keys: Vec<&str> = nvs_config::mode::DERIVED
        .iter()
        .map(|row| row.key)
        .collect();

    assert_eq!(
        keys,
        [
            "debug.inline",
            "log.format",
            "log.level",
            "log.access",
            "http.errors.detail",
        ],
    );
    for row in nvs_config::mode::DERIVED {
        assert_ne!(
            row.production, row.development,
            "a row whose two modes agree is a default the mode does not select",
        );
    }
}

/// Each of those five rows is a **directive**: `nvs_config::directive` says what applying it costs,
/// and `nvs_config::settable` whether a request may set it.
///
/// A mode selects a *default*, so a row whose key the registry does not hold is a default for a
/// directive nobody spelled: a flip would write the key into the same overlay `Core\Config::set`
/// refuses to write it into, and the two would be answering about one name. `debug.inline` was
/// exactly that until `rule:errors/debug-dump`'s row landed, which is why the assertion is the key
/// set of one table read through the other rather than a count.
#[test]
fn every_derived_default_names_a_directive_the_registry_holds() {
    for row in nvs_config::mode::DERIVED {
        nvs_config::directive::lookup(row.key)
            .unwrap_or_else(|| panic!("`{}` is a default for a directive nobody spelled", row.key));
        // Two derived keys a request may not set, and a flip derives each for `get` alone.
        // `http.errors.detail` shapes only the page of a request that never got a frame, so no
        // program runs to set it. `log.access` is read once the program has ended, from the file.
        assert!(
            nvs_config::settable::how(row.key).is_some()
                || matches!(row.key, "http.errors.detail" | "log.access"),
            "`{}` is derived per request, so a key no request may set would make the mode's own \
             default unreachable",
            row.key
        );
    }
}

/// `rule:config/a-program-may-read-and-flip-its-mode` and `rule:http-server/the-mode-ceiling-defaults-to-the-startup-mode` through the API a program actually holds: the flip is bounded by the ceiling, it
/// carries the mode table's rows with it, and it is request-local like every other `set`.
///
/// The last clause is the one a shared registry would get wrong, and it is asked here for the same
/// reason `config_set_is_invisible_to_the_next_request_on_the_same_core` asks it of a limit: a mode
/// that leaked would be one request putting another into development.
// covers: tools:config/mode
#[test]
fn a_mode_flip_is_bounded_derived_and_request_local() {
    let snapshot = snapshot_of("[mode]\ndefault = \"production\"\nceiling = \"development\"\n");
    let mut request = Request::new(Arc::clone(&snapshot));
    let beside = Request::new(Arc::clone(&snapshot));

    assert!(request.set(nvs_config::mode::KEY, "development"));
    assert_eq!(request.get("log.level").as_deref(), Some("Debug"));
    assert_eq!(request.get("http.errors.detail").as_deref(), Some("full"));
    assert_eq!(
        beside.get("log.level").as_deref(),
        Some("Info"),
        "a flip is this request's own, so beside it the production default is in force"
    );
    assert_eq!(
        beside.get(nvs_config::mode::KEY).as_deref(),
        Some("production")
    );

    // The ceiling is read off the snapshot and never off the overlay, so having flipped once does
    // not raise it — this tree's ceiling still refuses a mode it never named.
    assert!(!request.set(nvs_config::mode::KEY, "staging"));
    assert_eq!(
        request.get(nvs_config::mode::KEY).as_deref(),
        Some("development"),
        "a refused flip leaves the mode in force exactly where it was",
    );
}

/// `rule:errors/a-use-of-deprecated-code-may-log-or-throw`: with nothing written, a use of
/// deprecated code runs unchanged in production and in development alike, and the mode table
/// has no row that could make one mode differ.
#[test]
fn errors_deprecated_defaults_to_ignore_in_every_mode() {
    use nvs_config::errors::{Deprecated, KEY};

    for mode in [nvs_config::mode::PRODUCTION, nvs_config::mode::DEVELOPMENT] {
        let text = format!("[mode]\ndefault = \"{mode}\"\nceiling = \"development\"\n");
        let request = Request::new(snapshot_of(&text));
        assert_eq!(request.mode(), mode, "the tree did not start in `{mode}`");
        assert_eq!(
            Deprecated::in_force(&request),
            Deprecated::Ignore,
            "`{KEY}` is not `ignore` in `{mode}` with nothing written",
        );
    }
    assert!(
        nvs_config::mode::DERIVED.iter().all(|row| row.key != KEY),
        "`{KEY}` is a row of the mode table, so a mode decides it",
    );

    let written = Request::new(snapshot_of("[errors]\ndeprecated = \"throw\"\n"));
    assert_eq!(Deprecated::in_force(&written), Deprecated::Throw);
}

/// The three values are the whole list: a fourth is refused where the file writes it, under
/// `E0601`, and a request's `Core\Config::set` of one is `false` with the value in force kept.
#[test]
fn errors_deprecated_refuses_a_value_not_in_its_list() {
    use nvs_config::errors::{Deprecated, KEY};

    for accepted in ["ignore", "log", "throw"] {
        let text = format!("[errors]\ndeprecated = \"{accepted}\"\n");
        let request = Request::new(snapshot_of(&text));
        assert_eq!(Deprecated::in_force(&request).as_str(), accepted);
    }

    for refused in ["warn", "Throw", "", "error"] {
        let files = One(format!("[errors]\ndeprecated = \"{refused}\"\n"));
        let mut sources = SourceMap::new();
        let err = resolve(&Roots::Files(vec![p("nvs.toml")]), &mut sources, &files)
            .err()
            .unwrap_or_else(|| panic!("`deprecated = \"{refused}\"` was accepted"));
        assert_eq!(
            err.code,
            Some(nvs_diagnostics::code::E_BAD_DIRECTIVE),
            "{}",
            err.message
        );
        assert!(
            err.message.contains(&format!("\"{refused}\"")),
            "the refusal does not name the value: {}",
            err.message,
        );
    }

    let mut request = Request::new(snapshot_of("[errors]\ndeprecated = \"log\"\n"));
    assert!(!request.set(KEY, "warn"));
    assert_eq!(request.get(KEY).as_deref(), Some("log"));
    assert!(request.set(KEY, "throw"));
    assert_eq!(Deprecated::in_force(&request), Deprecated::Throw);
}

/// Settable and `Reload`: a request turns the check on for itself, the next request on the same
/// snapshot does not see it, and the row names the key and not the block.
#[test]
fn errors_deprecated_is_settable_and_reloads() {
    use nvs_config::directive::{Apply, lookup};
    use nvs_config::errors::{Deprecated, KEY};

    let row = lookup(KEY).unwrap_or_else(|| panic!("no directive governs `{KEY}`"));
    assert_eq!((row.key, row.apply), (KEY, Apply::Reload));
    assert_eq!(nvs_config::settable::how(KEY), Some(How::UpToCeiling));
    assert!(
        lookup("errors").is_none() && lookup("errors.other").is_none(),
        "a row blankets `[errors]`, so a second key there would have no row of its own",
    );

    let published = snapshot_of("");
    let mut first = Request::new(Arc::clone(&published));
    let next = Request::new(Arc::clone(&published));
    assert!(first.set(KEY, "throw"));
    assert_eq!(Deprecated::in_force(&first), Deprecated::Throw);
    assert_eq!(Deprecated::in_force(&next), Deprecated::Ignore);
    first.restore(KEY);
    assert_eq!(Deprecated::in_force(&first), Deprecated::Ignore);
}

/// `rule:core-classes/regex-compile-time-tiering`: with nothing written, a backtracking pattern
/// compiles in production and in development alike, and the mode table has no row for the key.
#[test]
fn regex_backtracking_defaults_to_allow_in_every_mode() {
    use nvs_config::regex::{Backtracking, KEY};

    for mode in [nvs_config::mode::PRODUCTION, nvs_config::mode::DEVELOPMENT] {
        let text = format!("[mode]\ndefault = \"{mode}\"\nceiling = \"development\"\n");
        let request = Request::new(snapshot_of(&text));
        assert_eq!(request.mode(), mode, "the tree did not start in `{mode}`");
        assert_eq!(
            Backtracking::in_force(&request),
            Backtracking::Allow,
            "`{KEY}` is not `allow` in `{mode}` with nothing written",
        );
        assert_eq!(request.get(KEY).as_deref(), Some("allow"));
    }
    assert!(
        nvs_config::mode::DERIVED.iter().all(|row| row.key != KEY),
        "`{KEY}` is a row of the mode table, so a mode decides it",
    );

    let written = Request::new(snapshot_of("[regex]\nbacktracking = \"deny\"\n"));
    assert_eq!(Backtracking::in_force(&written), Backtracking::Deny);
}

/// The three values are the whole list: a fourth is refused where the file writes it, under
/// `E0601`, with the value named.
#[test]
fn regex_backtracking_refuses_a_value_not_in_its_list() {
    use nvs_config::regex::Backtracking;

    for accepted in ["allow", "warn", "deny"] {
        let text = format!("[regex]\nbacktracking = \"{accepted}\"\n");
        let request = Request::new(snapshot_of(&text));
        assert_eq!(Backtracking::in_force(&request).as_str(), accepted);
    }

    for refused in ["ignore", "Deny", "", "throw"] {
        let files = One(format!("[regex]\nbacktracking = \"{refused}\"\n"));
        let mut sources = SourceMap::new();
        let err = resolve(&Roots::Files(vec![p("nvs.toml")]), &mut sources, &files)
            .err()
            .unwrap_or_else(|| panic!("`backtracking = \"{refused}\"` was accepted"));
        assert_eq!(
            err.code,
            Some(nvs_diagnostics::code::E_BAD_DIRECTIVE),
            "{}",
            err.message
        );
        assert!(
            err.message.contains(&format!("\"{refused}\"")),
            "the refusal does not name the value: {}",
            err.message,
        );
    }
}

/// Not settable and `Reload`: no request may set the key, so a request under `deny` cannot turn
/// the policy off for itself, and the value in force is the file's.
#[test]
fn regex_backtracking_is_not_settable_and_reloads() {
    use nvs_config::directive::{Apply, lookup};
    use nvs_config::regex::{Backtracking, KEY};

    let row = lookup(KEY).unwrap_or_else(|| panic!("no directive governs `{KEY}`"));
    assert_eq!((row.key, row.apply), (KEY, Apply::Reload));
    assert_eq!(nvs_config::settable::how(KEY), None);

    let mut request = Request::new(snapshot_of("[regex]\nbacktracking = \"deny\"\n"));
    for value in ["allow", "warn", "deny"] {
        assert!(
            !request.set(KEY, value),
            "a request set `{KEY}` to `{value}`"
        );
    }
    assert_eq!(Backtracking::in_force(&request), Backtracking::Deny);
    assert_eq!(request.get(KEY).as_deref(), Some("deny"));
}

/// `rule:config/the-extension-set-is-in-every-unit-key`: the value is decided by a pass over
/// each file's checked result, so a check record holds under all three, and they share one
/// environment. A start that skips the check keys on the policy itself.
#[test]
fn regex_backtracking_is_not_in_the_environment_hash() {
    use nvs_config::cache::env_hash;
    use nvs_config::grants::Grants;

    let hash_of = |text: &str| {
        let files = One(text.to_string());
        let mut sources = SourceMap::new();
        let resolved = resolve(&Roots::Files(vec![p("nvs.toml")]), &mut sources, &files)
            .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes));
        env_hash(&resolved.config, &Grants::default())
    };
    let unwritten = hash_of("");
    let allow = hash_of("[regex]\nbacktracking = \"allow\"\n");
    let warn = hash_of("[regex]\nbacktracking = \"warn\"\n");
    let deny = hash_of("[regex]\nbacktracking = \"deny\"\n");
    assert_eq!(unwritten, allow);
    assert_eq!(allow, warn);
    assert_eq!(allow, deny);
}

/// `rule:config/no-configuration-file-is-a-complete-configuration`: with nothing written, `get`
/// gives the built-in default in force, rendered the way the shipped file writes it.
#[test]
fn get_gives_the_built_in_default_where_nothing_is_written() {
    let mut request = Request::new(snapshot_of(""));

    assert_eq!(request.get("memory").as_deref(), Some("128M"));
    assert_eq!(request.get("limits.memory").as_deref(), Some("128M"));
    assert_eq!(request.get("max_regex_steps").as_deref(), Some("1000000"));
    assert_eq!(request.get("mode.default").as_deref(), Some("production"));
    assert_eq!(request.get("mode.ceiling").as_deref(), Some("production"));
    assert_eq!(request.get("log.level").as_deref(), Some("Info"));
    assert_eq!(
        request.get("limits.hard.memory"),
        None,
        "a CLI run has no default memory ceiling, so its own code may raise its limit"
    );
    assert_eq!(request.get("wall_time"), None, "`wall_time` has no default");

    assert_eq!(
        request.get("cpu_time"),
        None,
        "a CLI program or a `#[Command]` run is not server work, so it has no CPU ceiling"
    );
    assert_eq!(request.get("limits.hard.cpu_time"), None);
    request.serve();
    assert_eq!(request.get("cpu_time").as_deref(), Some("30s"));
    assert_eq!(request.get("limits.hard.cpu_time").as_deref(), Some("30s"));
    assert_eq!(request.get("limits.hard.memory").as_deref(), Some("128M"));
}

/// `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`: the values a deployment that
/// writes nothing relies on for its safety, each as a literal, so a change of one is red here.
#[test]
fn the_defaults_that_a_deployment_relies_on_are_the_safe_ones() {
    let mut request = Request::new(snapshot_of(""));
    request.serve();
    for (key, value, why) in [
        ("debug.listen", "127.0.0.1:8137", "this machine alone"),
        ("log.format", "json", "one record is one line"),
        ("session.short_lived", "2h", "a stolen login ends"),
        ("session.long_lived", "180d", "a record is not kept forever"),
        ("tls.client.min_version", "1.2", "no broken version"),
        (
            "trace.sample",
            "0.0",
            "no trace leaves with nothing written",
        ),
    ] {
        assert_eq!(request.get(key).as_deref(), Some(value), "{key}: {why}");
    }
}

/// A written value beats the default, a request's own value beats both, and `restore` brings
/// back the default where the file writes none.
#[test]
fn a_written_value_beats_the_default_and_restore_returns_to_it() {
    let written = Request::new(snapshot_of("[limits]\nmax_regex_steps = 500\n"));
    assert_eq!(written.get("max_regex_steps").as_deref(), Some("500"));

    let mut request = Request::new(snapshot_of(""));
    request.serve();
    assert!(
        request.set("memory", "64M"),
        "a narrowing set is within the default ceiling"
    );
    assert_eq!(request.get("memory").as_deref(), Some("64M"));
    assert!(
        !request.set("memory", "256M"),
        "in server work the default is also the ceiling where no `[limits.hard]` is written"
    );
    request.restore("memory");
    assert_eq!(request.get("memory").as_deref(), Some("128M"));
    assert_eq!(
        request.all().get("limits.memory").map(String::as_str),
        Some("128M")
    );
}

/// `all` lists every default in force beside what the file wrote, and agrees with `get` on each.
#[test]
fn all_lists_the_defaults_in_force() {
    let mut request = Request::new(snapshot_of(BOUNDED));
    request.serve();
    let all = request.all();

    assert_eq!(all.get("limits.memory").map(String::as_str), Some("256M"));
    assert_eq!(
        all.get("limits.max_regex_steps").map(String::as_str),
        Some("1000000")
    );
    assert_eq!(all.get("limits.cpu_time").map(String::as_str), Some("30s"));
    assert_eq!(
        all.get("server.max_in_flight").map(String::as_str),
        Some("10000")
    );
    assert_eq!(
        all.get("http.cookies.same_site").map(String::as_str),
        Some("Lax")
    );
    assert!(
        !all.contains_key("limits.wall_time"),
        "a key with no default is not in force"
    );
    assert!(
        !all.contains_key("http.cors.methods"),
        "a list has no text `set` takes back"
    );
    for (name, value) in &all {
        assert_eq!(
            request.get(name).as_ref(),
            Some(value),
            "`get` and `all` disagree about {name}"
        );
    }
}

/// A default inside a named block is in force only where the file writes that block, so a host
/// with no `[db.<name>]` has no `db.*` key at all.
#[test]
fn a_named_block_default_is_in_force_only_where_the_block_is_written() {
    let bare = Request::new(snapshot_of(""));
    assert!(
        bare.all().keys().all(|key| !key.starts_with("db.")),
        "a host with no `[db.<name>]` block has no `db.*` key"
    );
    assert_eq!(bare.get("db.main.statement_cache"), None);
    assert_eq!(bare.get("db.pool.max"), None);

    let named = Request::new(snapshot_of(
        "[db.main]\ndriver = \"sqlite\"\npath = \"app.sqlite\"\n",
    ));
    assert_eq!(named.get("db.main.statement_cache").as_deref(), Some("16"));
    assert_eq!(named.get("db.main.pool.max").as_deref(), Some("16"));
    assert_eq!(named.get("db.other.statement_cache"), None);
    let all = named.all();
    assert_eq!(
        all.get("db.main.time_zone").map(String::as_str),
        Some("+00:00")
    );
    assert!(all.keys().all(|key| !key.starts_with("db.other.")));
}

/// The loopback default of server work follows the mode the configuration names, and a request
/// that flips itself to `development` gains no loopback
/// (`rule:config/a-startup-default-is-never-flipped`).
#[test]
fn a_flip_to_development_does_not_open_loopback() {
    let loopback: std::net::IpAddr = "127.0.0.1".parse().expect("an address");
    let serving = |text: &str| {
        let mut request = Request::new(snapshot_of(text));
        request.serve();
        request
    };

    let development = serving("[mode]\ndefault = \"development\"\n");
    assert_eq!(development.authority().address_refused(loopback), None);

    let mut flipped = serving("[mode]\ndefault = \"production\"\nceiling = \"development\"\n");
    assert!(flipped.authority().address_refused(loopback).is_some());
    assert!(flipped.set(nvs_config::mode::KEY, "development"));
    assert_eq!(flipped.mode(), "development");
    assert!(
        flipped.authority().address_refused(loopback).is_some(),
        "a flip opened loopback"
    );
}

/// A value each listed key accepts under [`ALLOWLIST_FIXTURE`]: a limit lower than its default,
/// and for every other key a value of its own type.
fn a_valid_value(key: &str) -> &'static str {
    match key {
        "mode.default" => "production",
        "limits.memory" => "16M",
        "limits.cpu_time" | "limits.wall_time" | "deferred.deadline" => "1s",
        "limits.max_output" | "limits.request_body" | "limits.upload_total" => "1M",
        "limits.max_multipart_parts" | "limits.max_tasks" | "http.client.max_redirects" => "2",
        "limits.max_regex_steps" => "1000",
        "log.format" => "text",
        "log.level" => "Warn",
        "errors.deprecated" => "throw",
        "http.headers.frame_ancestors" => "https://c.example",
        "http.headers.referrer_policy" => "no-referrer",
        "http.headers.content_security_policy" => "default-src https:",
        "http.headers.permissions_policy" => "usb=(self)",
        "http.cors.origins" => "https://a.example",
        "http.cors.expose" => "X-Probe",
        "http.cookies.same_site" => "Strict",
        "http.cookies.path" => "/app",
        "http.client.socket.max_message" => "1M",
        key if key.starts_with("http.client.") => "2s",
        "http.headers.hsts_subdomains" | "http.cors.credentials" => "true",
        _ => "false",
    }
}

/// A tree that names one CORS origin, so `http.cors.credentials = true` is a meaningful pair.
const ALLOWLIST_FIXTURE: &str = "[http.cors]\norigins = [\"https://b.example\"]\n";

/// `rule:config/set-changes-only-listed-keys`: `set` accepts a key exactly when `SETTABLE` lists it.
/// Every leaf key the default file writes is asked once, on a fresh request, with a value that key
/// accepts when it is listed. A listed key that returns `false` is a row nothing can use, and an
/// unlisted one that returns `true` is a key the allowlist does not decide.
#[test]
fn set_accepts_only_the_keys_on_the_allowlist() {
    let snapshot = snapshot_of(ALLOWLIST_FIXTURE);
    let keys = nvs_config::request::keys();
    let mut wrong = Vec::new();
    for key in keys {
        let mut request = Request::new(Arc::clone(&snapshot));
        let value = a_valid_value(key);
        let listed = nvs_config::settable::how(key).is_some();
        if request.set(key, value) != listed {
            wrong.push(format!(
                "`{key}` = `{value}`: listed {listed}, `set` says {}",
                !listed
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Every row names a key the file writes, so no row is a key nothing could ever set.
    for row in SETTABLE {
        assert!(
            keys.contains(row.key),
            "`{}` is listed and the default file does not write it",
            row.key
        );
    }
}
