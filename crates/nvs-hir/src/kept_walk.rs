//! A program walk's result, kept so that an edit which moves no part of what
//! the walk read is spliced in place of a second walk.
//!
//! [`crate::resolve_program_kept`] walks a program and gives each file's
//! [`crate::WalkShape`]. [`KeptWalk`] keeps that result. When one file's text moved,
//! [`KeptWalk::splice`] decides whether a fresh walk would load the same
//! files in the same order and build the same tables. Then only that file's
//! spans differ, and the splice replaces them, table by table:
//!
//! - **The symbol table:** each declaration of the file takes its new span.
//! - **The imports:** the file's `use` lines are its imports in table order,
//!   so each takes the span of the line at the same place.
//! - **The `use` maps:** the file's maps are built again.
//! - **The loaded file:** its statements, and the span of each `require` path,
//!   in the order the walk folds them.
//! - **What the file used, and its doc targets:** the file's references are
//!   checked again against the kept member table, beside what its links
//!   looked up ([`KeptLinks`]).
//!
//! The class graph and the member table have no span, and the splice keeps
//! them after it tested that the file declares the same members and the same
//! links.
//!
//! # When it does not hold
//!
//! [`KeptWalk::splice`] returns `false`, and the caller walks the program
//! again, where:
//!
//! - the file's [`crate::WalkShape`] moved: a class name it uses, a `require` path, a
//!   foldable constant, or a call that asks for the scan;
//! - the file declares an `autoload`, which has no shape;
//! - the file declares other symbols, imports other names, or declares other
//!   members or links;
//! - the file declares a `type` alias or an `attribute`, whose expansions
//!   carry the file's spans into other tables;
//! - a link target was read from the file;
//! - the file's collection or its check reports a diagnostic, which a walk
//!   reports with its span;
//! - a doc tag of the file looks at other paths on disk.
//!
//! The caller tests what the splice cannot see: that the walk's inputs are
//! the same, that no probe, listing or `package.toml` moved, and that the
//! file's surface rows are the same. A `false` leaves the kept walk spent,
//! and the caller drops it.
//!
//! # What it costs
//!
//! The walk's result, which a compile without it builds and frees, kept per
//! program, and each file's shape: one name per class reference and one path
//! per `require`. A splice costs one parse's worth of passes over the moved
//! file: its shape, its declarations, its members, its links and its check.
//!
//! Declined: replaying the walk with its file-system answers kept, which still
//! pays the in-memory passes (about 70 ms at 16 copies) and counts an entry
//! resolve.

use std::sync::Arc;

use nvs_diagnostics::{Diagnostics, SourceFile, SourceId};
use nvs_syntax::ast::Stmt;

use crate::hierarchy::{CoreRoster, KeptLinks};
use crate::members::MemberResolver;
use crate::requires::{Loaded, Shapes, walk_shape_spans};
use crate::resolve::{Module, Resolver};
use crate::{AutoloadMap, DocTargets, Uses};

/// A program walk's result and each file's [`crate::WalkShape`], kept for
/// the next compile of the same program. The module docs say when a splice
/// holds.
#[derive(Debug)]
pub struct KeptWalk {
    /// The resolved program.
    pub module: Module,
    /// Every file the walk loaded, in its order.
    pub loaded: Vec<Loaded>,
    /// The `autoload` map the walk consulted.
    pub autoload: AutoloadMap,
    shapes: Shapes,
}

impl KeptWalk {
    /// Keeps the result of [`crate::resolve_program_kept`]. Keep only a walk
    /// that reported no diagnostic.
    #[must_use]
    pub const fn new(
        module: Module,
        loaded: Vec<Loaded>,
        autoload: AutoloadMap,
        shapes: Shapes,
    ) -> Self {
        Self {
            module,
            loaded,
            autoload,
            shapes,
        }
    }

    /// Splices `src`, whose new statements are `stmts`, into the kept walk.
    /// `stmts` must have parsed with no diagnostic. `core` and `strict_docs`
    /// are what the walk was given, and `links` is the class graph's parts the
    /// walk kept. `true` when the kept walk is now what a fresh walk gives.
    /// `false` when it does not hold, and the kept walk is then spent.
    #[must_use]
    pub fn splice(
        &mut self,
        src: &SourceFile,
        stmts: Arc<Vec<Stmt>>,
        core: CoreRoster<'_>,
        strict_docs: bool,
        links: &KeptLinks,
    ) -> bool {
        let file = src.id();
        let Some(slot) = self.loaded.iter().position(|loaded| loaded.id == file) else {
            return false;
        };
        let Some((shape, require_spans)) = walk_shape_spans(&stmts, src) else {
            return false;
        };
        if self.shapes.get(&file) != Some(&shape)
            || self.module.aliases.names_file(file)
            || self.module.link_targets.names_file(file)
            || self.loaded[slot].requires.len() != require_spans.len()
        {
            return false;
        }

        let mut diags = Diagnostics::new();
        let mut scratch = Resolver::new();
        scratch.collect_declarations(&stmts, src, &mut diags);
        let mut scratch = scratch.into_module();
        let Some(maps) = scratch.use_maps.remove(&file) else {
            return false;
        };
        if !diags.is_empty()
            || !self.same_declarations(file, &scratch)
            || !self.same_members(&stmts, src, &maps)
        {
            return false;
        }
        let Some(link_uses) = links.holds_for((&stmts, src, &maps), &self.module.symbols, core)
        else {
            return false;
        };

        let mut uses = if self.module.uses.is_on() {
            Uses::recording()
        } else {
            Uses::off()
        };
        if let Some(link_uses) = link_uses {
            uses.absorb(link_uses);
        }
        let mut targets = if self.module.doc_targets.is_on() {
            DocTargets::recording()
        } else {
            DocTargets::off()
        };
        let resolver = MemberResolver::over(
            std::mem::take(&mut self.module.members),
            core,
            std::mem::take(&mut self.module.link_targets),
        );
        resolver.check_recording(
            &stmts,
            src,
            (&self.module.symbols, &self.module.graph, &maps),
            strict_docs,
            (&mut uses, &mut targets),
            &mut diags,
        );
        (self.module.members, self.module.link_targets) = resolver.into_parts();
        if !diags.is_empty() || !self.module.doc_targets.replace_file(file, targets) {
            return false;
        }
        self.module.uses.replace(file, uses);

        for symbol in scratch.symbols.declared_in(file) {
            self.module
                .symbols
                .set_decl_span(&symbol.qname, symbol.decl_span);
        }
        let own = self
            .module
            .imports
            .iter_mut()
            .filter(|import| import.span.file == file);
        for (kept, fresh) in own.zip(&scratch.imports) {
            kept.span = fresh.span;
        }
        self.module.use_maps.insert(file, maps);
        let loaded = &mut self.loaded[slot];
        for ((span, _), fresh) in loaded.requires.iter_mut().zip(require_spans) {
            *span = fresh;
        }
        loaded.stmts = stmts;
        self.shapes.insert(file, shape);
        true
    }

    /// Whether `scratch`, the declarations of `file` collected alone,
    /// declares the same names as the kept symbol table has for `file`, of
    /// the same kinds, and imports the same names in the same order.
    fn same_declarations(&self, file: SourceId, scratch: &Module) -> bool {
        let mut kept: Vec<_> = self
            .module
            .symbols
            .declared_in(file)
            .map(|symbol| (symbol.qname.as_str(), symbol.kind))
            .collect();
        let mut fresh: Vec<_> = scratch
            .symbols
            .declared_in(file)
            .map(|symbol| (symbol.qname.as_str(), symbol.kind))
            .collect();
        kept.sort_unstable_by_key(|(name, _)| *name);
        fresh.sort_unstable_by_key(|(name, _)| *name);
        if kept != fresh {
            return false;
        }
        let mut own = self
            .module
            .imports
            .iter()
            .filter(|import| import.span.file == file);
        let mut new = scratch.imports.iter();
        loop {
            match (own.next(), new.next()) {
                (None, None) => return true,
                (Some(kept), Some(fresh)) if kept.target == fresh.target => {}
                _ => return false,
            }
        }
    }

    /// Whether the file `src`, whose statements are `stmts` and whose `use`
    /// maps are `maps`, declares the same members as the kept member table
    /// has for each of its declarations.
    fn same_members(&self, stmts: &[Stmt], src: &SourceFile, maps: &crate::UseMaps) -> bool {
        let mut fresh = MemberResolver::bare();
        fresh.collect_members_with(stmts, src, maps, Some(&self.module.symbols));
        let (fresh, _) = fresh.into_parts();
        let kept = &self.module.members;
        fresh
            .iter()
            .all(|(qname, members)| kept.get(qname) == Some(members))
            && self
                .module
                .symbols
                .declared_in(src.id())
                .all(|symbol| fresh.get(&symbol.qname) == kept.get(&symbol.qname))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use nvs_diagnostics::{Pins, SourceMap};
    use nvs_syntax::{check_declarations, parse_file};

    use super::*;
    use crate::lenders::Lent;
    use crate::{Asked, Parses, resolve_program_kept};

    /// A [`Parses`] that parses each file afresh and keeps the class graph's
    /// parts, as an editor's cache does.
    #[derive(Default)]
    struct Keeping {
        links: KeptLinks,
    }

    impl Parses for Keeping {
        fn parse(&mut self, src: &SourceFile, diags: &mut Diagnostics) -> Arc<Vec<Stmt>> {
            let stmts = parse_file(src, diags);
            check_declarations(&stmts, src, diags);
            Arc::new(stmts)
        }

        fn kept_links(&mut self) -> Option<&mut KeptLinks> {
            Some(&mut self.links)
        }
    }

    /// One walk of the program at `entry`, in a map pinned by `pins`.
    struct Walked {
        walk: KeptWalk,
        map: SourceMap,
        diags: Diagnostics,
    }

    fn walk(entry: &Path, pins: Pins, keeping: &mut Keeping) -> Walked {
        let mut map = SourceMap::pinned(pins);
        let id = map.load(entry).expect("load the entry");
        let mut diags = Diagnostics::new();
        let stmts = parse_file(map.file(id), &mut diags);
        let (module, loaded, autoload, shapes) = resolve_program_kept(
            id,
            stmts,
            &mut map,
            CoreRoster::Trusted,
            &mut diags,
            Asked::default(),
            &[],
            &Lent::default(),
            &[],
            Some(keeping),
        );
        Walked {
            walk: KeptWalk::new(module, loaded, autoload, shapes),
            map,
            diags,
        }
    }

    const MAIN: &str = "<?nvs\nnamespace Shop;\nrequire 'Cart.nvs';\nrequire 'Price.nvs';\n\nuse Shop\\Cart;\n\nCart::total();\n";

    const PRICE: &str = "<?nvs\nnamespace Shop;\n\n/// A price.\nclass Price {\n    /// One price.\n    public static function of(int $n): int {\n        return $n;\n    }\n}\n";

    const BASE: &str = "<?nvs\nnamespace Shop;\n\nrequire 'Price.nvs';\n\nuse Shop\\Price;\n\nabstract class Base {\n    public const string NAME = 'base';\n}\n";

    /// The cart file, with `body` as the body of `total`.
    fn cart(body: &str) -> String {
        format!(
            "<?nvs\nnamespace Shop;\n\nrequire 'Base.nvs';\n\nuse Shop\\Price;\n\n/// The cart.\nclass Cart extends Base {{\n    /// The total.\n    public static function total(): int {{\n{body}\n    }}\n}}\n"
        )
    }

    /// Writes the program with `cart_text` as `Cart.nvs`, walks it, writes
    /// `edited` and walks it again in a map pinned the same way, then splices
    /// the edited file into the first walk. Gives whether the splice held, the
    /// spliced walk and the fresh walk.
    fn splice_and_walk(name: &str, cart_text: &str, edited: &str) -> (bool, KeptWalk, Walked) {
        let dir = nvs_repo::scratch(&format!("hir-kept-walk-{name}"));
        for (file, text) in [
            ("main.nvs", MAIN),
            ("Price.nvs", PRICE),
            ("Base.nvs", BASE),
            ("Cart.nvs", cart_text),
        ] {
            fs::write(dir.join(file), text).expect("write a fixture");
        }
        let entry = dir.join("main.nvs");
        let mut keeping = Keeping::default();
        let mut first = walk(&entry, Pins::default(), &mut keeping);
        assert!(first.diags.is_empty(), "{:?}", first.diags);
        fs::write(dir.join("Cart.nvs"), edited).expect("write the edit");
        let pins = first.map.take_pins();
        // A walk of its own, so the splice reads the parts the first walk kept.
        let fresh = walk(&entry, pins, &mut Keeping::default());
        let cart_id = fresh
            .map
            .files()
            .find(|file| file.name().ends_with("Cart.nvs"))
            .expect("the cart is loaded")
            .id();
        let src = fresh.map.file(cart_id);
        let mut diags = Diagnostics::new();
        let stmts = parse_file(src, &mut diags);
        check_declarations(&stmts, src, &mut diags);
        assert!(diags.is_empty(), "{diags:?}");
        let held = first.walk.splice(
            src,
            Arc::new(stmts),
            CoreRoster::Trusted,
            false,
            &keeping.links,
        );
        (held, first.walk, fresh)
    }

    /// Asserts that `spliced` is `fresh` in every table the splice writes,
    /// spans included.
    fn assert_same(spliced: &KeptWalk, fresh: &KeptWalk) {
        let symbols = |walk: &KeptWalk| {
            let mut all: Vec<_> = walk
                .module
                .symbols
                .iter()
                .map(|symbol| (symbol.qname.to_string(), symbol.kind, symbol.decl_span))
                .collect();
            all.sort_by(|a, b| a.0.cmp(&b.0));
            all
        };
        assert_eq!(symbols(spliced), symbols(fresh));
        let imports = |walk: &KeptWalk| {
            walk.module
                .imports
                .iter()
                .map(|import| (import.target.to_string(), import.span, import.resolved))
                .collect::<Vec<_>>()
        };
        assert_eq!(imports(spliced), imports(fresh));
        assert_eq!(spliced.module.use_maps, fresh.module.use_maps);
        assert_eq!(spliced.module.members, fresh.module.members);
        assert_eq!(spliced.module.uses, fresh.module.uses);
        assert_eq!(spliced.module.doc_targets, fresh.module.doc_targets);
        let loaded = |walk: &KeptWalk| {
            walk.loaded
                .iter()
                .map(|loaded| (loaded.id, loaded.requires.clone(), loaded.stmts.len()))
                .collect::<Vec<_>>()
        };
        assert_eq!(loaded(spliced), loaded(fresh));
        assert_eq!(spliced.shapes, fresh.shapes);
    }

    #[test]
    fn a_spliced_edit_gives_what_a_fresh_walk_gives() {
        let before = cart("        return Price::of(1);");
        for (name, edited) in [
            ("body", cart("        return Price::of(2) + 3;")),
            (
                "comment",
                cart("        // two lines more\n        // and one\n        return Price::of(1);"),
            ),
            (
                "lines-above",
                format!("\n\n{}", cart("        return Price::of(1);")),
            ),
            (
                "member-ref",
                cart("        return Price::of(self::NAME == 'base' ? 1 : 2);"),
            ),
        ] {
            let (held, spliced, fresh) = splice_and_walk(name, &before, &edited);
            assert!(fresh.diags.is_empty(), "{name}: {:?}", fresh.diags);
            assert!(held, "{name}: the splice does not hold");
            assert_same(&spliced, &fresh.walk);
        }
    }

    #[test]
    fn an_edit_that_moves_what_the_walk_read_does_not_splice() {
        let before = cart("        return Price::of(1);");
        for (name, edited) in [
            ("new-class", cart("        return Tax::of(1);")),
            (
                "new-member",
                cart(
                    "        return 1;\n    }\n    /// More.\n    public static function more(): int {\n        return 2;",
                ),
            ),
            (
                "parent",
                cart("        return 1;").replace("extends Base", ""),
            ),
            (
                "alias",
                cart("        return 1;")
                    .replace("/// The cart.", "type Money = int;\n\n/// The cart."),
            ),
            ("unknown-member", cart("        return Price::missing();")),
            (
                "require",
                cart("        return 1;").replace(
                    "require 'Base.nvs';",
                    "require 'Base.nvs';\nrequire 'Price.nvs';",
                ),
            ),
        ] {
            let (held, _, _) = splice_and_walk(&format!("no-{name}"), &before, &edited);
            assert!(!held, "{name}: the splice holds");
        }
    }
}
