//! `rule:core-classes/html-later` on a normal route: `Core\Html::later` called
//! from a request running as an isolate under a real scheduler, with the
//! callables written by hand as compiled code would call them.
//!
//! Each case builds a page the way a template does — text, a placeholder,
//! more text — and reads the body the connection took.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use nvs_host::{Completion, Isolate, Output, Program, Scheduler};
use nvs_runtime::{Ctx, OutputSink, OwnedValue, TaskRoot, Value};
use nvs_stdlib::html::{nvs_core_html_escape, nvs_core_html_later};

thread_local! {
    /// How many slot callables have run on this test's thread.
    static RAN: Cell<usize> = const { Cell::new(0) };
    /// The callable a nesting slot registers a `later` for. That `later` releases it.
    static INNER: Cell<Value> = const { Cell::new(Value::null()) };
    /// What happened, in order, for the after-response case.
    static ORDER: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    /// When each slow slot began and ended its sleep, in order, for the concurrency case.
    static SPANS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    /// Each context's memory ceiling and request tree, as the limits case saw them.
    static LIMITS: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// The class table of each hand-written callable, keyed by its entry
    /// point, with the descriptor its instances are made from. Each table is
    /// built once per test thread and freed when that thread ends.
    static CALLABLE_TABLES: RefCell<
        HashMap<usize, (Box<nvs_runtime::ClassTable>, *const nvs_runtime::ClassDesc)>,
    > = RefCell::new(HashMap::new());
}

/// The descriptor of `invoke`'s callable class, from this thread's table.
fn callable_desc(invoke: nvs_runtime::NvsFn) -> *const nvs_runtime::ClassDesc {
    CALLABLE_TABLES.with(|tables| {
        let mut tables = tables.borrow_mut();
        let (_, desc) = tables.entry(invoke as usize).or_insert_with(|| {
            let mut table = nvs_runtime::ClassTable::new();
            let id = table.define("{callable}", &["arity", "params"], &[]);
            #[expect(
                unsafe_code,
                reason = "each row's address is a function of this test that reads the slots \
                          the row declares, or one nothing here calls"
            )]
            unsafe {
                table.set_methods(
                    id,
                    vec![nvs_runtime::MethodRow {
                        name: nvs_runtime::CALLABLE_INVOKE.into(),
                        code: invoke as *const u8,
                        arity: 0,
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
            table.set_callable(id);
            let table = Box::new(table);
            let desc = table.desc(id);
            (table, desc)
        });
        *desc
    })
}

fn callable_of(invoke: nvs_runtime::NvsFn) -> Value {
    #[expect(
        unsafe_code,
        reason = "the table lives until the test's thread ends, and every \
                  instance made from it is released before — `NvsObj::new`'s \
                  whole obligation"
    )]
    let object = unsafe { nvs_runtime::NvsObj::new(callable_desc(invoke)) };
    object.set_field(nvs_runtime::CALLABLE_ARITY_SLOT, Value::int(0));
    object.set_field(nvs_runtime::CALLABLE_PARAM_TAGS_SLOT, Value::int(0));
    Value::object(object)
}

/// Releases `value`, a reference this test owns and reads no more.
fn release(value: Value) {
    #[expect(
        unsafe_code,
        reason = "every caller passes a reference it owns and never reads it again"
    )]
    drop(unsafe { OwnedValue::from_raw(value) });
}

/// The body every hand-written callable shares: release the receiver, run
/// `body` on the context, and answer what it returns.
#[expect(
    unsafe_code,
    reason = "`call_callable` passes one live value this callee owes a release, \
              and the address of a live `Value` for the result"
)]
unsafe fn invoke(
    ctx: *mut Ctx,
    args: *const Value,
    out: *mut Value,
    body: impl FnOnce(&mut Ctx) -> Result<Value, i32>,
) -> i32 {
    unsafe {
        drop(OwnedValue::from_raw(*args));
        match body(&mut *ctx) {
            Ok(value) => {
                *out = value;
                nvs_runtime::OK
            }
            Err(status) => {
                *out = Value::null();
                status
            }
        }
    }
}

macro_rules! slot_fn {
    ($name:ident, |$ctx:ident| $body:expr) => {
        #[expect(
            unsafe_code,
            reason = "a callable's entry point, as compiled code has one"
        )]
        unsafe extern "C" fn $name(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
            unsafe { invoke(ctx, args, out, |$ctx: &mut Ctx| $body) }
        }
    };
}

fn ran() {
    RAN.with(|ran| ran.set(ran.get() + 1));
}

/// Parks the slot's task for `duration`, as a `Core` member does: on a helper
/// frame, so a cancellation resumes it and it answers the status.
fn sleep(ctx: &mut Ctx, duration: Duration) -> Result<(), i32> {
    let _frame = nvs_runtime::HelperFrame::enter();
    match nvs_runtime::host::with_current(|host| host.sleep(duration)) {
        Some(nvs_runtime::host::Woken::Cancelled) => match ctx.cancel() {
            nvs_runtime::Fault::Pending(status) => Err(status),
            _ => Err(nvs_runtime::FATAL),
        },
        _ => Ok(()),
    }
}

slot_fn!(echoes_comments, |ctx| {
    ran();
    ctx.write_output(b"<p>comments</p>").expect("a buffer");
    Ok(Value::null())
});

fn span(event: &'static str) {
    SPANS.with(|spans| spans.borrow_mut().push(event));
}

slot_fn!(slow_a, |ctx| {
    ran();
    span("a began");
    sleep(ctx, Duration::from_millis(150))?;
    span("a ended");
    ctx.write_output(b"A").expect("a buffer");
    Ok(Value::null())
});

slot_fn!(slow_b, |ctx| {
    ran();
    span("b began");
    sleep(ctx, Duration::from_millis(150))?;
    span("b ended");
    ctx.write_output(b"B").expect("a buffer");
    Ok(Value::null())
});

slot_fn!(throws, |ctx| {
    ran();
    ctx.set_pending_as(nvs_runtime::ThrownClass::Runtime, "the shop is closed");
    Err(nvs_runtime::THROWN)
});

slot_fn!(sleeps_forever, |ctx| {
    ran();
    sleep(ctx, Duration::from_secs(5))?;
    ctx.write_output(b"too late").expect("a buffer");
    Ok(Value::null())
});

slot_fn!(nests, |ctx| {
    ran();
    ctx.write_output(b"[outer ").expect("a buffer");
    let inner = INNER.with(Cell::get);
    let placeholder = later(ctx, inner, None, None, None);
    ctx.write_output(&text(placeholder)).expect("a buffer");
    ctx.write_output(b"]").expect("a buffer");
    Ok(Value::null())
});

slot_fn!(notes_later, |ctx| {
    sleep(ctx, Duration::from_millis(20))?;
    ORDER.with(|order| order.borrow_mut().push("later"));
    ctx.write_output(b"x").expect("a buffer");
    Ok(Value::null())
});

slot_fn!(notes_deferred, |_ctx| {
    ORDER.with(|order| order.borrow_mut().push("deferred"));
    Ok(Value::null())
});

/// The `Core` member compiled code calls by `symbol`.
fn member(symbol: &str) -> nvs_runtime::NvsFn {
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
        std::mem::transmute::<*const u8, nvs_runtime::NvsFn>(code)
    }
}

/// Calls `symbol` with `args` and writes `refused` when it threw
/// `LogicError`, `allowed` when it did not.
fn try_head(ctx: &mut Ctx, symbol: &str, args: &[Value]) {
    let verdict: &[u8] = match call_symbol(member(symbol), ctx, args) {
        Ok(_) => b"allowed",
        Err(_) if ctx.pending_class().as_deref() == Some("LogicError") => {
            let _caught = ctx.take_pending();
            b"refused"
        }
        Err(_) => panic!("{symbol} failed with {:?}", ctx.take_pending()),
    };
    ctx.write_output(verdict).expect("a buffer");
}

slot_fn!(sets_status, |ctx| {
    try_head(ctx, "nvs_core_response_set_status", &[Value::uint(500)]);
    Ok(Value::null())
});

slot_fn!(sets_header, |ctx| {
    let name = Value::text("X-Shop");
    let value = Value::text("open");
    try_head(ctx, "nvs_core_response_set_header", &[name, value]);
    release(name);
    release(value);
    Ok(Value::null())
});

slot_fn!(writes_text, |ctx| {
    let body = Value::text("plain");
    try_head(ctx, "nvs_core_response_send_text", &[body]);
    release(body);
    Ok(Value::null())
});

slot_fn!(notes_limits, |ctx| {
    let tree = std::sync::Arc::as_ptr(&ctx.tree_handle()) as usize;
    LIMITS.with(|seen| seen.borrow_mut().push((ctx.memory_limit(), tree)));
    Ok(Value::null())
});

slot_fn!(writes_too_much, |ctx| {
    ctx.write_output(&[b'x'; 4096]).expect("a buffer");
    match ctx.output_breach() {
        Some(_) => {
            ctx.set_pending_fatal("the request exceeded its output limit");
            Err(nvs_runtime::FATAL)
        }
        None => Ok(Value::null()),
    }
});

/// A `Core\Html\Markup` holding `text`, escaped.
fn markup(ctx: &mut Ctx, text: &str) -> Value {
    let text = Value::text(text);
    let markup = nvs_runtime::call(nvs_core_html_escape::HELPER, ctx, &[text])
        .expect("escaping a string cannot fail");
    release(text);
    markup
}

/// The bytes a `Markup` carries. The `Markup` is released once they are copied.
fn text(markup: Value) -> Vec<u8> {
    let ptr = markup.obj_ptr().expect("a carrier is an object");
    #[expect(
        unsafe_code,
        reason = "the carrier is live and the read borrows its one slot"
    )]
    let slot =
        unsafe { nvs_runtime::object::nvs_object_field_get(ptr, nvs_runtime::CARRIER_TEXT_SLOT) };
    let bytes = slot.as_str_bytes().expect("a string").to_vec();
    release(markup);
    bytes
}

/// `Core\Html::later($fn, {placeholder, error, deadline})`. It takes over
/// `callable` and `deadline` and releases them once `later` returns, since
/// `later` keeps its own reference to the callable.
fn later(
    ctx: &mut Ctx,
    callable: Value,
    placeholder: Option<&str>,
    error: Option<&str>,
    deadline: Option<Value>,
) -> Value {
    let placeholder = placeholder.map_or_else(Value::null, |text| markup(ctx, text));
    let error = error.map_or_else(Value::null, |text| markup(ctx, text));
    let deadline = deadline.unwrap_or_default();
    let slot = nvs_runtime::call(
        nvs_core_html_later::HELPER,
        ctx,
        &[callable, placeholder, error, deadline],
    )
    .expect("`later` registered its slot");
    for argument in [callable, placeholder, error, deadline] {
        release(argument);
    }
    slot
}

/// Runs `page` as a served request answering HTML, and answers what the
/// connection took.
fn serve(page: impl FnOnce(&mut Ctx) + 'static) -> Completion {
    let taken: std::rc::Rc<RefCell<Option<Completion>>> = std::rc::Rc::default();
    let into = std::rc::Rc::clone(&taken);
    // A reactor, so a slot that sleeps parks its task instead of the thread.
    let _reactor =
        nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
    let mut sched = Scheduler::new();
    sched.spawn(
        Ctx::new(OutputSink::Body(Vec::new())),
        TaskRoot::Request,
        move |connection: &mut Ctx| {
            let program: Program = Box::new(move |request: &mut Ctx, _args| {
                request.set_core_classes(nvs_stdlib::core_class_desc);
                page(request);
                Value::null()
            });
            let running = Isolate::new(program, Value::null(), Output::Capture)
                .start(connection)
                .expect("the isolate was refused before it started");
            *into.borrow_mut() = Some(running.join(connection));
        },
    );
    // Driven until nothing is parked, so a sleeping slot's timer fires.
    while nvs_host::run_until_idle(&mut sched)
        .expect("the loop failed")
        .parked
        != 0
    {}
    taken.take().expect("the request answered")
}

fn body(completion: &Completion) -> String {
    String::from_utf8(completion.output.to_bytes().into_owned()).expect("the page is text")
}

#[test]
fn later_output_replaces_its_placeholder_in_the_assembled_body() {
    let done = serve(|ctx| {
        assert_eq!(
            ctx.carrier(),
            nvs_runtime::CARRIER_HTML_MARKUP,
            "not an HTML response"
        );
        ctx.write_output(b"<h1>Blog</h1>").expect("a buffer");
        let slot = later(
            ctx,
            callable_of(echoes_comments),
            Some("<p>Loading</p>"),
            None,
            None,
        );
        let bytes = text(slot);
        assert!(
            bytes.starts_with(b"<?start name=\"nvs-") && bytes.ends_with(b"<?end>"),
            "the placeholder is not a slot: {}",
            String::from_utf8_lossy(&bytes)
        );
        ctx.write_output(&bytes).expect("a buffer");
        ctx.write_output(b"<footer>").expect("a buffer");
    });
    assert!(done.ok, "the page failed");
    assert_eq!(body(&done), "<h1>Blog</h1><p>comments</p><footer>");
}

#[test]
fn later_callables_run_concurrently_and_the_page_waits_for_the_slowest() {
    let began = Instant::now();
    let done = serve(|ctx| {
        let a = later(ctx, callable_of(slow_a), None, None, None);
        let b = later(ctx, callable_of(slow_b), None, None, None);
        ctx.write_output(&text(a)).expect("a buffer");
        ctx.write_output(b"-").expect("a buffer");
        ctx.write_output(&text(b)).expect("a buffer");
    });
    let took = began.elapsed();
    assert!(done.ok, "the page failed");
    assert_eq!(
        body(&done),
        "A-B",
        "the page went out before both slots were filled"
    );
    // Both slots began before either ended, so their sleeps overlapped.
    let spans = SPANS.with(|spans| spans.borrow().clone());
    let at = |event: &str| {
        spans
            .iter()
            .position(|seen| *seen == event)
            .unwrap_or_else(|| panic!("`{event}` never happened: {spans:?}"))
    };
    assert!(
        at("a began") < at("b ended") && at("b began") < at("a ended"),
        "one slot ended before the other began, so they did not run at the same time: {spans:?}"
    );
    // A hang guard only, as large as the hostile timeout.
    assert!(
        took < Duration::from_secs(10),
        "two 150 ms slots took {took:?}"
    );
}

#[test]
fn a_nested_later_is_filled_in_the_same_pass() {
    INNER.with(|inner| inner.set(callable_of(echoes_comments)));
    let done = serve(|ctx| {
        let outer = later(ctx, callable_of(nests), None, None, None);
        ctx.write_output(&text(outer)).expect("a buffer");
    });
    assert!(done.ok, "the page failed");
    assert_eq!(body(&done), "[outer <p>comments</p>]");
}

#[test]
fn a_later_that_throws_fills_its_slot_with_its_error_fragment() {
    let done = serve(|ctx| {
        let broken = later(ctx, callable_of(throws), None, Some("unavailable"), None);
        let fine = later(ctx, callable_of(echoes_comments), None, None, None);
        ctx.write_output(&text(broken)).expect("a buffer");
        ctx.write_output(b"|").expect("a buffer");
        ctx.write_output(&text(fine)).expect("a buffer");
    });
    assert!(done.ok, "one slot's throw failed the whole page");
    assert_eq!(body(&done), "unavailable|<p>comments</p>");
}

#[test]
fn a_later_past_its_deadline_fills_its_slot_with_its_error_fragment() {
    let began = Instant::now();
    let done = serve(|ctx| {
        let deadline = nvs_runtime::call(
            nvs_stdlib::time::nvs_core_time_duration_milliseconds::HELPER,
            ctx,
            &[Value::int(50)],
        )
        .expect("a duration");
        let slow = later(
            ctx,
            callable_of(sleeps_forever),
            None,
            Some("timed out"),
            Some(deadline),
        );
        ctx.write_output(&text(slow)).expect("a buffer");
    });
    assert!(done.ok, "a slot's deadline failed the whole page");
    assert_eq!(body(&done), "timed out");
    // A hang guard only, as large as the hostile timeout. The slot's own sleep is 5 s,
    // so the fragment `timed out` above is what shows the deadline stopped it.
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "the deadline did not stop the slot"
    );
}

#[test]
fn a_later_whose_placeholder_is_never_written_is_cancelled_and_warned() {
    RAN.with(|ran| ran.set(0));
    let done = serve(|ctx| {
        let unused = later(ctx, callable_of(echoes_comments), None, None, None);
        release(unused);
        ctx.write_output(b"<p>no slot here</p>").expect("a buffer");
    });
    assert!(done.ok, "an unwritten placeholder failed the page");
    assert_eq!(body(&done), "<p>no slot here</p>");
    assert_eq!(
        RAN.with(Cell::get),
        0,
        "the callable ran although nothing showed its output"
    );
}

#[test]
fn a_placeholder_written_twice_throws() {
    let done = serve(|ctx| {
        let slot = later(ctx, callable_of(echoes_comments), None, None, None);
        let bytes = text(slot);
        ctx.write_output(&bytes).expect("a buffer");
        ctx.write_output(&bytes).expect("a buffer");
    });
    assert!(
        !done.ok,
        "a placeholder written twice did not fail the request"
    );
}

#[test]
fn later_outside_an_html_response_runs_in_place() {
    let mut ctx = Ctx::new(OutputSink::Buffer(Vec::new()));
    ctx.set_core_classes(nvs_stdlib::core_class_desc);
    let answer = later(
        &mut ctx,
        callable_of(echoes_comments),
        Some("<p>Loading</p>"),
        None,
        None,
    );
    assert_eq!(text(answer), b"<p>comments</p>");
    assert_eq!(ctx.take_buffered_output().unwrap_or_default(), b"");
}

#[test]
fn a_visitor_string_that_copies_the_placeholder_fills_nothing() {
    let done = serve(|ctx| {
        let slot = later(ctx, callable_of(echoes_comments), None, None, None);
        let bytes = text(slot);
        // A visitor who learned the placeholder submits it as a comment.
        let visitor = markup(ctx, &String::from_utf8_lossy(&bytes));
        ctx.write_output(&text(visitor)).expect("a buffer");
        ctx.write_output(b"|").expect("a buffer");
        ctx.write_output(&bytes).expect("a buffer");
    });
    assert!(done.ok, "the page failed");
    let page = body(&done);
    assert!(
        page.starts_with("&lt;?start"),
        "the visitor's copy was not escaped: {page}"
    );
    assert!(
        page.ends_with("|<p>comments</p>"),
        "the real slot was not filled: {page}"
    );
    assert_eq!(
        page.matches("<p>comments</p>").count(),
        1,
        "a slot was filled twice: {page}"
    );
}

#[test]
fn a_later_callable_that_changes_the_response_head_throws() {
    let done = serve(|ctx| {
        call_symbol(
            member("nvs_core_response_set_status"),
            ctx,
            &[Value::uint(201)],
        )
        .expect("the main script sets the status");
        let status = later(ctx, callable_of(sets_status), None, None, None);
        let header = later(ctx, callable_of(sets_header), None, None, None);
        let body = later(ctx, callable_of(writes_text), None, None, None);
        for slot in [status, header, body] {
            ctx.write_output(&text(slot)).expect("a buffer");
            ctx.write_output(b"|").expect("a buffer");
        }
    });
    assert!(done.ok, "a caught head change failed the page");
    assert_eq!(body(&done), "refused|refused|refused|");
    assert_eq!(done.status, Some(201), "a slot changed the status");
    assert!(
        done.headers
            .iter()
            .all(|header| !format!("{header:?}").contains("X-Shop")),
        "a slot added a header: {:?}",
        done.headers
    );
}

#[test]
fn later_tasks_share_the_requests_limits() {
    LIMITS.with(|seen| seen.borrow_mut().clear());
    let done = serve(|ctx| {
        let tree = std::sync::Arc::as_ptr(&ctx.tree_handle()) as usize;
        LIMITS.with(|seen| seen.borrow_mut().push((ctx.memory_limit(), tree)));
        let a = later(ctx, callable_of(notes_limits), None, None, None);
        let b = later(ctx, callable_of(notes_limits), None, None, None);
        ctx.write_output(&text(a)).expect("a buffer");
        ctx.write_output(&text(b)).expect("a buffer");
    });
    assert!(done.ok, "the page failed");
    let seen = LIMITS.with(|seen| seen.borrow().clone());
    assert_eq!(seen.len(), 3, "a slot did not run: {seen:?}");
    assert!(
        seen.iter().all(|limits| *limits == seen[0]),
        "a slot has a ceiling or a tree of its own: {seen:?}"
    );
}

#[test]
fn a_limit_breach_fails_the_whole_request_on_a_normal_route() {
    let done = serve(|ctx| {
        ctx.set_output_limit(1024);
        let greedy = later(ctx, callable_of(writes_too_much), None, Some("error"), None);
        let slow = later(ctx, callable_of(slow_a), None, None, None);
        ctx.write_output(&text(greedy)).expect("a buffer");
        ctx.write_output(&text(slow)).expect("a buffer");
    });
    assert!(
        !done.ok,
        "a slot past the request's output limit did not fail the request"
    );
    assert!(
        !body(&done).contains("error"),
        "a limit breach showed the slot's error fragment: {}",
        body(&done)
    );
}

#[test]
fn after_response_work_runs_after_the_last_later() {
    ORDER.with(|order| order.borrow_mut().clear());
    let done = serve(|ctx| {
        assert_eq!(ctx.defer(callable_of(notes_deferred), 0), Ok(()));
        let slot = later(ctx, callable_of(notes_later), None, None, None);
        ctx.write_output(&text(slot)).expect("a buffer");
    });
    assert!(done.ok, "the page failed");
    assert_eq!(
        ORDER.with(|order| order.borrow().clone()),
        ["later", "deferred"]
    );
}

/// A text that the parts of the limit cases write. It is static, so no copy of
/// the test's own counts against the limit.
static LARGE: [u8; 1 << 20] = [b'x'; 1 << 20];

slot_fn!(echoes_much, |ctx| {
    ctx.write_output(&LARGE).expect("a buffer");
    Ok(Value::null())
});

slot_fn!(returns_much, |ctx| {
    ctx.write_output(&LARGE).expect("a buffer");
    let text = Value::text(std::str::from_utf8(&LARGE).expect("ASCII"));
    let markup = nvs_runtime::call(nvs_core_html_escape::HELPER, ctx, &[text]);
    release(text);
    markup
});

/// The page is built a second time beside the old one, a part's `Markup` is
/// added to what the part echoed, and the chunks of a body are joined. Each copy
/// asks the memory limit first, also after the last poll of the program, and a
/// refusal fails the request.
#[test]
#[cfg_attr(miri, ignore = "it copies many megabytes")]
fn the_assembled_page_stops_at_the_memory_limit() {
    // An entry of a list and the like are too small to ask for.
    const SLACK: usize = 64 << 10;
    let mut past = Vec::new();
    let mut wrong = Vec::new();
    for (what, page, chunks, callable) in [
        ("a large page", 3, 0, echoes_comments as nvs_runtime::NvsFn),
        ("a large part", 0, 0, echoes_much),
        ("a large page and a large part", 3, 0, echoes_much),
        ("a returned Markup", 0, 0, returns_much),
        ("a body of chunks", 0, 3, echoes_comments),
    ] {
        let mut whole = 0;
        for limit in (1..=16).map(|step: usize| step << 20) {
            // The chunks are the program's, which asked for them.
            if limit <= chunks * LARGE.len() {
                continue;
            }
            let mut ctx = Ctx::new(OutputSink::Body(Vec::new()));
            ctx.set_core_classes(nvs_stdlib::core_class_desc);
            let slot = later(&mut ctx, callable_of(callable), None, None, None);
            let marker = text(slot);
            ctx.set_memory_limit(limit);
            if chunks == 0 {
                ctx.write_output(&marker).expect("a buffer");
                for _ in 0..page {
                    ctx.write_output(&LARGE).expect("a buffer");
                }
            } else {
                let mut body = vec![marker];
                body.extend((0..chunks).map(|_| LARGE.to_vec()));
                ctx.write_body_chunks(body).expect("a buffer");
            }
            nvs_runtime::later::run_later(&mut ctx);
            let over = ctx.memory_peak().saturating_sub(limit);
            if over > SLACK {
                past.push((what, limit, over));
            }
            let failed = ctx.take_fatal().is_some();
            if failed != ctx.memory_breach().is_some() {
                wrong.push((what, limit, failed));
            }
            whole += usize::from(!failed);
        }
        assert!(whole > 0, "{what}: no limit had room for the page");
    }
    // Where there is no page, the function runs inside the call.
    for limit in (1..=16).map(|step: usize| step << 20) {
        let mut ctx = Ctx::buffered();
        ctx.set_core_classes(nvs_stdlib::core_class_desc);
        let callable = callable_of(returns_much);
        ctx.set_memory_limit(limit);
        let null = Value::null();
        let args = [callable, null, null, null];
        if let Ok(markup) = nvs_runtime::call(nvs_core_html_later::HELPER, &mut ctx, &args) {
            release(markup);
        }
        release(callable);
        let over = ctx.memory_peak().saturating_sub(limit);
        if over > SLACK {
            past.push(("no page", limit, over));
        }
    }
    assert!(
        past.is_empty() && wrong.is_empty(),
        "bytes past the limit: {past:?}\nno `FATAL` for a refusal: {wrong:?}"
    );
}

slot_fn!(notes_the_limit, |_ctx| {
    ORDER.with(|order| order.borrow_mut().push("limit"));
    Ok(Value::null())
});

/// `rule:errors/on-limit`: a page that the pass refuses runs the program's limit
/// handler once, because no poll of the program follows.
#[test]
#[cfg_attr(miri, ignore = "it copies many megabytes")]
fn a_page_past_the_memory_limit_runs_the_limit_handler_once() {
    let mut ctx = Ctx::new(OutputSink::Body(Vec::new()));
    ctx.set_core_classes(nvs_stdlib::core_class_desc);
    ctx.set_limit_handler(callable_of(notes_the_limit));
    let slot = later(&mut ctx, callable_of(echoes_comments), None, None, None);
    let marker = text(slot);
    ctx.set_memory_limit(7 << 20);
    ctx.write_output(&marker).expect("a buffer");
    for _ in 0..3 {
        ctx.write_output(&LARGE).expect("a buffer");
    }
    assert!(ctx.memory_breach().is_none(), "the program fits");
    nvs_runtime::later::run_later(&mut ctx);
    assert!(ctx.stopped_at_its_end(), "the page does not fit");
    assert!(ctx.take_fatal().is_some());
    assert_eq!(ORDER.with(|order| order.borrow().clone()), ["limit"]);
}

/// A registration is one entry of a list that doubles. A refused one gives its
/// callable back, and the parts before it keep their numbers.
#[test]
#[cfg_attr(miri, ignore = "it registers many parts")]
fn the_list_of_parts_stops_at_the_memory_limit() {
    const LIMIT: usize = 4 << 20;
    let mut ctx = Ctx::new(OutputSink::Body(Vec::new()));
    let callable = callable_of(echoes_comments);
    ctx.set_memory_limit(LIMIT);
    let mut parts = 0;
    while ctx.memory_breach().is_none() {
        let marker = ctx.register_later(clone_of(callable), b"", b"", None);
        drop(marker);
        parts += 1;
        assert!(parts < 1 << 20, "no registration was refused");
    }
    let over = ctx.memory_peak().saturating_sub(LIMIT);
    assert!(over <= 64 << 10, "{over} bytes past the limit");
    nvs_runtime::later::run_later(&mut ctx);
    assert!(ctx.take_fatal().is_some(), "the refusal is no `FATAL`");
    drop(ctx);
    release(callable);
}

/// One more reference to `value`, which the caller owns.
fn clone_of(value: Value) -> Value {
    #[expect(
        unsafe_code,
        reason = "every caller passes a value it has a reference to"
    )]
    // SAFETY: as above.
    unsafe { OwnedValue::retained(value) }.into_raw()
}

/// Calls a member found by its symbol. A symbol carries no arity for
/// `nvs_runtime::call` to check, so each caller passes the member's whole
/// argument list.
fn call_symbol(function: nvs_runtime::NvsFn, ctx: &mut Ctx, args: &[Value]) -> Result<Value, i32> {
    #[expect(
        unsafe_code,
        reason = "a member found by its symbol carries no arity to check"
    )]
    // SAFETY: every caller in this file passes the member's whole argument
    // list, as the member's declaration in `nvs-stdlib` states it.
    unsafe {
        nvs_runtime::call_unchecked(function, ctx, args)
    }
}
