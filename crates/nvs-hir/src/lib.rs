//! HIR for Novis: name resolution over the `nvs-syntax` AST, the layer
//! between `nvs-syntax` and `nvs-types`.
//!
//! # Layout
//!
//! - [`qname`] — [`QName`], a fully-qualified, backslash-separated name.
//! - [`symbol`] — [`SymbolTable`]: one entry per declared
//!   class/interface/enum/type alias, keyed by its [`QName`].
//! - [`resolve`] — [`Resolver`]/[`resolve_file`]: walks a parsed file's
//!   top-level statements, tracks namespace and `use` scope PHP-style (a
//!   `namespace Name;` statement both re-namespaces and resets the imported-
//!   short-name set for the rest of the sequence it appears in), and
//!   produces a [`Module`].
//! - [`errors`] — the closed `Core\Error` exception tree, as data every
//!   later crate seeds itself from.
//! - [`interfaces`] — the closed set of global interfaces the compiler
//!   declares, with each one's type parameters, on the same
//!   seeded-from-data footing as [`errors`].
//! - [`hierarchy`] — [`HierarchyResolver`]: resolves every class/interface's
//!   `extends`/`implements` to real [`Symbol`]s, into a [`ClassGraph`];
//!   diagnoses an undeclared or wrong-kind parent — including a name under
//!   `Core` the caller's [`CoreRoster`] does not list — and a circular
//!   `extends` chain.
//!   [`implementors`] asks that graph the other way — which non-abstract
//!   classes reach one interface or class — which is `rule:programs/classes`'s membership.
//! - [`members`] — [`MemberResolver`]: resolves every `Class::member`
//!   reference (a static call, a class constant, an enum case, a static
//!   property) and every `$this->name` property access to something
//!   actually declared on that class or reached through [`ClassGraph`], into
//!   a [`MemberTable`]; diagnoses an undeclared class side, an undeclared
//!   member, or an undeclared property.
//! - [`aliases`] — [`AliasResolver`]: substitutes every `type` alias's
//!   expansion — including inside another alias's own expansion — into a
//!   fully-resolved [`AliasTable`]; diagnoses a cycle.
//! - [`requires`] — [`resolve_program`]: walks the `require` graph reachable
//!   from one entry file, merging every statically-resolvable target's
//!   declarations into one [`Module`] via the same multi-file
//!   `collect_*`-then-resolve shape every resolver above already supports;
//!   diagnoses a missing target or a require cycle. Hands back a [`Loaded`]
//!   per file, entry first, so the phases after this one do not re-parse the
//!   graph to find out what is in it. A program writing
//!   `Core\Program::classes<T>()` also gets the discovery scan here
//!   (`rule:programs/autoload`, opted into by `rule:programs/classes`):
//!   every file
//!   [`AutoloadMap::enumerate`] names is loaded, once, whether or not
//!   anything mentions it.
//! - [`lenders`] — [`Lender`]: which program lends its `autoload` map to a
//!   file it autoloads or requires, for the language server's survey and for
//!   `nvs check` on such a file.
//!
//! `nvs-hir` covers name resolution, and records no gap of its own: what a
//! module still owes is written in that module's own doc, [`requires`]
//! carrying the longest list. What this crate deliberately does not do belongs to
//! somewhere else — a member's visibility and the static type behind a
//! receiver are `nvs-types`' question, which is also [`AliasTable`]'s
//! consumer, and there is no trait-use flattening because
//! `rule:classes/no-traits` leaves the language no `trait` to flatten.

pub mod aliases;
pub mod autoload;
pub mod compared_names;
pub mod doc_targets;
pub mod errors;
pub mod hierarchy;
pub mod imports;
pub mod interfaces;
pub mod kept_walk;
pub mod lenders;
pub mod link_targets;
pub mod members;
pub mod name_set;
pub mod qname;
#[cfg(test)]
mod read_guard;
pub mod requires;
pub mod resolve;
pub mod route_path;
pub mod symbol;
pub mod use_maps;
pub mod uses;

pub use aliases::{AliasResolver, AliasSite, AliasTable, AttributeDef};
pub use autoload::{AutoloadMap, FileFeatures, Probe};
pub use doc_targets::DocTargets;
pub use hierarchy::{
    ClassGraph, ClassLinks, CoreRoster, HierarchyResolver, KeptLinks, Seen, Undeclared,
    concrete_classes, find_in_ancestors, implementors, implements_interface, relative_spelling,
    resolve_ref, resolve_ref_in, resolves_to, seed_exception_tree, undeclared_name,
    undeclared_name_at, with_resolved,
};
pub use imports::{ImportSite, candidates, import_site};
pub use kept_walk::KeptWalk;
pub use lenders::Lender;
pub use link_targets::{LinkParam, LinkRoute, LinkTarget, LinkTargets};
pub use members::{ClassMembers, MemberResolver, MemberTable};
pub use name_set::NameSet;
pub use qname::{DeclaredNames, QName};
pub use requires::{
    Asked, Loaded, Parses, Shapes, WalkShape, resolve_program, resolve_program_borrowing,
    resolve_program_kept, resolve_program_linted, walk_shape,
};
pub use resolve::{
    Import, Module, Resolver, added_enum_hidden, owned_enum, owned_enum_in_scope,
    owned_enum_in_scope_using, owned_enum_using, qname_segments, resolve_file,
    resolve_file_with_extensions,
};
pub use symbol::{ExtensionClass, ExtensionFile, Symbol, SymbolKind, SymbolTable};
pub use use_maps::{UseMap, UseMaps};
pub use uses::{FileUses, Uses};
