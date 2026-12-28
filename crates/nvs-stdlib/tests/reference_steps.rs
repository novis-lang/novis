//! The baseline of reference steps: how many refcount entries, and how many
//! of them retains, one call of each listed member takes
//! (`rule:security/a-rust-caller-owns-a-value-through-its-handle`).
//!
//! A member's hand-counted `retain` and `release` become `OwnedValue` clones
//! and drops, and the conversion must take the same steps at the same points.
//! Each row calls one member once, on its normal path or on a path that
//! throws, and pins the `refcount_calls()` and `retain_calls()` deltas of that
//! call and its status. The numbers were measured on the tree before any site
//! was converted, except in a row whose comment gives another reason for its
//! count. A row that moves names the member and both counts, and a
//! conversion that changes a count is a change in what the member does.
//!
//! Setup and cleanup sit outside the measured window, so a row counts the call
//! alone. The counters exist only under `debug_assertions`, so the test does
//! too, and none of it reads a clock (`rule:testing/bench-counters`).
#![cfg(debug_assertions)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nvs_config::resolve::{Disk, Files};
use nvs_config::tree::{CapFs, Capabilities, Setting};
use nvs_runtime::budget::{refcount_calls, retain_calls};
use nvs_runtime::{Ctx, FATAL, NvsArray, NvsFn, NvsStr, OK, OwnedValue, THROWN, Value};

/// What one call took: its refcount entries, the retains among them, and its
/// status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Steps {
    refcounts: usize,
    retains: usize,
    status: i32,
}

const fn steps(refcounts: usize, retains: usize, status: i32) -> Steps {
    Steps {
        refcounts,
        retains,
        status,
    }
}

/// One member, one path through it, and what that call takes.
struct Row {
    member: &'static str,
    path: &'static str,
    run: fn() -> Steps,
    baseline: Steps,
}

/// Adopts a value a member returned, so its drop frees it.
fn adopt(value: Value) -> OwnedValue {
    #[expect(
        unsafe_code,
        reason = "the test owns the one reference the member returned"
    )]
    // SAFETY: as above, and nothing else releases it.
    unsafe {
        OwnedValue::from_raw(value)
    }
}

/// The borrowed copies of `args`, in a member's argument slots.
fn slots<const N: usize>(args: &[OwnedValue; N]) -> [Value; N] {
    std::array::from_fn(|at| args[at].get())
}

/// Runs `call` and returns the steps it took. A result is freed and a pending
/// throw or fatal is cleared after the window closes.
fn measure(ctx: &mut Ctx, call: impl FnOnce(&mut Ctx) -> Result<Value, i32>) -> Steps {
    let (refcounts, retains) = (refcount_calls(), retain_calls());
    let result = call(ctx);
    let taken = steps(
        refcount_calls() - refcounts,
        retain_calls() - retains,
        result.map_or_else(|status| status, |_| OK),
    );
    match result {
        Ok(value) => ctx.enter(|| drop(adopt(value))),
        Err(_) => {
            let _cleared = (ctx.take_pending(), ctx.take_fatal());
        }
    }
    taken
}

/// Calls a member outside the window, and owns its result.
fn made(ctx: &mut Ctx, call: impl FnOnce(&mut Ctx) -> Result<Value, i32>) -> OwnedValue {
    adopt(call(ctx).unwrap_or_else(|status| {
        panic!(
            "setup failed with status {status}: {:?}",
            ctx.take_pending()
        )
    }))
}

/// The `Core` member linked as `symbol`, for a module the crate keeps private.
fn member(symbol: &str) -> NvsFn {
    let (_, code) = nvs_stdlib::symbols()
        .into_iter()
        .find(|(name, _)| *name == symbol)
        .unwrap_or_else(|| panic!("no `Core` member is linked as {symbol}"));
    #[expect(
        unsafe_code,
        reason = "every `Core` member is linked with the one helper signature"
    )]
    // SAFETY: as above.
    unsafe {
        std::mem::transmute::<*const u8, NvsFn>(code)
    }
}

/// Calls the member linked as `symbol` with its whole argument list.
fn call_symbol(symbol: &str, ctx: &mut Ctx, args: &[Value]) -> Result<Value, i32> {
    let function = member(symbol);
    #[expect(
        unsafe_code,
        reason = "a member found by its symbol carries no arity to check"
    )]
    // SAFETY: every row passes the member's whole argument list, as its
    // declaration in `nvs-stdlib` states it.
    unsafe {
        nvs_runtime::call_unchecked(function, ctx, args)
    }
}

/// A list of strings.
fn texts(items: &[&str]) -> OwnedValue {
    let mut list = NvsArray::new();
    for item in items {
        list.append(OwnedValue::text(item).into_raw());
    }
    OwnedValue::from(list)
}

/// A context that resolves `Core` classes.
fn with_core_classes() -> Ctx {
    let mut ctx = Ctx::buffered();
    ctx.set_core_classes(nvs_stdlib::core_class_desc);
    ctx
}

/// A context serving a `GET /` whose query string is `query`.
fn with_query(query: &str) -> Ctx {
    let mut ctx = Ctx::buffered();
    ctx.set_inbound(nvs_runtime::Inbound::new("GET", "/", query));
    ctx
}

/// The canonical form of `path`, as a grant root is written.
fn canonical(path: &Path) -> PathBuf {
    Disk.canonical(path).expect("the scratch folder exists")
}

/// A CLI context granting `fs.read` under `root` alone.
fn reading(root: &Path) -> Ctx {
    let mut caps = Capabilities {
        fs: Some(CapFs {
            read: Some(Setting::List(vec![
                canonical(root).to_string_lossy().into_owned(),
            ])),
            write: Some(Setting::List(Vec::new())),
        }),
        ..Capabilities::default()
    };
    caps.canonicalize(&Disk);
    let mut ctx = Ctx::buffered();
    ctx.set_config(Arc::new(nvs_config::Snapshot {
        config: nvs_config::tree::Config {
            capabilities: Some(caps),
            ..nvs_config::tree::Config::default()
        },
        ..nvs_config::Snapshot::default()
    }));
    ctx
}

/// Runs `body` with a reading context and the `Core\IO::lines` value of a
/// file holding `contents`. The lines value is freed inside the context.
fn over_lines(
    name: &str,
    contents: &[u8],
    body: impl FnOnce(&mut Ctx, &OwnedValue) -> Steps,
) -> Steps {
    let root = nvs_repo::scratch(name);
    let path = root.join("lines.txt");
    std::fs::write(&path, contents).expect("a file");
    let mut ctx = reading(&root);
    let args = [
        OwnedValue::int(0),
        OwnedValue::text(&path.to_string_lossy()),
        OwnedValue::int(0),
    ];
    let read = made(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::io::nvs_core_io_lines::HELPER,
            ctx,
            &slots(&args),
        )
    });
    let taken = body(&mut ctx, &read);
    ctx.enter(|| drop(read));
    taken
}

/// Calls `member`, the `advance` or `current` of a lines value, which takes over the
/// reference in `given`.
fn step(
    member: nvs_runtime::NvsFn,
    ctx: &mut Ctx,
    given: nvs_runtime::Value,
) -> Result<nvs_runtime::Value, i32> {
    #[expect(
        unsafe_code,
        reason = "each caller passes a member that reads one slot and a reference it gives up"
    )]
    // SAFETY: the member reads the one slot, and the caller made `given` for this call alone.
    unsafe {
        nvs_runtime::call_unchecked(member, ctx, &[given])
    }
}

/// One `advance()` of a lines value outside the window. The member takes over
/// the reference it is given, so it gets a clone.
fn advance(ctx: &mut Ctx, read: &OwnedValue) {
    let given = read.clone().into_raw();
    drop(made(ctx, |ctx| {
        step(nvs_stdlib::io::nvs_core_io_lines_advance, ctx, given)
    }));
}

fn arr_fill_keys() -> Steps {
    let mut ctx = Ctx::buffered();
    let args = [texts(&["a", "b", "c"]), OwnedValue::text("value")];
    measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::arr::nvs_core_arr_fill_keys::HELPER,
            ctx,
            &slots(&args),
        )
    })
}

fn arr_append_past_the_last_index() -> Steps {
    let mut ctx = Ctx::buffered();
    let mut full = NvsArray::new();
    full.set_index(i64::MAX, Value::int(1));
    let args = [OwnedValue::from(full), texts(&["appended"])];
    measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::arr::nvs_core_arr_append::HELPER,
            ctx,
            &slots(&args),
        )
    })
}

fn reflect_for_object() -> Steps {
    let mut ctx = with_core_classes();
    let parsed = uri(&mut ctx, "http://example.com/");
    let taken = measure(&mut ctx, |ctx| {
        call_symbol("nvs_core_reflect_for_object", ctx, &[parsed.get()])
    });
    ctx.enter(|| drop(parsed));
    taken
}

fn reflect_for_object_of_a_number() -> Steps {
    let mut ctx = with_core_classes();
    measure(&mut ctx, |ctx| {
        call_symbol("nvs_core_reflect_for_object", ctx, &[Value::int(1)])
    })
}

fn request_query_parameter() -> Steps {
    let mut ctx = with_query("a=hello");
    let args = [OwnedValue::text("a")];
    measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::request::nvs_core_request_query_parameter::HELPER,
            ctx,
            &slots(&args),
        )
    })
}

fn request_query_parameters_with_nested_brackets() -> Steps {
    let mut ctx = with_query("a[b][c]=1");
    let args = [OwnedValue::text("a")];
    measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::request::nvs_core_request_query_parameters::HELPER,
            ctx,
            &slots(&args),
        )
    })
}

/// `Core\Router::url` of `/users/{id}` with `id` set to `id`.
fn router_link(id: &str) -> Steps {
    use nvs_stdlib::router::link::{LITERAL, PIECE_SEPARATOR, REQUIRED};
    let mut ctx = Ctx::buffered();
    let template = format!(
        "{}/users{PIECE_SEPARATOR}{}id",
        char::from(LITERAL),
        char::from(REQUIRED)
    );
    let mut params = NvsArray::new();
    params.set(NvsStr::new(b"id"), OwnedValue::text(id).into_raw());
    let args = [OwnedValue::text(&template), OwnedValue::from(params)];
    measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::router::nvs_core_router_link::HELPER,
            ctx,
            &slots(&args),
        )
    })
}

fn router_link_of_a_segment() -> Steps {
    router_link("abc")
}

fn router_link_of_a_parent_segment() -> Steps {
    router_link("..")
}

fn objmap_set() -> Steps {
    let mut ctx = Ctx::buffered();
    let map = made(&mut ctx, |ctx| {
        call_symbol("nvs_core_object_map_new_string", ctx, &[])
    });
    let args = [OwnedValue::text("key"), OwnedValue::text("value")];
    let taken = measure(&mut ctx, |ctx| {
        call_symbol(
            "nvs_core_object_map_set",
            ctx,
            &[map.get(), args[0].get(), args[1].get()],
        )
    });
    ctx.enter(|| drop(map));
    taken
}

fn objmap_get_of_no_map() -> Steps {
    let mut ctx = Ctx::buffered();
    let args = [OwnedValue::int(0), OwnedValue::text("key")];
    measure(&mut ctx, |ctx| {
        call_symbol("nvs_core_object_map_get", ctx, &slots(&args))
    })
}

fn html_escape() -> Steps {
    let mut ctx = with_core_classes();
    let args = [OwnedValue::text("plain")];
    measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::html::nvs_core_html_escape::HELPER,
            ctx,
            &slots(&args),
        )
    })
}

fn html_join_of_a_part_that_is_not_markup() -> Steps {
    let mut ctx = with_core_classes();
    let text = [OwnedValue::text(", ")];
    let separator = made(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::html::nvs_core_html_escape::HELPER,
            ctx,
            &slots(&text),
        )
    });
    let mut parts = NvsArray::new();
    parts.append(separator.clone().into_raw());
    parts.append(Value::int(1));
    let args = [OwnedValue::from(parts), separator];
    let taken = measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::html::nvs_core_html_join::HELPER,
            ctx,
            &slots(&args),
        )
    });
    ctx.enter(|| drop(args));
    taken
}

fn io_lines_current() -> Steps {
    over_lines("reference-steps-lines", b"one\ntwo\n", |ctx, read| {
        advance(ctx, read);
        let given = read.clone().into_raw();
        measure(ctx, |ctx| {
            step(nvs_stdlib::io::nvs_core_io_lines_current, ctx, given)
        })
    })
}

fn io_lines_advance_onto_a_line_that_is_not_utf8() -> Steps {
    over_lines(
        "reference-steps-lines-bad",
        b"one\ntwo\nth\xffree\n",
        |ctx, read| {
            advance(ctx, read);
            advance(ctx, read);
            let given = read.clone().into_raw();
            measure(ctx, |ctx| {
                step(nvs_stdlib::io::nvs_core_io_lines_advance, ctx, given)
            })
        },
    )
}

fn xml_reader() -> Steps {
    let mut ctx = with_core_classes();
    let args = [OwnedValue::text("<a/>")];
    measure(&mut ctx, |ctx| {
        call_symbol("nvs_core_xml_reader", ctx, &slots(&args))
    })
}

fn xml_parse_of_a_document_that_does_not_close() -> Steps {
    let mut ctx = with_core_classes();
    let args = [OwnedValue::text("<a><b></a>")];
    measure(&mut ctx, |ctx| {
        call_symbol("nvs_core_xml_parse", ctx, &slots(&args))
    })
}

/// A `Core\Uri` parsed from `text`.
fn uri(ctx: &mut Ctx, text: &str) -> OwnedValue {
    let args = [OwnedValue::text(text)];
    made(ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::uri::nvs_core_uri_parse::HELPER,
            ctx,
            &slots(&args),
        )
    })
}

fn uri_scheme() -> Steps {
    let mut ctx = with_core_classes();
    let parsed = uri(&mut ctx, "http://example.com/?a=1");
    let taken = measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::uri::nvs_core_uri_scheme::HELPER,
            ctx,
            &[parsed.get()],
        )
    });
    ctx.enter(|| drop(parsed));
    taken
}

fn uri_with_query_parameter_over_a_name_that_is_not_utf8() -> Steps {
    let mut ctx = with_core_classes();
    let parsed = uri(&mut ctx, "http://example.com/?%FF=1");
    let args = [OwnedValue::text("b"), OwnedValue::text("value")];
    let taken = measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::uri::nvs_core_uri_with_query_parameter::HELPER,
            ctx,
            &[parsed.get(), args[0].get(), args[1].get()],
        )
    });
    ctx.enter(|| drop(parsed));
    taken
}

fn regex_match_group() -> Steps {
    let mut ctx = with_core_classes();
    let args = [
        OwnedValue::text("ab12"),
        OwnedValue::text("[a-z]+(\\d+)"),
        OwnedValue::int(0),
    ];
    let found = made(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::regex::nvs_core_regex_match::HELPER,
            ctx,
            &slots(&args),
        )
    });
    let taken = measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::regex::nvs_core_regex_match_group::HELPER,
            ctx,
            &[found.get(), Value::int(1)],
        )
    });
    ctx.enter(|| drop(found));
    taken
}

fn regex_match_of_a_pattern_that_does_not_compile() -> Steps {
    let mut ctx = with_core_classes();
    let args = [
        OwnedValue::text("ab12"),
        OwnedValue::text("(["),
        OwnedValue::int(0),
    ];
    measure(&mut ctx, |ctx| {
        nvs_runtime::call(
            nvs_stdlib::regex::nvs_core_regex_match::HELPER,
            ctx,
            &slots(&args),
        )
    })
}

/// Every listed member, two per module: its normal path, then a path that
/// throws.
const ROWS: &[Row] = &[
    Row {
        member: "Core\\Arr::fillKeys",
        path: "normal",
        run: arr_fill_keys,
        baseline: steps(4, 3, OK),
    },
    Row {
        member: "Core\\Arr::append",
        path: "throws past the last index",
        run: arr_append_past_the_last_index,
        baseline: steps(6, 2, THROWN),
    },
    Row {
        member: "Core\\Reflect::forObject",
        path: "normal",
        run: reflect_for_object,
        baseline: steps(1, 1, OK),
    },
    Row {
        member: "Core\\Reflect::forObject",
        path: "throws on a number",
        run: reflect_for_object_of_a_number,
        baseline: steps(0, 0, THROWN),
    },
    Row {
        member: "Core\\Request::queryParameter",
        path: "normal",
        run: request_query_parameter,
        baseline: steps(2, 1, OK),
    },
    Row {
        member: "Core\\Request::queryParameters",
        path: "throws on nested brackets",
        run: request_query_parameters_with_nested_brackets,
        // `a[b][c]` makes two arrays. The parser holds a handle of its own to each while the
        // array above takes it, and the drop of each handle is one step.
        baseline: steps(5, 0, THROWN),
    },
    // A string parameter is borrowed, so a link counts no reference.
    Row {
        member: "Core\\Router::url",
        path: "normal",
        run: router_link_of_a_segment,
        baseline: steps(0, 0, OK),
    },
    Row {
        member: "Core\\Router::url",
        path: "throws on a parent segment",
        run: router_link_of_a_parent_segment,
        baseline: steps(0, 0, THROWN),
    },
    Row {
        member: "Core\\ObjectMap::set",
        path: "normal",
        run: objmap_set,
        baseline: steps(2, 2, OK),
    },
    Row {
        member: "Core\\ObjectMap::get",
        path: "fails on a receiver that is no map",
        run: objmap_get_of_no_map,
        baseline: steps(0, 0, FATAL),
    },
    Row {
        member: "Core\\Html::escape",
        path: "normal",
        run: html_escape,
        baseline: steps(1, 1, OK),
    },
    Row {
        member: "Core\\Html::join",
        path: "fails on a part that is not markup",
        run: html_join_of_a_part_that_is_not_markup,
        baseline: steps(0, 0, FATAL),
    },
    Row {
        member: "Core\\IO::lines current()",
        path: "normal",
        run: io_lines_current,
        baseline: steps(1, 1, OK),
    },
    Row {
        member: "Core\\IO::lines advance()",
        path: "throws on a line that is not UTF-8",
        run: io_lines_advance_onto_a_line_that_is_not_utf8,
        baseline: steps(1, 0, THROWN),
    },
    Row {
        member: "Core\\Xml::reader",
        path: "normal",
        run: xml_reader,
        baseline: steps(1, 1, OK),
    },
    Row {
        member: "Core\\Xml::parse",
        path: "throws on a document that does not close",
        run: xml_parse_of_a_document_that_does_not_close,
        baseline: steps(0, 0, THROWN),
    },
    Row {
        member: "Core\\Uri::scheme",
        path: "normal",
        run: uri_scheme,
        baseline: steps(1, 1, OK),
    },
    Row {
        member: "Core\\Uri::withQueryParameter",
        path: "throws on a name that is not UTF-8",
        run: uri_with_query_parameter_over_a_name_that_is_not_utf8,
        baseline: steps(3, 1, THROWN),
    },
    Row {
        member: "Core\\Regex\\Match::group",
        path: "normal",
        run: regex_match_group,
        baseline: steps(1, 1, OK),
    },
    Row {
        member: "Core\\Regex::match",
        path: "throws on a pattern that does not compile",
        run: regex_match_of_a_pattern_that_does_not_compile,
        baseline: steps(0, 0, THROWN),
    },
];

#[cfg_attr(
    miri,
    ignore = "reaches a file through `openat`, which Miri does not emulate"
)]
#[test]
fn every_listed_member_takes_its_baseline_reference_steps() {
    let moved: Vec<String> = ROWS
        .iter()
        .filter_map(|row| {
            let taken = (row.run)();
            (taken != row.baseline).then(|| {
                format!(
                    "{} ({}): took {} refcount steps, {} of them retains, status {}; \
                     the baseline is {} steps, {} retains, status {}",
                    row.member,
                    row.path,
                    taken.refcounts,
                    taken.retains,
                    taken.status,
                    row.baseline.refcounts,
                    row.baseline.retains,
                    row.baseline.status,
                )
            })
        })
        .collect();
    assert!(
        moved.is_empty(),
        "{} member(s) moved:\n{}",
        moved.len(),
        moved.join("\n")
    );
}
