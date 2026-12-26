//! `rule:security/isolate-shares-nothing`'s two constructs — `spawn script … with(…)` and `await` — and what
//! each is typed as.
//!
//! Both arms compile, and so do both entry forms: `nvs_ir::lower`'s
//! `lower_spawn_script` and `lower_await` are the two `CoreCall`s they become.
//! All five of `rule:security/isolate-shares-nothing`'s options are checked
//! here, and what refuses is named where it is reported — a placement that is
//! neither `"worker"` nor `"here"` (`E0818`), a `limits:` key that is not a
//! sub-cap a program may narrow (`E0454`), and an operand that is neither a
//! path nor a static method (`E0802`). [`check_entry`] owns the operand rule
//! itself, [`check_spawn_script`] owns what each option is typed as, and
//! [`check_literal_args`] compares a literal `arguments:` map against a method
//! entry's parameters.
//!
//! **The operand rule has a second site and no second implementation.**
//! `rule:concurrency/an-upgrade-is-spawn-shaped` opens a persistent connection with `spawn script`'s operand, so a `Core`
//! row that marks a parameter
//! [`CoreTy::Entry`](nvs_stdlib::registry::CoreTy::Entry) reaches
//! [`entry_operand`] through [`check_core_isolate_call`] and gets the same
//! three outcomes with the construct's own name in them — as does `rule:security/secret-sinks-refuse`
//! 's refusal over what crosses beside it. That is why this module is the
//! home of two rules whose second caller is a member call rather than a
//! construct.
//!
//! `spawn script` answers with the handle class and `await` answers with the
//! shape below, which is what lets a program hear about the *rest* of a line it
//! wrote rather than only about the construct itself.
//!
//! That is also what makes `await`'s operand checkable, and it is checked:
//! `await 5` is an ordinary `E_TYPE_MISMATCH` naming `Core\Script\Handle`,
//! reported by [`check_expr`] against the expected type rather than by a rule
//! of this module's own. There is nothing else in the language that produces a
//! handle, so an operand that is not one cannot have come from a spawn.
//!
//! # The handle is a `Core` class and the result is a shape
//!
//! `$job = spawn script …;` and `$result = await $job;` are the two halves of
//! `rule:security/isolate-shares-nothing`'s § *Decision*, and they are answered by opposite mechanisms. One
//! fact decides both: **a `Core` instance has no property a program can reach**
//! — [`CoreTy::Instance`](nvs_stdlib::registry::CoreTy::Instance) is a class
//! whose members are called, and `CoreClass::slots` is a layout helper bodies
//! read by index, never source.
//!
//! - **The handle is a registered `Core` class**, `Core\Script\Handle` —
//!   [`nvs_stdlib::script`] is the row, and the one home of why it declares no
//!   members. It is exactly a value with no readable part: § *Failure is a value, not an
//!   exception* gives a program nothing to do with a handle but `await` it, and
//!   the property such a class cannot have is the property this one must not
//!   have. `Core\Task` beside `Core\Task\Channel<T>` is the same pairing
//!   already on disk, so `Core\Script::arguments()` (item 22) and this class sit
//!   together under `rule:classes/no-free-functions-or-constants` exactly as those two do.
//! - **The result is an `rule:types/shape-type` shape**, not a class. `$result->ok` is
//!   read on the next line, and a class read with `->` is the one thing this
//!   cannot be without new machinery in three crates — a property resolution
//!   against `CoreClass::slots` in this crate, a slot read in `nvs-ir`, and a
//!   per-slot type the registry has no spelling for. A shape needs none of it:
//!   `Core\Task::all` answers with one, [`ExprInfo::ShapeProperty`] records the
//!   read, and `nvs-ir` lowers that to a `SlotGet` today.
//!
//! ## What the shape is
//!
//! ```text
//! {ok: bool, value: mixed, output: Core\Html\Markup|Core\Cli\Text, error: ?{class: string, message: string}}
//! ```
//!
//! One field per member of `nvs_host::Completion`, which is the native half
//! of the same value and the reason the field set is this and not `rule:security/isolate-shares-nothing`'s
//! full table: `code`, `trace` and a limit breach's `error->limit` are named by
//! § *Failure is a value, not an exception* and are **item 22's**, together
//! with the top-level `return` contract that fills `value`. `rule:testing/debug-probes`'s
//! coverage data lands on the same shape later, and costs nothing structurally
//! — `rule:types/shape-type`'s width subtyping makes a field added to the answer
//! invisible to every call site that does not read it.
//!
//! `error` is nullable because the native half makes it `Some` exactly when
//! `ok` is false, which costs `rule:security/isolate-shares-nothing`'s own `$result->error->message` a `?->`
//! or a narrowing until the checker can read one off the `ok` test. That is the
//! honest type and the alternative is a shape whose fields are empty strings on
//! the success path, which is the state PHP's `errno`/`error_get_last` pair
//! already proves is read wrong.
//!
//! `output` is `Core\Html\Markup|Core\Cli\Text`. `rule:security/isolate-output-is-captured`
//! and `rule:security/capture-answers-the-carrier` make captured output the
//! *parent sink's* carrier — `Markup` under a request, `Cli\Text` everywhere
//! else — and which sink is in force is a property of the running process, not
//! of the compilation, so the static type is the union of the two and the
//! value is the one `Ctx::carrier` names when the result is built
//! (`nvs_stdlib::script`'s `result_of`). `echo $result->output` writes either
//! one unchanged, because a child's sink always has its parent's carrier; a
//! program that wants a `string` narrows with `is` and calls `text()`.
//!
//! ## What it costs
//!
//! **A shape has no methods, so `$result->valueOrThrow()` cannot exist.** A
//! terse form for a caller who wants the child's failure to propagate would be
//! `Core\Script::valueOrThrow($result)` — a static member on a class that exists
//! anyway — which is the ordinary way this language spells a verb
//! (`rule:classes/no-free-functions-or-constants`). It is not written yet, and
//! nothing else in `rule:security/isolate-failure-is-a-value` moves for it.
//!
//! Against that: no new checker or lowering machinery, one object of four slots
//! per awaited child either way, and a result whose fields are read with the
//! same two instructions an anonymous object's already are. Simplicity of the
//! language surface is in the ordering, and the machinery a class would need buys
//! nothing above it (`AGENTS.md` § *The priority ordering*).
//!
//! [`ExprInfo::ShapeProperty`]: crate::expr_table::ExprInfo::ShapeProperty

use nvs_diagnostics::{Diagnostic, Span, code};
use nvs_hir::QName;
use nvs_syntax::ast::{CallArgs, Expr, ExprKind, SpawnOption, SpawnOptionKey};

use crate::expr_table::{ArgSlot, ExprInfo};
use crate::locals::{Live, LocalScope};
use crate::ty::{ShapeField, Ty, TypeId};
use crate::{Ctx, Env};

use super::assign::{is_assignable, report_mismatch};
use super::{check_expr, reject_secret_crossing};

/// The construct's row in [`nvs_stdlib::registry::CONSTRUCT_CAPABILITIES`].
const SPAWN_SCRIPT: &str = "spawn script";

/// `spawn script <path> with(<options>)` — `rule:security/isolate-shares-nothing`'s isolate spawn.
///
/// Two checks that do not know about each other: [`check_entry`] on the
/// operand, and one pass over the options. The answer is [`script_handle`] on
/// every path, including the ones that reported — a construct with an honest
/// type reports the mistakes on the *other* lines too, and the one thing a
/// program can write with a handle is the one thing that has a type to check
/// it against.
///
/// # What each option is typed as
///
/// `arguments:` is the value that crosses and has no expected type, for the reason
/// the arm below gives. `output:` is the spelling that chooses a sink. The
/// three that narrow a child take the shapes their enforcement reads:
///
/// - **`limits:` is a shape of [sub-caps](SUB_CAP_SETTINGS)**, each optional,
///   because a spawn site narrows the ceilings it names and inherits the rest
///   (`rule:security/isolate-budget-is-the-trees`). A key that is not one of
///   them is `E0454` rather than an extra field `rule:types/shape-type`'s width
///   subtyping would accept: a misspelled ceiling that compiles is a narrowing
///   the program asked for and did not get, which is the failure the whole
///   option exists to prevent.
/// - **`grants:` is an `array<string>`** — capability names in the spelling
///   `nvs.toml` grants them under, which is the one spelling a reader has to
///   learn and the one the door already asks against
///   (`rule:security/capability-check-at-the-door`). What the names *mean* is
///   not a question this crate can answer: a deployment's overlay decides
///   which authorities exist, so a name is checked where it is asked for and
///   never here.
/// - **`on:` is a written placement**, checked by [`check_placement`] against
///   the two `rule:concurrency/on-worker-runs-the-child-on-another-core` names
///   rather than by an expected type, because `string` accepts every spelling
///   that is not one of them.
///
/// **The construct is held to its namespace's grant line.** `spawn script`
/// needs what [`nvs_stdlib::cap::construct_needs`] gives it, `script.spawn`,
/// in the path form and the method form alike, so a package with no
/// `script.spawn` on its line does not compile one
/// (`rule:security/script-spawn-capability`). `span` is the whole
/// construct's, which is where an optional capability's guard throws.
pub(crate) fn check_spawn_script(
    span: Span,
    path: &Expr,
    options: &[SpawnOption],
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let needs: Vec<_> = nvs_stdlib::cap::construct_needs(SPAWN_SCRIPT).collect();
    crate::capability::reject_ungranted(&needs, "`spawn script`", span, ctx, env);
    check_entry(path, live, scope, ctx, env);
    reject_secret_result(path, env);
    let string = env.interner.string();
    for opt in options {
        let expected = match opt.key {
            // The value that crosses. No expected type, because `rule:classes/graph-copy`'s
            // walk is what decides whether a given graph may cross and that is
            // a run-time question for everything a declared type does not
            // already settle.
            SpawnOptionKey::Arguments => None,
            SpawnOptionKey::Output => Some(string),
            SpawnOptionKey::Limits => Some(sub_caps(env)),
            SpawnOptionKey::Grants => Some(env.interner.array(string)),
            // Checked below, against the two placements rather than against a
            // type — see this function's own doc.
            SpawnOptionKey::On => None,
        };
        let ty = check_expr(&opt.value, expected, live, scope, ctx, env);
        match opt.key {
            // `rule:security/secret-sinks-refuse`'s second carrier. The bullet refuses a `secret` value at
            // the graph copy "for both its callers alike", so this is the same
            // refusal `Core\Serialize::encode` reports and not a spawn-specific
            // rule — `super::quals::reject_secret_crossing` owns the sentence, and
            // only the clause naming where the copy went differs.
            SpawnOptionKey::Arguments => reject_secret_crossing(
                &opt.value,
                ty,
                "`spawn script`'s `arguments:` copies it into a child whose arena this request \
                 cannot reach into",
                None,
                env,
            ),
            SpawnOptionKey::Limits => reject_unknown_sub_cap(ty, opt.span, env),
            SpawnOptionKey::On => check_placement(&opt.value, env),
            SpawnOptionKey::Grants | SpawnOptionKey::Output => {}
        }
    }
    let args = options
        .iter()
        .find(|opt| matches!(opt.key, SpawnOptionKey::Arguments))
        .map(|opt| &opt.value);
    check_literal_args(path, args, env);
    script_handle(env)
}

/// Refuses a method entry whose declared result contains a `secret`.
///
/// `await` gives the result as `value`, a `mixed`, which has no `secret`, so the
/// parent could print it. A script file needs no such check, because its
/// top-level `return` is checked against `mixed` where it is written. Neither
/// does an upgrade's entry, because nothing reads the result of a connection.
fn reject_secret_result(path: &Expr, env: &mut Env<'_>) {
    if !is_method_reference(path) {
        return;
    }
    let Some(ExprInfo::CallableRef(call)) = env.exprs.lookup(path.span) else {
        return;
    };
    let entry = call.label();
    let Some((_, sig)) =
        crate::signatures::resolve_method(&call.class, &call.method, env.signatures, env.graph)
    else {
        return;
    };
    let result = sig.return_ty;
    reject_secret_crossing(
        path,
        result,
        &format!("`spawn script` copies the result of `{entry}` to its parent as `mixed`"),
        Some(&format!(
            "declare a result for `{entry}` that has no `secret` value in it"
        )),
        env,
    );
}

/// `rule:security/isolate-shares-nothing`'s named-argument agreement, at compile time, between a
/// method entry and the `arguments:` map its spawn writes as a literal.
///
/// It asks what `nvs_stdlib::script`'s `entry_names_agree` asks at the spawn, and gets the same
/// answer: every parameter the entry declares is a key of the map, and the map has no key the
/// entry does not declare. A spawn with no `arguments:` passes no keys at all. A map is compared only
/// when every entry is `"name" => value`. A positional entry, a spread or a computed key leaves the
/// question to the spawn, which reports either mismatch when it runs.
///
/// One mistake is one diagnostic, as at a call: a key the entry does not declare is `E0486` at the
/// key, and only a map with none of those reports the parameters it leaves out, as `E0402`.
fn check_literal_args(path: &Expr, map: Option<&Expr>, env: &mut Env<'_>) {
    if !is_method_reference(path) {
        return;
    }
    let Some(ExprInfo::CallableRef(call)) = env.exprs.lookup(path.span) else {
        return;
    };
    let entry = call.label();
    let params = call.param_names.clone();
    let mut keys = Vec::new();
    if let Some(map) = map {
        let ExprKind::ArrayLiteral(items) = &map.kind else {
            return;
        };
        for item in items {
            let Some(key) = item.key.as_ref().filter(|_| !item.spread) else {
                return;
            };
            let ExprKind::Str(text) = key.kind else {
                return;
            };
            keys.push((
                crate::string_lit::cook_string_literal(env.src, text),
                key.span,
            ));
        }
    }
    let mut unknown = false;
    for (key, span) in &keys {
        if params.contains(key) {
            continue;
        }
        unknown = true;
        let declared = match &params[..] {
            [] => "It declares no parameters.".to_owned(),
            names => format!(
                "Its parameters are: {}.",
                names
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        env.diags.report(
            Diagnostic::error(
                code::E_UNKNOWN_ARG_NAME,
                format!("`{entry}` has no parameter named `{key}`"),
            )
            .with_primary(*span, "no such parameter")
            .with_help(format!(
                "`arguments:` gives each entry to the parameter with the same name. {declared}"
            )),
        );
    }
    if unknown {
        return;
    }
    let missing: Vec<String> = params
        .iter()
        .filter(|name| !keys.iter().any(|(key, _)| key == *name))
        .map(|name| format!("`{name}`"))
        .collect();
    if missing.is_empty() {
        return;
    }
    let (span, label) = match map {
        Some(map) => (map.span, "this map has no entry for it"),
        None => (path.span, "this spawn has no `arguments:`"),
    };
    env.diags.report(
        Diagnostic::error(
            code::E_ARITY_MISMATCH,
            format!(
                "`arguments:` has no entry for the parameter(s) {}",
                missing.join(", ")
            ),
        )
        .with_primary(span, label)
        .with_help(format!(
            "`{entry}` gets each argument from the `arguments:` entry with its name. \
             Add one entry for each parameter."
        )),
    );
}

/// `rule:security/isolate-shares-nothing`'s operand rule: the entry is a path **or** a static
/// method, decided syntactically at the spawn site, and nothing else is one.
///
/// Syntactically is the load-bearing word, and it is why this is a match on the
/// operand's shape before it is a question about its type. A
/// `Class::method` reference and a variable holding the callable that
/// reference produces have the same type and are not the same operand: the
/// first names a function the compiler can see, and the second names a value
/// whose provenance — and therefore whether it captures — is not knowable here.
/// A rule phrased over types could not tell them apart, and the qualifier that
/// would let it is the one that rule declines to add.
///
/// So there are three outcomes and each reports at most one diagnostic:
///
/// - **A path**, which is anything else, checked against `string` exactly as it
///   was before the method form existed. The assignability question is asked
///   here rather than by passing an expected type to [`check_expr`], because
///   this position accepts two unrelated shapes and an expected type is a claim
///   that it accepts one — a `callable` reaching a `string` parameter would
///   otherwise be reported as an ordinary mismatch, which describes half the
///   rule.
/// - **An `fn` literal or a `callable` value**, refused under
///   [`code::E_SPAWN_ENTRY_NOT_A_PATH_OR_METHOD`] with the way out that rule
///   names.
/// - **A method reference**, which is the specified form when the method is
///   `static` and is refused by [`reject_instance_method_entry`] when it is
///   not. It lowers to its own `Core` symbol (`nvs_ir::lower`'s
///   `lower_spawn_script`), carrying the entry's parameter names, and
///   `nvs_stdlib::script` binds `arguments:`'s entries to them by name. A literal
///   `arguments:` map is compared against those names by [`check_literal_args`].
fn check_entry(path: &Expr, live: &mut Live, scope: &LocalScope, ctx: &Ctx<'_>, env: &mut Env<'_>) {
    // Checked first and on every path: a typo *inside* the operand is worth
    // reporting whichever of the three it turns out to be, and with no expected
    // type for the reason above. A method reference is marked first, so that
    // an instance method is refused once, as `E0802` below.
    if is_method_reference(path) {
        env.spawn_entry_args.insert(path.span);
    }
    let ty = check_expr(path, None, live, scope, ctx, env);
    entry_operand(path, ty, "`spawn script`", env);
    // The path form is a path position
    // (`rule:programs/relative-paths-resolve-from-their-file`): a relative
    // literal names a script beside this file. A method reference is not a
    // string literal, so this records nothing for it.
    crate::paths::resolve_literal(path, env);
}

/// The rule itself, over an operand that has already been checked — the half
/// [`check_entry`] and [`check_core_entry_argument`] share.
///
/// Split out rather than duplicated because `rule:concurrency/an-upgrade-is-spawn-shaped` opens a connection
/// with `spawn script`'s operand, so the second site is the *same* rule and not a rule
/// like it: a reader who has seen `E0802` at a `spawn script` sees the same
/// three outcomes, the same labels and the same help at `Core\Socket::upgrade`,
/// with only the construct's name differing. `form` is that name, and it is the
/// only thing either caller contributes.
///
/// It takes the operand's type rather than checking the expression itself, so
/// the `Core` caller — where the argument has already been walked against the
/// parameter — reports nothing twice.
fn entry_operand(path: &Expr, ty: TypeId, form: &str, env: &mut Env<'_>) {
    if is_method_reference(path) {
        reject_instance_method_entry(path, form, env);
        return;
    }

    // `Ty::ShapeOfCallables` is a `Core` signature's spelling for "a shape of
    // callables answering this" (`crate::ty`), and `Ty::CallableSig` is a
    // callable whose signature is written out, so all three are the same
    // operand as far as this rule is concerned — none of them is a name the
    // spawn site can see through, and a written signature says how the value
    // is called rather than where its code came from.
    if matches!(
        env.interner.get(ty),
        Ty::Callable | Ty::ShapeOfCallables(_) | Ty::CallableSig { .. }
    ) {
        env.diags.report(refuse_entry(path.span, path, form));
        return;
    }

    let string = env.interner.string();
    if !is_assignable(ty, string, env.interner, env.graph, env.signatures) {
        report_mismatch(path.span, string, ty, env);
    }
}

/// Refuses a method reference whose method is not `static`.
///
/// The isolate calls its entry with no receiver, so an instance method would
/// run with `$this` naming no object and read whatever its slots contain. The
/// reference is resolved by the time this runs: [`check_expr`] recorded it as
/// [`ExprInfo::CallableRef`], and an unresolved one was reported there.
fn reject_instance_method_entry(path: &Expr, form: &str, env: &mut Env<'_>) {
    let Some(ExprInfo::CallableRef(call)) = env.exprs.lookup(path.span) else {
        return;
    };
    let Some((owner, sig)) =
        crate::signatures::resolve_method(&call.class, &call.method, env.signatures, env.graph)
    else {
        return;
    };
    if sig.is_static {
        return;
    }
    let method = &call.method;
    env.diags.report(
        Diagnostic::error(
            code::E_SPAWN_ENTRY_NOT_A_PATH_OR_METHOD,
            format!("a {form} entry is a path or a static method"),
        )
        .with_primary(path.span, format!("`{owner}::{method}` is not `static`"))
        .with_help(format!(
            "declare `{method}` as `static`. The script starts with no objects, so there is no \
             object to call the method on"
        )),
    );
}

/// A `Core` member that **opens an isolate** — one whose registry row marks a
/// parameter [`CoreTy::Entry`](nvs_stdlib::registry::CoreTy::Entry), which is
/// `rule:concurrency/an-upgrade-is-spawn-shaped`'s `Core\Socket::upgrade` and
/// `rule:concurrency/two-doors-one-isolate`'s `Core\Sse::upgrade`.
///
/// The hook [`super::calls::infer_static_call`] reaches after the target has
/// resolved, beside the other refusals over a `Core` call's own arguments.
/// **Which parameter is an entry is read off the row**, never off a roster kept
/// here: `nvs_stdlib::registry::entry_parameter` is the one home of that
/// question, and a member that opens an isolate is checked by declaring the
/// mark. A row marking an *instance* parameter would go unchecked, which is why
/// `nvs-stdlib` holds the marked rows to static ones rather than this function
/// growing a second call site for a member that does not exist.
///
/// **Two rules, because such a call is two things.** The entry takes `rule:security/isolate-shares-nothing`'s
/// operand rule, [`entry_operand`]'s. Every *other* argument is what crosses
/// into the child, so it takes `rule:security/secret-sinks-refuse`'s refusal at the graph copy —
/// [`reject_secret_crossing`], the same one `spawn script`'s `arguments:` reaches
/// from [`check_spawn_script`], with only the clause naming the carrier
/// differing. The mark identifies the member for both: an isolate opener is
/// what a row declaring an entry *is*, so the second rule needs no second
/// mark, and a `Core\Socket::upgrade` whose `arguments:` quietly carried a `secret`
/// where the sibling construct refuses one would be a hole in a boundary
/// rather than a missing convenience.
///
/// The entry's declared type is `mixed`, so nothing below the argument walk can
/// tell what filled it — the written expression is the last place the shape is
/// still visible, exactly as it is for [`reject_secret_crossing`]'s carriers.
/// The mapping is the call's own [`ArgSlot`]s rather than a position, because a
/// `name:` argument fills the entry as surely as a positional one and a `...`
/// spread fills no single parameter at all.
///
/// **The narrowings are `spawn script`'s, read by the parameter's name.**
/// `rule:concurrency/an-upgrades-options-are-spawn-scripts` gives an upgrade
/// `limits`, `grants` and `on` with `spawn script`'s meaning, so the argument
/// filling `limits` is checked against [`sub_caps`] and
/// [`reject_unknown_sub_cap`], and the one filling `on` by
/// [`check_upgrade_placement`]. `grants` is typed by its row. None of the
/// three crosses into the child as a value, so none takes the crossing
/// refusal.
pub(crate) fn check_core_isolate_call(
    qname: &QName,
    member: &str,
    args: &CallArgs,
    arg_types: &[TypeId],
    slots: &[ArgSlot],
    env: &mut Env<'_>,
) {
    let owner = qname.as_str();
    let Some(index) = nvs_stdlib::registry::entry_parameter(owner, member) else {
        return;
    };
    let CallArgs::List(list) = args else {
        return;
    };
    let names = nvs_stdlib::registry::class(owner)
        .and_then(|class| class.members().find(|row| row.name == member))
        .map_or(&[][..], |row| row.names);
    let form = format!("`{owner}::{member}`");
    let carrier =
        format!("{form} copies it into a root isolate whose arena this request cannot reach into");
    for ((arg, &ty), &slot) in list.iter().zip(arg_types).zip(slots) {
        let name = match slot {
            ArgSlot::Param(at) => names.get(at).copied(),
            _ => None,
        };
        if slot == ArgSlot::Param(index) {
            entry_operand(&arg.value, ty, &form, env);
            continue;
        }
        match name {
            Some("limits") => {
                let expected = sub_caps(env);
                if !is_assignable(ty, expected, env.interner, env.graph, env.signatures) {
                    report_mismatch(arg.value.span, expected, ty, env);
                }
                reject_unknown_sub_cap(ty, arg.value.span, env);
            }
            Some("on") => check_upgrade_placement(&arg.value, &form, env),
            Some("grants") => {}
            _ => reject_secret_crossing(&arg.value, ty, &carrier, None, env),
        }
    }
}

/// An upgrade's `on:`: [`check_placement`]'s rule, with one of its two words.
///
/// A connection's socket or event stream belongs to the core that accepted it,
/// so the connection runs there and `"here"` is the only placement it has.
/// `"worker"` is refused where it is written, never accepted and dropped: a
/// program that wrote it would read a placement it did not get.
fn check_upgrade_placement(value: &Expr, form: &str, env: &mut Env<'_>) {
    if let ExprKind::Str(span) = value.kind {
        let written = crate::string_lit::cook_string_literal(env.src, span);
        if written == "here" {
            return;
        }
        if written == "worker" {
            env.diags.report(
                Diagnostic::error(
                    code::E_SPAWN_PLACEMENT_UNKNOWN,
                    format!("{form} cannot run its connection on another core"),
                )
                .with_primary(value.span, "a connection runs on the core that accepted it")
                .with_help(
                    "the client's connection belongs to this core, so the script runs here. \
                     Remove `on:`, or write `on: \"here\"`",
                ),
            );
            return;
        }
    }
    check_placement(value, env);
}

/// Whether the operand is `Class::method` — the reference
/// `rule:security/isolate-shares-nothing` accepts,
/// and not a call.
///
/// [`CallArgs::MethodRef`] is the parser's mark for the literal `(...)`
/// argument list, so this is the written shape and not a type test: a
/// `Class::method()` with an empty argument list is an ordinary static call
/// whose *result* is the operand, and it takes the path branch as any other
/// expression does.
fn is_method_reference(path: &Expr) -> bool {
    matches!(
        &path.kind,
        ExprKind::StaticCall {
            args: CallArgs::MethodRef,
            ..
        }
    )
}

/// The refusal for the two spellings `rule:security/isolate-shares-nothing` names as forbidden,
/// which differ only in whether there is a mechanical way out.
///
/// An `fn` literal has one — name it — and the diagnostic says so, because an
/// anonymous function captures the variables around it and an isolate shares
/// only compiled code. A variable has none to offer: what it holds is not
/// visible here, so the help can only name the two forms that are. The help
/// names only forms the parser accepts.
///
/// `form` names the construct the entry was written for and is the only part
/// either site contributes — see [`entry_operand`]. The help below says "here"
/// rather than "at the spawn site" for the same reason: the rule is that the
/// entry is written where it is used rather than carried to it, which is as
/// true of a call's argument as of a `spawn script`'s operand.
fn refuse_entry(span: Span, path: &Expr, form: &str) -> Diagnostic {
    let diag = Diagnostic::error(
        code::E_SPAWN_ENTRY_NOT_A_PATH_OR_METHOD,
        format!("a {form} entry is a path or a static method"),
    );
    if matches!(path.kind, ExprKind::Fn(_)) {
        diag.with_primary(span, "this is an anonymous function")
            .with_help(
                "write a `static` method and use `Class::method` as the entry. \
                 An anonymous function can capture the variables around it, \
                 and an isolate shares only compiled code",
            )
    } else {
        diag.with_primary(span, "this is a `callable`").with_help(
            "write the entry here: a path, or `Class::method`. \
             A `callable` in a variable can capture variables, \
             and an isolate shares only compiled code",
        )
    }
}

/// The `[limits]` keys a spawn site may narrow, written as `nvs.toml` writes
/// them — `memory: "64M"`, `cpu_time: "2s"`.
///
/// The `Runtime`-class directives of that block (`nvs_config::directive`) and
/// no others: those are the ceilings a request may already set for itself, and
/// `limits:` asks the same question one level down, against what the tree has
/// left (`rule:security/isolate-budget-is-the-trees`). A `System` key —
/// `limits.max_script_depth`, the fatal reserves — is the operator's, and a
/// program narrowing the ceiling that exists to bound it is the direction that
/// class refuses.
///
/// One spelling rather than two: a size and a duration are strings here because
/// they are strings in the file the same value is configured in, so the
/// enforcement half reads either through `nvs_config`'s own parser rather than
/// growing a second one for the numbers a spawn site writes.
const SUB_CAP_SETTINGS: [&str; 4] = ["cpu_time", "max_output", "memory", "wall_time"];

/// The sub-caps of [`SUB_CAP_SETTINGS`]' block that are a plain count, and so
/// are written as an `int`.
const SUB_CAP_COUNTS: [&str; 1] = ["max_tasks"];

/// The two placements `rule:concurrency/on-worker-runs-the-child-on-another-core`
/// names, in the spelling `on:` takes.
const PLACEMENTS: [&str; 2] = ["here", "worker"];

/// `limits:`'s expected type: every sub-cap, each optional.
///
/// Optional because a spawn narrows the ceilings it names and inherits the
/// rest — a required field would make `{ memory: "64M" }` mean "and no bound on
/// anything else", which is the opposite of what a sub-cap is.
fn sub_caps(env: &mut Env<'_>) -> TypeId {
    let string = env.interner.string();
    let int = env.interner.int();
    let mut fields: Vec<ShapeField> = SUB_CAP_SETTINGS
        .iter()
        .map(|name| optional_field(name, string))
        .collect();
    fields.extend(SUB_CAP_COUNTS.iter().map(|name| optional_field(name, int)));
    env.interner.shape(fields)
}

/// One field of [`sub_caps`]' shape.
fn optional_field(name: &str, ty: TypeId) -> ShapeField {
    ShapeField {
        name: name.to_owned(),
        ty,
        required: false,
    }
}

/// The half [`sub_caps`] cannot express: a key that is not a sub-cap at all.
///
/// `rule:types/shape-type`'s width subtyping accepts a field the target does
/// not name, which is right for a shape and wrong for this option — a
/// `{ memmory: "64M" }` that compiles is a ceiling the program asked for and did
/// not get. So the written shape's own field names are read back and the extras
/// refused, which is [`code::E_UNKNOWN_OPTION`]'s own reading of a bag: a
/// misspelled key that is silently ignored is what that code exists for.
fn reject_unknown_sub_cap(ty: TypeId, span: Span, env: &mut Env<'_>) {
    let Ty::Shape(fields) = env.interner.get(ty) else {
        return;
    };
    let unknown: Vec<String> = fields
        .iter()
        .filter(|field| !is_sub_cap(&field.name))
        .map(|field| field.name.clone())
        .collect();
    for name in unknown {
        env.diags.report(
            Diagnostic::error(
                code::E_UNKNOWN_OPTION,
                format!("`{name}` is not a limit a spawn site can narrow"),
            )
            .with_primary(span, "no sub-cap of this name")
            .with_help(format!("the sub-caps are: {}", sub_cap_list())),
        );
    }
}

/// Whether `name` is one of the two lists above.
fn is_sub_cap(name: &str) -> bool {
    SUB_CAP_SETTINGS.contains(&name) || SUB_CAP_COUNTS.contains(&name)
}

/// Every sub-cap, for the help text — the list a program reads instead of the
/// directive table, since what is narrowable here is a subset of that table.
fn sub_cap_list() -> String {
    SUB_CAP_SETTINGS
        .iter()
        .chain(SUB_CAP_COUNTS.iter())
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `on:`'s rule: the placement is one of two words, **written here**.
///
/// A written word rather than a `string` value, because the placement decides
/// which scheduler starts the child and is decided once, where the spawn is
/// (`rule:concurrency/on-worker-runs-the-child-on-another-core`). A computed
/// one would have to be read at run time, where the only answer to a spelling
/// nobody declared is a spawn that fails for a reason the program could have
/// been told about here; two spawns under an `if` say the same thing with the
/// question asked at compile time.
///
/// The refusal is this code and not a mismatch against a union of the two
/// literals, for [`entry_operand`]'s reason in a smaller key: naming an
/// expected type claims the position accepts values of it, and this one accepts
/// two words.
fn check_placement(value: &Expr, env: &mut Env<'_>) {
    let diag = if let ExprKind::Str(span) = value.kind {
        let written = crate::string_lit::cook_string_literal(env.src, span);
        if PLACEMENTS.contains(&written.as_str()) {
            return;
        }
        Diagnostic::error(
            code::E_SPAWN_PLACEMENT_UNKNOWN,
            format!("`{written}` is not a placement"),
        )
        .with_primary(value.span, "no core is named this")
    } else {
        Diagnostic::error(
            code::E_SPAWN_PLACEMENT_UNKNOWN,
            "a placement is written at the spawn site",
        )
        .with_primary(
            value.span,
            "this is a value rather than one of the two words",
        )
    };
    env.diags.report(diag.with_help(
        "`on: \"worker\"` starts the child on another core and `on: \"here\"` starts it on \
         this one, which is what a spawn without the option does. A placement a program \
         computes is two spawns under an `if`",
    ));
}

/// `await <operand>` — the prefix half of the same surface, checked in the
/// same shape.
///
/// Its operand is checked first, and **against [`script_handle`]**: `await
/// $handel` is an undefined variable whether or not the construct compiles,
/// and `await 5` is a value that no `spawn script` produced. That second one is
/// reported by [`check_expr`] itself, naming the expected class — this module
/// adds no rule of its own for it, because there is nothing about the mismatch
/// that a declared parameter of the same type would not already say.
///
/// The answer is [`script_result`] whether or not the operand checked out: a
/// program that reads `$result->ok` hears about a `string` binding on the next
/// line rather than only about `await` itself.
pub(crate) fn check_await(
    operand: &Expr,
    live: &mut Live,
    scope: &LocalScope,
    ctx: &Ctx<'_>,
    env: &mut Env<'_>,
) -> TypeId {
    let handle = script_handle(env);
    check_expr(operand, Some(handle), live, scope, ctx, env);
    script_result(env)
}

/// `Core\Script\Handle`, interned: the class a spawn answers with and the only
/// type an `await` accepts.
///
/// Named through [`nvs_stdlib::script::HANDLE_NAME`] rather than written out,
/// because the registry row and this are the two halves of one name.
/// [`crate::core_lib`]'s `seed` has already put the class in the very table
/// [`TypeInterner::class`](crate::ty::TypeInterner::class) reads, so nothing
/// here registers anything — a `Core` instance type is an ordinary class type
/// from the moment its row exists.
pub(crate) fn script_handle(env: &mut Env<'_>) -> TypeId {
    env.interner
        .class(QName::parse(nvs_stdlib::script::HANDLE_NAME))
}

/// `rule:security/isolate-shares-nothing`'s `ScriptResult`, interned: the shape this module's doc decides on,
/// with one field per member of the native `Completion` that fills it.
pub(crate) fn script_result(env: &mut Env<'_>) -> TypeId {
    let bool_ty = env.interner.bool_ty();
    let mixed = env.interner.mixed();
    let string = env.interner.string();
    let failure = env.interner.shape(vec![
        ShapeField::required("class".to_owned(), string),
        ShapeField::required("message".to_owned(), string),
    ]);
    let null = env.interner.null();
    let maybe_failure = env.interner.make_union([failure, null]);
    let markup = env
        .interner
        .class(QName::parse(nvs_stdlib::html::MARKUP_NAME));
    let text = env.interner.class(QName::parse(nvs_stdlib::cli::NAME));
    let output = env.interner.make_union([markup, text]);
    env.interner.shape(vec![
        ShapeField::required("ok".to_owned(), bool_ty),
        ShapeField::required("value".to_owned(), mixed),
        ShapeField::required("output".to_owned(), output),
        ShapeField::required("error".to_owned(), maybe_failure),
    ])
}
