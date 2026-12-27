//! Entry point: walks a resolved [`Module`]'s classes and methods, type-
//! checking each method body against `rule:types/declaration`, `rule:types/conversion`, `rule:types/grammar` and `rule:types/arithmetic` (see the crate docs for
//! the exact scope of this slice), plus the file's own top-level statements
//! as one synthesized frame ([`ScriptFrame`]) — `rule:statements/storage-that-outlives-a-call`'s "the script
//! body is a function, so its variables are locals". That frame is threaded
//! across `namespace { ... }` blocks, since a namespace scopes names rather
//! than storage, and it is entirely separate from every method's own frame:
//! a file-scope local is unreachable from a function, exactly as that rule's
//! storage-class table says.
//!
//! Mirrors [`nvs_hir::members`]'s own walk shape: [`check_stmts`] tracks
//! namespace/`use` scope the same way (there is no enclosing-class scope to
//! track at this level — a fresh [`Ctx`] naming the class is built right at
//! each declaration site instead), recursing into each class/interface's
//! methods via [`check_members`]. A method with no body (abstract, or an
//! interface signature) has nothing to check. [`check_method`] seeds a fresh
//! [`crate::locals::LocalScope`] from the method's own lowered parameters
//! (already definitely assigned), lowers its return type once, and hands the
//! body to [`crate::locals::check_block`]. Right after a `ClassDecl`'s
//! members are checked this way, [`crate::ctor_init::check_class_init`] runs
//! its own, separate constructor-only pass over the same declaration for
//! `rule:classes/definite-property-initialization`, and [`crate::lateinit::check_class_lateinit_reads`] runs
//! `rule:classes/lateinit-read-before-write`'s sibling pass over every one of that declaration's *other*
//! methods too — interfaces/enums never get either call, since only a class
//! is ever instantiated through a constructor.
//!
//! **A declaration inside a method body is refused rather than checked here.**
//! [`check_stmts`] finds a top-level `class`/`interface`/`enum` and one nested
//! in a `namespace { ... }` block, and nothing else. One written inside a body
//! reaches [`crate::locals`]'s walk instead, where arriving is proof of nesting
//! and its `nested_declaration` reports `E0233` on the spot — so there is
//! nothing under a body left for this pass to descend into.

use nvs_diagnostics::{BytePos, Diagnostic, Diagnostics, Span, code};
use nvs_hir::{Module, QName};
use nvs_syntax::ast::{
    Block, CallArgs, ClassMember, ClassMemberKind, Expr, ExprKind, MemberName, MethodMember,
    Modifier, NamespaceDecl, NewTarget, Stmt, StmtKind,
};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctor_init::check_class_init;
use crate::expr::class_of_ctx;
use crate::expr_table::{ExprTypeTable, LocalBinding};
use crate::lateinit::check_class_lateinit_reads;
use crate::locals::{Live, LocalScope, check_block, check_stmt};
use crate::lower::lower_optional_type;
use crate::returns::{block_always_exits, closing_brace};
use crate::signatures::build_signatures;
use crate::ty::{Ty, TypeInterner};
use crate::{Ctx, Env, TypeId, span_text, strip_sigil};

/// Type-checks every method body reachable from `files`, using the already
/// name-resolved `module` for symbol/alias lookups. `interner` accumulates
/// every type this run interns; `exprs` accumulates every call's/`new`'s
/// resolved target this run records — see [`crate::expr_table`]'s own module
/// docs; a caller with no use for it (only `nvs-ir` reads it back) still
/// passes one and may simply drop it afterward.
///
/// `files` is the whole `require`/`autoload` graph — `nvs_hir::resolve_program`'s
/// second return value, in entry-first load order, mapped to
/// [`crate::ProgramFile`] — and `module` must be the one that walk resolved
/// over the same set. Every table below is built across all of it before any
/// body is checked, because a class declared in one file is referenced from
/// another; only the per-file phases below are actually per file.
///
/// **Each file gets its own [`ScriptFrame`].** `rule:statements/storage-that-outlives-a-call` makes a file's
/// top-level statements a function body, and a file is where that body ends:
/// `$x` at the top of the entry file and `$x` at the top of a `require`d one
/// are two locals of two frames, so neither the declare-once rule nor
/// definite assignment reaches across the boundary.
///
/// Hands the [`crate::EnumTable`] it built back rather than dropping it, for
/// the same reason `nvs_hir::resolve_program` hands its autoload map back:
/// `nvs-ir` needs each case's constant value to lower `rule:types/enum-case-type`'s
/// enum-case membership test, and [`crate::enums::build_enum_table`] reports
/// `rule:enums/declaration`'s and `rule:enums/one-backing-type`'s declaration
/// errors, so a caller that rebuilt the table for itself would report every one
/// of them twice. A caller with no use for it drops it, exactly as it may drop
/// `exprs`.
pub fn check_program(
    files: &[crate::ProgramFile<'_>],
    module: &Module,
    interner: &mut TypeInterner,
    exprs: &mut ExprTypeTable,
    diags: &mut Diagnostics,
) -> crate::EnumTable {
    check_program_granted(files, module, None, interner, exprs, diags)
}

/// [`check_program`] with the deployment's `[capabilities]` block in front of
/// it — `rule:security/capability-question-is-grant-and-scope`
/// 's grants, as the machine that is compiling reads them.
///
/// **`None` is "no configuration was read", and it is not an empty grant
/// set.** A capability check made against an absent configuration would refuse
/// every program compiled outside a project root, which is the opposite of
/// what deny-by-default means here: the door is
/// `nvs_runtime::capability::require`, and this pass only ever moves one of
/// that door's refusals earlier (`rule:expressions/preparation-preserves-behaviour`). Every fixture in the tree checks with `None` for that reason, and
/// says nothing about capabilities at all.
///
/// A second entry point rather than another parameter on the first: hardly any
/// call site in the whole workspace has a `Capabilities` to pass, and threading
/// an argument every other harness would spell `None` prices the seam to the
/// callers that do not use it.
pub fn check_program_granted(
    files: &[crate::ProgramFile<'_>],
    module: &Module,
    grants: Option<&nvs_config::tree::Capabilities>,
    interner: &mut TypeInterner,
    exprs: &mut ExprTypeTable,
    diags: &mut Diagnostics,
) -> crate::EnumTable {
    check_program_loaded(
        files,
        module,
        grants,
        nvs_config::regex::Backtracking::Allow,
        &nvs_config::grants::EMPTY,
        None,
        &[],
        interner,
        exprs,
        diags,
    )
}

/// [`check_program_granted`] with the manifests of the loaded extension set,
/// whose classes [`crate::ext_lib`] seeds into the signature table
/// (`rule:packaging/extension-calls-are-statically-typed`).
///
/// `module` must have been resolved with the same set's
/// [`crate::ext_lib::hir_classes`] declared, so a reference to an extension
/// class resolves before this pass types it.
///
/// `namespace_grants` is the application's `[grants]` table, and every `Core`
/// call site is held to the line of its enclosing namespace
/// (`rule:security/authority-is-the-enclosing-namespace`) by the grant pass,
/// which runs after the fold on every file ([`crate::capability::judge`]). A
/// file's own output names no grant. The table is a parameter
/// rather than a fourth entry point, so a caller that checks a whole program
/// names the table it read, or the empty one. `packages` places each file in
/// its package, so a capability its package lists as `optional` compiles to a
/// guard; `None` places no file.
///
/// `backtracking` is `[regex] backtracking` from the configuration `grants` came from, and
/// [`Allow`](nvs_config::regex::Backtracking::Allow) where none was read. It decides whether a
/// pattern literal that needs the backtracking engine is silent, a warning or an error
/// (`rule:core-classes/regex-compile-time-tiering`).
#[expect(
    clippy::too_many_arguments,
    reason = "each input is a separate table the caller read, and a struct of them \
              would be built at each caller only to be taken apart here"
)]
pub fn check_program_loaded(
    files: &[crate::ProgramFile<'_>],
    module: &Module,
    grants: Option<&nvs_config::tree::Capabilities>,
    backtracking: nvs_config::regex::Backtracking,
    namespace_grants: &nvs_config::grants::Grants,
    packages: Option<&crate::package::Packages>,
    extensions: &[std::sync::Arc<nvs_ext::manifest::Manifest>],
    interner: &mut TypeInterner,
    exprs: &mut ExprTypeTable,
    diags: &mut Diagnostics,
) -> crate::EnumTable {
    let inputs = Inputs {
        files,
        module,
        grants,
        backtracking,
        namespace_grants,
        packages,
        extensions,
    };
    check_files(&inputs, None, interner, exprs, diags, None)
}

/// [`check_program_loaded`] that walks the bodies of the files in `bodies`
/// alone, and folds the cached [`crate::FileOutput`] of every other file.
///
/// Signatures and the whole-program tables are built from every file, and
/// every pass after the walk runs over the folded result. So the diagnostics
/// and the table are the ones a whole check gives, where each cached output
/// is still valid. The caller decides that: [`crate::partial`] lists the
/// inputs a cached output depends on. A file outside `bodies` is walked too
/// where `cache` has no output for it, or where the count of anonymous
/// functions before it moved.
///
/// A file in `absent` is never walked. Its cached output is folded where a
/// file outside `bodies` would take it, and otherwise the file is left out of
/// the fold: its expressions, diagnostics and rows are missing from the
/// result. It still counts the anonymous functions its last cached output
/// counted, so the files after it start where a whole check starts them. The
/// language server puts here the files another analysis checks.
///
/// Every file walked is stored in `cache`, before any pass after the walk
/// runs. `cache` keeps the output of a file that is not in `files`, and the
/// caller removes it.
///
/// `interner` must be the one every cached output was checked with, because
/// an output names its types by id.
///
/// The passes after the walk are paid on every call, walked bodies or not.
/// On a 40-class library and one entry, 41 files in a release build, they
/// took about 45 µs, against about 0.7 ms for the walk of every file. A call
/// that walks one file's bodies took about 0.2 ms for the walk and the fold,
/// most of it the copy of the 40 cached outputs.
///
/// `sink` is given each record the cache encodes as a file's walk ends
/// ([`crate::CheckCache::set_keep_records`]), so the caller writes it before
/// the next file is walked. `None` keeps each record in the cache.
#[expect(
    clippy::too_many_arguments,
    reason = "check_program_loaded's inputs, the two that choose what is walked, and the sink"
)]
pub fn check_program_partial(
    files: &[crate::ProgramFile<'_>],
    module: &Module,
    grants: Option<&nvs_config::tree::Capabilities>,
    backtracking: nvs_config::regex::Backtracking,
    namespace_grants: &nvs_config::grants::Grants,
    packages: Option<&crate::package::Packages>,
    extensions: &[std::sync::Arc<nvs_ext::manifest::Manifest>],
    bodies: &FxHashSet<nvs_diagnostics::SourceId>,
    absent: &FxHashSet<nvs_diagnostics::SourceId>,
    cache: &mut crate::CheckCache,
    interner: &mut TypeInterner,
    exprs: &mut ExprTypeTable,
    diags: &mut Diagnostics,
    sink: Option<crate::partial::RecordSink<'_>>,
) -> crate::EnumTable {
    let inputs = Inputs {
        files,
        module,
        grants,
        backtracking,
        namespace_grants,
        packages,
        extensions,
    };
    check_files(
        &inputs,
        Some((bodies, absent, cache)),
        interner,
        exprs,
        diags,
        sink,
    )
}

/// The inputs [`check_program_loaded`] and [`check_program_partial`] share,
/// gathered once so [`check_files`] takes them as one argument.
struct Inputs<'i, 'f> {
    files: &'i [crate::ProgramFile<'f>],
    module: &'i Module,
    grants: Option<&'i nvs_config::tree::Capabilities>,
    backtracking: nvs_config::regex::Backtracking,
    namespace_grants: &'i nvs_config::grants::Grants,
    packages: Option<&'i crate::package::Packages>,
    extensions: &'i [std::sync::Arc<nvs_ext::manifest::Manifest>],
}

/// The one body of [`check_program_loaded`] and [`check_program_partial`].
/// `partial` is `None` for a whole check, which walks every file and stores
/// nothing.
fn check_files(
    inputs: &Inputs<'_, '_>,
    mut partial: Option<(
        &FxHashSet<nvs_diagnostics::SourceId>,
        &FxHashSet<nvs_diagnostics::SourceId>,
        &mut crate::CheckCache,
    )>,
    interner: &mut TypeInterner,
    exprs: &mut ExprTypeTable,
    diags: &mut Diagnostics,
    mut sink: Option<&mut crate::partial::RecordFn<'_>>,
) -> crate::EnumTable {
    let Inputs {
        files,
        module,
        grants,
        backtracking,
        namespace_grants,
        packages,
        extensions,
    } = *inputs;
    let tables_part = nvs_diagnostics::times::part(nvs_diagnostics::times::Part::Tables);
    // `rule:enums/one-backing-type`'s backing types first: interning an enum-typed annotation
    // needs one, and `build_signatures` interns every declared annotation in
    // the program. See `crate::enums`.
    let enums = crate::enums::build_enum_table(files, module, extensions, diags);
    // `rule:types/constant-in-type-position`'s fold, on the same terms and for the same reason as the
    // enum table one line above: `build_signatures` interns every declared
    // annotation, and one of them may be a `Foo::CONST` type.
    let consts = crate::consts::build_const_table(files, module);
    drop(tables_part);
    let signatures_part = nvs_diagnostics::times::part(nvs_diagnostics::times::Part::Signatures);
    // A partial check folds each file's part of the signatures, which the
    // cache keeps (`crate::partial`), and a whole check builds them in one
    // pass and keeps nothing.
    let (signatures, foldable) = match partial.as_mut() {
        Some((_, _, cache)) => crate::partial::fold_signatures(
            files, module, &enums, &consts, extensions, cache, interner, diags,
        ),
        None => (
            std::sync::Arc::new(build_signatures(
                files, module, &enums, &consts, extensions, false, interner, diags,
            )),
            false,
        ),
    };
    drop(signatures_part);
    let tables_part = nvs_diagnostics::times::part(nvs_diagnostics::times::Part::Tables);
    // `rule:packaging/a-restriction-limits-where-a-declaration-is-used`'s index, built once the
    // signatures are known, since an entry's target is checked against them. `None` when the
    // program has no `[[restrict]]` entry, and then no body checks a restriction.
    // The project's directory, which the cache key carries, or the entry's directory for tables
    // that were not read from a directory.
    let home = namespace_grants.restrictions().home().or_else(|| {
        files
            .first()
            .and_then(|file| file.src.path())
            .and_then(std::path::Path::parent)
    });
    let restricted = crate::restrict::build(
        namespace_grants.restrictions(),
        home,
        &signatures,
        &module.graph,
        diags,
    );
    // `rule:attributes/a-retrieval-matches-the-declaration-it-names`'s retrieval reads this. Built whole, ahead of the walk, for
    // `build_const_table`'s reason: a retrieval may be written above the
    // declaration it asks about, so a table filled as the walk descends would
    // answer differently depending on source order.
    let attributes = crate::retrieval::build_attribute_table(files, module);
    let deprecations = crate::deprecated::build_table(files, module);
    let test_code = crate::test_code::build_table(files, module);
    crate::test_code::check_hierarchy(files, module, &test_code, &signatures, &module.graph, diags);
    crate::test_code::refuse_signatures(files, module, &test_code, diags);
    drop(tables_part);
    // `rule:routing/table-is-opt-in`'s rows accumulate across the files rather
    // than per file: `crate::routes::check_table` reports collisions between
    // declarations, and the table's scan is what brings two files' routes into
    // one program.
    let mut routes = crate::routes::RouteTable::default();
    // `rule:tooling/commands-are-compiled`'s rows, accumulated for exactly that
    // reason: a duplicate command name is a collision between two declarations,
    // and the command table's scan is the same one that brings two files'
    // routes into one program.
    let mut commands = crate::commands::CommandTable::default();
    // `rule:routing/link-target-and-params-are-checked`'s links accumulate
    // beside the rows and are resolved after the loop, never inside it: a
    // `Core\Router::url` in the entry file routinely names a route the scan
    // finds in a later one. See `crate::links`.
    let mut links = Vec::new();
    // `rule:core-classes/derive-property-list`'s field-type question, accumulated for the same reason and
    // resolved in the same place — see `crate::derive::resolve_field_types`.
    let mut codec_sites = Vec::new();
    // `rule:core-classes/db-column-types`'s question about a `queryAs<T>`'s class, accumulated for the
    // same reason and resolved in the same place — see
    // `crate::derive::check_row_sites`.
    let mut row_sites = Vec::new();
    // `rule:core-classes/derive-property-list`'s skipped field asked of the class a
    // document decoder wrote, accumulated for the same reason — see
    // `crate::derive::check_json_sites`.
    let mut json_sites = Vec::new();
    // `rule:security/derived-codec-qualifiers`'s question about the class a
    // `jsonAs<T>` wrote, accumulated for the same reason — see
    // `crate::derive::check_decode_sites`.
    let mut decode_sites = Vec::new();
    // The encode half of the same question: a call that writes a class whose
    // decoder fills a `secret` property. See `crate::derive::check_encode_sites`.
    let mut encode_sites = Vec::new();
    // The stamps of each file's rows of the route and command tables, in
    // file order, which decide whether their kept passes run again
    // (`crate::partial::Tables`). Empty for a whole check.
    let mut keys = TableKeys::default();
    // The files left out of the fold, whose rows the table is missing. Empty
    // for a whole check.
    let mut left_out = FxHashSet::default();
    let shared = Shared {
        module,
        signatures: &signatures,
        enums: &enums,
        consts: &consts,
        attributes: &attributes,
        deprecations: &deprecations,
        test_code: &test_code,
        packages,
        restricted: restricted.as_ref(),
        files,
    };
    // Each `[[restrict]]` entry's `replace`, compiled where it is written, in a copy of its
    // `package.toml` and an expression table nothing keeps.
    if let Some(index) = &restricted {
        for job in index.replacements(&signatures, &module.graph, diags) {
            let mut output = crate::FileOutput::empty(exprs.part());
            let mut scratch = Diagnostics::new();
            let mut env = file_env(&job.copy, &[], &shared, &mut output, interner, &mut scratch);
            crate::restrict::check_replacement(&job, &mut env);
            crate::capability::judge(
                &output.cap_sites,
                namespace_grants,
                packages,
                &mut output.exprs,
                &mut scratch,
            );
            crate::intrinsics::judge_operator(
                &output.operator_sites,
                grants,
                backtracking,
                &mut scratch,
            );
            diags.extend(scratch.take());
        }
    }
    if let Some((_, _, cache)) = partial.as_mut() {
        cache.left_out = 0;
    }
    // Each file's `secret` text in a constant or a default, which a walked file's concealed
    // spans include (`crate::redaction::secret_literals_of_file`).
    let mut declared_secrets: FxHashMap<nvs_diagnostics::SourceId, Vec<Span>> =
        FxHashMap::default();
    for span in signatures.secret_text() {
        declared_secrets.entry(span.file).or_default().push(*span);
    }
    // Every file's id in the program's order, which a kept record names where its file's output
    // names another file. Made at the first walked file of a partial check.
    let mut program_ids: Vec<nvs_diagnostics::SourceId> = Vec::new();
    let files_part = nvs_diagnostics::times::part(nvs_diagnostics::times::Part::Files);
    for file in files {
        let id = file.src.id();
        // A file outside the body set takes its cached output. Its anonymous functions are
        // numbered within the file, so the output holds in any load order.
        let cached = match partial.as_mut() {
            Some((bodies, _, cache)) if !bodies.contains(&id) => {
                let _copy = nvs_diagnostics::times::part(nvs_diagnostics::times::Part::Copy);
                cache.current(id, interner)
            }
            _ => None,
        };
        // The expression facts of a walked file whose cache keeps its record instead.
        let mut facts = None;
        let output = match cached {
            Some(output) => output,
            None if partial
                .as_ref()
                .is_some_and(|(_, absent, _)| absent.contains(&id)) =>
            {
                // Left out of the fold.
                if let Some((_, _, cache)) = partial.as_mut() {
                    cache.left_out += 1;
                }
                left_out.insert(id);
                continue;
            }
            None => {
                let mut output = crate::FileOutput::empty(exprs.part());
                if partial.is_some() {
                    output.uses = nvs_hir::Uses::recording_in_spare();
                    if let Some(declared) = signatures.uses.get(&id) {
                        output.uses.absorb_from(declared);
                    }
                    // What `nvs_hir` found resolving the file's links,
                    // member references and doc tags.
                    if let Some(resolved) = module.uses.get(id) {
                        output.uses.absorb_from(resolved);
                    }
                }
                let mut file_diags = Diagnostics::new();
                if output.uses.is_on() {
                    use nvs_hir::uses::{Table, address};
                    signatures.record_lookups(
                        &[
                            (Table::Enums, address(&enums)),
                            (Table::TestCode, address(&test_code)),
                            (Table::Deprecations, address(&deprecations)),
                            (Table::Attributes, address(&attributes)),
                        ],
                        module,
                    );
                }
                walk_file(file, &shared, &mut output, interner, &mut file_diags);
                if let Some(lookups) = signatures.take_lookups() {
                    output.uses.absorb(lookups);
                    crate::derive::record_codec_uses(
                        &mut output,
                        &signatures,
                        &module.graph,
                        interner,
                    );
                }
                if output.uses.is_on() {
                    let sites = output.codec_sites.iter().map(|site| site.written_in());
                    record_positions_read(
                        &file_diags,
                        sites,
                        id,
                        &module.symbols,
                        &mut output.uses,
                    );
                    output.uses.settle();
                }
                output.diags = file_diags.take();
                crate::links::take_calls(&mut output.links, &output.exprs);
                let mut noted = output.exprs.take_concealed();
                noted.extend(declared_secrets.remove(&id).unwrap_or_default());
                let concealed = crate::redaction::secret_literals_of_file(
                    file.src,
                    file.stmts,
                    &output.exprs,
                    noted,
                    interner,
                );
                output.exprs.record_concealed(concealed);
                // The cache keeps the walked output, and the program takes a clone of it, as
                // it does from a cached output. A walk leaves spare room in its lists and a
                // clone has none, so the program's table has the same bytes whichever way
                // the file came, and a kept analysis does not depend on when a file was
                // walked again. A cache that keeps the file's record keeps the output
                // without its facts, and the program takes the facts themselves. A record
                // written to a sink leaves the cache only the output's counts, stamps and
                // reads, and the program takes the walked output itself, with no copy.
                match partial.as_mut() {
                    Some((_, _, cache)) => {
                        cache.walked += 1;
                        cache.stamp(id, &mut output);
                        if program_ids.is_empty() {
                            program_ids = files.iter().map(|file| file.src.id()).collect();
                        }
                        let (program, walked_facts) = cache.keep_walked(
                            id,
                            output,
                            &program_ids,
                            interner,
                            sink.as_deref_mut(),
                        );
                        facts = walked_facts;
                        program
                    }
                    None => output,
                }
            }
        };
        if partial.is_some() {
            keys.routes.push((id, output.stamps.routes));
            keys.commands.push((id, output.stamps.commands));
        }
        if facts.as_ref().unwrap_or(&output.exprs).has_own_facts() {
            nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Merged);
        }
        match facts {
            Some(facts) => {
                exprs.absorb_rows(output.exprs);
                exprs.absorb_facts(facts);
            }
            None => exprs.absorb(output.exprs),
        }
        diags.extend(output.diags);
        // The grant pass, on every file, a file whose output came from its record included.
        crate::capability::judge(&output.cap_sites, namespace_grants, packages, exprs, diags);
        // The operator pass, on the same files: the hosts, the queue names and the
        // backtracking patterns, under the configuration this check was handed.
        crate::intrinsics::judge_operator(&output.operator_sites, grants, backtracking, diags);
        routes.absorb(output.routes);
        commands.absorb(output.commands);
        links.extend(output.links);
        codec_sites.extend(output.codec_sites);
        row_sites.extend(output.row_sites);
        json_sites.extend(output.json_sites);
        decode_sites.extend(output.decode_sites);
        encode_sites.extend(output.encode_sites);
    }
    drop(files_part);
    // `rule:routing/link-target-and-params-are-checked`: a link may name a route of a file left
    // out of the fold, so the rows of each such file a link names are built from its
    // declarations. No body is walked. The links alone read them (`crate::links::Rows`), so a
    // left-out file that no link names has none built.
    let mut declared = crate::routes::RouteTable::default();
    let linked: FxHashSet<nvs_diagnostics::SourceId> = links
        .iter()
        .filter_map(|site| module.symbols.get(&QName::parse(site.handler_class()?)))
        .map(|symbol| symbol.decl_span.file)
        .collect();
    for file in files {
        if linked.contains(&file.src.id()) && left_out.contains(&file.src.id()) {
            declared.absorb(declared_routes(file, &shared, exprs, interner));
        }
    }
    after_walk(
        module,
        &signatures,
        routes,
        commands,
        partial
            .as_mut()
            .map(|(_, _, cache)| (&mut cache.tables, &mut cache.links, keys)),
        &links,
        &declared,
        &left_out,
        &Sites {
            codec: &codec_sites,
            row: &row_sites,
            json: &json_sites,
            decode: &decode_sites,
            encode: &encode_sites,
        },
        interner,
        exprs,
        diags,
    );
    // `rule:programs/classes`' `create()` calls, joined with the queries their
    // rows come from, which may be in another file.
    crate::program::check_creates(exprs, diags);
    // A class in a folder with `links` and no `code` is undeclared to this pass too,
    // so `new` and a type annotation report it as `E0303`. Name hir's reason.
    module.link_targets.mark_links_only(diags);
    if let Some((_, _, cache)) = partial
        && foldable
    {
        crate::partial::keep_fold(cache, files, module, extensions, signatures);
    }
    exprs.trim();
    enums
}

/// Drops the command, route and moved rows a class added after `before`, the
/// lengths of the tables before it, when its file's folder does not have
/// `commands` or `routes` (`rule:programs/autoload`). The checks of each
/// declaration have already run, so a mistake in a class is reported however
/// its folder is used. A class that added no row pays no lookup.
fn keep_rows_of_features(before: (usize, (usize, usize)), env: &mut Env<'_>) {
    let (commands, routes) = before;
    if env.commands.rows().len() == commands && env.routes.counts() == routes {
        return;
    }
    let features = file_features(env);
    if !features.has(nvs_hir::autoload::Feature::Commands) {
        env.commands.truncate(commands);
    }
    if !features.has(nvs_hir::autoload::Feature::Routes) {
        env.routes.truncate(routes);
    }
}

/// The features of the file `env` checks, every feature where the pass reads
/// no autoload map.
pub(crate) fn file_features(env: &Env<'_>) -> nvs_hir::autoload::Features {
    env.features
        .map_or_else(nvs_hir::autoload::Features::every, |features| {
            features.of(env.src.id())
        })
}

/// The whole-program tables every file's walk reads, built once before the
/// walk.
struct Shared<'s, 'f> {
    module: &'s Module,
    signatures: &'s crate::SignatureTable,
    enums: &'s crate::EnumTable,
    consts: &'s crate::consts::ConstTable,
    attributes: &'s crate::retrieval::AttributeTable<'s>,
    deprecations: &'s crate::deprecated::Deprecations,
    test_code: &'s crate::test_code::TestCode,
    packages: Option<&'s crate::package::Packages>,
    restricted: Option<&'s crate::restrict::Restricted<'s>>,
    files: &'s [crate::ProgramFile<'f>],
}

/// The stamps of each file's rows of the kept tables, in file order.
#[derive(Default)]
struct TableKeys {
    routes: Vec<(nvs_diagnostics::SourceId, u64)>,
    commands: Vec<(nvs_diagnostics::SourceId, u64)>,
}

/// The call sites the walk collected for the passes after it.
struct Sites<'s> {
    codec: &'s [crate::derive::CodecFieldSite],
    row: &'s [crate::derive::RowSite],
    json: &'s [crate::derive::JsonSite],
    decode: &'s [crate::derive::DecodeSite],
    encode: &'s [crate::derive::EncodeSite],
}

/// Records a read of the whole text of each other file that the output of the
/// file `id` keeps a position in ([`nvs_hir::Uses::text_of`]): by a label or a
/// fix of a diagnostic, or by one of `sites`, the file of each codec site. The
/// site of an inherited property is in its parent's file, and a pass after the
/// walk reports it there ([`crate::derive::resolve_field_types`]).
///
/// The output keeps that position, and no row has one. So an edit of the
/// other file that moves only whitespace moves no row the file read, and
/// would leave the stored output naming the old position. This read moves
/// with any edit of that file, and the file is checked again. Every check
/// that points into another file is covered here, so no check has to record
/// it. A file that declares nothing has no position a check reads, so it has
/// no name and records nothing.
///
/// **Cost:** one pass over the diagnostics' labels and fixes, and over the
/// codec sites, per walked file.
/// Each other file named costs one pass over the symbol table. A walk with no
/// such position records nothing.
fn record_positions_read(
    diags: &Diagnostics,
    sites: impl Iterator<Item = nvs_diagnostics::SourceId>,
    id: nvs_diagnostics::SourceId,
    symbols: &nvs_hir::SymbolTable,
    uses: &mut nvs_hir::Uses,
) {
    let mut named: Vec<nvs_diagnostics::SourceId> = Vec::new();
    let pointed = diags.iter().flat_map(|diag| {
        let spans = diag.labels.iter().map(|label| label.span);
        let fixes = diag.suggestions.iter().map(|fix| fix.span);
        spans.chain(fixes).map(|span| span.file)
    });
    for file in pointed.chain(sites) {
        if file != id && !named.contains(&file) {
            named.push(file);
        }
    }
    for file in named {
        if let Some(owner) = symbols.named_in(file) {
            uses.text_of(owner);
        }
    }
}

/// Walks one file's bodies into `output` and `diags`.
fn walk_file(
    file: &crate::ProgramFile<'_>,
    shared: &Shared<'_, '_>,
    output: &mut crate::FileOutput,
    interner: &mut TypeInterner,
    diags: &mut Diagnostics,
) {
    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Walked);
    let mut env = file_env(file.src, file.stmts, shared, output, interner, diags);
    let mut frame = ScriptFrame {
        scope: LocalScope::new(),
        live: Live::default(),
        // `rule:statements/a-require-expression-is-mixed`: `require`'s value is what a `return`-ing target
        // file hands back, typed `mixed` at the boundary — so the
        // synthesized frame's return type is `mixed`, not `void`.
        return_ty: env.interner.mixed(),
    };
    let uses = shared.module.use_maps(file.src, file.stmts);
    check_stmts(file.stmts, &[], &uses, &mut frame, &mut env);
    // The whole file, because the synthesized frame is the whole file's:
    // `rule:statements/storage-that-outlives-a-call` makes the script body
    // a function, and a `namespace { ... }` block's statements land in this
    // same frame rather than in one of their own.
    let script = Span::new(
        file.src.id(),
        0,
        BytePos::try_from(file.src.text().len()).unwrap_or(BytePos::MAX),
    );
    record_locals(script, &mut frame.scope, &mut env);
}

/// The route rows one file left out of the fold declares, built from its class
/// declarations alone. No body is walked, so a row has no body reads and its
/// handler records no calls.
///
/// It writes into a scratch output and a scratch `Diagnostics`, and keeps only
/// the rows. Its diagnostics are the file's own analysis's to report. A file
/// without `routes` in its features has no rows, as its walk would keep none.
/// **What it spends:** in the editor and the index, one read of the class
/// attributes and signatures of each left-out file a link names, per analysis.
/// `nvs check` leaves out no file and spends nothing.
fn declared_routes(
    file: &crate::ProgramFile<'_>,
    shared: &Shared<'_, '_>,
    exprs: &ExprTypeTable,
    interner: &mut TypeInterner,
) -> crate::routes::RouteTable {
    let mut output = crate::FileOutput::empty(exprs.part());
    let mut scratch = Diagnostics::new();
    let mut env = file_env(
        file.src,
        file.stmts,
        shared,
        &mut output,
        interner,
        &mut scratch,
    );
    if !file_features(&env).has(nvs_hir::autoload::Feature::Routes) {
        return crate::routes::RouteTable::default();
    }
    let uses = shared.module.use_maps(file.src, file.stmts);
    declare_routes(file.stmts, &[], &uses, &mut env);
    drop(env);
    std::mem::take(&mut output.routes)
}

/// [`check_stmts`]' namespace and `use` walk, calling
/// [`crate::routes::check_class_routes`] for each class and nothing else.
fn declare_routes(
    stmts: &[Stmt],
    namespace: &[String],
    uses: &nvs_hir::UseMaps,
    env: &mut Env<'_>,
) {
    let mut current_ns: std::borrow::Cow<'_, [String]> = std::borrow::Cow::Borrowed(namespace);
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) => {
                let new_ns = uses.namespace_of(stmt, env.src);
                match body {
                    Some(block) => declare_routes(&block.stmts, &new_ns, uses, env),
                    None => current_ns = new_ns,
                }
            }
            StmtKind::ClassDecl(decl) => {
                let qname = env
                    .symbols
                    .joined_name(&current_ns, span_text(env.src, decl.name.span));
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: uses.before(stmt),
                    current_class: Some(&qname),
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                crate::routes::check_class_routes(decl, &qname, &ctx, env);
            }
            _ => {}
        }
    }
}

/// The checker's state for one source, `src` with its statements `stmts`, writing into `output`.
fn file_env<'a>(
    src: &'a nvs_diagnostics::SourceFile,
    stmts: &'a [nvs_syntax::ast::Stmt],
    shared: &'a Shared<'_, '_>,
    output: &'a mut crate::FileOutput,
    interner: &'a mut TypeInterner,
    diags: &'a mut Diagnostics,
) -> Env<'a> {
    let module = shared.module;
    Env {
        symbols: &module.symbols,
        aliases: &module.aliases,
        graph: &module.graph,
        signatures: shared.signatures,
        enums: shared.enums,
        consts: shared.consts,
        attributes: shared.attributes,
        deprecations: shared.deprecations,
        test_code: shared.test_code,
        cap_sites: &mut output.cap_sites,
        operator_sites: &mut output.operator_sites,
        packages: shared.packages,
        features: Some(&module.features),
        restricted: shared.restricted,
        src,
        stmts,
        files: shared.files,
        interner,
        exprs: &mut output.exprs,
        routes: &mut output.routes,
        commands: &mut output.commands,
        links: &mut output.links,
        codec_sites: &mut output.codec_sites,
        row_sites: &mut output.row_sites,
        json_sites: &mut output.json_sites,
        decode_sites: &mut output.decode_sites,
        encode_sites: &mut output.encode_sites,
        uses: &mut output.uses,
        diags,
        anon_fn_seq: 0,
        refused_exprs: 0,
        fn_self: None,
        exit_targets: Vec::new(),
        write_target_levels: FxHashMap::default(),
        unset_target: false,
        coalesce_guarded: FxHashSet::default(),
        method_name_args: FxHashSet::default(),
        method_ref_args: FxHashSet::default(),
        link_target_args: FxHashSet::default(),
        argument_element_types: rustc_hash::FxHashMap::default(),
        spawn_entry_args: FxHashSet::default(),
        extend_block: None,
        extend_type_params: Vec::new(),
        this_method: None,
        body_writers: crate::response::BodyWriters::default(),
        in_call_argument: false,
        secret_in_arguments: false,
        widened_element: None,
        secret_argument_calls: FxHashSet::default(),
        dispatched_literal: false,
        key_options: Vec::new(),
        positional_slots: Vec::new(),
        secret_options: FxHashSet::default(),
        contagious_bags: FxHashSet::default(),
        capability_options: rustc_hash::FxHashMap::default(),
        deprecated_uses: None,
        carriers: None,
        in_production_body: false,
        attribute_static: crate::lower::AttributeStatic::Declaration,
        in_attribute_body: false,
    }
}

/// Every pass that reads the whole program's walk, over the folded result.
///
/// A partial check passes `kept`: the route and command tables' passes run
/// only when a file's rows of the table moved, or the files did, and
/// otherwise report what they reported last time. Their passes read the
/// table and nothing else.
#[expect(
    clippy::too_many_arguments,
    reason = "each table is a separate result of the walk, and the passes read them apart"
)]
fn after_walk(
    module: &Module,
    signatures: &crate::SignatureTable,
    routes: crate::routes::RouteTable,
    commands: crate::commands::CommandTable,
    kept: Option<(
        &mut crate::partial::Tables,
        &mut crate::partial::KeptLinks,
        TableKeys,
    )>,
    links: &[crate::links::LinkSite],
    declared: &crate::routes::RouteTable,
    left_out: &FxHashSet<nvs_diagnostics::SourceId>,
    sites: &Sites<'_>,
    interner: &mut TypeInterner,
    exprs: &mut ExprTypeTable,
    diags: &mut Diagnostics,
) {
    let Sites {
        codec: codec_sites,
        row: row_sites,
        json: json_sites,
        decode: decode_sites,
        encode: encode_sites,
    } = *sites;
    let route_passes = |diags: &mut Diagnostics| {
        crate::routes::check_table(&routes, diags);
        crate::routes::check_responders(&routes, diags);
        crate::routes::check_helper_reads(&routes, diags);
    };
    // `rule:tooling/commands-are-compiled`'s duplicate command name, over the same enumeration and for
    // the same reason — see `crate::commands::check_table`.
    let command_passes = |diags: &mut Diagnostics| crate::commands::check_table(&commands, diags);
    let (kept_links, kept_codecs) = match kept {
        Some((tables, links, keys)) => {
            tables.routes.fold(keys.routes, diags, route_passes);
            tables.commands.fold(keys.commands, diags, command_passes);
            let codecs = tables
                .surface
                .take()
                .map(|surface| (&mut tables.codecs, surface));
            (Some(links), codecs)
        }
        None => {
            route_passes(diags);
            command_passes(diags);
            (None, None)
        }
    };
    // `rule:testing/hook-inheritance`'s tables are built once every class has
    // recorded its own, since a base class may be declared in a later file.
    // `rule:testing/test-attribute`'s package classes lose their tests here too.
    crate::test_inherit::merge(&module.graph, &module.symbols, &module.features, exprs);
    // The slots a constructor may leave unset while a hook or an observer
    // runs, for the same reason: they combine each class's constructor with
    // every constructor its ancestors declare.
    record_pipeline_slots(signatures, &module.graph, interner, exprs);
    // The links' fold, which is the second pass over the same table and the reason
    // the table is collected across the files rather than per file.
    let mut types = crate::links::Types {
        interner,
        graph: &module.graph,
        signatures,
    };
    let reach = |handler: &str| crate::links::reach(module, handler);
    crate::links::resolve_files(
        crate::links::Rows {
            walked: &routes,
            declared,
        },
        &module.link_targets,
        links,
        &reach,
        &mut types,
        kept_links,
        exprs,
        diags,
    );
    let codec_passes = |diags: &mut Diagnostics| {
        // `rule:core-classes/derive-property-list`'s second pass over the same table, after every deriving
        // class has recorded its codec: a field naming one of them is reachable
        // whichever file declared it.
        crate::derive::resolve_field_types(codec_sites, signatures, interner, exprs, diags);
        // The call-site half of the same deferral: `rule:core-classes/db-column-types`'s
        // map asked of the class a `queryAs<T>` wrote, after every deriving class
        // has recorded its mapping.
        crate::derive::check_row_sites(row_sites, signatures, exprs, diags);
        // The same deferral at the document door: whether the written class
        // participates in the format at all, and a constructor the contract fills
        // less than all of, asked of it and of every deriving class its fields
        // reach.
        crate::derive::check_json_sites(
            json_sites,
            codec_sites,
            signatures,
            interner,
            exprs,
            diags,
        );
        // The same deferral for the other member that writes a class: the body a
        // `jsonAs<T>` decodes is a peer's, so `rule:security/derived-codec-qualifiers`
        // asks the fields receiving it to declare the qualifier they receive.
        crate::derive::check_decode_sites(decode_sites, codec_sites, interner, diags);
        // And the call that writes such a class back out, which does not compile
        // once its decoder fills a `secret` property.
        crate::derive::check_encode_sites(encode_sites, codec_sites, signatures, interner, diags);
    };
    // The passes read the declarations, which the surface covers, the
    // codecs the walks recorded from them, and the sites. A file left out
    // has no codec in the table, so the set left out is read too.
    match kept_codecs {
        Some((kept, surface)) => {
            let mut key = crate::partial::KeyHasher::new();
            let mut out: Vec<_> = left_out.iter().map(|id| id.index()).collect();
            out.sort_unstable();
            key.write(format_args!("{out:?}"));
            key.write(format_args!("{codec_sites:?}"));
            key.write(format_args!("{row_sites:?}"));
            key.write(format_args!("{json_sites:?}"));
            key.write(format_args!("{decode_sites:?}"));
            key.write(format_args!("{encode_sites:?}"));
            kept.fold((surface, key.finish()), diags, codec_passes);
        }
        None => codec_passes(diags),
    }
    // `rule:types/type-test`'s `is callable(int): string` asks which of the
    // program's anonymous functions satisfy a written signature, which is the same
    // deferral one more time: the `is` and the literal it answers about need
    // not be in the same file. See `crate::callables`. The property types go
    // first, because a write by name tests a signature-typed property's value
    // against the same marker.
    record_property_types(signatures, exprs);
    record_secret_members(signatures, interner, exprs);
    crate::callables::resolve(exprs, interner, &module.graph, signatures);
    // The route table crosses to `nvs-ir` here rather than being dropped:
    // `rule:routing/api-document-is-generated-from-the-route-table` emits the
    // OpenAPI document from it, and it is what `nvs-ir` reads a handler's
    // declared path back out of.
    exprs.record_routes(routes);
    // The command table crosses the same way and at the same point: `Core\Command`'s
    // dispatch, its usage text and its completions are all generated from it.
    exprs.record_commands(commands);
    // `rule:classes/revocable-objects`'s set crosses the same way: the IR asks
    // it where a use needs the revoked check.
    exprs.record_revocable(crate::revocable::RevocableTypes::of(&module.graph));
}

/// Hands one finished body's locals to the expression table, keyed by the span
/// the body covers.
///
/// Called at each frame's end rather than at each declaration: the scope is a
/// single table for the whole body (`rule:types/declaration` is
/// function-scoped), so one call carries every binding and none of them is a
/// name the body does not have. The map is **moved** out of the scope, which is
/// about to be dropped — see [`LocalBinding`] for what that costs a compile
/// that never reads it back.
///
/// Sorted by name so the order does not come from a hash map's, which is what
/// a `.lspt` expectation would otherwise be frozen against.
pub(crate) fn record_locals(body: Span, scope: &mut LocalScope, env: &mut Env<'_>) {
    let mut names = std::mem::take(&mut scope.by_name);
    let mut locals: Vec<LocalBinding> = names
        .drain()
        .map(|(name, info)| LocalBinding {
            name,
            ty: info.ty,
            declared: info.declared_span,
        })
        .collect();
    crate::locals::give_back_names(names);
    locals.sort_by(|left, right| left.name.cmp(&right.name));
    env.exprs.record_locals(body, locals);
}

/// Copies every class's own declared property types into the expression
/// table, so `nvs_ir::lower` can join them against the flattened slot order
/// and hand each class's per-slot types to codegen — `rule:types/erased-member-access`'s erased
/// **write** check, which is the one write site that has no statically known
/// field type of its own and so must ask the receiver's concrete class at run
/// time.
///
/// Driven off the signature table rather than off the checked files, unlike
/// [`record_property_defaults`]: the classes with no source declaration —
/// `nvs_hir::errors`' exception tree, and every installed `Core` class — hold
/// state an erased write can reach just as well as a user class's, and their
/// declarations are only ever in here.
///
/// Each class's label and each property's name are the signature's own shared
/// strings, so a class costs one list and no name.
fn record_property_types(signatures: &crate::SignatureTable, exprs: &mut ExprTypeTable) {
    for (qname, sig) in signatures.iter() {
        if sig.properties.is_empty() {
            continue;
        }
        let mut types: Vec<(std::sync::Arc<str>, crate::ty::TypeId)> = sig
            .properties
            .iter()
            .map(|(name, ty)| (name.clone(), *ty))
            .collect();
        types.sort_by(|a, b| a.0.cmp(&b.0));
        exprs.record_property_types(qname.shared(), types);
    }
}

/// Copies every class's own methods whose declared return type carries
/// `secret` into the expression table, for [`record_property_types`]' reason:
/// the qualifier is erased below the checker, and
/// `rule:security/secret-sinks-refuse`'s erased call asks it of a method at
/// run time. A `?secret string`, an `array<secret string>` and a shape with a
/// `secret` field all count, since the value the call returns contains one.
///
/// The same pass copies the positions of the parameters whose declared type
/// carries `secret`, which the report of a failed `Core\Test::assertCalled`
/// redacts.
fn record_secret_members(
    signatures: &crate::SignatureTable,
    interner: &crate::ty::TypeInterner,
    exprs: &mut ExprTypeTable,
) {
    for (label, names) in signatures.core_secret_returns() {
        exprs.record_secret_returns(label.clone(), names.clone());
    }
    for (qname, sig) in signatures.iter() {
        let mut params: Vec<(String, u32)> = Vec::new();
        for (name, method) in &sig.methods {
            for (position, ty) in (0_u32..).zip(method.params.iter()) {
                if crate::expr::type_contains_secret(*ty, interner) {
                    params.push((name.to_string(), position));
                }
            }
        }
        if !params.is_empty() {
            params.sort();
            exprs.record_secret_params(qname.shared(), params);
        }
        let mut names: Vec<String> = sig
            .methods
            .iter()
            .filter(|(_, method)| crate::expr::type_contains_secret(method.return_ty, interner))
            .map(|(name, _)| name.to_string())
            .collect();
        if names.is_empty() {
            continue;
        }
        names.sort();
        exprs.record_secret_returns(qname.shared(), names.into());
    }
}

/// The one synthesized frame a file's top-level statements share
/// (`rule:statements/storage-that-outlives-a-call`: "the script body is a function, so its variables are
/// locals"). Threaded through [`check_stmts`] so that a `namespace { ... }`
/// block's own top-level statements land in the *same* frame as the ones
/// outside it — a namespace scopes names, not storage.
pub(crate) struct ScriptFrame {
    scope: LocalScope,
    live: Live,
    return_ty: crate::ty::TypeId,
}

pub(crate) fn check_stmts(
    stmts: &[Stmt],
    namespace: &[String],
    uses: &nvs_hir::UseMaps,
    frame: &mut ScriptFrame,
    env: &mut Env<'_>,
) {
    let mut current_ns: std::borrow::Cow<'_, [String]> = std::borrow::Cow::Borrowed(namespace);

    for stmt in stmts {
        let current_imports = uses.before(stmt);
        match &stmt.kind {
            StmtKind::NamespaceDecl(NamespaceDecl { body, .. }) => {
                let new_ns = uses.namespace_of(stmt, env.src);
                match body {
                    Some(block) => {
                        check_stmts(&block.stmts, &new_ns, uses, frame, env);
                    }
                    None => {
                        current_ns = new_ns;
                    }
                }
            }
            StmtKind::UseDecl(_) => {}
            StmtKind::ClassDecl(decl) => {
                let qname = env
                    .symbols
                    .joined_name(&current_ns, span_text(env.src, decl.name.span));
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: current_imports,
                    current_class: Some(&qname),
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                let parents = decl.extends.iter();
                let parents = parents.chain(decl.implements.iter().map(|clause| &clause.name));
                warn_deprecated_parents(&qname, parents, &ctx, env);
                check_members(&decl.members, &ctx, env);
                check_owned_enums(&decl.members, &qname, &ctx, env);
                crate::attributes::check_declaration(
                    crate::deprecated::Decl::Class,
                    &decl.attributes,
                    &decl.members,
                    &[],
                    &ctx,
                    env,
                );
                check_class_init(decl, &qname, env);
                check_class_lateinit_reads(decl, &qname, env);
                crate::compared_names::check_compared_names(decl, &qname, env);
                crate::conformance::check_class_conformance(decl, &qname, env);
                crate::conformance::check_member_conflicts(decl, &qname, env);
                crate::conformance::check_iteration_pairs(decl.name.span, &qname, env);
                crate::conformance::check_constant_redeclarations(&decl.members, &qname, env);
                crate::conformance::check_property_redeclarations(decl, &qname, env);
                crate::conformance::check_class_finality(decl, &qname, env);
                crate::conformance::check_method_overrides(
                    &decl.members,
                    decl.name.span,
                    &qname,
                    env,
                );
                crate::conformance::check_covariant_params(&decl.members, &qname, env);
                crate::conformance::check_abstract_members(decl, &qname, env);
                crate::derive::check_class_derive(decl, &qname, &ctx, env);
                crate::testing::check_class_tests(decl, &qname, &ctx, env);
                crate::test_hooks::check_class_hooks(decl, &qname, &ctx, env);
                let rows = (env.commands.rows().len(), env.routes.counts());
                crate::commands::check_class_commands(decl, &qname, &ctx, env);
                crate::routes::check_class_routes(decl, &qname, &ctx, env);
                keep_rows_of_features(rows, env);
                record_property_defaults(&qname, env);
                record_lateinit_properties(&qname, env);
                record_static_properties(&qname, env);
                crate::test_code::record_type(&qname, env);
            }
            StmtKind::InterfaceDecl(decl) => {
                let qname = env
                    .symbols
                    .joined_name(&current_ns, span_text(env.src, decl.name.span));
                crate::test_code::record_type(&qname, env);
                crate::conformance::check_constant_redeclarations(&decl.members, &qname, env);
                crate::conformance::check_method_overrides(
                    &decl.members,
                    decl.name.span,
                    &qname,
                    env,
                );
                crate::conformance::check_covariant_params(&decl.members, &qname, env);
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: current_imports,
                    current_class: Some(&qname),
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                warn_deprecated_parents(&qname, decl.extends.iter(), &ctx, env);
                check_members(&decl.members, &ctx, env);
                check_owned_enums(&decl.members, &qname, &ctx, env);
                crate::attributes::check_declaration(
                    crate::deprecated::Decl::Interface,
                    &decl.attributes,
                    &decl.members,
                    &[],
                    &ctx,
                    env,
                );
            }
            StmtKind::EnumDecl(decl) => {
                let qname = env
                    .symbols
                    .joined_name(&current_ns, span_text(env.src, decl.name.span));
                crate::test_code::record_type(&qname, env);
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: current_imports,
                    current_class: Some(&qname),
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                check_members(&decl.members, &ctx, env);
                crate::conformance::check_covariant_params(&decl.members, &qname, env);
                crate::attributes::check_declaration(
                    crate::deprecated::Decl::Enum,
                    &decl.attributes,
                    &decl.members,
                    &decl.cases,
                    &ctx,
                    env,
                );
            }
            // Declarations this walk has nothing to check, matched here
            // rather than left to fall through, because what
            // `crate::locals::check_stmt` does with one is refuse it as
            // `E0233` — and there the fact that it arrived at all *is* the
            // proof it was nested. `nvs_hir` is what reads both: a `type`
            // alias into the type table, an `autoload` into `rule:programs/no-runtime-autoload`'s map.
            StmtKind::TypeAliasDecl(_) | StmtKind::AutoloadDecl(_) => {}
            // An `extend` block: its target and which members it may add
            // (`rule:classes/an-extend-block-adds-members-to-a-type`).
            // Its bodies are checked with `$this` and `self` naming the extended
            // type, the block as the place visibility is judged from, and the
            // block's own members visible without a `use`.
            StmtKind::ExtendDecl(decl) => {
                crate::extend::check_block(decl, &current_ns, current_imports, env);
                let block = QName::join(&current_ns, span_text(env.src, decl.name.span));
                if let Some(target) = env.graph.block_target(&block).cloned() {
                    env.exprs
                        .record_extend_target(decl.name.span, target.clone());
                    let imports = crate::extend::imports_with_block(current_imports, &block);
                    let ctx = Ctx {
                        namespace: &current_ns,
                        imports: &imports,
                        current_class: Some(&target),
                        current_hook: None,
                        generator_elem: None,
                        in_constructor: false,
                        in_anon_fn: false,
                        in_test_code: false,
                    };
                    let outer = env.extend_block.replace(block);
                    let params = crate::extend::type_param_names(decl, env.src);
                    let outer_params = std::mem::replace(&mut env.extend_type_params, params);
                    check_members(&decl.members, &ctx, env);
                    env.extend_type_params = outer_params;
                    // A nested enum is the extended type's, `<Type>::<Enum>`.
                    check_owned_enums(&decl.members, &target, &ctx, env);
                    env.extend_block = outer;
                }
            }
            // An `attribute` declaration: its site list and its fields.
            StmtKind::AttributeDecl(decl) => {
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: current_imports,
                    current_class: None,
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                crate::attributes::check_attribute_decl(decl, &ctx, env);
            }
            // Everything else is a *statement* of the script body, not a
            // declaration: one synthesized frame for the whole file, whose
            // variables are ordinary locals (`rule:statements/storage-that-outlives-a-call`). Reuses
            // `check_stmt` verbatim rather than adding a second walk, so a
            // top-level `echo $missing;` reports exactly what the same line
            // inside a method reports. `current_class` is `None` — there is
            // no `$this` at file scope.
            _ => {
                let ctx = Ctx {
                    namespace: &current_ns,
                    imports: current_imports,
                    current_class: None,
                    current_hook: None,
                    generator_elem: None,
                    in_constructor: false,
                    in_anon_fn: false,
                    in_test_code: false,
                };
                crate::deprecated::window(&current_ns, None, None, env, |env| {
                    check_stmt(
                        stmt,
                        &mut frame.live,
                        &mut frame.scope,
                        frame.return_ty,
                        &ctx,
                        env,
                    );
                });
            }
        }
    }
}

/// Copies `qname`'s own evaluated property defaults from the signature table
/// into the expression table, under the same class label `nvs_types::layout`
/// keys a layout by.
///
/// A move of already-computed data rather than a check: `crate::signatures`
/// evaluated and diagnosed each one when it collected the declaration, and
/// `nvs-ir` is handed the expression table alone — see
/// [`crate::expr_table::ExprTypeTable::record_property_defaults`].
fn record_property_defaults(qname: &QName, env: &mut Env<'_>) {
    let Some(sig) = env.signatures.get(qname) else {
        return;
    };
    if sig.property_defaults.is_empty() {
        return;
    }
    let defaults = sig.property_defaults.clone();
    env.exprs
        .record_property_defaults(qname.to_string(), defaults);
}

/// The same move for the class's `lateinit` properties (`rule:classes/lateinit-restrictions`), which
/// `nvs-ir` needs for `rule:classes/an-unwritten-property-read-throws`'s never-written storage state — see
/// [`crate::expr_table::ExprTypeTable::record_lateinit_properties`].
///
/// **Flattened, unlike [`record_property_defaults`]'s own-only entry**, and
/// that is the one thing to get right here: a property access records the
/// class the *receiver* was typed as
/// ([`crate::expr::members::check_property_member`]), not the one that
/// declared the property, so a subclass label has to answer for what it
/// inherited or an inherited `lateinit` read would be guarded on the parent
/// and unguarded on every child. That is the same direction `nvs_runtime`'s
/// own layout decision takes — a slot index computed against a base class is
/// valid for every subclass — rather than a second lookup rule.
fn record_lateinit_properties(qname: &QName, env: &mut Env<'_>) {
    let mut names: Vec<String> = Vec::new();
    let mut pending = vec![qname.clone()];
    let mut seen: FxHashSet<QName> = FxHashSet::default();
    while let Some(current) = pending.pop() {
        if seen.contains(&current) {
            continue;
        }
        if let Some(sig) = env.signatures.get(&current) {
            names.extend(sig.lateinit_properties.iter().cloned());
        }
        if let Some(links) = env.graph.get(&current) {
            pending.extend(links.extends.iter().cloned());
            pending.extend(links.implements.iter().cloned());
        }
        seen.insert(current);
    }
    if names.is_empty() {
        return;
    }
    names.dedup();
    env.exprs
        .record_lateinit_properties(qname.to_string(), names);
}

/// The properties a class declares whose slot has no value until something
/// writes it: every non-nullable one with no default that is not `lateinit`,
/// a promoted parameter's included.
pub(crate) fn starts_unset(
    sig: &crate::signatures::ClassSignature,
    interner: &TypeInterner,
) -> Vec<String> {
    sig.properties
        .iter()
        .filter(|(name, ty)| {
            !interner.is_nullable(**ty)
                && !sig.lateinit_properties.contains(&***name)
                && !sig
                    .property_defaults
                    .iter()
                    .any(|(d, _)| d.as_str() == &***name)
        })
        .map(|(name, _)| name.to_string())
        .collect()
}

/// The slots a constructor of each checked class may leave unset while code
/// it did not write runs, which `nvs-ir` arms with the never-written marker
/// and whose compiled reads test it (`rule:classes/definite-property-initialization`).
///
/// Two-phase construction keeps `$this` in the constructor until every slot
/// is written, but an access itself runs code when the class implements
/// `PropertyObserver`, `PropertyChangeObserver`, `PropertyGuard` or
/// `LateInit`, or the property has a hook. That code sees `$this` with later slots still zero, and refusing it
/// would refuse every observer that assigns two properties. A read of such a
/// slot throws the `LogicError` of `rule:classes/an-unwritten-property-read-throws`.
///
/// A class that implements one of the four interfaces arms every slot of
/// [`starts_unset`] in its chain. A class whose chain only declares hooks
/// arms just the slots some constructor in the chain may not have written
/// yet when it reads or writes a hooked property: its own ones from
/// [`crate::expr_table::CtorAccess`], and every inherited one when the access
/// can come before `parent::constructor(...)`. A slot every constructor
/// writes before its first hooked access is never seen unset, so its reads
/// stay one load. An ancestor this program did not check arms all of its
/// slots.
///
/// Run once every class is checked, since a parent may be declared in a later
/// file. The guard is recorded under each class a class extends too, because
/// a read typed as an ancestor may reach an object of this class. **Cost:**
/// one tag compare and branch per compiled read of such a property, and one
/// store per armed slot at `new`. Every other property pays nothing.
fn record_pipeline_slots(
    signatures: &crate::signatures::SignatureTable,
    graph: &nvs_hir::ClassGraph,
    interner: &TypeInterner,
    exprs: &mut ExprTypeTable,
) {
    let accesses = exprs.take_ctor_accesses();
    for qname in accesses.keys() {
        let mut seen = nvs_hir::Seen::default();
        seen.insert(qname);
        let mut chain = vec![qname];
        while let Some(parent) = chain
            .last()
            .and_then(|current| graph.get(current))
            .and_then(|links| links.extends.first())
            .filter(|parent| seen.insert(parent))
        {
            chain.push(parent);
        }
        let every_access_runs_code = [
            nvs_hir::interfaces::PROPERTY_OBSERVER,
            nvs_hir::interfaces::PROPERTY_CHANGE_OBSERVER,
            nvs_hir::interfaces::PROPERTY_GUARD,
            nvs_hir::interfaces::LATE_INIT,
        ]
        .iter()
        .any(|name| nvs_hir::hierarchy::implements_interface_named(qname, name, graph));
        let hooked: FxHashSet<&str> = chain
            .iter()
            .filter_map(|class| signatures.get(class))
            .flat_map(|sig| sig.hooked_properties.keys().map(String::as_str))
            .collect();
        if !every_access_runs_code && hooked.is_empty() {
            continue;
        }
        let own: Vec<Vec<String>> = chain
            .iter()
            .map(|class| {
                signatures
                    .get(class)
                    .map(|sig| starts_unset(sig, interner))
                    .unwrap_or_default()
            })
            .collect();
        let mut exposed: FxHashSet<&str> = FxHashSet::default();
        for (at, class) in chain.iter().copied().enumerate() {
            let above = || own[at..].iter().flatten().map(String::as_str);
            let Some(found) = accesses.get(class) else {
                exposed.extend(above());
                continue;
            };
            if every_access_runs_code {
                exposed.extend(above());
                continue;
            }
            for (property, access) in found {
                if !hooked.contains(property.as_str()) {
                    continue;
                }
                exposed.extend(access.unassigned.iter().map(String::as_str));
                if access.before_parent {
                    exposed.extend(own[at + 1..].iter().flatten().map(String::as_str));
                }
            }
        }
        let armed = chain
            .iter()
            .enumerate()
            .map(|(at, class)| {
                let names = own[at..]
                    .iter()
                    .flatten()
                    .filter(|name| exposed.contains(name.as_str()))
                    .cloned()
                    .collect();
                (class.to_string(), names)
            })
            .collect();
        exprs.record_pipeline_slots(armed);
    }
}

/// The same move for the class's own `static` properties — see
/// [`crate::expr_table::ExprTypeTable::record_static_properties`], which is
/// what `nvs-ir` enumerates the program's static slots out of.
fn record_static_properties(qname: &QName, env: &mut Env<'_>) {
    let Some(sig) = env.signatures.get(qname) else {
        return;
    };
    if sig.static_properties.is_empty() {
        return;
    }
    let statics = sig.static_properties.clone();
    env.exprs
        .record_static_properties(qname.to_string(), statics);
}

/// `W1003` at each class or interface a declaration's `extends` or
/// `implements` names, when that one is deprecated and `class` is not.
fn warn_deprecated_parents<'n>(
    class: &QName,
    parents: impl Iterator<Item = &'n nvs_syntax::ast::Name>,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    crate::deprecated::window(ctx.namespace, Some(class), None, env, |env| {
        for name in parents {
            let text = span_text(env.src, name.span);
            let parent = nvs_hir::resolve_ref(text, ctx.namespace, ctx.imports);
            crate::deprecated::warn(name.span, &parent, crate::deprecated::Member::Type, env);
        }
    });
}

/// Each enum a class or interface body declares is checked as a file-scope
/// enum is, under its own key (`rule:enums/class-scoped-enum`).
fn check_owned_enums(members: &[ClassMember], owner: &QName, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    for member in members {
        let ClassMemberKind::Enum(decl) = &member.kind else {
            continue;
        };
        let qname = QName::member(owner, span_text(env.src, decl.name.span));
        let ctx = Ctx {
            current_class: Some(&qname),
            ..*ctx
        };
        check_members(&decl.members, &ctx, env);
        crate::attributes::check_declaration(
            crate::deprecated::Decl::Enum,
            &decl.attributes,
            &decl.members,
            &decl.cases,
            &ctx,
            env,
        );
    }
}

/// Checks each method and property hook body, each in its own
/// [`crate::deprecated::window`].
fn check_members(members: &[ClassMember], ctx: &Ctx<'_>, env: &mut Env<'_>) {
    use crate::deprecated::{BodyOf, window};
    for member in members {
        match &member.kind {
            ClassMemberKind::Method(m) => {
                let name = span_text(env.src, m.name);
                let member = Some(BodyOf::Method(name));
                window(ctx.namespace, ctx.current_class, member, env, |env| {
                    if let Some(class) = ctx.current_class {
                        crate::deprecated::warn_override(class, name, m.name, env);
                    }
                    for default in m.params.iter().filter_map(|param| param.default.as_ref()) {
                        crate::defaults::record_default_use(default, ctx, env);
                    }
                    check_method(m, ctx, env);
                });
            }
            ClassMemberKind::Property(p) => {
                let name = strip_sigil(span_text(env.src, p.name));
                window(
                    ctx.namespace,
                    ctx.current_class,
                    Some(BodyOf::Property(name)),
                    env,
                    |env| {
                        if let Some(default) = &p.default {
                            crate::defaults::record_default_use(default, ctx, env);
                        }
                        check_property_hooks(p, ctx, env);
                    },
                );
            }
            ClassMemberKind::Const(c) => {
                let name = span_text(env.src, c.name);
                window(
                    ctx.namespace,
                    ctx.current_class,
                    Some(BodyOf::Const(name)),
                    env,
                    |env| crate::defaults::record_default_use(&c.value, ctx, env),
                );
                // `rule:classes/this-method-names-the-method-that-contains-it`:
                // a constant's value is not inside a method.
                crate::this_method::refuse_written(&c.value, ctx, env);
                crate::consts::record_reflected_value(c, ctx, env);
            }
            _ => {}
        }
    }
}

/// Type-checks each of `p`'s `rule:classes/property-hooks` hook bodies as its own frame, and
/// records the label the compiled accessor is emitted under.
///
/// A hook is an ordinary function in every respect that matters here: it has
/// an implicit `$this`, its own locals, and a return type — the property's
/// own type for `get`, `void` for `set`. `set`'s parameter is the one thing
/// with no method equivalent: PHP 8.4 lets it be written explicitly
/// (`set(string $v)`) or left implicit, in which case it is named `$value`
/// and typed as the property. The short `=> expr;` body form differs by
/// accessor the same way PHP's does — for `get` the expression is the value
/// returned, for `set` it is the value stored — so only `get` checks it
/// against the property's type here; `set`'s is checked at the assignment
/// [`crate::expr::assign::check_assign`] already performs for the desugared store.
///
/// [`Ctx::current_hook`] is what stops `$this->p` inside `$p`'s own hooks
/// from resolving to a re-entrant call to the very accessor being checked.
fn check_property_hooks(p: &nvs_syntax::ast::PropertyMember, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    let Some(hooks) = &p.hooks else { return };
    // A hook an `extend` block adds is labelled by its block.
    let Some(class) = env
        .extend_block
        .clone()
        .or_else(|| ctx.current_class.cloned())
    else {
        return;
    };
    let class = &class;
    let name = strip_sigil(span_text(env.src, p.name)).to_owned();
    let prop_ty = crate::lower::lower_type(&p.ty, ctx, env);
    let inner = Ctx {
        namespace: ctx.namespace,
        imports: ctx.imports,
        current_class: ctx.current_class,
        current_hook: Some(&name),
        generator_elem: None,
        // A hook body is not the constructor's, whichever accessor it is:
        // `rule:classes/property-hooks` makes it a member called on a built instance.
        in_constructor: false,
        in_anon_fn: false,
        in_test_code: false,
    };
    for hook in hooks {
        env.exprs.record_method(
            hook.span,
            crate::signatures::hook_label(class, &name, hook.kind).into(),
        );
        let Some(body) = &hook.body else {
            continue; // abstract hook — a requirement, not code
        };
        let mut scope = LocalScope::new();
        let mut live = Live::default();
        let this_ty = class_of_ctx(&inner, env);
        scope.declare_this(&mut live, this_ty, p.name);
        let is_set = hook.kind == nvs_syntax::ast::PropertyHookKind::Set;
        if is_set {
            let src = env.src;
            let (pname, pspan, pty) = match &hook.param {
                Some(param) => (
                    strip_sigil(span_text(src, param.name)),
                    param.name,
                    lower_optional_type(param.ty.as_ref(), &inner, env),
                ),
                None => (HOOK_VALUE_PARAM, p.name, prop_ty),
            };
            if let Some(written) = hook.param.as_ref().and_then(|param| param.ty.as_ref()) {
                check_set_hook_param(written.span, prop_ty, pty, env);
            }
            scope.declare_live_param(&mut live, pname, pty, pspan);
        }
        let return_ty = if is_set { env.interner.void() } else { prop_ty };
        match body {
            nvs_syntax::ast::PropertyHookBody::Expr(e) => {
                let expected = if is_set { prop_ty } else { return_ty };
                crate::expr::check_expr(e, Some(expected), &mut live, &scope, &inner, env);
            }
            nvs_syntax::ast::PropertyHookBody::Block(block) => {
                check_block(&block.stmts, &mut live, &mut scope, return_ty, &inner, env);
                record_locals(block.span, &mut scope, env);
                let subject = format!(
                    "`{}`",
                    crate::signatures::hook_label(class, &name, hook.kind)
                );
                check_body_exits(&subject, block, return_ty, p.ty.span, env);
            }
        }
    }
}

/// Refuses a `set` hook parameter type that a value of the property's own
/// type does not fit, at the parameter's type.
///
/// Every write is checked against the property's type and stored in its
/// representation, and the hook reads its parameter in the parameter's own
/// representation with no conversion between them. So the parameter has to
/// accept the property's type *in place*: `?int` or `mixed` on an `int`
/// property is read correctly, and `float` or `string` would read the `int`'s
/// bits as another type. [`crate::expr::assign::field_fits`] is that relation,
/// without the `int` → `float` row a converted value gets.
fn check_set_hook_param(span: Span, prop_ty: TypeId, param_ty: TypeId, env: &mut Env<'_>) {
    if crate::expr::assign::field_fits(prop_ty, param_ty, env.interner, env.graph, env.signatures) {
        return;
    }
    let (prop, param) = (
        env.interner.describe(prop_ty),
        env.interner.describe(param_ty),
    );
    let Some(diag) = crate::expr::assign::type_mismatch(
        &[prop_ty, param_ty],
        format!("this `set` hook takes `{param}`, but the property is `{prop}`"),
        env,
    ) else {
        return;
    };
    env.diags.report(
        diag.with_primary(
            span,
            format!("a value of type `{prop}` does not fit `{param}`"),
        )
        .with_help(format!(
            "write the property's type `{prop}` here, or leave the type out"
        )),
    );
}

/// The name a `set` hook's parameter binds under when the declaration leaves
/// it implicit (`set => $this->x = $value;`) — PHP 8.4's own spelling.
pub const HOOK_VALUE_PARAM: &str = "value";

fn check_method(m: &MethodMember, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    // Recorded before the abstract/interface early return: a declaration with
    // no body still has a label, and nothing here needs a body to spell one.
    // See `ExprTypeTable::method_label` for why the definition side of the
    // label is recorded at all.
    // A method an `extend` block adds is labelled by its block.
    let owner = env
        .extend_block
        .clone()
        .or_else(|| ctx.current_class.cloned());
    let label = owner.as_ref().map(|class| {
        env.signatures
            .member_label(class, span_text(env.src, m.name))
    });
    if let Some(label) = &label {
        env.exprs
            .record_method(m.name, std::sync::Arc::clone(label));
        if let Some(class) = &owner
            && env.test_code.contains(class, span_text(env.src, m.name))
        {
            env.exprs.record_test_code(label.to_string());
        }
    }
    if let Some(class) = &owner {
        crate::deprecated::record_entry(class, span_text(env.src, m.name), m.name, env);
    }

    check_return_type_is_written(m, env);

    let Some(body) = &m.body else {
        return; // abstract method or interface signature — nothing to check
    };

    // `rule:classes/lateinit-restrictions`: `readonly` means "assigned exactly once, and that
    // assignment happens during construction", so the constructor's own body
    // is the one place `crate::expr::assign::check_write_target` lets a write
    // to such a property through. Decided once here, from the name this
    // declaration was written with, rather than re-derived at every write.
    let ctx = &Ctx {
        namespace: ctx.namespace,
        imports: ctx.imports,
        current_class: ctx.current_class,
        current_hook: ctx.current_hook,
        generator_elem: ctx.generator_elem,
        in_constructor: span_text(env.src, m.name) == "constructor",
        in_anon_fn: false,
        in_test_code: ctx
            .current_class
            .is_some_and(|class| env.test_code.contains(class, span_text(env.src, m.name))),
    };
    if let Some(class) = ctx.current_class.filter(|_| ctx.in_constructor) {
        crate::expr::members::record_promoted_pipelines(m, class, env);
        crate::expr::assign::record_promoted_covariant_writes(m, class, env);
    }

    let has_this = ctx.current_class.is_some() && !m.modifiers.contains(&Modifier::Static);
    // Room for every parameter and `$this`, and none for a body with neither.
    let params = m.params.len() + usize::from(has_this);
    let mut scope = LocalScope::with_params(params);
    let mut live = Live::with_room(params);
    if has_this {
        // Seeded here rather than as an ordinary parameter: `$this` has no
        // `Param` node of its own to read a span from, and property/method
        // access on it (`crate::expr`) needs its type to be `self`'s class
        // the same way an explicit `new Foo()` result is. Gated on the
        // `static` modifier because `rule:statements/static-is-a-member-modifier` keeps PHP's semantics for
        // it: a static method is entered with no receiver, so `$this` in one
        // is `E0779` from `expr::assign::check_read` rather than a binding —
        // and `nvs_ir::lower::expr` panics on the read if it is not refused
        // here.
        let this_ty = class_of_ctx(ctx, env);
        scope.declare_this(&mut live, this_ty, m.name);
    }
    // The variables the body writes, read only where a parameter takes a
    // `callable(static)`: after a write the value is no longer the function
    // the caller passed, so no call through it is proven.
    let mut written: Option<FxHashSet<String>> = None;
    for param in &m.params {
        let ty = lower_optional_type(param.ty.as_ref(), ctx, env);
        let used = ctx
            .current_class
            .map(|class| crate::signatures::static_use(param.ty.as_ref(), class, env.src, true));
        // A `property<static>` may name a property only the called subclass
        // declares, and the body does not know which subclass that is, so the
        // body reads it as the property's name — see
        // `crate::signatures::static_key_as_text`. A `callable(static)` takes
        // a function for the called class, so the body reads it as a plain
        // `callable` — see `crate::signatures::static_callback_as_callable`.
        let ty = match (ctx.current_class, used) {
            (Some(class), Some(used)) if used.in_key => {
                crate::signatures::static_key_as_text(ty, class, env.interner)
            }
            (Some(_), Some(used)) if used.in_callable => {
                let name = strip_sigil(span_text(env.src, param.name)).to_owned();
                let body_writes = written.get_or_insert_with(|| {
                    m.body
                        .as_ref()
                        .map(|b| crate::locals::body_writes(&b.stmts, env))
                        .unwrap_or_default()
                });
                if !param.variadic
                    && !param.inout
                    && !body_writes.contains(&name)
                    && let Some(written_ty) = param.ty.as_ref()
                    && let Some((params, ret)) = callable_sig_of(ty, env)
                {
                    scope.static_callbacks.insert(
                        name,
                        crate::locals::StaticCallback {
                            params,
                            ret,
                            static_at: crate::signatures::static_callback_positions(written_ty),
                            declared_span: written_ty.span,
                        },
                    );
                }
                crate::signatures::static_callback_as_callable(ty, env.interner)
            }
            _ => ty,
        };
        // `...$rest` declares the type of *each* trailing argument — which is
        // what `MethodSig::param_at` matches an argument against — but the
        // body is handed the one array the call site collected them into, so
        // the binding is `array<` that `>`. Getting this wrong is not a
        // checker-only mistake: `nvs_ir::lower::lower_method` binds the same
        // slot, and the caller has always passed an array there.
        let ty = match param.variadic {
            true => env.interner.array(ty),
            false => ty,
        };
        let name = strip_sigil(span_text(env.src, param.name));
        scope.declare_live_param(&mut live, name, ty, param.name);
    }
    let return_ty = lower_optional_type(m.return_type.as_ref(), ctx, env);

    // `rule:security/response-body-is-one-typed-member` is a fact about one body, so what answers it is
    // installed here and put back at every exit below — `crate::response`'s
    // module doc owns which bodies it arms and why a method's is the reach.
    let entering = crate::response::entering_body(m, ctx, env);
    let outer_writers = std::mem::replace(&mut env.body_writers, entering);
    // `rule:classes/this-method-names-the-method-that-contains-it`: the name
    // `Core\Reflect::thisMethod()` is replaced with, put back at every exit below.
    let outer_method = env
        .this_method
        .replace(std::sync::Arc::from(span_text(env.src, m.name)));

    // `rule:testing/inline-snapshots`: every inline snapshot the walk below records belongs to
    // *this* method, and stamping the rows afterwards is how they learn it —
    // `ExprTypeTable::own_inline_snapshots` owns why the walk is not told
    // which declaration it is inside. Taken here rather than at the top so a
    // declaration with no body cannot claim a row.
    let snapshots = env.exprs.inline_snapshot_mark();

    // `rule:iteration/generators`: a body containing `yield` is a generator, and everything
    // that follows from that is decided here rather than at each `yield` —
    // the declared return type must be `Iterator<T>`, and `T` is what every
    // `yield` operand in the body is checked against.
    let Some(elem) = generator_element(m, body, return_ty, ctx, env) else {
        check_block(&body.stmts, &mut live, &mut scope, return_ty, ctx, env);
        record_locals(body.span, &mut scope, env);
        check_every_path_returns(m, body, return_ty, env);
        reject_static_return_of_another_class(m, body, &scope, ctx, env);
        keep_body_reads(label.as_deref(), env);
        env.body_writers = outer_writers;
        env.this_method = outer_method;
        if let Some(label) = label {
            env.exprs.own_inline_snapshots(snapshots, &label);
        }
        return;
    };
    check_generator_inout_params(m, env);
    let inner = Ctx {
        namespace: ctx.namespace,
        imports: ctx.imports,
        current_class: ctx.current_class,
        current_hook: ctx.current_hook,
        generator_elem: Some(elem),
        in_constructor: ctx.in_constructor,
        in_anon_fn: ctx.in_anon_fn,
        in_test_code: ctx.in_test_code,
    };
    // A generator's body returns nothing: calling it produced the cursor, and
    // `rule:iteration/one-way-only` leaves no return value to retrieve. So the body is checked
    // against `void` — which is what makes `return $x;` inside one report
    // `E0447` from `crate::expr::check_return` rather than a mismatch against
    // the `Iterator<T>` the *declaration* names.
    let void = env.interner.void();
    check_block(&body.stmts, &mut live, &mut scope, void, &inner, env);
    record_locals(body.span, &mut scope, env);
    keep_body_reads(label.as_deref(), env);
    env.body_writers = outer_writers;
    env.this_method = outer_method;
    if let Some(label) = label {
        env.exprs.own_inline_snapshots(snapshots, &label);
    }
}

/// Hands the body reads a route handler's body wrote to the route table, where
/// [`crate::routes::check_class_routes`] puts them on the handler's rows.
/// The calls every body made go to the table too, for
/// [`crate::routes::check_helper_reads`].
fn keep_body_reads(label: Option<&str>, env: &mut Env<'_>) {
    let bodies = env.body_writers.take_bodies();
    let calls = env.body_writers.take_calls();
    if let Some(label) = label {
        env.routes.note_bodies(label, bodies);
        env.routes.note_calls(label, calls);
    }
}

/// `rule:types/declaration`, at the one exit a body takes without writing anything: a
/// method promising a value at every exit may not have a path that reaches its
/// closing brace (`E0739`).
///
/// [`crate::returns`] owns the analysis and the asymmetry that makes reporting
/// safe. The gates that come first are not that analysis: a declaration
/// writing **no** return type at all promises nothing — that is a constructor,
/// and [`lower_optional_type`] typed it `mixed` — and `void`/`never` promise
/// nothing to write. Everything else, a declared `mixed` included, owes a
/// value: the declaration is what the caller reads, and `nvs-ir`'s fall-through
/// `Terminator::Return(None)` writes no slot for it to read.
/// `rule:statements/static-is-a-member-modifier`'s late static binding, held at the declaration: a body
/// promising `static`, `?static`, `static[]` or any other return that binds
/// `static` ([`crate::signatures::static_use`]) must answer the *called* class,
/// not the declaring one (`E0741`).
///
/// [`crate::signatures::MethodSig::returns_static`] owns why this is a refusal
/// rather than a pinned hole, and the diagnostic's own doc owns why refusing
/// is the PHP-compatible answer even though PHP accepts the declaration. The
/// type check settles the shape, so this list settles only the class. These
/// expression shapes keep the promise, and they are the whole list:
///
/// * `$this` — the receiver *is* the called class.
/// * `new static(...)` — `rule:statements/static-is-a-member-modifier`'s allocation of it.
/// * a call written on `static`/`self`/`parent`/`$this` whose target itself
///   binds `static` in its return, since each of those forwards the caller's
///   called class.
/// * a call to a `Core` member that builds the class its type argument names,
///   with that argument written `static` or `array<static>`, such as
///   `$db->queryAs<static>(...)` or `Core\Json::decodeAs<static>($text)`: the
///   member builds the called class
///   ([`crate::expr_table::WrittenTypeArg::written_called_class`]).
/// * `null`, which is no class at all.
/// * a `? :` whose two branches are both on this list.
/// * an array literal whose every value is on this list.
/// * a `new` of a `Core` generic collection with no constructor arguments,
///   such as `new Core\ObjectMap<string, static>()`: it is empty, as `[]` is.
/// * a variable, or a path of `readonly` properties, read where a dominating
///   `$x is static` or `$x is ?static` holds: the test compared its class with
///   the called class at run time. A write, or a loop that writes it, drops
///   the fact with the narrowing ([`crate::locals::Fact`]).
///
/// * a read of a local declared with a type that binds `static`, such as
///   `?static $found` or `array<static> $all`
///   ([`crate::locals::LocalScope::static_local`]): every write to it is held
///   to this list ([`check_static_local_write`]), and an `inout` pass of it is
///   refused. A `foreach` value declared `static` is one where the loop's
///   subject is on this list, as in
///   `foreach ($db->queryAs<static>(...) as static $row)`.
///
/// Any other local variable is not on the list. Its type is the declaring
/// class's, and the checker does not keep `static` apart from that class
/// inside the body.
///
/// An explicitly named class (`Base::make()`) is deliberately not on that
/// list: naming a class *sets* the called class, so its answer is that class
/// and not this frame's.
///
/// **A `final` class is not asked.** No subclass can be the called class, so
/// `static` is exactly the declaring class, and the type check alone settles
/// the body: a `parse` may return a record it loaded, or any other value of
/// the class.
fn reject_static_return_of_another_class(
    m: &MethodMember,
    body: &Block,
    scope: &crate::locals::LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    let binds = ctx.current_class.is_some_and(|class| {
        crate::signatures::static_use(m.return_type.as_ref(), class, env.src, false).binds
            && !crate::signatures::class_is_final(class, env.signatures)
    });
    if !binds {
        return;
    }
    let mut offenders: Vec<nvs_diagnostics::Span> = Vec::new();
    {
        let read: &Env<'_> = env;
        crate::returns::for_each_return(&body.stmts, &mut |e: &Expr| {
            if !yields_the_called_class(e, scope, ctx, read) {
                offenders.push(e.span);
            }
        });
    }
    let declared = m.return_type.as_ref().map_or(m.name, |t| t.span);
    for span in offenders {
        env.diags.report(
            Diagnostic::error(
                code::E_STATIC_RETURN_NOT_CALLED_CLASS,
                "a body declaring `static` returns a value that is not the called class",
            )
            .with_primary(span, "not the called class")
            .with_secondary(declared, "declared `static` here")
            .with_help(
                "`static` is the class the call named, which a subclass may be. Return `$this`, \
                 `new static(...)`, a variable inside `if ($x is static)`, or a variable declared \
                 with `static` in its type. Declare `self` if \
                 the declaring class is what is meant. In a `final` class `static` is that \
                 class, so any value of it may be returned",
            ),
        );
    }
}

/// A write of `value` into a local whose declared type, written at `declared`,
/// binds `static`: the value must be on E0741's list
/// ([`yields_the_called_class`]), or the write is `E1022`. `value` was checked
/// in `scope` already, so a read under `is static` is known by its span.
pub(crate) fn check_static_local_write(
    value: &Expr,
    declared: nvs_diagnostics::Span,
    scope: &crate::locals::LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) {
    if !yields_the_called_class(value, scope, ctx, env) {
        report_static_local_write(value.span, declared, "not the called class", env);
    }
}

/// `E1022` at `at`, a write into a local whose declared type, written at
/// `declared`, binds `static` (`rule:statements/static-is-a-member-modifier`).
/// `label` says what `at` writes.
pub(crate) fn report_static_local_write(
    at: nvs_diagnostics::Span,
    declared: nvs_diagnostics::Span,
    label: &str,
    env: &mut Env<'_>,
) {
    env.diags.report(
        Diagnostic::error(
            code::E_STATIC_LOCAL_GETS_ANOTHER_CLASS,
            "a variable declared `static` gets a value that is not the called class",
        )
        .with_primary(at, label.to_owned())
        .with_secondary(declared, "declared `static` here")
        .with_help(
            "`static` is the class the call named, which a subclass may be. Write `$this`, \
             `new static(...)`, `null`, or a variable inside `if ($x is static)`. Declare `self` \
             if any object of the declaring class is meant",
        ),
    );
}

/// The parameters and return of the written signature `ty` is, through a
/// union with `null`.
fn callable_sig_of(ty: TypeId, env: &Env<'_>) -> Option<(std::sync::Arc<[TypeId]>, TypeId)> {
    match env.interner.get(ty) {
        Ty::CallableSig { params, ret } => Some((params.clone(), *ret)),
        Ty::Union(members) => members.iter().find_map(|m| callable_sig_of(*m, env)),
        _ => None,
    }
}

/// Whether `e`'s runtime class is provably the called class — the whitelist
/// [`reject_static_return_of_another_class`] documents. A call through a
/// `callable(static)` parameter holds each `static` argument to it too
/// (`crate::expr::calls::check_call_through_static_callback`).
///
/// `scope` is the body's own, and `e` was checked in it already: a read under
/// `is static` is known by its span ([`crate::locals::LocalScope::read_the_called_class`]).
pub(crate) fn yields_the_called_class(
    e: &Expr,
    scope: &crate::locals::LocalScope,
    ctx: &Ctx<'_>,
    env: &Env<'_>,
) -> bool {
    match &e.kind {
        ExprKind::Variable(span) => {
            span_text(env.src, *span) == "$this" || scope.read_the_called_class(e.span)
        }
        ExprKind::PropertyAccess { .. } => scope.read_the_called_class(e.span),
        ExprKind::Paren(inner) => yields_the_called_class(inner, scope, ctx, env),
        ExprKind::Null => true,
        ExprKind::Ternary(parts) => parts.then.as_ref().is_some_and(|then| {
            yields_the_called_class(then, scope, ctx, env)
                && yields_the_called_class(&parts.else_, scope, ctx, env)
        }),
        ExprKind::ArrayLiteral(items) => items
            .iter()
            .all(|item| yields_the_called_class(&item.value, scope, ctx, env)),
        ExprKind::New {
            target: NewTarget::StaticTy,
            ..
        } => true,
        // A fresh `Core` collection with no arguments is empty, so it holds no
        // object of any class. Only a compiler-owned generic class takes
        // written type arguments.
        ExprKind::New {
            target: NewTarget::Name(_),
            type_args,
            args,
        } => !type_args.is_empty() && matches!(args, CallArgs::List(list) if list.is_empty()),
        ExprKind::StaticCall {
            class,
            method: MemberName::Ident(name),
            ..
        } if matches!(
            class,
            nvs_syntax::ast::ClassTarget::SelfTy(_)
                | nvs_syntax::ast::ClassTarget::StaticTy(_)
                | nvs_syntax::ast::ClassTarget::ParentTy(_)
        ) && forwards_the_called_class(span_text(env.src, *name), ctx, env) =>
        {
            true
        }
        ExprKind::MethodCall {
            object,
            method: MemberName::Ident(name),
            ..
        } if crate::expr::is_this_receiver(&object.expr(), env.src)
            && forwards_the_called_class(span_text(env.src, *name), ctx, env) =>
        {
            true
        }
        // `$db->queryAs<static>(...)` and every other `Core` member that builds
        // the class its type argument names: written `static`, that is the
        // called class ([`crate::expr_table::WrittenTypeArg::written_called_class`]).
        ExprKind::MethodCall { .. } | ExprKind::StaticCall { .. } => matches!(
            env.exprs.lookup(e.span),
            Some(crate::expr_table::ExprInfo::Call(call)) if call.written().written_called_class
        ),
        _ => false,
    }
}

/// Whether every element a `foreach` reads out of `subject`, of type
/// `subject_ty`, is the called class: `subject` is on E0741's list
/// ([`yields_the_called_class`]) and is an array or a generic `Core`
/// collection such as `Core\Db\Rows<T>`. Such a value holds only values the
/// list accepts, as `$db->queryAs<static>(...)` and an `array<static>` local
/// do. An object of the class itself is not one, because what it yields when
/// iterated is not the class.
pub(crate) fn elements_are_the_called_class(
    subject: &Expr,
    subject_ty: TypeId,
    scope: &crate::locals::LocalScope,
    ctx: &Ctx<'_>,
    env: &Env<'_>,
) -> bool {
    let collection = match env.interner.get(subject_ty) {
        Ty::Array(..) => true,
        // Only a compiler-owned generic class takes type arguments.
        Ty::Class(_, args) => !args.is_empty(),
        _ => false,
    };
    collection && yields_the_called_class(subject, scope, ctx, env)
}

/// Whether `name`, resolved from the enclosing class, itself returns `static`.
fn forwards_the_called_class(name: &str, ctx: &Ctx<'_>, env: &Env<'_>) -> bool {
    ctx.current_class
        .and_then(|c| crate::signatures::resolve_method_ref(c, name, env.signatures, env.graph))
        .is_some_and(|(_, sig)| sig.return_binds_static)
}

/// `rule:types/declaration`'s return slot, which every declaration fills but
/// the one that has no value to promise (`E0823`).
///
/// Asked ahead of [`check_method`]'s body gate rather than beside the lowering
/// below, because a declaration with no body is still a declaration a caller
/// reads: an abstract method and an interface member owe the slot on exactly
/// the terms a concrete one does. The constructor is the exception the rule
/// states — it answers with the instance, which is why
/// `E_CONSTRUCTOR_RETURN_CARRIES_A_VALUE` refuses a valued `return` in one —
/// and it is recognized here the same way [`check_method`] recognizes it for
/// `readonly`, from the name this declaration was written with.
///
/// **`__construct` is silent here too, and it is not a second constructor
/// name.** `nvs_syntax::casing` has already refused the spelling
/// (`E_LEGACY_CONSTRUCTOR_SPELLING`), and a PHP constructor arrives written
/// exactly one way — no return type, because PHP has no slot to write one in.
/// Asking its author for a `: void` on the same declaration they are about to
/// rename is an edit they would only undo, on the one path this diagnostic's
/// whole audience walks.
///
/// Reporting does not stop the body being checked. [`lower_optional_type`]
/// still answers `mixed` for the empty slot, so what follows is the check the
/// author would have got by writing `mixed` themselves, and one missing
/// annotation does not hide every other error in the body behind it.
fn check_return_type_is_written(m: &MethodMember, env: &mut Env<'_>) {
    let name = span_text(env.src, m.name);
    if m.return_type.is_some() || name == "constructor" || name == "__construct" {
        return;
    }
    let message = format!("`{name}` declares no return type");
    env.diags.report(
        Diagnostic::error(code::E_METHOD_RETURN_TYPE_REQUIRED, message)
            .with_primary(m.name, "no `: T` follows this declaration's parameters")
            .with_help(
                "every method declares its return type. Write `: void` when the body returns \
                 nothing, and `: never` when it always throws. Only a constructor has no \
                 return type",
            ),
    );
}

fn check_every_path_returns(m: &MethodMember, body: &Block, return_ty: TypeId, env: &mut Env<'_>) {
    if m.return_type.is_none() {
        return;
    }
    // The label is written only into a diagnostic, so a body whose every path returns builds no
    // text.
    let src = env.src;
    let name = span_text(src, m.name);
    let declared = m.return_type.as_ref().map_or(m.name, |t| t.span);
    check_body_exits(format_args!("`{name}`"), body, return_ty, declared, env);
}

/// `rule:types/declaration`'s promise read at both exits of one block body:
/// `E0739` where a path reaches the closing brace, `E0822` where a written
/// `return;` leaves with nothing in hand.
///
/// The two are one function because they are one promise — a non-`void`
/// declaration hands back a value **every** way out — and because every door a
/// body arrives through owes both: a method, a block-bodied `get` hook and a
/// block-bodied `fn` alike. `subject` is how the declaration is named back to
/// its author, already quoted, and `declared` is the span of the written type
/// the message points at.
///
/// Only the `E0739` half is an analysis. Whether a written `return;` is legal
/// is the declared type alone. The falling-off path is asked of `never` too:
/// a `never` body that reaches its end would come back to a caller that
/// [`crate::returns`]'s walk already treats as left, since a statement typed
/// `never` counts as an exit there. So that refusal is what keeps the walk
/// sound, and the help it gives names the exits a `never` body has.
pub(crate) fn check_body_exits(
    subject: impl std::fmt::Display,
    body: &Block,
    return_ty: TypeId,
    declared: Span,
    env: &mut Env<'_>,
) {
    // A return type that did not resolve has reported already, and no `return`
    // can be judged against it (`rule:types/one-mistake-reports-once`).
    if matches!(env.interner.get(return_ty), Ty::Void | Ty::Error) {
        return;
    }
    let mut valueless = Vec::new();
    crate::returns::for_each_valueless_return(&body.stmts, &mut |span| valueless.push(span));
    // The type is described only where a diagnostic names it.
    for span in valueless {
        let described = env.interner.describe(return_ty);
        env.diags.report(
            Diagnostic::error(
                code::E_VALUELESS_RETURN,
                format!("{subject} declares `{described}` but this `return` hands back nothing"),
            )
            .with_primary(span, "leaves with no value")
            .with_secondary(declared, "declared here")
            .with_help(
                "return a value here, or declare the return type `void`. A missing value is \
                 not converted to `null`",
            ),
        );
    }
    if block_always_exits(&body.stmts, env.exprs) {
        return;
    }
    let help = if matches!(env.interner.get(return_ty), Ty::Never) {
        "throw, call `exit`, or call a `never` function on that path — a `never` body never \
         comes back to its caller, so no path may reach its end"
    } else {
        "return a value on that path, throw an error, or declare the return type `void`. A \
         missing value is not converted to `null`"
    };
    let described = env.interner.describe(return_ty);
    env.diags.report(
        Diagnostic::error(
            code::E_MISSING_RETURN,
            format!("{subject} declares `{described}` but a path reaches the end of its body"),
        )
        .with_primary(closing_brace(body), "reached without returning")
        .with_secondary(declared, "declared here")
        .with_help(help),
    );
}

/// `rule:iteration/generators`'s frame lifetime, as a refusal: a generator declares no `inout $x`
/// parameter.
///
/// A by-reference parameter addresses a cell the **call site** stages, writes
/// back from and then drops — `nvs_ir::lower::call` owns that staging, and
/// what makes it sound is that the callee's frame dies first. A generator
/// inverts exactly that: calling one runs none of the body, it allocates the
/// state object and returns, so the staged cell is gone before the first
/// `advance()` and the parked frame would be addressing a slot of a call that
/// has already returned. There is no representation for it to keep instead —
/// copying the value in would silently stop being a reference, and the whole
/// observable point of `inout $x` is that the caller sees the writes.
///
/// So it is a shape the language does not have, refused where it is written.
/// Reported once per by-reference parameter, and only for a body that already
/// established itself as a generator, so an ordinary method's `inout $x` — which
/// lowers — is untouched.
fn check_generator_inout_params(m: &MethodMember, env: &mut Env<'_>) {
    for param in m.params.iter().filter(|p| p.inout) {
        let name = span_text(env.src, param.name).to_owned();
        env.diags.report(
            Diagnostic::error(
                code::E_GENERATOR_INOUT_PARAM,
                format!("a generator cannot take `{name}` as `inout`"),
            )
            .with_primary(param.name, "declared `inout` here")
            .with_help(
                "calling a generator does not run its body. The caller's variable can be gone \
                 before the body starts. Take the parameter without `inout`, and `yield` what \
                 the body computes from it",
            ),
        );
    }
}

/// `rule:iteration/generators`'s `T`, for a method whose body makes it a generator —
/// `None` for an ordinary method, and `None` (after a diagnostic) for a
/// generator whose declared return type is not an `Iterator<T>`.
fn generator_element(
    m: &MethodMember,
    body: &nvs_syntax::ast::Block,
    return_ty: crate::ty::TypeId,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> Option<crate::ty::TypeId> {
    if !nvs_syntax::ast::is_generator_body(body) {
        return None;
    }
    if let crate::ty::Ty::Class(qname, args) = env.interner.get(return_ty)
        && qname.short_name() == nvs_hir::interfaces::ITERATOR
        && qname.is_reserved_global_interface()
        && let Some(&elem) = args.first()
    {
        return Some(elem);
    }
    if env.interner.is_error(return_ty) {
        return Some(return_ty);
    }
    let got = env.interner.describe(return_ty);
    let span = m.return_type.as_ref().map_or(m.name, |t| t.span);
    let name = span_text(env.src, m.name);
    env.diags.report(
        Diagnostic::error(
            code::E_GENERATOR_RETURN_TYPE,
            format!("`{name}` contains `yield`, so it must return an `Iterator<T>`"),
        )
        .with_primary(span, format!("this declares `{got}`"))
        .with_help(
            "calling a generator does not run its body. The call returns an `Iterator<T>`, \
             and each `yield` gives one value of type `T`",
        ),
    );
    let _ = ctx;
    // Still a generator, with an unchecked element type: `mixed` accepts
    // every `yield` operand, so one wrong return type reports once instead of
    // once plus a stray-`yield` diagnostic per `yield` in the body.
    Some(env.interner.mixed())
}

#[cfg(test)]
mod tests {
    use nvs_diagnostics::{Diagnostics, SourceMap};
    use nvs_hir::CoreRoster;

    use crate::expr_table::ExprTypeTable;
    use crate::ty::TypeInterner;

    /// A class whose one method has an anonymous function.
    const BLOG: &str = "<?nvs\nclass Blog {\n    public static function title(): callable {\n        \
                        return fn() => 'Blog';\n    }\n}\n";

    /// A class whose method has two anonymous functions, which load before `BLOG`'s in one of
    /// the programs below.
    const SHOP: &str = "<?nvs\nclass Shop {\n    public static function both(): array {\n        \
                        return [fn() => 1, fn() => 2];\n    }\n}\n";

    /// The label of every anonymous function the check of `files` met, with `main.nvs` as the
    /// entry. Each file is written under a scratch folder named `case`.
    fn labels(case: &str, files: &[(&str, &str)]) -> Vec<String> {
        let dir = nvs_repo::scratch(case);
        for (name, text) in files {
            std::fs::write(dir.join(name), text).expect("write a file");
        }
        let mut map = SourceMap::new();
        let mut diags = Diagnostics::new();
        let entry = map.load(dir.join("main.nvs")).expect("load the entry");
        let stmts = nvs_syntax::parse_file(map.file(entry), &mut diags);
        let (module, files, _) =
            nvs_hir::resolve_program(entry, stmts, &mut map, CoreRoster::Trusted, &mut diags);
        let program: Vec<_> = files
            .iter()
            .map(|file| crate::ProgramFile {
                src: map.file(file.id),
                stmts: &file.stmts,
            })
            .collect();
        let mut interner = TypeInterner::new();
        let mut exprs = ExprTypeTable::new();
        crate::check_program(&program, &module, &mut interner, &mut exprs, &mut diags);
        assert!(!diags.has_errors(), "the program checks: {diags:?}");
        exprs
            .anon_fns()
            .map(|(class, _, _)| class.to_owned())
            .collect()
    }

    /// A file's record is reused in any load order, so its labels must not count the anonymous
    /// functions of the files that load before it.
    #[test]
    fn a_files_anonymous_functions_are_numbered_from_zero_whatever_loads_before_it() {
        let alone = labels(
            "anon-fn-alone",
            &[
                ("blog.nvs", BLOG),
                ("main.nvs", "<?nvs\nrequire './blog.nvs';\n"),
            ],
        );
        assert_eq!(alone, ["Blog$fn0"]);
        let mut after = labels(
            "anon-fn-after",
            &[
                ("blog.nvs", BLOG),
                ("shop.nvs", SHOP),
                (
                    "main.nvs",
                    "<?nvs\nrequire './shop.nvs';\nrequire './blog.nvs';\n",
                ),
            ],
        );
        after.sort();
        assert_eq!(after, ["Blog$fn0", "Shop$fn0", "Shop$fn1"]);
    }

    /// Outside a class, the label names the file, so two files' first anonymous functions are
    /// two classes even though each file numbers its own from zero.
    #[test]
    fn anonymous_functions_outside_a_class_in_two_files_are_two_classes() {
        let mut found = labels(
            "anon-fn-scripts",
            &[
                ("blog.nvs", "<?nvs\nvar $title = fn() => 'Blog';\n"),
                ("shop.nvs", "<?nvs\nvar $title = fn() => 'Shop';\n"),
                (
                    "main.nvs",
                    "<?nvs\nrequire './blog.nvs';\nrequire './shop.nvs';\n",
                ),
            ],
        );
        found.sort();
        found.dedup();
        assert_eq!(found.len(), 2, "two classes: {found:?}");
        assert!(
            found
                .iter()
                .all(|label| label.starts_with("Script$") && label.ends_with("$fn0")),
            "each file numbers its own from zero: {found:?}"
        );
    }

    use crate::read_guard::{Guarded, failures};

    /// The tables a file's walk reads, by file. A table whose methods are read from a sibling
    /// module counts a method of any visibility as a read.
    const TABLES_READ: [Guarded; 7] = [
        Guarded {
            file: "signatures.rs",
            table: "SignatureTable",
            heads: &["impl SignatureTable {"],
            every_method: false,
        },
        Guarded {
            file: "enums.rs",
            table: "EnumTable",
            heads: &["impl EnumTable {"],
            every_method: false,
        },
        Guarded {
            file: "consts.rs",
            table: "ConstTable",
            heads: &["impl ConstTable {"],
            every_method: false,
        },
        Guarded {
            file: "test_code.rs",
            table: "TestCode",
            heads: &["impl TestCode {"],
            every_method: true,
        },
        Guarded {
            file: "deprecated.rs",
            table: "Deprecations",
            heads: &["impl Deprecations {"],
            every_method: true,
        },
        Guarded {
            file: "retrieval.rs",
            table: "AttributeTable",
            heads: &["impl<'a> AttributeTable<'a> {"],
            every_method: true,
        },
        Guarded {
            file: "restrict.rs",
            table: "Restricted",
            heads: &["impl Restricted<'_> {"],
            every_method: true,
        },
    ];

    /// The calls that record through the signature table, which a table that reads it records
    /// its own reads with.
    const THROUGH: [&str; 2] = [".note_lookup(", "signatures.record_"];

    /// What a table builds or writes before any file is walked, which no walk reads.
    const BUILT: &str = "the table is built or written with it before any file is walked";

    /// What the fold of the language server's parts reads between two checks.
    const FOLDED: &str = "the fold of a file's part reads it between checks, and no walk does";

    /// The reads of a table that record nothing, each with its reason.
    const UNRECORDED: [(&str, &str, &str); 37] = [
        ("SignatureTable", "new", BUILT),
        ("SignatureTable", "over", BUILT),
        ("SignatureTable", "into_classes", BUILT),
        ("SignatureTable", "into_shared_classes", BUILT),
        ("SignatureTable", "seed_shared", BUILT),
        ("SignatureTable", "seed_class", BUILT),
        ("SignatureTable", "seed_readonly", BUILT),
        ("SignatureTable", "seed_implements", BUILT),
        ("SignatureTable", "seed_constants", BUILT),
        ("SignatureTable", "seed_extension", BUILT),
        ("SignatureTable", "seed_engine", BUILT),
        ("SignatureTable", "seed_requests", BUILT),
        ("SignatureTable", "seed_third_party_namespace", BUILT),
        ("SignatureTable", "record_narrowed", BUILT),
        (
            "SignatureTable",
            "secret_text",
            "read before the walk, and a file reads only the defaults its own text wrote",
        ),
        ("SignatureTable", "own_classes", FOLDED),
        ("SignatureTable", "uses_of", FOLDED),
        ("SignatureTable", "absorb", FOLDED),
        ("SignatureTable", "same_shape", FOLDED),
        ("SignatureTable", "replace", FOLDED),
        (
            "SignatureTable",
            "record_lookups",
            "starts the recording itself",
        ),
        (
            "SignatureTable",
            "take_lookups",
            "stops the recording itself",
        ),
        (
            "SignatureTable",
            "member_label",
            "the member's name has the same text whether or not it is declared",
        ),
        (
            "SignatureTable",
            "declared",
            "its one caller, `derive::record_codec_uses`, records the class, its property list \
             and each property it reads",
        ),
        (
            "SignatureTable",
            "core_secret_returns",
            "a `Core` declaration, which the binary fixes",
        ),
        (
            "SignatureTable",
            "is_third_party_source",
            "the loaded extension set is part of every file's key",
        ),
        ("EnumTable", "insert", BUILT),
        ("Deprecations", "insert", BUILT),
        (
            "TestCode",
            "is_empty",
            "a `true` only skips lookups, and each entry it skips is a call, a `new` or a constant \
             whose resolution recorded the same row when the walk checked it",
        ),
        (
            "Deprecations",
            "is_empty",
            "a `true` only skips lookups, and each entry it skips is a declaration whose \
             resolution recorded the same row when the walk checked it",
        ),
        (
            "AttributeTable",
            "scope_of",
            "the site came from a read that recorded its row",
        ),
        (
            "AttributeTable",
            "find_class_decl",
            "its symbol lookup records the class, and `class_decl` records the rest",
        ),
        (
            "Restricted",
            "replacements",
            "compiled before any file is walked, into an output nothing keeps",
        ),
        (
            "Restricted",
            "held_acts",
            "built with recording paused, and `record_reads` records what it read at each read",
        ),
        (
            "Restricted",
            "touches",
            "it reads the restriction entries, which every file's key hashes",
        ),
        (
            "Restricted",
            "touches_namespace",
            "it reads the restriction entries, which every file's key hashes",
        ),
        (
            "Restricted",
            "holding",
            "it reads the restriction entries, which every file's key hashes, and each \
             declaration through the class graph and the signature table, which record",
        ),
    ];

    /// A checker that reads a table without recording it keeps a stale answer in a stored
    /// output. So every read of a table records, or is on [`UNRECORDED`] with its reason.
    #[test]
    fn every_read_of_a_table_records() {
        let root = nvs_repo::path("crates/nvs-types/src");
        let found = failures(&root, &TABLES_READ, &THROUGH, &UNRECORDED);
        assert!(
            found.is_empty(),
            "record each read with `record_read`, or list the method with its reason:\n{}",
            found.join("\n")
        );
    }
}
