//! `Core\Request` — the request a program is answering, replacing `$_GET`,
//! `$_POST`, `$_COOKIE`, `$_FILES`, `$_REQUEST` and `filter_input`
//! (`rule:statements/no-host-populated-variables`).
//!
//! # What is here, and what is not
//!
//! Every one of `Core\Request`'s members but two: `method`, `isHead`, `path`
//! and `queryParameter` — the request
//! *line*, and the one fact reporting a `HEAD` as a `Get` would otherwise lose
//! — `header`, `headers` and `cookie`, the fields that arrived with it, and
//! `body`, `bodyStream`, `files`, `formField` and `json`, the five members here that
//! read what arrived **after** all of those — the same
//! [`nvs_runtime::RequestBody`]
//! pulled to its end into one value, walked a chunk at a time, walked as the
//! parts a `multipart/form-data` body declares
//! (`rule:http-server/an-upload-is-received-only-through-files`
//! , the parse itself being [`crate::multipart`]'s), read to its end as
//! the form it submitted (`formField` is the one of the five that reads
//! either the octets or a parse another reader left behind — [`claim_body`]),
//! or decoded as the one JSON document those octets spell, which is
//! [`crate::json`]'s reader over this module's hold.
//!
//! Then `clientIp`, `scheme` and `host`, the three facts the request arrived
//! *on* rather than in, none of which this module decides: `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s
//! walk settles an address and a scheme at the door and
//! [`nvs_runtime::Inbound`] carries the answer, while the authority is the
//! `Host` line already among its headers, normalised by [`host_named`] and
//! never read out of a forwarded one.
//!

//! # There is no request here, and that is a throw
//!
//! Every member refuses when the context is answering no request —
//! `rule:security/request-state-throws-in-an-isolate`'s rule, which that
//! rule states for a *spawned isolate* and this module applies one step
//! wider. A CLI program, a scheduled script, a job worker and a
//! `#[Test]` method are all running with nothing inbound, and an empty string
//! would say the request arrived and sent nothing. Those are different facts,
//! and collapsing them is the silent-wrong-answer failure mode
//! `rule:types/declaration` exists to close:
//! a program that read a path out of a scheduled script and got `""` would
//! route on it.
//!
//! `LogicError` rather than a class of this module's own. It is the `Core\Error`
//! tree's "a bad state" exactly — the program asked a question its own situation has no
//! answer to — and a named class would be a `catch` name for a condition no
//! correct program ever recovers from.
//!
//! # Five members read the body, and what one leaves decides who may follow
//!
//! `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`
//! splits them by what they leave behind rather than by name. `body`, `formField`
//! and `json` **buffer**: they keep what they read — the octets, or over a
//! multipart body the fields alone — so a reader that needs what is held is
//! answered out of it, in any order and any number of times. `bodyStream` and `files`
//! **stream**: they hand the octets to the program as they arrive, keep none of
//! them, and so are the only reader of the body they read. Left unenforced, the
//! reader after a streaming one would answer *plausibly* — an empty string, or
//! a walk that yields nothing — because that is all an exhausted stream can
//! say, and a program would read it as "the peer sent nothing" about bytes it
//! had already been handed.
//!
//! The record is [`nvs_runtime::Inbound::claim_body`] and not a field here,
//! because what is exclusive is the *request*: that carrier's own doc argues
//! for the shape, and [`claim_body`] below is only this class's wording of the
//! refusal. **Each member says what it needs of the body rather than which kind
//! it is** — [`nvs_runtime::BodyNeed`] — because the kinds are not fixed per
//! member: `formField` consumes the wire where it is the first reader and consumes
//! nothing where a hold is already filled. What `json` needs is what `body`
//! needs, so it says so and the matrix answers the rest; it decodes what the
//! hold carries, per call, and the `{maximumDepth?}` bag is therefore the call's
//! rather than the request's.
//! The claim is taken where the reading
//! is **named** — `bodyStream()` claims when the walk is built, long before an
//! `advance()` moves a byte — so a program that names a reading nothing may
//! follow is refused whether or not it walked either, and one that names a
//! reading it may is never refused its second call.
//!
//! # Where a verb becomes a case
//!
//! [`crate::router`]'s `Core\Http\Method` is the closed roster of eight, and
//! this module is the only place a string is turned into one — the gap that
//! module's own doc names. The set is closed precisely so that a verb outside
//! it never reaches a route table, so the parse here is exact and
//! case-sensitive (RFC 9110 § 9.1 makes a method a case-sensitive token) and an
//! unrecognized one is refused rather than mapped to something near it, which
//! is `rule:errors/ambiguous-input-refused`'s
//! rule. **A peer never sees that refusal**: the server answers `501` at the
//! door, before an isolate exists, so what this throw covers is an embedder
//! that wrote a verb of its own onto a context.
//!
//! `HEAD` answers `Get`, which is `Core\Request`'s own rule and not a convenience: a
//! `Get`-only route table must match a `HEAD` request, because a `HEAD` *is* a
//! `Get` whose body is dropped. So `Core\Http\Method::Head` is a case
//! `method()` never answers, and the truth is `isHead`'s to carry — a member
//! this member's shape creates rather than one `Core\Request` would otherwise need, and
//! the reason the two are read off the same token in the same file.
//!
//! # One field, or every one of them
//!
//! `header(string $name): ?tainted string` answers **one** field and `headers():
//! array<array<tainted string>>` answers all of them. Both read
//! [`nvs_runtime::Inbound`]'s list of field lines, which holds one entry per
//! *line* — a name the peer sent twice is two entries there and neither is lost,
//! and this module only reads that list.
//!
//! **A name matches without regard to case**, RFC 9110 § 5.1 making a field name
//! case-insensitive, so `header("Content-Type")` and `header("content-type")` are
//! one question. `headers()` keys its answer by the **lower-cased** name for the
//! same reason: a program that indexed the map would otherwise have to guess the
//! peer's spelling, and two spellings of one name would be two entries of a map
//! HTTP says has one. The convention is here rather than on the carrier because
//! it is a reading of what arrived, exactly as the verb roster is.
//!
//! **A field the peer sent twice is joined by `header` and kept apart by
//! `headers`**, and that is the whole reason both exist. RFC 9110 § 5.3 defines
//! two field lines of one name as equivalent to one value with the lines joined
//! by a comma in the order received, so joining is that section's own equivalence
//! and not `rule:errors/ambiguous-input-refused`'s
//! repair — nothing is dropped and nothing is invented. What joining *does* lose
//! is the line boundary, which matters for a value that may itself contain a
//! comma (`Date` is the standard example), so the exact answer is `headers()`'s
//! and the convenient one is `header`'s. Answering the *first* line was rejected:
//! it is the reading that silently drops what a peer sent, which is the failure
//! mode `rule:types/declaration` exists to
//! close.
//!
//! **What they spend.** `header` walks the list once and allocates only the
//! answer; `headers` allocates one array per distinct name plus one string per
//! line, and finds each line's group in one probe of a map from name to group,
//! so it is linear in the lines. Neither memoizes: the door's own header-count
//! cap bounds every walk of the field lines by a constant, which is what
//! `queryParameter` and `formField` lack.
//!
//! # A cookie is the `Cookie` field, read
//!
//! `cookie(string $name): ?tainted string` parses the same field lines the two
//! members above read, and the carrier holds **no second field for cookies** —
//! so nothing here can hold a set of cookies that disagrees with the headers the
//! request arrived with, which is the state a parsed-once cache would introduce.
//! The parse costs one walk of the `Cookie` lines per call, which the
//! header-count cap bounds.
//!
//! The name is matched **byte for byte**
//! (`rule:errors/cookie-name-bytes`): no dot, space or bracket is substituted in either direction. That
//! mangling is PHP's `register_globals`-era name repair, it is what
//! CVE-2024-2756 was, and the superglobals it served are what
//! `rule:statements/no-host-populated-variables` deleted.
//!
//! **The prefixes are enforced on read**, which is [`cookie_of`]'s doc: a
//! `__Host-` or `__Secure-` name is not visible on a request whose scheme is not
//! `https`, and a `__Host-` name arriving twice is not visible, because a
//! browser holds at most one per host.
//! `Core\Response::addCookie` refuses to *write* a cookie that would not be
//! visible, which is the same rule from the end that can see every attribute.
//!
//! # What `queryParameter` costs, and what it does not carry
//!
//! `queryParameter` parses the raw query string **once per request**, through
//! [`crate::uri::parse_query`] — the same code `Core\Uri::parseQuery` runs, so
//! reproducing PHP's bracket convention there is what lets this member answer
//! the same shape. The *shape* is what is shared and not the element type:
//! `Core\Uri::parseQuery` answers a value's decoded octets as `bytes`, while a served
//! request's parameters are read as text at the door, so this member passes
//! `crate::uri::Values::Text` and keeps the refusal for octets no `string`
//! holds. That enum is the whole of the difference. The first read holds the
//! parsed array on [`nvs_runtime::Inbound`] and every later one is a lookup in
//! it, so a handler that reads P parameters costs O(P). `formField` holds its form
//! the same way. The array is copy-on-write, so handing a reader a reference
//! to part of it is safe — `json()`'s own argument for its document.
//!
//! **`queryString` parses nothing.** It copies the raw text the parse above
//! reads, once per call, percent-encoded as it arrived, so a request that never
//! calls it pays nothing and one that does pays one string. It is the reader
//! for every value a name was sent with, which `queryParameter`'s last-wins
//! lookup keeps one of.
//!
//! **Each reader is typed by how many values it reads.** PHP's bracket
//! convention makes a parameter a `string` *or* a nested array, so the reading
//! is split by shape rather than answered as `mixed`: `queryParameter` and `formField` answer
//! `?tainted string` — one unbracketed value, and `null` for an absent name and
//! for a bracketed one alike — and `queryParameters` and `formFields` answer
//! `array<tainted string>`, the one level of values a bracketed name built, a
//! lone unbracketed value as a list of one, and a `ParseError` for a second
//! level. Anything deeper is `queryParametersAs`'s and `formFieldsAs`'s, read against a shape
//! the program wrote. That is `rule:security/tainted-sources`'s typed reader:
//! the qualifier sits on what a program reaches with no `as` in between, and
//! the read costs no `mixed` dispatch at its use. `json` stays `mixed`, because
//! a document is structure, and `rule:security/taint-propagation` taints text
//! leaving it.

use nvs_runtime::{
    BodyNeed, Ctx, Fault, HeldValue, Inbound, NvsArray, NvsStr, OwnedValue, Scheme, Tag,
    ThrownClass, Value,
};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

/// `Core\Request`'s fully-qualified name, in one place so the registry row and
/// every message quoting it cannot drift apart.
pub(crate) const NAME: &str = r"Core\Request";

/// `Core\Request`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "The request your program is handling: its method, path, query, headers, cookies and \
            body. Text the client sent, such as a header or the body, is `tainted`. A program \
            that answers no request, such as a command-line program, gets a `LogicError` from \
            every method.",
};

/// `Core\Request`, as much of it as the request line answers.
///
/// The rows are in this order: the request line first,
/// then the fields that arrived with it, then what the body spells, then the
/// three facts the request arrived on. `mount` and `route` sit last because
/// each answers a match made before the program ran rather than anything the
/// peer sent.
///
/// The second request-facing class, and the one every value that came
/// from outside the process arrives through: `rule:statements/no-host-populated-variables`'s replacement for
/// `$_GET`, `$_POST`, `$_COOKIE` and `$_FILES`, of which the request line —
/// `method`, `path`, `queryParameter` — is registered. Beside `Core\Server` for the
/// reason that class sits beside `Core\Response`: the two are one request
/// read from two ends. [`crate::request`]'s module doc owns why a program
/// that is answering no request gets a throw rather than an empty answer,
/// and why a verb becomes a `Core\Http\Method` case here and nowhere else.
// rank: 700
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "method",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Enum(crate::router::METHOD_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_method",
            doc: Some(&METHOD_DOC),
        },
        CoreMethod {
            name: "isHead",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_is_head",
            doc: Some(&IS_HEAD_DOC),
        },
        CoreMethod {
            name: "path",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_path",
            doc: Some(&PATH_DOC),
        },
        CoreMethod {
            name: "queryParameter",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_query_parameter",
            doc: Some(&QUERY_DOC),
        },
        CoreMethod {
            name: "queryString",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_query_string",
            doc: Some(&QUERY_STRING_DOC),
        },
        CoreMethod {
            name: "queryParameters",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: FIELD_VALUES,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_query_parameters",
            doc: Some(&QUERY_ARRAY_DOC),
        },
        CoreMethod {
            name: "queryParametersAs",
            names: &[],
            params: &[CoreTy::Options(SHAPE_NAME_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_query_parameters_as",
            doc: Some(&QUERY_AS_DOC),
        },
        CoreMethod {
            name: "header",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_header",
            doc: Some(&HEADER_DOC),
        },
        CoreMethod {
            name: "headers",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Array(&HEADER_LINES),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_headers",
            doc: Some(&HEADERS_DOC),
        },
        CoreMethod {
            name: "cookie",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_cookie",
            doc: Some(&COOKIE_DOC),
        },
        CoreMethod {
            name: "body",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_body",
            doc: Some(&BODY_DOC),
        },
        CoreMethod {
            name: "bytes",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedBytes,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_bytes",
            doc: Some(&BYTES_DOC),
        },
        CoreMethod {
            name: "json",
            names: &[],
            params: &[CoreTy::Options(crate::json::DECODE_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Mixed,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_json",
            doc: Some(&JSON_DOC),
        },
        CoreMethod {
            name: "jsonAs",
            names: &[],
            params: &[CoreTy::Options(crate::json::DECODE_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_json_as",
            doc: Some(&JSON_AS_DOC),
        },
        CoreMethod {
            name: "bodyStream",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(BODY_STREAM_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_body_stream",
            doc: Some(&BODY_STREAM_DOC),
        },
        CoreMethod {
            name: "files",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(FILES_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_files",
            doc: Some(&FILES_DOC),
        },
        CoreMethod {
            name: "formField",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_form_field",
            doc: Some(&POST_DOC),
        },
        CoreMethod {
            name: "formFields",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: FIELD_VALUES,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_form_fields",
            doc: Some(&POST_ARRAY_DOC),
        },
        CoreMethod {
            name: "formFieldsAs",
            names: &[],
            params: &[CoreTy::Options(SHAPE_NAME_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_form_fields_as",
            doc: Some(&POST_AS_DOC),
        },
        CoreMethod {
            name: "clientIp",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_client_ip",
            doc: Some(&CLIENT_IP_DOC),
        },
        CoreMethod {
            name: "scheme",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_scheme",
            doc: Some(&SCHEME_DOC),
        },
        CoreMethod {
            name: "host",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::TaintedStr),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_host",
            doc: Some(&HOST_DOC),
        },
        CoreMethod {
            name: "route",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(crate::router::MATCH_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_route",
            doc: Some(&ROUTE_DOC),
        },
        CoreMethod {
            name: "mount",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(MOUNT_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_mount",
            doc: Some(&MOUNT_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `array<tainted string>` — what one key of `headers()`'s answer holds, and so
/// the element type of that member's own `array<…>`.
///
/// A named constant because it is nested one level: the qualifier has to sit on
/// the value a program actually reaches, exactly as
/// [`CoreTy::TaintedStr`]'s own docs argue for `Core\Jwt::verify`, and there is
/// no `tainted array<T>` for it to sit on instead.
const HEADER_LINES: CoreTy = CoreTy::Array(&CoreTy::TaintedStr);

/// `queryParameters`'s and `formFields`'s answer: the values a bracketed name built,
/// each one text from the peer.
const FIELD_VALUES: CoreTy = CoreTy::Array(&CoreTy::TaintedStr);

/// `Core\Request::method`'s reference card — `rule:core-api/reference-card`.
const METHOD_DOC: MethodDoc = MethodDoc {
    short: "Returns the method of the request, such as `GET` or `POST`, as a case of \
            `Core\\Http\\Method`. A `HEAD` request returns `Get`. Use `isHead` to tell the two \
            apart.",
    params: &[],
    ret: "The `Core\\Http\\Method` case of the request. It is never `Head`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The program is not handling a request, such as a command-line program or a \
               test. It is also thrown when the method is not one of the cases of \
               `Core\\Http\\Method`. The server answers such a request with `501` before your \
               program runs.",
    }],
};

/// `Core\Request::isHead`'s reference card — `rule:core-api/reference-card`.
const IS_HEAD_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the request is a `HEAD` request. `method` returns `Get` for a `HEAD` \
            request, so this is the only way to tell the two apart.",
    params: &[],
    ret: "`true` when the request method is `HEAD`, and `false` for every other method. The \
          server sends no body in the response to a `HEAD` request, so a program can skip the \
          work of building one.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The program is not handling a request.",
    }],
};

/// `Core\Request::path`'s reference card — `rule:core-api/reference-card`.
const PATH_DOC: MethodDoc = MethodDoc {
    short: "Returns the request path without the prefix of the mount that matched. An application \
            reads the same paths wherever it is mounted.",
    params: &[],
    ret: "The rest of the path after the mount prefix, percent-encoded as it arrived. It is \
          `tainted`. `mount()` returns the prefix that was removed.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "This program is not handling a request.",
    }],
};

/// `Core\Request::queryParameter`'s reference card — `rule:core-api/reference-card`.
const QUERY_DOC: MethodDoc = MethodDoc {
    short: "Returns one query-string parameter by its name, as text. The query is read the same \
            way `Core\\Uri::parseQuery` reads it.",
    params: &[ParamDoc {
        name: "name",
        desc: "The parameter's name, decoded. Upper and lower case are different.",
        shape: &[],
    }],
    ret: "The parameter's value as a `tainted string`, or `null` when the query has no parameter \
          with this name. A name with square brackets, such as `tag[]=a`, also gives `null`. Read \
          those values with `queryParameters`. Use `as` to convert the text, for example `as ?int`.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The query string has a percent escape that decodes to bytes that are not \
                   UTF-8.",
        },
    ],
};

/// `Core\Request::queryString`'s reference card — `rule:core-api/reference-card`.
const QUERY_STRING_DOC: MethodDoc = MethodDoc {
    short: "Returns the query string of the request: the text after the first `?`, exactly as it \
            arrived.",
    params: &[],
    ret: "The query string as a `tainted string`. It is not decoded, so `%20` and `+` stay as they \
          are. A request with no `?`, or with nothing after it, gives `\"\"`. A name that is \
          sent twice is in it twice, such as `tag=a&tag=b`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "This program is not handling a request.",
    }],
};

/// `Core\Request::queryParameters`'s reference card — `rule:core-api/reference-card`.
const QUERY_ARRAY_DOC: MethodDoc = MethodDoc {
    short: "Returns every value of one query-string parameter that has square brackets, such as \
            `tag[]=a&tag[]=b`.",
    params: &[ParamDoc {
        name: "name",
        desc: "The parameter's name without the brackets. For `tag[]=a`, the name is `tag`.",
        shape: &[],
    }],
    ret: "An `array<tainted string>`. `tag[]=a&tag[]=b` gives `[\"a\", \"b\"]`, and \
          `filter[color]=red` gives `[\"color\" => \"red\"]`. A name without brackets gives an \
          array with its one value. A name that is not in the query gives an empty array.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The query string has a percent escape that decodes to bytes that are not \
                   UTF-8.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "A value under this name has a second pair of brackets, such as `tag[a][b]=c`. \
                   Read nested values with `queryParametersAs`.",
        },
    ],
};

/// The bag [`nvs_core_request_query_parameters_as`] and [`nvs_core_request_form_fields_as`]
/// share: which subtree of the parameters is read, and nothing else.
///
/// One bag for both because the two members differ in *which* set they parsed,
/// never in what a name means over it — `crate::uri::place`'s bracket
/// convention is one walk, so the option that indexes into its answer is one
/// option. The default is [`Const::Null`] rather than `""`, because the empty
/// name is one `place` already skips and a member cannot then tell "the whole
/// set" from "the field with no name".
const SHAPE_NAME_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "name",
    ty: CoreTy::Text(Qual::Neutral),
    default: Const::Null,
}];

/// `Core\Request::queryParametersAs`'s reference card — `rule:core-api/reference-card`.
const QUERY_AS_DOC: MethodDoc = MethodDoc {
    short: "Reads the query string as the type `T` that you write at the call. Each parameter is \
            text. A field of another type, such as `uint`, converts it like the cast \
            `$text as uint`. Write each string field of `T` as `tainted string`, because the text \
            comes from outside your program. Without `name`, it reads all parameters. With \
            `name`, it reads only the parameters that have this name before the brackets.",
    params: &[ParamDoc {
        name: "name",
        desc: "The name before the brackets. For `price[min]=10`, the name is `price`, and the \
               field `min` of `T` gets `10`. If you leave it out, the whole query string is read.",
        shape: &[],
    }],
    ret: "A new value of the type `T`. If `T` is an array type, such as `array<Filter>`, the \
          result has one `Filter` for each key in the first pair of brackets. For example, \
          `filter[0][min]=10&filter[1][min]=20` with the `name` `filter` gives two. Every call \
          returns a new value.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request. Or `T` is a class without \
                   `#[Core\\Json\\Derive]`.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The query string has a percent escape that decodes to bytes that are not \
                   UTF-8.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "A field that `T` needs is missing, or its value does not convert to the \
                   declared type. It is also thrown when `name` is given and that parameter has \
                   no brackets, as in `price=10`. It is also thrown when the query string has no \
                   parameter with that \
                   `name`, even when every field of `T` is optional. The error has one issue for \
                   each wrong field, so a form can show the whole list. The `path` of an issue \
                   is the place of the field in `T`, such as `min` or `price.min`. Its `message` \
                   is a `tainted string`.",
        },
    ],
};

/// `Core\Request::header`'s reference card — `rule:core-api/reference-card`.
const HEADER_DOC: MethodDoc = MethodDoc {
    short: "Returns the value of one request header by its name.",
    params: &[ParamDoc {
        name: "name",
        desc: "The name of the header. Upper and lower case do not matter, so `Content-Type` and \
               `content-type` are the same header.",
        shape: &[],
    }],
    ret: "The value as a `tainted` string, exactly as it arrived. The result is `null` when the \
          request has no header of that name. When the header arrived on more than one line, the \
          values are joined with `, ` in the order they arrived. `headers()` returns each line on \
          its own.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The value of this header is not valid UTF-8.",
        },
    ],
};

/// `Core\Request::headers`'s reference card — `rule:core-api/reference-card`.
const HEADERS_DOC: MethodDoc = MethodDoc {
    short: "Returns every header of the request, grouped by name.",
    params: &[],
    ret: "An `array<array<tainted string>>`. Each key is a header name in lower case. Its value \
          is a list with one entry for each line of that header, in the order the lines arrived. \
          The array is empty when the request has no headers.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The value of a header is not valid UTF-8.",
        },
    ],
};

/// `Core\Request::cookie`'s reference card — `rule:core-api/reference-card`.
const COOKIE_DOC: MethodDoc = MethodDoc {
    short: "Returns the value of one cookie by its name.",
    params: &[ParamDoc {
        name: "name",
        desc: "The name of the cookie, exactly as it was set. Upper and lower case are different, \
               and `a.b` and `a_b` are two different cookies.",
        shape: &[],
    }],
    ret: "The value as a `tainted` string, exactly as it arrived. Nothing is decoded. The result \
          is `null` when the request has no cookie of that name. When the name starts with \
          `__Host-` and the cookie arrived twice, the result is `null` too.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The value of this cookie is not valid UTF-8.",
        },
    ],
};

/// `Core\Request::body`'s reference card — `rule:core-api/reference-card`.
const BODY_DOC: MethodDoc = MethodDoc {
    short: "Returns the whole request body as one string.",
    params: &[],
    ret: "Every byte the client sent, in order and unchanged. The string is `tainted`. It is \
          empty when the request has no body, and every call returns the same string.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request. Or `bodyStream` or `files` already \
                   read the body, and those two do not keep it.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The body is larger than `[limits] request_body`. The bytes past that \
                   limit are never stored.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body arrived, or the client sent fewer bytes \
                   than its `Content-Length` said.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not valid UTF-8, so it cannot be a `string`. `bytes` returns the \
                   same body as `bytes`.",
        },
    ],
};

/// `Core\Request::bytes`'s reference card — `rule:core-api/reference-card`.
const BYTES_DOC: MethodDoc = MethodDoc {
    short: "Returns the whole request body as `bytes`. Use it for a body that is not text, such \
            as an uploaded file.",
    params: &[],
    ret: "Every byte the client sent, in order and unchanged. The value is `tainted`. It is empty \
          when the request has no body. A body that is not valid UTF-8 is returned too, where \
          `body` throws an error.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request. Or `bodyStream` or `files` already \
                   read the body, and those two do not keep it.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The body is larger than `[limits] request_body`. The bytes past that \
                   limit are never stored.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body arrived, or the client sent fewer bytes \
                   than its `Content-Length` said.",
        },
    ],
};

/// `Core\Request::json`'s reference card — `rule:core-api/reference-card`.
const JSON_DOC: MethodDoc = MethodDoc {
    short: "Reads the request body as one JSON document and returns the decoded value.",
    params: &[ParamDoc {
        name: "maximumDepth",
        desc: "How deep the document may nest. A single value such as `5` has depth 1. Each array \
               or object around it adds one level, so `[5]` has depth 2. The default is 512, and \
               the value must be from 1 to 1024.",
        shape: &[],
    }],
    ret: "The decoded value, the same as `Core\\Json::decode` returns for the body. A JSON object \
          becomes an array with string keys. Every string in it is `tainted`. Tainted text came \
          from the client, and you must check it before you use it, for example in a database \
          query. Calls with the same `maximumDepth` return the same value.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request, or `maximumDepth` is not from 1 to \
                   1024. It is also thrown when `bodyStream` or `files` read the body before \
                   this call. Those two methods do not keep the body after they read it.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not one whole JSON document, or it nests deeper than `maximumDepth`. \
                   An empty body throws this error too. The `Content-Type` header is not \
                   checked.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The body is larger than `[limits] request_body`. The bytes past that \
                   limit are never stored.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body arrived, or the client sent fewer bytes \
                   than its `Content-Length` said.",
        },
    ],
};

/// `Core\Request::jsonAs`'s reference card — `rule:core-api/reference-card`.
const JSON_AS_DOC: MethodDoc = MethodDoc {
    short: "Reads the request body as JSON and returns it as the type that you write at the call. \
            For one JSON object, write a class, such as `jsonAs<Order>()`. For a JSON array of \
            objects, write `jsonAs<array<Order>>()`. The class needs `#[Core\\Json\\Derive]`. \
            Write each string property as `tainted string`, because the text comes from outside \
            your program.",
    params: &[ParamDoc {
        name: "maximumDepth",
        desc: "How deep the document may nest. A single value such as `5` has depth 1. Each array \
               or object around it adds one level, so `[5]` has depth 2. The default is 512, and \
               the value must be from 1 to 1024.",
        shape: &[],
    }],
    ret: "A new object with its properties read from the body. For an array type, the result is \
          an array with one object for each element. Each call creates new objects. So a change \
          to an object from one call does \
          not change the result of another call. `json` is different: it returns the same \
          saved value on every call.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request, or the class has no \
                   `#[Core\\Json\\Derive]` attribute. It is also thrown when `maximumDepth` is \
                   not from 1 to 1024. It is also thrown when `bodyStream` or `files` read the \
                   body before this call. Those two methods do not keep the body after they \
                   read it.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not one whole JSON object, or for an array type, one whole JSON \
                   array. Or it nests deeper than `maximumDepth`. An \
                   empty body throws this error too. It is also thrown when a field is missing \
                   or has the wrong type. The error's `issues` property is a list with one entry \
                   for each wrong field. Each entry has the `path` of the field and a `message`, \
                   which is a `tainted string`. The `Content-Type` header is not checked.",
        },
        ErrorDoc {
            error: "RecursionError",
            desc: "The call stack is full when a constructor runs. This happens when a \
                   constructor calls itself many times. It can also happen when `jsonAs` is \
                   called from code that is already deep in recursion. A deep body within \
                   `maximumDepth` does not throw this error.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The body is larger than `[limits] request_body`. The bytes past that \
                   limit are never stored.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body arrived, or the client sent fewer bytes \
                   than its `Content-Length` said.",
        },
    ],
};

/// `Core\Request::bodyStream`'s reference card — `rule:core-api/reference-card`.
const BODY_STREAM_DOC: MethodDoc = MethodDoc {
    short: "Returns the request body in pieces, in the order they arrive. Use it for a large body \
            that you do not want in memory all at once.",
    params: &[],
    ret: "A value that a `foreach` loop reads once. Each piece is a `tainted bytes` value. How the \
          body is split has no meaning. The loop runs zero times when the request has no body.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request. Or `body`, `bytes`, `json`, `files` \
                   or `bodyStream` already read the body. After this call, those methods throw \
                   this error too.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the loop read the body. The pieces before the \
                   failure are still given to the loop.",
        },
    ],
};

/// `Core\Request::files`'s reference card — `rule:core-api/reference-card`.
const FILES_DOC: MethodDoc = MethodDoc {
    short: "Returns the files that a form uploaded, one at a time in a `foreach` loop.",
    params: &[],
    ret: "An `Iterable<Core\\Request\\Part>`. Each loop step gives the next file as it arrives. \
          The text fields are not in the loop, and `formField` reads them after it. The loop runs \
          zero times when the request has no `multipart/form-data` body.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The program is not handling a request. Or `body`, `bodyStream` or `formField` \
                   already read the body. Once `files` is called, `body`, `bytes`, `bodyStream` \
                   and `json` throw this error too. You can still call `formField` after the loop.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The request says it has a `multipart/form-data` body, but its `boundary` is \
                   missing, given twice or not valid. Or the body does not have the form that \
                   the request declared. Or the name, file name or `Content-Type` of a part is \
                   not valid UTF-8.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the loop read the body, or the body ended before \
                   its last boundary.",
        },
    ],
};

/// `Core\Request::formField`'s reference card — `rule:core-api/reference-card`.
const POST_DOC: MethodDoc = MethodDoc {
    short: "Returns one submitted form field by its name, as text. The fields are read the same \
            way `queryParameter` reads them. The body can be urlencoded or `multipart/form-data`. \
            In a `multipart/form-data` body, the uploaded files are skipped.",
    params: &[ParamDoc {
        name: "name",
        desc: "The field's name, as the form declared it. Upper and lower case are different.",
        shape: &[],
    }],
    ret: "The field's value as a `tainted string`, or `null` when the form has no field with \
          this name. `tainted` means that the text comes from outside your program. A name with \
          square brackets, such as `item[]=pen`, also gives `null`. Read those values with \
          `formFields`. This method reads the body to its end and skips the uploaded files. If \
          your program needs the files, call `files()` **before** this method.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request, or `bodyStream` already read the body \
                   of this request. Calling `formField` after `body` or `files()` is allowed.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not valid for the form type in its `Content-Type` header. It is \
                   also thrown when that header is `multipart/form-data` without a `boundary`, \
                   the text that separates the parts.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The name or value of a field is not valid UTF-8. In an urlencoded form, this \
                   includes a percent escape that decodes to bytes that are not UTF-8.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body was read, or the body ended before the \
                   length it declared.",
        },
    ],
};

/// `Core\Request::formFields`'s reference card — `rule:core-api/reference-card`.
const POST_ARRAY_DOC: MethodDoc = MethodDoc {
    short: "Returns every value of one form field that has square brackets, such as \
            `item[]=pen&item[]=book`.",
    params: &[ParamDoc {
        name: "name",
        desc: "The field's name without the brackets. For `item[]=pen`, the name is `item`.",
        shape: &[],
    }],
    ret: "An `array<tainted string>`. `tainted` means that the text comes from outside your \
          program. `item[]=pen&item[]=book` gives `[\"pen\", \"book\"]`, and `size[shirt]=M` gives \
          `[\"shirt\" => \"M\"]`. If the form sends the field without brackets, such as \
          `item=pen`, the result is an array with that one value. A name that is not in the \
          form gives an empty array. Like `formField`, \
          this method reads the body to its end, so call it **after** `files()`.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request, or `bodyStream` already read the body \
                   of this request. Calling `formFields` after `body` or `files()` is allowed.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not valid for the form type in its `Content-Type` header, or a \
                   value under this name has a second pair of brackets, such as `item[a][b]=c`. \
                   Read nested values with \
                   `formFieldsAs`.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The name or value of a field is not valid UTF-8. In an urlencoded form, this \
                   includes a percent escape that decodes to bytes that are not UTF-8.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body was read, or the body ended before the \
                   length it declared.",
        },
    ],
};

/// `Core\Request::formFieldsAs`'s reference card — `rule:core-api/reference-card`.
const POST_AS_DOC: MethodDoc = MethodDoc {
    short: "Reads the submitted form as the type `T` that you write at the call. Each form field \
            is text. A field of `T` with another type, such as `uint`, converts it like the cast \
            `$text as uint`. Write each string field of `T` as `tainted string`, because the text \
            comes from outside your program. Without `name`, it reads the whole form. With \
            `name`, it reads only the form fields that have this name before the brackets.",
    params: &[ParamDoc {
        name: "name",
        desc: "The name before the brackets. For `address[city]=Paris`, the name is `address`, \
               and the field `city` of `T` gets `Paris`. If you leave it out, the whole form is \
               read.",
        shape: &[],
    }],
    ret: "A new value of the type `T`. If `T` is an array type, such as `array<Line>`, the result \
          has one `Line` for each key in the first pair of brackets. For example, \
          `line[0][product]=pen&line[1][product]=cup` with the `name` `line` gives two. The \
          first call reads the body to its end and keeps the form fields. So you can call this \
          method again, and every call returns a new value. The first call also skips the \
          uploaded files. If your program needs the files, read them with a `foreach` loop over \
          `files()` **before** this call.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request. Or `bodyStream` already read the body \
                   of this request. Or `T` is a class without `#[Core\\Json\\Derive]`. Calling \
                   `formFieldsAs` after `body` or `files()` is allowed.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not valid for the form type in its `Content-Type` header, or a \
                   `multipart/form-data` header has no `boundary`, the text that separates the \
                   parts. Or a field that `T` needs is missing, or its value does not convert to \
                   the declared type. Or `name` is given and that form field has no brackets, as \
                   in `address=Paris`. Or the form \
                   has no field with that `name`, even when every field of `T` is optional. The \
                   error has one issue for each wrong field. The `path` of an issue is the \
                   place of the field in `T`, such as `city` or `address.city`. Its `message` is \
                   a `tainted string`.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The name or value of a field is not valid UTF-8. In an urlencoded form, this \
                   includes a percent escape that decodes to bytes that are not UTF-8. It is \
                   also thrown when the body of an urlencoded form is larger than \
                   `[limits] request_body`.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body was read, or the body ended before the \
                   length it declared.",
        },
    ],
};

/// `Core\Request::clientIp`'s reference card — `rule:core-api/reference-card`.
const CLIENT_IP_DOC: MethodDoc = MethodDoc {
    short: "Returns the network address of the client that sent this request. Behind a proxy that \
            is listed in `[server] trusted_proxies`, the address comes from `X-Forwarded-For`.",
    params: &[],
    ret: "The address as a `tainted` string, such as `203.0.113.7` or `2001:db8::1`. An IPv6 \
          address is always in its short form. The result is `null` when the request has no \
          address, for example over a Unix socket.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The program is not handling a request. For example, it is a command-line \
               program, a job or a test.",
    }],
};

/// `Core\Request::scheme`'s reference card — `rule:core-api/reference-card`.
const SCHEME_DOC: MethodDoc = MethodDoc {
    short: "Returns the scheme the request arrived over. A connection without TLS gives `https` \
            only when a trusted proxy sends `X-Forwarded-Proto`.",
    params: &[],
    ret: "`\"http\"` or `\"https\"`, as a `tainted` string. The result is never `null`, because \
          every request arrived over one of them. A server that trusts no proxy always returns \
          the scheme of the connection itself.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "This program is not handling a request. For example, it is a command-line \
               program, a scheduled script, a job worker or a test.",
    }],
};

/// `Core\Request::host`'s reference card — `rule:core-api/reference-card`.
const HOST_DOC: MethodDoc = MethodDoc {
    short: "Returns the host name the request was sent to, read from its `Host` header.",
    params: &[],
    ret: "The host name as a `tainted` string in lower case. A port and one dot at the end are \
          removed, so `Shop.Example.com.:8443` returns `shop.example.com`. An IPv6 address keeps \
          its brackets. The result is `null` when the request has no `Host` header. \
          `header(\"host\")` returns the header exactly as it arrived, with the port. Headers \
          such as `X-Forwarded-Host` are never read.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The program is not handling a request.",
    }],
};

/// `Core\Request::route`'s reference card — `rule:core-api/reference-card`.
const ROUTE_DOC: MethodDoc = MethodDoc {
    short: "Returns the route this request matched. The server matches the route once, before \
            your program runs. The CSRF check and the `route` metric label use the same match, so \
            a handler never needs to match its own path again.",
    params: &[],
    ret: "A `Core\\Router\\Match` with the declared name and the captures of the path. The result \
          is `null` when no route matches this method and path. Such a request is still served \
          like any other, because a match does not decide which code runs. A program with no \
          `#[Route]` has no route table, so the result is also `null`.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request. For example, it is a command-line \
                   program, a scheduled script, a job worker or a test. The method throws this \
                   error and does not return `null`, because \"no request arrived\" and \"no \
                   route matched\" are different things.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "A capture percent-decodes to bytes that are not UTF-8, so it cannot be a \
                   `tainted string`. The error names the capture and the position of the first \
                   byte that is not valid in a `string`.",
        },
    ],
};

/// `Core\Request::mount`'s reference card — `rule:core-api/reference-card`.
const MOUNT_DOC: MethodDoc = MethodDoc {
    short: "Returns the mount that is serving this request. It gives the prefix the server \
            removed from the path before `path()` returns it. It also gives the glob captures of \
            that mount. A program served for many customers uses them to learn which customer \
            this request is for.",
    params: &[],
    ret: "A `Core\\Request\\Mount`. The result is never `null`, because every request reaches \
          the program through a mount. A mount with no prefix and no glob gives the prefix `\"\"` \
          and an empty array of captures.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "This program is not handling a request. For example, it is a command-line \
               program, a scheduled script, a job worker or a test. None of these is mounted.",
    }],
};

// ---------------------------------------------------------------- `rule:routing/a-request-reads-its-mount`'s mount

/// `Core\Request\Mount`'s fully-qualified name, written once so the registry
/// row and every message quoting it cannot drift apart.
pub(crate) const MOUNT_NAME: &str = r"Core\Request\Mount";

/// [`MOUNT`]'s slots, in the order [`mount_value`] fills them.
const MOUNT_PREFIX: usize = 0;
const MOUNT_CAPTURES: usize = 1;
const MOUNT_NAME_SLOT: usize = 2;

/// `array<tainted string>` — what [`MOUNT`]'s `captures` answers, and a named
/// constant for [`HEADER_LINES`]'s reason: the qualifier has to sit on the
/// value a program actually reaches, and there is no `tainted array<T>` for it
/// to sit on instead.
const CAPTURE_SEGMENTS: CoreTy = CoreTy::Array(&CoreTy::TaintedStr);

/// `rule:routing/a-request-reads-its-mount`
/// 's mount, as the program answering the request reads it.
///
/// # Why a class, and not a shape
///
/// The pair as a shape is `{ prefix: string, captures: array<tainted string> }`,
/// and that is not spellable in return position: [`CoreTy::Shape`] is a
/// parameter-only variant whose own doc says no runtime representation of a
/// shape appears anywhere, and `nvs_ir::erase_checked_ty` erases a `Ty::Shape`
/// value to `Ty::Object` — so a program holding one would reach both fields
/// through `mixed`, and the `tainted` that `rule:routing/a-request-reads-its-mount`
/// states for the captures would be gone with them. The
/// alternative was a return-position shape, which is a type-system feature
/// bought for one member. `Core\Router\Match` is the same pair of answers six
/// sections earlier and is already a class, so this costs a reader nothing new
/// to learn; `rule:routing/a-request-reads-its-mount` names this class, so the
/// rule and the row agree.
///
/// # The prefix is the deployment's, the captures are read as the peer's
///
/// Both come off the `nvs_config::mount` row that
/// `rule:http-server/a-request-resolves-in-five-steps`
/// step 1 selected, and every such row was expanded against the disk at
/// boot — `rule:http-server/a-path-is-never-derived-from-a-url`, that a path is
/// never derived from a URL at request time, is exactly what makes that so. The
/// prefix is therefore one of a set the operator wrote, and plain. **The
/// captures are `tainted` anyway**, which is
/// `rule:routing/a-request-reads-its-mount`'s own call and the fail-closed one: which row answers is the peer's
/// choice, a capture is what a multi-tenant program keys its data by, and
/// laundering one for a query is the ordinary path rather than a cost. The
/// `name` is the operator's like the prefix, and plain for the same reason.
///
/// What it spends is one instance and one array of the mount's own captures per
/// *read*, and the name's copy where the mount has one — a handful of values
/// against a glob's one or two captures, and O(in-flight) either way. Nothing
/// is cached: the three facts are on
/// [`Inbound`](nvs_runtime::Inbound) and this class is a reading of them, the
/// same arrangement `Core\Request::route()` has with the match.
///
/// What `Core\Request::mount` answers with: `rule:routing/a-request-reads-its-mount`'s three facts about
/// which mount is serving this request, as one object rather than as the shape
/// that section spells — [`crate::request`]'s `MOUNT` docs own why a shape
/// has no return-position spelling and why the captures carry the mark.
// rank: 710
pub(crate) const MOUNT: CoreClass = CoreClass {
    properties: &[],
    name: MOUNT_NAME,
    doc: Some(&MOUNT_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "prefix",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Clean("The prefix is the mount path the program configured."),
            symbol: "nvs_core_request_mount_prefix",
            doc: Some(&MOUNT_PREFIX_DOC),
        },
        CoreMethod {
            name: "captures",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CAPTURE_SEGMENTS,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_mount_captures",
            doc: Some(&MOUNT_CAPTURES_DOC),
        },
        CoreMethod {
            name: "name",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Str),
            text: TextOrigin::Clean("The name is the one the server configuration gave the mount."),
            symbol: "nvs_core_request_mount_name",
            doc: Some(&MOUNT_NAME_DOC),
        },
    ],
    slots: &["prefix", "captures", "name"],
    constants: &[],
};

/// `Core\Request\Mount`'s class card — `rule:core-api/reference-card`.
const MOUNT_CARD: ClassDoc = ClassDoc {
    short: "The mount that is serving this request, as `Core\\Request::mount()` returns it. \
            `prefix()` returns the part of the path that the server removed, such as `/shop`. \
            `captures()` returns the parts of that prefix that a pattern matched, such as a \
            customer name. The captures are `tainted`, because the client chose the address. \
            `name()` returns the name the server configuration gave the mount.",
};

/// `Core\Request\Mount::name`'s reference card — `rule:core-api/reference-card`.
const MOUNT_NAME_DOC: MethodDoc = MethodDoc {
    short: "Returns the `name` of the `[[server.mount]]` block that serves this request. One \
            program that is served through two mounts uses it to know which one a request came \
            through.",
    params: &[],
    ret: "The name, such as `\"shop\"`. If the block uses `{1}` in its `name`, the result has \
          the captured part in it. The result is `null` when the block has no `name`. It is not \
          `tainted`, because the server configuration sets it.",
    errors: &[],
};

/// `Core\Request\Mount::prefix`'s reference card — `rule:core-api/reference-card`.
const MOUNT_PREFIX_DOC: MethodDoc = MethodDoc {
    short: "Returns the part the server removed from the start of the path before \
            `Core\\Request::path()` returns it. A program mounted at `/acme` sees `/orders` in \
            `path()`, and `/acme` here.",
    params: &[],
    ret: "The prefix, with a slash at the start and none at the end. The result is `\"\"` when \
          the mount removes nothing. It is not `tainted`, because the server configuration sets \
          every mount when the server starts. The prefix is the operator's text, and the client \
          did not choose it.",
    errors: &[],
};

/// `Core\Request\Mount::captures`'s reference card — `rule:core-api/reference-card`.
const MOUNT_CAPTURES_DOC: MethodDoc = MethodDoc {
    short: "Returns the glob captures of the mount serving this request, in order. `{1}` is \
            `captures[0]`. One program that runs at many prefixes uses them to learn which \
            customer the request is for.",
    params: &[],
    ret: "The captures as `tainted string` values. The array is empty for a mount whose prefix \
          has no glob. They are `tainted` because the client chose which mount serves the \
          request. Before you use one in a query or a path, check it as you check any other \
          value from a request.",
    errors: &[],
};

/// `Core\Request::bodyStream`'s answer, as [`CoreTy::Instance`] spells it.
pub(crate) const BODY_STREAM_NAME: &str = r"Core\Request\BodyStream";

/// The symbol behind `Iterable<tainted bytes>::iterate()`, reached by name
/// through this class's method table rather than as a registered member — see
/// [`crate::cursor`] and [`crate::instance`]'s dispatch roster.
pub(crate) const BODY_STREAM_ITERATE_SYMBOL: &str = "nvs_core_request_body_stream_iterate";
/// The symbol behind `Iterator<tainted bytes>::advance()`, which is where the
/// next chunk is pulled off the wire.
pub(crate) const BODY_STREAM_ADVANCE_SYMBOL: &str = "nvs_core_request_body_stream_advance";
/// The symbol behind `Iterator<tainted bytes>::current()`.
pub(crate) const BODY_STREAM_CURRENT_SYMBOL: &str = "nvs_core_request_body_stream_current";

/// [`BODY_STREAM`]'s first slot: the chunk the last `advance()` pulled, which
/// `current()` answers, and `null` before the first one.
const BODY_STREAM_CHUNK: usize = 0;
/// The start of the body a prefix or random read took off the wire, as one
/// `bytes` value, or `null`. The first `advance()` gives it as its chunk.
const BODY_STREAM_HELD: usize = 1;
/// Where the walk stands, as a `uint`: [`STREAM_FRESH`], [`STREAM_ENDED`] or
/// [`STREAM_WALKED`].
const BODY_STREAM_STATE: usize = 2;
/// Nothing has walked the stream, and the wire may have more.
const STREAM_FRESH: u64 = 0;
/// A prefix or random read reached the end of the body, so the held bytes
/// are the whole body.
const STREAM_ENDED: u64 = 1;
/// `advance()` has run, after which a prefix or random read throws.
const STREAM_WALKED: u64 = 2;

/// `Core\Request\BodyStream`'s class card — `rule:core-api/reference-card`.
const BODY_STREAM_CARD: ClassDoc = ClassDoc {
    short: "The request body, read in pieces as it arrives. `Core\\Request::bodyStream` returns \
            it. Use it in a `foreach` loop to get each piece as `tainted` bytes, so the whole body \
            is never in memory at once.",
};

/// `Core\Request\BodyStream::peek`'s reference card — `rule:core-api/reference-card`.
const BODY_STREAM_PEEK_DOC: MethodDoc = MethodDoc {
    short: "Returns the first bytes of the request body and does not use them up. A `foreach` \
            loop over this value still gives every byte of the body after it.",
    params: &[ParamDoc {
        name: "max",
        desc: "The most bytes to return. A body shorter than `max` is returned whole. A second \
               call with a larger `max` reads further.",
        shape: &[],
    }],
    ret: "The first `max` bytes of the body, or fewer. The value is `tainted`.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request. Or a `foreach` loop has already read \
                   this value. Or `max` is larger than this request's `[limits] memory`.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body was read.",
        },
    ],
};

/// The class `bodyStream` answers with — its published `Iterable<bytes>`, given
/// the name the registry needs to write it.
///
/// # Decision: it is its own iterator, where [`crate::io::LINES`] is a snapshot
///
/// Every other `Iterable` in `Core` answers `iterate()` with a
/// [`crate::cursor`] over a list it is already holding, because its subject was
/// read whole before the value existed. This one holds nothing: `iterate()`
/// answers the receiver itself and `advance()` pulls one chunk off
/// [`nvs_runtime::RequestBody`], which is the shape `Core\Task\Channel` already
/// takes for the same reason — a walk whose next element does not exist yet.
///
/// **That is the whole difference between this member and `body`.** A snapshot
/// would make `bodyStream` a spelling of `body` with an extra allocation, and
/// then the `[limits] request_body` bound would have to apply to it — which is
/// exactly what `rule:http-server/a-part-is-consumed-in-one-of-three-ways` offers this member as the way *around*. So
/// `[limits] request_body` is not checked here and nothing accumulates: what the
/// program holds is whatever it does with each chunk, and that is its own
/// decision to make and its own memory limit to make it under.
///
/// **A chunk is copied out, once.** `next_chunk` lends its slice only until the
/// following pull, so the value handed to the loop body is an [`NvsStr`] of its
/// own — a program that keeps one keeps a value the wire cannot revoke. **What
/// it spends:** one chunk, resident, for as long as the loop body holds it.
///
/// # Its one member
///
/// `peek` gives the start of the body and consumes nothing, as
/// `Core\Request\Part::peek` does for a part. A program needs it to tell
/// one format from another before it chooses a reader, as the spreadsheet
/// `Reader::open` does. The three walk names stay on [`crate::instance`]'s
/// dispatch roster, as `Core\Task\Channel`'s do beside its members.
// rank: 720
pub(crate) const BODY_STREAM: CoreClass = CoreClass {
    properties: &[],
    name: BODY_STREAM_NAME,
    doc: Some(&BODY_STREAM_CARD),
    methods: &[],
    instance: &[CoreMethod {
        name: "peek",
        names: &["max"],
        params: &[CoreTy::Uint],
        defaults: &[],
        return_ty: CoreTy::TaintedBytes,
        text: TextOrigin::Unmarked,
        symbol: "nvs_core_request_body_stream_peek",
        doc: Some(&BODY_STREAM_PEEK_DOC),
    }],
    slots: &["chunk", "held", "started"],
    constants: &[],
};

/// `Core\Request::files`'s answer, as [`CoreTy::Instance`] spells it.
pub(crate) const FILES_NAME: &str = r"Core\Request\Files";

/// The symbol behind `Iterable<Part>::iterate()`, reached by name through this
/// class's method table — see [`crate::instance`]'s dispatch roster.
pub(crate) const FILES_ITERATE_SYMBOL: &str = "nvs_core_request_files_iterate";
/// The symbol behind `Iterator<Part>::advance()`, which is where the parse is
/// walked to the next file part.
pub(crate) const FILES_ADVANCE_SYMBOL: &str = "nvs_core_request_files_advance";
/// The symbol behind `Iterator<Part>::current()`.
pub(crate) const FILES_CURRENT_SYMBOL: &str = "nvs_core_request_files_current";

/// [`FILES`]'s one slot: the part the last `advance()` opened, which `current()`
/// answers, and `null` before the first one and after the last.
const FILES_PART: usize = 0;

/// `Core\Request\Files`'s class card — `rule:core-api/reference-card`.
const FILES_CARD: ClassDoc = ClassDoc {
    short: "The files uploaded with a multipart request, which `Core\\Request::files` returns. Use \
            it in a `foreach` loop to get each file as a `Core\\Request\\Part`.",
};

/// The class `rule:http-server/an-upload-is-received-only-through-files`
/// 's `files()` answers with — `Iterable<Core\Request\Part>`, given the name
/// the registry needs to write it.
///
/// # It is its own iterator, for [`BODY_STREAM`]'s reason
///
/// The next part does not exist when the walk is named, so there is no snapshot
/// for a [`crate::cursor`] to run over: `iterate()` answers the receiver and
/// `advance()` walks [`crate::multipart::Multipart`] to the next file part.
/// That class's own doc is the argument, one layer down, and this is the third
/// `Core` class to take the shape after `Core\Task\Channel` and the body walk.
///
/// **Advancing past a part nobody read drains it** —
/// `rule:http-server/an-upload-is-received-only-through-files`, where skipping an
/// upload the application does not recognise is simply not touching it. The
/// drain is the parse's and costs a walk over bytes the door already charged
/// against `upload_total`, never memory.
///
/// # Why it has no members
///
/// [`BODY_STREAM`]'s answer: everything it does is the three names on
/// [`crate::instance`]'s dispatch roster, so it is a *handle* in the sense
/// `registry`'s `a_class_with_slots_has_instance_members_and_the_reverse`
/// names. The registry writes `files(): Iterable<Part>` and puts every member on
/// the part rather than on the walk.
///
/// What `Core\Request::files` answers with, and `rule:http-server/an-upload-is-received-only-through-files`'s whole
/// `Iterable<Part>` — a name for the walk, with every member on the part
/// rather than on it, exactly as the body walk above carries none.
// rank: 730
pub(crate) const FILES: CoreClass = CoreClass {
    properties: &[],
    name: FILES_NAME,
    doc: Some(&FILES_CARD),
    methods: &[],
    instance: &[],
    slots: &["part"],
    constants: &[],
};

/// One file part of a multipart body, as [`CoreTy::Instance`] spells it.
pub(crate) const PART_NAME: &str = r"Core\Request\Part";

/// [`PART`]'s slots, in the order [`part_value`] fills them.
const PART_FIELD: usize = 0;
const PART_FILENAME: usize = 1;
const PART_CONTENT_TYPE: usize = 2;
/// Which part of the body this one is, counted from the start and including the
/// form-field parts the walk consumed on the way — the identity `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s
/// "valid only while this part is the iterator's current one" is checked
/// against, by [`part_parse`] and on behalf of both members that read bytes.
const PART_ORDINAL: usize = 3;

/// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`
/// 's file part: what one upload declared about itself, ahead of its bytes.
///
/// # A part is a file part iff it declared a `filename`
///
/// RFC 7578's own distinction, and
/// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` refuses to
/// invent a second one. Every
/// other part is an ordinary form field, which [`crate::multipart`] buffers as
/// the walk passes it and `formField()` reads back — so this class is never a form
/// field's carrier and has no member that would answer for one.
///
/// # All three readers are `tainted`
///
/// `filename` and `contentType` are what
/// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` marks, and
/// `name` is marked here
/// as well: a field name arrives off the same wire, from a peer that is under
/// no obligation to send back the names the form declared, and
/// `rule:security/tainted-qualifier`'s
/// rule is over untrusted *input* rather than over a list of fields. Leaving it
/// plain would have made the part's own name the one launderer on the class —
/// reachable by using it as a path or an identifier — which is the direction
/// security does not trade.
///
/// # There is no `size`, and there is no `filename` that is a path
///
/// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` refuses a
/// `size`: there is no honest value before the part has been
/// consumed, and inventing one is the repair
/// `rule:errors/ambiguous-input-refused`
/// exists to forbid. `filename` is the client's *claim* and is never treated as
/// a path — as a `tainted string` it reaches no path sink without
/// `Core\IO::within` laundering it, which is the same refusal every other
/// untrusted string meets.
///
/// **`contentType` answers `text/plain` where the part declared none**, which
/// is RFC 7578 § 4.4's stated default rather than a repair of a missing value.
/// The alternative — a nullable reader — would put a `??` at every call site to
/// re-supply the number the RFC already fixed.
///
/// # Two consumers beside the three declarations, and both are the same pull
///
/// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s `content()` and
/// `readAll()`, which are the two ways to reach a part's
/// *bytes*: the walk that holds one chunk at a time, and the buffer that holds
/// the part. Both pull [`crate::multipart::Multipart::next_chunk`] and neither
/// accumulates anything the other does not — `readAll` is that walk with a
/// `Vec` and a bound around it, which is `body`'s relationship to `bodyStream`
/// one level down.
///
/// **Both are valid only while this part is the walk's current one**, which is
/// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s own words and
/// [`PART_ORDINAL`]'s whole purpose. A program that keeps a
/// part past the `advance()` that opened the next one is holding a name for
/// bytes the parse has already drained, and handing it the *current* part's
/// bytes would be the silent wrong answer — so it is refused, by
/// [`part_parse`], which is the one place the stamp is compared.
///
/// And what that walk yields: `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`'s file part, which is a part iff
/// it declared a `filename`. Three readers of what one upload said about
/// itself, all of them `tainted`, and no `size` — [`crate::request`]'s `PART`
/// docs own why all three are `tainted` and why there is no
/// fourth reader.
// rank: 740
pub(crate) const PART: CoreClass = CoreClass {
    properties: &[],
    name: PART_NAME,
    doc: Some(&PART_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "name",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_part_name",
            doc: Some(&PART_FIELD_DOC),
        },
        CoreMethod {
            name: "filename",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_part_filename",
            doc: Some(&PART_FILENAME_DOC),
        },
        CoreMethod {
            name: "contentType",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_part_content_type",
            doc: Some(&PART_CONTENT_TYPE_DOC),
        },
        CoreMethod {
            name: "content",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(PART_CONTENT_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_part_content",
            doc: Some(&CONTENT_DOC),
        },
        CoreMethod {
            name: "readAll",
            names: &[],
            params: &[CoreTy::Options(READ_ALL_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::TaintedBytes,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_part_read_all",
            doc: Some(&READ_ALL_DOC),
        },
        CoreMethod {
            name: "saveTo",
            names: &["path"],
            // The path is a sink and `filename()` is `tainted`, which is
            // `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`'s
            // whole point standing where it bites: the one place an upload
            // could choose where it lands is the one place the qualifier
            // refuses, and `Core\IO::within` is the launderer. The options are
            // `Core\IO::writeStream`'s own bag rather than a copy of it —
            // `rule:core-classes/io-write-stream` makes this member that one's
            // delegation, and a default
            // written twice is a default that can disagree with itself.
            params: &[
                CoreTy::Path(Qual::Sink),
                CoreTy::Options(crate::io::WRITE_STREAM_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_part_save_to",
            doc: Some(&SAVE_TO_DOC),
        },
        CoreMethod {
            name: "peek",
            names: &["max"],
            params: &[CoreTy::Uint],
            defaults: &[],
            return_ty: CoreTy::TaintedBytes,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_request_part_peek",
            doc: Some(&PEEK_DOC),
        },
    ],
    slots: &["name", "filename", "contentType", "ordinal"],
    constants: &[],
};

/// `Core\Request\Part`'s class card — `rule:core-api/reference-card`.
const PART_CARD: ClassDoc = ClassDoc {
    short: "One uploaded file, as the `Core\\Request::files()` loop gives it. `name()`, \
            `filename()` and `contentType()` return what the client sent about the file, and all \
            three are `tainted`. `readAll()` returns the content as one value, `content()` returns \
            it in pieces, and `saveTo()` writes it to a file. Read the content before the loop \
            moves to the next file.",
};

/// `Core\Request\Part::name`'s reference card — `rule:core-api/reference-card`.
const PART_FIELD_DOC: MethodDoc = MethodDoc {
    short: "Returns the name of the form field this file was sent under. This is the `name` \
            attribute of the `<input>`, as the client sent it.",
    params: &[],
    ret: "The field name. It is `tainted` because the client chose it. A client can send a name \
          the form never declared, so the name is untrusted input like every other byte of the \
          part.",
    errors: &[],
};

/// `Core\Request\Part::filename`'s reference card — `rule:core-api/reference-card`.
const PART_FILENAME_DOC: MethodDoc = MethodDoc {
    short: "Returns the file name the client sent. It names a file on the client's computer. It \
            is never a path on this server.",
    params: &[],
    ret: "The name the client sent, `tainted`. It cannot be used as a file path until \
          `Core\\IO::within` checks it. This stops a client from choosing where its upload is \
          saved.",
    errors: &[],
};

/// `Core\Request\Part::contentType`'s reference card — `rule:core-api/reference-card`.
const PART_CONTENT_TYPE_DOC: MethodDoc = MethodDoc {
    short: "Returns the media type this part declared. This is what the client said the bytes \
            are. The bytes may be something else.",
    params: &[],
    ret: "The declared type, `tainted`. The result is `text/plain` when the part declared no \
          type, which is the default that RFC 7578 sets. To know what the bytes really are, read the \
          bytes.",
    errors: &[],
};

/// `Core\Request\Part::content`'s reference card — `rule:core-api/reference-card`.
const CONTENT_DOC: MethodDoc = MethodDoc {
    short: "Returns the bytes of this part, one piece at a time. Use it for an upload that must \
            never be in memory all at once. `saveTo` and `readAll` both read the part this way.",
    params: &[],
    ret: "An `Iterable<tainted bytes>` over the pieces of the part as they arrive. Each piece is \
          a value of its own. The loop runs zero times for a part with no bytes. It works only \
          while the `files()` loop is still on this part.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request. Or the `files()` loop has moved to a \
                   later part, and the bytes of this part are gone.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body was read, or the body ended before the \
                   closing boundary.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not the multipart body the request declared.",
        },
    ],
};

/// `Core\Request\Part::readAll`'s options — `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s one bound.
///
/// **`max` is a count of bytes and `0` is the absent one.** A bound of zero
/// accepts only an empty part, so no caller means it, and a sentinel is what
/// lets the two bounds the rule states be told apart at all: a call that says
/// nothing is held to `[limits] request_body`, and a call that names a number
/// is held to that number and checked against the request's own `[limits]
/// memory` instead. Without the sentinel there is one bound and the 200M
/// buffer the rule makes expressible would have to be the default for everyone.
const READ_ALL_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "max",
    ty: CoreTy::Uint,
    default: Const::Uint(0),
}];

/// `Core\Request\Part::readAll`'s reference card — `rule:core-api/reference-card`.
const READ_ALL_DOC: MethodDoc = MethodDoc {
    short: "Reads the whole content of this part into one value. Use it for an upload small \
            enough to keep in memory.",
    params: &[ParamDoc {
        name: "max",
        desc: "The most bytes this call reads into memory. If you leave it out, the limit is \
               `[limits] request_body`. If you give it, the limit is this number. A number \
               larger than the request's own `[limits] memory` throws an error. It is not \
               lowered to fit.",
        shape: &[],
    }],
    ret: "Every byte of this part, in order and not decoded. The value is `tainted`. It is empty \
          for a part with no bytes. That part was still sent by the client.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request. Or the `files()` loop has moved to a \
                   later part. Or `max` is larger than this request may use at all.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The part is larger than the limit. The bytes over the limit are never stored, \
                   because the error is thrown at the piece that would pass it. Use `content()` \
                   for a part that does not fit.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body was read, or the body ended before the \
                   closing boundary.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not the multipart body the request declared.",
        },
    ],
};

/// `Core\Request\Part::peek`'s reference card — `rule:core-api/reference-card`.
const PEEK_DOC: MethodDoc = MethodDoc {
    short: "Returns the first bytes of this part and does not use them up. `content()`, \
            `readAll()` and `saveTo()` still give every byte of the part after it.",
    params: &[ParamDoc {
        name: "max",
        desc: "The most bytes to return. A part shorter than `max` is returned whole. A second \
               call with a larger `max` reads further.",
        shape: &[],
    }],
    ret: "The first `max` bytes of the part, or fewer. The value is `tainted`.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request. Or the `files()` loop has moved to a \
                   later part. Or `content()`, `readAll()` or `saveTo()` has already started to \
                   read this part. Or `max` is larger than this request's `[limits] memory`.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection failed while the body was read, or the body ended before the \
                   closing boundary.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not the multipart body the request declared.",
        },
    ],
};

/// `Core\Request\Part::saveTo`'s reference card — `rule:core-api/reference-card`.
const SAVE_TO_DOC: MethodDoc = MethodDoc {
    short: "Writes this part directly to `$path`, one chunk at a time. Use it to save an upload. It \
            needs the `fs.write` capability for the path. The part's own `filename()` is \
            `tainted`, so `Core\\IO::within` must check it before it is used here.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The file to write the part to. It must not already exist, unless `overwrite` \
                   is `true`.",
            shape: &[],
        },
        ParamDoc {
            name: "max",
            desc: "The most bytes to accept from this part. If you leave it out, there is no \
                   limit, because no other limit applies to a file on disk. `readAll` keeps what \
                   it reads in memory, so `[limits] request_body` limits it.",
            shape: &[],
        },
        ParamDoc {
            name: "overwrite",
            desc: "Whether an existing file may be replaced. The default is `false`, because the \
                   path is usually built from a name the client sent.",
            shape: &[],
        },
    ],
    ret: "Nothing. If the write fails partway, the partial file is deleted before the error is \
          thrown. No later reader finds a cut-off upload that the program thinks is complete.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "This program is not handling a request. Or the `files()` loop has moved to a \
                   later part, and the bytes of this part are gone.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration does not grant `fs.write` for this path, or the part is \
                   larger than `max` bytes.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "A file is already at the path and `overwrite` is `false`. Or the operating \
                   system did not allow the file to be created or written. Or the connection \
                   failed while the body was read.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The body is not the multipart body the request declared.",
        },
    ],
};

/// `Core\Request\Part::content`'s answer, as [`CoreTy::Instance`] spells it.
pub(crate) const PART_CONTENT_NAME: &str = r"Core\Request\PartContent";

/// The symbol behind `Iterable<tainted bytes>::iterate()` on a part's content.
pub(crate) const PART_CONTENT_ITERATE_SYMBOL: &str = "nvs_core_request_part_content_iterate";
/// The symbol behind `Iterator<tainted bytes>::advance()`, which is where one
/// run of the current part's bytes is pulled.
pub(crate) const PART_CONTENT_ADVANCE_SYMBOL: &str = "nvs_core_request_part_content_advance";
/// The symbol behind `Iterator<tainted bytes>::current()`.
pub(crate) const PART_CONTENT_CURRENT_SYMBOL: &str = "nvs_core_request_part_content_current";

/// [`PART_CONTENT`]'s slots: the chunk the last `advance()` pulled, and the
/// [`PART_ORDINAL`] of the part this walk was named on.
const PART_CONTENT_CHUNK: usize = 0;
const PART_CONTENT_ORDINAL: usize = 1;

/// `Core\Request\PartContent`'s class card — `rule:core-api/reference-card`.
const PART_CONTENT_CARD: ClassDoc = ClassDoc {
    short: "The content of one uploaded file, read in pieces as it arrives. \
            `Core\\Request\\Part::content` returns it. Read it in a `foreach` loop before the \
            `files()` loop moves to the next file.",
};

/// The class `rule:http-server/a-part-is-consumed-in-one-of-three-ways`
/// 's `content()` answers with — `Iterable<bytes>` over one part, given the
/// name the registry needs to write it.
///
/// [`BODY_STREAM`]'s shape for the third time, and its docs are the argument:
/// the next chunk does not exist when the walk is named, so `iterate()` answers
/// the receiver and `advance()` pulls. What is new here is the **second slot**.
/// A walk over a whole body needs no identity — there is one body and it is the
/// request's — but a part is a *position* in one, and the parse moves whether or
/// not this walk is the thing that moved it. So the ordinal the part was stamped
/// with is copied in when the walk is named and compared on every pull, which is
/// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s "valid only
/// while this part is the iterator's current one" made
/// checkable rather than documented.
///
/// **What it spends:** one chunk, resident, for as long as the loop body holds
/// it — [`BODY_STREAM`]'s figure exactly, because it is the same pull with a
/// multipart parse in front of it.
///
/// And what the part's own `content()` answers: `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s walk over one
/// upload's bytes. The body walk above with an identity — `crate::request`'s
/// `PART_CONTENT` docs own why a walk over a *part* needs one where a walk
/// over a body does not.
// rank: 750
pub(crate) const PART_CONTENT: CoreClass = CoreClass {
    properties: &[],
    name: PART_CONTENT_NAME,
    doc: Some(&PART_CONTENT_CARD),
    methods: &[],
    instance: &[],
    slots: &["chunk", "ordinal"],
    constants: &[],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_request_method" => nvs_core_request_method::ENTRY,
        "nvs_core_request_route" => nvs_core_request_route::ENTRY,
        "nvs_core_request_mount" => nvs_core_request_mount::ENTRY,
        "nvs_core_request_mount_prefix" => nvs_core_request_mount_prefix::ENTRY,
        "nvs_core_request_mount_captures" => nvs_core_request_mount_captures::ENTRY,
        "nvs_core_request_mount_name" => nvs_core_request_mount_name::ENTRY,
        "nvs_core_request_is_head" => nvs_core_request_is_head::ENTRY,
        "nvs_core_request_path" => nvs_core_request_path::ENTRY,
        "nvs_core_request_query_parameter" => {
            return Some(nvs_core_request_query_parameter::entry());
        }
        "nvs_core_request_query_string" => nvs_core_request_query_string::ENTRY,
        "nvs_core_request_query_parameters_as" => nvs_core_request_query_parameters_as::ENTRY,
        "nvs_core_request_query_parameters" => nvs_core_request_query_parameters::ENTRY,
        "nvs_core_request_header" => return Some(nvs_core_request_header::entry()),
        "nvs_core_request_client_ip" => nvs_core_request_client_ip::ENTRY,
        "nvs_core_request_scheme" => nvs_core_request_scheme::ENTRY,
        "nvs_core_request_host" => nvs_core_request_host::ENTRY,
        "nvs_core_request_headers" => nvs_core_request_headers::ENTRY,
        "nvs_core_request_cookie" => return Some(nvs_core_request_cookie::entry()),
        "nvs_core_request_body" => nvs_core_request_body::ENTRY,
        "nvs_core_request_bytes" => nvs_core_request_bytes::ENTRY,
        "nvs_core_request_json" => nvs_core_request_json::ENTRY,
        "nvs_core_request_json_as" => nvs_core_request_json_as::ENTRY,
        "nvs_core_request_body_stream" => nvs_core_request_body_stream::ENTRY,
        "nvs_core_request_files" => nvs_core_request_files::ENTRY,
        "nvs_core_request_form_field" => return Some(nvs_core_request_form_field::entry()),
        "nvs_core_request_form_fields" => nvs_core_request_form_fields::ENTRY,
        "nvs_core_request_form_fields_as" => nvs_core_request_form_fields_as::ENTRY,
        "nvs_core_request_part_name" => nvs_core_request_part_name::ENTRY,
        "nvs_core_request_part_filename" => nvs_core_request_part_filename::ENTRY,
        "nvs_core_request_part_content_type" => nvs_core_request_part_content_type::ENTRY,
        "nvs_core_request_part_content" => nvs_core_request_part_content::ENTRY,
        "nvs_core_request_part_read_all" => nvs_core_request_part_read_all::ENTRY,
        "nvs_core_request_part_save_to" => nvs_core_request_part_save_to::ENTRY,
        "nvs_core_request_part_peek" => nvs_core_request_part_peek::ENTRY,
        "nvs_core_request_body_stream_peek" => nvs_core_request_body_stream_peek::ENTRY,
        PART_CONTENT_ITERATE_SYMBOL => nvs_core_request_part_content_iterate::ENTRY,
        PART_CONTENT_ADVANCE_SYMBOL => nvs_core_request_part_content_advance::ENTRY,
        PART_CONTENT_CURRENT_SYMBOL => nvs_core_request_part_content_current::ENTRY,
        FILES_ITERATE_SYMBOL => nvs_core_request_files_iterate::ENTRY,
        FILES_ADVANCE_SYMBOL => nvs_core_request_files_advance::ENTRY,
        FILES_CURRENT_SYMBOL => nvs_core_request_files_current::ENTRY,
        BODY_STREAM_ITERATE_SYMBOL => nvs_core_request_body_stream_iterate::ENTRY,
        BODY_STREAM_ADVANCE_SYMBOL => nvs_core_request_body_stream_advance::ENTRY,
        BODY_STREAM_CURRENT_SYMBOL => nvs_core_request_body_stream_current::ENTRY,
        _ => return None,
    }))
}

/// Claims this request's body for `member`, which needs `need` of it, or
/// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`'s
/// refusal naming the member that read it first.
///
/// One function for the same reason [`inbound_of`] is one: what the readers
/// share is the rule, and [`nvs_runtime::Inbound::claim_body`] is where it
/// lives — this is only the wording, and a second copy of the wording is how
/// two members would come to describe one rule differently. **`formField` uses
/// it too**: what sets it apart — joining a `files` walk, and its own second
/// call — the carrier decides from what each member needs, so a second claim
/// here would be that matrix written twice.
///
/// **The claim is taken where the reading is named, not where a byte moves.**
/// `bodyStream` claims when the walk is built and pulls a chunk per `advance()`
/// long afterwards, so a claim tied to the first pull would leave a program
/// free to name both readings and only lose on the one it actually took.
///
/// **A body whose read failed throws that failure first**, whatever reader
/// asks. The failure is what is true of the body, and the claim's refusal
/// would name a reading that never finished.
///
/// # Errors
///
/// The kept failure ([`nvs_runtime::Inbound::fail_body`]) where a read of the
/// body failed. Otherwise `LogicError` where a member has already read the
/// body and what it left behind is not what `need` asks for.
fn claim_body(ctx: &mut Ctx, member: &'static str, need: BodyNeed) -> Result<(), Fault> {
    let total = ctx.upload_total_limit();
    let inbound = body_carrier(ctx, RequestMember(member))?;
    if let Some((class, why)) = inbound.body_failure() {
        return Err(Fault::thrown_as(
            class,
            format!("Core\\Request::{member}(): {why}"),
        ));
    }
    let claimed = inbound.claim_body(member, need);
    // Every reader claims before its first pull, so this is where the wire
    // learns the request's own `upload_total`. The door counted against the
    // global one, because no mount was selected yet.
    if claimed.is_ok()
        && let Some(body) = inbound.body()
    {
        body.allow_total(total);
    }
    // No case can reach this: a `.nvst` program answers no request, so
    // `inbound_of` refuses both readers before either reaches the claim.
    // Asserted by `a_streaming_reader_refuses_every_later_reader`.
    claimed.map_err(|first| {
        Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "Core\\Request::{member}(): this request's body has already been read by \
                 `Core\\Request::{first}()`, and what it left behind is not what this member \
                 needs. `bodyStream()` and `files()` stream the body: they hand the octets over \
                 as they arrive, keep none of them, and so are the only reader of the body they \
                 read. `body()` and `formField()` buffer it: they keep what they read — the octets, or \
                 over a multipart body the fields alone — so a reader that needs what one of them \
                 held may follow it, in any order. This is refused rather than answered empty, \
                 because an empty answer here would say the peer sent nothing about bytes this \
                 program has already been handed"
            ),
        )
    })
}

/// The whole form this request submitted, parsed by the first call and held
/// on the request for every later one.
///
/// `Core\Request::formField()`'s reading and `formFieldsAs()`'s, split out so each member
/// reads as the one question it answers. What the hold costs is
/// [`nvs_runtime::Inbound`]'s `form` field's doc. The answer is a further
/// reference to the held array, which the caller releases.
///
/// The claim is taken on every call, so a call that would be refused is
/// refused whether or not the form is already held.
///
/// `member` is the caller's own name, and every refusal below carries it: two
/// members read one form, and a program that called `formFieldsAs` must not be sent
/// looking at a `formField` it never wrote.
///
/// # Errors
///
/// [`claim_body`]'s refusal, a body that is not the multipart one it declared
/// or that did not arrive whole, and a urlencoded field whose escapes decode to
/// octets that are not UTF-8.
fn form_of(
    ctx: &mut Ctx,
    declared: Option<Vec<u8>>,
    member: &'static str,
) -> Result<NvsArray, Fault> {
    // A form reader needs the octets or a parse of them, and either is
    // something a buffering reader ahead of it may already have left — which is
    // why this is the one reading whose need is two things.
    claim_body(ctx, member, BodyNeed::OctetsOrParse)?;
    if let Some(form) = inbound_of(ctx, member)?.form() {
        return Ok(form.clone());
    }
    let form = match declared.filter(|value| crate::multipart::is_multipart(value)) {
        Some(declared) => multipart_form(ctx, &declared, member),
        None => urlencoded_form(ctx, member),
    }
    .map_err(|fault| memory_first(ctx, fault))?;
    ctx.inbound_mut()
        .expect("the caller reads the request before it reads the form")
        .hold_form(form.clone());
    Ok(form)
}

/// `fault`, or the request's own memory error where the request is past its
/// memory limit.
///
/// A parse that a name's arrays carried past the ceiling stops with a `FATAL`
/// of its own. The request's error says more: it names the ceiling and the
/// bytes held, as every other breach does (`rule:errors/on-limit`).
fn memory_first(ctx: &Ctx, fault: Fault) -> Fault {
    ctx.memory_breach().unwrap_or(fault)
}

/// The parameters of this request's query string, parsed by the first call and
/// held on the request for every later one.
///
/// `Core\Request::queryParameter()`'s reading and `queryParametersAs()`'s, and the one
/// `Core\Router::dispatch` binds a `#[Query]` parameter from. The answer is a
/// further reference to the held array, which the caller releases.
///
/// # Errors
///
/// No request, and a parameter whose escapes decode to octets that are not
/// UTF-8 — [`crate::uri::parse_query`]'s refusal, which holds nothing.
pub(crate) fn query_fields_of(ctx: &mut Ctx, member: &'static str) -> Result<NvsArray, Fault> {
    let inbound = inbound_of(ctx, member)?;
    if let Some(fields) = inbound.query_fields() {
        return Ok(fields.clone());
    }
    let fields = crate::uri::parse_query(
        inbound.query(),
        "Core\\Request",
        member,
        crate::uri::Values::Text,
    )
    .map_err(|fault| memory_first(ctx, fault))?;
    // A `Core\Html::later` slot reads a shared copy of the request, which it
    // cannot write, so a slot parses the query on every call.
    if let Some(inbound) = ctx.inbound_mut() {
        inbound.hold_query_fields(fields.clone());
    }
    Ok(fields)
}

/// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`'s buffered fields, with the walk driven to the closing
/// delimiter first.
///
/// The drain is what makes *every* field answerable rather than the ones that
/// happened to arrive before the part a `files()` walk stopped on, and it is
/// idempotent: a parse already at its end walks nothing.
///
/// **The parse is built only where the request has none**, which is the whole
/// of what this member has to decide. A `files()` walk and an earlier `formField()`
/// each leave one behind, and either is the parse this reading continues —
/// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`
/// makes them one reading of one body rather than two of the same. Which
/// octets drive it is not decided here either: a `formField()` that follows
/// `body()` reads the hold that reader filled and one that follows nothing
/// reads the wire, and [`nvs_runtime::Inbound::parts_mut`] is where a carrier
/// holding both facts answers it.
fn multipart_form(ctx: &mut Ctx, declared: &[u8], member: &'static str) -> Result<NvsArray, Fault> {
    if !ctx
        .inbound()
        .expect("the caller reads the request before it reads the form")
        .has_parts()
    {
        // No case can reach this: a `.nvst` program answers no request, so it
        // carries no `Content-Type` to declare a body with. Asserted by
        // `a_multipart_body_that_declares_no_boundary_is_refused_where_it_is_named`.
        let boundary = crate::multipart::boundary_of(declared).map_err(|why| {
            Fault::thrown_as(
                ThrownClass::Parse,
                format!(
                    "Core\\Request::{member}(): this request declared a multipart body and then \
                     did not say how to read one — {why}"
                ),
            )
        })?;
        let (cap, parts) = (request_body(ctx), ctx.multipart_parts_limit());
        let deadline = nvs_runtime::DeadlineBatch::new(ctx);
        ctx.inbound_mut()
            .expect("the caller reads the request before it reads the form")
            .hold_parts(Box::new(crate::multipart::Multipart::new(
                &boundary, cap, parts, deadline,
            )));
    }
    let inbound = ctx
        .inbound_mut()
        .expect("the caller reads the request before it reads the form");
    let mut out = NvsArray::new();
    // No parse, or no body at all: a request that submitted no form, which is
    // an empty answer rather than a refusal — `files()`'s own reading of the
    // same two cases.
    let Some((parse, mut body)) = inbound.parts_mut() else {
        return Ok(out);
    };
    let parse = parse
        .downcast_mut::<crate::multipart::Multipart>()
        .expect("the form readers hold one parse between them, and it is this one");
    if let Err(why) = parse.drain(&mut body) {
        // No case can reach the IO or parse throw, for `files()`'s reason: a
        // `.nvst` program holds no parse to walk and no connection to fail
        // under one. The deadline is asserted by
        // `a_multipart_drain_past_its_deadline_is_fatal`.
        let failure = parse.failure();
        return Err(walk_failed(
            ctx,
            failure,
            &format!("Core\\Request::{member}()"),
            &why,
        ));
    }
    for (name, value) in parse.fields() {
        // `parse_query`'s own skip, so one nameless field means the same thing
        // in a form as it does in a query string.
        if name.is_empty() {
            continue;
        }
        let name = peer_text(
            name,
            ThrownClass::Runtime,
            member,
            "the name of a form field",
        )?;
        let value = peer_text(
            value,
            ThrownClass::Runtime,
            member,
            "the value of a form field",
        )?;
        crate::uri::place(&mut out, name.as_bytes(), Value::text(value)).map_err(|_| {
            Fault::fatal(format!(
                "Core\\Request::{member}: the form's field names open more arrays than the \
                 request's memory limit allows"
            ))
        })?;
    }
    Ok(out)
}

/// A `application/x-www-form-urlencoded` body, read once and parsed by
/// [`form_of`]'s first call.
///
/// The bytes are held on [`nvs_runtime::Inbound`] rather than the array,
/// because this crate hands a fresh value to each call and the carrier below it
/// holds no value of the program's — [`nvs_runtime::Inbound::hold_body`] owns
/// that argument.
///
/// **Whether to pull is asked of the hold**, by [`held_octets`], and never of
/// which reading this is: a hold somebody else filled is one this member reads
/// rather than one it pulls again off an exhausted wire, and after
/// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`
/// the reader that filled it may be any of the four.
///
/// It does not check the content type. A body that declares nothing, or
/// declares something else, is still read the way `$_POST` reads one, because
/// what a peer wrote in a header is not what decides whether a form is a form —
/// and a body that is not one parses to no fields rather than to a refusal.
fn urlencoded_form(ctx: &mut Ctx, member: &'static str) -> Result<NvsArray, Fault> {
    let held = held_octets(ctx, member)?;
    // Refused rather than repaired, under `rule:errors/ambiguous-input-refused`: a
    // urlencoded body is percent-escaped ASCII by construction, so a raw octet outside UTF-8 in
    // one is a body that is not what it claims to be — and lossily replacing it
    // would answer a field the peer never sent.
    //
    // No case can reach this: a `.nvst` program answers no request, so it has
    // no body to send octets in. Asserted by
    // `a_body_that_is_not_text_holds_no_urlencoded_form`.
    let held = std::str::from_utf8(held).map_err(|_| {
        Fault::thrown_as(
            ThrownClass::Parse,
            format!(
                "Core\\Request::{member}(): this request's body is not text, so it holds no \
                 urlencoded form to read. A body that is not a form is read with `body()` or \
                 `bodyStream()`"
            ),
        )
    })?;
    crate::uri::parse_query(held, "Core\\Request", member, crate::uri::Values::Text)
}

/// The request this context is answering, or `rule:security/request-state-throws-in-an-isolate`'s refusal.
///
/// One function rather than three copies of the same `let else`, because what
/// the three members share is not the message but the *rule*: the module doc
/// owns it, and a second wording of it at a second site is how two members
/// would come to disagree about what "no request" means.
fn inbound_of<'a>(ctx: &'a Ctx, member: &str) -> Result<&'a Inbound, Fault> {
    ctx.inbound()
        .ok_or_else(|| no_request(&format!("Core\\Request::{member}")))
}

/// The same carrier, for a reader that is not a member of this class — `who`
/// spelled `Core\Class::member`.
///
/// `Core\Router::signedRoute` verifies against the match the door took before
/// the program ran (`rule:routing/matched-once-before-the-handler`) and reads
/// the `_sig` parameter off the same request's query, so it asks this carrier
/// the two questions [`nvs_core_request_route`] and [`nvs_core_request_query_parameter`]
/// ask and owes the same answer where no request arrived. It hands over the
/// whole spelling rather than a member name because the sentence names the
/// member a program actually wrote.
pub(crate) fn served<'a>(ctx: &'a Ctx, who: &str) -> Result<&'a Inbound, Fault> {
    ctx.inbound().ok_or_else(|| no_request(who))
}

/// A `Core\Request` member's name, spelled `Core\Request::member` only when
/// it is written into an error message.
struct RequestMember(&'static str);

impl std::fmt::Display for RequestMember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Core\\Request::{}", self.0)
    }
}

/// The carrier, borrowed so its body can be read, for `who` spelled
/// `Core\Class::member`. Every path that reads the body takes it here.
///
/// **A `Core\Html::later` slot reads the request without its body**
/// ([`nvs_runtime::Inbound::is_lent`]), so a body read there throws
/// `LogicError`. The body is the main script's: it may have read it already,
/// and two readers of one socket would each get part of it. An empty body
/// would say the peer sent nothing, which
/// `rule:security/request-state-throws-in-an-isolate` keeps apart from "this
/// context cannot read it".
///
/// # Errors
///
/// [`no_request`]'s `LogicError` where no request arrived, and a `LogicError`
/// naming the main script in a slot.
///
/// `who` is spelled only on those two refusals, so a body read that is
/// allowed allocates nothing here. Each `Core\Request` body member declares
/// its allocations per call, and its bench holds it to that count.
fn body_carrier(ctx: &mut Ctx, who: impl std::fmt::Display) -> Result<&mut Inbound, Fault> {
    let Some(inbound) = ctx.inbound() else {
        return Err(no_request(&who.to_string()));
    };
    if inbound.is_lent() {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{who}() cannot read the request body inside `Core\\Html::later`. Read the body \
                 in the main script and pass the value to the `later` function"
            ),
        ));
    }
    Ok(ctx
        .inbound_mut()
        .expect("a request that is not lent is the context's own"))
}

/// `rule:security/request-state-throws-in-an-isolate`'s refusal itself, so that
/// the two readers above cannot come to word it differently — the same reason
/// [`inbound_of`] exists at all, one layer up.
fn no_request(who: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "{who}(): there is no request here — this program is not answering one, as a CLI \
             program, a scheduled script, a job worker and a test are not. That is refused rather \
             than answered empty, because \"no request arrived\" and \"the request sent nothing\" \
             are different facts"
        ),
    )
}

/// Whether `verb` names one of [`crate::router::METHOD`]'s eight cases at all —
/// the question the *door* asks, before an isolate exists.
///
/// The server refuses a token outside the roster with a `501`
/// (`nvs_server::Reply::not_implemented`), which is what makes
/// [`nvs_core_request_method()`]'s closed answer total in practice: the throw it
/// still carries is for the program that reached it another way. This predicate
/// is the roster's one home answering a second question about itself, and
/// deliberately not a copy of the list in the crate that accepts connections.
///
/// `HEAD` is known, on [`method_ordinal`]'s own row: RFC 9110 requires it and
/// `rule:http-server/head-runs-as-get` runs it as a `GET`.
#[must_use]
pub fn is_known_verb(verb: &str) -> bool {
    method_ordinal(verb).is_some()
}

/// Which of [`crate::router::METHOD`]'s eight cases a verb is, by its ordinal,
/// or `None` for a token outside the roster.
///
/// `HEAD` answers `Get`'s ordinal, which the module doc argues; that is the one
/// row here that is a decision rather than a transcription, and it is why the
/// roster's `Head` never appears on the right.
fn method_ordinal(verb: &str) -> Option<i64> {
    Some(match verb {
        "GET" | "HEAD" => 0,
        "OPTIONS" => 2,
        "TRACE" => 3,
        "POST" => 4,
        "PUT" => 5,
        "PATCH" => 6,
        "DELETE" => 7,
        _ => return None,
    })
}

/// Every line the request carried under `name`, joined by `, ` —
/// RFC 9110 § 5.3's own equivalence — or `None` where it carried none.
///
/// The comparison is ASCII-case-insensitive on both sides (RFC 9110 § 5.1), and
/// the join preserves arrival order, which is part of the value for every
/// ordered field there is.
fn joined_field(inbound: &Inbound, name: &[u8]) -> Option<Vec<u8>> {
    let mut joined: Option<Vec<u8>> = None;
    for (field, value) in inbound.headers() {
        if !field.as_bytes().eq_ignore_ascii_case(name) {
            continue;
        }
        match &mut joined {
            None => joined = Some(value.to_vec()),
            Some(seen) => {
                seen.extend_from_slice(b", ");
                seen.extend_from_slice(value);
            }
        }
    }
    joined
}

/// Octets the peer wrote outside the body as text, or the error of `class`
/// that says they have none. `what` names them for the message.
///
/// `rule:types/string-is-utf8`: a header value, a multipart part's
/// declarations and a multipart field are octets, and RFC 9110 § 5.5 still
/// lets a peer write obs-text in a header, so neither `hyper` nor the door
/// nor [`crate::multipart`] has made them text. Octets that are not UTF-8 are
/// thrown as [`nvs_core_request_body`] throws a body that is not, and never
/// repaired. Every reader that builds a `string` or an array key out of them
/// checks here first, because a payload that skipped this check is undefined
/// behaviour at its first read. A form field throws `RuntimeError`, the class
/// [`crate::uri::parse_query`] throws for an urlencoded field that is not
/// UTF-8, so one defect is one class whichever encoding the form used.
fn peer_text<'a>(
    octets: &'a [u8],
    class: ThrownClass,
    member: &str,
    what: &str,
) -> Result<&'a str, Fault> {
    std::str::from_utf8(octets).map_err(|why| {
        Fault::thrown_as(
            class,
            format!(
                "Core\\Request::{member}(): {what} is not valid UTF-8 ({why}). A `string` can \
                 only contain valid UTF-8."
            ),
        )
    })
}

/// [`peer_text`]'s answer as a `string` value, or its `ParseError`.
fn field_text(octets: &[u8], member: &str, what: &str) -> Result<Value, Fault> {
    let text = peer_text(octets, ThrownClass::Parse, member, what)?;
    Ok(Value::text(text))
}

/// The request's field lines grouped by lower-cased name, each group in arrival
/// order, and the groups themselves in the order their names were first seen.
///
/// One entry per *line* inside a group rather than a joined value: this is the
/// half of the pair that keeps two lines of one name apart, which the module doc
/// argues is the only reading `joined_field`'s answer cannot be recovered from.
///
/// Each line finds its group through a map from name to the group's position,
/// so the cost is linear in the lines the request carried. The map holds one
/// more copy of each distinct name, for the length of this call.
fn grouped_fields<'a>(inbound: &'a Inbound) -> Vec<(String, Vec<&'a [u8]>)> {
    let mut groups: Vec<(String, Vec<&'a [u8]>)> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (field, value) in inbound.headers() {
        match at.entry(field.to_ascii_lowercase()) {
            std::collections::hash_map::Entry::Occupied(seen) => groups[*seen.get()].1.push(value),
            std::collections::hash_map::Entry::Vacant(new) => {
                groups.push((new.key().clone(), vec![value]));
                new.insert(groups.len() - 1);
            }
        }
    }
    groups
}

/// The cookie the program asked for, or `None` where the request carries none it
/// is allowed to see.
///
/// [`nvs_runtime::Inbound::cookie`] is the reader, and its doc owns the
/// visibility rule (`rule:errors/cookie-name-bytes`). The scheme it reads is the
/// one [`nvs_core_request_scheme`] answers, so a plain-HTTP listener with no
/// trusted proxy shows no `__Host-` or `__Secure-` cookie at all. The server's
/// CSRF door reads the same way, so the session a token is checked against is
/// the one a request's first `Core\Session` call opens.
pub(crate) fn cookie_of<'a>(inbound: &'a Inbound, name: &[u8]) -> Option<&'a [u8]> {
    inbound.cookie(name)
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::method(): Core\Http\Method` — the request's verb, and the
    /// one place a request's method token becomes a case of the closed roster.
    ///
    /// An enum answers as its ordinal, exactly as a user-declared enum does
    /// (`rule:enums/closed-integer-type`), which is why the answer is an `int` here.
    fn nvs_core_request_method(ctx, _args: [0]) {
        let verb = inbound_of(ctx, "method")?.method();
        let Some(ordinal) = method_ordinal(verb) else {
            // Unreachable from source, and by a route no diagnostic takes: a
            // program cannot build the request it is answering, and the only
            // writer of one is `nvs_server`, which answers `501` at the door
            // for a verb outside the roster. So no case can reach this, and it
            // is kept for the embedder that writes an `Inbound` of its own and
            // is bound by no door — where answering `Get` for a verb nobody
            // recognised is exactly `rule:errors/ambiguous-input-refused`'s repair.
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "Core\\Request::method(): `{verb}` is not one of the eight verbs \
                     `Core\\Http\\Method` names, and the set is closed so that a verb \
                     outside it never reaches a route table — a served request carrying \
                     one is answered `501` before this program starts"
                ),
            ));
        };
        Ok(Value::int(ordinal))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::route(): ?Core\Router\Match` — `rule:routing/matched-once-before-the-handler`'s match, read
    /// where the section says a program reads it.
    ///
    /// **Nothing here matches.** The row was chosen by `nvs_server::route`
    /// before this program started and travels on the [`Inbound`]; this member
    /// hands it over. A second match here is precisely what the rule exists to
    /// remove, and it would also be a *different* match — the door held the
    /// unit's own table and the mount-stripped path, and neither is a fact this
    /// call can re-derive.
    ///
    /// **`null` is one answer for three absences**, which is
    /// [`Ctx::route`](nvs_runtime::Ctx::route)'s own reading: the program
    /// declared no `#[Route]`, or the table claimed nothing for this method and
    /// path, or the request reached this program by a door that takes no match.
    /// A program cannot act differently on those three — in all of them there
    /// is no route, and the rule says that having none is a served request like
    /// any other — so splitting them would be surface with no decision behind
    /// it. **No request at all is the fourth case and is not one of them**: it
    /// refuses through [`inbound_of`], on the terms every other reader of this
    /// class refuses.
    fn nvs_core_request_route(ctx, _args: [0]) {
        // Taken off the carrier before the crossing rather than read through
        // it, which is one `Arc` bump on the row and one `String` per capture:
        // [`crate::router::match_value`] reaches this program's own classes for
        // a capture typed as one, and the borrow the carrier is read through
        // cannot be alive while it does.
        let matched = inbound_of(ctx, "route")?.route().cloned();
        Ok(match matched {
            Some(matched) => crate::router::match_value(ctx, &matched)?,
            None => Value::null(),
        })
    }
}

/// The [`MOUNT`] one request carries, built out of the three facts the door
/// already recorded on the carrier — the whole of how `rule:http-server/a-request-resolves-in-five-steps` step 1's
/// selection reaches a program.
///
/// Built per read rather than held, which is [`crate::router::match_value`]'s
/// arrangement and for the same reason: the row lives on
/// [`Inbound`](nvs_runtime::Inbound), where the door put it once, and an object
/// a program is holding reaches nothing of the mount table through it.
fn mount_value(inbound: &Inbound) -> Value {
    let mut captures = NvsArray::new();
    for capture in inbound.mount_captures() {
        captures.append(Value::text(capture));
    }
    let name = inbound.mount_name().map_or_else(Value::null, Value::text);
    crate::instance::build(
        &MOUNT,
        [
            Value::text(inbound.mount_prefix()),
            Value::array(captures),
            name,
        ],
    )
}

/// The [`crate::instance::receiver`] fault a wrongly-tagged receiver is, which
/// compiled code cannot produce — [`part_slot`]'s note owns why the copy handed
/// back needs a reference of its own.
fn mount_slot(args: &[Value], index: usize, member: &str) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &MOUNT, member)?;
    let held = crate::instance::slot(receiver, index);
    #[expect(
        unsafe_code,
        reason = "the slot is owned by the receiver, which the argument slot holds a \
                  reference to for the length of the call, so the copy handed back to \
                  Novis code needs a reference of its own"
    )]
    let held = unsafe { OwnedValue::retained(held) };
    Ok(held.into_raw())
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::mount(): Core\Request\Mount` — `rule:routing/a-request-reads-its-mount`'s three facts
    /// about which mount is serving this request.
    ///
    /// **The answer is never `null`**, where the sibling `route()` is nullable:
    /// nothing matching the route table is an ordinary served request, but
    /// every request that reached a program reached it *through* a mount, and
    /// a door that strips nothing carries `""` and no captures rather than an
    /// absence. That is [`Inbound`](nvs_runtime::Inbound)'s own reading of the
    /// two fields, and [`MOUNT`]'s docs own why the pair is one object.
    fn nvs_core_request_mount(ctx, _args: [0]) {
        let inbound = inbound_of(ctx, "mount")?;
        Ok(mount_value(inbound))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request\Mount::prefix(): string` — what `rule:http-server/a-request-resolves-in-five-steps` step 2 took
    /// off the path before [`nvs_core_request_path`] answered it.
    fn nvs_core_request_mount_prefix(_ctx, args: [1]) {
        mount_slot(args, MOUNT_PREFIX, "prefix")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request\Mount::captures(): array<tainted string>` — `rule:http-server/a-mount-table-expands-at-boot`
    /// 's glob captures of the row that selected this program.
    ///
    /// The array is built once by [`mount_value`] and read back here, so the
    /// two members answer one carrier rather than two readings of it.
    fn nvs_core_request_mount_captures(_ctx, args: [1]) {
        mount_slot(args, MOUNT_CAPTURES, "captures")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request\Mount::name(): ?string` — the operator's `name` for the
    /// row that selected this program (`rule:http-server/a-mount-carries-no-policy`),
    /// read back from the instance [`mount_value`] built.
    fn nvs_core_request_mount_name(_ctx, args: [1]) {
        mount_slot(args, MOUNT_NAME_SLOT, "name")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::isHead(): bool` — `rule:http-server/head-runs-as-get`'s other half, and the only
    /// member that can tell a `HEAD` request from the `Get` [`method`] reports.
    ///
    /// A byte comparison against the token the peer wrote rather than a second
    /// reading of the roster: [`method_ordinal`] answers `Get`'s ordinal for
    /// `HEAD` deliberately, so by the time a verb is a case the difference is
    /// gone. `HEAD` is a case-sensitive token like every other (RFC 9110 § 9.1),
    /// and a lower-cased one never reaches here — the door refuses it with a
    /// `501` ([`is_known_verb`]).
    ///
    /// The server discards the body of a `HEAD` answer either way, so nothing a
    /// program does with this changes what the peer receives. What it saves is
    /// the work of producing a body that will be thrown away, which for a
    /// handler that renders a page is the whole request.
    fn nvs_core_request_is_head(ctx, _args: [0]) {
        Ok(Value::bool(inbound_of(ctx, "isHead")?.method() == "HEAD"))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::path(): tainted string` — the request's path, with the
    /// matched mount's prefix already removed.
    ///
    /// The strip is `rule:http-server/a-request-resolves-in-five-steps` step 2's and happens before the program runs,
    /// so this reads the remainder rather than computing it: an application
    /// mounted at `/admin` and one mounted at `/` see the same paths, which is
    /// the whole point of the mount table.
    fn nvs_core_request_path(ctx, _args: [0]) {
        let path = inbound_of(ctx, "path")?.path();
        Ok(Value::text(path))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::queryParameter(string $name): ?tainted string` — the
    /// query-string reader, replacing `$_GET` and `filter_input(INPUT_GET, …)`.
    ///
    /// The parse is [`crate::uri::parse_query`]'s and not a second one; the
    /// module doc owns what that costs per call and why a bracketed name is
    /// `null` here and `queryParameters`'s instead.
    fn nvs_core_request_query_parameter(ctx, args: [1]) -> Value, owns NvsStr {
        let name = name_argument(&args[0], "queryParameter")?;
        let parsed = query_fields_of(ctx, "queryParameter")?;
        Ok(single_field(parsed.get(name.as_bytes())))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::queryString(): tainted string` — the text after the
    /// first `?` of the request target, exactly as it arrived: percent-encoded,
    /// with `+` left as itself, and `""` when the target has no `?` or ends in
    /// one.
    ///
    /// **What it spends:** one string copy per call, and no parse. A request
    /// that never calls it pays nothing. It reads the raw text
    /// [`query_fields_of`] parses, so a name sent twice, which
    /// `queryParameter` reads last-wins, is here in full.
    fn nvs_core_request_query_string(ctx, _args: [0]) {
        let query = inbound_of(ctx, "queryString")?.query();
        Ok(Value::text(query))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::queryParameters(string $name): array<tainted string>` — the
    /// values a bracketed query parameter built, over [`nvs_core_request_query_parameter`]'s
    /// parse; [`field_values`] owns what each shape of value answers.
    fn nvs_core_request_query_parameters(ctx, args: [1]) {
        let name = name_argument(&args[0], "queryParameters")?;
        let parsed = query_fields_of(ctx, "queryParameters")?;
        field_values(parsed.get(name.as_bytes()), "queryParameters", "queryParametersAs")
    }
}

/// The name argument of `queryParameter`, `formField`, `queryParameters` and `formFields`, as text.
///
/// Unreachable from source at any other tag: each row's parameter is
/// `CoreTy::Text`, so `E0401` refuses anything that is not a `string` before a
/// helper runs.
fn name_argument<'a>(arg: &'a Value, member: &str) -> Result<&'a str, Fault> {
    arg.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Request::{member} expected a `string` for the name, got tag {}",
            arg.tag_byte()
        ))
    })
}

/// `queryParameter`'s and `formField`'s answer for what the parse holds under one name: the
/// text of an unbracketed value, and `null` for an absent name or a bracketed
/// one, whose values are `queryParameters`'s and `formFields`'s to read.
fn single_field(found: Option<Value>) -> Value {
    match found {
        Some(value) if value.as_text().is_some() => {
            // `get` borrows rather than retains, so the value being handed back
            // needs a reference of its own, and the caller owns exactly that one.
            #[expect(
                unsafe_code,
                reason = "the payload is live: the parsed set still holds its own \
                          reference to it at this point and is dropped after"
            )]
            let value = unsafe { OwnedValue::retained(value) };
            value.into_raw()
        }
        _ => Value::null(),
    }
}

/// `queryParameters`'s and `formFields`'s answer for what the parse holds under one
/// name: an empty array for an absent name, a list of one for an unbracketed
/// value, and a bracketed name's own array — keys and order as the peer wrote
/// them — handed over by reference, since the parse is copy-on-write.
///
/// # Errors
///
/// `ParseError` where an element is itself an array: the answer is
/// `array<tainted string>`, and a second level of brackets is a structure
/// `nested`, the shape-reading member, reads against a declared type.
fn field_values(found: Option<Value>, member: &str, nested: &str) -> Result<Value, Fault> {
    let Some(value) = found else {
        return Ok(Value::array(NvsArray::new()));
    };
    let Some(values) = value.as_array() else {
        #[expect(
            unsafe_code,
            reason = "the payload is live: the parsed set still holds its own \
                      reference to it, and the new list takes one of its own"
        )]
        let value = unsafe { OwnedValue::retained(value) };
        let mut one = NvsArray::new();
        one.append(value.into_raw());
        return Ok(Value::array(one));
    };
    let mut slot = 0;
    while let Some(at) = values.next_slot(slot) {
        if values.value_at(at).is_some_and(|v| v.as_array().is_some()) {
            let message = format!(
                "Core\\Request::{member}(): a value under this name has a second pair of \
                 brackets. Read nested values with `{nested}`"
            );
            return Err(crate::issue::parse_error("", message));
        }
        slot = at + 1;
    }
    #[expect(
        unsafe_code,
        reason = "the payload is live: the parsed set still holds its own reference \
                  to it at this point and is dropped after"
    )]
    let value = unsafe { OwnedValue::retained(value) };
    Ok(value.into_raw())
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::queryParametersAs<T>({ name?: string }): T` — the query string read
    /// as the type the call site wrote, which is `Core\Arr::shapeAs` over the
    /// array [`nvs_core_request_query_parameter`] indexes into.
    ///
    /// **Arguments 0 to 2 are what the call site wrote as its type argument**,
    /// not values — [`nvs_core_request_json_as`] states that ABI in full and
    /// `crate::registry::WRITTEN_CLASS_MEMBERS` is the roster that opens it. So
    /// the arity here is three more than the registry row's.
    ///
    /// **One member reads both**, on `rule:core-api/shape-rules` R15: with no
    /// `name` the subject is the whole parameter set, and with one it is the
    /// subtree that name reaches under [`crate::uri::place`]'s bracket
    /// convention. That is one signature with an optional argument rather than
    /// two members, and it opens no public `query(): array<mixed>` — the whole
    /// set is reachable only through a declared shape.
    ///
    /// **What it spends:** [`nvs_core_request_query_parameter`]'s parse, held on the
    /// request and shared with that member, plus the instances this call hands
    /// back. Both are O(in-flight).
    fn nvs_core_request_query_parameters_as(ctx, args: [4]) {
        // In `jsonAs`'s order: the request first, so "no request arrived" stays
        // a different fact from what the query string says.
        inbound_of(ctx, "queryParametersAs")?;
        // Unreachable from source, because arguments 0 to 2 are not a program's
        // values: `nvs_ir::lower` writes all three out of the type argument at
        // the call site, and a call naming none is `E0442` before any of this
        // runs.
        let class = args[0].as_class_desc().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Request::queryParametersAs` was called with no class in argument 0",
        ))?;
        // Unreachable from source for the same reason and refused by the same
        // `E0442`: slot 1 is the `ConstBool` the lowering emits beside the
        // descriptor, so a call that has one has the other.
        let list = args[1].as_bool().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Request::queryParametersAs` was called with no list flag in argument 1",
        ))?;
        // The zero word where the call site wrote a class, whose own contract is
        // on the descriptor above.
        let shape = args[2].as_shape_codec();
        // Asked before the parse, on `jsonAs`'s reasoning: a `T` that carries no
        // field list is a defect in the program, and saying so must not spend a
        // reading of what arrived.
        #[expect(
            unsafe_code,
            reason = "the descriptor and the contract came out of constants the \
                      compiled unit owns, so both outlive this call and every \
                      object made from them"
        )]
        unsafe {
            crate::json::check_codec(class, shape, "Core\\Request::queryParametersAs")?;
        }
        let parsed = query_fields_of(ctx, "queryParametersAs");
        // Before a failed read throws, so the recorded query of a request this call refused loses
        // its `secret` values too. With no recording it costs one test.
        if let Some(inbound) = ctx.inbound()
            && let Some(recorded) = inbound.head().recorded_query()
        {
            let name = args[3].as_text().map(str::as_bytes);
            #[expect(
                unsafe_code,
                reason = "the same descriptor and contract, still owned by the compiled unit"
            )]
            let spans = unsafe {
                crate::json::secret_form_spans(class, shape, Some(inbound.query()), name, list)
            };
            match spans {
                Some(spans) => recorded.redact(spans),
                None => recorded.withhold(),
            }
        }
        let parsed = parsed?;
        let subject = shaped_subject(parsed, &args[3]);
        #[expect(
            unsafe_code,
            reason = "the same descriptor and contract, checked above and still owned \
                      by the compiled unit, and `shaped_subject` gave this frame the \
                      one reference that `hydrate` takes"
        )]
        unsafe {
            crate::json::hydrate(
                ctx,
                class,
                shape,
                subject,
                list,
                // A query string's values are text whatever they mean, so each
                // field converts through `rule:types/conversion`'s table rather
                // than being matched against a wire type it never carried —
                // `crate::json::Reading` owns the fork.
                crate::json::Reading::Values,
                "Core\\Request::queryParametersAs",
            )
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::formField(string $name): ?tainted string` — the submitted-form
    /// reader, replacing `$_POST` and `filter_input(INPUT_POST, …)`.
    ///
    /// [`nvs_core_request_query_parameter`]'s answer over a body instead of a query
    /// string, down to the bracket convention, which is
    /// [`crate::uri::place`]'s once rather than twice.
    ///
    /// **It reads the body to its end**, and that is the whole of its rule.
    /// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` promises
    /// *every* field of a mixed form, and a form is free to
    /// write a text input after a file input — so a member answering the fields
    /// that had arrived so far would report one the peer sent as absent, which
    /// is the silent wrong answer [`nvs_runtime::Inbound`] is written against.
    /// On a `multipart/form-data` request it therefore drains what is left of
    /// the walk, and a program that wants the uploads too takes `files()`
    /// **first**: a part's bytes exist only while the walk is on it.
    ///
    /// **It is the one reading that joins another rather than claiming against
    /// it** — [`claim_form`] owns why, and it is the only place that rule
    /// lives.
    ///
    /// **The parse is per request.** The first call parses the form and
    /// [`form_of`] holds the array on the request, so every later call is one
    /// lookup. A handler that reads P fields costs O(P).
    ///
    /// **What it spends:** for a urlencoded body, the body's own bytes; for
    /// either kind, the parsed form. Both stay resident until the request ends,
    /// both are bounded by `[limits] request_body` — `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`
    /// 's cap on form field text — and both are O(in-flight).
    fn nvs_core_request_form_field(ctx, args: [1]) -> Value, owns NvsStr {
        let name = name_argument(&args[0], "formField")?;
        // Read before the claim, because it borrows the carrier immutably and
        // reading a header has no effect on the body.
        let declared = joined_field(inbound_of(ctx, "formField")?, b"content-type");
        let parsed = form_of(ctx, declared, "formField")?;
        Ok(single_field(parsed.get(name.as_bytes())))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::formFields(string $name): array<tainted string>` — the
    /// values a bracketed form field built, over [`nvs_core_request_form_field`]'s
    /// reading, which it shares down to reading the body to its end;
    /// [`field_values`] owns what each shape of value answers.
    fn nvs_core_request_form_fields(ctx, args: [1]) {
        let name = name_argument(&args[0], "formFields")?;
        let declared = joined_field(inbound_of(ctx, "formFields")?, b"content-type");
        let parsed = form_of(ctx, declared, "formFields")?;
        field_values(parsed.get(name.as_bytes()), "formFields", "formFieldsAs")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::formFieldsAs<T>({ name?: string }): T` — the submitted form read
    /// as the type the call site wrote, which is `Core\Arr::shapeAs` over the
    /// array [`nvs_core_request_form_field`] indexes into.
    ///
    /// [`nvs_core_request_query_parameters_as`]'s member over a body instead of a query
    /// string, down to the bracket convention and the ABI its first three
    /// arguments carry, and differing in the two things `formField` differs from
    /// `queryParameter` in: the form has to be read off the body, so this claims the
    /// body as a buffering reader and drains a multipart walk to its end.
    ///
    /// **What it spends:** [`nvs_core_request_form_field`]'s parse, which for a
    /// urlencoded body holds that body's own bytes until the request ends, plus
    /// the instances this call hands back and nothing kept between calls. Both
    /// are bounded by `[limits] request_body` and both are O(in-flight).
    fn nvs_core_request_form_fields_as(ctx, args: [4]) {
        // In `formField`'s order, which is `jsonAs`'s: the request first, so "no
        // request arrived" stays a different fact from what the body says, and
        // the header read borrows the carrier immutably before anything claims
        // it.
        let declared = joined_field(inbound_of(ctx, "formFieldsAs")?, b"content-type");
        // Unreachable from source, because arguments 0 to 2 are not a program's
        // values: `nvs_ir::lower` writes all three out of the type argument at
        // the call site, and a call naming none is `E0442` before any of this
        // runs.
        let class = args[0].as_class_desc().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Request::formFieldsAs` was called with no class in argument 0",
        ))?;
        // Unreachable from source for the same reason and refused by the same
        // `E0442`: slot 1 is the `ConstBool` the lowering emits beside the
        // descriptor, so a call that has one has the other.
        let list = args[1].as_bool().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Request::formFieldsAs` was called with no list flag in argument 1",
        ))?;
        // The zero word where the call site wrote a class, whose own contract is
        // on the descriptor above.
        let shape = args[2].as_shape_codec();
        // Before the body is read, on `jsonAs`'s reasoning: a `T` that carries
        // no field list is a defect in the program, and saying so must not spend
        // a reading of the body.
        #[expect(
            unsafe_code,
            reason = "the descriptor and the contract came out of constants the \
                      compiled unit owns, so both outlive this call and every \
                      object made from them"
        )]
        unsafe {
            crate::json::check_codec(class, shape, "Core\\Request::formFieldsAs")?;
        }
        let multipart = declared
            .as_deref()
            .is_some_and(crate::multipart::is_multipart);
        let parsed = form_of(ctx, declared, "formFieldsAs");
        // Before a failed read throws, so the recorded copy of a form this call refused loses
        // its `secret` values too.
        let name = args[3].as_text();
        redact_recorded(ctx, |held| {
            let form = held
                .filter(|_| !multipart)
                .and_then(|held| std::str::from_utf8(held).ok());
            #[expect(
                unsafe_code,
                reason = "the same descriptor and contract, still owned by the compiled unit"
            )]
            let spans = unsafe {
                crate::json::secret_form_spans(class, shape, form, name.map(str::as_bytes), list)
            };
            spans.map(|spans| (spans, crate::json::REDACTED_FORM))
        });
        let subject = shaped_subject(parsed?, &args[3]);
        #[expect(
            unsafe_code,
            reason = "the same descriptor and contract, checked above and still owned \
                      by the compiled unit, and `shaped_subject` gave this frame the \
                      one reference that `hydrate` takes"
        )]
        unsafe {
            crate::json::hydrate(
                ctx,
                class,
                shape,
                subject,
                list,
                // A form's fields are text whatever they mean, so each one
                // converts through `rule:types/conversion`'s table rather than
                // being matched against a wire type it never carried —
                // `crate::json::Reading` owns the fork.
                crate::json::Reading::Values,
                "Core\\Request::formFieldsAs",
            )
        }
    }
}

/// The array a shaped read hydrates: the whole parsed set, or the one subtree
/// [`SHAPE_NAME_OPTIONS`]'s `name` reaches into it.
///
/// [`nvs_core_request_query_parameters_as`] and [`nvs_core_request_form_fields_as`] answer that
/// option here rather than each their own way, because the two differ in which
/// set they parsed and in nothing after it. A name the set does not carry
/// answers `null`, which is not a set of fields and is refused as one, so "the
/// subtree is absent" and "the subtree is something else" are one refusal
/// rather than two spellings of the same fact.
///
/// The answer is **owned**, which is what `crate::json::hydrate` takes: the
/// whole-set reading hands over the array itself, and the named one retains the
/// value it found before `parsed` drops and releases everything it holds.
fn shaped_subject(parsed: NvsArray, name: &Value) -> Value {
    // Unreachable from source at any other tag: `name` is a `CoreTy::Text`
    // option, so `E0401` refuses anything that is not a `string` at the call
    // site, and a call that omits it passes `SHAPE_NAME_OPTIONS`'s `Const::Null`
    // default — which is this arm.
    let Some(name) = name.as_text() else {
        return Value::array(parsed);
    };
    let answer = parsed.get(name.as_bytes()).unwrap_or_else(Value::null);
    // `formField`'s reading of the same borrow: `get` borrows rather than retains and
    // `parsed` releases every value it holds when it drops at the end of this
    // function, so the one being handed on needs a reference of its own.
    #[expect(
        unsafe_code,
        reason = "the payload is live: `parsed` still holds its own reference \
                  to it at this point and is dropped after"
    )]
    let answer = unsafe { OwnedValue::retained(answer) };
    answer.into_raw()
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::header(string $name): ?tainted string` — the
    /// single-field reader, replacing the `HTTP_*` half of `$_SERVER` and
    /// `filter_input(INPUT_SERVER, …)`.
    ///
    /// The case rule and the join rule are the module doc's, and both are
    /// readings of what arrived rather than properties of the carrier —
    /// [`nvs_runtime::Inbound`] holds the lines and interprets none of them.
    fn nvs_core_request_header(ctx, args: [1]) -> Value, owns NvsStr {
        // Unreachable from source: the row's parameter is `CoreTy::Text`, so
        // `E0401` refuses anything that is not a `string` before this runs.
        let name = args[0].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Request::header expected a `string` for the name, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        let inbound = inbound_of(ctx, "header")?;
        Ok(match joined_field(inbound, name.as_bytes()) {
            None => Value::null(),
            Some(value) => field_text(&value, "header", "the value of this header")?,
        })
    } apply(result, _subject) {
        result
    }
}

/// The address a request came from in the one text form it has, and `None`
/// where the peer had none — [`nvs_core_request_client_ip`]'s answer, and a
/// function of its own so a test can ask it without a whole context.
fn client_text(inbound: &Inbound) -> Option<String> {
    inbound.client().map(|address| address.to_string())
}

/// The scheme a request effectively arrived over, as the one of two words
/// [`nvs_core_request_scheme`] answers with.
fn scheme_text(inbound: &Inbound) -> &'static str {
    match inbound.scheme() {
        Scheme::Http => "http",
        Scheme::Https => "https",
    }
}

/// The authority a request named, as [`nvs_core_request_host`] answers it: the
/// host part of the `Host` field, ASCII-lower-cased with any port and one
/// trailing dot removed.
///
/// Those three are equivalences the relevant specifications define rather than
/// repairs of a value that arrived broken
/// (`rule:errors/ambiguous-input-refused`), and they are the same three the
/// server compares a host mount by — so the tenant a deployment mounted is the
/// tenant this member names, with no normalising left for a program to remember.
/// A port names no different authority and is dropped for that reason;
/// `header("host")` is the line as the peer wrote it, for a program that wants
/// it back.
///
/// `None` where the request named no authority, a `Host` line with nothing in it
/// included. A served request reaches a program that way only over HTTP/1.0 or
/// HTTP/2: the server answers `400` to HTTP/1.1 with no `Host`, and to a `Host`
/// that is not ASCII or is written twice, before any mount is chosen
/// (`rule:http-server/host-matching-is-on-the-host-part-only`).
fn host_named(inbound: &Inbound) -> Option<Vec<u8>> {
    let line = joined_field(inbound, b"host")?;
    let text = line.trim_ascii();
    // A v6 address is the one authority that carries `:` inside it, and the
    // brackets are what say so, so the port is whatever follows the `]`.
    let end = if text.first() == Some(&b'[') {
        text.iter()
            .position(|byte| *byte == b']')
            .map_or(text.len(), |at| at + 1)
    } else {
        text.iter()
            .position(|byte| *byte == b':')
            .unwrap_or(text.len())
    };
    let mut host = text[..end].to_ascii_lowercase();
    if host.len() > 1 && host.last() == Some(&b'.') {
        host.pop();
    }
    (!host.is_empty()).then_some(host)
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::clientIp(): ?tainted string` — the request's client
    /// address, decided once at the door and only read here.
    ///
    /// The walk that decided it is `nvs_server::forwarded`'s
    /// (`rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`)
    /// and never this member's: what a hop asserted is a header, and whether
    /// this deployment believes it is configuration. So the carrier holds an
    /// answer rather than the claims it was reached from, and a request built
    /// in-process states that answer outright.
    ///
    /// `null` is a fact — a Unix-socket peer that forwarded nothing, a trusted
    /// hop that withheld the address — and `""` for it would be exactly the
    /// repair `rule:errors/ambiguous-input-refused` forbids.
    fn nvs_core_request_client_ip(ctx, _args: [0]) {
        Ok(match client_text(inbound_of(ctx, "clientIp")?) {
            None => Value::null(),
            Some(address) => Value::text(&address),
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::scheme(): tainted string` — the request's effective scheme.
    ///
    /// Two spellings and no third, so a program compares against a word rather
    /// than reaching for a roster: the carrier holds one of two cases and this
    /// is where they become text. Not nullable, because every request arrived
    /// over a scheme — a deployment trusting no proxy reads the connection's
    /// own, which is the same rule's fail-closed end.
    fn nvs_core_request_scheme(ctx, _args: [0]) {
        let scheme = scheme_text(inbound_of(ctx, "scheme")?);
        Ok(Value::text(scheme))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::host(): ?tainted string` — the request's authority, read
    /// off the `Host` field and normalised by [`host_named`], which owns why.
    ///
    /// No forwarded host header is read here or anywhere else: deriving an
    /// origin from one is host-header injection, and nothing in Novis needs an
    /// external origin, `Core\Router::url` answering with a path.
    fn nvs_core_request_host(ctx, _args: [0]) {
        Ok(match host_named(inbound_of(ctx, "host")?) {
            None => Value::null(),
            Some(host) => field_text(&host, "host", "the `Host` header")?,
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::headers(): array<array<tainted string>>` — the
    /// whole-header reader, replacing `getallheaders`.
    ///
    /// Nested rather than one string per name, because a field the peer sent
    /// twice is two values and a map of strings could only hold one of them.
    /// The qualifier rides on the innermost value for the same reason
    /// `Core\Jwt::verify`'s does: there is no `tainted array<T>`, so a shape
    /// that put the strings any deeper would drop it.
    fn nvs_core_request_headers(ctx, _args: [0]) {
        let inbound = inbound_of(ctx, "headers")?;
        let mut out = NvsArray::new();
        for (name, lines) in grouped_fields(inbound) {
            let mut values = NvsArray::new();
            for line in lines {
                values.append(field_text(line, "headers", "the value of a header")?);
            }
            out.set(NvsStr::new(name.as_bytes()), Value::array(values));
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::cookie(string $name): ?tainted string` — the
    /// cookie reader, replacing `$_COOKIE` and `filter_input(INPUT_COOKIE, …)`.
    ///
    /// The parse and the visibility rule are
    /// [`cookie_of`]'s; both are `rule:errors/cookie-name-bytes`, whose other end is
    /// `Core\Response::addCookie`'s refusal to write what would not be visible
    /// here. There is no second field on the carrier for cookies: they are the
    /// `Cookie` header, read as such, so nothing can hold a set of cookies that
    /// disagrees with the headers the request arrived with.
    ///
    /// A value is handed back **undecoded**, which is what makes it the same
    /// bytes `addCookie` wrote: that member percent-encodes nothing and refuses
    /// a value it could not write verbatim, so a decode here would be a
    /// substitution in the direction `rule:errors/cookie-name-bytes` closes.
    fn nvs_core_request_cookie(ctx, args: [1]) -> Value, owns NvsStr {
        // Unreachable from source: the row's parameter is `CoreTy::Text`, so
        // `E0401` refuses anything that is not a `string` before this runs.
        let name = args[0].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Request::cookie expected a `string` for the name, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        let inbound = inbound_of(ctx, "cookie")?;
        Ok(match cookie_of(inbound, name.as_bytes()) {
            None => Value::null(),
            Some(value) => field_text(value, "cookie", "the value of this cookie")?,
        })
    } apply(result, _subject) {
        result
    }
}

/// `rule:http-server/request-body-and-upload-total-are-two-caps`'s
/// `[limits] request_body` in force for this request, which every reader that
/// parses a body into memory is bounded by.
///
/// The twin of `upload_total` and the smaller of the two by default: this one
/// bounds bytes *parsed into memory*, which are resident and are paid once per
/// in-flight request, while that one bounds the total of a body streamed past
/// memory entirely. The rule is the home of both numbers and of why one cap
/// could not have governed both.
///
/// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`'s buffered multipart form fields are charged against it too, by
/// [`crate::multipart`], for the reason that row gives: a form field's text is
/// bytes parsed into memory, which is exactly what this cap means.
fn request_body(ctx: &Ctx) -> usize {
    ctx.request_body_limit()
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::body(): tainted string` — the whole-body reader,
    /// replacing `file_get_contents('php://input')`.
    ///
    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s first of three ways to read a body, and the only one that
    /// ends with all of it resident — which is why it is the one `[limits] request_body`
    /// bounds. The pull is [`nvs_runtime::RequestBody::next_chunk`]'s, so it
    /// parks this isolate rather than a thread, and chunk boundaries are the
    /// wire's and mean nothing here: every chunk lands in the same buffer.
    ///
    /// **The bound is checked before the copy, not after.** A chunk that would
    /// carry the total past `[limits] request_body` is refused while it is still the
    /// supplier's own borrowed slice, so what this member holds never exceeds
    /// the number it was given. A check made after appending would be a report
    /// about memory already spent, which `rule:http-server/request-body-and-upload-total-are-two-caps` argues is not a bound at
    /// all.
    ///
    /// **`Content-Length` is trusted up front only up to 64 KiB.** A request
    /// declaring 8M and sending one byte would otherwise cost the whole cap,
    /// per in-flight request, for nothing. Past 64 KiB the buffer grows by
    /// doubling against bytes that actually arrived, and its last growth is
    /// the declared length, so the body is held once with no spare room. A
    /// lie costs at most twice what it delivers ([`pull_whole`]).
    ///
    /// **It answers the same octets on every call**, and on a call following
    /// any other buffering reader: the first pull holds the body on the request
    /// ([`held_octets`]) and every reading after that is a copy out of the
    /// hold. `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`
    /// is why — a member that refused its own second call would be reporting a
    /// program bug about a question that has an answer sitting in memory.
    ///
    /// **What it spends:** the body's own bytes for the rest of the request,
    /// plus the [`NvsStr`] copied out of them per call. The hold is what the
    /// rule above buys with them; both are bounded by `[limits] request_body` and both
    /// are O(in-flight).
    fn nvs_core_request_body(ctx, _args: [0]) {
        // Asked before the body is, so the module doc's two facts stay apart:
        // "the request sent nothing" is the empty answer below, and "no request
        // arrived" is this throw.
        inbound_of(ctx, "body")?;
        // Before the first pull, and before the empty answer below: what this
        // member needs is the octets, so a streaming reader ahead of it refuses
        // here whether or not this request carried any bytes, while a buffering
        // one is a hold to answer out of.
        claim_body(ctx, "body", BodyNeed::Octets)?;
        let octets = held_octets(ctx, "body")?;
        // `rule:types/string-is-utf8`: a `string` holds valid UTF-8 for its
        // whole lifetime, so a body that is not one is refused rather than
        // repaired. A lossy decode would change a webhook's signed payload
        // without saying so, which spends security to buy convenience —
        // `bytes()` is the reading that has no encoding to promise.
        match std::str::from_utf8(octets) {
            Ok(text) => Ok(Value::text(text)),
            Err(why) => Err(Fault::thrown_as(
                ThrownClass::Parse,
                format!(
                    "Core\\Request::body(): the body of this request is not UTF-8 — {why} — and a \
                     `string` is UTF-8 for its whole lifetime, so there is no string these octets \
                     could be. `Core\\Request::bytes()` answers them as they arrived, out of the \
                     hold this reading has already filled"
                ),
            )),
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::bytes(): tainted bytes` — the whole request body as the
    /// octets it arrived as, named after `Core\Response::sendBytes` on the writing
    /// side.
    ///
    /// **Buffering, over the hold [`nvs_core_request_body`] fills**, which is
    /// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`
    /// rather than anything this member decides: what it needs is the octets,
    /// so it may follow `body()`, `formField()` or `json()` and any of them may
    /// follow it, and every one of them answers the same octets. A streaming
    /// reader ahead of it kept none of them and refuses here.
    ///
    /// **It answers where `body()` refuses.** A `string` is valid UTF-8 for its
    /// whole lifetime (`rule:types/string-is-utf8`), so a body that is not one
    /// has no string to be; a `bytes` promises nothing about encoding, so the
    /// same octets are an ordinary answer here. That is the whole reason this
    /// member exists rather than `body()` growing a flag.
    ///
    /// **What it spends:** nothing the first reading of the body did not
    /// already spend — the hold, bounded by `[limits] request_body` — plus the
    /// [`NvsStr`] copied out of it per call. Both are O(in-flight).
    fn nvs_core_request_bytes(ctx, _args: [0]) {
        // Asked before the body is, so "the request sent nothing" stays the
        // empty answer below and "no request arrived" stays this throw.
        inbound_of(ctx, "bytes")?;
        claim_body(ctx, "bytes", BodyNeed::Octets)?;
        Ok(Value::bytes(NvsStr::new(held_octets(ctx, "bytes")?)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::json({ maximumDepth?: uint }): mixed` — `Core\Json::decode`
    /// over the octets [`nvs_core_request_body`] answers, carrying that
    /// member's `{maximumDepth?}` bag and its default.
    ///
    /// **A member rather than the composition it looks like.**
    /// `Core\Json::decode(Core\Request::body())` reads the same document and
    /// cannot take the *claim*: it is two members, so it is `body()`'s claim,
    /// and a program that wanted the JSON reading to be refused after a
    /// streamed body would have written the refusal itself. Taking the claim
    /// under its own name is what makes this member worth the surface, and it
    /// is the argument `formField()` was admitted on.
    ///
    /// **`Content-Type` is not consulted**, on `formField()`'s reasoning: what a
    /// peer wrote in a header is not what decides what a body is. A
    /// mislabelled but valid document is read and a malformed one throws —
    /// `rule:errors/ambiguous-input-refused` refuses ambiguity, not
    /// mislabelling.
    ///
    /// **It answers the same document on every call, out of a hold of its
    /// own.** The octets are shared with every other buffering reader, and the
    /// decoded value is this member's alone: the first reading leaves it on the
    /// request ([`nvs_runtime::Inbound::hold_decoded_body`]) and a later call
    /// asking the same question is handed a reference to it rather than a
    /// second parse of bytes already in memory. That the value may be shared at
    /// all is `Core\Json::decode` building nothing but arrays and scalars, and
    /// an array being copy-on-write — which is exactly what
    /// [`nvs_core_request_json_as`] cannot say of the objects it builds, and
    /// why that member holds nothing.
    ///
    /// **A call naming a different `maximumDepth` is a different question**, so it
    /// decodes again and leaves the hold as it stands. The cap is the call's
    /// and never the request's: a `{ maximumDepth: 2 }` call still throws over a
    /// document a default-depth call already read, and the default-depth
    /// reading after it still answers.
    ///
    /// **What it spends:** the body's own bytes for the rest of the request,
    /// which is [`nvs_core_request_body`]'s hold and shared with it, plus one
    /// decoded document for the rest of the request, held once however many
    /// times the program asks. Both are bounded by `[limits] request_body` — the
    /// second as what those octets can decode to — and both are O(in-flight).
    fn nvs_core_request_json(ctx, args: [1]) {
        // In `body`'s order, and for `body`'s reasons: the request first, so
        // "no request arrived" stays a different fact from what the body says.
        inbound_of(ctx, "json")?;
        // Before the claim, because a `maximumDepth` this member will refuse is a
        // defect in the program and taking the body first would spend a
        // reading on a call that was never going to answer.
        let max = crate::json::max_depth(&args[0], "Core\\Request::json")?;
        // What this member needs is the octets, exactly as `body` needs them:
        // it holds them, so another buffering reader may follow it, and a
        // streaming reader ahead of it is refused.
        claim_body(ctx, "json", BodyNeed::Octets)?;
        // The hold, where this member has already answered at this call's
        // depth: a reference to a document in memory rather than a second
        // parse of the octets it came out of. A call naming another cap falls
        // through and decodes, and finds a hold already here, so what the
        // request keeps is the first reading and never one per depth tried.
        let held = inbound_of(ctx, "json")?.decoded_body();
        let answer = held.and_then(|held| (held.depth() == max).then(|| held.retained()));
        let first = held.is_none();
        match answer {
            Some(document) => Ok(document),
            None => {
                let octets = held_octets(ctx, "json")?;
                let document = decoded_body(octets, max, "json")?;
                if first {
                    #[expect(
                        unsafe_code,
                        reason = "the hold takes a reference of its own, which \
                                  is sound only because this call still owns one"
                    )]
                    // SAFETY: `decoded_body` handed back a value owning a live
                    // reference, and it is still owned here — the hold's own
                    // reference is given back by `Ctx`'s teardown.
                    let hold = unsafe { HeldValue::holding(document, max) };
                    ctx.inbound_mut()
                        .expect("the caller reads the request before it reads the body")
                        .hold_decoded_body(hold);
                }
                Ok(document)
            }
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::jsonAs<T>({ maximumDepth?: uint }): T` — the request body
    /// hydrated into `T`, which is `Core\Json::decodeAs` over the octets
    /// [`nvs_core_request_body`] answers, carrying that member's `{maximumDepth?}`
    /// bag and its default.
    ///
    /// **Arguments 0 to 2 are what the call site wrote as its type argument**,
    /// not values: `crate::registry::WRITTEN_CLASS_MEMBERS` puts this member on
    /// the roster whose helper is handed a `nvs_runtime::ClassDesc`, the
    /// `array<...>` flag and an inline shape's wire contract ahead of its
    /// declared parameters, and that roster's docs own why. So the arity here
    /// is three more than the registry row's.
    ///
    /// **It holds nothing of what it built**, which is the whole of what
    /// separates it from [`nvs_core_request_json`]: `decodeAs` builds objects,
    /// and two callers handed one object would share a mutable value neither
    /// asked to share. So every call hydrates the hold again, and
    /// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`'s
    /// table says so on this member's row.
    ///
    /// **It is `decodeAs` over the held octets, in one call.** The decode needs
    /// `&mut Ctx` while it reads, so this takes a handle on the hold
    /// ([`held_handle`]) and not a borrow of it. So every check `decodeAs`
    /// makes is made here with the same message: the depth, the repeated key,
    /// the budget and the integer range.
    ///
    /// **What it spends:** the body's own bytes for the rest of the request,
    /// which is [`nvs_core_request_body`]'s hold and shared with it, bounded by
    /// `[limits] request_body`, plus the instances this call hands back. Both are
    /// O(in-flight). The handle is a reference count, and copies no byte. A
    /// body that declared its length is read into one buffer of that length,
    /// so the body is held once at every size.
    fn nvs_core_request_json_as(ctx, args: [4]) {
        // In `json`'s order, and for `body`'s reasons: the request first, so
        // "no request arrived" stays a different fact from what the body says.
        inbound_of(ctx, "jsonAs")?;
        // Unreachable from source, because arguments 0 to 2 are not a
        // program's values: `crate::registry::WRITTEN_CLASS_MEMBERS` is what
        // puts the resolved `ClassDesc` in slot 0, the list flag in slot 1 and
        // an inline shape's wire contract in slot 2, and `nvs_ir::lower` writes
        // all three out of the type argument at the call site. A call naming
        // none is `E0442` — `takes 1 type argument(s)` — before any of this
        // runs.
        let class = args[0].as_class_desc().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Request::jsonAs` was called with no class in argument 0",
        ))?;
        // Unreachable from source for the same reason and refused by the same
        // `E0442`: slot 1 is the `ConstBool` the lowering emits beside the
        // descriptor, so a call that has one has the other.
        let list = args[1].as_bool().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Request::jsonAs` was called with no list flag in argument 1",
        ))?;
        // Slot 2 is an inline shape's wire contract, and a written *class* gets
        // the zero word there — `crate::json::decode_as`'s own reading, since
        // this member is that member over the request's octets.
        let shape = args[2].as_shape_codec();
        // Both questions before the claim, on `json`'s reasoning: a `maximumDepth`
        // this member will refuse and a `T` that carries no codec are defects
        // in the program, and saying so must not spend a reading of the body.
        let max = crate::json::max_depth(&args[3], "Core\\Request::jsonAs")?;
        #[expect(
            unsafe_code,
            reason = "the descriptor and the contract came out of constants the \
                      compiled unit owns, so both outlive this call and every \
                      object made from them"
        )]
        unsafe {
            crate::json::check_codec(class, shape, "Core\\Request::jsonAs")?;
        }
        // What this member needs is the octets, exactly as `body` needs them:
        // it holds them, so another buffering reader may follow it, and a
        // streaming reader ahead of it is refused.
        claim_body(ctx, "jsonAs", BodyNeed::Octets)?;
        // Before the read can throw, so the recorded copy of a body this call refused loses its
        // `secret` values too.
        let held = held_octets(ctx, "jsonAs").map(|_| ());
        redact_recorded(ctx, |held| {
            let text = held.and_then(|held| std::str::from_utf8(held).ok());
            #[expect(
                unsafe_code,
                reason = "the same descriptor and contract, still owned by the compiled unit"
            )]
            let spans = unsafe { crate::json::secret_spans(class, shape, text) };
            spans.map(|spans| (spans, crate::json::REDACTED_JSON))
        });
        held?;
        let held = held_handle(ctx, "jsonAs")?;
        let text = body_text(&held, "jsonAs")?;
        #[expect(
            unsafe_code,
            reason = "the same descriptor and contract, which `check_codec` accepted above \
                      and the compiled unit still owns"
        )]
        unsafe {
            crate::json::decode_checked(ctx, class, shape, text, max, list, "Core\\Request::jsonAs")
        }
    }
}

/// `octets` as the one JSON document they spell, for `member`.
///
/// # Errors
///
/// [`body_text`]'s, and `ParseError` where the text holds something other
/// than a single document at `max`.
fn decoded_body(octets: &[u8], max: u32, member: &str) -> Result<Value, Fault> {
    let text = body_text(octets, member)?;
    crate::json::read(text, max).map_err(|why| body_refused(member, &why.to_string()))
}

/// `octets` as the text a JSON document is read from, for `member`.
///
/// # Errors
///
/// `ParseError` for a body that is not UTF-8, and for an absent or empty one.
/// That last is a refusal rather than `null` because `mixed` cannot tell "the
/// peer sent no body" from a body holding the document `null`, and the two
/// must not answer alike; `LogicError` is not available for it either, since a
/// peer must never be able to make a program report its own defect.
fn body_text<'a>(octets: &'a [u8], member: &str) -> Result<&'a str, Fault> {
    if octets.is_empty() {
        return Err(body_refused(
            member,
            "the request carried no body, and no bytes are not the document `null`",
        ));
    }
    std::str::from_utf8(octets).map_err(|_| {
        body_refused(
            member,
            "the body is not UTF-8, so it is not a JSON document",
        )
    })
}

/// The `ParseError` a JSON body is refused with, for `member`.
///
/// `crate::json`'s shape, because this is that member's failure reached
/// through a different door: one issue for a malformed document, so a
/// `catch (ParseError $e)` reads the same whichever door it came through.
fn body_refused(member: &str, why: &str) -> Fault {
    crate::issue::parse_error("", format!("Core\\Request::{member}(): {why}"))
}

/// Replaces, in the copy of this request's body the debug spool records, each byte range `find`
/// names with the replacement it gives
/// (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`). `find` is given
/// the held octets, and where it gives `None` the recorded bytes are left out whole.
///
/// `jsonAs` and `formFieldsAs` call it with the ranges a `secret` property's values take. With no
/// recording, it costs one question of the body and `find` never runs.
fn redact_recorded(
    ctx: &mut Ctx,
    find: impl FnOnce(Option<&[u8]>) -> Option<(Vec<std::ops::Range<usize>>, &'static [u8])>,
) {
    let Some(inbound) = ctx.inbound_mut() else {
        return;
    };
    if !inbound.body().is_some_and(|body| body.records()) {
        return;
    }
    let found = find(inbound.held_body());
    let Some(body) = inbound.body() else {
        return;
    };
    match found {
        Some((spans, with)) => body.redact_recorded(&spans, with),
        None => body.withhold_recorded(),
    }
}

/// This request's octets, held on the carrier: pulled off the wire by the
/// first buffering reader that needs them, and answered out of the hold to
/// every reader after it.
///
/// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`'s
/// buffering half, in the one place the members that need the octets share.
/// `body()` copies a string out of them and the urlencoded half of `formField()`
/// parses them, and each has to be able to follow the other and answer the same
/// bytes — which is a fact about the *request*, so the hold is
/// [`nvs_runtime::Inbound`]'s and not this module's. That carrier's `held`
/// field owns why it keeps the bytes rather than a parse of them.
///
/// The caller owes the claim: this reads, and says nothing about who may.
///
/// # Errors
///
/// [`whole_body`]'s, and on the first reading only — a hold is inside
/// `[limits] request_body` already and arrived whole by the fact that it is here.
fn held_octets<'a>(ctx: &'a mut Ctx, member: &str) -> Result<&'a [u8], Fault> {
    if ctx
        .inbound()
        .expect("the caller reads the request before it reads the body")
        .held_body()
        .is_none()
    {
        let whole = whole_body(ctx, member)?;
        if whole.capacity() > whole.len() {
            // The box has no spare room, so the bytes move into a new block.
            nvs_runtime::affordable(
                Some(whole.len().max(1)),
                &format!("Core\\Request::{member}"),
            )?;
        }
        ctx.inbound_mut()
            .expect("the caller reads the request before it reads the body")
            .hold_body(whole.into_boxed_slice());
    }
    Ok(ctx
        .inbound()
        .expect("the caller reads the request before it reads the body")
        .held_body()
        .expect("the branch above holds the body before the first read of it"))
}

/// [`held_octets`], as a handle on the hold rather than a borrow of the
/// context. A reader that needs `&mut Ctx` while it reads the bytes takes this.
///
/// # Errors
///
/// [`held_octets`]'s.
fn held_handle(ctx: &mut Ctx, member: &str) -> Result<std::rc::Rc<Box<[u8]>>, Fault> {
    held_octets(ctx, member)?;
    Ok(ctx
        .inbound()
        .expect("the caller reads the request before it reads the body")
        .held_handle()
        .expect("`held_octets` holds the body before it returns"))
}

/// This request's body, pulled to its end into one buffer under
/// `[limits] request_body`.
///
/// One function rather than two copies of the loop, because `body` and the
/// urlencoded half of `formField` read the same bytes the same way and differ only
/// in what they do with them afterwards. The caller owes the claim: this reads,
/// and says nothing about who may.
///
/// A request that arrived without a body reads as an empty one. "The peer sent
/// nothing" and "no request arrived" are different facts and [`inbound_of`]
/// answers the second, so there is nothing left here to refuse.
///
/// # Errors
///
/// `RuntimeError` for a body past `[limits] request_body`, and `IOError` for one that
/// did not arrive whole. **A failure is kept** on the request
/// ([`nvs_runtime::Inbound::fail_body`]), so every later call throws it again
/// rather than reading on from where this one stopped.
fn whole_body(ctx: &mut Ctx, member: &str) -> Result<Vec<u8>, Fault> {
    let cap = request_body(ctx);
    let inbound = ctx
        .inbound_mut()
        .expect("the caller reads the request before it reads the body");
    if let Some((class, why)) = inbound.body_failure() {
        return Err(Fault::thrown_as(
            class,
            format!("Core\\Request::{member}(): {why}"),
        ));
    }
    let (class, why) = match pull_whole(inbound, cap, member) {
        Ok(whole) => return Ok(whole),
        Err(Pulled::Fatal(fault)) => return Err(fault),
        Err(Pulled::Failed(class, why)) => (class, why),
    };
    let fault = Fault::thrown_as(class, format!("Core\\Request::{member}(): {why}"));
    // `pull_whole` throws `RuntimeError` for the cap alone. The record is what
    // sends a handler that throws after this to the gate's `refused`.
    if matches!(class, ThrownClass::Runtime) {
        inbound.refuse_body_too_large();
    }
    inbound.fail_body(class, why.into_boxed_str());
    Err(fault)
}

/// The largest declared body length [`pull_whole`] reserves before the bytes
/// arrive. It is the size of one response chunk, in line with what a
/// connection's own buffers already hold.
const TRUSTED_UP_FRONT: usize = 64 * 1024;

/// Why [`pull_whole`] gave no body.
enum Pulled {
    /// The class and the message of a throw, without the member's name, which
    /// is what the request keeps.
    Failed(ThrownClass, String),
    /// The memory limit's FATAL, which ends the request, so nothing keeps it.
    Fatal(Fault),
}

/// [`whole_body`]'s loop for `member`. The buffer asks the memory limit before
/// each growth.
fn pull_whole(inbound: &mut Inbound, cap: usize, member: &str) -> Result<Vec<u8>, Pulled> {
    let mut whole: Vec<u8> = Vec::new();
    let Some(body) = inbound.body() else {
        return Ok(whole);
    };
    let over_cap = || {
        Pulled::Failed(
            ThrownClass::Runtime,
            format!(
                "this request's body is larger than `[limits] request_body` \
                 ({cap} bytes), so it is refused rather than held. That \
                 directive bounds what a body may cost in memory; a body bigger \
                 than it is one to stream rather than to read whole"
            ),
        )
    };
    // A declared length past the cap is refused before a byte is read. A
    // declared length is trusted up front only up to `TRUSTED_UP_FRONT`: a
    // peer can declare 8 MiB and send one byte, and admission counts what a
    // request holds against its core, so a reservation from the header alone
    // would let a few such peers refuse every honest request. Past it, the
    // buffer doubles as bytes arrive, and its last growth is exactly the
    // declared length, so the body is held once with no spare room.
    // **What it spends:** a body over 64 KiB peaks under twice its size during
    // its last growth. A false length costs at most twice what arrived.
    let declared = body
        .declared_len()
        .map(|declared| usize::try_from(declared).unwrap_or(usize::MAX));
    if let Some(declared) = declared {
        if declared > cap {
            // Asserted by `a_declared_length_past_the_cap_is_refused_before_a_byte_is_read`.
            return Err(over_cap());
        }
        if declared <= TRUSTED_UP_FRONT && nvs_runtime::budget::affords(declared) {
            whole.reserve_exact(declared);
        }
    }
    loop {
        match body.next_chunk() {
            Ok(None) => return Ok(whole),
            Ok(Some(chunk)) => {
                let needed = whole.len().saturating_add(chunk.len());
                if needed > cap {
                    // No case can reach this: a `.nvst` program answers no
                    // request, so it has no body to send over the bound.
                    // Asserted by
                    // `the_request_body_cap_is_the_last_body_read_and_the_first_one_refused`
                    // below, on both sides of the bound.
                    return Err(over_cap());
                }
                if needed > whole.capacity() {
                    let mut target = needed.max(whole.capacity().saturating_mul(2)).min(cap);
                    if let Some(declared) = declared.filter(|&declared| declared >= needed) {
                        target = target.min(declared);
                    }
                    nvs_runtime::affordable(Some(target), &format!("Core\\Request::{member}"))
                        .map_err(Pulled::Fatal)?;
                    whole.reserve_exact(target - whole.len());
                }
                whole.extend_from_slice(chunk);
            }
            Err(why) => {
                // No case can reach this either, and for the same reason: a
                // connection has to exist before it can fail under a body.
                // Asserted by
                // `a_body_that_fails_mid_stream_throws_rather_than_answering_its_prefix`.
                return Err(Pulled::Failed(
                    ThrownClass::Io,
                    format!("the body did not arrive whole — {why}"),
                ));
            }
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::bodyStream(): Iterable<tainted bytes>` — the
    /// streaming body reader, and `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s second of three ways.
    ///
    /// **It reads nothing.** The pull is `advance()`'s, one chunk at a time, so
    /// this call is the walk being *named* rather than taken — which is what
    /// makes it the member for a body that must not be resident whole.
    /// [`BODY_STREAM`]'s own docs are the argument for that shape and for what
    /// each chunk costs.
    ///
    /// The refusal is still checked here, so that a program answering no
    /// request learns it where it asked rather than at the first `foreach`: an
    /// empty walk and no request at all are the two facts this module's doc
    /// keeps apart.
    fn nvs_core_request_body_stream(ctx, _args: [0]) {
        inbound_of(ctx, "bodyStream")?;
        // The claim is here rather than in `advance()`, which is where the
        // bytes move: naming the walk is the reading, and a program that named
        // two readings and walked neither has still written the bug the rule
        // refuses. What this member needs is the wire itself, so it must be the
        // first reader and it is the last.
        claim_body(ctx, "bodyStream", BodyNeed::Wire)?;
        Ok(crate::instance::build(
            &BODY_STREAM,
            [Value::null(), Value::null(), Value::uint(STREAM_FRESH)],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<tainted bytes>::iterate(): Iterator<tainted bytes>` — the
    /// stream itself, because a body has no snapshot to walk.
    ///
    /// [`crate::channel`]'s shape rather than [`crate::io`]'s: the receiver's
    /// transferred reference is handed straight back out rather than released,
    /// so nothing is allocated and the cursor *is* the stream.
    unsafe fn nvs_core_request_body_stream_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &BODY_STREAM, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<tainted bytes>::advance(): bool` — pulls the next chunk off
    /// the wire, answering `false` at the end of the body.
    ///
    /// This is the only place a `foreach` over a body suspends, and it parks
    /// the isolate rather than a thread, exactly as `body`'s loop does.
    ///
    /// The chunk is copied into the receiver's slot while it is still the
    /// supplier's borrowed slice, because [`nvs_runtime::RequestBody`] lends it
    /// only until the following pull. `current()` then hands that copy out with
    /// a reference of its own, so a loop body that keeps a chunk keeps a value
    /// nothing else can invalidate.
    unsafe fn nvs_core_request_body_stream_advance(ctx, args: [1]), releases receiver {
        body_stream_step(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<tainted bytes>::current(): tainted bytes` — the chunk the last
    /// `advance()` pulled.
    unsafe fn nvs_core_request_body_stream_current(_ctx, args: [1]), releases receiver {
        body_stream_chunk(args[0])
    }
}

/// [`BODY_STREAM_ADVANCE_SYMBOL`]'s body: one pull, stored in the receiver's
/// slot, and whether there was anything to store.
///
/// A slot cleared to `null` at the end of the walk rather than left holding the
/// last chunk: the loop is over, so keeping it would hold a chunk's worth of a
/// request's memory for as long as the program held the stream value, and that
/// is a cost with nothing to buy.
///
/// # Errors
///
/// `LogicError` where the context is answering no request — the same refusal
/// [`inbound_of`] writes everywhere else — and `IOError` where the connection
/// failed under the body, which is a short walk this member refuses to report
/// as a complete one.
fn body_stream_step(ctx: &mut Ctx, value: Value) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, &BODY_STREAM, member)?;
    // No case can reach this: a `.nvst` program answers no request, so it can
    // hold no stream to advance. Asserted by
    // `a_body_stream_yields_the_chunks_the_wire_delivered`, which drives the
    // three names a `foreach` drives.
    body_carrier(ctx, "Core\\Request::bodyStream")?;
    crate::instance::set_slot(receiver, BODY_STREAM_STATE, Value::uint(STREAM_WALKED));
    // What a prefix or random read held comes first, as one chunk.
    let held = crate::instance::take_slot(receiver, BODY_STREAM_HELD);
    if held.as_bytes().is_some() {
        crate::instance::set_slot(receiver, BODY_STREAM_CHUNK, held);
        return Ok(Value::bool(true));
    }
    let pulled = body_stream_pull(ctx, NvsStr::new)?;
    let more = pulled.is_some();
    let held = pulled.map_or_else(Value::null, Value::bytes);
    crate::instance::set_slot(receiver, BODY_STREAM_CHUNK, held);
    Ok(Value::bool(more))
}

/// One pull off the request body's wire, given to `keep` while it is still the
/// supplier's borrowed slice. `None` at the end of the body.
///
/// # Errors
///
/// `IOError` where the connection failed under the body.
fn body_stream_pull<T>(ctx: &mut Ctx, keep: impl FnOnce(&[u8]) -> T) -> Result<Option<T>, Fault> {
    if ctx.inbound().is_none() {
        return Ok(None);
    }
    // A walk passed into a `Core\Html::later` slot throws here, so it does not
    // end early as if the body were complete.
    let inbound = body_carrier(ctx, "Core\\Request::bodyStream")?;
    match inbound.body() {
        None => Ok(None),
        Some(body) => match body.next_chunk() {
            Ok(chunk) => Ok(chunk.map(keep)),
            // No case can reach this, for `body`'s reason: a connection has to
            // exist before it can fail under a body. Asserted by
            // `a_body_stream_that_fails_mid_walk_throws_rather_than_ending`.
            Err(why) => Err(Fault::thrown_as(
                ThrownClass::Io,
                format!("Core\\Request::bodyStream(): the body did not arrive whole — {why}"),
            )),
        },
    }
}

/// The start of the body `stream` walks, given to `read`: at least `want`
/// bytes of it, or the whole body where it is shorter. Nothing is consumed:
/// the bytes are kept in the stream's held slot, and its first `advance()`
/// gives them.
///
/// `Core\Mime::detect(Core\Request::bodyStream())` reads the start of a raw
/// upload this way. **What it spends:** the held bytes, until the walk gives
/// them or the stream is freed.
///
/// # Errors
///
/// `LogicError` where the context answers no request, or where the walk has
/// already started, since its first bytes are gone. `IOError` from the wire.
fn body_stream_hold<T>(
    ctx: &mut Ctx,
    stream: Value,
    want: usize,
    who: &'static str,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T, Fault> {
    let receiver = crate::instance::receiver(stream, &BODY_STREAM, who)?;
    served(ctx, who)?;
    let state = crate::instance::slot(receiver, BODY_STREAM_STATE)
        .as_uint()
        .unwrap_or(STREAM_FRESH);
    if state == STREAM_WALKED {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{who}: this body stream has already been read by a loop, so its start is gone. \
                 Call {who} before the loop"
            ),
        ));
    }
    let now = crate::instance::slot(receiver, BODY_STREAM_HELD);
    let have = now.as_bytes().unwrap_or(&[]);
    if have.len() >= want || state == STREAM_ENDED {
        return Ok(read(have));
    }
    let mut held = Vec::new();
    let mut keep = |bytes: &[u8]| {
        crate::regex::grow_bytes(&mut held, bytes.len(), who)?;
        held.extend_from_slice(bytes);
        Ok::<usize, Fault>(held.len())
    };
    let mut len = keep(have)?;
    let mut ended = false;
    while len < want {
        let Some(kept) = body_stream_pull(ctx, &mut keep)? else {
            ended = true;
            break;
        };
        len = kept?;
    }
    let answer = read(&held);
    let kept = if held.is_empty() {
        Value::null()
    } else {
        Value::bytes(NvsStr::new(&held))
    };
    crate::instance::set_slot(receiver, BODY_STREAM_HELD, kept);
    if ended {
        crate::instance::set_slot(receiver, BODY_STREAM_STATE, Value::uint(STREAM_ENDED));
    }
    Ok(answer)
}

/// The first `max` bytes of the body `stream` walks, or the whole body where
/// it is shorter. The walk still gives every byte afterwards.
///
/// # Errors
///
/// [`body_stream_hold`]'s.
pub(crate) fn body_stream_prefix(
    ctx: &mut Ctx,
    stream: Value,
    max: usize,
    who: &'static str,
) -> Result<Vec<u8>, Fault> {
    body_stream_hold(ctx, stream, max, who, |held| first_of(held, max, who))?
}

/// A copy of the first `max` bytes of `held`, or of all of them where there are
/// fewer, asked of the memory limit first.
fn first_of(held: &[u8], max: usize, who: &str) -> Result<Vec<u8>, Fault> {
    let first = &held[..max.min(held.len())];
    nvs_runtime::affordable(Some(first.len().max(1)), who)?;
    Ok(first.to_vec())
}

/// The whole body `stream` walks, held under `[limits] request_body` for a
/// member that reads it in any order, and given to `read`. As
/// [`body_stream_prefix`], the walk still gives every byte afterwards.
///
/// # Errors
///
/// [`body_stream_hold`]'s, and `RuntimeError` for a body larger than
/// `[limits] request_body`.
pub(crate) fn body_stream_whole<T>(
    ctx: &mut Ctx,
    stream: Value,
    who: &'static str,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T, Fault> {
    let bound = request_body(ctx);
    body_stream_hold(ctx, stream, bound.saturating_add(1), who, |whole| {
        if whole.len() > bound {
            return Err(Fault::thrown(format!(
                "{who}: the request body is larger than `[limits] request_body` ({bound} bytes), \
                 and reading it in any order needs all of it in memory. Write it to a file with \
                 `Core\\IO::writeStream`, then pass the `Core\\IO\\File`"
            )));
        }
        Ok(read(whole))
    })?
}

/// Throws where `part` is not the part the files walk is on, so a member
/// given a part the walk has passed learns it where it was called.
///
/// # Errors
///
/// [`part_parse`]'s two refusals.
pub(crate) fn part_current(ctx: &mut Ctx, part: Value, who: &'static str) -> Result<(), Fault> {
    let ordinal = part_ordinal(part, "content")?;
    part_parse(ctx, ordinal, who)?;
    Ok(())
}

/// [`BODY_STREAM_CURRENT_SYMBOL`]'s body: the slot [`body_stream_step`] last
/// wrote.
///
/// # Errors
///
/// [`crate::instance::current_element`]'s.
fn body_stream_chunk(value: Value) -> Result<Value, Fault> {
    crate::instance::current_element(value, &BODY_STREAM, BODY_STREAM_CHUNK, Tag::Null)
}

nvs_runtime::nvs_helper! {
    /// `Core\Request::files(): Iterable<Core\Request\Part>` — `rule:http-server/an-upload-is-received-only-through-files`'s
    /// walk over this request's uploads, replacing `$_FILES` and
    /// `move_uploaded_file` with a stream that never reaches a temporary
    /// directory.
    ///
    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s third way of reading one body, and the only one that
    /// reads it as *structure*. The parse is built here and stored on
    /// [`nvs_runtime::Inbound`], because the walk this answers reaches it again
    /// through a different value on every `advance()` and `formField()` will read the
    /// form fields it buffered on the way past — that carrier's `parts` field
    /// owns the argument.
    ///
    /// **A request that declared no multipart body walks empty.** Nothing is
    /// held for it, and `advance()` then answers `false` at once: "this request
    /// sent no files" is exactly true of a `GET`, and a throw there would make
    /// every handler write the content-type check this member has already done.
    /// A request that declares a multipart body and then does not say how to
    /// read one is the other case, and is refused — `crate::multipart`'s
    /// `is_multipart` is where the two are split apart.
    fn nvs_core_request_files(ctx, _args: [0]) {
        // Read before the claim because it borrows the carrier immutably and
        // reading a header has no effect on the body; the claim below is still
        // the first thing that happens *to* the request.
        let declared = joined_field(inbound_of(ctx, "files")?, b"content-type");
        // The claim is here rather than at the first part, for `bodyStream`'s
        // reason: naming the walk is the reading. The wire is what it needs —
        // the file parts are streamed past rather than held, so this walk can
        // only be the first reader of the body.
        claim_body(ctx, "files", BodyNeed::Wire)?;
        if let Some(declared) = declared.filter(|value| crate::multipart::is_multipart(value)) {
            // No case can reach this: a `.nvst` program answers no request, so
            // it carries no `Content-Type` to declare a body with. Asserted by
            // `a_multipart_body_that_declares_no_boundary_is_refused_where_it_is_named`.
            let boundary = crate::multipart::boundary_of(&declared).map_err(|why| {
                Fault::thrown_as(
                    ThrownClass::Parse,
                    format!(
                        "Core\\Request::files(): this request declared a multipart body and \
                         then did not say how to read one — {why}"
                    ),
                )
            })?;
            let (cap, parts) = (request_body(ctx), ctx.multipart_parts_limit());
            let deadline = nvs_runtime::DeadlineBatch::new(ctx);
            ctx.inbound_mut()
                .expect("the read above refuses a context that is answering no request")
                .hold_parts(Box::new(crate::multipart::Multipart::new(
                    &boundary, cap, parts, deadline,
                )));
        }
        Ok(crate::instance::build(&FILES, [Value::null()]))
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterable<Part>::iterate(): Iterator<Part>` — the walk itself, because
    /// the next part does not exist when the walk is named.
    ///
    /// [`nvs_core_request_body_stream_iterate`]'s shape and for its reason: the
    /// receiver's transferred reference is handed straight back out, so nothing
    /// is allocated and the cursor *is* the parse.
    unsafe fn nvs_core_request_files_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &FILES, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<Part>::advance(): bool` — walks the parse to the next file
    /// part, answering `false` at the closing delimiter.
    ///
    /// This is the only place a `foreach` over an upload suspends, and it parks
    /// the isolate rather than a thread: every pull underneath is
    /// [`nvs_runtime::RequestBody::next_chunk`]'s.
    ///
    /// **Advancing past a part whose bytes nobody read drains it**, which is the
    /// parse's own behaviour and `rule:http-server/an-upload-is-received-only-through-files`'s rule — skipping an upload the
    /// application does not recognise is simply not touching it.
    unsafe fn nvs_core_request_files_advance(ctx, args: [1]), releases receiver {
        files_step(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<Part>::current(): Core\Request\Part` — the part the last
    /// `advance()` opened.
    unsafe fn nvs_core_request_files_current(_ctx, args: [1]), releases receiver {
        files_part(args[0])
    }
}

/// The fault a failed multipart walk throws, for the member `head` names.
///
/// The deadline's FATAL where the request's time limit passed during the walk
/// (`rule:http-server/time-is-bounded-inside-a-helper`). `IOError` where the
/// connection failed under the body. `ParseError` where what arrived is not
/// the multipart body the request declared. The memory limit's FATAL where it
/// has no room for what the walk keeps. The parse records which of the four
/// caused its error, at the one place each is known.
fn walk_failed(ctx: &Ctx, failure: crate::multipart::Failure, head: &str, why: &str) -> Fault {
    use crate::multipart::Failure;
    let (class, what) = match failure {
        Failure::Deadline => {
            if let Err(fatal) = nvs_runtime::poll_deadline(ctx, head) {
                return fatal;
            }
            // The deadline word is never cleared once set, so the arm above
            // always returns. This keeps the function total without a panic.
            (
                ThrownClass::Runtime,
                "the request's time limit passed while its body was read",
            )
        }
        Failure::Memory => return Fault::fatal(format!("{head}: {why}")),
        Failure::Wire => (ThrownClass::Io, "the body did not arrive whole"),
        Failure::Body => (
            ThrownClass::Parse,
            "this is not the multipart body the request declared",
        ),
    };
    Fault::thrown_as(class, format!("{head}: {what} — {why}"))
}

/// [`FILES_ADVANCE_SYMBOL`]'s body: one part, built into the receiver's slot,
/// and whether there was one.
///
/// The slot is cleared to `null` at the end of the walk rather than left holding
/// the last part, on [`body_stream_step`]'s reasoning: the loop is over, so
/// keeping it would hold a part's declarations for as long as the program held
/// the walk value.
///
/// # Errors
///
/// `LogicError` where the context is answering no request — [`inbound_of`]'s
/// refusal — `IOError` where the connection failed under the body, and
/// `ParseError` where what arrived is not the multipart body the request
/// declared, both from [`walk_failed`]. The deadline's FATAL where the
/// request's time limit passed during the walk.
fn files_step(ctx: &mut Ctx, value: Value) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, &FILES, member)?;
    // No case can reach this: a `.nvst` program answers no request, so it can
    // hold no walk to advance. Asserted by
    // `a_files_walk_yields_the_file_parts_and_drains_what_it_passes`, which
    // drives the three names a `foreach` drives.
    let inbound = body_carrier(ctx, "Core\\Request::files")?;
    let opened = match inbound.parts_mut() {
        // No parse, or no body at all: both are a request with no file parts in
        // it, which is an empty walk rather than a refusal.
        None => None,
        Some((parse, mut body)) => {
            let parse = parse
                .downcast_mut::<crate::multipart::Multipart>()
                .expect("`files()` is the only member that holds a parse, and it holds this one");
            match parse.next_part(&mut body) {
                Ok(head) => head.map(|head| (head, parse.opened())),
                Err(why) => {
                    // No case can reach either of these: a `.nvst` program
                    // answers no request, so it holds no parse to walk and no
                    // connection to fail under one. Asserted by
                    // `a_files_walk_that_fails_mid_body_throws_rather_than_ending`
                    // and by
                    // `a_multipart_body_that_declares_no_boundary_is_refused_where_it_is_named`.
                    let failure = parse.failure();
                    return Err(walk_failed(ctx, failure, "Core\\Request::files()", &why));
                }
            }
        }
    };
    let more = opened.is_some();
    let held = match opened {
        None => Value::null(),
        Some((head, ordinal)) => part_value(&head, ordinal)?,
    };
    crate::instance::set_slot(receiver, FILES_PART, held);
    Ok(Value::bool(more))
}

/// [`FILES_CURRENT_SYMBOL`]'s body: the slot [`files_step`] last wrote,
/// retained, because the receiver keeps it until the next part is opened.
///
/// # Errors
///
/// [`crate::instance::current_element`]'s.
fn files_part(value: Value) -> Result<Value, Fault> {
    crate::instance::current_element(value, &FILES, FILES_PART, Tag::Null)
}

/// One [`PART`] instance, built out of the header block the parse read, or the
/// `ParseError` [`peer_text`] throws for a declaration that is not UTF-8.
///
/// The three declarations are copied here rather than borrowed from the parse,
/// because the part outlives the buffer they were read out of: the very next
/// `advance()` compacts it. That is one short allocation per *file* part, which
/// is O(in-flight) and bounded by `MAX_PARTS`.
fn part_value(head: &crate::multipart::PartHead, ordinal: usize) -> Result<Value, Fault> {
    // All three are checked before any is built: a `Value` owns its reference
    // and nothing releases one an early return leaves behind.
    let name = peer_text(
        &head.name,
        ThrownClass::Parse,
        "files",
        "the name of a part",
    )?;
    let filename = peer_text(
        &head.filename,
        ThrownClass::Parse,
        "files",
        "the file name of a part",
    )?;
    // RFC 7578 § 4.4's default where the part declared none, which is the class
    // doc's decision and not a repair of a missing value.
    let content_type = peer_text(
        head.content_type.as_deref().unwrap_or(b"text/plain"),
        ThrownClass::Parse,
        "files",
        "the `Content-Type` of a part",
    )?;
    Ok(crate::instance::build(
        &PART,
        [
            Value::text(name),
            Value::text(filename),
            Value::text(content_type),
            Value::uint(
                u64::try_from(ordinal).expect("`MAX_PARTS` bounds a body at a thousand parts"),
            ),
        ],
    ))
}

/// What one of [`PART`]'s three readers answers: the slot the part was built
/// with, retained for the caller.
///
/// One helper rather than three bodies, so none of them spells a slot index
/// itself — [`crate::io`]'s `metadata_slot` is the same shape for the same
/// reason.
///
/// # Errors
///
/// The [`crate::instance::receiver`] fault a wrongly-tagged receiver is, which
/// compiled code cannot produce.
fn part_slot(args: &[Value], index: usize, member: &str) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &PART, member)?;
    let held = crate::instance::slot(receiver, index);
    #[expect(
        unsafe_code,
        reason = "the slot is owned by the receiver, which the argument slot holds a \
                  reference to for the length of the call, so the copy handed back to \
                  Novis code needs a reference of its own"
    )]
    let held = unsafe { OwnedValue::retained(held) };
    Ok(held.into_raw())
}

nvs_runtime::nvs_helper! {
    /// `Core\Request\Part::name(): tainted string` — the form field this file
    /// arrived under.
    ///
    /// `tainted` although `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` marks only the other two: the class doc
    /// owns why, and it is that a peer chooses this string as freely as it
    /// chooses the filename.
    fn nvs_core_request_part_name(_ctx, args: [1]) {
        part_slot(args, PART_FIELD, "name")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request\Part::filename(): tainted string` — the client's claimed
    /// name, which is never a path here.
    fn nvs_core_request_part_filename(_ctx, args: [1]) {
        part_slot(args, PART_FILENAME, "filename")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Request\Part::contentType(): tainted string` — what the client said
    /// the bytes are, or RFC 7578 § 4.4's `text/plain` where it said nothing.
    fn nvs_core_request_part_content_type(_ctx, args: [1]) {
        part_slot(args, PART_CONTENT_TYPE, "contentType")
    }
}

/// The [`PART_ORDINAL`] the part in `value` was stamped with.
///
/// # Errors
///
/// The [`crate::instance::receiver`] fault a wrongly-tagged receiver is, which
/// compiled code cannot produce.
fn part_ordinal(value: Value, member: &'static str) -> Result<u64, Fault> {
    let receiver = crate::instance::receiver(value, &PART, member)?;
    // unreachable from source: the slot is filled by `part_value` with a
    // `Value::uint` and by nothing else, and a `Core` instance has no reachable
    // property for a program to write one through — `E0322` refuses the
    // spelling. A tag here is this crate having laid the part out wrongly.
    crate::instance::slot(receiver, PART_ORDINAL)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Request\\Part::{member} found no ordinal on the part it was called on"
            ))
        })
}

/// The parse of this request's body and the octets it reads, borrowed together
/// and **only** while the part stamped `ordinal` is the one the walk is on.
///
/// The one place `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s "valid only while this part is the iterator's
/// current one" is compared, so `content()`, its `advance()` and `readAll()`
/// cannot come to disagree about what a stale part is. `Multipart::opened`
/// counts field parts as well, which is what makes it a position in the body
/// rather than a position among the parts that were answered.
///
/// `Ok(None)` where the request holds no parse or no body: a part cannot exist
/// without one, so this is not a state a program reaches — it is the same
/// "nothing to read" [`files_step`] answers an empty walk with.
///
/// # Errors
///
/// `LogicError` where the context is answering no request — [`inbound_of`]'s
/// refusal — and where the walk has moved past the part the caller holds.
fn part_parse<'ctx>(
    ctx: &'ctx mut Ctx,
    ordinal: u64,
    who: &'static str,
) -> Result<
    Option<(
        &'ctx mut crate::multipart::Multipart,
        nvs_runtime::BodySource<'ctx>,
    )>,
    Fault,
> {
    // No case can reach this: a `.nvst` program answers no request, so it can
    // hold no part to read. Asserted by
    // `a_parts_content_walks_the_bytes_of_the_part_the_walk_is_on`.
    let inbound = body_carrier(ctx, who)?;
    let Some((parse, body)) = inbound.parts_mut() else {
        return Ok(None);
    };
    let parse = parse
        .downcast_mut::<crate::multipart::Multipart>()
        .expect("`files()` is the only member that holds a parse, and it holds this one");
    let opened =
        u64::try_from(parse.opened()).expect("`MAX_PARTS` bounds a body at a thousand parts");
    if opened != ordinal {
        // No case can reach this either, and for the same reason. Asserted by
        // `a_part_the_walk_has_moved_past_refuses_rather_than_reading_the_current_one`.
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{who}(): this part is not the one the walk is on — the \
                 walk has opened part {opened} since this one was part {ordinal}, and a part's \
                 bytes are gone once it has. A part is read where it is yielded, or its bytes \
                 are copied there into something the program keeps"
            ),
        ));
    }
    Ok(Some((parse, body)))
}

nvs_runtime::nvs_helper! {
    /// `Core\Request\Part::content(): Iterable<tainted bytes>` — `rule:http-server/a-part-is-consumed-in-one-of-three-ways`
    /// 's chunk-at-a-time reading of one upload.
    ///
    /// **It reads nothing**, exactly as `bodyStream` reads nothing: the pull is
    /// `advance()`'s. What happens here is the stamp being copied into the walk
    /// and checked once, so a program that named a walk over a part the parse
    /// had already left learns it where it asked rather than at the first
    /// chunk — [`nvs_core_request_body_stream`]'s reasoning about where a
    /// refusal lands, over the one thing a body walk has no equivalent of.
    fn nvs_core_request_part_content(ctx, args: [1]) {
        part_content_walk(ctx, args[0])
    }
}

/// The walk `content()` gives over `part`, checked as `content()` checks it:
/// the part must be the one the files walk is on. A member that reads a part
/// forward, such as `Core\Csv::rows`, reads it through this walk
/// (`crate::byte_source`), so a part is consumed one way whoever reads it.
///
/// The walk is its own cursor, and the caller owns the one reference built.
///
/// # Errors
///
/// [`part_parse`]'s two refusals, named after `content()`.
pub(crate) fn part_content_walk(ctx: &mut Ctx, part: Value) -> Result<Value, Fault> {
    let ordinal = part_ordinal(part, "content")?;
    part_parse(ctx, ordinal, CONTENT_WHO)?;
    Ok(crate::instance::build(
        &PART_CONTENT,
        [Value::null(), Value::uint(ordinal)],
    ))
}

nvs_runtime::nvs_helper! {
    /// `Iterable<tainted bytes>::iterate(): Iterator<tainted bytes>` — the walk
    /// itself, because a part's next chunk does not exist when it is named.
    unsafe fn nvs_core_request_part_content_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &PART_CONTENT, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<tainted bytes>::advance(): bool` — pulls the next run of this
    /// part's bytes, answering `false` at its closing delimiter.
    ///
    /// The chunk is copied into the receiver's slot while it is still the
    /// parse's borrowed span, for [`body_stream_step`]'s reason:
    /// `Multipart::next_chunk` lends it only until the following pull.
    unsafe fn nvs_core_request_part_content_advance(ctx, args: [1]), releases receiver {
        part_content_step(ctx, args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `Iterator<tainted bytes>::current(): tainted bytes` — the chunk the last
    /// `advance()` pulled.
    unsafe fn nvs_core_request_part_content_current(_ctx, args: [1]), releases receiver {
        part_content_chunk(args[0])
    }
}

/// [`PART_CONTENT_ADVANCE_SYMBOL`]'s body: one pull, stored in the receiver's
/// slot, and whether there was anything to store.
///
/// The slot is cleared to `null` at the end of the part, on [`body_stream_step`]'s
/// reasoning: the loop is over, so keeping the last chunk would hold a chunk's
/// worth of a request's memory for as long as the program held the walk.
///
/// # Errors
///
/// [`part_parse`]'s two refusals, `IOError` where the connection failed under
/// the body, and `ParseError` where what arrived is not the multipart body the
/// request declared — [`files_step`]'s split, read off the same flag for the
/// same reason.
fn part_content_step(ctx: &mut Ctx, value: Value) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, &PART_CONTENT, member)?;
    let ordinal = crate::instance::slot(receiver, PART_CONTENT_ORDINAL)
        .as_uint()
        .expect("`content()` builds this walk with the ordinal it read off the part");
    let pulled = match part_parse(ctx, ordinal, CONTENT_WHO)? {
        None => None,
        Some((parse, mut body)) => match parse.next_chunk(&mut body) {
            Ok(chunk) => chunk.map(NvsStr::new),
            Err(why) => {
                // No case can reach this: a `.nvst` program answers no request,
                // so it holds no part for a connection to fail under. Asserted
                // by `a_parts_content_that_fails_mid_part_throws_rather_than_ending`.
                let failure = parse.failure();
                return Err(walk_failed(
                    ctx,
                    failure,
                    "Core\\Request\\Part::content()",
                    &why,
                ));
            }
        },
    };
    let more = pulled.is_some();
    let held = pulled.map_or_else(Value::null, Value::bytes);
    crate::instance::set_slot(receiver, PART_CONTENT_CHUNK, held);
    Ok(Value::bool(more))
}

/// [`PART_CONTENT_CURRENT_SYMBOL`]'s body: the slot [`part_content_step`] last
/// wrote, retained, because the receiver keeps it until the next pull.
///
/// # Errors
///
/// [`crate::instance::current_element`]'s.
fn part_content_chunk(value: Value) -> Result<Value, Fault> {
    crate::instance::current_element(value, &PART_CONTENT, PART_CONTENT_CHUNK, Tag::Null)
}

nvs_runtime::nvs_helper! {
    /// `Core\Request\Part::readAll({max?}): tainted bytes` — `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s
    /// buffered reading of one upload.
    ///
    /// **Two bounds, and which one applies is what the argument says**, which
    /// is the rule's own split: a bare call is held to `[limits] request_body`,
    /// because what arrives unasked is what that directive governs, and a call
    /// naming a `max` is held to that number and checked against the request
    /// tree's `[limits] memory` instead, because what an application chooses to
    /// hold is what *that* one governs. The bare call is therefore safe by
    /// construction while the rule's deliberate 200M buffer stays expressible, and
    /// neither reading needs a directive of its own.
    ///
    /// **A `max` over the request's memory ceiling is refused, not clamped.** A
    /// clamp would answer a program that asked for 200M with a refusal naming
    /// 64M at some later chunk, which is the same failure one call further from
    /// the mistake.
    fn nvs_core_request_part_read_all(ctx, args: [2]) {
        let ordinal = part_ordinal(args[0], "readAll")?;
        // unreachable from source: `max` is `CoreTy::Uint` in
        // `READ_ALL_OPTIONS`, so `E0401` refuses anything else at the call site
        // and an absent option arrives as that row's own default. What is left
        // is a lowering bug.
        let asked = args[1].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Request\\Part::readAll expected {:?} for its max, got tag {}",
                Tag::Uint,
                args[1].tag_byte()
            ))
        })?;
        let bound = read_all_bound(ctx, asked)?;
        let whole = part_read_all(ctx, ordinal, bound)?;
        Ok(Value::bytes(NvsStr::new(&whole)))
    }
}

/// How many bytes `readAll` may hold for this call, and what to call the bound
/// in a refusal — [`nvs_core_request_part_read_all`]'s doc is the decision.
///
/// # Errors
///
/// `LogicError` where an explicit `max` is larger than the whole of what this
/// request may hold, which is a program asking for a buffer the tree it runs
/// in has no room for.
fn read_all_bound(ctx: &Ctx, asked: u64) -> Result<(usize, &'static str), Fault> {
    if asked == 0 {
        return Ok((request_body(ctx), "`[limits] request_body`"));
    }
    let memory = ctx.memory_limit();
    let asked = usize::try_from(asked).unwrap_or(usize::MAX);
    if memory > 0 && asked > memory {
        // No case can reach this: a `.nvst` program answers no request, so it
        // holds no part to read. Asserted by
        // `a_read_all_max_over_the_requests_own_memory_is_refused_at_the_call`.
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "Core\\Request\\Part::readAll(): a `max` of {asked} bytes is larger than \
                 `[limits] memory` ({memory} bytes), which is the whole of what this request \
                 may hold. That is refused here rather than clamped, because a bound the \
                 request cannot honour is a decision to take at the call and not at the chunk \
                 that would cross it"
            ),
        ));
    }
    Ok((asked, "the `max` this call asked for"))
}

/// [`nvs_core_request_part_read_all`]'s body: the part's bytes, pulled to its
/// end under `bound`.
///
/// The bytes over the bound are never held — the refusal happens at the chunk
/// that would cross it, exactly as [`nvs_core_request_body`]'s does, so a part
/// far larger than the bound costs one chunk rather than the part.
///
/// # Errors
///
/// [`part_parse`]'s two refusals, `RuntimeError` past `bound`, and the `IOError`
/// / `ParseError` split [`part_content_step`] makes off the same flag.
fn part_read_all(
    ctx: &mut Ctx,
    ordinal: u64,
    bound: (usize, &'static str),
) -> Result<Vec<u8>, Fault> {
    let (bound, named) = bound;
    let mut whole: Vec<u8> = Vec::new();
    let Some((parse, mut body)) = part_parse(ctx, ordinal, r"Core\Request\Part::readAll")? else {
        return Ok(whole);
    };
    loop {
        match parse.next_chunk(&mut body) {
            Ok(None) => return Ok(whole),
            Ok(Some(chunk)) => {
                if whole.len().saturating_add(chunk.len()) > bound {
                    // No case can reach this: a `.nvst` program answers no
                    // request, so it has no part to send over the bound.
                    // Asserted by `a_parts_read_all_holds_its_bound_on_both_sides`,
                    // on both sides of it.
                    return Err(Fault::thrown(format!(
                        "Core\\Request\\Part::readAll(): this part is larger than {named} \
                         ({bound} bytes), so it is refused rather than held. A part bigger \
                         than what this call may hold is one to walk with `content()` or to \
                         write out with `saveTo()`, neither of which holds more than a chunk"
                    )));
                }
                crate::regex::grow_bytes(&mut whole, chunk.len(), r"Core\Request\Part::readAll")?;
                whole.extend_from_slice(chunk);
            }
            Err(why) => {
                // No case can reach this either, and for `content()`'s reason.
                // Asserted by `a_parts_read_all_that_fails_mid_part_throws_rather_than_ending`.
                let failure = parse.failure();
                return Err(walk_failed(
                    ctx,
                    failure,
                    "Core\\Request\\Part::readAll()",
                    &why,
                ));
            }
        }
    }
}

/// `Core\Request\Part::saveTo`'s member name, in one place: it is what
/// [`crate::io::stream_to_disk`] quotes in every refusal it raises on this
/// member's behalf.
const SAVE_TO: &str = r"Core\Request\Part::saveTo";

nvs_runtime::nvs_helper! {
    /// `Core\Request\Part::saveTo(string $path, {max?, overwrite?}): void` —
    /// `rule:core-classes/io-write-stream`, and the path 99.9% of uploads take.
    ///
    /// **A delegation, not an implementation.** The rule says `Core\IO::writeStream`
    /// is where a stream reaches disk and that this member delegates to it, so
    /// what is here is the walk `content()` already answers with, handed to
    /// [`crate::io::stream_to_disk`] under the same `{max?, overwrite?}` bag.
    /// The two rules it gives that member — `overwrite` defaulting to `false`,
    /// and a failure removing the partial file — are therefore this member's
    /// too without being restated anywhere: they are one implementation with
    /// two doors, which is `rule:core-classes/io-write-stream`'s own argument for writing it that way.
    ///
    /// **The identity check happens before the file is created.**
    /// [`part_parse`] refuses a part the walk has moved past, and it runs first
    /// so that a stale part leaves nothing on disk — `stream_to_disk` opens the
    /// destination before it pulls a chunk, and a refusal after that point
    /// would have to unlink a file the program was right to be refused.
    ///
    /// **What it spends:** one chunk, resident — [`PART_CONTENT`]'s figure,
    /// because this is that walk with a file on the other end of it. `max` is
    /// unbounded by default for [`crate::io::WRITE_STREAM_OPTIONS`]'s reason
    /// and not `readAll`'s: nothing is being held, so there is no memory limit
    /// for a default to inherit from.
    fn nvs_core_request_part_save_to(ctx, args: [4]) {
        let ordinal = part_ordinal(args[0], "saveTo")?;
        // unreachable from source for the reason `readAll`'s two option reads
        // give: the rows are `CoreTy::Text`, `CoreTy::Uint` and `CoreTy::Bool`,
        // so `E0401` refuses anything else at the call site and an absent
        // option arrives as its row's own default.
        let path = args[1].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "{SAVE_TO} expected {:?} for its path, got tag {}",
                Tag::Str,
                args[1].tag_byte()
            ))
        })?;
        let max = args[2].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "{SAVE_TO} expected {:?} for its max, got tag {}",
                Tag::Uint,
                args[2].tag_byte()
            ))
        })?;
        let overwrite = args[3].as_bool().ok_or_else(|| {
            Fault::fatal(format!(
                "{SAVE_TO} expected {:?} for its overwrite, got tag {}",
                Tag::Bool,
                args[3].tag_byte()
            ))
        })?;
        let path = std::path::Path::new(path);
        part_parse(ctx, ordinal, SAVE_TO)?;
        #[expect(
            unsafe_code,
            reason = "the walk is built in this frame and `stream_to_disk` \
                      borrows its source, so this frame owns the one reference \
                      to it on either arm"
        )]
        let walk = unsafe {
            OwnedValue::from_raw(crate::instance::build(
                &PART_CONTENT,
                [Value::null(), Value::uint(ordinal)],
            ))
        };
        let wrote = crate::io::stream_to_disk(ctx, path, walk.get(), max, overwrite, SAVE_TO);
        drop(walk);
        wrote?;
        Ok(Value::null())
    }
}

/// `Core\Request\Part::content`'s name, as [`part_parse`] quotes it.
const CONTENT_WHO: &str = r"Core\Request\Part::content";

/// `Core\Request\Part::peek`'s name, as its errors quote it.
const PEEK: &str = r"Core\Request\Part::peek";

nvs_runtime::nvs_helper! {
    /// `Core\Request\Part::peek(uint $max): tainted bytes` — the part's first
    /// `min($max, size)` bytes, and nothing consumed.
    ///
    /// The bytes are held on the parse, so `content()`, `readAll` and `saveTo`
    /// give them first and then the rest off the wire. A second `peek` with a
    /// larger `$max` reads further. **What it spends:** what it read, until
    /// the walk opens the next part or a consumer has given it.
    ///
    /// A `$max` over `[limits] memory` throws before a byte is read, as
    /// `readAll`'s does, so the largest `uint` cannot ask the request to hold
    /// more than it may.
    fn nvs_core_request_part_peek(ctx, args: [2]) {
        let asked = peek_max(ctx, args[1], PEEK)?;
        let start = part_prefix(ctx, args[0], asked, PEEK)?;
        Ok(Value::bytes(NvsStr::new(&start)))
    }
}

/// `Core\Request\BodyStream::peek`'s name, as its errors quote it.
const BODY_STREAM_PEEK: &str = r"Core\Request\BodyStream::peek";

nvs_runtime::nvs_helper! {
    /// `Core\Request\BodyStream::peek(uint $max): tainted bytes` — the body's
    /// first `min($max, size)` bytes, and nothing consumed.
    ///
    /// The bytes are held in the stream's held slot, so the walk's first
    /// `advance()` gives them. **What it spends:** what it read, until the
    /// walk gives it or the stream is freed. A `$max` over `[limits] memory`
    /// throws before a byte is read, as `Part::peek`'s does.
    fn nvs_core_request_body_stream_peek(ctx, args: [2]) {
        let asked = peek_max(ctx, args[1], BODY_STREAM_PEEK)?;
        let start = body_stream_prefix(ctx, args[0], asked, BODY_STREAM_PEEK)?;
        Ok(Value::bytes(NvsStr::new(&start)))
    }
}

/// A `peek`'s `$max`, checked against `[limits] memory` before a byte is
/// read, so the largest `uint` cannot ask the request to hold more than it may.
///
/// # Errors
///
/// `LogicError` for a `$max` over `[limits] memory`.
fn peek_max(ctx: &Ctx, max: Value, who: &'static str) -> Result<usize, Fault> {
    // unreachable from source: `max` is `CoreTy::Uint`, so `E0401` refuses
    // anything else at the call site.
    let asked = max.as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "{who} expected {:?} for its max, got tag {}",
            Tag::Uint,
            max.tag_byte()
        ))
    })?;
    let asked = usize::try_from(asked).unwrap_or(usize::MAX);
    let memory = ctx.memory_limit();
    if memory > 0 && asked > memory {
        // No case can reach this: a `.nvst` program answers no request.
        // Asserted by `part_peek_over_the_memory_ceiling_throws_before_reading`.
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{who}(): a `max` of {asked} bytes is larger than `[limits] memory` \
                 ({memory} bytes), which is all this request may hold. Use a smaller `max`"
            ),
        ));
    }
    Ok(asked)
}

/// The first `max` bytes of `part`, or the whole part where it is shorter,
/// held on the parse so every consumer still gives them first.
///
/// The one prefix read of a part: `peek`, and `Core\Mime::detect` through
/// [`crate::byte_source`].
///
/// # Errors
///
/// [`part_parse`]'s two refusals, a `LogicError` where a consumer has started
/// to read the part, and the `IOError` / `ParseError` split of the wire.
pub(crate) fn part_prefix(
    ctx: &mut Ctx,
    part: Value,
    max: usize,
    who: &'static str,
) -> Result<Vec<u8>, Fault> {
    part_hold(ctx, part, max, who, |held| first_of(held, max, who))?
}

/// The whole of `part`, held on the parse under `[limits] request_body` for
/// a member that reads it in any order, such as `Core\Image::info`, and given
/// to `read`. Every consumer still gives the whole part afterwards, so
/// `Image::info($part)` and then `$part->saveTo(…)` writes the whole file.
///
/// **What it spends:** the part, as a bare `readAll` does, until the walk
/// opens the next part or a consumer has given it. A second random read
/// reads what is held and pulls nothing.
///
/// # Errors
///
/// [`part_prefix`]'s, and `RuntimeError` for a part larger than
/// `[limits] request_body`.
pub(crate) fn part_whole<T>(
    ctx: &mut Ctx,
    part: Value,
    who: &'static str,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T, Fault> {
    let bound = request_body(ctx);
    part_hold(ctx, part, bound.saturating_add(1), who, |whole| {
        if whole.len() > bound {
            return Err(Fault::thrown(format!(
                "{who}(): this upload is larger than `[limits] request_body` ({bound} bytes), \
                 and reading it in any order needs all of it in memory. Save it with `saveTo()` \
                 and pass the `Core\\IO\\File`, or read it with `readAll(max: …)` first"
            )));
        }
        Ok(read(whole))
    })?
}

/// [`part_prefix`] and [`part_whole`]'s pull: the held bytes, given to `read`
/// after at least `want` of them were read or the part ended.
fn part_hold<T>(
    ctx: &mut Ctx,
    part: Value,
    want: usize,
    who: &'static str,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T, Fault> {
    let ordinal = part_ordinal(part, "peek")?;
    let Some((parse, mut body)) = part_parse(ctx, ordinal, who)? else {
        return Ok(read(&[]));
    };
    if parse.consumed() {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{who}(): this part is already being read by `content()`, `readAll()` or \
                 `saveTo()`, so its first bytes are gone. Call {who} before them"
            ),
        ));
    }
    match parse.hold(&mut body, want) {
        Ok(held) => Ok(read(held)),
        Err(why) => {
            // No case can reach this: a `.nvst` program answers no request.
            let failure = parse.failure();
            Err(walk_failed(ctx, failure, &format!("{who}()"), &why))
        }
    }
}

/// The next run of `part`'s bytes for a forward member such as
/// `Core\Csv::rows`, copied into `out`: what a prefix or random read held,
/// then the wire. `false` at the part's end.
///
/// # Errors
///
/// [`part_parse`]'s two refusals, and the `IOError` / `ParseError` split.
pub(crate) fn part_pull(
    ctx: &mut Ctx,
    part: Value,
    who: &'static str,
    out: &mut Vec<u8>,
) -> Result<bool, Fault> {
    out.clear();
    let ordinal = part_ordinal(part, "content")?;
    let Some((parse, mut body)) = part_parse(ctx, ordinal, who)? else {
        return Ok(false);
    };
    match parse.next_chunk(&mut body) {
        Ok(None) => Ok(false),
        Ok(Some(chunk)) => {
            out.extend_from_slice(chunk);
            Ok(true)
        }
        Err(why) => {
            // No case can reach this: a `.nvst` program answers no request.
            let failure = parse.failure();
            Err(walk_failed(ctx, failure, who, &why))
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{
        CLASS, CoreTy, FILES_NAME, MOUNT, MOUNT_NAME, PART_NAME, client_text, cookie_of,
        field_text, grouped_fields, host_named, joined_field, method_ordinal,
        nvs_core_request_body, nvs_core_request_body_stream, nvs_core_request_body_stream_advance,
        nvs_core_request_body_stream_current, nvs_core_request_body_stream_iterate,
        nvs_core_request_bytes, nvs_core_request_files, nvs_core_request_files_advance,
        nvs_core_request_files_current, nvs_core_request_files_iterate,
        nvs_core_request_form_field, nvs_core_request_form_fields, nvs_core_request_form_fields_as,
        nvs_core_request_is_head, nvs_core_request_json, nvs_core_request_json_as,
        nvs_core_request_method, nvs_core_request_mount, nvs_core_request_mount_captures,
        nvs_core_request_mount_name, nvs_core_request_mount_prefix, nvs_core_request_part_content,
        nvs_core_request_part_content_advance, nvs_core_request_part_content_current,
        nvs_core_request_part_content_iterate, nvs_core_request_part_content_type,
        nvs_core_request_part_filename, nvs_core_request_part_name, nvs_core_request_part_read_all,
        nvs_core_request_part_save_to, nvs_core_request_query_parameters_as,
        nvs_core_request_query_string, part_value, peer_text, scheme_text,
    };
    use crate::router::METHOD;
    use nvs_runtime::{
        CONSTRUCTOR, ClassDesc, ClassTable, CodecField, CodecTy, Ctx, Fault, Inbound, MethodRow,
        NvsFn, NvsObj, OK, OwnedValue, RequestBody, Scheme, ShapeCodec, ThrownClass, Value,
    };
    use std::net::IpAddr;

    /// The shipped `[limits] request_body`, which a context with no
    /// configuration reads.
    fn request_body() -> usize {
        usize::try_from(nvs_config::defaults::LIMITS_REQUEST_BODY).expect("8 MiB fits a usize")
    }

    /// A `[limits] request_body` far under the shipped one, for the cases
    /// that build a body at the cap: the boundary is the same at any size.
    const SMALL_REQUEST_BODY: usize = 64 * 1024;

    /// `ctx` with `[limits] request_body` set to [`SMALL_REQUEST_BODY`].
    fn with_small_request_body(mut ctx: Ctx) -> Ctx {
        ctx.set_config(crate::tests::granting("[limits]\nrequest_body = \"64K\"\n"));
        ctx
    }

    /// A [`RequestBody`] that hands back a fixed list of chunks and then ends —
    /// or, where `fails_at` names a pull, fails at that one instead, which is
    /// the connection dying under a body that had already started arriving.
    pub(crate) struct Chunks {
        chunks: Vec<Vec<u8>>,
        at: usize,
        fails_at: Option<usize>,
        /// The `Content-Length` the body declared, or `None` for a body sent
        /// in chunks.
        declared: Option<u64>,
    }

    impl Chunks {
        pub(crate) fn of(pieces: &[&[u8]]) -> Self {
            Self {
                chunks: pieces.iter().map(|piece| piece.to_vec()).collect(),
                at: 0,
                fails_at: None,
                declared: None,
            }
        }

        fn declaring(pieces: &[&[u8]], declared: usize) -> Self {
            Self {
                declared: Some(u64::try_from(declared).expect("a length fits a u64")),
                ..Self::of(pieces)
            }
        }

        fn failing_at(pieces: &[&[u8]], pull: usize) -> Self {
            Self {
                fails_at: Some(pull),
                ..Self::of(pieces)
            }
        }
    }

    impl RequestBody for Chunks {
        fn declared_len(&self) -> Option<u64> {
            self.declared
        }

        fn next_chunk(&mut self) -> Result<Option<&[u8]>, Box<str>> {
            if self.fails_at == Some(self.at) {
                return Err("the connection failed under it".into());
            }
            let at = self.at;
            if at >= self.chunks.len() {
                return Ok(None);
            }
            self.at = at + 1;
            Ok(Some(&self.chunks[at]))
        }
    }

    /// A context answering a request, carrying `body` where there is one.
    fn answering(body: Option<Chunks>) -> Ctx {
        let mut inbound = Inbound::new("POST", "/", "");
        if let Some(body) = body {
            inbound.set_body(Box::new(body));
        }
        let mut ctx = Ctx::buffered();
        ctx.set_inbound(inbound);
        ctx
    }

    /// A context answering a request that declared `content_type`, with `body`
    /// still on the wire under it.
    pub(crate) fn uploading(content_type: &str, body: Option<Chunks>) -> Ctx {
        let mut inbound = Inbound::new("POST", "/", "");
        inbound.push_header("content-type", content_type.as_bytes());
        if let Some(body) = body {
            inbound.set_body(Box::new(body));
        }
        let mut ctx = Ctx::buffered();
        ctx.set_inbound(inbound);
        ctx
    }

    /// What one file part declared about itself: its field name, the name it
    /// claimed and the type it declared, in the order [`PART`]'s rows read.
    type Declarations = (Vec<u8>, Vec<u8>, Vec<u8>);

    /// Drives the three names a `foreach` over `files()` drives, answering one
    /// row per **file** part: what its three readers said, in row order.
    ///
    /// Nothing here reads a part's bytes, so every part this walks is one the
    /// parse drained on the way to the next — which is exactly `rule:http-server/an-upload-is-received-only-through-files`'s
    /// "advancing past an unconsumed part drains it", asserted by the walk
    /// finishing rather than by a counter.
    ///
    /// The `Err` is the throw a member raised, as [`walked`]'s is.
    fn parts_of(ctx: &mut Ctx, files: Value) -> Result<Vec<Declarations>, i32> {
        /// One of the part's three readers, which **borrows** its receiver the
        /// way every registered `Core` member does.
        fn read(member: nvs_runtime::Helper, ctx: &mut Ctx, part: Value) -> Result<Vec<u8>, i32> {
            #[expect(unsafe_code, reason = "the reader transferred what it answered")]
            let answer = unsafe { OwnedValue::from_raw(nvs_runtime::call(member, ctx, &[part])?) };
            Ok(answer
                .get()
                .as_text()
                .expect("a part's readers answer `string`")
                .as_bytes()
                .to_vec())
        }
        #[expect(unsafe_code, reason = "the driver owns the reference it was handed")]
        let files = unsafe { OwnedValue::from_raw(files) };
        #[expect(unsafe_code, reason = "`iterate` transferred the cursor it answered")]
        let cursor = unsafe {
            OwnedValue::from_raw(
                crate::cursor::step(nvs_core_request_files_iterate, ctx, files.clone())
                    .expect("a walk is its own iterator, so naming it cannot fail"),
            )
        };
        let mut seen = Vec::new();
        let walk = loop {
            match crate::cursor::step(nvs_core_request_files_advance, ctx, cursor.clone()) {
                Err(why) => break Err(why),
                Ok(more) if more.as_bool() != Some(true) => break Ok(()),
                Ok(_) => {}
            }
            let part =
                match crate::cursor::step(nvs_core_request_files_current, ctx, cursor.clone()) {
                    Err(why) => break Err(why),
                    #[expect(unsafe_code, reason = "`current` transferred the part it answered")]
                    Ok(part) => unsafe { OwnedValue::from_raw(part) },
                };
            let row = (
                read(nvs_core_request_part_name::HELPER, ctx, part.get()),
                read(nvs_core_request_part_filename::HELPER, ctx, part.get()),
                read(nvs_core_request_part_content_type::HELPER, ctx, part.get()),
            );
            drop(part);
            match row {
                (Ok(name), Ok(filename), Ok(content_type)) => {
                    seen.push((name, filename, content_type));
                }
                (Err(why), ..) | (_, Err(why), _) | (.., Err(why)) => break Err(why),
            }
        };
        drop(cursor);
        drop(files);
        walk.map(|()| seen)
    }

    /// An `Inbound` carrying `lines` as its header field lines and nothing
    /// interesting on its request line.
    fn carrying(lines: &[(&str, &str)]) -> Inbound {
        let mut inbound = Inbound::new("GET", "/", "");
        for (name, value) in lines {
            inbound.push_header(name, value.as_bytes());
        }
        inbound
    }

    /// Every ordinal the parse answers is a case of the roster it claims to be
    /// reading, and `HEAD` is the one token that answers another verb's.
    ///
    /// Asserted against [`METHOD`] rather than against eight written numbers:
    /// what could go wrong is the two lists drifting, and a copy of the
    /// ordinals here would drift with them.
    #[test]
    fn every_parsed_verb_is_a_case_of_the_roster() {
        for verb in ["GET", "OPTIONS", "TRACE", "POST", "PUT", "PATCH", "DELETE"] {
            let ordinal = method_ordinal(verb).expect("a roster verb parses");
            let (name, _) = METHOD
                .cases
                .iter()
                .find(|(_, value)| *value == ordinal)
                .expect("the ordinal names a case");
            assert!(
                name.eq_ignore_ascii_case(verb),
                "`{verb}` parsed to `{name}`"
            );
        }
        assert_eq!(
            method_ordinal("HEAD"),
            method_ordinal("GET"),
            "`Core\\Request` reports `HEAD` as `Get`, so a `Get`-only route table matches one"
        );
    }

    /// The roster is closed, so a token outside it has no ordinal — including
    /// the lower-case spelling of one inside it, RFC 9110 § 9.1 making a method
    /// case-sensitive.
    #[test]
    fn a_verb_outside_the_roster_has_no_ordinal() {
        for verb in ["CONNECT", "get", "Post", "", "GET "] {
            assert_eq!(method_ordinal(verb), None, "`{verb}` parsed to a case");
        }
    }

    /// The two members that answer a `HEAD` request, asked **together** and
    /// over the whole roster: no request reports the `Head` case, and `isHead`
    /// is true for exactly the one whose request line carried that token.
    ///
    /// [`every_parsed_verb_is_a_case_of_the_roster`] owns the parse — that
    /// [`method_ordinal`] answers `Get`'s ordinal for `HEAD` — and this owns
    /// what a *program* sees, which is a different claim: the difference the
    /// parse throws away has to come back somewhere, and `isHead` is the only
    /// member that can carry it. So the question is put to both members per
    /// verb rather than to one, because what this exists to catch is
    /// **agreement**. An `isHead` written off `method()`'s answer would report
    /// `false` for every request and still look right on its own line, and a
    /// `method` that stopped folding `HEAD` would leave `isHead` telling the
    /// truth beside it; each half is plausible alone and the pair is useless.
    ///
    /// **`Head` stays a case of the enum**, and that is not in tension with
    /// this. `rule:routing/route-attribute`'s roster is what a `#[Route]` may be declared under
    /// and a route may name `Head` there; the rule is only that no request
    /// *reports* it. The arm is therefore reachable from a declaration and
    /// unreachable from this member, which is why the sweep asserts what
    /// `method()` answers and never that [`METHOD`] has one case fewer.
    // covers: Core\Request::method, Core\Request::isHead
    #[test]
    fn method_reports_get_for_a_head_request_and_is_head_carries_the_truth() {
        /// A context answering a request whose request line carried `verb` and
        /// which is uninteresting in every other way.
        fn asked(verb: &str) -> Ctx {
            let mut ctx = Ctx::buffered();
            ctx.set_inbound(Inbound::new(verb, "/", ""));
            ctx
        }

        let case_of = |wanted: &str| {
            METHOD
                .cases
                .iter()
                .find(|(name, _)| *name == wanted)
                .expect("the roster names the case")
                .1
        };
        let (get, head) = (case_of("Get"), case_of("Head"));

        for (name, ordinal) in METHOD.cases {
            let verb = name.to_ascii_uppercase();
            let is_head = verb == "HEAD";
            let mut ctx = asked(&verb);
            let reported = nvs_runtime::call(nvs_core_request_method::HELPER, &mut ctx, &[])
                .expect("a roster verb reaches a case")
                .as_int()
                .expect("an enum answers as its ordinal");
            let carried = nvs_runtime::call(nvs_core_request_is_head::HELPER, &mut ctx, &[])
                .expect("every request being answered can be asked")
                .as_bool()
                .expect("the member answers a bool");

            assert_eq!(
                reported,
                if is_head { get } else { *ordinal },
                "`{verb}` reported the case at {reported}, and every verb but `HEAD` reports \
                 its own"
            );
            assert_ne!(
                reported, head,
                "`{verb}` reported the `Head` case, which a request never does — the case \
                 exists for a `#[Route]` to be declared under and `method()` folds it into \
                 `Get` so that a `Get`-only table still matches one"
            );
            assert_eq!(
                carried, is_head,
                "`{verb}` answered `isHead()` as {carried}: the byte the parse discarded is \
                 this member's whole content, and it is what a handler skips building a body on"
            );
        }
    }

    /// `rule:routing/a-request-reads-its-mount`'s two facts as a program reads them: the prefix the door
    /// stripped and the glob captures of the row that stripped it, with the
    /// mark on the captures and not on the prefix.
    ///
    /// **A bound asserted on both sides.** The mounted case and the door that
    /// strips nothing are both here, because `""` and an empty array are the
    /// answer for the second one rather than an absence — which is the whole
    /// of why this member is not nullable where its sibling `route()` is, and
    /// a member that answered `null` there would look right on the first half
    /// alone.
    ///
    /// **The taint half is a declaration, not a value.** A qualifier lives on
    /// the registry row's signature and no [`Value`] carries one, so it is
    /// asserted where it is written. That is also the half `-p nvs-server`
    /// could never have made: its manifest names neither `nvs-stdlib` nor
    /// `nvs-types`, so the door writes two strings with nothing to write a
    /// qualifier with, and `nvs_server::mount::carry`'s own test asserts the
    /// carrying.
    // covers: Core\Request::mount, Core\Request\Mount::captures, Core\Request\Mount::prefix
    #[test]
    fn core_request_mount_answers_the_prefix_and_its_captures_as_tainted_strings() {
        /// A context answering a request that reached the mount at `prefix`,
        /// whose glob filled `captures`.
        fn served(prefix: &str, captures: &[&str]) -> Ctx {
            let mut ctx = Ctx::buffered();
            let mut inbound = Inbound::new("GET", "/orders", "");
            let filled: Vec<String> = captures.iter().map(|text| (*text).to_owned()).collect();
            inbound.set_mount(prefix, &filled, None);
            ctx.set_inbound(inbound);
            ctx
        }

        /// What the three members answer together, as Rust values.
        fn read(ctx: &mut Ctx) -> (String, Vec<String>) {
            let mount = nvs_runtime::call(nvs_core_request_mount::HELPER, ctx, &[])
                .expect("a request being answered reached some mount");
            let prefix = nvs_runtime::call(nvs_core_request_mount_prefix::HELPER, ctx, &[mount])
                .expect("the receiver is the class the member is declared on");
            let captured =
                nvs_runtime::call(nvs_core_request_mount_captures::HELPER, ctx, &[mount])
                    .expect("the receiver is the class the member is declared on");
            let held =
                crate::arr::borrowed(captured.array_ptr().expect("`captures()` answers an array"));
            let captures = (0..held.count())
                .map(|slot| {
                    held.get_index(i64::try_from(slot).expect("a capture count fits an i64"))
                        .expect("a list holds every index below its count")
                        .as_text()
                        .expect("a capture is text")
                        .to_owned()
                })
                .collect();
            let text = prefix
                .as_text()
                .expect("`prefix()` answers a string")
                .to_owned();
            [prefix, captured, mount].into_iter().for_each(dropped);
            (text, captures)
        }

        let (prefix, captures) = read(&mut served("/acme", &["acme"]));
        assert_eq!(
            prefix, "/acme",
            "the prefix is what `rule:http-server/a-request-resolves-in-five-steps` step 2 took off the path, verbatim"
        );
        assert_eq!(
            captures,
            vec!["acme".to_owned()],
            "`{{1}}` is `captures[0]`, which is the whole of how one \
             table serves many tenants"
        );

        let (bare, none) = read(&mut served("", &[]));
        assert_eq!(
            bare, "",
            "a door that strips nothing answers the empty prefix, not an absence"
        );
        assert!(
            none.is_empty(),
            "a mount whose prefix holds no glob captured nothing, and that is an \
             empty array rather than a `null` mount"
        );

        let row = CLASS
            .methods
            .iter()
            .find(|method| method.name == "mount")
            .expect("the member is registered");
        let CoreTy::Instance(answered) = &row.return_ty else {
            panic!("`mount()` answers an instance class, because a shape has no spelling here")
        };
        assert_eq!(
            *answered, MOUNT_NAME,
            "the row and the class agree on the name, or a program resolves neither"
        );

        let member = |name: &str| {
            MOUNT
                .instance
                .iter()
                .find(|method| method.name == name)
                .unwrap_or_else(|| panic!("`{name}` is declared on the class"))
                .return_ty
        };
        assert!(
            matches!(member("prefix"), CoreTy::Str),
            "the prefix is a row of the table the boot expanded, so it is the \
             operator's text and carries no mark"
        );
        let CoreTy::Array(element) = member("captures") else {
            panic!("`captures()` answers an array")
        };
        assert!(
            matches!(*element, CoreTy::TaintedStr),
            "the captures are `tainted string`, and the qualifier sits on \
             the value a program reaches because there is no `tainted array<T>`"
        );
    }

    /// `name()` returns the expanded `name` of the row the request came
    /// through and `null` for a row with none, and its declared type is a plain
    /// `?string`: the operator wrote it, so it carries no mark.
    // covers: Core\Request\Mount::name
    #[test]
    fn core_request_mount_name_answers_the_operators_name_or_null() {
        /// What `name()` returns for a request through a row named `name`,
        /// as `None` for `null`.
        fn named(name: Option<&str>) -> Option<String> {
            let mut ctx = Ctx::buffered();
            let mut inbound = Inbound::new("GET", "/orders", "");
            inbound.set_mount("/shop", &[], name);
            ctx.set_inbound(inbound);
            let mount = nvs_runtime::call(nvs_core_request_mount::HELPER, &mut ctx, &[])
                .expect("a request being answered reached some mount");
            let read = nvs_runtime::call(nvs_core_request_mount_name::HELPER, &mut ctx, &[mount])
                .expect("the receiver is the class the member is declared on");
            let seen = match read.tag() {
                Some(nvs_runtime::Tag::Null) => None,
                _ => Some(read.as_text().expect("a name is text").to_owned()),
            };
            [read, mount].into_iter().for_each(dropped);
            seen
        }

        assert_eq!(named(Some("shop_admin")).as_deref(), Some("shop_admin"));
        assert_eq!(
            named(None),
            None,
            "a row with no `name` reads `null`, not an empty string"
        );

        let row = MOUNT
            .instance
            .iter()
            .find(|method| method.name == "name")
            .expect("`name` is declared on the class");
        assert!(
            matches!(row.return_ty, CoreTy::Nullable(CoreTy::Str)),
            "the name is the operator's text, so it is a plain `?string`"
        );
    }

    /// A field name is case-insensitive both ways round — the spelling the peer
    /// wrote and the spelling the program asked for are independent, which is
    /// RFC 9110 § 5.1 and the one rule a caller would otherwise have to guess.
    // covers: Core\Request::header
    #[test]
    fn a_field_name_matches_without_regard_to_case() {
        let inbound = carrying(&[("Content-Type", "text/html")]);
        for asked in [
            "Content-Type",
            "content-type",
            "CONTENT-TYPE",
            "cOnTeNt-TyPe",
        ] {
            assert_eq!(
                joined_field(&inbound, asked.as_bytes()).as_deref(),
                Some(&b"text/html"[..]),
                "`{asked}` did not match the field the peer wrote"
            );
        }
        assert_eq!(
            joined_field(&carrying(&[("content-type", "text/html")]), b"Content-Type").as_deref(),
            Some(&b"text/html"[..]),
            "the peer's own spelling is not what the match is made against"
        );
    }

    /// A repeated field joins in arrival order and loses nothing, and the same
    /// request read through the other member keeps the lines apart — the two
    /// answers are the same set of values in two shapes, which is the whole
    /// reason both members exist.
    // covers: Core\Request::header, Core\Request::headers
    #[test]
    fn a_repeated_field_is_joined_in_order_and_kept_apart_beside_it() {
        let inbound = carrying(&[
            ("X-Forwarded-For", "203.0.113.1"),
            ("Accept", "text/html"),
            ("x-forwarded-for", "198.51.100.7"),
            ("X-FORWARDED-FOR", "192.0.2.9"),
        ]);
        assert_eq!(
            joined_field(&inbound, b"x-forwarded-for").as_deref(),
            Some(&b"203.0.113.1, 198.51.100.7, 192.0.2.9"[..]),
            "the three lines did not join in the order the peer sent them"
        );
        let grouped = grouped_fields(&inbound);
        assert_eq!(
            grouped,
            vec![
                (
                    "x-forwarded-for".to_owned(),
                    vec![&b"203.0.113.1"[..], b"198.51.100.7", b"192.0.2.9"],
                ),
                ("accept".to_owned(), vec![&b"text/html"[..]]),
            ],
            "three spellings of one name are one group, keyed lower-cased, in first-seen order"
        );
    }

    /// A field that did not arrive is absent, and a field that arrived empty is
    /// present and empty — the two facts this whole class refuses to collapse,
    /// asked one level down from `Core\Request`'s own "there is no request".
    // covers: Core\Request::header
    #[test]
    fn a_field_that_did_not_arrive_is_absent_rather_than_empty() {
        let inbound = carrying(&[("X-Trace", "")]);
        assert_eq!(
            joined_field(&inbound, b"x-trace").as_deref(),
            Some(&b""[..]),
            "a field sent empty is a field the peer sent"
        );
        assert_eq!(
            joined_field(&inbound, b"x-absent"),
            None,
            "a field the request never carried has no value at all"
        );
        assert_eq!(
            joined_field(&inbound, b""),
            None,
            "the empty name matches no field, rather than the first one"
        );
        assert!(
            grouped_fields(&carrying(&[])).is_empty(),
            "a request carrying no headers groups to nothing"
        );
    }

    /// A field value with an obs-text octet that is not UTF-8 has no `string`
    /// to be, so every header and cookie reader throws a `ParseError` for it,
    /// and a value that is UTF-8 beyond ASCII is answered verbatim. HTTP Garden
    /// found the first half against `nvs serve`: `Connection: ke\xf9p-alive`
    /// reached a `string` unchecked, which a debug build caught as a broken
    /// invariant and a release build would have read as `&str`.
    // covers: Core\Request::header, Core\Request::headers, Core\Request::cookie
    #[test]
    fn a_field_value_that_is_not_utf8_throws_and_one_that_is_is_verbatim() {
        let mut inbound = Inbound::new("GET", "/", "");
        inbound.push_header("Connection", b"ke\xf9p-alive");
        inbound.push_header("Cookie", b"id=\xff; name=caf\xc3\xa9");
        inbound.push_header("X-Name", "café".as_bytes());
        let header = joined_field(&inbound, b"connection").expect("the field arrived");
        let mut thrown = Vec::new();
        thrown.push(field_text(&header, "header", "this header"));
        let cookie = cookie_of(&inbound, b"id").expect("the cookie arrived");
        thrown.push(field_text(cookie, "cookie", "this cookie"));
        for (name, lines) in grouped_fields(&inbound) {
            if name == "connection" {
                thrown.push(field_text(lines[0], "headers", "a header"));
            }
        }
        assert_eq!(thrown.len(), 3, "each reader was asked once");
        for answer in thrown {
            match answer {
                Err(Fault::Thrown(ThrownClass::Parse, message)) => assert!(
                    message.contains("is not valid UTF-8"),
                    "the message does not name the defect: {message}"
                ),
                Err(other) => {
                    panic!("the reader failed as something other than a ParseError: {other:?}")
                }
                Ok(_) => panic!("a value that is not UTF-8 became a `string`"),
            }
        }
        let name = joined_field(&inbound, b"x-name").expect("the field arrived");
        let text = field_text(&name, "header", "this header").expect("UTF-8 is a string");
        assert_eq!(
            text.as_text().map(|t| t.as_bytes().to_vec()),
            Some("café".as_bytes().to_vec())
        );
        dropped(text);
        let cookie = cookie_of(&inbound, b"name").expect("the cookie arrived");
        let text = field_text(cookie, "cookie", "this cookie").expect("UTF-8 is a string");
        assert_eq!(
            text.as_text().map(|t| t.as_bytes().to_vec()),
            Some("café".as_bytes().to_vec())
        );
        dropped(text);
    }

    /// A multipart part's declarations are octets as well: a file name that is
    /// not UTF-8 throws a `ParseError` before any of the part is built, and a
    /// form field that is not UTF-8 throws the `RuntimeError` an urlencoded
    /// field throws for the same defect.
    // covers: Core\Request::files, Core\Request::formField
    #[test]
    fn a_part_declaration_or_form_field_that_is_not_utf8_throws() {
        let head = crate::multipart::PartHead {
            name: b"upload".to_vec(),
            filename: b"r\xe9sum\xe9.pdf".to_vec(),
            content_type: None,
        };
        match part_value(&head, 0) {
            Err(Fault::Thrown(ThrownClass::Parse, message)) => assert!(
                message.contains("the file name of a part is not valid UTF-8"),
                "the message does not name the defect: {message}"
            ),
            Err(other) => panic!("the part failed as something other than a ParseError: {other:?}"),
            Ok(_) => panic!("a file name that is not UTF-8 became a `string`"),
        }
        match peer_text(
            b"\xff",
            ThrownClass::Runtime,
            "formField",
            "the value of a form field",
        ) {
            Err(Fault::Thrown(ThrownClass::Runtime, _)) => {}
            other => {
                panic!("a form field that is not UTF-8 did not throw a RuntimeError: {other:?}")
            }
        }
    }

    /// A cookie name is matched byte for byte: nothing is substituted in either
    /// direction, so the four spellings PHP's mangling collapsed into one are
    /// four cookies here. This is CVE-2024-2756 asked as a test — the mangling
    /// is what let a name a browser would not give the `__Host-` meaning become
    /// one that had it.
    // covers: Core\Request::cookie
    #[test]
    fn a_cookie_name_is_matched_byte_for_byte() {
        let inbound = carrying(&[("Cookie", "a.b=dotted; a_b=scored; a b=spaced; ab=bare")]);
        for (name, value) in [
            ("a.b", "dotted"),
            ("a_b", "scored"),
            ("a b", "spaced"),
            ("ab", "bare"),
        ] {
            assert_eq!(
                cookie_of(&inbound, name.as_bytes()),
                Some(value.as_bytes()),
                "`{name}` did not read the cookie of exactly that name"
            );
        }
        assert_eq!(
            cookie_of(&inbound, b"A.B"),
            None,
            "the match is case-sensitive, a cookie name being bytes"
        );
    }

    /// A `Cookie` line of the smallest pairs a client can send takes no memory
    /// past its own bytes that matters: a read makes no table of so many pairs.
    #[test]
    fn a_line_of_many_empty_cookies_stays_in_the_memory_limit() {
        let line = "=;".repeat(if cfg!(miri) { 200 } else { 200_000 }) + "last=here";
        let past = crate::tests::limit::most_past_the_limit_in(|_| {
            let inbound = carrying(&[("cookie", &line)]);
            assert_eq!(cookie_of(&inbound, b"last"), Some(&b"here"[..]));
            assert_eq!(cookie_of(&inbound, b"missing"), None);
        });
        assert!(past < 64 << 10, "{past} bytes past the memory limit");
    }

    /// The parse follows the field's own grammar and stops there: pairs are
    /// separated by `;`, the delimiter's padding is not part of a name, a value
    /// is every byte after the first `=` and is decoded by nothing, and a pair
    /// with no `=` in it is skipped rather than read as an empty value.
    #[test]
    fn a_cookie_value_is_every_byte_after_the_first_equals() {
        let inbound = carrying(&[(
            "cookie",
            "session=a=b=c; empty=; flag; padded=  spaced out  ; encoded=%2F%2F",
        )]);
        assert_eq!(
            cookie_of(&inbound, b"session"),
            Some(&b"a=b=c"[..]),
            "only the first `=` separates a name from a value"
        );
        assert_eq!(
            cookie_of(&inbound, b"empty"),
            Some(&b""[..]),
            "a cookie sent empty is a cookie the request carried"
        );
        assert_eq!(
            cookie_of(&inbound, b"flag"),
            None,
            "a pair with no `=` is not a cookie, per RFC 6265 § 5.4"
        );
        assert_eq!(
            cookie_of(&inbound, b"padded"),
            Some(&b"  spaced out  "[..]),
            "the padding trimmed belongs to the delimiter, never to a value"
        );
        assert_eq!(
            cookie_of(&inbound, b"encoded"),
            Some(&b"%2F%2F"[..]),
            "a value is handed back undecoded, as `addCookie` wrote it"
        );
        assert_eq!(
            cookie_of(&inbound, b"absent"),
            None,
            "a cookie the request never carried has no value at all"
        );
    }

    /// A carrier holding the peer facts a walk settled on, stated the way
    /// `nvs_runtime::InboundSpec` states them for a request nobody sent.
    fn from_peer(client: Option<IpAddr>, scheme: Scheme, lines: &[(&str, &str)]) -> Inbound {
        let mut inbound = carrying(lines);
        inbound.set_peer(client, scheme);
        inbound
    }

    /// The address is the carrier's, in one spelling per address, and `None`
    /// stays `None`: a peer that had no address to report is a fact this
    /// module reports rather than one it fills in.
    // covers: Core\Request::clientIp
    #[test]
    fn client_ip_answers_the_peer_the_carrier_holds() {
        let v4 = from_peer(Some(IpAddr::from([203, 0, 113, 7])), Scheme::Http, &[]);
        assert_eq!(client_text(&v4).as_deref(), Some("203.0.113.7"));
        let v6 = from_peer(
            Some("2001:0db8:0000::1".parse().expect("a v6 address")),
            Scheme::Http,
            &[],
        );
        assert_eq!(
            client_text(&v6).as_deref(),
            Some("2001:db8::1"),
            "an address is written back in its own canonical form, so two \
             spellings of one do not read as two peers"
        );
        assert_eq!(
            client_text(&from_peer(None, Scheme::Http, &[])),
            None,
            "`\"\"` here would be the repair `rule:errors/ambiguous-input-refused` forbids"
        );
    }

    /// The scheme is what the door concluded, never what a line asserted: a
    /// member re-reading `X-Forwarded-Proto` would answer `https` for the last
    /// carrier below, which is the bug
    /// `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`
    /// exists to close.
    // covers: Core\Request::scheme
    #[test]
    fn scheme_answers_what_the_carrier_was_told_the_request_arrived_over() {
        assert_eq!(scheme_text(&from_peer(None, Scheme::Https, &[])), "https");
        assert_eq!(
            scheme_text(&from_peer(None, Scheme::Http, &[])),
            "http",
            "not nullable: every request arrived over a scheme"
        );
        assert_eq!(
            scheme_text(&from_peer(
                None,
                Scheme::Http,
                &[("X-Forwarded-Proto", "https")]
            )),
            "http"
        );
    }

    /// The path is the remainder the door left after it took the mount's
    /// prefix off, read back byte for byte. Percent-encoding is not decoded
    /// here, so `%2F` stays three bytes and never becomes a separator.
    // covers: Core\Request::path
    #[test]
    fn path_answers_the_remainder_the_carrier_holds_as_it_arrived() {
        fn path_of(target: &str, prefix: &str) -> String {
            let mut ctx = Ctx::buffered();
            let mut inbound = Inbound::new("GET", target, "");
            inbound.set_mount(prefix, &[], None);
            ctx.set_inbound(inbound);
            let path =
                nvs_runtime::call(crate::request::nvs_core_request_path::HELPER, &mut ctx, &[])
                    .expect("a request is being answered");
            let text = path
                .as_text()
                .expect("`path()` answers a string")
                .to_owned();
            dropped(path);
            text
        }

        assert_eq!(
            path_of("/orders", "/acme"),
            "/orders",
            "the prefix is `mount()`'s to report, never the path's"
        );
        assert_eq!(path_of("/", ""), "/");
        assert_eq!(path_of("/files/a%2Fb", ""), "/files/a%2Fb");
        assert!(
            nvs_runtime::call(
                crate::request::nvs_core_request_path::HELPER,
                &mut Ctx::buffered(),
                &[]
            )
            .is_err(),
            "a program answering no request has no path to read"
        );
    }

    /// `queryParameters` reads the one level of values a bracketed name built, keys
    /// and order as written: an unbracketed value is a list of one, an absent
    /// name is empty, and a second level of brackets is a `ParseError`.
    // covers: Core\Request::queryParameters
    #[test]
    fn query_array_answers_the_values_a_bracketed_name_built() {
        fn values_of(query: &str, name: &str) -> String {
            let mut ctx = Ctx::buffered();
            ctx.set_inbound(Inbound::new("GET", "/", query));
            let name = OwnedValue::text(name);
            let answer = nvs_runtime::call(
                crate::request::nvs_core_request_query_parameters::HELPER,
                &mut ctx,
                &[name.get()],
            );
            let seen = match answer {
                Err(_) => "refused".to_owned(),
                Ok(value) => {
                    #[expect(
                        unsafe_code,
                        reason = "the caller owns the one reference `queryParameters` handed back"
                    )]
                    let owned = unsafe { OwnedValue::from_raw(value) };
                    let value = owned.get();
                    let list = value
                        .as_array()
                        .expect("`queryParameters` answers an array");
                    let mut seen = Vec::new();
                    let mut slot = 0;
                    while let Some(at) = list.next_slot(slot) {
                        let key = list.key_at(at).expect("a live slot has a key");
                        let text = list.value_at(at).expect("a live slot has a value");
                        seen.push(format!(
                            "{}={}",
                            String::from_utf8_lossy(key.as_bytes()),
                            text.as_text().expect("every value is text")
                        ));
                        slot = at + 1;
                    }
                    drop(owned);
                    seen.join(",")
                }
            };
            drop(name);
            seen
        }

        assert_eq!(values_of("tag[]=a&tag[]=b", "tag"), "0=a,1=b");
        assert_eq!(
            values_of("filter[color]=red&filter[size]=M", "filter"),
            "color=red,size=M"
        );
        assert_eq!(
            values_of("tag=a", "tag"),
            "0=a",
            "one value is a list of one"
        );
        assert_eq!(values_of("page=2", "tag"), "", "an absent name is empty");
        assert_eq!(values_of("tag[a][b]=c", "tag"), "refused");
    }

    /// `queryString` returns the raw query exactly as it arrived: escapes not
    /// decoded, `+` kept, a name sent twice kept twice, and `""` for none.
    // covers: Core\Request::queryString
    #[test]
    fn query_string_answers_the_raw_text_after_the_question_mark() {
        fn raw(query: &str) -> String {
            let mut ctx = Ctx::buffered();
            ctx.set_inbound(Inbound::new("GET", "/", query));
            let value = nvs_runtime::call(nvs_core_request_query_string::HELPER, &mut ctx, &[])
                .expect("a request is being answered");
            let seen = value
                .as_text()
                .expect("`queryString()` returns a string")
                .to_owned();
            dropped(value);
            seen
        }

        assert_eq!(raw("q=red+shoes%21"), "q=red+shoes%21");
        assert_eq!(raw("tag=a&tag=b"), "tag=a&tag=b");
        assert_eq!(raw(""), "");

        let mut idle = Ctx::buffered();
        assert!(
            nvs_runtime::call(nvs_core_request_query_string::HELPER, &mut idle, &[]).is_err(),
            "with no request there is no query, and that throws"
        );

        let row = CLASS
            .methods
            .iter()
            .find(|method| method.name == "queryString")
            .expect("the member is registered");
        assert!(
            matches!(row.return_ty, CoreTy::TaintedStr),
            "the query came off the wire, so it is `tainted string`"
        );
    }

    /// `queryParameter` reads one unbracketed parameter as text, so a name the query
    /// string does not carry and a bracketed name both answer `null`, and an
    /// escape no `string` can hold is refused.
    // covers: Core\Request::queryParameter
    #[test]
    fn query_answers_one_parameter_under_the_bracket_convention() {
        fn query_of(query: &str, name: &str) -> String {
            let mut ctx = Ctx::buffered();
            ctx.set_inbound(Inbound::new("GET", "/", query));
            let name = OwnedValue::text(name);
            let answer = nvs_runtime::call(
                crate::request::nvs_core_request_query_parameter::HELPER,
                &mut ctx,
                &[name.get()],
            );
            let seen = match answer {
                Err(_) => "refused".to_owned(),
                Ok(value) => {
                    #[expect(
                        unsafe_code,
                        reason = "the caller owns the one reference `queryParameter` handed back"
                    )]
                    let owned = unsafe { OwnedValue::from_raw(value) };
                    let value = owned.get();
                    let seen = match value.tag() {
                        Some(nvs_runtime::Tag::Null) => "null".to_owned(),
                        Some(nvs_runtime::Tag::Array) => "array".to_owned(),
                        _ => value
                            .as_text()
                            .expect("a parameter is text, an array or `null`")
                            .to_owned(),
                    };
                    drop(owned);
                    seen
                }
            };
            drop(name);
            seen
        }

        assert_eq!(query_of("page=2&q=shoes", "page"), "2");
        assert_eq!(query_of("q=red+shoes%21", "q"), "red shoes!");
        assert_eq!(
            query_of("page=2", "Page"),
            "null",
            "a name is matched exactly"
        );
        assert_eq!(query_of("page=2", "sort"), "null");
        assert_eq!(
            query_of("filter[color]=red", "filter"),
            "null",
            "a bracketed name is `queryParameters`'s to read"
        );
        assert_eq!(query_of("tag[]=a&tag[]=b", "tag"), "null");
        assert_eq!(
            query_of("filter[color]=red", "filter[color]"),
            "null",
            "a nested value is reached through its parent, never by its bracketed name"
        );
        assert_eq!(query_of("q=%FF", "q"), "refused");

        let name = OwnedValue::text("page");
        let unanswered = nvs_runtime::call(
            crate::request::nvs_core_request_query_parameter::HELPER,
            &mut Ctx::buffered(),
            &[name.get()],
        );
        drop(name);
        assert!(
            unanswered.is_err(),
            "a program answering no request has no query string to read"
        );
    }

    /// The authority folded by the three equivalences the specifications
    /// define, and nothing else: no forwarded host is read, and a request that
    /// named none says so.
    // covers: Core\Request::host
    #[test]
    fn host_answers_the_authority_the_request_named() {
        assert_eq!(
            host_named(&carrying(&[("Host", "Example.Test.:8443")])).as_deref(),
            Some(&b"example.test"[..]),
            "case, the port and one trailing dot are the three the server \
             compares a host mount by"
        );
        assert_eq!(
            host_named(&carrying(&[("Host", "[2001:db8::1]:443")])).as_deref(),
            Some(&b"[2001:db8::1]"[..]),
            "a v6 authority is the one that carries `:` inside it, and the \
             brackets are what say where the port begins"
        );
        assert_eq!(
            host_named(&carrying(&[])),
            None,
            "a request that named no authority named none"
        );
        assert_eq!(
            host_named(&carrying(&[("Host", "   ")])),
            None,
            "a `Host` line with nothing in it names none either"
        );
        assert_eq!(
            host_named(&carrying(&[("X-Forwarded-Host", "attacker.test")])),
            None,
            "no forwarded host header is read: an origin derived from one is \
             host-header injection"
        );
    }

    /// Every one of the three answers a `tainted` string, the qualifier riding
    /// on the value a program reaches rather than on the `?` around it
    /// (`rule:security/tainted-sources`). A client address a proxy asserted is
    /// peer input; that it passed a trust check makes it believable, never
    /// laundered.
    #[test]
    fn all_three_peer_members_are_tainted() {
        for name in ["clientIp", "scheme", "host"] {
            let row = CLASS
                .methods
                .iter()
                .find(|method| method.name == name)
                .expect("the member is registered");
            let carried = match &row.return_ty {
                CoreTy::Nullable(inner) => *inner,
                other => other,
            };
            assert!(
                matches!(carried, CoreTy::TaintedStr),
                "`Core\\Request::{name}` answers what a peer said, so its \
                 string is `tainted`"
            );
        }
    }

    /// A repeated name reads as the first line — the user agent's own order,
    /// most specific first — unless it carries `__Host-`, which a conforming
    /// browser holds at most one of per host, so two of them are not a browser's
    /// and neither is visible. `rule:errors/cookie-name-bytes`, and the read end of the refusal
    /// `Core\Response::addCookie` makes on write.
    #[test]
    fn a_repeated_host_prefixed_cookie_is_not_visible_and_an_ordinary_one_is_the_first() {
        let ordinary = carrying(&[
            ("Cookie", "seen=first; seen=second"),
            ("Cookie", "seen=third"),
        ]);
        assert_eq!(
            cookie_of(&ordinary, b"seen"),
            Some(&b"first"[..]),
            "the first line the peer sent is the most specific one"
        );
        let mut shadowed = carrying(&[("Cookie", "__Host-id=real; __Host-id=planted")]);
        shadowed.set_peer(None, Scheme::Https);
        assert_eq!(
            cookie_of(&shadowed, b"__Host-id"),
            None,
            "two `__Host-` cookies of one name did not come from a browser"
        );
        let mut single = carrying(&[("Cookie", "__Host-id=real; __Secure-t=a; __Secure-t=b")]);
        single.set_peer(None, Scheme::Https);
        assert_eq!(
            cookie_of(&single, b"__Host-id"),
            Some(&b"real"[..]),
            "one `__Host-` cookie is an ordinary one to read"
        );
        assert_eq!(
            cookie_of(&single, b"__Secure-t"),
            Some(&b"a"[..]),
            "`__Secure-` says nothing about `Path`, so two of them are legitimate"
        );
    }

    /// Both prefixes require `Secure`, so a browser sends either one only over a
    /// secure connection, and a request whose scheme is `http` shows neither.
    /// An ordinary name is read on both. `rule:errors/cookie-name-bytes`.
    #[test]
    fn a_prefixed_cookie_is_visible_only_on_a_secure_request() {
        let line = [("Cookie", "__Host-id=h; __Secure-t=s; plain=p")];
        let plain = carrying(&line);
        let mut secure = carrying(&line);
        secure.set_peer(None, Scheme::Https);
        for name in [&b"__Host-id"[..], b"__Secure-t"] {
            assert_eq!(
                cookie_of(&plain, name),
                None,
                "a prefixed cookie over `http`"
            );
        }
        assert_eq!(cookie_of(&secure, b"__Host-id"), Some(&b"h"[..]));
        assert_eq!(cookie_of(&secure, b"__Secure-t"), Some(&b"s"[..]));
        assert_eq!(cookie_of(&plain, b"plain"), Some(&b"p"[..]));
        assert_eq!(cookie_of(&secure, b"plain"), Some(&b"p"[..]));
    }

    /// A body that arrived in pieces is one value, and where the pieces fell is
    /// the wire's business: the split below lands inside a multi-byte character,
    /// so a member that decoded, trimmed or measured per chunk would answer
    /// something the peer never sent. Beside it, the module doc's second fact —
    /// a request that carried no body answers empty rather than throwing, which
    /// is what makes the *first* fact worth a refusal.
    // covers: Core\Request::body
    #[test]
    fn a_body_is_every_chunk_joined_and_a_chunk_boundary_means_nothing() {
        let whole = "héllo — a body split mid-character";
        let bytes = whole.as_bytes();
        let cut = whole.find('—').expect("the dash is in the subject") + 1;
        let mut arriving = answering(Some(Chunks::of(&[&bytes[..cut], &bytes[cut..]])));
        #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
        let answer = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(nvs_core_request_body::HELPER, &mut arriving, &[])
                    .expect("a body that arrives whole is read whole"),
            )
        };
        assert_eq!(
            answer.get().as_text(),
            Some(whole),
            "a chunk boundary is the wire's and means nothing to a reader"
        );

        let mut bodiless = answering(None);
        #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
        let nothing = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(nvs_core_request_body::HELPER, &mut bodiless, &[])
                    .expect("a request that carried no body is still a request"),
            )
        };
        assert_eq!(
            nothing.get().as_text(),
            Some(""),
            "\"the request sent nothing\" is an answer, and only \"no request\" is a throw"
        );

        drop(answer);
        drop(nothing);
    }

    /// `rule:http-server/request-body-and-upload-total-are-two-caps`'s cap, named on both sides: a body of exactly
    /// `[limits] request_body` is read, and the same body plus one byte is
    /// refused. A member that stopped one byte early — or one late — prints
    /// plausibly against either half on its own.
    ///
    /// The throw's own message is not read here. Doing so needs an exception
    /// class table installed on the context first, which the playbook's
    /// `Ctx::pending_slot` bullet owns; what this asserts is the boundary, and
    /// the boundary is where the member can be wrong.
    ///
    /// The cap is configured to [`SMALL_REQUEST_BODY`], so the body at it is
    /// small. The shipped cap is read by
    /// `a_declared_length_past_the_cap_is_refused_before_a_byte_is_read`.
    // covers: Core\Request::body
    #[test]
    fn the_request_body_cap_is_the_last_body_read_and_the_first_one_refused() {
        let full = vec![b'x'; SMALL_REQUEST_BODY];
        let mut at_the_bound = with_small_request_body(answering(Some(Chunks::of(&[&full[..]]))));
        #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
        let answer = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(nvs_core_request_body::HELPER, &mut at_the_bound, &[])
                    .expect("a body of exactly the cap has not crossed it"),
            )
        };
        assert_eq!(
            answer.get().as_text().map(str::len),
            Some(SMALL_REQUEST_BODY),
            "the last body inside the bound is read whole"
        );
        drop(answer);

        let mut over_it =
            with_small_request_body(answering(Some(Chunks::of(&[&full[..], &b"x"[..]]))));
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut over_it, &[]).is_err(),
            "one byte past `[limits] request_body` is still past it"
        );
    }

    /// A body that declared a length past `[limits] request_body` is refused
    /// before a byte is read and before its buffer is allocated. The body here
    /// sends one byte, which a read would have accepted.
    // covers: Core\Request::body
    #[test]
    fn a_declared_length_past_the_cap_is_refused_before_a_byte_is_read() {
        let mut over_it = answering(Some(Chunks::declaring(&[&b"x"[..]], request_body() + 1)));
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut over_it, &[]).is_err(),
            "a declared length past the cap is refused"
        );

        let mut at_the_bound = answering(Some(Chunks::declaring(&[&b"x"[..]], request_body())));
        #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
        let answer = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(nvs_core_request_body::HELPER, &mut at_the_bound, &[])
                    .expect("a declared length of exactly the cap is read"),
            )
        };
        assert_eq!(answer.get().as_text(), Some("x"));
        drop(answer);
    }

    /// `Core\Request::json` from 64 KiB to near 8 MiB holds the body once. The
    /// buffer's last growth is the declared length, so a read peaks under twice
    /// the body, and the request's peak is that or the body plus what the parse
    /// builds, which a parse of the same text alone measures. Each body is just
    /// past a power of two, where a buffer grown by doubling alone would hold
    /// nearly twice the body to the end. A body that declares 8 MiB and sends
    /// 1 KiB costs at most twice what it sent. The test's name is the
    /// `size-bounds` check's, and the module path keeps `json::` in it.
    mod json {
        use super::*;

        #[test]
        #[cfg_attr(
            miri,
            ignore = "an 8 MiB body, which Miri is too slow to walk in the time limit"
        )]
        fn a_decoded_body_of_any_size_is_held_once() {
            for size in [64 << 10, (4 << 20) + (64 << 10), (8 << 20) - (64 << 10)] {
                let text = crate::json::tests::wide_document(size);
                let alone = Ctx::buffered();
                #[expect(unsafe_code, reason = "this frame holds the only reference")]
                let value = unsafe {
                    OwnedValue::from_raw(
                        crate::json::read(&text, crate::json::DEFAULT_MAX_DEPTH_U32)
                            .expect("a ladder document decodes"),
                    )
                };
                let parse = alone.memory_peak();
                drop(alone);
                drop(value);

                let pieces: Vec<&[u8]> = text.as_bytes().chunks(16 << 10).collect();
                let mut ctx = answering(Some(Chunks::declaring(&pieces, text.len())));
                let body = super::super::held_octets(&mut ctx, "json")
                    .expect("the body arrives whole")
                    .len();
                let read = ctx.memory_peak();
                #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
                let answer = unsafe {
                    OwnedValue::from_raw(
                        read_json(&mut ctx).expect("the body is one JSON document"),
                    )
                };
                let peak = ctx.memory_peak();
                drop(answer);
                drop(ctx);
                assert_eq!(body, text.len(), "{size}: the whole body is held");
                let twice = 2 * body + 4096;
                assert!(
                    read < twice,
                    "{size}: reading a body of {body} bytes peaked at {read}, past {twice}"
                );
                let bound = read.max(body + parse) + 4096;
                assert!(
                    peak <= bound,
                    "{size}: the request peaked at {peak} bytes for a body of {body} and a \
                     parse of {parse}, past {bound}"
                );
            }

            // A peer declares 8 MiB and sends 1 KiB. The read costs what
            // arrived, not what the peer declared.
            let sent = [0_u8; 1024];
            let mut liar = answering(Some(Chunks::declaring(&[&sent[..]], 8 << 20)));
            let _ = super::super::held_octets(&mut liar, "json");
            let cost = liar.memory_peak();
            assert!(
                cost <= 2 * sent.len() + 4096,
                "a body declaring 8 MiB and sending 1 KiB peaked at {cost} bytes"
            );
        }
    }

    /// A body that stops short is a throw and not a shorter body. `next_chunk`'s
    /// `Err` ends the stream, so what had arrived before it is a prefix of what
    /// the peer meant to send — and answering a prefix is exactly the
    /// silent-wrong-answer this module's refusals exist to close.
    // covers: Core\Request::body
    #[test]
    fn a_body_that_fails_mid_stream_throws_rather_than_answering_its_prefix() {
        let mut cut_off = answering(Some(Chunks::failing_at(&[&b"the first half"[..]], 1)));
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut cut_off, &[]).is_err(),
            "a connection that failed under a body did not deliver one"
        );
    }

    /// A body read that failed fails the same way on every later read. The
    /// failed read stopped part-way, so a second read that went on from there
    /// would return the rest of the body as though it were all of it.
    // covers: Core\Request::body
    #[test]
    fn a_body_read_that_failed_fails_again_and_never_returns_the_rest() {
        // One byte past `SMALL_REQUEST_BODY` is a read that fails.
        let full = vec![b'x'; SMALL_REQUEST_BODY];
        let mut over_it = with_small_request_body(answering(Some(Chunks::of(&[
            &full[..],
            &b"x"[..],
            &b"rest"[..],
        ]))));
        let first = nvs_runtime::call(nvs_core_request_body::HELPER, &mut over_it, &[])
            .expect_err("one byte past `[limits] request_body` is past it");
        let again = nvs_runtime::call(nvs_core_request_body::HELPER, &mut over_it, &[])
            .expect_err("the second read throws the first read's error");
        assert_eq!(first, again);

        let mut cut_off = answering(Some(Chunks::failing_at(&[&b"the first half"[..]], 1)));
        let first = nvs_runtime::call(nvs_core_request_body::HELPER, &mut cut_off, &[])
            .expect_err("a connection that failed under a body did not deliver one");
        let again = nvs_runtime::call(nvs_core_request_body::HELPER, &mut cut_off, &[])
            .expect_err("the second read throws the first read's error");
        assert_eq!(first, again);
    }

    /// A multipart form whose body failed throws again from the next `formField()`.
    /// A program that caught the first throw never reads the fields that
    /// arrived before the failure.
    // covers: Core\Request::formField
    #[test]
    fn a_second_post_after_a_caught_throw_throws_again() {
        let mut cut_off = uploading(
            "multipart/form-data; boundary=X",
            Some(Chunks::failing_at(MIXED, 1)),
        );
        let first = posted(&mut cut_off, "title").expect_err("the body did not arrive whole");
        let again = posted(&mut cut_off, "title").expect_err("the second `formField()` throws too");
        assert_eq!(first, again);
    }

    /// `bytes` answers the body `body` cannot: octets that are not UTF-8, split
    /// by the wire in the middle of what a decoder would take for one sequence,
    /// come back whole and in order. A second reading over the same hold answers
    /// the same octets, and `body` over that hold still refuses them — the
    /// `string` promise is `body`'s, and `bytes` makes none.
    // covers: Core\Request::bytes
    #[test]
    fn bytes_answers_a_body_that_is_not_utf8_whole_and_body_still_refuses_it() {
        let raw: &[u8] = &[0x89, b'P', b'N', b'G', 0x00, 0xc3, 0xff, 0xfe];
        let mut arriving = answering(Some(Chunks::of(&[&raw[..6], &raw[6..]])));
        #[expect(
            unsafe_code,
            reason = "each call transferred the reference it answered"
        )]
        let (first, again) = unsafe {
            (
                OwnedValue::from_raw(
                    nvs_runtime::call(nvs_core_request_bytes::HELPER, &mut arriving, &[])
                        .expect("a body that is not text is still a body to read as bytes"),
                ),
                OwnedValue::from_raw(
                    nvs_runtime::call(nvs_core_request_bytes::HELPER, &mut arriving, &[])
                        .expect("a buffering reader may follow another one"),
                ),
            )
        };
        assert_eq!(
            first.get().as_bytes(),
            Some(raw),
            "every octet, in the order it arrived"
        );
        assert_eq!(
            again.get().as_bytes(),
            Some(raw),
            "the hold answers the same octets twice"
        );
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut arriving, &[]).is_err(),
            "a body that is not UTF-8 has no `string` to be"
        );

        let mut bodiless = answering(None);
        #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
        let nothing = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(nvs_core_request_bytes::HELPER, &mut bodiless, &[])
                    .expect("a request that carried no body is still a request"),
            )
        };
        assert_eq!(
            nothing.get().as_bytes(),
            Some(&b""[..]),
            "no body reads as empty bytes"
        );

        drop(first);
        drop(again);
        drop(nothing);
    }

    /// Walks a stream exactly as `foreach` walks one — `iterate()` once, then an
    /// `advance()`/`current()` pair per element, each call retained because the
    /// callee consumes its receiver — and hands back what `current()` answered.
    ///
    /// The `Err` is the throw a member raised, so a caller can assert on the
    /// walk failing rather than only on it ending.
    fn walked(ctx: &mut Ctx, stream: Value) -> Result<Vec<Vec<u8>>, i32> {
        #[expect(unsafe_code, reason = "the driver owns the reference it was handed")]
        let stream = unsafe { OwnedValue::from_raw(stream) };
        #[expect(unsafe_code, reason = "`iterate` transferred the cursor it answered")]
        let cursor = unsafe {
            OwnedValue::from_raw(
                crate::cursor::step(nvs_core_request_body_stream_iterate, ctx, stream.clone())
                    .expect("a stream is its own iterator, so naming the walk cannot fail"),
            )
        };
        let mut seen = Vec::new();
        let walk = loop {
            match crate::cursor::step(nvs_core_request_body_stream_advance, ctx, cursor.clone()) {
                Err(why) => break Err(why),
                Ok(more) if more.as_bool() != Some(true) => break Ok(()),
                Ok(_) => {}
            }
            match crate::cursor::step(nvs_core_request_body_stream_current, ctx, cursor.clone()) {
                Err(why) => break Err(why),
                Ok(chunk) => {
                    #[expect(
                        unsafe_code,
                        reason = "`current` transferred the reference it answered"
                    )]
                    let chunk = unsafe { OwnedValue::from_raw(chunk) };
                    seen.push(chunk.get().as_bytes().expect("a chunk is `bytes`").to_vec());
                    drop(chunk);
                }
            }
        };
        drop(cursor);
        drop(stream);
        walk.map(|()| seen)
    }

    /// A stream yields the chunks the wire delivered, in order and unjoined —
    /// the whole difference from `body`, which is handed the same two pieces and
    /// answers one value. Beside it, the walk that yields nothing: a request
    /// that carried no body is still a request, and an empty walk is what says
    /// so.
    ///
    /// The receiver is driven by hand rather than by a `.nvst` `foreach`,
    /// because a case is a program with no request in front of it — the
    /// `ASSERTED_OFF_THE_CORPUS` reading `conformance_coverage.rs` owns.
    // covers: Core\Request::bodyStream
    #[test]
    fn a_body_stream_yields_the_chunks_the_wire_delivered() {
        let pieces: &[&[u8]] = &[b"h\xc3\xa9llo \xe2\x80", b"\x94 and the rest"];
        let mut arriving = answering(Some(Chunks::of(pieces)));
        let stream = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut arriving, &[])
            .expect("a request that arrived can be streamed");
        assert_eq!(
            walked(&mut arriving, stream).expect("a body that arrives whole walks whole"),
            vec![pieces[0].to_vec(), pieces[1].to_vec()],
            "a chunk is yielded as it came off the wire, boundary and all"
        );

        let mut bodiless = answering(None);
        let empty = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut bodiless, &[])
            .expect("a request that carried no body is still a request");
        assert!(
            walked(&mut bodiless, empty)
                .expect("no body is no chunks")
                .is_empty(),
            "\"the request sent nothing\" is an empty walk, and only \"no request\" is a throw"
        );
    }

    /// The three members that reach the body itself — `body`, `bodyStream` and
    /// `files` — asked in both directions and on a request with no body at
    /// all: the one that named the first reading is the one that has the body,
    /// and the others are refused rather than answered empty. Both directions
    /// matter, because a record kept by one member would pass the direction it
    /// was written for and fail the other.
    ///
    /// The bodiless request is the case that says what the rule is *about*: no
    /// bytes were consumed either way, so a claim tied to the stream rather than
    /// to the reading would let the second call through on exactly the requests
    /// where the empty answer is most convincing.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so it is
    /// refused by `inbound_of` before either member reaches the claim.
    #[test]
    fn a_body_is_claimed_by_the_member_that_read_it_and_refused_to_the_other() {
        let mut buffered = answering(Some(Chunks::of(&[&b"a body"[..]])));
        let answer = nvs_runtime::call(nvs_core_request_body::HELPER, &mut buffered, &[])
            .expect("the first reading of a body is the one that gets it");
        #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
        drop(unsafe { OwnedValue::from_raw(answer) });
        assert!(
            nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut buffered, &[]).is_err(),
            "`bodyStream` after `body` is a program bug, not an empty walk"
        );

        let mut streamed = answering(Some(Chunks::of(&[&b"a body"[..]])));
        let stream = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut streamed, &[])
            .expect("naming the walk is the reading, and it is the first one here");
        assert_eq!(
            walked(&mut streamed, stream).expect("the claimed walk is the one that works"),
            vec![b"a body".to_vec()],
            "the member that claimed the body is the one that reads it"
        );
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut streamed, &[]).is_err(),
            "`body` after `bodyStream` is refused in the same direction as its twin"
        );

        // The third reading of the same body is on the same terms as the other
        // two, in both directions: a walk over parts consumes the stream a
        // `body()` would have read, and a `body()` consumes the one it would
        // have parsed.
        let mut parted = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut parted, &[])
            .expect("naming the walk is the reading, and it is the first one here");
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut parted, &[]).is_err(),
            "`body` after `files` is a program bug, not an empty answer"
        );
        assert_eq!(
            parts_of(&mut parted, files)
                .expect("the claimed walk is the one that works")
                .len(),
            2,
            "the member that claimed the body is the one that reads it"
        );

        let mut read_whole = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let whole = nvs_runtime::call(nvs_core_request_body::HELPER, &mut read_whole, &[])
            .expect("the first reading of a body is the one that gets it");
        #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
        drop(unsafe { OwnedValue::from_raw(whole) });
        assert!(
            nvs_runtime::call(nvs_core_request_files::HELPER, &mut read_whole, &[]).is_err(),
            "`files` after `body` is refused in the same direction as its twin"
        );

        let mut bodiless = answering(None);
        let nothing = nvs_runtime::call(nvs_core_request_body::HELPER, &mut bodiless, &[])
            .expect("a request that carried no body is still a request");
        #[expect(unsafe_code, reason = "the call transferred the reference it answered")]
        drop(unsafe { OwnedValue::from_raw(nothing) });
        assert!(
            nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut bodiless, &[]).is_err(),
            "what is exclusive is the reading, so an empty body is claimed like any other"
        );
    }

    /// `bodyStream` against the other two readings, in both directions and
    /// with **no chunk ever pulled** — `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s second of three ways,
    /// asked of the members that read one body rather than of its parts.
    ///
    /// The pair its twin above leaves unasked is `bodyStream` and `files`,
    /// which is the one where an implementation could plausibly let both
    /// through: neither member moves a byte, so a claim taken at the first pull
    /// rather than at the naming would refuse nothing here and then hand a
    /// multipart parse a stream a `foreach` was already walking. That is
    /// `claim_body`'s own doc asserted rather than restated — the claim is
    /// taken where the reading is *named* — and nothing in this test reads a
    /// byte, so what can fail is the rule and never the parse.
    ///
    /// The `body` half is asked on the same never-pulled terms, which is what
    /// it adds over the direction its twin already walks.
    ///
    /// The refusals' own wording is not read here, for the reason
    /// `the_request_body_cap_is_the_last_body_read_and_the_first_one_refused`
    /// gives: a message needs an exception class table installed on the
    /// context first, and what this asks about is the claim.
    #[test]
    fn body_stream_is_exclusive_with_body_and_with_files() {
        let mut named = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let unwalked = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut named, &[])
            .expect("naming the walk is the reading, and it is the first one here");
        dropped(unwalked);
        assert!(
            nvs_runtime::call(nvs_core_request_files::HELPER, &mut named, &[]).is_err(),
            "`files` after `bodyStream` is refused though the walk pulled nothing"
        );

        let mut walking = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut walking, &[])
            .expect("a request that declared a multipart body can be walked");
        dropped(files);
        assert!(
            nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut walking, &[]).is_err(),
            "and `bodyStream` after `files` is refused on the same terms, the other way round"
        );

        let mut whole = answering(Some(Chunks::of(&[&b"a body"[..]])));
        let stream = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut whole, &[])
            .expect("naming the walk cannot fail on a request that carried a body");
        dropped(stream);
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut whole, &[]).is_err(),
            "`body` after an unwalked `bodyStream` reads a stream that member already owns"
        );
    }

    /// A walk that fails mid-body throws rather than ending, which is
    /// `a_body_that_fails_mid_stream_throws_rather_than_answering_its_prefix`'s
    /// property on the streaming side: `advance()` answering `false` means the
    /// body is over, so reporting a dead connection that way would tell a loop
    /// it had seen everything the peer sent. The chunks before the failure are
    /// still yielded — they did arrive — and the throw lands where it happened.
    #[test]
    fn a_body_stream_that_fails_mid_walk_throws_rather_than_ending() {
        let mut cut_off = answering(Some(Chunks::failing_at(&[&b"the first half"[..]], 1)));
        let stream = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut cut_off, &[])
            .expect("the failure is the wire's, and it has not happened yet");
        assert!(
            walked(&mut cut_off, stream).is_err(),
            "a connection that failed under a body did not deliver the end of one"
        );
    }

    /// One multipart body, split across the wire the way a real one arrives:
    /// a form field, a file part that declares its type, and a second file part
    /// that declares none.
    pub(crate) const UPLOAD: &[&[u8]] = &[
        b"--X\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nQ3 report\r\n--X\r\n\
          Content-Disposition: form-data; name=\"doc\"; filename=\"report.pdf\"\r\n\
          Content-Type: application/pdf\r\n\r\n%PDF-1.4 and ",
        b"the rest of it\r\n--X\r\n\
          Content-Disposition: form-data; name=\"notes\"; filename=\"notes.txt\"\r\n\r\n\
          jotted down\r\n--X--\r\n",
    ];

    /// The walk yields `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`'s **file** parts and only those: the form
    /// field is buffered as the walk passes it and never appears as a part, and
    /// a part that declared no type answers RFC 7578 § 4.4's default rather
    /// than nothing. Beside it, the two requests that walk empty — a request
    /// whose `Content-Type` is not multipart at all, and one that declared a
    /// multipart body and then sent none.
    ///
    /// The parts are walked without their bytes ever being read, which is
    /// `rule:http-server/an-upload-is-received-only-through-files`'s drain: a walk that could not skip an unconsumed part would stall on the
    /// first one here.
    ///
    /// The receiver is driven by hand rather than by a `.nvst` `foreach`,
    /// because a case is a program with no request in front of it — the
    /// `ASSERTED_OFF_THE_CORPUS` reading `conformance_coverage.rs` owns.
    // covers: Core\Request::files, Core\Request\Part::name, Core\Request\Part::filename, Core\Request\Part::contentType
    #[test]
    fn a_files_walk_yields_the_file_parts_and_drains_what_it_passes() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        assert_eq!(
            parts_of(&mut arriving, files).expect("a body that arrives whole walks whole"),
            vec![
                (
                    b"doc".to_vec(),
                    b"report.pdf".to_vec(),
                    b"application/pdf".to_vec()
                ),
                (
                    b"notes".to_vec(),
                    b"notes.txt".to_vec(),
                    b"text/plain".to_vec()
                ),
            ],
            "a part is a file part iff it declared a `filename`, and `title` declared none"
        );

        let mut urlencoded = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[&b"title=Q3+report"[..]])),
        );
        let none = nvs_runtime::call(nvs_core_request_files::HELPER, &mut urlencoded, &[])
            .expect("a request that is not multipart is still a request");
        assert!(
            parts_of(&mut urlencoded, none)
                .expect("a body with no parts in it is no parts")
                .is_empty(),
            "\"this request sent no files\" is an empty walk, and only \"no request\" is a throw"
        );

        let mut bodiless = uploading("multipart/form-data; boundary=X", None);
        let empty = nvs_runtime::call(nvs_core_request_files::HELPER, &mut bodiless, &[])
            .expect("a request that carried no body is still a request");
        assert!(
            parts_of(&mut bodiless, empty)
                .expect("no body is no parts")
                .is_empty(),
            "a declared multipart body that never arrived is no parts, not a refusal"
        );
    }

    /// `rule:http-server/an-upload-is-received-only-through-files`'s two halves in one test, because they are one sentence: the
    /// walk is **lazy**, and it is the **only** way an uploaded file reaches a
    /// program.
    ///
    /// Laziness is asserted against a body whose second pull never lands. The
    /// first file part's header arrived inside the first chunk, so the walk
    /// yields it and its declarations read back — and the failure lands on the
    /// `advance()` that needed the chunk after it. A walk that buffered the body
    /// before answering could not have answered at all here, which is what makes
    /// the *succeeding* half of this the interesting one:
    /// `a_files_walk_that_fails_mid_body_throws_rather_than_ending` already owns
    /// the throw.
    ///
    /// "The only way in" is asked of the registry rather than of a body, by
    /// **counting** rather than by reading one row: exactly one member in the
    /// whole `Core` surface answers the walk, and no member anywhere answers a
    /// part — a part exists only as the walk's current one, which is what
    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s ordinal check
    /// is written around. A second door added later fails this
    /// without anyone having to remember the rule, which a test naming
    /// `Core\Request::files` alone would not.
    #[test]
    fn files_is_a_lazy_iterator_and_the_only_way_to_receive_an_upload() {
        /// A reference of its own for one call of a walk's member, which takes it.
        /// This test makes the calls of [`parts_of`]'s loop one at a time.
        fn lend(value: Value) -> OwnedValue {
            #[expect(
                unsafe_code,
                reason = "each of the three names consumes a reference, so the \
                          driver holds one of its own and retains per call"
            )]
            unsafe {
                OwnedValue::retained(value)
            }
        }
        /// A reference a member transferred, given back.
        fn spend(value: Value) {
            #[expect(unsafe_code, reason = "the call transferred what it answered")]
            drop(unsafe { OwnedValue::from_raw(value) });
        }

        let mut arriving = uploading(
            "multipart/form-data; boundary=X",
            Some(Chunks::failing_at(&UPLOAD[..1], 1)),
        );
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("the failure is the wire's, and it has not happened yet");
        let cursor =
            crate::cursor::step(nvs_core_request_files_iterate, &mut arriving, lend(files))
                .expect("a walk is its own iterator, so naming it cannot fail");
        let opened =
            crate::cursor::step(nvs_core_request_files_advance, &mut arriving, lend(cursor))
                .expect("the first file part's header arrived inside the first chunk");
        assert_eq!(
            opened.as_bool(),
            Some(true),
            "a body holding a whole part header holds a part, however it ends later"
        );
        let part = crate::cursor::step(nvs_core_request_files_current, &mut arriving, lend(cursor))
            .expect("a walk that opened a part is on one");
        let claimed = nvs_runtime::call(
            nvs_core_request_part_filename::HELPER,
            &mut arriving,
            &[part],
        )
        .expect("a part the walk yielded reads back its own declarations");
        assert_eq!(
            claimed
                .as_text()
                .expect("`filename` answers `string`")
                .as_bytes(),
            b"report.pdf",
            "the part yielded before the rest of the body is the first one on the wire"
        );
        spend(claimed);
        spend(part);
        assert!(
            crate::cursor::step(nvs_core_request_files_advance, &mut arriving, lend(cursor))
                .is_err(),
            "the second part needed a chunk the connection never delivered"
        );
        spend(cursor);
        spend(files);

        let answering = |name: &'static str| {
            crate::registry::CLASSES
                .iter()
                .flat_map(|class| {
                    class
                        .methods
                        .iter()
                        .chain(class.instance)
                        .map(move |member| (class.name, member))
                })
                .filter(|(_, member)| answers(&member.return_ty, name))
                .map(|(class, member)| format!("{class}::{}", member.name))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            answering(FILES_NAME),
            vec![r"Core\Request::files".to_owned()],
            "one door, and a second one is a second way to receive an upload"
        );
        assert!(
            answering(PART_NAME).is_empty(),
            "a part is reached by walking and by nothing that hands one out: {:?}",
            answering(PART_NAME)
        );
    }

    /// `rule:http-server/an-upload-is-received-only-through-files`'s other half: **there is no temp file**, so nothing hands a
    /// program a path the host chose and there is nothing left over to move.
    ///
    /// Asked of the rosters rather than of a body — the way the walk's own half
    /// above asks its question — and by **counting** rather than by naming the
    /// row that must not be there: a filesystem path crosses this surface
    /// exactly once, as `saveTo`'s *parameter*, which is the destination the
    /// application chose and the rule's whole argument. A `tmpName` added later
    /// fails this without anyone having to remember the rule.
    ///
    /// The sweep is over spellings rather than over types because no
    /// [`CoreTy`] says "path": what separates a host-stored path from any other
    /// text is what it is called. `path` alone is deliberately not one of them
    /// — `Core\Request::path` is the URL's, which is the peer speaking and not
    /// the disk.
    ///
    /// `move_uploaded_file` is swept for over the whole registry instead of
    /// these two classes: Novis has no global functions, so the only place
    /// PHP's name could come back is as some class's member, and `CLASSES` is
    /// where the members are. The second `Core` roster,
    /// `nvs_hir::errors::TREE`, is exception classes with no members at all,
    /// so a name cannot hide there. Under Miri that sweep is skipped, because
    /// it reads only static tables and walking every class takes minutes there.
    #[test]
    fn there_is_no_temp_path_and_no_move_uploaded_file() {
        /// The spellings a host-stored upload arrives under: PHP's own
        /// `tmp_name`, and the ports of it a port would reach for.
        const HOST_PATHS: &[&str] = &[
            "tmpname",
            "tmpfile",
            "tmppath",
            "tempname",
            "tempfile",
            "temppath",
            "temporaryname",
            "temporaryfile",
            "temporarypath",
            "localpath",
            "diskpath",
            "storedpath",
            "savedpath",
            "filepath",
            "realpath",
            "pathname",
        ];

        /// A name with its case and its underscores taken out, so that
        /// `tmp_name` and `tmpName` are one claim rather than two.
        fn flattened(name: &str) -> String {
            name.chars()
                .filter(|character| *character != '_')
                .collect::<String>()
                .to_ascii_lowercase()
        }

        let surface: Vec<_> = [&super::CLASS, &super::PART]
            .into_iter()
            .flat_map(|class| {
                class
                    .methods
                    .iter()
                    .chain(class.instance)
                    .map(|member| (class.name, member))
            })
            .collect();

        let answering_a_path = surface
            .iter()
            .filter(|(_, member)| HOST_PATHS.contains(&flattened(member.name).as_str()))
            .map(|(class, member)| format!("{class}::{}", member.name))
            .collect::<Vec<_>>();
        assert!(
            answering_a_path.is_empty(),
            "an upload is a stream, so nothing may answer where the host put it: {answering_a_path:?}"
        );

        let taking_a_path = surface
            .iter()
            .filter(|(_, member)| {
                member
                    .names
                    .iter()
                    .any(|name| flattened(name).contains("path"))
            })
            .map(|(class, member)| format!("{class}::{}", member.name))
            .collect::<Vec<_>>();
        assert_eq!(
            taking_a_path,
            vec![format!("{PART_NAME}::saveTo")],
            "a path crosses this surface once and inward, into the one member the application \
             names its own destination through"
        );

        if cfg!(miri) {
            return;
        }
        let moving = crate::registry::CLASSES
            .iter()
            .flat_map(|class| {
                class
                    .methods
                    .iter()
                    .chain(class.instance)
                    .map(move |member| format!("{}::{}", class.name, member.name))
            })
            .chain(
                crate::registry::CLASSES
                    .iter()
                    .map(|class| class.name.to_owned()),
            )
            .filter(|name| flattened(name).contains("moveuploaded"))
            .collect::<Vec<_>>();
        assert!(
            moving.is_empty(),
            "there is no temp file left behind, so there is nothing for a move to be about: {moving:?}"
        );
    }

    /// Whether `ty` is the instance type called `name`, through a `?` where the
    /// member's answer is nullable.
    fn answers(ty: &CoreTy, name: &str) -> bool {
        match ty {
            CoreTy::Instance(answered) => *answered == name,
            CoreTy::Nullable(inner) => answers(inner, name),
            _ => false,
        }
    }

    /// A request that says it is multipart and then does not say how to read one
    /// is refused where it was named, not walked as far as the ambiguity —
    /// `rule:errors/ambiguous-input-refused`, and the split `crate::multipart::is_multipart` exists to make.
    /// The `boundary` is the one token the parse trusts to appear inside a body,
    /// so guessing at a missing one would be a truncation rule chosen by the
    /// peer.
    ///
    /// The refusal lands on `files()` itself rather than on the first
    /// `advance()`, for `bodyStream`'s reason: naming the walk is the reading.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so
    /// `inbound_of` refuses it before it reaches the `Content-Type`.
    #[test]
    fn a_multipart_body_that_declares_no_boundary_is_refused_where_it_is_named() {
        let mut unreadable = uploading(
            "multipart/form-data",
            Some(Chunks::of(&[&b"--X--\r\n"[..]])),
        );
        assert!(
            nvs_runtime::call(nvs_core_request_files::HELPER, &mut unreadable, &[]).is_err(),
            "a multipart body with no boundary is ambiguous, and ambiguity is refused"
        );

        let mut malformed = uploading(
            "multipart/form-data; boundary=X",
            Some(Chunks::of(&[&b"there is no delimiter in here at all"[..]])),
        );
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut malformed, &[])
            .expect("the `Content-Type` was readable; the body is what is not");
        assert!(
            parts_of(&mut malformed, files).is_err(),
            "a body that ends anywhere but after its closing delimiter is refused"
        );
    }

    /// A walk that fails mid-body throws rather than ending, which is
    /// `a_body_stream_that_fails_mid_walk_throws_rather_than_ending`'s property
    /// on the third reading of the same body: `advance()` answering `false`
    /// means the parts are over, so reporting a dead connection that way would
    /// tell a loop it had seen every file the peer sent.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so it can
    /// hold no walk for a connection to fail under.
    // covers: Core\Request::files
    #[test]
    fn a_files_walk_that_fails_mid_body_throws_rather_than_ending() {
        let mut cut_off = uploading(
            "multipart/form-data; boundary=X",
            Some(Chunks::failing_at(&UPLOAD[..1], 1)),
        );
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut cut_off, &[])
            .expect("the failure is the wire's, and it has not happened yet");
        assert!(
            parts_of(&mut cut_off, files).is_err(),
            "a connection that failed under an upload did not deliver the end of one"
        );
    }

    /// A multipart body whose one file part stops in the middle of its bytes:
    /// the header block and the start of the content arrive, and the pull after
    /// them is the connection dying.
    const CUT_OFF: &[&[u8]] = &[
        b"--X\r\nContent-Disposition: form-data; name=\"doc\"; filename=\"report.pdf\"\r\n\r\n\
          the first half",
    ];

    /// The retain a virtual call's receiver owes — see [`crate::cursor`]. The
    /// three names a `foreach` drives consume a reference each; a registered
    /// `Core` member borrows its receiver and is called without this. The
    /// reference it adds is handed on to the call that follows.
    fn lend(value: Value) -> OwnedValue {
        #[expect(
            unsafe_code,
            reason = "each of the three names consumes a reference, so the driver \
                      holds one of its own and retains per call"
        )]
        unsafe {
            OwnedValue::retained(value)
        }
    }

    /// Drops a reference the driver owns.
    pub(crate) fn dropped(value: Value) {
        #[expect(
            unsafe_code,
            reason = "the driver owns this reference and is done with it"
        )]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// Advances `files` once and answers the part it opened — the two names a
    /// `foreach` drives per iteration, without the third that names the walk.
    ///
    /// The walk is its own iterator, so the value handed in is the cursor and
    /// there is nothing to build beside it.
    pub(crate) fn next_part(ctx: &mut Ctx, files: Value) -> Result<Value, i32> {
        let more = crate::cursor::step(nvs_core_request_files_advance, ctx, lend(files))?;
        assert_eq!(
            more.as_bool(),
            Some(true),
            "the walk was asked for a part it does not have"
        );
        crate::cursor::step(nvs_core_request_files_current, ctx, lend(files))
    }

    /// Drives the three names a `foreach` over `$part->content()` drives,
    /// answering one entry per chunk the part yielded.
    ///
    /// The `Err` is the throw a member raised, as [`walked`]'s is — either the
    /// walk being named on a part the parse has left, or the body failing under
    /// it.
    fn content_of(ctx: &mut Ctx, part: Value) -> Result<Vec<Vec<u8>>, i32> {
        let walk = nvs_runtime::call(nvs_core_request_part_content::HELPER, ctx, &[part])?;
        let cursor = crate::cursor::step(nvs_core_request_part_content_iterate, ctx, lend(walk))
            .expect("a content walk is its own iterator, so naming it cannot fail");
        let mut seen = Vec::new();
        let walked = loop {
            match crate::cursor::step(nvs_core_request_part_content_advance, ctx, lend(cursor)) {
                Err(why) => break Err(why),
                Ok(more) if more.as_bool() != Some(true) => break Ok(()),
                Ok(_) => {}
            }
            match crate::cursor::step(nvs_core_request_part_content_current, ctx, lend(cursor)) {
                Err(why) => break Err(why),
                Ok(chunk) => {
                    seen.push(chunk.as_bytes().expect("a chunk is `bytes`").to_vec());
                    dropped(chunk);
                }
            }
        };
        dropped(cursor);
        dropped(walk);
        walked.map(|()| seen)
    }

    /// `readAll` on `part`, at `max` bytes — `0` being the absent option, which
    /// is [`READ_ALL_OPTIONS`]'s own default and the bare call.
    fn read_all(ctx: &mut Ctx, part: Value, max: u64) -> Result<Vec<u8>, i32> {
        let answer = nvs_runtime::call(
            nvs_core_request_part_read_all::HELPER,
            ctx,
            &[part, Value::uint(max)],
        )?;
        let bytes = answer
            .as_bytes()
            .expect("`readAll` answers `bytes`")
            .to_vec();
        dropped(answer);
        Ok(bytes)
    }

    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s two
    /// consumers over the part the walk is on: the content walk
    /// yields the part's bytes and nothing of the delimiter that ends them, the
    /// walk carries on to the next part afterwards, and `readAll` answers the
    /// same bytes in one value.
    ///
    /// The two parts are read the two different ways on purpose — what would
    /// otherwise go unasserted is that a part *consumed* by one of them leaves
    /// the parse where the outer walk can still find the next one, which is the
    /// same seam `rule:http-server/an-upload-is-received-only-through-files`'s
    /// drain sits on.
    ///
    /// The receivers are driven by hand rather than by a `.nvst` `foreach`,
    /// because a case is a program with no request in front of it — the
    /// `ASSERTED_OFF_THE_CORPUS` reading `conformance_coverage.rs` owns.
    // covers: Core\Request\Part::content
    #[test]
    fn a_parts_content_walks_the_bytes_of_the_part_the_walk_is_on() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");

        let first = next_part(&mut arriving, files).expect("the body carries two file parts");
        let chunks =
            content_of(&mut arriving, first).expect("a part that arrives whole walks whole");
        assert_eq!(
            chunks.concat(),
            b"%PDF-1.4 and the rest of it".to_vec(),
            "a content walk yields the part's own bytes, and the delimiter is not one of them"
        );
        dropped(first);

        let second = next_part(&mut arriving, files)
            .expect("a part read to its end leaves the walk where the next one starts");
        assert_eq!(
            read_all(&mut arriving, second, 0).expect("a part inside the bound is held whole"),
            b"jotted down".to_vec(),
            "`readAll` is the same pull with a buffer around it"
        );
        dropped(second);
        dropped(files);
    }

    /// A forward member such as `Core\Csv::rows($part)` reads a part through the
    /// byte source as `content()` reads it: the part's own bytes, and the next
    /// part is where the walk then stands. A part the walk has passed is refused.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    #[test]
    fn a_byte_source_reads_a_part_forward_as_content_does() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let first = next_part(&mut arriving, files).expect("the body carries two file parts");

        let (mut source, holder) =
            crate::byte_source::ByteSource::from_arg(&mut arriving, first, r"Core\Csv::rows")
                .expect("the part the walk is on is a source");
        let mut read = Vec::new();
        while let Some(chunk) = source
            .next_chunk(&mut arriving, holder)
            .expect("a part that arrives whole reads whole")
        {
            read.extend_from_slice(chunk.bytes());
        }
        assert_eq!(read, b"%PDF-1.4 and the rest of it".to_vec());
        dropped(holder);

        let second = next_part(&mut arriving, files)
            .expect("a part read to its end leaves the walk where the next one starts");
        assert!(
            crate::byte_source::ByteSource::from_arg(&mut arriving, first, r"Core\Csv::rows")
                .is_err(),
            "a part the walk has passed is refused where the member is called"
        );
        dropped(first);
        dropped(second);
        dropped(files);
    }

    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s "valid only while this part is the iterator's current
    /// one", asked of both consumers: a part the walk has moved past refuses
    /// rather than answering the current part's bytes.
    ///
    /// The silent wrong answer is the whole point of the check. Nothing about a
    /// stale part *looks* stale — its three declarations still read back as
    /// they did — so a program that kept one and read it a loop later would be
    /// handed the next upload's bytes under the previous upload's filename.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so it can
    /// hold no part at all.
    #[test]
    fn a_part_the_walk_has_moved_past_refuses_rather_than_reading_the_current_one() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let stale = next_part(&mut arriving, files).expect("the body carries two file parts");
        let current = next_part(&mut arriving, files).expect("and the walk reaches the second");

        assert!(
            content_of(&mut arriving, stale).is_err(),
            "a part the parse has left has no bytes, and the current part's are not its own"
        );
        assert!(
            read_all(&mut arriving, stale, 0).is_err(),
            "both consumers ask the same question, so both refuse the same part"
        );
        assert_eq!(
            read_all(&mut arriving, current, 0).expect("the part the walk is on is still readable"),
            b"jotted down".to_vec(),
            "the refusal is about which part it is, not about the walk having been used"
        );

        dropped(stale);
        dropped(current);
        dropped(files);
    }

    /// A part whose body stops mid-stream throws rather than ending, which is
    /// `a_body_stream_that_fails_mid_walk_throws_rather_than_ending`'s property
    /// one level in: `advance()` answering `false` means the *part* is over, so
    /// reporting a dead connection that way would hand a program a truncated
    /// upload it had no way to know was truncated.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so it
    /// holds no part for a connection to fail under.
    #[test]
    fn a_parts_content_that_fails_mid_part_throws_rather_than_ending() {
        let mut cut_off = uploading(
            "multipart/form-data; boundary=X",
            Some(Chunks::failing_at(CUT_OFF, 1)),
        );
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut cut_off, &[])
            .expect("the failure is the wire's, and it has not happened yet");
        let part = next_part(&mut cut_off, files).expect("the part's header block did arrive");
        assert!(
            content_of(&mut cut_off, part).is_err(),
            "a connection that failed under a part did not deliver the end of one"
        );
        dropped(part);
        dropped(files);
    }

    /// `readAll`'s answer to the same failure, and it is the same answer: the
    /// prefix that arrived is not the part, so it is a throw rather than a
    /// shorter value — `a_body_that_fails_mid_stream_throws_rather_than_answering_its_prefix`
    /// over one part instead of one body.
    ///
    /// No case can reach this, for the reason above.
    #[test]
    fn a_parts_read_all_that_fails_mid_part_throws_rather_than_ending() {
        let mut cut_off = uploading(
            "multipart/form-data; boundary=X",
            Some(Chunks::failing_at(CUT_OFF, 1)),
        );
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut cut_off, &[])
            .expect("the failure is the wire's, and it has not happened yet");
        let part = next_part(&mut cut_off, files).expect("the part's header block did arrive");
        assert!(
            read_all(&mut cut_off, part, 0).is_err(),
            "a part that stopped short is not a part that was smaller than it said"
        );
        dropped(part);
        dropped(files);
    }

    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s bound, named on both sides: a part of exactly `max` is
    /// held, and the same part against one byte less is refused. A member that
    /// stopped one byte early — or one late — prints plausibly against either
    /// half on its own.
    ///
    /// The refusal happens at the chunk that would cross the bound, so the
    /// second half of this also asserts that a part far over the bound costs a
    /// chunk rather than a part; there is no larger fixture here because what
    /// the size would demonstrate is the arithmetic these two calls already pin.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so it has
    /// no part to send over a bound.
    // covers: Core\Request\Part::readAll
    #[test]
    fn a_parts_read_all_holds_its_bound_on_both_sides() {
        const CONTENT: &[u8] = b"%PDF-1.4 and the rest of it";

        let mut at_the_bound =
            uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut at_the_bound, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut at_the_bound, files).expect("the body carries two file parts");
        let held = read_all(&mut at_the_bound, part, CONTENT.len() as u64)
            .expect("a part of exactly the bound has not crossed it");
        assert_eq!(
            held,
            CONTENT.to_vec(),
            "the last part inside the bound is held whole"
        );
        dropped(part);
        dropped(files);

        let mut over_it = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut over_it, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut over_it, files).expect("the body carries two file parts");
        assert!(
            read_all(&mut over_it, part, CONTENT.len() as u64 - 1).is_err(),
            "one byte past the bound in force is still past it"
        );
        dropped(part);
        dropped(files);
    }

    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s second
    /// bound: a `max` larger than the whole of what this request
    /// may hold is refused **at the call**, before a byte is pulled, and the
    /// part is still readable under a bound the request can honour.
    ///
    /// The second half is what says the refusal is arithmetic rather than a
    /// state change — a check that consumed the part on its way to refusing
    /// would pass the first assertion and fail every program that caught the
    /// throw and retried inside its means.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so it
    /// holds no part to read.
    #[test]
    fn a_read_all_max_over_the_requests_own_memory_is_refused_at_the_call() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        arriving.set_memory_limit(1 << 20);
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut arriving, files).expect("the body carries two file parts");

        assert!(
            read_all(&mut arriving, part, 4 << 20).is_err(),
            "a buffer larger than `[limits] memory` is one this request cannot hold"
        );
        assert_eq!(
            read_all(&mut arriving, part, 512).expect("a bound the request can honour is honoured"),
            b"%PDF-1.4 and the rest of it".to_vec(),
            "the refused call pulled nothing, so the part is where it was"
        );
        dropped(part);
        dropped(files);
    }

    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s three consumers, asked as **agreement**: the same part on
    /// the same wire hands back the same octets whichever of them reads it, and
    /// the rows that read the octets at all are those three.
    ///
    /// The three are one walk with three doors — `content()` *is* the walk,
    /// `readAll` is that walk collected under a bound, and `saveTo` is that
    /// walk with a file on the end of it — which is exactly what makes this
    /// worth asserting rather than obvious. Three doors onto one
    /// implementation are indistinguishable until one of them grows a step of
    /// its own, and a `readAll` that trimmed, a `saveTo` that wrote a chunk
    /// twice or a `content()` that dropped the last one are each plausible
    /// against their own case while failing here.
    ///
    /// **Asked over three requests rather than three calls**, because
    /// consuming is what these members do: a part is the walk's current one and
    /// its octets are still on the wire, so a second reader of one part would
    /// be asserting the claim rule instead — which is
    /// [`a_body_is_claimed_by_the_member_that_read_it_and_refused_to_the_other`]'s
    /// at the body. The three wires are the same `UPLOAD` bytes, so "the same
    /// part" is a fact here and not an assumption.
    ///
    /// **Which rows the three are is read off [`PART`] rather than written
    /// out**: a row that reaches the octets answers the walk, the bytes, or the
    /// `void` of having put them somewhere else, while the three answering
    /// `tainted string` are what the peer *declared* about the part and read
    /// nothing. A seventh row lands in one partition or the other and is looked
    /// at either way. That nothing outside these rows can be handed a part at
    /// all is
    /// [`files_is_a_lazy_iterator_and_the_only_way_to_receive_an_upload`]'s
    /// closing assertion and is not restated here.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_part_is_consumed_by_read_all_by_iteration_or_by_save_to() {
        let (mut consumers, mut declarations) = (Vec::new(), Vec::new());
        for member in super::PART.methods.iter().chain(super::PART.instance) {
            if matches!(member.return_ty, CoreTy::TaintedStr) {
                declarations.push(member.name);
            } else if member.name != "peek" {
                // `peek` reads the start and consumes nothing, as
                // `part_peek_gives_the_first_bytes_and_content_still_gives_all_of_them` shows.
                consumers.push(member.name);
            }
        }
        assert_eq!(
            consumers,
            vec!["content", "readAll", "saveTo"],
            "a part's consumers are three, and the partition is by what the row answers: the walk \
             itself, the octets held whole, and the `void` of having written them to a \
             destination the application named"
        );
        assert_eq!(
            declarations,
            vec!["name", "filename", "contentType"],
            "the rest of the class is what the peer said about the part, which reads none of it \
             — a row that answered `tainted string` while pulling a chunk would be a fourth \
             consumer nobody could see"
        );

        /// The first part of an `UPLOAD` body, consumed by `consume` and
        /// answered as the octets that came back.
        fn through(consume: impl FnOnce(&mut Ctx, Value) -> Vec<u8>) -> Vec<u8> {
            let mut arriving = saving(Chunks::of(UPLOAD));
            let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
                .expect("a request that declared a multipart body can be walked");
            let part = next_part(&mut arriving, files).expect("the body carries two file parts");
            let octets = consume(&mut arriving, part);
            dropped(part);
            dropped(files);
            octets
        }

        let walked = through(|ctx, part| {
            content_of(ctx, part)
                .expect("a part still on the wire walks")
                .concat()
        });
        let held = through(|ctx, part| {
            read_all(ctx, part, 1 << 20).expect("a part still on the wire is read whole")
        });
        let saved = through(|ctx, part| {
            let (_dir, path) = scratch("consumed-once.pdf");
            save_to(ctx, part, &path, false).expect("a granted destination is written");
            std::fs::read(&path).expect("the file `saveTo` made")
        });

        assert!(
            !walked.is_empty(),
            "the fixture has to deliver something for the agreement below to mean anything"
        );
        assert_eq!(
            walked, held,
            "the bound collects the walk and adds nothing: `readAll` is `content()` with a \
             ceiling, so a chunk boundary is as invisible to one as to the other"
        );
        assert_eq!(
            held, saved,
            "`rule:core-classes/io-write-stream`'s delegation carries the same octets to disk that a program reading \
             them into memory would have seen, which is what makes the choice between them a \
             memory decision and nothing else"
        );
    }

    /// A context answering a multipart request **and** granting `fs.write`,
    /// which is what `saveTo` needs and no other member of this module does.
    ///
    /// The grant is everywhere rather than under a root, for
    /// `crate::io::tests::writing`'s reason: `rule:security/capability-check-at-the-door`'s own suite is where the
    /// grant decides anything, and a root here would only add a way for these
    /// cases to fail for a reason they are not about.
    pub(crate) fn saving(body: Chunks) -> Ctx {
        let mut ctx = uploading("multipart/form-data; boundary=X", Some(body));
        ctx.set_config(std::sync::Arc::new(nvs_config::Snapshot {
            config: nvs_config::tree::Config {
                capabilities: Some(nvs_config::tree::Capabilities {
                    fs: Some(nvs_config::tree::CapFs {
                        read: None,
                        write: Some(nvs_config::tree::Setting::Bool(true)),
                    }),
                    ..nvs_config::tree::Capabilities::default()
                }),
                ..nvs_config::tree::Config::default()
            },
            ..nvs_config::Snapshot::default()
        }));
        ctx
    }

    /// A destination in a scratch directory one case owns, and the guard that
    /// deletes the directory when the case ends.
    pub(crate) fn scratch(name: &str) -> (nvs_repo::Scratch, std::path::PathBuf) {
        let dir = nvs_repo::scratch("part-save-to");
        let path = dir.join(name);
        (dir, path)
    }

    /// `saveTo` on `part`, with the four slots the row flattens to.
    pub(crate) fn save_to(
        ctx: &mut Ctx,
        part: Value,
        path: &std::path::Path,
        overwrite: bool,
    ) -> Result<(), i32> {
        let written = Value::text(&path.to_string_lossy());
        let answered = nvs_runtime::call(
            nvs_core_request_part_save_to::HELPER,
            ctx,
            &[part, written, Value::uint(u64::MAX), Value::bool(overwrite)],
        );
        dropped(written);
        answered.map(|answer| {
            assert_eq!(
                answer.tag_byte(),
                Value::null().tag_byte(),
                "`saveTo` answers nothing"
            );
        })
    }

    /// `rule:core-classes/io-write-stream`'s delegation, from this end of it: the part's bytes reach
    /// the destination whole, and a second call to the same name is refused
    /// because `overwrite` defaults to `false`.
    ///
    /// The default is asserted here as well as in `crate::io`'s own suite
    /// because it is a *row* on this side — `saveTo` names
    /// [`crate::io::WRITE_STREAM_OPTIONS`] rather than declaring a pair, and a
    /// copy that had drifted would pass over there and fail a program here.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so it
    /// holds no part to write.
    // covers: Core\Request\Part::saveTo
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn save_to_writes_the_part_whole_and_defaults_to_not_replacing() {
        let mut arriving = saving(Chunks::of(UPLOAD));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut arriving, files).expect("the body carries two file parts");
        let (_dir, path) = scratch("upload.pdf");

        save_to(&mut arriving, part, &path, false).expect("a granted destination is written");
        assert_eq!(
            std::fs::read(&path).expect("the file `saveTo` made"),
            b"%PDF-1.4 and the rest of it".to_vec(),
            "the part reaches disk whole, in order, and decoded by nothing"
        );

        assert!(
            save_to(&mut arriving, part, &path, false).is_err(),
            "a caller who said nothing about `overwrite` does not replace what is there"
        );
        assert_eq!(
            std::fs::read(&path).expect("the file"),
            b"%PDF-1.4 and the rest of it".to_vec(),
            "and the refusal happened before anything was written"
        );

        dropped(part);
        dropped(files);
        let _ = std::fs::remove_file(&path);
    }

    /// `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s identity,
    /// on the third consumer: a part the walk has moved past
    /// refuses, and it refuses **before the destination is created**.
    ///
    /// The second half is the one worth a case. `stream_to_disk` opens the file
    /// before it pulls a chunk, so an identity check made any later would have
    /// left an empty file at a name the program was right to be refused — a
    /// destination created by a call that failed is exactly the partial write
    /// `rule:core-classes/io-write-stream`'s cleanup exists to prevent, arriving through the door that cleanup
    /// does not cover.
    ///
    /// No case can reach this: a `.nvst` program answers no request, so it
    /// holds no part to keep past its walk.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn save_to_refuses_a_part_the_walk_has_moved_past_and_creates_nothing() {
        let mut arriving = saving(Chunks::of(UPLOAD));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let stale = next_part(&mut arriving, files).expect("the body carries two file parts");
        let current = next_part(&mut arriving, files).expect("and the walk reaches the second");
        let (_dir, path) = scratch("stale.bin");

        assert!(
            save_to(&mut arriving, stale, &path, false).is_err(),
            "the first part's bytes are gone once the walk has opened the second"
        );
        assert!(
            !path.exists(),
            "a refused part leaves no destination behind: {}",
            path.display()
        );

        save_to(&mut arriving, current, &path, false)
            .expect("the part the walk is on is still writable");
        assert!(
            path.exists(),
            "and the refusal is the stamp's, not this fixture being unable to write at all"
        );

        dropped(current);
        dropped(stale);
        dropped(files);
        let _ = std::fs::remove_file(&path);
    }

    /// The first file part of [`UPLOAD`], whole.
    const FIRST_PART: &[u8] = b"%PDF-1.4 and the rest of it";

    /// `peek` on `part`, at `max` bytes.
    fn peek(ctx: &mut Ctx, part: Value, max: u64) -> Result<Vec<u8>, i32> {
        let answer = nvs_runtime::call(
            super::nvs_core_request_part_peek::HELPER,
            ctx,
            &[part, Value::uint(max)],
        )?;
        let bytes = answer.as_bytes().expect("`peek` answers `bytes`").to_vec();
        dropped(answer);
        Ok(bytes)
    }

    /// Sets `ctx`'s configuration to the TOML `written`.
    fn configured(ctx: &mut Ctx, written: &str) {
        let table: toml::Table = written.parse().expect("the fixture is valid TOML");
        let config = toml::Value::Table(table.clone())
            .try_into()
            .expect("the fixture deserializes into the tree it is written for");
        ctx.set_config(std::sync::Arc::new(nvs_config::Snapshot {
            config,
            table,
            ..nvs_config::Snapshot::default()
        }));
    }

    /// A multipart body with one file part of `len` bytes.
    fn one_part_of(len: usize) -> Vec<u8> {
        let mut body =
            b"--X\r\nContent-Disposition: form-data; name=\"doc\"; filename=\"big.bin\"\r\n\r\n"
                .to_vec();
        body.extend(std::iter::repeat_n(b'x', len));
        body.extend_from_slice(b"\r\n--X--\r\n");
        body
    }

    /// `peek` gives the part's first bytes, a larger `max` reads further, and
    /// `content()` then still gives every byte of the part.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    // covers: Core\Request\Part::peek
    #[test]
    fn part_peek_gives_the_first_bytes_and_content_still_gives_all_of_them() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut arriving, files).expect("the body carries two file parts");

        assert_eq!(
            peek(&mut arriving, part, 4).expect("the part is fresh"),
            b"%PDF".to_vec()
        );
        assert_eq!(
            peek(&mut arriving, part, 20).expect("a second peek reads further"),
            b"%PDF-1.4 and the res".to_vec(),
            "the second peek reads past the first wire run"
        );
        assert_eq!(
            peek(&mut arriving, part, 1000).expect("a `max` past the part gives the part"),
            FIRST_PART.to_vec()
        );
        assert_eq!(
            content_of(&mut arriving, part)
                .expect("the part walks")
                .concat(),
            FIRST_PART.to_vec(),
            "nothing a peek read is lost"
        );
        let second = next_part(&mut arriving, files).expect("the walk reaches the second part");
        assert_eq!(
            read_all(&mut arriving, second, 0).expect("the second part reads"),
            b"jotted down".to_vec()
        );
        dropped(second);
        dropped(part);
        dropped(files);
    }

    /// `peek` and then `saveTo` writes the whole part.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn part_peek_then_save_to_writes_the_whole_part() {
        let mut arriving = saving(Chunks::of(UPLOAD));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut arriving, files).expect("the body carries two file parts");
        let (_dir, path) = scratch("peeked.pdf");

        assert_eq!(
            peek(&mut arriving, part, 5).expect("the part is fresh"),
            b"%PDF-".to_vec()
        );
        save_to(&mut arriving, part, &path, false).expect("a granted destination is written");
        assert_eq!(
            std::fs::read(&path).expect("the file `saveTo` made"),
            FIRST_PART.to_vec()
        );
        dropped(part);
        dropped(files);
    }

    /// A `max` over `[limits] memory` throws before a byte is read, so the
    /// part is still whole for the next reader.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    #[test]
    fn part_peek_over_the_memory_ceiling_throws_before_reading() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        arriving.set_memory_limit(1 << 20);
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut arriving, files).expect("the body carries two file parts");

        assert!(
            peek(&mut arriving, part, u64::MAX).is_err(),
            "the largest `uint` is more than this request may hold"
        );
        assert_eq!(
            read_all(&mut arriving, part, 0).expect("the refused peek read nothing"),
            FIRST_PART.to_vec()
        );
        dropped(part);
        dropped(files);
    }

    /// A prefix read after a forward read has started throws, since the
    /// bytes it gave are gone.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    #[test]
    fn a_prefix_read_after_a_consumer_started_throws() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut arriving, files).expect("the body carries two file parts");

        let (mut source, holder) =
            crate::byte_source::ByteSource::from_arg(&mut arriving, part, r"Core\Csv::rows")
                .expect("the part the walk is on is a source");
        let first = source
            .next_chunk(&mut arriving, holder)
            .expect("the part reads")
            .map(|chunk| chunk.bytes().to_vec());
        assert_eq!(first, Some(b"%PDF-1.4 and ".to_vec()));
        drop(source);
        dropped(holder);

        assert!(
            peek(&mut arriving, part, 4).is_err(),
            "the first bytes were given to a forward read"
        );
        dropped(part);
        dropped(files);
    }

    /// A prefix read of a part the walk has passed throws, from `peek` and
    /// from a member that takes the part as a source.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    #[test]
    fn a_prefix_read_of_a_part_the_walk_passed_throws() {
        let mut arriving = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let stale = next_part(&mut arriving, files).expect("the body carries two file parts");
        let current = next_part(&mut arriving, files).expect("and the walk reaches the second");

        assert!(peek(&mut arriving, stale, 4).is_err());
        assert!(
            crate::byte_source::ByteSource::from_arg(&mut arriving, stale, r"Core\Mime::detect")
                .is_err(),
            "a member given a passed part throws where it is called"
        );
        assert_eq!(
            peek(&mut arriving, current, 6).expect("the current part is fresh"),
            b"jotted".to_vec()
        );
        dropped(stale);
        dropped(current);
        dropped(files);
    }

    /// A random read holds the part under `[limits] request_body`, and
    /// `saveTo` afterwards still writes the whole part. A part over the bound
    /// throws.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_random_read_of_a_part_is_held_under_request_body_and_save_to_still_writes_it() {
        let mut arriving = saving(Chunks::of(UPLOAD));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut arriving, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut arriving, files).expect("the body carries two file parts");

        let (mut source, holder) =
            crate::byte_source::ByteSource::from_arg(&mut arriving, part, r"Core\Image::info")
                .expect("the part the walk is on is a source");
        assert_eq!(
            source
                .size(&mut arriving, holder)
                .expect("the part is held"),
            FIRST_PART.len() as u64
        );
        assert_eq!(
            source
                .range(&mut arriving, holder, 4, 4)
                .expect("a range of the held part"),
            b"-1.4".to_vec()
        );
        drop(source);
        dropped(holder);

        let (_dir, path) = scratch("held.pdf");
        save_to(&mut arriving, part, &path, false).expect("a granted destination is written");
        assert_eq!(
            std::fs::read(&path).expect("the file `saveTo` made"),
            FIRST_PART.to_vec(),
            "the held bytes come first, and nothing is written twice"
        );
        dropped(part);
        dropped(files);

        let body = one_part_of(2048);
        let mut over = uploading(
            "multipart/form-data; boundary=X",
            Some(Chunks::of(&[&body])),
        );
        configured(&mut over, "[limits]\nrequest_body = \"1K\"\n");
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut over, &[])
            .expect("a request that declared a multipart body can be walked");
        let part = next_part(&mut over, files).expect("the body carries one file part");
        let (mut source, holder) =
            crate::byte_source::ByteSource::from_arg(&mut over, part, r"Core\Image::info")
                .expect("the part the walk is on is a source");
        assert!(
            source.size(&mut over, holder).is_err(),
            "a part over `[limits] request_body` is not held"
        );
        drop(source);
        dropped(holder);
        dropped(part);
        dropped(files);
    }

    /// A body stream gives its start and consumes nothing: the loop then
    /// gives every byte, and a prefix read after the loop throws.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    #[test]
    fn a_body_stream_gives_its_start_without_being_consumed() {
        let mut arriving = answering(Some(Chunks::of(&[b"\x89PNG\r\n\x1a\n", b"and the rest"])));
        let stream = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut arriving, &[])
            .expect("a request with a body can be streamed");

        assert_eq!(
            super::body_stream_prefix(&mut arriving, stream, 4, r"Core\Mime::detect")
                .expect("the stream is fresh"),
            b"\x89PNG".to_vec()
        );
        assert_eq!(
            super::body_stream_prefix(&mut arriving, stream, 12, r"Core\Mime::detect")
                .expect("a second prefix reads further"),
            b"\x89PNG\r\n\x1a\nand ".to_vec()
        );
        assert_eq!(
            walked(&mut arriving, lend(stream).into_raw())
                .expect("the body walks")
                .concat(),
            b"\x89PNG\r\n\x1a\nand the rest".to_vec(),
            "nothing the prefix read is lost"
        );
        assert!(
            super::body_stream_prefix(&mut arriving, stream, 4, r"Core\Mime::detect").is_err(),
            "the start is gone once the loop has read it"
        );
        dropped(stream);
    }

    /// `BodyStream::peek` gives the body's first bytes, a larger `max` reads
    /// further, and the loop afterwards gives every byte.
    ///
    /// No case can reach this: a `.nvst` program answers no request.
    // covers: Core\Request\BodyStream::peek
    #[test]
    fn body_stream_peek_gives_the_first_bytes_and_the_loop_still_gives_all_of_them() {
        let mut arriving = answering(Some(Chunks::of(&[b"PK\x03\x04", b"rest of the zip"])));
        let stream = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut arriving, &[])
            .expect("a request with a body can be streamed");
        let peek = |ctx: &mut Ctx, max: u64| -> Result<Vec<u8>, i32> {
            let answer = nvs_runtime::call(
                super::nvs_core_request_body_stream_peek::HELPER,
                ctx,
                &[stream, Value::uint(max)],
            )?;
            let bytes = answer.as_bytes().expect("`peek` answers `bytes`").to_vec();
            dropped(answer);
            Ok(bytes)
        };

        assert_eq!(
            peek(&mut arriving, 2).expect("the stream is fresh"),
            b"PK".to_vec()
        );
        assert_eq!(
            peek(&mut arriving, 8).expect("a second peek reads further"),
            b"PK\x03\x04rest".to_vec()
        );
        assert_eq!(
            peek(&mut arriving, 1000).expect("a `max` past the body gives the body"),
            b"PK\x03\x04rest of the zip".to_vec()
        );
        assert_eq!(
            walked(&mut arriving, lend(stream).into_raw())
                .expect("the body walks")
                .concat(),
            b"PK\x03\x04rest of the zip".to_vec(),
            "nothing a peek read is lost"
        );
        assert!(
            peek(&mut arriving, 2).is_err(),
            "the start is gone once the loop has read it"
        );
        dropped(stream);
    }

    /// A form written the way `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` describes one: a text field, a file,
    /// and **a second text field after the file**.
    ///
    /// The last part is what the fixture exists for. A form is free to write an
    /// input after a file input, and a `formField()` answering the fields a walk had
    /// reached would report it absent — so a body whose fields all preceded the
    /// upload would let that member pass.
    const MIXED: &[&[u8]] = &[
        b"--X\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nQ3 report\r\n--X\r\n\
          Content-Disposition: form-data; name=\"doc\"; filename=\"report.pdf\"\r\n\
          Content-Type: application/pdf\r\n\r\n%PDF-1.4 and ",
        b"the rest of it\r\n--X\r\n\
          Content-Disposition: form-data; name=\"notes[first]\"\r\n\r\nafter the file\r\n--X--\r\n",
    ];

    /// `Core\Request::formField(name)` on `ctx`, with the argument's own reference
    /// released the way a compiled call site releases it.
    fn posted(ctx: &mut Ctx, name: &str) -> Result<Value, i32> {
        let asked = Value::text(name);
        let answered = nvs_runtime::call(nvs_core_request_form_field::HELPER, ctx, &[asked]);
        dropped(asked);
        answered
    }

    /// `Core\Request::formFields(name)` on `ctx`, as [`posted`] calls `formField`.
    fn posted_array(ctx: &mut Ctx, name: &str) -> Result<Value, i32> {
        let asked = Value::text(name);
        let answered = nvs_runtime::call(nvs_core_request_form_fields::HELPER, ctx, &[asked]);
        dropped(asked);
        answered
    }

    /// [`posted`]'s answer as bytes, or `None` where the member answered the
    /// `null` a form with no such field is owed.
    fn field(ctx: &mut Ctx, name: &str) -> Option<Vec<u8>> {
        let answer = posted(ctx, name).expect("this form is readable");
        let text = answer.as_text().map(|text| text.as_bytes().to_vec());
        if answer.tag_byte() != Value::null().tag_byte() {
            dropped(answer);
        }
        text
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: `formField()` drains a
    /// held multipart body in one call, so the drain polls the deadline. Under
    /// a passed deadline the member is the deadline's FATAL. The same body
    /// under a deadline that has not passed reads the field after the upload.
    #[test]
    #[cfg_attr(miri, ignore = "drains a 2 MiB body, which Miri runs for minutes")]
    fn a_multipart_drain_past_its_deadline_is_fatal() {
        let piece = vec![b'a'; 64 * 1024];
        let mut pieces: Vec<&[u8]> = vec![
            b"--X\r\nContent-Disposition: form-data; name=\"doc\"; filename=\"big.bin\"\r\n\r\n",
        ];
        pieces.extend(std::iter::repeat_n(piece.as_slice(), 32));
        pieces.push(
            b"\r\n--X\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nlate\r\n--X--\r\n",
        );

        let mut late = uploading("multipart/form-data; boundary=X", Some(Chunks::of(&pieces)));
        late.expire_deadline();
        assert_eq!(
            posted(&mut late, "title").map(dropped),
            Err(nvs_runtime::FATAL),
            "a 2 MiB drain reads the deadline, and the deadline has passed"
        );

        let mut in_time = uploading("multipart/form-data; boundary=X", Some(Chunks::of(&pieces)));
        assert_eq!(
            field(&mut in_time, "title").as_deref(),
            Some(&b"late"[..]),
            "under a deadline that has not passed the drain reaches the field"
        );
    }

    /// A body of `head`, then `pieces` times 64 KiB, then `tail`. It owns no
    /// memory, so a test sees only what the reader itself keeps.
    struct Repeated {
        head: &'static [u8],
        pieces: usize,
        tail: &'static [u8],
        at: usize,
    }

    impl RequestBody for Repeated {
        fn declared_len(&self) -> Option<u64> {
            None
        }

        fn next_chunk(&mut self) -> Result<Option<&[u8]>, Box<str>> {
            static PIECE: [u8; 64 * 1024] = [b'a'; 64 * 1024];
            let at = self.at;
            self.at += 1;
            Ok(match at {
                0 => Some(self.head),
                at if at <= self.pieces => Some(&PIECE),
                at if at == self.pieces + 1 => Some(self.tail),
                _ => None,
            })
        }
    }

    /// Every reader that keeps a body, a form field or a part in memory asks
    /// the memory limit before its buffer grows. The body has 6 MiB, which is
    /// inside `[limits] request_body`, so the memory limit alone stops it.
    // covers: Core\Request::body
    // covers: Core\Request::formField
    // covers: Core\Request::formFields
    // covers: Core\Request\Part::readAll
    // covers: Core\Request\Part::peek
    // covers: Core\Request\BodyStream::peek
    #[test]
    #[cfg_attr(miri, ignore = "reads a 6 MiB body many times")]
    fn a_body_kept_in_memory_stops_at_the_memory_limit() {
        const FIELD: &[u8] = b"--X\r\nContent-Disposition: form-data; name=\"f\"\r\n\r\n";
        const FILE: &[u8] =
            b"--X\r\nContent-Disposition: form-data; name=\"f\"; filename=\"f\"\r\n\r\n";
        fn part(ctx: &mut Ctx, read: impl FnOnce(&mut Ctx, Value)) {
            let files = nvs_runtime::call(nvs_core_request_files::HELPER, ctx, &[])
                .expect("a request that declared a multipart body can be walked");
            let part = next_part(ctx, files).expect("the body has one file part");
            read(ctx, part);
            dropped(part);
            dropped(files);
        }
        fn stream(ctx: &mut Ctx, read: impl FnOnce(&mut Ctx, Value)) {
            let stream = nvs_runtime::call(nvs_core_request_body_stream::HELPER, ctx, &[])
                .expect("a request with a body has a stream");
            read(ctx, stream);
            dropped(stream);
        }
        fn asked(ctx: &mut Ctx, member: nvs_runtime::Helper, args: &[Value]) {
            let _ = nvs_runtime::call(member, ctx, args).map(dropped);
        }
        type Work = fn(&mut Ctx);
        let readers: [(&str, &'static [u8], Work); 8] = [
            ("body", b"", |ctx| {
                asked(ctx, nvs_core_request_body::HELPER, &[]);
            }),
            ("formField", FIELD, |ctx| {
                let _ = posted(ctx, "f").map(dropped);
            }),
            ("formFields", FIELD, |ctx| {
                let _ = posted_array(ctx, "f").map(dropped);
            }),
            ("readAll", FILE, |ctx| {
                part(ctx, |ctx, part| {
                    let member = nvs_core_request_part_read_all::HELPER;
                    asked(ctx, member, &[part, Value::uint(0)]);
                });
            }),
            ("a part's peek", FILE, |ctx| {
                part(ctx, |ctx, part| {
                    let most = Value::uint(ctx.memory_limit() as u64);
                    let member = super::nvs_core_request_part_peek::HELPER;
                    asked(ctx, member, &[part, most]);
                });
            }),
            ("a whole part", FILE, |ctx| {
                part(ctx, |ctx, part| {
                    let _ = super::part_whole(ctx, part, "a test", <[u8]>::len);
                });
            }),
            ("a stream's peek", b"", |ctx| {
                stream(ctx, |ctx, stream| {
                    let most = Value::uint(ctx.memory_limit() as u64);
                    let member = super::nvs_core_request_body_stream_peek::HELPER;
                    asked(ctx, member, &[stream, most]);
                });
            }),
            ("a whole stream", b"", |ctx| {
                stream(ctx, |ctx, stream| {
                    let _ = super::body_stream_whole(ctx, stream, "a test", <[u8]>::len);
                });
            }),
        ];
        // A compile builds these before any request runs.
        let _ = crate::instance::class_descriptors();
        let past: Vec<(&str, usize)> = readers
            .into_iter()
            .map(|(reader, head, work)| {
                let most = crate::tests::limit::most_past_the_limit_in(|ctx| {
                    let mut inbound = Inbound::new("POST", "/", "");
                    inbound.push_header("content-type", b"multipart/form-data; boundary=X");
                    inbound.set_body(Box::new(Repeated {
                        head,
                        pieces: 96,
                        tail: if head.is_empty() {
                            b""
                        } else {
                            b"\r\n--X--\r\n"
                        },
                        at: 0,
                    }));
                    ctx.set_inbound(inbound);
                    work(ctx);
                });
                (reader, most)
            })
            .collect();
        assert!(
            past.iter().all(|(_, most)| *most < 512 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`'s split read from the other side: a part carrying no
    /// `filename` is a form field, is buffered as the walk passes it, and is
    /// what `formField()` answers — **including the one written after the file**,
    /// which is the position the member is built around.
    ///
    /// Two halves, because what the request holds differs on each side. With a
    /// `files()` walk ahead of it, `formField` reads the parse that walk left; with
    /// nothing ahead of it, `formField` builds the parse and draining to the last
    /// field is what consumed the uploads — so `files()` afterwards is refused
    /// rather than answered empty, which is all a drained walk could say.
    // covers: Core\Request::formField
    // covers: Core\Request::formFields
    #[test]
    fn post_reads_the_fields_a_files_walk_buffered() {
        let mut walked = uploading("multipart/form-data; boundary=X", Some(Chunks::of(MIXED)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut walked, &[])
            .expect("a request that declared a multipart body can be walked");
        // `parts_of` consumes the reference it is handed, as `iterate` does.
        let parts = parts_of(&mut walked, files).expect("the walk reaches the closing delimiter");
        assert_eq!(
            parts.len(),
            1,
            "one of the three parts carried a `filename`, so one of them is a file"
        );

        assert_eq!(
            field(&mut walked, "title").as_deref(),
            Some(&b"Q3 report"[..]),
            "the field written before the upload is buffered on the way past it"
        );
        assert_eq!(
            field(&mut walked, "notes"),
            None,
            "a bracketed name is `formFields`'s to read, never `formField`'s"
        );
        let nested = posted_array(&mut walked, "notes").expect("this form is readable");
        assert_eq!(
            nested.as_array().map(|values| values.count()),
            Some(1),
            "the bracket convention is `queryParameters`' over a form field too: `notes[first]` is \
             reached under `notes`, not under its whole written name"
        );
        dropped(nested);
        assert_eq!(
            field(&mut walked, "notes[first]"),
            None,
            "and the written name is a path rather than a key, so nothing answers to it whole"
        );
        assert_eq!(
            field(&mut walked, "doc"),
            None,
            "a file part is not a form field, whichever of the two members is asked"
        );

        // The other half: nothing has read this body, so `formField` claims it and
        // reads to the closing delimiter itself — the uploads drained on the
        // way, which is what makes the walk afterwards a refusal.
        let mut alone = uploading("multipart/form-data; boundary=X", Some(Chunks::of(MIXED)));
        let after = posted_array(&mut alone, "notes").expect("a form is readable without a walk");
        assert!(
            after.array_ptr().is_some(),
            "the field after the upload is answered whether or not a walk went first"
        );
        dropped(after);
        assert!(
            nvs_runtime::call(nvs_core_request_files::HELPER, &mut alone, &[]).is_err(),
            "reading to the last field consumed the parts, so the walk is refused rather than \
             answered empty"
        );
    }

    /// A urlencoded body is the other half of what `formField()` reads, and it is
    /// read **once**: the body is a stream that can be pulled a single time,
    /// while the member answers one named field per call.
    ///
    /// Asserted by asking twice with a different field in between, because a
    /// member that re-read the supplier prints correctly on its first call and
    /// answers `null` on its third for a field the peer plainly sent.
    #[test]
    fn a_urlencoded_body_is_read_once_and_answers_every_call() {
        let mut submitting = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[
                b"title=Q3+report&note",
                b"s=after%20the%20file",
            ])),
        );
        assert_eq!(
            field(&mut submitting, "title").as_deref(),
            Some(&b"Q3 report"[..]),
            "`+` is a space in a form value, and a chunk boundary is the wire's rather than a \
             field's"
        );
        assert_eq!(
            field(&mut submitting, "notes").as_deref(),
            Some(&b"after the file"[..]),
            "a field split across two pulls is one field"
        );
        assert_eq!(
            field(&mut submitting, "title").as_deref(),
            Some(&b"Q3 report"[..]),
            "and the third call reads the same body the first one held"
        );
        assert_eq!(
            field(&mut submitting, "absent"),
            None,
            "a field the form did not carry is `null`, which is the one empty answer this member \
             owes"
        );
    }

    /// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`'s charge, named on both sides: a submitted form is bytes
    /// parsed into memory, so it is bounded by `[limits] request_body` — the
    /// same directive, and the same buffer, `body()` is bounded by.
    ///
    /// `crate::multipart`'s `a_field_part_is_buffered_against_the_in_memory_bound`
    /// asserts the multipart half at the parse. This is the half that has no
    /// parse in front of it, and the one where the member could have grown a
    /// cap of its own.
    ///
    /// The context sets the directive to [`SMALL_REQUEST_BODY`], so the form
    /// at the cap is small.
    #[test]
    fn a_urlencoded_form_is_bounded_by_the_directive_a_body_is() {
        let cap = SMALL_REQUEST_BODY;
        let posting = |form: &str| {
            with_small_request_body(uploading(
                "application/x-www-form-urlencoded",
                Some(Chunks::of(&[form.as_bytes()])),
            ))
        };
        let written = "title=".len();
        let last = format!("title={}", "x".repeat(cap - written));
        let mut inside = posting(&last);
        assert_eq!(
            field(&mut inside, "title").map(|value| value.len()),
            Some(cap - written),
            "a form of exactly the cap is read, so the bound is not one byte early"
        );

        let over = format!("{last}x");
        let mut outside = posting(&over);
        assert!(
            posted(&mut outside, "title").is_err(),
            "and one byte past it is refused before the copy, so the bound is not one byte late"
        );
    }

    /// `Core\Request::body()` on `ctx` as bytes, with the answer released the
    /// way a compiled call site releases it.
    fn read_body(ctx: &mut Ctx) -> Result<Vec<u8>, i32> {
        let answered = nvs_runtime::call(nvs_core_request_body::HELPER, ctx, &[])?;
        let read = answered
            .as_text()
            .map(|text| text.as_bytes().to_vec())
            .expect("`body()` answers a string");
        dropped(answered);
        Ok(read)
    }

    /// `Core\Request::bytes()` on `ctx`, with the answer released the way a
    /// compiled call site releases it.
    ///
    /// [`Value::as_bytes`] and not a reader spanning both payload shapes: the
    /// tag is half of what this member answers, so one that spanned them would
    /// pass a `string` through.
    fn read_bytes(ctx: &mut Ctx) -> Result<Vec<u8>, i32> {
        let answered = nvs_runtime::call(nvs_core_request_bytes::HELPER, ctx, &[])?;
        let read = answered
            .as_bytes()
            .map(<[u8]>::to_vec)
            .expect("`bytes()` answers a `bytes`");
        dropped(answered);
        Ok(read)
    }

    /// The two readings of one body are one hold —
    /// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`
    /// asked of the pair that differ only in what they promise about encoding.
    ///
    /// The octets are not UTF-8, which is what makes the halves separable: a
    /// `string` holds valid UTF-8 for its whole lifetime
    /// (`rule:types/string-is-utf8`), so `body()` has nothing to answer with and
    /// refuses, while `bytes()` answers the very octets it refused over — out
    /// of the same allocation, which is what the pointer below asserts and what
    /// a member taking its own copy would fail.
    #[test]
    fn request_bytes_and_body_share_one_hold_and_bytes_never_copies_it_twice() {
        const BINARY: &[&[u8]] = &[&[0x89, b'P', b'N', b'G'], &[0x0d, 0x0a, 0xff, 0x00]];
        let whole: Vec<u8> = BINARY.concat();

        let mut arrived = answering(Some(Chunks::of(BINARY)));
        assert_eq!(
            read_bytes(&mut arrived).expect("a binary body is what this member is for"),
            whole,
            "the body arrives whole, chunk boundary and NUL included"
        );
        let held = arrived
            .inbound()
            .expect("this context answers a request")
            .held_body()
            .expect("the first reading fills the hold")
            .as_ptr();
        assert_eq!(
            read_bytes(&mut arrived).expect("a buffering reader may follow itself"),
            whole,
            "and a second call answers out of the hold rather than the drained wire"
        );
        assert_eq!(
            arrived
                .inbound()
                .expect("this context answers a request")
                .held_body()
                .expect("a hold, once filled, stays")
                .as_ptr(),
            held,
            "over the octets already held, and never a second copy of them"
        );
        assert!(
            read_body(&mut arrived).is_err(),
            "`body()` has no string these octets could be, so it refuses rather than repairing"
        );

        // The other order, because the hold belongs to the request rather than
        // to the reader that filled it: a UTF-8 body read as a string first is
        // the same octets read as `bytes` after.
        let mut text = answering(Some(Chunks::of(&[&b"title=Q3"[..], &b"+report"[..]])));
        let string = read_body(&mut text).expect("a UTF-8 body is a string");
        assert_eq!(
            read_bytes(&mut text).expect("and `bytes` follows any buffering reader"),
            string,
            "the two readings of one body answer one set of octets"
        );

        let mut bodiless = answering(None);
        assert_eq!(
            read_bytes(&mut bodiless).expect("a request that carried no body is still a request"),
            Vec::<u8>::new(),
            "\"the peer sent nothing\" is an answer here, exactly as it is for `body()`"
        );
    }

    /// `Core\Request::json()` on `ctx` at the default depth.
    ///
    /// The bag is passed by hand because a compiled call site is what fills in
    /// a `Const::Uint` default, and there is no call site here.
    fn read_json(ctx: &mut Ctx) -> Result<Value, i32> {
        nvs_runtime::call(
            nvs_core_request_json::HELPER,
            ctx,
            &[Value::uint(crate::json::DEFAULT_MAX_DEPTH)],
        )
    }

    /// `Reading`'s constructor, in the ABI a compiled one has: the receiver in
    /// slot 0, each parameter after it, and every reference transferred in.
    ///
    /// It writes its one parameter into the one field — which takes that
    /// reference over — and releases the receiver, which is what a compiled
    /// constructor's exit does and what leaves the object at the single
    /// reference [`nvs_runtime::construct`] hands back.
    #[expect(
        unsafe_code,
        reason = "`construct` passes the instance and one argument as live values \
                  this callee owes a release for, and the address of a live slot \
                  for the result — neither is expressible in the signature \
                  compiled code is called through"
    )]
    unsafe extern "C" fn fill_reading(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        let receiver = unsafe { *args };
        let instance = std::mem::ManuallyDrop::new(unsafe {
            NvsObj::from_raw(
                receiver
                    .obj_ptr()
                    .expect("a constructor's slot 0 is the instance it is filling"),
            )
        });
        instance.set_field(0, unsafe { *args.add(1) });
        unsafe {
            drop(OwnedValue::from_raw(receiver));
            *out = Value::null();
        }
        OK
    }

    /// The class `jsonAs<T>()` hydrates into here: one `int` field named `n`,
    /// carrying the derived JSON codec `nvs-codegen` writes in its second pass
    /// over a unit's classes.
    ///
    /// Built by hand because this crate compiles nothing: `define` gives the
    /// slot, [`nvs_runtime::ClassTable::set_codec`] the wire contract, and
    /// `set_methods` the one row [`nvs_runtime::construct`] insists on — a
    /// class with no `CONSTRUCTOR` faults there rather than decoding, so a
    /// fixture owes a native constructor of the ABI a compiled one has.
    ///
    /// The table is made once per test thread, and [`READING_CLASS`] frees it
    /// when the thread ends: a descriptor's *address* is its identity and it
    /// must outlive every instance made from it, which is `NvsObj::new`'s
    /// obligation, and every test releases its instances before it returns.
    fn reading_class() -> *const ClassDesc {
        READING_CLASS.with(|(table, id)| table.desc(*id))
    }

    thread_local! {
        /// The table [`reading_class`] reads, with its class, freed when the
        /// test thread ends.
        static READING_CLASS: (Box<ClassTable>, nvs_runtime::ClassId) = reading_table();
    }

    /// The table that declares `Reading`, and its class.
    fn reading_table() -> (Box<ClassTable>, nvs_runtime::ClassId) {
        let mut table = ClassTable::new();
        let id = table.define("Reading", &["n"], &[]);
        let constructor: NvsFn = fill_reading;
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![MethodRow {
                    name: CONSTRUCTOR.into(),
                    code: constructor as *const u8,
                    arity: 1,
                    param_tags: 0,
                    param_names: Default::default(),
                    param_types: Default::default(),
                    public: true,
                    protected: false,
                    native: false,
                    param_classes: Default::default(),
                    param_checks: Default::default(),
                    is_static: false,
                    by_reference: false,
                    declaring: None,
                }],
            );
        }
        table.set_codec(
            id,
            vec![CodecField {
                key: "n".to_owned(),
                slot: 0,
                param: Some(0),
                ty: CodecTy::Int,
                element: None,
                class: None,
                cases: None,
                allowed: None,
                shape: None,
                nullable: false,
                required: true,
                default: None,
            }],
            1,
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        (Box::new(table), id)
    }

    /// `Core\Request::jsonAs<T>()` on `ctx` at the default depth, for the one
    /// `T` these tests declare.
    ///
    /// Arguments 0 and 1 are filled by hand for the reason
    /// [`nvs_core_request_json_as`] gives: `nvs_ir::lower` writes the resolved
    /// descriptor and the list flag out of the type argument, and there is no
    /// call site here.
    fn read_json_as(ctx: &mut Ctx, class: *const ClassDesc) -> Result<Value, i32> {
        #[expect(
            unsafe_code,
            reason = "each test keeps its table until the call returns"
        )]
        let class = unsafe { Value::class_desc(class) };
        nvs_runtime::call(
            nvs_core_request_json_as::HELPER,
            ctx,
            &[
                class,
                Value::bool(false),
                // The third of `crate::registry::WRITTEN_CLASS_MEMBERS`'
                // leading constants: this call site wrote a class, whose
                // contract is on the descriptor above.
                Value::null(),
                Value::uint(crate::json::DEFAULT_MAX_DEPTH),
            ],
        )
    }

    /// The `n` field of an instance [`reading_class`] describes, borrowed
    /// rather than taken: the caller still owns the reference it passed in.
    #[expect(
        unsafe_code,
        reason = "the value is an instance this frame holds a reference to, so \
                  the handle borrowed from it cannot outlive the allocation"
    )]
    fn field_n(instance: Value) -> i64 {
        let object = std::mem::ManuallyDrop::new(unsafe {
            NvsObj::from_raw(
                instance
                    .obj_ptr()
                    .expect("`jsonAs()` answers an instance of the class it was given"),
            )
        });
        object
            .field(0)
            .as_int()
            .expect("`n` is declared `int`, so the decode produced one")
    }

    /// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`'s
    /// buffering half: a reader that keeps what it read leaves a hold, and the
    /// next reader answers out of that hold rather than off a wire that is
    /// drained by then. Asked in both directions and over both kinds of body,
    /// because a member that answered out of its own memory would pass the
    /// direction it was written for and fail the other.
    ///
    /// **The multipart direction is the one that could pass by accident.**
    /// `formField()` after `body()` finds a wire with nothing left on it, so a
    /// member that parsed the wire regardless would answer a form with no
    /// fields in it — a plausible empty answer about fields the peer did send,
    /// which is the failure this whole rule is written against. What makes it
    /// answer is that the parse reads the hold, which is
    /// [`nvs_runtime::Inbound::parts_mut`]'s choice and not this member's.
    #[test]
    fn a_buffering_reader_may_follow_another_buffering_reader() {
        let mut whole_then_form = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[b"title=Q3+report"])),
        );
        assert_eq!(
            read_body(&mut whole_then_form).expect("a request that carried a body can be read"),
            b"title=Q3+report".to_vec(),
            "the first reader pulls the body off the wire"
        );
        assert_eq!(
            field(&mut whole_then_form, "title").as_deref(),
            Some(&b"Q3 report"[..]),
            "and `formField` after it parses the octets that reading held"
        );

        let mut form_then_whole = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[b"title=Q3+report"])),
        );
        assert_eq!(
            field(&mut form_then_whole, "title").as_deref(),
            Some(&b"Q3 report"[..]),
            "the same two readings the other way round: `formField` is the one that pulls"
        );
        assert_eq!(
            read_body(&mut form_then_whole).expect("a buffering reader may follow another"),
            b"title=Q3+report".to_vec(),
            "and `body` answers the octets rather than the form they parsed to"
        );

        let mut parted = uploading("multipart/form-data; boundary=X", Some(Chunks::of(MIXED)));
        let whole = read_body(&mut parted).expect("a multipart body is a body like any other");
        assert!(
            whole.ends_with(b"--X--\r\n"),
            "`body` hands a multipart body over uninterpreted, closing delimiter and all"
        );
        assert_eq!(
            field(&mut parted, "title").as_deref(),
            Some(&b"Q3 report"[..]),
            "and `formField` parses the hold, where parsing the drained wire would answer nothing"
        );
        let after = posted_array(&mut parted, "notes").expect("this form is readable");
        assert!(
            after.array_ptr().is_some(),
            "to the closing delimiter, so the field written after the file is answered too"
        );
        dropped(after);
    }

    /// `body()` is idempotent, which is the buffering half asked of one member
    /// against itself — the case a claim that refused every second reading got
    /// wrong while the members that read a body were three.
    ///
    /// The bodiless request is what says the rule is about the *reading*: the
    /// second call answers the same empty string rather than refusing, and a
    /// member that reported "already read" there would be refusing a program
    /// the one answer that is certainly true.
    #[test]
    fn body_answers_the_same_octets_on_every_call() {
        let mut twice = answering(Some(Chunks::of(&[
            &b"a body"[..],
            &b" that arrived in two chunks"[..],
        ])));
        let first = read_body(&mut twice).expect("a request that carried a body can be read");
        assert_eq!(first, b"a body that arrived in two chunks".to_vec());
        assert_eq!(
            read_body(&mut twice).expect("a reader that held what it read may read it again"),
            first,
            "the second call answers out of the hold, and the wire is not pulled twice"
        );

        let mut bodiless = answering(None);
        assert_eq!(
            read_body(&mut bodiless).expect("a request that carried no body is still a request"),
            Vec::<u8>::new()
        );
        assert_eq!(
            read_body(&mut bodiless).expect("and an empty body is held like any other"),
            Vec::<u8>::new(),
            "\"the peer sent nothing\" is an answer this member repeats rather than withdraws"
        );
    }

    /// An absent body and an empty one are one fact — the peer sent no bytes —
    /// and no bytes are not a JSON document, so `json` refuses both with the
    /// `ParseError` a malformed body raises.
    ///
    /// `null` is the answer it must never give: `mixed` cannot tell "no body"
    /// from a body holding the document `null`, so answering one for the other
    /// is the ambiguity `rule:errors/ambiguous-input-refused` exists to refuse.
    /// `LogicError` is the other wrong class and the worse one — a peer that
    /// sends nothing would then be making this program report its own defect.
    #[test]
    fn an_absent_or_empty_body_is_a_parse_error_for_json() {
        let mut bodiless = answering(None);
        assert!(
            read_json(&mut bodiless).is_err(),
            "a request that carried no body carries no document either"
        );

        let mut empty = answering(Some(Chunks::of(&[&b""[..]])));
        assert!(
            read_json(&mut empty).is_err(),
            "and a body of no bytes is the same fact arriving the other way"
        );
        assert_eq!(
            read_body(&mut empty).expect("the refusal is the decode, not a claim on the body"),
            Vec::<u8>::new(),
            "which is where the two members part: the octets are answerable and \
             the document is not"
        );
    }

    /// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`'s
    /// `json()` row: the member keeps the document it decoded, so a later call
    /// asking the same question is handed that value rather than a second parse
    /// of octets nothing has changed.
    ///
    /// Asserted on the array's **identity**, because a re-decode answers a
    /// document that compares equal and is a different allocation — which is
    /// the whole of what the hold buys and the one thing an equality assertion
    /// could not see. The depth is asked in the middle for the same reason it
    /// is part of the hold: the bag is the call's, so a cap this document is
    /// past is refused with a hold sitting here decoded at another one, and the
    /// default-depth reading after it still answers out of that hold.
    // covers: Core\Request::json
    #[test]
    fn json_decodes_the_body_and_the_second_call_answers_the_held_value() {
        let mut ctx = answering(Some(Chunks::of(&[&b"{\"n\":[1,2]}"[..]])));

        let first = read_json(&mut ctx).expect("the body is one JSON document");
        let held = first
            .array_ptr()
            .expect("a JSON object decodes to an array");
        let second = read_json(&mut ctx).expect("a second call answers out of the hold");
        assert_eq!(
            second.array_ptr(),
            Some(held),
            "the second call is handed the document the first one decoded"
        );

        let deep = nvs_runtime::call(nvs_core_request_json::HELPER, &mut ctx, &[Value::uint(2)]);
        assert!(
            deep.is_err(),
            "the list under `n` sits at depth 3, so a cap of 2 refuses this document"
        );
        let third = read_json(&mut ctx).expect("and the default depth answers as it did");
        assert_eq!(
            third.array_ptr(),
            Some(held),
            "out of the hold the refused call left alone"
        );

        dropped(first);
        dropped(second);
        dropped(third);
    }

    /// The declared `Content-Type` is not consulted, in either direction.
    ///
    /// `formField()`'s reasoning, inherited: what a peer wrote in a header is not
    /// what decides what a body is. Asked both ways round because a gate on
    /// the type fails only one of them — a mislabelled but valid document
    /// would be unreadable, and a malformed one wearing the right label would
    /// still have to throw.
    #[test]
    fn json_ignores_the_content_type_the_peer_declared() {
        let mut mislabelled = uploading("text/plain", Some(Chunks::of(&[&b"{\"n\":1}"[..]])));
        let document =
            read_json(&mut mislabelled).expect("a document is read whatever the peer called it");
        assert!(
            document.array_ptr().is_some(),
            "a JSON object decodes to the one array type, as `Core\\Json::decode` builds it"
        );
        dropped(document);

        let mut labelled = uploading(
            "application/json",
            Some(Chunks::of(&[&b"not a document"[..]])),
        );
        assert!(
            read_json(&mut labelled).is_err(),
            "and the header makes no document out of bytes that are not one"
        );
    }

    /// `jsonAs<T>()` answers an instance of the type the call site named, and a
    /// second call answers a **different** one.
    ///
    /// The identity assertion is the whole of what separates the pair. `json()`
    /// keeps what it decoded because a document is arrays and scalars and an
    /// array is copy-on-write, so a second holder can see no writes the first
    /// one made; `decodeAs` builds objects, which are not, so two callers handed
    /// one instance would each read the other's mutations. So `jsonAs<T>()`
    /// keeps nothing and hydrates the held octets again, and what a second call
    /// answers is equal and a different allocation — which is the one thing an
    /// equality assertion could not see.
    // covers: Core\Request::jsonAs
    #[test]
    fn json_as_hydrates_a_declared_type_and_never_shares_an_object() {
        let class = reading_class();
        let mut ctx = answering(Some(Chunks::of(&[&b"{\"n\":7}"[..]])));

        let first = read_json_as(&mut ctx, class).expect("the body is one JSON document");
        assert_eq!(
            field_n(first),
            7,
            "the field is filled out of the document's key of the same name"
        );

        let second = read_json_as(&mut ctx, class)
            .expect("the octets are held, so a second call reads them again");
        assert_eq!(field_n(second), 7, "answering the same document");
        assert_ne!(
            second.obj_ptr(),
            first.obj_ptr(),
            "and answering it as a second object, because an instance is never shared"
        );

        dropped(first);
        dropped(second);
    }

    /// `jsonAs<T>()` compares the stack against the request's soft limit at the
    /// object it enters, and throws a catchable recursion error there; the
    /// refusal leaves the held body where it was.
    ///
    /// The walk is native from the first object to the deepest, so a compiled
    /// prologue is not on the way down to compare anything: a chain of objects
    /// inside `maximumDepth` would otherwise run past the floor. Arming the soft
    /// address above every frame of this thread is what makes the one object
    /// here deep enough, and re-arming the original pair is what shows the
    /// octets were not consumed by the refusal.
    // covers: Core\Request::jsonAs
    #[test]
    fn json_as_throws_at_the_stack_limit_and_keeps_the_body() {
        let class = reading_class();
        let mut ctx = answering(Some(Chunks::of(&[&b"{\"n\":7}"[..]])));
        let (_, floor) = ctx.stack_bounds();

        ctx.arm_stack_limit(usize::MAX, nvs_runtime::STACK_RESERVE);
        assert!(
            read_json_as(&mut ctx, class).is_err(),
            "an object entered below the soft address is refused"
        );
        assert_eq!(
            ctx.take_pending().as_deref(),
            Some("the call stack is too deep"),
            "with the sentence compiled code throws at the same limit"
        );

        ctx.arm_stack_limit(floor, 0);
        let hydrated = read_json_as(&mut ctx, class)
            .expect("the refusal read nothing off the wire, so the body is still held");
        assert_eq!(field_n(hydrated), 7);
        dropped(hydrated);
    }

    /// The message a bad body is refused with when it is read into arrays
    /// first and then hydrated: the two calls `jsonAs<T>()` made before it read
    /// its text against `T` in one pass, kept here as the reference that pass
    /// must match.
    fn refused_through_arrays(class: *const ClassDesc, text: &str, max: u32) -> String {
        let lists = crate::json::Lists::default();
        let document = match crate::json::read_marked(text, max, &lists) {
            Ok(document) => document,
            Err(why) => return format!("Core\\Request::jsonAs(): {why}"),
        };
        let mut ctx = Ctx::buffered();
        #[expect(
            unsafe_code,
            reason = "the test thread keeps `reading_class`'s table until it ends, so the \
                      descriptor outlives the call, there is no contract, and `document` \
                      is the one reference `read_marked` made"
        )]
        let fault = unsafe {
            crate::json::hydrate(
                &mut ctx,
                class,
                None,
                document,
                false,
                crate::json::Reading::Wire(&lists),
                "Core\\Request::jsonAs",
            )
        }
        .expect_err("every body this is asked about is a bad one");
        fault_message(fault)
    }

    /// The message a bad body is refused with by the one pass `jsonAs<T>()`
    /// reads its text in: `crate::json::decode_as`.
    ///
    /// The fault is read here and not off a context, because a context with
    /// no program behind it has no `ParseError` class to build, so its pending
    /// message is empty for either route.
    fn refused_in_one_pass(class: *const ClassDesc, text: &str, max: u32) -> String {
        let mut ctx = Ctx::buffered();
        #[expect(
            unsafe_code,
            reason = "the test thread keeps `reading_class`'s table until it ends, so the \
                      descriptor outlives the call, and there is no contract"
        )]
        let fault = unsafe {
            crate::json::decode_as(
                &mut ctx,
                class,
                None,
                text,
                max,
                false,
                "Core\\Request::jsonAs",
            )
        }
        .expect_err("every body this is asked about is a bad one");
        fault_message(fault)
    }

    /// A thrown fault's message, with any slots it carries freed.
    fn fault_message(fault: Fault) -> String {
        match fault {
            Fault::Thrown(_, message) => message.into_owned(),
            Fault::ThrownWithSlots(_, message, slots) => {
                for (_, value) in slots {
                    dropped(value);
                }
                message.into_owned()
            }
            other => panic!("a bad body is a thrown error, not {other:?}"),
        }
    }

    /// `jsonAs<T>()` reads its body in `decodeAs`'s one pass, and every bad
    /// body throws the message it threw when it read the body into arrays and
    /// hydrated those: past the depth, a key written twice (declared and not),
    /// a value of the wrong type, a missing property, a list where an object
    /// is expected, and text after the document.
    ///
    /// An integer out of range is the one exception. The array path's untyped
    /// reader throws it as a syntax error, and the one pass reports it as the
    /// `int` property's issue, as every typed decode does.
    // covers: Core\Request::jsonAs
    #[test]
    fn json_as_refuses_each_bad_body_with_the_message_the_array_path_gave() {
        let class = reading_class();
        let max = 3;
        for text in [
            r#"{"n":9223372036854775808}"#,
            r#"{"n":18446744073709551616}"#,
        ] {
            assert_eq!(
                refused_in_one_pass(class, text, max),
                "Core\\Request::jsonAs(): 1 value(s) of `Reading` did not match",
                "{text}"
            );
        }
        for text in [
            r#"{"n":1,"x":[[[1]]]}"#,
            r#"{"n":1,"n":2}"#,
            r#"{"n":1,"x":1,"x":2}"#,
            r#"{"n":"7"}"#,
            r#"{"n":7.5}"#,
            "{}",
            r#"[{"n":1}]"#,
            r#"{"n":1} x"#,
        ] {
            let mut ctx = answering(Some(Chunks::of(&[text.as_bytes()])));
            #[expect(unsafe_code, reason = "this test keeps its table until it returns")]
            let written = unsafe { Value::class_desc(class) };
            let answer = nvs_runtime::call(
                nvs_core_request_json_as::HELPER,
                &mut ctx,
                &[
                    written,
                    Value::bool(false),
                    Value::null(),
                    Value::uint(u64::from(max)),
                ],
            );
            assert!(answer.is_err(), "{text} is not a `Reading`");
            assert_eq!(
                refused_in_one_pass(class, text, max),
                refused_through_arrays(class, text, max),
                "{text}"
            );
        }
    }

    /// One reading of one body answers both members, in either order.
    ///
    /// Both are buffering readers under
    /// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`,
    /// so either may follow the other over a wire the first one drained. Asked
    /// both ways round because the two leave different holds — `json()` keeps
    /// its decoded document as well as the octets, `jsonAs<T>()` keeps only the
    /// octets — and a member answering out of its own hold alone would pass the
    /// direction it was written for and fail the other.
    #[test]
    fn json_and_json_as_share_one_reading_of_one_body() {
        let class = reading_class();

        let mut document_first = answering(Some(Chunks::of(&[&b"{\"n\":7}"[..]])));
        let document = read_json(&mut document_first).expect("the body is one JSON document");
        assert!(
            document.array_ptr().is_some(),
            "a JSON object decodes to the one array type"
        );
        let hydrated = read_json_as(&mut document_first, class)
            .expect("the octets the first reader held are what the second one hydrates");
        assert_eq!(
            field_n(hydrated),
            7,
            "out of the body `json()` had already read"
        );
        dropped(document);
        dropped(hydrated);

        let mut instance_first = answering(Some(Chunks::of(&[&b"{\"n\":7}"[..]])));
        let instance =
            read_json_as(&mut instance_first, class).expect("the body is one JSON document");
        assert_eq!(field_n(instance), 7, "hydrated off the wire this time");
        let decoded = read_json(&mut instance_first)
            .expect("and the octets that hydration read are still held for the document reader");
        assert!(
            decoded.array_ptr().is_some(),
            "which answers the same body as the array `decode` builds"
        );
        dropped(instance);
        dropped(decoded);
    }

    /// The streaming half: a reader that hands the octets over as they arrive
    /// keeps none of them, so it is the only reader of the body it read and
    /// every later one is refused rather than answered empty.
    ///
    /// Asked of each of the four members after `bodyStream`, including
    /// `bodyStream` itself, because what is refused is not a *kind* — the
    /// buffering readers may follow each other all day, and it is the streamed
    /// body that has nothing left in it.
    ///
    /// A `files()` walk is the same reader with the one difference
    /// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` makes: it
    /// buffers the non-file fields on its way past, so `formField` after it reads
    /// those — [`post_reads_the_fields_a_files_walk_buffered`] — while `body`
    /// is refused, the hold carrying the fields and never the octets.
    #[test]
    fn a_streaming_reader_refuses_every_later_reader() {
        let mut streamed = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[b"title=Q3+report"])),
        );
        let chunks = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut streamed, &[])
            .expect("naming the walk cannot fail on a request that carried a body");
        dropped(chunks);
        assert!(
            posted(&mut streamed, "title").is_err(),
            "naming that walk is the reading, whether or not a chunk was pulled"
        );
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut streamed, &[]).is_err(),
            "and the octets are gone, so the reader that copies them out is refused"
        );
        assert!(
            nvs_runtime::call(nvs_core_request_files::HELPER, &mut streamed, &[]).is_err(),
            "as is the other reader that needs the wire"
        );
        assert!(
            nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut streamed, &[]).is_err(),
            "including a second walk of its own, which is a later reader like any other"
        );

        let mut walking = uploading("multipart/form-data; boundary=X", Some(Chunks::of(UPLOAD)));
        let files = nvs_runtime::call(nvs_core_request_files::HELPER, &mut walking, &[])
            .expect("a request that declared a multipart body can be walked");
        dropped(files);
        assert!(
            nvs_runtime::call(nvs_core_request_body::HELPER, &mut walking, &[]).is_err(),
            "what a walk holds is the fields it buffered, so the whole-body reader is refused"
        );
        assert!(
            nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut walking, &[]).is_err(),
            "and the wire it walked is not there to be walked again"
        );
    }

    /// A urlencoded body is percent-escaped ASCII by construction, so a raw
    /// octet outside UTF-8 in one is a body that is not what it claims to be —
    /// refused whole under `rule:errors/ambiguous-input-refused` rather than
    /// repaired into a field the peer never sent.
    #[test]
    fn a_body_that_is_not_text_holds_no_urlencoded_form() {
        let mut binary = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[b"title=\xff\xfe"])),
        );
        assert!(
            posted(&mut binary, "title").is_err(),
            "a body that is not text holds no urlencoded form, and replacing the octets it \
             cannot read would answer a field that was never sent"
        );
    }

    /// The shape both request wrappers hydrate into here — `n: int` and
    /// `title: string`, in the slot order a written shape's fields take.
    ///
    /// A shape rather than a named class, because that is what a request call
    /// site writes: `formFieldsAs<{ n: int, title: string }>()` resolves to a
    /// synthesized descriptor and the [`ShapeCodec`] beside it. A shape
    /// declares no constructor, so unlike [`reading_class`] there is no
    /// `set_methods` — `crate::json` writes a shape's slots directly rather
    /// than reaching [`nvs_runtime::construct`].
    ///
    /// **`n` is `int` on purpose.** A form carries text and nothing else, so a
    /// non-text field is what separates the two readings `crate::json::Reading`
    /// forks between: `Reading::Values` converts per field through
    /// `rule:types/conversion`'s table, and the wire reading would refuse the
    /// same field for not being a number already.
    ///
    /// The table is made once per test thread, and [`SUBMITTED_SHAPE`] frees it
    /// when the thread ends, for [`reading_class`]'s reason.
    fn submitted_shape() -> (*const ClassDesc, *const ShapeCodec) {
        SUBMITTED_SHAPE.with(|(table, id, shape)| (table.desc(*id), *shape))
    }

    thread_local! {
        /// The table [`submitted_shape`] reads, with its class and its codec,
        /// freed when the test thread ends.
        static SUBMITTED_SHAPE: (Box<ClassTable>, nvs_runtime::ClassId, *const ShapeCodec) =
            submitted_table();
    }

    /// The table that declares `{ n: int, title: string }`, its class and its
    /// codec.
    fn submitted_table() -> (Box<ClassTable>, nvs_runtime::ClassId, *const ShapeCodec) {
        let names = ["n", "title"];
        let mut table = ClassTable::new();
        // `nvs_runtime::ClassDesc::is_shape` reads exactly this prefix, and `$`
        // cannot start a Novis identifier, so no declared class collides.
        let id = table.define(format!("$shape{{{}}}", names.join(",")), &names, &[]);
        let codec = vec![
            CodecField {
                key: "n".to_owned(),
                slot: 0,
                param: Some(0),
                ty: CodecTy::Int,
                element: None,
                class: None,
                cases: None,
                allowed: None,
                shape: None,
                nullable: false,
                required: true,
                default: None,
            },
            CodecField {
                key: "title".to_owned(),
                slot: 1,
                param: Some(1),
                ty: CodecTy::Str,
                element: None,
                class: None,
                cases: None,
                allowed: None,
                shape: None,
                nullable: false,
                required: true,
                default: None,
            },
        ];
        // One entry per field, null throughout: neither of these names a class
        // or a nested contract, which is all the two vectors are read for.
        let classes = vec![std::ptr::null(); codec.len()];
        let shapes = vec![std::ptr::null(); codec.len()];
        let shape = table.define_shape_codec(codec, classes, shapes);
        (Box::new(table), id, shape)
    }

    /// `Core\Request::formFieldsAs<T>({ name?: string })` at the ABI a compiled call
    /// site gives it: [`crate::registry::WRITTEN_CLASS_MEMBERS`] writes the
    /// descriptor, the `array<...>` flag and the wire contract ahead of the one
    /// declared option, so the helper's arity is three more than the row's.
    ///
    /// `name` is built and released here, the way [`posted`] does it: an
    /// argument is borrowed by the member and freed by the call site.
    fn read_post_as(
        ctx: &mut Ctx,
        shape: (*const ClassDesc, *const ShapeCodec),
        name: Option<&str>,
    ) -> Result<Value, i32> {
        shaped_read(nvs_core_request_form_fields_as::HELPER, ctx, shape, name)
    }

    /// [`read_post_as`]'s member over the query string instead of the body, at
    /// the same ABI, because the two differ in which set they parsed and in
    /// nothing after it.
    fn read_query_as(
        ctx: &mut Ctx,
        shape: (*const ClassDesc, *const ShapeCodec),
        name: Option<&str>,
    ) -> Result<Value, i32> {
        shaped_read(
            nvs_core_request_query_parameters_as::HELPER,
            ctx,
            shape,
            name,
        )
    }

    /// What the two above share, written once so a difference between them is
    /// the member and never the driver.
    fn shaped_read(
        member: nvs_runtime::Helper,
        ctx: &mut Ctx,
        shape: (*const ClassDesc, *const ShapeCodec),
        name: Option<&str>,
    ) -> Result<Value, i32> {
        let named = name.map_or_else(Value::null, Value::text);
        #[expect(
            unsafe_code,
            reason = "each test keeps its table until the call returns"
        )]
        let (class, codec) = unsafe { (Value::class_desc(shape.0), Value::shape_codec(shape.1)) };
        let answered = nvs_runtime::call(member, ctx, &[class, Value::bool(false), codec, named]);
        if name.is_some() {
            dropped(named);
        }
        answered
    }

    /// The two fields of an instance [`submitted_shape`] describes, read back
    /// as an assertion wants them and borrowed rather than taken: the caller
    /// still owns the reference it passed in.
    #[expect(
        unsafe_code,
        reason = "the value is an instance this frame holds a reference to, so \
                  the handles borrowed from it cannot outlive the allocation"
    )]
    fn submitted(instance: Value) -> (i64, String) {
        let object = std::mem::ManuallyDrop::new(unsafe {
            NvsObj::from_raw(
                instance
                    .obj_ptr()
                    .expect("a shaped read answers an instance of the shape it was given"),
            )
        });
        let n = object
            .field(0)
            .as_int()
            .expect("`n` is declared `int`, so the hydration produced one");
        let title = object.field(1);
        let title = title
            .as_str_bytes()
            .expect("`title` is declared `string`, so the hydration produced one");
        (
            n,
            String::from_utf8(title.to_vec()).expect("a test's own literals are UTF-8"),
        )
    }

    /// A context answering a `GET` whose request line carried `query` and
    /// nothing else — [`uploading`]'s counterpart for the member that reads
    /// what is above the body rather than what is in it.
    fn asking(query: &str) -> Ctx {
        let mut ctx = Ctx::buffered();
        ctx.set_inbound(Inbound::new("GET", "/", query));
        ctx
    }

    /// A submitted form read as the type the call site wrote: every field the
    /// shape names is filled from the form field of that name, converted where
    /// the shape asked for something a form cannot carry.
    ///
    /// `n` is the half that could not pass by accident. The body says `n=7` and
    /// means the three bytes `"7"`, so a field reaching an `int` is
    /// `crate::json::Reading::Values` converting it through
    /// `rule:types/conversion`'s table — the fork `formFieldsAs` picks over the wire
    /// reading `jsonAs` picks, and the one thing the member adds to
    /// `Core\Arr::shapeAs` beyond finding the array.
    ///
    /// The form also carries a field the shape does not name, which the
    /// hydration walks past: that is `Core\Arr::shapeAs`'s rule and
    /// `a_key_the_shape_does_not_name_is_left_behind` is where it is pinned, so
    /// what this asserts is only that reading a form through the boundary does
    /// not acquire a stricter one.
    // covers: Core\Request::formFieldsAs
    #[test]
    fn post_as_hydrates_the_whole_form_into_the_shape_it_was_given() {
        let shape = submitted_shape();
        let mut ctx = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[b"n=7&title=report&unnamed=sent+anyway"])),
        );

        let instance = read_post_as(&mut ctx, shape, None)
            .expect("a form carrying every field the shape requires hydrates");
        assert_eq!(
            submitted(instance),
            (7, "report".to_owned()),
            "each field is filled from the form field of its own name, the `int` one \
             through the conversion table"
        );
        dropped(instance);
    }

    /// The `name` option reads one bracket subtree instead of the whole
    /// parameter set — `rule:core-api/shape-rules` R15's one signature rather
    /// than a second member.
    ///
    /// The form carries `n` and `title` **twice**: once at the top level and
    /// once under `user`, with different values. A member that ignored the name
    /// and hydrated the whole set would answer plausibly — two filled fields of
    /// the right types — so the values are what separates the two readings, and
    /// the subtree's are the ones asserted.
    // covers: Core\Request::formFieldsAs
    #[test]
    fn post_as_with_a_name_hydrates_one_bracket_subtree() {
        let shape = submitted_shape();
        let mut ctx = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[
                b"n=1&title=whole&user[n]=7&user[title]=subtree",
            ])),
        );

        let instance = read_post_as(&mut ctx, shape, Some("user"))
            .expect("the named subtree is a set of fields, so it hydrates like any other");
        assert_eq!(
            submitted(instance),
            (7, "subtree".to_owned()),
            "the fields under `user[...]` are what the name reached, and the top-level \
             pair of the same names is not what was asked for"
        );
        dropped(instance);
    }

    /// `queryParametersAs` is the same member over the query string, so the assertion is
    /// that the two **agree** rather than what either one answered.
    ///
    /// One text is put on the wire twice — once as a request line's query and
    /// once as a urlencoded body — and both readings are asked for the same
    /// shape. A wrapper that grew its own parse, its own bracket walk or its
    /// own conversion fork would still look right on its own line and fail
    /// here, which is what a second copy of the first test could not see.
    // covers: Core\Request::queryParametersAs
    // covers: Core\Request::formFieldsAs
    #[test]
    fn query_as_reads_the_query_string_the_same_way() {
        let shape = submitted_shape();
        let submission = "n=7&title=report&user[n]=1&user[title]=subtree";

        let mut queried = asking(submission);
        let mut posted_to = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[submission.as_bytes()])),
        );

        let from_query = read_query_as(&mut queried, shape, None)
            .expect("the query string holds every field the shape requires");
        let from_body =
            read_post_as(&mut posted_to, shape, None).expect("and so does the same text as a body");
        assert_eq!(
            submitted(from_query),
            submitted(from_body),
            "one text read two ways answers one set of fields"
        );
        dropped(from_query);
        dropped(from_body);

        let mut queried_subtree = asking(submission);
        let named = read_query_as(&mut queried_subtree, shape, Some("user"))
            .expect("the query string's bracket convention is the form's");
        assert_eq!(
            submitted(named),
            (1, "subtree".to_owned()),
            "down to the name reaching one subtree, which is `crate::uri::place`'s walk \
             and not either member's"
        );
        dropped(named);
    }

    /// `formFieldsAs` is a buffering reader under
    /// `rule:http-server/buffering-readers-share-the-body-and-streaming-readers-consume-it`,
    /// so it may follow another one and another one may follow it.
    ///
    /// Asked in both directions, as
    /// [`a_buffering_reader_may_follow_another_buffering_reader`] is and for
    /// its reason: the member answers out of the hold the first reader left,
    /// which is [`nvs_runtime::Inbound`]'s choice and not this member's, and a
    /// member reading its own memory instead would pass the direction it was
    /// written for and fail the other. The direction that could pass by
    /// accident is the second — `formField()` after `formFieldsAs` finds a wire with
    /// nothing left on it, and a parse of that wire answers a form with no
    /// fields in it rather than failing.
    #[test]
    fn post_as_may_follow_another_buffering_reader() {
        let shape = submitted_shape();

        let mut octets_first = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[b"n=7&title=report"])),
        );
        assert_eq!(
            read_body(&mut octets_first).expect("a request that carried a body can be read"),
            b"n=7&title=report".to_vec(),
            "the first reader pulls the body off the wire and keeps it"
        );
        let after_octets = read_post_as(&mut octets_first, shape, None)
            .expect("and the shaped read parses the held octets rather than the drained wire");
        assert_eq!(submitted(after_octets), (7, "report".to_owned()));
        dropped(after_octets);

        let mut shaped_first = uploading(
            "application/x-www-form-urlencoded",
            Some(Chunks::of(&[b"n=7&title=report"])),
        );
        let hydrated = read_post_as(&mut shaped_first, shape, None)
            .expect("the shaped read is the one that pulls the body this time");
        assert_eq!(submitted(hydrated), (7, "report".to_owned()));
        dropped(hydrated);
        assert_eq!(
            field(&mut shaped_first, "title").as_deref(),
            Some(&b"report"[..]),
            "and the field reader after it answers the fields the peer sent, not the \
             empty form a re-parse of the drained wire would find"
        );
    }

    /// The streaming half of the same rule: a reader that handed the octets
    /// over as they arrived kept none of them, so `formFieldsAs` is **refused** after
    /// it rather than answered out of a drained wire.
    ///
    /// This is the failure the whole rule is written against, and the shaped
    /// read is where it would be least visible. A member that parsed the wire
    /// regardless would find a form with no fields in it and then fail for a
    /// second reason — a required field is missing — which reads as the peer
    /// having sent an incomplete form rather than as this program having
    /// already spent the body. So the refusal is asserted where the shape is
    /// satisfiable, which is what separates the two.
    ///
    /// `queryParametersAs` is asked the same question and **answers**, because the rule
    /// is about the body and the query string was never on the wire the walk
    /// consumed. A claim written over the member rather than over what it reads
    /// would refuse both.
    #[test]
    fn post_as_refuses_after_a_streaming_reader_has_consumed_the_body() {
        let shape = submitted_shape();
        // Built here rather than by [`uploading`], because the second half
        // needs a query string on the request line as well as a body under it.
        let mut inbound = Inbound::new("POST", "/", "n=1&title=query");
        inbound.push_header("content-type", b"application/x-www-form-urlencoded");
        inbound.set_body(Box::new(Chunks::of(&[b"n=7&title=report"])));
        let mut streamed = Ctx::buffered();
        streamed.set_inbound(inbound);

        let chunks = nvs_runtime::call(nvs_core_request_body_stream::HELPER, &mut streamed, &[])
            .expect("naming the walk cannot fail on a request that carried a body");
        dropped(chunks);

        assert!(
            read_post_as(&mut streamed, shape, None).is_err(),
            "the body is gone, so the form it carried is refused rather than hydrated \
             out of nothing"
        );

        let from_query = read_query_as(&mut streamed, shape, None)
            .expect("the query string is not the body, and no walk consumed it");
        assert_eq!(
            submitted(from_query),
            (1, "query".to_owned()),
            "so the member reading it answers the request line the peer sent"
        );
        dropped(from_query);
    }
}
