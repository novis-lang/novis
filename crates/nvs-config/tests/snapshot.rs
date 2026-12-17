//! `rule:config/the-config-is-an-immutable-snapshot` and `rule:config/reloadability-is-its-own-field`: the snapshot one entry file gets, and what a reload may and may not change.
//!
//! Every case runs against an in-memory [`Files`] for `tests/resolve.rs`'s reason. This reader is
//! the plain one — no symlinks and no `..` — because whether a path *matches* a block is `rule:config/an-application-is-its-entry-file-path`
//! 's claim and `tests/app.rs` pins it against a reader that resolves both. What is asked here
//! is what the matching blocks then produce.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nvs_config::cache::{
    ProbeHash, Revalidation, UnitKey, Validate, artifact_key, content_hash, env_hash, probe_hash,
};
use nvs_config::grants::Grants;
use nvs_config::resolve::{Files, Resolved, Roots, resolve};
use nvs_config::snapshot::{AppBlocks, Current, Published, Snapshot};
use nvs_config::trust::Untrusted;
use nvs_config::{Setting, tree};
use nvs_diagnostics::SourceMap;

/// A path written with `/` separators, the way a rule writes one, as a path the host spells its own way.
fn p(path: &str) -> PathBuf {
    path.split('/').collect()
}

/// The filesystem the cases describe: a name-to-text map with directories implied by it.
#[derive(Default)]
struct Fake {
    files: BTreeMap<PathBuf, String>,
}

impl Fake {
    fn with(entries: &[(&str, &str)]) -> Self {
        Self {
            files: entries
                .iter()
                .map(|(path, text)| (p(path), (*text).to_string()))
                .collect(),
        }
    }
}

impl Files for Fake {
    fn trust(&self, path: &Path) -> Result<PathBuf, Untrusted> {
        if self.exists(path) {
            Ok(path.to_path_buf())
        } else {
            Err(Untrusted::Unreadable("no such file".to_string()))
        }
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
        if self.exists(&out) {
            Ok(out)
        } else {
            Err("no such file or directory".to_string())
        }
    }

    fn read(&self, path: &Path) -> Result<String, String> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| "no such file".to_string())
    }

    fn read_bytes(&self, path: &Path) -> Result<Vec<u8>, String> {
        self.read(path).map(String::into_bytes)
    }

    fn exposure(&self, _path: &Path) -> Option<String> {
        None
    }

    fn list(&self, dir: &Path) -> Result<Vec<PathBuf>, String> {
        Ok(self
            .files
            .keys()
            .filter(|path| path.parent() == Some(dir))
            .cloned()
            .collect())
    }

    fn exists(&self, path: &Path) -> bool {
        self.files.contains_key(path) || self.files.keys().any(|file| file.starts_with(path))
    }
}

/// Resolves `nvs.toml` in `fs`, panicking with the refusal when it does not.
fn tree_of(fs: &Fake) -> Resolved {
    let mut sources = SourceMap::new();
    resolve(&Roots::Files(vec![p("nvs.toml")]), &mut sources, fs)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes))
}

/// The snapshot `entry` gets out of `fs`, panicking with the refusal when there is none.
fn snapshot_of(fs: &Fake, entry: &str) -> Arc<Snapshot> {
    Snapshot::build(&tree_of(fs), &p(entry), fs)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes))
}

/// `[limits]` as the snapshot has it, panicking when the block is absent.
fn limits(snapshot: &Snapshot) -> &tree::Limits {
    snapshot
        .config
        .limits
        .as_ref()
        .expect("this tree writes a `[limits]` block")
}

/// A text setting, as every size and duration in the file is written.
fn text(value: &str) -> Option<Setting> {
    Some(Setting::Text(value.to_string()))
}

/// `rule:config/every-matching-app-block-applies-least-specific-first`'s own example: a host-wide block, a shop beneath it, and one entry file inside the
/// shop, over a global tree each of them takes something from.
const SHOP: &str = "\
[limits]
memory = \"128M\"
wall_time = \"30s\"

[capabilities.process]
exec = false

[[app]]
root = \"srv/www\"
mode = \"production\"

[[app]]
root = \"srv/www/shop\"
origin = \"https://shop.example\"

[app.limits]
memory = \"512M\"

[app.capabilities.process]
exec = true

[[app]]
entry = \"srv/www/shop/bin/import.nvs\"
mode = \"development\"

[app.limits]
wall_time = \"600s\"
";

fn shop() -> Fake {
    Fake::with(&[
        ("nvs.toml", SHOP),
        ("srv/www/index.nvs", ""),
        ("srv/www/shop/index.nvs", ""),
        ("srv/www/shop/bin/import.nvs", ""),
        ("srv/other/x.nvs", ""),
    ])
}

/// `rule:config/an-application-is-its-entry-file-path`: an entry file matched by no block gets the global configuration, which
/// is the ordinary case and needs no block at all.
#[test]
fn an_entry_no_block_matches_gets_the_global_configuration() {
    let snapshot = snapshot_of(&shop(), "srv/other/x.nvs");
    assert!(snapshot.blocks.is_empty());
    assert_eq!(limits(&snapshot).memory, text("128M"));
    assert_eq!(snapshot.mode, None);
    assert_eq!(snapshot.origin, None);
}

/// [`Snapshot::host`] is for no entry file, so no block matches it whatever the tree writes: it is
/// the global configuration, and it names no entry.
#[test]
fn the_hosts_snapshot_folds_no_block_and_names_no_entry() {
    let fs = shop();
    let snapshot = Snapshot::host(&tree_of(&fs), &fs)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes));
    assert_eq!(snapshot.entry, None);
    assert!(snapshot.blocks.is_empty());
    assert_eq!(limits(&snapshot).memory, text("128M"));
    assert_eq!(limits(&snapshot).wall_time, text("30s"));
    assert_eq!(snapshot.mode, None);
    assert_eq!(snapshot.origin, None);
}

/// The shop tree with a second file in the shop, so two entries match one chain of blocks.
fn shop_with_cart() -> Fake {
    let mut fs = shop();
    fs.files.insert(p("srv/www/shop/cart.nvs"), String::new());
    fs
}

/// The published set over `fs`, with `entries` matched at publish time.
fn published(fs: &Fake, entries: &[&str]) -> Published {
    let tree = tree_of(fs);
    let host = Snapshot::host(&tree, fs)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes));
    let entries: Vec<PathBuf> = entries.iter().map(|entry| p(entry)).collect();
    Published::new(host, AppBlocks::of(&tree), &entries, fs)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes))
}

/// The snapshot `entry` runs under in `set`, panicking with the refusal when there is none.
fn entry_of(set: &Published, fs: &Fake, entry: &str) -> Arc<Snapshot> {
    set.entry(&p(entry), fs)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes))
}

/// Every entry of the shop tree gets, out of one publish, the blocks and the tree
/// [`Snapshot::build`] gives that file alone.
#[test]
fn a_publish_resolves_each_entry_to_the_blocks_that_match_it() {
    let fs = shop();
    let entries = [
        "srv/www/index.nvs",
        "srv/www/shop/index.nvs",
        "srv/www/shop/bin/import.nvs",
        "srv/other/x.nvs",
    ];
    let set = published(&fs, &entries);
    for entry in entries {
        let from_set = entry_of(&set, &fs, entry);
        let built = snapshot_of(&fs, entry);
        assert_eq!(from_set.blocks, built.blocks, "{entry}");
        assert_eq!(from_set.table, built.table, "{entry}");
        assert_eq!(from_set.mode, built.mode, "{entry}");
        assert_eq!(from_set.origin, built.origin, "{entry}");
    }
}

/// Two mounted entries under different blocks run under different limits and grants in one
/// publish: the shop's block grants `process.exec` and raises `memory`, and the host-wide block
/// beside it does neither.
#[test]
fn two_entries_under_different_blocks_get_different_limits_and_capabilities() {
    let fs = shop();
    let set = published(&fs, &["srv/www/index.nvs", "srv/www/shop/index.nvs"]);
    let www = entry_of(&set, &fs, "srv/www/index.nvs");
    let shop = entry_of(&set, &fs, "srv/www/shop/index.nvs");
    let exec = |snapshot: &Snapshot| {
        snapshot
            .config
            .capabilities
            .as_ref()
            .and_then(|caps| caps.process.as_ref())
            .and_then(|process| process.exec.clone())
    };
    assert_eq!(exec(&www), Some(Setting::Bool(false)));
    assert_eq!(exec(&shop), Some(Setting::Bool(true)));
    assert_eq!(limits(&www).memory, text("128M"));
    assert_eq!(limits(&shop).memory, text("512M"));
    assert_eq!(www.mode.as_deref(), Some("production"));
}

/// Two entries whose blocks form one chain share one snapshot, and an entry with its own `entry`
/// block gets another. Each has the values its own blocks fold, as [`Snapshot::build`] gives them.
#[test]
fn entries_that_match_the_same_blocks_share_one_snapshot() {
    let fs = shop_with_cart();
    let set = published(&fs, &["srv/www/shop/index.nvs"]);
    let index = entry_of(&set, &fs, "srv/www/shop/index.nvs");
    let cart = entry_of(&set, &fs, "srv/www/shop/cart.nvs");
    let import = entry_of(&set, &fs, "srv/www/shop/bin/import.nvs");

    assert!(Arc::ptr_eq(&index, &cart));
    assert!(!Arc::ptr_eq(&index, &import));
    assert_eq!(limits(&cart).memory, text("512M"));
    assert_eq!(limits(&cart).wall_time, text("30s"));
    assert_eq!(cart.origin.as_deref(), Some("https://shop.example"));
    assert_eq!(limits(&import).wall_time, text("600s"));
    assert_eq!(import.mode.as_deref(), Some("development"));
    let built = snapshot_of(&fs, "srv/www/shop/bin/import.nvs");
    assert_eq!(import.table, built.table);
    assert_eq!(import.blocks, built.blocks);
}

/// An entry no block matches runs under the host's snapshot itself, and the host's is the one the
/// door and every process-wide key read.
#[test]
fn an_entry_no_block_matches_gets_the_host_snapshot() {
    let fs = shop();
    let set = published(&fs, &["srv/other/x.nvs"]);
    let other = entry_of(&set, &fs, "srv/other/x.nvs");
    assert!(Arc::ptr_eq(&other, set.host()));
    assert!(set.host().blocks.is_empty());
}

/// One publish has one generation: the database pool and the drain read one number per publish,
/// whatever application a request runs.
#[test]
fn every_snapshot_of_a_publish_carries_the_hosts_generation() {
    let fs = shop();
    let set = published(&fs, &["srv/www/index.nvs", "srv/www/shop/bin/import.nvs"]);
    for entry in [
        "srv/www/index.nvs",
        "srv/www/shop/index.nvs",
        "srv/www/shop/bin/import.nvs",
    ] {
        assert_eq!(entry_of(&set, &fs, entry).generation, set.host().generation);
    }
}

/// An entry is matched once per publish: asking again gives the same snapshot, and a spelling
/// with a `.` in it finds the one kept for the canonical path.
#[test]
fn an_entry_is_matched_once_per_publish() {
    let fs = shop();
    let set = published(&fs, &[]);
    let first = entry_of(&set, &fs, "srv/www/shop/bin/import.nvs");
    let again = entry_of(&set, &fs, "srv/www/shop/bin/import.nvs");
    let spelled = entry_of(&set, &fs, "srv/www/shop/./bin/import.nvs");
    assert!(Arc::ptr_eq(&first, &again));
    assert!(Arc::ptr_eq(&first, &spelled));
}

/// The `Boot` carry runs on the host's tree before any entry is folded, so an entry's snapshot
/// reads the running `workers` and the new `[app.limits]`.
#[test]
fn every_snapshot_of_one_publish_carries_the_running_boot_values() {
    let before = Fake::with(&[("nvs.toml", "[server]\nworkers = 4\n"), ("srv/a.nvs", "")]);
    let after = Fake::with(&[
        (
            "nvs.toml",
            "[server]\nworkers = 2\n\n[[app]]\nroot = \"srv\"\n\n[app.limits]\nmemory = \"64M\"\n",
        ),
        ("srv/a.nvs", ""),
    ]);
    let current = Current::new(
        Snapshot::host(&tree_of(&before), &before)
            .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes)),
    );
    let tree = tree_of(&after);
    let host = Snapshot::host(&tree, &after)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes));
    let reload = current
        .publish_set(
            Arc::unwrap_or_clone(host),
            AppBlocks::of(&tree),
            &[p("srv/a.nvs")],
            &after,
            &[],
        )
        .expect("this tree deserializes");

    assert_eq!(
        reload.boot.iter().map(|row| row.key).collect::<Vec<_>>(),
        vec!["server.workers"]
    );
    let entry = entry_of(&current.published(), &after, "srv/a.nvs");
    let workers = entry
        .config
        .server
        .as_ref()
        .and_then(|server| server.workers);
    assert_eq!(workers, Some(4));
    assert_eq!(
        entry
            .config
            .limits
            .as_ref()
            .and_then(|limits| limits.memory.clone()),
        text("64M")
    );
    assert!(Arc::ptr_eq(&current.load(), &reload.snapshot));
}

/// A mounted entry that cannot be matched refuses the whole publish, and the set already serving
/// stays.
#[test]
fn an_entry_that_does_not_resolve_leaves_the_previous_set_serving() {
    let fs = shop();
    let tree = tree_of(&fs);
    let host = Snapshot::host(&tree, &fs)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes));
    let current = Current::new(Arc::clone(&host));
    let refused = current.publish_set(
        Arc::unwrap_or_clone(Arc::clone(&host)),
        AppBlocks::of(&tree),
        &[p("srv/www/shop/gone.nvs")],
        &fs,
        &[],
    );
    assert!(refused.is_err());
    assert!(Arc::ptr_eq(&current.load(), &host));
}

/// The app folder of a mounted entry is the `root` of the most specific block over it, and the
/// entry's own folder where no block covers it. An entry block names a file, so it is passed over:
/// `import.nvs`'s own block does not shrink the shop.
#[test]
fn a_mounted_entrys_app_folder_is_its_most_specific_root() {
    let mut fs = shop();
    fs.files
        .insert(p("srv/www/shop/public/index.nvs"), String::new());
    let set = published(&fs, &["srv/www/shop/index.nvs"]);
    for (entry, folder) in [
        ("srv/www/index.nvs", "srv/www"),
        ("srv/www/shop/index.nvs", "srv/www/shop"),
        ("srv/www/shop/public/index.nvs", "srv/www/shop"),
        ("srv/www/shop/bin/import.nvs", "srv/www/shop"),
        ("srv/other/x.nvs", "srv/other"),
    ] {
        assert_eq!(&*set.folder(&p(entry), &fs), p(folder).as_path(), "{entry}");
    }
}

/// A CLI run's snapshot, built for its entry alone, gives the folder a publish gives that entry,
/// so a run and a server agree on it. A scheduled script and a job's entry are asked of the
/// publish the same way.
#[test]
fn a_cli_entry_and_a_publish_agree_on_the_app_folder() {
    let fs = shop();
    let set = published(&fs, &[]);
    for entry in [
        "srv/www/index.nvs",
        "srv/www/shop/bin/import.nvs",
        "srv/other/x.nvs",
    ] {
        let built = snapshot_of(&fs, entry);
        assert_eq!(
            built.folder().as_deref(),
            Some(&*set.folder(&p(entry), &fs)),
            "{entry}"
        );
    }
    let host = Snapshot::host(&tree_of(&fs), &fs)
        .unwrap_or_else(|err| panic!("refused: {} [{:?}]", err.message, err.notes));
    assert_eq!(host.folder(), None, "the host's snapshot is for no entry");
}

/// A set built from one snapshot and no roster serves that snapshot to every entry, which is what
/// a process holding one configuration for itself reads.
#[test]
fn a_host_only_set_serves_its_snapshot_to_every_entry() {
    let fs = shop();
    let built = snapshot_of(&fs, "srv/www/shop/bin/import.nvs");
    let current = Current::new(Arc::clone(&built));
    let set = current.published();
    for entry in ["srv/other/x.nvs", "srv/www/shop/index.nvs"] {
        assert!(Arc::ptr_eq(&entry_of(&set, &fs, entry), &built));
    }
}

/// `rule:config/every-matching-app-block-applies-least-specific-first`'s worked example, both halves at once: `/srv/www/shop/bin/import.nvs` gets a memory of
/// `512M` from the `/srv/www/shop` block and a `wall_time` of `600s` from its own, while
/// inheriting everything neither states.
#[test]
fn every_matching_block_layers_least_specific_first() {
    let snapshot = snapshot_of(&shop(), "srv/www/shop/bin/import.nvs");
    assert_eq!(
        snapshot.blocks,
        vec![
            p("srv/www"),
            p("srv/www/shop"),
            p("srv/www/shop/bin/import.nvs"),
        ]
    );
    assert_eq!(limits(&snapshot).memory, text("512M"));
    assert_eq!(limits(&snapshot).wall_time, text("600s"));
}

/// The same tree from one directory up: the innermost block does not apply to a file it does not
/// cover, so `wall_time` is still the global one. Asserted beside the case above because a fold
/// that applied every block regardless would pass that one on its own.
#[test]
fn a_block_that_does_not_cover_the_entry_contributes_nothing() {
    let snapshot = snapshot_of(&shop(), "srv/www/shop/index.nvs");
    assert_eq!(snapshot.blocks, vec![p("srv/www"), p("srv/www/shop")]);
    assert_eq!(limits(&snapshot).memory, text("512M"));
    assert_eq!(limits(&snapshot).wall_time, text("30s"));
}

/// `rule:config/an-app-block-may-widen-bounded-by-the-global-ceiling`'s widening half, which is what makes a root file that denies workable: the global
/// block withholds `process.exec` and the shop's block grants it.
#[test]
fn a_block_grants_a_capability_the_global_block_withholds() {
    let global = snapshot_of(&shop(), "srv/other/x.nvs");
    let shop = snapshot_of(&shop(), "srv/www/shop/index.nvs");
    let exec = |snapshot: &Snapshot| {
        snapshot
            .config
            .capabilities
            .as_ref()
            .and_then(|caps| caps.process.as_ref())
            .and_then(|process| process.exec.clone())
    };
    assert_eq!(exec(&global), Some(Setting::Bool(false)));
    assert_eq!(exec(&shop), Some(Setting::Bool(true)));
}

/// `mode` and `origin` sit on the block rather than in a sub-table, and the most specific block to
/// state one wins — `import.nvs`'s own `development` over the host block's `production`, while
/// `origin` comes from the middle block because neither of the other two writes one.
#[test]
fn mode_and_origin_come_from_the_most_specific_block_that_states_them() {
    let snapshot = snapshot_of(&shop(), "srv/www/shop/bin/import.nvs");
    assert_eq!(snapshot.mode.as_deref(), Some("development"));
    assert_eq!(snapshot.origin.as_deref(), Some("https://shop.example"));
    // And the global `[mode]` block is untouched by either: a string folded over that table would
    // have replaced `default` and `ceiling` together.
    assert_eq!(snapshot.config.mode, None);
}

/// The roster is what *selected* the directives, not one of them. A snapshot carrying it would
/// hand one application the host's whole list of applications.
#[test]
fn the_app_roster_is_not_in_the_snapshot() {
    let snapshot = snapshot_of(&shop(), "srv/www/shop/index.nvs");
    assert!(snapshot.config.app.is_empty());
    assert!(!snapshot.table.contains_key("app"));
    assert!(!snapshot.origins.keys().any(|key| key.starts_with("app")));
}

/// `rule:config/every-matching-app-block-applies-least-specific-first` is
/// `rule:config/later-wins-and-every-override-is-recorded`'s later-wins in a different order, so a block taking a key from the global
/// tree is reported exactly as a later file taking one is — both origins named, and the origin of
/// the winner is the file the *block* was written in.
#[test]
fn a_block_overriding_a_global_key_is_reported_with_both_origins() {
    let fs = Fake::with(&[
        (
            "nvs.toml",
            "[limits]\nmemory = \"128M\"\n\n[[include]]\npath = \"conf.d/shop.toml\"\n",
        ),
        // The `root` is relative to the file that wrote it (`rule:config/a-relative-path-resolves-against-the-file-it-is-written-in`), and that file is one
        // directory down — which is the half of `rule:config/a-relative-path-resolves-against-the-file-it-is-written-in` an `[[app]]` key is easiest to get wrong.
        (
            "conf.d/shop.toml",
            "[[app]]\nroot = \"../srv/www/shop\"\n\n[app.limits]\nmemory = \"512M\"\n",
        ),
        ("srv/www/shop/index.nvs", ""),
    ]);
    let snapshot = snapshot_of(&fs, "srv/www/shop/index.nvs");
    let record = snapshot
        .overrides
        .iter()
        .find(|record| record.key == "limits.memory")
        .expect("the block took `limits.memory` from the global tree");
    assert_eq!(record.replaced.path, p("nvs.toml"));
    assert_eq!(record.winner.path, p("conf.d/shop.toml"));
    assert_eq!(
        snapshot.origins["limits.memory"].path,
        p("conf.d/shop.toml")
    );
}

/// `rule:config/the-config-is-an-immutable-snapshot`'s whole point: a request clones the `Arc` when it starts and reads that clone for
/// its whole life, so a reload landing mid-request is invisible to it.
#[test]
fn a_request_that_started_before_a_swap_reads_the_old_value_to_completion() {
    let before = Fake::with(&[("nvs.toml", "[limits]\nmemory = \"128M\"\n")]);
    let after = Fake::with(&[("nvs.toml", "[limits]\nmemory = \"512M\"\n")]);
    let current = Current::new(snapshot_of(&before, "nvs.toml"));

    let in_flight = current.load();
    let reload = current
        .publish(Arc::unwrap_or_clone(snapshot_of(&after, "nvs.toml")))
        .expect("this tree deserializes");

    assert_eq!(limits(&in_flight).memory, text("128M"));
    assert_eq!(limits(&reload.snapshot).memory, text("512M"));
    assert_eq!(limits(&current.load()).memory, text("512M"));
    assert!(reload.boot.is_empty());
}

/// `rule:config/reloadability-is-its-own-field`: a changed `Boot` key is reported in the result **and does not
/// take effect** — the published snapshot still carries the running value, because a report beside
/// a snapshot holding the new one would be a report of something that had already happened.
#[test]
fn a_changed_boot_key_is_reported_and_does_not_take_effect() {
    let before = Fake::with(&[(
        "nvs.toml",
        "[server]\nworkers = 4\n\n[limits]\nmemory = \"128M\"\n",
    )]);
    let after = Fake::with(&[(
        "nvs.toml",
        "[server]\nworkers = 2\n\n[limits]\nmemory = \"512M\"\n",
    )]);
    let current = Current::new(snapshot_of(&before, "nvs.toml"));

    let reload = current
        .publish(Arc::unwrap_or_clone(snapshot_of(&after, "nvs.toml")))
        .expect("this tree deserializes");

    assert_eq!(
        reload.boot.iter().map(|row| row.key).collect::<Vec<_>>(),
        vec!["server.workers"]
    );
    let server = reload
        .snapshot
        .config
        .server
        .as_ref()
        .expect("the running `[server]` block was carried forward");
    assert_eq!(server.workers, Some(4));
    // The `Reload` half of the same file did take effect, which is what makes the refusal above a
    // property of the directive and not of the reload.
    assert_eq!(limits(&reload.snapshot).memory, text("512M"));
}

/// A `Boot` row inside a `Reload` block carries its own key and nothing beside it. A reload that
/// rewrote `[server] listen` and `[server] dispatch` names `server.listen`, keeps the address the
/// server bound, and puts the new `dispatch` in force.
// covers: directive:server, directive:server.listen
#[test]
fn a_boot_key_inside_a_reload_block_is_carried_alone() {
    let before = Fake::with(&[(
        "nvs.toml",
        "[server]\nlisten = [\"127.0.0.1:8080\"]\ndispatch = \"path\"\n",
    )]);
    let after = Fake::with(&[(
        "nvs.toml",
        "[server]\nlisten = [\"0.0.0.0:80\"]\ndispatch = \"entry\"\n",
    )]);
    let current = Current::new(snapshot_of(&before, "nvs.toml"));

    let reload = current
        .publish(Arc::unwrap_or_clone(snapshot_of(&after, "nvs.toml")))
        .expect("this tree deserializes");

    assert_eq!(
        reload.boot.iter().map(|row| row.key).collect::<Vec<_>>(),
        vec!["server.listen"]
    );
    let server = reload
        .snapshot
        .config
        .server
        .as_ref()
        .expect("the running `[server]` block was carried forward");
    assert_eq!(
        server.listen.as_deref(),
        Some(["127.0.0.1:8080".to_string()].as_slice())
    );
    assert_eq!(server.dispatch.as_deref(), Some("entry"));
}

/// `[queue]` reloads whole: a `workers` an operator edited on a running server is published with
/// the `max_attempts` beside it, and the reload carries nothing back. Starting and stopping the
/// worker tasks is `nvs-cli`'s, and `live_config.rs` proves it.
#[test]
fn a_reload_that_changes_workers_publishes_the_new_count() {
    let written = |workers: u32, max_attempts: u32| {
        let text = format!(
            "[db.main]\ndriver = \"pgsql\"\n\n[queue]\nconnection = \"main\"\n\
             workers = {workers}\nmax_attempts = {max_attempts}\n"
        );
        Fake::with(&[("nvs.toml", text.as_str())])
    };
    let current = Current::new(snapshot_of(&written(4, 5), "nvs.toml"));

    let reload = current
        .publish(Arc::unwrap_or_clone(snapshot_of(
            &written(16, 9),
            "nvs.toml",
        )))
        .expect("this tree deserializes");

    assert!(
        reload.boot.is_empty(),
        "a reload of `[queue]` named {:?} as not applied",
        reload.boot.iter().map(|row| row.key).collect::<Vec<_>>(),
    );
    let queue = reload
        .snapshot
        .config
        .queue
        .as_ref()
        .expect("the reloaded `[queue]` block was published");
    assert_eq!(queue.workers, Some(16), "the new count is in force");
    assert_eq!(queue.connection.as_deref(), Some("main"));
    assert_eq!(queue.max_attempts, Some(9));
}

/// The bound's other side: a reload that *adds* a `Boot` key is a change like any other, and the
/// snapshot goes back to having none of it rather than to an empty block the typed tree would read
/// as an `[opcache]` that was written.
#[test]
fn a_boot_key_a_reload_added_is_reported_and_left_unset() {
    let before = Fake::with(&[("nvs.toml", "[limits]\nmemory = \"128M\"\n")]);
    let after = Fake::with(&[("nvs.toml", "[server]\nworkers = 2\n")]);
    let current = Current::new(snapshot_of(&before, "nvs.toml"));

    let reload = current
        .publish(Arc::unwrap_or_clone(snapshot_of(&after, "nvs.toml")))
        .expect("this tree deserializes");

    assert_eq!(
        reload.boot.iter().map(|row| row.key).collect::<Vec<_>>(),
        vec!["server.workers"]
    );
    assert_eq!(reload.snapshot.config.server, None);
}

/// Each `Boot` row, and a tree before and after a reload that changes the key it governs.
const BOOT_CHANGES: &[(&str, &str, &str)] = &[
    (
        "debug.listen",
        "[debug]\nlisten = \"127.0.0.1:8137\"\n",
        "[debug]\nlisten = \"127.0.0.1:8138\"\n",
    ),
    (
        "debug.url",
        "[debug]\nurl = \"https://debug.example.com\"\n",
        "[debug]\nurl = \"https://debug.example.com:8443\"\n",
    ),
    (
        "debug.tls_cert_file",
        "[debug]\ntls_cert_file = \"/etc/novis/debug.crt\"\n",
        "[debug]\ntls_cert_file = \"/etc/novis/other.crt\"\n",
    ),
    (
        "debug.tls_key_file",
        "[debug]\ntls_key_file = \"/etc/novis/debug.key\"\n",
        "[debug]\ntls_key_file = \"/etc/novis/other.key\"\n",
    ),
    (
        "debug.token_file",
        "[debug]\ntoken_file = \"/etc/novis/debug.token\"\n",
        "[debug]\ntoken_file = \"/etc/novis/other.token\"\n",
    ),
    (
        "debug.remote.listen",
        "[debug.remote]\nlisten = \"127.0.0.1:8139\"\n\
         keys = [{ name = \"ana\", key = \"ed25519:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=\" }]\n",
        "[debug.remote]\nlisten = \"127.0.0.1:8140\"\n\
         keys = [{ name = \"ana\", key = \"ed25519:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=\" }]\n",
    ),
    (
        "debug.server",
        "[[debug.server]]\nname = \"web\"\naddress = \"web.example.com:8139\"\n",
        "[[debug.server]]\nname = \"web\"\naddress = \"web.example.com:8140\"\n",
    ),
    (
        "server.listen",
        "[server]\nlisten = [\"127.0.0.1:8080\"]\n",
        "[server]\nlisten = [\"127.0.0.1:8081\"]\n",
    ),
    (
        "server.socket_mode",
        "[server]\nsocket_mode = \"0660\"\n",
        "[server]\nsocket_mode = \"0600\"\n",
    ),
    (
        "server.workers",
        "[server]\nworkers = 4\n",
        "[server]\nworkers = 2\n",
    ),
    (
        "server.watchdog_margin",
        "[server]\nwatchdog_margin = \"5s\"\n",
        "[server]\nwatchdog_margin = \"2s\"\n",
    ),
];

/// The value at a dotted path of a raw tree, or `None` when nothing is written there.
fn written_at<'a>(table: &'a toml::Table, dotted: &str) -> Option<&'a toml::Value> {
    let mut parts = dotted.split('.');
    let mut value = table.get(parts.next()?)?;
    for part in parts {
        value = value.as_table()?.get(part)?;
    }
    Some(value)
}

/// `rule:config/a-reload-names-what-it-could-not-apply`, once per `Boot` row: a reload that changes
/// the key a row governs names that row and nothing else, and the published tree still holds the
/// running value. `every_directive_has_a_live_apply_proof_or_a_restart_proof` in
/// `tests/directives.rs` names this case as the restart proof of every `Boot` row, so a `Boot` row
/// with no line in [`BOOT_CHANGES`] fails here.
// covers: directive:server.listen, directive:server.socket_mode, directive:server.workers
// covers: directive:server.watchdog_margin, directive:debug.listen, directive:debug.tls_cert_file
// covers: directive:debug.tls_key_file, directive:debug.token_file, directive:debug.url
#[test]
fn every_boot_row_a_reload_changes_is_named_and_keeps_its_running_value() {
    use nvs_config::directive::{Apply, DIRECTIVES};

    let boot: Vec<&str> = DIRECTIVES
        .iter()
        .filter(|row| row.apply == Apply::Boot)
        .map(|row| row.key)
        .collect();
    let listed: Vec<&str> = BOOT_CHANGES.iter().map(|(key, _, _)| *key).collect();
    assert_eq!(
        listed, boot,
        "every `Boot` row needs one line in `BOOT_CHANGES`, in registry order"
    );

    for (key, before, after) in BOOT_CHANGES {
        let running = snapshot_of(&Fake::with(&[("nvs.toml", before)]), "nvs.toml");
        let current = Current::new(Arc::clone(&running));
        let reload = current
            .publish(Arc::unwrap_or_clone(snapshot_of(
                &Fake::with(&[("nvs.toml", after)]),
                "nvs.toml",
            )))
            .unwrap_or_else(|err| panic!("`{key}`: the reload was refused: {}", err.message));

        assert_eq!(
            reload.boot.iter().map(|row| row.key).collect::<Vec<_>>(),
            vec![*key],
            "a reload that changed `{key}` has to name that row, and only it"
        );
        assert_eq!(
            written_at(&reload.snapshot.table, key),
            written_at(&running.table, key),
            "a reload that changed `{key}` put the new value in force"
        );
    }
}

/// `rule:config/reloadability-is-its-own-field`'s `Boot` set, and no other row is `Boot`. A port
/// below 1024 needs a privilege the process dropped, `socket_mode` is applied when that socket is
/// bound, `workers` sizes what each core holds, and `watchdog_margin` is read by the one watchdog
/// the process builds when it starts. `nvs debug` binds `[debug] listen`, reads `url` and loads its
/// three files once, when it starts, and binds `[debug.remote] listen` and reads `[[debug.server]]` once too. A
/// row added as `Boot` beside them is a key an operator
/// restarts for, so it fails here until the rule names it.
#[test]
fn only_the_rules_restart_keys_are_boot() {
    use nvs_config::directive::{Apply, DIRECTIVES};

    let boot: Vec<&str> = DIRECTIVES
        .iter()
        .filter(|row| row.apply == Apply::Boot)
        .map(|row| row.key)
        .collect();
    assert_eq!(
        boot,
        [
            "debug.listen",
            "debug.url",
            "debug.tls_cert_file",
            "debug.tls_key_file",
            "debug.token_file",
            "debug.remote.listen",
            "debug.server",
            "server.listen",
            "server.socket_mode",
            "server.workers",
            "server.watchdog_margin"
        ],
        "only the rule's restart keys may be `Boot`"
    );
}

/// `rule:config/the-config-is-an-immutable-snapshot`'s validate-then-publish: a reload whose tree does not parse
/// never reaches [`Current::publish`] at all, so the snapshot serving is the one that was already
/// serving, and the refusal names the line an operator has to fix rather than a byte offset.
#[test]
fn a_malformed_file_leaves_the_previous_snapshot_serving_and_names_the_line() {
    let before = Fake::with(&[("nvs.toml", "[limits]\nmemory = \"128M\"\n")]);
    let current = Current::new(snapshot_of(&before, "nvs.toml"));

    // The `[limits]` block above it is well formed and would have raised the ceiling, so what the
    // case measures is the refusal and not a reload that had nothing to say.
    let broken = "[limits]\nmemory = \"512M\"\n\n[server\nlisten = [\"127.0.0.1:8080\"]\n";
    let after = Fake::with(&[("nvs.toml", broken)]);
    let mut sources = SourceMap::new();
    let refusal = resolve(&Roots::Files(vec![p("nvs.toml")]), &mut sources, &after)
        .expect_err("an unclosed table header is refused");

    let span = refusal
        .primary_span()
        .expect("a refusal carries the line that caused it");
    let file = sources.file(span.file);
    let (line, _) = file.line_col(span.start);
    assert_eq!(
        file.line_text(line),
        Some("[server"),
        "the refusal points at the unclosed header, not at the file",
    );

    // Nothing was published, so the request starting now reads what the request before it read.
    assert_eq!(limits(&current.load()).memory, text("128M"));
}

/// The snapshot whose `[[extension]]` array carries `pins`, over a tree that is otherwise the same
/// one every time — so the only thing two of these differ by is the extension set. Each pin is a
/// two-digit stem repeated to the 64 digits a pin must be.
fn pinned(pins: &[&str]) -> Arc<Snapshot> {
    let mut written = String::from("[limits]\nmemory = \"128M\"\n");
    for pin in pins {
        let digest = pin.repeat(32);
        written.push_str(&format!(
            "\n[[extension]]\npath = \"ext/{pin}.nvsx\"\nsha256 = \"{digest}\"\n"
        ));
    }
    let fs = Fake::with(&[("nvs.toml", &written), ("srv/www/index.nvs", "")]);
    snapshot_of(&fs, "srv/www/index.nvs")
}

/// `rule:config/the-extension-set-is-in-every-unit-key`: one `env_hash` over the extension set, and **both** compiled-unit cache keys carry
/// it — the on-disk `BLAKE3(content_hash ‖ env_hash)` and the in-memory
/// `UnitKey { path, content_hash, probe_hash, env_hash }`. Asked of both keys together, because the rule's whole
/// content is that they move as one: a key built out of the source digest alone still looks right
/// beside a case that only asks the other one. The last block is the source "hashed once": both keys
/// take the source's digest, and the on-disk key is a derivation of it rather than either input
/// passed through.
#[test]
fn env_hash_is_carried_by_both_cache_keys() {
    let grants = Grants::default();
    let one = env_hash(&pinned(&["aa", "bb"]).config, &grants);
    let reordered = env_hash(&pinned(&["bb", "aa"]).config, &grants);
    let changed = env_hash(&pinned(&["aa", "cc"]).config, &grants);
    assert_eq!(
        one, reordered,
        "the unit key hashes the pins sorted, so the set is order-independent"
    );
    assert_ne!(one, changed, "a changed pin is a changed environment");
    assert_ne!(
        one,
        env_hash(&pinned(&["aa"]).config, &grants),
        "a dropped extension is one too",
    );

    let source = content_hash(b"<?nvs\necho 1;\n");
    let path = p("srv/www/index.nvs");

    // On disk. Same source, two environments, two entries — which is the hole the rule closes.
    assert_ne!(
        artifact_key(source, one),
        artifact_key(source, changed),
        "the on-disk key carries env_hash",
    );
    assert_eq!(artifact_key(source, one), artifact_key(source, reordered));

    // In memory. Same path and same content, two environments, two units.
    let unprobed = ProbeHash::unrecorded();
    assert_ne!(
        UnitKey::new(&path, source, unprobed, one),
        UnitKey::new(&path, source, unprobed, changed),
        "the in-memory key carries env_hash",
    );
    assert_eq!(
        UnitKey::new(&path, source, unprobed, one),
        UnitKey::new(&path, source, unprobed, reordered)
    );

    // And it is the value itself that is carried, not a second derivation of the same inputs.
    assert_eq!(UnitKey::new(&path, source, unprobed, one).env(), one);
    assert_eq!(
        UnitKey::new(&path, source, unprobed, one).content_hash(),
        source
    );

    // The on-disk key is derived from the digest, not either input handed back.
    let key = artifact_key(source, one);
    assert_ne!(key, source, "the key is not the content hash");
    assert_ne!(key, one.digest(), "the key is not the env hash");
    assert_ne!(
        key,
        artifact_key(content_hash(b"<?nvs\necho 2;\n"), one),
        "a changed source is a changed key",
    );
}

/// `rule:packaging/autoload-probes-fold-into-the-cache-key`: what a unit's `autoload` resolution
/// probed is a field of that unit's key, so a file appearing *in front of* the one the resolution
/// reached is a different unit — with no byte of anything the first compile hashed having changed.
/// Asked as the three properties a cache rests on: the trace is ordered, an empty trace is a real
/// value rather than the absent one, and the field is carried so a compile can re-key its own
/// result without respelling the other three.
#[test]
fn a_units_key_carries_what_its_autoload_resolution_probed() {
    let env = env_hash(&pinned(&["aa", "bb"]).config, &Grants::default());
    let source = content_hash(b"<?nvs\necho 1;\n");
    let path = p("srv/www/index.nvs");

    let reached = probe_hash(&[p("vendor/compat/Thing.nvs")]);
    let shadowed = probe_hash(&[p("src/Thing.nvs"), p("vendor/compat/Thing.nvs")]);
    assert_ne!(
        UnitKey::new(&path, source, reached, env),
        UnitKey::new(&path, source, shadowed, env),
        "a path probed in front of the one that was reached is another unit",
    );
    assert_ne!(
        shadowed,
        probe_hash(&[p("vendor/compat/Thing.nvs"), p("src/Thing.nvs")]),
        "the same two paths probed the other way round are another resolution",
    );

    // A program declaring no `autoload` probes nothing, and that is an answer rather than the
    // absence of one: its unit is an ordinary hit rather than a key no lookup can ever spell.
    assert_eq!(probe_hash(&[]), probe_hash(&[]));
    assert_ne!(probe_hash(&[]), ProbeHash::unrecorded());
    assert_eq!(ProbeHash::unrecorded().digest(), None);
    assert!(probe_hash(&[]).digest().is_some());

    let claimed = UnitKey::new(&path, source, ProbeHash::unrecorded(), env);
    assert_eq!(claimed.probes(), ProbeHash::unrecorded());
    let published = claimed.clone().with_probes(reached);
    assert_eq!(published.probes(), reached);
    assert_eq!(
        published,
        UnitKey::new(&path, source, reached, env),
        "re-keying names the same unit the trace would have been spelled into",
    );
    assert_ne!(published, claimed);
}

/// `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s two revalidation directives, read off the merged tree: what a resolve
/// looks at when it re-checks a compiled path, and how often it may look at all. Both are
/// `System`-class, so what the snapshot holds is what the process runs with — nothing re-reads
/// them per request, and `nvs_config::cache`'s own doc is where the defaults are decided.
#[test]
fn the_opcache_block_is_read_into_a_revalidation_policy() {
    let written = |block: &str| {
        let fs = Fake::with(&[("nvs.toml", block), ("srv/www/index.nvs", "")]);
        Revalidation::from_config(&snapshot_of(&fs, "srv/www/index.nvs").config)
    };

    assert_eq!(
        written("").freq,
        Revalidation::default().freq,
        "a tree with no `[opcache]` block runs the default cap"
    );
    assert_eq!(
        written("[opcache]\nvalidate = \"hash\"\n").validate,
        Validate::Hash
    );
    assert_eq!(
        written("[opcache]\nvalidate = true\n").validate,
        Validate::Mtime,
        "PHP's `validate_timestamps = 1`, which is what an operator transcribes",
    );
    assert_eq!(
        written("[opcache]\nrevalidate_freq = \"500ms\"\n").freq,
        Duration::from_millis(500),
        "the one quantity parser reads this exactly as it reads a `[limits]` duration",
    );
    assert_eq!(
        written("[opcache]\nrevalidate_freq = false\n").freq,
        Duration::ZERO,
        "`rule:config/set-changes-only-listed-keys`'s `false` removes the cap, which is a check on every resolve",
    );
}

/// `rule:config/opcache-revalidation-is-system-class`'s refusal: `validate` has two values, and a
/// tree writing anything else does not load. `never` and the boolean `false` that meant it are the
/// two an operator is likely to write — one from an older Novis, one from PHP — and a word that
/// spells nothing is refused the same way rather than read as the default.
#[test]
fn validate_never_does_not_load_and_names_mtime_and_hash() {
    for block in [
        "[opcache]\nvalidate = \"never\"\n",
        "[opcache]\nvalidate = false\n",
        "[opcache]\nvalidate = \"sometimes\"\n",
        "[mode]\ndefault = \"development\"\n\n[opcache]\nvalidate = \"never\"\n",
    ] {
        let fs = Fake::with(&[("nvs.toml", block), ("srv/www/index.nvs", "")]);
        let Err(refused) = resolve(
            &Roots::Files(vec![p("nvs.toml")]),
            &mut SourceMap::new(),
            &fs,
        ) else {
            panic!("`{block}` loaded");
        };
        assert_eq!(
            refused.code,
            Some(nvs_diagnostics::code::E_BAD_DIRECTIVE),
            "{block}"
        );
        let said = format!("{refused:?}");
        for value in ["mtime", "hash", "nvs.toml"] {
            assert!(
                said.contains(value),
                "`{block}` did not name {value}: {said}"
            );
        }
    }
}

/// `validate`'s default is `mtime`, and the run mode does not choose it: a host that writes no
/// mode, one in `production` and one in `development` all check every file by its stamp. A
/// written value still wins, and the rate cap beside it is not a mode row either
/// (`rule:config/opcache-revalidation-is-system-class`).
#[test]
fn validate_defaults_to_mtime_in_production_and_development() {
    let written = |block: &str| {
        let fs = Fake::with(&[("nvs.toml", block), ("srv/www/index.nvs", "")]);
        Revalidation::from_config(&snapshot_of(&fs, "srv/www/index.nvs").config)
    };

    for block in [
        "",
        "[mode]\ndefault = \"production\"\n",
        "[mode]\ndefault = \"development\"\n",
    ] {
        assert_eq!(written(block).validate, Validate::Mtime, "{block}");
    }
    assert_eq!(
        written("[mode]\ndefault = \"production\"\n\n[opcache]\nvalidate = \"hash\"\n").validate,
        Validate::Hash,
    );

    // The cap keeps its own default under either mode.
    assert_eq!(
        written("[mode]\ndefault = \"development\"\n").freq,
        Revalidation::default().freq,
    );
    assert_eq!(
        written("[mode]\ndefault = \"production\"\n").freq,
        Revalidation::default().freq,
    );
}

/// `settle`'s default is a startup row: one second on a host that writes no mode or `production`,
/// a tenth of one in `development`. A written value wins in either mode, because the mode supplies
/// a default and nothing more (`rule:config/a-startup-default-is-never-flipped`).
#[test]
fn settle_defaults_to_one_second_in_production_and_25ms_in_development() {
    let written = |block: &str| {
        let fs = Fake::with(&[("nvs.toml", block), ("srv/www/index.nvs", "")]);
        Revalidation::from_config(&snapshot_of(&fs, "srv/www/index.nvs").config).settle
    };

    assert_eq!(written(""), Duration::from_secs(1));
    assert_eq!(
        written("[mode]\ndefault = \"production\"\n"),
        Duration::from_secs(1)
    );
    assert_eq!(
        written("[mode]\ndefault = \"development\"\n"),
        Duration::from_millis(25)
    );
    // A block that writes another `[opcache]` key still takes the mode's row for this one.
    assert_eq!(
        written("[mode]\ndefault = \"development\"\n\n[opcache]\nvalidate = \"hash\"\n"),
        Duration::from_millis(25)
    );
    assert_eq!(
        written("[mode]\ndefault = \"development\"\n\n[opcache]\nsettle = \"3s\"\n"),
        Duration::from_secs(3)
    );
    assert_eq!(
        written("[mode]\ndefault = \"production\"\n\n[opcache]\nsettle = \"250ms\"\n"),
        Duration::from_millis(250)
    );
    assert_eq!(
        written("[opcache]\nsettle = false\n"),
        Duration::ZERO,
        "`false` is no wait, which compiles a change as soon as a check sees it",
    );
}

/// `settle` is `System` — a request can neither hold a fix back nor force a compile per keystroke —
/// and `Reload`: a reload that changes it names no `Boot` key, and the published snapshot reads the
/// new value, including the startup row of a mode the same reload changed
/// (`rule:config/opcache-revalidation-is-system-class`, `rule:config/reloadability-is-its-own-field`).
#[test]
fn settle_is_not_settable_and_reloadable() {
    use nvs_config::directive::{Apply, lookup};

    let row = lookup("opcache.settle").expect("`opcache.settle` has a registry row");
    assert_eq!(row.apply, Apply::Reload);
    assert_eq!(nvs_config::settable::how("opcache.settle"), None);

    let before = Fake::with(&[("nvs.toml", "[opcache]\nsettle = \"2s\"\n")]);
    let after = Fake::with(&[("nvs.toml", "[opcache]\nsettle = \"500ms\"\n")]);
    let current = Current::new(snapshot_of(&before, "nvs.toml"));
    let reload = current
        .publish(Arc::unwrap_or_clone(snapshot_of(&after, "nvs.toml")))
        .expect("this tree deserializes");
    assert!(reload.boot.is_empty(), "{:?}", reload.boot);
    assert_eq!(
        Revalidation::from_config(&current.load().config).settle,
        Duration::from_millis(500)
    );

    let into_development = Fake::with(&[("nvs.toml", "[mode]\ndefault = \"development\"\n")]);
    let reload = current
        .publish(Arc::unwrap_or_clone(snapshot_of(
            &into_development,
            "nvs.toml",
        )))
        .expect("this tree deserializes");
    assert!(reload.boot.is_empty(), "{:?}", reload.boot);
    assert_eq!(
        Revalidation::from_config(&current.load().config).settle,
        Duration::from_millis(25)
    );
}
