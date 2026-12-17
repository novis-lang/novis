//! The `use` map in force at each top-level statement of a file, built once when the
//! resolver collects the file and read by every later pass that resolves a written name.
//!
//! Each pass walked the file's statements and parsed every `use` target into a
//! [`QName`] again, with its own map: about a dozen passes, each paying a name, a key and
//! a map per file. [`UseMaps`] does that once. A pass reads the map in force before a
//! statement with [`UseMaps::before`], and skips the `use` lines.
//!
//! The maps follow the passes' own scoping exactly: a braced `namespace Name { }` starts
//! with no imports and gives the enclosing statements back the map they had, an unbraced
//! `namespace Name;` clears the map for the rest of its statement list, and a second `use`
//! of a short name replaces the first. Consecutive statements with the same map share one
//! [`Arc`], so a file whose `use` lines are all at the top holds one map.
//!
//! The maps also keep each `namespace` line's name split into its segments, which every
//! pass reads with [`UseMaps::namespace_of`] in place of splitting it again.
//!
//! **Cost:** one map per run of `use` lines per file, kept for as long as the [`Module`]
//! that resolved the file: about the size of that file's [`Import`] entries again, plus one
//! list of segments per `namespace` line. A pass then makes no allocation for a `use` line
//! or a `namespace` line.
//!
//! [`Module`]: crate::Module
//! [`Import`]: crate::resolve::Import

use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use nvs_diagnostics::{BytePos, SourceFile};
use nvs_syntax::ast::{NamespaceDecl, Stmt, StmtKind};
use rustc_hash::FxHashMap;

use crate::qname::QName;
use crate::resolve::{Import, name_text};

/// A `use` map: each imported short name and the name it stands for.
pub type UseMap = FxHashMap<String, QName>;

static EMPTY: LazyLock<UseMap> = LazyLock::new(UseMap::default);
static EMPTY_SHARED: LazyLock<Arc<UseMap>> = LazyLock::new(Arc::default);

/// The `use` map in force at each top-level statement of one file, including the
/// statements of a braced `namespace { }` block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UseMaps {
    /// Each statement where the map changes, by its start, with the map from there on.
    /// `None` is the empty map. Sorted by position, since the walk is in source order.
    at: Vec<(BytePos, Option<Arc<UseMap>>)>,
    /// Each named `namespace` line, by its start, with the segments of its name. Sorted by
    /// position, as `at` is.
    namespaces: Vec<(BytePos, Box<[String]>)>,
}

impl UseMaps {
    /// Walks `stmts`, the whole file, and records the map in force at each statement that
    /// is not a `use` or a `namespace` line.
    #[must_use]
    pub fn of(stmts: &[Stmt], src: &SourceFile) -> Self {
        let mut maps = Self::default();
        maps.walk(stmts, src, &mut [].iter(), true);
        maps
    }

    /// [`Self::of`], taking each `use` line's target from `imports`, the file's imports in
    /// the order the resolver collected them, so a target already parsed is shared. A line
    /// whose span is not the next import's is parsed. `namespaces` are each `namespace`
    /// line's segments at the line's start, as the resolver split them, so none is split
    /// again.
    #[must_use]
    pub fn of_imports(
        stmts: &[Stmt],
        src: &SourceFile,
        imports: &[Import],
        mut namespaces: Vec<(BytePos, Box<[String]>)>,
    ) -> Self {
        namespaces.sort_unstable_by_key(|(at, _)| *at);
        let mut maps = Self {
            namespaces,
            ..Self::default()
        };
        maps.walk(stmts, src, &mut imports.iter(), false);
        maps
    }

    /// The `use` map in force at `stmt`, a top-level statement of the file these maps were
    /// built from, or of one of its braced `namespace` blocks.
    #[must_use]
    pub fn before(&self, stmt: &Stmt) -> &UseMap {
        match self.slot(stmt) {
            Some(map) => map,
            None => &EMPTY,
        }
    }

    /// [`Self::before`] as a shared map, for a pass that keeps it with what it records.
    /// The result is a clone of the file's own [`Arc`], so it allocates nothing.
    #[must_use]
    pub fn shared_before(&self, stmt: &Stmt) -> Arc<UseMap> {
        match self.slot(stmt) {
            Some(map) => Arc::clone(map),
            None => Arc::clone(&EMPTY_SHARED),
        }
    }

    /// The segments of the name `stmt` declares, where `stmt` is a `namespace` line of the
    /// file these maps were built from. A global `namespace { }` block has none. The
    /// segments are split once, when the maps are built, so a pass borrows them. A line
    /// these maps do not list is split here.
    #[must_use]
    pub fn namespace_of<'a>(&'a self, stmt: &Stmt, src: &SourceFile) -> Cow<'a, [String]> {
        let StmtKind::NamespaceDecl(NamespaceDecl {
            name: Some(name), ..
        }) = &stmt.kind
        else {
            return Cow::Borrowed(&[]);
        };
        match self
            .namespaces
            .binary_search_by_key(&stmt.span.start, |(at, _)| *at)
        {
            Ok(i) => Cow::Borrowed(&self.namespaces[i].1),
            Err(_) => Cow::Owned(QName::split_segments(name_text(src, name))),
        }
    }

    fn slot(&self, stmt: &Stmt) -> Option<&Arc<UseMap>> {
        let after = self.at.partition_point(|(at, _)| *at <= stmt.span.start);
        after.checked_sub(1).and_then(|i| self.at[i].1.as_ref())
    }

    /// Walks `stmts` into these maps. Where `split`, each `namespace` line's
    /// segments are split into [`Self::namespaces`], in a list of exactly
    /// their number.
    fn walk(
        &mut self,
        stmts: &[Stmt],
        src: &SourceFile,
        imports: &mut std::slice::Iter<'_, Import>,
        split: bool,
    ) {
        let mut current: Option<Arc<UseMap>> = None;
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::NamespaceDecl(NamespaceDecl { name, body, .. }) => {
                    if let Some(name) = name.as_ref().filter(|_| split) {
                        let text = name_text(src, name);
                        let mut segments = Vec::with_capacity(text.split('\\').count());
                        segments.extend(text.split('\\').map(str::to_owned));
                        self.namespaces
                            .push((stmt.span.start, segments.into_boxed_slice()));
                    }
                    match body {
                        Some(block) => self.walk(&block.stmts, src, imports, split),
                        None => current = None,
                    }
                }
                StmtKind::UseDecl(use_decl) => {
                    let target = match imports.as_slice().first() {
                        Some(import) if import.span == use_decl.path.span => {
                            imports.next();
                            import.target.clone()
                        }
                        _ => QName::parse(name_text(src, &use_decl.path)),
                    };
                    Arc::make_mut(current.get_or_insert_with(Arc::default))
                        .insert(target.short_name().to_owned(), target);
                }
                _ => self.mark(stmt.span.start, &current),
            }
        }
    }

    /// Records `current` from `at` on, unless it is the map already in force.
    fn mark(&mut self, at: BytePos, current: &Option<Arc<UseMap>>) {
        let last = self.at.last().and_then(|(_, map)| map.as_ref());
        let same = match (last, current) {
            (None, None) => true,
            (Some(last), Some(current)) => Arc::ptr_eq(last, current),
            _ => false,
        };
        if !same {
            self.at.push((at, current.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::{Diagnostics, SourceMap};
    use nvs_syntax::parse_file;

    use super::*;

    fn maps_of(text: &str) -> (UseMaps, Vec<Stmt>) {
        let mut map = SourceMap::new();
        let file = map.add("t.nvs", text);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(file), &mut diags);
        assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");
        (UseMaps::of(&stmts, map.file(file)), stmts)
    }

    fn names(map: &UseMap) -> Vec<String> {
        let mut names: Vec<String> = map.values().map(ToString::to_string).collect();
        names.sort();
        names
    }

    #[test]
    fn a_statement_sees_the_use_lines_above_it_in_its_own_namespace() {
        let (maps, stmts) = maps_of(
            "<?nvs\nnamespace L;\nclass W {}\nuse A\\One;\nclass X {}\nuse B\\Two;\nuse C\\One;\n\
             class Y {}\n",
        );
        let at = |i: usize| names(maps.before(&stmts[i]));
        assert!(at(1).is_empty());
        assert_eq!(at(3), ["A\\One"]);
        // A second `use` of a short name replaces the first, as every pass did.
        assert_eq!(at(6), ["B\\Two", "C\\One"]);
    }

    #[test]
    fn a_namespace_lines_segments_are_split_once_and_borrowed() {
        let mut map = SourceMap::new();
        let file = map.add(
            "t.nvs",
            "<?nvs\nnamespace App\\Shop;\nclass X {}\nnamespace Blog { class Y {} }\n",
        );
        let src = map.file(file);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(src, &mut diags);
        let maps = UseMaps::of(&stmts, src);
        let first = maps.namespace_of(&stmts[0], src);
        assert!(matches!(first, Cow::Borrowed(_)));
        assert_eq!(&*first, ["App", "Shop"]);
        assert_eq!(&*maps.namespace_of(&stmts[2], src), ["Blog"]);
        // A statement that is not a `namespace` line has no segments.
        assert!(maps.namespace_of(&stmts[1], src).is_empty());
    }

    #[test]
    fn statements_with_the_same_imports_share_one_map() {
        let (maps, stmts) = maps_of("<?nvs\nuse A\\One;\nuse B\\Two;\nclass X {}\nclass Y {}\n");
        assert_eq!(maps.at.len(), 1);
        assert!(std::ptr::eq(maps.before(&stmts[2]), maps.before(&stmts[3])));
    }
}
