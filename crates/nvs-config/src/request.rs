//! `rule:config/ini-set-is-core-config-set`: the configuration one request reads, and the overlay it writes over it.
//!
//! A request clones the published [`Snapshot`] once at start (`rule:config/the-config-is-an-immutable-snapshot`) and reads that clone
//! for its whole life. `Core\Config::set` never writes into it: what it writes is the
//! copy-on-write overlay this type holds beside it, so a value one request set is invisible to the
//! next request on the same core and to every request running beside it. That is the whole of what
//! makes the API request-local, and it is a property of the shape rather than of a discipline —
//! there is no `&mut Snapshot` anywhere for a member to reach.
//!
//! **A bare name is a limit's name.** The API is keyed on a directive *name*, and the common
//! call is `Core\Config::set('memory', '512M')`, with no block in it. So a name with no dot
//! that [`value::unit_of`] knows is read and written in `[limits]` — the block `rule:config/set-changes-only-listed-keys` states the
//! request-settable default in — and every other name is the dotted path the file writes. This is
//! not a second rule: it is the empty block [`value::unit_of`] already answers for, made into the
//! one place that decides it.
//!
//! **What `set` refuses, it refuses by returning `false`** (`rule:config/set-changes-only-listed-keys` and `rule:config/ini-set-is-core-config-set`).
//! First a key [`SETTABLE`](crate::settable::SETTABLE) does not list, whatever its value. Then the
//! value checks: a value that does not spell its unit, a value above its ceiling
//! (`[limits.hard]`, or where that is not written the `[limits]` value the run started with,
//! except `memory` on a CLI run), an [`OffOnly`](How::OffOnly) key set to anything but `false`,
//! an assignment that would leave this request holding one of
//! `rule:http-server/cors-is-closed-until-origins-are-named` and
//! `rule:http-server/cookies-are-secure-httponly-and-lax`'s meaningless `[http]` pairs, and a mode
//! outside `rule:http-server/the-mode-ceiling-defaults-to-the-startup-mode`'s ceiling — a name that
//! is not one of the two modes being outside every ceiling. Nothing on this path throws, so a
//! program cannot catch a refusal and cannot tell one from another — which is the API
//! `rule:config/ini-set-is-core-config-set` states and not an omission.
//!
//! **An `OffOnly` key takes `false` and nothing else.** Those are the `[debug]` switches a request
//! may turn off for itself (`rule:errors/debug-dump`,
//! `rule:testing/writing-a-debug-record-to-disk-is-its-own-gate`). Every other value, `true`
//! included, is refused, so no request turns one on, not even back on after turning it off;
//! `restore` is what does that.
//!
//! Cost of the allowlist: one scan of [`SETTABLE`](crate::settable::SETTABLE)'s rows per `set`.
//!
//! **A package sets `[limits]` keys alone, and restores only what a package set**
//! (`rule:security/package-authority-is-granted-one-line-at-a-time`).
//! [`set_as_package`](Request::set_as_package) refuses every key outside `limits.`, and lowers a
//! limit and never raises one. When it lowers a key the application's own code also set, the
//! application's value is kept beside the package's, and
//! [`restore_as_package`](Request::restore_as_package) puts it back, or drops the package's entry
//! where the application set none. A package's `restore` never removes a value the application
//! set. An application `set` or `restore` of the key forgets the kept value, because the entry is
//! the application's again.
//!
//! Cost: one `Arc` clone per request, plus one `String` pair per key a request actually set, and
//! one key with an optional `String` per key a package set. O(in-flight requests) and never
//! O(requests served).
//!

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use crate::capability::{Authority, Run};
use crate::defaults;
use crate::mode;
use crate::settable::{self, How};
use crate::snapshot::{Snapshot, value_at};
use crate::tree::Setting;
use crate::value::{self, unit_of};

/// One request's view of the configuration: the snapshot it cloned at start, and what it has set
/// for itself since.
#[derive(Clone, Debug)]
pub struct Request {
    /// The snapshot serving when this request started. Shared, immutable, and dropped when the
    /// last request holding it finishes.
    base: Arc<Snapshot>,
    /// Every key `set` accepted, by canonical dotted name. Empty for a request that never called
    /// it, which is nearly all of them.
    overlay: BTreeMap<String, String>,
    /// Every overlay key a package set and the application has not set since, with the value the
    /// application had set under it, or `None` where it had set none. A package's `restore` returns
    /// to that value. **What it spends:** one entry per key a package set, freed with the request.
    package_set: BTreeMap<String, Option<String>>,
    /// Whether this run is server work — a request, a connection, a scheduled run, a queued job,
    /// or an isolate inside one of those. It decides whether an unwritten `[limits] cpu_time` is
    /// [`defaults::LIMITS_CPU_TIME`] or nothing ([`defaults::Value::Serving`]). `false` until
    /// [`serve`](Self::serve), and a clone carries it, so a child of server work is server work.
    serving: bool,
    /// The app folder of the entry file this run started from ([`crate::app::folder`]), which a
    /// capability default reads. `None` until [`set_folder`](Self::set_folder), and a clone carries
    /// it, so an isolate takes its tree's folder. **What it spends:** one shared path per run.
    folder: Option<Arc<Path>>,
    /// The armed capture this request matched, the first one it met
    /// (`rule:testing/a-capture-is-armed-for-a-window`). A clone carries it, so every isolate of
    /// the request records under it. **What it spends:** sixteen bytes per request.
    capture: Option<crate::capture::Grant>,
}

impl Request {
    /// The view a request starts with: `base`, and nothing set. It is not server work until
    /// [`serve`](Self::serve) says so, and has no app folder until
    /// [`set_folder`](Self::set_folder).
    #[must_use]
    pub fn new(base: Arc<Snapshot>) -> Self {
        Self {
            base,
            overlay: BTreeMap::new(),
            package_set: BTreeMap::new(),
            serving: false,
            folder: None,
            capture: None,
        }
    }

    /// Gives this request the capture it matched. A request keeps the first grant it gets, so a
    /// second one is ignored.
    pub fn set_capture(&mut self, grant: crate::capture::Grant) {
        self.capture.get_or_insert(grant);
    }

    /// The armed capture this request matched, where it matched one.
    #[must_use]
    pub fn capture(&self) -> Option<crate::capture::Grant> {
        self.capture
    }

    /// The grant where it alone turns `[debug] store` on, so what it keeps bounds the record. A
    /// request the tree already records keeps what that record keeps, and the grant adds to it.
    #[must_use]
    pub fn captured_only(&self) -> Option<crate::capture::Grant> {
        let grant = self.capture?;
        (!crate::limits::resolved(&self.base).debug_store).then_some(grant)
    }

    /// Stores the app folder of the entry file this run started from.
    pub fn set_folder(&mut self, folder: Arc<Path>) {
        self.folder = Some(folder);
    }

    /// The app folder, shared, for a host that carries it into a configuration it builds next.
    #[must_use]
    pub fn folder(&self) -> Option<&Arc<Path>> {
        self.folder.as_ref()
    }

    /// The run a capability is asked for: whether it is server work, its app folder, and whether
    /// it started in `development`. The mode is the started one, so a flip does not move it.
    #[must_use]
    pub fn run(&self) -> Run<'_> {
        Run {
            serving: self.serving,
            folder: self.folder.as_deref(),
            temporary: &[],
            development: self.started() == mode::DEVELOPMENT,
        }
    }

    /// What this run may do: the snapshot's `[capabilities]` and the default for every key it
    /// does not write. Every door asks this.
    #[must_use]
    pub fn authority(&self) -> Authority<'_> {
        Authority::new(self.base.config.capabilities.as_ref(), self.run())
    }

    /// Marks this run as server work. It never goes back: nothing a server run starts is a CLI
    /// program.
    pub fn serve(&mut self) {
        self.serving = true;
    }

    /// Whether this run is server work — see [`serve`](Self::serve).
    #[must_use]
    pub fn serves(&self) -> bool {
        self.serving
    }

    /// The snapshot underneath, for a reader that wants the whole tree rather than one directive —
    /// `[app] origin`, the block roster, the override record.
    #[must_use]
    pub fn snapshot(&self) -> &Arc<Snapshot> {
        &self.base
    }

    /// `Core\Config::get`: the value in force for `name`, or `None` where nothing is in force.
    ///
    /// The order is what this request set, then a secret, then what the file wrote, then the
    /// built-in default ([`defaults`]). A default is rendered the way the shipped file writes it —
    /// `128M`, `30s`, `1000000` — so it reads back through `set` as exactly the value in force.
    /// `None` is a key with no default (`wall_time`), a key whose default is nothing for this run
    /// (`cpu_time` outside server work), and a key in a named block the file does not write.
    ///
    /// Values cross as text (`rule:config/ini-set-is-core-config-set`), so a directive the file
    /// wrote as an integer, a float or a
    /// boolean answers with the way TOML spells it — `64`, `0.01`, `true`. A key naming a table or
    /// a list is `None` rather than a rendering nothing could set back.
    ///
    /// A secret is read before the table and not out of it (`rule:config/a-secret-is-a-file-whose-content-is-the-value`): `db.main.password` is a
    /// key in force whose value is a file's content, and the table holds only the `password_file`
    /// that named it. Nothing here redacts — this is the reader the value exists for, and the
    /// program asking is the one that will connect with it.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<String> {
        let key = canonical(name);
        // A program's own values are read with `setting` and `secret`, never as a directive: a
        // secret read here would be a plain string every output takes.
        if crate::settings::is_program_value(key) {
            return None;
        }
        if let Some(set) = self.overlay.get(key) {
            return Some(set.clone());
        }
        if let Some(secret) = self.base.secrets.get(key) {
            return Some(secret.value.clone());
        }
        match value_at(&self.base.table, key) {
            Some(written) => as_text(written),
            None => self.default_of(key),
        }
    }

    /// `Core\Config::setting`: the value `[settings]` writes at `name`, with its TOML type, or
    /// `None` where no block writes it (`rule:config/settings-and-secrets-are-a-programs-own-values`).
    ///
    /// The snapshot is the one the request's application was folded into, so an `[app.settings]`
    /// value is already over the global one here. A dotted name reads a sub-table's key, as the
    /// file writes `[settings.api] base`. Nothing a request sets reaches this: the overlay holds
    /// directives alone.
    #[must_use]
    pub fn setting(&self, name: &str) -> Option<&toml::Value> {
        let block = self.base.table.get(crate::settings::SETTINGS)?.as_table()?;
        value_at(block, name)
    }

    /// `Core\Config::secret`: the value `[secrets]` gives `name`, inline or from its file, or `None`
    /// where no block names it. The value is read from [`Snapshot::secrets`], because the table
    /// never holds one.
    #[must_use]
    pub fn secret(&self, name: &str) -> Option<&str> {
        let key = format!("{}.{name}", crate::settings::SECRETS);
        self.base
            .secrets
            .get(&key)
            .map(|secret| secret.value.as_str())
    }

    /// The `[limits]` key `leaf` read in `unit`, as `get` and [`Quantity::parse`](value::Quantity::parse)
    /// would read it.
    ///
    /// A request whose overlay holds neither the key nor a mode flip reads the table its snapshot
    /// resolved once ([`crate::limits`]), which parses no text and allocates nothing. Any other
    /// request, and a key or unit [`value::LIMITS`] does not name, reads it through `get`.
    #[must_use]
    pub fn limit(&self, leaf: &str, unit: value::Unit) -> crate::Reading {
        if let Some((index, row)) = value::limit(leaf)
            && row.unit == unit
            && !self.overlay.contains_key(row.key)
            && !self.overlay.contains_key(mode::KEY)
        {
            return crate::limits::resolved(&self.base).limit(index, self.serving);
        }
        crate::Reading::of(leaf, unit, self.get(leaf))
    }

    /// `[errors] deprecated` in force for this request: what it set, then what the file wrote,
    /// then [`Deprecated::Ignore`](crate::errors::Deprecated::Ignore). Read off the resolved table
    /// as [`limit`](Self::limit) reads a limit.
    #[must_use]
    pub fn deprecated(&self) -> crate::errors::Deprecated {
        let key = crate::errors::KEY;
        if !self.overlay.contains_key(key) && !self.overlay.contains_key(mode::KEY) {
            return crate::limits::resolved(&self.base).deprecated;
        }
        self.get(key)
            .and_then(|written| crate::errors::Deprecated::of(&written))
            .unwrap_or_default()
    }

    /// `[log] target` and its bounds for this request ([`Snapshot::log_sink`]). None of
    /// these keys is settable, so no overlay holds them.
    #[must_use]
    pub fn log_sink(&self) -> Option<&crate::limits::LogSink> {
        self.base.log_sink()
    }

    /// `[log] level` in force for this request, or `None` where none is written and the mode has
    /// no default. The key is settable, so a request whose overlay holds it or flips the mode
    /// reads it through `get`, as [`deprecated`](Self::deprecated) does.
    #[must_use]
    pub fn log_level(&self) -> Option<nvs_render::Level> {
        let key = "log.level";
        if !self.overlay.contains_key(key) && !self.overlay.contains_key(mode::KEY) {
            return crate::limits::resolved(&self.base).log_level;
        }
        self.get(key)
            .and_then(|written| nvs_render::Level::of(&written))
    }

    /// `[log] format` in force for this request, read as [`log_level`](Self::log_level) is.
    #[must_use]
    pub fn log_format(&self) -> Option<crate::log::Format> {
        let key = "log.format";
        if !self.overlay.contains_key(key) && !self.overlay.contains_key(mode::KEY) {
            return crate::limits::resolved(&self.base).log_format;
        }
        self.get(key)
            .and_then(|written| crate::log::Format::of(&written))
    }

    /// `[regex] backtracking` in force for this request: what the file wrote, then
    /// [`Backtracking::Allow`](crate::regex::Backtracking::Allow). The key is not settable, so
    /// no overlay holds it, and this reads the snapshot's tree and allocates nothing.
    #[must_use]
    pub fn backtracking(&self) -> crate::regex::Backtracking {
        crate::regex::Backtracking::of_config(&self.base.config)
    }

    /// Whether `[debug] store` is in force for this request
    /// (`rule:testing/writing-a-debug-record-to-disk-is-its-own-gate`). The key is
    /// [`OffOnly`](How::OffOnly), so an overlay can only have turned it off, and a request whose overlay does
    /// not hold it reads the resolved table, which allocates nothing.
    ///
    /// An armed capture the request matched turns it on too, unless the tree writes
    /// `store = false` or the request turned it off (`rule:testing/a-capture-is-armed-for-a-window`).
    #[must_use]
    pub fn debug_store(&self) -> bool {
        let key = crate::limits::STORE;
        if !self.overlay.contains_key(key) {
            let resolved = crate::limits::resolved(&self.base);
            return resolved.debug_store || (self.capture.is_some() && !resolved.store_written_off);
        }
        self.get(key).is_some_and(|written| written == "true")
    }

    /// `[debug] spool_max` in bytes, the cap on this process's spool
    /// (`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`). Not
    /// settable, so no overlay holds it, and it is read off the resolved table.
    #[must_use]
    pub fn debug_spool_max(&self) -> u64 {
        crate::limits::resolved(&self.base).spool_max
    }

    /// The built-in default in force for the canonical `key` on this run, rendered as `get`
    /// renders it.
    fn default_of(&self, key: &str) -> Option<String> {
        let (mode, started) = (self.mode(), self.started());
        defaults::in_force(key, &self.at(&mode, &started))
    }

    /// What a computed default is computed from, for this run.
    fn at<'a>(&'a self, mode: &'a str, started: &'a str) -> defaults::At<'a> {
        defaults::At {
            table: &self.base.table,
            serving: self.serving,
            mode,
            started,
        }
    }

    /// `Core\Config::set`: `true` when the change was made for this request, `false` when it was
    /// refused — the module doc lists what is refused, and none of it throws.
    ///
    /// This is the application's `set`, so an accepted one makes the entry the application's
    /// and forgets the value a package's `restore` would have returned to.
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        let accepted = self.set_checked(name, value);
        if accepted {
            self.package_set.remove(canonical(name));
        }
        accepted
    }

    /// The checks of [`set`](Self::set) and its write, which both `set` and
    /// [`set_as_package`](Self::set_as_package) run.
    fn set_checked(&mut self, name: &str, value: &str) -> bool {
        let key = canonical(name);
        // The allowlist comes first: a key it does not list is refused whatever the value.
        let Some(how) = settable::how(key) else {
            return false;
        };
        if !fits(key, value) {
            return false;
        }
        // `rule:config/a-program-may-read-and-flip-its-mode`'s flip has a bound of its own —
        // `[mode] ceiling` and not `[limits.hard]` — and an effect beyond its own key, so it leaves
        // the quantity path here rather than threading two more conditions through it.
        if key == mode::KEY {
            return self.flip_mode(value);
        }
        // The module doc's `OffOnly` paragraph: `false` is off whatever is in force.
        if how == How::OffOnly {
            if value != "false" {
                return false;
            }
            self.overlay.insert(key.to_string(), value.to_string());
            return true;
        }
        let asked = Setting::Text(value.to_string());
        // Up to the ceiling the operator kept, and freely below it.
        match self.ceiling(key) {
            Some(bound) => match value::within_ceiling(key, &asked, &bound) {
                // `Ok(None)` is a key with no quantity to compare, which is then unbounded.
                Ok(Some(true) | None) => {}
                Ok(Some(false)) | Err(_) => return false,
            },
            // No ceiling stated. The value still has to spell its own unit, or `get` would answer
            // with something the boot path would have refused from the file.
            None => {
                if let Some(unit) = unit_of(key)
                    && value::Quantity::parse(key, unit, &asked).is_err()
                {
                    return false;
                }
            }
        }
        if !self.stays_meaningful(key, value) {
            return false;
        }
        self.overlay.insert(key.to_string(), value.to_string());
        true
    }

    /// [`Self::set`] for code in a package's namespace
    /// (`rule:security/package-authority-is-granted-one-line-at-a-time`). Every key outside
    /// `limits.` is refused: the mode, `[http]`, `[log]` and every other block are the
    /// application's. A `[limits]` key may move down and never up, whatever ceiling the
    /// application may raise it to. The bound is the value in force, or the key's default where
    /// nothing set it. A limit with neither is unbounded, so any value lowers it. A `[limits]` key
    /// whose values cannot be compared is refused, because nothing shows the set lowers it.
    ///
    /// The first time a package sets a key, the application's value under it is kept, for
    /// [`restore_as_package`](Self::restore_as_package).
    pub fn set_as_package(&mut self, name: &str, value: &str) -> bool {
        let key = canonical(name);
        if !key.starts_with("limits.") || !fits(key, value) {
            return false;
        }
        let current = self
            .in_force(key)
            .or_else(|| self.default_of(key).map(Setting::Text));
        if let Some(current) = current
            && !matches!(
                value::within_ceiling(key, &Setting::Text(value.to_string()), &current),
                Ok(Some(true))
            )
        {
            return false;
        }
        let kept = self.overlay.get(key).cloned();
        if !self.set_checked(name, value) {
            return false;
        }
        self.package_set.entry(key.to_string()).or_insert(kept);
        true
    }

    /// `rule:config/a-program-may-read-and-flip-its-mode`'s mode flip: the mode this request runs in, and `rule:config/a-mode-is-five-defaults`'s five defaults with it.
    ///
    /// Two things make this more than an overlay insert, and both are in those rules rather than in a
    /// choice made here:
    ///
    /// - **`rule:http-server/the-mode-ceiling-defaults-to-the-startup-mode` bounds it.** A flip is allowed exactly where the mode asked for is no more
    ///   permissive than `[mode] ceiling`, which when unset is the mode the host started in — so a
    ///   production host that wrote no configuration refuses every flip, and the refusal is the
    ///   ordinary `false` [`set`](Self::set) answers with rather than a new failure shape.
    /// - **The flip re-derives the mode table's rows into the overlay**, because a mode *is* those
    ///   five defaults and a flip that moved only its own key would change nothing observable. A row
    ///   already set explicitly is left alone, and "explicitly" covers the file as well as this
    ///   request: every row being settable on its own makes `mode = "development"` beside `[log] format = "json"`
    ///   legal and reads it as the operator overriding the default, which a re-derivation that
    ///   stomped the written line would silently undo.
    ///
    /// The flip is request-local like every other `set`, which is the rule's own answer for why allowing
    /// it is safe at all: nothing here is visible to another request or outlives this one.
    fn flip_mode(&mut self, asked: &str) -> bool {
        if !mode::within(asked, &self.started_ceiling()) {
            return false;
        }
        for row in mode::DERIVED {
            let Some(derived) = row.value(asked) else {
                continue;
            };
            if self.overlay.contains_key(row.key) || value_at(&self.base.table, row.key).is_some() {
                continue;
            }
            self.overlay
                .insert(row.key.to_string(), derived.to_string());
        }
        self.overlay
            .insert(mode::KEY.to_string(), asked.to_string());
        true
    }

    /// `rule:config/a-mode-is-five-defaults`'s run mode in force for this request — where `Core\Env::mode`'s answer comes
    /// from, and the whole of it.
    ///
    /// Deliberately **not** `get(mode::KEY)`. That reader answers the overlay and then the global
    /// key and knows nothing about the `[[app]]` block, so a request inside an application that
    /// selected its own mode (`rule:config/a-mount-routes-and-an-app-block-sets-policy`) would be told the host's instead of its own. The order
    /// is the flip this request made, then [`started`](Self::started).
    ///
    /// Borrowed wherever the answer is already text in the snapshot or the overlay, so asking
    /// allocates nothing: `Core\Env::mode` returns an enum, and a program asks it per request.
    #[must_use]
    pub fn mode(&self) -> Cow<'_, str> {
        match self.overlay.get(mode::KEY) {
            Some(flipped) => Cow::Borrowed(flipped),
            None => self.started(),
        }
    }

    /// The mode the host started this request in — [`mode`](Self::mode) with the flip taken off.
    ///
    /// The `[[app]]` block's where one matched, since an application's mode is its own (`rule:config/a-mount-routes-and-an-app-block-sets-policy`
    /// ), then the global `mode.default`, then `production`, which is the mode a host that wrote
    /// nothing at all starts in (`rule:config/two-modes-and-the-default-is-production`).
    fn started(&self) -> Cow<'_, str> {
        if let Some(app) = &self.base.mode {
            return Cow::Borrowed(app);
        }
        match value_at(&self.base.table, mode::KEY) {
            Some(toml::Value::String(text)) => Cow::Borrowed(text),
            Some(other) => as_text(other).map_or(Cow::Borrowed(mode::PRODUCTION), Cow::Owned),
            None => Cow::Borrowed(mode::PRODUCTION),
        }
    }

    /// `rule:http-server/the-mode-ceiling-defaults-to-the-startup-mode`'s ceiling: `[mode] ceiling` where the tree states one, else the mode the host
    /// started in.
    ///
    /// Read off the snapshot and never off the overlay, which is the whole of what makes the ceiling
    /// unraisable: a request that had flipped itself once would otherwise be measured against what it
    /// had already asked for. That is the one difference between the fallback here and
    /// [`mode`](Self::mode), and the reason both go through [`started`](Self::started) rather than
    /// stating the chain twice.
    fn started_ceiling(&self) -> String {
        if let Some(stated) = value_at(&self.base.table, "mode.ceiling").and_then(as_text) {
            return stated;
        }
        self.started().into_owned()
    }

    /// `rule:http-server/cors-is-closed-until-origins-are-named` and `rule:http-server/cookies-are-secure-httponly-and-lax`, asked of what this request would be left holding.
    ///
    /// The same two combinations the boot refuses, refused here as `false` with the value unchanged
    /// — `rule:http-server/a-wildcard-origin-with-credentials-is-refused` states both halves and
    /// [`http`](crate::http) is the one place the condition is
    /// written, so this asks it of [`crate::http::folded`]: the snapshot's block with this
    /// request's overlay and then the proposed assignment folded over it, the block the server
    /// would answer this request under. A key under neither block returns before any of that,
    /// `[errors] deprecated` with whether [`crate::errors::Deprecated::of`] names it.
    fn stays_meaningful(&self, key: &str, value: &str) -> bool {
        if key == crate::errors::KEY {
            return crate::errors::Deprecated::of(value).is_some();
        }
        if !key.starts_with("http.cors.") && !key.starts_with("http.cookies.") {
            return true;
        }
        // The boot refuses a `same_site` that is none of the three values (`E0624`), and the
        // cookie resolver has no fourth arm, so a request's own is refused the same way.
        if key == "http.cookies.same_site" && crate::http::SameSite::parse(value).is_none() {
            return false;
        }
        // The boot refuses such a path too (`E0625`).
        if key == "http.cookies.path" && !crate::http::is_cookie_path(value) {
            return false;
        }
        let http = crate::http::folded(
            self.base.config.http.as_ref(),
            self.http_settings().chain([(key, value)]),
        );
        crate::http::Inbound::of(Some(&http))
            .meaningless()
            .is_none()
    }

    /// The `[http]` block this request's response is built from, or [`None`] where the request set
    /// no key under `[http.headers]` or `[http.cors]` and the server's own policy for the snapshot
    /// is the answer (`rule:http-server/policy-headers-are-runtime-class-and-setheader-wins`).
    ///
    /// Cost: nothing for a request with an empty overlay. A request that set such a key pays
    /// [`crate::http::folded`]'s one clone, per request.
    #[must_use]
    pub fn response_http(&self) -> Option<crate::tree::Http> {
        let shapes_the_response =
            |key: &str| key.starts_with("http.headers.") || key.starts_with("http.cors.");
        if !self.overlay.keys().any(|key| shapes_the_response(key)) {
            return None;
        }
        Some(crate::http::folded(
            self.base.config.http.as_ref(),
            self.http_settings(),
        ))
    }

    /// `rule:http-server/cookies-are-secure-httponly-and-lax`'s four cookie defaults as they stand
    /// for this request: the file's `[http.cookies]` block with this request's own settings folded
    /// over it, through the one fold [`crate::http::folded`].
    ///
    /// Cost: one read of the snapshot's block for a request that set no `http.cookies.` key. A
    /// request that set one pays [`crate::http::folded`]'s one clone, per `addCookie` call.
    #[must_use]
    pub fn cookies(&self) -> crate::http::Cookies {
        let http = self.base.config.http.as_ref();
        if !self
            .overlay
            .keys()
            .any(|key| key.starts_with("http.cookies."))
        {
            return crate::http::Cookies::of(http);
        }
        crate::http::Cookies::of(Some(&crate::http::folded(http, self.http_settings())))
    }

    /// This request's own settings under `[http]`, in key order.
    fn http_settings(&self) -> impl Iterator<Item = (&str, &str)> {
        self.overlay
            .iter()
            .filter(|(key, _)| key.starts_with("http."))
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }

    /// `Core\Config::restore`: drops what this request set for `name`, leaving the file's value in
    /// force again, or the built-in default where the file writes none. A name this request never
    /// set is not an error — there is nothing to undo and nothing to report.
    ///
    /// It may leave a pair that [`set`](Self::set) refuses, because the file's `origins` can be in
    /// force again beside a `credentials` this request set. The response then allows no credentials
    /// ([`crate::http::Inbound::allows_credentials`]).
    ///
    /// This is the application's `restore`, so it drops a package's entry too.
    pub fn restore(&mut self, name: &str) {
        let key = canonical(name);
        self.overlay.remove(key);
        self.package_set.remove(key);
    }

    /// [`Self::restore`] for code in a package's namespace
    /// (`rule:security/package-authority-is-granted-one-line-at-a-time`). It undoes only what a
    /// package set: the value the application had set under it is in force again, or the file's
    /// value where the application set none. A key no package set is left as it is, so a package
    /// never removes a value the application set.
    pub fn restore_as_package(&mut self, name: &str) {
        let key = canonical(name);
        match self.package_set.remove(key) {
            Some(Some(application)) => {
                self.overlay.insert(key.to_string(), application);
            }
            Some(None) => {
                self.overlay.remove(key);
            }
            None => {}
        }
    }

    /// `Core\Config::all`: every directive in force for this request, by dotted name — the
    /// built-in defaults, then what the file wrote, then the secrets, then what this request set,
    /// each folded over the one before.
    ///
    /// One entry per scalar leaf, on [`get`](Self::get)'s rule: a table is not a value and a list
    /// has no rendering `set` would take back. The secrets and the defaults are folded in for the
    /// same reason — a key this answers `None` for and `get` answers a value for would be two
    /// readers disagreeing about what is in force — so `all` and `get` are one key set.
    ///
    /// **A secret directive's value is rendered [`REDACTED`](crate::secret::REDACTED)**, as the
    /// dump renders it, whether a file or the tree itself put it in force
    /// ([`is_secret_key`](crate::secret::is_secret_key)). A page or a log line that prints every
    /// setting is the usual way a credential leaks, and `get` is the reader for the value.
    ///
    /// Cost: one `String` pair per key in force, about a hundred with nothing written, built per
    /// call and dropped by the caller.
    #[must_use]
    pub fn all(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let (mode, started) = (self.mode(), self.started());
        defaults::fill(&self.at(&mode, &started), &mut out);
        flatten(&self.base.table, "", &mut out);
        for (key, secret) in &self.base.secrets {
            out.insert(key.clone(), secret.value.clone());
        }
        for (key, value) in &self.overlay {
            out.insert(key.clone(), value.clone());
        }
        out.retain(|key, _| !crate::settings::is_program_value(key));
        for (key, value) in &mut out {
            if crate::secret::is_secret_key(key) {
                crate::secret::REDACTED.clone_into(value);
            }
        }
        out
    }

    /// The ceiling bounding a `set` of `key`, or `None` where nothing bounds it.
    ///
    /// The `[limits.hard]` value where the operator wrote one. Where they did not, the ceiling is
    /// the built-in default of the `[limits.hard]` key ([`defaults`]), which is the `[limits]`
    /// value this run started with: the one the file wrote, after the `[app.limits]` blocks folded
    /// into it, or else that key's own default. So a program cannot raise its own limit unless the
    /// operator wrote a ceiling above it. A limit with neither a written value nor a default has no
    /// ceiling, which is `cpu_time` under `nvs run`. `memory` has no default ceiling on a CLI run,
    /// so a CLI program raises its own memory limit freely until `[limits.hard] memory` is written.
    ///
    /// The bounded limits are the rows of [`app::ceilings`](crate::app::ceilings), which is the
    /// one table naming them — another one is a row there and not a new place to forget.
    fn ceiling(&self, key: &str) -> Option<Setting> {
        let leaf = key.strip_prefix("limits.")?;
        if leaf.contains('.') {
            // `limits.hard.*` is not settable and never reaches here; anything else under
            // `limits` that is not one of them has no ceiling to find.
            return None;
        }
        let unwritten = crate::tree::LimitSet::default();
        let hard = self
            .base
            .config
            .limits
            .as_ref()
            .and_then(|limits| limits.hard.as_ref())
            .unwrap_or(&unwritten);
        let (_, written) = crate::app::ceilings(hard)
            .into_iter()
            .find(|(name, _)| *name == leaf)?;
        if let Some(written) = written {
            return Some(written.clone());
        }
        self.default_of(&format!("limits.hard.{leaf}"))
            .map(Setting::Text)
    }

    /// The value currently in force at a canonical key, as the boot path would have read it.
    fn in_force(&self, key: &str) -> Option<Setting> {
        if let Some(set) = self.overlay.get(key) {
            return Some(Setting::Text(set.clone()));
        }
        value_at(&self.base.table, key)?.clone().try_into().ok()
    }
}

/// The longest value [`Request::set`] takes for a key that is no quantity, in bytes. A quantity's
/// bound is [`value::QUANTITY_BYTES`].
///
/// The overlay's readers copy a value with no ask of the request's memory limit, and a list of
/// origins takes about 20 times its text. **What it spends:** at most 16 KiB per such key a request
/// sets, and about 400 KB for a moment where one list is that long.
pub const VALUE_BYTES: usize = 16 << 10;

/// Whether `value` is short enough for `key`. [`Request::set`] checks it before its first copy.
fn fits(key: &str, value: &str) -> bool {
    let most = match unit_of(key) {
        Some(_) => value::QUANTITY_BYTES,
        None => VALUE_BYTES,
    };
    value.len() <= most
}

/// The dotted key a `Core\Config` name resolves to — the module doc's *A bare name is a limit's
/// name*, in the one place both `get` and `set` reach it. A bare limit's key is the static one
/// [`value::LIMITS`] spells, so resolving a name never allocates.
pub(crate) fn canonical(name: &str) -> &str {
    if !name.contains('.')
        && let Some((_, row)) = value::limit(name)
    {
        return row.key;
    }
    name
}

/// Every leaf key an `nvs.toml` may write, read off the shipped default file, which
/// `bun nv directives --check-template` holds to the typed tree key for key. A test walks it to
/// check that `set` accepts exactly the keys [`SETTABLE`](crate::settable::SETTABLE) lists. The
/// keys it writes under an example name — `db.main.path` — are in the set too.
///
/// Cost: the set is built once per process, on the first call, and is a few kilobytes.
#[must_use]
pub fn keys() -> &'static BTreeSet<String> {
    static KEYS: OnceLock<BTreeSet<String>> = OnceLock::new();
    KEYS.get_or_init(|| leaf_keys(crate::default_file()))
}

/// Every setting line's dotted key in `file`: `#name = …` under the nearest `[block]` or
/// `[[entry]]` header above it, whether that header is live or commented out.
fn leaf_keys(file: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let mut block = "";
    for line in file.lines() {
        let line = line.trim();
        let setting = line.strip_prefix('#').unwrap_or(line);
        if let Some(header) = setting.strip_prefix('[') {
            block = header
                .split(']')
                .next()
                .unwrap_or_default()
                .trim_start_matches('[');
            continue;
        }
        // Prose is `# text`. A setting is `#name = value`, with no space after the `#`, so a line
        // whose name is not a bare lower-case key is prose.
        let Some((name, _)) = setting.split_once('=') else {
            continue;
        };
        let name = name.trim_end();
        let bare = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
        if name.is_empty() || !name.bytes().all(bare) {
            continue;
        }
        keys.insert(if block.is_empty() {
            name.to_string()
        } else {
            format!("{block}.{name}")
        });
    }
    keys
}

/// A TOML scalar as the text `Core\Config` crosses it as, and `None` for anything that is not one.
pub(crate) fn as_text(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(text) => Some(text.clone()),
        toml::Value::Integer(number) => Some(number.to_string()),
        toml::Value::Float(number) => Some(number.to_string()),
        toml::Value::Boolean(flag) => Some(flag.to_string()),
        toml::Value::Datetime(stamp) => Some(stamp.to_string()),
        toml::Value::Array(_) | toml::Value::Table(_) => None,
    }
}

/// Every scalar leaf of `table`, by dotted key, appended to `out`.
fn flatten(table: &toml::Table, prefix: &str, out: &mut BTreeMap<String, String>) {
    for (name, value) in table {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        match value {
            toml::Value::Table(nested) => flatten(nested, &key, out),
            other => {
                if let Some(text) = as_text(other) {
                    out.insert(key, text);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Request, keys};
    use crate::snapshot::Snapshot;

    #[test]
    fn capture_window_a_grant_turns_the_store_on_unless_the_tree_or_the_request_turned_it_off() {
        let grant = crate::capture::Grant {
            id: 7,
            keeps: crate::capture::Keeps::REQUESTS,
        };
        let mut unwritten = request("");
        assert!(!unwritten.debug_store(), "nothing records without a grant");
        unwritten.set_capture(grant);
        assert!(unwritten.debug_store(), "a grant records the request");
        assert_eq!(
            unwritten.captured_only(),
            Some(grant),
            "the grant alone records it"
        );
        unwritten.set_capture(crate::capture::Grant { id: 8, ..grant });
        assert_eq!(
            unwritten.capture().map(|kept| kept.id),
            Some(7),
            "the first grant is kept"
        );

        let mut written_off = request("[debug]\nstore = false\n");
        written_off.set_capture(grant);
        assert!(
            !written_off.debug_store(),
            "a tree's `store = false` is not reached"
        );

        let mut turned_off = request("[debug]\nstore = true\n");
        assert!(turned_off.set("debug.store", "false"));
        turned_off.set_capture(grant);
        assert!(
            !turned_off.debug_store(),
            "the request's own `false` is not reached"
        );

        let mut recorded = request("[debug]\nstore = true\n");
        recorded.set_capture(grant);
        assert_eq!(
            recorded.captured_only(),
            None,
            "the tree records it already"
        );
    }

    /// A request over the snapshot `written` configures, with the table and the typed tree built
    /// from the one text, so the `[limits.hard]` ceiling bounds what it should.
    fn request(written: &str) -> Request {
        let table: toml::Table = written.parse().expect("the fixture is valid TOML");
        let config = toml::Value::Table(table.clone())
            .try_into()
            .expect("the fixture deserializes into the tree it is written for");
        Request::new(Arc::new(Snapshot {
            config,
            table,
            ..Snapshot::default()
        }))
    }

    /// `rule:security/package-authority-is-granted-one-line-at-a-time`: a package's `set` is
    /// refused for every key outside `limits.`, whatever the value. Each key is tried with the
    /// value in force and with `false` and `0`, which the application's own `set` takes for many
    /// keys, so a refusal here is the package's and not the value's.
    #[test]
    fn a_package_sets_no_key_outside_limits() {
        let mut accepted_by_the_application = 0;
        for key in keys().iter().filter(|key| !key.starts_with("limits.")) {
            let fresh = request("");
            let mut values = vec!["false".to_string(), "0".to_string()];
            values.extend(fresh.get(key));
            for value in &values {
                let mut application = fresh.clone();
                if application.set(key, value) {
                    accepted_by_the_application += 1;
                }
                let mut package = fresh.clone();
                assert!(
                    !package.set_as_package(key, value),
                    "a package set `{key}` to `{value}`"
                );
                assert_eq!(
                    package.get(key),
                    fresh.get(key),
                    "a refused set moved `{key}`"
                );
            }
        }
        assert!(
            accepted_by_the_application > 0,
            "the application's own `set` took none of the values, so the refusals prove nothing"
        );
    }

    /// A package's `restore` undoes only what a package set. A limit the application lowered
    /// and no package touched stays, and a package's own entry is dropped, so the file's value
    /// is in force again.
    #[test]
    fn a_package_restores_only_what_a_package_set() {
        let mut request = request("[limits]\nmemory = \"256M\"\nwall_time = \"30s\"\n");
        assert!(request.set("memory", "128M"));
        request.restore_as_package("memory");
        assert_eq!(
            request.get("memory").as_deref(),
            Some("128M"),
            "a package's restore removed the application's value"
        );

        assert!(request.set_as_package("wall_time", "10s"));
        assert_eq!(request.get("wall_time").as_deref(), Some("10s"));
        request.restore_as_package("limits.wall_time");
        assert_eq!(
            request.get("wall_time").as_deref(),
            Some("30s"),
            "a package's restore did not drop its own entry"
        );
    }

    /// When a package lowers a limit the application also set, the application's value comes
    /// back on the package's `restore`. Once the application sets the key again, the entry is
    /// its own, and a package's `restore` leaves it.
    #[test]
    fn a_package_restore_returns_to_the_applications_value() {
        let mut request = request("[limits]\nmemory = \"256M\"\n");
        assert!(request.set("memory", "192M"));
        assert!(request.set_as_package("memory", "128M"));
        assert!(request.set_as_package("memory", "64M"));
        request.restore_as_package("memory");
        assert_eq!(
            request.get("memory").as_deref(),
            Some("192M"),
            "a package's restore did not return to the application's value"
        );

        assert!(request.set_as_package("memory", "128M"));
        assert!(request.set("memory", "96M"));
        request.restore_as_package("memory");
        assert_eq!(
            request.get("memory").as_deref(),
            Some("96M"),
            "a package's restore undid a value the application set after it"
        );

        request.restore("memory");
        assert_eq!(request.get("memory").as_deref(), Some("256M"));
    }
}
