//! The debug viewer's demo history: weeks of spool records for the shop app under
//! `viewer/demo/app/`, written into a data folder's spool for `nvs debug` to read.
//!
//! `bun nv viewer --demo` runs it and then serves a copy of the app, so the viewer shows weeks of
//! traffic and the live requests on top. `viewer/demo/README.md` is the home of the demo.
//!
//!     cargo run --example debug_demo -- --app <app copy> --data <data folder> [--weeks <n>] [--follow]
//!
//! **Every kind is written.** Each record kind, event kind, run kind, run outcome, cache tier, body
//! form, copy reason and elided form is a name in [`Tally::required`], built from matches that name
//! every variant, so a kind added to the spool fails this build until the demo writes it. The run
//! ends with an error when the history it wrote misses one.
//!
//! **Every site is the app's.** Each file and line a record names is found in the app's own text
//! by a needle ([`Sites::find`]), so the source view, the editor links and the coverage heatmap open
//! real code, and a needle the app no longer has stops the run with the file it looked in.
//!
//! **The history is the same on every run.** One seeded generator draws every value, and only the
//! times move with the clock. `--follow` writes no history: it writes one request every few seconds
//! until it is stopped, so the stream and the error count move while the viewer is open.

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a developer tool that prints its own progress"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nvs_ir::copies::Reason;
use nvs_runtime::spool::{
    Body, BodyOf, BodyPart, CacheTier, CloseCause, Connection, ConnectionFrame, ConnectionOf,
    ConnectionPhase, Copies, CopyCount, Coverage, DeadJob, Dropped, Dump, Event, EventKind,
    Exception, FaultCause, FireOutcome, Frame, FrameWay, Input, Line, Link, Log, LogSource, Mail,
    MailPart, Outcome, Profile, Query, QuerySite, Queue, QueueState, Record, Refused, Request,
    Response, Run, RunOf, RunOutcome, Schedule, ScheduleEntry, ScheduleFire, Stack, Test,
    TestOutcome, Trace as TraceFile, fault_line,
};

const SECOND_US: u64 = 1_000_000;
const MINUTE_US: u64 = 60 * SECOND_US;
const HOUR_US: u64 = 60 * MINUTE_US;
const DAY_US: u64 = 24 * HOUR_US;

/// A spool file is sealed past this size, well under the spool's own 4 MiB.
const FILE_BYTES: usize = 2 << 20;

/// The memory limit every request and run reports: 128 MiB.
const MEMORY_LIMIT: u64 = 128 << 20;

/// When a capture is armed on a day that has one: at 14:00, for 15 minutes.
const CAPTURE_AT: u64 = 14 * HOUR_US;
const CAPTURE_WINDOW: u64 = 15 * MINUTE_US;

/// The key a developer connects to the remote debug service with.
const CAPTURE_KEY: &str = "ana";

/// A roll of [`Demo::request`] that places an order.
const ORDER_ROLL: u64 = 800;

/// The capture armed at `at`: every third day, the developer `ana` arms the point `checkout`,
/// which `Shop\Checkout::place` names with `Core\Debug::recordIfArmed`, from [`CAPTURE_AT`] for
/// [`CAPTURE_WINDOW`]. Its id is the day's number, and `None` outside a window.
fn armed_capture(at: u64) -> Option<u64> {
    let day = at / DAY_US;
    let since = at % DAY_US;
    (day.is_multiple_of(3) && (CAPTURE_AT..CAPTURE_AT + CAPTURE_WINDOW).contains(&since))
        .then_some(day % 1000 + 1)
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("debug_demo: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args = Args::parse()?;
    let sites = Sites::read(&args.app)?;
    let spool = args.data.join("debug").join("spool");
    let profiles = args.data.join("demo-profiles");
    for dir in [&spool, &profiles] {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create `{}`: {e}", dir.display()))?;
    }
    let mut demo = Demo {
        rng: Rng(0x005e_ed0f_de30),
        sites,
        spool,
        profiles,
        tally: Tally::default(),
        orders: 1000,
        jobs: Vec::new(),
        connections: 0,
        faults: 0,
    };
    if args.follow {
        return demo.follow();
    }
    let written = demo.history(now_us(), args.weeks)?;
    let missing = demo.tally.missing();
    if !missing.is_empty() {
        return Err(format!("the history misses {}", missing.join(", ")));
    }
    println!(
        "debug_demo: {} lines over {} weeks, every kind of record included",
        written, args.weeks
    );
    Ok(())
}

struct Args {
    app: PathBuf,
    data: PathBuf,
    weeks: u64,
    follow: bool,
}

impl Args {
    fn parse() -> Result<Self, String> {
        const USAGE: &str =
            "usage: debug_demo --app <app folder> --data <data folder> [--weeks <n>] [--follow]";
        let mut app = None;
        let mut data = None;
        let mut weeks = 3;
        let mut follow = false;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--app" => app = args.next().map(PathBuf::from),
                "--data" => data = args.next().map(PathBuf::from),
                "--weeks" => {
                    weeks = args
                        .next()
                        .and_then(|n| n.parse().ok())
                        .filter(|n| (1..=12).contains(n))
                        .ok_or("--weeks takes a number from 1 to 12")?;
                }
                "--follow" => follow = true,
                _ => return Err(USAGE.to_owned()),
            }
        }
        Ok(Self {
            app: app.ok_or(USAGE)?,
            data: data.ok_or(USAGE)?,
            weeks,
            follow,
        })
    }
}

fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX))
}

/// A small seeded generator (SplitMix64), so every run draws the same history.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number from `low` to `high`, both included.
    fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }

    /// `true` `per_mille` times in a thousand.
    fn chance(&mut self, per_mille: u64) -> bool {
        self.next() % 1000 < per_mille
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        let n = u64::try_from(from.len()).unwrap_or(1);
        &from[usize::try_from(self.next() % n).unwrap_or(0)]
    }

    fn hex(&mut self, digits: usize) -> String {
        let mut out = String::with_capacity(digits);
        while out.len() < digits {
            out.push_str(&format!("{:016x}", self.next()));
        }
        out.truncate(digits);
        out
    }
}

/// One file and line of the app, with the hash of the file's text that a query or copy site has.
#[derive(Clone)]
struct Site {
    file: String,
    line: u32,
    hash: String,
}

impl Site {
    fn query(&self) -> QuerySite {
        QuerySite {
            file: self.file.clone(),
            line: self.line,
            hash: self.hash.clone(),
        }
    }

    fn frame(&self, function: &str) -> Frame {
        Frame {
            function: function.to_owned(),
            file: Some(self.file.clone()),
            line: Some(self.line),
        }
    }
}

/// A statement the app runs, with the site that runs it.
#[derive(Clone)]
struct Sql {
    site: Site,
    sql: String,
}

/// A route of the app: its method, its pattern, its handler and the handler's site.
#[derive(Clone)]
struct Route {
    method: &'static str,
    route: &'static str,
    handler: &'static str,
    site: Site,
}

/// Every site of the app the history names, each found in the app's text.
struct Sites {
    home: Route,
    products: Route,
    product: Route,
    api_products: Route,
    cart: Route,
    order: Route,
    order_show: Route,
    login: Route,
    report: Route,
    health: Route,
    list_products: Sql,
    one_product: Sql,
    reviews: Sql,
    reviewer: Sql,
    stock: Sql,
    insert_order: Sql,
    update_stock: Sql,
    one_order: Sql,
    find_user: Sql,
    receipt_sent: Sql,
    clean_up: Sql,
    add_product: Sql,
    report_queries: Vec<Sql>,
    cache_get: Site,
    cache_set: Site,
    session: Site,
    dump: Site,
    dump_product: Site,
    dump_report: Site,
    dump_job: Site,
    start_profile: Site,
    start_trace: Site,
    throw_stock: Site,
    throw_stock_error: Site,
    place_order: Site,
    mail_send: Site,
    receipt_job: Site,
    cleanup_job: Site,
    import_command: Site,
    test_total: Site,
    test_empty: Site,
    test_discount: Site,
}

/// The app's files, read once.
struct Source {
    root: PathBuf,
    files: BTreeMap<String, (String, String)>,
}

impl Source {
    /// The site of the first line of `file` that contains `needle`.
    fn find(&mut self, file: &str, needle: &str) -> Result<Site, String> {
        if !self.files.contains_key(file) {
            let path = self.root.join(file);
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
            let hash = blake3::hash(text.as_bytes()).to_hex().to_string();
            self.files.insert(file.to_owned(), (text, hash));
        }
        let (text, hash) = &self.files[file];
        let index = text
            .lines()
            .position(|line| line.contains(needle))
            .ok_or_else(|| format!("`{file}` has no line with `{needle}`: update `Sites::read`"))?;
        Ok(Site {
            file: file.to_owned(),
            line: u32::try_from(index + 1).unwrap_or(u32::MAX),
            hash: hash.clone(),
        })
    }

    fn sql(&mut self, file: &str, sql: &str) -> Result<Sql, String> {
        Ok(Sql {
            site: self.find(file, sql)?,
            sql: sql.to_owned(),
        })
    }
}

impl Sites {
    fn read(app: &Path) -> Result<Self, String> {
        let mut src = Source {
            root: app.to_owned(),
            files: BTreeMap::new(),
        };
        let mut route = |method, route: &'static str, handler, file: &str, needle: &str| {
            Ok::<_, String>(Route {
                method,
                route,
                handler,
                site: src.find(file, needle)?,
            })
        };
        let catalog = "src/Catalog.nvs";
        let checkout = "src/Checkout.nvs";
        let admin = "src/Admin.nvs";
        let home = route("GET", "/", "Shop\\Catalog::home", catalog, "function home(")?;
        let products = route(
            "GET",
            "/products",
            "Shop\\Catalog::list",
            catalog,
            "function list(",
        )?;
        let product = route(
            "GET",
            "/products/{id}",
            "Shop\\Catalog::show",
            catalog,
            "function show(",
        )?;
        let api_products = route(
            "GET",
            "/api/products",
            "Shop\\Catalog::api",
            catalog,
            "function api(",
        )?;
        let cart = route(
            "POST",
            "/cart",
            "Shop\\Checkout::addToCart",
            checkout,
            "function addToCart(",
        )?;
        let order = route(
            "POST",
            "/orders",
            "Shop\\Checkout::place",
            checkout,
            "function place(",
        )?;
        let order_show = route(
            "GET",
            "/orders/{id}",
            "Shop\\Checkout::show",
            checkout,
            "function show(",
        )?;
        let login = route(
            "POST",
            "/login",
            "Shop\\Admin::login",
            admin,
            "function login(",
        )?;
        let report = route(
            "GET",
            "/admin/report",
            "Shop\\Admin::report",
            admin,
            "function report(",
        )?;
        let health = route(
            "GET",
            "/health",
            "Shop\\Admin::health",
            admin,
            "function health(",
        )?;
        let store = "src/Store.nvs";
        // The report's five statements are each run by one private method, on one line.
        let count = src.find(store, "$this->db->query($sql, [])")?;
        let mut report_queries = Vec::new();
        for sql in [
            "select count(*) as n from orders",
            "select coalesce(sum(total), 0) as n from orders",
            "select coalesce(sum(quantity), 0) as n from orders",
            "select count(*) as n from products where stock = 0",
            "select count(*) as n from reviews",
        ] {
            src.find(store, sql)?;
            report_queries.push(Sql {
                site: count.clone(),
                sql: sql.to_owned(),
            });
        }
        Ok(Self {
            home,
            products,
            product,
            api_products,
            cart,
            order,
            order_show,
            login,
            report,
            health,
            list_products: src.sql(store, "select id, name, price, stock from products order by name")?,
            one_product: src.sql(store, "select id, name, price, stock from products where id = ?")?,
            reviews: src.sql(store, "select reviewer_id, stars, body from reviews where product_id = ? order by id")?,
            reviewer: src.sql(store, "select name from reviewers where id = ?")?,
            stock: src.sql(store, "select stock from products where id = ?")?,
            insert_order: src.sql(store, "insert into orders (product_id, quantity, total, email, created_at) values (?, ?, ?, ?, ?)")?,
            update_stock: src.sql(store, "update products set stock = stock - ? where id = ?")?,
            one_order: src.sql(store, "select o.id, o.product_id, o.quantity, o.total, o.email, p.stock from orders o join products p on p.id = o.product_id where o.id = ?")?,
            find_user: src.sql(store, "select id, password_hash from users where email = ?")?,
            receipt_sent: src.sql(store, "update orders set receipt_sent = 1 where id = ?")?,
            clean_up: src.sql(store, "delete from orders where quantity = 0 and created_at < ?")?,
            add_product: src.sql(store, "insert into products (name, price, stock) values (?, ?, ?)")?,
            report_queries,
            cache_get: src.find(catalog, "$cache->get('products')")?,
            cache_set: src.find(catalog, "$cache->put('products'")?,
            session: src.find(checkout, "Session::setShortLived('cart'")?,
            dump: src.find(checkout, "Debug::dump($order)")?,
            dump_product: src.find(catalog, "Debug::dump($product)")?,
            dump_report: src.find(admin, "Debug::dump($numbers)")?,
            dump_job: src.find("jobs/receipt.nvs", "Debug::dump($given)")?,
            start_profile: src.find(admin, "Debug::startProfile(")?,
            start_trace: src.find(admin, "Debug::startTrace(")?,
            throw_stock: src.find(checkout, "throw new OutOfStock(")?,
            throw_stock_error: src.find(store, "throw new StockError(")?,
            place_order: src.find(store, "function placeOrder(")?,
            mail_send: src.find(checkout, "Mail::send('shop'")?,
            receipt_job: src.find("jobs/receipt.nvs", "markReceiptSent(")?,
            cleanup_job: src.find("jobs/cleanup.nvs", "cleanUp(")?,
            import_command: src.find("bin/import.nvs", "addProduct(")?,
            test_total: src.find("tests/CartTest.nvs", "function aTotalAddsEachLine(")?,
            test_empty: src.find("tests/CartTest.nvs", "function anEmptyCartCostsNothing(")?,
            test_discount: src.find("tests/CartTest.nvs", "function aDiscountCodeLowersTheTotal(")?,
        })
    }
}

/// The names of every kind the history must contain, and the ones it wrote.
#[derive(Default)]
struct Tally(BTreeSet<String>);

const fn record_name(record: &Record) -> &'static str {
    match record {
        Record::Request(_) => "record:request",
        Record::Event(_) => "record:event",
        Record::Dump(_) => "record:dump",
        Record::Log(_) => "record:log",
        Record::Body(_) => "record:body",
        Record::Dropped(_) => "record:dropped",
        Record::Profile(_) => "record:profile",
        Record::Trace(_) => "record:trace",
        Record::Coverage(_) => "record:coverage",
        Record::Copies(_) => "record:copies",
        Record::Run(_) => "record:run",
        Record::Mail(_) => "record:mail",
        Record::Test(_) => "record:test",
        Record::Schedule(_) => "record:schedule",
        Record::Queue(_) => "record:queue",
        Record::Connection(_) => "record:connection",
    }
}

const RECORDS: [&str; 16] = [
    "record:request",
    "record:event",
    "record:dump",
    "record:log",
    "record:body",
    "record:dropped",
    "record:profile",
    "record:trace",
    "record:coverage",
    "record:copies",
    "record:run",
    "record:mail",
    "record:test",
    "record:schedule",
    "record:queue",
    "record:connection",
];

const fn event_name(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Call => "event:call",
        EventKind::Gc => "event:gc",
        EventKind::Spawn => "event:spawn",
        EventKind::Query => "event:query",
        EventKind::Http => "event:http",
        EventKind::Cache => "event:cache",
        EventKind::Session => "event:session",
        EventKind::File => "event:file",
        EventKind::Mail => "event:mail",
        EventKind::Queue => "event:queue",
        EventKind::Ldap => "event:ldap",
        EventKind::Imap => "event:imap",
        EventKind::FileTransfer => "event:file_transfer",
        EventKind::Redis => "event:redis",
        EventKind::Transaction => "event:transaction",
        EventKind::Migration => "event:migration",
        EventKind::Fault => "event:fault",
    }
}

const EVENTS: [EventKind; 17] = [
    EventKind::Call,
    EventKind::Gc,
    EventKind::Spawn,
    EventKind::Query,
    EventKind::Http,
    EventKind::Cache,
    EventKind::Session,
    EventKind::File,
    EventKind::Mail,
    EventKind::Queue,
    EventKind::Ldap,
    EventKind::Imap,
    EventKind::FileTransfer,
    EventKind::Redis,
    EventKind::Transaction,
    EventKind::Migration,
    EventKind::Fault,
];

/// Every fault cause, in the order the demo's faults take turns.
const FAULTS: [FaultCause; 6] = [
    FaultCause::Panic,
    FaultCause::MemoryLimit,
    FaultCause::CpuTime,
    FaultCause::Timeout,
    FaultCause::OutputLimit,
    FaultCause::Tls,
];

const fn run_name(of: RunOf) -> &'static str {
    match of {
        RunOf::Schedule => "run:schedule",
        RunOf::Queue => "run:queue",
        RunOf::Command => "run:command",
    }
}

const fn outcome_name(outcome: RunOutcome) -> &'static str {
    match outcome {
        RunOutcome::Ok => "outcome:ok",
        RunOutcome::Failed => "outcome:failed",
        RunOutcome::Cancelled => "outcome:cancelled",
    }
}

const fn tier_name(tier: CacheTier) -> &'static str {
    match tier {
        CacheTier::Memory => "tier:memory",
        CacheTier::Redis => "tier:redis",
    }
}

const fn body_of_name(of: BodyOf) -> &'static str {
    match of {
        BodyOf::Request => "body-part:request",
        BodyOf::Response => "body-part:response",
        BodyOf::Output => "body-part:output",
    }
}

const fn test_name(outcome: TestOutcome) -> &'static str {
    match outcome {
        TestOutcome::Passed => "test:passed",
        TestOutcome::Failed => "test:failed",
        TestOutcome::Skipped => "test:skipped",
        TestOutcome::Flaky => "test:flaky",
    }
}

const REASONS: [Reason; 5] = [
    Reason::ReadAfterChange,
    Reason::FailureAfterChange,
    Reason::StillUsed,
    Reason::SlotKept,
    Reason::CalleeUnknown,
];

/// The forms a body, an exception and an elided record take, which no enum names.
const FORMS: [&str; 16] = [
    "body:text",
    "body:binary",
    "body:chunked",
    "body:cut",
    "body:withheld",
    "body:unread",
    "body:replaced",
    "body:unchecked",
    "exception:previous",
    "exception:frames-cut",
    "elided:dump",
    "elided:log",
    "elided:coverage",
    "elided:copies",
    "elided:mail",
    "request:captured",
];

impl Tally {
    fn note(&mut self, name: &str) {
        if !self.0.contains(name) {
            self.0.insert(name.to_owned());
        }
    }

    fn line(&mut self, record: &Record) {
        self.note(record_name(record));
        let exception = match record {
            Record::Request(request) => request.exception.as_ref(),
            Record::Run(run) => run.exception.as_ref(),
            _ => None,
        };
        if let Some(exception) = exception {
            if !exception.stack.previous.is_empty() {
                self.note("exception:previous");
            }
            if exception.stack.frames_cut {
                self.note("exception:frames-cut");
            }
        }
        match record {
            Record::Event(event) => {
                self.note(event_name(event.event));
                if let Some(tier) = event.outcome.tier {
                    self.note(tier_name(tier));
                }
                if let Some(cause) = event.outcome.cause {
                    self.note(&format!("fault:{}", cause.as_str()));
                }
            }
            Record::Run(run) => {
                self.note(run_name(run.of));
                self.note(outcome_name(run.outcome));
            }
            Record::Body(part) => self.note(body_of_name(part.of)),
            Record::Test(test) => self.note(test_name(test.outcome)),
            Record::Connection(connection) => {
                self.note(&format!("connection:{}", connection.of.as_str()));
                if let Some(cause) = connection.cause {
                    self.note(&format!("close:{}", cause.as_str()));
                }
            }
            Record::Schedule(schedule) => {
                for last in schedule
                    .entries
                    .iter()
                    .filter_map(|entry| entry.last.as_ref())
                {
                    self.note(&format!("fire:{}", last.outcome.as_str()));
                }
            }
            Record::Request(request) => {
                if let Some(cause) = request.refused {
                    self.note(&format!("refused:{}", cause.name()));
                }
                if request.capture.is_some() {
                    self.note("request:captured");
                }
            }
            Record::Log(Log {
                source: Some(source),
                ..
            }) => self.note(&format!("server:{}", source.name())),
            Record::Copies(copies) => {
                for site in &copies.sites {
                    self.note(&format!("copies:{}", site.reason));
                }
            }
            _ => {}
        }
    }

    fn required() -> Vec<String> {
        let mut all: Vec<String> = RECORDS.iter().map(|&s| s.to_owned()).collect();
        all.extend(EVENTS.iter().map(|&k| event_name(k).to_owned()));
        for of in [RunOf::Schedule, RunOf::Queue, RunOf::Command] {
            all.push(run_name(of).to_owned());
        }
        for outcome in [RunOutcome::Ok, RunOutcome::Failed, RunOutcome::Cancelled] {
            all.push(outcome_name(outcome).to_owned());
        }
        for tier in [CacheTier::Memory, CacheTier::Redis] {
            all.push(tier_name(tier).to_owned());
        }
        for of in [BodyOf::Request, BodyOf::Response, BodyOf::Output] {
            all.push(body_of_name(of).to_owned());
        }
        all.extend(TestOutcome::ALL.iter().map(|&o| test_name(o).to_owned()));
        all.extend(
            FireOutcome::ALL
                .iter()
                .map(|outcome| format!("fire:{}", outcome.as_str())),
        );
        all.extend(REASONS.iter().map(|r| format!("copies:{}", r.name())));
        for of in [ConnectionOf::Websocket, ConnectionOf::EventStream] {
            all.push(format!("connection:{}", of.as_str()));
        }
        for cause in [
            CloseCause::Peer,
            CloseCause::Returned,
            CloseCause::Error,
            CloseCause::Limit,
            CloseCause::Cancelled,
        ] {
            all.push(format!("close:{}", cause.as_str()));
        }
        all.extend(
            FAULTS
                .iter()
                .map(|cause| format!("fault:{}", cause.as_str())),
        );
        all.extend(FORMS.iter().map(|&s| s.to_owned()));
        all.extend(
            LogSource::ALL
                .iter()
                .map(|source| format!("server:{}", source.name())),
        );
        all.extend(
            Refused::ALL
                .iter()
                .map(|cause| format!("refused:{}", cause.name())),
        );
        all
    }

    fn missing(&self) -> Vec<String> {
        Self::required()
            .into_iter()
            .filter(|name| !self.0.contains(name))
            .collect()
    }
}

/// One process's spool writer: its id, its next line number and the file it fills.
struct Writer {
    id: String,
    seq: u64,
    file: u32,
    text: String,
}

impl Writer {
    fn new(pid: u64, start_us: u64, thread: u64) -> Self {
        Self {
            id: format!("{pid}-{}-{thread}", start_us / 1000),
            seq: 0,
            file: 0,
            text: String::new(),
        }
    }

    fn seal(&mut self, spool: &Path) -> Result<(), String> {
        if self.text.is_empty() {
            return Ok(());
        }
        let path = spool.join(format!("{}.{}.spool", self.id, self.file));
        std::fs::write(&path, &self.text)
            .map_err(|e| format!("cannot write `{}`: {e}", path.display()))?;
        self.file += 1;
        self.text.clear();
        Ok(())
    }
}

/// The lines of one request or run, gathered before they are written in time order.
struct Trace {
    id: String,
    span: String,
    lines: Vec<(u64, Record)>,
}

impl Trace {
    fn new(rng: &mut Rng) -> Self {
        Self {
            id: rng.hex(32),
            span: rng.hex(16),
            lines: Vec::new(),
        }
    }

    fn push(&mut self, at_us: u64, record: Record) {
        self.lines.push((at_us, record));
    }

    fn event(&mut self, kind: EventKind, label: &str, start_us: u64, end_us: u64) -> &mut Event {
        self.lines.push((
            end_us,
            Record::Event(Box::new(Event {
                event: kind,
                label: label.to_owned(),
                start_us,
                end_us,
                status: None,
                query: None,
                target: None,
                site: None,
                outcome: Outcome::default(),
            })),
        ));
        let Some((_, Record::Event(event))) = self.lines.last_mut() else {
            unreachable!("an event was just pushed");
        };
        event
    }
}

/// What one request does, before its events are laid out in time.
struct Plan {
    route: Option<Route>,
    method: &'static str,
    path: String,
    query: String,
    status: u16,
    exception: Option<Exception>,
    request_body: Body,
    response_type: &'static str,
    response_body: Body,
    response_parts: Vec<BodyPart>,
    location: Option<String>,
    refused: Option<Refused>,
}

struct Demo {
    rng: Rng,
    sites: Sites,
    spool: PathBuf,
    profiles: PathBuf,
    tally: Tally,
    orders: u64,
    /// The queue runs the requests pushed, written after the request that pushed them.
    jobs: Vec<Trace>,
    /// The connections written so far. The next one's kind and close cause follow from it, so
    /// a week of history has both kinds and every cause.
    connections: u64,
    /// The faults written so far. The next one's cause follows from it, so a week of history has
    /// every cause.
    faults: u64,
}

const AGENTS: [&str; 5] = [
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15",
    "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148",
    "curl/8.10.1",
];

const MISSING_PATHS: [&str; 6] = [
    "/wp-login.php",
    "/.env",
    "/favicon.ico",
    "/products/old-catalog",
    "/admin.php",
    "/robots.txt",
];

const NAMES: [&str; 8] = [
    "Ada", "Grace", "Linus", "Margaret", "Ken", "Barbara", "Dennis", "Frances",
];

impl Demo {
    /// The weeks before `now`, one writer per day, and a few lost records along the way.
    fn history(&mut self, now: u64, weeks: u64) -> Result<u64, String> {
        let days = weeks * 7;
        let first_day = (now / DAY_US - days) * DAY_US;
        let mut written = 0;
        for day in 0..=days {
            let day_start = first_day + day * DAY_US;
            let mut writer = Writer::new(4000 + day, day_start, 0);
            let mut traces = Vec::new();
            // A weekday has more traffic than a weekend, and one day had a bad deploy.
            // Day 0 of Unix time was a Thursday, so Monday is 0 and Sunday is 6.
            let weekday = (day_start / DAY_US + 3) % 7;
            let base = if weekday >= 5 { 3 } else { 8 };
            let bad_deploy = day == days.saturating_sub(9);
            let slow_week = (days.saturating_sub(6)..days.saturating_sub(2)).contains(&day);
            for hour in 0..24u64 {
                let shape = [
                    1, 1, 1, 1, 1, 2, 3, 6, 9, 11, 12, 12, 10, 11, 12, 12, 11, 9, 8, 7, 5, 4, 2, 1,
                ][usize::try_from(hour).unwrap_or(0)];
                let count = base * shape / 4 + self.rng.range(0, 3);
                for _ in 0..count {
                    let start = day_start + hour * HOUR_US + self.rng.range(0, HOUR_US - 1);
                    if start + 5 * MINUTE_US > now {
                        continue;
                    }
                    traces.push(self.request(start, None, bad_deploy, slow_week));
                    traces.append(&mut self.jobs);
                }
            }
            // On a day with a capture, the developer who armed it places three test orders.
            if armed_capture(day_start + CAPTURE_AT).is_some() {
                for n in 1..=3 {
                    let start = day_start + CAPTURE_AT + n * 3 * MINUTE_US;
                    if start + 5 * MINUTE_US <= now {
                        traces.push(self.request(start, Some(ORDER_ROLL), bad_deploy, slow_week));
                        traces.append(&mut self.jobs);
                    }
                }
            }
            // The nightly cleanup at 03:00, and the import a few times a week.
            let cleanup = day_start + 3 * HOUR_US;
            if cleanup < now {
                let outcome = match day % 11 {
                    4 => RunOutcome::Failed,
                    8 => RunOutcome::Cancelled,
                    _ => RunOutcome::Ok,
                };
                traces.push(self.cleanup(cleanup, outcome));
            }
            if weekday == 1 || weekday == 3 {
                let at = day_start + 6 * HOUR_US + self.rng.range(0, HOUR_US);
                if at < now {
                    traces.push(self.import(at, day % 5 == 3));
                }
            }
            // A developer runs the tests on most working days.
            if weekday < 5 {
                let at = day_start + 10 * HOUR_US + self.rng.range(0, 4 * HOUR_US);
                if at < now {
                    traces.push(self.test_run(at, day % 6 == 2, day % 9 == 4));
                }
            }
            traces.push(self.server(day_start, day, bad_deploy));
            traces.sort_by_key(|t| t.lines.first().map_or(0, |(at, _)| *at));
            for trace in &mut traces {
                written += self.write(&mut writer, trace)?;
            }
            // A full spool lost a few records twice in the history.
            if day == days / 3 || day == days - 4 {
                let mut lost = Trace::new(&mut self.rng);
                let records = self.rng.range(3, 40);
                lost.push(
                    day_start + 15 * HOUR_US,
                    Record::Dropped(Dropped { records, files: 1 }),
                );
                written += self.write(&mut writer, &mut lost)?;
            }
            writer.seal(&self.spool)?;
        }
        Ok(written)
    }

    /// One request every few seconds until the process is stopped.
    fn follow(&mut self) -> Result<(), String> {
        // A seed of its own, so no live trace id repeats one of the history's.
        self.rng = Rng(now_us());
        let mut writer = Writer::new(std::process::id().into(), now_us(), 1);
        println!("debug_demo: writing a request every few seconds; stop with Ctrl+C");
        loop {
            std::thread::sleep(Duration::from_millis(self.rng.range(1500, 6000)));
            let mut traces = vec![self.request(now_us(), None, false, false)];
            traces.append(&mut self.jobs);
            for trace in &mut traces {
                self.write(&mut writer, trace)?;
            }
            writer.seal(&self.spool)?;
        }
    }

    fn write(&mut self, writer: &mut Writer, trace: &mut Trace) -> Result<u64, String> {
        trace.lines.sort_by_key(|(at, _)| *at);
        let mut count = 0;
        for (at_us, record) in trace.lines.drain(..) {
            // A `dropped` line and a server's own line belong to no request.
            let traced = !matches!(
                &record,
                Record::Dropped(_)
                    | Record::Schedule(_)
                    | Record::Queue(_)
                    | Record::Log(Log {
                        source: Some(_),
                        ..
                    })
            );
            let trace_id = traced.then(|| trace.id.clone());
            self.tally.line(&record);
            let line = Line {
                writer: writer.id.clone(),
                seq: writer.seq,
                trace: trace_id,
                at_us,
                record,
            };
            writer.seq += 1;
            let text = serde_json::to_string(&line)
                .map_err(|e| format!("a line does not serialize: {e}"))?;
            writer.text.push_str(&text);
            writer.text.push('\n');
            count += 1;
            if writer.text.len() >= FILE_BYTES {
                writer.seal(&self.spool)?;
            }
        }
        Ok(count)
    }

    /// One request at `start`. `roll` picks its route where it is given, and the generator
    /// otherwise. `bad_deploy` makes orders fail far more often, and `slow_week` makes the
    /// report's queries slow.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per route reads as the app does"
    )]
    fn request(
        &mut self,
        start: u64,
        roll: Option<u64>,
        bad_deploy: bool,
        slow_week: bool,
    ) -> Trace {
        let mut t = Trace::new(&mut self.rng);
        let roll = roll.unwrap_or_else(|| self.rng.range(0, 999));
        let mut at = start + self.rng.range(80, 400);
        let route_of = |r: &Route| Some(r.clone());
        let mut plan = Plan {
            route: None,
            method: "GET",
            path: String::new(),
            query: String::new(),
            status: 200,
            exception: None,
            request_body: Body::default(),
            response_type: "text/html; charset=utf-8",
            response_body: Body::default(),
            response_parts: Vec::new(),
            location: None,
            refused: None,
        };
        match roll {
            // The home page reads the session.
            0..=179 => {
                plan.route = route_of(&self.sites.home);
                plan.path = "/".to_owned();
                at = self.session(&mut t, at, "read");
                at = self.call(&mut t, at, "Shop\\Pages::layout");
                plan.response_body = Body::of(self.page("Shop").as_bytes(), false);
            }
            // The product list reads through the cache.
            180..=389 => {
                plan.route = route_of(&self.sites.products);
                plan.path = "/products".to_owned();
                if self.rng.chance(300) {
                    plan.query = format!("page={}", self.rng.range(2, 4));
                }
                let hit = self.rng.chance(820);
                at = self.cache(
                    &mut t,
                    at,
                    &self.sites.cache_get.clone(),
                    "Core\\Cache\\Store::get",
                    Some(hit),
                );
                if !hit {
                    let sql = self.sites.list_products.clone();
                    let rows = self.rng.range(12, 40);
                    at = self.query(&mut t, at, &sql, rows, 300, 1800);
                    at = self.cache(
                        &mut t,
                        at,
                        &self.sites.cache_set.clone(),
                        "Core\\Cache\\Store::set",
                        None,
                    );
                }
                plan.response_body = Body::of(self.page("Products").as_bytes(), false);
            }
            // One product, with one reviewer query per review.
            390..=609 => {
                let id = self.rng.range(1, 9);
                plan.route = route_of(&self.sites.product);
                if id > 7 {
                    plan.path = format!("/products/{}", self.rng.range(90, 999));
                    let sql = self.sites.one_product.clone();
                    at = self.query(&mut t, at, &sql, 0, 120, 600);
                    plan.status = 404;
                    plan.response_body = Body::of(b"<h1>Not found</h1>", false);
                } else {
                    plan.path = format!("/products/{id}");
                    let sql = self.sites.one_product.clone();
                    at = self.query(&mut t, at, &sql, 1, 120, 600);
                    let reviews = self.rng.range(0, 9);
                    let sql = self.sites.reviews.clone();
                    at = self.query(&mut t, at, &sql, reviews, 150, 900);
                    let sql = self.sites.reviewer.clone();
                    for _ in 0..reviews {
                        at = self.query(&mut t, at, &sql, 1, 60, 300);
                    }
                    at = self.dump_product(&mut t, at, id);
                    if self.rng.chance(150) {
                        self.coverage(&mut t, at, &self.sites.product.site.clone());
                    }
                    if self.rng.chance(60) {
                        self.copies(&mut t, at, &[Reason::StillUsed]);
                    }
                    plan.response_body = Body::of(self.page("Product").as_bytes(), false);
                }
            }
            // The JSON list, now and then too large to keep in one line.
            610..=689 => {
                plan.route = route_of(&self.sites.api_products);
                plan.path = "/api/products".to_owned();
                plan.response_type = "application/json";
                let sql = self.sites.list_products.clone();
                let rows = self.rng.range(12, 40);
                at = self.query(&mut t, at, &sql, rows, 300, 1500);
                if self.rng.chance(120) {
                    let cut = self.rng.chance(300);
                    let (body, parts) = self.chunked(cut);
                    plan.response_body = body;
                    plan.response_parts = parts;
                } else {
                    plan.response_body = Body::of(
                        br#"{"products":[{"id":1,"name":"Kettle","price":3900}]}"#,
                        false,
                    );
                }
            }
            // A cart form.
            690..=779 => {
                plan.route = route_of(&self.sites.cart);
                plan.method = "POST";
                plan.path = "/cart".to_owned();
                let form = format!(
                    "product={}&quantity={}",
                    self.rng.range(1, 20),
                    self.rng.range(1, 3)
                );
                plan.request_body = Body {
                    declared: Some(form.len() as u64),
                    ..Body::of(form.as_bytes(), false)
                };
                at = self.session(&mut t, at, "write");
                plan.status = 303;
                plan.location = Some("/cart".to_owned());
            }
            // An order: the busiest handler, and the one that throws.
            780..=869 => {
                plan.route = route_of(&self.sites.order);
                plan.method = "POST";
                plan.path = "/orders".to_owned();
                let product = self.rng.range(1, 7);
                let form = format!(
                    "product={product}&quantity=1&email={}%40example.com",
                    self.rng.pick(&NAMES).to_lowercase()
                );
                plan.request_body = Body {
                    declared: Some(form.len() as u64),
                    ..Body::of(form.as_bytes(), false)
                };
                let sql = self.sites.one_product.clone();
                at = self.query(&mut t, at, &sql, 1, 120, 600);
                let sql = self.sites.stock.clone();
                at = self.query(&mut t, at, &sql, 1, 80, 400);
                // Product 3 is sold out, so every order of it throws.
                if self.rng.chance(if bad_deploy { 450 } else { 45 }) {
                    let product = 3;
                    plan.status = 500;
                    plan.exception = Some(self.out_of_stock(product));
                    at = self.log(
                        &mut t,
                        at,
                        "error",
                        "an order failed",
                        &[("product", product.into())],
                    );
                } else {
                    self.orders += 1;
                    let order = self.orders;
                    // `Store::placeOrder` writes the order and the stock in one transaction.
                    let began = at;
                    let sql = self.sites.insert_order.clone();
                    at = self.query(&mut t, at, &sql, 1, 200, 900);
                    let sql = self.sites.update_stock.clone();
                    at = self.query(&mut t, at, &sql, 1, 150, 700);
                    at += 120;
                    let event = t.event(
                        EventKind::Transaction,
                        "Core\\Db\\Connection::runTransaction",
                        began,
                        at,
                    );
                    event.outcome.peer = Some("shop".to_owned());
                    at = self.dump(&mut t, at, order, product);
                    if self.rng.chance(250) {
                        let left = self.rng.range(1, 3);
                        at = self.log(
                            &mut t,
                            at,
                            "warning",
                            "stock is low",
                            &[("product", product.into()), ("left", left.into())],
                        );
                    }
                    at = self.mail_event(&mut t, at, order);
                    at = self.queue_event(&mut t, at);
                    plan.status = 303;
                    plan.location = Some(format!("/orders/{order}"));
                    // The receipt job runs a little later, as its own run.
                    let job_start = at + self.rng.range(2, 50) * SECOND_US;
                    let job = self.receipt(job_start, order);
                    self.jobs.push(job);
                }
            }
            // One order page.
            870..=909 => {
                plan.route = route_of(&self.sites.order_show);
                let id = self.rng.range(1000, self.orders.max(1001));
                plan.path = format!("/orders/{id}");
                let sql = self.sites.one_order.clone();
                at = self.query(&mut t, at, &sql, 1, 100, 500);
                plan.response_body = Body::of(self.page("Order").as_bytes(), false);
            }
            // A login. The password never reaches the record, and some bodies are secret.
            910..=949 => {
                plan.route = route_of(&self.sites.login);
                plan.method = "POST";
                plan.path = "/login".to_owned();
                if self.rng.chance(100) {
                    plan.request_body = Body {
                        read: true,
                        declared: Some(52),
                        withheld: true,
                        ..Body::default()
                    };
                } else {
                    let text = format!(
                        "email={}%40example.com&password=[redacted]",
                        self.rng.pick(&NAMES).to_lowercase()
                    );
                    plan.request_body = Body {
                        declared: Some(text.len() as u64),
                        replaced: vec!["password".to_owned()],
                        ..Body::of(text.as_bytes(), false)
                    };
                }
                // A login is limited per address, and the count is kept in the shared store.
                at = self.client_event(
                    &mut t,
                    at,
                    EventKind::Redis,
                    "Core\\RateLimit::consume",
                    "shared",
                    400,
                );
                let sql = self.sites.find_user.clone();
                at = self.query(&mut t, at, &sql, 1, 100, 400);
                // Staff sign in with their directory account.
                at = self.client_event(
                    &mut t,
                    at,
                    EventKind::Ldap,
                    "Core\\Ldap\\Connection::authenticate",
                    "staff",
                    50,
                );
                if self.rng.chance(200) {
                    plan.status = 401;
                    at = self.log(
                        &mut t,
                        at,
                        "info",
                        "a login failed",
                        &[("reason", "wrong password".into())],
                    );
                } else {
                    at = self.session(&mut t, at, "regenerate");
                    plan.status = 303;
                    plan.location = Some("/admin/report".to_owned());
                }
            }
            // The report: slow, with an outside call, a file, a process and a profile.
            950..=969 => {
                plan.route = route_of(&self.sites.report);
                plan.path = "/admin/report".to_owned();
                at = self.report(&mut t, at, slow_week, &mut plan);
            }
            // The health check.
            970..=984 => {
                plan.route = route_of(&self.sites.health);
                plan.path = "/health".to_owned();
                plan.response_type = "text/plain; charset=utf-8";
                plan.response_body = Body::of(b"ok", false);
                // One monitor posts a plain-text ping, which the record keeps unchecked.
                if roll == 970 {
                    plan.method = "POST";
                    plan.request_body = Body {
                        declared: Some(4),
                        unchecked: true,
                        ..Body::of(b"ping", false)
                    };
                }
            }
            // A request the server refused before or while the program ran.
            985..=991 => self.refused(&mut plan),
            // A path no route has, and a binary file the server sends as it is.
            _ => {
                plan.path = (*self.rng.pick(&MISSING_PATHS)).to_owned();
                if plan.path == "/favicon.ico" {
                    plan.response_type = "image/x-icon";
                    plan.response_body = Body::of(&[0, 0, 1, 0, 1, 0, 16, 16, 0xff, 0xfe], false);
                    self.tally.note("body:binary");
                } else {
                    plan.status = 404;
                    plan.response_body = Body::of(b"<h1>Not found</h1>", false);
                }
            }
        }
        if self.rng.chance(40) {
            let gc_end = at + self.rng.range(200, 4000);
            t.event(EventKind::Gc, "collect", at, gc_end);
            at = gc_end;
        }
        let end = at + self.rng.range(50, 400);
        self.finish(&mut t, start, end, plan);
        t
    }

    /// The request line and its input and response, once its events are laid out.
    fn finish(&mut self, t: &mut Trace, start: u64, end: u64, plan: Plan) {
        let mut headers = vec![
            ("Host".to_owned(), "127.0.0.1:8150".to_owned()),
            (
                "User-Agent".to_owned(),
                (*self.rng.pick(&AGENTS)).to_owned(),
            ),
            (
                "Accept".to_owned(),
                "text/html,application/json;q=0.9,*/*;q=0.8".to_owned(),
            ),
        ];
        if self.rng.chance(700) {
            headers.push(("Cookie".to_owned(), "[redacted]".to_owned()));
        }
        if plan.method == "POST" {
            headers.push((
                "Content-Type".to_owned(),
                "application/x-www-form-urlencoded".to_owned(),
            ));
        }
        let mut response_headers = vec![("Content-Type".to_owned(), plan.response_type.to_owned())];
        if let Some(location) = &plan.location {
            response_headers.push(("Location".to_owned(), location.clone()));
        }
        self.note_body(&plan.request_body, plan.method == "POST");
        self.note_body(&plan.response_body, true);
        for part in plan.response_parts {
            t.push(end, Record::Body(part));
        }
        if plan.method == "POST" && self.rng.chance(20) {
            // A body the handler never read, but whose length the client declared.
            let part = BodyPart {
                of: BodyOf::Request,
                offset: 0,
                text: Some("note=hello".to_owned()),
                base64: None,
            };
            t.push(end, Record::Body(part));
        }
        let bytes_in = plan.request_body.declared.unwrap_or(0);
        let bytes_out = plan
            .response_body
            .text
            .as_ref()
            .map_or(0, |s| s.len() as u64);
        let route = plan.route.as_ref();
        let request = Request {
            span: Some(t.span.clone()),
            start_us: start,
            duration_us: end - start,
            method: route.map_or(plan.method, |r| r.method).to_owned(),
            route: route.map(|r| r.route.to_owned()),
            path: plan.path,
            status: plan.status,
            memory_peak: Some(self.rng.range(1, 40) << 20),
            memory_limit: Some(MEMORY_LIMIT),
            handler: route.map(|r| r.handler.to_owned()),
            bytes_in: Some(bytes_in),
            bytes_out: Some(bytes_out),
            refused: plan.refused,
            capture: route
                .filter(|r| r.handler == "Shop\\Checkout::place")
                .and_then(|_| armed_capture(start)),
            exception: plan.exception,
            input: Some(Input {
                query: plan.query,
                headers,
                body: plan.request_body,
            }),
            response: Some(Response {
                headers: response_headers,
                body: plan.response_body,
            }),
        };
        t.push(end, Record::Request(Box::new(request)));
    }

    fn note_body(&mut self, body: &Body, expected: bool) {
        if !body.read {
            if expected {
                self.tally.note("body:unread");
            }
            return;
        }
        if body.withheld {
            self.tally.note("body:withheld");
        } else if body.chunks.is_some() {
            self.tally.note("body:chunked");
        } else if body.base64.is_some() {
            self.tally.note("body:binary");
        } else if body.text.is_some() {
            self.tally.note("body:text");
        }
        if body.cut {
            self.tally.note("body:cut");
        }
        if !body.replaced.is_empty() {
            self.tally.note("body:replaced");
        }
        if body.unchecked {
            self.tally.note("body:unchecked");
        }
    }

    /// A response body over the inline size, written as body lines of 1 MiB at most.
    fn chunked(&mut self, cut: bool) -> (Body, Vec<BodyPart>) {
        let item = r#"{"id":1,"name":"Kettle","price":3900,"stock":12},"#;
        let mut text = String::from(r#"{"products":["#);
        while text.len() < 70 << 10 {
            text.push_str(item);
        }
        text.push_str(r#"{"id":2,"name":"Teapot","price":2400,"stock":3}]}"#);
        let part = BodyPart {
            of: BodyOf::Response,
            offset: 0,
            text: Some(text),
            base64: None,
        };
        let body = Body {
            read: true,
            declared: None,
            text: None,
            base64: None,
            cut,
            chunks: Some(1),
            withheld: false,
            replaced: Vec::new(),
            unchecked: false,
        };
        (body, vec![part])
    }

    fn page(&self, title: &str) -> String {
        format!("<!doctype html><title>{title}</title><h1>{title}</h1><p>Welcome to the shop.</p>")
    }

    fn query(&mut self, t: &mut Trace, at: u64, sql: &Sql, rows: u64, low: u64, high: u64) -> u64 {
        let end = at + self.rng.range(low, high);
        let event = t.event(
            EventKind::Query,
            &format!("sqlite shop {}", sql.sql),
            at,
            end,
        );
        event.query = Some(Query {
            driver: "sqlite".to_owned(),
            sql: sql.sql.clone(),
            rows: Some(rows),
            site: Some(sql.site.query()),
        });
        end + self.rng.range(10, 80)
    }

    fn cache(
        &mut self,
        t: &mut Trace,
        at: u64,
        site: &Site,
        label: &str,
        hit: Option<bool>,
    ) -> u64 {
        let end = at + self.rng.range(8, 120);
        let tier = if self.rng.chance(700) {
            CacheTier::Memory
        } else {
            CacheTier::Redis
        };
        let event = t.event(EventKind::Cache, label, at, end);
        event.target = Some("products".to_owned());
        event.site = Some(site.query());
        event.outcome.hit = hit;
        event.outcome.tier = Some(tier);
        event.outcome.peer = Some(
            match tier {
                CacheTier::Memory => "memory",
                CacheTier::Redis => "shared",
            }
            .to_owned(),
        );
        end + 10
    }

    fn session(&mut self, t: &mut Trace, at: u64, what: &str) -> u64 {
        let end = at + self.rng.range(20, 200);
        let site = self.sites.session.query();
        let event = t.event(
            EventKind::Session,
            &format!("Core\\Session::{what}"),
            at,
            end,
        );
        event.target = Some("cart".to_owned());
        event.site = Some(site);
        end + 10
    }

    fn call(&mut self, t: &mut Trace, at: u64, function: &str) -> u64 {
        let end = at + self.rng.range(100, 900);
        let status = self.rng.chance(30).then_some(1);
        t.event(EventKind::Call, function, at, end).status = status;
        end
    }

    fn log(
        &mut self,
        t: &mut Trace,
        at: u64,
        level: &str,
        message: &str,
        fields: &[(&str, serde_json::Value)],
    ) -> u64 {
        let elided = self.rng.chance(15);
        if elided {
            self.tally.note("elided:log");
        }
        let fields = if elided {
            serde_json::Map::new()
        } else {
            fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect()
        };
        t.push(
            at,
            Record::Log(Log {
                level: level.to_owned(),
                message: message.to_owned(),
                fields,
                elided,
                source: None,
            }),
        );
        at + 20
    }

    /// The server's own lines for one day: a deploy's start at 05:00, a reload most days, and on
    /// the bad deploy's day a program that did not compile. The cleanup's lines are its own, and a
    /// queue and a lease line come every few days. Each is a `log` line with no trace id, as
    /// `nvs serve` writes it.
    fn server(&mut self, day_start: u64, day: u64, bad_deploy: bool) -> Trace {
        let mut t = Trace::new(&mut self.rng);
        let fields =
            |pairs: &[(&str, serde_json::Value)]| -> serde_json::Map<String, serde_json::Value> {
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect()
            };
        let mut line = |at: u64, source, level: &str, message: &str, more| {
            t.push(
                at,
                Record::Log(Log {
                    level: level.to_owned(),
                    message: message.to_owned(),
                    fields: more,
                    elided: false,
                    source: Some(source),
                }),
            );
        };
        let start = day_start + 5 * HOUR_US;
        let none = serde_json::Map::new;
        line(
            start,
            LogSource::Start,
            "info",
            "read the configuration from nvs.toml",
            none(),
        );
        line(
            start + 2_000,
            LogSource::Start,
            "warn",
            "`[server] trusted_proxies` is empty, so the client address is the socket's",
            none(),
        );
        let reload = start + 2 * HOUR_US + day % 7 * 11 * MINUTE_US;
        line(
            reload,
            LogSource::Reload,
            "info",
            "configuration reloaded",
            fields(&[
                ("changed", serde_json::json!(["nvs.toml"])),
                ("applied", serde_json::json!(["limits.memory"])),
                ("ignored", serde_json::json!(["server.workers"])),
                ("invalidated", serde_json::json!(0)),
            ]),
        );
        line(
            reload + 1_000,
            LogSource::Reload,
            "warn",
            "configuration restart pending",
            fields(&[
                ("key", serde_json::json!("server.workers")),
                ("running", serde_json::json!("4")),
                ("written", serde_json::json!("8")),
            ]),
        );
        if bad_deploy {
            line(
                start + 9 * MINUTE_US,
                LogSource::Compile,
                "error",
                "program reload failed",
                fields(&[
                    ("entry", serde_json::json!("src/Checkout.nvs")),
                    ("file", serde_json::json!("src/Checkout.nvs")),
                    ("line", serde_json::json!(12)),
                    ("error", serde_json::json!("`$order` is not defined")),
                ]),
            );
        }
        line(
            day_start + 3 * HOUR_US,
            LogSource::Schedule,
            "info",
            "arming 2 scheduled entries",
            none(),
        );
        if day % 3 == 1 {
            line(
                start + 30 * MINUTE_US,
                LogSource::Queue,
                "info",
                "it holds no `failed_at` column",
                none(),
            );
        }
        if day % 4 == 2 {
            line(
                start + 4 * HOUR_US,
                LogSource::Lease,
                "warn",
                "the lease for `cleanup` was not renewed: the database did not answer",
                none(),
            );
        }
        // The developer opens the viewer's link each morning.
        line(
            day_start + 8 * HOUR_US + day % 5 * 7 * MINUTE_US,
            LogSource::Viewer,
            "info",
            "A browser signed in to the debug viewer with the token.",
            fields(&[
                ("address", serde_json::json!("127.0.0.1")),
                (
                    "user_agent",
                    serde_json::json!("Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Firefox/140.0"),
                ),
            ]),
        );
        // On a day with a capture, `ana` connects to the remote debug service, arms the point
        // `checkout` and disconnects once it ended. On other days a scanner presents a key
        // nobody listed now and then.
        let capture_at = day_start + CAPTURE_AT;
        let address = || ("address", serde_json::json!("203.0.113.24"));
        if let Some(n) = armed_capture(capture_at) {
            let id = format!("{}-{n}", 4000 + day);
            let key = || ("key", serde_json::json!(CAPTURE_KEY));
            line(
                capture_at - MINUTE_US,
                LogSource::Remote,
                "info",
                &format!("`{CAPTURE_KEY}` connected to the remote debug service."),
                fields(&[key(), address()]),
            );
            line(
                capture_at,
                LogSource::Remote,
                "info",
                &format!("`{CAPTURE_KEY}` armed the capture `{id}`."),
                fields(&[
                    key(),
                    ("capture", serde_json::json!(id)),
                    (
                        "scope",
                        serde_json::json!(r#"{"kind":"point","name":"checkout"}"#),
                    ),
                    ("address", serde_json::Value::Null),
                ]),
            );
            line(
                capture_at + CAPTURE_WINDOW,
                LogSource::Remote,
                "info",
                &format!("The capture `{id}` of `{CAPTURE_KEY}` ended: window."),
                fields(&[
                    key(),
                    ("capture", serde_json::json!(id)),
                    ("end", serde_json::json!("window")),
                    ("address", serde_json::Value::Null),
                ]),
            );
            line(
                capture_at + CAPTURE_WINDOW + 2 * MINUTE_US,
                LogSource::Remote,
                "info",
                &format!("`{CAPTURE_KEY}` disconnected from the remote debug service."),
                fields(&[key(), address()]),
            );
        } else if day % 4 == 1 {
            line(
                day_start + 2 * HOUR_US + day % 6 * 13 * MINUTE_US,
                LogSource::Remote,
                "warning",
                "A key that `[debug.remote] keys` does not list tried to connect to the remote \
                 debug service.",
                fields(&[
                    (
                        "presented",
                        serde_json::json!("ed25519:Zm9yZ2VkLWtleS1mcm9tLWEtc2Nhbm5lci1ib3QhISE="),
                    ),
                    ("skipped", serde_json::json!(0)),
                    ("address", serde_json::json!("198.51.100.7")),
                ]),
            );
        }
        // The schedule snapshot after the nightly cleanup's fire. On the bad deploy's day the
        // script did not compile, and every fifth day it threw.
        let (outcome, message) = if bad_deploy {
            (
                FireOutcome::NotStarted,
                Some("jobs/cleanup.nvs:4: `$cutoff` is not defined".to_owned()),
            )
        } else if day % 5 == 3 {
            (
                FireOutcome::Failed,
                Some("Core\\Db\\QueryError: database is locked".to_owned()),
            )
        } else {
            (FireOutcome::Ran, None)
        };
        let fired = day_start + 3 * HOUR_US + 2 * SECOND_US;
        t.push(
            fired,
            Record::Schedule(Schedule {
                entries: vec![ScheduleEntry {
                    name: "nightly-cleanup".to_owned(),
                    script: "jobs/cleanup.nvs".to_owned(),
                    cron: Some("0 3 * * *".to_owned()),
                    on: None,
                    timezone: None,
                    fleet: false,
                    armed: true,
                    reason: None,
                    next_us: Some(day_start + 27 * HOUR_US),
                    last: Some(ScheduleFire {
                        at_us: fired,
                        outcome,
                        message,
                    }),
                }],
            }),
        );
        // The queue snapshot: the receipts the morning's orders pushed, and the jobs that failed
        // until they were moved to the dead-letter table.
        let dead = day % 4;
        t.push(
            start + 30 * MINUTE_US + SECOND_US,
            Record::Queue(Queue {
                connection: "shop".to_owned(),
                queues: vec![QueueState {
                    name: "default".to_owned(),
                    pending: 3 + day % 5,
                    due: 1 + day % 3,
                    failed: day % 2,
                    dead,
                    dead_jobs: (0..dead)
                        .map(|n| DeadJob {
                            id: i64::try_from(day * 10 + n).unwrap_or(i64::MAX),
                            job: "jobs/receipt.nvs".to_owned(),
                            at_us: start + n * 7 * MINUTE_US,
                            attempts: 5,
                            error: "Core\\Mail\\SendError: the mail server did not answer"
                                .to_owned(),
                        })
                        .collect(),
                }],
            }),
        );
        t
    }

    fn dump(&mut self, t: &mut Trace, at: u64, order: u64, product: u64) -> u64 {
        let tree = serde_json::json!({
            "$class": "Shop\\Order",
            "$id": self.rng.range(1, 40),
            "$properties": {
                "id": order,
                "productId": product,
                "quantity": 1,
                "total": self.rng.range(900, 9900),
                "email": format!("{}@example.com", self.rng.pick(&NAMES).to_lowercase()),
                "stockLeft": self.rng.range(0, 30),
            }
        });
        let site = self.sites.dump.clone();
        self.dump_value(t, at, &site, tree)
    }

    /// `Catalog::show` dumps the product it found.
    fn dump_product(&mut self, t: &mut Trace, at: u64, id: u64) -> u64 {
        let (name, price) = *self.rng.pick(&[
            ("Coffee mug", 1200),
            ("City poster", 2500),
            ("Sticker pack", 400),
            ("Tote bag", 1800),
            ("Notebook", 790),
        ]);
        let tree = serde_json::json!({
            "$class": "Shop\\Product",
            "$id": self.rng.range(1, 40),
            "$properties": { "id": id, "name": name, "price": price, "stock": self.rng.range(0, 40) }
        });
        let site = self.sites.dump_product.clone();
        self.dump_value(t, at, &site, tree)
    }

    /// One dump of one argument, now and then too large to keep, which the record then says. A
    /// record keeps the list of the arguments, each as the JSON rendering spells a value: an
    /// instance is `$class`, `$id` and `$properties`.
    fn dump_value(&mut self, t: &mut Trace, at: u64, site: &Site, tree: serde_json::Value) -> u64 {
        let elided = self.rng.chance(20);
        let tree = if elided {
            self.tally.note("elided:dump");
            serde_json::Value::Null
        } else {
            serde_json::Value::Array(vec![tree])
        };
        t.push(
            at,
            Record::Dump(Dump {
                file: site.file.clone(),
                line: site.line,
                tree,
                elided,
                withheld: false,
            }),
        );
        at + 30
    }

    fn mail_event(&mut self, t: &mut Trace, at: u64, order: u64) -> u64 {
        let end = at + self.rng.range(300, 2500);
        let ok = !self.rng.chance(30);
        let label = if ok {
            "Core\\Mail::send"
        } else {
            "Core\\Mail::send failed"
        };
        let event = t.event(EventKind::Mail, label, at, end);
        event.outcome.recipients = Some(1);
        event.outcome.ok = Some(ok);
        event.outcome.peer = Some("shop".to_owned());
        event.outcome.error = (!ok).then(|| "IOError".to_owned());

        let elided = self.rng.chance(40);
        if elided {
            self.tally.note("elided:mail");
        }
        let to = format!("{}@example.com", self.rng.pick(&NAMES).to_lowercase());
        let attachments = if self.rng.chance(300) {
            vec![MailPart {
                name: format!("invoice-{order}.pdf"),
                media_type: "application/pdf".to_owned(),
                content_id: None,
                size: 18_432,
                base64: if elided {
                    String::new()
                } else {
                    "JVBERi0xLjQK".to_owned()
                },
            }]
        } else {
            Vec::new()
        };
        let mail = Mail {
            endpoint: "shop".to_owned(),
            message_id: format!("{}@example.com", self.rng.hex(24)),
            from: "shop@example.com".to_owned(),
            from_name: Some("Shop".to_owned()),
            to: vec![to],
            bcc: vec!["orders@example.com".to_owned()],
            subject: format!("Your order {order}"),
            text: if elided { String::new() } else { format!("Thank you for order {order}.\n") },
            html_written: (!elided).then(|| format!("<style>p {{ color: #333 }} .dark {{ color: #fff }}</style><p>Thank you for order {order}.</p>")),
            html: (!elided).then(|| format!("<style>.dark {{ color: #fff; }}</style><p style=\"color: #333\">Thank you for order {order}.</p>")),
            kept_css: vec![".dark { color: #fff; }".to_owned()],
            attachments,
            unsubscribe: Some("<https://shop.example.com/unsubscribe>".to_owned()),
            elided,
            ..Mail::default()
        };
        t.push(end, Record::Mail(Box::new(mail)));
        end + 20
    }

    /// One outbound call of `kind` to `peer` that takes a few milliseconds. One call in
    /// `fails_in` throws an `IOError`, and its label then ends in ` failed`.
    fn client_event(
        &mut self,
        t: &mut Trace,
        at: u64,
        kind: EventKind,
        member: &str,
        peer: &str,
        fails_in: u64,
    ) -> u64 {
        let end = at + self.rng.range(1_500, 25_000);
        let failed = self.rng.chance(fails_in);
        let label = if failed {
            format!("{member} failed")
        } else {
            member.to_owned()
        };
        let event = t.event(kind, &label, at, end);
        event.outcome.peer = Some(peer.to_owned());
        event.outcome.error = failed.then(|| "IOError".to_owned());
        end
    }

    fn queue_event(&mut self, t: &mut Trace, at: u64) -> u64 {
        let end = at + self.rng.range(40, 200);
        let event = t.event(EventKind::Queue, "Core\\Queue::push", at, end);
        event.outcome.peer = Some("receipts".to_owned());
        event.outcome.queue = Some("receipts".to_owned());
        event.outcome.job = Some(self.sites.receipt_job.file.clone());
        event.outcome.delay_ms = Some(0);
        end + 10
    }

    fn coverage(&mut self, t: &mut Trace, at: u64, handler: &Site) {
        let elided = self.rng.chance(50);
        if elided {
            self.tally.note("elided:coverage");
        }
        let mut lines = BTreeMap::new();
        if !elided {
            for n in 0..12 {
                lines.insert(
                    handler.line + n,
                    if n == 6 { self.rng.range(2, 9) } else { 1 },
                );
            }
        }
        let files = if elided {
            BTreeMap::new()
        } else {
            BTreeMap::from([(handler.file.clone(), lines)])
        };
        t.push(
            at,
            Record::Coverage(Coverage {
                span: Some(t.span.clone()),
                files,
                elided,
            }),
        );
    }

    fn copies(&mut self, t: &mut Trace, at: u64, reasons: &[Reason]) {
        let elided = self.rng.chance(50);
        if elided {
            self.tally.note("elided:copies");
        }
        let site = self.sites.report.site.clone();
        let mut sites = Vec::new();
        if !elided {
            for (n, reason) in reasons.iter().enumerate() {
                sites.push(CopyCount {
                    file: site.file.clone(),
                    line: site.line + 2 + u32::try_from(n).unwrap_or(0),
                    hash: site.hash.clone(),
                    reason: reason.name().to_owned(),
                    copies: self.rng.range(1, 30),
                    units: self.rng.range(4, 4000),
                });
            }
        }
        t.push(
            at,
            Record::Copies(Copies {
                span: Some(t.span.clone()),
                sites,
                elided,
            }),
        );
    }

    /// A request refused for one of the causes other than a missing path, with the status and
    /// the request the server answers that cause for.
    fn refused(&mut self, plan: &mut Plan) {
        let cause = *self.rng.pick(&Refused::ALL);
        plan.refused = Some(cause);
        plan.path = "/products".to_owned();
        match cause {
            Refused::Csrf => {
                plan.route = Some(self.sites.cart.clone());
                plan.method = "POST";
                plan.path = "/cart".to_owned();
                plan.status = 403;
            }
            Refused::Origin => {
                plan.method = "OPTIONS";
                plan.path = "/api/products".to_owned();
                plan.status = 403;
            }
            Refused::BodyLimit => {
                plan.method = "POST";
                plan.path = "/orders".to_owned();
                plan.status = 413;
                plan.request_body = Body {
                    declared: Some(self.rng.range(20, 60) << 20),
                    ..Body::default()
                };
            }
            Refused::NotFound => {
                plan.path = (*self.rng.pick(&MISSING_PATHS)).to_owned();
                plan.status = 404;
            }
            Refused::Host => {
                plan.path = "/".to_owned();
                plan.status = 421;
                plan.response_type = "text/plain; charset=utf-8";
                plan.response_body = Body::of(
                    b"421 Misdirected Request: this development server does not answer for the host \"shop.test\".\n",
                    false,
                );
            }
            Refused::Capacity => plan.status = 503,
            Refused::Method => {
                plan.method = "PURGE";
                plan.status = 501;
            }
            Refused::Malformed => {
                plan.path = "/static/../nvs.toml".to_owned();
                plan.status = 400;
            }
            Refused::Capability => {
                plan.route = Some(self.sites.order.clone());
                plan.method = "POST";
                plan.path = "/orders".to_owned();
                plan.status = 500;
                plan.exception = Some(self.not_granted());
            }
        }
    }

    /// The error a receipt throws where the server's `nvs.toml` does not grant its mail block.
    fn not_granted(&self) -> Exception {
        let s = &self.sites;
        Exception {
            class: "RuntimeError".to_owned(),
            message: "Core\\Mail::send needs the capability `mail.send` for shop, which is not \
                      granted\nhelp: add `send = [\"shop\"]` under `[capabilities.mail]` in nvs.toml"
                .to_owned(),
            file: s.mail_send.file.clone(),
            line: s.mail_send.line,
            stack: Stack {
                frames: vec![
                    s.mail_send.frame("Shop\\Checkout::receipt"),
                    s.order.site.frame("Shop\\Checkout::place"),
                ],
                ..Stack::default()
            },
        }
    }

    fn out_of_stock(&mut self, product: u64) -> Exception {
        let s = &self.sites;
        Exception {
            class: "Shop\\OutOfStock".to_owned(),
            message: format!("product {product} is out of stock"),
            file: s.throw_stock.file.clone(),
            line: s.throw_stock.line,
            stack: Stack {
                frames: vec![
                    s.throw_stock.frame("Shop\\Checkout::save"),
                    s.order.site.frame("Shop\\Checkout::place"),
                ],
                previous: vec![Link {
                    class: "Shop\\StockError".to_owned(),
                    message: format!("product {product} has 0 left, the order needs 1"),
                    file: Some(s.throw_stock_error.file.clone()),
                    line: Some(s.throw_stock_error.line),
                    frames: vec![
                        s.throw_stock_error.frame("{closure}"),
                        s.place_order.frame("Shop\\Store::placeOrder"),
                    ],
                    frames_cut: false,
                }],
                ..Stack::default()
            },
        }
    }

    fn report(&mut self, t: &mut Trace, mut at: u64, slow_week: bool, plan: &mut Plan) -> u64 {
        let (low, high) = if slow_week {
            (40_000, 180_000)
        } else {
            (2_000, 9_000)
        };
        for sql in self.sites.report_queries.clone() {
            at = self.query(t, at, &sql, 1, low, high);
        }
        let numbers = serde_json::json!({
            "orders": self.orders - 1000,
            "revenue": (self.orders - 1000) * 1850,
            "items sold": self.orders - 1000 + self.rng.range(0, 40),
            "products sold out": 1,
            "reviews": 4,
        });
        let site = self.sites.dump_report.clone();
        at = self.dump_value(t, at, &site, numbers);
        // The exchange rates come from another server. Most calls return, some with a 503, and a
        // few time out and throw.
        let end = at + self.rng.range(20_000, 120_000);
        let failed = self.rng.chance(80);
        let timed_out = self.rng.chance(30);
        let event = t.event(
            EventKind::Http,
            "GET https://rates.example.com/v1/eur",
            at,
            end,
        );
        event.target = Some("rates.example.com/v1/eur".to_owned());
        event.outcome.peer = Some("rates.example.com:443".to_owned());
        if timed_out {
            event.outcome.error = Some("TimeoutError".to_owned());
        } else {
            event.outcome.http_status = Some(if failed { 503 } else { 200 });
            event.outcome.bytes_out = Some(0);
            event.outcome.bytes_in = Some(if failed { 0 } else { 1840 });
        }
        at = end;
        if failed {
            at = self.log(
                t,
                at,
                "critical",
                "the exchange rates are not available",
                &[("status", 503.into())],
            );
        }
        // The suppliers' price lists arrive by mail, and the report counts the new ones.
        at = self.client_event(
            t,
            at,
            EventKind::Imap,
            "Core\\Imap\\Folder::search",
            "suppliers",
            60,
        );
        // The CSV export is written to a file and compressed by a process.
        let end = at + self.rng.range(800, 6000);
        let event = t.event(EventKind::File, "Core\\File::write", at, end);
        event.target = Some("storage/report.csv".to_owned());
        event.outcome.bytes = Some(self.rng.range(4_000, 90_000));
        at = end;
        // A copy goes to the accounting partner's server.
        at = self.client_event(
            t,
            at,
            EventKind::FileTransfer,
            "Core\\FileTransfer\\Connection::write",
            "partner",
            40,
        );
        let end = at + self.rng.range(5_000, 30_000);
        let event = t.event(EventKind::Spawn, "Core\\Process::run", at, end);
        event.outcome.command = Some("gzip -k storage/report.csv".to_owned());
        event.outcome.exit = Some(if self.rng.chance(50) { 1 } else { 0 });
        at = end;
        let gc_end = at + self.rng.range(1_000, 8_000);
        t.event(EventKind::Gc, "collect", at, gc_end);
        at = gc_end;
        if self.rng.chance(120) {
            plan.status = 500;
            plan.exception = Some(self.fault(t, at));
        } else if self.rng.chance(100) {
            plan.status = 500;
            plan.exception = Some(self.deep_exception());
        } else {
            plan.response_body = Body::of(self.page("Report").as_bytes(), false);
        }
        if self.rng.chance(250) {
            let site = self.sites.report.site.clone();
            self.coverage(t, at, &site);
        }
        if self.rng.chance(200) {
            self.copies(t, at, &REASONS);
        }
        if self.rng.chance(150) {
            self.profile(t, at);
        }
        if self.rng.chance(150) {
            self.connection(t, at);
        }
        at
    }

    /// A WebSocket or an event stream the report page opened, with its open and close lines and
    /// a few frames each way. The kinds alternate and the causes take turns, so any ten
    /// connections in a row have every pair.
    fn connection(&mut self, t: &mut Trace, at: u64) {
        let n = self.connections;
        self.connections += 1;
        let of = if n.is_multiple_of(2) {
            ConnectionOf::Websocket
        } else {
            ConnectionOf::EventStream
        };
        let causes = [
            CloseCause::Peer,
            CloseCause::Returned,
            CloseCause::Error,
            CloseCause::Limit,
            CloseCause::Cancelled,
        ];
        let cause = causes[usize::try_from(n % 5).unwrap_or_default()];
        let duration = self.rng.range(2_000_000, 600_000_000);
        let mut frames = Vec::new();
        for n in 0..self.rng.range(1, 6) {
            let way = if of == ConnectionOf::Websocket && n % 2 == 0 {
                FrameWay::In
            } else {
                FrameWay::Out
            };
            let text = format!(r#"{{"sales":{}}}"#, self.rng.range(10, 500));
            frames.push(ConnectionFrame {
                way,
                at_us: at + n * 1_000_000,
                size: text.len() as u64,
                text: Some(text),
                base64: None,
                cut: false,
            });
        }
        let line = Connection {
            span: Some(t.span.clone()),
            of,
            route: match of {
                ConnectionOf::Websocket => "/admin/live".to_owned(),
                ConnectionOf::EventStream => "/admin/sales".to_owned(),
            },
            phase: ConnectionPhase::Open,
            start_us: at,
            duration_us: 0,
            frames_in: 0,
            frames_out: 0,
            cause: None,
            message: None,
            frames: Vec::new(),
        };
        t.push(at, Record::Connection(Box::new(line.clone())));
        let frames_in = frames
            .iter()
            .filter(|frame| frame.way == FrameWay::In)
            .count() as u64;
        let frames_out = frames.len() as u64 - frames_in;
        let message = match cause {
            CloseCause::Error => Some("Shop\\Report: the sales total is not a number".to_owned()),
            CloseCause::Limit => Some("cpu_time: 30 s".to_owned()),
            _ => None,
        };
        let close = Connection {
            phase: ConnectionPhase::Close,
            duration_us: duration,
            frames_in,
            frames_out,
            cause: Some(cause),
            message,
            frames,
            ..line
        };
        t.push(at + duration, Record::Connection(Box::new(close)));
    }

    /// A panic or a limit that stopped the report, or the TLS failure its copy to the partner's
    /// server met, with the `fault` event and the exception the request ended with. The causes
    /// take turns, so any six faults in a row have every cause.
    fn fault(&mut self, t: &mut Trace, at: u64) -> Exception {
        let cause = FAULTS[usize::try_from(self.faults % 6).unwrap_or_default()];
        self.faults += 1;
        let (class, message) = match cause {
            FaultCause::Panic => (
                "Error",
                "the request stopped because of a bug in Novis: index out of bounds",
            ),
            FaultCause::MemoryLimit => (
                "Error",
                "the request used more memory than `[limits] memory` allows (64 MiB)",
            ),
            FaultCause::CpuTime => (
                "Error",
                "the request used more CPU time than `[limits] cpu_time` allows (30 s)",
            ),
            FaultCause::Timeout => (
                "Error",
                "the request ran longer than `[limits] wall_time` allows (60 s)",
            ),
            FaultCause::OutputLimit => (
                "Error",
                "the response is larger than `[limits] max_output` allows (16 MiB)",
            ),
            FaultCause::Tls => (
                "IOError",
                "Core\\FileTransfer::connect: the TLS connection to `partner.example.com` failed. \
                 The server's certificate is signed by a CA this host does not trust. The \
                 operator of this host can add the CA with `tls_ca_file` under \
                 `[file_transfer.partner]` in nvs.toml.",
            ),
        };
        t.push(at, fault_line(cause, message, at));
        let site = &self.sites.report.site;
        Exception {
            class: class.to_owned(),
            message: message.to_owned(),
            file: site.file.clone(),
            line: site.line,
            stack: Stack {
                frames: vec![site.frame("Shop\\Admin::report")],
                ..Stack::default()
            },
        }
    }

    /// An exception from a recursion deeper than a record keeps, with its causes cut too.
    fn deep_exception(&self) -> Exception {
        let site = &self.sites.report.site;
        let frames: Vec<Frame> = (0..64)
            .map(|_| site.frame("Shop\\Admin::groupByCategory"))
            .collect();
        let link = |n: u32| Link {
            class: "Shop\\ReportError".to_owned(),
            message: format!("category {n} has no parent"),
            file: Some(site.file.clone()),
            line: Some(site.line),
            frames: vec![site.frame("Shop\\Admin::groupByCategory")],
            frames_cut: false,
        };
        Exception {
            class: "Shop\\ReportError".to_owned(),
            message: "the category tree has a loop".to_owned(),
            file: site.file.clone(),
            line: site.line,
            stack: Stack {
                frames,
                frames_cut: true,
                previous: (1..=8).map(link).collect(),
                previous_cut: true,
            },
        }
    }

    /// A speedscope profile and a call trace of one report request, written beside the spool,
    /// each with the call that started it.
    fn profile(&mut self, t: &mut Trace, at: u64) {
        let trace_path = self.profiles.join(format!("{}.trace.jsonl", t.id));
        let lines = [
            r#"{"kind":"call","callee":"Shop\\Store::count","status":"ok","start":100000,"end":4100000}"#,
            r#"{"kind":"call","callee":"Core\\Http::get","status":"ok","start":4200000,"end":8800000}"#,
        ];
        if std::fs::write(&trace_path, lines.join("\n") + "\n").is_ok() {
            let site = &self.sites.start_trace;
            t.push(
                at,
                Record::Trace(TraceFile {
                    path: trace_path.to_string_lossy().into_owned(),
                    file: site.file.clone(),
                    line: site.line,
                }),
            );
        }
        let path = self.profiles.join(format!("{}.speedscope.json", t.id));
        let report = &self.sites.report.site;
        let sales = &self.sites.report_queries[0].site;
        let doc = serde_json::json!({
            "$schema": "https://www.speedscope.app/file-format-schema.json",
            "name": "GET /admin/report",
            "exporter": "debug_demo",
            "shared": { "frames": [
                { "name": "Shop\\Admin::report", "file": report.file, "line": report.line },
                { "name": "Shop\\Store::count", "file": sales.file, "line": sales.line },
                { "name": "Core\\Http::get", "file": report.file, "line": report.line + 4 },
            ]},
            "profiles": [{
                "type": "evented", "name": "main", "unit": "microseconds", "startValue": 0, "endValue": 9000,
                "events": [
                    { "type": "O", "frame": 0, "at": 0 },
                    { "type": "O", "frame": 1, "at": 100 },
                    { "type": "C", "frame": 1, "at": 4100 },
                    { "type": "O", "frame": 2, "at": 4200 },
                    { "type": "C", "frame": 2, "at": 8800 },
                    { "type": "C", "frame": 0, "at": 9000 },
                ],
            }],
        });
        if std::fs::write(&path, doc.to_string()).is_ok() {
            let site = &self.sites.start_profile;
            t.push(
                at,
                Record::Profile(Profile {
                    path: path.to_string_lossy().into_owned(),
                    file: site.file.clone(),
                    line: site.line,
                }),
            );
        }
    }

    /// The receipt job an order pushed, run by the queue.
    fn receipt(&mut self, start: u64, order: u64) -> Trace {
        let mut t = Trace::new(&mut self.rng);
        let at = start + 200;
        let end = at + self.rng.range(400, 3000);
        let roll = self.rng.range(0, 99);
        let outcome = match roll {
            0..=4 => RunOutcome::Failed,
            5 => RunOutcome::Cancelled,
            _ => RunOutcome::Ok,
        };
        let site = self.sites.receipt_job.clone();
        let dump_site = self.sites.dump_job.clone();
        let at = self.dump_value(
            &mut t,
            at,
            &dump_site,
            serde_json::json!({ "order": order }),
        );
        let sql = self.sites.receipt_sent.clone();
        let rows = u64::from(outcome == RunOutcome::Ok);
        let end = self.query(&mut t, at, &sql, rows, 100, end.max(at + 200) - at);
        if outcome == RunOutcome::Ok {
            self.log(
                &mut t,
                end,
                "info",
                "receipt sent",
                &[("order", order.into())],
            );
        }
        let exception = (outcome == RunOutcome::Failed).then(|| Exception {
            class: "Core\\Db\\Error".to_owned(),
            message: "database is locked".to_owned(),
            file: site.file.clone(),
            line: site.line,
            stack: Stack {
                frames: vec![site.frame("{main}")],
                ..Stack::default()
            },
        });
        if outcome == RunOutcome::Failed {
            self.log(
                &mut t,
                end,
                "error",
                "a receipt was not sent",
                &[("order", order.into())],
            );
        }
        let run = Run {
            of: RunOf::Queue,
            name: site.file.clone(),
            start_us: start,
            duration_us: end + 100 - start,
            outcome,
            memory_peak: Some(self.rng.range(1, 8) << 20),
            memory_limit: Some(MEMORY_LIMIT),
            exception,
            output: None,
        };
        t.push(end + 100, Record::Run(Box::new(run)));
        t
    }

    /// The nightly cleanup the schedule runs.
    fn cleanup(&mut self, start: u64, outcome: RunOutcome) -> Trace {
        let mut t = Trace::new(&mut self.rng);
        let site = self.sites.cleanup_job.clone();
        let sql = self.sites.clean_up.clone();
        let rows = self.rng.range(0, 40);
        // The job first brings the tables to the declared schema, which most nights changes nothing.
        let mut at = self.client_event(
            &mut t,
            start + 300,
            EventKind::Migration,
            "Core\\Db\\Schema::applySafe",
            "shop",
            40,
        );
        at = self.query(&mut t, at, &sql, rows, 2_000, 30_000);
        at = self.log(
            &mut t,
            at,
            "info",
            "cleanup finished",
            &[("deleted", rows.into())],
        );
        let exception = (outcome == RunOutcome::Failed).then(|| Exception {
            class: "Core\\Db\\Error".to_owned(),
            message: "database is locked".to_owned(),
            file: site.file.clone(),
            line: site.line,
            stack: Stack {
                frames: vec![site.frame("{main}")],
                ..Stack::default()
            },
        });
        let end = if outcome == RunOutcome::Cancelled {
            at + 60 * SECOND_US
        } else {
            at + 500
        };
        let run = Run {
            of: RunOf::Schedule,
            name: site.file.clone(),
            start_us: start,
            duration_us: end - start,
            outcome,
            memory_peak: Some(4 << 20),
            memory_limit: Some(MEMORY_LIMIT),
            exception,
            output: None,
        };
        t.push(end, Record::Run(Box::new(run)));
        t
    }

    /// The product import a developer runs with `nvs run`.
    fn import(&mut self, start: u64, failed: bool) -> Trace {
        let mut t = Trace::new(&mut self.rng);
        let site = self.sites.import_command.clone();
        let sql = self.sites.add_product.clone();
        let mut at = start + 1000;
        let end = at + self.rng.range(2_000, 9_000);
        let event = t.event(EventKind::File, "Core\\File::read", at, end);
        event.target = Some("import/products.csv".to_owned());
        event.outcome.bytes = Some(self.rng.range(2_000, 40_000));
        at = end;
        for _ in 0..self.rng.range(3, 12) {
            at = self.query(&mut t, at, &sql, 1, 100, 600);
        }
        let exception = failed.then(|| Exception {
            class: "Core\\Csv\\ParseError".to_owned(),
            message: "line 14 has 2 fields, the header has 3".to_owned(),
            file: site.file.clone(),
            line: site.line,
            stack: Stack {
                frames: vec![site.frame("{main}")],
                ..Stack::default()
            },
        });
        at = self.log(
            &mut t,
            at,
            if failed { "error" } else { "info" },
            if failed {
                "the import stopped"
            } else {
                "the import finished"
            },
            &[],
        );
        // What the import printed, as `nvs run` keeps it in development.
        let mut printed = String::from("Reading import/products.csv\n");
        printed.push_str(if failed {
            "Stopped at line 14.\n"
        } else {
            "Added the products.\n"
        });
        let output = self.output(&mut t, at + 150, printed);
        let run = Run {
            of: RunOf::Command,
            name: format!("run {}", site.file),
            start_us: start,
            duration_us: at + 200 - start,
            outcome: if failed {
                RunOutcome::Failed
            } else {
                RunOutcome::Ok
            },
            memory_peak: Some(9 << 20),
            memory_limit: Some(MEMORY_LIMIT),
            exception,
            output: Some(output),
        };
        t.push(at + 200, Record::Run(Box::new(run)));
        t
    }

    /// The `body` line of a run's terminal output, and the bytes it wrote in all.
    fn output(&mut self, t: &mut Trace, at: u64, printed: String) -> u64 {
        let total = printed.len() as u64;
        t.push(
            at,
            Record::Body(BodyPart {
                of: BodyOf::Output,
                offset: 0,
                text: Some(printed),
                base64: None,
            }),
        );
        total
    }

    /// A developer's `nvs test` run of the app's tests: one line per test, the report it printed,
    /// and the run. A failed run's first test fails, and on some runs the second is flaky.
    fn test_run(&mut self, start: u64, failed: bool, flaky: bool) -> Trace {
        let mut t = Trace::new(&mut self.rng);
        let tests = [
            (self.sites.test_total.clone(), "aTotalAddsEachLine"),
            (self.sites.test_empty.clone(), "anEmptyCartCostsNothing"),
            (
                self.sites.test_discount.clone(),
                "aDiscountCodeLowersTheTotal",
            ),
        ];
        let mut at = start + 2_000;
        let mut report = String::from("  CartTest\n");
        for (index, (site, name)) in tests.iter().enumerate() {
            let (outcome, message) = match index {
                0 if failed => (
                    TestOutcome::Failed,
                    Some("`$actual` is 1050, `$expected` is 1200".to_owned()),
                ),
                1 if flaky => (
                    TestOutcome::Flaky,
                    Some("`$actual` is 450, `$expected` is 0".to_owned()),
                ),
                2 => (
                    TestOutcome::Skipped,
                    Some("the shop has no discount codes yet".to_owned()),
                ),
                _ => (TestOutcome::Passed, None),
            };
            let duration_us = if outcome == TestOutcome::Skipped {
                0
            } else {
                self.rng.range(300, 1_500)
            };
            at += duration_us + 50;
            let mark = match outcome {
                TestOutcome::Passed => "\u{2713}",
                TestOutcome::Skipped => "-",
                TestOutcome::Flaky => "!",
                TestOutcome::Failed => "\u{2717}",
            };
            report.push_str(&format!("    {mark} {name}\n"));
            if let Some(message) = &message {
                report.push_str(&format!("      {}: {message}\n", outcome.as_str()));
            }
            t.push(
                at,
                Record::Test(Test {
                    class: "CartTest".to_owned(),
                    name: (*name).to_owned(),
                    file: site.file.clone(),
                    line: site.line,
                    outcome,
                    duration_us,
                    message,
                }),
            );
        }
        let output = self.output(&mut t, at + 100, report);
        let run = Run {
            of: RunOf::Command,
            name: format!("test {}", tests[0].0.file),
            start_us: start,
            duration_us: at + 200 - start,
            outcome: if failed {
                RunOutcome::Failed
            } else {
                RunOutcome::Ok
            },
            memory_peak: Some(3 << 20),
            memory_limit: Some(MEMORY_LIMIT),
            exception: None,
            output: Some(output),
        };
        t.push(at + 200, Record::Run(Box::new(run)));
        t
    }
}
