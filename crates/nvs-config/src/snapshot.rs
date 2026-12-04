//! `rule:config/the-config-is-an-immutable-snapshot`: the immutable snapshot a request clones at start.
//!
//! A [`Snapshot`] is one entry file's whole answer — the global tree with that file's `[[app]]`
//! blocks folded over it (`rule:config/every-matching-app-block-applies-least-specific-first`) — built once at boot or reload and never mutated
//! afterwards. [`Snapshot::host`] is the one that is for no file: the global tree alone, which every
//! process-wide key and the door read.
//!
//! **One publish is a [`Published`] set**: the host's snapshot, and the way from an entry
//! file to its own. Entries whose blocks form the same chain share one snapshot, folded over the
//! host's tree after its `Boot` carry and carrying the host's generation, and an entry no block
//! matches gets the host's [`Arc`] itself. [`Current`] holds the published set; a request clones an
//! [`Arc`] out of it when it starts and reads that clone for its whole life, so a reload landing
//! mid-request is invisible to it and no request ever sees half of one tree and half of another.
//! `Core\Config::set` writes a per-request overlay *over* this value and never into it
//! (`rule:config/ini-set-is-core-config-set`).
//!
//! **The per-app fold is [`resolve`](crate::resolve)'s `merge_table`, over the global table, one
//! block at a time in [`matching`](crate::app::matching)'s order** — not [`app::layer`]'s effective
//! block folded over the global tree afterwards. The two produce the same values, and this one also
//! produces the right *origins*: a key that a block overrode has to name the file that block was
//! written in, and an effective block folded from three files has one origin for all of its keys.
//! So [`app::layer`] answers "what is the effective `[[app]]` block", which is `rule:config/check-and-dump-audit-the-tree-offline`'s per-app
//! `nvs config dump`, and this module does not go through it.
//!
//! **A changed `Boot` directive does not take effect** (`rule:config/reloadability-is-its-own-field`). [`Current::publish`] is
//! the only place that can know, because it holds both trees: it carries each changed `Boot` key's
//! *running* value into the incoming snapshot and names the directive in its [`Reload`]. Reporting
//! alone would not be enough — the new value would still be sitting in the snapshot everything
//! reads — so the report and the carry are one operation.
//!
//! Cost: one owned `Config` and one owned `toml::Table` per snapshot, shared by every request that
//! clones the `Arc` and dropped when the last of them finishes. A publish holds one per distinct
//! chain of blocks plus the host's, and one map entry per entry file it resolved. That is
//! O(in-flight publishes), which is one plus however many outlived a reload, and never
//! O(requests). Per request it is one load of [`Current::generation`] where a server core keeps
//! its own record of the set, or an `RwLock` read and an `Arc` clone where a reader does not, and
//! one map lookup for the entry's snapshot.
//!

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

#[cfg(debug_assertions)]
use nvs_diagnostics::shared;
use nvs_diagnostics::{Diagnostic, code};

use crate::app;
use crate::directive::{Apply, DIRECTIVES, Directive, governs};
use crate::resolve::{Files, Origin, Override, Resolved};
use crate::secret::Secret;
use crate::tree::{App, Config};

/// The number [`Snapshot::build`] takes for the tree it is building.
///
/// Monotonic and never reused, so that a number a store kept can be compared against a generation
/// that no longer exists. It starts at 1 because [`Default`] is 0, and a snapshot nothing built must
/// not be mistaken for the first one that was.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// One entry file's effective configuration, immutable once built — `rule:config/the-config-is-an-immutable-snapshot`.
///
/// [`Default`] is the configuration of a host with **no configuration file anywhere**, which
/// `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults` step 4 makes a valid state rather than an error: no directive set, no capability
/// granted, no entry file named. It is what an embedder that has built no tree holds and what a
/// test that is about something else asks for, and it grants nothing — every capability question
/// against it is a refusal, so it cannot be the shape a permission leaks through.
///
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// The effective tree: the global configuration with every matching `[[app]]` block's
    /// directives folded over it. Its `app` roster is **empty** — the blocks that produced this
    /// snapshot are [`blocks`](Snapshot::blocks), and leaving the roster here would read as a list
    /// of applications this one request has rather than as the host's whole set.
    pub config: Config,
    /// The table [`config`](Snapshot::config) was deserialized from, kept for the reason
    /// [`Resolved::table`](crate::resolve::Resolved::table) is: `rule:config/check-and-dump-audit-the-tree-offline`'s `nvs config dump --origin`
    /// renders keys the typed tree has no field for, and [`Current::publish`] compares two trees
    /// key by key, which the typed tree cannot be turned back into.
    ///
    /// **This is the half a driver reads**, even though a driver never touches a `toml::Value`:
    /// [`retype`](Snapshot::retype) derives `config` from *this*, so it is authoritative and
    /// `config` is a view of it. A resolving pass that writes a path into `config` alone has
    /// written somewhere this overwrites — `retype`'s own doc § *The seam every `resolve()` pass is
    /// measured against* is the rule, and the sound answers to it.
    pub table: toml::Table,
    /// The entry file [`Snapshot::build`] built this snapshot for, canonical. `None` for
    /// [`Snapshot::host`]'s, which is for no file, and for a [`Published`] set's per-chain one,
    /// which every entry matching that chain shares: [`blocks`](Snapshot::blocks) names the chain.
    pub entry: Option<PathBuf>,
    /// This snapshot's number: unique in this process, never reused, and 0 for one no boot built.
    ///
    /// A generation needs an identity that a store outliving it can hold, and its address is not
    /// one — `nvs_stdlib::cache`'s memory tier keys an entry on the generation it was written
    /// under, and a later snapshot allocated where a dropped one sat would read the entries the
    /// first had written. [`Snapshot::build`] takes the next number; a clone carries the same one,
    /// because a copy of a tree *is* that configuration.
    pub generation: u64,
    /// The `[[app]]` block's `mode` key, from the most specific block that set one. It sits on the block rather than in
    /// a sub-table, so it is read off directly instead of merged: the global `[mode]` is a table
    /// with `default` and `ceiling` in it, and folding a string over that would replace both.
    pub mode: Option<String>,
    /// The `[[app]]` block's `origin` key (`rule:config/origin-is-a-block-key-and-there-is-no-app-table`) — what `Core\Router::urlAbsolute` prepends (`rule:http-server/a-mount-table-expands-at-boot`), from the most
    /// specific block that set one, and read off directly for [`mode`](Snapshot::mode)'s reason.
    /// This is a URL and never a [`struct@Origin`], which is where a value was written.
    pub origin: Option<String>,
    /// The `[[app]]` blocks that matched, least-specific first, by the canonical path each is keyed
    /// on. This is `rule:config/every-matching-app-block-applies-least-specific-first`'s `info: app blocks: …` line, already in order.
    ///
    pub blocks: Vec<PathBuf>,
    /// The whole `[[app]]` roster as written, which [`table`](Snapshot::table) does not carry for
    /// [`config`](Snapshot::config)'s reason. [`reload::reload`](crate::reload::reload) compares
    /// it as the one `app` leaf, so a reload that moves any block's key names `app` as applied.
    pub roster: Option<toml::Value>,
    /// Every file the tree was read from, in the order `rule:config/later-wins-and-every-override-is-recorded` read them.
    pub files: Vec<PathBuf>,
    /// Every path the tree looked at without reading it as a file —
    /// [`Resolved::probed`](crate::resolve::Resolved::probed).
    pub probed: Vec<PathBuf>,
    /// Every override, in the order they happened: the tree's own first (`rule:config/later-wins-and-every-override-is-recorded`), then each
    /// block's over what it replaced. Both carry both origins, because both came from one merge.
    ///
    pub overrides: Vec<Override>,
    /// Where every leaf in [`table`](Snapshot::table) was written, by dotted key. A block's key
    /// names that block's own file, which is the whole reason the fold runs a block at a time.
    pub origins: BTreeMap<String, Origin>,
    /// What the tree was only advised about — a readable secret file, `W1005`. Carried so a reload
    /// can report it again: the file it names may have been re-created between the two reads.
    pub warnings: Vec<Diagnostic>,
    /// `rule:config/a-secret-is-a-file-whose-content-is-the-value`'s secrets, by the key each is the value of — `db.main.password`. Carried
    /// rather than folded into [`table`](Snapshot::table) for [`mod@crate::secret`]'s reason, and
    /// carried rather than dropped because it is where the value *is*: the table this snapshot
    /// deserializes has the `_file` sibling and no content, so [`retype`](Snapshot::retype) puts
    /// these back every time it runs and `Core\Config::get` reads them from here.
    pub secrets: BTreeMap<String, Secret>,
    /// The limits this snapshot resolves once, on the first read ([`crate::limits`]). Empty in
    /// every snapshot built and in every clone.
    pub limits: crate::limits::Cell,
}

impl Snapshot {
    /// Whether `[log] access` is `true` for a request under this snapshot: what the file wrote, or
    /// the mode's default (`rule:config/a-mode-is-five-defaults`). Read off the resolved limits,
    /// so asking makes no allocation once one request has read them.
    #[must_use]
    pub fn access_log(self: &Arc<Self>) -> bool {
        crate::limits::resolved(self).access
    }

    /// Whether `[debug] store` is on for a request under this snapshot that has not set it itself.
    /// Read off the resolved limits, as [`access_log`](Snapshot::access_log) is, so the door asks it
    /// before it builds a [`crate::Request`].
    #[must_use]
    pub fn debug_store(self: &Arc<Self>) -> bool {
        crate::limits::resolved(self).debug_store
    }

    /// Whether a record the server writes under this snapshot names the client address: `[log]
    /// client_ip`, `true` unless the file wrote `false`
    /// (`rule:http-server/a-log-line-can-leave-out-the-client-address`). Read off the resolved
    /// limits, as [`access_log`](Snapshot::access_log) is.
    #[must_use]
    pub fn client_ip_logged(self: &Arc<Self>) -> bool {
        crate::limits::resolved(self).client_ip
    }

    /// Whether a response the server writes under this snapshot carries the `traceresponse`
    /// header: `[trace] response_header`, `true` unless the file wrote `false`
    /// (`rule:observability/the-traceresponse-header-can-be-turned-off`). Read off the resolved
    /// limits, as [`access_log`](Snapshot::access_log) is.
    #[must_use]
    pub fn trace_response_header(self: &Arc<Self>) -> bool {
        crate::limits::resolved(self).trace_response
    }

    /// The decoded `[http] csrf_key` ([`crate::http::csrf_key`]), or `None` where the tree names
    /// none (`rule:security/csrf-is-on-by-default`). Read off the resolved limits, so the key is
    /// decoded once per snapshot.
    #[must_use]
    pub fn csrf_key(self: &Arc<Self>) -> Option<&[u8]> {
        crate::limits::resolved(self)
            .csrf_key
            .as_ref()
            .map(crate::limits::CsrfKey::bytes)
    }

    /// `[limits] upload_total` in bytes ([`crate::app::upload_total`]), read off the resolved
    /// limits.
    #[must_use]
    pub fn upload_total(self: &Arc<Self>) -> u64 {
        crate::limits::resolved(self).upload_total
    }

    /// `[limits] cancel_on_disconnect` and `disconnect_grace` ([`crate::app::disconnect_for`]),
    /// read off the resolved limits. `None` for a value the boot refuses, which no started server
    /// reads.
    #[must_use]
    pub fn disconnect(self: &Arc<Self>) -> Option<&crate::app::Disconnect> {
        crate::limits::resolved(self).disconnect.as_ref()
    }

    /// The `slow_query` threshold of the `[db.<name>]` block `name`, or `None` where that block
    /// wrote none, there is no such block, or the value does not parse (the boot refuses that
    /// one). Read off the resolved limits, so each block's value is parsed once per snapshot.
    #[must_use]
    pub fn slow_query(self: &Arc<Self>, name: &str) -> Option<std::time::Duration> {
        crate::limits::resolved(self)
            .slow_queries
            .get(name)
            .copied()
    }

    /// `[log] target` with its bounds, or `None` where it names no target. `System` keys, so no
    /// overlay holds them, and this is read off the resolved limits.
    #[must_use]
    pub fn log_sink(self: &Arc<Self>) -> Option<&crate::limits::LogSink> {
        crate::limits::resolved(self).log_sink.as_ref()
    }

    /// Builds the snapshot for `entry` out of an already-resolved tree.
    ///
    /// `entry` is canonicalized first and kept that way, for [`app`]'s reason: every comparison
    /// after this line is against a path that has been through
    /// [`trust::canonical`](crate::trust::canonical), and a `..` or a symlink that has not is how an
    /// entry file inherits an application's capabilities without being inside it.
    ///
    /// # Errors
    ///
    /// `E0605` when `entry` cannot be examined. `E0601` if the folded tree does not deserialize,
    /// which only two blocks writing one key in two shapes can reach, and `E0601` for a `[limits]`
    /// start one block writes above a ceiling another block lowered ([`app::starts`]).
    pub fn build(
        resolved: &Resolved,
        entry: &Path,
        files: &dyn Files,
    ) -> Result<Arc<Self>, Diagnostic> {
        let entry = files.canonical(entry).map_err(|err| {
            crate::resolve::unreadable(entry, &err, "it is the entry file being configured")
        })?;
        Self::folded(resolved, Some(entry), files)
    }

    /// The app folder of the entry this snapshot was built for ([`app::folder`]), or `None` for a
    /// snapshot built for no entry file.
    #[must_use]
    pub fn folder(&self) -> Option<PathBuf> {
        self.entry
            .as_deref()
            .map(|entry| app::folder(entry, &self.blocks))
    }

    /// Builds the snapshot of the host itself: the global tree with **no `[[app]]` block folded**,
    /// because no entry file was named for one to match.
    ///
    /// This is what a server reads its process-wide keys from — `[server]`, `[tls.client]`,
    /// the numbers admission reads — and the base every entry's snapshot in a [`Published`] set is
    /// folded over. [`mode`](Snapshot::mode), [`origin`](Snapshot::origin) and
    /// [`blocks`](Snapshot::blocks) are empty in it for the same reason.
    ///
    /// # Errors
    ///
    /// `E0601` if the tree does not deserialize, which the resolve that produced it already makes
    /// unreachable in practice.
    pub fn host(resolved: &Resolved, files: &dyn Files) -> Result<Arc<Self>, Diagnostic> {
        Self::folded(resolved, None, files)
    }

    /// [`build`](Snapshot::build) and [`host`](Snapshot::host), past the point where they differ:
    /// `entry` is canonical already, and `None` matches no block.
    fn folded(
        resolved: &Resolved,
        entry: Option<PathBuf>,
        files: &dyn Files,
    ) -> Result<Arc<Self>, Diagnostic> {
        let roster = AppBlocks::of(resolved);
        let matching = match &entry {
            Some(entry) => app::matching_canonical(&roster.apps, entry),
            None => Vec::new(),
        };
        let mut snapshot = Self {
            config: Config::default(),
            table: resolved.table.clone(),
            entry,
            generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
            mode: None,
            origin: None,
            blocks: Vec::new(),
            roster: None,
            files: resolved.files.clone(),
            probed: resolved.probed.clone(),
            overrides: resolved.overrides.clone(),
            origins: resolved.origins.clone(),
            warnings: resolved.warnings.clone(),
            // An `[app.secrets]` value is keyed on its block's index, which is the roster's: the
            // fold below puts the matching blocks' own over `secrets.<name>`.
            secrets: resolved
                .secrets
                .iter()
                .filter(|(key, _)| !governs("app", key))
                .map(|(key, secret)| (key.clone(), secret.clone()))
                .collect(),
            limits: crate::limits::Cell::default(),
        };
        // The roster goes with the blocks it lists: it is what *selected* the directives below, and
        // a key of it left in the table would deserialize into `config.app` as the host's whole set
        // of applications sitting inside one application's configuration. Its origins go too — a
        // key naming a value no longer in the table can never be overridden and so has nothing to
        // report.
        snapshot.roster = snapshot.table.remove("app");
        snapshot.origins.retain(|key, _| !governs("app", key));
        snapshot.fold(&roster, &matching, files)?;
        Ok(Arc::new(snapshot))
    }

    /// Folds the blocks `matching` names, least-specific first, over this snapshot's tree, and
    /// retypes it. The one fold [`build`](Snapshot::build), [`host`](Snapshot::host) and a
    /// [`Published`] set's per-chain snapshot all run.
    ///
    /// # Errors
    ///
    /// `E0601` if the folded tree does not deserialize, or if a `[limits]` start in it is above
    /// its `[limits.hard]` ceiling ([`app::starts`]).
    fn fold(
        &mut self,
        roster: &AppBlocks,
        matching: &[usize],
        files: &dyn Files,
    ) -> Result<(), Diagnostic> {
        for &index in matching {
            let block = &roster.apps[index];
            if let Some(key) = app::key_of(block) {
                self.blocks.push(key.to_path_buf());
            }
            // Least-specific first, so the last block to state one of these wins — which is the
            // same later-wins the merge below applies to everything else.
            if block.mode.is_some() {
                self.mode.clone_from(&block.mode);
            }
            if block.origin.is_some() {
                self.origin.clone_from(&block.origin);
            }
            let (Some(directives), Some(origin)) = (&roster.tables[index], &roster.origins[index])
            else {
                continue;
            };
            // `root` and `entry` selected this block and `mode`/`origin` are above; what is left is
            // `[app.limits]` and `[app.capabilities]`, which are the global blocks' own shapes and
            // fold straight onto them.
            let mut directives = directives.clone();
            for key in ["root", "entry", "mode", "origin"] {
                directives.remove(key);
            }
            self.fold_secrets(&roster.secrets[index], origin);
            crate::resolve::merge_table(
                &mut self.table,
                &directives,
                origin,
                "",
                &mut self.origins,
                &mut self.overrides,
            );
        }
        self.retype()?;
        // A start one block writes may meet a ceiling another block lowered, which only the folded
        // tree shows.
        app::starts(&self.config, &self.origins)?;
        // `rule:security/path-scope-canonicalise-then-prefix`'s grant side, canonicalized once and here rather than per check, for the
        // reason an `[[app]]` key is canonicalized at this same point: a root still spelled the way
        // the operator typed it is a comparison against the wrong thing.
        if let Some(capabilities) = self.config.capabilities.as_mut() {
            capabilities.canonicalize(files);
        }
        Ok(())
    }

    /// Puts one `[app.secrets]` block's values over `secrets.<name>`, before the block's table is
    /// merged (`rule:config/settings-and-secrets-are-a-programs-own-values`).
    ///
    /// The value is beside the table, so `merge_table` never sees it, and this records the override
    /// itself, naming the file the replaced half was written in. The replaced `_file` half leaves
    /// the table first: if the block names a file of its own, the merge after this puts it back,
    /// and if the block writes the value inline, no file is in force.
    fn fold_secrets(&mut self, secrets: &BTreeMap<String, Secret>, origin: &Origin) {
        for (name, secret) in secrets {
            let key = format!("{}.{name}", crate::settings::SECRETS);
            let file_key = format!("{key}_file");
            if let Some(toml::Value::Table(block)) = self.table.get_mut(crate::settings::SECRETS) {
                block.remove(&format!("{name}_file"));
            }
            let replaced = self
                .origins
                .remove(&file_key)
                .or_else(|| self.origins.get(&key).cloned());
            self.origins.insert(key.clone(), origin.clone());
            if let Some(replaced) = replaced {
                self.overrides.push(Override {
                    key: key.clone(),
                    replaced,
                    winner: origin.clone(),
                });
            }
            self.secrets.insert(key, secret.clone());
        }
    }

    /// Deserializes [`table`](Snapshot::table) into [`config`](Snapshot::config), and puts
    /// [`secrets`](Snapshot::secrets) back onto it.
    ///
    /// The second half is not an afterthought: `rule:config/a-secret-is-a-file-whose-content-is-the-value`'s value is carried beside the table
    /// and never in it, so a typed tree deserialized from the table alone has every
    /// `password_file` and no `password`. Every path that produces a [`Config`] here goes through
    /// this function for that reason — the build below and the `Boot` carry a reload does — and a
    /// second deserialization written anywhere else would silently drop the credential.
    ///
    /// # The seam every `resolve()` pass is measured against
    ///
    /// A pass that rewrites [`config`](Snapshot::config) in place has written to the half this
    /// function overwrites, so it only reaches a driver if one of the following is true — and
    /// [`resolve`](crate::resolve)'s rewriting passes use one each:
    ///
    /// - It writes the **table** as well, as [`db::canonicalize`](crate::db::canonicalize) does
    ///   through its `rewrite`. This is the default and the one a new pass should reach for.
    /// - Its value is carried **beside** the table and re-applied by the line above —
    ///   `rule:config/a-secret-is-a-file-whose-content-is-the-value`'s secrets, which may not be in the table at all.
    /// - Its key is read off `resolved.config` **before** any retype and then removed from the
    ///   table, as [`app::canonicalize`](crate::app::canonicalize)'s roster is: [`build`] reads
    ///   `resolved.config.app` directly and then drops `app` from the snapshot's table, so nothing
    ///   here re-derives it.
    ///
    /// Each mechanism answers a different question, rather than one question answered over and
    /// over: a secret must not reach the table, and the `[[app]]` roster must not
    /// survive into a per-app snapshot. What they share is the rule a new pass is checked
    /// against — **a rewrite of `config` that neither reaches the table nor is re-applied here is
    /// lost, silently, at the first thing that retypes.** The read-only passes beside them
    /// (`db::validate`, `app::bound`, `queue::validate`, `schedule::validate`, `http::validate`)
    /// rewrite nothing and so have no seam to cross.
    ///
    /// [`build`]: Snapshot::build
    ///
    /// # Errors
    ///
    /// `E0601` when the table does not fit the typed tree.
    fn retype(&mut self) -> Result<(), Diagnostic> {
        self.config = toml::Value::Table(self.table.clone())
            .try_into::<Config>()
            .map_err(|err| {
                Diagnostic::error(code::E_BAD_DIRECTIVE, err.message().to_string()).with_note(
                    "the global tree and every `[[app]]` block were typed on their own before they \
                     were merged, so this can only be two of them writing one key in two shapes"
                        .to_string(),
                )
            })?;
        crate::secret::apply(&mut self.config, &self.secrets);
        Ok(())
    }

    /// Carries this snapshot's `Boot` values into `next`, returning the directives that changed.
    ///
    /// `rule:config/reloadability-is-its-own-field`: applying one of these would rebind an OS resource or re-create the runtime,
    /// so a reload names it in its result instead. The carry is what makes "does not take effect"
    /// true rather than aspirational — without it the new value is in the snapshot every later
    /// reader sees, and only the thing already bound disagrees with it.
    ///
    /// A row naming a block governs every key beneath it, so the comparison is at the row's own
    /// path and the whole subtree moves together: a `[server]` with one address changed and one
    /// added is one `Boot` change, not two.
    ///
    /// A row whose key is in `keep` is carried and reported the same way, whatever its apply
    /// class — [`Current::publish_keeping`] is why.
    ///
    /// # Errors
    ///
    /// `E0601` if the carried tree does not deserialize, which two trees that each did makes
    /// unreachable.
    ///
    fn carry_boot(
        &self,
        next: &mut Self,
        keep: &[&str],
    ) -> Result<Vec<&'static Directive>, Diagnostic> {
        let mut changed = Vec::new();
        for row in DIRECTIVES
            .iter()
            .filter(|row| row.apply == Apply::Boot || keep.contains(&row.key))
        {
            let running = value_at(&self.table, row.key);
            if running == value_at(&next.table, row.key) {
                continue;
            }
            changed.push(row);
            put_at(&mut next.table, row.key, running);
            // A table read off the tree before this change would describe the old tree.
            next.limits = crate::limits::Cell::default();
            // And the origins with it, so `nvs config dump --origin` names the file the value in
            // force was written in rather than the one that asked for a change nothing applied.
            next.origins.retain(|key, _| !governs(row.key, key));
            for (key, origin) in self.origins.iter().filter(|(key, _)| governs(row.key, key)) {
                next.origins.insert(key.clone(), origin.clone());
            }
        }
        if !changed.is_empty() {
            next.retype()?;
        }
        Ok(changed)
    }
}

/// What publishing a snapshot over a running one produced — `rule:config/the-config-is-an-immutable-snapshot` and `rule:config/reloadability-is-its-own-field`.
///
#[derive(Clone, Debug)]
pub struct Reload {
    /// The snapshot now serving. Requests that started before it still hold the previous one.
    pub snapshot: Arc<Snapshot>,
    /// The `Boot` directives the new tree changed. They are reported and **not** applied:
    /// `snapshot` still carries the running value of each, so the result is the only place the
    /// change exists until a restart.
    pub boot: Vec<&'static Directive>,
}

/// The `[[app]]` roster as a fold reads it: each block's typed half, the table it was written as,
/// and the file it was written in, by the block's index.
///
/// Taken out of the [`Resolved`] tree once, so a [`Published`] set can fold an entry it first meets
/// after the publish without holding the whole resolved tree beside the host's snapshot.
#[derive(Clone, Debug, Default)]
pub struct AppBlocks {
    apps: Vec<App>,
    tables: Vec<Option<toml::Table>>,
    origins: Vec<Option<Origin>>,
    /// Each block's `[app.secrets]` values, by name. The table above has only their `_file` halves.
    secrets: Vec<BTreeMap<String, Secret>>,
}

impl AppBlocks {
    /// The roster `resolved` writes, which [`resolve`](crate::resolve::resolve) has canonicalized.
    #[must_use]
    pub fn of(resolved: &Resolved) -> Self {
        let indices = 0..resolved.config.app.len();
        Self {
            apps: resolved.config.app.clone(),
            tables: indices
                .clone()
                .map(|index| app::block_table(resolved, index))
                .collect(),
            origins: indices
                .clone()
                .map(|index| app::block_origin(resolved, index).cloned())
                .collect(),
            secrets: indices
                .map(|index| {
                    let prefix = format!("app.{index}.{}.", crate::settings::SECRETS);
                    resolved
                        .secrets
                        .iter()
                        .filter_map(|(key, secret)| {
                            let name = key.strip_prefix(&prefix)?;
                            Some((name.to_owned(), secret.clone()))
                        })
                        .collect()
                })
                .collect(),
        }
    }
}

/// One publish: the host's snapshot, and the way from an entry file to its own.
///
/// An entry's snapshot depends only on the chain of blocks [`app::matching`] gives it, so entries
/// matching one chain share one [`Arc`], and an entry no block matches gets the host's. Every
/// snapshot here is the host's tree with the chain folded over it, after the host's `Boot` carry,
/// and carries the host's [`generation`](Snapshot::generation).
///
/// An entry is matched once per publish: eagerly for the entries [`Published::new`] is given, and
/// on first use for any other, which is then kept here. A request that finds its entry already
/// resolved pays one map lookup under a read lock.
///
/// Cost: one snapshot per distinct chain, bounded by the configuration, and one map entry per
/// canonical entry file resolved, bounded by the files on disk. The whole set is dropped when the
/// last request holding a snapshot of it finishes after the next publish.
#[derive(Debug)]
pub struct Published {
    host: Arc<Snapshot>,
    blocks: AppBlocks,
    resolved: RwLock<Resolutions>,
}

/// What a [`Published`] set has matched so far.
#[derive(Debug, Default)]
struct Resolutions {
    /// By canonical entry file.
    entries: HashMap<PathBuf, Arc<Snapshot>>,
    /// By the indices [`app::matching`] gave, least-specific first. Never holds an empty chain.
    chains: HashMap<Vec<usize>, Arc<Snapshot>>,
    /// Each entry's app folder, by the path a host asked with. A host asks with the paths it
    /// holds — a mount's entry, a schedule's script, a worker's entry — so this grows with the
    /// configuration and never with requests.
    folders: HashMap<PathBuf, Arc<Path>>,
}

impl Published {
    /// A set in which every entry runs under `host`: no roster to match against.
    ///
    /// This is a process that built one snapshot for itself — `nvs run`, or a server whose caller
    /// has not handed it the roster.
    #[must_use]
    pub fn host_only(host: Arc<Snapshot>) -> Self {
        crate::limits::resolved(&host);
        Self {
            host,
            blocks: AppBlocks::default(),
            resolved: RwLock::new(Resolutions::default()),
        }
    }

    /// The set for `host` and `blocks`, with every file in `entries` matched and folded now.
    ///
    /// # Errors
    ///
    /// As [`entry`](Published::entry), for the first of `entries` that fails: a block that does
    /// not fold for one mounted entry refuses the whole publish.
    pub fn new(
        host: Arc<Snapshot>,
        blocks: AppBlocks,
        entries: &[PathBuf],
        files: &dyn Files,
    ) -> Result<Self, Diagnostic> {
        crate::limits::resolved(&host);
        let set = Self {
            host,
            blocks,
            resolved: RwLock::new(Resolutions::default()),
        };
        for entry in entries {
            set.entry(entry, files)?;
        }
        Ok(set)
    }

    /// The host's snapshot, which every process-wide key and the door read.
    #[must_use]
    pub fn host(&self) -> &Arc<Snapshot> {
        &self.host
    }

    /// Frees every app folder [`folder`](Published::folder) worked out and kept. The long idle of
    /// `nvs serve` calls it, so the folders of a job or a program that ran once are not kept
    /// past it (`rule:programs/memory-comes-back-to-its-baseline`). The next call for a path works
    /// its folder out again, with one `canonical` of the path.
    ///
    /// # Panics
    ///
    /// As [`folder`](Published::folder).
    pub fn forget_folders(&self) {
        let forgotten = std::mem::take(
            &mut self
                .resolved
                .write()
                .expect("the publish's resolutions are never poisoned")
                .folders,
        );
        drop(forgotten);
    }

    /// Frees the app folder kept for `entry`, and the map's room once it is empty. A core that
    /// kept a folder for a program unloaded in the meantime calls it, so the rest does not depend
    /// on which of the two ran first.
    ///
    /// # Panics
    ///
    /// As [`folder`](Published::folder).
    pub fn forget_folder(&self, entry: &Path) {
        let mut resolved = self
            .resolved
            .write()
            .expect("the publish's resolutions are never poisoned");
        let forgotten = resolved.folders.remove(entry);
        if resolved.folders.is_empty() {
            resolved.folders = HashMap::new();
        }
        drop(resolved);
        drop(forgotten);
    }

    /// Every distinct snapshot this publish has folded so far, the host's among them: what a
    /// process-wide sum over the entries, such as admission's per-request cap, is taken across.
    ///
    /// # Panics
    ///
    /// As [`entry`](Published::entry).
    #[must_use]
    pub fn snapshots(&self) -> Vec<Arc<Snapshot>> {
        let resolved = self
            .resolved
            .read()
            .expect("the publish's resolutions are never poisoned");
        std::iter::once(Arc::clone(&self.host))
            .chain(resolved.chains.values().cloned())
            .collect()
    }

    /// The app folder of `entry` in this publish ([`app::folder`]), which a host stores on the
    /// context it builds ([`Request::set_folder`](crate::Request::set_folder)).
    ///
    /// Worked out once per path and kept, so a request whose entry is known pays one map lookup.
    /// An entry that cannot be examined has the folder its path names: the run that starts from
    /// it fails at its own read of the file.
    ///
    /// # Panics
    ///
    /// If a thread panicked while holding the lock, which nothing under it can do.
    pub fn folder(&self, entry: &Path, files: &dyn Files) -> Arc<Path> {
        let lock = "the publish's resolutions are never poisoned";
        #[cfg(debug_assertions)]
        shared::wrote(shared::Line::PublishLock, 2);
        if let Some(found) = self.resolved.read().expect(lock).folders.get(entry) {
            #[cfg(debug_assertions)]
            shared::wrote(shared::Line::Folder, 2);
            return Arc::clone(found);
        }
        // A path that does not resolve matches no block, and its folder is the one it names.
        let resolved = files.canonical(entry).ok();
        let matched = resolved
            .as_deref()
            .map(|canonical| app::matching_canonical(&self.blocks.apps, canonical))
            .unwrap_or_default();
        let canonical = resolved.unwrap_or_else(|| entry.to_path_buf());
        let keys = app::keys(&self.blocks.apps, &matched);
        let folder: Arc<Path> = app::folder(&canonical, &keys).into();
        let mut resolved = self.resolved.write().expect(lock);
        Arc::clone(
            resolved
                .folders
                .entry(entry.to_path_buf())
                .or_insert(folder),
        )
    }

    /// The snapshot `entry` runs under in this publish.
    ///
    /// `entry` is looked up as given first, which is the whole cost when the caller holds the
    /// canonical path. Otherwise it is canonicalized and matched, and the result is kept under the
    /// canonical path alone, so the set grows with the files on disk and never with spellings.
    ///
    /// # Errors
    ///
    /// `E0605` when `entry` cannot be examined, and `E0601` if its chain does not fold.
    ///
    /// # Panics
    ///
    /// If a thread panicked while holding the lock, which nothing under it can do.
    pub fn entry(&self, entry: &Path, files: &dyn Files) -> Result<Arc<Snapshot>, Diagnostic> {
        if self.blocks.apps.is_empty() {
            #[cfg(debug_assertions)]
            shared::wrote(shared::Line::Snapshot, 2);
            return Ok(Arc::clone(&self.host));
        }
        let lock = "the publish's resolutions are never poisoned";
        #[cfg(debug_assertions)]
        shared::wrote(shared::Line::PublishLock, 2);
        if let Some(found) = self.resolved.read().expect(lock).entries.get(entry) {
            #[cfg(debug_assertions)]
            shared::wrote(shared::Line::Snapshot, 2);
            return Ok(Arc::clone(found));
        }
        let canonical = files.canonical(entry).map_err(|err| {
            crate::resolve::unreadable(entry, &err, "it is the entry file being configured")
        })?;
        #[cfg(debug_assertions)]
        shared::wrote(shared::Line::PublishLock, 2);
        if let Some(found) = self.resolved.read().expect(lock).entries.get(&canonical) {
            #[cfg(debug_assertions)]
            shared::wrote(shared::Line::Snapshot, 2);
            return Ok(Arc::clone(found));
        }
        let chain = app::matching_canonical(&self.blocks.apps, &canonical);
        let known = if chain.is_empty() {
            Some(Arc::clone(&self.host))
        } else {
            self.resolved
                .read()
                .expect(lock)
                .chains
                .get(&chain)
                .cloned()
        };
        let snapshot = match known {
            Some(snapshot) => snapshot,
            None => {
                let mut folded = Snapshot::clone(&self.host);
                folded.fold(&self.blocks, &chain, files)?;
                let folded = Arc::new(folded);
                crate::limits::resolved(&folded);
                let mut resolved = self.resolved.write().expect(lock);
                Arc::clone(resolved.chains.entry(chain).or_insert(folded))
            }
        };
        self.resolved
            .write()
            .expect(lock)
            .entries
            .insert(canonical, Arc::clone(&snapshot));
        Ok(snapshot)
    }
}

/// The published set: what a request clones a snapshot out of at start, and what a reload
/// replaces whole.
///
/// A `RwLock` and not a lock-free cell because the read happens **once per request**, at start,
/// and is an `Arc` clone under a read guard — the contended case is a reload, which is rare, and
/// a dependency bought for one uncontended read is not a trade this crate makes (`rule:packaging/a-c-dependency-answers-two-questions`).
/// The host's snapshot and its entries are one value behind it, so no request reads two publishes.
///
/// **A generation that only a publish moves.** A server core keeps its own record of the set and
/// loads [`generation`](Current::generation) once per request. An equal number means its record
/// is the standing set, read with no lock. A moved one means the core takes the set again with
/// [`published_at`](Current::published_at). The number moves under the write lock, so the set and
/// its number are always read together. What it spends: one word per holder.
#[derive(Debug)]
pub struct Current {
    set: RwLock<Arc<Published>>,
    generation: AtomicU64,
}

impl Current {
    /// The holder, serving `snapshot` to every entry from the moment it exists.
    #[must_use]
    pub fn new(snapshot: Arc<Snapshot>) -> Self {
        Self::of(Published::host_only(snapshot))
    }

    /// The holder, serving `published` from the moment it exists.
    #[must_use]
    pub fn of(published: Published) -> Self {
        Self {
            set: RwLock::new(Arc::new(published)),
            generation: AtomicU64::new(0),
        }
    }

    /// How many sets were published since this holder was made: one atomic load and no lock.
    ///
    /// The number moves after the set it names is stored, so a reader that saw it move takes the
    /// new set or a newer one.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// The published set serving now and its [`generation`](Current::generation), read under one
    /// lock so the two always agree.
    ///
    /// # Panics
    ///
    /// As [`load`](Current::load).
    #[must_use]
    pub fn published_at(&self) -> (u64, Arc<Published>) {
        #[cfg(debug_assertions)]
        {
            shared::wrote(shared::Line::CurrentLock, 2);
            shared::wrote(shared::Line::Publish, 2);
        }
        let set = self
            .set
            .read()
            .expect("the snapshot lock is never poisoned");
        (self.generation(), Arc::clone(&set))
    }

    /// Stores `set` and moves the generation, both under the write lock: the one way a set is
    /// published.
    fn swap(&self, set: Published) {
        let mut held = self
            .set
            .write()
            .expect("the snapshot lock is never poisoned");
        *held = Arc::new(set);
        self.generation.fetch_add(1, Ordering::Release);
    }

    /// The published set serving now, for a request to take its entry's snapshot from.
    ///
    /// # Panics
    ///
    /// As [`load`](Current::load).
    #[must_use]
    pub fn published(&self) -> Arc<Published> {
        #[cfg(debug_assertions)]
        {
            shared::wrote(shared::Line::CurrentLock, 2);
            shared::wrote(shared::Line::Publish, 2);
        }
        Arc::clone(
            &self
                .set
                .read()
                .expect("the snapshot lock is never poisoned"),
        )
    }

    /// The host's snapshot serving now, for a request to hold for its whole life.
    ///
    /// # Panics
    ///
    /// If a thread panicked while holding the lock. Nothing this module does under that lock can
    /// panic — an `Arc` clone and an `Arc` store — so a poisoned lock here would mean the process
    /// is already unwinding through something else.
    #[must_use]
    pub fn load(&self) -> Arc<Snapshot> {
        #[cfg(debug_assertions)]
        {
            shared::wrote(shared::Line::CurrentLock, 2);
            shared::wrote(shared::Line::Snapshot, 2);
        }
        Arc::clone(
            &self
                .set
                .read()
                .expect("the snapshot lock is never poisoned")
                .host,
        )
    }

    /// Publishes `next`, after carrying the running snapshot's `Boot` values into it.
    ///
    /// This is the last of `rule:config/the-config-is-an-immutable-snapshot`'s validate-then-publish
    /// steps and the only one that mutates
    /// anything: everything that can refuse a tree has already run by the time a [`Snapshot`]
    /// exists, so a malformed file leaves the previous snapshot serving because it never reached
    /// here.
    ///
    /// # Errors
    ///
    /// `E0601` if carrying a `Boot` value produces a tree that does not deserialize.
    ///
    /// # Panics
    ///
    /// If a thread panicked while holding the lock — see [`load`](Current::load).
    pub fn publish(&self, next: Snapshot) -> Result<Reload, Diagnostic> {
        self.publish_keeping(next, &[])
    }

    /// [`publish`](Current::publish), which also carries the running value of each `Reload` row
    /// named in `keep`, and reports it beside the `Boot` rows it carried.
    ///
    /// `keep` is for a key whose new resource could not be built, such as an artifact cache
    /// directory that fails the trust check. The key keeps its running value and is reported as
    /// not applied, and the rest of the tree is published. One resource that cannot be built
    /// does not hold back an unrelated change.
    ///
    /// # Errors
    ///
    /// As [`publish`](Current::publish).
    ///
    /// # Panics
    ///
    /// As [`publish`](Current::publish).
    pub fn publish_keeping(&self, next: Snapshot, keep: &[&str]) -> Result<Reload, Diagnostic> {
        let mut next = next;
        let boot = self.load().carry_boot(&mut next, keep)?;
        let snapshot = Arc::new(next);
        self.swap(Published::host_only(Arc::clone(&snapshot)));
        Ok(Reload { snapshot, boot })
    }

    /// Publishes the set built from `next` as the host's snapshot and `blocks` as its roster,
    /// with every file in `entries` matched before anything is swapped.
    ///
    /// The `Boot` carry runs on the host's tree first, so every entry's snapshot is folded over
    /// the running value of each `Boot` key. [`Reload::snapshot`] is the host's.
    ///
    /// # Errors
    ///
    /// As [`publish`](Current::publish), and as [`Published::new`]. Either leaves the previous set
    /// serving.
    ///
    /// # Panics
    ///
    /// As [`publish`](Current::publish).
    pub fn publish_set(
        &self,
        next: Snapshot,
        blocks: AppBlocks,
        entries: &[PathBuf],
        files: &dyn Files,
        keep: &[&str],
    ) -> Result<Reload, Diagnostic> {
        let mut next = next;
        let boot = self.load().carry_boot(&mut next, keep)?;
        let snapshot = Arc::new(next);
        self.swap(Published::new(
            Arc::clone(&snapshot),
            blocks,
            entries,
            files,
        )?);
        Ok(Reload { snapshot, boot })
    }
}

/// The value at a dotted key, or `None` when nothing wrote one.
///
/// Shared with [`request`](crate::request), which asks the same question of a published snapshot
/// on behalf of `Core\Config::get`.
pub fn value_at<'t>(table: &'t toml::Table, key: &str) -> Option<&'t toml::Value> {
    let mut segments = key.split('.');
    let mut value = table.get(segments.next()?)?;
    for segment in segments {
        value = value.as_table()?.get(segment)?;
    }
    Some(value)
}

/// Writes `value` at a dotted key, removing what is there when it is `None`.
///
/// Intermediate tables are created on the way down, because a `Boot` value being carried back into
/// a tree whose new file dropped the whole block still has to land somewhere — and an intermediate
/// left **empty** by a removal is removed with it. `[cache]` with no `dir` in it is a block the
/// operator wrote and this one was never written, which is a difference the override record and
/// `nvs config dump` both report.
fn put_at(table: &mut toml::Table, key: &str, value: Option<&toml::Value>) {
    let Some((head, rest)) = key.split_once('.') else {
        match value {
            Some(value) => table.insert(key.to_string(), value.clone()),
            None => table.remove(key),
        };
        return;
    };
    if value.is_none() && !table.contains_key(head) {
        return;
    }
    let slot = table
        .entry(head.to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    if !slot.is_table() {
        *slot = toml::Value::Table(toml::Table::new());
    }
    if let Some(into) = slot.as_table_mut() {
        put_at(into, rest, value);
        if into.is_empty() {
            table.remove(head);
        }
    }
}
