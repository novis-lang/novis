//! `nvs meta --json` — the `Core` registry as JSON, for a consumer outside
//! the build.
//!
//! `rule:tooling/meta-json`
//! is the contract, and this command owns it: every class in
//! [`nvs_stdlib::registry::CLASSES`], every member — static ones first, then
//! instance ones — with the `$name` each of its positional parameters is
//! callable by under `names` (`rule:core-api/shape-rules`
//! R2) and, for a member whose row carries a
//! [`MethodDoc`], its reference card under a `doc` key; every constant of the
//! class beside its members, with its one-sentence card as its `doc`; the
//! class's own card, its `short` alone, under the class's `doc` key; and,
//! top-level beside `classes`, every enum in
//! [`nvs_stdlib::registry::ENUMS`] with its [`EnumDoc`] — top-level because
//! that roster is, an enum having no owner class in the registry. A consumer
//! ignores fields it does not know, so a field may be added here without
//! breaking one; a field may not be renamed or moved.
//!
//! **The built-in components' classes and enums follow the registry's** in the
//! same two rosters (`rule:packaging/the-first-party-components-are-built-in`),
//! because a program calls `Novis\Image\Image::open` exactly as it calls a
//! `Core` member and a consumer — the proofs roster, `nvs agent` — has no
//! reason to tell them apart by where they sit. They are read from the
//! components' manifests and Novis source halves, never compiled: a manifest
//! method is a `static` member whose card is its `help`, a manifest enum's
//! card is its `help`, and a source class is the program half's shape over
//! its public members, its cards the `///` runs. See [`builtin_json`].
//! A component's manifest class is its engine, which a program never calls
//! (`rule:packaging/a-components-engine-class-is-internal`), so it carries
//! `"internal": true`, and so does a manifest enum or a source class's type
//! alias that no public signature reaches. A consumer that publishes features — the proofs roster, the
//! website — leaves both out.
//!
//! ## What is omitted, and why
//!
//! A row with no documentation has **no `doc` key at all** — a shape the
//! registry's own `every_registry_row_carries_a_reference_card` forbids a
//! shipped row, but that a consumer reading an older toolchain still
//! meets — and a documented row's `short`/`return` strings and
//! `params`/`shape`/`errors`/`cases` arrays appear **only when non-empty** — a
//! class with no constants has no `constants` key either, and a member that
//! throws nothing has no `errors`. That is `rule:core-api/field-wise-precedence` made
//! mechanical: the registry spells "not written yet" as the empty value, and a
//! consumer must be able to tell that apart from "written, and empty" without
//! learning the convention — an absent key is the one spelling that needs no
//! explanation. The website's Core reference, which `bun nv render --website`
//! writes, is the consumer.
//!
//! ## The signature half, and the tables beside the registry
//!
//! A row is **signature** as well as documentation, and the website's
//! one-file reference `/llms-full.txt` is built from this
//! command alone, so that a member's types never have to be scraped out of
//! prose. Every member therefore also carries `kind` (`static` or
//! `instance`), `signature` ([`signature`]'s rendering of the row,
//! `length(string $s): uint`), `params` with each positional parameter's
//! type, qualifier and default, `options` for a trailing bag, and `returns`;
//! a class carries `typeParams` and `constructor` when it has them, a
//! constant its `type` and `value`. Beside `classes` and `enums` sit the
//! rosters declared outside the registry's own class table: `exceptions`
//! ([`nvs_hir::errors::TREE`]), `interfaces`
//! ([`nvs_hir::interfaces::RESERVED`], then
//! [`nvs_stdlib::registry::CONTRACTS`] with their cards, the contracts each
//! `extends` and their `members` in a class member's shape), `attributes`
//! ([`nvs_types::derive::ATTRIBUTES`]), `directives`
//! ([`nvs_config::DIRECTIVES`]), `settable`
//! ([`nvs_config::settable::SETTABLE`]) and `capabilities`
//! ([`nvs_stdlib::registry::CAPABILITIES`]). Each is a table already, so this
//! is one `map` per roster and no second home for any of them.
//!
//! `capabilities` is a roster rather than a field on each member row, and
//! `rule:security/capability-declaration-is-one-table` is why: what this
//! runtime can do to a machine stays one screen of one file, so a consumer
//! wanting a member's capability beside its card joins the two rosters on
//! `(class, member)` at render time. Emitting the table here is what makes
//! that join possible outside the binary at all — the table is `nvs-stdlib`'s
//! and a consumer of this document has no other way to read it.
//!
//! `constructs` is the same table's second half,
//! [`nvs_stdlib::registry::CONSTRUCT_CAPABILITIES`]: each language construct
//! that reaches a door, such as `spawn script`, and the capability it needs.
//! It has no class to join on, so it is a roster of its own.
//!
//! `optionCapabilities` is [`nvs_stdlib::registry::OPTION_CAPABILITIES`]: each
//! option that makes a call need one more capability, such as `tlsVerify`. It
//! is joined on the option's name.
//!
//! `needsNone` is [`nvs_stdlib::registry::NEEDS_NONE`]: each class none of
//! whose members reaches a door, with the reason. Every `Core` class is in
//! `capabilities` or here, so the two together answer what any class can reach.
//!
//! ## The program half
//!
//! `rule:tooling/meta-json-takes-a-program` adds one optional argument, and it
//! adds exactly one key: an entry point puts that program's own declarations
//! under `program`, and the registry half above is untouched, so the
//! no-argument form is byte-identical to what it printed before the argument
//! existed. That is the whole seam — one input added to one document, never a
//! fork — and it is what lets `bun nv reference` and the website's Core
//! reference stay renderers rather than sources
//! (`rule:tooling/one-json-several-renderers`).
//!
//! The program half is the *program*, not the file: [`crate::front_end_stored`]
//! parses, resolves and type-checks the whole `require`/`autoload` graph, checking
//! again only the files whose records in the store moved, and
//! every file it reached contributes its declarations in the order it was
//! loaded. A program that does not check prints nothing and exits non-zero,
//! for the reason `nvs check` does — a document over declarations the compiler
//! refused would document a program that does not exist.
//!
//! Its shape mirrors the registry's rather than inventing one: `classes` and
//! `interfaces` each carry `members` and `constants`, `enums` carry `cases`,
//! and `types` carries the type each alias stands for. A method carries
//! `params` with each parameter's `type` and `returns`, and a property its
//! `type`, beside `signature`, so a consumer that generates types never parses
//! a signature. Every type there is the source text, as a constant's `type` is. A `Core` class carries
//! a `types` of the same shape, from [`nvs_stdlib::registry::ALIASES`]. A body owning
//! aliases carries a `types` of its own, the same card shape under the same
//! key, each named `Owner::Name` as a program reaches it
//! (`rule:types/type-alias`) — never beside `members`, which an alias is not
//! one of: it has no value, no visibility and no runtime existence. A declaration's
//! `doc` is the `///` run above it: its prose under `short`, the key the
//! registry's card already spells prose with, and its two tags as `see` and
//! `example` lists (`rule:tooling/doc-comment-tags-are-closed-and-checked`). The
//! omission rule is the registry's, key for key: a declaration with no `///`
//! has no `doc`, and no array is ever emitted empty.
//!
//! An `extend` block is a row of its own under `blocks`, never one of
//! `classes`: it declares no type. Its row carries `kind: "extend"`, its own
//! qualified `name`, the fully qualified `target` it adds members to, and the
//! body keys a class row carries, so a renderer reads an added member as it
//! reads a declared one. [`crate::agent`] indexes each added member under its
//! target's name.
//!
//! A class names its lineage the way the registry's exception tree names a
//! `parent`, but in the words a program writes: `extends` is its parent class
//! and `implements` its interfaces, and an interface's `extends` is the list of
//! interfaces it extends. Each is fully qualified, resolved through the file's
//! namespace and `use` imports by the same function the compiler resolves it
//! with, so a renderer never has to know which file the name was written in.
//!
//! One key has no registry counterpart: a member carries its `visibility`,
//! because a `Core` member is public or it is not in the registry while a
//! program's is whatever it was written as. It is always present rather than
//! omitted when unwritten — a member has a visibility even where it spelled
//! none — and it is what lets [`crate::doc`] render the surface a package's
//! reader can reach rather than every helper behind it. See [`visibility`].
//!
//! Built and written as JSON rather than as text through the `serde_json`
//! this crate already carries for `rule:routing/api-document-is-generated-from-the-route-table`'s document; the workspace manifest
//! owns why this crate and not another.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nvs_diagnostics::{Diagnostics, SourceFile, SourceMap, Span};
use nvs_hir::QName;
use nvs_stdlib::registry::{
    CAPABILITIES, CLASSES, CONSTRUCT_CAPABILITIES, Const, CoreAlias, CoreClass, CoreConst,
    CoreEnum, CoreMethod, CoreOption, CoreTy, ENUMS, EnumDoc, ErrorDoc, MethodDoc, NEEDS_NONE,
    OPTION_CAPABILITIES, ParamDoc, Qual, TextOrigin, aliases_of, class_type_params, constructor_of,
};
use nvs_syntax::ast::{
    ClassDecl, ClassMember, ClassMemberKind, ConstMember, DocComment, DocTagKind, EnumDecl,
    ExtendDecl, InterfaceDecl, MethodMember, Modifier, Name, Param, PropertyMember, Stmt, StmtKind,
    TypeAliasDecl,
};
use nvs_syntax::doc_target::DocTarget;
use rustc_hash::FxHashMap;
use serde_json::{Map, Value, json};

use crate::openapi::Schemas;

/// Print the `Core` registry — every class and member, with each
/// documented member's reference card — and, given an entry point, that
/// program's own declarations beside it.
///
/// `--json` is required for the reason `build --openapi` is: a `meta`
/// with nothing named would succeed having printed nothing, and the flag
/// is how a second format joins without changing what this one means.
// The shape is `rule:tooling/meta-json`'s and this command owns it.
#[derive(clap::Args)]
pub(crate) struct Args {
    /// Write the registry as JSON to standard output.
    // Required and then read by nothing: JSON is the only format there is.
    #[arg(long, required = true)]
    json: bool,
    /// A program's entry point, whose own declarations join the registry
    /// under a `program` key. Omitted, the document is the registry alone.
    // `rule:tooling/meta-json-takes-a-program`: without an entry the
    // document is byte-identical to what it was before this argument
    // existed.
    entry: Option<PathBuf>,
}

impl Args {
    /// Runs `nvs meta` with the arguments clap parsed.
    pub(crate) fn run(self) -> ExitCode {
        run(self.entry.as_deref())
    }
}

/// Prints the registry — and, with an entry point, the program's declarations
/// beside it — and returns success.
///
/// The registry half cannot fail: every value is a compile-time constant of
/// `nvs-stdlib`, and serializing a tree of strings does not error. The program
/// half is the front end's exit code when the program does not check, and
/// nothing is printed then.
pub(crate) fn run(entry: Option<&Path>) -> ExitCode {
    let document = match entry {
        Some(entry) => match program_document(entry) {
            Ok(document) => document,
            Err(code) => return code,
        },
        None => document(),
    };
    println!("{document}");
    ExitCode::SUCCESS
}

/// The document [`run`] would print for `entry`, as a value.
///
/// `nvs doc` renders *this* rather than deriving anything of its own, which is
/// `rule:tooling/one-json-several-renderers` held from inside the binary: the
/// renderer shipped here reads the same document a consumer outside it does,
/// so a page can never say something `nvs meta --json` did not.
pub(crate) fn program_document(entry: &Path) -> Result<Value, ExitCode> {
    let checked = crate::front_end_stored(entry)?;
    let mut document = document();
    document
        .as_object_mut()
        .expect("the document is an object")
        .insert("program".into(), program_json(&checked));
    Ok(document)
}

/// The whole document — `rule:tooling/meta-json`'s outermost object.
///
/// Separate from [`run`] so the tests below can assert on it without
/// capturing standard output, and reachable from [`crate::agent`], which
/// renders this document rather than reading the registry a second time
/// (`rule:tooling/one-json-several-renderers`).
pub(crate) fn document() -> Value {
    nvs_footprint::every_class();
    nvs_footprint::every_card();
    let (builtin_classes, builtin_enums) = builtin_json();
    let cards = crate::agent::config_cards();
    json!({
        "classes": CLASSES.iter().map(class_json).chain(builtin_classes).collect::<Vec<_>>(),
        "enums": ENUMS.iter().map(enum_json).chain(builtin_enums).collect::<Vec<_>>(),
        "exceptions": nvs_hir::errors::TREE.iter().map(exception_json).collect::<Vec<_>>(),
        "interfaces": nvs_hir::interfaces::RESERVED
            .iter()
            .map(interface_json)
            .chain(nvs_stdlib::registry::CONTRACTS.iter().map(contract_json))
            .collect::<Vec<_>>(),
        "attributes": nvs_types::derive::ATTRIBUTES.iter().map(|name| Value::from(*name)).collect::<Vec<_>>(),
        "autoload": nvs_types::autoload_features::FEATURE_DOCS.iter().map(autoload_feature_json).collect::<Vec<_>>(),
        "directives": nvs_config::DIRECTIVES.iter().map(|row| directive_json(row, &cards)).collect::<Vec<_>>(),
        "settable": nvs_config::settable::SETTABLE.iter().map(|row| json!({ "key": row.key, "how": row.how.name() })).collect::<Vec<_>>(),
        "capabilities": CAPABILITIES.iter().map(capability_json).collect::<Vec<_>>(),
        "constructs": CONSTRUCT_CAPABILITIES.iter().map(construct_json).collect::<Vec<_>>(),
        "optionCapabilities": OPTION_CAPABILITIES.iter().map(|(option, _, cap)| json!({ "option": option, "capability": cap.name() })).collect::<Vec<_>>(),
        "needsNone": NEEDS_NONE.iter().map(|(class, reason)| json!({ "class": class, "reason": reason })).collect::<Vec<_>>(),
    })
}

/// One class: its name, its type parameters and constructor when it has
/// them, its members — methods before instance members, each roster in the
/// registry row's order — its constants, when it has any, and its own card under
/// `doc` when the row carries one.
fn class_json(class: &CoreClass) -> Value {
    let members: Vec<Value> = class
        .methods
        .iter()
        .map(|member| member_json(member, "static"))
        .chain(
            class
                .instance
                .iter()
                .map(|member| member_json(member, "instance")),
        )
        .collect();
    let mut out = Map::new();
    out.insert("name".into(), Value::from(class.name));
    if let Some(params) = class_type_params(class.name) {
        put_list(&mut out, "typeParams", params, |name| Value::from(*name));
    }
    if let Some(constructor) = constructor_of(class.name) {
        out.insert(
            "constructor".into(),
            member_json(constructor, "constructor"),
        );
    }
    out.insert("members".into(), Value::Array(members));
    put_list(&mut out, "constants", class.constants, constant_json);
    let types: Vec<Value> = aliases_of(class.name).map(core_alias_json).collect();
    if !types.is_empty() {
        out.insert("types".into(), Value::Array(types));
    }
    if let Some(doc) = class.doc {
        let mut card = Map::new();
        put_str(&mut card, "short", doc.short);
        out.insert("doc".into(), Value::Object(card));
    }
    Value::Object(out)
}

/// One `Core` type alias, in the card shape a program's own alias has: its
/// name as a program writes it, the type it stands for, and its card.
fn core_alias_json(alias: &CoreAlias) -> Value {
    json!({
        "name": alias.name,
        "type": alias.ty.spelled(),
        "doc": { "short": alias.doc.short },
    })
}

/// One exception class of the compiler-declared tree: its name, its parent
/// when it has one, and the properties it declares of its own.
/// One key of an `autoload` line's options bag: the key, what it adds to a
/// folder, and the key it needs, from the table the editor reads
/// (`rule:programs/autoload`).
fn autoload_feature_json(row: &nvs_types::autoload_features::FeatureDoc) -> Value {
    json!({
        "key": row.key(),
        "adds": row.adds,
        "needs": row.needs().map(nvs_hir::autoload::Feature::key),
    })
}

fn exception_json(row: &(&str, Option<&str>)) -> Value {
    let (name, parent) = *row;
    let own: &[&str] = nvs_hir::errors::OWN_PROPERTIES
        .iter()
        .find(|(owner, _)| *owner == name)
        .map_or(&[], |(_, properties)| *properties);
    let mut out = Map::new();
    out.insert("name".into(), Value::from(name));
    if let Some(parent) = parent {
        out.insert("parent".into(), Value::from(parent));
    }
    put_list(&mut out, "properties", own, |property| {
        Value::from(*property)
    });
    Value::Object(out)
}

/// One `Core` interface a program's class implements: its name, the contracts
/// it extends as `extends` when it has any, its own members in the shape a
/// class's instance members have, and its class card's `short` as its `doc`,
/// as a class carries it.
///
/// Each member goes through [`member_json`] as a `CoreMethod` with no defaults
/// and no symbol, so its `signature`, `params`, `returns` and `doc` are
/// spelled by the code that spells a class member's. The empty symbol is never
/// written: [`member_json`] does not read it.
fn contract_json(contract: &nvs_stdlib::registry::CoreContract) -> Value {
    let members: Vec<Value> = contract
        .members
        .iter()
        .map(|member| {
            let method = CoreMethod {
                name: member.name,
                names: member.names,
                params: member.params,
                defaults: &[],
                return_ty: member.return_ty,
                text: TextOrigin::Unmarked,
                symbol: "",
                doc: member.doc,
            };
            member_json(&method, "instance")
        })
        .collect();
    let mut out = Map::new();
    out.insert("name".into(), Value::from(contract.name));
    put_list(&mut out, "extends", contract.parents, |parent| {
        Value::from(*parent)
    });
    out.insert("members".into(), Value::Array(members));
    if let Some(doc) = contract.doc {
        let mut card = Map::new();
        put_str(&mut card, "short", doc.short);
        out.insert("doc".into(), Value::Object(card));
    }
    Value::Object(out)
}

/// One compiler-declared global interface: its name and its type parameters.
fn interface_json(row: &(&str, &[&str])) -> Value {
    let (name, params) = *row;
    let mut out = Map::new();
    out.insert("name".into(), Value::from(name));
    put_list(&mut out, "typeParams", params, |param| Value::from(*param));
    Value::Object(out)
}

/// One `nvs.toml` directive: its key, when a change applies, and its `help`, the card
/// `nvs agent show` prints for the key. A row whose key is a whole block has no card and no
/// `help` key. Whether a request may change it is the `settable` roster's.
fn directive_json(directive: &nvs_config::Directive, cards: &FxHashMap<String, String>) -> Value {
    let mut out = Map::new();
    out.insert("key".into(), Value::from(directive.key));
    out.insert(
        "apply".into(),
        Value::from(format!("{:?}", directive.apply)),
    );
    if let Some(help) = cards.get(directive.key) {
        out.insert("help".into(), Value::from(help.as_str()));
    }
    Value::Object(out)
}

/// One capability declaration: the class, the member, and the capability that
/// member needs when it needs one.
///
/// A row declaring no capability says the member needs none, and the key is
/// absent rather than `null`, which is this document's omission rule
/// (`rule:tooling/meta-json`) rather than a shape of its own. The capability is
/// spelled as [`nvs_config::Cap::name`] gives it — `fs.read`, the name an
/// operator grants it under — so a reader can paste it into a configuration
/// file without a second mapping.
///
/// Nothing here is joined onto the member row itself:
/// `rule:security/capability-declaration-is-one-table`'s second paragraph
/// rejects a per-member field, and a consumer wanting one joins these two
/// rosters on `(class, member)`.
fn capability_json(row: &(&str, &str, Option<nvs_config::Cap>)) -> Value {
    let (class, member, capability) = *row;
    let mut out = Map::new();
    out.insert("class".into(), Value::from(class));
    out.insert("member".into(), Value::from(member));
    if let Some(capability) = capability {
        out.insert("capability".into(), Value::from(capability.name()));
    }
    Value::Object(out)
}

/// One construct row: its spelling, and the capability it needs when it needs
/// one.
fn construct_json(row: &(&str, Option<nvs_config::Cap>)) -> Value {
    let (construct, capability) = *row;
    let mut out = Map::new();
    out.insert("construct".into(), Value::from(construct));
    if let Some(capability) = capability {
        out.insert("capability".into(), Value::from(capability.name()));
    }
    Value::Object(out)
}

/// One member: its name, its `kind`, the `$name` each positional parameter is
/// callable by (`rule:core-api/shape-rules`
/// R2), its signature half — `signature`, `params`, `options`, `returns` —
/// and its `doc` only when the row carries one.
///
/// `names` is the row's own `CoreMethod::names`, so a member with no
/// positional parameter has no `names` key — and a trailing options bag has no
/// entry there either, its one name being
/// `nvs_stdlib::registry::OPTIONS_NAME` for every member that has one. It is
/// emitted for **every** row, documented or not, because it is signature and
/// not documentation: a consumer building a call needs it where a reference
/// card is optional. The same holds of every field the module doc's
/// *signature half* names.
fn member_json(member: &CoreMethod, kind: &str) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(member.name));
    out.insert("kind".into(), Value::from(kind));
    put_list(&mut out, "names", member.names, |name| Value::from(*name));
    out.insert("signature".into(), Value::from(signature(member)));
    let params: Vec<Value> = positional_json(member);
    if !params.is_empty() {
        out.insert("params".into(), Value::Array(params));
    }
    if let Some(options) = member.options() {
        put_list(&mut out, "options", options, option_json);
    }
    out.insert("returns".into(), Value::from(ty_string(&member.return_ty)));
    if let Some(doc) = member.doc {
        out.insert("doc".into(), doc_json(doc));
    }
    Value::Object(out)
}

/// Every positional parameter of `member` — the row's `params` without a
/// trailing options bag — as `{name, type, qualifier?, default?, variadic?}`.
///
/// `defaults` aligns to the *end* of the positional list, exactly as a
/// user-declared method's trailing defaults do, so the first `n - d`
/// parameters are required. A variadic tail carries no default and says
/// `variadic` instead. A parameter whose type carries an `rule:security/unclassified-parameter-refuses-tainted`
/// classification names it as `qualifier`; one that carries none — every
/// non-text type, and the unclassified `string`/`bytes` spellings, which
/// refuse a tainted argument — has no key.
fn positional_json(member: &CoreMethod) -> Vec<Value> {
    let positional = member.positional();
    let required = positional.len().saturating_sub(member.defaults.len());
    positional
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            let mut out = Map::new();
            out.insert(
                "name".into(),
                Value::from(member.names.get(index).copied().unwrap_or("")),
            );
            match ty {
                CoreTy::Variadic(elem) => {
                    out.insert("type".into(), Value::from(ty_string(elem)));
                    out.insert("variadic".into(), Value::Bool(true));
                }
                _ => {
                    out.insert("type".into(), Value::from(ty_string(ty)));
                    if index >= required
                        && let Some(default) = member.defaults.get(index - required)
                    {
                        out.insert("default".into(), Value::from(const_string(default)));
                    }
                }
            }
            if let Some(qual) = ty.classification() {
                out.insert("qualifier".into(), Value::from(qual_string(qual)));
            }
            Value::Object(out)
        })
        .collect()
}

/// One option of a trailing bag: its name, type and the value an omitted one
/// takes.
fn option_json(option: &CoreOption) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(option.name));
    out.insert("type".into(), Value::from(ty_string(&option.ty)));
    out.insert("default".into(), Value::from(const_string(&option.default)));
    if let Some(qual) = option.ty.classification() {
        out.insert("qualifier".into(), Value::from(qual_string(qual)));
    }
    Value::Object(out)
}

/// A row's published signature — `name(type $a, type $b = 1, { opt?: T }): ret`,
/// with a variadic tail as `type ...$rest` and a written type-argument list
/// as `name<T>(…)`. Never the class or the `$receiver->`: the consumer knows
/// which class it is reading and `kind` says the rest.
fn signature(member: &CoreMethod) -> String {
    let positional = member.positional();
    let required = positional.len().saturating_sub(member.defaults.len());
    let mut parts: Vec<String> = positional
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            let name = member.names.get(index).copied().unwrap_or("");
            match ty {
                CoreTy::Variadic(elem) => format!("{} ...${name}", ty_string(elem)),
                _ if index >= required => match member.defaults.get(index - required) {
                    Some(default) => {
                        format!("{} ${name} = {}", ty_string(ty), const_string(default))
                    }
                    None => format!("{} ${name}", ty_string(ty)),
                },
                _ => format!("{} ${name}", ty_string(ty)),
            }
        })
        .collect();
    if let Some(options) = member.options() {
        parts.push(ty_string(&CoreTy::Options(options)));
    }
    let written = member.written();
    let type_args = if written.is_empty() {
        String::new()
    } else {
        format!("<{}>", written.join(", "))
    };
    format!(
        "{}{type_args}({}): {}",
        member.name,
        parts.join(", "),
        ty_string(&member.return_ty)
    )
}

/// A [`CoreTy`] in the spelling a program writes it.
///
/// One line, because the spelling itself is `nvs_stdlib::registry`'s: it sits
/// beside the type it spells, so the editor's own reading of a row
/// (`nvs_lsp::completion`) and this document cannot describe one member two
/// ways.
fn ty_string(ty: &CoreTy) -> String {
    ty.spelled()
}

/// A [`Const`] as a program would write it: a scalar as its literal, a
/// string JSON-quoted, an enum case by its qualified spelling, and a built
/// instance as the call that builds it.
fn const_string(value: &Const) -> String {
    match value {
        Const::Null => "null".into(),
        // The one default with no written spelling: omitting the key is how a
        // call site asks for it, and writing `null` asks for the opposite
        // (`rule:core-api/omission-is-not-a-written-null`). Spelled as the
        // absence it is rather than as a value nobody can type.
        Const::NeverWritten => "(omitted)".into(),
        Const::Bool(b) => b.to_string(),
        Const::Int(i) => i.to_string(),
        Const::Uint(u) => u.to_string(),
        Const::Float(f) => format!("{f:?}"),
        Const::Str(s) => serde_json::to_string(s).unwrap_or_default(),
        Const::Bytes(bytes) => format!(
            "bytes({})",
            bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
        ),
        Const::EmptyArray => "[]".into(),
        Const::EnumCase(owner, case) => format!("{owner}::{case}"),
        Const::Built { symbol, args } => {
            // The call that builds it, spelled as a program would write it —
            // the symbol names a member of some registered class, so the
            // class and member are looked up rather than the helper's name
            // printed.
            let call = CLASSES
                .iter()
                .find_map(|class| {
                    class
                        .members()
                        .find(|member| member.symbol == *symbol)
                        .map(|member| format!("{}::{}", class.name, member.name))
                })
                .unwrap_or_else(|| (*symbol).to_owned());
            format!(
                "{call}({})",
                args.iter().map(const_string).collect::<Vec<_>>().join(", ")
            )
        }
        _ => "?".into(),
    }
}

/// A [`Qual`] as the published `qualifier` field spells it.
fn qual_string(qual: Qual) -> &'static str {
    match qual {
        Qual::Contagious => "contagious",
        Qual::Sink => "sink",
        Qual::Neutral => "neutral",
        Qual::Launder => "launder",
        Qual::Reveal => "reveal",
    }
}

/// One reference card, with every empty field left out — see the module doc.
fn doc_json(doc: &MethodDoc) -> Value {
    let mut out = Map::new();
    put_str(&mut out, "short", doc.short);
    put_list(&mut out, "params", doc.params, param_json);
    put_str(&mut out, "return", doc.ret);
    put_list(&mut out, "errors", doc.errors, error_json);
    Value::Object(out)
}

/// One parameter, with its `shape` only for a shape-typed one.
fn param_json(param: &ParamDoc) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(param.name));
    put_str(&mut out, "desc", param.desc);
    put_list(
        &mut out,
        "shape",
        param.shape,
        |key| json!({ "key": key.key, "type": key.ty, "desc": key.desc }),
    );
    Value::Object(out)
}

/// One thrown error.
fn error_json(error: &ErrorDoc) -> Value {
    json!({ "error": error.error, "desc": error.desc })
}

/// One constant: its name, its type and value, and its one-sentence card as
/// `doc` only when written — a constant's whole card is one string, so there
/// is no object to leave empty.
fn constant_json(constant: &CoreConst) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(constant.name));
    out.insert("type".into(), Value::from(ty_string(&constant.ty)));
    out.insert("value".into(), Value::from(const_string(&constant.value)));
    put_str(&mut out, "doc", constant.desc);
    Value::Object(out)
}

/// One enum: its name, and its `doc` only when the row carries one.
fn enum_json(declared: &CoreEnum) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(declared.name));
    if let Some(doc) = declared.doc {
        out.insert("doc".into(), enum_doc_json(doc));
    }
    Value::Object(out)
}

/// One enum's card, with every empty field left out.
fn enum_doc_json(doc: &EnumDoc) -> Value {
    let mut out = Map::new();
    put_str(&mut out, "short", doc.short);
    put_list(
        &mut out,
        "cases",
        doc.cases,
        |case| json!({ "name": case.name, "desc": case.desc }),
    );
    Value::Object(out)
}

// ============================================================================
// The built-in components (`rule:packaging/the-first-party-components-are-built-in`)
// ============================================================================

/// The classes and enums of every built-in component, in the registry's
/// shape, to follow the registry's own in `classes` and `enums`.
///
/// A component's manifest gives its export class, every method `static`
/// with the manifest's `help` as its card, and its enums, named under their
/// owner or the class's namespace with their `help` as theirs. Its Novis source half gives
/// the classes written in Novis, read by the program half's own walk over a
/// parse of each file, and only their public members: a private member is not
/// something a program calls. A source class's card is its `///` run, as a
/// program's is.
fn builtin_json() -> (Vec<Value>, Vec<Value>) {
    let manifests = nvs_ext::load::builtin_manifests()
        .expect("the built-in components' manifests read, because the build packed them");
    nvs_footprint::every_component();
    let mut classes = Vec::new();
    let mut enums = Vec::new();
    for manifest in &manifests {
        let mut declared = Declared::default();
        let mut promoted = Vec::new();
        for file in &manifest.source {
            let mut map = SourceMap::new();
            let id = map.add(file.path.as_str(), &*file.text);
            let stmts = nvs_syntax::parse_file(map.file(id), &mut Diagnostics::new());
            // A source half is parsed, never checked, so no codec is known
            // and no class gets a `json` key.
            let unchecked = nvs_types::ExprTypeTable::new();
            let mut schemas = Schemas::new(&unchecked, "#/program/schemas/");
            collect(&stmts, map.file(id), "", &mut declared, &mut schemas);
            promoted_types(&stmts, map.file(id), &mut promoted);
        }
        let mut public: Vec<Value> = declared.classes.into_iter().map(public_surface).collect();
        let reached = reached_words(&public, &promoted);
        for alias in public
            .iter_mut()
            .filter_map(|class| class["types"].as_array_mut())
            .flatten()
        {
            let name = alias["name"].as_str().unwrap_or_default();
            if !reached.contains(name.rsplit("::").next().unwrap_or(name)) {
                alias["internal"] = Value::Bool(true);
            }
        }
        classes.extend(public);
        classes.push(manifest_class_json(manifest));
        enums.extend(manifest.enums.iter().map(|declared| {
            let mut out = manifest_enum_json(manifest, declared);
            if !reached.contains(declared.name.as_str()) {
                out["internal"] = Value::Bool(true);
            }
            out
        }));
    }
    (classes, enums)
}

/// The type of every public property a constructor declares in its parameter
/// list, which a program reads even when the constructor itself is private.
fn promoted_types(stmts: &[Stmt], src: &SourceFile, out: &mut Vec<String>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::NamespaceDecl(decl) => {
                if let Some(block) = &decl.body {
                    promoted_types(&block.stmts, src, out);
                }
            }
            StmtKind::ClassDecl(decl) => {
                for member in &decl.members {
                    let ClassMemberKind::Method(method) = &member.kind else {
                        continue;
                    };
                    if text(src, method.name) != "constructor" {
                        continue;
                    }
                    for param in &method.params {
                        if param.modifiers.contains(&Modifier::Public)
                            && let Some(ty) = &param.ty
                        {
                            out.push(text(src, ty.span).to_owned());
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Every word a program meets in a component's public classes: the words of
/// each public member's signature and of each public property `promoted`
/// gives, and of each type alias such a word names, followed until no new
/// alias is reached. A manifest enum or a type alias
/// none of them names is one only the engine's signature uses, so it is
/// internal with the engine
/// (`rule:packaging/a-components-engine-class-is-internal`).
fn reached_words(public: &[Value], promoted: &[String]) -> rustc_hash::FxHashSet<String> {
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let mut aliases: FxHashMap<String, Vec<String>> = FxHashMap::default();
    let mut pending: Vec<String> = promoted.iter().flat_map(|ty| words(ty)).collect();
    for class in public {
        for alias in class["types"].as_array().into_iter().flatten() {
            let name = alias["name"].as_str().unwrap_or_default();
            let tail = name.rsplit("::").next().unwrap_or(name);
            let body = words(alias["type"].as_str().unwrap_or_default());
            aliases.entry(tail.to_owned()).or_default().extend(body);
        }
        for member in class["members"].as_array().into_iter().flatten() {
            pending.extend(words(member["signature"].as_str().unwrap_or_default()));
        }
    }
    let mut reached = rustc_hash::FxHashSet::default();
    while let Some(word) = pending.pop() {
        if reached.insert(word.clone())
            && let Some(body) = aliases.get(&word)
        {
            pending.extend(body.iter().cloned());
        }
    }
    reached
}

/// A source class with its private and protected members left out, and a
/// `returns` on every member, as every registry member carries one: a method's
/// own written return type, which [`user_method_json`] puts there, and `void`
/// for a member that writes none.
fn public_surface(mut class: Value) -> Value {
    if let Some(members) = class["members"].as_array_mut() {
        members.retain(|member| member["visibility"] == "public");
        for member in members {
            if member.get("returns").is_none() {
                member["returns"] = Value::from("void");
            }
        }
    }
    class
}

/// A component's export class: one `static` member per manifest method, its
/// constants, the manifest's class `help` as the class's own card, and each
/// manifest union under `types`, as a class's own type aliases are: its name
/// under the export class, and its cases' shapes joined by `|`.
fn manifest_class_json(manifest: &nvs_ext::manifest::Manifest) -> Value {
    let members: Vec<Value> = manifest
        .methods
        .iter()
        .map(|method| {
            let written: Vec<String> = method
                .params
                .iter()
                .map(|param| match &param.default {
                    Some(default) => format!("{} ${} = {default}", param.ty, param.name),
                    None => format!("{} ${}", param.ty, param.name),
                })
                .collect();
            let params: Vec<Value> = method
                .params
                .iter()
                .map(|param| {
                    let mut out = Map::new();
                    out.insert("name".into(), Value::from(param.name.as_str()));
                    out.insert("type".into(), Value::from(param.ty.as_str()));
                    if let Some(default) = &param.default {
                        out.insert("default".into(), Value::from(default.to_string()));
                    }
                    Value::Object(out)
                })
                .collect();
            let mut out = Map::new();
            out.insert("name".into(), Value::from(method.name.as_str()));
            out.insert("kind".into(), Value::from("static"));
            out.insert(
                "signature".into(),
                Value::from(format!(
                    "{}({}): {}",
                    method.name,
                    written.join(", "),
                    method.returns
                )),
            );
            put_values(&mut out, "params", params);
            out.insert("returns".into(), Value::from(method.returns.as_str()));
            if let Some(help) = &method.help {
                out.insert("doc".into(), json!({ "short": help }));
            }
            Value::Object(out)
        })
        .collect();
    let constants: Vec<Value> = manifest
        .consts
        .iter()
        .map(|constant| {
            json!({
                "name": constant.name,
                "type": constant.ty,
                "value": constant.value.to_string(),
            })
        })
        .collect();
    let types: Vec<Value> = manifest
        .unions
        .iter()
        .map(|union| {
            let shapes: Vec<&str> = union.cases.iter().map(|case| case.shape.as_str()).collect();
            json!({
                "name": format!("{}::{}", manifest.class, union.name),
                "type": shapes.join(" | "),
            })
        })
        .collect();
    let mut out = Map::new();
    out.insert("name".into(), Value::from(manifest.class.as_str()));
    out.insert("internal".into(), Value::Bool(true));
    if let Some(help) = &manifest.help {
        out.insert("doc".into(), json!({ "short": help }));
    }
    out.insert("members".into(), Value::Array(members));
    put_values(&mut out, "constants", constants);
    put_values(&mut out, "types", types);
    Value::Object(out)
}

/// A manifest enum under its full name, its owner's when it has one: its cases,
/// and its `help` as its card.
///
/// The card carries the cases under `doc.cases` as well, the shape a `Core`
/// enum's card has, because `nvs agent show` reads an enum's cases from there
/// for both. The top-level `cases` is the declaration's own list, which the
/// website's class pages read.
fn manifest_enum_json(
    manifest: &nvs_ext::manifest::Manifest,
    declared: &nvs_ext::manifest::Enum,
) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(manifest.enum_name(declared)));
    let cases: Vec<Value> = declared
        .cases
        .iter()
        .map(|case| json!({ "name": case }))
        .collect();
    let mut doc = Map::new();
    if let Some(help) = &declared.help {
        doc.insert("short".into(), Value::from(help.as_str()));
    }
    if !cases.is_empty() {
        doc.insert("cases".into(), Value::Array(cases.clone()));
    }
    out.insert("cases".into(), Value::Array(cases));
    if !doc.is_empty() {
        out.insert("doc".into(), Value::Object(doc));
    }
    Value::Object(out)
}

// ============================================================================
// The program half (`rule:tooling/meta-json-takes-a-program`)
// ============================================================================

/// The five rosters a program contributes, each in the order its declarations
/// were loaded and then written.
///
/// One accumulator rather than five out-parameters, because the walk that
/// fills them is one walk: a declaration's roster is decided by its statement
/// kind, and the namespace it sits in is the same fact for all five.
#[derive(Default)]
struct Declared {
    classes: Vec<Value>,
    interfaces: Vec<Value>,
    enums: Vec<Value>,
    types: Vec<Value>,
    /// Each `extend` block, as [`user_block_json`] writes it.
    blocks: Vec<Value>,
}

impl Declared {
    /// How long each roster is, so [`Self::rebase_see`] reaches only what one
    /// file added.
    fn lengths(&self) -> [usize; 5] {
        [
            self.classes.len(),
            self.interfaces.len(),
            self.enums.len(),
            self.types.len(),
            self.blocks.len(),
        ]
    }

    /// Rewrites each `@see` file target of the declarations added since
    /// `before` from the writing file's folder `base` to the program `root`.
    ///
    /// `rule:tooling/meta-json-takes-a-program`: a consumer finds the file
    /// from the root alone, without knowing which source file wrote the tag.
    /// [`put_doc`] writes the tag as it was written, because the walk below it
    /// is shared with the built-in components, which have no program root.
    fn rebase_see(&mut self, before: [usize; 5], base: &Path, root: &Path) {
        let rosters = [
            &mut self.classes,
            &mut self.interfaces,
            &mut self.enums,
            &mut self.types,
            &mut self.blocks,
        ];
        for (roster, from) in rosters.into_iter().zip(before) {
            for value in &mut roster[from..] {
                rebase_cards(value, base, root);
            }
        }
    }
}

/// Every `doc.see` list under `value`, rewritten by [`from_root`]. A class's
/// `json` schema is not a card and is not entered.
fn rebase_cards(value: &mut Value, base: &Path, root: &Path) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "json" {
                    continue;
                }
                if key == "doc"
                    && let Some(targets) = child.get_mut("see").and_then(Value::as_array_mut)
                {
                    for target in targets {
                        if let Some(rebased) =
                            target.as_str().and_then(|t| from_root(t, base, root))
                        {
                            *target = Value::from(rebased);
                        }
                    }
                }
                rebase_cards(child, base, root);
            }
        }
        Value::Array(items) => {
            for item in items {
                rebase_cards(item, base, root);
            }
        }
        _ => {}
    }
}

/// A `@see` file target written in the folder `base`, rewritten relative to
/// the folder `root` with `/` separators and its anchor kept. A member target
/// is `None`, and so is a file the two folders share no prefix with, such as
/// one on another drive, which is then written as it was.
fn from_root(written: &str, base: &Path, root: &Path) -> Option<String> {
    let DocTarget::File { path, anchor } = DocTarget::of(written) else {
        return None;
    };
    let file = std::fs::canonicalize(base.join(path)).ok()?;
    let root = std::fs::canonicalize(root).ok()?;
    let relative = relative_path(&root, &file)?;
    Some(match anchor {
        Some(anchor) => format!("{relative}#{anchor}"),
        None => relative,
    })
}

/// `to` written relative to the folder `from`, with `/` separators and a `..`
/// for each folder it climbs. Both paths are canonical. `None` when they share
/// no first component, such as two drives.
pub(crate) fn relative_path(from: &Path, to: &Path) -> Option<String> {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return None;
    }
    let mut parts: Vec<String> = vec!["..".to_owned(); from.len() - shared];
    parts.extend(
        to[shared..]
            .iter()
            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        return Some(".".to_owned());
    }
    Some(parts.join("/"))
}

/// The folder a source file was read from: `.` for a bare file name and for a
/// file that came from no disk.
fn folder_of(src: &SourceFile) -> PathBuf {
    match src.path().and_then(Path::parent) {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Every declaration of the program `checked` is, in the registry's own shape.
///
/// The order is `nvs_hir::resolve_program`'s: the entry file first, then each
/// file its `require`/`autoload` graph reached, and within a file the order
/// they were written. A roster with nothing in it is left out, the same
/// omission rule the registry half follows.
///
/// `schemas` is every class a derived class's `json` schema reaches through a
/// `$ref`, once each, under the component name `nvs build --openapi` gives it.
///
/// A file with a `secret` written in it is read from a masked copy, so a
/// default or a constant's value prints `*` in place of the secret
/// (`rule:security/redaction-reaches-the-tools-own-renderings`). It costs one
/// copy of such a file's text, one file at a time.
fn program_json(checked: &crate::Checked) -> Value {
    let mut declared = Declared::default();
    let mut schemas = Schemas::new(&checked.exprs, "#/program/schemas/");
    let root = folder_of(checked.map.file(checked.id));
    for file in &checked.files {
        let src = checked.map.file(file.id);
        let masked = src.masked(checked.map.concealed());
        let src = masked.as_ref().unwrap_or(src);
        let before = declared.lengths();
        collect(&file.stmts, src, "", &mut declared, &mut schemas);
        declared.rebase_see(before, &folder_of(src), &root);
    }
    let mut out = Map::new();
    put_values(&mut out, "classes", declared.classes);
    put_values(&mut out, "interfaces", declared.interfaces);
    put_values(&mut out, "enums", declared.enums);
    put_values(&mut out, "types", declared.types);
    put_values(&mut out, "blocks", declared.blocks);
    let entries: Map<String, Value> = schemas.into_entries().into_iter().collect();
    if !entries.is_empty() {
        out.insert("schemas".into(), Value::Object(entries));
    }
    Value::Object(out)
}

/// Walks one statement list, routing each declaration to its roster.
///
/// `enclosing` is the namespace the list already sits in. A bracketed
/// `namespace N { ... }` recurses with `N`; the statement form has no body and
/// applies to the rest of *this* list, which is what the running local holds.
/// The `use` imports a class's `extends` and `implements` resolve through are
/// gathered in the same pass, into a [`Scope`] that each namespace starts
/// empty. Nothing else descends: a declaration inside a function body or a
/// branch is not a declaration this language has.
fn collect(
    stmts: &[Stmt],
    src: &SourceFile,
    enclosing: &str,
    out: &mut Declared,
    schemas: &mut Schemas<'_>,
) {
    let mut namespace = enclosing.to_owned();
    let mut scope = Scope::new(enclosing);
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::NamespaceDecl(decl) => {
                let name = decl
                    .name
                    .map(|name| text(src, name.span).to_owned())
                    .unwrap_or_default();
                match &decl.body {
                    Some(block) => collect(&block.stmts, src, &name, out, schemas),
                    None => {
                        scope = Scope::new(&name);
                        namespace = name;
                    }
                }
            }
            StmtKind::UseDecl(decl) => scope.import(text(src, decl.path.span)),
            StmtKind::ClassDecl(decl) => {
                out.classes
                    .push(user_class_json(decl, src, &namespace, &scope, schemas));
            }
            StmtKind::InterfaceDecl(decl) => {
                out.interfaces
                    .push(user_interface_json(decl, src, &namespace, &scope));
            }
            StmtKind::EnumDecl(decl) => out.enums.push(user_enum_json(
                decl,
                decl.doc.as_ref(),
                src,
                qualify(&namespace, text(src, decl.name.span)),
            )),
            StmtKind::TypeAliasDecl(decl) => out.types.push(user_alias_json(
                decl,
                decl.doc.as_ref(),
                src,
                qualify(&namespace, text(src, decl.name.span)),
            )),
            StmtKind::ExtendDecl(decl) => {
                out.blocks
                    .push(user_block_json(decl, src, &namespace, &scope));
            }
            _ => {}
        }
    }
}

/// The namespace and `use` imports in force at one point of a file, which is
/// what a written `extends` or `implements` name needs to mean what the
/// compiler took it to mean.
///
/// The name itself is resolved by [`nvs_hir::resolve_ref`], the one function
/// that decides what a name means (`rule:statements/one-function-resolves-every-name`).
/// This only carries its two inputs, gathered the way
/// `nvs_hir::HierarchyResolver` gathers them: a statement-form `namespace`
/// starts a fresh scope, and a bracketed one is walked with its own.
struct Scope {
    namespace: Vec<String>,
    imports: FxHashMap<String, QName>,
}

impl Scope {
    fn new(namespace: &str) -> Self {
        let namespace = if namespace.is_empty() {
            Vec::new()
        } else {
            QName::split_segments(namespace)
        };
        Self {
            namespace,
            imports: FxHashMap::default(),
        }
    }

    fn import(&mut self, path: &str) {
        let target = QName::parse(path);
        self.imports.insert(target.short_name().to_owned(), target);
    }

    /// `name` as written, fully qualified.
    fn resolve(&self, src: &SourceFile, name: Name) -> String {
        nvs_hir::resolve_ref(text(src, name.span), &self.namespace, &self.imports).to_string()
    }
}

/// One user class: its name, its parent and interfaces, its members, its
/// constants and its own card — [`class_json`]'s shape, minus the `typeParams`
/// and `constructor` keys a registry class carries because the compiler owns
/// them.
///
/// `extends` is the parent class's fully qualified name and `implements` the
/// interfaces' names in the order they were written, each omitted when the
/// class has none. Only the names written on this declaration are listed: an
/// interface reached through the parent is the parent's own entry.
///
/// A class whose `#[Json\Derive]` codec the checker recorded carries `json`,
/// the codec's object schema as `nvs build --openapi` writes it, inherited
/// fields included and skipped ones absent. A class with no codec has no
/// `json` key, because nothing knows its JSON shape.
fn user_class_json(
    decl: &ClassDecl,
    src: &SourceFile,
    namespace: &str,
    scope: &Scope,
    schemas: &mut Schemas<'_>,
) -> Value {
    let mut out = Map::new();
    let name = qualify(namespace, text(src, decl.name.span));
    out.insert("name".into(), Value::from(name.as_str()));
    if let Some(parent) = decl.extends {
        out.insert("extends".into(), Value::from(scope.resolve(src, parent)));
    }
    let implements: Vec<Value> = decl
        .implements
        .iter()
        .map(|clause| Value::from(scope.resolve(src, clause.name)))
        .collect();
    put_values(&mut out, "implements", implements);
    body_json(&decl.members, src, &name, &mut out);
    put_doc(&mut out, decl.doc.as_ref(), src, &[]);
    if let Some(codec) = schemas.codecs().codec(&name) {
        out.insert("json".into(), schemas.object(codec));
    }
    Value::Object(out)
}

/// One user interface, in a class's shape: an interface declares members and
/// constants exactly as a class does, and a consumer rendering either renders
/// the same keys. Its `extends` is a list, because an interface may extend
/// several, and is omitted when it extends none.
fn user_interface_json(
    decl: &InterfaceDecl,
    src: &SourceFile,
    namespace: &str,
    scope: &Scope,
) -> Value {
    let mut out = Map::new();
    let name = qualify(namespace, text(src, decl.name.span));
    out.insert("name".into(), Value::from(name.as_str()));
    let extends: Vec<Value> = decl
        .extends
        .iter()
        .map(|parent| Value::from(scope.resolve(src, *parent)))
        .collect();
    put_values(&mut out, "extends", extends);
    body_json(&decl.members, src, &name, &mut out);
    put_doc(&mut out, decl.doc.as_ref(), src, &[]);
    Value::Object(out)
}

/// One `extend` block (`rule:classes/an-extend-block-adds-members-to-a-type`):
/// its own qualified `name`, `kind` `extend`, the `target` type it adds to,
/// and its body in a class's shape.
///
/// `target` is fully qualified by the function the compiler resolves the
/// target with, so it is `Core\Time\Date` however the file wrote it. A nested
/// enum or alias is named under the target, `Core\Time\Date::Name`, because
/// that is the name a program that uses the block writes.
fn user_block_json(decl: &ExtendDecl, src: &SourceFile, namespace: &str, scope: &Scope) -> Value {
    let mut out = Map::new();
    let name = qualify(namespace, text(src, decl.name.span));
    out.insert("name".into(), Value::from(name.as_str()));
    out.insert("kind".into(), Value::from("extend"));
    let target = scope.resolve(src, decl.target);
    out.insert("target".into(), Value::from(target.as_str()));
    body_json(&decl.members, src, &target, &mut out);
    put_doc(&mut out, decl.doc.as_ref(), src, &[]);
    Value::Object(out)
}

/// The `members`, `constants`, `enums` and `types` of a class or interface
/// body, under `owner`'s own qualified name.
///
/// `members` is always present, empty or not, because the registry's is; a
/// class with no constants has no `constants` key, because the registry's does
/// not either, and a body owning no enum or no alias has no `enums` or `types`
/// key for the same reason. An owned enum is named `Owner::Name`, the name a
/// program sees (`rule:enums/reflection`), in the card shape a file-scope enum
/// has. A member the parser recovered over contributes nothing — it has no
/// name to be documented under.
fn body_json(members: &[ClassMember], src: &SourceFile, owner: &str, out: &mut Map<String, Value>) {
    let mut declared = Vec::new();
    let mut constants = Vec::new();
    let mut enums = Vec::new();
    for member in members {
        match &member.kind {
            ClassMemberKind::Method(method) => {
                declared.push(user_method_json(method, member.doc.as_ref(), src));
                if text(src, method.name) == "constructor" {
                    declared.extend(promoted_json(method, member.doc.as_ref(), src));
                }
            }
            ClassMemberKind::Property(property) => {
                declared.push(user_property_json(property, member.doc.as_ref(), src));
            }
            ClassMemberKind::Const(constant) => {
                constants.push(user_constant_json(constant, member.doc.as_ref(), src));
            }
            ClassMemberKind::Enum(decl) => {
                let name = format!("{owner}::{}", text(src, decl.name.span));
                enums.push(user_enum_json(decl, member.doc.as_ref(), src, name));
            }
            _ => {}
        }
    }
    out.insert("members".into(), Value::Array(declared));
    put_values(out, "constants", constants);
    put_values(out, "enums", enums);
    put_values(out, "types", alias_cards(members, src, owner));
}

/// One user method: its name, its `kind`, its signature as written, its
/// `params` and `returns` as a registry member carries them, and its card.
///
/// `kind` is the registry's own vocabulary, `constructor` included: a class's
/// constructor is spelled `constructor` in Novis, so the name decides it and no
/// second rule is needed. `returns` is the return type as written, and a
/// method that writes none, such as a constructor, has no `returns` key: this
/// document reports the declaration and does not guess, as a constant's
/// `type` does. See [`user_params_json`] for `params`.
fn user_method_json(method: &MethodMember, doc: Option<&DocComment>, src: &SourceFile) -> Value {
    let kind = match text(src, method.name) {
        "constructor" => "constructor",
        _ if method.modifiers.contains(&Modifier::Static) => "static",
        _ => "instance",
    };
    let mut out = Map::new();
    out.insert("name".into(), Value::from(text(src, method.name)));
    out.insert("kind".into(), Value::from(kind));
    out.insert(
        "visibility".into(),
        Value::from(visibility(&method.modifiers)),
    );
    out.insert(
        "signature".into(),
        Value::from(method_signature(method, src)),
    );
    put_values(&mut out, "params", user_params_json(method, src));
    if let Some(ret) = &method.return_type {
        out.insert("returns".into(), Value::from(text(src, ret.span)));
    }
    let names = param_names(method, src);
    put_list(&mut out, "names", &names, |name| Value::from(*name));
    put_doc(&mut out, doc, src, &names);
    Value::Object(out)
}

/// Each parameter of a user method in the shape [`positional_json`] gives a
/// registry parameter: `name` without its `$`, `type`, `default`, and
/// `variadic: true` on a `...` tail, whose `type` is the element type written
/// before the `...`, as the registry's is.
///
/// `type` and `default` are the source text, the spelling a user constant's
/// `type` and `value` have, so a consumer such as a type generator reads a
/// parameter's type without parsing `signature`. A parameter written without a
/// type has no `type` key, and one without a default no `default`. `inout` and
/// `covariant` stay in `signature` alone, because a registry parameter has
/// neither.
fn user_params_json(method: &MethodMember, src: &SourceFile) -> Vec<Value> {
    method
        .params
        .iter()
        .map(|param| {
            let name = text(src, param.name);
            let mut out = Map::new();
            out.insert(
                "name".into(),
                Value::from(name.strip_prefix('$').unwrap_or(name)),
            );
            if let Some(ty) = &param.ty {
                out.insert("type".into(), Value::from(text(src, ty.span)));
            }
            if param.variadic {
                out.insert("variadic".into(), Value::Bool(true));
            }
            if let Some(default) = &param.default {
                out.insert("default".into(), Value::from(text(src, default.span)));
            }
            Value::Object(out)
        })
        .collect()
}

/// Each parameter's name without its `$`, in signature order: the registry's
/// `names` key, and the order a card lists its `params` in.
fn param_names<'s>(method: &MethodMember, src: &'s SourceFile) -> Vec<&'s str> {
    method
        .params
        .iter()
        .map(|param| {
            let name = text(src, param.name);
            name.strip_prefix('$').unwrap_or(name)
        })
        .collect()
}

/// Each property a constructor declares in its parameter list, in the shape
/// [`user_property_json`] gives a declared one. Its card is the constructor's
/// `@param` for it, because that line is the one place the property is
/// documented (`rule:tooling/doc-comment-tags-are-closed-and-checked`).
fn promoted_json(method: &MethodMember, doc: Option<&DocComment>, src: &SourceFile) -> Vec<Value> {
    let params = doc.map(|doc| doc.params(src.text(), &[]));
    method
        .params
        .iter()
        .filter(|param| param.is_promoted())
        .map(|param| {
            let name = text(src, param.name);
            let mut out = Map::new();
            out.insert("name".into(), Value::from(name));
            out.insert("kind".into(), Value::from("property"));
            out.insert(
                "visibility".into(),
                Value::from(visibility(&param.modifiers)),
            );
            let ty = param.ty.as_ref().map_or("", |ty| text(src, ty.span));
            out.insert("signature".into(), Value::from(format!("{ty} {name}")));
            if param.ty.is_some() {
                out.insert("type".into(), Value::from(ty));
            }
            let bare = name.strip_prefix('$').unwrap_or(name);
            if let Some((_, desc)) = params
                .iter()
                .flatten()
                .find(|(documented, _)| documented == bare)
            {
                out.insert("doc".into(), json!({ "short": desc }));
            }
            Value::Object(out)
        })
        .collect()
}

/// A program method's signature as its source writes it:
/// `addItem(int $n): int`.
///
/// This document and `nvs code show` both print it from here, so a program's
/// signature has one spelling.
pub(crate) fn method_signature(method: &MethodMember, src: &SourceFile) -> String {
    let params: Vec<String> = method
        .params
        .iter()
        .map(|param| param_signature(param, src))
        .collect();
    let mut signature = format!("{}({})", text(src, method.name), params.join(", "));
    if let Some(ret) = &method.return_type {
        signature.push_str(": ");
        signature.push_str(text(src, ret.span));
    }
    signature
}

/// A program property's signature: its `readonly` and `lateinit` modifiers in
/// source order, its declared type and its `$name`, as `int $total` or
/// `lateinit ?Customer $buyer`. Visibility is the member's `visibility` key,
/// so it is not repeated here. [`method_signature`]'s two callers print it too.
pub(crate) fn property_signature(property: &PropertyMember, src: &SourceFile) -> String {
    let mut out = String::new();
    for modifier in &property.modifiers {
        match modifier {
            Modifier::Readonly => out.push_str("readonly "),
            Modifier::Lateinit => out.push_str("lateinit "),
            _ => {}
        }
    }
    out.push_str(text(src, property.ty.span));
    out.push(' ');
    out.push_str(text(src, property.name));
    out
}

/// One parameter as it was written — `inout`, `covariant` and `...` included,
/// and the default as its own source text.
///
/// Read off the source rather than re-printed from the tree for the reason
/// every span here is: the source is the text, so a spelling the grammar
/// accepts can never come back out as a spelling it does not.
fn param_signature(param: &Param, src: &SourceFile) -> String {
    let mut out = String::new();
    if param.inout {
        out.push_str("inout ");
    }
    if param.covariant {
        out.push_str("covariant ");
    }
    if let Some(ty) = &param.ty {
        out.push_str(text(src, ty.span));
        out.push(' ');
    }
    if param.variadic {
        out.push_str("...");
    }
    out.push_str(text(src, param.name));
    if let Some(default) = &param.default {
        out.push_str(" = ");
        out.push_str(text(src, default.span));
    }
    out
}

/// One member's visibility, which is `public` where none was written — the
/// visibility a member has, not the one it spelled.
///
/// The registry half has no counterpart: a `Core` member is public or it is not
/// in the registry. Carried on the program half because a renderer over this
/// document has to know what a package's *reader* can reach — `nvs doc` shows
/// the public surface, and `nvs check --strict-docs` reports the same set from
/// the other side (`rule:tooling/strict-docs`). `private(set)` is a visibility
/// for writes rather than for the declaration and is not it.
fn visibility(modifiers: &[Modifier]) -> &'static str {
    if modifiers.contains(&Modifier::Private) {
        "private"
    } else if modifiers.contains(&Modifier::Protected) {
        "protected"
    } else {
        "public"
    }
}

/// One user property: its name with the `$` a program writes it with, its
/// [`property_signature`], its declared `type`, and its card.
///
/// `type` is the declared type's source text without the `readonly` and
/// `lateinit` modifiers, `?int` for `public readonly ?int $count`: the spelling
/// a user constant's `type` has, so a consumer reads the type without parsing
/// `signature`. A property always declares a type, so it always has the key.
fn user_property_json(
    property: &PropertyMember,
    doc: Option<&DocComment>,
    src: &SourceFile,
) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(text(src, property.name)));
    out.insert("kind".into(), Value::from("property"));
    out.insert(
        "visibility".into(),
        Value::from(visibility(&property.modifiers)),
    );
    out.insert(
        "signature".into(),
        Value::from(property_signature(property, src)),
    );
    out.insert("type".into(), Value::from(text(src, property.ty.span)));
    put_doc(&mut out, doc, src, &[]);
    Value::Object(out)
}

/// One user constant: [`constant_json`]'s keys, with `type` absent where the
/// declaration left the type out — which PHP 8.3 allows and this document
/// reports rather than guesses.
fn user_constant_json(constant: &ConstMember, doc: Option<&DocComment>, src: &SourceFile) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(text(src, constant.name)));
    out.insert(
        "visibility".into(),
        Value::from(visibility(&constant.modifiers)),
    );
    if let Some(ty) = &constant.ty {
        out.insert("type".into(), Value::from(text(src, ty.span)));
    }
    out.insert("value".into(), Value::from(text(src, constant.value.span)));
    put_doc(&mut out, doc, src, &[]);
    Value::Object(out)
}

/// One user enum: its name, its backing type when written, its cases with
/// their own cards, and its own card.
///
/// A case's card sits on the case rather than in the enum's, which is where
/// the registry's [`EnumDoc`] keeps it — a `Core` enum's cases are documented
/// in one Rust literal, and a program's are documented each above its own
/// line.
///
/// `name` is the spelling a program reaches the enum by: `N\Volume` for one
/// written at file scope, `N\Order::Status` for one a class or interface body
/// owns (`rule:enums/class-scoped-enum`). `doc` is the `///` run above it,
/// which hangs on the [`ClassMember`] at the second site and on the
/// declaration itself at the first, as an alias's does.
fn user_enum_json(
    decl: &EnumDecl,
    doc: Option<&DocComment>,
    src: &SourceFile,
    name: String,
) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(name.as_str()));
    if let Some(backing) = &decl.backing {
        out.insert("backing".into(), Value::from(text(src, backing.span)));
    }
    let cases: Vec<Value> = decl
        .cases
        .iter()
        .map(|case| {
            let mut out = Map::new();
            out.insert("name".into(), Value::from(text(src, case.name.span)));
            if let Some(value) = &case.value {
                out.insert("value".into(), Value::from(text(src, value.span)));
            }
            put_doc(&mut out, case.doc.as_ref(), src, &[]);
            Value::Object(out)
        })
        .collect();
    out.insert("cases".into(), Value::Array(cases));
    put_values(&mut out, "types", alias_cards(&decl.members, src, &name));
    put_doc(&mut out, doc, src, &[]);
    Value::Object(out)
}

/// One `type` alias: its name, the type expression it stands for, and its card.
///
/// `name` is the spelling a program reaches the alias by, and it is the whole
/// difference between the two declaration sites `rule:types/type-alias` names:
/// `N\Greeting` for one written at file scope, `N\Greeter::Card` for one a body
/// owns. `doc` is the `///` run above it, which hangs on the [`ClassMember`] at
/// the second site and on the declaration itself at the first.
fn user_alias_json(
    decl: &TypeAliasDecl,
    doc: Option<&DocComment>,
    src: &SourceFile,
    name: String,
) -> Value {
    let mut out = Map::new();
    out.insert("name".into(), Value::from(name));
    out.insert("type".into(), Value::from(text(src, decl.ty.span)));
    put_doc(&mut out, doc, src, &[]);
    Value::Object(out)
}

/// The `type` aliases a body owns, each named `Owner::Name` under `owner`'s own
/// already-qualified name.
///
/// They go in the roster the file-scope form already fills rather than beside
/// `members`: an alias declares no value, takes no visibility and is gone by
/// runtime, so a consumer rendering both declaration sites renders one card
/// shape twice instead of telling two apart.
fn alias_cards(members: &[ClassMember], src: &SourceFile, owner: &str) -> Vec<Value> {
    members
        .iter()
        .filter_map(|member| match &member.kind {
            ClassMemberKind::TypeAlias(alias) => Some(user_alias_json(
                alias,
                member.doc.as_ref(),
                src,
                format!("{owner}::{}", text(src, alias.name.span)),
            )),
            _ => None,
        })
        .collect()
}

/// Inserts `doc` only where a `///` run was written above the declaration.
///
/// A run that says nothing still emits an empty object, exactly as an unwritten
/// registry card does: the absent key means "not documented", and an empty one
/// means "documented, and the author wrote nothing" — a distinction
/// `nvs check --strict-docs` is about to depend on.
///
/// The card has the `Core` card's keys, from [`doc_json`]: `short`, `params`
/// as `{name, desc}` in the order `names` lists the parameters, `return`, and
/// `errors` as `{error, desc}`, then `see` and `example`. Each is left out when
/// it is empty. Each tag is written as it was written; the program half then
/// rewrites a `@see` file target from its program root
/// ([`Declared::rebase_see`]).
fn put_doc(
    out: &mut Map<String, Value>,
    doc: Option<&DocComment>,
    src: &SourceFile,
    names: &[&str],
) {
    let Some(doc) = doc else {
        return;
    };
    let mut card = Map::new();
    let prose = prose(doc, src);
    if !prose.is_empty() {
        card.insert("short".into(), Value::from(prose));
    }
    let params: Vec<Value> = doc
        .params(src.text(), names)
        .into_iter()
        .map(|(name, desc)| json!({ "name": name, "desc": desc }))
        .collect();
    put_values(&mut card, "params", params);
    if let Some(ret) = doc.returns(src.text()) {
        card.insert("return".into(), Value::from(ret));
    }
    let errors: Vec<Value> = doc
        .throws(src.text())
        .into_iter()
        .map(|(error, desc)| json!({ "error": error, "desc": desc }))
        .collect();
    put_values(&mut card, "errors", errors);
    for (key, kind) in [("see", DocTagKind::See), ("example", DocTagKind::Example)] {
        let named: Vec<Value> = doc
            .tags
            .iter()
            .filter(|tag| tag.kind == kind)
            .map(|tag| Value::from(text(src, tag.argument).trim()))
            .collect();
        put_values(&mut card, key, named);
    }
    out.insert("doc".into(), Value::Object(card));
}

/// A `///` run's prose: every line that is not a tag or a `/// TODO:`, with
/// its marker off.
///
/// One space after the marker is the separator and comes off with it; anything
/// further in is the author's own indentation, which a fenced code block in the
/// Markdown depends on. Which lines are a tag's is
/// [`DocComment::tag_of_line`]'s answer, so a line continuing the text of an
/// `@param`, `@return` or `@throws` belongs to its tag and not to the prose.
fn prose(doc: &DocComment, src: &SourceFile) -> String {
    let lines: Vec<&str> = doc
        .lines
        .iter()
        .filter(|line| !doc.is_todo(**line) && doc.tag_of_line(**line).is_none())
        .map(|line| {
            let line = text(src, *line).trim_start();
            let line = line.strip_prefix("///").unwrap_or(line);
            line.strip_prefix(' ').unwrap_or(line)
        })
        .collect();
    lines.join("\n").trim().to_owned()
}

/// `namespace` and `name` joined the way a program writes a qualified name,
/// and `name` alone at file scope.
fn qualify(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_owned()
    } else {
        format!("{namespace}\\{name}")
    }
}

/// A span's source text, or the empty string where the file cannot answer —
/// which a span this walk holds never is, every one of them having come from
/// this very file's parse.
fn text(src: &SourceFile, span: Span) -> &str {
    src.span_text(span).unwrap_or_default()
}

/// Inserts `key` as an array only when at least one value was built.
///
/// [`put_list`]'s rule over values that are already [`Value`]s, so the program
/// half omits an empty roster for the same reason the registry half does.
fn put_values(out: &mut Map<String, Value>, key: &str, values: Vec<Value>) {
    if !values.is_empty() {
        out.insert(key.into(), Value::Array(values));
    }
}

/// Inserts `key` only when `value` is written.
fn put_str(out: &mut Map<String, Value>, key: &str, value: &'static str) {
    if !value.is_empty() {
        out.insert(key.into(), Value::from(value));
    }
}

/// Inserts `key` as an array only when `items` holds at least one.
fn put_list<T>(out: &mut Map<String, Value>, key: &str, items: &[T], each: impl Fn(&T) -> Value) {
    if !items.is_empty() {
        out.insert(key.into(), Value::Array(items.iter().map(each).collect()));
    }
}

#[cfg(test)]
mod tests {
    use nvs_stdlib::registry::{CaseDoc, ShapeKeyDoc};

    use super::*;

    /// A card with every field written, including a shape-typed parameter —
    /// which no implemented member declares yet, so the emitter's half of
    /// [`ShapeKeyDoc`] is held here rather than through the binary.
    const FULL: MethodDoc = MethodDoc {
        short: "Does a thing.",
        params: &[ParamDoc {
            name: "parts",
            desc: "The parts.",
            shape: &[ShapeKeyDoc {
                key: "hour",
                ty: "int",
                desc: "The hour.",
            }],
        }],
        ret: "The thing.",
        errors: &[ErrorDoc {
            error: "LogicError",
            desc: "When it cannot.",
        }],
    };

    /// A card with nothing written yet.
    const EMPTY: MethodDoc = MethodDoc {
        short: "",
        params: &[],
        ret: "",
        errors: &[],
    };

    /// An enum's card with both fields written.
    const FULL_ENUM: EnumDoc = EnumDoc {
        short: "Chooses a thing.",
        cases: &[CaseDoc {
            name: "One",
            desc: "The first thing.",
        }],
    };

    /// An enum's card with nothing written yet.
    const EMPTY_ENUM: EnumDoc = EnumDoc {
        short: "",
        cases: &[],
    };

    /// `rule:tooling/meta-json`'s shape, key for key, from a card that fills every field.
    #[test]
    fn a_full_card_emits_every_field_of_the_contract() {
        assert_eq!(
            doc_json(&FULL),
            json!({
                "short": "Does a thing.",
                "params": [ { "name": "parts", "desc": "The parts.",
                              "shape": [ { "key": "hour", "type": "int", "desc": "The hour." } ] } ],
                "return": "The thing.",
                "errors": [ { "error": "LogicError", "desc": "When it cannot." } ]
            })
        );
    }

    /// An unwritten field is an absent key, never an empty one — the module
    /// doc's *What is omitted* rule.
    #[test]
    fn an_empty_card_emits_an_empty_object() {
        assert_eq!(doc_json(&EMPTY), json!({}));
    }

    /// `rule:tooling/meta-json`'s enum shape, key for key.
    #[test]
    fn a_full_enum_card_emits_every_field_of_the_contract() {
        assert_eq!(
            enum_doc_json(&FULL_ENUM),
            json!({
                "short": "Chooses a thing.",
                "cases": [ { "name": "One", "desc": "The first thing." } ]
            })
        );
    }

    /// The same omission rule, on an enum's card.
    #[test]
    fn an_empty_enum_card_emits_an_empty_object() {
        assert_eq!(enum_doc_json(&EMPTY_ENUM), json!({}));
    }

    /// A constant with nothing written is its name alone; one with a card
    /// carries it as `doc`.
    #[test]
    fn a_constant_carries_its_doc_only_when_written() {
        let unwritten = CoreConst {
            name: "X",
            ty: nvs_stdlib::registry::CoreTy::Int,
            value: nvs_stdlib::registry::Const::Int(1),
            desc: "",
        };
        assert_eq!(
            constant_json(&unwritten),
            json!({ "name": "X", "type": "int", "value": "1" })
        );
        let written = CoreConst {
            desc: "One.",
            ..unwritten
        };
        assert_eq!(
            constant_json(&written),
            json!({ "name": "X", "type": "int", "value": "1", "doc": "One." })
        );
    }

    /// The signature half spells a row the way a program writes the call:
    /// defaults aligned to the end, a bag last, a written type argument on
    /// the name — read off rows the registry ships.
    #[test]
    fn a_signature_is_the_specs_own_spelling() {
        let find = |class: &str, member: &str| -> &'static CoreMethod {
            nvs_stdlib::registry::class(class)
                .expect("a registered class")
                .members()
                .find(|row| row.name == member)
                .expect("a registered member")
        };
        assert_eq!(
            signature(find(r"Core\Str", "length")),
            "length(string $s): uint"
        );
        assert_eq!(
            signature(find(r"Core\Str", "format")),
            "format(string $template, mixed ...$arguments): string"
        );
        assert!(signature(find(r"Core\Arr", "sort")).starts_with("sort(array<T> $a, {"));
        assert!(signature(find(r"Core\Json", "decodeAs")).starts_with("decodeAs<T>("));
    }

    /// The document prints every class and every card, so it is recorded as
    /// reading both, whichever symbol a renderer goes on to show.
    #[test]
    fn the_document_records_every_class_and_every_card() {
        let (_, lines) = nvs_footprint::capture(document);
        assert!(lines.iter().any(|line| line == "class\t*"), "{lines:?}");
        assert!(lines.iter().any(|line| line == "card\t*"), "{lines:?}");
    }

    /// Every member of every class carries its signature keys, and every
    /// roster beside the registry is a non-empty table.
    #[test]
    fn every_member_carries_its_signature_half_and_every_roster_is_present() {
        let document = document();
        for class in document["classes"].as_array().expect("an array") {
            for member in class["members"].as_array().expect("an array") {
                assert!(member["kind"].is_string(), "{member}");
                assert!(member["signature"].is_string(), "{member}");
                assert!(member["returns"].is_string(), "{member}");
            }
        }
        for roster in [
            "exceptions",
            "interfaces",
            "attributes",
            "autoload",
            "directives",
            "settable",
        ] {
            assert!(
                !document[roster].as_array().expect("an array").is_empty(),
                "{roster} is empty"
            );
        }
        assert_eq!(document["exceptions"][0]["name"], "Throwable");
        assert!(document["exceptions"][0]["properties"].is_array());
    }

    /// Every class in the registry appears, and every one of its members —
    /// methods and then instance members, in the rosters' own order — and
    /// every one of its constants, in roster order, under a key that is absent
    /// for a class with none.
    #[test]
    fn the_document_lists_every_class_member_and_constant_in_registry_order() {
        let document = document();
        let classes = document["classes"].as_array().expect("an array");
        let (registry, builtin) = classes.split_at(CLASSES.len());
        assert!(
            builtin.iter().all(|class| class["name"]
                .as_str()
                .is_some_and(|n| n.starts_with(r"Novis\"))),
            "only the built-in components' classes follow the registry's"
        );
        for (class, emitted) in CLASSES.iter().zip(registry) {
            assert_eq!(emitted["name"], class.name);
            let names: Vec<&str> = emitted["members"]
                .as_array()
                .expect("an array")
                .iter()
                .map(|m| m["name"].as_str().expect("a name"))
                .collect();
            let expected: Vec<&str> = class
                .methods
                .iter()
                .chain(class.instance)
                .map(|m| m.name)
                .collect();
            assert_eq!(names, expected, "{}", class.name);

            let constants: Vec<&str> = emitted["constants"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .map(|c| c["name"].as_str().expect("a name"))
                        .collect()
                })
                .unwrap_or_default();
            let expected: Vec<&str> = class.constants.iter().map(|c| c.name).collect();
            assert_eq!(constants, expected, "{}", class.name);
        }
    }

    /// A component's engine class is internal, and so is an enum only the
    /// engine's signature uses, while one a public class's signature names
    /// is not.
    #[test]
    fn an_engine_class_and_its_own_enums_are_internal() {
        let document = document();
        let internal = |roster: &str, name: &str| {
            document[roster]
                .as_array()
                .expect("an array")
                .iter()
                .find(|item| item["name"] == name)
                .unwrap_or_else(|| panic!("{name} is listed"))["internal"]
                == true
        };
        assert!(internal("classes", r"Novis\Image\Codec"));
        assert!(!internal("classes", r"Novis\Image\Image"));
        assert!(internal("enums", r"Novis\Image\Image::Output"));
        assert!(!internal("enums", r"Novis\Image\Image::Fit"));
        let image = document["classes"]
            .as_array()
            .expect("an array")
            .iter()
            .find(|class| class["name"] == r"Novis\Image\Image")
            .expect("Image is listed");
        let alias = |name: &str| {
            image["types"]
                .as_array()
                .expect("an array")
                .iter()
                .find(|alias| alias["name"] == name)
                .unwrap_or_else(|| panic!("{name} is listed"))["internal"]
                == true
        };
        assert!(alias(r"Novis\Image\Image::Plan"));
        assert!(!alias(r"Novis\Image\Image::Info"));
    }

    /// Every enum in the registry appears, top-level, in the roster's order,
    /// and only the built-in components' enums follow it.
    #[test]
    fn the_document_lists_every_enum_in_roster_order() {
        let document = document();
        let names: Vec<&str> = document["enums"]
            .as_array()
            .expect("an array")
            .iter()
            .map(|e| e["name"].as_str().expect("a name"))
            .collect();
        let (registry, builtin) = names.split_at(ENUMS.len());
        let expected: Vec<&str> = ENUMS.iter().map(|e| e.name).collect();
        assert_eq!(registry, expected);
        assert!(
            builtin.iter().all(|name| name.starts_with(r"Novis\")),
            "{builtin:?}"
        );
    }

    /// A `Core` interface a program implements lists its members in a class
    /// instance member's shape: the same keys, the signature spelled the same
    /// way, and the member's card under `doc`.
    #[test]
    fn a_core_interface_lists_its_members_with_their_cards() {
        let document = document();
        let gate = document["interfaces"]
            .as_array()
            .expect("an array")
            .iter()
            .find(|row| row["name"] == r"Core\Router\Gate")
            .expect(r"`Core\Router\Gate` is listed");
        assert!(gate["doc"]["short"].is_string(), "{gate}");
        let members = gate["members"].as_array().expect("an array");
        let names: Vec<&str> = members
            .iter()
            .map(|m| m["name"].as_str().expect("a name"))
            .collect();
        assert_eq!(names, ["allows", "refused", "failed"]);

        let failed = &members[2];
        assert_eq!(failed["kind"], "instance");
        assert_eq!(failed["names"], json!(["route", "error"]));
        assert_eq!(failed["returns"], "void");
        let signature = failed["signature"].as_str().expect("a signature");
        assert!(
            signature.starts_with("failed(") && signature.ends_with("?Throwable $error): void"),
            "{signature}"
        );
        assert_eq!(failed["params"][1]["name"], "error");
        assert!(failed["doc"]["short"].is_string(), "{failed}");
        assert_eq!(failed["doc"]["params"][0]["name"], "route");
        assert!(failed["doc"]["return"].is_string(), "{failed}");
    }
}
