//! Which program lends its `autoload` map to a file that is not where a
//! program starts (`rule:ide/an-autoloaded-file-borrows-its-programs-map`).
//!
//! A class file a program autoloads may not declare `autoload` itself
//! (`rule:programs/autoload`), and a file a program requires usually does not.
//! Walked as its own entry point, either resolves none of the names its program
//! resolves. A **lender** is a program whose `require` chain declares
//! `autoload`, and [`Lender::lends_to`] is the one test of which files it
//! lends its map to. [`resolve_program_borrowing`](crate::resolve_program_borrowing) and
//! [`resolve_program_linted`](crate::resolve_program_linted) take its
//! [`sites`](Lender::sites) as the borrowed declarations.
//!
//! Two callers survey a tree for lenders, and both go through this module so
//! they agree on what a lender is. `nvs-lsp` walks every file under the
//! workspace once and keeps the lenders for the session. `nvs check` walks the
//! files under the project root in path order with [`first_lender`] and stops
//! at the first lender that owns the checked file. It does that only when the
//! checked file declares no map of its own and names something no file
//! declares that a map could declare ([`a_map_could_declare`]). Both pick through [`choose`].
//!
//! A file in a test folder sees the program `nvs test` compiles for that
//! folder (`rule:testing/a-directory-of-programs-is-one-test-program`). Its
//! lender lends it the map whether or not the file writes `require`, and
//! [`Lent`] adds what every other file of the folder declares, and what every
//! file their `require` chains read declares.

use std::borrow::Borrow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use nvs_diagnostics::{Diagnostic, Diagnostics, SourceFile, SourceId, SourceMap, canonical_key};
use nvs_syntax::ast::Stmt;
use nvs_syntax::{Keyword, Lexer, TokenKind, check_declarations, parse_file};
use rustc_hash::FxHashMap;

use crate::autoload::{AutoloadMap, Site, entry_path};
use crate::qname::QName;
use crate::requires::{Parses, resolve_chain};

/// What one search for lenders shares across the programs it walks: one
/// source map that reads each file once, and one parse of each file.
///
/// Programs in one tree mostly autoload one shared library. Walked each in a
/// new map, every program read and parsed that library again: a search over
/// 115 test programs read 9,067 files. Here each file is read and parsed once
/// per search, and its path resolved once. It costs the text, the statements
/// and the resolved path of every file the search read, held until the search
/// ends. The editor's survey and `nvs check`'s
/// search each make one and drop it when they finish.
#[derive(Debug)]
pub struct Survey {
    map: SourceMap,
    /// Each file's statements and the diagnostics its parse reported, by id.
    /// A file keeps its id for the whole search ([`SourceMap::loading_once`]).
    parsed: FxHashMap<SourceId, (Arc<Vec<Stmt>>, Vec<Diagnostic>)>,
    /// Each file's path under `canonical_key`, by id, resolved the first time a
    /// lender names the file.
    keys: FxHashMap<SourceId, Option<PathBuf>>,
}

impl Survey {
    /// A search that reads every file from disk.
    #[must_use]
    pub fn new() -> Self {
        Self::over(SourceMap::new())
    }

    /// A search that reads through `map`, each path once. An editor passes
    /// the map its parse cache pins, so each file loads at the id the
    /// analysis gives it, and a parse the search makes through
    /// [`Lender::walk_through`] is the one the analysis reads.
    #[must_use]
    pub fn over(map: SourceMap) -> Self {
        Self {
            map: map.reading_once(),
            parsed: FxHashMap::default(),
            keys: FxHashMap::default(),
        }
    }

    /// The map the walks read through. An editor overlays its open buffers on
    /// it before the first walk.
    pub fn map_mut(&mut self) -> &mut SourceMap {
        &mut self.map
    }

    /// The map the walks read through, once they end, so an editor's parse
    /// cache takes back the ids it gave the files the search loaded.
    #[must_use]
    pub fn into_map(self) -> SourceMap {
        self.map
    }
}

impl Default for Survey {
    fn default() -> Self {
        Self::new()
    }
}

/// The parses of one [`Survey`], apart from its map so a walk can borrow both.
/// With a cache behind it, a file the search has not parsed yet is parsed
/// through the cache, so the cache keeps that parse. Without one, it is parsed
/// here.
struct Kept<'a, 'c>(
    &'a mut FxHashMap<SourceId, (Arc<Vec<Stmt>>, Vec<Diagnostic>)>,
    Option<&'a mut (dyn Parses + 'c)>,
);

impl Parses for Kept<'_, '_> {
    fn parse(&mut self, src: &SourceFile, diags: &mut Diagnostics) -> Arc<Vec<Stmt>> {
        let cache = &mut self.1;
        let (stmts, reported) = self.0.entry(src.id()).or_insert_with(|| {
            let mut own = Diagnostics::new();
            let stmts = if let Some(cache) = cache {
                cache.parse(src, &mut own)
            } else {
                let stmts = Arc::new(parse_file(src, &mut own));
                check_declarations(&stmts, src, &mut own);
                stmts
            };
            (stmts, own.iter().cloned().collect())
        });
        for diagnostic in reported.iter() {
            diags.report(diagnostic.clone());
        }
        Arc::clone(stmts)
    }
}

/// One program that declares `autoload`, as the files it autoloads or requires
/// borrow it.
#[derive(Clone, Debug)]
pub struct Lender {
    /// The file the walk started from, under `canonical_key`.
    entry: PathBuf,
    /// Every file of its `require` chain that wrote a declaration, under
    /// `canonical_key`. An edit to one of them makes this lender stale.
    declaring: Vec<PathBuf>,
    /// Every other file its `require` chain read, under `canonical_key`. These
    /// files borrow this map without lying under a root.
    reads: Vec<PathBuf>,
    /// The files of `reads` whose text is not [`is_plain`], sorted. Only an
    /// edit to one of them, or to a file that is not plain after it, can move
    /// the chain. An editor's index file reads this to keep a stored lender.
    requiring: Vec<PathBuf>,
    /// The directory of its entry, under `canonical_key`. A file under it
    /// borrows this map too, when it is in a test folder or is plain: its code
    /// writes neither `require` nor `autoload` ([`is_plain`]). That is how a
    /// directory `nvs test` runs as one program is analysed the way it runs.
    dir: PathBuf,
    /// The map those declarations built. It says what the program claims and
    /// carries the sites it lends.
    map: AutoloadMap,
}

impl Lender {
    /// `path` as a lender, or `None` for a file whose program declares no
    /// `autoload`.
    ///
    /// `survey` is what the walks of one search share ([`Survey`]): every file
    /// is read and parsed once per search, however many programs reach it. The
    /// file is asked [`is_plain`] before anything is parsed, so a
    /// tree pays one read per file and one walk per file that starts a chain. A
    /// program whose declaration sits in a file it requires holds neither
    /// declaration itself, and only the walk finds it. The walk is name
    /// resolution without the type phase, over the program's `require` chain
    /// alone ([`resolve_chain`]): an autoloaded file can add nothing to the
    /// map, so the walk loads none, and the map's roots claim each one. Its
    /// diagnostics are dropped: the program's own check is where they are
    /// reported.
    #[must_use]
    pub fn walk(survey: &mut Survey, path: &Path) -> Option<Self> {
        Self::walk_parsing(survey, path, None)
    }

    /// [`walk`](Self::walk), parsing each file the search has not parsed yet
    /// through `cache`, so the cache keeps every parse the search made. Only
    /// the cache's parses are read: the walk's class graph is not kept in it.
    /// The survey's map must load each file at the id the cache's parses are
    /// valid for ([`Survey::over`]).
    #[must_use]
    pub fn walk_through(survey: &mut Survey, path: &Path, cache: &mut dyn Parses) -> Option<Self> {
        Self::walk_parsing(survey, path, Some(cache))
    }

    fn walk_parsing(
        survey: &mut Survey,
        path: &Path,
        cache: Option<&mut dyn Parses>,
    ) -> Option<Self> {
        let map = &mut survey.map;
        let entry = map.load(path).ok()?;
        if is_plain(map.file(entry).text()) {
            return None;
        }

        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Programs);
        let mut diags = Diagnostics::new();
        let mut kept = Kept(&mut survey.parsed, cache);
        let stmts = kept.parse(map.file(entry), &mut diags);
        let (_, loaded, autoload) = resolve_chain(entry, stmts, map, &mut diags, Some(&mut kept));
        if autoload.sites().is_empty() {
            return None;
        }

        let keys = &mut survey.keys;
        let mut key_of = |id: SourceId| {
            keys.entry(id)
                .or_insert_with(|| map.file(id).path().map(canonical_key))
                .clone()
        };
        let mut declaring: Vec<PathBuf> = autoload
            .sites()
            .iter()
            .filter_map(|site| key_of(site.span.file))
            .collect();
        declaring.sort();
        declaring.dedup();
        let mut reads: Vec<PathBuf> = loaded
            .iter()
            .skip(1)
            .filter_map(|file| key_of(file.id))
            .collect();
        reads.sort();
        reads.dedup();
        let mut requiring: Vec<PathBuf> = loaded
            .iter()
            .skip(1)
            .filter(|file| !is_plain(map.file(file.id).text()))
            .filter_map(|file| key_of(file.id))
            .collect();
        requiring.sort();
        requiring.dedup();
        let key = canonical_key(path);
        let dir = key.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        let built = Self {
            entry: key,
            declaring,
            reads,
            requiring,
            dir,
            map: autoload,
        };
        // The lender is kept as its clone, which has no spare room in any list or path. An
        // editor keeps its lenders in a shared list and clones them when it changes the list
        // while a job shares it (`Arc::make_mut`). A lender built with spare room then took
        // fewer bytes after that clone, so the resting heap depended on when a change came.
        // Cost: one clone per walk, beside a walk's parse and name resolution.
        #[expect(
            clippy::redundant_clone,
            reason = "the clone is the point: it has the layout every later clone has"
        )]
        Some(built.clone())
    }

    /// The lender a [`walk`](Self::walk) of `entry` built, from the parts it
    /// kept: what [`entry`](Self::entry), [`declaring`](Self::declaring),
    /// [`reads`](Self::reads), [`requiring`](Self::requiring),
    /// [`dir`](Self::dir) and [`sites`](Self::sites) gave. An editor's index file stores those parts, so a start whose
    /// changed files cannot move a lender walks no program.
    ///
    /// The map is built from the sites again, as the walk built it
    /// ([`AutoloadMap::build`]), so a folder a glob matches is listed now. Its
    /// diagnostics are dropped, as the walk's are. It records no probe trace:
    /// an editor reads none.
    #[must_use]
    pub fn stored(
        entry: PathBuf,
        declaring: Vec<PathBuf>,
        reads: Vec<PathBuf>,
        requiring: Vec<PathBuf>,
        dir: PathBuf,
        sites: &[Site],
    ) -> Self {
        let map = AutoloadMap::build(sites, &mut Diagnostics::new());
        Self {
            entry,
            declaring,
            reads,
            requiring,
            dir,
            map,
        }
    }

    /// The files of [`reads`](Self::reads) whose text writes `require` or
    /// `autoload` ([`is_plain`]), sorted.
    #[must_use]
    pub fn requiring(&self) -> &[PathBuf] {
        &self.requiring
    }

    /// The directory of the entry, under `canonical_key`.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file the program starts from, under `canonical_key`.
    #[must_use]
    pub fn entry(&self) -> &Path {
        &self.entry
    }

    /// Every file of the program's `require` chain that wrote a declaration,
    /// under `canonical_key`, sorted.
    #[must_use]
    pub fn declaring(&self) -> &[PathBuf] {
        &self.declaring
    }

    /// Every other file the program's `require` chain read, under
    /// `canonical_key`, sorted.
    #[must_use]
    pub fn reads(&self) -> &[PathBuf] {
        &self.reads
    }

    /// The declarations a borrowing walk places behind its own.
    #[must_use]
    pub fn sites(&self) -> &[Site] {
        self.map.sites()
    }

    /// The map the program's declarations built.
    #[must_use]
    pub fn map(&self) -> &AutoloadMap {
        &self.map
    }

    /// Whether this program lends its map to `path`: its `require` chain read the file,
    /// the file is under a root one of its own declarations names, or the file
    /// is under the directory of its entry and is in a test folder or plain.
    ///
    /// A file is in a test folder unless it lies directly in a folder that
    /// holds an `nvs.toml` or a `package.toml`, which is where
    /// [`test_folder`] finds none. `nvs test` compiles every file of a test
    /// folder as one program, so a file that writes `require` belongs to it
    /// too. `plain` says whether the code of `path` writes neither `require`
    /// nor `autoload` ([`is_plain`]). It is asked only when the directory test
    /// needs it, so a caller can read the text lazily. Whether `path` is itself
    /// a lender is the caller's question: a lender never borrows.
    pub fn lends_to(&self, path: &Path, plain: impl FnOnce() -> bool) -> bool {
        self.lends_to_at(&At::of(path), plain)
    }

    /// [`lends_to`](Self::lends_to) for a path [`At::of`] already resolved.
    fn lends_to_at(&self, at: &At, plain: impl FnOnce() -> bool) -> bool {
        self.owns_at(at)
            || (at.key.starts_with(&self.dir) && (self.in_a_test_folder(&at.key) || plain()))
    }

    /// Whether `key`, under this program's directory, is in a test folder:
    /// it does not lie directly in this directory when the directory holds a
    /// project's manifest. Costs two existence tests for a file in that
    /// directory, and nothing for any other.
    fn in_a_test_folder(&self, key: &Path) -> bool {
        key.parent()
            .is_some_and(|parent| parent != self.dir || !holds_a_project(&self.dir))
    }

    /// Whether `path` belongs to this program by name rather than by place:
    /// its `require` chain read the file, or one of its own declarations names a root
    /// that holds it. A lender that owns a file outranks one that lends to it
    /// only by the directory test ([`choose`]).
    #[must_use]
    pub fn owns(&self, path: &Path) -> bool {
        self.owns_at(&At::of(path))
    }

    /// [`owns`](Self::owns) for a path [`At::of`] already resolved.
    fn owns_at(&self, at: &At) -> bool {
        self.reads.binary_search(&at.key).is_ok() || self.map.claims_resolved(&at.claimed)
    }
}

/// One path, resolved once for every lender [`choose`] asks about it.
///
/// Resolving a path is a system call, and on Windows it opens the file. A
/// tree with many lenders asked about each of many files paid it once per
/// lender, several times over.
struct At {
    /// The path under `canonical_key`, as `reads` and `dir` hold paths.
    key: PathBuf,
    /// The path as [`AutoloadMap::claims`] compares it with its roots.
    claimed: PathBuf,
}

impl At {
    /// Outside a bundled executable the two forms are one system call's
    /// answer, so the path is resolved once. A bundle resolves against its
    /// payload, and there the claim is resolved on its own.
    fn of(path: &Path) -> Self {
        let key = canonical_key(path);
        let claimed = if nvs_diagnostics::embedded::is_active() {
            crate::autoload::resolved(path)
        } else {
            key.clone()
        };
        Self { key, claimed }
    }

    /// [`At::of`] for a path that is a `canonical_key` already.
    fn of_key(key: &Path) -> Self {
        let claimed = if nvs_diagnostics::embedded::is_active() {
            crate::autoload::resolved(key)
        } else {
            key.to_path_buf()
        };
        Self {
            key: key.to_path_buf(),
            claimed,
        }
    }
}

/// The lender among `lenders`, taken in entry-path order, that lends `path`
/// its map: the first that [owns](Lender::owns) the file, else the nearest that
/// lends to it by the directory test.
///
/// The directory test is the weakest evidence. A program at a project's root
/// passes it for every plain file in the tree, and its map need not name the
/// file's namespace at all, while a program whose declaration names the file's
/// root is the one the file is built through. Among the programs that pass the
/// directory test, the one whose entry sits deepest lends: every such directory
/// holds `path`, so the deepest is the nearest, and a test directory's
/// bootstrap is the program `nvs test` runs its plain files with, where a
/// program at the root never runs them. Two in one directory keep entry-path
/// order. `plain` is [`is_plain`] for the text of `path`, asked at most once
/// and only when the directory test needs it. The search stops at the first
/// owner, so a caller that walks each lender lazily walks none past it.
#[must_use]
pub fn choose<L: Borrow<Lender>>(
    lenders: impl IntoIterator<Item = L>,
    path: &Path,
    plain: impl FnOnce() -> bool,
) -> Option<L> {
    choose_at(lenders, &At::of(path), plain)
}

/// [`choose`] for a path that is a `canonical_key` already, so it is not
/// resolved again. The editor's index resolves an entry once and asks this.
#[must_use]
pub fn choose_key<L: Borrow<Lender>>(
    lenders: impl IntoIterator<Item = L>,
    key: &Path,
    plain: impl FnOnce() -> bool,
) -> Option<L> {
    choose_at(lenders, &At::of_key(key), plain)
}

/// [`choose`], with the path in both its forms.
fn choose_at<L: Borrow<Lender>>(
    lenders: impl IntoIterator<Item = L>,
    at: &At,
    plain: impl FnOnce() -> bool,
) -> Option<L> {
    let mut plain = Some(plain);
    let mut is_plain = None;
    let mut by_place = None;
    for lender in lenders {
        if lender.borrow().owns_at(at) {
            return Some(lender);
        }
        let nearer = by_place.as_ref().is_none_or(|held: &L| {
            lender.borrow().dir.components().count() > held.borrow().dir.components().count()
        });
        if nearer
            && lender.borrow().lends_to_at(at, || {
                *is_plain.get_or_insert_with(|| plain.take().is_some_and(|plain| plain()))
            })
        {
            by_place = Some(lender);
        }
    }
    by_place
}

/// Whether `text` writes neither a `require` nor an `autoload` as code, so the
/// file starts no program of its own.
///
/// The lexer's tokens decide it, so the word in a comment or a string never
/// counts, and neither does a member of that name (`->require`, `::autoload`,
/// `function autoload`). A `require` anywhere in the code counts, as every one
/// is a file the program's walk reads. A text without either word is plain
/// without being lexed, so most files cost one search; the rest cost one copy
/// of the text and one lex, with the lexer's diagnostics dropped.
#[must_use]
pub fn is_plain(text: &str) -> bool {
    if !text.contains("require") && !text.contains("autoload") {
        return true;
    }
    let mut map = SourceMap::new();
    let id = map.add("", text);
    let mut diags = Diagnostics::new();
    let mut lexer = Lexer::new(map.file(id));
    let mut after_member = false;
    loop {
        let kind = lexer.next_token(&mut diags).kind;
        match kind {
            TokenKind::Eof => return true,
            TokenKind::Keyword(Keyword::Require | Keyword::RequireOnce | Keyword::Autoload)
                if !after_member =>
            {
                return false;
            }
            _ => {}
        }
        after_member = matches!(
            kind,
            TokenKind::Arrow
                | TokenKind::NullsafeArrow
                | TokenKind::DoubleColon
                | TokenKind::Keyword(Keyword::Function)
        );
    }
}

/// Whether `diagnostic` says a type is not declared (`E0303`) or a `use` does
/// not resolve (`E0306`), for a name a borrowed map could declare.
///
/// A prefix is at least one namespace segment and matching appends a `\`, so
/// no map declares a name with one segment, such as `Countable`. No map
/// declares a name under `Core` either. Neither starts a search for a lender,
/// and neither gets a note about one, the same two names
/// [`AutoloadMap::note_searched_roots`] passes over.
#[must_use]
pub fn a_map_could_declare(diagnostic: &nvs_diagnostics::Diagnostic) -> bool {
    crate::hierarchy::undeclared_subject(diagnostic)
        .or_else(|| crate::resolve::unresolved_import_subject(diagnostic))
        .is_some_and(|name| !name.is_core() && !name.is_global())
}

/// The lender among the `.nvs` files under `root` that lends its map to
/// `path`, as [`choose`] picks it in entry-path order. The files are
/// [`sources`] of `root` and [`around`] `path`, so a program in the ignored
/// folder that holds `path` is found too.
///
/// The files are walked one by one and the search stops at the first lender
/// that owns `path`, so the cost is one read per file and one walk per program
/// up to that lender. When no lender owns it, every program under `root` is
/// walked before the nearest that lends by the directory test is returned.
/// The walks share one [`Survey`], so a library many programs reach is read and
/// parsed once. `plain` is [`is_plain`] for the text of `path`. `path` itself
/// is skipped: the caller asks only for a file that declares no map of its own.
///
/// The paths are sorted as the walk found them, all under `root`, which is the
/// order of their resolved paths too, because the walk follows no link. A
/// path is resolved only when its program is walked, and to tell `path` apart
/// only when its file name is the same.
#[must_use]
pub fn first_lender(root: &Path, path: &Path, plain: bool) -> Option<Lender> {
    let mut key = None;
    let mut found = sources(root);
    found.extend(around(root, path));
    found.sort();
    let mut survey = Survey::new();
    choose(
        found
            .into_iter()
            .filter(|source| {
                source.file_name() != path.file_name()
                    || canonical_key(source) != *key.get_or_insert_with(|| canonical_key(path))
            })
            .filter_map(|source| Lender::walk(&mut survey, &source)),
        path,
        || plain,
    )
}

/// Whether `diagnostic` says a type is not declared (`E0303`) or a `use` does
/// not resolve (`E0306`), for any name outside `Core`.
///
/// It is [`a_map_could_declare`] without the bound on segments: a plain file
/// of a test folder may use a class of one segment that another plain file of
/// the folder declares ([`Lent`]).
#[must_use]
pub fn a_sibling_could_declare(diagnostic: &nvs_diagnostics::Diagnostic) -> bool {
    crate::hierarchy::undeclared_subject(diagnostic)
        .or_else(|| crate::resolve::unresolved_import_subject(diagnostic))
        .is_some_and(|name| !name.is_core())
}

/// The folder `nvs test` would be given for the plain file `path`, whose
/// program `lender` lends its map to it, or `None` when the file has none
/// beyond `root` (`rule:testing/a-directory-of-programs-is-one-test-program`).
///
/// It is the directory of `lender`'s entry when that directory is below
/// `root` and holds `path`: the folder of a test directory's bootstrap.
/// Otherwise it is the first folder below `root` that holds `path`. A file
/// directly in `root` is held by `root`'s own program already, so it has
/// none. The folder is spelled from `root` as given.
#[must_use]
pub fn test_folder(root: &Path, path: &Path, lender: Option<&Lender>) -> Option<PathBuf> {
    let top = std::path::absolute(root).ok()?;
    let file = std::path::absolute(path).ok()?;
    let below = file.parent()?.strip_prefix(&top).ok()?;
    let first = below.components().next()?;
    if let Some(lender) = lender {
        let dir = lender.dir();
        let root_key = canonical_key(&top);
        if dir != root_key
            && dir.starts_with(&root_key)
            && canonical_key(&file).starts_with(dir)
            && let Ok(rest) = dir.strip_prefix(&root_key)
        {
            return Some(root.join(rest));
        }
    }
    Some(root.join(first))
}

/// The files a check of a file in a test folder reads besides its own
/// program, by the names they declare: every other file of its test folder
/// ([`test_folder`]), every file its lender's `require` chain read, and every
/// file the `require` chain of one of those reads.
///
/// `nvs test` compiles a folder as one program: its entry requires every file
/// of the folder, and so every file their `require` chains read. A class one
/// of them declares resolves in every other one, and a check of one file sees
/// the same set (`rule:ide/an-autoloaded-file-borrows-its-programs-map`). The
/// walk loads a file of this table only when a name it declares is wanted and
/// neither the file's own declarations nor its `autoload` map declare it. Such
/// a file is a root of its own and reports what any file the walk reached
/// reports. Of two files declaring one name, the first in path order is the
/// one kept.
///
/// Cost: one listing of the test folder, one read and parse of each file in it
/// and of each file the lender read, and one `require`-chain walk of each of
/// those files that writes `require`, through one shared parse. It is done once
/// per check and only for a file whose first check reported an undeclared
/// name. The table keeps one path per declared name and one per file it read,
/// O(files the folder's program reads), and lives as long as the check. The
/// editor keeps it for each file that needed one, until a file it read, or a
/// file under its folder, changes ([`touches`](Self::touches)).
#[derive(Clone, Debug, Default)]
pub struct Lent {
    by_name: FxHashMap<QName, PathBuf>,
    /// Every file the table was gathered from, plain or not, under
    /// `canonical_key`, the checked file left out.
    read: Vec<PathBuf>,
    /// The test folder, under `canonical_key`, if the file has one.
    folder: Option<PathBuf>,
}

impl Lent {
    /// The table for the file `path` under `root`, whose program `lender`
    /// lends its map to it, if one does.
    #[must_use]
    pub fn gather(root: &Path, path: &Path, lender: Option<&Lender>) -> Self {
        Self::gather_in(root, path, lender, SourceMap::new()).0
    }

    /// [`gather`](Self::gather), reading each file through `map`, so a buffer
    /// overlaid on it replaces the file on disk. The map comes back with each
    /// file as the table read it.
    #[must_use]
    pub fn gather_in(
        root: &Path,
        path: &Path,
        lender: Option<&Lender>,
        map: SourceMap,
    ) -> (Self, SourceMap) {
        let own = canonical_key(path);
        let folder = test_folder(root, path, lender);
        let mut files: Vec<PathBuf> = folder
            .as_deref()
            .map(|folder| {
                sources(folder)
                    .into_iter()
                    .map(|file| canonical_key(&file))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(lender) = lender {
            files.extend(lender.reads().iter().cloned());
        }
        files.sort();
        files.dedup();
        files.retain(|file| *file != own);
        // Each file that writes `require` brings the files its chain reads,
        // as the entry `nvs test` writes for the folder requires it.
        let mut survey = Survey::over(map);
        let mut chained = Vec::new();
        for file in &files {
            let Ok(id) = survey.map.load(file) else {
                continue;
            };
            if is_plain(survey.map.file(id).text()) {
                continue;
            }
            let mut diags = Diagnostics::new();
            let mut kept = Kept(&mut survey.parsed, None);
            let stmts = kept.parse(survey.map.file(id), &mut diags);
            let (_, loaded, _) =
                resolve_chain(id, stmts, &mut survey.map, &mut diags, Some(&mut kept));
            chained.extend(
                loaded
                    .iter()
                    .filter_map(|file| survey.map.file(file.id).path().map(canonical_key)),
            );
        }
        files.extend(chained);
        files.sort();
        files.dedup();
        files.retain(|file| *file != own);
        let mut by_name = FxHashMap::default();
        for file in &files {
            let Ok(id) = survey.map.load(file) else {
                continue;
            };
            let mut kept = Kept(&mut survey.parsed, None);
            let stmts = kept.parse(survey.map.file(id), &mut Diagnostics::new());
            for name in crate::autoload::declared_names(&stmts, survey.map.file(id)) {
                by_name.entry(name).or_insert_with(|| file.clone());
            }
        }
        let table = Self {
            by_name,
            read: files,
            folder: folder.map(|folder| canonical_key(&folder)),
        };
        (table, survey.map)
    }

    /// The file that declares `name`, under `canonical_key`.
    #[must_use]
    pub fn file_of(&self, name: &QName) -> Option<&Path> {
        self.by_name.get(name).map(PathBuf::as_path)
    }

    /// Every file the table was gathered from, under `canonical_key`, in path
    /// order. An edit to any of them can change what the table declares.
    #[must_use]
    pub fn read(&self) -> &[PathBuf] {
        &self.read
    }

    /// Whether a change to `changed`, under `canonical_key`, can change the
    /// table: it is a file the table read, or a file under its test folder,
    /// where a new file adds names.
    #[must_use]
    pub fn touches(&self, changed: &Path) -> bool {
        self.read.iter().any(|file| file == changed)
            || self
                .folder
                .as_deref()
                .is_some_and(|folder| changed.starts_with(folder))
    }

    /// Whether no file is lent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

/// The folder [`first_lender`] searches for `path`: the nearest folder that
/// holds an `nvs.toml` or a `package.toml`, at or above `path` and at or below
/// `root`, else `root`.
///
/// A file's project is the folder of its nearest `nvs.toml` or `package.toml`,
/// and the program that loads the file is in that project. Searching from a
/// folder above it walked every other project too: a class file checked from
/// the root of a checkout with many applications listed 4,550 folders, where
/// its own project has 5. A `path` outside `root` searches `root`, as before.
/// It costs one existence test per marker per folder between `path` and
/// `root`, and resolves no path.
#[must_use]
pub fn project_root(root: &Path, path: &Path) -> PathBuf {
    let (Ok(top), Ok(file)) = (std::path::absolute(root), std::path::absolute(path)) else {
        return root.to_path_buf();
    };
    file.ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(&top))
        .find(|dir| holds_a_project(dir))
        .map_or_else(|| root.to_path_buf(), Path::to_path_buf)
}

/// The project a file in `folder` belongs to, with no folder above which the
/// search stops: the nearest folder at or above `folder` that holds an
/// `nvs.toml` or a `package.toml`, else `folder` itself. `folder` is made
/// absolute first, and the answer is absolute.
///
/// A doc comment's `@see` file target must stay inside this folder
/// (`rule:tooling/doc-comment-tags-are-closed-and-checked`). It is
/// [`project_root`]'s walk without its top bound, and the two share
/// [`holds_a_project`] so they cannot disagree about what marks a project.
/// It costs one existence test per marker per folder above the file.
#[must_use]
pub fn project_of(folder: &Path) -> PathBuf {
    let own = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    own.ancestors()
        .find(|dir| holds_a_project(dir))
        .map_or_else(|| own.clone(), Path::to_path_buf)
}

/// Whether `dir` holds a project's manifest, an `nvs.toml` or a `package.toml`.
fn holds_a_project(dir: &Path) -> bool {
    dir.join("nvs.toml").is_file() || dir.join("package.toml").is_file()
}

/// Every `.nvs` file under `root`, recursively, in no particular order.
///
/// This is the one project walk: `nvs code`, the editor's workspace index,
/// `nvs check`'s lender search and `nvs fmt` all read the files it returns
/// (`rule:tooling/nvs-code-answers-about-the-project`). It lists each folder
/// with `read_dir` and reads each ignore file with the `ignore` crate's
/// [`Gitignore`] matcher, and:
///
/// * a `.gitignore` or `.ignore` in `root` or any directory under it is read,
///   also outside a git repository, and a path one of them names is skipped;
/// * the global git excludes file, `.git/info/exclude` and an ignore file
///   above `root` are not read, so one tree gives one list on every machine;
/// * a directory named `target` or `vendor` and a dot-directory are not
///   entered, because they hold no source anybody here writes, while a
///   dot-file is still read;
/// * `root` itself is always walked, whatever it is called and whatever an
///   ignore file says, because naming it is the caller's choice;
/// * a symbolic link is not followed, and a directory this process cannot
///   read is skipped: a tree with one unreadable directory in it is still a
///   tree.
///
/// A search for the program of one file walks more than this:
/// [`around`] adds the folder this walk skipped on the way to that file.
///
/// An ignore file applies to its own folder and every folder under it. For
/// each path, the nearest `.ignore` with a line that matches decides. Only
/// when none does, the nearest `.gitignore` with a matching line decides. A
/// `!` line keeps the path. These are the rules of the `ignore` crate's own
/// walk with `require_git(false)`, which this walk replaced: that walk made
/// about 25 allocations per file, and this one makes about three.
///
/// Cost: one path per entry of each folder it lists, and one list of them per
/// folder while that folder is walked. Each ignore file is read once per walk,
/// and its parsed patterns, a few KiB, live until its folder's walk ends.
/// Nothing here runs on the request path.
#[must_use]
pub fn sources(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if walk_folder(root, &mut Vec::new(), &mut |_| true, Some(&mut files)) {
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Listed);
    } else if root.is_file() && root.extension().is_some_and(|ext| ext == "nvs") {
        files.push(root.to_path_buf());
    }
    files
}

/// One folder's ignore files, each read when the folder lists it.
#[derive(Default)]
struct Ignores {
    /// The folder's `.ignore`, which is read before every `.gitignore`.
    ignore: Option<Gitignore>,
    /// The folder's `.gitignore`.
    git: Option<Gitignore>,
}

/// The ignore file `file` of the folder `dir`. A line that does not parse is
/// left out, as the `ignore` crate's walk leaves it out, and a file whose
/// lines do not build matches nothing.
fn ignore_file(dir: &Path, file: &Path) -> Gitignore {
    let mut builder = GitignoreBuilder::new(dir);
    let _bad_line = builder.add(file);
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

/// Whether the ignore files of `levels`, the walk's folders from its root
/// down, skip `path`: the nearest `.ignore` with a matching line decides, and
/// then the nearest `.gitignore`.
fn ignored(levels: &[Ignores], path: &Path, dir: bool) -> bool {
    let nearest = |pick: fn(&Ignores) -> Option<&Gitignore>| {
        levels
            .iter()
            .rev()
            .filter_map(pick)
            .map(|matcher| matcher.matched(path, dir))
            .find(|found| !found.is_none())
    };
    nearest(|level| level.ignore.as_ref())
        .or_else(|| nearest(|level| level.git.as_ref()))
        .is_some_and(|found| found.is_ignore())
}

/// Walks the folder `dir`, whose parent folders' ignore files are `levels`.
///
/// Each `.nvs` file no ignore file skips is pushed onto `files`. A folder no
/// ignore file skips is entered when it is not `target`, `vendor` or a
/// dot-folder and `enter` returns `true` for it, and each one entered counts
/// as one listing. A link is neither a file nor a folder, so it is not
/// followed. Returns `false` when `dir` cannot be listed.
fn walk_folder(
    dir: &Path,
    levels: &mut Vec<Ignores>,
    enter: &mut dyn FnMut(&Path) -> bool,
    files: Option<&mut Vec<PathBuf>>,
) -> bool {
    walk_listed(dir, levels, enter, files, &mut Vec::new())
}

/// [`walk_folder`], listing each folder at the end of `listed`, one list down the whole
/// walk. A folder's entries are cut off the list once it is walked, so the list grows to
/// the longest path of folders' listings and is allocated once, not once per folder.
fn walk_listed(
    dir: &Path,
    levels: &mut Vec<Ignores>,
    enter: &mut dyn FnMut(&Path) -> bool,
    mut files: Option<&mut Vec<PathBuf>>,
    listed: &mut Vec<(PathBuf, std::fs::FileType)>,
) -> bool {
    let Ok(listing) = std::fs::read_dir(dir) else {
        return false;
    };
    let start = listed.len();
    listed.extend(listing.filter_map(Result::ok).filter_map(|entry| {
        let kind = entry.file_type().ok()?;
        Some((entry_path(dir, &entry.file_name()), kind))
    }));
    let end = listed.len();
    let mut level = Ignores::default();
    for (path, kind) in &listed[start..end] {
        match path.file_name() {
            Some(name) if kind.is_file() && name == ".ignore" => {
                level.ignore = Some(ignore_file(dir, path));
            }
            Some(name) if kind.is_file() && name == ".gitignore" => {
                level.git = Some(ignore_file(dir, path));
            }
            _ => {}
        }
    }
    levels.push(level);
    for at in start..end {
        let kind = listed[at].1;
        // The entry's path moves out, leaving an empty one that owns no memory.
        let path = std::mem::take(&mut listed[at].0);
        let folder = kind.is_dir();
        if !(folder || kind.is_file()) || ignored(levels, &path, folder) {
            continue;
        }
        if !folder {
            if let Some(files) = files.as_deref_mut()
                && path.extension().is_some_and(|ext| ext == "nvs")
            {
                files.push(path);
            }
            continue;
        }
        let name = path.file_name().and_then(|name| name.to_str());
        if name.is_some_and(|name| name == "target" || name == "vendor" || name.starts_with('.'))
            || !enter(&path)
        {
            continue;
        }
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Listed);
        walk_listed(&path, levels, enter, files.as_deref_mut(), listed);
    }
    listed.truncate(start);
    levels.pop();
    true
}

/// The `.nvs` files a search for the program of `path` walks besides
/// [`sources`] of `root`: those under the folder that walk skipped on the way
/// to `path`, and under each folder skipped again inside that one.
///
/// A file in an ignored folder is a file somebody chose to check or open, so
/// the program that loads it is searched for where the file is. The usual
/// case is a folder of installed modules that `.gitignore` names, each with
/// its own program and classes. The rest of the walk still skips what an
/// ignore file names, so a build output or a dependency tree is not read for
/// every other file.
///
/// Cost: [`skipped_folder`]'s listing of one folder per level between `root`
/// and `path`, and nothing more when nothing was skipped. A skipped folder is
/// walked as [`sources`] walks a root.
#[must_use]
pub fn around(root: &Path, path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut from = root.to_path_buf();
    while let Some(folder) = skipped_folder(&from, path) {
        found.extend(sources(&folder));
        from = folder;
    }
    found
}

/// The folder [`sources`] of `root` does not enter on its way down to
/// `path`: the highest folder between them that an ignore file names, or
/// that is called `target` or `vendor` or starts with a dot. It is spelled
/// from `root` as given.
///
/// `None` when the walk reaches the folder `path` is in, and when `path` is
/// not under `root`. Only the folders above `path` are entered, one listing
/// per level, so the cost is the depth of `path` below `root`.
#[must_use]
pub fn skipped_folder(root: &Path, path: &Path) -> Option<PathBuf> {
    let top = std::path::absolute(root).ok()?;
    let folder = std::path::absolute(path).ok()?.parent()?.to_path_buf();
    if folder == top || !folder.starts_with(&top) {
        return None;
    }
    let mut deepest = top.clone();
    let mut on_the_way = |entered: &Path| {
        if !folder.starts_with(entered) {
            return false;
        }
        if entered.components().count() > deepest.components().count() {
            deepest = entered.to_path_buf();
        }
        true
    };
    if walk_folder(&top, &mut Vec::new(), &mut on_the_way, None) {
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Listed);
    }
    if deepest == folder {
        return None;
    }
    let below = folder.strip_prefix(&deepest).ok()?.components().next()?;
    Some(root.join(deepest.strip_prefix(&top).ok()?).join(below))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A scratch tree with `files` written into it, each `(path, contents)`.
    fn tree(name: &str, files: &[(&str, &str)]) -> nvs_repo::Scratch {
        let dir = nvs_repo::scratch(&format!("hir-sources-{name}"));
        for (rel, contents) in files {
            let path = dir.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create fixture directory");
            }
            fs::write(&path, contents).expect("write fixture");
        }
        dir
    }

    /// What [`sources`] found under `root`, relative to it, with `/`, sorted.
    fn found(root: &Path) -> Vec<String> {
        let mut found: Vec<String> = sources(root)
            .iter()
            .map(|path| {
                path.strip_prefix(root)
                    .expect("a source under the root")
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        found.sort();
        found
    }

    /// Asking which lender a file belongs to resolves its path once, for the
    /// lenders' reads and their maps' roots alike (`rule:testing/bench-counters`).
    /// It resolved the path twice, once for each.
    #[test]
    fn a_path_asked_about_is_resolved_once() {
        let dir = tree("at-once", &[("src/Thing.nvs", "<?nvs\n")]);
        let before = nvs_diagnostics::work::so_far();
        let at = At::of(&dir.join("src/Thing.nvs"));
        let after = nvs_diagnostics::work::so_far();
        assert_eq!(after.resolved - before.resolved, 1);
        assert_eq!(at.key, at.claimed);
    }

    #[test]
    fn a_require_in_a_comment_or_a_string_leaves_a_file_plain() {
        assert!(is_plain(
            "<?nvs\n// This test needs the bootstrap to require.\n"
        ));
        assert!(is_plain("<?nvs\n/* autoload */\necho \"require me\";\n"));
        assert!(is_plain("<?nvs\n$loader->autoload();\nFoo::require();\n"));
        assert!(is_plain("plain html that says require and autoload\n"));
    }

    #[test]
    fn a_require_or_an_autoload_written_as_code_makes_a_file_a_program() {
        assert!(!is_plain("<?nvs\nrequire __DIR__ . '/bootstrap.nvs';\n"));
        assert!(!is_plain("<?nvs\nautoload 'App\\\\' => 'src';\n"));
        assert!(!is_plain("<?nvs\n// require\nrequire 'a.nvs';\n"));
    }

    #[test]
    fn a_file_a_gitignore_names_is_skipped_outside_a_git_repository() {
        let dir = tree(
            "gitignore",
            &[
                (".gitignore", "generated.nvs\nbuild/\n"),
                ("main.nvs", ""),
                ("generated.nvs", ""),
                ("build/out.nvs", ""),
            ],
        );
        assert_eq!(found(&dir), ["main.nvs"]);
    }

    #[test]
    fn a_file_an_ignore_file_names_is_skipped() {
        let dir = tree(
            "ignore",
            &[
                (".ignore", "scratch.nvs\n"),
                ("main.nvs", ""),
                ("scratch.nvs", ""),
            ],
        );
        assert_eq!(found(&dir), ["main.nvs"]);
    }

    #[test]
    fn a_nested_gitignore_applies_under_its_own_directory() {
        let dir = tree(
            "nested",
            &[
                ("src/.gitignore", "cache.nvs\n"),
                ("src/cache.nvs", ""),
                ("src/main.nvs", ""),
                ("cache.nvs", ""),
            ],
        );
        assert_eq!(found(&dir), ["cache.nvs", "src/main.nvs"]);
    }

    #[test]
    fn the_nearest_ignore_file_with_a_matching_line_decides_and_ignore_wins_over_gitignore() {
        let dir = tree(
            "precedence",
            &[
                (".gitignore", "skip/\n*.tmp.nvs\n"),
                (".ignore", "!skip/\n"),
                ("sub/.gitignore", "!b.tmp.nvs\n"),
                ("sub/.ignore", "c.nvs\n"),
                ("a.nvs", ""),
                ("skip/x.nvs", ""),
                ("sub/b.tmp.nvs", ""),
                ("sub/c.nvs", ""),
                ("sub/d.tmp.nvs", ""),
            ],
        );
        assert_eq!(found(&dir), ["a.nvs", "skip/x.nvs", "sub/b.tmp.nvs"]);
    }

    #[test]
    fn vendor_target_and_a_dot_directory_are_not_entered_and_a_dot_file_is_read() {
        let dir = tree(
            "skipped",
            &[
                ("vendor/lib.nvs", ""),
                ("target/out.nvs", ""),
                (".cache/x.nvs", ""),
                (".hidden.nvs", ""),
                ("main.nvs", ""),
                ("notes.txt", ""),
            ],
        );
        assert_eq!(found(&dir), [".hidden.nvs", "main.nvs"]);
    }

    #[test]
    fn the_root_is_walked_whatever_it_is_called_or_an_ignore_file_says() {
        let dir = tree(
            "root",
            &[
                (".gitignore", "vendor/\n"),
                ("vendor/lib.nvs", ""),
                ("vendor/sub/deep.nvs", ""),
            ],
        );
        let vendor = dir.join("vendor");
        assert_eq!(found(&vendor), ["lib.nvs", "sub/deep.nvs"]);
        assert!(found(&dir).is_empty());
    }

    /// The paths `files` returned, relative to `root`, with `/`, sorted.
    fn relative(root: &Path, files: &[PathBuf]) -> Vec<String> {
        let mut found: Vec<String> = files
            .iter()
            .map(|path| {
                path.strip_prefix(root)
                    .expect("a source under the root")
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn the_skipped_folder_is_the_highest_one_an_ignore_file_names_above_the_file() {
        let dir = tree(
            "skipped-folder",
            &[
                (".gitignore", "/modules/\n"),
                ("modules/Shop/public/index.nvs", ""),
                ("modules/Shop/src/Cart.nvs", ""),
                ("vendor/acme/Lib.nvs", ""),
                ("src/Page.nvs", ""),
            ],
        );
        assert_eq!(
            skipped_folder(&dir, &dir.join("modules/Shop/src/Cart.nvs")),
            Some(dir.join("modules"))
        );
        assert_eq!(
            skipped_folder(&dir, &dir.join("vendor/acme/Lib.nvs")),
            Some(dir.join("vendor"))
        );
        assert_eq!(skipped_folder(&dir, &dir.join("src/Page.nvs")), None);
        assert_eq!(skipped_folder(&dir, &dir.join("main.nvs")), None);
        assert_eq!(
            skipped_folder(&dir.join("src"), &dir.join("main.nvs")),
            None
        );
    }

    #[test]
    fn around_walks_the_ignored_folder_of_the_file_and_each_folder_ignored_inside_it() {
        let dir = tree(
            "around",
            &[
                (".gitignore", "/modules/\n"),
                ("modules/Shop/.gitignore", "/build/\n"),
                ("modules/Shop/public/index.nvs", ""),
                ("modules/Shop/build/gen/Out.nvs", ""),
                ("modules/Shop/build/Kept.nvs", ""),
                ("src/Page.nvs", ""),
            ],
        );
        assert_eq!(
            relative(
                &dir,
                &around(&dir, &dir.join("modules/Shop/public/index.nvs"))
            ),
            ["modules/Shop/public/index.nvs"]
        );
        assert_eq!(
            relative(
                &dir,
                &around(&dir, &dir.join("modules/Shop/build/gen/Out.nvs"))
            ),
            [
                "modules/Shop/build/Kept.nvs",
                "modules/Shop/build/gen/Out.nvs",
                "modules/Shop/public/index.nvs"
            ]
        );
        assert!(around(&dir, &dir.join("src/Page.nvs")).is_empty());
    }
}
