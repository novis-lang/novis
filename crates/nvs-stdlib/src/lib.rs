//! Novis's Tier 0 standard library: every `Core` member, written in native
//! Rust, plus the signature registry the compiler resolves a call against.
//!
//! `rule:core-api/five-placements`
//! makes this "compiled into the binary, native, direct heap access, no
//! boundary," and it is meant literally: no part of `Core` is written in
//! Novis. `rule:core-api/shape-rules` fixes every member's *shape*, and this
//! crate holds every *signature*, in two forms: a resolvable entry in
//! [`registry::CLASSES`], which `nvs meta --json` publishes and which is the one
//! source of every signature (`rule:core-api/field-wise-precedence`), and a
//! callable symbol in [`symbols`].
//!
//! # One module per domain; adding a class is two lines
//!
//! A domain module ([`arr`], [`json`], [`math`], [`regex`], [`mod@str`], [`time`])
//! holds everything about its class: the
//! implementations, each an `rule:errors/propagation` helper entry point; a `pub const CLASS`
//! carrying that class's registry rows; and a `pub(crate) fn address` answering
//! for its own symbols and nothing else, with each symbol's `nvs_runtime::Entry`:
//! the borrowed address, and the owning one for a member that owns its subject
//! (see [`owning_entry`]). A domain with more than one class —
//! [`regex`], [`time`] — names each `CLASS` after it and keeps one `address`
//! arm per class, so the "one file per domain" rule still holds.
//!
//! [`registry`] holds the *shapes* those rows are written in ([`registry::CoreTy`],
//! [`registry::CoreMethod`], …) plus [`registry::CLASSES`], the list of every
//! domain's `CLASS`. `bun nv render` writes that list into `classes.rs` from the
//! `// rank: N` line above each `CoreClass` const. The compiler (`nvs-types`)
//! seeds its signature table from that list, so
//! `Core\Arr::count($a)` resolves through exactly the machinery a user-declared
//! static call already does.
//!
//! The point of the split is collision surface, not file size. With one flat
//! table and one flat match, every new member would edit the same two places,
//! so two sessions adding two different domains would always conflict. Here
//! **adding a member touches one file**, and adding a *class* adds its const
//! with a rank, a rendered line in [`registry::CLASSES`], and one `.or_else`
//! in [`symbols`].
//!
//! Keeping metadata and implementation in one crate is what makes a member
//! impossible to half-add: a registry row naming a symbol nothing defines fails
//! to link, and an implementation nothing registers is dead code the compiler
//! warns about.
//!
//! Three modules are not domains, and all exist for the same reason — more
//! than one domain reaches for what they hold, so no domain may decide it
//! alone. `granularity` holds `rule:types/string-is-utf8`'s answer to "what unit does a
//! `string` count in"; `ordering` holds what "smaller" means with no
//! comparator given, which `Core\Arr::sort`/`min`/`max` and
//! `Core\Math::min`/`max`/`clamp` would otherwise be free to answer
//! differently; [`instance`] holds what a value of a `Core`-owned class *is*,
//! which `Core\Time`'s types, the `Core\ObjectMap`/`ObjectSet`/`Heap`
//! collections and `Core\Uri` all answer the same way `Core\Regex`'s `Match`
//! does.
//!
//! # A `Core` call is a helper call
//!
//! Every member has the one signature
//! `rule:errors/propagation` makes normative for
//! a runtime helper — `extern "C" fn(*mut Ctx, *const Value, *mut Value) -> i32`
//! — reached through [`nvs_runtime::nvs_helper!`], so `nvs-codegen` emits a
//! `Core` call through the *same* path it already emits
//! `nvs_ir::ir::InstKind::HelperCall` through, with no per-member Cranelift
//! signature anywhere. The consequences are the helper convention's, not new
//! policy:
//!
//! * **Arguments are borrowed, never consumed.** A helper body receives
//!   `&[Value]` and releases nothing, so the caller keeps owning every
//!   reference it passed. This is the opposite of an Novis method call, whose
//!   callee owns its parameters — and it is what `rule:core-api/shape-rules`'s R3 purity rule
//!   makes safe: no `Core` member stores its argument. A member whose
//!   signature makes it own its subject has a second entry, written by
//!   `nvs_runtime::nvs_helper!`'s owning form, which consumes the first
//!   argument's reference on success and leaves it with the caller on an
//!   error.
//! * **A returned heap value carries one fresh reference**, which the caller
//!   owns, exactly like `nvs_str_concat`'s result.
//! * **Failure is a `Fault`**, which becomes `rule:errors/propagation`'s `THROWN` or `FATAL`
//!   status; nothing unwinds. A `Fault::thrown_as` names which of the
//!   `Core\Error` tree's classes a `catch` will see — `Core\Json::decode` answers with
//!   `ParseError` — and a bare `Fault::thrown` means `RuntimeError`, which is
//!   what a failure with nothing more specific to say is.
//!
//! # Every shape a `Core` signature writes can be stated
//!
//! [`registry::CoreTy`] spells the whole of what a `Core` signature writes,
//! and each variant's own doc comment is the home for what it
//! is and what it costs: a union in either direction, a `Core`-owned enum, a
//! `Core`-owned instance ([`instance`] is the value behind it), a sequence, a
//! `decimal`, `rule:core-api/shape-rules` R2's options bag, a shape parameter
//! carrying its arms, a variadic tail, and
//! `rule:expressions/nullable-conversion`'s `?T` — including as a parameter
//! defaulting to `null`, which `Core\Str::slice`'s `?int $length = null`
//! declares. A class constant sits beside them on [`registry::CoreConst`]
//! rather than in the enum, since a constant has a value and no signature.
//!
//! A **named** or `...spread` argument at such a call is spelled too. Every
//! parameter's name is on the row — [`registry::CoreMethod::names`], one per
//! positional slot, the trailing bag under [`registry::OPTIONS_NAME`] — and
//! that row is the name `nvs meta --json` publishes. That is
//! `rule:core-api/shape-rules` R2's "a parameter's name is compatibility
//! surface, versioned where its type is". `nvs_types::core_lib` reads them
//! into `MethodSig::param_names`, so a `name:` at a `Core` call site resolves
//! through the machinery a user-declared method's does — the same slot
//! mapping, the same skipped default, and the same refusal for a name that
//! reaches no parameter or reaches a variadic tail.
//! [`registry::ParamDoc::name`] is a *key* into that list rather than a second
//! copy of it.
//!
//! So a new member needs its row and its body, and never a new shape in
//! [`registry::CoreTy`].
//!
//! **A type variable is inferred, never declared by user code.**
//! `rule:types/declaration`'s *Revisiting* section scopes `<T>` to
//! declarations the compiler owns, which is exactly what
//! [`registry::CoreTy::Var`] is; `nvs-types` owns the unification and
//! substitution, and its own docs are the home for what that does and does not
//! do yet.
//!
//! # What measures the roster
//!
//! The registry is the only source of what `Core` has: the website's Core
//! reference, its `/llms-full.txt` and `nvs meta --json` are all built from it.
//! `tests/conformance_coverage.rs` measures it against the corpus: a
//! registered member with no `.nvst` case that calls it fails
//! `cargo test -p nvs-stdlib`.

pub mod added_slot;
pub mod arr;
mod ast;
mod attributes;
mod bigint;
mod budget;
mod bus;
mod byte_source;
mod bytes;
mod cache;
// `pub` for the two predicates `nvs_types::capability` reads — the class's own
// spelling and `rule:security/capability-roster-is-closed`'s roster — so that the checker's refusal holds no
// copy of either. `cldr` is `pub` for the same reason one grammar over.
pub mod cap;
mod channel;
mod classes;
pub mod cldr;
pub mod cli;
mod command;
mod compress;
mod config;
mod crypto;
mod csrf;
mod csv;
mod cursor;
// `pub` for [`db::check`]'s three refusals, which are `rule:core-classes/db-compile-time-query-checking`'s half of
// the intrinsic pass and the only things `nvs-types` reads here — for `cap`'s
// reason exactly: the checker's refusal holds no second copy of a grammar this
// crate already owns.
pub mod db;
mod debug;
mod decimal;
mod encoding;
mod env;
pub mod ext_record;
mod fatal;
mod file_transfer;
pub mod format;
#[doc(hidden)]
pub mod fuzz;
pub mod granularity;
mod hash;
mod heap;
pub mod html;
mod http;
mod identity_store;
mod imap;
mod instance;
pub mod io;
mod issue;
pub mod json;
mod jwe;
mod jwt;
mod keyring;
pub mod ldap;
mod log;
mod mail;
mod markdown;
pub mod math;
pub mod metrics;
mod mime;
pub mod moved;
mod multipart;
mod net;
mod objmap;
mod objset;
mod ordering;
mod os;
mod out;
mod passkey;
mod password;
pub mod path;
// `pub` for the lines `nvs` prints, which escape the characters `Core` replaces.
pub mod printable;
mod process;
mod program;
// `pub` for [`queue::schema`] and the statements beside it: `rule:core-classes/queue-storage-is-a-table`'s schema is written
// beside the statements that read its columns, and `nvs queue migrate` in `nvs-cli` is a second
// crate that has to run it — in whichever dialect the block it was pointed at speaks. The
// members themselves are reached the way every other class's are, through [`registry`].
pub mod queue;
pub mod random;
mod ratelimit;
mod reflect;
pub mod regex;
pub mod registry;
// `pub` for [`request::is_known_verb`] alone: `nvs_server::Reply::not_implemented`'s door refuses a verb outside
// `Core\Http\Method`'s eight with a `501` before an isolate exists, and the roster is this
// module's — a second copy of it in the crate that accepts connections would be a second
// answer. The members themselves are reached the way every other class's are, through
// [`registry`].
pub mod request;
mod response;
pub mod router;
mod scratch;
pub mod script;
mod secret;
mod serialize;
mod server;
// `pub` for [`session::cookie_in`] alone, and for [`request`]'s reason one notch along: the door
// verifies a CSRF token against the session a request rides under
// (`rule:security/csrf-is-on-by-default`), before an isolate exists, and the cookie's name and its
// default are this module's. The members themselves are reached the way every other class's are,
// through [`registry`].
pub mod session;
mod signal;
mod signature;
mod signed_cookie;
mod site;
mod socket;
mod sort;
mod sse;
mod storage;
pub mod str;
mod taint;
mod task;
mod test;
pub mod time;
mod tls_fix;
mod topic;
mod totp;
pub mod uri;
pub mod uuid;
mod validate;
mod webpush;
mod xml;
mod zip;

/// `rule:core-classes/derive-attribute`'s derived-codec field list, re-exported from where it is
/// *consumed*.
///
/// The struct lives in `nvs-runtime` because that is the deepest crate that
/// holds one — `nvs_runtime::ClassDesc` carries the finished list. `nvs-types`
/// and `nvs-ir` each produce a stage of it and neither depends on the runtime
/// directly, so they reach it through this crate, which they already treat as
/// the home of the `Core` contract.
pub use nvs_runtime::{
    AllowedValues, CodecElement, CodecField, CodecTy, EnumCases, FieldDefault, FoundRow,
};

/// The reader of a `Core\Xml\Node::find` selector, which the checker runs over
/// a literal one (`rule:expressions/intrinsic-constant-arguments`).
pub use xml::validate_selector;

/// `rule:types/string-holes`'s scanner, re-exported for the reason above: the
/// checker reads a literal with the same scanner the run-time conversion uses.
pub use nvs_runtime::holes;

/// `rule:core-classes/html-template`'s folded constant needs a `Core` class's
/// descriptor address while it is being compiled, and `instance` is where the
/// process's one table lives. Re-exported rather than moved, so the roster
/// stays beside the table it reads.
pub use instance::class_descriptors;

/// The slot of a `Core` class's read-only property `field`, the position of its
/// name in the class's slot list: `$class->name` on a `Core\Program\FoundClass`
/// row is a slot read, as a program's own property is. `None` where `class` is
/// no `Core` class or has no such property.
#[must_use]
pub fn core_property_slot(class: &str, field: &str) -> Option<usize> {
    let class = registry::class(class)?;
    class
        .properties
        .iter()
        .any(|property| property.name == field)
        .then(|| class.slots.iter().position(|slot| *slot == field))
        .flatten()
}

/// The slot named `field` of the `Core` class `class`, a hidden slot included:
/// the slot a lowered write of a `Core\Program\FoundClass` row's `class`
/// fills. The checker lets a program read only
/// [`core_property_slot`]'s slots, so codegen may resolve any name the IR
/// writes. `None` where `class` is no `Core` class or has no such slot.
#[must_use]
pub fn core_slot(class: &str, field: &str) -> Option<usize> {
    registry::class(class)?
        .slots
        .iter()
        .position(|slot| *slot == field)
}

/// Every class's and enum's `Core\Reflect` description, written into a unit's
/// table once before it is shared. `nvs-codegen` calls it from both builders.
pub use reflect::{build_descriptions, build_descriptions_sharing};

/// The checker's question about a `Core` class's identity: whether a value can
/// be an instance of one at all, which is what `nvs_types` admits a written
/// name as a downcast target on. Re-exported beside the roster above because
/// it is the same skip asked one class at a time.
pub use instance::{class_has_descriptor, class_has_instances, walk_classes};

/// The resolver an embedder installs on a context at boot, so a serialized
/// `Core` instance resolves on the way back in — `nvs_runtime::Ctx`'s
/// `set_core_classes`, whose one caller is `nvs_codegen::Unit::install_in`.
/// Re-exported beside the roster above because both are the same leaked table
/// read from outside this crate.
pub use instance::core_class_desc;

/// `Core\Cache::memory()`'s tier, created before the cores that will share it —
/// `nvs serve` calls this as its fleet starts. The function's own doc owns why a
/// tier that no caller armed is still correct.
pub use cache::arm_memory_tier;

/// `rule:config/a-fleet-entry-fires-at-most-once-under-a-lease`'s lease over the
/// shared tier, which `nvs serve` is the only caller of — its own doc owns why
/// the ticker cannot reach this store itself. Re-exported rather than moved, for
/// [`arm_memory_tier`]'s reason: it is two commands on a connection this crate
/// owns, and it belongs beside that connection.
pub use cache::Lease;

/// The startup log's line for each `[mail.<name>.limits]`: whether the account is counted across
/// the servers in `[cache.shared]` or in each server process alone. `nvs serve` is the one caller.
pub use mail::limits_notes as mail_limits_notes;

/// A publish with no program behind it, which `nvs run --events` is the one
/// caller of. Re-exported rather than made public with its module, because the
/// rest of `Core\Topic` is reached through [`registry`] like every other class.
pub use topic::publish_text;

/// `Core\Program\FoundClass`'s full name, the row class of `Core\Program::classes`, whose
/// answer `nvs_types::program` builds as a type.
pub use program::{FOUND_CLASS_NAME, found_row};

/// The word that tells `Core\Config::get` its name is a literal secret
/// directive, which `nvs-types` re-exports for `nvs-ir` beside the regex and
/// CLDR words. Re-exported rather than made public with its module, for
/// [`publish_text`]'s reason.
pub use config::PREPARED_APPLICATION as CONFIG_PREPARED_APPLICATION;
pub use config::PREPARED_SECRET as CONFIG_PREPARED_SECRET;

pub use byte_source::{extension_source_range, extension_source_size};
/// A guest's log line as a record of its request, which `nvs_cli`'s extension host is the one
/// caller of. Re-exported rather than made public with its module, for [`publish_text`]'s reason.
pub use compress::decompression_ceiling;
/// The operator's streamed decompression bound, which `nvs_cli`'s extension host clamps a
/// component's streamed parts to. Re-exported rather than made public with its module, for
/// [`publish_text`]'s reason.
pub use compress::streamed_decompression_ceiling;
/// The wait one `Retry-After` value gives, which `Core\Http\Response::retryAfter` returns. Its
/// test reads it beside the queue's retry hint, so a job's wait is checked from the header's
/// text to the row's `run_at`. Re-exported rather than made public with its module, for
/// [`publish_text`]'s reason.
pub use http::transport::retry_after_wait;
pub use http::{
    ExtensionReply, ToolBounds, ToolRefusal, ToolReply, ToolStream, extension_send, tool_get,
    tool_stream,
};
pub use log::extension_line;
/// The values the test hooks receive, which `nvs_cli`'s test runner is the one builder of.
/// Re-exported rather than made public with its module, for [`publish_text`]'s reason.
pub use test::hooks::{Counts as TestCounts, outcome as test_outcome, summary as test_summary};

use registry::CoreClass;

/// The text of a `string` argument, for the member `who` names.
///
/// # Errors
///
/// A [`nvs_runtime::Fault::fatal`] naming `who`. The member's row declares a `string` there, so
/// `E0401` refuses any other argument at the call, and another tag is compiled code's bug. `bytes`
/// is its own tag over the same allocation and fails here too, which keeps binary data out of a
/// text format.
pub(crate) fn string_arg(
    value: &nvs_runtime::Value,
    who: impl std::fmt::Display,
) -> Result<&str, nvs_runtime::Fault> {
    value.as_text().ok_or_else(|| {
        nvs_runtime::Fault::fatal(format!(
            "{who} expected a `string`, got tag {}",
            value.tag_byte()
        ))
    })
}

/// Every `Core` implementation's symbol and address, for the JIT to resolve
/// against — the same shape and the same purpose as
/// [`nvs_runtime::symbols`], which `nvs-codegen` already registers.
///
/// Deliberately derived from [`registry::CLASSES`] rather than written out a
/// second time: a member is registered once, and this looks its address up by
/// asking each domain module in turn for one of *its* symbols.
///
/// **One `.or_else` per class, never one arm per member.** Each domain owns
/// its own `address` function beside its implementations, so adding a member
/// touches that module alone. Adding a class adds one line here, and
/// `bun nv render` adds its line to [`registry::CLASSES`].
///
/// # Panics
///
/// Panics naming the symbol if [`registry::CLASSES`] registers one no domain
/// claims. Both halves live in this crate, so that is a build-time oversight
/// rather than anything a program could cause.
#[must_use]
pub fn symbols() -> Vec<(&'static str, *const u8)> {
    entries()
        // A member written in `nvs_helper!`'s owning form has a second entry,
        // `<symbol>_owned`, which the JIT resolves beside the borrowed one.
        .flat_map(|(symbol, entry)| {
            std::iter::once((symbol, entry.address))
                .chain(entry.owned.map(|owned| (owned.symbol, owned.address)))
        })
        .collect()
}

/// The number of argument slots the helper at `symbol` reads, for each `Core`
/// symbol, each owning entry and each of [`nvs_runtime::helper_entries`].
/// `None` for a symbol that is no helper, and for one whose count is the call
/// site's.
///
/// The code generator compares it with the slots of every helper call it
/// writes. A helper reads its arity and not the caller's count, so a shorter
/// list would make it read past the slots.
///
/// **What it spends:** one table per process, built at the first compile, with
/// about 1,250 entries of 24 bytes, and one lookup per helper call compiled.
#[must_use]
pub fn arity_of(symbol: &str) -> Option<usize> {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    static ARITIES: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    ARITIES
        .get_or_init(|| {
            nvs_runtime::helper_entries()
                .into_iter()
                .map(|(symbol, entry)| (symbol, entry.arity()))
                .chain(entries().flat_map(|(symbol, entry)| {
                    std::iter::once((symbol, entry.arity))
                        .chain(entry.owned.map(|owned| (owned.symbol, entry.arity)))
                }))
                .collect()
        })
        .get(symbol)
        .copied()
}

/// Every symbol this crate registers, with its entries.
///
/// # Panics
///
/// As [`symbols`].
fn entries() -> impl Iterator<Item = (&'static str, nvs_runtime::Entry)> {
    registry::CLASSES
        .iter()
        .flat_map(CoreClass::members)
        .map(|method| method.symbol)
        // A constructible class's `new` symbol is not a member of it — see
        // [`registry::CONSTRUCTORS`] and `instance`'s module docs — so the two
        // rosters are chained rather than the constructor being folded into
        // one of them.
        .chain(registry::CONSTRUCTORS.iter().map(|(_, new)| new.symbol))
        // The collections' keyed constructors, which build the same class as
        // its `CONSTRUCTORS` row and so have no row of their own.
        .chain(
            registry::KEYED_CONSTRUCTORS
                .iter()
                .map(|(_, _, symbol)| *symbol),
        )
        // `rule:routing/link-target-and-params-are-checked`'s two prepared link implementations, which no member row
        // names on purpose — `router::link`'s own docs own why one member has
        // two entry points.
        .chain(router::link::SYMBOLS)
        // `rule:security/isolate-shares-nothing`'s two constructs, which are syntax rather than members and
        // so have no row to be found through — `script`'s own module doc owns
        // why a `spawn script`/`await` symbol may not be callable by name.
        .chain([
            script::SPAWN_SYMBOL,
            script::SPAWN_METHOD_SYMBOL,
            script::AWAIT_SYMBOL,
        ])
        // The sink carriers' row-less symbols, which are constructs rather than
        // members for the same reason those two are: `rule:core-classes/html-auto-escape`'s
        // lift is `as` on a string literal, its `Markup + Markup` and
        // `rule:tooling/text-is-the-one-raw-path`'s `Text + Text` are an operator, and
        // `rule:core-classes/html-template`'s pair is an html template's segment
        // and hole. Each is reachable only from the lowering of the construct
        // that spells it, which is what a row would undo — `html`'s and
        // `cli`'s own module docs own why.
        .chain([
            html::MARKUP_SYMBOL,
            html::MARKUP_CONCAT_SYMBOL,
            html::MARKUP_APPEND_SYMBOL,
            html::ESCAPE_TEXT_SYMBOL,
            html::MARKUP_TEXT_SYMBOL,
            cli::TEXT_CONCAT_SYMBOL,
            cli::TEXT_APPEND_SYMBOL,
        ])
        // One placeholder of a literal `Core\Str::format` template, which the
        // call's own lowering reaches — `format::PIECE_SYMBOL` owns why it has
        // no row.
        .chain([format::PIECE_SYMBOL])
        // The check of `Core\Queue\TryLater`'s `after`, which only that class's
        // synthesized constructor reaches — see `queue::TRY_LATER_AFTER_SYMBOL`.
        .chain([queue::TRY_LATER_AFTER_SYMBOL])
        .map(|symbol| (symbol, entry_of(symbol)))
}

/// The owning entry of the `Core` member whose borrowed symbol is `symbol`,
/// or `None` for a member that borrows its subject.
///
/// The lowering calls the entry's symbol where it moves or lends the subject
/// in the entry's slot (`nvs_runtime`'s `owned` module states the protocol). A
/// symbol no domain claims has no owning entry, so a wrong answer can only
/// miss a move.
#[must_use]
pub fn owning_entry(symbol: &str) -> Option<nvs_runtime::Owned> {
    lookup(symbol)?.owned
}

/// One registered symbol's borrowed address, asking each domain module in
/// turn.
///
/// # Panics
///
/// Panics naming the symbol if no domain claims it.
fn address_of(symbol: &'static str) -> *const u8 {
    entry_of(symbol).address
}

/// [`lookup`], for a symbol a row registers.
///
/// # Panics
///
/// Panics naming the symbol if no domain claims it.
fn entry_of(symbol: &'static str) -> nvs_runtime::Entry {
    lookup(symbol)
        .unwrap_or_else(|| panic!("nvs-stdlib registers `{symbol}` with no implementation address"))
}

/// One symbol's entries, asking each domain module in turn, or `None` where
/// no domain claims it.
fn lookup(symbol: &str) -> Option<nvs_runtime::Entry> {
    str::address(symbol)
        .or_else(|| arr::address(symbol))
        .or_else(|| ast::address(symbol))
        .or_else(|| attributes::address(symbol))
        .or_else(|| budget::address(symbol))
        .or_else(|| bigint::address(symbol))
        .or_else(|| bytes::address(symbol))
        .or_else(|| cache::address(symbol))
        .or_else(|| cap::address(symbol))
        .or_else(|| channel::address(symbol))
        .or_else(|| cldr::address(symbol))
        .or_else(|| cli::address(symbol))
        .or_else(|| command::address(symbol))
        .or_else(|| compress::address(symbol))
        .or_else(|| config::address(symbol))
        .or_else(|| crypto::address(symbol))
        .or_else(|| csrf::address(symbol))
        .or_else(|| csv::address(symbol))
        .or_else(|| cursor::address(symbol))
        .or_else(|| db::address(symbol))
        .or_else(|| debug::address(symbol))
        .or_else(|| decimal::address(symbol))
        .or_else(|| encoding::address(symbol))
        .or_else(|| env::address(symbol))
        .or_else(|| fatal::address(symbol))
        .or_else(|| format::address(symbol))
        .or_else(|| io::address(symbol))
        .or_else(|| hash::address(symbol))
        .or_else(|| heap::address(symbol))
        .or_else(|| html::address(symbol))
        .or_else(|| http::address(symbol))
        .or_else(|| json::address(symbol))
        .or_else(|| jwe::address(symbol))
        .or_else(|| jwt::address(symbol))
        .or_else(|| imap::address(symbol))
        .or_else(|| file_transfer::address(symbol))
        .or_else(|| ldap::address(symbol))
        .or_else(|| log::address(symbol))
        .or_else(|| markdown::address(symbol))
        .or_else(|| mail::address(symbol))
        .or_else(|| math::address(symbol))
        .or_else(|| metrics::address(symbol))
        .or_else(|| mime::address(symbol))
        .or_else(|| net::address(symbol))
        .or_else(|| objmap::address(symbol))
        .or_else(|| objset::address(symbol))
        .or_else(|| os::address(symbol))
        .or_else(|| out::address(symbol))
        .or_else(|| passkey::address(symbol))
        .or_else(|| password::address(symbol))
        .or_else(|| path::address(symbol))
        .or_else(|| process::address(symbol))
        .or_else(|| program::address(symbol))
        .or_else(|| queue::address(symbol))
        .or_else(|| zip::address(symbol))
        .or_else(|| random::address(symbol))
        .or_else(|| ratelimit::address(symbol))
        .or_else(|| reflect::address(symbol))
        .or_else(|| request::address(symbol))
        .or_else(|| response::address(symbol))
        .or_else(|| router::address(symbol))
        .or_else(|| regex::address(symbol))
        .or_else(|| script::address(symbol))
        .or_else(|| secret::address(symbol))
        .or_else(|| serialize::address(symbol))
        .or_else(|| server::address(symbol))
        .or_else(|| session::address(symbol))
        .or_else(|| signal::address(symbol))
        .or_else(|| signature::address(symbol))
        .or_else(|| signed_cookie::address(symbol))
        .or_else(|| socket::address(symbol))
        .or_else(|| sse::address(symbol))
        .or_else(|| storage::address(symbol))
        .or_else(|| taint::address(symbol))
        .or_else(|| task::address(symbol))
        .or_else(|| test::address(symbol))
        .or_else(|| test::hooks::address(symbol))
        .or_else(|| test::run::address(symbol))
        .or_else(|| test::records::address(symbol))
        .or_else(|| test::commands::address(symbol))
        .or_else(|| time::address(symbol))
        .or_else(|| topic::address(symbol))
        .or_else(|| totp::address(symbol))
        .or_else(|| uri::address(symbol))
        .or_else(|| uuid::address(symbol))
        .or_else(|| validate::address(symbol))
        .or_else(|| webpush::address(symbol))
        .or_else(|| xml::address(symbol))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frozen WebCrypto vector set, declared here for [`granting`]'s reason
    /// and stated once in its own module doc: a helper every module's cases
    /// share is declared inside this module rather than beside the modules that
    /// ship, because the capability guard scans a file down to its first
    /// `#[cfg(test)]`.
    pub(crate) mod vectors;

    /// The server that accepts and sends nothing, for the tests of a block's
    /// limits. Declared here for the reason above.
    pub(crate) mod silent;

    /// The measure of a call past its memory limit. Declared here for the
    /// reason above.
    pub(crate) mod limit;

    /// The scripted PostgreSQL server. Declared here for the reason above.
    pub(crate) mod postgres;

    /// A snapshot built from the text an operator would have written, for the
    /// reason `nvs_runtime::capability`'s own cases state: the boot path
    /// deserializes, so a case that constructed the typed tree directly would
    /// pin a grant no configuration file can express.
    ///
    /// Here rather than in each module that grants something, because a
    /// capability case in `process` and one in `http` ask the same question of
    /// the same loader, and a second copy would be a second reading of what a
    /// configuration file can say. Inside this module rather than beside it
    /// because `nvs_stdlib_reaches_the_os_only_through_the_gate` scans each file
    /// down to its *first* `#[cfg(test)]` and asserts there is only one.
    ///
    /// The path-scoped grants are canonicalized, as a boot canonicalizes them
    /// (`nvs_config::Snapshot`'s build), because the check compares a canonical
    /// argument against them. A case that grants a directory under the platform
    /// temporary root would otherwise pass only where that root is canonical:
    /// it is an 8.3 alias on some Windows machines and under the `/var` symlink
    /// on macOS.
    pub(crate) fn granting(written: &str) -> std::sync::Arc<nvs_config::Snapshot> {
        let table: toml::Table = written.parse().expect("the case writes valid TOML");
        let mut config: nvs_config::Config = table
            .clone()
            .try_into()
            .expect("the case writes a block this tree has");
        if let Some(capabilities) = config.capabilities.as_mut() {
            capabilities.canonicalize(&nvs_config::resolve::Disk);
        }
        std::sync::Arc::new(nvs_config::Snapshot {
            config,
            table,
            ..nvs_config::Snapshot::default()
        })
    }

    thread_local! {
        /// Whether [`spent_on_this_thread`] reports this thread's request as
        /// out of CPU time. Per thread, because each case runs on its own.
        static OUT_OF_CPU: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The process's CPU reading in this test binary: an hour for a thread
    /// [`out_of_cpu`] set, and no reading for every other one, so a case that
    /// never asks is charged nothing.
    fn spent_on_this_thread(_tree: usize) -> Option<std::time::Duration> {
        OUT_OF_CPU
            .with(std::cell::Cell::get)
            .then_some(std::time::Duration::from_secs(3_600))
    }

    /// Puts `ctx` under a CPU limit of one second it has already spent, so
    /// every `cpu_affords` past its floor refuses. Declared here for
    /// [`granting`]'s reason: the reading is one per process, and every case
    /// that needs it installs this same one.
    pub(crate) fn out_of_cpu(ctx: &mut nvs_runtime::Ctx) {
        nvs_runtime::install_cpu_spent(spent_on_this_thread);
        OUT_OF_CPU.with(|flag| flag.set(true));
        ctx.set_cpu_limit(1_000_000_000);
    }

    /// What `body` returns on a thread that has the stack a member may start
    /// with, [`nvs_runtime::STACK_RESERVE`]. For the readers of a crate that
    /// recurse: an input at their depth limit has to fit. An overflow ends the
    /// test process.
    ///
    /// A build with a sanitizer has larger frames, and no such build is
    /// shipped, so there the thread has eight times as much. `ASAN_OPTIONS` is
    /// how CI's job says that it runs one.
    pub(crate) fn on_the_reserve<T: Send + 'static>(
        body: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        let instrumented = std::env::var_os("ASAN_OPTIONS").is_some();
        std::thread::Builder::new()
            .stack_size(nvs_runtime::STACK_RESERVE * if instrumented { 8 } else { 1 })
            .spawn(body)
            .expect("a test thread is spawnable")
            .join()
            .expect("the thread does not panic")
    }

    /// The process's one outbound TLS client, and the self-signed `localhost`
    /// certificate it trusts — declared here for [`granting`]'s reason and one
    /// of its own.
    ///
    /// `rule:security/one-tls-client` is one client per process, and
    /// `nvs_host::tls::configure` settles exactly that: it answers a second call
    /// `AlreadyExists`, and it refuses outright once any session has run. So a
    /// case in `http::transport` that needs a trusted origin and one in `cache`
    /// that needs a handshake to go out at all cannot each build one — whichever
    /// ran first would decide the other's outcome from another module. This
    /// function is the one place it is built, and every case that needs a
    /// session calls it before opening one.
    ///
    /// The `OnceLock` is what makes the order not matter. The file is written
    /// rather than the certificate handed over directly, because the seam under
    /// test starts at the path an operator wrote and a case that skipped the
    /// encoding would be asserting against a path nothing runs.
    pub(crate) fn outbound_client() -> &'static (rustls::pki_types::CertificateDer<'static>, Vec<u8>)
    {
        static TRUSTED: std::sync::OnceLock<(rustls::pki_types::CertificateDer<'static>, Vec<u8>)> =
            std::sync::OnceLock::new();
        TRUSTED.get_or_init(|| {
            let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
                .expect("the loopback certificate could not be generated");
            // The client reads the file while it is built, so the directory can go after.
            let dir = nvs_repo::scratch("http-roots");
            let path = dir.join("roots.pem");
            std::fs::write(&path, issued.cert.pem()).expect("the roots file could not be written");
            nvs_host::tls::configure(&nvs_host::tls::ClientPolicy {
                roots: vec![path.to_string_lossy().into_owned()],
                ..nvs_host::tls::ClientPolicy::default()
            })
            .expect("the process's outbound client had already been built");
            (
                issued.cert.der().clone(),
                issued.signing_key.serialize_der(),
            )
        })
    }

    /// Every registered member — and every constructible class's `new` symbol
    /// — resolves to an address, which is the check the `symbols` panic
    /// exists for, run once rather than left to whichever program first calls
    /// the missing one.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "looks up every registered symbol by name, which Miri runs for minutes, and \
                  the registry is a constant with no smaller size"
    )]
    fn every_registered_member_has_an_implementation_address() {
        let symbols = symbols();
        assert_eq!(
            symbols.len(),
            registry::CLASSES
                .iter()
                .map(|class| class.members().count())
                .sum::<usize>()
                + registry::CONSTRUCTORS.len()
                // The collections' keyed constructors, which have no member
                // row of their own.
                + registry::KEYED_CONSTRUCTORS.len()
                // `rule:routing/link-target-and-params-are-checked`'s two prepared link entry points, which belong
                // to `Core\Router::url`/`::urlAbsolute` and to no row of their
                // own — see `router::link`.
                + router::link::SYMBOLS.len()
                // `rule:security/isolate-shares-nothing`'s `spawn script` — in its two entry forms, which
                // are two symbols and one construct — and `await`, `rule:core-classes/html-auto-escape`'s `as Markup` and `Markup + Markup`, `rule:tooling/styling-is-a-value-not-a-grammar`'s
                // `Text + Text`, and `rule:core-classes/html-template`'s html
                // template, whose segment and hole are a second pair behind one
                // construct, and the two carriers' `$x = $x + …` appends: ten
                // symbols behind six constructs, each syntax rather than a
                // call, so none of them has a row either — see `script`'s,
                // `html`'s and `cli`'s module docs.
                + 10
                // One placeholder of a literal `Core\Str::format` template —
                // see `format::PIECE_SYMBOL`.
                + 1
                // The check of `Core\Queue\TryLater`'s `after` — see
                // `queue::TRY_LATER_AFTER_SYMBOL`.
                + 1
                // The `<symbol>_owned` entry of each member written in
                // `nvs_helper!`'s owning form.
                + registry::CLASSES
                    .iter()
                    .flat_map(CoreClass::members)
                    .filter(|method| owning_entry(method.symbol).is_some())
                    .count()
        );
        assert!(symbols.iter().all(|(_, address)| !address.is_null()));
    }

    /// A symbol names one *member*, and more than one row may carry it only
    /// where they are that member declared on two classes.
    ///
    /// The symbol is what the JIT resolves against, so two unrelated members
    /// sharing one would silently call the same code — which is what this
    /// still refuses, and the whole of what it refused when it was written.
    /// What it now admits is
    /// `rule:classes/no-traits`'s
    /// `by` delegation, whose entire content is that the two rows *are* one
    /// member: `Core\Db\Transaction implements Queryable by $connection`
    /// (`rule:core-classes/db-transactions`, and the first
    /// `Core` type to use the construct) declares the interface once on the
    /// connection and forwards it, so a second body under a second symbol
    /// would be exactly the drift the delegation exists to prevent. The price
    /// is that a shared symbol has to carry the same spelling and the same
    /// signature at every row — so a paste error between two different
    /// members fails here as it always did.
    #[test]
    fn a_shared_symbol_is_one_member_declared_more_than_once() {
        let mut rows: Vec<&registry::CoreMethod> = registry::CLASSES
            .iter()
            .flat_map(CoreClass::members)
            .collect();
        rows.sort_unstable_by_key(|row| row.symbol);
        for pair in rows.windows(2) {
            let (left, right) = (pair[0], pair[1]);
            if left.symbol != right.symbol {
                continue;
            }
            assert_eq!(
                left.name, right.name,
                "`{}` is carried by two differently named members",
                left.symbol
            );
            assert_eq!(
                (
                    left.names,
                    format!("{:?}{:?}{:?}", left.params, left.defaults, left.return_ty)
                ),
                (
                    right.names,
                    format!(
                        "{:?}{:?}{:?}",
                        right.params, right.defaults, right.return_ty
                    )
                ),
                "`{}` is carried by two different signatures of `{}`",
                left.symbol,
                left.name
            );
        }
    }

    /// `held` as a `string` [`nvs_runtime::Value`] — every argument the members
    /// below take except `Core\Regex::compile`'s four option slots and
    /// `Core\Time\DateTime::parse`'s zone.
    fn text(held: &str) -> nvs_runtime::Value {
        nvs_runtime::Value::text(held)
    }

    /// Runs `member` at the `rule:errors/propagation` boundary compiled code
    /// reaches it at, over `leading` and then the `strings` built and released
    /// here and then `rest`, both of which stay the caller's — and answers the
    /// sentence a `catch` would read, since the verdict and its words are what
    /// these cases compare rather than the object.
    ///
    /// `leading` is what a roster puts ahead of everything a call site wrote:
    /// [`registry::PREPARED_MEMBERS`]' word is the one these cases pass, and it
    /// is empty for a member on no roster at all.
    fn ran(
        ctx: &mut nvs_runtime::Ctx,
        member: nvs_runtime::Helper,
        leading: &[nvs_runtime::Value],
        strings: &[&str],
        rest: &[nvs_runtime::Value],
    ) -> Result<(), String> {
        let mut args: Vec<nvs_runtime::Value> = leading.to_vec();
        args.extend(strings.iter().copied().map(text));
        args.extend_from_slice(rest);
        let answer = nvs_runtime::call(member, ctx, &args);
        #[expect(
            unsafe_code,
            reason = "this frame built the `string` arguments and owns whatever the \
                      member answered with, and every member here borrows rather \
                      than consumes"
        )]
        unsafe {
            for held in &args[leading.len()..leading.len() + strings.len()] {
                drop(nvs_runtime::OwnedValue::from_raw(*held));
            }
            if let Ok(value) = answer {
                drop(nvs_runtime::OwnedValue::from_raw(value));
            }
        }
        answer.map(|_| ()).map_err(|_| {
            ctx.take_pending()
                .map(std::borrow::Cow::into_owned)
                .unwrap_or_default()
        })
    }

    /// `rule:expressions/preparation-preserves-behaviour` over all four
    /// grammars the checker prepares — the format template, the regex pattern,
    /// the URI and the CLDR date pattern — each asserted where the two paths
    /// could actually diverge: the entry point `nvs_types::intrinsics` calls,
    /// beside the member a request reaches.
    ///
    /// Asserted by **agreement**, not against a second list of expected
    /// refusals, which would pass while both halves drifted together. A
    /// malformed literal is refused on both sides in the same words, the
    /// runtime's carrying only the `Core\Class::member(): ` prefix a throw adds
    /// and a diagnostic does not; a well-formed one is accepted on both, and
    /// the regex half also pins the [`regex::Tier`] the fold records, which is
    /// the one prepared artifact a later stage reads back.
    /// [`format`]'s own `a_prepared_template_and_its_runtime_twin_share_one_implementation`
    /// is this taken deeper on the one grammar read against the call's other
    /// arguments.
    ///
    /// Two asymmetries are asserted as what they are rather than smoothed over.
    /// `Core\Regex::compile`'s options are not folded, so a flagged call's
    /// *verdict* is compared and its wording is not: the flags reach the engine
    /// as a balanced `(?ims:…)` wrapper, which moves no pattern across the
    /// accept boundary but does move what the second engine's own error quotes.
    /// And `Core\Time\DateTime::parse` refuses a zonal field a well-formed pattern may
    /// carry, which is a rule about that member rather than about the grammar,
    /// so civil patterns are what the
    /// accepted half offers it.
    #[cfg_attr(miri, ignore = "`jiff` finds no time zone database under Miri")]
    #[test]
    fn every_intrinsic_argument_written_in_the_code_prepares_the_artifact_the_runtime_builds() {
        use nvs_runtime::{Ctx, Fault, Value};

        let mut ctx = Ctx::buffered();

        // The format template, whose runtime half is a plain call rather than a
        // member: the renderer and `placeholders` walk one template parser.
        for template in ["%q", "%1$", "%'"] {
            let checked = format::placeholders(template).expect_err("a refusal");
            let Fault::Thrown(_, thrown) = format::format(template, &[]).expect_err("a refusal")
            else {
                panic!("`{template}` refused as something other than a throw");
            };
            assert_eq!(checked.message, thrown, "for `{template}`");
        }
        for (template, arity) in [("%s", 1), ("%2$s %1$s", 2), ("100%% of %d", 1)] {
            format::placeholders(template).expect("a template");
            let given: Vec<Value> = (0..arity).map(|_| Value::int(1)).collect();
            format::format(template, &given).expect("a rendering");
        }

        // The regex pattern, under each option the member carries as well as
        // under none, which is what the fold reads.
        const OPTIONS: [[bool; 4]; 5] = [
            [false, false, false, false],
            [true, false, false, false],
            [false, true, false, false],
            [false, false, true, false],
            [false, false, false, true],
        ];
        for pattern in ["(", "[a-", "*"] {
            let checked = regex::validate(pattern).expect_err("a refusal");
            for options in OPTIONS {
                let thrown = ran(
                    &mut ctx,
                    regex::nvs_core_regex_compile::HELPER,
                    // A refused literal prepared nothing, which is the word a
                    // call site whose pattern never folded carries too.
                    &[Value::int(regex::PREPARED_NONE)],
                    &[pattern],
                    &options.map(Value::bool),
                )
                .expect_err("a refusal");
                if options == OPTIONS[0] {
                    assert_eq!(
                        thrown,
                        format!("Core\\Regex::compile(): {checked}"),
                        "for `{pattern}`"
                    );
                }
            }
        }
        for (pattern, tier) in [
            (r"^\d+$", regex::Tier::Linear),
            (r"(?<=a)b", regex::Tier::Backtracking),
        ] {
            assert_eq!(
                regex::validate(pattern).expect("a pattern"),
                tier,
                "for `{pattern}`"
            );
            for options in OPTIONS {
                ran(
                    &mut ctx,
                    regex::nvs_core_regex_compile::HELPER,
                    // Told what the fold settled, which is the whole of what
                    // `registry::PREPARED_MEMBERS` carries: the runtime half is
                    // asserted against the *prepared* call and not only against
                    // the untold one.
                    &[Value::int(tier.prepared_code())],
                    &[pattern],
                    &options.map(Value::bool),
                )
                .expect("the runtime compiles what the checker prepared");
            }
        }

        // The URI, both of whose throwing steps the fold runs: the grammar and
        // the port's range.
        for written in [
            "http://[::1/",
            "http://example.com:70000/",
            "http://exa mple.com/",
        ] {
            let checked = uri::validate(written).expect_err("a refusal");
            let thrown = ran(
                &mut ctx,
                uri::nvs_core_uri_parse::HELPER,
                &[],
                &[written],
                &[],
            )
            .expect_err("a refusal");
            assert_eq!(
                thrown,
                format!("Core\\Uri::parse(): {checked}"),
                "for `{written}`"
            );
        }
        for written in [
            "https://example.com/a?b=c#d",
            "mailto:novis@example.com",
            "/relative/path",
        ] {
            uri::validate(written).expect("a URI reference");
            ran(
                &mut ctx,
                uri::nvs_core_uri_parse::HELPER,
                &[],
                &[written],
                &[],
            )
            .expect("the runtime parses what the checker prepared");
        }

        // The CLDR pattern, through the member that takes one as a `string`
        // beside the text it reads.
        let named = nvs_runtime::OwnedValue::text("UTC");
        let zone = nvs_runtime::call(
            time::nvs_core_time_zone_of::HELPER,
            &mut ctx,
            &[named.get()],
        )
        .expect("`UTC` is an identifier the zone database carries");
        drop(named);
        for pattern in ["j", "'abc", "V"] {
            let checked = cldr::validate(pattern).expect_err("a refusal");
            let thrown = ran(
                &mut ctx,
                time::nvs_core_time_datetime_parse::HELPER,
                // A pattern the fold refused prepared nothing, so the call site
                // carries the zero word and the runtime makes the refusal
                // itself — which is what these cases compare.
                &[Value::int(cldr::PREPARED_NONE)],
                &["2026-09-16 10:30:00", pattern],
                &[zone],
            )
            .expect_err("a refusal");
            assert_eq!(
                thrown,
                format!("Core\\Time\\DateTime::parse(): {checked}"),
                "for `{pattern}`"
            );
        }
        for (pattern, subject) in [
            ("yyyy-MM-dd HH:mm:ss", "2026-09-16 10:30:00"),
            ("yyyy-MM-dd'T'HH:mm:ss", "2026-09-16T10:30:00"),
        ] {
            cldr::validate(pattern).expect("a pattern");
            ran(
                &mut ctx,
                time::nvs_core_time_datetime_parse::HELPER,
                // Told what the fold settled, as the regex cases above are:
                // the runtime half is asserted against the *prepared* call and
                // not only against the untold one.
                &[Value::int(cldr::PREPARED_PATTERN)],
                &[subject, pattern],
                &[zone],
            )
            .expect("the runtime reads what the checker prepared");
        }
        #[expect(unsafe_code, reason = "this frame owns the zone the cases shared")]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(zone) });
    }
}
