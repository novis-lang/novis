//! `Core\Http\Method` — the closed set of verbs a route is declared under —
//! `Core\Router`'s link half, which is as much of
//! `rule:routing/routes-are-compiled-not-registered`'s router as
//! exists today, and `Core\Router\Match`, the match
//! `rule:routing/matched-once-before-the-handler`
//! has the door take once and `Core\Request::route()` hand back. And
//! `rule:routing/a-gate-answers-around-every-handler`'s `Core\Router\Gate`,
//! which a program's own class implements, with the `Core\Router\Refusal` its
//! `refused` member is told.
//!
//! # Why the enum is here rather than in a module of its own
//!
//! [`crate::registry::ENUMS`] states the rule: one line per enum, declared
//! beside the member that takes it. Three take this one —
//! `rule:routing/route-attribute`'s `#[Route(method: …)]` payload,
//! `rule:routing/matching-is-not-dispatching`'s
//! `Core\Router::match`/`methodsFor`, and `Core\Request::method`, which is what answers with one. The
//! first of those is the only one on disk, and it reads the name through
//! `nvs_types::routes::OPTIONS` rather than through this constant, because
//! `nvs-types` interns a roster row by name.
//!
//! `Core\Http\Client` shares the `Core\Http` prefix and is a
//! different domain (`rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`
//! owns it). It names *this* enum: a namespace prefix is not a
//! module boundary, and a second `Core\Http\Method` would be two rosters
//! disagreeing about what `Post` is worth.
//!
//! # What the cases are, and what the order buys
//!
//! `rule:http-server/a-non-idempotent-retry-needs-an-idempotency-key`
//! names eight verbs and `rule:security/csrf-is-on-by-default`
//! names four of them as the ones CSRF enforcement covers. Those four are
//! this enum's contiguous *tail*, the same arrangement — and for the same
//! reason — as `crate::hash`'s private `STRONG`: a rule over a set of cases becomes a
//! bound rather than a match arm nobody remembers to extend.
//!
//! `CONNECT` is deliberately not a case. It establishes a proxy tunnel, so it
//! is neither something a `#[Route]` may be declared under nor something
//! `rule:http-server/allow-url-pins-the-address`'s pinned
//! client sends; a case a program can write and pass nowhere is surface with no
//! meaning behind it, which is [`crate::registry::ENUMS`]' own test for
//! admitting an entry.
//!
//! **The parse of a verb into one of these cases is [`crate::request`]'s**, not
//! this module's: `Core\Request::method` is the one reader that turns a method
//! token into a case, and its module doc owns the two decisions in it — `HEAD`
//! answering `Get`, and a token outside this roster being refused rather than
//! mapped. A served request carrying an unrecognized verb is answered **501 at
//! the door** (`nvs_server::serve`'s `Reply::not_implemented`, `501` and not
//! `405` because the route table is not asked). A program that calls
//! `Core\Router::dispatch` runs for it in refusal mode, where `dispatch` tells
//! the gate `Refusal::UnknownMethod` and calls no handler, so the throw inside
//! the program is only what a program reading `Core\Request::method` for
//! itself gets.
//!
//! **A method reference this module is handed is one passed as a value.** The
//! route table is built and `rule:routing/link-target-and-params-are-checked`'s
//! link is resolved against it while compiling:
//! a reference written in the call reaches [`link`]'s symbols as a prepared
//! path — written positionally or as `route:`, which `nvs_types::links` reads
//! through the call's own argument mapping — and a method with no route is
//! `E0754` before the program runs. So [`CLASS`]'s own link members answer only
//! a reference passed as a value.

use std::borrow::Cow;

use nvs_runtime::{Fault, HelperResult, NvsArray, NvsStr, OwnedValue, Tag, Value};

use crate::keyring::KEY;
use crate::regex::grow;
use crate::registry::{
    CaseDoc, ClassDoc, Const, CoreClass, CoreEnum, CoreMethod, CoreTy, EnumDoc, ErrorDoc,
    MethodDoc, ParamDoc, Qual, ShapeKeyDoc, TextOrigin,
};
use crate::signature::{Confirmed, Domain};
use crate::uri::{Form, SIG_NAME, encoded_len, push_encoded};

/// `Core\Http\Method`'s fully-qualified name, written once so the registry row
/// and every message quoting it cannot drift apart.
pub(crate) const METHOD_NAME: &str = r"Core\Http\Method";

/// `rule:routing/route-attribute`'s `Core\Http\Method` — the eight verbs
/// `rule:http-server/a-non-idempotent-retry-needs-an-idempotency-key`
/// names, safe ones first so that `rule:security/csrf-is-on-by-default`'s CSRF set is the contiguous
/// tail from `Post` on.
///
/// The integers are each case's own constant, written out rather than
/// auto-incremented, per [`CoreEnum::cases`]. Unlike [`crate::hash::DIGEST`]'s
/// they are not read back out of an argument slot by anything yet, but
/// [`crate::request`]'s `method` now *writes* one — and the tail above is a
/// bound a later CSRF check is meant to take, so reordering this list is a
/// behaviour change rather than a cosmetic one. The test module below holds
/// that tail in place, and that module's own test holds its parse against these
/// names rather than against a second copy of the numbers.
pub(crate) const METHOD: CoreEnum = CoreEnum {
    name: METHOD_NAME,
    cases: &[
        ("Get", 0),
        ("Head", 1),
        ("Options", 2),
        ("Trace", 3),
        ("Post", 4),
        ("Put", 5),
        ("Patch", 6),
        ("Delete", 7),
    ],
    doc: Some(&METHOD_DOC),
};

/// [`METHOD`]'s reference card — `rule:core-api/reference-card`.
const METHOD_DOC: EnumDoc = EnumDoc {
    short: "The HTTP methods that a `#[Route]` can use and a request can have. There are eight, \
            and `CONNECT` is not one of them. The safe methods come first. The four methods from \
            `Post` on are the ones the CSRF check covers.",
    cases: &[
        CaseDoc {
            name: "Get",
            desc: "Reads a resource. It is safe, so there is no CSRF check.",
        },
        CaseDoc {
            name: "Head",
            desc: "The same as `Get`, without a response body. It is safe.",
        },
        CaseDoc {
            name: "Options",
            desc: "Checks what a resource supports. It is safe.",
        },
        CaseDoc {
            name: "Trace",
            desc: "Sends the request back to the client. It is safe.",
        },
        CaseDoc {
            name: "Post",
            desc: "Sends data and can change state. It is the first of the four methods the CSRF \
                   check covers.",
        },
        CaseDoc {
            name: "Put",
            desc: "Replaces a resource. The CSRF check covers it.",
        },
        CaseDoc {
            name: "Patch",
            desc: "Changes part of a resource. The CSRF check covers it.",
        },
        CaseDoc {
            name: "Delete",
            desc: "Deletes a resource. The CSRF check covers it.",
        },
    ],
};

/// `Core\Audience`'s fully-qualified name, written once for
/// [`AUDIENCE`]'s row and for every message quoting it.
pub(crate) const AUDIENCE_NAME: &str = r"Core\Audience";

/// `rule:attributes/access-payload`'s `Core\Audience` — the one access decision `Core` names.
///
/// `Public` exists so that *this route is open* is a name that resolves rather
/// than a magic string or an absent attribute, which is the whole of
/// `rule:attributes/access-is-a-required-sibling`. It **will not grow a second
/// case**: a roster of access levels is exactly the interpretation
/// `rule:security/access-is-checked-for-presence-not-meaning` refuses to hold,
/// so every other decision is the
/// application's own enum case or class constant and the compiler never asks
/// what it means.
pub(crate) const AUDIENCE: CoreEnum = CoreEnum {
    name: AUDIENCE_NAME,
    cases: &[("Public", 0)],
    doc: Some(&AUDIENCE_DOC),
};

/// [`AUDIENCE`]'s reference card — `rule:core-api/reference-card`.
const AUDIENCE_DOC: EnumDoc = EnumDoc {
    short: "The one access value that `Core` gives for `#[Access(allow: …)]`. `Public` is for a \
            route that is open to everyone. The compiler checks this name, so it is not a magic \
            string. The enum will not get a second case, because `Core` does not define access \
            levels.",
    cases: &[CaseDoc {
        name: "Public",
        desc: "The route is open to everyone. For any other access rule, use an enum case or a \
               class constant of your own program.",
    }],
};

/// `Core\Api\SchemeType`'s fully-qualified name, written once for
/// [`SCHEME_TYPE`]'s row and for `nvs_types::routes`, which reads the case.
pub const SCHEME_TYPE_NAME: &str = r"Core\Api\SchemeType";

/// `rule:routing/a-security-scheme-is-declared-in-code`'s `type`: the five
/// Security Scheme types OpenAPI 3.1 lists, as an enum rather than the
/// specification's strings (`rule:core-api/no-mode-strings`). Like [`METHOD`],
/// a program writes a case only in an attribute, `#[Api\Scheme(type: …)]`.
pub(crate) const SCHEME_TYPE: CoreEnum = CoreEnum {
    name: SCHEME_TYPE_NAME,
    cases: &[
        ("ApiKey", 0),
        ("Http", 1),
        ("MutualTls", 2),
        ("OAuth2", 3),
        ("OpenIdConnect", 4),
    ],
    doc: Some(&SCHEME_TYPE_DOC),
};

/// [`SCHEME_TYPE`]'s reference card — `rule:core-api/reference-card`.
const SCHEME_TYPE_DOC: EnumDoc = EnumDoc {
    short: "The kind of security scheme that an `#[Api\\Scheme]` declares. The generated OpenAPI \
            file writes it as the scheme's `type`. Each kind needs its own fields.",
    cases: &[
        CaseDoc {
            name: "ApiKey",
            desc: "A key in a header, a query parameter or a cookie. It needs `in` and \
                   `parameter`.",
        },
        CaseDoc {
            name: "Http",
            desc: "An HTTP `Authorization` scheme, such as `bearer` or `basic`. It needs \
                   `scheme`, and `format` is optional.",
        },
        CaseDoc {
            name: "MutualTls",
            desc: "A client certificate. It needs no other field.",
        },
        CaseDoc {
            name: "OAuth2",
            desc: "OAuth 2.0. It needs `flows`.",
        },
        CaseDoc {
            name: "OpenIdConnect",
            desc: "OpenID Connect. It needs `url`, the address of the provider's configuration.",
        },
    ],
};

/// `Core\Api\KeyIn`'s fully-qualified name, written once for [`KEY_IN`]'s row
/// and for `nvs_types::routes`, which reads the case.
pub const KEY_IN_NAME: &str = r"Core\Api\KeyIn";

/// Where an `ApiKey` scheme's key is sent: OpenAPI's `in`, as an enum for
/// [`SCHEME_TYPE`]'s reason.
pub(crate) const KEY_IN: CoreEnum = CoreEnum {
    name: KEY_IN_NAME,
    cases: &[("Query", 0), ("Header", 1), ("Cookie", 2)],
    doc: Some(&KEY_IN_DOC),
};

/// [`KEY_IN`]'s reference card — `rule:core-api/reference-card`.
const KEY_IN_DOC: EnumDoc = EnumDoc {
    short: "Where the key of an `ApiKey` security scheme is sent. You write it as `in:` in an \
            `#[Api\\Scheme]`.",
    cases: &[
        CaseDoc {
            name: "Query",
            desc: "In a query parameter of the URL.",
        },
        CaseDoc {
            name: "Header",
            desc: "In a request header.",
        },
        CaseDoc {
            name: "Cookie",
            desc: "In a cookie.",
        },
    ],
};

/// `Core\Router`'s fully-qualified name, in one place so the registry row and
/// every message quoting it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Router";

/// `$params` — `rule:routing/link-target-and-params-are-checked` writes it `array<string, mixed>`, and that is a
/// spelling the type system has no form for: `nvs_types::ty::Ty::Array` carries
/// one element type, because a Novis array's keys are `int|string` by
/// construction and are not part of its type. So the row declares the half that
/// *is* representable, `array<mixed>`, and the key rule is enforced where it
/// can be — `rule:routing/a-leftover-link-key-is-a-query-string` makes a
/// literal key that names neither a capture nor a declared
/// `#[Query]` parameter a compile error, which is a question about this route's
/// own captures rather than about a type.
const PARAMS: CoreTy = CoreTy::Array(&CoreTy::Mixed);

/// `array<Core\Http\Method>` — `rule:routing/a-refused-verb-is-not-a-missing-path`
/// 's answer, as the enum this module already owns rather than as text.
///
/// A list of cases, so that the `Allow:` header a caller writes out of it is
/// spelled by [`METHOD`]'s roster in one place — a member answering
/// `array<string>` would be a second spelling of the eight verbs, free to
/// disagree with the first about what `Delete` looks like.
const METHODS: CoreTy = CoreTy::Array(&CoreTy::Enum(METHOD_NAME));

/// `?Core\Router\Match`, written once — `match` answers it and so, one class
/// away, does `Core\Request::route()`.
const MATCHED: CoreTy = CoreTy::Nullable(&CoreTy::Instance(MATCH_NAME));

/// `Core\Router`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "The routes of your program. `url()`, `urlAbsolute()` and `urlSigned()` build a link \
            to the route of a method. `match()` and `methodsFor()` check a path against the \
            routes, and `signedRoute()` checks the signature of a signed link. `dispatch()` \
            calls the method of the route that the request matched.",
};

/// `Core\Router`, as much of it as `rule:routing/matching-is-not-dispatching`'s link half and
/// `rule:routing/matched-once-before-the-handler` and `rule:routing/a-refused-verb-is-not-a-missing-path`'s two answers need.
///
/// `match` asks *of the table*, about a verb and a path the caller chose, and
/// so does `methodsFor` — neither reads the request, which is why both are here
/// rather than on `Core\Request`. The match
/// `rule:routing/matched-once-before-the-handler` puts on the request is the
/// other member entirely:
/// the door takes it once, before any of this program ran, and
/// `Core\Request::route()` hands that one back. A program asking this class
/// about the path it is already serving would be matching twice, which is what
/// that rule exists to remove.
///
/// The link half only — `rule:routing/link-target-and-params-are-checked`'s `url`/`urlAbsolute`. `match` and
/// `methodsFor` answer a request and land with the server; [`crate::router`]
/// owns why, and owns the enum the `method` parameter takes.
// rank: 380
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "url",
            names: &["route", "params"],
            params: &[CoreTy::Callable, PARAMS],
            defaults: &[Const::EmptyArray],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_router_url",
            doc: Some(&URL_DOC),
        },
        CoreMethod {
            name: "urlAbsolute",
            names: &["route", "params"],
            params: &[CoreTy::Callable, PARAMS],
            defaults: &[Const::EmptyArray],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_router_url_absolute",
            doc: Some(&URL_ABSOLUTE_DOC),
        },
        CoreMethod {
            name: "urlSigned",
            // `settings`, not `options`, and the same shape
            // [`crate::signature`] writes once for all three doors — the
            // spelling `$uri->sign` already takes, so a caller who has signed a
            // URL writes the same literal here
            // (`rule:core-api/signing-is-over-a-payload`). There is no fourth
            // parameter naming which of `$params` is covered: all of it is, and
            // an options bag saying otherwise is where every framework's bypass
            // has lived.
            //
            // `$params` has no default here, unlike `url`'s: the settings
            // after it are required, and a default cannot sit in front of a
            // required parameter.
            names: &["route", "params", "settings"],
            params: &[
                // A method reference, as `url`'s is. Nothing a request sends
                // can name a method, so the route a signed link is minted for
                // is never data.
                CoreTy::Callable,
                PARAMS,
                CoreTy::Shape(crate::signature::SIGNING),
            ],
            defaults: &[],
            // `url`'s own return type, which is the launder: a `string` rather
            // than a `tainted string` is what says the URL-path sink has been
            // written for (`rule:security/launderers-are-sink-named`).
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_router_url_signed",
            doc: Some(&URL_SIGNED_DOC),
        },
        CoreMethod {
            name: "signedRoute",
            names: &["keys"],
            // The ring alone. There is no path, no name and no `$params`
            // here, and that is the shape of the claim: what this member
            // verifies is the request the door already matched, so a
            // parameter naming any part of it would be a second reading of
            // the URL and something the two halves could disagree about
            // (`rule:routing/matched-once-before-the-handler`).
            params: &[CoreTy::Array(&KEY)],
            defaults: &[],
            // Not nullable, and not a `bool`: every way of not verifying
            // throws (`rule:core-api/one-refusal-except-expiry`), so there is
            // no falsy answer a caller could drop on the floor, and what comes
            // back is the match itself rather than a second reading of it.
            return_ty: CoreTy::Instance(MATCH_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_signed_route",
            doc: Some(&SIGNED_ROUTE_DOC),
        },
        CoreMethod {
            name: "match",
            names: &["method", "path"],
            params: &[CoreTy::Enum(METHOD_NAME), CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: MATCHED,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_match",
            doc: Some(&MATCH_DOC),
        },
        CoreMethod {
            name: "methodsFor",
            names: &["path"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: METHODS,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_methods_for",
            doc: Some(&METHODS_FOR_DOC),
        },
        CoreMethod {
            name: "dispatch",
            names: &["gate"],
            params: &[CoreTy::Instance(GATE_NAME)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_dispatch",
            doc: Some(&DISPATCH_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `$name` and `$params`, documented once — both members take the same two.
const ROUTE_DOC: ParamDoc = ParamDoc {
    name: "route",
    desc: "The method that has the `#[Route]`, written as a method reference such as \
           `Shop::show`. The link does not call the method. So the method may be an instance \
           method or a private method. A method reference written directly in the call is \
           checked when the program compiles. A method without a `#[Route]` is a compile error.",
    shape: &[],
};

/// See [`ROUTE_DOC`].
const PARAMS_DOC: ParamDoc = ParamDoc {
    name: "params",
    desc: "The path's captures by name, plus any query parameters. A key written directly in \
           the code must be a capture or a declared `#[Query]` parameter. Any other key is a \
           compile error. A value written directly in the code must have a type that its \
           capture or parameter accepts. For example, a `Core\\Time\\Date` value for a `uint` \
           capture does not compile. A `string` value is always allowed. If you \
           leave out `$params`, `url` and `urlAbsolute` use `[]`. In a call of `urlSigned` you \
           must always write it, even when it is `[]`.",
    shape: &[],
};

/// `Core\Router::url`'s reference card — `rule:core-api/reference-card`.
const URL_DOC: MethodDoc = MethodDoc {
    short: "Builds the link to the route of the method `$route`. Each value in `$params` fills the \
            capture (a `{name}` part of the route's path) with the same name. The other values \
            become the query string. Every value is percent-encoded, so it stays inside its own \
            part of the link. `$route` may be a route of another module on the same server. \
            Your program must then load the folder of its class with `autoload` and the option \
            `links: true`. The link then starts with the mount of that module: the path at \
            which the server runs it.",
    params: &[ROUTE_DOC, PARAMS_DOC],
    ret: "The path, for example `/users/42?page=2`. An optional `{name?}` capture is left out \
          when `$params` has no value for it. The `/` characters in a `{name...}` capture stay \
          as they are. A query value that is `null` is left out of the link. A `bool` is \
          written `1` or `0`. A `Core\\Time\\Date`, `TimeOfDay`, `Instant` or `DateTime` value is \
          written as its `toIso` text. The `:` in a time is not percent-encoded in the path, so \
          the time `08:30` stays `08:30`. An object of a class that implements the interface \
          `Parses` is written as the text its `format` method returns.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "When `$route` is a variable, and its value is not a method that has a \
               `#[Route]`. When `$route` is a variable, and a key in `$params` is not a capture \
               or a `#[Query]` parameter of the route. When `$route` is a variable, and the route \
               does not match the value of a capture, such as `abc` for a `uint` capture. When \
               `$params` has no value for a capture that the path needs. When \
               a value cannot be written as text. When a value is `.` or `..`. When a \
               `{name...}` value has a part between its `/` characters that is `.` or `..`. A \
               browser would change the path of such a link.",
    }],
};

/// `Core\Router::urlAbsolute`'s reference card — `rule:core-api/reference-card`.
const URL_ABSOLUTE_DOC: MethodDoc = MethodDoc {
    short: "Builds the same link as `url`, with the origin of your site in front. An origin \
                   is a scheme and a host, such as `https://example.test`. It is the `origin` \
                   setting of the `[[server.mount]]` block that serves the request. Without that \
                   setting, it is the `origin` of the `[[app]]` block in `nvs.toml`. It never \
                   comes from the `Host` or `X-Forwarded-Host` header of a request. A link to a \
                   module on another host starts with the `origin` of that module's \
                   `[[server.mount]]` block.",
    params: &[ROUTE_DOC, PARAMS_DOC],
    ret: "The full URL, for example `https://example.test/users/42?page=2`. There is exactly \
          one `/` between the origin and the path.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The method `url` would throw an error for the same arguments. Or no `origin` \
                   is set for the program in `nvs.toml`.",
    }],
};

/// `Core\Router::urlSigned`'s reference card — `rule:core-api/reference-card`.
const URL_SIGNED_DOC: MethodDoc = MethodDoc {
    short: "Builds the same link as `url`, with a signature in the `_sig` query parameter at \
            the end. The signature is made from the route's `path` in its `#[Route]` and from \
            `$params`. It is not made from the method's name or from the path at which the server \
            runs the program. So the signature stays valid when you rename the method or change \
            that path. \
            `Core\\Router::signedRoute` checks the signature. \
            `$route` cannot be a route of another module. Such a call does not compile.",
    params: &[
        ROUTE_DOC,
        PARAMS_DOC,
        ParamDoc {
            name: "settings",
            desc: "The keys and the time when the link stops working. You must write both. For a \
                   link that never stops working, write `null` for `until`.",
            shape: &[
                ShapeKeyDoc {
                    key: "keys",
                    ty: "array<secret bytes>",
                    desc: "The keys, newest first. `$keys[0]` signs the link. The older keys \
                           are there so that `signedRoute` still accepts links made before you \
                           changed the key. A signature made by `Core\\Signature` or \
                           `$uri->sign` is not accepted here, even with the same keys.",
                },
                ShapeKeyDoc {
                    key: "until",
                    ty: "?Core\\Time\\Instant",
                    desc: "When the link stops working. It is part of the signature, so \
                           nobody can change it. `null` means the link never stops working. \
                           You must write `null` yourself, because anybody who has such a link \
                           can use it forever.",
                },
            ],
        },
    ],
    ret: "The link from `url` with `_sig=…` at the end, for example `/users/42?page=2&_sig=…`. \
          The same route, values, keys and end time always give the same link. The text \
          in `_sig` contains a copy of the route's path and the values. So its length is about \
          4/3 of their length, plus about 53 characters.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "For every case where `url` throws an error. When `$params` has a `_sig` key, \
                   because this method writes that key itself.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "When `$settings.keys` is empty. When its first key is not 32 bytes long.",
        },
    ],
};

/// `Core\Router::signedRoute`'s reference card — `rule:core-api/reference-card`.
const SIGNED_ROUTE_DOC: MethodDoc = MethodDoc {
    short: "Checks the `_sig` signature of the request that this program is handling. The \
            signature must be one that `Core\\Router::urlSigned` made with `$keys` for the route \
            that the request matched. The check covers the route's `path` in its `#[Route]` \
            and the values. It does not cover the path the program is mounted at.",
    params: &[ParamDoc {
        name: "keys",
        desc: "The keys, newest first. Give the same keys that you give `urlSigned`. A signature \
               made with any key in the list is accepted. So you can add a new key and keep the \
               old one until the old links stop working.",
        shape: &[],
    }],
    ret: "The route that the request matched, as a `Core\\Router\\Match`. It is the same value \
          that `Core\\Request::route()` returns. When the check fails, this method throws an \
          error and returns nothing.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "When the signature is not valid: there is no `_sig` parameter or there are \
                   two, the signature was changed, a key that is not in `$keys` made it, a value \
                   was added, removed or changed, or the request matched no route with a name. \
                   All of these have the same message. When the link is too old, with a message \
                   of its own. When an escape in the query gives bytes that are not UTF-8.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "When the program is not handling a request, for example a command-line \
                   program, a job or a test. When `$keys` is empty. When its first key is not 32 \
                   bytes long.",
        },
    ],
};

/// `Core\Router::match`'s reference card — `rule:core-api/reference-card`.
const MATCH_DOC: MethodDoc = MethodDoc {
    short: "Finds the route that `$method` and `$path` belong to. It checks every `#[Route]` in \
            the program and does not run the route's handler.",
    params: &[
        ParamDoc {
            name: "method",
            desc: "The HTTP method. A route declared for `Get` does not match a `Post`.",
            shape: &[],
        },
        ParamDoc {
            name: "path",
            desc: "The path, with no query string. A mount prefix is not removed from it.",
            shape: &[],
        },
    ],
    ret: "A `Core\\Router\\Match` with the route's name and its captures. Each capture is decoded \
          and has the type of its handler parameter. The result is `null` when no route has this \
          method and this path, or when the program has no routes.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "A capture decodes to bytes that are not valid UTF-8. The message names the capture \
               and the position of the first bad byte.",
    }],
};

/// `Core\Router::methodsFor`'s reference card — `rule:core-api/reference-card`.
const METHODS_FOR_DOC: MethodDoc = MethodDoc {
    short: "Lists the HTTP methods that the routes of `$path` accept, in the order the routes are \
            declared. Use it when `Core\\Request::route()` returns `null`, to choose between a \
            `404` and a `405`.",
    params: &[ParamDoc {
        name: "path",
        desc: "The path, with no query string. The path of a request already has its mount prefix \
               removed.",
        shape: &[],
    }],
    ret: "The methods, each one once. An empty array means that no route has this path, so the \
          status is `404`. Otherwise the status is `405`, and the array is the list for the \
          `Allow` header. A capture is a value from the path. Each capture must be a valid \
          value of its handler parameter's type, such as `int`, `Core\\Uuid` or \
          `Core\\Time\\Date`. Otherwise the path does not match. It also does not match when \
          the capture is not one of the values its parameter allows.",
    errors: &[],
};

/// `Core\Router::dispatch`'s reference card — `rule:core-api/reference-card`.
const DISPATCH_DOC: MethodDoc = MethodDoc {
    short: "Calls the method of the route that the request matched. Each value captured from \
            the path and each `#[Core\\Query]` value goes to the method parameter with the same \
            name. Each value is converted to its type first. Then `$gate->allows()` checks the \
            request. When no route method runs, `dispatch` sets the status and calls \
            `$gate->refused()`. When the method throws an error, `dispatch` sets the status \
            `500` and calls `$gate->failed()`.",
    params: &[ParamDoc {
        name: "gate",
        desc: "An instance of your class that implements `Core\\Router\\Gate`.",
        shape: &[],
    }],
    ret: "Nothing. The route method or the gate writes the response, for example with `echo` \
          or `Core\\Response::sendHtml`. When the gate implements `Core\\Router\\Responder`, \
          `dispatch` passes the value that a route method returns to `$gate->respond()`. \
          Otherwise `dispatch` does not send that value. An error that `refused()`, `failed()` or \
          `respond()` throws is thrown by `dispatch`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "When the program has no `#[Route]`. When the program is not handling a request, \
               for example a command-line program, a job or a test. When no capture and no \
               query value fills a parameter of the route method. An optional capture that the \
               path does not have is an example.",
    }],
};

/// `Core\Router\Match`'s fully-qualified name, written once so the registry row
/// and every message quoting it cannot drift apart.
pub(crate) const MATCH_NAME: &str = r"Core\Router\Match";

/// The global interface every class built from text implements, as
/// `nvs_hir::interfaces` declares it.
///
/// Written out rather than reached for, which is `registry.rs`'s
/// `EXCEPTION_TREE` reasoning unchanged: this crate does not depend on
/// `nvs-hir`, and the two rosters a `CoreTy::Instance` may name beyond
/// [`crate::registry::CLASSES`] are both short written lists whose only way of
/// being wrong is caught by the conformance case that calls the member.
pub(crate) const PARSES_NAME: &str = "Parses";

/// [`MATCH`]'s slots, in the order [`match_value`] fills them.
const MATCH_PARAMS: usize = 0;
const MATCH_METHOD: usize = 1;
const MATCH_ACCESS: usize = 2;
/// The matched row's place in the unit's table, which no member returns —
/// [`nvs_core_router_match_attribute`] and the two `is` helpers read the row's
/// handler label through it.
const MATCH_ROW: usize = 3;

/// `rule:routing/a-capture-narrows-to-a-closed-set`'s capture as a program reaches it, and the one place the five
/// forms of [`nvs_runtime::routes::Param`] are spelled as a type.
///
/// A union rather than a `string`, because
/// `rule:routing/the-servers-match-dispatches-nothing` says the server computes
/// "typed parameters" and answering the segment text for a `{ id: uint }` route would
/// make the program parse a second time what the matcher already parsed — the
/// two-readings-that-can-disagree shape this crate refuses everywhere else. A
/// union rather than [`CoreTy::Mixed`] because the text arm is `tainted`: a
/// capture is a piece of the request path the peer wrote, and `mixed` is a type
/// a program can cast the mark off. `int` and `uint` are both members and
/// neither subsumes the other — `nvs_types`' assignment relation widens each
/// only to `float` — so a `uint` capture past `i64::MAX` still has a type.
///
/// **Every conversion the matcher performs is a member here**, and a type that
/// rule admits that it does not convert yet arrives on the text arm — which is what
/// makes this union the readable statement of where
/// [`nvs_runtime::routes::CaptureConv`] currently stands. A `bool` is a member
/// for the query values `dispatch` writes into the match ([`bind_queries`]):
/// a path capture never declares one, and a `#[Query]` parameter may. An
/// **enum capture needs no member of its own**: a case is
/// its backing integer by the time it is a value
/// (`rule:enums/no-class-machinery`), so the match hands over the `int` or the
/// `uint` it already converted to and the program reads the case rather than
/// the segment — [`nvs_runtime::routes::CaptureConv::Enum`] is the home of
/// that, and of which text matched it.
///
/// **The last member is an interface rather than a class**, and it is the one
/// the matcher does *not* convert: a capture typed as any other class built
/// from text is whatever that class's own `parse` answered at
/// [`capture_value`], and no registered class names that set. Writing
/// `Core\Uuid` beside it is not redundancy — that class implements the same
/// interface, and the point of naming it is that the *router* reads it, so a
/// segment it refuses never matched at all.
const CAPTURE: &CoreTy = &CoreTy::Union(&[
    CoreTy::TaintedStr,
    CoreTy::Int,
    CoreTy::Uint,
    CoreTy::Decimal,
    CoreTy::Bool,
    CoreTy::Instance(crate::uuid::NAME),
    CoreTy::Instance(crate::time::DATE_NAME),
    CoreTy::Instance(crate::time::TIME_OF_DAY_NAME),
    CoreTy::Instance(crate::time::INSTANT_NAME),
    CoreTy::Instance(crate::time::DATETIME_NAME),
    CoreTy::Instance(PARSES_NAME),
]);

/// `rule:routing/matched-once-before-the-handler`
/// 's match, as the program answering the request reads it.
///
/// # It is built where the match crosses, and holds no route
///
/// [`nvs_runtime::routes::Match`] holds an `Arc<Route>` and travels from the
/// door on [`nvs_runtime::Inbound`]; this class holds the three answers a
/// dispatcher reads and the row's index in the unit's table, built by
/// [`match_value`] each time `Core\Request::route()` is read. So the row stays
/// where `rule:routing/matched-once-before-the-handler` put it — on the
/// request, taken once — and nothing about the
/// compiled table is reachable through an object a program is holding: the
/// index is an integer no member returns, and only `attribute<T>()` and `is`
/// read it, on this side. What it spends
/// is one instance, one array of the path's own captures, one `string` for the
/// access decision and two integers, the verb and the row index, per *read*,
/// which is a handful of values
/// against a route's two or three captures and O(in-flight) either way.
///
/// # The route is the program's, the captures are the peer's
///
/// A route is identified by its method, and [`MATCH_IS_DOC`]'s `is` compares
/// the matched row's method with a method reference the program wrote, so
/// nothing the request sent takes part in the answer. Every
/// capture is a segment of the path the request arrived with, so its text arm
/// is `tainted` — [`CAPTURE`] owns that reasoning. A program that mixed the two
/// up would be laundering the request through the route table, which is the one
/// direction security does not trade.
///
/// A capture's text is percent-decoded once, by [`match_value`], as the match
/// crosses into the program, so `Core\Router::match` and
/// `Core\Request::route()` answer the same value for the same segment.
///
/// # The access decision and the verb cross, and the handler does not
///
/// `rule:security/access-is-checked-for-presence-not-meaning` leaves the
/// decision to whoever dispatches, and a dispatcher is a chain of
/// [`MATCH_IS_DOC`]'s `is`. Read off the match, the decision is checked once
/// above that chain and covers every arm; read off the method's attributes
/// it is checked once per arm, and an arm that forgets it serves an unguarded
/// route with nothing to say so. That is a security difference, so
/// [`MATCH_ACCESS_DOC`]'s member is here. The row carries the resolved *name*,
/// which `access()` answers as text. [`MATCH_ACCESS_AS_DOC`]'s `accessAs<E>()`
/// answers the same decision as a case of the enum `E` the call site wrote, or
/// `null` when the decision is not one of `E`'s cases. The typed
/// member is the one a dispatcher compares with: a case reaching `mixed` is
/// only its integer (`rule:enums/representation`), so `Core\Audience::Public`
/// and `App\Role::Admin` can be equal there, and a comparison against the text
/// keeps compiling after the case it names is renamed. The verb crosses for the same reader: one method under
/// two `#[Route]`s is how `Get` and `Post` share an implementation, and the
/// method alone cannot tell the two apart.
///
/// The handler's `Class::method` label stays on the far side. It is the one
/// field of the row a program could turn into a call, which is the dispatch
/// `rule:routing/matching-is-not-dispatching` refuses.
/// [`MATCH_ATTRIBUTE_DOC`]'s `attribute<T>()` uses the label without handing it
/// over: the call site passes every routed method's folded payload keyed by
/// label, and the helper returns the matched row's entry, which is data
/// (`rule:routing/a-match-reads-an-attribute-as-data`). `is` compares the label
/// with the one its argument names and returns a `bool`, so the label does not
/// cross either.
///
/// `rule:routing/matched-once-before-the-handler`'s match, which is a `Core\Router` name and so lives in that
/// module — but is produced by `Core\Request::route()` rather than by
/// anything on `Core\Router` itself, because that rule puts the match on the
/// *request*.
// rank: 390
pub(crate) const MATCH: CoreClass = CoreClass {
    properties: &[],
    name: MATCH_NAME,
    doc: Some(&MATCH_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "is",
            names: &["route"],
            params: &[CoreTy::Callable],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_match_is",
            doc: Some(&MATCH_IS_DOC),
        },
        CoreMethod {
            name: "parameters",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(CAPTURE),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_match_parameters",
            doc: Some(&MATCH_PARAMS_DOC),
        },
        CoreMethod {
            name: "parameter",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Nullable(CAPTURE),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_match_parameter",
            doc: Some(&MATCH_PARAM_DOC),
        },
        CoreMethod {
            name: "method",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Enum(METHOD_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_match_method",
            doc: Some(&MATCH_METHOD_DOC),
        },
        CoreMethod {
            name: "access",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Clean(
                "The access name comes from the program's own route attributes.",
            ),
            symbol: "nvs_core_router_match_access",
            doc: Some(&MATCH_ACCESS_DOC),
        },
        CoreMethod {
            name: "accessAs",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Written("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_match_access_as",
            doc: Some(&MATCH_ACCESS_AS_DOC),
        },
        CoreMethod {
            name: "attribute",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Written("T")),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_router_match_attribute",
            doc: Some(&MATCH_ATTRIBUTE_DOC),
        },
    ],
    slots: &["params", "method", "access", "row"],
    constants: &[],
};

/// `Core\Router\Match`'s class card — `rule:core-api/reference-card`.
const MATCH_CARD: ClassDoc = ClassDoc {
    short: "The route that a path matched. `Core\\Request::route()` returns the match of the \
            request being served, and `Core\\Router::match()` returns the match of a path you \
            choose. `is()` checks which method the route belongs to. `parameters()` and `parameter()` \
            return the values captured from the path, and the query values inside \
            `Core\\Router::dispatch`. `method()` returns the route's HTTP \
            method. \
            `accessAs<E>()` returns the route's access rule as a case of the enum `E`, and \
            `access()` returns the same rule as its name. `attribute<T>()` returns an attribute \
            of the route's method.",
};

/// `Core\Router\Match::is`'s reference card — `rule:core-api/reference-card`.
const MATCH_IS_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the matched route belongs to a method. You write the method the way \
            `Core\\Router::url` takes it: `$match->is(Shop::show)`.",
    params: &[ParamDoc {
        name: "route",
        desc: "A method reference, such as `Shop::show`. A method that you write here must have \
               a `#[Route]`, or the program does not compile.",
        shape: &[],
    }],
    ret: "`true` when the route belongs to this method, and `false` otherwise. A method with two \
          `#[Route]`s, one for each HTTP method, gives `true` for both.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "When `$route` is a variable and its method has no `#[Route]`.",
    }],
};

/// `Core\Router\Match::parameters`'s reference card — `rule:core-api/reference-card`.
const MATCH_PARAMS_DOC: MethodDoc = MethodDoc {
    short: "Returns every value captured from the path, in the order of the path. A capture is a \
            part of the path that the route writes in braces, such as `{id}` in `/orders/{id}`. \
            Each key is the capture's name. Inside `Core\\Router::dispatch`, the array also has \
            each `#[Core\\Query]` value, under its parameter's name. Such a value comes \
            from the query string. So the `allows` method of your `Core\\Router\\Gate` can check \
            every value the route method gets.",
    params: &[],
    ret: "An array of the captures. Each value is already percent-decoded, so `%20` is a space. \
          Each value has the type of the route method's parameter with the same name. For the \
          capture `{id}` and the parameter `uint $id`, the value is a number. A text capture is a \
          `tainted string`: it is text from outside the program, which you must check before you \
          use it. An optional capture that the path does not have is not in the array. A query \
          value with the default `null` is left out when the request does not have it. The match from \
          `Core\\Request::route()` or `Core\\Router::match()` has no query values. A route with no \
          captures returns an empty array.",
    errors: &[],
};

/// `Core\Router\Match::parameter`'s reference card — `rule:core-api/reference-card`.
const MATCH_PARAM_DOC: MethodDoc = MethodDoc {
    short: "Returns one value captured from the path, found by its name. It is the same value \
            that `parameters()` has under that key. Inside `Core\\Router::dispatch`, it also \
            returns a `#[Core\\Query]` value by its parameter's name.",
    params: &[ParamDoc {
        name: "name",
        desc: "The capture's name as the route's path writes it, without the braces, or the \
               name of a `#[Core\\Query]` parameter without the `$`.",
        shape: &[],
    }],
    ret: "The value, with the type of its handler parameter. A `string` value is `tainted`: it \
          is text from outside the program, which you must check before you use it. The result \
          is `null` when the route has no capture or query value with this name. It is also \
          `null` when an optional `{name?}` is not in the path. A query value read from the \
          match of `Core\\Request::route()` or `Core\\Router::match()` is `null`. Only \
          `Core\\Router::dispatch` reads the query string.",
    errors: &[],
};

/// `Core\Router\Match::method`'s reference card — `rule:core-api/reference-card`.
const MATCH_METHOD_DOC: MethodDoc = MethodDoc {
    short: "Returns the HTTP method of the matched route. A handler with two `#[Route]` \
            attributes uses it to see which of the two matched.",
    params: &[],
    ret: "The `Core\\Http\\Method` case written in the route's `method:`. A `HEAD` request \
          matches a `Get` route, so the result is `Core\\Http\\Method::Get`.",
    errors: &[],
};

/// `Core\Router\Match::access`'s reference card — `rule:core-api/reference-card`.
const MATCH_ACCESS_DOC: MethodDoc = MethodDoc {
    short: "Returns the access rule of the matched route: the full name of the constant in its \
            `#[Access(allow: …)]`. The server does not check it for you. A program that calls \
            the route's handler checks it once, before that call.",
    params: &[],
    ret: "The name with its namespace, such as `Core\\Audience::Public` or `App\\Role::Admin`. \
          Not `tainted`: it is the program's own text. Every route of a compiled program has \
          one, so treat `null` as access denied.",
    errors: &[],
};

/// `Core\Router\Match::accessAs`'s reference card — `rule:core-api/reference-card`.
const MATCH_ACCESS_AS_DOC: MethodDoc = MethodDoc {
    short: "Returns the access rule of the matched route as a case of the enum you write between \
            `<` and `>`. `$match->accessAs<App\\Role>()` returns `App\\Role::Admin` for a route \
            with `#[Access(allow: App\\Role::Admin)]`. Compare the result with a case, such as \
            `== Core\\Audience::Public`.",
    params: &[],
    ret: "The case of that enum, or `null` when the route's rule is not a case of that enum. \
          Treat `null` as access denied. The type argument must be an enum.",
    errors: &[],
};

/// `Core\Router\Match::attribute`'s reference card — `rule:core-api/reference-card`.
const MATCH_ATTRIBUTE_DOC: MethodDoc = MethodDoc {
    short: "Returns the attribute of the route's method that has the shape you write between `<` \
            and `>`. For a method with `#[{ seconds: 60 }]`, `$match->attribute<{ seconds: int }>()` \
            returns `{ seconds: 60 }`. A gate uses it to read a setting for one route.",
    params: &[],
    ret: "The attribute as an object of that shape, or `null` when the method has no attribute \
          with every field of the shape. The type argument must be a shape. Two matching \
          attributes on one method do not compile.",
    errors: &[],
};

/// `Core\Router\Refusal`'s fully-qualified name, written once for [`REFUSAL`]'s
/// row and for the gate's signatures.
pub(crate) const REFUSAL_NAME: &str = r"Core\Router\Refusal";

/// `rule:routing/a-gate-answers-around-every-handler`'s `Core\Router\Refusal`:
/// why `Core\Router::dispatch` did not call the matched method, as
/// `Core\Router\Gate::refused` is told it.
///
/// The rule's table is the order, and each case's status is that table's. A
/// server refusal added later is a new case at the end, so no ordinal a
/// program has already compiled against moves.
pub(crate) const REFUSAL: CoreEnum = CoreEnum {
    name: REFUSAL_NAME,
    cases: &[
        ("NotFound", 0),
        ("MethodNotAllowed", 1),
        ("UnknownMethod", 2),
        ("Denied", 3),
        ("Csrf", 4),
        ("BodyTooLarge", 5),
        ("BadCapture", 6),
    ],
    doc: Some(&REFUSAL_DOC),
};

/// [`REFUSAL`]'s reference card — `rule:core-api/reference-card`.
const REFUSAL_DOC: EnumDoc = EnumDoc {
    short: "The reason `Core\\Router::dispatch` did not call the method of a route. Your \
            `Core\\Router\\Gate` gets it in `refused()`. The response already has the status \
            that each case names.",
    cases: &[
        CaseDoc {
            name: "NotFound",
            desc: "No route has this path. The status is `404`. A `POST`, `PUT`, `PATCH` or \
                   `DELETE` from another origin is `Csrf`, even when no route has its path.",
        },
        CaseDoc {
            name: "MethodNotAllowed",
            desc: "A route has this path, but not for this HTTP method. The status is `405`. \
                   The `Allow` header lists the methods that the path accepts.",
        },
        CaseDoc {
            name: "UnknownMethod",
            desc: "The HTTP method is not a case of `Core\\Http\\Method`. The status is `501`.",
        },
        CaseDoc {
            name: "Denied",
            desc: "`allows()` returned `false` or threw an error. The status is `403`.",
        },
        CaseDoc {
            name: "Csrf",
            desc: "The server did not accept the CSRF token or the origin of the request. The \
                   status is `403`. The server checks the origin before it looks for a route.",
        },
        CaseDoc {
            name: "BodyTooLarge",
            desc: "The request body is larger than the limit of the server. The status is `413`.",
        },
        CaseDoc {
            name: "BadCapture",
            desc: "A value in the path or in the query string cannot be converted to the type of \
                   its parameter. For example, the `parse` method of its class threw an error. A \
                   required query key that is missing, or a query key that is written twice, \
                   gives this case too. The status is `400`.",
        },
    ],
};

/// `Core\Router\Gate`'s fully-qualified name, written once for [`GATE`]'s row
/// and for the parameter of `dispatch` that takes one.
pub(crate) const GATE_NAME: &str = r"Core\Router\Gate";

/// `?Throwable`, as `Core\Router\Gate::failed` is handed the error.
const THROWABLE_OR_NULL: CoreTy = CoreTy::Nullable(&CoreTy::Instance("Throwable"));

/// `rule:routing/a-gate-answers-around-every-handler`'s `Core\Router\Gate`, the
/// first `Core` interface a program's own class implements.
///
/// It is a [`crate::registry::CoreContract`], whose doc owns how a program's
/// class comes to implement it and how the checker holds that class to the
/// three members. What is decided here is the members themselves, written as
/// the rule writes them, and the names `dispatch` calls them by:
/// [`GATE_ALLOWS`], [`GATE_REFUSED`] and [`GATE_FAILED`].
pub(crate) const GATE: crate::registry::CoreContract = crate::registry::CoreContract {
    name: GATE_NAME,
    doc: Some(&GATE_CARD),
    parents: &[],
    members: &[
        crate::registry::ContractMethod {
            name: GATE_ALLOWS,
            names: &["route"],
            params: &[CoreTy::Instance(MATCH_NAME)],
            return_ty: CoreTy::Bool,
            doc: Some(&GATE_ALLOWS_DOC),
        },
        crate::registry::ContractMethod {
            name: GATE_REFUSED,
            names: &["reason", "route"],
            params: &[CoreTy::Enum(REFUSAL_NAME), MATCHED],
            return_ty: CoreTy::Void,
            doc: Some(&GATE_REFUSED_DOC),
        },
        crate::registry::ContractMethod {
            name: GATE_FAILED,
            names: &["route", "error"],
            params: &[MATCHED, THROWABLE_OR_NULL],
            return_ty: CoreTy::Void,
            doc: Some(&GATE_FAILED_DOC),
        },
    ],
};

/// The member `dispatch` asks before every handler.
pub(crate) const GATE_ALLOWS: &str = "allows";
/// The member `dispatch` calls when no handler runs.
pub(crate) const GATE_REFUSED: &str = "refused";
/// The member `dispatch` calls when the handler threw.
pub(crate) const GATE_FAILED: &str = "failed";

/// `Core\Router\Responder`'s fully-qualified name. Public because
/// `nvs-codegen` sets a class descriptor's `Responder` bit off it
/// (`nvs_runtime::ClassDesc::is_responder`).
pub const RESPONDER_NAME: &str = r"Core\Router\Responder";

/// `rule:routing/a-gate-answers-around-every-handler`'s `Core\Router\Responder`:
/// a [`GATE`] that is also handed the value of every route method that returns
/// one, and writes the response from it.
///
/// Its own member is [`RESPONDER_RESPOND`] alone, and [`GATE`] is its parent,
/// so `nvs_types::core_lib` seeds the three gate members onto it as well and
/// an implementing class owes all four. `dispatch` calls `respond` only when
/// the gate's descriptor carries the bit `nvs-codegen` sets for a class that
/// names this interface, so a class that declares a `respond` method of its
/// own and implements only [`GATE`] is never called through it.
pub(crate) const RESPONDER: crate::registry::CoreContract = crate::registry::CoreContract {
    name: RESPONDER_NAME,
    doc: Some(&RESPONDER_CARD),
    parents: &[GATE_NAME],
    members: &[crate::registry::ContractMethod {
        name: RESPONDER_RESPOND,
        names: &["route", "value"],
        params: &[CoreTy::Instance(MATCH_NAME), CoreTy::Mixed],
        return_ty: CoreTy::Void,
        doc: Some(&RESPONDER_RESPOND_DOC),
    }],
};

/// The member `dispatch` hands a route method's returned value to.
pub(crate) const RESPONDER_RESPOND: &str = "respond";

/// `Core\Router\Responder`'s class card — `rule:core-api/reference-card`.
const RESPONDER_CARD: ClassDoc = ClassDoc {
    short: "The interface your class implements to write the response from the value that a \
            route method returns. It extends `Core\\Router\\Gate`, so your class also declares \
            `allows()`, `refused()` and `failed()`.",
};

/// `Core\Router\Responder::respond`'s reference card — `rule:core-api/reference-card`.
const RESPONDER_RESPOND_DOC: MethodDoc = MethodDoc {
    short: "Writes the response from the value that the route method returned. \
            `Core\\Router::dispatch` calls it when the method returns, if its return type is not \
            `void` or `never`. For example, send a `Core\\Html\\Markup` with \
            `Core\\Response::sendHtml()`.",
    params: &[
        ParamDoc {
            name: "route",
            desc: "The route that the request matched.",
            shape: &[],
        },
        ParamDoc {
            name: "value",
            desc: "The value that the route method returned. It is `null` when the method \
                   returned `null`.",
            shape: &[],
        },
    ],
    ret: "Nothing. If this method throws an error, `dispatch` throws the same error. When the \
          route method throws an error, `dispatch` calls `failed()` and not this method.",
    errors: &[],
};

/// `Core\Router\Gate`'s class card — `rule:core-api/reference-card`.
const GATE_CARD: ClassDoc = ClassDoc {
    short: "The interface your class implements to control `Core\\Router::dispatch`. \
            `allows()` checks each request before the method of its route runs. `refused()` \
            writes the response when no route method runs, and `failed()` writes it when \
            the method threw an error.",
};

/// `Core\Router\Gate::allows`'s reference card — `rule:core-api/reference-card`.
const GATE_ALLOWS_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the request may reach the method of its route. \
            `Core\\Router::dispatch` calls it before every route method. Check the route's \
            access rule here, for example with `$route->accessAs<App\\Role>()`.",
    params: &[ParamDoc {
        name: "route",
        desc: "The route that the request matched. Every capture and `#[Core\\Query]` value \
               is already converted, so `$route->parameter()` returns it with its type.",
        shape: &[],
    }],
    ret: "`true` to call the method of the route. With `false`, the method does not run, the \
          status is `403` and `dispatch` calls `refused()` with `Refusal::Denied`. An error \
          thrown here has the same result.",
    errors: &[],
};

/// `Core\Router\Gate::refused`'s reference card — `rule:core-api/reference-card`.
const GATE_REFUSED_DOC: MethodDoc = MethodDoc {
    short: "Writes the response for a request that no route method runs for. `dispatch` sets \
            the status before it calls this method. You can keep that status, or set another \
            one.",
    params: &[
        ParamDoc {
            name: "reason",
            desc: "Why no route method runs. Each case of `Core\\Router\\Refusal` names the \
                   status that is already set.",
            shape: &[],
        },
        ParamDoc {
            name: "route",
            desc: "The route that the request matched, or `null` when no route matched.",
            shape: &[],
        },
    ],
    ret: "Nothing. If this method throws an error, `dispatch` throws the same error.",
    errors: &[],
};

/// `Core\Router\Gate::failed`'s reference card — `rule:core-api/reference-card`.
const GATE_FAILED_DOC: MethodDoc = MethodDoc {
    short: "Writes the response when the method of the route threw an error. `dispatch` sets \
            the status to `500` before it calls this method. It is also called when the program \
            stopped at its memory or CPU time limit. The server then runs the program again, \
            and both arguments are `null`.",
    params: &[
        ParamDoc {
            name: "route",
            desc: "The route whose method threw the error. It is `null` only after a memory or \
                   CPU time limit.",
            shape: &[],
        },
        ParamDoc {
            name: "error",
            desc: "The error that the method threw. It is `null` only after a memory or CPU \
                   time limit, because a limit is not an error that a program can catch.",
            shape: &[],
        },
    ],
    ret: "Nothing. If this method throws an error, `dispatch` throws the same error.",
    errors: &[],
};

/// The two symbols `rule:routing/link-target-and-params-are-checked`'s **folded** link is lowered to, and the wire
/// format they read argument 0 as.
///
/// Neither is a [`CoreMethod`] row, and that is the point: a program calls
/// `Core\Router::url`, and `nvs_ir::lower` redirects the call here whenever
/// `nvs_types::links` resolved a name given as a string literal against the compile-time table.
/// So the *member* is one, and which of the two implementations answers is a
/// property of what the compiler could prove — the same arrangement `rule:expressions/preparation-preserves-behaviour` states for every prepared literal: one implementation, reached at two
/// entry points, never two implementations.
///
/// **Argument 0 is the route's path, already split.** `nvs_types::routes`'
/// `link_pieces` reads `rule:routing/path-grammar`'s grammar — the only reading of it anywhere — and
/// `nvs_types::UrlPiece::prepared` writes its answer out in this format:
/// pieces separated by [`link::PIECE_SEPARATOR`], each one a tag byte from the
/// constants below followed by its text. Reading it back is a `split` and a
/// byte test, so no second parser of a path exists to disagree with the first.
/// A [`link::SPELLING`] row is the one piece that is not part of the path, and
/// every one of them is written in front of the first piece that is.
pub mod link {
    /// `nvs_core_router_link` — `Core\Router::url` with the lookup already
    /// made.
    pub const SYMBOL: &str = "nvs_core_router_link";
    /// `nvs_core_router_link_absolute` — the same with `rule:routing/an-absolute-link-takes-a-configured-origin`'s
    /// configured origin in front.
    pub const ABSOLUTE_SYMBOL: &str = "nvs_core_router_link_absolute";
    /// `nvs_core_router_link_signed` — `Core\Router::urlSigned` with the same
    /// lookup made, and with the route's mount-relative path **pattern** as a
    /// second argument.
    ///
    /// The pattern travels beside the prepared path rather than inside it
    /// because the two are opposites: the mounted path is what a remount
    /// changes and the pattern is what it does not, which is the whole of
    /// `rule:core-classes/router-signed-url`. The `{keys, until}` shape follows
    /// `$params`, one argument per field.
    pub const SIGNED_SYMBOL: &str = "nvs_core_router_link_signed";
    /// `nvs_core_router_match_is_route` — `Core\Router\Match::is` over a
    /// written method reference, folded to the `Class::method` label its rows
    /// carry. Here beside the link symbols because the same pass folds it.
    pub const IS_SYMBOL: &str = "nvs_core_router_match_is_route";
    /// `nvs_core_router_link_module` — `Core\Router::url` to a route of
    /// another module, a class in a folder with `links` and no `code`. Argument 0 is
    /// the prepared mount-relative path, as for [`SYMBOL`], and argument 1 is
    /// the route's handler, `Class::method`, which the server maps to the
    /// mount that serves it.
    pub const MODULE_SYMBOL: &str = "nvs_core_router_link_module";
    /// `nvs_core_router_link_module_absolute` — [`MODULE_SYMBOL`] for
    /// `Core\Router::urlAbsolute`.
    pub const MODULE_ABSOLUTE_SYMBOL: &str = "nvs_core_router_link_module_absolute";
    /// What separates two pieces. `\u{1}` because a path segment cannot hold
    /// one: `rule:routing/path-grammar`'s capture names are identifiers and its
    /// fixed segments come
    /// out of a `#[Route]` payload that a control byte would already have made
    /// unusable as a URL.
    pub const PIECE_SEPARATOR: char = '\u{1}';
    /// A fixed segment, its leading `/` included — copied out verbatim.
    pub const LITERAL: u8 = b'L';
    /// `{name}`: `/` and the percent-encoded value at `name`.
    pub const REQUIRED: u8 = b'R';
    /// `{name?}`: [`REQUIRED`], or the whole segment dropped.
    pub const OPTIONAL: u8 = b'O';
    /// `{name...}`: [`REQUIRED`] with the value's own `/`s left alone.
    pub const REST: u8 = b'*';
    /// One row of a capture's enum spelling table, and never a piece of the
    /// path: `E`, the capture's name, and then its backing value and the
    /// segment it is written as, each behind a [`FIELD_SEPARATOR`].
    ///
    /// A name-spelled enum subset is the one capture whose value is not already
    /// its own segment
    /// (`rule:routing/an-enum-capture-is-spelled-by-its-backing-value-or-its-case-name`):
    /// a case reaches run time as its backing integer, and the segment the match
    /// claims is the case *name*. So the compiler writes the pair down and
    /// [`super::substitute`] looks the arriving text up in it. Rows come before
    /// every path piece, which is what lets that walk substitute as it goes.
    pub const SPELLING: u8 = b'E';
    /// What separates a spelling row's three fields, for
    /// [`PIECE_SEPARATOR`]'s reason one control byte along: a capture name is an
    /// identifier, a backing value is a decimal, and a segment spelling is one
    /// of the two.
    pub const FIELD_SEPARATOR: char = '\u{2}';

    /// Every symbol here, for [`crate::symbols`], which builds the JIT's
    /// roster out of the member rows and so would never reach an
    /// implementation no [`super::CoreMethod`] names — the same reason
    /// [`crate::registry::CONSTRUCTORS`] is chained there.
    pub const SYMBOLS: [&str; 6] = [
        SYMBOL,
        ABSOLUTE_SYMBOL,
        SIGNED_SYMBOL,
        IS_SYMBOL,
        MODULE_SYMBOL,
        MODULE_ABSOLUTE_SYMBOL,
    ];
}

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_router_url" => nvs_core_router_url::ENTRY,
        "nvs_core_router_url_absolute" => nvs_core_router_url_absolute::ENTRY,
        "nvs_core_router_link" => nvs_core_router_link::ENTRY,
        "nvs_core_router_link_absolute" => nvs_core_router_link_absolute::ENTRY,
        "nvs_core_router_link_module" => nvs_core_router_link_module::ENTRY,
        "nvs_core_router_link_module_absolute" => nvs_core_router_link_module_absolute::ENTRY,
        "nvs_core_router_url_signed" => nvs_core_router_url_signed::ENTRY,
        "nvs_core_router_link_signed" => nvs_core_router_link_signed::ENTRY,
        "nvs_core_router_signed_route" => nvs_core_router_signed_route::ENTRY,
        "nvs_core_router_match" => nvs_core_router_match::ENTRY,
        "nvs_core_router_methods_for" => nvs_core_router_methods_for::ENTRY,
        "nvs_core_router_dispatch" => nvs_core_router_dispatch::ENTRY,
        "nvs_core_router_match_is" => nvs_core_router_match_is::ENTRY,
        "nvs_core_router_match_is_route" => nvs_core_router_match_is_route::ENTRY,
        "nvs_core_router_match_parameters" => nvs_core_router_match_parameters::ENTRY,
        "nvs_core_router_match_parameter" => nvs_core_router_match_parameter::ENTRY,
        "nvs_core_router_match_method" => nvs_core_router_match_method::ENTRY,
        "nvs_core_router_match_access" => nvs_core_router_match_access::ENTRY,
        "nvs_core_router_match_access_as" => nvs_core_router_match_access_as::ENTRY,
        "nvs_core_router_match_attribute" => nvs_core_router_match_attribute::ENTRY,
        _ => return None,
    }))
}

/// The conversion a capture declared at `ty` takes, for each type the matcher
/// converts natively: `int`, `uint`, `decimal`, `Core\Uuid`, `Core\Time`'s
/// `Date`, `TimeOfDay` and `Instant`, and for a `#[Query]` value `bool`,
/// `true`, `false` and `Core\Time\DateTime`, spelled as
/// `nvs_types` describes them. `None` for every other type.
///
/// The one home of that mapping. `nvs-cli` builds the route table's rows
/// through it, and [`segment_converts`] asks the compiler's question through
/// it, so the match and the compile-time check read one list.
#[must_use]
pub fn native_conv(ty: &str) -> Option<nvs_runtime::routes::CaptureConv> {
    use nvs_runtime::routes::CaptureConv;
    Some(match ty {
        "int" => CaptureConv::Int,
        "uint" => CaptureConv::Uint,
        "decimal" => CaptureConv::Decimal,
        crate::uuid::NAME => CaptureConv::Uuid,
        crate::time::DATE_NAME => CaptureConv::Date,
        crate::time::TIME_OF_DAY_NAME => CaptureConv::TimeOfDay,
        crate::time::INSTANT_NAME => CaptureConv::Instant,
        // A `#[Query]` value only: the checker refuses it at a path capture.
        crate::time::DATETIME_NAME => CaptureConv::DateTime,
        // A `#[Query]` value only: the checker refuses these at a path capture.
        "bool" => CaptureConv::Bool(None),
        "true" => CaptureConv::Bool(Some(true)),
        "false" => CaptureConv::Bool(Some(false)),
        _ => return None,
    })
}

/// Whether `segment` converts to a capture declared at `ty`, or `None` where
/// `ty` is not one [`native_conv`] reads.
///
/// `rule:routing/link-target-and-params-are-checked`'s value check, asked by
/// `nvs_types::links` of a literal `$params` value. A `false` is a link the
/// route does not match, because the matcher runs this same conversion
/// ([`nvs_runtime::routes::CaptureConv::convert`]) on the segment.
#[must_use]
pub fn segment_converts(ty: &str, segment: &str) -> Option<bool> {
    native_conv(ty).map(|conv| conv.convert(segment).is_some())
}

/// One `$params` value as the text a path segment carries.
///
/// A `Core\Time` value the matcher converts is its `toIso` text
/// ([`crate::time::route_iso`]), the text [`capture_text`] writes for it.
/// Everything else follows [`nvs_runtime::value_to_string`]'s own rules.
///
/// A `string` is borrowed from `value`, so one long text in many captures is
/// copied for none of them.
fn segment_text<'a>(
    ctx: &mut nvs_runtime::Ctx,
    value: &'a Value,
    member: &str,
    key: &str,
) -> Result<Cow<'a, str>, Fault> {
    if let Some(text) = value.as_text() {
        return Ok(Cow::Borrowed(text));
    }
    if let Some(iso) = crate::time::route_iso(*value) {
        return Ok(Cow::Owned(iso));
    }
    if let Some(text) = crate::uri::parses_text(ctx, *value, "Core\\Router", member)? {
        return Ok(Cow::Owned(text));
    }
    let text = nvs_runtime::value_to_string(*value).map_err(|_| {
        Fault::thrown(format!(
            "Core\\Router::{member}(): `{key}` holds a value with no text form, so there is \
             nothing a path segment could be built out of it"
        ))
    })?;
    // A post-condition of `value_to_string` rather than a boundary, and so
    // unreachable from source with no diagnostic to name: every `Ok` arm of it
    // builds a `Value::str`, `rule:security/capture-answers-the-carrier`'s carrier arm included, so this is a
    // `Tag::Str` or it is the `Err` the `?` above already took — the same
    // judgement `crate::uri::scalar_text` records at its own copy of this pair.
    let owned = text
        .as_text()
        .ok_or_else(|| Fault::fatal("`value_to_string` answered something that is not a string"))?
        .to_owned();
    #[expect(
        unsafe_code,
        reason = "`value_to_string` hands back exactly one fresh reference, and \
                  the text has been copied out of it"
    )]
    drop(unsafe { OwnedValue::from_raw(text) });
    Ok(Cow::Owned(owned))
}

/// One [`link::SPELLING`] row, split into the capture it belongs to, the
/// backing value and the segment that value is written as.
///
/// # Errors
///
/// A row that is not three fields, which nothing can reach — the comment at the
/// binding below is why.
fn spelling_row(row: &str) -> Result<(&str, &str, &str), Fault> {
    let mut fields = row.split(link::FIELD_SEPARATOR);
    // Unreachable from source, and not through a diagnostic refusing an
    // argument: the row is `nvs_types::UrlPiece::prepared`'s output carried as
    // the `ConstStr` `nvs_ir::lower` writes, never a program's value, and that
    // writer pushes both separators for every row it writes — so a row is three
    // fields for the reason a piece is a tag byte and its text.
    let (Some(capture), Some(value), Some(segment), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(Fault::fatal(
            "a prepared route link's spelling row is a capture, a value and a segment",
        ));
    };
    Ok((capture, value, segment))
}

/// One capture's value as the segment it is written into the link as, through
/// the prepared template's spelling rows.
///
/// The rows are keyed by the case's **backing value**, so text that is not one
/// of those decimals is already a segment and is handed back as it stands: a
/// program writing `Shelf::Sale` and one writing `"Sale"` build the same link,
/// and a value the subset does not admit builds the dead link [`substitute`]
/// says a value outside the set builds.
fn spelled<'a>(rows: &[(&str, &str, &'a str)], key: &str, text: Cow<'a, str>) -> Cow<'a, str> {
    match rows
        .iter()
        .find(|(capture, value, _)| *capture == key && text == *value)
    {
        Some((_, _, segment)) => Cow::Borrowed(segment),
        None => text,
    }
}

/// The prepared path with every capture substituted — the whole of both link
/// helpers below, since they differ only in what stands in front of it.
///
/// Each substituted value is percent-encoded under
/// [`Form::Component`](crate::uri::Form::Component), which is
/// `rule:routing/link-target-and-params-are-checked`'s launder for the URL-path
/// sink: a value holding a `/` cannot climb out of its segment. A `{name...}`
/// is the one exception, and `rule:routing/path-grammar` is why — that form *is* every
/// remaining segment, so its `/`s are structure rather than content, and each
/// segment between them is encoded on its own.
///
/// **What the path did not take becomes the query string**, which is
/// `rule:routing/a-leftover-link-key-is-a-query-string`'s rule: the prepared pieces name every capture, so a
/// `$params` key left over once they have been substituted is by construction
/// not one, and that rule makes it a query parameter. It is written by
/// [`crate::uri::build`] — `Core\Uri::buildQuery`'s own pass, run over the same
/// array with the captures omitted — so a link's query string is
/// `http_build_query`'s spelling down to its nesting and its `Form::FormValue`
/// escaping, rather than a second convention a reader would have to learn. The
/// walk is O(`$params`) whether or not anything is left over; `$params` is a
/// literal written at the call site and is small.
///
/// **Every growth of the path asks the memory limit first**
/// ([`crate::regex::grow`]), because its values are a visitor's text, one text
/// may fill many captures, and an escape writes three bytes for one. Each value
/// is encoded straight into the path.
///
/// The **refusal** half of that rule — a key that is neither a capture nor a declared
/// `#[Query]` parameter is a compile error — is not here and never will be: it
/// reads the handler's parameter attributes, so it is `E0759` in
/// `nvs_types::links`, over the same literal keys the fold already collected.
/// It is a check over what the *call site* wrote, though, not over what the
/// array holds: a `$params` whose keys are not literals has none for that pass
/// to read, so a key computed at run time still reaches the walk below and
/// still becomes a query parameter. That rule makes this the answer rather than an
/// error — a link cannot know which of a program's own keys is a typo.
///
/// **A value outside `rule:routing/a-capture-narrows-to-a-closed-set`'s closed set is substituted here, and throws
/// nothing.** Its literal spelling is `E0772` in `nvs_types::links`, over the
/// same folded entries `E0759` reads, and a computed one reaches this walk with
/// nothing left to check it against: the closed set is the *handler's* declared
/// type, and what crosses into a prepared template is
/// `rule:routing/path-grammar`'s path pieces and no type at all. Carrying the
/// sets across so this could refuse would put a table on every link a program
/// builds, to re-answer at run time what the closed set already answers at the
/// only place the value is knowable — and the answer would be a throw where the
/// closed set's own is a `404`, since an out-of-set *segment* is a request
/// that does not match rather than a program that is wrong. Nothing about the
/// laundering changes either way: the value is percent-encoded into its own
/// segment above whatever it holds, so what a bad link produces is a dead URL
/// and never an escape from one. This is
/// `rule:routing/a-leftover-link-key-is-a-query-string` for a computed key, applied
/// to a computed value for the same reason — the two halves of one entry answer
/// the same way.
///
/// The [`link::SPELLING`] rows that *do* cross are the other question and not
/// this one. They say what segment a name-spelled enum case is — the one value
/// whose own text is not the segment the match claims — and never whether it is
/// admitted, so a value they do not name passes through and the refusal still
/// happens once, at the only place the set is knowable.
fn substitute(
    ctx: &mut nvs_runtime::Ctx,
    template: &str,
    params: &Value,
    member: &str,
) -> Result<String, Fault> {
    let raw = params.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Router::{member} expected {:?} for `$params`, got tag {}",
            Tag::Array,
            params.tag_byte()
        ))
    })?;
    let params = crate::arr::borrowed(raw);
    let label = format!("Core\\Router::{member}");
    let mut out = String::with_capacity(template.len());
    // Every key the path consumed, in the order the pieces name them — what
    // the query string below is the complement of.
    let mut captures: Vec<&str> = Vec::new();
    // Read before the first capture is substituted, which the writer guarantees
    // by putting every row in front of every path piece — see [`link::SPELLING`].
    let mut spellings: Vec<(&str, &str, &str)> = Vec::new();
    for piece in template.split(link::PIECE_SEPARATOR) {
        // Unreachable from source, and not through a diagnostic refusing an
        // argument: `template` is never a program's value. It is
        // `nvs_types::UrlPiece::prepared`'s output, carried as the `ConstStr`
        // argument `nvs_ir::lower` writes, and that writer pushes a tag byte
        // before every piece's text — so a piece is at least one byte, and the
        // empty template a path with no segments would prepare is `E0750` at
        // the declaration, which refuses a `path:` not beginning with `/`.
        let (tag, key) = piece.as_bytes().split_first().ok_or_else(|| {
            Fault::fatal("a prepared route link's piece is a tag byte and its text")
        })?;
        // The same writer, and the same reason it is unreachable from source:
        // `prepared` builds a Rust `String` out of `rule:routing/path-grammar`'s
        // capture names and
        // fixed segments, so the bytes it hands over are UTF-8 by
        // construction rather than by a check anything here could fail.
        let key = std::str::from_utf8(key)
            .map_err(|_| Fault::fatal("a prepared route link is built out of `str`"))?;
        if *tag == link::LITERAL {
            grow(&mut out, key.len(), &label)?;
            out.push_str(key);
            continue;
        }
        if *tag == link::SPELLING {
            spellings.push(spelling_row(key)?);
            continue;
        }
        captures.push(key);
        let Some(value) = params.get(key.as_bytes()) else {
            if *tag == link::OPTIONAL {
                continue;
            }
            return Err(Fault::thrown(format!(
                "Core\\Router::{member}(): `$params` holds no `{key}`, which this route's path \
                 captures"
            )));
        };
        let text = spelled(&spellings, key, segment_text(ctx, &value, member, key)?);
        if verbatim_segment(value, &text) {
            grow(&mut out, text.len().saturating_add(1), &label)?;
            out.push('/');
            out.push_str(&text);
        } else if *tag == link::REST {
            for segment in text.split('/') {
                push_segment(&mut out, segment, member, key, &label)?;
            }
        } else {
            push_segment(&mut out, &text, member, key, &label)?;
        }
    }
    let query = crate::uri::build(ctx, raw, "Core\\Router", member, &captures)?;
    if !query.is_empty() {
        grow(&mut out, query.len().saturating_add(1), &label)?;
        out.push('?');
        out.push_str(&query);
    }
    Ok(out)
}

/// Writes `/` and `segment`, percent-encoded, behind `out`.
///
/// # Errors
///
/// [`stays_in_its_segment`]'s throw, and [`crate::regex::grow`]'s `FATAL` for a
/// path past the request's memory limit.
fn push_segment(
    out: &mut String,
    segment: &str,
    member: &str,
    key: &str,
    label: &str,
) -> Result<(), Fault> {
    stays_in_its_segment(segment, member, key)?;
    let bytes = segment.as_bytes();
    grow(
        out,
        encoded_len(bytes, Form::Component).saturating_add(1),
        label,
    )?;
    out.push('/');
    push_encoded(out, bytes, Form::Component);
    Ok(())
}

/// Whether `text`, the segment written for `value`, goes into the path as it
/// is: a `Core\Time` value whose ISO text is made only of bytes a segment
/// carries literally.
///
/// The matcher reads a time capture as the segment arrived and never decodes
/// it, so `08:30` must stay `08:30`, where the component encoding writes
/// `08%3A30`. Every byte this admits is an RFC 3986 `pchar` that is not `/`,
/// `?`, `#` or `%`, so the text cannot leave its segment. A `DateTime`'s text
/// has `/` and brackets in its zone, so it is encoded like any value; only a
/// `string` capture can take it.
fn verbatim_segment(value: Value, text: &str) -> bool {
    crate::time::is_route_time(value)
        && !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b':' | b'.' | b'+'))
}

/// Refuses a segment that a URL resolver removes together with the segment in
/// front of it, which is what keeps a capture inside the route it was built for.
///
/// Encoding cannot do this: `.` is unreserved, so `encode` leaves it alone, and
/// a browser reads `%2e` as `.` when it resolves dot segments. So no spelling of
/// `..` stays in its segment, and a rest capture of `../admin` makes
/// `/docs/../admin` — a link to `/admin`. A value of `.` or `..`, or a rest
/// capture with one between its `/`s, throws instead.
fn stays_in_its_segment(segment: &str, member: &str, key: &str) -> Result<(), Fault> {
    if segment == "." || segment == ".." {
        return Err(Fault::thrown(format!(
            "Core\\Router::{member}(): `{key}` has the segment `{segment}`. A browser resolves it \
             against the path in front of it, so the link would leave its route"
        )));
    }
    Ok(())
}

/// The mount the request came through, which goes in front of
/// [`substitute`]'s answer — `rule:routing/link-carries-the-mount-prefix`'s
/// prefix of the path every member here writes.
///
/// **One function for the three of them**, because a link, a signed link and an
/// absolute link are one path with different things attached, and a prefix
/// joined at two of the three sites is how they would come to disagree about
/// where the module is mounted.
///
/// The prefix is the door's, read off the carrier
/// (`rule:routing/a-request-reads-its-mount`) rather than derived from the
/// request target, and it is `""` twice over: for a request whose mount
/// stripped nothing, and for a program run off the command line, which is
/// mounted nowhere and carries no request at all. Those are one answer here
/// for `Inbound::mount_prefix`'s own reason, so neither has a branch.
fn mount_prefix(ctx: &nvs_runtime::Ctx) -> &str {
    ctx.inbound().map_or("", |inbound| inbound.mount_prefix())
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::url` over a name the compiler resolved — see [`link`].
    ///
    /// The request's [`mount_prefix`] goes in front of the substituted path,
    /// which is why the substitution is its own function rather than this
    /// body.
    fn nvs_core_router_link(ctx, args: [2]) {
        let template = link_template(args, "url")?;
        let path = substitute(ctx, template, &args[1], "url")?;
        produced(&[mount_prefix(ctx), &path])
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::urlAbsolute` over a name the compiler resolved —
    /// [`nvs_core_router_link`] with `rule:routing/an-absolute-link-takes-a-configured-origin`'s configured origin in front.
    ///
    /// The origin is per mount, falling back to `[app] origin`, and is never
    /// derived from `Host` or `X-Forwarded-Host` — so this member reads what
    /// was resolved *before* the request ran, out of
    /// [`Ctx::origin`](nvs_runtime::Ctx::origin), and never a value the
    /// request could have influenced. A unit that resolves none throws here
    /// rather than answering with an empty authority in it, which is `rule:http-server/a-mount-table-expands-at-boot`
    /// 's rule at the one place a CLI run can enforce it:
    /// `rule:routing/an-origin-is-per-mount-and-checked-at-boot` puts the
    /// *boot* error at mount expansion, and there is no mount off the command
    /// line to expand.
    fn nvs_core_router_link_absolute(ctx, args: [2]) {
        let template = link_template(args, "urlAbsolute")?;
        let path = substitute(ctx, template, &args[1], "urlAbsolute")?;
        with_origin(ctx, mount_prefix(ctx), &path)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::url` to a route of another module — see
    /// [`link::MODULE_SYMBOL`]. The mount the request came through gave the
    /// context a table, and the handler's row in it is the prefix, and the
    /// origin where the target is on another host. The call throws and names
    /// the handler where no mount serves it.
    fn nvs_core_router_link_module(ctx, args: [3]) {
        let template = link_template(args, "url")?;
        let handler = args[1].as_text().unwrap_or_default();
        if ctx.module_link(handler).is_none() {
            return Err(no_mount_serves(&args[1], "url"));
        }
        let path = substitute(ctx, template, &args[2], "url")?;
        let Some(found) = ctx.module_link(handler) else {
            return Err(no_mount_serves(&args[1], "url"));
        };
        let origin = found.elsewhere.as_deref().map_or("", |at| at.trim_end_matches('/'));
        produced(&[origin, joined(&found.prefix), &path])
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::urlAbsolute` to a route of another module: what
    /// [`nvs_core_router_link_module`] builds, always with an origin in
    /// front. That is the target row's origin on another host, and the origin
    /// of the row the request came through otherwise.
    fn nvs_core_router_link_module_absolute(ctx, args: [3]) {
        let template = link_template(args, "urlAbsolute")?;
        let handler = args[1].as_text().unwrap_or_default();
        if ctx.module_link(handler).is_none() {
            return Err(no_mount_serves(&args[1], "urlAbsolute"));
        }
        let path = substitute(ctx, template, &args[2], "urlAbsolute")?;
        let Some(found) = ctx.module_link(handler) else {
            return Err(no_mount_serves(&args[1], "urlAbsolute"));
        };
        let prefix = joined(&found.prefix);
        match found.origin.as_deref() {
            Some(origin) => produced(&[origin.trim_end_matches('/'), prefix, &path]),
            None => with_origin(ctx, prefix, &path),
        }
    }
}

/// A mount prefix as a link puts it in front of a route's path: `/` is the
/// root and adds nothing, so a route at `/a` under it is `/a` and not `//a`.
fn joined(prefix: &str) -> &str {
    if prefix == "/" { "" } else { prefix }
}

/// The error a link to another module throws when no mount serves its
/// handler.
fn no_mount_serves(handler: &Value, member: &str) -> Fault {
    let handler = handler.as_text().unwrap_or_default();
    Fault::thrown(format!(
        "Core\\Router::{member}(): no mount serves `{handler}`. A link to another module needs \
         a `[[server.mount]]` in `nvs.toml` that serves the module of this route"
    ))
}

/// `prefix` and `path` with the unit's configured origin in front — the half
/// of `urlAbsolute` that the resolved and the unfolded member share.
fn with_origin(ctx: &nvs_runtime::Ctx, prefix: &str, path: &str) -> HelperResult {
    let Some(origin) = ctx.origin() else {
        return Err(Fault::thrown(format!(
            "Core\\Router::urlAbsolute(): no origin is configured for this unit, so `{prefix}{path}` \
             has no absolute form. The origin is never taken from a request header, so give \
             `nvs.toml` an `[[app]] origin`",
            path = nvs_runtime::quoted(path)
        )));
    };
    produced(&[origin, prefix, path])
}

/// `Core\Router::urlSigned`, spelled the way [`crate::keyring`]'s refusals
/// name it.
const URL_SIGNED: &str = r"Core\Router::urlSigned";

/// What [`nvs_core_router_link_signed`] takes a signature over: the route's
/// declared path pattern, such as `/unsubscribe/{reader}`, and every entry of
/// `$params` as the text it contributes to the URL.
///
/// **The pattern and never the assembled path.** One compiled table serves at
/// `/ModuleA`, at `/ModuleB` or at `/`
/// (`rule:http-server/a-mount-table-expands-at-boot`), so a signature over the
/// assembled path stops verifying the moment a mount moves, and one over the
/// mount-relative pattern does not — which is the whole reason this pair
/// exists rather than a caller parsing `url`'s answer and signing that
/// (`rule:core-classes/router-signed-url`). A renamed method keeps its links
/// valid too, and a changed path breaks them, as it breaks the URL anyway.
///
/// **The parameters are their text**, one step short of the encoding
/// [`substitute`] then applies, and that is what makes the payload
/// *derivable*: the verifying half holds a match whose captures were decoded
/// and converted on the way in, so the two sides can agree on `42` where they
/// could not agree on whether it arrived as an `int` or as a `string`. A
/// nested array stays an array, so the bracket convention a query parameter
/// carries survives into the signed bytes rather than being flattened into
/// text whose parse would be a second grammar. An enum case is its backing
/// value's text on both sides under either spelling, for that same reason — the
/// verifying half holds a match whose capture was converted to that value, and
/// the segment spelling [`substitute`] writes is a property of the link rather
/// than of the route's identity.
fn signed_payload(
    ctx: &mut nvs_runtime::Ctx,
    pattern: &str,
    params: &Value,
    member: &str,
) -> Result<Value, Fault> {
    let mut payload = NvsArray::new();
    payload.set(NvsStr::new(b"route"), Value::text(pattern));
    payload.set(
        NvsStr::new(b"params"),
        Value::array(written_form(ctx, params, member)?),
    );
    Ok(Value::array(payload))
}

/// One level of [`signed_payload`]'s `$params`: every live entry under its own
/// key, scalars as [`segment_text`]'s text and arrays as arrays.
///
/// # Errors
///
/// [`segment_text`]'s throw for a value with no text form — the same refusal
/// [`substitute`] makes over the same value, so a `$params` this refuses is
/// one `url` would have refused too. The fatal of
/// [`nvs_runtime::Ctx::native_stack_step`], for a `$params` nested deep enough
/// to reach the stack's floor: nothing caps the depth, so each level asks first.
///
/// The FATAL of the deadline and of the memory limit, which each entry reads. One
/// array may be in `$params` many times, so the entries of the walk are not
/// bounded by the memory of `$params`.
fn written_form(
    ctx: &mut nvs_runtime::Ctx,
    params: &Value,
    member: &str,
) -> Result<NvsArray, Fault> {
    ctx.native_stack_step()?;
    // Unreachable from source: the row declares `array<mixed>`, so `E0401`
    // refuses anything else before this body runs.
    let raw = params.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Router::{member} expected {:?} for `$params`, got tag {}",
            Tag::Array,
            params.tag_byte()
        ))
    })?;
    let array = crate::arr::borrowed(raw);
    let mut out = NvsArray::new();
    let mut slot = 0;
    while let Some(live) = array.next_slot(slot) {
        nvs_runtime::poll_deadline(ctx, URL_SIGNED)?;
        slot = live + 1;
        let key = array.key_at(live).expect("a live slot has a key");
        let value = array.value_at(live).expect("a live slot has a value");
        let written = if value.array_ptr().is_some() {
            Value::array(written_form(ctx, &value, member)?)
        } else {
            let label = std::str::from_utf8(key.as_bytes()).unwrap_or("<not text>");
            Value::text(&segment_text(ctx, &value, member, label)?)
        };
        out.set(key, written);
        if let Some(breach) = ctx.memory_breach() {
            return Err(breach);
        }
    }
    Ok(out)
}

/// Whether `$params` writes the reserved parameter itself.
///
/// The top level alone, because that is where the reservation lives: a key's
/// base name is what [`crate::uri::build`] writes the query pair under, so
/// `_sig` holding an array is `_sig[0]=…` and is the same collision. A
/// literal `$params` never reaches this — `nvs_types::links` refuses a key
/// that names neither a capture nor a declared `#[Query]` parameter while
/// compiling — so this answers for the computed one.
fn carries_reserved(params: &Value) -> bool {
    params
        .array_ptr()
        .is_some_and(|raw| crate::arr::borrowed(raw).has_key(SIG_NAME.as_bytes()))
}

/// Releases the one reference [`signed_payload`] or [`derived_payload`] built,
/// which is handed to nobody: [`crate::signature::mint`] and
/// [`crate::signature::confirm`] both borrow the payload they are given.
fn discard(payload: Value) {
    #[expect(
        unsafe_code,
        reason = "the two payload builders each hand over exactly the reference passed here"
    )]
    drop(unsafe { OwnedValue::from_raw(payload) });
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::urlSigned` over a name the compiler resolved — see
    /// [`link`], and [`nvs_core_router_link`] for the half of the answer that
    /// is an ordinary link.
    ///
    /// **The signature is taken before the path is built**, over
    /// [`signed_payload`]'s document rather than over [`substitute`]'s answer,
    /// which is `rule:core-api/signing-is-over-a-payload` at the door where
    /// ignoring it is most tempting: the assembled text is right there, and
    /// signing it is what makes a link stop verifying when the module moves.
    ///
    /// The token goes on the end as [`SIG_NAME`], the same parameter
    /// `$uri->sign` writes, and needs no escaping —
    /// [`crate::signature::mint`] answers unpadded URL-safe base64. A
    /// `$params` that writes that parameter itself is refused rather than
    /// overwritten: the two would be one query with two answers in it, and
    /// picking one is picking which an attacker gets to try.
    ///
    /// **Cost:** one document the size of the name and the parameters, one
    /// HMAC, and the substitution `url` already pays. All of it inside the
    /// call (`rule:programs/memory-priority`), and a program that signs no
    /// link pays none of it. What it spends on the *link* is the token, which
    /// carries the signed document as well as the tag — about
    /// `4/3 × (name + params + 40)` characters — buying one wire format for
    /// all three doors rather than a second, shorter one here.
    fn nvs_core_router_link_signed(ctx, args: [5]) {
        let template = link_template(args, "urlSigned")?;
        // Unreachable from source: `nvs_types::links` records this argument as
        // the resolved route's path pattern, and `nvs-ir` emits it as a
        // `ConstStr`.
        let pattern = args[1].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Router::urlSigned expected {:?} for its route's path pattern, got tag {}",
                Tag::Str,
                args[1].tag_byte()
            ))
        })?;
        signed_link(ctx, template, pattern, args, 2)
    }
}

/// The signed link both `urlSigned` members build, over `args[params]` and the
/// `{keys, until}` fields in the two arguments after it.
fn signed_link(
    ctx: &mut nvs_runtime::Ctx,
    template: &str,
    pattern: &str,
    args: &[Value],
    params: usize,
) -> HelperResult {
    const MEMBER: &str = "urlSigned";

    let ring = crate::keyring::borrow(args, params + 1, URL_SIGNED)?;
    let until = crate::signature::until_of(args, params + 2, MEMBER)?;
    if carries_reserved(&args[params]) {
        return Err(Fault::thrown(format!(
            "Core\\Router::{MEMBER}(): `$params` holds `{SIG_NAME}`, which is the parameter \
                 this member writes the signature into. A signed link carries exactly one of \
                 them, so the key is refused here rather than overwritten"
        )));
    }

    let payload = signed_payload(ctx, pattern, &args[params], MEMBER)?;
    // `mint` borrows the payload, so this frame still owns the one
    // reference `signed_payload` built — and owns it on the refusing path
    // too, which is why the `?` is below the release rather than on the
    // call.
    let minted =
        crate::signature::mint(Domain::Route, until, &payload, &ring, URL_SIGNED, "$params");
    discard(payload);
    let token = minted?;

    // The prefix joins here as it does in [`nvs_core_router_link`], and the
    // payload never sees it: what is signed is the route's name and its
    // `$params`, so a link minted under one mount verifies under another
    // ([`signed_payload`]).
    let path = substitute(ctx, template, &args[params], MEMBER)?;
    let prefix = mount_prefix(ctx);
    let joint = if prefix.contains('?') || path.contains('?') {
        "&"
    } else {
        "?"
    };
    produced(&[prefix, &path, joint, SIG_NAME, "=", &token])
}

/// `Core\Router::signedRoute`, spelled the way [`crate::keyring`]'s refusals
/// name it.
const SIGNED_ROUTE: &str = r"Core\Router::signedRoute";

/// The one sentence every refused verification produces before the lifetime has
/// been looked at — [`crate::signature`]'s own `refused`, read at this door.
///
/// One function for the same reason that one has: the refusals are told apart
/// only by which of them a caller can *write*, so a second wording at a second
/// site is how "the token is forged" and "the request matched nothing" would
/// come to be distinguishable here and nowhere else
/// (`rule:core-api/one-refusal-except-expiry`).
fn unverified() -> Fault {
    Fault::thrown(format!(
        "Core\\Router::signedRoute(): this request carries no signature `$keys` made for the \
         route it matched. Every way of not carrying one — no `{SIG_NAME}` parameter and two of \
         them, an altered token, one minted at another door or under a key that has been \
         retired, a parameter added, removed or edited, and a request that matched no named \
         route at all — is this one sentence, so a forgery says nothing about which half of it \
         failed."
    ))
}

/// One capture as the text that was signed for it — [`capture_value`]'s arms,
/// read as text rather than as the value a handler receives.
///
/// **It reaches no program code**, which [`capture_value`]'s `Parses` arm does.
/// The payload has to be derivable *before* the tag has been checked, so a
/// class's own `parse` running on the way to a refusal would be a side effect a
/// forger could ask for — and a distinguishable one, since what came back would
/// be the implementor's sentence rather than [`unverified`]'s. A class-typed
/// capture is therefore its segment, which is exactly what a text one is: the
/// text `Core\Router::urlSigned` signed, one step short of the encoding
/// [`substitute`] then applied to write it into the path.
///
/// The converted arms answer [`nvs_runtime::value_to_string`]'s own
/// rendering of the value the matcher built — `Display` for a `decimal`, the
/// canonical hyphenated form for a `Core\Uuid`, the `toIso` text for a time
/// value — because that is what
/// [`segment_text`] wrote for the same parameter on the minting side. Two
/// spellings of one typed value are one signed thing, which is `rule:core-classes/router-signed-url`'s
/// "the name and its parameters" taken at its word: `/shop/007` and `/shop/7`
/// are the same route with the same `int`, and a signature over the identity
/// says so.
///
/// # Errors
///
/// [`crate::uri::decode_capture`]'s throw, for a segment whose escapes decode
/// to octets that are not UTF-8 — the same one [`capture_value`] raises over
/// the same segment, so a request this refuses is one `Core\Request::route()`
/// would have refused too.
fn capture_text(name: &str, capture: &nvs_runtime::routes::Param) -> Result<String, Fault> {
    use nvs_runtime::routes::Param;

    Ok(match capture {
        Param::Text(text) | Param::Parses { text, .. } => {
            crate::uri::decode_capture(text, name)?.into_owned()
        }
        Param::Int(number) => number.to_string(),
        Param::Uint(number) => number.to_string(),
        Param::Decimal(value) => value.to_string(),
        Param::Bool(value) => if *value { "1" } else { "0" }.to_owned(),
        // Each time value's `toIso` text, which a link writes for it.
        Param::Date(date) => nvs_runtime::iso::date_text(*date),
        Param::TimeOfDay(time) => nvs_runtime::iso::clock_text(*time),
        Param::Instant(at) => crate::time::iso_text(*at),
        Param::DateTime(at) => crate::time::zoned_iso_text(at),
        Param::Uuid(octets) => {
            let mut buffer = crate::uuid::TEXT;
            crate::uuid::canonical(*octets, &mut buffer).to_owned()
        }
    })
}

/// [`signed_payload`]'s document for the link this request arrived on, rebuilt
/// out of what the door already recorded.
///
/// **Nothing is re-parsed.** The captures are the match's own, taken once
/// before any application code ran (`rule:routing/matched-once-before-the-handler`),
/// and the query is the request's own text with the reserved parameter already
/// lifted out of it — so the two halves of `$params` come back from the two
/// places `urlSigned` wrote them to, and the URL is never read a second time to
/// find out what it says.
///
/// **The query is parsed first and a capture may not collide with it.** The
/// minting side writes the query out of what the path did *not* consume
/// ([`crate::uri::build`] takes the consumed keys and omits them), so a request
/// carrying a query pair under a capture's name is one no signed link could
/// have been minted as. Refusing it is what makes the signature cover the whole
/// of what arrived: every other added pair changes the payload and fails on the
/// comparison, and this is the one that would otherwise have been overwritten
/// by the capture and never noticed.
///
/// # Errors
///
/// [`unverified`] for that collision, [`capture_text`]'s decode, and
/// [`crate::uri::parse_query`]'s throw for a parameter name or value whose
/// escapes decode to octets that are not UTF-8. The partly built array is
/// released by its own `Drop` on the way out.
fn derived_payload(
    pattern: &str,
    matched: &nvs_runtime::routes::Match,
    query: &str,
    member: &str,
) -> Result<Value, Fault> {
    let mut params =
        crate::uri::parse_query(query, "Core\\Router", member, crate::uri::Values::Text)?;
    for (bound, capture) in matched.params() {
        if params.has_key(bound.as_bytes()) {
            return Err(unverified());
        }
        let text = capture_text(bound, capture)?;
        params.set(NvsStr::new(bound.as_bytes()), Value::text(&text));
    }

    let mut payload = NvsArray::new();
    payload.set(NvsStr::new(b"route"), Value::text(pattern));
    payload.set(NvsStr::new(b"params"), Value::array(params));
    Ok(Value::array(payload))
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::signedRoute(array<secret bytes> $keys): Core\Router\Match`
    /// — the read half of [`nvs_core_router_link_signed`], and the member
    /// `rule:core-classes/router-signed-url` names as verifying "against the
    /// match the server already made".
    ///
    /// **It takes no URL**, and that is the property rather than a
    /// convenience. A member handed a path would have to match it, and a
    /// second match is a second answer about which route this is
    /// (`rule:routing/matched-once-before-the-handler`); a member handed a
    /// route name would let the caller nominate which signature to check. What
    /// is verified here is the request itself, so there is nothing for a caller
    /// to get wrong except the ring.
    ///
    /// The order is load-bearing, exactly as `$uri->verifySignature`'s is. The
    /// payload is derived without reaching a program's own `parse`
    /// ([`capture_text`]); [`crate::signature::confirm`] checks the tag, the
    /// door and *this* payload before any of it is trusted — a token that
    /// authenticates over some other route is the whole of the attack; and the
    /// expiry is judged last, which is what makes it safe to give it a sentence
    /// of its own (`rule:core-api/one-refusal-except-expiry`). The match is
    /// built after all of that, because building it is what runs a class-typed
    /// capture's `parse`, and no forged link should be able to reach it.
    ///
    /// **Cost:** one parse of the request's own query string, one document the
    /// size of the route's name and its parameters, and one HMAC per key tried
    /// until one authenticates. All of it inside the call
    /// (`rule:programs/memory-priority`), and a program that verifies nothing
    /// pays none of it — this member is called by hand, wherever the
    /// application keeps its refusal, because nothing verifies a signature for
    /// you.
    fn nvs_core_router_signed_route(ctx, args: [1]) {
        const MEMBER: &str = "signedRoute";

        let ring = crate::keyring::borrow(args, 0, SIGNED_ROUTE)?;
        // Taken off the carrier before anything else needs the context, for
        // `Core\Request::route()`'s own reason: the answer is `match_value`'s,
        // which reaches this program's classes for a capture typed as one, and
        // the borrow the carrier is read through cannot be alive while it does.
        let inbound = crate::request::served(ctx, SIGNED_ROUTE)?;
        let matched = inbound.route().cloned();
        let query = inbound.query().to_owned();

        // A request that matched nothing could not be a link `urlSigned`
        // minted, and is the same refusal as a bad token.
        let Some(matched) = matched else {
            return Err(unverified());
        };
        let pattern = matched.route().path().to_owned();

        let (token, rest) = crate::uri::without_signature(&query, SIGNED_ROUTE)?;
        // Neither none nor two, for `$uri->verifySignature`'s reason: checking
        // one of two is letting an attacker pick which one gets tried.
        let Some(token) = token else {
            return Err(unverified());
        };

        let payload = derived_payload(&pattern, &matched, &rest, MEMBER)?;
        // `confirm` borrows the payload, so this frame still owns the one
        // reference `derived_payload` built — and owns it on the refusing path
        // too, which is why the `?` is below the release rather than on the
        // call.
        let confirmed = crate::signature::confirm(
            token,
            Domain::Route,
            &payload,
            &ring,
            SIGNED_ROUTE,
            "$params",
        );
        discard(payload);
        let Confirmed::Signed(until) = confirmed? else {
            return Err(unverified());
        };
        crate::signature::judge(ctx, until, SIGNED_ROUTE)?;

        match_value(ctx, &matched)
    }
}

/// Argument 0 of a link helper — the prepared template `nvs-ir` emitted.
fn link_template<'a>(args: &'a [Value], member: &str) -> Result<&'a str, Fault> {
    args[0].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Router::{member} expected {:?} for its prepared path, got tag {}",
            Tag::Str,
            args[0].tag_byte()
        ))
    })
}

/// A freshly built `string` result: `pieces` end to end, in one allocation that
/// asks the memory limit. A refused one is an empty string, and the request
/// ends as the member returns.
fn produced(pieces: &[&str]) -> HelperResult {
    let bytes = pieces
        .iter()
        .map(|piece| piece.as_bytes())
        .collect::<Vec<_>>();
    #[expect(
        clippy::disallowed_methods,
        reason = "every piece is a `str`, so the pieces end to end are UTF-8"
    )]
    Ok(Value::str(NvsStr::from_pieces(&bytes)))
}

/// The throw the three unfolded members give for a callable that names no
/// route: a method with no `#[Route]`, or a callable that is not a method
/// reference at all. A reference written in the call never arrives here: it
/// is either a prepared path in [`link`]'s symbols or a compile error.
///
/// A throw rather than an abort, and that is the difference from
/// [`crate::program`]: `Core\Program::classes<T>()` is answered in `nvs check`,
/// so reaching its helper is a compiler bug. These are ordinary runtime members,
/// so the throw is a real answer a program can catch
/// (`rule:routing/link-target-and-params-are-checked`).
fn no_such_route(member: &str) -> Fault {
    // `Match::is` shares the lookup, and its own class is the one to quote.
    let owner = if member == "is" { MATCH_NAME } else { NAME };
    Fault::thrown(format!(
        "{owner}::{member}(): this callable is not a method with a `#[Route]`, so it has \
         no route. Pass a method reference to a method that has a `#[Route]`, such as `Shop::show`"
    ))
}

/// The route a method reference passed as a value links to: the first row
/// whose handler is the `Class::method` the reference's class records
/// ([`nvs_runtime::callable_target`]). Every row of one method has the same
/// path, so the first is the answer.
///
/// **Cost:** one scan of the unit's rows per call, comparing the handler
/// text. Only a reference passed as a value pays it: a written one is
/// resolved while compiling.
fn value_route(
    ctx: &nvs_runtime::Ctx,
    route: Value,
    member: &str,
) -> Result<std::sync::Arc<nvs_runtime::routes::Route>, Fault> {
    let target = nvs_runtime::callable_target(route)?;
    target
        .and_then(|target| {
            ctx.routes()?
                .rows()
                .iter()
                .find(|row| row.handler() == target)
                .cloned()
        })
        .ok_or_else(|| no_such_route(member))
}

/// `row`'s path as the prepared template [`substitute`] reads — what
/// `nvs_types::UrlPiece::prepared` writes for a written reference, built here
/// from the row the runtime already parsed.
///
/// A name-spelled enum capture's spelling rows come first, as that writer puts
/// them. A case whose segment is its backing value needs no row.
fn value_template(row: &nvs_runtime::routes::Route) -> String {
    use nvs_runtime::routes::{CaptureConv, LinkPiece};

    fn push(out: &mut String, tag: u8, text: &str) {
        if !out.is_empty() {
            out.push(link::PIECE_SEPARATOR);
        }
        out.push(char::from(tag));
        out.push_str(text);
    }

    let mut out = String::new();
    for capture in row.captures() {
        let CaptureConv::Enum { cases, .. } = &capture.conv else {
            continue;
        };
        for (segment, value) in cases {
            let value = case_text(value);
            if *segment != value {
                let row = format!(
                    "{}{sep}{value}{sep}{segment}",
                    capture.name,
                    sep = link::FIELD_SEPARATOR
                );
                push(&mut out, link::SPELLING, &row);
            }
        }
    }
    for piece in row.link_pieces() {
        match piece {
            LinkPiece::Fixed(text) => push(&mut out, link::LITERAL, &format!("/{text}")),
            LinkPiece::Required(name) => push(&mut out, link::REQUIRED, name),
            LinkPiece::Optional(name) => push(&mut out, link::OPTIONAL, name),
            LinkPiece::Rest(name) => push(&mut out, link::REST, name),
        }
    }
    out
}

/// An enum case's backing value in decimal — the text a `$params` entry
/// holding the case arrives as.
fn case_text(value: &nvs_runtime::commands::CaseValue) -> String {
    match value {
        nvs_runtime::commands::CaseValue::Int(number) => number.to_string(),
        nvs_runtime::commands::CaseValue::Uint(number) => number.to_string(),
    }
}

/// The two checks `nvs_types::links` makes while compiling for a written
/// reference, made at run time for one passed as a value: every key of
/// `$params` is a capture or a `#[Query]` parameter of `row`, and every
/// capture's value is one its route matches.
///
/// # Errors
///
/// A throw naming the key, for a key the route does not declare and for a
/// value its capture does not match. [`segment_text`]'s throw for a value with
/// no text form.
fn check_value_params(
    ctx: &mut nvs_runtime::Ctx,
    row: &nvs_runtime::routes::Route,
    params: &Value,
    member: &str,
) -> Result<(), Fault> {
    use nvs_runtime::routes::CaptureConv;

    // Unreachable from source: the row declares `array<mixed>`, so `E0401`
    // refuses anything else before this body runs.
    let raw = params.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Router::{member} expected {:?} for `$params`, got tag {}",
            Tag::Array,
            params.tag_byte()
        ))
    })?;
    let array = crate::arr::borrowed(raw);
    let mut slot = 0;
    while let Some(live) = array.next_slot(slot) {
        slot = live + 1;
        let key = array.key_at(live).expect("a live slot has a key");
        let key = String::from_utf8_lossy(key.as_bytes());
        let value = array.value_at(live).expect("a live slot has a value");
        if let Some(capture) = row.captures().iter().find(|c| c.name == key) {
            let text = segment_text(ctx, &value, member, &key)?;
            let matches = match &capture.conv {
                // Each takes any segment, and `convert` would copy the text.
                CaptureConv::Text | CaptureConv::Unconverted | CaptureConv::Parses(_) => true,
                CaptureConv::Enum { cases, .. } => cases
                    .iter()
                    .any(|(segment, case)| *segment == text || case_text(case) == text),
                conv => conv.convert(&text).is_some(),
            };
            if !matches {
                return Err(Fault::thrown(format!(
                    "Core\\Router::{member}(): `{key}` is `{text}`. The route of `{}` does not \
                     match that value, so the link would not work",
                    row.handler(),
                    text = nvs_runtime::quoted(&text)
                )));
            }
        } else if !row.queries().iter().any(|query| query.name == key) {
            return Err(Fault::thrown(format!(
                "Core\\Router::{member}(): `$params` has the key `{key}`. The route of `{}` has \
                 no capture and no `#[Query]` parameter with that name",
                row.handler(),
                key = nvs_runtime::quoted(&key)
            )));
        }
    }
    Ok(())
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::url(callable $route, array<mixed> $params = []): string`
    /// — `rule:routing/link-target-and-params-are-checked`'s launderer for the
    /// URL-path sink.
    ///
    /// This is the *unfolded* member, reached only by a reference passed as a
    /// value. It finds the route by [`value_route`], makes the checks a written
    /// reference gets while compiling ([`check_value_params`]), and builds the
    /// link as [`nvs_core_router_link`], its resolved twin, does.
    fn nvs_core_router_url(ctx, args: [2]) {
        let row = value_route(ctx, args[0], "url")?;
        check_value_params(ctx, &row, &args[1], "url")?;
        let path = substitute(ctx, &value_template(&row), &args[1], "url")?;
        produced(&[mount_prefix(ctx), &path])
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::urlAbsolute(callable $route, array<mixed> $params = []): string`
    /// — [`nvs_core_router_url`] with `rule:routing/an-absolute-link-takes-a-configured-origin`'s
    /// configured origin in front.
    ///
    /// The origin is per mount, falling back to `[app] origin`, and is never
    /// derived from `Host` or `X-Forwarded-Host` ([`with_origin`]).
    fn nvs_core_router_url_absolute(ctx, args: [2]) {
        let row = value_route(ctx, args[0], "urlAbsolute")?;
        check_value_params(ctx, &row, &args[1], "urlAbsolute")?;
        let path = substitute(ctx, &value_template(&row), &args[1], "urlAbsolute")?;
        with_origin(ctx, mount_prefix(ctx), &path)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::urlSigned(callable $route, array<mixed> $params, {keys, until}): string`
    /// — [`nvs_core_router_url`]'s lookup and checks, then the signed link
    /// [`nvs_core_router_link_signed`], its resolved twin, builds, over the
    /// row's own path pattern.
    ///
    /// The lookup comes first: checking the ring before it would answer a
    /// question about the key material when the mistake is in the call.
    fn nvs_core_router_url_signed(ctx, args: [4]) {
        let row = value_route(ctx, args[0], "urlSigned")?;
        check_value_params(ctx, &row, &args[1], "urlSigned")?;
        signed_link(ctx, &value_template(&row), row.path(), args, 1)
    }
}

// ---------------------------------------------------------------- `rule:routing/matched-once-before-the-handler`'s match

/// The [`MATCH`] one request carries, built out of the match the door already
/// took — the whole of how [`nvs_runtime::routes`]' row reaches a program.
///
/// `pub(crate)` because the readers are [`crate::request`]'s `route()` and
/// [`nvs_core_router_match`]: `rule:routing/matched-once-before-the-handler`
/// puts the match on the request rather than on
/// the router, and the class both answer with is this module's because
/// `Core\Router\Match` is a `Core\Router` name.
///
/// # Errors
///
/// [`capture_value`]'s throw, whose doc owns the decode this walk performs. The
/// partly built array is released by its own `Drop` on the way out, so a
/// refused capture costs the ones already converted and nothing else.
///
/// A [`Fault::fatal`] for a row whose verb is no case of [`METHOD`], which no
/// compiled table can hold: `#[Route(method: …)]` takes a case of that enum and
/// nothing else, so this is a table built by hand around a verb the roster does
/// not name.
pub(crate) fn match_value(
    ctx: &mut nvs_runtime::Ctx,
    matched: &nvs_runtime::routes::Match,
) -> Result<Value, Fault> {
    let verb = matched.route().verb();
    // Unreachable from source: `#[Route(method: …)]` is typed `Core\Http\Method`,
    // so `E0401` refuses anything that is not a case of it and every row a
    // compiler wrote spells one. The `#[test]` beside `crossed_slot` reaches it
    // through a table built by hand.
    let method = method_case(verb).ok_or_else(|| {
        Fault::fatal(format!(
            "internal error: a matched route declares `{verb}`, which is no `{METHOD_NAME}` case"
        ))
    })?;
    let mut params = NvsArray::new();
    for (name, capture) in matched.params() {
        let value = capture_value(ctx, name, capture)?;
        params.set(NvsStr::new(name.as_bytes()), value);
    }
    Ok(crate::instance::build(
        &MATCH,
        [
            Value::array(params),
            Value::int(method),
            match matched.route().access() {
                Some(access) => Value::text(access),
                None => Value::null(),
            },
            // A row index always fits in an `int`. `-1` names no row, and
            // `attribute<T>()` reads it as `null`.
            Value::int(i64::try_from(matched.index()).unwrap_or(-1)),
        ],
    ))
}

/// Which case of [`METHOD`] a table row's declared verb is, by its ordinal.
///
/// The comparison is ASCII-case-insensitive for the reason
/// [`nvs_runtime::routes::Routes::match_request`]'s is: a row's verb is the
/// case's own name (`Get`) in a table the compiler built, and a table built by
/// hand may spell it as the wire token (`GET`). `None` is a verb this roster
/// does not name, which no compiled table can hold — `#[Route(method: …)]`
/// takes a case of this enum and nothing else.
pub(crate) fn method_case(verb: &str) -> Option<i64> {
    METHOD
        .cases
        .iter()
        .find(|(case, _)| case.eq_ignore_ascii_case(verb))
        .map(|(_, ordinal)| *ordinal)
}

/// The [`METHOD`] case in `value` as the verb a table row spells, or a fatal
/// naming `member`, which is every row that reads a verb out of an argument.
///
/// The inverse of [`method_case`], and its mirror image in what it may assume:
/// a case crosses as its ordinal (`rule:enums/closed-integer-type`), so what arrives is one of this
/// roster's own integers and the lookup cannot miss for anything a program
/// could have written.
///
/// # Errors
///
/// A [`Fault::fatal`], on [`crate::log`]'s `level_of` terms: the row's
/// parameter is a [`CoreTy::Enum`], so `E0401` refuses anything that is not a
/// case of it at the call, and an ordinal outside the roster is a lowering bug
/// rather than something a `catch` could answer.
pub(crate) fn method_verb(value: &Value, member: &str) -> Result<&'static str, Fault> {
    value
        .as_int()
        .and_then(|ordinal| {
            METHOD
                .cases
                .iter()
                .find(|(_, case)| *case == ordinal)
                .map(|(name, _)| *name)
        })
        .ok_or_else(|| {
            // Unreachable from source, on `crate::log`'s `level_of` terms: the
            // row's parameter is a `CoreTy::Enum`, so `E0401` refuses anything
            // that is not a case of it before this body runs, and a case
            // crosses as one of this roster's own ordinals.
            Fault::fatal(format!(
                "{member} expected a `{METHOD_NAME}` case, got tag {} value {:?}",
                value.tag_byte(),
                value.as_int()
            ))
        })
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::match(Core\Http\Method $method, tainted string $path): ?Core\Router\Match`
    /// — `rule:routing/matched-once-before-the-handler`'s second entry, over the table
    /// [`Ctx::routes`](nvs_runtime::Ctx::routes) holds.
    ///
    /// **Nothing here is a request**, and that is the whole difference from
    /// `Core\Request::route()`: the verb and the path are the caller's, the
    /// walk is [`nvs_runtime::routes::Routes::match_request`]'s — the same one
    /// the door takes, so the two cannot answer differently about one path —
    /// and matching still dispatches nothing, which keeps `rule:routing/matching-is-not-dispatching`'s
    /// refusal untouched.
    ///
    /// **A program with no `#[Route]` answers `null`**, not a throw, for
    /// [`nvs_core_router_methods_for`]'s reason: `rule:routing/table-is-opt-in`'s table is opt-in
    /// and "no route claims this path" is exactly true of a program that
    /// declares none.
    ///
    /// **The captures come back decoded**, because [`match_value`] is shared
    /// with the served-request reader and [`capture_value`] owns that rule for
    /// both.
    fn nvs_core_router_match(ctx, args: [2]) {
        let verb = method_verb(&args[0], "Core\\Router::match")?;
        // Unreachable from source for the reason `methodsFor`'s own read
        // states: the row's parameter is `CoreTy::Text(Qual::Neutral)`, so
        // `E0401` refuses anything but a `string` before this body runs.
        let path = args[1].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Router::match expected a `string` path, got tag {}",
                args[1].tag_byte()
            ))
        })?;
        // Bound before the crossing rather than matched inside it: the walk
        // borrows the table the context holds, and [`match_value`] needs the
        // context itself to reach a capture's class, so the answer has to be
        // owned by the time it is handed over.
        let matched = match ctx.routes() {
            Some(table) => {
                // The captures of two rows, which `match_request` may hold at once.
                nvs_runtime::affordable(path.len().checked_mul(2), "Core\\Router::match")?;
                table.match_request(verb, path)
            }
            None => None,
        };
        match matched {
            Some(matched) => match_value(ctx, &matched),
            None => Ok(Value::null()),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::methodsFor(tainted string $path): array<Core\Http\Method>`
    /// — `rule:routing/a-refused-verb-is-not-a-missing-path`'s second answer, over the table
    /// [`Ctx::routes`](nvs_runtime::Ctx::routes) holds.
    ///
    /// **An empty array is the `404` and a non-empty one is the `405`**, whose
    /// `Allow:` the caller writes out of it. That rule also says this is
    /// asked *only after* `Core\Request::route()` answered `null`, so nothing
    /// here is on a served request's path; the walk it performs is
    /// [`nvs_runtime::routes::Routes::methods_for`]'s, which is where the two
    /// answers and their reasoning live.
    ///
    /// **A program with no `#[Route]` answers the empty array**, not a throw:
    /// `rule:routing/table-is-opt-in`'s table is opt-in, and "no route claims this path" is
    /// exactly true of a program that declares none. That is the same reading
    /// [`Ctx::route`](nvs_runtime::Ctx::route) takes of the absent table.
    ///
    /// **Each verb appears once**, because `methods_for` answers verbs rather
    /// than rows. Each is its ordinal under the enum tag
    /// (`rule:enums/representation`), because an array element is a tagged
    /// slot and a callable `Core\Arr` hands it to checks that tag.
    fn nvs_core_router_methods_for(ctx, args: [1]) {
        // Unreachable from source, as every mistyped argument slot is: the
        // row's parameter is `CoreTy::Text(Qual::Neutral)`, so `E0401` refuses
        // anything but a `string` before this body runs. The tag is also the
        // whole UTF-8 guarantee (`rule:types/conversion`), so there is nothing left to
        // check about the path before comparing it against a declared one.
        let path = args[0].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Router::methodsFor expected a `string` path, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        let mut verbs = NvsArray::new();
        if let Some(table) = ctx.routes() {
            // The captures of one row, which `methods_for` fills and drops.
            nvs_runtime::affordable(Some(path.len()), "Core\\Router::methodsFor")?;
            for verb in table.methods_for(path) {
                if let Some(ordinal) = method_case(verb) {
                    verbs.append(Value::enum_int(ordinal));
                }
            }
        }
        Ok(Value::array(verbs))
    }
}

/// One capture as [`CAPTURE`] spells it — the one place
/// [`nvs_runtime::routes::Param`]'s six forms become Novis values.
///
/// The `Core\Uuid` arm allocates an instance, which is why it is this crate's:
/// the octets crossed as bytes precisely so that the class stays where it is
/// declared, and [`crate::uuid::of_octets`] is the seam `rule:core-classes/db-column-types`'s `UUID`
/// column already arrives on.
///
/// # A capture is percent-decoded here, once, and this is that rule's home
///
/// The text arm decodes; nothing before it does, and nothing after it may. The
/// segment travels from the door still as the peer wrote it —
/// [`nvs_runtime::routes::Route::convert`] must see it that way, because it
/// runs *first* and a `{ n: uint }` route reading a decoded `%34` would match `4`
/// — so this crossing is the single point where a capture stops being a piece
/// of a URL and starts being a value. Deciding it here also decides it once for
/// both readers: `Core\Request::route()` on a served request and
/// `Core\Router::match` on a path a program chose share [`match_value`].
///
/// **A capture whose octets are not UTF-8 refuses**, which is
/// [`crate::uri::decode_capture`]'s throw. [`CAPTURE`]'s text arm is a
/// `tainted string` and `rule:types/bytes` guarantees a `string` is valid UTF-8 by
/// construction, so `%ff` in a path segment has no capture to become; answering
/// the undecoded text instead would hand the program a `%20` that every other
/// capture had already lost, and answering `bytes` would widen [`CAPTURE`] to a
/// type the route declaration cannot spell.
///
/// # This is where a capture typed as a class built from text converts
///
/// The decode above is the first half of what that arm needs and the class's
/// own `parse` is the second, so the two run here in that order and nowhere
/// else. [`nvs_runtime::routes::CaptureConv::Parses`] is the home of why the
/// matcher may not make the call: it runs at the door with no program
/// installed, ahead of everything that rate-limits a request. By the time this
/// runs the route has already matched, so a segment the class refuses is not a
/// failed match — it is [`parsed`]'s throw over a route that claimed the path,
/// which is `rule:security/route-capture-is-laundered-by-its-type`'s
/// class-typed exception and the `400` a handler answers it with.
///
/// # Errors
///
/// That throw, from the text arm and from the class-typed one, which decodes
/// the same way: no other conversion the matcher performs has an encoded
/// spelling to decode — a digit, a `-` and a hex digit are all unreserved
/// bytes. Plus whatever the class itself threw, unchanged, per [`parsed`].
fn capture_value(
    ctx: &mut nvs_runtime::Ctx,
    name: &str,
    capture: &nvs_runtime::routes::Param,
) -> Result<Value, Fault> {
    Ok(match capture {
        nvs_runtime::routes::Param::Text(text) => {
            Value::text(&crate::uri::decode_capture(text, name)?)
        }
        nvs_runtime::routes::Param::Int(number) => Value::int(*number),
        nvs_runtime::routes::Param::Uint(number) => Value::uint(*number),
        nvs_runtime::routes::Param::Decimal(value) => Value::decimal(*value),
        nvs_runtime::routes::Param::Uuid(octets) => crate::uuid::of_octets(*octets),
        nvs_runtime::routes::Param::Bool(value) => Value::bool(*value),
        nvs_runtime::routes::Param::Date(date) => crate::time::date_built(*date),
        nvs_runtime::routes::Param::TimeOfDay(time) => crate::time::clock_built(*time),
        nvs_runtime::routes::Param::Instant(at) => crate::time::instant_built(*at),
        nvs_runtime::routes::Param::DateTime(at) => crate::time::datetime_built(at),
        nvs_runtime::routes::Param::Parses { class, text } => {
            let text = Value::text(&crate::uri::decode_capture(text, name)?);
            parsed(ctx, class, text)?
        }
    })
}

/// What `class`'s own `parse` made of one decoded segment — the binding site
/// [`nvs_runtime::routes::CaptureConv::Parses`] defers to.
///
/// `crate::command`'s `parse_each` is the same reach one table along, and the
/// two answer a refusal differently on purpose: a command line is a person
/// typing, so a word the class refused becomes the sentence a usage page leads
/// with, while a request has already matched a route by the time this runs and
/// the throw is what a handler answers `400` with. The throw is the class's
/// own and travels unchanged, so what a program catches is the sentence the
/// implementor wrote.
///
/// # Errors
///
/// The class's own throw, and a [`Fault::fatal`] for a class this program's
/// table does not hold — unreachable from source, since a capture at a class
/// that does not implement `Parses` is refused at the signature, and one that
/// does owes `parse` to `nvs_types::conformance` before a route row naming it
/// is ever built.
fn parsed(ctx: &mut nvs_runtime::Ctx, class: &str, text: Value) -> Result<Value, Fault> {
    #[expect(
        unsafe_code,
        reason = "this frame owns the one reference `text` holds, and `call_static` \
                  retains its own for the callee to release"
    )]
    let text = unsafe { OwnedValue::from_raw(text) };
    let outcome = match crate::registry::core_parse(class, text.get()) {
        Some(parsed) => parsed.map(Some),
        None => {
            #[expect(
                unsafe_code,
                reason = "`text` is a live string, and the class implements `Parses`, \
                          whose `parse` takes one string"
            )]
            let parsed =
                unsafe { nvs_runtime::call_static(ctx, &format!("{class}::parse"), &[text.get()]) };
            parsed
        }
    };
    drop(text);
    match outcome {
        Ok(Some(value)) => Ok(value),
        // Unreachable from source, on `crate::command`'s `parse_each` terms
        // exactly: `E0746` refuses a capture at a class that does not implement
        // `Parses`, and one that does owes `parse` to `nvs_types::conformance`
        // before a route row naming it is ever built. A miss here is a class
        // table that does not match the route table built beside it, which no
        // program can write its way into.
        Ok(None) => Err(Fault::fatal(format!(
            "internal error: `{class}::parse` is not in this program's class table"
        ))),
        Err(fault) => Err(fault),
    }
}

/// Slot `index` of a [`MATCH`] receiver, retained for the caller — the shape
/// [`crate::request`]'s `part_slot` already has, for the same reason: a slot
/// read is a borrow, and Novis code handed the value needs a reference.
fn match_slot(args: &[Value], index: usize, member: &str) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &MATCH, member)?;
    let held = crate::instance::slot(receiver, index);
    #[expect(
        unsafe_code,
        reason = "the caller of the member keeps a reference to the receiver for the whole \
                  call, and the receiver's slot has the value. Nothing runs between the \
                  read and this retain, so the value is live"
    )]
    let held = unsafe { OwnedValue::retained(held) };
    Ok(held.into_raw())
}

/// The `Class::method` label of the row a [`MATCH`] receiver matched, or
/// `None` for a row index the unit's table does not hold, which only a table
/// built by hand reaches. The label is borrowed from the unit's table, so a
/// call to `is` allocates nothing.
fn matched_handler(ctx: &nvs_runtime::Ctx, receiver: Value) -> Result<Option<&str>, Fault> {
    let receiver = crate::instance::receiver(receiver, &MATCH, "is")?;
    let row = crate::instance::slot(receiver, MATCH_ROW).as_int();
    Ok(ctx
        .routes()
        .zip(row.and_then(|row| usize::try_from(row).ok()))
        .and_then(|(routes, row)| routes.rows().get(row))
        .map(|route| route.handler()))
}

nvs_runtime::nvs_helper! {
    /// `Core\Router\Match::is(callable $route): bool` over a method reference
    /// passed as a value — `rule:routing/matched-once-before-the-handler`'s
    /// identity, read by the method a route is declared on.
    ///
    /// A written reference never reaches this body: `nvs_types::links` folds it
    /// to its label and calls [`nvs_core_router_match_is_route`]. A value whose
    /// method has no route throws [`no_such_route`], as a link does.
    ///
    /// **Cost:** one scan of the unit's rows, as [`value_route`]'s.
    fn nvs_core_router_match_is(ctx, args: [2]) {
        let wanted = value_route(ctx, args[1], "is")?;
        let matched = matched_handler(ctx, args[0])?;
        Ok(Value::bool(matched == Some(wanted.handler())))
    }
}

nvs_runtime::nvs_helper! {
    /// [`link::IS_SYMBOL`]: `Core\Router\Match::is` over a written method
    /// reference, which the compiler checked has a route and folded to the
    /// `Class::method` label in argument 1. One string comparison.
    fn nvs_core_router_match_is_route(ctx, args: [2]) {
        // Unreachable from source: `nvs-ir` emits this argument as a
        // `ConstStr`.
        let wanted = args[1].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Router\\Match::is expected {:?} for its method's label, got tag {}",
                Tag::Str,
                args[1].tag_byte()
            ))
        })?;
        let matched = matched_handler(ctx, args[0])?;
        Ok(Value::bool(matched == Some(wanted)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router\Match::parameters(): array<tainted string|int|uint|decimal|bool|Core\Uuid|Date|TimeOfDay|Instant|DateTime|Parses>`,
    /// the four time classes being `Core\Time`'s,
    /// — every capture the path filled, keyed by the parameter it binds, and
    /// inside `Core\Router::dispatch` every bound `#[Query]` value too.
    ///
    /// The array is built once by [`match_value`], [`bind_queries`] adds the
    /// query values before `allows`, and it is read back here, so the two
    /// members return the same values. A match `Core\Request::route()` or
    /// `Core\Router::match` builds has no query value.
    fn nvs_core_router_match_parameters(_ctx, args: [1]) {
        match_slot(args, MATCH_PARAMS, "parameters")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router\Match::method(): Core\Http\Method` — the verb the matched
    /// row declares, as the case [`method_case`] read it as when the match
    /// crossed.
    fn nvs_core_router_match_method(_ctx, args: [1]) {
        match_slot(args, MATCH_METHOD, "method")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router\Match::access(): ?string` —
    /// `rule:security/access-is-checked-for-presence-not-meaning`'s decision, as
    /// the resolved name the row carries and nothing interpreted.
    fn nvs_core_router_match_access(_ctx, args: [1]) {
        match_slot(args, MATCH_ACCESS, "access")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router\Match::accessAs<E>(): ?E` — the decision
    /// [`nvs_core_router_match_access`] answers as text, as a case of the enum
    /// the call site wrote (`rule:security/access-is-checked-for-presence-not-meaning`).
    ///
    /// Argument 0 is that enum's name, which
    /// [`crate::registry::WRITTEN_ENUM_MEMBERS`] puts ahead of the receiver.
    /// [`case_named`] owns which decisions answer a case.
    fn nvs_core_router_match_access_as(ctx, args: [2]) {
        // Unreachable from source: the lowering writes slot 0 out of the type
        // argument, and `E0841` refuses one that is not an enum before any of
        // this runs, so the name is a string and the runtime has its cases.
        let written = args[0].as_text().ok_or_else(|| {
            Fault::fatal(
                "internal error: `Core\\Router\\Match::accessAs` was called with no enum name \
                 in argument 0",
            )
        })?;
        let receiver = crate::instance::receiver(args[1], &MATCH, "accessAs")?;
        let held = crate::instance::slot(receiver, MATCH_ACCESS);
        // A decision of another enum, a class constant and a row with no
        // decision answer `null` before the unit's enums are searched, so the
        // search runs only for the enum the call site wrote.
        let Some(case) = case_named(held.as_text(), written) else {
            return Ok(Value::null());
        };
        // Unreachable from source, for the reason above: `E0841` refuses a type
        // argument that is not an enum, and the unit describes every enum it
        // declares or reads, so the name the lowering wrote is always found.
        let desc = ctx.enum_desc(written).ok_or_else(|| {
            Fault::fatal(format!(
                "internal error: `Core\\Router\\Match::accessAs` was written with `{written}`, \
                 and this unit describes no enum of that name"
            ))
        })?;
        Ok(case_value(desc, case))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router\Match::attribute<T>(): ?T` —
    /// `rule:routing/a-match-reads-an-attribute-as-data`'s payload of the
    /// matched route's method.
    ///
    /// Argument 0 is the array the checker folded at the call site, from each
    /// routed method's `Class::method` label to its one payload satisfying `T`,
    /// which [`crate::registry::ROUTE_ATTRIBUTE_MEMBERS`] puts ahead of the
    /// receiver. [`handler_payload`] owns the lookup.
    fn nvs_core_router_match_attribute(ctx, args: [2]) {
        let receiver = crate::instance::receiver(args[1], &MATCH, "attribute")?;
        let row = crate::instance::slot(receiver, MATCH_ROW);
        Ok(handler_payload(ctx.routes(), row.as_int(), args[0]))
    }
}

/// The entry of `payloads` keyed by the handler label of row `row` in
/// `routes`, retained for the caller, or `null`.
///
/// `null` where the method carries no payload of the shape, which is a label
/// the array has no key for, and where the row is not in the table, which only
/// a table built by hand reaches. The label is read here and compared here, so
/// it never becomes a value the program holds
/// (`rule:routing/a-match-is-not-invocable`).
fn handler_payload(
    routes: Option<&nvs_runtime::routes::Routes>,
    row: Option<i64>,
    payloads: Value,
) -> Value {
    let label = routes
        .zip(row.and_then(|row| usize::try_from(row).ok()))
        .and_then(|(routes, row)| routes.rows().get(row))
        .map(|route| route.handler());
    let found = label.and_then(|label| {
        payloads
            .as_array()
            .and_then(|entries| entries.get(label.as_bytes()))
    });
    let Some(found) = found else {
        return Value::null();
    };
    #[expect(
        unsafe_code,
        reason = "the entry is owned by the array in argument 0, which the caller holds \
                  for the length of the call, so the copy handed back to Novis code needs \
                  a reference of its own"
    )]
    let found = unsafe { OwnedValue::retained(found) };
    found.into_raw()
}

/// The case name in the row's decision `access` when the decision is a case of
/// the enum named `written`, or `None`.
///
/// The row carries `Enum::Case`, resolved by the compiler, and `written` is the
/// enum the call site wrote, resolved the same way. So the answer is `None` for
/// a decision of any other enum, for a class constant and for a row with no
/// decision, and a dispatcher reads the `null` that becomes as denied.
fn case_named<'a>(access: Option<&'a str>, written: &str) -> Option<&'a str> {
    let (owner, case) = access?.rsplit_once("::")?;
    (owner == written).then_some(case)
}

/// The value of `desc`'s case named `case`, or `null` when `desc` declares no
/// such case.
///
/// A case is its backing integer under the enum tag at run time
/// (`rule:enums/representation`), so that is what is returned, and nothing is
/// allocated. The tag is what keeps the `?E` a case once it is in a `mixed`.
fn case_value(desc: &nvs_runtime::EnumDesc, case: &str) -> Value {
    // Both narrowings are exact: `nvs_ir::lower` widened an `i64` or a `u64`
    // to `i128`, and `rule:enums/one-backing-type` says which one it was.
    match desc.value_of(case) {
        Some(value) if desc.unsigned() => Value::enum_uint(
            u64::try_from(value).expect("a `uint`-backed case widened from a `u64`"),
        ),
        Some(value) => Value::enum_int(
            i64::try_from(value).expect("an `int`-backed case widened from an `i64`"),
        ),
        None => Value::null(),
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router\Match::parameter(string $name): ?(tainted string|int|uint|decimal|bool|Core\Uuid|Date|TimeOfDay|Instant|DateTime|Parses)`
    /// — [`nvs_core_router_match_parameters`] read at one key, so a query
    /// value inside `dispatch` and `null` for one outside it.
    ///
    /// **`null` for a name the route does not declare**, rather than a throw,
    /// and that is [`MATCH_PARAM_DOC`]'s stated answer rather than
    /// `Core\Regex\Match::group`'s: an optional `{name?}` the request left off
    /// is absent from the array and is the ordinary case
    /// `rule:routing/a-trailing-segment-may-be-absent` exists for, so a
    /// member that threw for an unknown name would have to tell two absences
    /// apart that the table itself does not.
    fn nvs_core_router_match_parameter(_ctx, args: [2]) {
        let receiver = crate::instance::receiver(args[0], &MATCH, "parameter")?;
        let params = crate::instance::slot(receiver, MATCH_PARAMS);
        // Unreachable from source: the slot's layout is this crate's on both
        // sides — [`match_value`] and [`bind_queries`] are its only writers and always
        // write a `Value::array` — and a program can reach a `Core\Router\Match` no
        // other way, since `CoreTy::Instance` gives the class no constructor
        // and `E0401` refuses a receiver that is not one.
        let array = params.array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Router\\Match::parameter found tag {} in its `params` slot",
                params.tag_byte()
            ))
        })?;
        // Unreachable from source for the reason every mistyped argument slot
        // is: the row's parameter is `CoreTy::Text(Qual::Neutral)`, so `E0401`
        // refuses anything that is not a `string` before this body runs.
        let key = args[1].as_str_bytes().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Router\\Match::parameter expected a `string` name, got tag {}",
                args[1].tag_byte()
            ))
        })?;
        let found = crate::arr::borrowed(array).get(key).unwrap_or_else(Value::null);
        #[expect(
            unsafe_code,
            reason = "the params array owns the reference this borrowed read returned, \
                      so the caller needs one of its own; a `null` owns none and \
                      retaining it is a no-op"
        )]
        let found = unsafe { OwnedValue::retained(found) };
        Ok(found.into_raw())
    }
}

// ---------------------------------------------------------------- `rule:routing/a-gate-answers-around-every-handler`'s dispatch

/// How `Core\Router::dispatch` names itself in a message and to
/// [`nvs_runtime::call_typed_method`].
const DISPATCH: &str = "Core\\Router::dispatch";

/// [`REFUSAL`]'s cases, by the ordinal [`REFUSAL`] gives each.
mod refusal {
    /// No route claims the path.
    pub(super) const NOT_FOUND: i64 = 0;
    /// The path exists under other verbs.
    pub(super) const METHOD_NOT_ALLOWED: i64 = 1;
    /// The door refused a verb outside `Core\Http\Method`.
    pub(super) const UNKNOWN_METHOD: i64 = 2;
    /// `allows` returned `false` or threw.
    pub(super) const DENIED: i64 = 3;
    /// The door's CSRF check refused the write.
    pub(super) const CSRF: i64 = 4;
    /// The door refused a declared body over its cap.
    pub(super) const BODY_TOO_LARGE: i64 = 5;
    /// A capture or a `#[Query]` value did not convert to its parameter's
    /// type, or a query key was absent, repeated or a list.
    pub(super) const BAD_CAPTURE: i64 = 6;
}

/// The status the rule's table gives the [`REFUSAL`] case `ordinal`, which
/// `dispatch` sets before it calls `refused`.
fn refusal_status(ordinal: i64) -> u16 {
    match ordinal {
        refusal::NOT_FOUND => 404,
        refusal::METHOD_NOT_ALLOWED => 405,
        refusal::UNKNOWN_METHOD => 501,
        refusal::BODY_TOO_LARGE => 413,
        refusal::BAD_CAPTURE => 400,
        // `Denied` and `Csrf`.
        _ => 403,
    }
}

/// The [`REFUSAL`] case of a refusal the door left on the carrier, and `None`
/// for the run after a limit, which `failed` answers.
fn door_refusal(refused: nvs_runtime::routes::Refusal) -> Option<i64> {
    match refused {
        nvs_runtime::routes::Refusal::UnknownMethod => Some(refusal::UNKNOWN_METHOD),
        nvs_runtime::routes::Refusal::Csrf => Some(refusal::CSRF),
        nvs_runtime::routes::Refusal::BodyTooLarge => Some(refusal::BODY_TOO_LARGE),
        nvs_runtime::routes::Refusal::Limit => None,
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Router::dispatch(Core\Router\Gate $gate): void` —
    /// `rule:routing/a-gate-answers-around-every-handler`'s one call to a
    /// route's handler.
    ///
    /// # The jump is the matched row, resolved through the class descriptor
    ///
    /// The rule's jump is indexed by the matched row: the row carries its
    /// handler's `Class::method` label and whether the method is `static`
    /// ([`nvs_runtime::routes::Route::static_handler`]), and that label is
    /// resolved through the class descriptor's method table, which holds every
    /// compiled method's address. That table is the jump. Nothing new is
    /// installed per route, and the label never crosses into the program, so
    /// a match stays not invocable (`rule:routing/a-match-is-not-invocable`).
    /// A static handler is called through its class, as `nvs_runtime::call_static`
    /// calls a command's; any other is called on an instance built by its
    /// constructor with no argument, which is how `Core\Reflect\ClassInfo::construct`
    /// builds one. Both calls check each argument's tag against the
    /// parameter's.
    ///
    /// # What happens, in order
    ///
    /// A refusal the door left on the carrier
    /// ([`nvs_runtime::Inbound::refusal`]) is passed to `refused` first, with
    /// a `null` route. No match on the request is a `404` or a `405`, from
    /// [`nvs_runtime::routes::Routes::methods_for`] over the request's path,
    /// with `Allow` set for the `405`. A match is built into the same
    /// [`MATCH`] `Core\Request::route()` returns ([`match_value`]). Building
    /// it converts every capture, so a capture that throws while it converts
    /// is the `400`, and `refused` is told `null` for the route, because there
    /// is no match to hand it. Then each `#[Query]` parameter converts
    /// ([`query_values`]), and a value that does not, a required key that is
    /// absent and a key written twice are the same `400`, told the match
    /// (`rule:routing/a-bad-query-value-is-a-400`). Then `allows`, then the handler, then `failed`
    /// with the handler's throw, or `refused` with `BodyTooLarge` where a body
    /// read stopped at `[limits] request_body` before it
    /// ([`nvs_runtime::Inbound::body_too_large`]). A handler that returns instead hands its value
    /// to `respond` when its row says it returns one
    /// ([`nvs_runtime::routes::Route::returns_value`]) and the gate's class
    /// implements [`RESPONDER`] ([`nvs_runtime::ClassDesc::is_responder`]);
    /// every other value is released unread. Every hook is called after its
    /// status is set, and whatever a hook throws is thrown by `dispatch`.
    ///
    /// # Parameters are bound by name, from the captures and the query
    ///
    /// Each handler parameter is filled by the capture of the same name
    /// ([`nvs_runtime::MethodRow::param_names`]), or else by the `#[Query]`
    /// parameter of that name, whose absent key gives the declared default the
    /// row carries ([`nvs_runtime::routes::QueryParam::default`]). A parameter
    /// neither fills throws `LogicError` before the handler is called: an
    /// absent optional capture's declared default is not on the row, and
    /// binding it is a change to what the compiler writes into it.
    ///
    /// A throw that is not catchable — a fatal, `exit` and
    /// `Core\Script::finish()` — is never handed to the gate and stops
    /// `dispatch` as it stops any call.
    fn nvs_core_router_dispatch(ctx, args: [1]) {
        dispatch(ctx, args[0])?;
        Ok(Value::null())
    }
}

/// [`nvs_core_router_dispatch`]'s body.
fn dispatch(ctx: &mut nvs_runtime::Ctx, gate: Value) -> Result<(), Fault> {
    crate::response::head_open(ctx, DISPATCH)?;
    if ctx.routes().is_none() {
        return Err(Fault::thrown_as(
            nvs_runtime::ThrownClass::Logic,
            format!(
                "{DISPATCH}(): this program declares no `#[Route]`, so there is no route \
                 method to call"
            ),
        ));
    }
    let inbound = crate::request::served(ctx, DISPATCH)?;
    // Refusal mode: the door refused this request and ran the program only so
    // that the gate answers it. The carrier holds no match, so no handler is
    // reachable from here on any path.
    // A run the door started again after a limit stopped the first one is the
    // same mode, answered by `failed` with no route and no error: the first
    // run's isolate is gone, and the limit is not a throw a program can catch.
    if let Some(refused) = inbound.refusal() {
        return match door_refusal(refused) {
            Some(reason) => refuse(ctx, gate, reason, Value::null()),
            None => fail(ctx, gate, Value::null(), Value::null()),
        };
    }
    let matched = inbound.route().cloned();
    let Some(matched) = matched else {
        let path = inbound.path().to_owned();
        let verbs: Vec<String> = ctx
            .routes()
            .map(|table| {
                table
                    .methods_for(&path)
                    .into_iter()
                    .map(str::to_ascii_uppercase)
                    .collect()
            })
            .unwrap_or_default();
        if verbs.is_empty() {
            return refuse(ctx, gate, refusal::NOT_FOUND, Value::null());
        }
        ctx.declare_header("Allow", &verbs.join(", "));
        return refuse(ctx, gate, refusal::METHOD_NOT_ALLOWED, Value::null());
    };
    let route = match match_value(ctx, &matched) {
        Ok(route) => route,
        Err(fault) => {
            drop(caught(ctx, fault)?);
            return refuse(ctx, gate, refusal::BAD_CAPTURE, Value::null());
        }
    };
    // The route matched, so a query value that does not convert is bad input
    // and not a miss: the `400`, before `allows`, told the match it belongs to.
    let outcome = match query_values(ctx, matched.route()) {
        Ok(bound) => {
            let outcome = bind_queries(route, matched.route(), &bound)
                .and_then(|()| dispatch_matched(ctx, gate, matched.route(), route, &bound));
            bound.into_iter().for_each(release);
            outcome
        }
        Err(fault) => match caught(ctx, fault) {
            Ok(error) => {
                drop(error);
                refuse(ctx, gate, refusal::BAD_CAPTURE, route)
            }
            Err(fault) => Err(fault),
        },
    };
    // `match_value` handed this frame the match's one reference, and every call
    // above retained its own.
    release(route);
    outcome
}

/// Each `#[Query]` parameter of `row`, converted from the request's query
/// string, in the order the row declares them. Each value is the caller's to
/// release.
///
/// The query is parsed by `Core\Request::queryParameter()`'s own reading and held on the
/// request, so the two never read one query string two ways. A row that
/// declares no `#[Query]` parameter reads nothing.
///
/// # Errors
///
/// A throw for a required key that is absent, for a key written twice, for a
/// value that is not text (a `page[]=1` key builds a list), and for a value the
/// parameter's conversion does not accept, including a class's own `parse`
/// throw. `dispatch` answers each with `refused` and a `400`.
fn query_values(
    ctx: &mut nvs_runtime::Ctx,
    row: &nvs_runtime::routes::Route,
) -> Result<Vec<Value>, Fault> {
    let queries = row.queries();
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let fields = crate::request::query_fields_of(ctx, "query")?;
    // How many times the raw query string writes each parameter's key, counted
    // in one pass over its pairs for every parameter of the row.
    let mut written = vec![0_usize; queries.len()];
    if let Some(inbound) = ctx.inbound() {
        for base in crate::uri::query_bases(inbound.query()) {
            if let Some(at) = queries
                .iter()
                .position(|query| query.name.as_bytes() == base.as_slice())
            {
                written[at] += 1;
            }
        }
    }
    let mut bound = Vec::with_capacity(queries.len());
    for (query, written) in queries.iter().zip(written) {
        match query_value(ctx, query, &fields, written) {
            Ok(value) => bound.push(value),
            Err(fault) => {
                bound.into_iter().for_each(release);
                return Err(fault);
            }
        }
    }
    Ok(bound)
}

/// Writes each bound query value into `route`'s parameters under its
/// parameter's name, so `Gate::allows` reads every value the route method
/// receives. A `null`, which only an absent `?T $x = null` key gives, is left
/// out, as an absent optional capture is.
///
/// An enum value stays the plain `int` or `uint` [`CAPTURE`] says the match
/// holds, as an enum capture's does; [`as_case`] tags it only for the call.
/// The checker refuses a parameter that is both a capture and a query value,
/// so no key written here overwrites a capture.
///
/// What it spends: one array entry per bound query value per matched
/// request. The entry is a second reference to the value `bound` already
/// holds, so nothing is copied. The array is the match's alone, so the write
/// is in place.
///
/// # Errors
///
/// A [`Fault::fatal`] for a `route` that is not a [`MATCH`], which only a
/// change to [`match_value`] could cause.
fn bind_queries(
    route: Value,
    row: &nvs_runtime::routes::Route,
    bound: &[Value],
) -> Result<(), Fault> {
    if bound.iter().all(|value| value.tag() == Some(Tag::Null)) {
        return Ok(());
    }
    let receiver = crate::instance::receiver(route, &MATCH, "dispatch")?;
    let held = crate::instance::take_slot(receiver, MATCH_PARAMS);
    // Unreachable from source: [`match_value`] and [`bind_queries`] are the
    // slot's only writers, and both write an array.
    let Some(array) = held.array_ptr() else {
        crate::instance::set_slot(receiver, MATCH_PARAMS, held);
        return Err(Fault::fatal(
            "internal error: a match holds no parameter array",
        ));
    };
    #[expect(
        unsafe_code,
        reason = "`take_slot` handed this frame the slot's own reference, which the handle \
                  takes over and `set_slot` hands back"
    )]
    let mut params = unsafe { NvsArray::from_raw(array) };
    for (query, value) in row.queries().iter().zip(bound) {
        if value.tag() == Some(Tag::Null) {
            continue;
        }
        #[expect(
            unsafe_code,
            reason = "`bound` owns a live reference for the length of the call, and the array \
                      takes over the one retained here"
        )]
        let value = unsafe { OwnedValue::retained(*value) };
        params.set(NvsStr::new(query.name.as_bytes()), value.into_raw());
    }
    crate::instance::set_slot(receiver, MATCH_PARAMS, Value::array(params));
    Ok(())
}

/// One `#[Query]` parameter's value, out of the parsed `fields` and the number
/// of times the raw query string wrote its key.
fn query_value(
    ctx: &mut nvs_runtime::Ctx,
    query: &nvs_runtime::routes::QueryParam,
    fields: &NvsArray,
    written: usize,
) -> Result<Value, Fault> {
    let key = query.name.as_str();
    // no case can reach this: `dispatch` catches the throw and answers `400`,
    // so no program reads its message. `a_query_value_that_does_not_bind_is_a_400_before_allows`
    // asserts each of the four throws in this function instead.
    if written > 1 {
        return Err(Fault::thrown(format!(
            "the query string has the key `{key}` {written} times. The parameter `${key}` \
             takes one value"
        )));
    }
    let Some(found) = fields.get(key.as_bytes()) else {
        return match &query.default {
            nvs_runtime::routes::QueryDefault::Given(default) => bound_value(ctx, default),
            nvs_runtime::routes::QueryDefault::Null => Ok(Value::null()),
            // no case can reach this: caught by `dispatch`, as the first.
            nvs_runtime::routes::QueryDefault::Required => Err(Fault::thrown(format!(
                "the query string has no key `{key}`, and the parameter `${key}` has no default"
            ))),
        };
    };
    let Some(text) = found.as_text() else {
        // no case can reach this: caught by `dispatch`, as the first.
        return Err(Fault::thrown(format!(
            "the query key `{key}` has a list of values. The parameter `${key}` takes one value"
        )));
    };
    // The value is never quoted back: it is what the client wrote.
    // No case can reach this: caught by `dispatch`, as the first.
    let converted = query.conv.convert(text).ok_or_else(|| {
        Fault::thrown(format!(
            "the value of the query key `{key}` is not a value the parameter `${key}` accepts"
        ))
    })?;
    bound_value(ctx, &converted)
}

/// A converted query value as the value its parameter receives.
///
/// [`capture_value`]'s arms, but for the two text arms: a query value was
/// already decoded by the query parser, and decoding it a second time would
/// turn a written `%2541` into `A`.
fn bound_value(
    ctx: &mut nvs_runtime::Ctx,
    param: &nvs_runtime::routes::Param,
) -> Result<Value, Fault> {
    match param {
        nvs_runtime::routes::Param::Text(text) => Ok(Value::text(text)),
        nvs_runtime::routes::Param::Parses { class, text } => parsed(ctx, class, Value::text(text)),
        converted => capture_value(ctx, "", converted),
    }
}

/// A capture or query value as the route method's parameter receives it: an
/// enum capture's converted backing value carries the enum's own tag there,
/// because a parameter declared at an enum admits only a case
/// (`rule:enums/representation`). The match keeps the plain `int` or `uint`
/// [`CAPTURE`] says it holds, so the tag is changed here, at the one place a
/// value is bound to a parameter. Every other value is returned unchanged.
fn as_case(value: Value, conv: Option<&nvs_runtime::routes::CaptureConv>) -> Value {
    if !matches!(conv, Some(nvs_runtime::routes::CaptureConv::Enum { .. })) {
        return value;
    }
    if let Some(number) = value.as_int() {
        Value::enum_int(number)
    } else if let Some(number) = value.as_uint() {
        Value::enum_uint(number)
    } else {
        value
    }
}

/// `allows`, the handler, and then `failed` or `respond`, over the [`MATCH`]
/// `route` the caller still owns. `gate` is argument 0 of `dispatch`, which
/// the call site keeps until `dispatch` returns.
fn dispatch_matched(
    ctx: &mut nvs_runtime::Ctx,
    gate: Value,
    row: &nvs_runtime::routes::Route,
    route: Value,
    queries: &[Value],
) -> Result<(), Fault> {
    #[expect(
        unsafe_code,
        reason = "the gate's class implements `Core\\Router\\Gate`, whose `allows` takes \
                  the match. `dispatch`'s caller keeps the gate for the whole call, and \
                  this function's caller owns `route`"
    )]
    let allowed =
        unsafe { nvs_runtime::call_typed_method(ctx, gate, GATE_ALLOWS, &[route], DISPATCH) };
    let allowed = match allowed {
        Ok(Some(answer)) => {
            let allowed = answer.as_bool() == Some(true);
            release(answer);
            allowed
        }
        Ok(None) => return Err(no_gate_member(GATE_ALLOWS)),
        Err(fault) => {
            drop(caught(ctx, fault)?);
            false
        }
    };
    if !allowed {
        return refuse(ctx, gate, refusal::DENIED, route);
    }
    let value = match call_handler(ctx, row, route, queries)? {
        Ok(value) => value,
        Err(fault) => {
            let error = caught(ctx, fault)?;
            // A body read that stopped at `[limits] request_body` is the
            // client's fault, whatever the handler threw after it.
            let too_large = ctx
                .inbound()
                .is_some_and(nvs_runtime::Inbound::body_too_large);
            let answered = if too_large {
                refuse(ctx, gate, refusal::BODY_TOO_LARGE, route)
            } else {
                fail(ctx, gate, route, error.as_value())
            };
            drop(error);
            return answered;
        }
    };
    let answered = if row.returns_value() && is_responder(gate) {
        respond(ctx, gate, route, value)
    } else {
        Ok(())
    };
    release(value);
    answered
}

/// Whether `gate`'s class implements [`RESPONDER`].
fn is_responder(gate: Value) -> bool {
    let Some(object) = gate.obj_ptr() else {
        return false;
    };
    #[expect(
        unsafe_code,
        reason = "`dispatch`'s caller keeps the gate for the whole call, so the allocation and \
                  its descriptor are live"
    )]
    unsafe { nvs_runtime::NvsObj::class_of(object).as_ref() }
        .is_some_and(nvs_runtime::ClassDesc::is_responder)
}

/// Calls `respond` with `route` and `value`, each a value the caller owns.
fn respond(
    ctx: &mut nvs_runtime::Ctx,
    gate: Value,
    route: Value,
    value: Value,
) -> Result<(), Fault> {
    #[expect(
        unsafe_code,
        reason = "`is_responder` found the interface, whose `respond` takes the match and \
                  a `mixed` value, and the caller owns both. `dispatch`'s caller keeps the \
                  gate for the whole call"
    )]
    let called = unsafe {
        nvs_runtime::call_typed_method(ctx, gate, RESPONDER_RESPOND, &[route, value], DISPATCH)
    };
    match called? {
        Some(answer) => {
            release(answer);
            Ok(())
        }
        None => Err(no_gate_member(RESPONDER_RESPOND)),
    }
}

/// Sets `500` and calls `failed` with `route` and `error`, each `null` or a
/// value the caller owns.
fn fail(ctx: &mut nvs_runtime::Ctx, gate: Value, route: Value, error: Value) -> Result<(), Fault> {
    ctx.declare_status(500);
    #[expect(
        unsafe_code,
        reason = "the gate's class implements `Core\\Router\\Gate`, whose `failed` takes a \
                  match or `null` and an error or `null`, and the caller owns both. \
                  `dispatch`'s caller keeps the gate for the whole call"
    )]
    let called = unsafe {
        nvs_runtime::call_typed_method(ctx, gate, GATE_FAILED, &[route, error], DISPATCH)
    };
    match called? {
        Some(answer) => {
            release(answer);
            Ok(())
        }
        None => Err(no_gate_member(GATE_FAILED)),
    }
}

/// Sets the status of the [`REFUSAL`] case `ordinal` and calls `refused`
/// with it and `route`, which is `null` or a [`MATCH`] the caller owns.
fn refuse(
    ctx: &mut nvs_runtime::Ctx,
    gate: Value,
    ordinal: i64,
    route: Value,
) -> Result<(), Fault> {
    ctx.declare_status(refusal_status(ordinal));
    let reason = Value::enum_int(ordinal);
    #[expect(
        unsafe_code,
        reason = "the gate's class implements `Core\\Router\\Gate`, whose `refused` takes a \
                  case of the refusal enum and a match or `null`, and the caller owns `route`. \
                  `dispatch`'s caller keeps the gate for the whole call"
    )]
    let called = unsafe {
        nvs_runtime::call_typed_method(ctx, gate, GATE_REFUSED, &[reason, route], DISPATCH)
    };
    match called? {
        Some(answer) => {
            release(answer);
            Ok(())
        }
        None => Err(no_gate_member(GATE_REFUSED)),
    }
}

/// Calls the handler `row` names, with its parameters bound from `route`'s
/// captures and from `queries`, which [`query_values`] converted in the order
/// of [`nvs_runtime::routes::Route::queries`].
///
/// The outer `Result` is what `dispatch` throws: an engine fault, or a
/// parameter neither fills. The inner one is the handler's own outcome:
/// the value it returned, which the caller owns, or the fault `failed` is told.
fn call_handler(
    ctx: &mut nvs_runtime::Ctx,
    row: &nvs_runtime::routes::Route,
    route: Value,
    queries: &[Value],
) -> Result<Result<Value, Fault>, Fault> {
    let label = row.handler();
    // Unreachable from source: the compiler writes every label as the method
    // it read the `#[Route]` off, and that method is in the unit's own table.
    let missing = || Fault::fatal(format!("internal error: `{label}` is not in this program"));
    let (class, method) = label.rsplit_once("::").ok_or_else(missing)?;
    let desc = ctx.class_desc(class).ok_or_else(missing)?;
    #[expect(
        unsafe_code,
        reason = "`Ctx::class_desc` answers out of the compiled unit's own class table, which \
                  the context shares ownership of for its whole life"
    )]
    let declared = unsafe { &*desc };
    let names = declared
        .method_row(method)
        .ok_or_else(missing)?
        .param_names
        .clone();
    // `rule:security/secret-sinks-refuse`: `respond` takes a `mixed`, which has
    // no `secret`, so a method that returns one is not called at all.
    if declared.method_returns_secret(method) {
        return Ok(Err(Fault::thrown_as(
            nvs_runtime::ThrownClass::Logic,
            format!(
                "{DISPATCH}(): the route method `{label}` returns a secret value, so it \
                 cannot be called as a route"
            ),
        )));
    }
    let captures = crate::instance::slot(
        crate::instance::receiver(route, &MATCH, "dispatch")?,
        MATCH_PARAMS,
    );
    // Unreachable from source: [`match_value`] and [`bind_queries`] are the
    // slot's only writers, and both write an array.
    let captures = captures
        .array_ptr()
        .ok_or_else(|| Fault::fatal("internal error: a match holds no capture array"))?;
    let captures = crate::arr::borrowed(captures);
    let mut args = Vec::with_capacity(names.len());
    for name in names.iter() {
        let from_query = || {
            let at = row.queries().iter().position(|query| query.name == *name)?;
            queries.get(at).copied()
        };
        let conv = row
            .captures()
            .iter()
            .map(|capture| (&capture.name, &capture.conv))
            .chain(row.queries().iter().map(|query| (&query.name, &query.conv)))
            .find(|(param, _)| *param == name)
            .map(|(_, conv)| conv);
        let Some(value) = captures.get(name.as_bytes()).or_else(from_query) else {
            return Err(Fault::thrown_as(
                nvs_runtime::ThrownClass::Logic,
                format!(
                    "{DISPATCH}(): the route method `{label}` has the parameter `${name}`, and \
                     neither the path nor the query string has a value for it"
                ),
            ));
        };
        args.push(as_case(value, conv));
    }
    let answered = if row.static_handler() {
        match nvs_runtime::call_static_bound(ctx, label, &mut args) {
            Ok(Some(answer)) => Ok(answer),
            Ok(None) => return Err(missing()),
            Err(fault) => Err(fault),
        }
    } else {
        #[expect(
            unsafe_code,
            reason = "`class_desc` gives a descriptor of the compiled unit's class table, whose \
                      methods were filled before the unit was shared. The context shares \
                      ownership of that table, and each instance made here is the request's, so \
                      the descriptor outlives it"
        )]
        let built = unsafe { nvs_runtime::construct_erased_from(ctx, desc, &[], Some(class)) };
        match built {
            Ok(handler) => {
                let answered =
                    nvs_runtime::call_erased_method_from(ctx, handler, method, &args, Some(class));
                release(handler);
                answered
            }
            Err(fault) => Err(fault),
        }
    };
    Ok(answered)
}

/// Releases a value whose one reference the caller owns and does not use
/// again, by dropping its handle.
fn release(value: Value) {
    #[expect(
        unsafe_code,
        reason = "every caller passes a reference of its own, which a call returned to it or \
                  which it built, and never reads the value again"
    )]
    drop(unsafe { OwnedValue::from_raw(value) });
}

/// `fault` as the `Throwable` a `catch` would bind, or `fault` itself where no
/// `catch` sees it: a fatal, `exit` and `Core\Script::finish()`.
fn caught(ctx: &mut nvs_runtime::Ctx, fault: Fault) -> Result<nvs_runtime::Thrown, Fault> {
    match fault {
        Fault::Thrown(class, message) => ctx.set_pending_as(class, message),
        Fault::ThrownWithSlots(class, message, slots) => {
            #[expect(
                unsafe_code,
                reason = "`Fault::thrown_with_slots` alone builds this fault. Its caller gave \
                          each value the type that `class` declares for the slot, named every \
                          slot that needs one, and moved the references into the fault, which \
                          this match took apart"
            )]
            unsafe {
                ctx.raise_with_slots(class, &message, &slots.into_vec());
            }
        }
        Fault::Pending(status)
            if status == nvs_runtime::THROWN
                && !ctx
                    .pending_class()
                    .as_deref()
                    .is_some_and(nvs_runtime::is_finish) => {}
        other => return Err(other),
    }
    Ok(ctx.take_thrown())
}

/// The fault for a gate whose class declares no `member`.
fn no_gate_member(member: &str) -> Fault {
    // Unreachable from source: `E0449` refuses a class that implements the
    // gate and leaves a member out, and the parameter takes nothing else.
    Fault::fatal(format!(
        "internal error: the `{GATE_NAME}` handed to {DISPATCH} has no `{member}` method"
    ))
}

#[cfg(test)]
mod tests {
    use nvs_runtime::routes::Param;

    use nvs_runtime::{ClassTable, Ctx, ErrorClass, MethodRow, NvsFn, OK, OutputSink, Value};

    use super::{METHOD, capture_value};

    /// The text a capture becomes, or the message it refused with — the seam
    /// [`capture_value`] is, read back as something a case can assert.
    fn crossed(name: &str, capture: &Param) -> Result<String, String> {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        match capture_value(&mut ctx, name, capture) {
            Ok(value) => {
                let text = value
                    .as_str_bytes()
                    .expect("a text capture crosses as a `string`")
                    .to_vec();
                dropped(value);
                Ok(String::from_utf8(text).expect("the decode refuses anything else"))
            }
            Err(nvs_runtime::Fault::Thrown(_, message)) => Err(message.into_owned()),
            Err(_) => panic!("a capture refuses by throwing, so a program can catch it"),
        }
    }

    /// The claim the stage freezes: the crossing decodes, and decodes *once*.
    /// `%2520` is the case that tells "once" from "until it stops changing" —
    /// a second pass would answer a space where one pass answers `%20` — and
    /// `%ff` is the boundary, since a capture binds as a `tainted string` and
    /// `rule:types/bytes` leaves no `string` for those octets to be.
    #[test]
    fn a_route_capture_is_percent_decoded_once_where_it_crosses() {
        assert_eq!(
            crossed("slug", &Param::Text("hello%20world".to_owned())),
            Ok("hello world".to_owned())
        );
        assert_eq!(
            crossed("slug", &Param::Text("hello%2520world".to_owned())),
            Ok("hello%20world".to_owned())
        );
        // A path segment, not a form value: `+` is a literal plus here and only
        // `%2B` is one on the other row.
        assert_eq!(
            crossed("slug", &Param::Text("a+b".to_owned())),
            Ok("a+b".to_owned())
        );
        assert_eq!(
            crossed("slug", &Param::Text("caf%C3%A9".to_owned())),
            Ok("café".to_owned())
        );
        let refused = crossed("slug", &Param::Text("%ff".to_owned())).expect_err("no `string`");
        assert!(refused.contains("`slug`"), "{refused}");
        assert!(refused.contains("byte 0"), "{refused}");
    }

    /// The other half of the same rule, and the reason the decode is on this
    /// side of `Route::convert` rather than in `nvs_runtime::routes`: a
    /// converted capture is a number the matcher already read out of the raw
    /// segment, and nothing here touches it. Were the decode to run first,
    /// `%34` would reach a `{ n: uint }` route as `4`; it does not reach it at
    /// all, because no digit has an encoded spelling.
    #[test]
    fn a_uint_capture_is_unchanged_by_the_decode() {
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        let crossed =
            capture_value(&mut ctx, "n", &Param::Uint(20)).expect("a number refuses nothing");
        assert_eq!(crossed.as_uint(), Some(20));
        let big =
            capture_value(&mut ctx, "n", &Param::Uint(u64::MAX)).expect("a number refuses nothing");
        assert_eq!(big.as_uint(), Some(u64::MAX));
        // The same is true of every other converted arm — the text arm is the
        // only one with an escape to read.
        let signed =
            capture_value(&mut ctx, "n", &Param::Int(-7)).expect("a number refuses nothing");
        assert_eq!(signed.as_int(), Some(-7));
    }

    /// Slot `index` of the [`super::MATCH`] that `verb` and `access` cross as,
    /// or the message the crossing refused with. The slot comes with a
    /// reference of its own, which the caller releases, and the match is
    /// released here.
    fn crossed_slot(verb: &str, access: Option<&str>, index: usize) -> Result<Value, String> {
        let table = nvs_runtime::routes::Routes::new(vec![nvs_runtime::routes::Route::new(
            verb,
            "/pages",
            "Pages::index",
            access.map(str::to_owned),
            Vec::new(),
        )]);
        let matched = table
            .match_request(verb, "/pages")
            .expect("the one row claims its own verb and path");
        let mut ctx = Ctx::new(OutputSink::Sink);
        match super::match_value(&mut ctx, &matched) {
            Ok(value) => {
                let receiver = crate::instance::receiver(value, &super::MATCH, "test")
                    .unwrap_or_else(|_| panic!("the crossing builds a `Core\\Router\\Match`"));
                let slot = crate::instance::slot(receiver, index);
                #[expect(
                    unsafe_code,
                    reason = "the match is alive and owns the slot, so the slot \
                              is live for the length of the call that takes the \
                              caller's reference"
                )]
                // SAFETY: the slot is read out of a live match.
                let slot = unsafe { nvs_runtime::OwnedValue::retained(slot) }.into_raw();
                dropped(value);
                Ok(slot)
            }
            Err(nvs_runtime::Fault::Fatal(message)) => Err(message.into_owned()),
            Err(_) => panic!("a verb outside the roster is an engine fault, not a throw"),
        }
    }

    /// The two edges no compiled program reaches, because the compiler refuses
    /// both declarations: a row with no access decision, and a row whose verb is
    /// no `Core\Http\Method` case. The first crosses as `null` — which a
    /// dispatcher reads as denied, so a table built by hand fails closed — and
    /// the second does not cross at all.
    #[test]
    fn a_match_crosses_its_verb_and_its_access_decision_and_a_missing_one_is_null() {
        let access = crossed_slot("Post", Some("App\\Role::Admin"), super::MATCH_ACCESS)
            .expect("a roster verb crosses");
        assert_eq!(access.as_str_bytes(), Some(&b"App\\Role::Admin"[..]));
        let method =
            crossed_slot("Post", None, super::MATCH_METHOD).expect("a roster verb crosses");
        assert_eq!(method.as_int(), super::method_case("Post"));
        let absent =
            crossed_slot("Post", None, super::MATCH_ACCESS).expect("a roster verb crosses");
        assert_eq!(
            absent.tag_byte(),
            Value::null().tag_byte(),
            "no decision crosses as `null`"
        );
        let refused = crossed_slot("Brew", None, super::MATCH_METHOD)
            .expect_err("`Brew` is no case of the roster");
        assert!(refused.contains("`Brew`"), "{refused}");
        [access, method, absent].into_iter().for_each(dropped);
    }

    /// `accessAs<E>` answers a case only for a decision of `E` itself. Every
    /// other row is `None`, which crosses as `null` and is read as denied: a
    /// case of another enum, whose integer may equal one of `E`'s, an enum
    /// whose name only starts or ends like `E`'s, a class constant, and a row
    /// with no decision.
    // covers: Core\Router\Match::accessAs
    #[test]
    fn access_as_names_a_case_only_for_a_decision_of_the_written_enum() {
        let named = |access: Option<&'static str>, written| super::case_named(access, written);
        assert_eq!(named(Some("App\\Role::Admin"), "App\\Role"), Some("Admin"));
        assert_eq!(
            named(Some("Core\\Audience::Public"), "Core\\Audience"),
            Some("Public")
        );
        assert_eq!(named(Some("App\\Role::Admin"), "Core\\Audience"), None);
        assert_eq!(named(Some("Core\\Audience::Public"), "App\\Role"), None);
        assert_eq!(named(Some("App\\RoleX::Admin"), "App\\Role"), None);
        assert_eq!(named(Some("Other\\App\\Role::Admin"), "App\\Role"), None);
        assert_eq!(named(Some("App\\Policy::STAFF"), "App\\Role"), None);
        assert_eq!(named(None, "App\\Role"), None);
    }

    /// `attribute<T>` returns the entry the call site folded for the matched
    /// row's own handler, through the row index the match crossed with. A row
    /// whose method has no entry is `null`, and so is an index no row has and a
    /// context with no table.
    // covers: Core\Router\Match::attribute
    #[test]
    fn attribute_returns_the_payload_folded_for_the_matched_rows_handler() {
        let row = |path: &str, handler: &str| {
            nvs_runtime::routes::Route::new("Get", path, handler, None, Vec::new())
        };
        let table = std::sync::Arc::new(nvs_runtime::routes::Routes::new(vec![
            row("/pages", "Pages::index"),
            row("/shop", "Shop::show"),
        ]));
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_routes(std::sync::Arc::clone(&table));
        let mut folded = nvs_runtime::NvsArray::new();
        folded.set(
            nvs_runtime::NvsStr::new(b"Shop::show"),
            Value::text("sixty"),
        );
        let payloads = Value::array(folded);

        let asked = |ctx: &mut Ctx, path: &str| {
            let matched = table
                .match_request("GET", path)
                .expect("each row claims its own path");
            let found = super::match_value(ctx, &matched).expect("a roster verb crosses");
            let answer = nvs_runtime::call(
                super::nvs_core_router_match_attribute::HELPER,
                ctx,
                &[payloads, found],
            )
            .expect("the member throws nothing");
            dropped(found);
            answer
        };
        let shop = asked(&mut ctx, "/shop");
        assert_eq!(shop.as_str_bytes(), Some(&b"sixty"[..]));
        dropped(shop);
        let pages = asked(&mut ctx, "/pages");
        assert_eq!(
            pages.tag(),
            Some(nvs_runtime::Tag::Null),
            "a method with no entry is `null`"
        );

        let null = Value::null().tag();
        assert_eq!(
            super::handler_payload(Some(&table), Some(2), payloads).tag(),
            null
        );
        assert_eq!(
            super::handler_payload(Some(&table), Some(-1), payloads).tag(),
            null
        );
        assert_eq!(super::handler_payload(None, Some(1), payloads).tag(), null);
        dropped(payloads);
    }

    /// `Core\Router::match($method, $path)` over the table `ctx` holds, `None`
    /// for the `null` it answers when no row claims the pair, or the sentence
    /// it threw.
    fn asked(ctx: &mut Ctx, verb: &str, path: &str) -> Result<Option<Value>, String> {
        let method = Value::int(super::method_case(verb).expect("the case names a roster verb"));
        let path = Value::text(path);
        let answered =
            nvs_runtime::call(super::nvs_core_router_match::HELPER, ctx, &[method, path]);
        dropped(path);
        match answered {
            Ok(value) if value.tag() == Some(nvs_runtime::Tag::Null) => Ok(None),
            Ok(value) => Ok(Some(value)),
            Err(_) => Err(ctx
                .take_pending()
                .map(std::borrow::Cow::into_owned)
                .expect("a refusal leaves its message on the context")),
        }
    }

    /// The member reads the table the context holds and nothing else: its own
    /// verb and path answer the named row with the capture converted, another
    /// verb, another path and a context with no table answer `null`, and a
    /// text capture that decodes to no `string` throws naming the capture.
    // covers: Core\Router::match
    #[test]
    fn router_match_answers_the_row_for_its_verb_and_path_and_null_otherwise() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        assert_eq!(
            asked(&mut ctx, "Get", "/shop/7").map(|found| found.is_some()),
            Ok(false),
            "a program with no `#[Route]` has no table, so nothing matches"
        );

        // `shop()`'s one row, and a second whose capture is text, since only
        // text has an escape that can decode to no `string`.
        let row = |path: &str, name: &str, capture: &str, conv| {
            nvs_runtime::routes::Route::new(
                "Get",
                path,
                name,
                None,
                vec![nvs_runtime::routes::Capture {
                    name: capture.to_owned(),
                    conv,
                }],
            )
        };
        ctx.set_routes(std::sync::Arc::new(nvs_runtime::routes::Routes::new(vec![
            row(
                "/shop/{id}",
                "Shop::show",
                "id",
                nvs_runtime::routes::CaptureConv::Int,
            ),
            row(
                "/files/{name}",
                "Files::show",
                "name",
                nvs_runtime::routes::CaptureConv::Text,
            ),
        ])));

        let found = asked(&mut ctx, "Get", "/shop/7")
            .expect("an `int` capture refuses nothing")
            .expect("the row claims its own verb and path");
        assert!(is_route(&mut ctx, found, "Shop::show"));
        let key = Value::text("id");
        let id = nvs_runtime::call(
            super::nvs_core_router_match_parameter::HELPER,
            &mut ctx,
            &[found, key],
        )
        .expect("a match answers its own capture");
        assert_eq!(
            id.as_int(),
            Some(7),
            "the capture is the number, not its text"
        );
        dropped(key);
        dropped(found);

        for (verb, path) in [("Post", "/shop/7"), ("Get", "/shop"), ("Get", "/shop/x")] {
            assert_eq!(
                asked(&mut ctx, verb, path).map(|found| found.is_some()),
                Ok(false),
                "no row claims {verb} {path}"
            );
        }

        let refused = asked(&mut ctx, "Get", "/files/%ff").expect_err("`%ff` is no `string`");
        assert!(refused.contains("`name`"), "{refused}");
    }

    /// `Core\Router\Match::is` over a written reference, through the symbol
    /// `nvs-ir` calls with the folded label.
    fn is_route(ctx: &mut Ctx, found: Value, label: &str) -> bool {
        let label = Value::text(label);
        let answer = nvs_runtime::call(
            super::nvs_core_router_match_is_route::HELPER,
            ctx,
            &[found, label],
        )
        .expect("a match compares its own method");
        dropped(label);
        answer.as_bool().expect("`is` returns a `bool`")
    }

    /// Each of the match's members answers its own field of one row, read
    /// through the symbols a program calls: the method, the captures whole and
    /// at one key, the verb as its case and the access decision as its text. A
    /// row with no capture answers an empty array.
    // covers: Core\Router\Match::is, Core\Router\Match::parameters, Core\Router\Match::parameter
    // covers: Core\Router\Match::method, Core\Router\Match::access
    #[test]
    fn every_match_member_answers_its_own_field_of_the_row() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_routes(std::sync::Arc::new(nvs_runtime::routes::Routes::new(vec![
            nvs_runtime::routes::Route::new(
                "Post",
                "/articles/{id}",
                "Articles::update",
                Some("App\\Role::Editor".to_owned()),
                vec![nvs_runtime::routes::Capture {
                    name: "id".to_owned(),
                    conv: nvs_runtime::routes::CaptureConv::Int,
                }],
            ),
            nvs_runtime::routes::Route::new(
                "Get",
                "/health",
                "Status::health",
                Some("Core\\Audience::Public".to_owned()),
                Vec::new(),
            ),
        ])));
        let captures = |ctx: &mut Ctx, found: Value| {
            let params = nvs_runtime::call(
                super::nvs_core_router_match_parameters::HELPER,
                ctx,
                &[found],
            )
            .expect("a match answers its captures");
            let count =
                crate::arr::borrowed(params.array_ptr().expect("the captures are an array"))
                    .count();
            dropped(params);
            count
        };

        let found = asked(&mut ctx, "Post", "/articles/7")
            .expect("an `int` capture refuses nothing")
            .expect("the row claims its own verb and path");
        assert!(is_route(&mut ctx, found, "Articles::update"));
        assert!(
            !is_route(&mut ctx, found, "Status::health"),
            "another method's route is not this one"
        );
        assert_eq!(captures(&mut ctx, found), 1);
        let key = Value::text("id");
        let id = nvs_runtime::call(
            super::nvs_core_router_match_parameter::HELPER,
            &mut ctx,
            &[found, key],
        )
        .expect("a match answers a capture it has");
        assert_eq!(id.as_int(), Some(7), "the capture is the converted number");
        dropped(key);
        let unknown = Value::text("slug");
        let absent = nvs_runtime::call(
            super::nvs_core_router_match_parameter::HELPER,
            &mut ctx,
            &[found, unknown],
        )
        .expect("a name the row does not declare is not a throw");
        assert_eq!(absent.tag(), Some(nvs_runtime::Tag::Null));
        dropped(unknown);
        let method = nvs_runtime::call(
            super::nvs_core_router_match_method::HELPER,
            &mut ctx,
            &[found],
        )
        .expect("a match answers its verb");
        assert_eq!(method.as_int(), super::method_case("Post"));
        let access = nvs_runtime::call(
            super::nvs_core_router_match_access::HELPER,
            &mut ctx,
            &[found],
        )
        .expect("a match answers its access decision");
        assert_eq!(access.as_str_bytes(), Some(&b"App\\Role::Editor"[..]));
        dropped(access);
        dropped(found);

        let bare = asked(&mut ctx, "Get", "/health")
            .expect("a row with no capture refuses nothing")
            .expect("the row claims its own verb and path");
        assert!(is_route(&mut ctx, bare, "Status::health"));
        assert_eq!(captures(&mut ctx, bare), 0);
        dropped(bare);
    }

    /// The ordinals `Core\Router::methodsFor($path)` answers over the table
    /// `ctx` holds.
    fn verbs_for(ctx: &mut Ctx, path: &str) -> Vec<i64> {
        let path = Value::text(path);
        let answered = nvs_runtime::call(super::nvs_core_router_methods_for::HELPER, ctx, &[path])
            .expect("`methodsFor` throws for nothing");
        dropped(path);
        let array = crate::arr::borrowed(answered.array_ptr().expect("the answer is an array"));
        let verbs = (0..array.count())
            .map(|index| {
                let verb = array
                    .get_index(i64::try_from(index).expect("a short list"))
                    .expect("a list is keyed from zero");
                verb.as_int().expect("a case crosses as its ordinal")
            })
            .collect();
        dropped(answered);
        verbs
    }

    /// The member answers verbs rather than rows: two rows under one verb
    /// name it once, the order is the table's, a path no row claims and a
    /// context with no table both answer the empty array, and a capture that
    /// will not convert is claimed by nobody.
    // covers: Core\Router::methodsFor
    #[test]
    fn methods_for_answers_each_verb_once_in_table_order_and_nothing_without_a_claim() {
        let mut ctx = Ctx::new(OutputSink::Sink);
        assert!(
            verbs_for(&mut ctx, "/shop/7").is_empty(),
            "no table claims nothing"
        );

        let row = |verb: &str, name: &str| {
            nvs_runtime::routes::Route::new(
                verb,
                "/shop/{id}",
                name,
                None,
                vec![nvs_runtime::routes::Capture {
                    name: "id".to_owned(),
                    conv: nvs_runtime::routes::CaptureConv::Uint,
                }],
            )
        };
        ctx.set_routes(std::sync::Arc::new(nvs_runtime::routes::Routes::new(vec![
            row("Delete", "Shop::remove"),
            row("Get", "Shop::show"),
            row("Delete", "Shop::purge"),
        ])));

        let case = |verb| super::method_case(verb).expect("a roster verb");
        assert_eq!(
            verbs_for(&mut ctx, "/shop/7"),
            vec![case("Delete"), case("Get")]
        );
        assert!(
            verbs_for(&mut ctx, "/shop").is_empty(),
            "no row claims the prefix"
        );
        assert!(
            verbs_for(&mut ctx, "/shop/-7").is_empty(),
            "a `uint` capture refuses a sign"
        );
    }

    thread_local! {
        /// The text [`parse_handler`] was handed, so that a crossing which
        /// answered plausibly without ever reaching the class — or reached it
        /// with the wrong slot — fails here rather than on the value alone.
        static PARSED: std::cell::RefCell<Option<String>> =
            const { std::cell::RefCell::new(None) };
    }

    /// A `Parses` implementor's `parse`, as `nvs-codegen` would have compiled
    /// it: slot 0 is the called class and slot 1 is the one `string` the
    /// interface declares.
    ///
    /// It answers `true` — a value no segment's own text could be — so that
    /// "the class's answer replaced the segment" is asserted on the slot and
    /// not only on what arrived.
    #[expect(
        unsafe_code,
        reason = "compiled code's own signature, which `call_static` calls through: \
                  exactly two live values and the address of a live `Value` for the \
                  result, neither expressible in the type"
    )]
    unsafe extern "C" fn parse_handler(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        let text = unsafe { *args.add(1) };
        PARSED.with_borrow_mut(|parsed| {
            *parsed = text.as_text().map(str::to_owned);
        });
        unsafe {
            for index in 0..2 {
                drop(nvs_runtime::OwnedValue::from_raw(*args.add(index)));
            }
            *out = Value::bool(true);
        }
        OK
    }

    /// [`parse_handler`]'s twin that refuses, which is the whole of what a
    /// `Parses` implementor does to reject text: it throws, and the sentence
    /// is the class's own.
    #[expect(
        unsafe_code,
        reason = "as `parse_handler`, and the pending message is set through the \
                  context the ABI hands every compiled function"
    )]
    unsafe extern "C" fn refusing_parse(
        ctx: *mut Ctx,
        args: *const Value,
        _out: *mut Value,
    ) -> i32 {
        unsafe {
            for index in 0..2 {
                drop(nvs_runtime::OwnedValue::from_raw(*args.add(index)));
            }
            (*ctx).set_pending("a slug is lower case and digits");
        }
        nvs_runtime::THROWN
    }

    /// A context carrying a class table with `App\Slug::parse` bound to
    /// `code` — the armed table [`capture_value`] needs and the door has not.
    ///
    /// `crate::command`'s `dispatching` is this same fixture one table along,
    /// and is the home of why the handle is `set_runtime_error_class`: that
    /// handle *is* a context's anchor into the compiled unit's classes, which
    /// is how `nvs_runtime::call_static` turns a `Class::method` label into an
    /// address.
    fn parsing(code: NvsFn) -> Ctx {
        let mut classes = ClassTable::new();
        let id = classes.define("App\\Slug", &[] as &[&str], &[]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            classes.set_methods(
                id,
                vec![MethodRow {
                    name: "parse".into(),
                    code: code as *const u8,
                    arity: 1,
                    param_tags: 0,
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: true,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_runtime_error_class(ErrorClass::new(std::sync::Arc::new(classes), id));
        ctx
    }

    /// The class-typed capture's other half, on the side that may take it: the
    /// segment reaches the class's own `parse` here, before the handler is
    /// called, and what the parameter receives is what `parse` answered.
    ///
    /// The decode runs first and is asserted on the slot rather than on the
    /// result, because the two orders answer the same value for every segment
    /// with no escape in it: a class handed `caf%C3%A9` would be judging text
    /// no other capture ever sees.
    #[test]
    fn a_parses_capture_converts_the_segment_before_the_handler_is_reached() {
        let mut ctx = parsing(parse_handler);
        PARSED.with_borrow_mut(|parsed| *parsed = None);
        let crossed = capture_value(
            &mut ctx,
            "target",
            &Param::Parses {
                class: "App\\Slug".to_owned(),
                text: "caf%C3%A9".to_owned(),
            },
        )
        .expect("the class parsed the segment");
        assert_eq!(
            PARSED.with_borrow(Clone::clone),
            Some("café".to_owned()),
            "the decode runs first, so `parse` reads the segment and not its escapes"
        );
        assert_eq!(
            crossed.as_text(),
            None,
            "the segment does not survive the crossing"
        );
        assert_eq!(crossed.as_bool(), Some(true), "`parse`'s answer does");
    }

    /// The exception `rule:security/route-capture-is-laundered-by-its-type`
    /// carves out of its own "a failed conversion is not a match": a segment
    /// the class refuses is a **matched** request carrying a bad value, so the
    /// refusal is the throw a handler answers `400` with rather than a fall
    /// through to the next route and a `404`.
    ///
    /// Both sides are asserted here rather than the throw alone, because "over
    /// a route that matched" is the half that makes it a `400` — and the match
    /// is `nvs_runtime::routes`' answer, not an assumption this side is free
    /// to make about the other.
    #[test]
    fn a_segment_the_class_refuses_is_a_matched_bad_value_rather_than_no_match() {
        let routes = nvs_runtime::routes::Routes::new(vec![nvs_runtime::routes::Route::new(
            "Get",
            "/deploy/{target}",
            "App\\Deploys::show",
            None,
            vec![nvs_runtime::routes::Capture {
                name: "target".to_owned(),
                conv: nvs_runtime::routes::CaptureConv::Parses("App\\Slug".to_owned()),
            }],
        )]);
        let matched = routes
            .match_request("GET", "/deploy/PROD!!")
            .expect("the door matches on shape, so a segment the class refuses still matches");
        let capture = matched.param("target").expect("the capture the path names");

        let mut ctx = parsing(refusing_parse);
        match capture_value(&mut ctx, "target", capture) {
            // The class's throw travels unchanged rather than being reworded
            // here, which is what `Fault::Pending` *is*: the sentence is still
            // on the context, where the handler's own `catch` reads it.
            // `crate::command`'s `parse_each` is the same throw read the other
            // way, into a usage page, and the two arms are why that split is
            // one function apart rather than one variant apart.
            Err(nvs_runtime::Fault::Pending(_)) => {
                let said = ctx.take_pending().expect("the class's own sentence");
                assert!(
                    said.contains("a slug is lower case and digits"),
                    "the implementor's sentence is what the handler answers with: {said}"
                );
            }
            Err(_) => panic!("a refusal is the class's own throw, not the engine's"),
            Ok(_) => panic!("a `parse` that threw converted nothing"),
        }
    }

    /// The tail is what the doc comment promises, asserted rather than
    /// described: an inserted case that pushes `Post` along breaks the bound a
    /// later CSRF check is meant to take, and nothing else would notice. The
    /// bound is written here rather than exported as a constant — no caller
    /// exists to take it yet, and a `pub(crate)` nothing reads is dead code.
    #[test]
    fn the_csrf_set_is_the_contiguous_tail() {
        let unsafe_cases: Vec<&str> = METHOD
            .cases
            .iter()
            .filter(|(_, value)| *value >= 4)
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(unsafe_cases, ["Post", "Put", "Patch", "Delete"]);
    }

    /// Each case's value is its own index, so the tail bound above is also the
    /// position `rule:http-server/a-non-idempotent-retry-needs-an-idempotency-key`'s roster reads at.
    #[test]
    fn every_case_carries_a_distinct_value_in_declaration_order() {
        for (index, (_, value)) in METHOD.cases.iter().enumerate() {
            assert_eq!(*value, i64::try_from(index).unwrap());
        }
    }

    /// `/docs/{slug}` as `nvs_types::UrlPiece::prepared` writes it — one tag
    /// byte per piece, `\u{1}` between them.
    ///
    /// Built by hand because `nvs-types` is the crate that depends on this
    /// one: the writer is one layer above and cannot be called from here, so
    /// the layout in [`super::link`] is what the two sides share.
    fn docs_template() -> String {
        format!(
            "{}/docs{}{}slug",
            super::link::LITERAL as char,
            super::link::PIECE_SEPARATOR,
            super::link::REQUIRED as char
        )
    }

    /// One folded link helper, driven the way compiled code drives it.
    ///
    /// The callee borrows its arguments, so the caller still owns every one of
    /// them afterwards and the answer is the one fresh reference this returns.
    fn linked(symbol: nvs_runtime::Helper, args: &[Value]) -> String {
        let mut ctx = Ctx::buffered();
        let answer = nvs_runtime::call(symbol, &mut ctx, args)
            .expect("a link over a resolved name and a well-formed ring throws nothing");
        assert!(
            ctx.take_pending().is_none(),
            "and leaves nothing pending behind it"
        );
        let text = String::from_utf8(
            answer
                .as_str_bytes()
                .expect("a link answers a `string`")
                .to_vec(),
        )
        .expect("a link is built out of `str`");
        #[expect(
            unsafe_code,
            reason = "the helper hands back exactly one fresh reference, and the text \
                      has been copied out of it"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(answer) });
        text
    }

    /// Releases a value this test frame built and handed to nobody.
    fn dropped(value: Value) {
        #[expect(
            unsafe_code,
            reason = "a test frame owns exactly the reference it built"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// A prepared template of `(tag, text)` pieces, laid out as the compiler
    /// writes one — [`super::link`] is the layout the two sides share.
    fn prepared(pieces: &[(u8, &str)]) -> Value {
        let template = pieces
            .iter()
            .map(|(tag, text)| format!("{}{text}", *tag as char))
            .collect::<Vec<_>>()
            .join(&super::link::PIECE_SEPARATOR.to_string());
        Value::text(&template)
    }

    /// A `$params` array of text values under the given keys.
    fn text_params(entries: &[(&str, &str)]) -> Value {
        let mut params = nvs_runtime::NvsArray::new();
        for (key, value) in entries {
            params.set(nvs_runtime::NvsStr::new(key.as_bytes()), Value::text(value));
        }
        Value::array(params)
    }

    /// `url` writes each capture into its own percent-encoded segment, keeps a
    /// rest capture's `/`s, leaves out an optional capture `$params` does not
    /// name, writes every key no capture took as the query string, and throws
    /// for a required capture `$params` does not name and for a dot segment,
    /// which no encoding keeps inside its route.
    // covers: Core\Router::url
    #[test]
    fn url_substitutes_each_capture_and_writes_the_keys_left_over_as_the_query() {
        use super::link::{LITERAL, OPTIONAL, REQUIRED, REST};
        let url = |pieces: &[(u8, &str)], entries: &[(&str, &str)]| {
            let template = prepared(pieces);
            let params = text_params(entries);
            let text = linked(super::nvs_core_router_link::HELPER, &[template, params]);
            dropped(template);
            dropped(params);
            text
        };
        let user = [(LITERAL, "/users"), (REQUIRED, "id")];
        assert_eq!(
            url(&user, &[("id", "42"), ("page", "2")]),
            "/users/42?page=2"
        );
        assert_eq!(url(&user, &[("id", "a/b c")]), "/users/a%2Fb%20c");

        let list = [(LITERAL, "/posts"), (OPTIONAL, "page")];
        assert_eq!(url(&list, &[]), "/posts");
        assert_eq!(url(&list, &[("page", "3")]), "/posts/3");

        let file = [(LITERAL, "/files"), (REST, "path")];
        assert_eq!(url(&file, &[("path", "a b/c.txt")]), "/files/a%20b/c.txt");

        assert_eq!(url(&file, &[("path", "a/.x/b..")]), "/files/a/.x/b..");

        let refused = |pieces: &[(u8, &str)], entries: &[(&str, &str)]| {
            let template = prepared(pieces);
            let params = text_params(entries);
            let mut ctx = Ctx::buffered();
            assert!(
                nvs_runtime::call(
                    super::nvs_core_router_link::HELPER,
                    &mut ctx,
                    &[template, params]
                )
                .is_err()
            );
            dropped(template);
            dropped(params);
            ctx.take_pending()
                .map(std::borrow::Cow::into_owned)
                .expect("a refusal leaves its message on the context")
        };
        let missing = refused(&user, &[("page", "2")]);
        assert!(missing.contains("no `id`"), "{missing}");
        for (pieces, key, value) in [
            (&user[..], "id", ".."),
            (&user[..], "id", "."),
            (&file[..], "path", "../admin"),
            (&file[..], "path", "a/./b"),
            (&file[..], "path", "a/.."),
        ] {
            let message = refused(pieces, &[(key, value)]);
            assert!(message.contains("leave its route"), "{value}: {message}");
        }
    }

    /// `urlAbsolute` is `url`'s answer with the configured origin in front,
    /// joined by exactly one `/` whatever the setting ends with. A unit with no
    /// origin throws and names the setting, and a dot segment throws before the
    /// origin is read, so the absolute form refuses what the relative one does.
    // covers: Core\Router::urlAbsolute
    #[test]
    fn url_absolute_puts_the_configured_origin_in_front_of_url_and_throws_without_one() {
        use super::link::{LITERAL, REQUIRED};
        let user = [(LITERAL, "/users"), (REQUIRED, "id")];
        let absolute = |origin: Option<&str>, entries: &[(&str, &str)]| {
            let template = prepared(&user);
            let params = text_params(entries);
            let mut ctx = Ctx::buffered();
            if let Some(origin) = origin {
                ctx.set_origin(origin);
            }
            let answer = nvs_runtime::call(
                super::nvs_core_router_link_absolute::HELPER,
                &mut ctx,
                &[template, params],
            );
            dropped(template);
            dropped(params);
            match answer {
                Ok(value) => {
                    let text = String::from_utf8(
                        value
                            .as_str_bytes()
                            .expect("a link answers a `string`")
                            .to_vec(),
                    )
                    .expect("a link is built out of `str`");
                    dropped(value);
                    Ok(text)
                }
                Err(_) => Err(ctx
                    .take_pending()
                    .map(std::borrow::Cow::into_owned)
                    .expect("a refusal leaves its message on the context")),
            }
        };
        let relative = {
            let template = prepared(&user);
            let params = text_params(&[("id", "a b"), ("page", "2")]);
            let text = linked(super::nvs_core_router_link::HELPER, &[template, params]);
            dropped(template);
            dropped(params);
            text
        };
        for origin in ["https://example.test", "https://example.test/"] {
            assert_eq!(
                absolute(Some(origin), &[("id", "a b"), ("page", "2")]),
                Ok(format!("https://example.test{relative}")),
                "{origin}"
            );
        }
        let unset = absolute(None, &[("id", "42")]).expect_err("no origin is configured");
        assert!(unset.contains("[[app]] origin"), "{unset}");
        let dotted =
            absolute(Some("https://example.test"), &[("id", "..")]).expect_err("a dot segment");
        assert!(dotted.contains("leave its route"), "{dotted}");
    }

    /// `urlSigned`'s `$params` walk is native recursion with no depth cap, so
    /// each level asks `Ctx::native_stack_step` first. Armed with a floor a
    /// little under this frame, a nested `$params` ends the request with the
    /// call-stack fatal before the walk reaches it. Re-armed with the context's
    /// own bounds, the same value walks to the bottom, so the refusal came
    /// from the bound and the thread goes on.
    ///
    /// On a thread of its own with a wide stack, so building and freeing the
    /// nested value has room on every runner whatever the default stack is.
    // covers: Core\Router::urlSigned
    #[test]
    #[cfg_attr(
        miri,
        ignore = "Miri gives `stack_pointer` a local's address, which is not on a machine stack, \
                  so a floor armed below this frame is never reached"
    )]
    fn native_recursion_past_the_stack_ends_the_request_and_not_the_process() {
        const DEPTH: usize = 2_000;
        let walked = std::thread::Builder::new()
            .stack_size(32 << 20)
            .spawn(|| {
                let mut ctx = Ctx::buffered();
                let mut params = text_params(&[("id", "7")]);
                for _ in 0..DEPTH {
                    let mut outer = nvs_runtime::NvsArray::new();
                    outer.set(nvs_runtime::NvsStr::new(b"a"), params);
                    params = Value::array(outer);
                }

                let (_, floor) = ctx.stack_bounds();
                let here = nvs_runtime::stack_pointer();
                ctx.arm_stack_limit(here, nvs_runtime::NATIVE_STEP_ROOM + (64 << 10));
                let refused = super::written_form(&mut ctx, &params, "urlSigned")
                    .expect_err("a walk past the armed floor is refused");
                let message = match refused {
                    nvs_runtime::Fault::Fatal(message) => message.into_owned(),
                    other => panic!("the refusal is a fatal, not {other:?}"),
                };

                ctx.arm_stack_limit(floor, 0);
                let whole = super::written_form(&mut ctx, &params, "urlSigned")
                    .expect("the same value walks to the bottom inside the context's own bounds");
                drop(whole);
                dropped(params);
                message
            })
            .expect("a test thread")
            .join()
            .expect("the thread ended without a panic");
        assert_eq!(walked, "the request exceeded its call-stack limit");
    }

    /// One array may be in another one many times. A few of them then have more places than a walk
    /// ever ends at, so the walk stops at the request's time and at its memory.
    // covers: Core\Router::urlSigned
    #[test]
    #[cfg_attr(
        miri,
        ignore = "walks many thousands of places, which Miri runs for minutes"
    )]
    fn params_that_share_their_arrays_stop_at_the_limits_of_the_request() {
        const LEVELS: usize = 16;

        let mut params = nvs_runtime::OwnedValue::from(nvs_runtime::NvsArray::new());
        for _ in 0..LEVELS {
            let mut outer = nvs_runtime::NvsArray::new();
            for key in [b"a", b"b"] {
                outer.set(nvs_runtime::NvsStr::new(key), params.clone().into_raw());
            }
            params = nvs_runtime::OwnedValue::from(outer);
        }
        let stopped = |mut ctx: Ctx, limit: &str| {
            let walked = super::written_form(&mut ctx, &params.get(), "urlSigned");
            assert!(
                matches!(walked, Err(nvs_runtime::Fault::Fatal(_))),
                "the walk went on past its {limit}"
            );
        };

        let late = Ctx::buffered();
        late.expire_deadline();
        stopped(late, "time");
        let mut small = Ctx::buffered();
        small.set_memory_limit(1 << 20);
        stopped(small, "memory");
    }

    /// `rule:routing/link-target-and-params-are-checked` calls `url` the
    /// launderer for the URL-path sink, and `urlSigned` is
    /// that member with a parameter on the end — so the claim is an
    /// *agreement* rather than a second escaping rule, and it is asserted on
    /// both halves.
    ///
    /// The registry half is the qualifier: both answer a plain `string`, which
    /// is what says a `tainted` value went in and a laundered one came out
    /// (`rule:security/launderers-are-sink-named`). The run-time half is the
    /// text: for one name and one `$params`, everything the signed member
    /// writes in front of `_sig` is the other member's answer byte for byte,
    /// so a hostile value that cannot leave its segment there cannot leave it
    /// here either. A member that grew its own encoder would still pass the
    /// first half.
    // covers: Core\Router::urlSigned
    #[test]
    fn url_signed_launders_for_the_url_path_sink_exactly_as_url_does() {
        let row = |name: &str| {
            super::CLASS
                .members()
                .find(|member| member.name == name)
                .expect("the member is registered")
        };
        assert!(matches!(row("url").return_ty, crate::registry::CoreTy::Str));
        assert!(matches!(
            row("urlSigned").return_ty,
            crate::registry::CoreTy::Str
        ));

        let template = docs_template();
        // Every byte a URL gives a meaning to, in one capture: a member that
        // escaped one set too few would leave the segment here.
        let mut params = nvs_runtime::NvsArray::new();
        params.set(nvs_runtime::NvsStr::new(b"slug"), Value::text("a/b?c#d e"));
        let params = Value::array(params);
        let ring = crate::keyring::tests::ring_of(&[&[7; 32]]);

        let plain_template = Value::text(&template);
        let plain = linked(
            super::nvs_core_router_link::HELPER,
            &[plain_template, params],
        );
        let (signed_template, pattern) = (Value::text(&template), Value::text("Docs::show"));
        let signed = linked(
            super::nvs_core_router_link_signed::HELPER,
            &[signed_template, pattern, params, ring, Value::null()],
        );
        [plain_template, signed_template, pattern]
            .into_iter()
            .for_each(dropped);

        assert_eq!(plain, "/docs/a%2Fb%3Fc%23d%20e");
        let (path, token) = signed
            .split_once("?_sig=")
            .expect("the signed link ends in the reserved parameter");
        assert_eq!(path, plain);
        assert!(
            !token.is_empty()
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "the token is unpadded URL-safe base64: {token}"
        );

        dropped(params);
        dropped(ring);
    }

    /// The table the two `signedRoute` cases below match against — one named
    /// route with one `int` capture, which is the shape `urlSigned` signs.
    fn shop() -> nvs_runtime::routes::Routes {
        nvs_runtime::routes::Routes::new(vec![nvs_runtime::routes::Route::new(
            "Get",
            "/shop/{id}",
            "Shop::show",
            None,
            vec![nvs_runtime::routes::Capture {
                name: "id".to_owned(),
                conv: nvs_runtime::routes::CaptureConv::Int,
            }],
        )])
    }

    /// A context answering a request the door has already dealt with.
    ///
    /// `arrived` is the path the request carries and `matched` is the path the
    /// table was asked about — the same thing everywhere except in the case
    /// that proves this member reads the door's answer rather than the URL.
    /// `mount` is what the door stripped, which is a fact about where the unit
    /// is served and never about which route it is.
    fn serving(mount: &str, arrived: &str, matched: Option<&str>, query: &str) -> Ctx {
        serving_in(shop, mount, arrived, matched, query)
    }

    /// [`serving`] over the table `table` builds.
    fn serving_in(
        table: fn() -> nvs_runtime::routes::Routes,
        mount: &str,
        arrived: &str,
        matched: Option<&str>,
        query: &str,
    ) -> Ctx {
        let mut inbound = nvs_runtime::Inbound::new("GET", arrived, query);
        inbound.set_mount(mount, &[], None);
        if let Some(path) = matched {
            inbound.set_route(
                table()
                    .match_request("GET", path)
                    .expect("the table claims the path the case names"),
            );
        }
        let mut ctx = Ctx::new(OutputSink::Sink);
        // The unit's table, as the server sets it: `is` reads the matched
        // row's method from it by the row's index.
        ctx.set_routes(std::sync::Arc::new(table()));
        ctx.set_inbound(inbound);
        ctx
    }

    /// `Core\Request::route()` hands over the row the door matched, read here
    /// through the method a program compares it with, and matches nothing itself: a request
    /// the table claimed nothing for answers `null`, and a program answering no
    /// request is refused.
    // covers: Core\Request::route
    #[test]
    fn request_route_answers_the_door_s_match_and_null_without_one() {
        let mut matched = serving("", "/shop/7", Some("/shop/7"), "");
        let route = nvs_runtime::call(
            crate::request::nvs_core_request_route::HELPER,
            &mut matched,
            &[],
        )
        .expect("a served request can be asked for its route");
        assert!(is_route(&mut matched, route, "Shop::show"));
        dropped(route);

        // The URL would match `/shop/{id}`, but the door claimed nothing, so
        // there is no route, and none is re-derived from the path.
        let mut unmatched = serving("", "/shop/7", None, "");
        let none = nvs_runtime::call(
            crate::request::nvs_core_request_route::HELPER,
            &mut unmatched,
            &[],
        )
        .expect("a request with no route is still a served request");
        assert_eq!(
            none.tag(),
            Some(nvs_runtime::Tag::Null),
            "no row was matched, so the answer is `null`"
        );

        assert!(
            nvs_runtime::call(
                crate::request::nvs_core_request_route::HELPER,
                &mut Ctx::new(OutputSink::Sink),
                &[]
            )
            .is_err(),
            "a program answering no request has no route to read"
        );
    }

    /// `Core\Router::signedRoute($ring)` over that context — the matched
    /// route's method, or the sentence it refused with.
    fn verified(ctx: &mut Ctx, ring: Value) -> Result<String, String> {
        let answered = nvs_runtime::call(super::nvs_core_router_signed_route::HELPER, ctx, &[ring]);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        let matched = match answered {
            Ok(matched) => matched,
            Err(_) => {
                return Err(refusal.expect("a refusal leaves its message on the context"));
            }
        };
        // Read through the row index `is` reads, so that a match built with
        // its slots the wrong way round fails here.
        let name = super::matched_handler(ctx, matched)
            .expect("a match is a `Core\\Router\\Match`")
            .expect("the matched row is in the table")
            .to_owned();
        dropped(matched);
        Ok(name)
    }

    /// One signed link for route `Shop::show`, as the path and query a request
    /// would arrive carrying.
    fn signed_link(ring: Value, id: i64) -> (String, String) {
        let template = format!(
            "{}/shop{}{}id",
            super::link::LITERAL as char,
            super::link::PIECE_SEPARATOR,
            super::link::REQUIRED as char
        );
        let mut params = nvs_runtime::NvsArray::new();
        params.set(nvs_runtime::NvsStr::new(b"id"), Value::int(id));
        let params = Value::array(params);
        let template = Value::text(&template);
        // The route's path pattern, which is what is signed.
        let pattern = Value::text("/shop/{id}");
        let link = linked(
            super::nvs_core_router_link_signed::HELPER,
            &[template, pattern, params, ring, Value::null()],
        );
        [template, pattern, params].into_iter().for_each(dropped);
        let (path, query) = link.split_once('?').expect("a signed link carries `_sig`");
        (path.to_owned(), query.to_owned())
    }

    /// `match` and `methodsFor` take a path of any length. Neither makes a list
    /// of all its segments, and each copy of a capture asks the memory limit
    /// first.
    // covers: Core\Router::match
    // covers: Core\Router::methodsFor
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    #[test]
    fn a_match_of_a_long_path_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit_in;
        use nvs_runtime::OwnedValue;
        use nvs_runtime::routes::{Route, Routes};

        let row = |verb: &str, path: &str| Route::new(verb, path, "Files::send", None, Vec::new());
        let table = std::sync::Arc::new(Routes::new(vec![
            row("Get", "/files/{rest...}"),
            row("Post", "/files/{rest...}"),
            row("Get", "/{folder}/{rest...}"),
            row("Get", "/names/{name}"),
        ]));
        let get = Value::enum_int(super::method_case("Get").expect("`Get` is a case"));
        let past = [
            ("separators alone", "/".repeat(4 << 20)),
            ("a rest capture", format!("/files/{}", "a/".repeat(2 << 20))),
            (
                "escapes in a rest capture",
                format!("/files/{}", "%41/".repeat(1 << 20)),
            ),
            (
                "one long segment",
                format!("/names/{}", "%41".repeat(1 << 20)),
            ),
        ]
        .map(|(name, path)| {
            let path = OwnedValue::text(&path);
            let asked = |helper: nvs_runtime::Helper, args: &[Value]| {
                most_past_the_limit_in(|ctx| {
                    ctx.set_routes(std::sync::Arc::clone(&table));
                    if let Ok(answer) = nvs_runtime::call(helper, ctx, args) {
                        dropped(answer);
                    }
                })
            };
            (
                name,
                asked(super::nvs_core_router_match::HELPER, &[get, path.get()]),
                asked(super::nvs_core_router_methods_for::HELPER, &[path.get()]),
            )
        });
        assert!(
            past.iter()
                .all(|(_, matched, methods)| *matched < 256 << 10 && *methods < 256 << 10),
            "bytes past the limit, for `match` and `methodsFor`: {past:?}"
        );
    }

    /// A key of `$params` may be long. The check of the keys reads each one
    /// where it is and copies none.
    // covers: Core\Router::url
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    #[test]
    fn a_long_key_of_a_link_is_not_copied() {
        use crate::tests::limit::most_past_the_limit_in;
        use nvs_runtime::{NvsArray, NvsStr, OwnedValue};

        let row = nvs_runtime::routes::Route::new("Get", "/docs", "Docs::show", None, Vec::new());
        let mut map = NvsArray::new();
        map.set(NvsStr::new("k".repeat(20 << 20).as_bytes()), Value::int(1));
        let params = OwnedValue::from(map);
        let past = most_past_the_limit_in(|ctx| {
            let checked = super::check_value_params(ctx, &row, &params.get(), "url");
            assert!(checked.is_err(), "the route has no such key");
        });
        assert!(past < 64 << 10, "{past} bytes past the limit");
    }

    /// A link writes each value once into one text, which asks the memory limit
    /// before each growth, and so does the copy that adds the token of a
    /// signed link.
    #[cfg_attr(miri, ignore = "it writes many megabytes")]
    #[test]
    fn a_link_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit;
        use nvs_runtime::{NvsArray, NvsStr, OwnedValue};

        let link = super::nvs_core_router_link::HELPER;
        let signed = super::nvs_core_router_link_signed::HELPER;
        let template = |captures: &[(u8, &str)]| {
            let mut text = format!("{}/docs", super::link::LITERAL as char);
            for (tag, name) in captures {
                text.push(super::link::PIECE_SEPARATOR);
                text.push(*tag as char);
                text.push_str(name);
            }
            OwnedValue::text(&text)
        };
        let params = |entries: &[(&str, &OwnedValue)]| {
            let mut map = NvsArray::new();
            for (key, value) in entries {
                map.set(NvsStr::new(key.as_bytes()), (*value).clone().into_raw());
            }
            OwnedValue::from(map)
        };

        let slashes = OwnedValue::text(&"/".repeat(1 << 20));
        let accents = OwnedValue::text(&"é".repeat(1 << 20));
        let shared = OwnedValue::text(&"a".repeat(512 << 10));
        let names = (0..32).map(|at| format!("c{at}")).collect::<Vec<_>>();
        let captures = names
            .iter()
            .map(|name| (super::link::REQUIRED, name.as_str()))
            .collect::<Vec<_>>();
        let every = names
            .iter()
            .map(|name| (name.as_str(), &shared))
            .collect::<Vec<_>>();

        let rest = template(&[(super::link::REST, "path")]);
        let required = template(&[(super::link::REQUIRED, "path")]);
        let many = template(&captures);
        let none = template(&[]);
        let ring = crate::keyring::tests::ring_of(&[&[7; 32]]);
        let pattern = OwnedValue::text("/docs/{path}");
        let plain = params(&[("path", &shared)]);

        let past = [
            ("many short segments", &rest, params(&[("path", &slashes)])),
            ("a long value", &required, params(&[("path", &accents)])),
            ("one text in many captures", &many, params(&every)),
            ("a long query", &none, params(&[("q", &accents)])),
        ]
        .map(|(name, template, params)| {
            (
                name,
                most_past_the_limit(link, &[template.get(), params.get()]),
            )
        });
        let past_signed = most_past_the_limit(
            signed,
            &[
                required.get(),
                pattern.get(),
                plain.get(),
                ring,
                Value::null(),
            ],
        );
        dropped(ring);
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10) && past_signed < 256 << 10,
            "bytes past the limit: {past:?}, and {past_signed} for a signed link"
        );
    }

    /// The property the pair exists for, and the one a signature over the
    /// assembled path cannot have: one compiled table serves at `/ModuleA`, at
    /// `/ModuleB` or at `/` (`rule:http-server/a-mount-table-expands-at-boot`),
    /// and a link minted before an operator remounted still verifies after.
    ///
    /// Asserted over two requests that differ *only* in what the door stripped,
    /// because that is exactly what a remount changes: the same link, the same
    /// ring, the same match, and the same answer. `crate::uri`'s
    /// `the_same_link_signed_as_a_path_stops_verifying_when_the_mount_moves` is
    /// the other half — the door where the same move is fatal.
    #[test]
    fn url_signed_verifies_through_signed_route_after_the_mount_prefix_changes() {
        let ring = crate::keyring::tests::ring_of(&[&[7; 32]]);
        let (path, query) = signed_link(ring, 7);
        assert_eq!(path, "/shop/7", "the link is minted mounted nowhere");

        let mut here = serving("/ModuleA", &path, Some(&path), &query);
        let mut moved = serving("/ModuleB", &path, Some(&path), &query);
        assert_eq!(
            verified(&mut here, ring),
            Ok("Shop::show".to_owned()),
            "the link verifies where it was minted"
        );
        assert_eq!(
            verified(&mut moved, ring),
            verified(&mut here, ring),
            "and says the same thing one remount later"
        );

        dropped(ring);
    }

    /// `rule:core-classes/router-signed-url`: a link signs the route's path
    /// pattern and its values, and no method. So a link minted before the
    /// route's method was renamed still verifies against the renamed table.
    #[test]
    fn url_signed_verifies_after_the_route_s_method_is_renamed() {
        fn renamed() -> nvs_runtime::routes::Routes {
            nvs_runtime::routes::Routes::new(vec![nvs_runtime::routes::Route::new(
                "Get",
                "/shop/{id}",
                "Shop::display",
                None,
                vec![nvs_runtime::routes::Capture {
                    name: "id".to_owned(),
                    conv: nvs_runtime::routes::CaptureConv::Int,
                }],
            )])
        }
        let ring = crate::keyring::tests::ring_of(&[&[7; 32]]);
        let (path, query) = signed_link(ring, 7);

        let mut after = serving_in(renamed, "", &path, Some(&path), &query);
        assert_eq!(
            verified(&mut after, ring),
            Ok("Shop::display".to_owned()),
            "the link minted for `Shop::show` verifies on the renamed method"
        );

        dropped(ring);
    }

    /// `rule:routing/matched-once-before-the-handler` read at this door: the
    /// captures the payload is rebuilt from are the door's match, and the URL
    /// is never asked what it says.
    ///
    /// The two halves are asserted against each other rather than described. A
    /// request whose *path* says `id = 9` while the match the door recorded
    /// says `id = 7` still verifies a token minted for `7`, which a member that
    /// re-parsed the path could not do; and a request whose path would match
    /// the table but which carries no match refuses, which a member that
    /// matched for itself could not do. Either one alone is satisfied by a
    /// member that reads the right thing for the wrong reason.
    // covers: Core\Router::signedRoute
    #[test]
    fn signed_route_verifies_against_the_match_the_server_already_made_and_reparses_nothing() {
        let ring = crate::keyring::tests::ring_of(&[&[7; 32]]);
        let (path, query) = signed_link(ring, 7);

        let mut elsewhere = serving("", "/shop/9", Some(&path), &query);
        assert_eq!(
            verified(&mut elsewhere, ring),
            Ok("Shop::show".to_owned()),
            "the payload is the recorded match's, so the path it arrived on is not read"
        );

        let mut unmatched = serving("", &path, None, &query);
        let refused = verified(&mut unmatched, ring)
            .expect_err("a request the door claimed nothing for carries no signed route");
        assert!(
            refused.contains("carries no signature"),
            "and it is the one sentence rather than a second one: {refused}"
        );

        dropped(ring);
    }

    /// `Core\Router::dispatch` over a hand-built unit: a gate, a handler
    /// class and a `Parses` class, each method a fake compiled function that
    /// writes what it was handed into [`HEARD`].
    mod dispatching {
        use std::cell::{Cell, RefCell};
        use std::sync::Arc;

        use nvs_runtime::commands::CaseValue;
        use nvs_runtime::routes::{
            Capture, CaptureConv, Param, QueryDefault, QueryParam, Route, Routes,
        };
        use nvs_runtime::{
            ClassTable, Ctx, ErrorClass, Inbound, MethodRow, NvsFn, NvsObj, OK, OutputSink, THROWN,
            Tag, ThrownClass, Value,
        };

        /// What the fake `allows` does.
        #[derive(Clone, Copy)]
        enum Allows {
            Yes,
            No,
            Throws,
        }

        thread_local! {
            /// Every call a fake received, in order.
            static HEARD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
            /// What the gate's `allows` does on this thread.
            static ALLOWS: Cell<Allows> = const { Cell::new(Allows::Yes) };
            /// Whether a handler throws on this thread.
            static HANDLER_THROWS: Cell<bool> = const { Cell::new(false) };
            /// Whether the gate's `respond` throws on this thread.
            static RESPOND_THROWS: Cell<bool> = const { Cell::new(false) };
        }

        fn heard(line: String) {
            HEARD.with_borrow_mut(|lines| lines.push(line));
        }

        /// `null`, a class value, an object, or something else, as a fake logs
        /// an argument. A static handler's receiver is its class value, as a
        /// compiled static call passes it.
        fn shape(value: Value) -> &'static str {
            if value.tag() == Some(Tag::Null) {
                "null"
            } else if value.tag() == Some(Tag::Class) {
                "class"
            } else if value.obj_ptr().is_some() {
                "object"
            } else {
                "other"
            }
        }

        /// Releases the `count` slots a compiled function owns.
        #[expect(
            unsafe_code,
            reason = "each fake is handed `count` live values it owns, as compiled code is"
        )]
        unsafe fn release_all(args: *const Value, count: usize) {
            for index in 0..count {
                unsafe { drop(nvs_runtime::OwnedValue::from_raw(*args.add(index))) };
            }
        }

        #[expect(
            unsafe_code,
            reason = "compiled code's own signature: two live values and a live result slot"
        )]
        unsafe extern "C" fn gate_allows(
            ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            heard(format!("allows {}", shape(unsafe { *args.add(1) })));
            unsafe { release_all(args, 2) };
            match ALLOWS.get() {
                Allows::Yes => unsafe { *out = Value::bool(true) },
                Allows::No => unsafe { *out = Value::bool(false) },
                Allows::Throws => {
                    unsafe { (*ctx).set_pending("not today") };
                    return THROWN;
                }
            }
            OK
        }

        #[expect(
            unsafe_code,
            reason = "compiled code's own signature: three live values and a live result slot"
        )]
        unsafe extern "C" fn gate_refused(
            _ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            let (reason, route) = unsafe { (*args.add(1), *args.add(2)) };
            heard(format!("refused {} {}", reason.bits(), shape(route)));
            unsafe {
                release_all(args, 3);
                *out = Value::null();
            }
            OK
        }

        #[expect(
            unsafe_code,
            reason = "compiled code's own signature: three live values and a live result slot"
        )]
        unsafe extern "C" fn gate_failed(
            _ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            let (route, error) = unsafe { (*args.add(1), *args.add(2)) };
            heard(format!("failed {} {}", shape(route), shape(error)));
            unsafe {
                release_all(args, 3);
                *out = Value::null();
            }
            OK
        }

        #[expect(
            unsafe_code,
            reason = "compiled code's own signature: three live values and a live result slot"
        )]
        unsafe extern "C" fn gate_respond(
            ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            let (route, value) = unsafe { (*args.add(1), *args.add(2)) };
            heard(format!("respond {} {:?}", shape(route), value.as_int()));
            unsafe { release_all(args, 3) };
            if RESPOND_THROWS.get() {
                unsafe { (*ctx).set_pending("the page cannot be drawn") };
                return THROWN;
            }
            unsafe { *out = Value::null() };
            OK
        }

        /// One handler body, logged under `name` with the capture it was given.
        /// It returns the capture plus one, whatever its row says, so a case
        /// can tell a value `dispatch` released from one it handed on.
        #[expect(
            unsafe_code,
            reason = "compiled code's own signature: two live values and a live result slot"
        )]
        unsafe fn handler(name: &str, ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
            let (this, id) = unsafe { (*args, *args.add(1)) };
            heard(format!("{name} {} {:?}", shape(this), id.as_int()));
            unsafe { release_all(args, 2) };
            if HANDLER_THROWS.get() {
                unsafe { (*ctx).set_pending("the shop is closed") };
                return THROWN;
            }
            unsafe { *out = Value::int(id.as_int().unwrap_or_default() + 1) };
            OK
        }

        #[expect(unsafe_code, reason = "as `handler`")]
        unsafe extern "C" fn shop_show(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
            unsafe { handler("show", ctx, args, out) }
        }

        #[expect(unsafe_code, reason = "as `handler`")]
        unsafe extern "C" fn shop_edit(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
            unsafe { handler("edit", ctx, args, out) }
        }

        /// A `Parses` class's `parse` that throws, as `refusing_parse` above.
        #[expect(unsafe_code, reason = "as `gate_allows`")]
        unsafe extern "C" fn slug_parse(
            ctx: *mut Ctx,
            args: *const Value,
            _out: *mut Value,
        ) -> i32 {
            unsafe {
                release_all(args, 2);
                (*ctx).set_pending("a slug is lower case and digits");
            }
            THROWN
        }

        /// A value a query handler was given, as its log line writes it.
        fn written(value: Value) -> String {
            if let Some(number) = value.as_int() {
                number.to_string()
            } else if let Some(number) = value.as_uint() {
                number.to_string()
            } else if let Some(text) = value.as_text() {
                format!("{text:?}")
            } else {
                shape(value).to_owned()
            }
        }

        /// A static handler logged under `name` with each of its `count`
        /// parameters, which returns `null`.
        #[expect(unsafe_code, reason = "as `handler`")]
        unsafe fn query_handler(
            name: &str,
            count: usize,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            let given: Vec<String> = (1..=count)
                .map(|index| written(unsafe { *args.add(index) }))
                .collect();
            heard(format!("{name} {}", given.join(" ")));
            unsafe {
                release_all(args, count + 1);
                *out = Value::null();
            }
            OK
        }

        #[expect(unsafe_code, reason = "as `handler`")]
        unsafe extern "C" fn shop_search(
            _ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            unsafe { query_handler("search", 2, args, out) }
        }

        #[expect(unsafe_code, reason = "as `handler`")]
        unsafe extern "C" fn shop_tagged(
            _ctx: *mut Ctx,
            args: *const Value,
            out: *mut Value,
        ) -> i32 {
            unsafe { query_handler("tagged", 1, args, out) }
        }

        /// A `Parses` class's `parse` that accepts any text and returns it
        /// behind `tag:`, so a case can tell it ran.
        #[expect(unsafe_code, reason = "as `gate_allows`")]
        unsafe extern "C" fn tag_parse(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
            let text = unsafe { *args.add(1) }
                .as_text()
                .unwrap_or_default()
                .to_owned();
            unsafe {
                release_all(args, 2);
                *out = Value::text(&format!("tag:{text}"));
            }
            OK
        }

        fn row(name: &str, code: NvsFn, params: &[&str]) -> MethodRow {
            MethodRow {
                name: name.into(),
                code: code as *const u8,
                arity: u32::try_from(params.len()).expect("a handful"),
                // Every nibble is "any", so no argument is refused on its tag.
                param_tags: u64::MAX,
                param_names: params.iter().map(|param| (*param).to_owned()).collect(),
                param_types: Default::default(),
                public: true,
                protected: false,
                native: false,
                param_classes: Default::default(),
                param_checks: Default::default(),
                // The handlers the routes reach as static methods, and the
                // `parse` hooks, are called through `call_static`.
                is_static: matches!(name, "show" | "list" | "search" | "tagged" | "parse"),
                by_reference: false,
                declaring: None,
            }
        }

        /// The route table every case below uses.
        fn table() -> Routes {
            let id = || {
                vec![Capture {
                    name: "id".to_owned(),
                    conv: CaptureConv::Int,
                }]
            };
            Routes::new(vec![
                Route::new("Get", "/shop/{id}", "App\\Shop::show", None, id())
                    .with_static_handler(),
                Route::new("Post", "/shop/{id}", "App\\Shop::edit", None, id()),
                Route::new("Get", "/page/{id}", "App\\Shop::list", None, id())
                    .with_static_handler(),
                Route::new(
                    "Get",
                    "/deploy/{id}",
                    "App\\Shop::show",
                    None,
                    vec![Capture {
                        name: "id".to_owned(),
                        conv: CaptureConv::Parses("App\\Slug".to_owned()),
                    }],
                )
                .with_static_handler(),
                Route::new("Get", "/value/{id}", "App\\Shop::show", None, id())
                    .with_static_handler()
                    .with_returned_value(),
                Route::new("Get", "/search", "App\\Shop::search", None, Vec::new())
                    .with_static_handler()
                    .with_queries(vec![
                        QueryParam {
                            name: "page".to_owned(),
                            conv: CaptureConv::Uint,
                            default: QueryDefault::Given(Param::Uint(1)),
                        },
                        QueryParam {
                            name: "mode".to_owned(),
                            conv: CaptureConv::Enum {
                                class: "App\\Mode".to_owned(),
                                cases: vec![
                                    ("fast".to_owned(), CaseValue::Int(10)),
                                    ("slow".to_owned(), CaseValue::Int(20)),
                                ],
                            },
                            default: QueryDefault::Required,
                        },
                    ]),
                Route::new("Get", "/tagged", "App\\Shop::tagged", None, Vec::new())
                    .with_static_handler()
                    .with_queries(vec![QueryParam {
                        name: "tag".to_owned(),
                        conv: CaptureConv::Parses("App\\Tag".to_owned()),
                        default: QueryDefault::Required,
                    }]),
            ])
        }

        /// A context answering `verb path` with the door's match, plus the
        /// gate to hand `dispatch`. `HEARD` starts empty and `allows` says yes.
        /// The gate declares a `respond` method and does not implement
        /// `Core\Router\Responder`.
        fn serving(verb: &str, path: &str) -> (Ctx, Value) {
            serving_with(verb, path, "", false)
        }

        /// [`serving`], with a gate that implements `Core\Router\Responder`.
        fn responding(verb: &str, path: &str) -> (Ctx, Value) {
            serving_with(verb, path, "", true)
        }

        /// [`serving`] for a `GET` of `path` with the raw query string `query`.
        fn querying(path: &str, query: &str) -> (Ctx, Value) {
            serving_with("GET", path, query, false)
        }

        fn serving_with(verb: &str, path: &str, query: &str, responder: bool) -> (Ctx, Value) {
            HEARD.with_borrow_mut(Vec::clear);
            ALLOWS.set(Allows::Yes);
            HANDLER_THROWS.set(false);
            RESPOND_THROWS.set(false);
            let mut classes = ClassTable::new();
            let error = classes.define(
                "RuntimeError",
                &["message", "previous", "backtrace", "location"],
                &[],
            );
            let gate = classes.define("App\\Gate", &[] as &[&str], &[]);
            let shop = classes.define("App\\Shop", &[] as &[&str], &[]);
            let slug = classes.define("App\\Slug", &[] as &[&str], &[]);
            let tag = classes.define("App\\Tag", &[] as &[&str], &[]);
            #[expect(
                unsafe_code,
                reason = "each row's address is a function of this test that reads the slots \
                          the row declares, or one nothing here calls"
            )]
            unsafe {
                classes.set_methods(
                    gate,
                    vec![
                        row("allows", gate_allows, &["route"]),
                        row("refused", gate_refused, &["reason", "route"]),
                        row("failed", gate_failed, &["route", "error"]),
                        row("respond", gate_respond, &["route", "value"]),
                    ],
                );
            }
            if responder {
                classes.set_responder(gate);
            }
            #[expect(
                unsafe_code,
                reason = "each row's address is a function of this test that reads the slots \
                          the row declares, or one nothing here calls"
            )]
            unsafe {
                classes.set_methods(
                    shop,
                    vec![
                        row("show", shop_show, &["id"]),
                        row("edit", shop_edit, &["id"]),
                        row("list", shop_show, &["page"]),
                        row("search", shop_search, &["page", "mode"]),
                        row("tagged", shop_tagged, &["tag"]),
                    ],
                );
            }
            #[expect(
                unsafe_code,
                reason = "each row's address is a function of this test that reads the slots \
                          the row declares, or one nothing here calls"
            )]
            unsafe {
                classes.set_methods(slug, vec![row("parse", slug_parse, &["s"])]);
            }
            #[expect(
                unsafe_code,
                reason = "each row's address is a function of this test that reads the slots \
                          the row declares, or one nothing here calls"
            )]
            unsafe {
                classes.set_methods(tag, vec![row("parse", tag_parse, &["s"])]);
            }
            let routes = table();
            let mut inbound = Inbound::new(verb, path, query);
            if let Some(matched) = routes.match_request(verb, path) {
                inbound.set_route(matched);
            }
            let mut ctx = Ctx::new(OutputSink::Sink);
            ctx.set_runtime_error_class(ErrorClass::new(Arc::new(classes), error));
            ctx.set_routes(Arc::new(routes));
            ctx.set_inbound(inbound);
            let desc = ctx.class_desc("App\\Gate").expect("the gate class");
            #[expect(
                unsafe_code,
                reason = "the descriptor is the table's, which the context holds"
            )]
            let gate = Value::object(unsafe { NvsObj::new(desc) });
            (ctx, gate)
        }

        /// `dispatch($gate)`, then what the fakes heard and the status set.
        fn dispatched(
            ctx: &mut Ctx,
            gate: Value,
        ) -> (Result<(), String>, Vec<String>, Option<u16>) {
            let outcome =
                nvs_runtime::call(super::super::nvs_core_router_dispatch::HELPER, ctx, &[gate])
                    .map(|_| ())
                    .map_err(|_| ctx.take_pending().unwrap_or_default().into_owned());
            #[expect(
                unsafe_code,
                reason = "this frame built the gate and owns exactly its one reference"
            )]
            drop(unsafe { nvs_runtime::OwnedValue::from_raw(gate) });
            (
                outcome,
                HEARD.with_borrow_mut(std::mem::take),
                ctx.take_status(),
            )
        }

        // covers: Core\Router::dispatch
        #[test]
        fn a_path_no_route_claims_is_a_404_and_one_under_another_verb_is_a_405() {
            let (mut ctx, gate) = serving("GET", "/nowhere");
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["refused 0 null"]);
            assert_eq!(status, Some(404));
            assert!(ctx.take_headers().is_empty(), "a `404` names no verbs");

            let (mut ctx, gate) = serving("DELETE", "/shop/7");
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["refused 1 null"]);
            assert_eq!(status, Some(405));
            let headers = ctx.take_headers();
            assert_eq!(headers.len(), 1);
            assert_eq!(
                (&*headers[0].name, &*headers[0].value),
                ("Allow", "GET, POST")
            );
        }

        #[test]
        fn a_static_handler_runs_after_allows_with_its_capture_bound_by_name() {
            let (mut ctx, gate) = serving("GET", "/shop/7");
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            // A static method's slot 0 is the called class, which reads as
            // `null` and not as an object.
            assert_eq!(heard, ["allows object", "show class Some(7)"]);
            assert_eq!(status, None, "a handler that runs sets its own status");
        }

        #[test]
        fn an_instance_handler_runs_on_an_instance_built_with_no_argument() {
            let (mut ctx, gate) = serving("POST", "/shop/7");
            let (outcome, heard, _) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["allows object", "edit object Some(7)"]);
        }

        #[test]
        fn allows_answering_false_or_throwing_is_a_403_and_the_handler_never_runs() {
            for allows in [Allows::No, Allows::Throws] {
                let (mut ctx, gate) = serving("GET", "/shop/7");
                ALLOWS.set(allows);
                let (outcome, heard, status) = dispatched(&mut ctx, gate);
                assert_eq!(outcome, Ok(()));
                assert_eq!(heard, ["allows object", "refused 3 object"]);
                assert_eq!(status, Some(403));
                assert!(
                    ctx.pending().is_none(),
                    "the throw from `allows` was handled"
                );
            }
        }

        #[test]
        fn a_capture_whose_class_throws_is_a_400_before_allows() {
            let (mut ctx, gate) = serving("GET", "/deploy/PROD");
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["refused 6 null"]);
            assert_eq!(status, Some(400));
        }

        #[test]
        fn a_handler_that_throws_is_a_500_and_failed_gets_the_error() {
            let (mut ctx, gate) = serving("GET", "/shop/7");
            HANDLER_THROWS.set(true);
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(
                heard,
                [
                    "allows object",
                    "show class Some(7)",
                    "failed object object"
                ]
            );
            assert_eq!(status, Some(500));
        }

        #[test]
        fn a_responder_is_handed_the_value_a_route_method_returns() {
            let (mut ctx, gate) = responding("GET", "/value/7");
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(
                heard,
                [
                    "allows object",
                    "show class Some(7)",
                    "respond object Some(8)"
                ]
            );
            assert_eq!(status, None, "`respond` sets its own status");
        }

        #[test]
        fn a_void_route_method_never_reaches_respond() {
            let (mut ctx, gate) = responding("GET", "/shop/7");
            let (outcome, heard, _) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["allows object", "show class Some(7)"]);
        }

        #[test]
        fn a_route_method_that_throws_reaches_failed_and_not_respond() {
            let (mut ctx, gate) = responding("GET", "/value/7");
            HANDLER_THROWS.set(true);
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(
                heard,
                [
                    "allows object",
                    "show class Some(7)",
                    "failed object object"
                ]
            );
            assert_eq!(status, Some(500));
        }

        #[test]
        fn an_error_respond_throws_is_thrown_by_dispatch() {
            let (mut ctx, gate) = responding("GET", "/value/7");
            RESPOND_THROWS.set(true);
            let (outcome, heard, _) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Err("the page cannot be drawn".to_owned()));
            assert_eq!(
                heard,
                [
                    "allows object",
                    "show class Some(7)",
                    "respond object Some(8)"
                ]
            );
        }

        /// The gate declares `respond`, and the name alone never decides that
        /// `dispatch` calls it.
        #[test]
        fn a_gate_that_is_not_a_responder_drops_the_value() {
            let (mut ctx, gate) = serving("GET", "/value/7");
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["allows object", "show class Some(7)"]);
            assert_eq!(status, None);
        }

        #[test]
        fn a_parameter_no_capture_fills_throws_and_the_handler_never_runs() {
            let (mut ctx, gate) = serving("GET", "/page/2");
            let (outcome, heard, _) = dispatched(&mut ctx, gate);
            let said = outcome.expect_err("`$page` has no capture");
            assert!(said.contains("`$page`"), "{said}");
            assert_eq!(heard, ["allows object"]);
        }

        // covers: Core\Router::dispatch
        #[test]
        fn a_query_parameter_receives_its_key_converted_and_an_enum_its_case_value() {
            let (mut ctx, gate) = querying("/search", "page=3&mode=slow");
            let (outcome, heard, status) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["allows object", "search 3 20"]);
            assert_eq!(status, None);
        }

        #[test]
        fn an_absent_optional_query_key_gives_the_declared_default() {
            let (mut ctx, gate) = querying("/search", "mode=fast");
            let (outcome, heard, _) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["allows object", "search 1 10"]);
        }

        /// The query parser decodes the value once, and the class receives
        /// that text: `%2541` arrives as `%41` and not as `A`.
        #[test]
        fn a_parses_query_value_is_decoded_once_and_reaches_the_class() {
            let (mut ctx, gate) = querying("/tagged", "tag=a+b%2541");
            let (outcome, heard, _) = dispatched(&mut ctx, gate);
            assert_eq!(outcome, Ok(()));
            assert_eq!(heard, ["allows object", "tagged \"tag:a b%41\""]);
        }

        /// A bad value, a missing required key, a repeated key and a list are
        /// each a `400`, told the match, and neither `allows` nor the handler
        /// runs (`rule:routing/a-bad-query-value-is-a-400`).
        #[test]
        fn a_query_value_that_does_not_bind_is_a_400_before_allows() {
            for query in [
                "mode=fast&page=-1",
                "mode=medium",
                "page=2",
                "mode=fast&mode=slow",
                "mode=fast&page=1&page=2",
                "mode[]=fast",
            ] {
                let (mut ctx, gate) = querying("/search", query);
                let (outcome, heard, status) = dispatched(&mut ctx, gate);
                assert_eq!(outcome, Ok(()), "{query}");
                assert_eq!(heard, ["refused 6 object"], "{query}");
                assert_eq!(status, Some(400), "{query}");
                assert!(ctx.pending().is_none(), "{query}: the throw was handled");
            }
        }

        #[test]
        fn a_program_with_no_routes_or_no_request_throws_a_logic_error() {
            let mut no_routes = Ctx::new(OutputSink::Sink);
            no_routes.set_inbound(Inbound::new("GET", "/shop/7", ""));
            let mut no_request = Ctx::new(OutputSink::Sink);
            no_request.set_routes(Arc::new(table()));
            for ctx in [&mut no_routes, &mut no_request] {
                assert!(
                    nvs_runtime::call(
                        super::super::nvs_core_router_dispatch::HELPER,
                        ctx,
                        &[Value::null()]
                    )
                    .is_err()
                );
                assert_eq!(
                    ctx.pending_class().as_deref(),
                    Some(ThrownClass::Logic.name())
                );
            }
        }
    }
}
