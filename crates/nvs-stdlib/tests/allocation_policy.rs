//! Every argument goes through one check, and only one — and a member that
//! knows how long its result is allocates it once.
//!
//! Six guards, one rule each: a size becomes a refusal in exactly one place,
//! a file that grows memory and never asks the limit is listed with its bound,
//! a `string` argument's UTF-8 is established by its tag and never re-derived,
//! a result is written into the allocation it is answered from, a callback
//! that declares no key parameter is handed no key, and a sort that renumbers
//! reads none.
//!
//! The first guard pins what was four hand-written copies of the same three
//! lines, with the members of largest appetite carrying none at all — which is
//! the failure mode the test exists for. A copy is easy to add and impossible
//! to notice, so the invariant is checked at the source rather than left to
//! review: `nvs_runtime::affordable` is the only place a size becomes a
//! refusal (`rule:programs/memory-priority`).
//!
//! The last two are `crate::arr`'s module doc's key rule, and they are measured
//! here rather than from compiled code because the member is where the
//! decision is made: `nvs_runtime::callable_arity` is read once before the walk
//! and decides whether a key is *built*, so a native callback with an arity
//! slot is the whole of what the measurement needs. [`callable_of`] is that
//! callback, and it is the only thing in this file a compiler would otherwise
//! have to produce.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

mod shipped;

/// Every `.rs` file under this crate's `src/`, as `(name, contents)`.
fn sources() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())) {
        let path = entry.expect("a readable directory entry").path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            let name = path
                .file_name()
                .expect("a file with an extension has a name")
                .to_string_lossy()
                .into_owned();
            let text = fs::read_to_string(&path).unwrap_or_else(|err| panic!("{name}: {err}"));
            out.push((name, text));
        }
    }
    assert!(!out.is_empty(), "the stdlib source directory is not empty");
    out
}

#[test]
fn no_member_writes_its_own_allocation_guard() {
    // `isize::try_from(...)` on a size is the shape every one of the four
    // copies had. The point is not the spelling — it is that a member which
    // needs this check reaches for the shared one, so that the day a budget
    // replaces the overflow test, every member gets it at once.
    let offenders: Vec<String> = sources()
        .into_iter()
        .filter(|(_, text)| text.contains("isize::try_from"))
        .map(|(name, _)| name)
        .collect();

    assert!(
        offenders.is_empty(),
        "these files hand-write an allocation guard instead of calling \
         `nvs_runtime::affordable`: {offenders:?}. That function is the one seam the per-request \
         ceiling attaches to; a private copy silently opts its member out of it."
    );
}

// ============================================================================
// One check per `string` argument
// ============================================================================

/// A `string`'s tag **is** `rule:types/bytes`'s UTF-8 guarantee, so a reader that has
/// already checked the tag may not then walk the payload to re-derive it.
///
/// The banned shape is one chain: [`nvs_runtime::Value::as_str_bytes`], which
/// answers only for a `Tag::Str`, feeding `std::str::from_utf8`.
/// `Value::as_text` is the same tag check and none of the walk —
/// `nvs_runtime`'s `string` module owns the argument in its § *Reading the
/// payload as text*, and a debug build still re-validates inside that one
/// reader, so the check is not lost, only paid once and in one place.
///
/// This scans the source rather than measuring, because what it pins is the
/// shape the *next* argument reader will be copied from: the pair sat in nine
/// sibling modules at once, each a faithful copy of the one before it, and no
/// measurement of any single member would have said so.
///
/// `Value::as_bytes` is deliberately untouched. A `bytes` carries no encoding
/// guarantee at all, so `Core\Encoding`'s `Utf8` scheme validating one is the
/// real check rather than a repeat of it.
/// The calls that make or grow a list, a table or a text.
const GROWS: &[&str] = &[
    ".push(",
    ".push_str(",
    ".push_back(",
    ".extend(",
    ".extend_from_slice(",
    ".insert(",
    "with_capacity(",
    ".resize(",
    ".reserve(",
    ".collect",
    ".to_vec()",
    ".repeat(",
    "read_to_end(",
    "read_to_string(",
    ".join(",
    ".concat()",
    "vec![",
    ".to_owned()",
    ".into_owned()",
    "String::from(",
    ".clone_from(",
    ".into_boxed",
    "Box::from(",
];

/// The calls that ask the memory limit before memory grows.
const ASKS: &[&str] = &[
    "affords",
    "affordable",
    "afford_",
    "room_in(",
    "room_for",
    "table_growth(",
    "has_room(",
    "copy_of(",
    "StrWriter",
    "bounded_loop(",
    "grow_bytes(",
    "regex::grow(",
    "roomy(",
    "super::push(",
];

/// Each shipped file that grows memory and never asks the memory limit, with what bounds the
/// growth instead. Files are in the order of their names.
const BOUNDED: &[(&str, &str)] = &[
    (
        "bus.rs",
        "one mailbox per core, one row per topic a core listens to, and `MAILBOX_CAP` envelopes",
    ),
    ("cap.rs", "the names of the closed list of capabilities"),
    (
        "channel.rs",
        "one waker per task that waits, and one key, which is the counter's digits",
    ),
    (
        "command.rs",
        "the command table the compiler wrote, and the command line of the process",
    ),
    (
        "config.rs",
        "a value of `[settings]`, which the operator wrote. `NvsArray` asks for itself",
    ),
    (
        "db/check.rs",
        "the parameters one call writes. The checker alone calls it",
    ),
    (
        "db/plan.rs",
        "two pointers per statement of a step that the planner asked for",
    ),
    ("db/stream.rs", "one borrowed name per column of a result"),
    ("env.rs", "the environment of the process"),
    ("ext_record.rs", "`RESOURCES_MAX` classes per process"),
    (
        "file_transfer/ftp/list.rs",
        "one line of at most `LISTING_LINE` bytes. `ftp.rs` asks before each line is read here",
    ),
    ("http/pool.rs", "`pool_idle` connections per core"),
    (
        "http/span.rs",
        "the verb of a request, which `http.rs` asks for four times before",
    ),
    ("instance.rs", "the `Core` classes, once per process"),
    ("issue.rs", "one slot of one error"),
    ("lib.rs", "the `Core` members, for the compiler"),
    (
        "mail/account.rs",
        "the mail accounts and the limits the operator wrote",
    ),
    (
        "mail/oauth.rs",
        "the values of one mail block, and a reply of at most `REPLY_CEILING` bytes",
    ),
    (
        "mail/send_error.rs",
        "five slots of one error. `NvsArray` asks for the refused addresses itself",
    ),
    (
        "mail/shared.rs",
        "the limits of one account, and one lease per connection the core closed",
    ),
    ("metrics.rs", "`MAX_LABELS` pairs of `KEY_BYTES` each"),
    (
        "path/joined.rs",
        "a folder and an entry below it, which the walk of `io.rs` found on the disk",
    ),
    ("program.rs", "the path of the entry file"),
    ("queue/bell.rs", "one wake per worker that waits"),
    ("ratelimit.rs", "three numbers"),
    ("registry.rs", "the `Core` classes and their signatures"),
    (
        "scratch.rs",
        "one buffer per thread, of at most the `READ_CEILING` of `net.rs`",
    ),
    ("site.rs", "the name of a member"),
    (
        "test/commands.rs",
        "an answer the test's author wrote, under `nvs test` alone",
    ),
    (
        "test/records.rs",
        "a reply the test's author wrote, under `nvs test` alone",
    ),
    (
        "tls_fix.rs",
        "`NAMES_SHOWN` names of a certificate, and the abilities a server lacks",
    ),
    (
        "uuid.rs",
        "the 36 characters of an id, and `SHOWN_CHARS` of a refused one",
    ),
    (
        "xml/selector.rs",
        "`PARTS_CEILING` parts, and one entry per open level, which `DEPTH_CEILING` bounds",
    ),
];

/// Whether `line` makes or grows a list, a table or a text. A copy of a text literal does not
/// count, because its size is in the source.
fn grows(line: &str) -> bool {
    let line = line.trim();
    let line = line.strip_prefix(".to_owned()").unwrap_or(line);
    let line = line.replace("\".to_owned()", "\"");
    GROWS.iter().any(|call| line.contains(call))
}

/// A `Vec`, a `String` and a hash table never ask the memory limit themselves, so a member that
/// grows one with its input asks first. A new file that grows memory and never asks fails here
/// until somebody reads what bounds it.
///
/// It reads whole files. A file that asks in one place passes, also where another place does not
/// ask, and the tests of each member cover that. A `format!` is not searched for either.
///
/// `fuzz.rs` and its folder are left out, because the fuzz targets alone call them.
#[test]
fn a_file_that_grows_and_never_asks_the_limit_is_on_this_list() {
    let src = nvs_repo::path("crates/nvs-stdlib").join("src");
    let files = shipped::sources(&src);
    let test_files = shipped::test_module_files(&files);
    let mut found = BTreeSet::new();
    for file in files.iter().filter(|file| !test_files.contains(file)) {
        let name = file
            .strip_prefix(&src)
            .expect("a file under the source directory")
            .to_string_lossy()
            .replace('\\', "/");
        if name == "fuzz.rs" || name.starts_with("fuzz/") {
            continue;
        }
        let text = fs::read_to_string(file).unwrap_or_else(|err| panic!("{name}: {err}"));
        let lines = shipped::shipped_lines(&text);
        let asks = |line: &str| ASKS.iter().any(|call| line.contains(call));
        if lines.iter().any(|(_, line)| grows(line)) && !lines.iter().any(|(_, line)| asks(line)) {
            found.insert(name);
        }
    }

    let listed: BTreeSet<String> = BOUNDED.iter().map(|(name, _)| (*name).to_owned()).collect();
    let unread: Vec<&String> = found.difference(&listed).collect();
    assert!(
        unread.is_empty(),
        "{unread:?} grows memory and never asks the memory limit. Ask with \
         `nvs_runtime::affordable` before each growth, or read what bounds it and list the file \
         in `BOUNDED`"
    );
    let stale: Vec<&String> = listed.difference(&found).collect();
    assert!(
        stale.is_empty(),
        "{stale:?} asks the memory limit now, grows nothing or is gone. Take it off `BOUNDED`"
    );
}

#[test]
fn no_member_revalidates_a_string_argument() {
    /// How many lines after an `as_str_bytes` still count as the same chain.
    /// Wide enough to span an `ok_or_else` Rust closure formatting a message, which
    /// is what every one of the nine put between the two halves.
    const WINDOW: usize = 12;

    let mut offenders: Vec<String> = Vec::new();
    for (name, text) in sources() {
        // A `#[cfg(test)]` module may hold either spelling for its own
        // reasons: building a `String` out of a member's *result* to assert on
        // it is not an argument reader re-validating anything.
        let source = text
            .split_once("\n#[cfg(test)]")
            .map_or(text.as_str(), |(head, _)| head);
        let lines: Vec<&str> = source.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            if !line.contains("as_str_bytes") {
                continue;
            }
            let end = lines.len().min(index + WINDOW);
            if lines[index..end].iter().any(|l| l.contains("from_utf8")) {
                offenders.push(format!("{name}:{}", index + 1));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "these sites read a `string`'s bytes and then re-validate them as UTF-8: {offenders:?}. \
         The tag already is that guarantee (`rule:types/conversion`), so `Value::as_text` is the whole read \
         — `crates/nvs-stdlib/src/str.rs`'s `text` is the shape to copy, and it states why the \
         O(n) pass is not worth keeping `for safety`."
    );
}

// ============================================================================
// One allocation per result
// ============================================================================

/// How many allocations `call` makes, and what it answered.
///
/// The counter is `nvs_runtime::budget`'s, which every build maintains because
/// the memory limit is read off it; this binary installs no allocator of its
/// own, and could not, since a `#[global_allocator]` is chosen once per binary
/// and `nvs-runtime` now registers one in every `not(test)` build.
///
/// **Only run in a debug build.** What the gate keeps out is no longer a
/// missing counter but an optimized one's inlining: the numbers below are
/// pinned against what an unoptimized build allocates, and nothing has measured
/// them under `--release`.
#[cfg(debug_assertions)]
fn allocations_of(
    member: nvs_runtime::NvsFn,
    args: &[nvs_runtime::Value],
) -> (usize, nvs_runtime::Value) {
    let mut ctx = nvs_runtime::Ctx::buffered();
    // Every argument, the context and the message a failure would format are
    // built outside the window on purpose: what is being counted is what the
    // member spends on its *result*.
    let before = nvs_runtime::budget::allocations();
    let answer = call_symbol(member, &mut ctx, args);
    let spent = nvs_runtime::budget::allocations() - before;
    (spent, answer.expect("the member answered"))
}

/// A `string` argument.
#[cfg(debug_assertions)]
fn arg(text: &str) -> nvs_runtime::Value {
    nvs_runtime::Value::text(text)
}

/// A draw is written into the buffer it answers with, a pass at a time, and
/// never drawn into a scratch buffer and copied — at a width past one pass, so
/// a member that allocated per pass fails too.
// covers: Core\Random::bytes
#[cfg(debug_assertions)]
#[test]
fn a_random_draw_allocates_its_result_once() {
    use nvs_runtime::Value;
    use nvs_stdlib::random::{nvs_core_random_bytes, nvs_core_random_token};

    let cases: [(&str, nvs_runtime::NvsFn); 2] = [
        ("bytes", nvs_core_random_bytes),
        ("token", nvs_core_random_token),
    ];
    for (name, member) in cases {
        let (spent, answer) = allocations_of(member, &[Value::uint(1000)]);
        assert_eq!(
            spent, 1,
            "`Core\\Random::{name}` made {spent} allocations answering one draw, and it owes \
             exactly one: the draw is written into the value it answers with"
        );
        let width = answer
            .as_bytes()
            .or_else(|| answer.as_str_bytes())
            .map(<[u8]>::len);
        assert_eq!(
            width,
            Some(if name == "bytes" { 1000 } else { 2000 }),
            "`Core\\Random::{name}` answered the wrong width, so the count above measured the \
             wrong thing"
        );
        #[expect(
            unsafe_code,
            reason = "the value came back from `call`, which transfers the \
                      reference the helper produced"
        )]
        unsafe {
            nvs_runtime::nvs_value_release(u64::from(answer.tag_byte()), answer.bits());
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_str_member_allocates_its_result_once() {
    use nvs_runtime::Value;
    use nvs_stdlib::str::{
        nvs_core_str_pad_end, nvs_core_str_pad_start, nvs_core_str_repeat, nvs_core_str_replace,
    };

    // Not every member below knows its length exactly — `replace` writes into
    // a buffer the size of its subject and grows if the replacement is longer,
    // which is why this case's replacement is not. `join` and `reverse` are
    // absent for the same reason from the other side: the first grows past a
    // capacity that only counts its separators, the second spends the `Vec` of
    // borrowed pieces a backwards read needs. What is pinned here is the rule
    // they all follow — the result is never built somewhere else and copied in.
    let cases: Vec<(&str, nvs_runtime::NvsFn, Vec<Value>)> = vec![
        (
            "replace",
            nvs_core_str_replace,
            vec![
                arg("the cat sat on the mat, and the cat stayed"),
                arg("cat"),
                arg("dog"),
                Value::bool(false),
                Value::bool(false),
                Value::uint(u64::MAX),
            ],
        ),
        (
            "padStart",
            nvs_core_str_pad_start,
            vec![arg("42"), Value::uint(12), arg("·-")],
        ),
        (
            "padEnd",
            nvs_core_str_pad_end,
            vec![arg("42"), Value::uint(12), arg("·-")],
        ),
        (
            "repeat",
            nvs_core_str_repeat,
            vec![arg("ha"), Value::uint(64)],
        ),
    ];

    for (name, member, args) in cases {
        let (spent, answer) = allocations_of(member, &args);
        assert_eq!(
            spent, 1,
            "`Core\\Str::{name}` made {spent} allocations answering one string, and it owes \
             exactly one: it writes into the allocation it answers from, at a capacity this \
             case does not make it exceed. Building a `String` and copying it in is what this \
             pins against — see `crates/nvs-stdlib/src/str.rs`'s § *A result is written once*."
        );
        assert!(
            answer.as_text().is_some_and(|text| !text.is_empty()),
            "`Core\\Str::{name}` answered something other than a non-empty `string`, so the \
             count above measured the wrong thing"
        );
        #[expect(
            unsafe_code,
            reason = "the value came back from `call`, which transfers the \
                      reference the helper produced"
        )]
        unsafe {
            nvs_runtime::nvs_value_release(u64::from(answer.tag_byte()), answer.bits());
        }
        for value in args {
            #[expect(
                unsafe_code,
                reason = "each argument was built here and holds the one \
                          reference this test owns"
            )]
            unsafe {
                nvs_runtime::nvs_value_release(u64::from(value.tag_byte()), value.bits());
            }
        }
    }
}

/// `Core\Str::format` writes its result into the `string` it returns. A
/// `string` argument is borrowed and an integer is written on the stack, so
/// the result is the only allocation. The argument list is built outside the
/// window, as the call site builds it before the call.
// covers: Core\Str::format
#[cfg(debug_assertions)]
#[test]
fn str_format_allocates_its_result_once() {
    use nvs_runtime::Value;
    use nvs_stdlib::str::nvs_core_str_format;

    let mut list = nvs_runtime::NvsArray::new();
    list.append(arg("Teapot 7 & lid"));
    list.append(Value::int(12));
    list.append(Value::int(7));
    list.append(Value::int(255));
    let args = [arg("%s costs %d.%02d (%x)"), Value::array(list)];

    let (spent, answer) = allocations_of(nvs_core_str_format, &args);
    assert_eq!(
        answer.as_text(),
        Some("Teapot 7 & lid costs 12.07 (ff)"),
        "`Core\\Str::format` returned the wrong text, so the count below measured the wrong thing"
    );
    assert_eq!(
        spent, 1,
        "`Core\\Str::format` made {spent} allocations for one call, and it owes exactly one: \
         the result. See `crates/nvs-stdlib/src/format.rs`'s `format`."
    );
    release(answer);
    for value in args {
        release(value);
    }
}

/// Hands back the one reference this test owns in `value`.
#[cfg(debug_assertions)]
fn release(value: nvs_runtime::Value) {
    #[expect(
        unsafe_code,
        reason = "every value passed here was built by this test or came back \
                  from `call`, which transfers the reference the helper produced"
    )]
    unsafe {
        nvs_runtime::nvs_value_release(u64::from(value.tag_byte()), value.bits());
    }
}

/// A packed list of `count` integers — the shape whose key is a *position*
/// rather than a stored string, and therefore the only one where synthesizing
/// a key costs an allocation at all.
#[cfg(debug_assertions)]
fn list_of(count: usize) -> nvs_runtime::Value {
    let mut list = nvs_runtime::NvsArray::new();
    for index in 0..count {
        list.append(nvs_runtime::Value::int(
            i64::try_from(index).expect("a test-sized index"),
        ));
    }
    nvs_runtime::Value::array(list)
}

#[cfg(debug_assertions)]
thread_local! {
    /// The class table of each native callback, keyed by its entry point, with
    /// the descriptor its instances are made from. Each table is built once per
    /// test thread and freed when that thread ends.
    static CALLABLE_TABLES: std::cell::RefCell<
        std::collections::HashMap<
            usize,
            (Box<nvs_runtime::ClassTable>, *const nvs_runtime::ClassDesc),
        >,
    > = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The descriptor of `invoke`'s callable class, from this thread's table.
#[cfg(debug_assertions)]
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
                        // A callable is called through `call_callable`, which reads the
                        // arity and the tags off the *object*'s own two slots rather
                        // than off this row — see `nvs_runtime::MethodRow`.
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

/// A callable value whose `invoke` is a plain Rust function.
///
/// `nvs_runtime::call_callable` reads exactly four things off a callable — its
/// class's `ClassTable::set_callable` bit, which is what makes the value a
/// callable at all, slot `CALLABLE_ARITY_SLOT`, slot `CALLABLE_PARAM_TAGS_SLOT`,
/// and the `CALLABLE_INVOKE` method's address in its class — so a test in this
/// crate can hand a `Core` member a `callable` without a compiler in front of
/// it.
/// Everything else in `nvs_ir::lower::lower_anon_fn`'s representation is
/// captured state, and a native callback captures nothing.
///
/// Every parameter is recorded as `CALLABLE_PARAM_TAG_ANY`, which is what a
/// `mixed` one gets: the callback below is a Rust function taking whatever the
/// member hands it, so there is no declared type for the tag check to hold it
/// to.
///
/// A descriptor's *address* is its identity and it must outlive every instance
/// made from it, which is the rule `nvs_stdlib::instance`'s own docs state. So
/// each `invoke`'s table is built once per test thread, in
/// [`CALLABLE_TABLES`], and freed when that thread ends. Every test releases
/// the callables it made before it returns.
#[cfg(debug_assertions)]
fn callable_of(arity: usize, invoke: nvs_runtime::NvsFn) -> nvs_runtime::Value {
    #[expect(
        unsafe_code,
        reason = "the table lives until the test's thread ends, and every \
                  instance made from it is released before — `NvsObj::new`'s \
                  whole obligation"
    )]
    let object = unsafe { nvs_runtime::NvsObj::new(callable_desc(invoke)) };
    object.set_field(
        nvs_runtime::CALLABLE_ARITY_SLOT,
        nvs_runtime::Value::int(i64::try_from(arity).expect("a small arity")),
    );
    let mut tags: u64 = 0;
    for parameter in 0..arity {
        tags |= u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY) << (parameter * 4);
    }
    object.set_field(
        nvs_runtime::CALLABLE_PARAM_TAGS_SLOT,
        nvs_runtime::Value::int(i64::from_ne_bytes(tags.to_ne_bytes())),
    );
    nvs_runtime::Value::object(object)
}

/// What every callback below does: sweep the `slots` references a compiled
/// callee would release on exit — the receiver and each parameter, which
/// `call_callable` retained on the way in — and answer `true`.
///
/// `true` rather than anything derived from the arguments so that the callback
/// itself allocates nothing: what is being counted is what the *member* spends
/// per entry.
#[cfg(debug_assertions)]
#[expect(
    unsafe_code,
    reason = "`call_callable` passes exactly `slots` live values, each retained \
              for this callee to release, and `abi::call` passes the address \
              of a live `Value` for the result — neither is expressible in the \
              signature compiled code calls through"
)]
unsafe fn swept(
    args: *const nvs_runtime::Value,
    slots: usize,
    out: *mut nvs_runtime::Value,
) -> i32 {
    for index in 0..slots {
        release(unsafe { *args.add(index) });
    }
    unsafe {
        *out = nvs_runtime::Value::bool(true);
    }
    nvs_runtime::OK
}

/// `fn ($value)` — or `fn ($carry, $value)` read from `reduce`'s side: one
/// parameter, so the receiver plus one.
#[cfg(debug_assertions)]
#[expect(unsafe_code, reason = "forwarding this callee's own contract")]
unsafe extern "C" fn declares_one(
    _ctx: *mut nvs_runtime::Ctx,
    args: *const nvs_runtime::Value,
    out: *mut nvs_runtime::Value,
) -> i32 {
    unsafe { swept(args, 2, out) }
}

/// `fn ($value, $key)`, and `reduce`'s `fn ($carry, $value)`.
#[cfg(debug_assertions)]
#[expect(unsafe_code, reason = "forwarding this callee's own contract")]
unsafe extern "C" fn declares_two(
    _ctx: *mut nvs_runtime::Ctx,
    args: *const nvs_runtime::Value,
    out: *mut nvs_runtime::Value,
) -> i32 {
    unsafe { swept(args, 3, out) }
}

/// `reduce`'s `fn ($carry, $value, $key)`.
#[cfg(debug_assertions)]
#[expect(unsafe_code, reason = "forwarding this callee's own contract")]
unsafe extern "C" fn declares_three(
    _ctx: *mut nvs_runtime::Ctx,
    args: *const nvs_runtime::Value,
    out: *mut nvs_runtime::Value,
) -> i32 {
    unsafe { swept(args, 4, out) }
}

/// A callback declaring `arity` parameters and doing nothing with them.
///
/// # Panics
///
/// If `arity` is not one this file has a callback for.
#[cfg(debug_assertions)]
fn callback(arity: usize) -> nvs_runtime::Value {
    let invoke: nvs_runtime::NvsFn = match arity {
        1 => declares_one,
        2 => declares_two,
        3 => declares_three,
        other => panic!("no native callback declares {other} parameters"),
    };
    callable_of(arity, invoke)
}

/// The key a callback never declared is never built, measured.
///
/// `map`, `filter` and `reduce` each read `nvs_runtime::callable_arity` once
/// before their walk and pass `$key` only to a callback with somewhere to put
/// it. On a packed list that key is a *rendered decimal* — one `NvsStr` per
/// entry — so the difference between the two arities is exactly one allocation
/// per element, and it is the whole of what this pins.
///
/// **The key-free run is not zero**, and the assertion is a difference for
/// that reason: `call_callable` builds the argument slice it retains, which is
/// one allocation per call whatever the callback declares. That cost is
/// identical in both runs, so subtracting them isolates the key.
#[cfg(debug_assertions)]
#[test]
fn a_one_parameter_callback_synthesizes_no_key() {
    use nvs_runtime::{NvsFn, Value};
    use nvs_stdlib::arr::{nvs_core_arr_filter, nvs_core_arr_map, nvs_core_arr_reduce};

    const ENTRIES: usize = 64;

    // Member, the arity that wants no key, the arity that does, and whatever
    // trailing arguments the member's row declares after the callback.
    let cases: Vec<(&str, NvsFn, usize, usize, Vec<Value>)> = vec![
        ("map", nvs_core_arr_map, 1, 2, Vec::new()),
        ("filter", nvs_core_arr_filter, 1, 2, Vec::new()),
        ("reduce", nvs_core_arr_reduce, 2, 3, vec![Value::int(0)]),
    ];

    for (name, member, quiet, keyed, tail) in cases {
        let mut spent = Vec::new();
        for arity in [quiet, keyed] {
            let mut args = vec![list_of(ENTRIES), callback(arity)];
            args.extend_from_slice(&tail);
            let (count, answer) = allocations_of(member, &args);
            spent.push(count);
            release(answer);
            for value in args {
                release(value);
            }
        }
        let (quiet_spent, keyed_spent) = (spent[0], spent[1]);
        assert!(
            quiet_spent <= ENTRIES + ENTRIES / 4,
            "`Core\\Arr::{name}` spent {quiet_spent} allocations over {ENTRIES} entries for a \
             {quiet}-parameter callback, and the floor is one an entry — `call_callable`'s own \
             argument slice. Anything much above that is a key being built and dropped again."
        );
        assert!(
            keyed_spent >= quiet_spent + ENTRIES,
            "`Core\\Arr::{name}` spent {quiet_spent} allocations for a {quiet}-parameter \
             callback and {keyed_spent} for a {keyed}-parameter one over {ENTRIES} entries: \
             the gap is the rendered key, so if it has closed the walk is either building one \
             for a callback that never asked or handing the other a key it did not render."
        );
    }
}

/// The second half of `crate::arr`'s module doc § *A callback that does not
/// want a key is never handed one*: `Core\Arr::sort($list)` renumbers, so it
/// reads no key — and neither does one whose `by` declares a single parameter.
///
/// **Preserving a key is not what costs anything, and measuring said so.**
/// `preserveKeys: true` over a packed list was five allocations dearer than
/// `false` over sixty-four entries, not sixty-four: `NvsArray::slot_key`
/// answers a `SlotKey::Index` while the array is packed and renders nothing,
/// so what those five bought was the `Vec` holding them. The one place a sort
/// *renders* a key is `keys[index].to_str()`, reached only when a `by` callable
/// declared somewhere to put it — which is why the gap this test asserts is
/// between two arities of `by` rather than between the two `preserveKeys`.
///
/// The no-`by` run is asserted absolutely, which the callback cases above
/// could not be: it makes no callable call at all, so there is no per-entry
/// allocation left for anything but a key. What it may spend is the handful of
/// `Vec`s the permutation and the merge scratch need, and those grow with the
/// logarithm of the entry count rather than with the count.
#[cfg(debug_assertions)]
#[test]
fn a_sort_that_renumbers_builds_no_keys() {
    use nvs_runtime::Value;
    use nvs_stdlib::arr::nvs_core_arr_sort;

    const ENTRIES: usize = 64;

    // `by`, and nothing else varying: `order` ascending, no `comparator`, and
    // `preserveKeys` false throughout — the renumbering sort that module doc
    // names.
    let mut spent = Vec::new();
    for by in [Value::null(), callback(1), callback(2)] {
        let args = vec![
            list_of(ENTRIES),
            by,
            Value::int(0),
            Value::null(),
            Value::bool(false),
        ];
        let (count, answer) = allocations_of(nvs_core_arr_sort, &args);
        spent.push(count);
        release(answer);
        for value in args {
            release(value);
        }
    }
    let (bare, quiet, keyed) = (spent[0], spent[1], spent[2]);

    assert!(
        bare < ENTRIES,
        "`Core\\Arr::sort($list)` made {bare} allocations over {ENTRIES} entries, which is at \
         least one an entry: a renumbering sort with no `by` reads no key and calls nothing, \
         so nothing in it should scale with the entry count"
    );
    assert!(
        quiet <= bare + ENTRIES + ENTRIES / 4,
        "a one-parameter `by` cost {quiet} allocations against the bare sort's {bare} over \
         {ENTRIES} entries, and it owes only `call_callable`'s argument slice per entry: \
         anything more is a key built for a callback that never declared one"
    );
    assert!(
        keyed >= quiet + ENTRIES,
        "a two-parameter `by` cost {keyed} allocations against the one-parameter `by`'s \
         {quiet} over {ENTRIES} entries: the gap is the key `keys[index].to_str()` renders, \
         so if it has closed the arity is no longer deciding anything"
    );
}

// ============================================================================
// A call by name allocates nothing
// ============================================================================

/// A compiled method's body: it releases the receiver its caller retained, and
/// answers `1`. Every argument the test passes is an `int`, which nothing
/// counts, so the receiver is the one reference to give back.
#[cfg(debug_assertions)]
#[expect(
    unsafe_code,
    reason = "compiled code's own signature, which a call by name calls through: \
              the receiver's slot and the address of a live `Value` for the result"
)]
unsafe extern "C" fn method_body(
    _ctx: *mut nvs_runtime::Ctx,
    args: *const nvs_runtime::Value,
    out: *mut nvs_runtime::Value,
) -> i32 {
    unsafe {
        drop(nvs_runtime::OwnedValue::from_raw(*args));
        *out = nvs_runtime::Value::uint(1);
    }
    nvs_runtime::OK
}

/// The `Core` member registered under `symbol`, as the function it is.
#[cfg(debug_assertions)]
fn member(symbol: &str) -> nvs_runtime::NvsFn {
    let (_, address) = nvs_stdlib::symbols()
        .into_iter()
        .find(|(name, _)| *name == symbol)
        .unwrap_or_else(|| panic!("`{symbol}` is a registered member"));
    #[expect(
        unsafe_code,
        reason = "every registered address is a `Core` member compiled with exactly this signature"
    )]
    unsafe {
        std::mem::transmute::<*const u8, nvs_runtime::NvsFn>(address)
    }
}

/// A call by name that succeeds allocates nothing, through `ClassInfo::call`
/// and through a `mixed` receiver, with one argument and with sixteen. The
/// count is zero over 8 calls and over 64, so neither a per-call cost nor a
/// one-time cost hides in it. Each parameter's tag is recorded, so the
/// argument check runs on every call.
// covers: Core\Reflect\ClassInfo::call
#[cfg(debug_assertions)]
#[test]
fn a_successful_call_by_name_allocates_nothing() {
    use nvs_runtime::{ClassTable, Ctx, ErrorClass, MethodRow, NvsFn, NvsObj, Value};

    let int_nibble = u64::from(Value::int(0).tag_byte());
    let row = |name: &str, arity: u32| MethodRow {
        name: name.into(),
        code: (method_body as NvsFn) as *const u8,
        arity,
        param_tags: (0..arity).fold(0, |word, at| word | (int_nibble << (at * 4))),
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
    };
    let mut classes = ClassTable::new();
    let id = classes.define("Counter", &[] as &[&str], &[]);
    #[expect(
        unsafe_code,
        reason = "each row's address is a function of this test that reads the slots \
                  the row declares, or one nothing here calls"
    )]
    unsafe {
        classes.set_methods(id, vec![row("one", 1), row("sixteen", 16)]);
    }
    nvs_stdlib::build_descriptions(&mut classes);
    let classes = std::sync::Arc::new(classes);
    let desc = classes.desc(id);
    let mut ctx = Ctx::buffered();
    ctx.set_runtime_error_class(ErrorClass::new(classes, id));
    #[expect(
        unsafe_code,
        reason = "the descriptor belongs to the table the context now holds for its whole life, \
                  and `Counter` declares no fields, so a fresh allocation is a whole instance"
    )]
    let subject = Value::object(unsafe { NvsObj::new(desc) });
    let info = call_symbol(member("nvs_core_reflect_for_object"), &mut ctx, &[subject])
        .expect("every object has a description");
    let reflect_call = member("nvs_core_reflect_class_info_call");

    // Everything a call reads is built before the counter is read.
    let cases = [("one", list_of(1)), ("sixteen", list_of(16))];
    let names: Vec<Value> = cases.iter().map(|(name, _)| Value::text(name)).collect();
    for ((name, list), method) in cases.iter().zip(&names) {
        for calls in [8, 64] {
            for door in ["ClassInfo::call", "a `mixed` receiver"] {
                let before = nvs_runtime::budget::allocations();
                for _ in 0..calls {
                    let answer = if door == "ClassInfo::call" {
                        call_symbol(
                            reflect_call,
                            &mut ctx,
                            &[info, subject, *method, *list, Value::null()],
                        )
                    } else {
                        nvs_runtime::call(
                            nvs_runtime::dispatch::nvs_call_erased_method::HELPER,
                            &mut ctx,
                            &[subject, *method, *list],
                        )
                    };
                    assert_eq!(
                        answer.ok().and_then(|value| value.as_uint()),
                        Some(1),
                        "`{name}` through {door} runs the method"
                    );
                }
                let spent = nvs_runtime::budget::allocations() - before;
                assert_eq!(
                    spent, 0,
                    "{calls} calls of `{name}` through {door} made {spent} allocations, and a \
                     call by name that succeeds owes none"
                );
            }
        }
    }

    for value in names.into_iter().chain(cases.map(|(_, list)| list)) {
        release(value);
    }
    release(info);
    release(subject);
}

// ============================================================================
// A description is built once, when the unit loads
// ============================================================================

/// A described unit: `Shop\Order` with two properties, an enum `Shop\Status`
/// with two cases, a context that runs the unit, and two instances of
/// `Shop\Order`.
#[cfg(debug_assertions)]
fn described_shop() -> (nvs_runtime::Ctx, [nvs_runtime::Value; 2]) {
    use nvs_runtime::{ClassTable, Ctx, ErrorClass, NvsObj, Value};

    let mut classes = ClassTable::new();
    let id = classes.define("Shop\\Order", &["id", "total"], &[]);
    classes.set_public_fields(id, vec![true, true]);
    classes.define_enum(
        "Shop\\Status",
        false,
        vec![("Open".to_owned(), 1), ("Paid".to_owned(), 2)],
    );
    nvs_stdlib::build_descriptions(&mut classes);
    let classes = std::sync::Arc::new(classes);
    let desc = classes.desc(id);
    let mut ctx = Ctx::buffered();
    ctx.set_runtime_error_class(ErrorClass::new(classes, id));
    let instances = [(); 2].map(|()| {
        #[expect(
            unsafe_code,
            reason = "the descriptor belongs to the table the context now holds for its whole \
                      life; the slots start `null`, which no member here reads"
        )]
        Value::object(unsafe { NvsObj::new(desc) })
    });
    (ctx, instances)
}

/// The three doors onto a description, each with the argument it takes.
#[cfg(debug_assertions)]
fn description_doors(
    order: nvs_runtime::Value,
) -> [(&'static str, nvs_runtime::NvsFn, nvs_runtime::Value); 3] {
    [
        (
            "forClass",
            member("nvs_core_reflect_for_class"),
            nvs_runtime::Value::text("Shop\\Order"),
        ),
        ("forObject", member("nvs_core_reflect_for_object"), order),
        (
            "EnumInfo::of",
            member("nvs_core_reflect_enum_info_of"),
            nvs_runtime::Value::text("Shop\\Status"),
        ),
    ]
}

/// Calls `door` `calls` times and returns the allocations it made, after
/// checking that every call returned an object.
#[cfg(debug_assertions)]
fn description_allocations(
    ctx: &mut nvs_runtime::Ctx,
    door: nvs_runtime::NvsFn,
    argument: nvs_runtime::Value,
    calls: usize,
) -> usize {
    let before = nvs_runtime::budget::allocations();
    for _ in 0..calls {
        let info = call_symbol(door, ctx, &[argument]).expect("the door returns");
        assert!(info.obj_ptr().is_some(), "the class is declared");
        release(info);
    }
    nvs_runtime::budget::allocations() - before
}

/// `forClass` and `forObject` return the description built when the unit
/// loaded, so a call allocates nothing, over 8 calls and over 64.
// covers: Core\Reflect::forClass
// covers: Core\Reflect::forObject
#[cfg(debug_assertions)]
#[test]
fn a_description_allocates_nothing() {
    let (mut ctx, [order, other]) = described_shop();
    let doors = description_doors(order);
    for &(name, door, argument) in doors.iter().take(2) {
        for calls in [8, 64] {
            let spent = description_allocations(&mut ctx, door, argument, calls);
            assert_eq!(
                spent, 0,
                "{calls} calls of `{name}` made {spent} allocations, and a description is built \
                 once when the unit loads"
            );
        }
    }
    let [(_, _, name), _, (_, _, status)] = doors;
    for value in [name, status, order, other] {
        release(value);
    }
}

/// `EnumInfo::of` returns the description built when the unit loaded, so a
/// call allocates nothing, over 8 calls and over 64.
// covers: Core\Reflect\EnumInfo::of
#[cfg(debug_assertions)]
#[test]
fn a_description_of_an_enum_allocates_nothing() {
    let (mut ctx, [order, other]) = described_shop();
    let [(_, _, name), _, (_, door, argument)] = description_doors(order);
    for calls in [8, 64] {
        let spent = description_allocations(&mut ctx, door, argument, calls);
        assert_eq!(
            spent, 0,
            "{calls} calls of `EnumInfo::of` made {spent} allocations, and a description is \
             built once when the unit loads"
        );
    }
    for value in [name, argument, order, other] {
        release(value);
    }
}

/// Two calls return the same object: `forClass` twice, `forObject` on two
/// instances of the class, and `EnumInfo::of` twice.
// covers: Core\Reflect::forClass
// covers: Core\Reflect::forObject
// covers: Core\Reflect\EnumInfo::of
#[cfg(debug_assertions)]
#[test]
fn a_description_is_the_same_object_twice() {
    let (mut ctx, [order, other]) = described_shop();
    let [
        (_, for_class, name),
        (_, for_object, _),
        (_, enum_of, status),
    ] = description_doors(order);
    let mut describe = |door: nvs_runtime::NvsFn, argument: nvs_runtime::Value| {
        let info = call_symbol(door, &mut ctx, &[argument]).expect("the door returns");
        let address = info.obj_ptr().expect("the class is declared");
        release(info);
        address
    };
    let by_name = describe(for_class, name);
    assert_eq!(describe(for_class, name), by_name, "`forClass` twice");
    assert_eq!(
        describe(for_object, order),
        by_name,
        "`forObject` and `forClass`"
    );
    assert_eq!(
        describe(for_object, other),
        by_name,
        "`forObject` on a second instance"
    );
    let enum_info = describe(enum_of, status);
    assert_eq!(describe(enum_of, status), enum_info, "`EnumInfo::of` twice");
    for value in [name, status, order, other] {
        release(value);
    }
}

// ============================================================================
// A roster is built once per request
// ============================================================================

/// `Shop\Order`'s description in the request `ctx` runs.
#[cfg(debug_assertions)]
fn order_info(ctx: &mut nvs_runtime::Ctx) -> nvs_runtime::Value {
    let name = nvs_runtime::Value::text("Shop\\Order");
    let info = call_symbol(member("nvs_core_reflect_for_class"), ctx, &[name])
        .expect("`forClass` returns");
    release(name);
    info
}

/// `properties()` in `ctx`, as the array it returned. The member is resolved
/// once, because a lookup by name builds the list of every symbol.
#[cfg(debug_assertions)]
fn properties_of(ctx: &mut nvs_runtime::Ctx, info: nvs_runtime::Value) -> nvs_runtime::Value {
    static PROPERTIES: std::sync::OnceLock<nvs_runtime::NvsFn> = std::sync::OnceLock::new();
    let properties = *PROPERTIES.get_or_init(|| member("nvs_core_reflect_class_info_properties"));
    let listed = call_symbol(properties, ctx, &[info]).expect("the roster always returns");
    assert!(
        listed.array_ptr().is_some(),
        "`properties` returns an array"
    );
    listed
}

/// The first `properties()` call in a request builds its array, and every
/// later call in that request returns the same array and allocates nothing,
/// over 8 calls and over 64. A second request builds its own array.
// covers: Core\Reflect\ClassInfo::properties
#[cfg(debug_assertions)]
#[test]
fn a_roster_is_built_once_per_request() {
    let (mut ctx, [order, other]) = described_shop();
    let info = order_info(&mut ctx);
    let first = properties_of(&mut ctx, info);
    for calls in [8, 64] {
        // The values are released after the window, so it counts the calls.
        let mut returned = Vec::with_capacity(calls);
        let before = nvs_runtime::budget::allocations();
        for _ in 0..calls {
            returned.push(properties_of(&mut ctx, info));
        }
        let spent = nvs_runtime::budget::allocations() - before;
        for again in returned {
            assert_eq!(
                again.array_ptr(),
                first.array_ptr(),
                "a later call in the request returns the same array"
            );
            release(again);
        }
        assert_eq!(
            spent, 0,
            "{calls} later calls of `properties` made {spent} allocations, and the array is \
             built once per request"
        );
    }

    // A second request of the same unit.
    let mut second = nvs_runtime::Ctx::buffered();
    second.set_runtime_error_class(ctx.class_table().expect("the unit is installed"));
    let before = nvs_runtime::budget::allocations();
    let own = properties_of(&mut second, info);
    assert!(
        nvs_runtime::budget::allocations() > before,
        "the first call of a request builds its array"
    );
    assert_ne!(
        own.array_ptr(),
        first.array_ptr(),
        "no array is shared by two requests"
    );
    for value in [own, first, info, order, other] {
        release(value);
    }
}

/// A program that writes to the roster it got changes its own copy. The
/// array the request keeps is unchanged, and the next call returns it.
// covers: Core\Reflect\ClassInfo::properties
#[cfg(debug_assertions)]
#[test]
fn a_roster_written_by_the_program_separates() {
    let (mut ctx, [order, other]) = described_shop();
    let info = order_info(&mut ctx);
    let listed = properties_of(&mut ctx, info);
    let kept = listed.array_ptr();
    #[expect(
        unsafe_code,
        reason = "`properties` returned one reference to this array, and the handle takes it over"
    )]
    let mut written = unsafe { nvs_runtime::NvsArray::from_raw(kept.expect("an array")) };
    written.append(nvs_runtime::Value::int(7));
    assert_eq!(written.count(), 3, "the program's copy has the new entry");
    let written = nvs_runtime::Value::array(written);
    assert_ne!(
        written.array_ptr(),
        kept,
        "the write separated, because the request still keeps the array"
    );

    let again = properties_of(&mut ctx, info);
    assert_eq!(
        again.array_ptr(),
        kept,
        "the next call returns the kept array"
    );
    #[expect(
        unsafe_code,
        reason = "`again` is a live array this frame owns, and the handle only borrows it"
    )]
    let count = std::mem::ManuallyDrop::new(unsafe {
        nvs_runtime::NvsArray::from_raw(again.array_ptr().expect("an array"))
    })
    .count();
    assert_eq!(count, 2, "the kept array still lists the two properties");
    for value in [written, again, info, order, other] {
        release(value);
    }
}

/// Calls a member found by its symbol. A symbol carries no arity for
/// `nvs_runtime::call` to check, so each caller passes the member's whole
/// argument list.
#[cfg(debug_assertions)]
fn call_symbol(
    function: nvs_runtime::NvsFn,
    ctx: &mut nvs_runtime::Ctx,
    args: &[nvs_runtime::Value],
) -> Result<nvs_runtime::Value, i32> {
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
