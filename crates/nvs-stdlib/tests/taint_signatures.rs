//! The keystone test of `rule:security/taint-propagation`: no `Core` signature loses a mark.
//!
//! The checker carries `tainted` from an argument to a result in two ways. A parameter classified
//! [`Qual::Contagious`] or [`Qual::Reveal`] makes the whole result tainted, and a type variable
//! carries the bound type, mark included, to wherever the return writes it. What neither covers is
//! a plain `string` or `bytes` in the return of a member whose only way in for outside text is a
//! parameter the registry does not classify: an `array<T>`, `mixed`, an `object` or a variable.
//! `Core\Arr::keys` was that shape, and its keys came back plain from a tainted array.
//!
//! Fixing such members one at a time is how the bug got in, so this test reads every row and is
//! the list. A member it names either carries the mark, or is written in [`ALLOWED`] with the rule
//! that says why its plain answer is right.

use nvs_stdlib::registry::{CAPABILITIES, CLASSES, CoreMethod, CoreTy, Qual, TextOrigin};

/// The members that answer plain text from a parameter that can carry outside text, each with the
/// rule that says why. Two kinds stand here. A launderer encodes what it is handed for one sink
/// (`rule:security/launderers-are-sink-named`). An encoder's row says `mixed`, and the checker
/// carries the mark at the call from the argument's own type: `nvs_types::expr::quals`'
/// `encodes_outside_text` is that list, and a member added here as an encoder is added there.
const ALLOWED: &[(&str, &str, &str)] = &[
    (r"Core\Json", "encode", "rule:security/taint-propagation"),
    (
        r"Core\Json",
        "encodeEach",
        "rule:security/taint-propagation",
    ),
    (
        r"Core\Serialize",
        "encode",
        "rule:security/taint-propagation",
    ),
    (r"Core\Str", "format", "rule:security/taint-propagation"),
    (r"Core\Bytes", "pack", "rule:security/taint-propagation"),
    (r"Core\Uri", "buildQuery", "rule:security/taint-propagation"),
    (
        r"Core\Router",
        "url",
        "rule:routing/link-target-and-params-are-checked",
    ),
    (
        r"Core\Router",
        "urlAbsolute",
        "rule:routing/link-target-and-params-are-checked",
    ),
    (
        r"Core\Router",
        "urlSigned",
        "rule:routing/link-target-and-params-are-checked",
    ),
    (r"Core\Jwt", "signObject", "rule:security/jws-issued-subset"),
];

/// Whether a parameter of this type can be handed a value carrying `tainted` without the registry
/// classifying it: a container or a variable whose contents the row does not describe.
fn holds_outside_text(ty: &CoreTy) -> bool {
    match ty {
        CoreTy::Mixed
        | CoreTy::Object
        | CoreTy::Var(_)
        | CoreTy::Bounded(..)
        | CoreTy::Written(_)
        | CoreTy::WrittenReturning(..) => true,
        CoreTy::Array(elem) => {
            !matches!(ty.classification(), Some(Qual::Contagious)) && holds_outside_text(elem)
        }
        CoreTy::Iterated(elem)
        | CoreTy::Nullable(elem)
        | CoreTy::Variadic(elem)
        | CoreTy::Dispatched(elem)
        | CoreTy::Keys(_, elem) => holds_outside_text(elem),
        CoreTy::Union(members) => members.iter().any(holds_outside_text),
        CoreTy::InstanceAt(_, args) => args.iter().any(holds_outside_text),
        CoreTy::Shape(arms) => arms
            .iter()
            .any(|fields| fields.iter().any(|field| holds_outside_text(&field.ty))),
        CoreTy::Options(options) => options.iter().any(|option| holds_outside_text(&option.ty)),
        _ => false,
    }
}

/// Whether this return type has a plain `string` or `bytes` anywhere a caller can read it.
fn answers_plain_text(ty: &CoreTy) -> bool {
    match ty {
        CoreTy::Str | CoreTy::Bytes => true,
        CoreTy::Array(elem) | CoreTy::Iterated(elem) | CoreTy::Nullable(elem) => {
            answers_plain_text(elem)
        }
        CoreTy::Union(members) => members.iter().any(answers_plain_text),
        CoreTy::InstanceAt(_, args) => args.iter().any(answers_plain_text),
        CoreTy::Shape(arms) => arms
            .iter()
            .any(|fields| fields.iter().any(|field| answers_plain_text(&field.ty))),
        _ => false,
    }
}

/// Whether a callback parameter is handed plain text while the member walks outside text: the key
/// of an array, which the array's type says nothing about.
fn calls_back_with_plain_text(ty: &CoreTy) -> bool {
    match ty {
        CoreTy::CallableSig(params, _) => params.iter().any(answers_plain_text),
        CoreTy::Nullable(inner) => calls_back_with_plain_text(inner),
        CoreTy::Union(members) => members.iter().any(calls_back_with_plain_text),
        CoreTy::Options(options) => options
            .iter()
            .any(|option| calls_back_with_plain_text(&option.ty)),
        _ => false,
    }
}

/// What is wrong with this row, or `None` when every mark it can be handed reaches its answer.
fn lost_mark(member: &CoreMethod) -> Option<&'static str> {
    if !member.params.iter().any(holds_outside_text) {
        return None;
    }
    if answers_plain_text(&member.return_ty) {
        return Some("answers plain text");
    }
    if member.params.iter().any(calls_back_with_plain_text) {
        return Some("hands its callback plain text");
    }
    None
}

#[test]
fn every_core_signature_keeps_a_tainted_input_s_mark() {
    let mut lost = Vec::new();
    for class in CLASSES {
        for member in class.members() {
            let Some(why) = lost_mark(member) else {
                continue;
            };
            let allowed = ALLOWED
                .iter()
                .any(|(name, found, _)| *name == class.name && *found == member.name);
            if !allowed {
                lost.push(format!("`{}::{}` {why}", class.name, member.name));
            }
        }
    }
    assert!(
        lost.is_empty(),
        "each member below can be handed outside text and answers it without `tainted`. Carry the \
         mark into its return, or name it in `ALLOWED` with the rule that makes it one \
         (rule:security/launderers-are-sink-named):\n{}",
        lost.join("\n")
    );
}

#[test]
fn every_allowed_row_names_a_member_and_a_rule() {
    for (class_name, member, rule) in ALLOWED {
        let class = CLASSES
            .iter()
            .find(|class| class.name == *class_name)
            .unwrap_or_else(|| panic!("`{class_name}` is not a Core class"));
        let found = class
            .members()
            .find(|found| found.name == *member)
            .unwrap_or_else(|| panic!("`{class_name}::{member}` is not a member of that class"));
        assert!(
            lost_mark(found).is_some(),
            "`{class_name}::{member}` keeps every mark now, so its `ALLOWED` row is stale"
        );
        assert!(
            rule.starts_with("rule:"),
            "`{class_name}::{member}`'s row names `{rule}`, which is not a rule id"
        );
    }
}

/// Where the keys of a member's answer come from, when no parameter carries the key mark
/// ([`CoreTy::Keys`]).
#[derive(Clone, Copy)]
enum KeysFrom {
    /// The answer is a list: its keys are positions, `"0"`, `"1"` and on.
    Positions,
    /// The keys are copied from an array argument's own keys, which were checked when they were
    /// written.
    Subject,
    /// The keys are read out of text the member parses: an argument, the request or the
    /// configuration. A text parameter refuses a `secret` argument unless it is a `Reveal` one, and
    /// outside text makes the answer's elements `tainted` or `mixed`, so the checker reads the keys
    /// as outside text too.
    Text,
}

/// The members that return an array without a key mark, each with where its keys come from.
const KEYS_FROM: &[(&str, &str, KeysFrom)] = {
    use KeysFrom::{Positions, Subject, Text};
    &[
        (r"Core\Str", "split", Positions),
        (r"Core\Str", "chunk", Positions),
        (r"Core\Str", "lines", Positions),
        (r"Core\Str", "graphemes", Positions),
        (r"Core\Str", "codePoints", Positions),
        (r"Core\Arr", "filter", Subject),
        (r"Core\Arr", "map", Subject),
        (r"Core\Arr", "keys", Positions),
        (r"Core\Arr", "values", Positions),
        (r"Core\Arr", "slice", Subject),
        (r"Core\Arr", "replaceRange", Subject),
        (r"Core\Arr", "chunk", Subject),
        (r"Core\Arr", "append", Subject),
        (r"Core\Arr", "prepend", Subject),
        (r"Core\Arr", "withoutFirst", Subject),
        (r"Core\Arr", "withoutLast", Subject),
        (r"Core\Arr", "withoutNull", Subject),
        (r"Core\Arr", "padStart", Subject),
        (r"Core\Arr", "padEnd", Subject),
        (r"Core\Arr", "reverse", Subject),
        (r"Core\Arr", "flatten", Positions),
        (r"Core\Arr", "flattenDeep", Positions),
        (r"Core\Arr", "sort", Subject),
        (r"Core\Arr", "sortByKey", Subject),
        (r"Core\Arr", "fill", Positions),
        (r"Core\Arr", "from", Positions),
        (r"Core\Arr", "overlay", Subject),
        (r"Core\Arr", "overlayDeep", Subject),
        (r"Core\Arr", "underlay", Subject),
        (r"Core\Arr", "appendAll", Subject),
        (r"Core\Arr", "difference", Subject),
        (r"Core\Arr", "intersection", Subject),
        (r"Core\Arr", "unique", Subject),
        (r"Core\Html", "mergeAttributes", Subject),
        (r"Core\Attributes", "all", Positions),
        (r"Core\Regex", "matchAll", Positions),
        (r"Core\Regex", "split", Positions),
        (r"Core\Bytes", "unpack", Positions),
        (r"Core\Path", "split", Positions),
        (r"Core\IO", "list", Positions),
        (r"Core\Random", "sample", Positions),
        (r"Core\Random", "shuffle", Positions),
        (r"Core\Random\Seeded", "sample", Positions),
        (r"Core\Random\Seeded", "shuffle", Positions),
        (r"Core\Uri", "parseQuery", Text),
        (r"Core\Router", "methodsFor", Positions),
        (r"Core\Csv", "parse", Text),
        (r"Core\Task", "map", Subject),
        (r"Core\Program", "classes", Positions),
        (r"Core\Cli", "selectMany", Positions),
        (r"Core\Config", "setting", Text),
        (r"Core\Request", "queryParameters", Text),
        (r"Core\Request", "formFields", Text),
        (r"Core\Storage", "list", Positions),
        (r"Core\Jwt", "verify", Text),
        (r"Core\Signature", "verify", Text),
        (r"Core\Zip", "entries", Positions),
        (r"Core\Xml\Node", "findAll", Positions),
        (r"Core\Http\Response", "headers", Positions),
        (r"Core\Http\Stream", "headers", Positions),
        (r"Core\Mail\Message", "header", Positions),
        (r"Core\Imap\Folder", "search", Positions),
        (r"Core\Db\Rows", "column", Positions),
        (r"Core\Ldap\Entry", "strings", Positions),
        (r"Core\Ldap\Entry", "sids", Positions),
        (r"Core\Queue", "jobs", Positions),
    ]
};

/// Whether this type, or any type inside it, carries the key mark.
fn marks_keys(ty: &CoreTy) -> bool {
    match ty {
        CoreTy::Keys(..) => true,
        CoreTy::Array(inner)
        | CoreTy::Iterated(inner)
        | CoreTy::Nullable(inner)
        | CoreTy::Variadic(inner)
        | CoreTy::Dispatched(inner)
        | CoreTy::Alias(_, inner) => marks_keys(inner),
        CoreTy::CallableSig(params, ret) => params.iter().any(marks_keys) || marks_keys(ret),
        CoreTy::Union(members) | CoreTy::InstanceAt(_, members) => members.iter().any(marks_keys),
        CoreTy::Options(options) => options.iter().any(|option| marks_keys(&option.ty)),
        _ => false,
    }
}

/// Whether a parameter of this type can hand the member values it could make keys of: a type
/// variable, text or a callable, at any depth.
fn gives_key_values(ty: &CoreTy) -> bool {
    match ty {
        CoreTy::Var(_)
        | CoreTy::Bounded(..)
        | CoreTy::Written(_)
        | CoreTy::WrittenReturning(..)
        | CoreTy::Callable
        | CoreTy::CallableSig(..)
        | CoreTy::Mixed => true,
        _ if ty.is_text_like() => true,
        CoreTy::Array(inner)
        | CoreTy::Iterated(inner)
        | CoreTy::Nullable(inner)
        | CoreTy::Variadic(inner)
        | CoreTy::Dispatched(inner)
        | CoreTy::Keys(_, inner)
        | CoreTy::Alias(_, inner) => gives_key_values(inner),
        CoreTy::Union(members) | CoreTy::InstanceAt(_, members) => {
            members.iter().any(gives_key_values)
        }
        CoreTy::Options(options) => options.iter().any(|option| gives_key_values(&option.ty)),
        _ => false,
    }
}

/// Whether this return type is an array, whose keys a program reads back as plain text.
fn returns_an_array(ty: &CoreTy) -> bool {
    match ty {
        CoreTy::Array(_) => true,
        CoreTy::Nullable(inner) | CoreTy::Alias(_, inner) => returns_an_array(inner),
        CoreTy::Union(members) => members.iter().any(returns_an_array),
        _ => false,
    }
}

/// `rule:security/taint-propagation`'s key mark: a member that turns values into keys says so
/// on the position those values come from, and the checker refuses a `secret` one there. This
/// test is the list, so a new member cannot skip the question.
#[test]
fn every_member_that_returns_a_plain_keyed_array_says_where_its_keys_come_from() {
    let mut open = Vec::new();
    for class in CLASSES {
        for member in class.members() {
            if !returns_an_array(&member.return_ty)
                || !member.params.iter().any(gives_key_values)
                || member.params.iter().any(marks_keys)
            {
                continue;
            }
            let answered = KEYS_FROM
                .iter()
                .any(|(name, found, _)| *name == class.name && *found == member.name);
            if !answered {
                let params: Vec<String> = member.params.iter().map(CoreTy::spelled).collect();
                open.push(format!(
                    "{}::{}({}): {}",
                    class.name,
                    member.name,
                    params.join(", "),
                    member.return_ty.spelled()
                ));
            }
        }
    }
    assert!(
        open.is_empty(),
        "each member below returns an array and does not say where its keys come from. Mark the \
         parameter whose values become keys with `CoreTy::Keys`, or name the member in \
         `KEYS_FROM`:\n{}",
        open.join("\n")
    );
    for (class_name, member, from) in KEYS_FROM {
        let found = CLASSES
            .iter()
            .find(|class| class.name == *class_name)
            .and_then(|class| class.members().find(|found| found.name == *member));
        let found = found
            .unwrap_or_else(|| panic!("`{class_name}::{member}` in `KEYS_FROM` is not a member"));
        assert!(
            !found.params.iter().any(marks_keys),
            "`{class_name}::{member}` carries the key mark now, so its `KEYS_FROM` row is stale"
        );
        // The checker keeps the mark of a copied key through these two lists.
        let copies = nvs_stdlib::arr::KEEPS_KEYS.contains(&found.symbol)
            || nvs_stdlib::arr::COPIES_KEYS.contains(&found.symbol);
        assert_eq!(
            copies,
            matches!(from, KeysFrom::Subject),
            "`{class_name}::{member}` must be in `COPIES_KEYS` exactly when its keys are `Subject`"
        );
    }
}

/// `rule:security/tainted-sources`' return mark: every row that returns plain text says where the
/// text comes from, and a row with no mark answers `tainted`. This test is the list, so a new
/// member cannot skip the question.
#[test]
fn every_text_return_says_where_its_text_comes_from() {
    let mut open = Vec::new();
    let mut stale = Vec::new();
    for class in CLASSES {
        for member in class.members() {
            let text = member.return_ty.has_plain_text();
            let marked = member.text != TextOrigin::Unmarked;
            if text && !marked {
                open.push(format!(
                    "{}::{} ({}): {}",
                    class.name,
                    member.name,
                    member.symbol,
                    member.return_ty.spelled()
                ));
            } else if marked && !text {
                stale.push(format!("{}::{}", class.name, member.name));
            }
        }
    }
    assert!(
        open.is_empty(),
        "each member below returns text and does not say where the text comes from, so it answers \
         `tainted`. Write `TextOrigin::Derived`, `Source` or `Clean` on its row:\n{}",
        open.join("\n")
    );
    assert!(
        stale.is_empty(),
        "each member below carries a return mark and returns no plain text. Write \
         `TextOrigin::Unmarked` on its row:\n{}",
        stale.join("\n")
    );
}

/// Every [`TextOrigin::Clean`] row gives its reason as a sentence: the claim that no text of the
/// answer comes from outside is the one a reviewer reads, and a search for `TextOrigin::Clean`
/// lists every one of them with its reason.
#[test]
fn every_clean_return_gives_its_reason() {
    let mut empty = Vec::new();
    for class in CLASSES {
        for member in class.members() {
            if let TextOrigin::Clean(reason) = member.text
                && (reason.trim().is_empty() || !reason.trim_end().ends_with('.'))
            {
                empty.push(format!("{}::{}", class.name, member.name));
            }
        }
    }
    assert!(
        empty.is_empty(),
        "each `TextOrigin::Clean` row below has no reason, or a reason that is not a sentence:\n{}",
        empty.join("\n")
    );
}

/// `rule:security/sink-predicate` over `Core\Reflect`: text that picks a class, a method, a
/// property, a constant or a case by name is an instruction, so the parameter is a sink. A member
/// that returns a `bool` only checks that the name exists and runs nothing, so it may stay neutral.
#[test]
fn every_reflection_member_that_picks_by_name_refuses_tainted_text() {
    let mut open = Vec::new();
    for class in CLASSES
        .iter()
        .filter(|class| class.name.starts_with(r"Core\Reflect"))
    {
        for member in class.members() {
            if matches!(member.return_ty, CoreTy::Bool) {
                continue;
            }
            for (index, param) in member.params.iter().enumerate() {
                let picks_by_text = matches!(param, CoreTy::Text(_) | CoreTy::ClassName(_));
                if picks_by_text && !matches!(param.classification(), Some(Qual::Sink)) {
                    let name = member.names.get(index).copied().unwrap_or("?");
                    open.push(format!("{}::{}(${name})", class.name, member.name));
                }
            }
        }
    }
    assert!(
        open.is_empty(),
        "each parameter below picks code by its text and is not `Qual::Sink`. Make it a sink, or \
         return a `bool` that runs nothing:\n{}",
        open.join("\n")
    );
}

/// Whether a parameter of this type has a [`Qual::Neutral`] mark at any depth, an option and a
/// field of a shape included.
fn takes_neutral_text(ty: &CoreTy) -> bool {
    match ty {
        CoreTy::Array(inner)
        | CoreTy::Iterated(inner)
        | CoreTy::Nullable(inner)
        | CoreTy::Variadic(inner)
        | CoreTy::Alias(_, inner)
        | CoreTy::Dispatched(inner)
        | CoreTy::PropertyPath(inner)
        | CoreTy::Bounded(_, inner)
        | CoreTy::WrittenReturning(_, inner)
        | CoreTy::Keys(_, inner) => takes_neutral_text(inner),
        CoreTy::Union(arms) | CoreTy::InstanceAt(_, arms) => arms.iter().any(takes_neutral_text),
        CoreTy::Options(options) => options.iter().any(|option| takes_neutral_text(&option.ty)),
        CoreTy::Shape(arms) => arms
            .iter()
            .any(|fields| fields.iter().any(|field| takes_neutral_text(&field.ty))),
        _ => matches!(ty.classification(), Some(Qual::Neutral)),
    }
}

/// Whether this return type gives the caller text with no `tainted` on it. A return written as a
/// parameter type, such as [`CoreTy::Text`], is plain text too, and no [`TextOrigin`] says so.
fn returns_unmarked_text(member: &CoreMethod) -> bool {
    fn written_plain(ty: &CoreTy) -> bool {
        match ty {
            CoreTy::Text(_)
            | CoreTy::Path(_)
            | CoreTy::Blob(_)
            | CoreTy::SecretText(_)
            | CoreTy::SecretBlob(_) => true,
            CoreTy::Array(inner)
            | CoreTy::Iterated(inner)
            | CoreTy::Nullable(inner)
            | CoreTy::Alias(_, inner)
            | CoreTy::Dispatched(inner) => written_plain(inner),
            CoreTy::Union(arms) | CoreTy::InstanceAt(_, arms) => arms.iter().any(written_plain),
            CoreTy::Shape(arms) => arms
                .iter()
                .any(|fields| fields.iter().any(|field| written_plain(&field.ty))),
            _ => false,
        }
    }
    written_plain(&member.return_ty)
        || (member.return_ty.has_plain_text() && !member.text.always_tainted())
}

/// The members that take neutral text and return text without `tainted`, each with the reason that
/// no free-form part of the neutral argument is in the answer.
const NEUTRAL_BESIDE_PLAIN_TEXT: &[(&str, &str, &str)] = &[
    (r"Core\Regex\Match", "group", "the name only picks a group"),
    (
        r"Core\Path",
        "thisDirectory",
        "a join with a `..` or a root throws",
    ),
    (r"Core\Hash", "of", "a digest has no text of its input"),
    (r"Core\Hash", "hmac", "a digest has no text of its input"),
    (
        r"Core\Csv",
        "parse",
        "the options only say where a field ends",
    ),
    (
        r"Core\Csv",
        "rows",
        "the options only say where a field ends",
    ),
    (
        r"Core\Test\Response",
        "header",
        "the name only picks a header",
    ),
    (
        r"Core\Test\SentRequest",
        "header",
        "the name only picks a header",
    ),
    (r"Core\Config", "get", "the name only picks a variable"),
    (r"Core\Config", "setting", "the name only picks a setting"),
    (
        r"Core\Taint",
        "assertTrusted",
        "the reason is for the reader of the code",
    ),
    (
        r"Core\Taint",
        "assertTrustedBytes",
        "the reason is for the reader of the code",
    ),
    (
        r"Core\Secret",
        "reveal",
        "the reason is for the reader of the code",
    ),
    (
        r"Core\Secret",
        "revealBytes",
        "the reason is for the reader of the code",
    ),
    (
        r"Core\Html",
        "toSource",
        "the reason is for the reader of the code",
    ),
    (
        r"Core\Mail",
        "send",
        "the message id has no text of an argument",
    ),
    (
        r"Core\Storage",
        "list",
        "a key has only letters, digits, `.`, `-` and `_`",
    ),
    (
        r"Core\Crypto",
        "deriveKey",
        "a derived key has no text of its input",
    ),
    (
        r"Core\Crypto",
        "expandKey",
        "a derived key has no text of its input",
    ),
    (
        r"Core\Crypto",
        "sign",
        "a signature has no text of its input",
    ),
    (
        r"Core\SignedCookie",
        "seal",
        "the name is only in the signature",
    ),
    (
        r"Core\Csrf",
        "issue",
        "the session is only in the signature",
    ),
    (
        r"Core\Jwt",
        "sign",
        "a token has only base64url letters and dots",
    ),
    (
        r"Core\Jwt",
        "signObject",
        "a token has only base64url letters and dots",
    ),
    (
        r"Core\Signature",
        "sign",
        "a token has only base64url letters and dots",
    ),
];

/// `rule:security/sink-predicate` read from the return side: a neutral argument does not make the
/// answer `tainted`, so a member that takes one and returns unmarked text says why the argument is
/// not in it. This test is the list, so a new member cannot skip the question.
#[test]
fn no_neutral_argument_comes_back_as_unmarked_text() {
    let mut open = Vec::new();
    let mut found = Vec::new();
    for class in CLASSES {
        for member in class.members() {
            if !member.params.iter().any(takes_neutral_text) || !returns_unmarked_text(member) {
                continue;
            }
            found.push((class.name, member.name));
            if !NEUTRAL_BESIDE_PLAIN_TEXT
                .iter()
                .any(|(name, listed, _)| *name == class.name && *listed == member.name)
            {
                open.push(format!("{}::{}", class.name, member.name));
            }
        }
    }
    assert!(
        open.is_empty(),
        "each member below takes neutral text and returns text without `tainted`. Make the \
         parameter contagious, or name the member in `NEUTRAL_BESIDE_PLAIN_TEXT` with the reason \
         that the argument is not in the answer:\n{}",
        open.join("\n")
    );
    for (class, member, _) in NEUTRAL_BESIDE_PLAIN_TEXT {
        assert!(
            found.contains(&(*class, *member)),
            "`{class}::{member}` in `NEUTRAL_BESIDE_PLAIN_TEXT` no longer needs its row"
        );
    }
}

/// The members whose neutral text is only computed over: compared, counted, checked or looked up.
const ONLY_COMPUTES: &[(&str, &[&str])] = &[
    (
        r"Core\Str",
        &[
            "length",
            "isEmpty",
            "contains",
            "startsWith",
            "endsWith",
            "indexOf",
            "lastIndexOf",
            "countOf",
            "compare",
            "equals",
            "codePoints",
        ],
    ),
    (
        r"Core\Bytes",
        &[
            "length",
            "at",
            "indexOf",
            "compare",
            "contains",
            "startsWith",
            "endsWith",
        ],
    ),
    (r"Core\Arr", &["hasKey"]),
    (r"Core\Math", &["fromBase"]),
    (r"Core\Regex", &["matches"]),
    (r"Core\Json", &["isValid"]),
    (r"Core\Encoding", &["isValidText"]),
    (r"Core\Path", &["isAbsolute", "matches"]),
    (r"Core\Hash", &["equals"]),
    (
        r"Core\Validate",
        &[
            "isEmail",
            "isDomain",
            "isIp",
            "isMac",
            "isAscii",
            "isPrintable",
        ],
    ),
    (r"Core\Cli", &["displayWidth"]),
    (r"Core\Password", &["verify", "needsRehash"]),
    (r"Core\Csrf", &["verify"]),
    (r"Core\Totp", &["check"]),
    (r"Core\Reflect\ClassInfo", &["hasProperty", "hasMethod"]),
    (r"Core\Db\Row", &["has", "int", "uint", "float", "bool"]),
    (r"Core\Ldap\Entry", &["has", "int", "bool"]),
];

/// A member that only computes over its neutral text returns a `bool` or a number and needs no
/// capability, so the text has no way out of it. A member that starts to return text, or that
/// starts to open something, fails here.
#[test]
fn a_member_that_only_computes_over_neutral_text_has_no_way_out_for_it() {
    fn is_number(ty: &CoreTy) -> bool {
        match ty {
            CoreTy::Bool | CoreTy::Int | CoreTy::Uint | CoreTy::Float => true,
            CoreTy::Nullable(inner) | CoreTy::Array(inner) => is_number(inner),
            _ => false,
        }
    }
    for (class_name, members) in ONLY_COMPUTES {
        let class = CLASSES
            .iter()
            .find(|class| class.name == *class_name)
            .unwrap_or_else(|| panic!("`{class_name}` is not a Core class"));
        for name in *members {
            let member = class
                .members()
                .find(|member| member.name == *name)
                .unwrap_or_else(|| panic!("`{class_name}::{name}` is not a member of that class"));
            assert!(
                member.params.iter().any(takes_neutral_text),
                "`{class_name}::{name}` takes no neutral text now, so its row is stale"
            );
            assert!(
                is_number(&member.return_ty),
                "`{class_name}::{name}` returns {}, so its neutral text may be in the answer. Read \
                 it, and give its row in `data/security-claims.json` another guard",
                member.return_ty.spelled()
            );
            assert!(
                !CAPABILITIES
                    .iter()
                    .any(|(class, found, cap)| class == class_name
                        && found == name
                        && cap.is_some()),
                "`{class_name}::{name}` needs a capability, so its neutral text may leave through \
                 it. Read it, and give its row in `data/security-claims.json` another guard"
            );
        }
    }
}
