//! The compile-time autoload map: which file declares a name
//! (`rule:programs/autoload` and `rule:programs/one-declaration-per-autoloaded-file`).
//!
//! [`crate::requires`] owns the graph walk; this module owns the *map* it
//! consults. The two halves stay apart because they answer different
//! questions: `requires` asks "what does this file pull in", and everything
//! here asks "given a name nothing has declared, which file would declare
//! it".
//!
//! A [`Site`] is one `autoload('<path>', { ... })` line: its paths, its
//! `prefix` and its feature keys, paired with the directory of the file that
//! wrote it, since `rule:programs/autoload`'s paths are relative to that file.
//! [`AutoloadMap::build`] turns a program's lines into one entry per prefix,
//! each with its folders in probe order and the [`Features`] each folder ends
//! up with.
//!
//! **How the map is built** (`rule:programs/autoload`):
//!
//! - **Each line is checked alone first** ([`check_line`]): a line with no
//!   feature, a `false` feature, an unknown or repeated key, and a path
//!   without `*` and without `prefix` are each a compile error at the line.
//! - **A line reaches its folders.** A path without `*` reaches its folders
//!   under its `prefix`. A path with one `*` reaches each folder the `*`
//!   matches, named by the folder, with `prefix` in front when there is one.
//!   A matched folder whose name is not a namespace segment, such as `.git`,
//!   is skipped and kept for the printout. A malformed glob, or one whose base
//!   folder cannot be listed, is [`code::E_AUTOLOAD_GLOB_SHAPE`]. A matched
//!   folder named `Core` on a line with no `prefix` is
//!   [`code::E_AUTOLOAD_PREFIX_SHAPE`], as a written prefix `Core` is.
//! - **Lines add up, and nothing removes.** Two lines of one prefix and the
//!   same folders add their features. One prefix on two different sets of
//!   folders is [`code::E_DUPLICATE_AUTOLOAD_PREFIX`], naming both lines.
//!   Then each folder gets the features of every line that reaches it or a
//!   folder above it, and a feature that needs `code` is checked on that sum
//!   ([`code::E_AUTOLOAD_FEATURE_NEEDS_CODE`]). No line overrides another, so
//!   the map does not depend on the order the files were walked in.
//!
//! **How the map is read.** Each question names the feature it reads, so a
//! folder answers only for what its lines added:
//!
//! - [`AutoloadMap::resolve`] turns a [`QName`] into the file that declares
//!   it, over the folders with `code`. The longest prefix wins, its folders
//!   are probed in order, and the first hit wins. It returns every path it
//!   probed, misses included, because
//!   `rule:packaging/autoload-probes-fold-into-the-cache-key` keys the
//!   artifact cache on them.
//! - [`AutoloadMap::resolve_link`] is the same lookup over the folders with
//!   `links`. It finds the file a link's target class is read from, and that
//!   file is never compiled (`crate::link_targets`).
//! - [`AutoloadMap::features_at`] gives a file the features of every folder
//!   it lies in. A class gets route, command and test rows and a place in
//!   `Core\Program::classes<T>()` only from these.
//! - [`AutoloadMap::enumerate_listed`] is the discovery scan of
//!   `rule:programs/autoload`: every name under the folders with `code`
//!   and one of `routes`, `commands`, `tests` or `discoverable`. A folder with
//!   only `code` or `links` is never listed. Only a program that calls
//!   `Core\Program::classes<T>()` or uses the route table pays for it
//!   (`rule:programs/classes`).
//!
//! **The file name is compared exactly.** A case-insensitive file system
//! opens `mailer.nvs` for `Mailer`. That is a miss here, not a diagnostic,
//! because no path in the source is wrong: on Linux the file would not be
//! found at all (`rule:programs/path-case`).
//!
//! A prefix is checked where it is built. Each segment is a namespace
//! segment or one `{..}`, which is replaced by the name of the directory its
//! `.` and `..` steps reach from the declaring file. Anything else is
//! [`code::E_AUTOLOAD_PREFIX_SHAPE`], since such a prefix can never match.
//!
//! `nvs check --autoload-map` prints the map through [`AutoloadMap::render`]:
//! one row per folder, under its prefix, with the features it ends up with,
//! then the folders a glob skipped, then the folders that do not exist. A
//! missing folder is allowed, because a deployment leaves a module out by
//! not shipping it, and it is listed, because a typo looks the same:
//!
//! ```text
//! prefixes (3)
//!   Blog  Blog/src  code, routes
//!   Gone  gone      links
//!   Shop  Shop/src  code, routes
//! skipped (1)
//!   .git  not a PascalCase namespace segment
//! missing (1)
//!   Gone  gone
//! ```
//!
//! A count sits on every header, so an empty section still says so: a glob
//! that matches nothing looks exactly like no line at all. Paths are printed
//! relative to the directory `render` is given and with `/` separators, so
//! every platform renders one string.
//!
//! A bundled executable has no directories to probe, so every path this module
//! touches goes through [`crate::requires::canonicalize`] or [`listing`], which
//! answer out of `nvs_diagnostics::embedded`'s payload when there is one and out
//! of the filesystem otherwise. The payload carries every file the roots
//! declared at build time, which is what makes a bundled program resolve the
//! names its source tree resolved.
//!
//! Path traversal is structurally impossible with no sanitizer, per `rule:programs/autoload`: a
//! probed suffix is built only out of namespace segments, and
//! `rule:core-api/identifier-casing` leaves
//! no way to spell `.`, `..` or a separator in one.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use nvs_diagnostics::{Diagnostic, Diagnostics, Link, SourceFile, SourceId, SourceMap, Span, code};
use nvs_syntax::ast::{NamespaceDecl, Stmt, StmtKind};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::hierarchy::{ClassLinks, CoreRoster, HierarchyResolver};
use crate::qname::QName;
use crate::route_path::Template;
use crate::symbol::{SymbolKind, SymbolTable};

/// The file extension every autoloaded declaration lives in.
const SOURCE_EXTENSION: &str = "nvs";

/// One feature an `autoload` line adds to the folders it reaches
/// (`rule:programs/autoload`'s table). Nothing else is a feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Feature {
    /// Classes under the folder load by name and compile where they are used.
    Code,
    /// Its `#[Route]` methods are served by this program.
    Routes,
    /// Its `#[Command]` methods are commands of this program.
    Commands,
    /// Its `#[Test]` methods run in this program's `nvs test`.
    Tests,
    /// Its classes are listed by `Core\Program::classes<T>()`.
    Discoverable,
    /// `Core\Router` may link to its routes.
    Links,
}

impl Feature {
    /// Every feature, in the order the rule's table lists them.
    pub const ALL: [Self; 6] = [
        Self::Code,
        Self::Routes,
        Self::Commands,
        Self::Tests,
        Self::Discoverable,
        Self::Links,
    ];

    /// The key a bag writes the feature with.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Routes => "routes",
            Self::Commands => "commands",
            Self::Tests => "tests",
            Self::Discoverable => "discoverable",
            Self::Links => "links",
        }
    }

    /// The feature a bag's key names, if it names one.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.key() == key)
    }

    /// Whether the folder must also have [`Feature::Code`]: every feature
    /// that reads the folder's classes does.
    #[must_use]
    pub const fn needs_code(self) -> bool {
        matches!(
            self,
            Self::Routes | Self::Commands | Self::Tests | Self::Discoverable
        )
    }

    /// Whether an `autoload` line written in a package may add the feature:
    /// `code` and `links` only. The other four decide what the program
    /// serves, runs and lists, which is the program's own call
    /// (`rule:programs/autoload`, checked in `nvs_types::package`).
    #[must_use]
    pub const fn a_package_may_add(self) -> bool {
        matches!(self, Self::Code | Self::Links)
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// A set of [`Feature`]s: what a line adds, or what a folder ends up with.
/// One byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Features(u8);

impl Features {
    /// No feature.
    pub const NONE: Self = Self(0);

    /// Every feature: what a file reached by `require` has.
    #[must_use]
    pub fn every() -> Self {
        Feature::ALL.into_iter().collect()
    }

    /// Whether `feature` is in the set.
    #[must_use]
    pub const fn has(self, feature: Feature) -> bool {
        self.0 & feature.bit() != 0
    }

    /// The set with `feature` added.
    #[must_use]
    pub const fn with(self, feature: Feature) -> Self {
        Self(self.0 | feature.bit())
    }

    /// Both sets added together.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether the set has no feature.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether a scan lists the folder: it has `routes`, `commands`, `tests`
    /// or `discoverable`. A folder with only `code` or `links` is never
    /// listed (`rule:programs/autoload`).
    #[must_use]
    pub const fn is_listed(self) -> bool {
        self.has(Feature::Routes)
            || self.has(Feature::Commands)
            || self.has(Feature::Tests)
            || self.has(Feature::Discoverable)
    }

    /// The set as one byte, one bit per feature, for a file an editor keeps.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// The set [`Self::bits`] wrote. A bit that names no feature is dropped.
    #[must_use]
    pub fn from_bits(bits: u8) -> Self {
        Feature::ALL
            .into_iter()
            .filter(|feature| bits & feature.bit() != 0)
            .collect()
    }

    /// The features in both sets.
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// The features in the set, in [`Feature::ALL`]'s order.
    pub fn iter(self) -> impl Iterator<Item = Feature> {
        Feature::ALL.into_iter().filter(move |f| self.has(*f))
    }
}

impl FromIterator<Feature> for Features {
    fn from_iter<I: IntoIterator<Item = Feature>>(iter: I) -> Self {
        iter.into_iter().fold(Self::NONE, Self::with)
    }
}

/// The features of each file a program loaded out of an `autoload` folder
/// (`rule:programs/autoload`). A class gets route, command and test rows, and
/// a place in `Core\Program::classes<T>()`, only from the features of its file.
///
/// A file that is not here has every feature: the entry, and each file a
/// `require` names, since `require` names the file directly. So does a file of
/// a single-file check, which has no map at all.
///
/// A file whose folder has `routes` and no `links` also keeps the `routes: true`
/// key of a line that reaches it, because a link to one of its routes does not
/// compile and the fix adds `links: true` beside that key.
///
/// A file whose folder has a `routePath` template also keeps it, with the
/// prefix of the line that wrote it, for the quick fix that writes a route's
/// path ([`AutoloadMap::route_path_at`]).
///
/// - **Memory:** one byte per autoloaded file, one span per file with
///   `routes` and no `links`, and one template per file whose folder has one,
///   held for one compile.
#[derive(Clone, Debug, Default)]
pub struct FileFeatures {
    features: FxHashMap<SourceId, Features>,
    routes_keys: FxHashMap<SourceId, Span>,
    route_paths: FxHashMap<SourceId, FolderTemplate>,
}

impl FileFeatures {
    /// The features `file` has.
    #[must_use]
    pub fn of(&self, file: SourceId) -> Features {
        self.features
            .get(&file)
            .copied()
            .unwrap_or_else(Features::every)
    }

    /// The `routes: true` key of a line that reaches `file`, where its folder
    /// has `routes` and no `links`.
    #[must_use]
    pub fn routes_key(&self, file: SourceId) -> Option<Span> {
        self.routes_keys.get(&file).copied()
    }

    /// The `routePath` template of the folder `file` lies in, where a line
    /// writes one. A file with none uses [`crate::route_path::Template::DEFAULT`].
    #[must_use]
    pub fn route_path(&self, file: SourceId) -> Option<&FolderTemplate> {
        self.route_paths.get(&file)
    }

    /// `file` was loaded from `path`, and has the features `map` gives it.
    pub(crate) fn set(&mut self, file: SourceId, map: &AutoloadMap, path: &Path) {
        let features = map.features_at(path);
        self.features.insert(file, features);
        if let Some(template) = map.route_path_at(path) {
            self.route_paths.insert(file, template);
        }
        if features.has(Feature::Routes)
            && !features.has(Feature::Links)
            && let Some(key) = map.routes_key_at(path)
        {
            self.routes_keys.insert(file, key);
        }
    }

    /// The entry `file`, at `path`, is analysed with the lines of another
    /// program that reaches it. It keeps every feature, as an entry does, and
    /// takes its folder's `routePath` template from those lines.
    pub(crate) fn lent_entry(&mut self, file: SourceId, map: &AutoloadMap, path: &Path) {
        if let Some(template) = map.route_path_at(path) {
            self.route_paths.insert(file, template);
        }
    }

    /// A `require` names `file`, so it has every feature.
    pub(crate) fn named_directly(&mut self, file: SourceId) {
        self.features.remove(&file);
        self.routes_keys.remove(&file);
        self.route_paths.remove(&file);
    }
}

/// The `routePath` template a folder has, and the prefix of the line that
/// wrote it, which `{namespace}` expands below.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderTemplate {
    /// The template.
    pub template: Template,
    /// The line's prefix, as its segments.
    pub prefix: Vec<String>,
}

impl FolderTemplate {
    /// The namespace segments of `class` below [`Self::prefix`]: `App\Admin\Billing\Invoice`
    /// under `App\Admin` gives `["Billing"]`. A class outside the prefix gives none.
    #[must_use]
    pub fn namespace_of<'q>(&self, class: &'q QName) -> Vec<&'q str> {
        let segments: Vec<&str> = class.segments().collect();
        let namespace = &segments[..segments.len().saturating_sub(1)];
        let below = namespace.len() >= self.prefix.len()
            && namespace.iter().zip(&self.prefix).all(|(a, b)| a == b);
        if below {
            namespace[self.prefix.len()..].to_vec()
        } else {
            Vec::new()
        }
    }
}

/// A line's `routePath` key, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutePathKey {
    /// The template's text, decoded.
    pub text: String,
    /// The value's literal, quotes included.
    pub value: Span,
    /// The key and its value.
    pub span: Span,
    /// [`Self::span`] with the comma that separates it, as [`Key::removal`].
    pub removal: Span,
}

/// The keys in alphabetical order and joined by `, `, as `--autoload-map` and
/// the editor print a folder's features: `code, links, routes`.
impl std::fmt::Display for Features {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut keys: Vec<&str> = self.iter().map(Feature::key).collect();
        keys.sort_unstable();
        f.write_str(&keys.join(", "))
    }
}

/// One key of a line's bag other than its first `prefix`, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The key's name, such as `routes`.
    pub name: String,
    /// The key and its value, for a diagnostic to point at.
    pub span: Span,
    /// [`Self::span`] with the comma that separates it from the next key, or
    /// from the one before when it is the last: the text a fix deletes to
    /// leave a bag that still parses.
    pub removal: Span,
    /// Whether the value is `true`.
    pub value: bool,
}

/// One `autoload` declaration, cooked out of its
/// [`nvs_syntax::ast::AutoloadDecl`] spans by [`crate::requires`].
#[derive(Clone, Debug)]
pub struct Site {
    /// The directory of the file that wrote the declaration; every path in
    /// it resolves against this.
    pub base_dir: PathBuf,
    /// Which shape its paths take.
    pub kind: SiteKind,
    /// The whole declaration, for a diagnostic to point at.
    pub span: Span,
    /// The keys of its bag, in the order written. The keyword form has one
    /// per feature it meant, each at [`Self::span`].
    pub keys: Vec<Key>,
    /// Whether its paths were written as a list, where a glob may not be.
    pub listed: bool,
    /// The bag's first `routePath`, when one was written.
    pub route_path: Option<RoutePathKey>,
}

/// The shapes a [`Site`]'s paths take, with every literal already decoded.
#[derive(Clone, Debug)]
pub enum SiteKind {
    /// `autoload('root', {prefix: 'Prefix', ..})` or a list of roots: one
    /// prefix and the folders it is probed in, in order.
    Prefix {
        /// The namespace prefix, written without a trailing separator.
        prefix: String,
        /// The prefix's literal, quotes included.
        literal: Span,
        /// The roots, in declaration order, each with the span of the literal
        /// that wrote it, quotes included.
        roots: Vec<(String, Span)>,
    },
    /// `autoload('../../*/src', {..})`: a path with a `*`, where each folder
    /// it matches names its own prefix, behind `prefix` when one is written.
    Discover {
        /// The fixed prefix each matched directory's name is put behind, with
        /// its literal, quotes included.
        prefix: Option<(String, Span)>,
        /// The glob, containing exactly one `*` occupying a whole segment.
        glob: String,
        /// The glob's literal, quotes included.
        literal: Span,
    },
    /// A path without a `*` on a line without a `prefix`, which is
    /// [`code::E_AUTOLOAD_PATH_NEEDS_PREFIX`] and reaches nothing.
    NoPrefix {
        /// The first path's literal, quotes included.
        literal: Span,
    },
}

/// One root of a prefix declaration, as [`Site::roots`] resolves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    /// The root's literal, quotes included.
    pub literal: Span,
    /// The directory a name under the prefix is probed in.
    pub dir: PathBuf,
    /// [`dir`](Self::dir) the way `nvs check --autoload-map` prints it:
    /// relative to the declaring file's directory, `/`-separated.
    pub shown: String,
    /// Whether [`dir`](Self::dir) exists.
    pub exists: bool,
}

impl Site {
    /// Each literal this declaration wrote, paired with the directory it
    /// names: a root, the directory a path with a `*` lists, which is the part
    /// before its `*` segment, and for the prefix the first of its roots that
    /// exists, which is the first directory a name under it is probed in.
    ///
    /// The paths come from the functions [`AutoloadMap::build`] resolves with,
    /// [`canonical`] and [`glob_base`], so an editor's link and the map can
    /// never name two directories for one literal. A literal that names no
    /// directory is left out. A missing root is allowed, and `nvs check
    /// --autoload-map` lists it under `missing`. A glob of the wrong shape is
    /// already [`code::E_AUTOLOAD_GLOB_SHAPE`].
    ///
    /// Nothing calls this while compiling: it costs one existence test per
    /// literal, paid by the caller that asks.
    #[must_use]
    pub fn directories(&self) -> Vec<(Span, PathBuf)> {
        match &self.kind {
            SiteKind::Prefix { literal, .. } => {
                let roots: Vec<(Span, PathBuf)> = self
                    .roots()
                    .into_iter()
                    .filter_map(|root| root.exists.then_some((root.literal, root.dir)))
                    .collect();
                let first = roots.first().map(|(_, dir)| (*literal, dir.clone()));
                first.into_iter().chain(roots).collect()
            }
            SiteKind::Discover { glob, literal, .. } => {
                let parts = glob_parts(glob);
                star_segment(&parts)
                    .ok()
                    .map(|star| glob_base(&self.base_dir, &parts, star))
                    .and_then(|base| crate::requires::canonicalize(&base))
                    .filter(|base| is_dir(base))
                    .map(|base| vec![(*literal, base)])
                    .unwrap_or_default()
            }
            SiteKind::NoPrefix { .. } => Vec::new(),
        }
    }

    /// The features this line adds: each key that names one and is `true`.
    /// A key that names none, a `false` and a key written twice are reported
    /// by [`AutoloadMap::build`] and add nothing.
    #[must_use]
    pub fn features(&self) -> Features {
        self.keys
            .iter()
            .filter(|key| key.value)
            .filter_map(|key| Feature::from_key(&key.name))
            .collect()
    }

    /// Each root of a prefix declaration, in probe order, as
    /// [`AutoloadMap::build`] resolves it. Empty for a path with a `*`.
    ///
    /// A missing root is kept, because an editor shows it beside the roots
    /// that exist, the way `nvs check --autoload-map` lists it under
    /// `missing`. Like [`Self::directories`], nothing calls this while
    /// compiling.
    #[must_use]
    pub fn roots(&self) -> Vec<Root> {
        let SiteKind::Prefix { roots, .. } = &self.kind else {
            return Vec::new();
        };
        nvs_footprint::exists(&self.base_dir);
        let base = self
            .base_dir
            .canonicalize()
            .unwrap_or_else(|_| self.base_dir.clone());
        roots
            .iter()
            .map(|(root, literal)| {
                let dir = canonical(&self.base_dir, root, &mut Vec::new());
                Root {
                    literal: *literal,
                    shown: show(&dir, &base),
                    exists: is_dir(&dir),
                    dir,
                }
            })
            .collect()
    }

    /// Each folder a path with a `*` matches, as the namespace it maps and
    /// the folder the way `nvs check --autoload-map` prints it, in the order
    /// the map holds them. Empty for any other line, and for a glob or a
    /// prefix of the wrong shape, which [`AutoloadMap::build`] reports.
    ///
    /// It expands the glob with the function the map is built with, so an
    /// editor lists the folders the map holds. Nothing calls this while
    /// compiling: it costs one directory listing, paid by the caller that
    /// asks.
    #[must_use]
    pub fn matched(&self) -> Vec<(String, String)> {
        let SiteKind::Discover { glob, prefix, .. } = &self.kind else {
            return Vec::new();
        };
        let fixed = match prefix {
            None => Vec::new(),
            Some((prefix, _)) => match prefix_segments(&self.base_dir, prefix, self.span) {
                Ok(segments) => segments,
                Err(_) => return Vec::new(),
            },
        };
        let mut ignored = Diagnostics::new();
        nvs_footprint::exists(&self.base_dir);
        let base = self
            .base_dir
            .canonicalize()
            .unwrap_or_else(|_| self.base_dir.clone());
        let found = discover(&self.base_dir, glob, self.span, &mut ignored).found;
        without_core(found, &fixed, self.span, &mut ignored)
            .into_iter()
            .map(|(name, root)| {
                let mut segments = fixed.clone();
                segments.push(name);
                (segments.join("\\"), show(&root, &base))
            })
            .collect()
    }

    /// The namespace a prefix declaration maps, one segment per segment it
    /// wrote, with a `{..}` segment replaced by the name of the directory it
    /// reaches. `None` for a path with a `*` and for a prefix of the wrong
    /// shape, which is already [`code::E_AUTOLOAD_PREFIX_SHAPE`].
    ///
    /// This is the function [`AutoloadMap::build`] reads the prefix with, so an
    /// editor shows the namespace the map holds.
    #[must_use]
    pub fn namespace(&self) -> Option<Vec<String>> {
        let SiteKind::Prefix { prefix, .. } = &self.kind else {
            return None;
        };
        prefix_segments(&self.base_dir, prefix, self.span).ok()
    }
}

/// One prefix and the roots it is probed against, in declaration order.
#[derive(Clone, Debug)]
struct Entry {
    /// The prefix's segments — `Acme\Legacy` as `["Acme", "Legacy"]`.
    segments: Vec<String>,
    /// The roots, canonicalized where the filesystem allowed it.
    roots: Vec<PathBuf>,
    /// The features of each root, in [`Self::roots`]' order: what every line
    /// that reaches the folder adds, a line of a folder above it included.
    /// Filled once every line is in ([`AutoloadMap::add_up`]).
    folder: Vec<Features>,
    /// The features the lines of this prefix and these roots add.
    features: Features,
    /// Where the declaration that introduced this prefix was written.
    span: Span,
    /// Every line of this program that adds to the entry, in the order met,
    /// so an error about adding up names each of them.
    lines: Vec<Span>,
    /// Each key of those lines that names a feature needing [`Feature::Code`].
    needs: Vec<(Feature, Span)>,
    /// The `routePath` template of those lines, with the key that wrote it.
    template: Option<(Template, Span)>,
    /// Whether another program's declaration introduced it
    /// ([`AutoloadMap::build_borrowing`]). Resolution reads a borrowed entry
    /// like any other; [`AutoloadMap::claims`] answers for this program's own.
    borrowed: bool,
}

impl Entry {
    /// The roots whose folder has `feature`, in probe order.
    fn roots_with(&self, feature: Feature) -> impl Iterator<Item = &PathBuf> {
        self.roots
            .iter()
            .zip(&self.folder)
            .filter(move |(_, features)| features.has(feature))
            .map(|(root, _)| root)
    }
}

/// Every `autoload` declaration in a program, resolved into prefix → roots.
#[derive(Clone, Debug, Default)]
pub struct AutoloadMap {
    entries: Vec<Entry>,
    /// The declarations this program wrote, as [`Self::build`] was handed
    /// them, kept so an editor can lend them to the analysis of a file this
    /// program autoloads ([`Self::sites`]). One [`Site`] per `autoload`
    /// statement in the bootstrap chain, released with the map.
    sites: Vec<Site>,
    /// Every directory a glob matched and did not turn into a prefix, with
    /// the reason, kept only so [`Self::render`] can print it: resolution
    /// never consults this.
    skipped: Vec<(PathBuf, &'static str)>,
    /// What *this program's* resolution probed, as opposed to what the
    /// declarations above say it could: written only by
    /// [`Self::resolve_recording`].
    trace: ProbeTrace,
}

/// Every path a program's `autoload` resolution probed, in the order it probed
/// them and with the misses kept — `rule:packaging/autoload-probes-fold-into-the-cache-key`'s datum.
///
/// **The misses are the point.** A file nobody references changes nothing, and
/// when a reference is finally written it is the *referencing* file whose
/// content hash moves, so an artifact cache keyed on the files it compiled
/// already notices that on its own. What it cannot notice is shadowing:
/// writing `src/Thing.nvs` where `App\Thing` currently resolves to
/// `vendor/compat/Thing.nvs` changes the answer without touching a byte of
/// anything the first compile hashed. The probed-and-missed path is the only
/// record that the answer was ever a question.
///
/// A listing is the other way a directory's contents become part of the
/// answer: a path with a `*` lists its base directory, and
/// [`AutoloadMap::enumerate_recording`] lists every directory under every root.
/// Adding a module there changes the answer with no probed path to notice it,
/// so each directory listed is kept too, with the names it held.
///
/// What it holds: one [`PathBuf`] per root probed per autoloaded name, and one
/// [`Listing`] per directory a scan listed — O(names × roots + directories)
/// for the length of one resolution, released with the map
/// (`rule:programs/memory-priority`).
#[derive(Clone, Debug, Default)]
pub struct ProbeTrace {
    probed: Vec<PathBuf>,
    listed: Vec<Listing>,
    links: Vec<Link>,
}

impl ProbeTrace {
    /// Keeps what `probe` tried, and the link its file was found through, and gives that file.
    fn record(&mut self, probe: Probe) -> Option<PathBuf> {
        if let (Some(tried), Some(hit)) = (probe.tried.last(), &probe.hit) {
            self.links.extend(Link::crossed(tried, hit));
        }
        self.probed.extend(probe.tried);
        probe.hit
    }

    /// The trace, in probe order, misses included.
    ///
    /// A name appears at most once: `crate::requires`' walk refuses a second
    /// probe of a name it has already asked about, which is what bounds the
    /// length and what makes the order a function of the program rather than of
    /// how many times something asked.
    ///
    /// A path with a `*` adds the folder it builds for each directory it
    /// matches, so a module whose folder appears later is noticed.
    #[must_use]
    pub fn probed(&self) -> &[PathBuf] {
        &self.probed
    }

    /// Every directory a discovery scan listed, in the order it listed them.
    #[must_use]
    pub fn listed(&self) -> &[Listing] {
        &self.listed
    }

    /// Every root and every file found for a name that a link led to. The links inside a listed
    /// directory are in its [`Listing`].
    #[must_use]
    pub fn links(&self) -> &[Link] {
        &self.links
    }
}

/// One directory a discovery scan listed, and what it found there
/// (`rule:packaging/autoload-probes-fold-into-the-cache-key`).
///
/// `names` is only the entries the scan can act on — see [`listed_names`] — so
/// a `README.md` written beside the modules changes the directory and not the
/// answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    /// The directory, as the scan named it.
    pub dir: PathBuf,
    /// [`listed_names`] of `dir` when it was listed, and `None` for a directory
    /// there was nothing to list.
    pub names: Option<Vec<String>>,
    /// Each entry the scan resolved through a link: a source file that is one, or a folder a
    /// `*` matched below one. A folder that is itself a link is not matched.
    pub links: Vec<Link>,
}

/// What one [`AutoloadMap::resolve`] call did: the file it landed on, if
/// any, and the ordered list of paths it probed to get there.
#[derive(Clone, Debug, Default)]
pub struct Probe {
    /// The file that declares the name, canonicalized.
    pub hit: Option<PathBuf>,
    /// Every path probed, in order, *including* the misses — `rule:packaging/autoload-probes-fold-into-the-cache-key`'s
    /// shadowing edge: adding `src/Thing.nvs` where `App\Thing` currently
    /// resolves to `vendor/compat/Thing.nvs` changes the answer without
    /// touching a file anything already hashed.
    pub tried: Vec<PathBuf>,
}

impl AutoloadMap {
    /// Builds the map out of every declaration in the program's `require`
    /// chain — the union `rule:programs/autoload` describes.
    ///
    /// Each line's bag is checked on its own first ([`check_line`]). Then
    /// every line is added to the prefix and folders it reaches, and two lines
    /// of one prefix and the same folders add their features up. Last, each
    /// folder gets the features of every line that reaches it or a folder
    /// above it, and a feature that needs `code` is checked on that sum
    /// ([`Self::add_up`]). No line overrides another, so the result does not
    /// depend on the order the files were walked in.
    #[must_use]
    pub fn build(sites: &[Site], diags: &mut Diagnostics) -> Self {
        Self::build_borrowing(sites, &[], diags)
    }

    /// [`Self::build`], with another program's declarations behind this one's.
    ///
    /// `borrowed` is what an editor passes when the file it analyses is one
    /// another program autoloads. Such a file writes no `autoload` of its own
    /// — `rule:programs/autoload` forbids it one — so the names it uses
    /// resolve through the map of the program that reaches it.
    ///
    /// Every site in `own` is taken before any in `borrowed`, in both passes,
    /// so a prefix both declare is `own`'s and no diagnostic ever names a
    /// borrowed site as the earlier of two. A borrowed site reports nothing at
    /// all, a duplicate and a malformed glob included: its span is a position
    /// in a file this program never loaded, and the program that wrote it is
    /// where those are already reported.
    #[must_use]
    pub fn build_borrowing(own: &[Site], borrowed: &[Site], diags: &mut Diagnostics) -> Self {
        let mut map = Self::default();
        // Each prefix's place in `entries`, so a line finds its prefix in one
        // lookup: O(lines) while compiling, released with the build.
        let mut at: FxHashMap<Vec<String>, usize> = FxHashMap::default();
        for site in own {
            if check_line(site, diags) {
                map.add_line(site, false, &mut at, diags);
            }
        }
        let mut unreported = Diagnostics::new();
        for site in borrowed {
            if check_line(site, &mut unreported) {
                map.add_line(site, true, &mut at, &mut unreported);
            }
        }
        map.sites = own.to_vec();
        map.add_up(diags);
        map
    }

    /// Adds one checked line to the map: its prefix and folders, or for a glob
    /// each folder it matches under the name the folder gives it. `at` is each
    /// prefix's index in `entries`, kept up to date here.
    fn add_line(
        &mut self,
        site: &Site,
        borrowed: bool,
        at: &mut FxHashMap<Vec<String>, usize>,
        diags: &mut Diagnostics,
    ) {
        let reached: Vec<(Vec<String>, Vec<PathBuf>)> = match &site.kind {
            SiteKind::Prefix { prefix, roots, .. } => {
                match prefix_segments(&site.base_dir, prefix, site.span) {
                    Ok(segments) => vec![(
                        segments,
                        roots
                            .iter()
                            .map(|(root, _)| canonical(&site.base_dir, root, &mut self.trace.links))
                            .collect(),
                    )],
                    Err(diagnostic) => {
                        diags.report(diagnostic);
                        return;
                    }
                }
            }
            SiteKind::Discover { glob, prefix, .. } => {
                // The fixed prefix is held to the shape of any other.
                let fixed = match prefix {
                    None => Vec::new(),
                    Some((prefix, _)) => match prefix_segments(&site.base_dir, prefix, site.span) {
                        Ok(segments) => segments,
                        Err(diagnostic) => {
                            diags.report(diagnostic);
                            return;
                        }
                    },
                };
                let mut expanded = discover(&site.base_dir, glob, site.span, diags);
                expanded.found = without_core(expanded.found, &fixed, site.span, diags);
                if !borrowed {
                    self.skipped.extend(expanded.skipped);
                    self.trace.probed.extend(expanded.candidates);
                    self.trace.listed.extend(expanded.listed);
                }
                expanded
                    .found
                    .into_iter()
                    .map(|(name, root)| {
                        let mut segments = fixed.clone();
                        segments.push(name);
                        (segments, vec![root])
                    })
                    .collect()
            }
            SiteKind::NoPrefix { .. } => return,
        };
        let features = site.features();
        let needs: Vec<(Feature, Span)> = if borrowed {
            Vec::new()
        } else {
            site.keys
                .iter()
                .filter(|key| key.value)
                .filter_map(|key| Some((Feature::from_key(&key.name)?, key.span)))
                .filter(|(feature, _)| feature.needs_code())
                .collect()
        };
        // A template that does not parse is reported by `check_line`.
        let template = site
            .route_path
            .as_ref()
            .and_then(|key| Some((Template::parse(&key.text).ok()?, key.span)));
        for (segments, roots) in reached {
            if let Some(entry) = at.get(&segments).map(|&i| &mut self.entries[i]) {
                // Two entry files of one application, such as a request entry
                // and a scheduled script, may each write a line for one folder:
                // the same prefix and folders are one home, and the lines add up.
                if entry.roots == roots {
                    entry.features = entry.features.union(features);
                    if !borrowed {
                        entry.lines.push(site.span);
                        entry.needs.extend(needs.iter().copied());
                    }
                    match (&entry.template, &template) {
                        (Some((held, first)), Some((new, second))) if held != new => {
                            if !borrowed {
                                report_route_path_conflict(*first, *second, diags);
                            }
                        }
                        (None, Some(_)) => entry.template.clone_from(&template),
                        _ => {}
                    }
                } else if !borrowed {
                    report_duplicate(&segments.join("\\"), entry.span, site.span, diags);
                }
                continue;
            }
            at.insert(segments.clone(), self.entries.len());
            self.entries.push(Entry {
                segments,
                folder: Vec::new(),
                roots,
                features,
                span: site.span,
                lines: if borrowed {
                    Vec::new()
                } else {
                    vec![site.span]
                },
                needs: needs.clone(),
                template: template.clone(),
                borrowed,
            });
        }
    }

    /// Gives each folder the features of every line that reaches it or a
    /// folder above it, then reports each feature that needs `code` on a
    /// folder without it, naming every line that reaches the folder.
    ///
    /// Each folder looks up itself and each folder above it in one hash map of
    /// the lines' folders, so the work is O(folders × depth) while compiling,
    /// and the map is released when this returns.
    fn add_up(&mut self, diags: &mut Diagnostics) {
        let mut lines: FxHashMap<&Path, Features> = FxHashMap::default();
        for entry in &self.entries {
            for root in &entry.roots {
                let sum = lines.entry(root.as_path()).or_insert(Features::NONE);
                *sum = sum.union(entry.features);
            }
        }
        let folders: Vec<Vec<Features>> = self
            .entries
            .iter()
            .map(|entry| {
                entry
                    .roots
                    .iter()
                    .map(|root| {
                        root.ancestors()
                            .filter_map(|above| lines.get(above))
                            .fold(Features::NONE, |sum, features| sum.union(*features))
                    })
                    .collect()
            })
            .collect();
        for (entry, folder) in self.entries.iter_mut().zip(folders) {
            entry.folder = folder;
        }
        for entry in &self.entries {
            let Some(at) = entry.needs.first() else {
                continue;
            };
            if entry
                .folder
                .iter()
                .all(|features| features.has(Feature::Code))
            {
                continue;
            }
            let prefix = entry.segments.join("\\");
            let mut diagnostic = Diagnostic::error(
                code::E_AUTOLOAD_FEATURE_NEEDS_CODE,
                format!(
                    "`{}` needs `code`, and no `autoload` line adds `code` to the folder of `{prefix}`",
                    at.0.key()
                ),
            )
            .with_primary(at.1, "this feature reads the classes of the folder")
            .with_help("add `code: true` to this line, or to another line for the same folder")
            .with_fix(
                Span {
                    start: at.1.end,
                    ..at.1
                },
                ", code: true",
                "add `code: true` to the line",
            );
            for (feature, span) in &entry.needs[1..] {
                diagnostic = diagnostic
                    .with_secondary(*span, format!("`{}` needs `code` too", feature.key()));
            }
            for line in entry
                .lines
                .iter()
                .filter(|line| line.file != at.1.file || !line.contains(at.1.start))
            {
                diagnostic = diagnostic.with_secondary(*line, "this line also reaches the folder");
            }
            diags.report(diagnostic);
        }
        self.check_templates(diags);
    }

    /// Reports a folder two lines give two different `routePath` templates,
    /// and a `routePath` on a folder without `routes`. A borrowed line reports
    /// nothing, as in [`Self::build_borrowing`].
    fn check_templates(&self, diags: &mut Diagnostics) {
        let mut by_folder: FxHashMap<&Path, &(Template, Span)> = FxHashMap::default();
        for entry in self.entries.iter().filter(|entry| !entry.borrowed) {
            let Some(written) = &entry.template else {
                continue;
            };
            for (root, features) in entry.roots.iter().zip(&entry.folder) {
                match by_folder.get(root.as_path()) {
                    Some((held, first)) if *held != written.0 => {
                        report_route_path_conflict(*first, written.1, diags);
                    }
                    Some(_) => {}
                    None => {
                        by_folder.insert(root.as_path(), written);
                    }
                }
                if !features.has(Feature::Routes) {
                    diags.report(
                        Diagnostic::error(
                            code::E_AUTOLOAD_ROUTE_PATH_NEEDS_ROUTES,
                            format!(
                                "`routePath` needs `routes`, and no `autoload` line adds `routes` \
                                 to the folder of `{}`",
                                entry.segments.join("\\")
                            ),
                        )
                        .with_primary(written.1, "this template writes the paths of routes")
                        .with_help(
                            "add `routes: true` to this line, or to another line for the same \
                             folder",
                        )
                        .with_fix(
                            Span {
                                start: written.1.end,
                                ..written.1
                            },
                            ", routes: true",
                            "add `routes: true` to the line",
                        ),
                    );
                    break;
                }
            }
        }
    }

    /// The declarations this program wrote, in the order the walk met them —
    /// what another analysis hands [`Self::build_borrowing`] as `borrowed`.
    #[must_use]
    pub fn sites(&self) -> &[Site] {
        &self.sites
    }

    /// Every prefix this program's own declarations map, as `Acme\Legacy`,
    /// with its roots in probe order. Only a prefix with a folder that has
    /// `code` is here, since no other loads a class. A prefix a glob produced
    /// is here, and a borrowed one is not. `nvs pkg audit` reads it to find a
    /// namespace no grant line matches.
    #[must_use]
    pub fn prefixes(&self) -> Vec<(String, &[PathBuf])> {
        self.entries
            .iter()
            .filter(|entry| !entry.borrowed && entry.roots_with(Feature::Code).next().is_some())
            .map(|entry| (entry.segments.join("\\"), entry.roots.as_slice()))
            .collect()
    }

    /// Whether `path` is under a root one of this program's own declarations
    /// names, which makes it a file this program autoloads.
    ///
    /// A borrowed entry does not count: it says which program a *name*
    /// resolves through, and this asks which program a *file* belongs to.
    #[must_use]
    pub fn claims(&self, path: &Path) -> bool {
        self.claims_resolved(&resolved(path))
    }

    /// [`claims`](Self::claims) for a path [`resolved`] already made
    /// canonical, so a caller asking many maps about one file resolves it
    /// once.
    pub(crate) fn claims_resolved(&self, path: &Path) -> bool {
        self.entries
            .iter()
            .filter(|entry| !entry.borrowed)
            .flat_map(|entry| entry.roots_with(Feature::Code))
            .any(|root| path.starts_with(root))
    }

    /// The name this program's own declarations would find a file at `path`
    /// by: [`Self::resolve`] read the other way, for a file that may not exist
    /// yet. `path` is compared as given, so a caller passes it made canonical
    /// the way the roots are.
    ///
    /// The deepest root that `path` is under answers: its prefix, each
    /// directory under it and the file's stem. `None` when no root holds
    /// `path`, when it is not a `.nvs` file, or when a directory or the stem
    /// cannot be a namespace segment. A refactoring that moves a file reads it
    /// to learn which name the moved file must declare.
    #[must_use]
    pub fn name_at(&self, path: &Path) -> Option<QName> {
        let (entry, root) = self
            .entries
            .iter()
            .filter(|entry| !entry.borrowed)
            .flat_map(|entry| {
                entry
                    .roots_with(Feature::Code)
                    .map(move |root| (entry, root))
            })
            .filter(|(_, root)| path.starts_with(root))
            .max_by_key(|(_, root)| root.components().count())?;
        let rest = path.strip_prefix(root).ok()?;
        let stem = declared_stem(rest)?;
        let mut segments = entry.segments.clone();
        if let Some(parent) = rest.parent() {
            for part in parent.components() {
                let part = part.as_os_str().to_str()?;
                if !is_namespace_segment(part) {
                    return None;
                }
                segments.push(part.to_owned());
            }
        }
        segments.push(stem);
        Some(QName::from_segments(segments))
    }

    /// Whether any declaration was collected at all — the fast exit for a
    /// program that never wrote one, which is every program until it needs a
    /// framework. A map whose folders only have `links` is not empty: a link
    /// may still need one of them.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The file that declares `name`, and every path probed on the way to it.
    ///
    /// Only a folder with `code` is probed, so a name under a folder whose
    /// lines add only `links` is never loaded (`rule:programs/autoload`).
    /// Longest matching prefix wins; within a prefix, roots are probed in
    /// declaration order and the first hit wins (`rule:programs/autoload`'s Composer
    /// rule). The remaining segments are directories and the last is the file
    /// name plus `.nvs`, compared to the on-disk entry exactly.
    #[must_use]
    pub fn resolve(&self, name: &QName) -> Probe {
        probe_entries(&self.entries, name, Feature::Code)
    }

    /// Whether [`Self::resolve`] would land `name` on `path`, read off the
    /// path alone, with no file-system call.
    ///
    /// The folders with `code` answer, the borrowed ones included, and a
    /// folder with only `links` never does, since it loads nothing
    /// (`rule:programs/autoload`). Under the longest matching prefix, each
    /// root gives the path the name would be probed at, and the answer is
    /// whether one of them is `path`. `path` is compared as given, so a caller
    /// passes it made canonical the way the roots are, as the workspace index
    /// keeps every path. When two roots of the prefix both hold a file of that
    /// name, the program loads the first, and still both answer yes: a type
    /// list is keyed by name, so the name is offered once either way.
    ///
    /// The editor reads it to offer only the types a file's program can load
    /// (`rule:ide/a-bare-name-reaches-every-type-and-imports-the-one-accepted`).
    #[must_use]
    pub fn loads_file(&self, name: &QName, path: &Path) -> bool {
        let Some(entry) = longest_entry(&self.entries, name, Feature::Code) else {
            return false;
        };
        let suffix = name.segments().skip(entry.segments.len());
        entry
            .roots_with(Feature::Code)
            .any(|root| candidate_at(root, suffix.clone()) == path)
    }

    /// The features of a file at `path`: those of every folder it lies in,
    /// added up, since a line reaches its folders and everything below them.
    /// `path` is compared as given, so a caller passes it made canonical the
    /// way the roots are, as every path the graph walk loads is.
    ///
    /// It is called once per autoloaded file and compares the file with every
    /// folder, so a compile does files × folders path compares. The folders
    /// are few everywhere: the largest program in this repository,
    /// `apps/registry`, has five lines over one folder and 80 files, so 80
    /// calls and 80 compares. A search by longest prefix would replace the
    /// loop if the folders ever grew with the files.
    #[must_use]
    pub fn features_at(&self, path: &Path) -> Features {
        self.entries
            .iter()
            .flat_map(|entry| entry.roots.iter().zip(&entry.folder))
            .filter(|(root, _)| path.starts_with(root))
            .fold(Features::NONE, |all, (_, features)| all.union(*features))
    }

    /// Every folder of the map with the features it ends up with, in the
    /// order the lines were met. A folder two prefixes reach is listed once
    /// per prefix, with the same features. An editor keeps these per program
    /// and answers [`Self::features_at`]'s question with [`features_in`].
    pub fn folders(&self) -> impl Iterator<Item = (&Path, Features)> {
        self.entries
            .iter()
            .flat_map(|entry| entry.roots.iter().zip(&entry.folder))
            .map(|(root, features)| (root.as_path(), *features))
    }

    /// The folders the `autoload` line at `line` reaches, each with its prefix,
    /// as `App\Blog`, and the features the folder ends up with. A line is
    /// matched by the span its [`Site`] carries, and a line of another
    /// program's map is never matched. Empty for a line that reaches nothing.
    #[must_use]
    pub fn reached_by(&self, line: Span) -> Vec<(String, &Path, Features)> {
        self.entries
            .iter()
            .filter(|entry| entry.lines.contains(&line))
            .flat_map(|entry| {
                let prefix = entry.segments.join("\\");
                entry
                    .roots
                    .iter()
                    .zip(&entry.folder)
                    .map(move |(root, features)| (prefix.clone(), root.as_path(), *features))
            })
            .collect()
    }

    /// The `routePath` template of the file at `path`: that of the deepest
    /// folder a line with a `routePath` reaches. `None` where no such line
    /// reaches a folder the file lies in. `path` is compared as
    /// [`Self::features_at`] compares it.
    ///
    /// This is the one place a deeper line wins over a shallower one. It is
    /// safe because a template changes only the text a tool offers, never
    /// what the program serves.
    #[must_use]
    pub fn route_path_at(&self, path: &Path) -> Option<FolderTemplate> {
        self.entries
            .iter()
            .filter_map(|entry| Some((entry, &entry.template.as_ref()?.0)))
            .flat_map(|(entry, template)| {
                entry
                    .roots
                    .iter()
                    .filter(|root| path.starts_with(root))
                    .map(move |root| (root.components().count(), entry, template))
            })
            .max_by_key(|(depth, _, _)| *depth)
            .map(|(_, entry, template)| FolderTemplate {
                template: template.clone(),
                prefix: entry.segments.clone(),
            })
    }

    /// The `routes: true` key of a line of this program that reaches the file
    /// at `path`, or `None` where none adds `routes` to a folder it lies in.
    /// `path` is compared as [`Self::features_at`] compares it.
    #[must_use]
    pub fn routes_key_at(&self, path: &Path) -> Option<Span> {
        self.entries
            .iter()
            .filter(|entry| entry.roots.iter().any(|root| path.starts_with(root)))
            .flat_map(|entry| &entry.needs)
            .find(|(feature, _)| *feature == Feature::Routes)
            .map(|(_, span)| *span)
    }

    /// Whether no folder of the map has `code`, so it loads no file at all.
    /// A folder with only `links` does not count, since it loads nothing.
    #[must_use]
    pub fn loads_nothing(&self) -> bool {
        !self
            .entries
            .iter()
            .any(|entry| entry.roots_with(Feature::Code).next().is_some())
    }

    /// [`Self::resolve`] over the folders with `links`: the file a link's
    /// target class is read from, never compiled (`crate::link_targets`). The
    /// longest prefix wins, and the file name must be spelled exactly, as for
    /// [`Self::resolve`].
    #[must_use]
    pub fn resolve_link(&self, name: &QName) -> Probe {
        probe_entries(&self.entries, name, Feature::Links)
    }

    /// [`Self::resolve_link`], keeping what it probed in this map's
    /// [`ProbeTrace`] for [`Self::resolve_recording`]'s reason: a file added
    /// under a links root can change which file a link reads.
    ///
    /// The probed paths move into the trace, so only the file found is returned.
    pub fn resolve_link_recording(&mut self, name: &QName) -> Option<PathBuf> {
        let probe = self.resolve_link(name);
        self.trace.record(probe)
    }

    /// Adds to each `E0303` for a name this map could have loaded a note naming
    /// where `autoload` looked, so a wrong root in a program's declarations reads
    /// differently from a typo in the class name.
    ///
    /// A name under a prefix gets the files probed for it, in probe order. A
    /// name no prefix covers gets the prefixes there are. A map with no entries
    /// adds nothing, and neither does a name under `Core`, which no root can
    /// declare. Paths are shown relative to `base`, the entry point's directory,
    /// which is what `autoload`'s literals are written against.
    ///
    /// It probes the filesystem again for each such name: one `canonicalize` per
    /// root, on a failed compile only. It goes through [`Self::resolve`], so the
    /// cache key's trace does not change.
    pub fn note_searched_roots(&self, diags: &mut Diagnostics, base: &Path) {
        if self.loads_nothing() {
            return;
        }
        let base = base.canonicalize().unwrap_or_else(|_| base.to_path_buf());
        for diagnostic in diags.iter_mut() {
            let Some(name) = crate::hierarchy::undeclared_subject(diagnostic) else {
                continue;
            };
            if name.is_core() || name.is_global() {
                continue;
            }
            let probe = self.resolve(&name);
            let note = if probe.tried.is_empty() {
                let mut prefixes: Vec<String> = self
                    .entries
                    .iter()
                    .filter(|entry| entry.roots_with(Feature::Code).next().is_some())
                    .map(|entry| format!("`{}`", entry.segments.join("\\")))
                    .collect();
                prefixes.sort();
                prefixes.dedup();
                format!(
                    "no `autoload` prefix covers `{name}`. The prefixes are {}",
                    prefixes.join(", ")
                )
            } else {
                let files: Vec<String> = probe
                    .tried
                    .iter()
                    .map(|path| format!("`{}`", show(path, &base)))
                    .collect();
                format!("`autoload` looked for `{name}` in {}", files.join(", "))
            };
            diagnostic.notes.push(note);
        }
    }

    /// [`Self::resolve`], keeping what it probed in this map's [`ProbeTrace`].
    ///
    /// The graph walk resolves through this one; every other caller through the
    /// plain one. `rule:packaging/autoload-probes-fold-into-the-cache-key` keys a unit on what the
    /// *program's own* resolution probed, so a caller merely asking the map a
    /// question — `nvs check --autoload-map`, an editor resolving a name under
    /// the cursor — must not be able to lengthen a trace a cache key is
    /// computed from. Splitting the two is what makes that structural rather
    /// than a note telling each caller to be careful.
    ///
    /// The probed paths move into the trace, so only the file found is returned.
    pub fn resolve_recording(&mut self, name: &QName) -> Option<PathBuf> {
        let probe = self.resolve(name);
        self.trace.record(probe)
    }

    /// What this program's resolution probed, handed back with the map rather
    /// than dropped — the trace `rule:packaging/autoload-probes-fold-into-the-cache-key` folds into the
    /// unit's cache key.
    #[must_use]
    pub fn probe_trace(&self) -> &ProbeTrace {
        &self.trace
    }

    /// Every name the roots declare, sorted by fully-qualified name —
    /// [`Self::resolve`] run in the other direction, and the one place
    /// resolution is not lazy (`rule:programs/autoload`).
    ///
    /// `Core\Program::classes<T>()` and `rule:routing/routes-are-compiled-not-registered`'s compile-time route
    /// table are its only callers, under `rule:programs/classes`'s opt-in rule: a program
    /// writing neither never calls this and never pays the directory
    /// listing. What comes back is the *file* set. Which of those files
    /// declares a class satisfying anything is
    /// [`crate::hierarchy::implementors`]' question, over the graph built
    /// once `crate::requires` has loaded them — this half knows nothing
    /// about what a file contains, only that a file at this path is where a
    /// declaration of this name would live, which is the same rule
    /// [`Self::resolve`] applies from the other end.
    ///
    /// A name declared under two roots of one prefix is listed once, at the
    /// root [`Self::resolve`] would have probed first, so the two directions
    /// cannot disagree about which file declares a name. A directory or file
    /// stem that cannot name a namespace segment is passed over in silence,
    /// for the reason `rule:programs/autoload` gives for a path with a `*`: a
    /// folder usually holds a `.git`, a `README.md` and a `vendor`.
    ///
    /// This lists every folder with `code`: the names the program could load.
    /// The scan itself is [`Self::enumerate_listed`].
    #[must_use]
    pub fn enumerate(&self) -> Vec<(QName, PathBuf)> {
        self.enumerate_into(&mut Vec::new(), false)
    }

    /// [`Self::enumerate`] over the folders a scan lists alone, those with
    /// `routes`, `commands`, `tests` or `discoverable` ([`Features::is_listed`]).
    /// A folder with only `code` or `links` is never listed, so a module whose
    /// classes a program only uses adds no directory to its cache key, and
    /// `nvs build --compile` bundles only the files of these folders beside
    /// the ones the compile loaded.
    #[must_use]
    pub fn enumerate_listed(&self) -> Vec<(QName, PathBuf)> {
        self.enumerate_into(&mut Vec::new(), true)
    }

    /// [`Self::enumerate_listed`], with each directory it listed and the names
    /// it held. `nvs build --compile` keeps them in its manifest, so a new file
    /// in one of them changes what the next build carries.
    #[must_use]
    pub fn enumerate_listings(&self) -> (Vec<(QName, PathBuf)>, Vec<Listing>) {
        let mut listed = Vec::new();
        let found = self.enumerate_into(&mut listed, true);
        (found, listed)
    }

    /// [`Self::enumerate_listed`], keeping every directory it listed in this
    /// map's [`ProbeTrace`] — the graph walk's scan, for the reason
    /// [`Self::resolve_recording`] is the graph walk's resolve.
    pub fn enumerate_recording(&mut self) -> Vec<(QName, PathBuf)> {
        let mut listed = Vec::new();
        let found = self.enumerate_into(&mut listed, true);
        self.trace.listed.extend(listed);
        found
    }

    /// Every class and interface [`Self::enumerate`] lists that `loaded` does
    /// not declare, each with the `extends` and `implements` its file writes,
    /// as [`HierarchyResolver::written`] reads them.
    ///
    /// This is the editor's question about a program it has analysed: which
    /// classes the program could still load, and what each would be a subtype
    /// of. A string literal under `as class<T>` loads the class it names
    /// (`rule:types/class-reference`), so these are names it may be completed
    /// to. Each file is parsed the way the graph walk parses a file it loads,
    /// and only the
    /// declaration under the name the file is listed by is kept, the one
    /// `rule:programs/one-declaration-per-autoloaded-file` allows there. An
    /// enum is not kept, because it has no links. Nothing is added to a
    /// program and no diagnostic is kept, and nothing is cached: each call
    /// lists every root again and parses every file it lists that is not
    /// loaded.
    #[must_use]
    pub fn loadable_links(&self, loaded: &SymbolTable) -> Vec<(QName, SymbolKind, ClassLinks)> {
        let mut map = SourceMap::new();
        let mut diags = Diagnostics::new();
        self.enumerate()
            .into_iter()
            .filter(|(name, _)| !loaded.contains(name))
            .filter_map(|(name, path)| {
                let id = map.load(&path).ok()?;
                let stmts = nvs_syntax::parse_file(map.file(id), &mut diags);
                let mut hierarchy = HierarchyResolver::new(CoreRoster::Trusted);
                hierarchy.collect_links(&stmts, map.file(id));
                hierarchy
                    .written()
                    .into_iter()
                    .find(|(declared, _, _)| *declared == name)
            })
            .collect()
    }

    /// Every name under the folders with `code`, or with `scan` under the
    /// folders [`Features::is_listed`] keeps.
    fn enumerate_into(&self, listed: &mut Vec<Listing>, scan: bool) -> Vec<(QName, PathBuf)> {
        let mut found: Vec<(QName, PathBuf)> = Vec::new();
        let mut walked: FxHashSet<PathBuf> = FxHashSet::default();
        for entry in &self.entries {
            let roots = entry
                .roots
                .iter()
                .zip(&entry.folder)
                .filter(|(_, features)| {
                    features.has(Feature::Code) && (!scan || features.is_listed())
                })
                .map(|(root, _)| root);
            for root in roots {
                collect_declared(root, &entry.segments, &mut found, &mut walked, listed);
            }
        }
        // Stable, so a name found under two roots keeps the first probe's
        // file — `resolve`'s own first-hit-wins rule, arrived at from the
        // other side. `dedup_by` drops the later of each run, which is the
        // same choice.
        found.sort_by(|a, b| a.0.cmp_segments(&b.0));
        found.dedup_by(|a, b| a.0 == b.0);
        found
    }

    /// Renders the resolved map for `nvs check --autoload-map`: each prefix
    /// with its folders in probe order and the features of each folder, then
    /// what a glob skipped and the folders that do not exist
    /// (`rule:programs/autoload`).
    ///
    /// Paths are shown relative to `base` where they sit under it. The module
    /// docs hold the shape, and why every header carries a count.
    #[must_use]
    pub fn render(&self, base: &Path) -> String {
        nvs_footprint::exists(base);
        let base = base.canonicalize().unwrap_or_else(|_| base.to_path_buf());

        let mut entries: Vec<&Entry> = self.entries.iter().collect();
        entries.sort_by(|a, b| a.segments.cmp(&b.segments));
        let rows: Vec<(String, String, String)> = entries
            .iter()
            .flat_map(|entry| {
                let prefix = entry.segments.join("\\");
                let base = &base;
                entry.roots.iter().zip(&entry.folder).enumerate().map(
                    move |(at, (root, features))| {
                        let shown = if at == 0 {
                            prefix.clone()
                        } else {
                            String::new()
                        };
                        let mut features = features.to_string();
                        if let Some(folder) = self.route_path_at(root) {
                            let _ = write!(features, "  routePath {}", folder.template);
                        }
                        (shown, show(root, base), features)
                    },
                )
            })
            .collect();
        let skipped: Vec<(String, &str)> = self
            .skipped
            .iter()
            .map(|(path, reason)| (show(path, &base), *reason))
            .collect();

        let width = entries
            .iter()
            .map(|entry| entry.segments.join("\\").chars().count())
            .max()
            .unwrap_or(0);
        let folder_width = rows
            .iter()
            .map(|(_, folder, _)| folder.chars().count())
            .max()
            .unwrap_or(0);

        let mut out = String::new();
        let _ = writeln!(out, "prefixes ({})", entries.len());
        for (prefix, folder, features) in &rows {
            let _ = writeln!(out, "  {prefix:width$}  {folder:folder_width$}  {features}");
        }

        let _ = writeln!(out, "skipped ({})", skipped.len());
        let skip_width = skipped
            .iter()
            .map(|(path, _)| path.chars().count())
            .max()
            .unwrap_or(0);
        for (path, reason) in &skipped {
            let _ = writeln!(out, "  {path:skip_width$}  {reason}");
        }

        let missing: Vec<(String, String)> = entries
            .iter()
            .flat_map(|entry| {
                entry
                    .roots
                    .iter()
                    .filter(|root| !is_dir(root))
                    .map(|root| (entry.segments.join("\\"), show(root, &base)))
            })
            .collect();
        let _ = writeln!(out, "missing ({})", missing.len());
        for (prefix, root) in &missing {
            let _ = writeln!(out, "  {prefix:width$}  {root}");
        }

        out
    }
}

/// Appends every `.nvs` file under `dir` to `out`, named under `prefix`,
/// recursing into each subdirectory that can name a namespace segment —
/// [`AutoloadMap::enumerate`]'s whole mechanism, and the mirror of the
/// suffix `AutoloadMap::resolve` builds a candidate path out of.
///
/// A path comes back canonicalized, matching [`Probe::hit`], because the
/// caller loading these files compares them against the ones the `require`
/// walk already canonicalized and a file loaded twice would declare
/// everything in it twice.
///
/// `walked` holds the directories already visited, so a symlink pointing
/// back up its own tree costs one skipped directory rather than an unbounded
/// walk. The root is a path the program wrote; everything under it is
/// whatever the deployment put there, which is not the same guarantee.
///
/// Every directory visited is added to `listed`, a root that does not exist
/// included, since creating it changes the answer too.
fn collect_declared(
    dir: &Path,
    prefix: &[String],
    out: &mut Vec<(QName, PathBuf)>,
    walked: &mut FxHashSet<PathBuf>,
    listed: &mut Vec<Listing>,
) {
    if !walked.insert(crate::requires::canonicalize(dir).unwrap_or_else(|| dir.to_path_buf())) {
        return;
    }
    // A root that does not exist reads as a root declaring nothing, the same
    // answer `canonical` leaves a probe under it with.
    let entries = listing(dir);
    let at = listed.len();
    listed.push(Listing {
        dir: dir.to_path_buf(),
        names: entries.as_deref().map(names_of),
        links: Vec::new(),
    });
    let Some(entries) = entries else {
        return;
    };

    for (path, is_directory) in entries {
        if is_directory {
            let name = entry_name(&path);
            if is_namespace_segment(&name) {
                let mut nested = prefix.to_vec();
                nested.push(name);
                collect_declared(&path, &nested, out, walked, listed);
            }
            continue;
        }
        // The on-disk spelling is the name here, so there is nothing for
        // `spelled_exactly` to check: this direction reads the name off the
        // filesystem instead of asking the filesystem for one.
        let Some(stem) = declared_stem(&path) else {
            continue;
        };
        let canonical = crate::requires::canonicalize(&path).unwrap_or_else(|| path.clone());
        listed[at].links.extend(Link::crossed(&path, &canonical));
        out.push((QName::join(prefix, &stem), canonical));
    }
}

/// `path` made canonical the way [`AutoloadMap::claims`] compares it: the
/// canonical path, or `path` as it is when it cannot be made canonical.
pub(crate) fn resolved(path: &Path) -> PathBuf {
    crate::requires::canonicalize(path).unwrap_or_else(|| path.to_path_buf())
}

/// The last component of `path`, as text.
fn entry_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The name a source file under a root declares, or `None` for a file that is
/// not a `.nvs` file or whose stem cannot name a namespace segment.
fn declared_stem(path: &Path) -> Option<String> {
    if path.extension().and_then(|ext| ext.to_str()) != Some(SOURCE_EXTENSION) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    is_namespace_segment(stem).then(|| stem.to_owned())
}

/// The names in `entries` a discovery scan can act on, sorted: every directory
/// that can name a namespace segment, and every `.nvs` file that can name a
/// declaration.
fn names_of(entries: &[(PathBuf, bool)]) -> Vec<String> {
    let mut names: Vec<String> = entries
        .iter()
        .filter(|(path, is_directory)| {
            if *is_directory {
                is_namespace_segment(&entry_name(path))
            } else {
                declared_stem(path).is_some()
            }
        })
        .map(|(path, _)| entry_name(path))
        .collect();
    names.sort();
    names
}

/// What a discovery scan would record for `dir` if it listed it now — the
/// [`Listing::names`] a later check compares against, read through the same
/// filter, so the two can only differ where the answer can.
#[must_use]
pub fn listed_names(dir: &Path) -> Option<Vec<String>> {
    listing(dir).as_deref().map(names_of)
}

/// Every entry of `dir`, each name as the disk spells it and whether it is a
/// directory, sorted by name, or `None` for a directory there is nothing to
/// list.
///
/// This is the listing a path with a `*` and the discovery scan (`rule:programs/autoload`) read,
/// unfiltered. An
/// editor offers names out of it while a `require` or `autoload` written path
/// is being written, so what it offers is what resolution would find.
#[must_use]
pub fn entries_of(dir: &Path) -> Option<Vec<(String, bool)>> {
    let mut entries: Vec<(String, bool)> = listing(dir)?
        .iter()
        .map(|(path, is_directory)| (entry_name(path), *is_directory))
        .collect();
    entries.sort();
    Some(entries)
}

/// One directory's entries as this module reads them — `(path, whether it is a
/// directory)` — or `None` for a directory there is nothing to list.
///
/// Inside a bundle the payload *is* the world
/// (`rule:packaging/a-bundle-is-found-by-its-footer-before-argv-is-read`): it
/// carries every file the roots declared when it was built, so the walk over it
/// reaches the names the source tree reached and a real `read_dir` would reach
/// whatever the machine running the bundle happens to have. That is the same
/// split [`crate::requires::canonicalize`] makes for a single path, and the
/// reason both are one function rather than a call site each.
fn listing(dir: &Path) -> Option<Vec<(PathBuf, bool)>> {
    if nvs_diagnostics::embedded::is_active() {
        let entries = nvs_diagnostics::embedded::read_dir(dir)?;
        return Some(
            entries
                .iter()
                .map(|(name, is_directory)| (dir.join(name), *is_directory))
                .collect(),
        );
    }
    nvs_footprint::dir(dir);
    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Listed);
    let entries = std::fs::read_dir(dir).ok()?;
    Some(
        entries
            .flatten()
            .map(|entry| {
                let is_directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
                (entry.path(), is_directory)
            })
            .collect(),
    )
}

/// [`Path::is_dir`], answered out of the payload inside a bundle.
fn is_dir(path: &Path) -> bool {
    if nvs_diagnostics::embedded::is_active() {
        return nvs_diagnostics::embedded::is_dir(path);
    }
    nvs_footprint::exists(path);
    nvs_diagnostics::work::stat(path).is_ok_and(|meta| meta.is_dir())
}

/// The features of a file at `path` in a program whose folders are `folders`,
/// as [`AutoloadMap::folders`] lists them: those of every folder it lies in,
/// added up, and every feature for a file in none of them, since the program
/// reached it through `require`. A caller that knows `path` is the entry, or a
/// file a `require` names, gives it every feature itself.
#[must_use]
pub fn features_in(folders: &[(PathBuf, Features)], path: &Path) -> Features {
    let mut inside = folders
        .iter()
        .filter(|(root, _)| path.starts_with(root))
        .peekable();
    if inside.peek().is_none() {
        return Features::every();
    }
    inside.fold(Features::NONE, |all, (_, features)| all.union(*features))
}

/// One path the way [`AutoloadMap::render`] prints it: relative to `base`
/// where it sits under it, whole where it does not, and always `/`-separated
/// so the Windows and WSL legs render one string.
///
/// A whole path loses the `\\?\` Windows puts in front of a canonical one, so
/// it prints as `D:/srv/app` and a network path as `//host/share`.
fn show(path: &Path, base: &Path) -> String {
    let shown = path.strip_prefix(base).unwrap_or(path);
    let text = shown.to_string_lossy().replace('\\', "/");
    let text = match text.strip_prefix("//?/") {
        Some(rest) => rest
            .strip_prefix("UNC/")
            .map_or_else(|| rest.to_owned(), |share| format!("//{share}")),
        None => text,
    };
    if text.is_empty() {
        ".".to_owned()
    } else {
        text
    }
}

fn report_duplicate(prefix: &str, first: Span, second: Span, diags: &mut Diagnostics) {
    diags.report(
        Diagnostic::error(
            code::E_DUPLICATE_AUTOLOAD_PREFIX,
            format!("`{prefix}` is already autoloaded from another folder"),
        )
        .with_primary(second, "this line maps it to another folder")
        .with_secondary(first, "this line maps it first")
        .with_note("a prefix loads from one place. Lines with the same prefix and folders add up"),
    );
}

/// [`code::E_AUTOLOAD_ROUTE_PATH_CONFLICT`]: the `routePath` keys `first` and
/// `second` give one folder two different templates.
fn report_route_path_conflict(first: Span, second: Span, diags: &mut Diagnostics) {
    diags.report(
        Diagnostic::error(
            code::E_AUTOLOAD_ROUTE_PATH_CONFLICT,
            "two `autoload` lines give this folder two different `routePath` templates",
        )
        .with_primary(second, "this template")
        .with_secondary(first, "and this template, for the same folder")
        .with_help("delete one of them, or write the same template on both lines"),
    );
}

/// Checks one line on its own, as `rule:programs/autoload` lists: each key
/// names a feature and is written once, no feature is `false`, the line adds
/// at least one feature, a glob is not in a list, and a path without a `*`
/// has a `prefix`. Whether the line is added to the map comes back: a line
/// that reaches no folder or adds nothing is not.
fn check_line(site: &Site, diags: &mut Diagnostics) -> bool {
    let mut seen: Vec<&str> = Vec::new();
    for key in &site.keys {
        let name = key.name.as_str();
        if name == "prefix" || name == "routePath" || seen.contains(&name) {
            diags.report(
                Diagnostic::error(
                    code::E_AUTOLOAD_UNKNOWN_KEY,
                    format!("`{name}` is written twice in this `autoload` line"),
                )
                .with_primary(key.span, "written again here")
                .with_help("delete one of them"),
            );
            continue;
        }
        seen.push(name);
        match Feature::from_key(name) {
            None => {
                let closest = Feature::ALL
                    .into_iter()
                    .map(Feature::key)
                    .chain(["prefix", "routePath"])
                    .min_by_key(|known| crate::members::edit_distance(name, known))
                    .unwrap_or("code");
                diags.report(
                    Diagnostic::error(
                        code::E_AUTOLOAD_UNKNOWN_KEY,
                        format!("`{name}` is not a key of an `autoload` line"),
                    )
                    .with_primary(key.span, "unknown key")
                    .with_help(format!("the closest key is `{closest}`")),
                );
            }
            Some(feature) if !key.value => diags.report(
                Diagnostic::error(
                    code::E_AUTOLOAD_FALSE_FEATURE,
                    format!("`{}: false` does not remove a feature", feature.key()),
                )
                .with_primary(key.span, "a feature can only be `true`")
                .with_help(format!(
                    "delete `{}: false`. A line only adds features, so a missing key leaves the \
                     feature out",
                    feature.key()
                ))
                .with_fix(
                    key.removal,
                    "",
                    format!("delete `{}: false`", feature.key()),
                ),
            ),
            Some(_) => {}
        }
    }
    if let Some(key) = &site.route_path
        && let Err(refusal) = Template::parse(&key.text)
    {
        diags.report(
            Diagnostic::error(
                code::E_AUTOLOAD_ROUTE_PATH_SHAPE,
                format!("this `routePath` {}", refusal.what),
            )
            .with_primary(key.value, "not a route path template")
            .with_help(format!(
                "the closest template is `{}`. Each segment is fixed text or one of `{{class}}`, \
                 `{{namespace}}`, `{{method}}` and `{{params}}`",
                refusal.closest
            ))
            .with_fix(
                key.value,
                format!("'{}'", refusal.closest),
                format!("write `{}`", refusal.closest),
            ),
        );
    }
    if site.features().is_empty() {
        diags.report(
            Diagnostic::error(
                code::E_AUTOLOAD_NO_FEATURE,
                "this `autoload` line adds no feature",
            )
            .with_primary(site.span, "no feature is `true` here")
            .with_help(
                "add the features the folders need, such as `code: true`, or delete the line",
            ),
        );
        return false;
    }
    match &site.kind {
        SiteKind::NoPrefix { literal } => {
            diags.report(
                Diagnostic::error(
                    code::E_AUTOLOAD_PATH_NEEDS_PREFIX,
                    "this `autoload` path needs a `prefix`",
                )
                .with_primary(*literal, "a path without `*` names one folder")
                .with_help("add a namespace for its classes, such as `prefix: 'App'`"),
            );
            false
        }
        SiteKind::Discover { literal, .. } if site.listed => {
            diags.report(
                Diagnostic::error(
                    code::E_AUTOLOAD_GLOB_SHAPE,
                    "a path with a `*` is written alone, not in a list",
                )
                .with_primary(*literal, "this path is in a list")
                .with_help("write one `autoload` line for this path"),
            );
            false
        }
        _ => true,
    }
}

/// Resolves one written root against the declaring file's directory,
/// canonicalizing where the filesystem allows it so a probe's on-disk
/// spelling check has a canonical base to line up against. A root that does
/// not exist stays as-written: every probe under it then simply misses, which
/// is the same answer with no extra diagnostic for a deployment that ships
/// only some of its modules.
///
/// A missing root is still made canonical as far as the disk allows: its `.`
/// and `..` steps are folded by name, the deepest directory that exists is
/// canonicalized, and the rest is added back. `nvs check --autoload-map` then
/// prints it under `missing` in the same form as every other root.
///
/// A link the path led through goes into `links`. For a missing root that is the deepest
/// directory that exists.
fn canonical(base_dir: &Path, root: &str, links: &mut Vec<Link>) -> PathBuf {
    let joined = base_dir.join(root);
    if let Some(found) = crate::requires::canonicalize(&joined) {
        links.extend(Link::crossed(&joined, &found));
        return found;
    }
    let mut folded = PathBuf::new();
    for part in joined.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                folded.pop();
            }
            other => folded.push(other),
        }
    }
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut existing = folded.clone();
    loop {
        if let Some(found) = crate::requires::canonicalize(&existing) {
            links.extend(Link::crossed(&existing, &found));
            let mut whole = found;
            whole.extend(rest.iter().rev());
            return whole;
        }
        let Some(name) = existing.file_name().map(std::ffi::OsStr::to_os_string) else {
            return folded;
        };
        rest.push(name);
        existing.pop();
    }
}

/// What the glob path of one `autoload('<glob>', ..)` line expanded to.
///
/// The skipped half is not resolution's business — nothing probes it — but
/// `nvs check --autoload-map` prints it, and this is the only
/// place that knows why a matched directory produced no prefix.
#[derive(Debug, Default)]
struct Discovered {
    /// The `(prefix, root)` pairs the glob produced, sorted by prefix.
    found: Vec<(String, PathBuf)>,
    /// Each directory passed over in silence, with the reason, sorted by
    /// path.
    skipped: Vec<(PathBuf, &'static str)>,
    /// The base directory the glob listed, when its shape let it list one.
    listed: Vec<Listing>,
    /// The root built for each matched directory whose glob has segments after
    /// the `*`, found or not: creating `Shop/src` under `'*/src'` adds a module
    /// without changing what the base directory lists.
    candidates: Vec<PathBuf>,
}

/// Why a path with a `*` has no segment to match.
enum GlobShape {
    /// No `*` is a whole segment.
    NoStar,
    /// More than one segment holds a `*`.
    ManyStars,
}

/// A glob's segments, split at either separator.
fn glob_parts(glob: &str) -> Vec<&str> {
    glob.split(['/', '\\']).collect()
}

/// Which of `parts` is the glob's one `*` segment.
fn star_segment(parts: &[&str]) -> Result<usize, GlobShape> {
    let star = parts
        .iter()
        .position(|part| *part == "*")
        .ok_or(GlobShape::NoStar)?;
    if parts.iter().filter(|part| part.contains('*')).count() != 1 {
        return Err(GlobShape::ManyStars);
    }
    Ok(star)
}

/// The directory a glob lists: `base_dir` joined with the segments before its
/// `*` segment at `star`.
fn glob_base(base_dir: &Path, parts: &[&str], star: usize) -> PathBuf {
    let mut scanned = base_dir.to_path_buf();
    for part in &parts[..star] {
        scanned.push(part);
    }
    scanned
}

/// Expands the glob path of an `autoload('<glob>', ..)` line into its `(prefix, root)` pairs.
fn discover(base_dir: &Path, glob: &str, span: Span, diags: &mut Diagnostics) -> Discovered {
    let parts = glob_parts(glob);
    let star = match star_segment(&parts) {
        Ok(star) => star,
        Err(GlobShape::NoStar) => {
            diags.report(
                Diagnostic::error(
                    code::E_AUTOLOAD_GLOB_SHAPE,
                    format!("`{glob}` is not a discovery glob"),
                )
                .with_primary(span, "no `*` occupying a whole path segment")
                .with_note("a path with a `*` has exactly one, and the `*` is a whole folder name"),
            );
            return Discovered::default();
        }
        Err(GlobShape::ManyStars) => {
            diags.report(
                Diagnostic::error(
                    code::E_AUTOLOAD_GLOB_SHAPE,
                    format!("`{glob}` holds more than one `*`"),
                )
                .with_primary(span, "only one segment may be matched")
                .with_note("a path with a `*` has exactly one, and the `*` is a whole folder name"),
            );
            return Discovered::default();
        }
    };

    let scanned = glob_base(base_dir, &parts, star);
    let entries = listing(&scanned);
    let mut out = Discovered {
        listed: vec![Listing {
            dir: scanned.clone(),
            names: entries.as_deref().map(names_of),
            links: Vec::new(),
        }],
        ..Discovered::default()
    };
    let Some(entries) = entries else {
        diags.report(
            Diagnostic::error(
                code::E_AUTOLOAD_GLOB_SHAPE,
                format!("`{}` cannot be scanned", scanned.display()),
            )
            .with_primary(span, "no directory to discover modules in"),
        );
        return out;
    };

    for (path, is_directory) in entries {
        // The `*` matches a *directory*; a plain file sitting beside them can
        // never become a root — the `is_dir` test below already refused it —
        // and reporting one as skipped would fill `--autoload-map` with every
        // source file in the tree.
        if !is_directory {
            continue;
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Canonical from here down. `--autoload-map` prints every path
        // against a canonical base, and the tail pushed on below may not
        // exist to canonicalize on its own.
        let matched = crate::requires::canonicalize(&path).unwrap_or_else(|| path.clone());
        out.listed[0].links.extend(Link::crossed(&path, &matched));
        // `rule:programs/autoload`: a directory whose name is not a legal namespace segment is
        // skipped in silence. `.git` and `vendor` are always there.
        if !is_namespace_segment(&name) {
            out.skipped
                .push((matched, "not a PascalCase namespace segment"));
            continue;
        }
        let mut root = matched;
        for part in &parts[star + 1..] {
            root.push(part);
        }
        if star + 1 < parts.len() {
            out.candidates.push(root.clone());
        }
        if !is_dir(&root) {
            out.skipped
                .push((root, "the glob's remaining segments name no directory"));
            continue;
        }
        let found = crate::requires::canonicalize(&root).unwrap_or_else(|| root.clone());
        out.listed[0].links.extend(Link::crossed(&root, &found));
        out.found.push((name, found));
    }
    // `read_dir` yields in whatever order the filesystem hands back, and the
    // duplicate diagnostic below has to name the same two sites on every
    // machine — as does anything `--autoload-map` prints.
    out.found.sort_by(|a, b| a.0.cmp(&b.0));
    out.skipped.sort_by(|a, b| a.0.cmp(&b.0));
    out.candidates.sort();
    out
}

/// Turns a written prefix into its segments, replacing a `{..}` segment by the
/// name of the directory it reaches — `rule:programs/autoload`'s directory
/// segment.
///
/// The braces hold a path of `.` and `..` steps only, resolved against the
/// declaring file's directory exactly as a root is, so `{.}` is that
/// directory's own name and `{..}` its parent's. The name is read from the
/// canonical path, which is the directory as the disk spells it. At most one
/// such segment is allowed: two would name the same module twice, or two
/// levels of one tree, and nothing needs that.
///
/// Every segment, written or read off the disk, has to be a namespace segment,
/// and the first one is not `Core`. A prefix holding anything else can never
/// match a name, so it is
/// [`code::E_AUTOLOAD_PREFIX_SHAPE`] here rather than an `E0303` on the first
/// name it was meant to find.
fn prefix_segments(base_dir: &Path, prefix: &str, span: Span) -> Result<Vec<String>, Diagnostic> {
    let refuse = |label: String| {
        Diagnostic::error(
            code::E_AUTOLOAD_PREFIX_SHAPE,
            format!("`{prefix}` is not a namespace prefix"),
        )
        .with_primary(span, label)
        .with_note(
            "each part of a prefix is a `PascalCase` name, or one `{..}` for the name of a folder. \
             A prefix has no `*`. To map many folders, write one `*` in the path",
        )
    };

    let braced = |written: &str| {
        written
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .map(str::to_owned)
    };
    if prefix.split('\\').filter_map(braced).count() > 1 {
        return Err(refuse("only one segment may name a directory".to_owned()));
    }

    let mut segments = Vec::new();
    for written in prefix.split('\\') {
        let Some(steps) = braced(written) else {
            if !is_namespace_segment(written) {
                return Err(refuse(format!("`{written}` is not a namespace segment")));
            }
            segments.push(written.to_owned());
            continue;
        };
        if steps
            .split(['/', '\\'])
            .any(|step| step != "." && step != "..")
        {
            return Err(refuse(format!(
                "`{{{steps}}}` holds something other than `.` and `..` steps"
            )));
        }
        let reached = crate::requires::canonicalize(&base_dir.join(&steps));
        let name = reached
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned());
        match name {
            Some(name) if is_namespace_segment(&name) => segments.push(name),
            Some(name) => {
                return Err(refuse(format!(
                    "`{{{steps}}}` names the directory `{name}`, which is not a namespace segment"
                )));
            }
            None => {
                return Err(refuse(format!("`{{{steps}}}` reaches no named directory")));
            }
        }
    }
    // `Core` and every namespace under it are Novis's own, so no file of a
    // program can declare a name there and the prefix would only fail later,
    // at the first name it was meant to find.
    if segments.first().is_some_and(|first| first == "Core") {
        return Err(refuse(
            "the `Core` namespace belongs to Novis, so a prefix cannot start with it".to_owned(),
        ));
    }
    Ok(segments)
}

/// The folders a glob matched, less a folder named `Core` when the line has
/// no `prefix`, which is reported as [`code::E_AUTOLOAD_PREFIX_SHAPE`].
///
/// Such a folder would be the prefix `Core`, which [`prefix_segments`] does
/// not allow in a written prefix. The folder name never passes through it, so
/// it is held to the same test here. With a written prefix the folder name is
/// not the first segment, and every folder is kept.
fn without_core(
    found: Vec<(String, PathBuf)>,
    fixed: &[String],
    span: Span,
    diags: &mut Diagnostics,
) -> Vec<(String, PathBuf)> {
    if !fixed.is_empty() {
        return found;
    }
    found
        .into_iter()
        .filter(|(name, _)| {
            if name != "Core" {
                return true;
            }
            diags.report(
                Diagnostic::error(
                    code::E_AUTOLOAD_PREFIX_SHAPE,
                    "`Core` is not a namespace prefix",
                )
                .with_primary(span, "the `*` matches a folder named `Core`")
                .with_note(
                    "the `Core` namespace belongs to Novis, so a prefix cannot start with it. \
                         Rename the folder, or give the line a `prefix`",
                ),
            );
            false
        })
        .collect()
}

/// `rule:core-api/identifier-casing`'s namespace-segment shape: `PascalCase`, ASCII alphanumeric, and
/// never a leading `_` (`rule:classes/no-leading-underscore-identifiers`).
fn is_namespace_segment(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase()) && chars.all(|c| c.is_ascii_alphanumeric())
}

/// The entry whose prefix is the longest one `segments` starts with and is
/// longer than, among the entries with a folder that has `feature`, which is
/// the one entry a name is ever probed under.
fn longest_entry<'a>(entries: &'a [Entry], name: &QName, feature: Feature) -> Option<&'a Entry> {
    let count = name.segment_count();
    let mut best: Option<&Entry> = None;
    for entry in entries {
        if entry.segments.len() >= count {
            continue;
        }
        if entry.roots_with(feature).next().is_none() {
            continue;
        }
        if !entry
            .segments
            .iter()
            .zip(name.segments())
            .all(|(a, b)| a == b)
        {
            continue;
        }
        if best.is_none_or(|b| b.segments.len() < entry.segments.len()) {
            best = Some(entry);
        }
    }
    best
}

/// The file `suffix` names under `root`: each segment but the last as a
/// directory, and the last plus `.nvs`. `suffix` is never empty, because
/// [`longest_entry`] only answers with a prefix shorter than the name.
///
/// The path is built in one allocation of its exact length.
fn candidate_at<'a>(root: &Path, suffix: impl Iterator<Item = &'a str> + Clone) -> PathBuf {
    let room = root.as_os_str().len()
        + suffix
            .clone()
            .map(|segment| segment.len() + 1)
            .sum::<usize>()
        + 1
        + SOURCE_EXTENSION.len();
    let mut candidate = OsString::with_capacity(room);
    candidate.push(root);
    for segment in suffix {
        push_name(&mut candidate, OsStr::new(segment));
    }
    candidate.push(".");
    candidate.push(SOURCE_EXTENSION);
    PathBuf::from(candidate)
}

/// The path of the entry `name` of the folder `dir`, as `dir.join(name)` gives it, built in one
/// allocation of its exact length. See [`push_name`].
pub(crate) fn entry_path(dir: &Path, name: &OsStr) -> PathBuf {
    let mut path = OsString::with_capacity(dir.as_os_str().len() + 1 + name.len());
    path.push(dir);
    push_name(&mut path, name);
    PathBuf::from(path)
}

/// Appends `name`, one plain component, to `path`, with a separator where `path` needs one.
///
/// [`PathBuf::push`] gives the same path. On a verbatim Windows path, which every canonical path
/// is, it collects each component into a list and builds the whole path again, so its cost grows
/// with the depth of the folder.
fn push_name(path: &mut OsString, name: &OsStr) {
    let last = path.as_encoded_bytes().last();
    if last.is_some_and(|&byte| !std::path::is_separator(char::from(byte))) {
        path.push(std::path::MAIN_SEPARATOR_STR);
    }
    path.push(name);
}

/// The file among `entries` that declares `name`, and every path probed on the
/// way to it: [`AutoloadMap::resolve`]'s probe, over the folders with
/// `feature`.
fn probe_entries(entries: &[Entry], name: &QName, feature: Feature) -> Probe {
    let mut probe = Probe::default();
    let Some(entry) = longest_entry(entries, name, feature) else {
        return probe;
    };

    let suffix = name.segments().skip(entry.segments.len());
    for root in entry.roots_with(feature) {
        probe.tried.push(candidate_at(root, suffix.clone()));
        let candidate = probe.tried.last().expect("the candidate was just pushed");

        let Some(canonical) = crate::requires::canonicalize(candidate) else {
            continue;
        };
        if !spelled_exactly(&canonical, root, suffix.clone()) {
            continue;
        }
        probe.hit = Some(canonical);
        return probe;
    }

    probe
}

/// Whether the entry `canonicalize` landed on is spelled the way the name
/// asked for it, component by component.
///
/// `root` is canonical, so the trailing components of `canonical` line up
/// positionally against `suffix` — unless a symlink was crossed, which shows
/// up as a length mismatch and skips the check rather than guessing, exactly
/// as [`crate::requires::check_path_case`] does for a `require`.
fn spelled_exactly<'a>(
    canonical: &Path,
    root: &Path,
    suffix: impl Iterator<Item = &'a str> + Clone,
) -> bool {
    let root_len = root.components().count();
    let len = suffix.clone().count();
    if canonical.components().count() != root_len + len {
        return true;
    }
    // Each component is compared where it is, so the check copies no name.
    let last = len - 1;
    for (i, (written, component)) in suffix
        .zip(canonical.components().skip(root_len))
        .enumerate()
    {
        let actual = component.as_os_str().to_string_lossy();
        let same = if i == last {
            actual
                .strip_suffix(SOURCE_EXTENSION)
                .and_then(|stem| stem.strip_suffix('.'))
                == Some(written)
        } else {
            *actual == *written
        };
        if !same {
            return false;
        }
    }
    true
}

/// Applies `rule:programs/one-declaration-per-autoloaded-file` to a file that was reached through the autoload map:
/// exactly one top-level declaration, whose qualified name is the one the map
/// found the file by, and nothing else but `namespace`/`use`.
///
/// `expected` is that name: the prefix, the directories under the root, and
/// the file's base name. The namespace the file writes is compared too, and
/// exactly, because a file declaring some other name would put that name in
/// the program only when something probed or scanned this path. Files reached
/// by `require` are deliberately not subject to any of this and may declare
/// anything.
pub fn check_file_shape(
    stmts: &[Stmt],
    src: &SourceFile,
    expected: &QName,
    span: Span,
    diags: &mut Diagnostics,
) {
    let mut declared: Vec<(QName, Span, SymbolKind)> = Vec::new();
    let mut stray: Option<Span> = None;
    scan_shape(stmts, src, "", &mut declared, &mut stray);

    let file_name = expected.short_name();
    let complaint = if declared.is_empty() {
        Some((span, format!("nothing here declares `{file_name}`")))
    } else if declared.len() > 1 {
        Some((declared[1].1, "a second declaration".to_owned()))
    } else if let Some(at) = stray {
        Some((
            at,
            "only declarations belong in an autoloaded file".to_owned(),
        ))
    } else if declared[0].0 == *expected {
        None
    } else if declared[0].0.short_name() != file_name {
        Some((
            declared[0].1,
            format!(
                "this declares `{}`, but the file is named `{file_name}`",
                declared[0].0.short_name()
            ),
        ))
    } else {
        Some((
            declared[0].1,
            format!(
                "this declares `{}`, but the autoload map finds this file as `{expected}`",
                declared[0].0
            ),
        ))
    };

    if let Some((at, message)) = complaint {
        diags.report(
            Diagnostic::error(
                code::E_AUTOLOAD_FILE_SHAPE,
                format!("an autoloaded file declares exactly one thing, named `{expected}`"),
            )
            .with_primary(at, message)
            .with_note(
                "with more declarations in one file, a name would exist only after another \
                 name in the same file was loaded",
            ),
        );
    }
}

/// The one declaration a file makes and its kind, when the file has the shape
/// [`check_file_shape`] holds an autoloaded file to: exactly one class,
/// interface, enum, `type` alias, attribute declaration or `extend` block, and
/// nothing else but `namespace` and `use`. Any other file is `None`, however it was reached.
///
/// This is the same scan the check runs, so the shape an editor shows a file
/// as and the shape the compiler accepts it in cannot disagree.
#[must_use]
pub fn sole_declaration(stmts: &[Stmt], src: &SourceFile) -> Option<(QName, SymbolKind)> {
    let mut declared: Vec<(QName, Span, SymbolKind)> = Vec::new();
    let mut stray: Option<Span> = None;
    scan_shape(stmts, src, "", &mut declared, &mut stray);
    match (declared.as_slice(), stray) {
        ([(name, _, kind)], None) => Some((name.clone(), *kind)),
        _ => None,
    }
}

/// Collects every top-level declaration under the namespace in force where
/// it stands. The statement form `namespace A;` sets the namespace for the
/// statements after it; the bracketed form sets it for its own block.
/// Every name the top level of a file declares, under its namespace, in the
/// order written: each class, interface, enum, `type` alias, attribute and
/// `extend` block, the ones inside a braced `namespace` block included.
/// [`crate::lenders::Lent`] reads it to find which file declares a name.
#[must_use]
pub fn declared_names(stmts: &[Stmt], src: &SourceFile) -> Vec<QName> {
    let mut declared = Vec::new();
    let mut stray = None;
    scan_shape(stmts, src, "", &mut declared, &mut stray);
    declared.into_iter().map(|(name, ..)| name).collect()
}

/// Adds each declaration of `stmts` to `declared`, under the namespace whose
/// text is `outer`, and the first statement that declares nothing to `stray`.
/// A namespace is kept as the text its line writes, so a name is one
/// allocation, the name itself.
fn scan_shape<'s>(
    stmts: &[Stmt],
    src: &'s SourceFile,
    outer: &'s str,
    declared: &mut Vec<(QName, Span, SymbolKind)>,
    stray: &mut Option<Span>,
) {
    let mut namespace = outer;
    for stmt in stmts {
        let (span, kind) = match &stmt.kind {
            StmtKind::ClassDecl(d) => (d.name.span, SymbolKind::Class),
            StmtKind::InterfaceDecl(d) => (d.name.span, SymbolKind::Interface),
            StmtKind::EnumDecl(d) => (d.name.span, SymbolKind::Enum),
            StmtKind::TypeAliasDecl(d) => (d.name.span, SymbolKind::TypeAlias),
            StmtKind::AttributeDecl(d) => (d.name.span, SymbolKind::Attribute),
            // An `extend` block is found by the name after its `as`
            // (`rule:classes/an-extend-block-adds-members-to-a-type`).
            StmtKind::ExtendDecl(d) => (d.name.span, SymbolKind::Extend),
            StmtKind::NamespaceDecl(NamespaceDecl { name, body, .. }) => {
                let named = name
                    .as_ref()
                    .map_or("", |name| src.span_text(name.span).unwrap_or_default());
                match body {
                    Some(block) => scan_shape(&block.stmts, src, named, declared, stray),
                    None => namespace = named,
                }
                continue;
            }
            // `use` carries no declaration and an `autoload` here is already
            // `E_AUTOLOAD_IN_AUTOLOADED_FILE`, reported with its own span.
            StmtKind::UseDecl(_) | StmtKind::AutoloadDecl(_) | StmtKind::Error => continue,
            _ => {
                stray.get_or_insert(stmt.span);
                continue;
            }
        };
        let text = src.span_text(span).unwrap_or_default();
        let qname = if namespace.is_empty() {
            QName::parse(text)
        } else {
            crate::qname::with_joined([namespace, "\\", text].into_iter(), QName::parse)
        };
        declared.push((qname, span, kind));
    }
}

/// Reports every `autoload` declaration in a file that was itself reached
/// through the map — `rule:programs/autoload`, which honors a declaration only where the
/// entry point's `require` chain can see it. The rule is applied to the whole
/// autoloaded sub-graph, not only to the autoloaded file itself: a map that
/// grows as it is consulted is the self-dependence the rule exists to stop.
pub fn reject_declarations(sites: &[Site], diags: &mut Diagnostics) {
    for site in sites {
        diags.report(
            Diagnostic::error(
                code::E_AUTOLOAD_IN_AUTOLOADED_FILE,
                "`autoload` is not honored in a file reached by autoload",
            )
            .with_primary(
                site.span,
                "this declaration would extend the map that found it",
            )
            .with_note("write it in a file that the entry point loads with `require`"),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::Path;

    use super::{candidate_at, entry_path, spelled_exactly};

    /// The paths built by hand equal the ones `Path::join` gives, also under a root, a verbatim
    /// folder and a folder with no name, and each is one allocation of its exact length.
    #[test]
    fn a_path_built_in_one_allocation_is_the_joined_one() {
        let folders: &[&str] = if cfg!(windows) {
            &[
                r"\\?\C:\srv\app",
                r"\\?\C:\",
                r"C:\srv",
                r"\\?\UNC\host\share\app",
                "app",
                "",
            ]
        } else {
            &["/srv/app", "/", "app", ""]
        };
        for folder in folders {
            let folder = Path::new(folder);
            let entry = entry_path(folder, OsStr::new("Book.nvs"));
            assert_eq!(entry.as_os_str(), folder.join("Book.nvs").as_os_str());

            let file = candidate_at(folder, ["Shop", "Book"].into_iter());
            assert_eq!(
                file.as_os_str(),
                folder.join("Shop").join("Book.nvs").as_os_str()
            );
            assert!(file.capacity() <= folder.as_os_str().len() + "/Shop/Book.nvs".len());
        }
    }

    /// A file found under its root is accepted only where each directory and
    /// the file's name are spelled as the class name writes them, and a path
    /// whose length differs, as one through a symlink, is not judged.
    #[test]
    fn a_found_file_is_accepted_only_where_its_name_is_spelled_exactly() {
        let root = Path::new("/srv/app/src");
        let name = || ["Shop", "Cart"].into_iter();
        let at = |rest: &str| root.join(rest);
        assert!(spelled_exactly(&at("Shop/Cart.nvs"), root, name()));
        assert!(!spelled_exactly(&at("Shop/cart.nvs"), root, name()));
        assert!(!spelled_exactly(&at("shop/Cart.nvs"), root, name()));
        assert!(!spelled_exactly(&at("Shop/Cart.nv"), root, name()));
        assert!(!spelled_exactly(&at("Shop/Cartnvs"), root, name()));
        assert!(spelled_exactly(
            &at("Elsewhere/Shop/cart.nvs"),
            root,
            name()
        ));
    }
}
