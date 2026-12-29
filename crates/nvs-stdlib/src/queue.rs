//! `Core\Queue` — `rule:concurrency/enqueue-commits-with-your-write`'s durable background
//! job, over the `[db.<name>]` block a `[queue] connection` names.
//!
//! **A job is a row, and that is the whole design.** Enqueue committing with your write is the
//! property everything else is arranged around: `push` runs on the queue's *own* connection, so an
//! enqueue inside `Core\Db::connect("main")->runTransaction(…)` — where `[queue] connection = "main"`
//! — commits with the write that caused it or with neither. There is no outbox and no window in
//! which the order exists and the receipt job does not. That property is not implemented here so
//! much as *not broken* here: [`nvs_runtime::Ctx::memoized_connection`] already answers with the
//! connection the request opened under that name, an open `BEGIN` is that connection's state, and
//! so the insert below is inside the transaction without either half knowing about the other.
//! Reaching the connection any other way — a second handshake, a dedicated pool of the queue's own
//! — would silently take the property away, which is why [`db::open_named`](crate::db::open_named)
//! is shared with `Core\Db::connect` rather than reimplemented.
//!
//! **The connection is the operator's and never the program's, so `push` asks for no capability.**
//! `Core\Db::connect` needs `db.connect` for its name because the *program* writes that name and a
//! grant is what stops a request choosing its own database. Nothing here takes a connection name at
//! all: `[queue] connection` is root-owned configuration, resolved and proven to name a real block at
//! boot ([`nvs_config::queue::queue_for`]), and `$queue` is a column value rather than a block. There
//! is no name for a capability to be about, so `rule:concurrency/queue-members` states none and this module invents one.
//!
//! **The schema is this module's, and `nvs queue migrate` reads it.**
//! `rule:core-classes/queue-storage-is-a-table` makes the runtime own one jobs table and one
//! dead-letter table, created by an explicit operator command — DDL is an injection sink and never
//! issued from a request — so `push` writes into a table it does not create. [`schema`] is that
//! command's whole schema — one `nvs_db::Schema` value, written in no dialect at all, and the one
//! home for what those tables' columns are; `nvs-cli`'s `queue` module converges a database onto it
//! and decides nothing about it. Two choices in it are worth their sentence: every instant is a
//! `bigint` of epoch milliseconds rather than a timestamp, because the queue supports all five of
//! `rule:core-classes/db-one-api`'s backends and five timestamp dialects is exactly the cost a
//! runtime-owned table should not carry; and `state` is the ordinal `Core\Queue\State` already is
//! at runtime (`rule:enums/closed-integer-type`), so the enum and the column are one representation
//! and not two.
//!
//! **Every text this module sends has been parsed by a real server of both framed drivers.**
//! [`runs`] is the roster of drivers a statement exists for, and it is narrower than [`crate::db`]
//! § *Every driver reaches every member, and all five are pooled* on purpose: each of the three it
//! names reaches the schema, the claim and the dead-letter move as [`Split`]s, `status`, `cancel`
//! and `stats` as ordinary second spellings, and [`queue_connection`] as the seam that borrows the
//! connection as whichever dialect it speaks. What says those texts are ones a *server* accepts
//! rather than ones this module agrees with itself about is `crates/nvs-stdlib/tests/queue.rs`: the
//! schema, the claim with its `skip locked`, the two write-backs and the move, and the three
//! readers all run against a real MySQL and a real MariaDB there, beside the PostgreSQL cases they
//! were written from — down to the two constructs nothing else in the roster spells, an `update`
//! whose whole answer is the affected count and `count(case when … then 1 end)` beside the `cast(…
//! as signed)` over the `sum` MySQL answers as a `decimal`.
//!
//! **A `secret` never reaches the row, and nothing here is what refuses it.** [`payload_of`] encodes
//! `$args` with the encoder `Core\Json::encode` uses, so a durable row a worker process decodes
//! later is `rule:security/secret-sinks-refuse`'s serialiser sink arriving one member further on —
//! and it is refused where the call is written, by
//! `nvs_types::expr::quals::reject_secret_enqueued_argument`, which reports that sink's own code. A
//! declared type could not have done it: `arguments` is `mixed`, which admits every qualifier there is,
//! and the bag reaches the checker as the shape the registry declared rather than the one the call
//! wrote.
//!
//! **What it spends:** one statement per member call, on a connection the request either already
//! held or now holds for the rest of it, plus one JSON encoding of `$args` sized by the payload the
//! caller wrote. Nothing is held between calls, except the counters `stats` answers with for as
//! long as its caller keeps the record.
//!
//! **`key`'s "at most one pending job per key" is the unique key [`schema`] declares**, and a
//! push that loses the race to another push of its key returns the winner's job: [`push_row`]
//! owns how. A deployment
//! that never ran `nvs queue migrate` is the one case the key is absent in, and
//! [`schema_shortfall`] is what a boot asks before it serves such a queue at all.
//!
//! **One unreadable row makes the whole `jobs` list throw, and no row is returned.** A row this
//! module wrote always reads: every integer column is a `bigint` it bound itself. A row with a text
//! `id` or an `attempts` of `'many'` was written by something else, and on most backends only
//! SQLite's loose column types can hold one at all. [`listed_receipt`] and [`job_status`] throw an
//! `IOError` that names the queue and the table, as `status` does for the same row. Skipping it was
//! declined: a list that leaves a job out is a wrong answer to a program that counts, cancels or
//! retries what it lists, and nothing would tell it so. The cost is that one hand-edited row stops
//! the listing of its queue and state until an operator fixes or deletes it.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub use nvs_runtime::host::Retry;
use nvs_runtime::spool::Outcome;
use nvs_runtime::{Fault, Tag, ThrownClass, TraceKind, Value};

use crate::registry::{
    CaseDoc, ClassDoc, Const, CoreClass, CoreEnum, CoreMethod, CoreOption, CoreTy, EnumDoc,
    ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

/// [`crate::fuzz`]'s door to the private reader of this module.
#[path = "fuzz/queue.rs"]
pub(crate) mod fuzz_door;

pub(crate) mod bell;

pub use bell::{Bell, BellWake};

/// `Core\Queue`'s fully-qualified name.
pub(crate) const NAME: &str = r"Core\Queue";

/// `Core\Queue\Id`'s, as [`CoreTy::Instance`] spells it.
pub(crate) const ID_NAME: &str = r"Core\Queue\Id";

/// `Core\Queue\State`'s, as [`CoreTy::Enum`] spells it.
pub(crate) const STATE_NAME: &str = r"Core\Queue\State";

/// `Core\Queue\Stats`'s, as [`CoreTy::Instance`] spells it.
pub(crate) const STATS_NAME: &str = r"Core\Queue\Stats";

/// `Core\Queue\JobStatus`'s, as [`CoreTy::Instance`] spells it.
pub(crate) const JOB_STATUS_NAME: &str = r"Core\Queue\JobStatus";

/// `Core\Queue\AttemptError`'s, as [`CoreTy::Instance`] spells it.
pub(crate) const ATTEMPT_ERROR_NAME: &str = r"Core\Queue\AttemptError";

/// `push`'s name in a refusal, written once so every message spells it the same way.
const PUSH: &str = r"Core\Queue::push";

/// `status`'s, the same way.
const STATUS_OF: &str = r"Core\Queue::status";

/// `cancel`'s.
const CANCEL_OF: &str = r"Core\Queue::cancel";

/// `stats`'s.
const STATS_OF: &str = r"Core\Queue::stats";

/// `delete`'s, which a capability denial names as well as a refusal from the server does.
const DELETE_OF: &str = r"Core\Queue::delete";

/// `purge`'s, which names the same denial for the queue the call itself wrote.
const PURGE_OF: &str = r"Core\Queue::purge";

/// `jobs`'s, which names the same denial for the queue the call wrote.
const JOBS_OF: &str = r"Core\Queue::jobs";

/// `retry`'s, which names the same denial for the queue the receipt carries.
const RETRY_OF: &str = r"Core\Queue::retry";

/// The command [`listed`] serves, as its refusals name it.
const LIST_OF: &str = "nvs queue list";

/// The command [`requeued`] serves, as its refusals name it.
const RETRY_COMMAND: &str = "nvs queue retry";

/// The most rows one `jobs` call may ask for. A listing is a page an operator reads, and this
/// bound is what keeps one call's rows, and the record built for each, a small fixed cost.
const JOBS_LIMIT_MAX: i64 = 1_000;

/// The jobs table `nvs queue migrate` creates and this module writes into
/// (`rule:core-classes/queue-storage-is-a-table`).
///
/// Unqualified on purpose: the block's own `search_path` — the operator's, in root-owned
/// configuration — decides which schema it lands in, exactly as it decides for every statement the
/// application itself writes. A name this module qualified would be a second answer to a question
/// [`nvs_config::db`] has already given.
const JOBS_TABLE: &str = "nvs_jobs";

/// The dead-letter table of `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`,
/// unqualified for [`JOBS_TABLE`]'s reason.
///
/// **Three of its columns are all this module reads, and [`schema`] is where every one of them is
/// written down.** A job keeps the `id` and the `queue` it had in [`JOBS_TABLE`], so a
/// `Core\Queue\Id` handed out before the job exhausted its attempts still names it afterwards, and
/// that pair is the whole of what [`STATUS_POSTGRES`] asks of the table. [`COUNTS_POSTGRES`] reads the `queue`
/// and the `attempts` the row arrived carrying, which is how a buried job's own attempts are
/// counted where the row now is instead of being lost between the two tables. What else the row
/// carries — the payload, its newest errors and its timing — is decided by [`schema`] and not
/// by the worker that will write one: a column has to exist before anything can move a row into it,
/// so the schema is the earlier of the two decisions and the only one there is room for.
const DEAD_TABLE: &str = "nvs_dead_jobs";

/// The name [`schema`] gives `rule:core-classes/queue-storage-is-a-table`'s dedupe guarantee: one
/// unique key over the `dedupe_pending` column every statement here maintains.
///
/// Named once because two readers need it. [`schema`] declares the key under it, and
/// [`schema_shortfall`] puts that key ahead of everything else a database is missing, since it is
/// the one absence a running queue cannot see for itself.
const DEDUPE_KEY: &str = "nvs_jobs_dedupe";

/// `Core\Queue\State::Pending`'s ordinal, which is what a freshly pushed row's `state` is.
///
/// Written as the number rather than read off [`STATE`] because the SQL beside it cannot read the
/// enum either — a statement's `state = 0` is a literal in a string — so one spelling of the rule
/// covering both is worth more than two half-rules. `queue_statements_agree_with_the_state_enum` is
/// that spelling: it holds this constant and the ordinals inside [`INSERT_POSTGRES`] and [`STATUS_POSTGRES`] to
/// [`STATE`]'s own cases.
const PENDING: i16 = 0;

/// One statement of [`schema`]'s DDL, under the name an operator sees it by.
///
/// A **label** rather than a table name, because a dialect may build a table's indexes as statements
/// of their own, and the question an operator reading `nvs queue migrate` has is which of the
/// queue's *two* tables a statement belongs to. So the label is that table's role in
/// `rule:core-classes/queue-storage-is-a-table` — `jobs` or
/// `dead_letter` — and what those tables are actually called stays [`JOBS_TABLE`]'s and
/// [`DEAD_TABLE`]'s business for the reason those two constants give.
///
/// **The statement is owned rather than borrowed**, because there is one schema value and four
/// dialects: no dialect's text exists until a driver asks [`migration`] for it, and a `&'static str`
/// would be exactly the transcription of the value that the value exists to make unnecessary.
#[derive(Debug)]
pub struct Migration {
    /// Which of the queue's two tables this statement builds.
    pub label: &'static str,
    /// The statement, carrying no separator: a driver is handed one statement at a time, and the
    /// `;` belongs to whatever is printing them for a human instead.
    pub sql: String,
}

/// [`schema`]'s two tables as the statements that build them in `driver`'s dialect, in order.
///
/// **Total, where a list per dialect could not be.** Every driver has an answer because the schema
/// is one value and `nvs_db::ddl` emits it in all four dialects, so the question an operator's
/// backend faces is no longer whether anybody wrote its list. The statements are emitted on demand
/// rather than held as constants for the same reason: a constant per dialect is a transcription of
/// the value, and a transcription is the thing that drifts.
///
/// **This is the offline half of `nvs queue migrate`**, which prints the schema for a database it
/// does not open — the create-from-nothing reading of a value that says what the tables *should
/// be*. The applying half converges instead: `nvs_db::ddl` writes no `if not exists`, and
/// `rule:core-classes/schema-converges`'s plan is what makes running the command twice safe, by
/// being computed against the database as it is rather than by a construct that pretends a second
/// run is the first.
///
/// Every statement the emitter writes names one of the queue's two tables, which is what makes the
/// label total; `every_statement_of_the_schema_names_one_of_the_two_tables` is that assertion.
#[must_use]
pub fn migration(driver: nvs_db::Driver) -> Vec<Migration> {
    nvs_db::ddl::create_schema(&schema(), nvs_db::Dialect::of(driver))
        .into_iter()
        .map(|sql| Migration {
            label: if sql.contains(DEAD_TABLE) {
                "dead_letter"
            } else {
                "jobs"
            },
            sql,
        })
        .collect()
}

/// How wide every indexed text column of the queue's schema is.
///
/// One number rather than one per column, because two of the columns that carry it hold the *same
/// value*:
/// [`schema`]'s `dedupe_pending` is `dedupe_key` while the job is pending, so a narrower one of the
/// pair would refuse a key the other admitted. 255 is what fits InnoDB's 3,072-byte key limit at
/// `utf8mb4`'s four bytes a character with room for the rest of the `nvs_jobs_due` key, and it is
/// the bound the whole vocabulary is held to rather than MySQL's alone: a schema value is one
/// spelling for four dialects, so the tightest backend's limit is the value's limit.
const KEY_WIDTH: u32 = 255;

/// What `push` writes into `dedupe_key` and `dedupe_pending` for `key` in `queue`: the SHA-256 of
/// both, as 64 lower-case hex digits.
///
/// **A key belongs to its queue** (`rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`),
/// and the unique key covers one column, so that one column names both. The queue's length comes
/// first, so no two pairs hash the same bytes.
///
/// **Hex compares exactly on every backend**, for [`TOKEN_WIDTH`]'s reason: a case-insensitive
/// collation takes `A` and `a` as one text, and a MySQL without strict mode cuts a long one. It
/// also fits [`KEY_WIDTH`] whatever the length of the key.
///
/// What it spends: one hash per keyed push, and the key's text is not readable in the table.
fn dedupe_slot(queue: &str, key: &str) -> String {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;

    let mut digest = Sha256::new();
    digest.update((queue.len() as u64).to_be_bytes());
    digest.update(queue.as_bytes());
    digest.update(key.as_bytes());
    let mut slot = String::with_capacity(64);
    for byte in digest.finalize() {
        // Writing to a `String` never fails.
        let _ = write!(slot, "{byte:02x}");
    }
    slot
}

/// `name`, a queue's name or a tag, as MySQL, MariaDB and SQL Server store it: text that is equal
/// under every collation exactly when the two names are the same bytes.
///
/// **The usual collation of these servers takes `mail`, `Mail` and `máil` as one text**, and some
/// also ignore a space at the end or a character they have no weight for. The `queue.purge` grant
/// names one queue exactly, so a purge of `mail` must not reach the rows of `Mail`. Every byte but
/// `a-z`, `0-9`, `-`, `_`, `.`, `:` and `/` is therefore written as `%` and two lower-case hex
/// digits. A name of those characters alone is stored as it is. PostgreSQL and SQLite compare text
/// exactly, so nothing calls this for them.
///
/// **A form longer than [`KEY_WIDTH`] is stored as `%-` and the SHA-256 of the name**, which still
/// differs for every name. No other form contains `%-`, so [`shown_name`] can tell the two apart.
///
/// What it spends: one pass over a short name per statement, and no allocation for a name that is
/// stored as it is. An escaped name is never shorter than the name, so one longer than
/// [`KEY_WIDTH`] is hashed with no escaped copy.
#[must_use]
pub fn stored_name(name: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    use sha2::{Digest as _, Sha256};

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let plain = |byte: u8| {
        byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || matches!(byte, b'-' | b'_' | b'.' | b':' | b'/')
    };
    let escaped = |bytes: &[u8], out: &mut Vec<u8>, every: bool| {
        for &byte in bytes {
            if !every && plain(byte) {
                out.push(byte);
            } else {
                if !every {
                    out.push(b'%');
                }
                out.push(HEX[usize::from(byte >> 4)]);
                out.push(HEX[usize::from(byte & 15)]);
            }
        }
    };

    if name.len() <= KEY_WIDTH as usize && name.iter().all(|&byte| plain(byte)) {
        return std::borrow::Cow::Borrowed(name);
    }
    let long = name.len() > KEY_WIDTH as usize;
    let mut stored = Vec::with_capacity(name.len().min(KEY_WIDTH as usize) + 8);
    if !long {
        escaped(name, &mut stored, false);
    }
    if long || stored.len() > KEY_WIDTH as usize {
        stored.clear();
        stored.extend_from_slice(b"%-");
        escaped(&Sha256::digest(name), &mut stored, true);
    }
    std::borrow::Cow::Owned(stored)
}

/// The name [`stored_name`] wrote as `stored`, for a person to read. Text it did not write, and the
/// form that has only a hash, come back as they are.
#[must_use]
pub fn shown_name(stored: &str) -> String {
    let bytes = stored.as_bytes();
    let mut name = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'%' {
            name.push(bytes[at]);
            at += 1;
            continue;
        }
        let Some(byte) = bytes
            .get(at + 1..at + 3)
            .filter(|pair| pair.iter().all(u8::is_ascii_hexdigit))
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
        else {
            return stored.to_owned();
        };
        name.push(byte);
        at += 3;
    }
    String::from_utf8(name).unwrap_or_else(|_| stored.to_owned())
}

/// How wide the `token` column of both queue tables is: a job's sixteen random bytes as 32
/// lower-case hex digits ([`fresh_token`]).
///
/// **Text and not binary.** Every other value the queue binds goes out as text on all four send
/// paths, and a binary parameter is spelled differently on each one. Hex has one written form per
/// byte string, so a case-insensitive collation still compares two tokens exactly.
const TOKEN_WIDTH: u32 = 32;

/// How many random bytes a job's token is drawn from.
pub const TOKEN_BYTES: usize = 16;

/// A new job's token: [`TOKEN_BYTES`] bytes from [`crate::random::draw`], as [`TOKEN_WIDTH`]
/// lower-case hex digits.
///
/// **The token is what makes a `Queue\Id` hard to guess** (`rule:concurrency/queue-members`).
/// `status`, `cancel` and `delete` match a row on its id, its queue and this value in one
/// statement, so an id with a changed or guessed token finds no row. A `#[Test(seed: …)]`
/// reproduces it with every other draw the test made.
fn fresh_token(ctx: &mut nvs_runtime::Ctx) -> String {
    use rand::Rng as _;
    let mut raw = [0_u8; TOKEN_BYTES];
    crate::random::draw(ctx, |rng| rng.fill_bytes(&mut raw));
    token_text(&raw)
}

/// `raw` as the text the `token` column stores: [`TOKEN_WIDTH`] lower-case hex digits.
///
/// **Text and not a binary column**, because every value the queue binds goes out as text on all
/// four send paths, and a binary parameter is written differently on each. Hex has one written
/// form per byte string, so the case-insensitive default collations of MySQL and SQL Server still
/// compare two tokens exactly, which base64url text would not. It spends 16 more bytes per row
/// than binary would.
///
/// `pub` so `crates/nvs-stdlib/tests/queue_sqlite.rs` writes the column's own form.
#[must_use]
pub fn token_text(raw: &[u8; TOKEN_BYTES]) -> String {
    let mut out = String::with_capacity(2 * TOKEN_BYTES);
    for byte in raw {
        out.extend(crate::encoding::hex_pair(*byte).map(char::from));
    }
    out
}

/// `rule:core-classes/queue-storage-is-a-table`'s two tables as one [`nvs_db::Schema`] value, which
/// is the one home for what the queue's tables are.
///
/// **One value and four dialects.** The columns are decided here and the spelling is
/// `nvs_db::ddl`'s, so every backend `rule:core-classes/db-one-api` names has this schema rather
/// than the two that someone wrote a `create table` for — and a third dialect is the emitter's
/// business rather than a third transcription of one column list. [`migration`] is that emission,
/// and `nvs schema plan` converges a live database onto the same value.
///
/// **`dedupe_pending` is the construct this value had to decide.** The vocabulary holds neither a
/// partial unique index (`… where state = 0`) nor a stored generated column, and both are out of v1
/// for the reason `rule:core-classes/schema-plan` gives — no portable spelling. What is portable is
/// the column those two constructs each *derive*: a plain `dedupe_pending` that the statements
/// maintain, holding `dedupe_key` while the job is pending and `null` once it is not, with a plain
/// unique key over it. That is `where state = 0` said on the other side, and a null collides with
/// nothing on any of the five: four read a unique key's nulls as distinct outright, and SQL Server
/// reads two nulls as equal but never sees this key as a constraint at all —
/// `rule:core-classes/a-unique-key-reads-nulls-as-distinct` is the filtered index `nvs_db::ddl`
/// writes in the constraint's place there. So the dedupe guarantee is the same one on every
/// backend `Core\Queue` runs a statement against, and it is one sentence rather than four.
///
/// **A nullable column rather than a `not null` one with a sentinel**, which is what SQL Server
/// would otherwise want: a `not null` unique column needs a distinct value per released row, so
/// every push and every state transition would carry a generated token — and, decisively, such a
/// column cannot be *added* to a table that already has rows at all, while a nullable one converges
/// onto a live queue as a `Safe` step. A schema that no existing deployment can reach is not a
/// schema.
///
/// Three things in it are decisions rather than transcription:
///
/// - **Every instant is a `bigint` of epoch milliseconds** and never a timestamp — this module's own
///   doc owns why, and it is the one-value argument above applied to the type map.
/// - **`claimed_at` is when the claim was taken, not when it expires.** The visibility timeout of
///   `rule:concurrency/claiming-is-one-statement` is `[queue] visibility` measured from it, so the
///   bound stays in configuration where `rule:config/the-config-is-an-immutable-snapshot`'s reload
///   can move it; a stored deadline would freeze the superseded bound onto every job already
///   claimed.
/// - **`errors` is on both tables, and the jobs row is where the array accumulates.** It is the
///   JSON array `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` asks for — one
///   entry per failed attempt, carrying when the attempt ran and what it threw — and
///   [`dead_errors`] is the one place an entry is appended. [`RETRY_POSTGRES`] writes the grown
///   array back beside the count and the dead-letter move copies what is already on the row, so a
///   job arrives in [`DEAD_TABLE`] carrying its newest [`ERRORS_KEPT`] errors. That costs a row
///   rewritten once per attempt on the table the claim contends over, which is the rule's promise
///   being paid for rather than a depth this schema chose; that rule owns it, together with the
///   bound — the array keeps [`ERRORS_KEPT`] entries and an entry's message is capped at
///   [`MESSAGE_CAP`], so the column holds at most the product of the two. The dead-letter row is
///   otherwise the job's own columns plus `failed_at`, and has no `state`: a row is `Dead` by being
///   in that table, which is exactly what [`STATUS_POSTGRES`]'s second arm asserts by answering the
///   ordinal as a literal.
///
/// **`tag` is a second column and never a second meaning for `dedupe_key`.**
/// `rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them` is why: a key admits at most one
/// pending job under a value and a tag names many, so folding the two would cap a batch at one job
/// at the enqueue that created it. It has no `_pending` twin — nothing releases a tag, because a
/// tag is not a lock — and nothing on the request path reads it. `nvs_jobs_tag` is there for
/// `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s `purge` alone, which is what makes
/// the pair one column and one index rather than a feature.
///
/// **`grants` and `limits` are the enqueuing context's own narrowing, held as text.**
/// `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue` has a job run under what the
/// request that enqueued it held, so the row carries the two halves
/// [`nvs_runtime::host::Narrowing`] carries: a JSON array of the capability names a `grants:` left
/// that context able to ask for, and a JSON object of the `[limits]` keys in force on it with the
/// text each was written as. Null on either side is a context that narrowed that half of nothing,
/// and a job held to the deployment's own ceiling — which is what a narrowing sits under rather
/// than beside. [`grants_recorded`] and [`limits_recorded`] are where each is read off the context.
/// Neither column is on [`DEAD_TABLE`]: a dead-lettered job is never run again, and what that row
/// is kept for is the failure its attempts recorded.
///
/// **A live queue converges onto it by one `Safe` step per table and one `Locking` index build.**
/// A nullable column with no default is a catalog write on all four dialects, which is the whole
/// reason `tag` is declared that way; the index over `(queue, tag)` is built over every row that is
/// already there, and `rule:core-classes/schema-plan` grades a build no v1 emitter runs
/// concurrently as `Locking`. So `nvs queue migrate` takes the columns unasked and the index with
/// `--including-risky`, and a deployment that is not ready for the build has the column regardless.
///
/// **`nvs_jobs_roster` is led by `state`, for [`QUEUES_POSTGRES`] alone.** `nvs_jobs_due` is led by
/// `queue`, which is what a claim keyed on one queue seeks; the roster asks which queues hold
/// pending rows at all, and only an index led by `state` lets it step from one such name to the
/// next. `run_at` closes the key so the `exists` each name is checked with is a seek too, whatever
/// index the planner picks. Its build is `Locking` on a live queue for `tag`'s index's reason.
///
/// **`nvs_jobs_purge` is `(queue, id)`, for [`PURGE_POSTGRES`] and its siblings.** A purge batch is
/// `order by id limit N` within one queue, and its state test is an `or` over a bound value that no
/// index key can carry, so the only index that serves it is one where `id` follows `queue`
/// directly: the batch walks the queue from its oldest row and stops at its bound. Without it each
/// batch sorts every row of the queue, and the drain loop
/// `rule:concurrency/queue-deletion-is-explicit-and-bounded` describes is quadratic in the history
/// it removes.
/// `a_sqlite_purge_walks_one_queue_in_id_order_without_a_sort` guards the plan.
///
/// **Finished jobs are kept until a program purges them, and that is the retention.**
/// `rule:concurrency/queue-deletion-is-explicit-and-bounded` makes deletion the program's call, and
/// `stats`'s `attempts` counts every row still in the queue (`rule:concurrency/queue-members`),
/// so [`COUNTS_POSTGRES`] reads every row of its queue by definition. Both are linear in what a
/// program has left unpurged, and a purge on the program's schedule is what keeps that small.
///
/// **What it spends:** two indexed [`KEY_WIDTH`]-wide columns per job row, plus the two documents
/// `grants` and `limits` hold. `dedupe_pending` is what a partial index costs nothing for —
/// memory footprint spent to buy one spelling everywhere the queue runs instead of two spellings on two
/// backends — and `tag` is one more, written once by `push` and read by no statement a request or a
/// worker runs. The narrowing pair is bounded by the capability roster and the `[limits]` keys
/// rather than by anything a caller writes, and both are written once and released with the row.
/// `nvs_jobs_roster` is one more index entry per job row, rewritten by every statement that moves
/// `state` or `run_at` — a constant per write, bought to make the roster O(queues).
/// `nvs_jobs_purge` is one more entry per row as well, written once by `push`, since neither of its
/// columns ever moves. `non_transactional` is one small integer per row, `null` on every job but
/// one pushed while the caller's transaction was on a different connection.
///
/// Every identifier below is a literal this module wrote, so a refusal from the builders is a bug
/// in this function rather than bad input, and the `expect` says which.
#[must_use]
pub fn schema() -> nvs_db::Schema {
    use nvs_db::schema::{Column, IntWidth, ScalarType, Table};

    fn named(name: &str, ty: ScalarType) -> Column {
        Column::new(name, ty).expect("the queue's own column names are bare identifiers")
    }
    let big = || ScalarType::Int(IntWidth::Big);
    let int = || ScalarType::Int(IntWidth::Normal);
    // Indexed text is bounded and payload text is not: `queue`, `tag` and the two dedupe columns
    // are read by a key, while `script`, `args`, `errors`, `grants` and `limits` are a path and the
    // JSON documents no index ever covers.
    let short = || ScalarType::Text {
        max: Some(KEY_WIDTH),
    };
    let long = || ScalarType::Text { max: None };
    let token = || ScalarType::Text {
        max: Some(TOKEN_WIDTH),
    };

    let jobs = Table::new(
        JOBS_TABLE,
        vec![
            named("id", big())
                .identity()
                .expect("`id` is an integer, which is what an identity column may be"),
            named("queue", short()),
            named("script", long()),
            named("args", long()).null(),
            named("state", ScalarType::Int(IntWidth::Small)),
            named("attempts", int()),
            named("max_attempts", int()),
            named("backoff_ms", big()),
            named("run_at", big()),
            // Beside `dedupe_key` and ahead of it, so the pair the enqueue writes one value into
            // stays adjacent: a tag is `dedupe_key`'s kind of column — written once by `push` and
            // read by a filter — and has no `_pending` twin, because nothing releases it.
            named("tag", short()).null(),
            named("dedupe_key", short()).null(),
            named("dedupe_pending", short()).null(),
            named("created_at", big()),
            named("claimed_at", big()).null(),
            // Last, which is where a column a claim answers with has to arrive:
            // `crates/nvs-cli/src/worker.rs` reads the claim's columns by position, so this list and
            // [`CLAIM_POSTGRES`]'s `returning` gain their newest column at the same end.
            named("errors", long()).null(),
            named("grants", long()).null(),
            named("limits", long()).null(),
            // `1` for a job `push` wrote while a transaction was open on another connection and
            // none on the queue's, so the job committed on its own; `null` otherwise.
            // `rule:concurrency/foreign-connection-enqueue-is-counted` is why, [`COUNTS_POSTGRES`]
            // counts it, and no claim reads it.
            named("non_transactional", ScalarType::Int(IntWidth::Small)).null(),
            // The job's random token, written once by `push` and matched by `status`, `cancel`
            // and `delete` beside the id and the queue. Nullable so a live queue converges onto
            // it, and a null never equals a token, so a row written before the column matches no
            // `Queue\Id`.
            named("token", token()).null(),
        ],
    )
    .and_then(|table| table.primary_key(&["id"]))
    .and_then(|table| table.unique(DEDUPE_KEY, &["dedupe_pending"]))
    .and_then(|table| table.index("nvs_jobs_due", &["queue", "state", "run_at"]))
    .and_then(|table| table.index("nvs_jobs_tag", &["queue", "tag"]))
    .and_then(|table| table.index("nvs_jobs_roster", &["state", "queue", "run_at"]))
    .and_then(|table| table.index("nvs_jobs_purge", &["queue", "id"]))
    .expect("the jobs table names its own columns in its own keys");

    let dead = Table::new(
        DEAD_TABLE,
        vec![
            named("id", big()),
            named("queue", short()),
            named("script", long()),
            named("args", long()).null(),
            named("attempts", int()),
            named("max_attempts", int()),
            named("backoff_ms", big()),
            named("run_at", big()),
            named("tag", short()).null(),
            named("dedupe_key", short()).null(),
            named("created_at", big()),
            named("failed_at", big()),
            named("errors", long()),
            // Moved with the row, so a dead-lettered job's `Queue\Id` still reads `Dead`.
            named("token", token()).null(),
            // Moved with the row, so `Core\Queue::retry` puts back the narrowing the enqueuing
            // context recorded: a job whose row records none runs at the worker's ceiling, so a
            // retried job that lost these would run wider than it was pushed. Nullable for
            // `token`'s reason, and a row dead-lettered before the columns has `null` in both.
            named("grants", long()).null(),
            named("limits", long()).null(),
        ],
    )
    .and_then(|table| table.primary_key(&["id"]))
    .and_then(|table| table.index("nvs_dead_jobs_queue", &["queue"]))
    .expect("the dead-letter table names its own columns in its own keys");

    nvs_db::Schema::new(vec![jobs, dead]).expect("two tables, named apart")
}

/// What a database lacks of everything [`schema`] asks for, as lines a caller can print.
///
/// The empty answer is the only one a queue may be served on, and a boot that finds anything here
/// refuses to start. `rule:core-classes/queue-storage-is-a-table`'s "at most one pending job per
/// key" is the unique key over `dedupe_pending`: on a database carrying it [`INSERT_POSTGRES`] is
/// race-free at `read committed`, and on a deployment that never ran `nvs queue migrate` the same
/// statement reads as though it held and admits a second pending job under one key. Answering the
/// question once, off a schema the boot already read, is what makes that a failure to start rather
/// than a race a request discovers, and it costs no request time at all.
///
/// **A key is matched by the columns it covers and reported under [`schema`]'s name for it.** The
/// guarantee is the uniqueness rule over the column, not the identifier it was created as, so a
/// server holding it under a name of its own is converged — a comparison by name would refuse a
/// boot that is fine, which is the failure mode a boot check can least afford.
///
/// **The dedupe key leads the answer.** Every other absence fails a statement the first time one
/// runs, where a missing [`DEDUPE_KEY`] is silent until two pushes race, so it is the line an
/// operator reads first. A missing table subsumes what it holds: nothing under it is listed twice.
///
/// **What it spends:** one `String` per missing thing, built once per boot and dropped by the
/// caller that printed it. Nothing is held, and no request path reaches this.
#[must_use]
pub fn schema_shortfall(live: &nvs_db::Schema) -> Vec<String> {
    fn over(columns: &[nvs_db::Ident]) -> String {
        let names: Vec<&str> = columns.iter().map(nvs_db::Ident::as_str).collect();
        format!("(`{}`)", names.join("`, `"))
    }
    fn covered(held: &[nvs_db::Key], want: &nvs_db::Key) -> bool {
        held.iter().any(|key| key.columns() == want.columns())
    }

    // Rank 0 is the dedupe key and rank 1 is everything else, so one stable sort over the pairs is
    // the whole of the ordering and the declaration order survives inside each rank.
    let mut missing: Vec<(u8, String)> = Vec::new();
    for want in schema().tables() {
        let name = want.name();
        let Some(held) = live.table(name) else {
            missing.push((1, format!("table `{name}`")));
            continue;
        };
        for column in want.columns() {
            if held.column(column.name()).is_none() {
                missing.push((1, format!("column `{name}`.`{}`", column.name())));
            }
        }
        if held.primary_key_columns() != want.primary_key_columns() {
            missing.push((
                1,
                format!(
                    "the primary key of `{name}` over {}",
                    over(want.primary_key_columns())
                ),
            ));
        }
        for key in want.unique_keys() {
            if !covered(held.unique_keys(), key) {
                let rank = u8::from(key.name().as_str() != DEDUPE_KEY);
                missing.push((
                    rank,
                    format!(
                        "unique key `{}` on `{name}` over {}",
                        key.name(),
                        over(key.columns())
                    ),
                ));
            }
        }
        for key in want.indexes() {
            if !covered(held.indexes(), key) {
                missing.push((
                    1,
                    format!(
                        "index `{}` on `{name}` over {}",
                        key.name(),
                        over(key.columns())
                    ),
                ));
            }
        }
    }

    missing.sort_by_key(|(rank, _)| *rank);
    missing.into_iter().map(|(_, line)| line).collect()
}

/// `rule:concurrency/queue-members`'s `push`, as one statement.
///
/// **One statement rather than a check and an insert**, because two would be two moments and
/// `rule:concurrency/enqueue-commits-with-your-write` is about there being one. The `existing` arm
/// is `key`'s dedupe, read off the `dedupe_pending` column this same statement writes, and it costs
/// nothing at all when `$1` is `null`: `dedupe_pending = null` is never true, so the arm is empty
/// and the `not exists` guard admits the insert. That is why there is no second spelling of this
/// statement for the commoner call that passes no key — a branch here would be a second SQL text
/// for the statement cache (`rule:core-classes/db-one-api`) to hold and a second thing to keep
/// right.
///
/// **`$1` is written into two columns and bound once.** `dedupe_key` is what the job was pushed
/// under, as [`dedupe_slot`] writes it, and stays on the row for as long as the row does; `dedupe_pending` is
/// `rule:core-classes/queue-storage-is-a-table`'s guarantee, the column [`schema`] puts a plain
/// unique key over, and it holds that key only while the job is pending — [`CLAIM_POSTGRES`],
/// [`SUCCEEDED_POSTGRES`] and [`CANCEL_POSTGRES`] clear it and [`RETRY_POSTGRES`] restores it from
/// `dedupe_key`. A `$n` may be named as often as a statement likes, so the pair costs this dialect
/// no parameter at all; a repeated bound slot in [`INSERT_MYSQL`]'s array is what it costs the
/// other one.
///
/// **The job's own values are bound in the order [`schema`] declares their columns, and a value
/// added to the job joins the end.** `crates/nvs-cli/src/worker.rs` reads the claim's columns by
/// position, so a value written anywhere but the end is a column list a session has to check
/// against every other statement: `tag` sits after `created_at`, and after it the narrowing
/// [`grants_recorded`] and [`limits_recorded`] read off the enqueuing context. `tag` writes one
/// column and has no `_pending` twin for the reason
/// `rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them` gives: nothing releases a tag.
///
/// The trailing `union all` is what makes the answer one row in both cases: a deduped push answers
/// with the pending job's own id, which is what a caller that wanted "at most one" asked for.
/// The third case is a race: two pushes of an unseen key both find `existing` empty. The second
/// insert waits on the first one's entry in `nvs_jobs_dedupe`, and `on conflict … do nothing`
/// makes it insert nothing once the first commits, so the statement answers no row and raises no
/// error. [`PENDING_POSTGRES`] then reads the winner's job, and `push_in_one` owns that loop.
/// `pub` for the reason [`CLAIM_POSTGRES`] is, with a different caller: `crates/nvs-stdlib/tests/queue.rs`
/// pushes a job with this statement and then claims and dead-letters it against a real server, and a
/// test target is another crate. A copy of the text there would assert over the copy.
///
/// **PostgreSQL's dialect, and [`INSERT_MYSQL`] is the same push where a `returning` cannot be
/// had** — that constant's doc owns where the two part, and [`Split`]'s owns what a backend that
/// cannot answer in one statement does instead.
pub const INSERT_POSTGRES: &str = "with existing as (\
     select id, token from nvs_jobs where dedupe_pending = $1::text limit 1\
 ), inserted as (\
     insert into nvs_jobs \
     (queue, script, args, state, attempts, max_attempts, backoff_ms, run_at, dedupe_key, \
      dedupe_pending, created_at, tag, grants, limits, non_transactional, token) \
     select $2::text, $3::text, $4::text, $5::smallint, 0, $6::int, $7::bigint, $8::bigint, \
            $1::text, $1::text, $9::bigint, $10::text, $11::text, $12::text, $13::smallint, \
            $14::text \
     where not exists (select 1 from existing) \
     on conflict (dedupe_pending) do nothing \
     returning id, token\
 ) select id, token from inserted union all select id, token from existing limit 1";

/// The job pending under a key, read after [`INSERT_POSTGRES`] stood down on its `on conflict`
/// clause: the job of the push that won the race.
///
/// A statement of its own, because the winner committed after [`INSERT_POSTGRES`]'s snapshot was
/// taken, and only a new statement sees its row. `pub` for [`CLAIM_POSTGRES`]'s reason.
pub const PENDING_POSTGRES: &str =
    "select id, token from nvs_jobs where dedupe_pending = $1::text limit 1";

/// `rule:concurrency/claiming-is-one-statement`'s claim, as the one statement that finds a job and marks it in the same moment.
///
/// **`for update skip locked` is the whole of the mutual exclusion**, and it is why a fleet needs no
/// protocol of ours: two workers running this against one server cannot come back with the same row,
/// because the second one's lock attempt steps over what the first is holding instead of queueing
/// behind it. The rule names the other backends' spellings — `readpast`, and SQLite's immediate
/// transaction — and each brings its own text, for the reason [`Split`]'s doc gives.
///
/// **The `update` is in the same statement as the `select`**, as a CTE, because two statements would
/// be two moments: the lock the first took is released by its own commit before the second could
/// arrive, and the row it found would be free in between. That is [`INSERT_POSTGRES`]'s reasoning applied to
/// the read side.
///
/// **Two arms, and the second is the claim's visibility timeout.** A pending row is claimable once
/// its `run_at` has passed; a claimed one is claimable again when nothing has finished it within
/// `[queue] visibility` of the claim. `$3` is that cutoff — the instant `visibility` before now,
/// computed by the caller — rather than a bound written into this text, because [`schema`]'s
/// `claimed_at` records when the claim was *taken* precisely so that
/// `rule:config/the-config-is-an-immutable-snapshot`'s reload can move the bound under jobs that
/// are already claimed.
///
/// **`attempts` is incremented by the claim and not by the failure that follows it.** The bound
/// on attempts (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`) has to hold for
/// the worker that dies reporting nothing at all, and an attempt counted only when a job reports
/// its own failure retries forever on exactly the failure mode the timeout above exists for. It is
/// also what makes [`COUNTS_POSTGRES`]'s third counter answer during an attempt rather than after
/// it.
///
/// **Keyed on one queue**, as every other statement here is and as [`schema`]'s `nvs_jobs_due` index
/// is built for: `(queue, state, run_at)` is read leftmost-first, so a claim naming no queue would
/// scan what this one seeks. Which queues one worker asks about is [`QUEUES_POSTGRES`]'s question,
/// asked one statement earlier and against the same two arms.
///
/// **Each arm is its own `limit 1`, and the earlier of the two is the claim.** One `where` joining
/// the arms with an `or` is a set no index returns in `run_at` order, so the server gathered and
/// sorted every due row to take one, and draining a backlog of n was O(n²). Apart, the pending arm
/// is a seek on `(queue, 0, run_at)` that stops at its first unlocked row, and the expired arm reads
/// `state = 1` alone, which is the claims in flight. A claim is O(log n + in-flight), and the order
/// is the one the single `order by run_at, id` gave. Each arm locks the row it found, so the arm that
/// loses keeps one row locked until the statement ends, and another worker steps over it for that
/// long.
///
/// **The claim clears `dedupe_pending`**, which is the moment the job stops being pending in the
/// sense [`schema`]'s unique key means it: a second push of the same key is admitted from here on,
/// and [`RETRY_POSTGRES`] is what puts the key back when an attempt did not return.
///
/// The `returning` list is what running a job needs and nothing else: `queue` is `$1` and the row's
/// other columns are the schema's business. `grants` and `limits` are on it because *building* the
/// isolate is what needs them — `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`
/// has the job run narrowed to what the enqueuing context recorded, and a worker cannot narrow it
/// without reading the pair back.
///
/// `pub` because the worker that claims with it lives in `nvs-cli` — the crate that owns the
/// scheduler a worker is a task on — and the queue's schema has one home, which is here beside the
/// `insert` that writes the columns this reads back.
///
/// **PostgreSQL's dialect, and [`CLAIM_MYSQL`] is the same claim where a data-modifying CTE cannot
/// be had** — the same two arms, the same lock, and the same columns in the same order, taken by
/// two statements inside one transaction rather than by one.
pub const CLAIM_POSTGRES: &str = "with pending as (\
     select id, run_at from nvs_jobs \
     where queue = $1::text and state = 0 and run_at <= $2::bigint \
     order by run_at, id limit 1 \
     for update skip locked\
 ), expired as (\
     select id, run_at from nvs_jobs \
     where queue = $1::text and state = 1 and claimed_at <= $3::bigint \
     order by run_at, id limit 1 \
     for update skip locked\
 ), due as (\
     select id from (select id, run_at from pending union all select id, run_at from expired) as arms \
     order by run_at, id limit 1\
 ) update nvs_jobs set state = 1, attempts = attempts + 1, claimed_at = $2::bigint, \
   dedupe_pending = null \
   where id in (select id from due) \
   returning id, script, args, attempts, max_attempts, backoff_ms, errors, grants, limits";

/// `rule:core-classes/queue-storage-is-a-table`'s unanswered question — *which* queues a worker asks about — answered by the table
/// rather than by a key.
///
/// **The `[queue]` block names no roster and this module does not invent one.** `connection`,
/// `workers`, `max_attempts` and `visibility` are the whole of what an operator writes, so a
/// worker's queues cannot come from configuration without adding a fifth key that rule would then
/// have to mean. The honest reading of a block that says nothing is *every queue*, and a queue
/// exists exactly when a row names it: `push` writes the name as a column value and no queue is
/// declared anywhere else, which is what makes the table the only place the roster could be read
/// from.
///
/// **The two arms are [`CLAIM_POSTGRES`]'s, so the roster is due work and not every name the table has ever
/// held.** A queue whose rows are all finished, cancelled or claimed-and-still-within-visibility
/// answers nothing here, so a worker spends no claim on it. `$1` and `$2` are that statement's `$2`
/// and `$3` — now, and the instant `[queue] visibility` before it.
///
/// **O(queues · log n) and not O(due rows), because it is a loose index scan.**
/// `crates/nvs-cli/src/worker.rs`'s `turn` asks it before every round of claims, and a round takes
/// at most one job per queue, so a roster that read every due row would make draining a backlog of
/// n O(n²). The pending arm therefore never reads a row twice for one name: `pending` steps from
/// one queue name holding a `state = 0` row to the next through `nvs_jobs_roster`, one seek per
/// name, and each name is then kept only if one seek finds a row of it already due. The expired arm
/// reads `state = 1` alone, which is the jobs workers hold now — O(in-flight), not O(backlog).
/// PostgreSQL's planner does not skip-scan a `distinct`, so the step is written out.
///
/// **PostgreSQL's dialect, and each other dialect writes its own text** — [`QUEUES_MYSQL`] asks the
/// same question through a construct MySQL does skip-scan, and [`QUEUES_SQLSERVER`] through the one
/// recursive form T-SQL allows.
pub const QUEUES_POSTGRES: &str = "with recursive pending (queue) as (\
        select min(queue) from nvs_jobs where state = 0 \
        union all \
        select (select min(later.queue) from nvs_jobs later \
            where later.state = 0 and later.queue > pending.queue) \
        from pending where pending.queue is not null\
    ) select queue from pending where queue is not null and exists (\
        select 1 from nvs_jobs due where due.queue = pending.queue \
        and due.state = 0 and due.run_at <= $1::bigint\
    ) union select queue from nvs_jobs where state = 1 and claimed_at <= $2::bigint";

/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s write-back for an attempt that returned, and [`CLAIM_POSTGRES`]'s other half.
///
/// **Keyed on the lease and not only on the id.** `claimed_at` is the instant the worker's own
/// claim wrote, so a write-back whose row has since been handed to another worker by the claim's
/// visibility timeout (`rule:concurrency/claiming-is-one-statement`) matches nothing and changes
/// nothing — which is the only reading of at-least-once that does not let a slow worker's late
/// acknowledgement cancel the attempt that replaced it. A statement matching no row is therefore an
/// ordinary outcome here rather than an error, and the affected count is what says which happened.
///
/// `claimed_at` is cleared with the state for the same reason [`CLAIM_POSTGRES`] sets it: it means *this
/// claim*, and a finished job holds none. `dedupe_pending` is cleared beside it, and it costs
/// nothing to clear a column the claim already cleared: this row is being rewritten either way, and
/// a statement that maintains [`schema`]'s column about its own row is one that holds the guarantee
/// without resting on which statement ran before it.
///
/// The `2` is `Core\Queue\State::Succeeded`'s ordinal, a literal for [`PENDING`]'s reason and held
/// to the enum by `queue_statements_agree_with_the_state_enum`, in both dialects.
///
/// `pub` for [`CLAIM_POSTGRES`]'s reason: the worker that writes it lives in `nvs-cli`, and the
/// queue's schema has one home.
///
/// **PostgreSQL's dialect, and [`SUCCEEDED_MYSQL`] is the other one**, binding the same two values
/// in the same order.
pub const SUCCEEDED_POSTGRES: &str = "update nvs_jobs set state = 2, claimed_at = null, \
    dedupe_pending = null \
    where id = $1::bigint and claimed_at = $2::bigint";

/// The other write-back of `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`: the
/// attempt did not return, and the job is armed for the next one.
///
/// Back to `Pending` — the `0` is that ordinal — with `run_at` pushed out to what [`retry_at`]
/// computed, which is why the delay is a bound parameter rather than arithmetic in the statement:
/// the backoff ladder is exponential *and jittered*, and neither the previous rungs nor the jitter
/// is something SQL should be deciding on a row it is already updating.
///
/// Keyed on the lease exactly as [`SUCCEEDED_POSTGRES`] is, and for the same reason.
///
/// **`dedupe_pending` comes back from `dedupe_key`**, because the row is pending again and
/// [`schema`]'s column says exactly that. It is the one statement that restores it, and it is where
/// the guarantee could be refused rather than silently lost: a key pushed again while this job was
/// claimed already holds the unique key, and this update is then rejected as an ordinary
/// [`insert_refused`] — which is the same answer the partial index gave when the row went back to
/// `state = 0` underneath it.
///
/// **`errors` is written back with the count**, because this is the statement that survives an
/// attempt: `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` has the array gaining
/// one entry per failure, and a row armed for the next attempt without it would reach [`DEAD_TABLE`]
/// carrying its last failure alone. The whole array is bound rather than appended to in SQL —
/// [`dead_errors`] builds it from what the claim answered with, so no dialect needs a JSON function
/// and every dialect writes the same text.
///
/// **PostgreSQL's dialect, and [`RETRY_MYSQL`] is the other one** — the same values, in an order
/// that dialect's placeholders force rather than choose, which that constant's doc owns.
pub const RETRY_POSTGRES: &str = "update nvs_jobs set state = 0, run_at = $3::bigint, \
    errors = $4::text, claimed_at = null, dedupe_pending = dedupe_key \
    where id = $1::bigint and claimed_at = $2::bigint";

/// The third write-back, the dead-letter move, and the floor under the other two: the attempt was
/// the job's last, so the row leaves [`JOBS_TABLE`] for [`DEAD_TABLE`] instead of being armed
/// again.
///
/// **One statement, because the move is one moment.** The `delete` is a data-modifying CTE whose
/// `returning` list is what the `insert` selects from, so there is no instant in which the job is in
/// both tables or in neither — which is exactly the claim [`STATUS_POSTGRES`]'s doc makes about its two arms,
/// held here rather than by a transaction a worker would otherwise have to open around two
/// statements and keep right on every path out of them.
///
/// **Keyed on the lease exactly as [`SUCCEEDED_POSTGRES`] and [`RETRY_POSTGRES`] are**, and for the
/// same reason: a worker that overran the visibility window matches no row here, so it cannot
/// dead-letter a job the claim that replaced it is still running.
///
/// The columns are listed rather than `select *`-ed because the two tables are deliberately not one
/// shape: the job keeps its `id` and its `queue` ([`DEAD_TABLE`]'s doc says why), leaves `state` and
/// `claimed_at` behind — a row is `Dead` by being here and nothing holds it — and gains `failed_at`.
///
/// **`errors` is bound and not carried across**, even though both tables hold the column: the value
/// this row wants is the array plus the attempt that has just exhausted it, and [`dead_errors`] is
/// what appends that entry to what the claim answered with. Copying the column and appending in SQL
/// would need a JSON function in four dialects to say what one bound text says in all of them.
///
/// **`attempts` is at most the maximum.** A job whose last attempt never reported is claimed once
/// more and moved without a run, so the claim's count is one too high. `maximumAttempts()` minus
/// `attempts()` would then be below zero.
///
/// **PostgreSQL's dialect, and [`DEAD_LETTER_MYSQL`] is the same move where a `delete … returning`
/// cannot be had** — the same two tables and the same lease, copied and then removed inside one
/// transaction rather than removed and then copied inside one statement.
pub const DEAD_LETTER_POSTGRES: &str = "with moved as (\
     delete from nvs_jobs where id = $1::bigint and claimed_at = $2::bigint \
     returning id, queue, script, args, attempts, max_attempts, backoff_ms, run_at, tag, \
     dedupe_key, created_at, token, grants, limits\
 ) insert into nvs_dead_jobs \
 (id, queue, script, args, attempts, max_attempts, backoff_ms, run_at, tag, dedupe_key, \
 created_at, failed_at, errors, token, grants, limits) \
 select id, queue, script, args, \
 case when attempts > max_attempts then max_attempts else attempts end as attempts, \
 max_attempts, backoff_ms, run_at, tag, dedupe_key, \
 created_at, $3::bigint, $4::text, token, grants, limits from moved";

/// A statement one backend spells as two, and the pair a caller runs inside **one transaction**.
///
/// **The pair is one moment or it is nothing**, which is why it is a type rather than two loose
/// constants beside each other. [`CLAIM_POSTGRES`]'s own doc argues the property: a claim's `select`
/// and its `update` cannot be two commits, because the lock the first took is released by its own
/// commit before the second could arrive and the row it found would be free in between. PostgreSQL
/// reaches that with a data-modifying CTE and pays one round trip; a backend that has no such
/// construct reaches the *same* property with an explicit transaction around these two and pays
/// four. So the difference between the dialects is latency and nothing else — latency spent
/// where the construct is not available, rather than a weaker guarantee sold as a dialect.
///
/// A caller that ran [`Self::first`] and committed without [`Self::then`] has published half a
/// claim, half a push, half a move or half a removal. The transaction is therefore not the caller's
/// convenience: it is what these two texts *mean*, and it is the one thing a second backend cannot
/// omit.
#[derive(Debug)]
pub struct Split {
    /// The statement run first: the one the rest of the pair is decided from.
    ///
    /// **Something has to carry the pair's meaning across the gap between two round trips that a
    /// single statement did not have, and which mechanism that is belongs to the dialect.** Where
    /// the backend has row locks and concurrent writers to need them from, this statement takes
    /// them and the claim's mutual exclusion rests on its `for update skip locked`
    /// ([`CLAIM_MYSQL`]). Where the backend has one writer, the transaction around the pair is
    /// already the exclusion and this statement carries no clause at all ([`CLAIM_SQLITE`]).
    pub first: &'static str,
    /// The statement run second, in the same transaction.
    ///
    /// Keyed by the row [`Self::first`] answered where the pair carries one, and run whatever that
    /// answered where the two texts are one member's two arms rather than a read and a write
    /// ([`DELETE_SQLITE`]). Either way what the transaction buys is the same: the pair is one
    /// moment, and nothing decided in the first statement can have been undone by the time the
    /// second runs.
    pub then: &'static str,
}

/// [`INSERT_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged for
/// [`schema`]'s reason: MariaDB does answer `insert … returning`, and a second text spelling one
/// statement two ways is the drift the one-home rule exists to prevent.
///
/// **The dedupe read is keyed on `dedupe_pending`, not on `dedupe_key`**, which is what both
/// dialects do: [`schema`]'s column holds the key while the job is pending and `null` once it is
/// not, so `dedupe_pending = ?` *is* `dedupe_key = ? and state = 0` said in the form a plain unique
/// index can answer. Written the other way this `select … for update` would scan `nvs_jobs` and
/// lock every row it passed — a table lock in all but name, on the one statement every enqueue
/// runs.
///
/// **The insert names `dedupe_pending` as a tenth bound slot**, where [`INSERT_POSTGRES`] simply
/// names `$1` twice: a `?` is bound by the position it occupies in the text and cannot be named
/// again, so the key is encoded once and bound twice, which is what the doubled `dedupe` in the
/// caller's array is. Ten slots for nine values is the whole of what this dialect pays for the
/// column the other one gets for nothing.
///
/// **The insert answers no id, and the caller reads one off the write's own OK packet**
/// ([`nvs_db::MySqlRows::last_id`]) rather than from a second query. That value is the connection's
/// own state and not the server's, so nothing another session did can be read there, and a
/// `select last_insert_id()` would be a third round trip for a number the second one already
/// carried.
///
/// **A deduped push answers the pending job's id from [`Split::first`], and [`Split::then`] does
/// not run at all** — [`INSERT_POSTGRES`]'s trailing `union all` moved out of the SQL and into
/// the caller, not a second meaning.
///
/// **The read takes no lock.** A `for update` over an absent key takes a gap lock, and two pushes
/// of one unseen key each held one and then waited on the other's to insert: a deadlock every
/// time they met. A plain read takes nothing, so two such pushes meet only on [`DEDUPE_KEY`], as a
/// `1062` or, behind an entry a claim has just cleared, a `1213`. `push_in_two` retries both and
/// returns the winner's job, and it is one locking round trip cheaper on every keyed push.
///
/// **A push with no key runs [`Split::then`] alone**, and [`push_in_two`] owns why that is not
/// merely two round trips saved: `dedupe_pending = null` is a range scan here where
/// [`INSERT_POSTGRES`]'s `existing` arm is an empty CTE.
pub const INSERT_MYSQL: Split = Split {
    first: "select id, token from nvs_jobs where dedupe_pending = ? limit 1",
    then: "insert into nvs_jobs \
           (queue, script, args, state, attempts, max_attempts, backoff_ms, run_at, dedupe_key, \
           dedupe_pending, created_at, tag, grants, limits, non_transactional, token) \
           values (?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
};

/// [`INSERT_MYSQL`]'s read once more, after a push inside the caller's transaction lost the race.
///
/// **It locks, because a plain read there may not see the winner.** InnoDB's default isolation is
/// `repeatable read`, and a transaction's plain reads all see the snapshot its first read took. A
/// winner that committed after the caller's transaction began is outside that snapshot, so a
/// plain read would find nothing and the insert would be refused again. A locking read reads the
/// newest committed row. Outside the caller's transaction each attempt opens its own, and its
/// first read is fresh. `lock in share mode` is the syntax both MySQL and MariaDB accept.
/// `pub` for [`CLAIM_POSTGRES`]'s reason.
pub const REREAD_MYSQL: &str =
    "select id, token from nvs_jobs where dedupe_pending = ? limit 1 lock in share mode";

/// [`INSERT_MYSQL`] on the backend with one writer, which is that pair with the locking clause
/// removed.
///
/// **The read carries no `for update`, and what replaces it is the transaction itself.** This pair
/// runs inside `nvs_db::sqlite::SqliteConn::begin_immediate`'s transaction — [`CLAIM_SQLITE`] owns
/// why every [`Split`] on this backend does — so the write lock is taken before the `select` runs
/// and no second connection can insert a row carrying this key between the read and the insert.
/// That is what [`INSERT_MYSQL`]'s row lock buys where there are concurrent writers to need one,
/// and it is why a `for update` here would be a syntax error rather than a missing safeguard.
///
/// **The ordering is what makes it safe, and that is the immediate transaction's whole point.** A
/// deferred transaction reading first would hold a shared lock and then ask to upgrade it for the
/// insert — the upgrade SQLite refuses without honouring the busy timeout — so this text run
/// outside an immediate transaction fails under exactly the concurrency it exists to survive,
/// rather than merely guaranteeing less.
///
/// Everything else transcribes. The read is keyed on `dedupe_pending` for [`INSERT_MYSQL`]'s
/// reason, the insert names that column as a tenth bound slot because a `?` is bound by position
/// and cannot be named twice, and a deduped push answers the pending job's id from [`Split::first`]
/// with [`Split::then`] never running at all.
pub const INSERT_SQLITE: Split = Split {
    first: "select id, token from nvs_jobs where dedupe_pending = ? limit 1",
    then: "insert into nvs_jobs \
           (queue, script, args, state, attempts, max_attempts, backoff_ms, run_at, dedupe_key, \
           dedupe_pending, created_at, tag, grants, limits, non_transactional, token) \
           values (?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
};

/// The same enqueue in T-SQL, as a [`Split`] for [`INSERT_MYSQL`]'s reason and one of its own.
///
/// **A common table expression cannot carry a data-modifying statement here**, so
/// [`INSERT_POSTGRES`]'s single text has no transcription at all: the dedupe read and the insert are
/// two statements in one transaction, exactly as the second dialect runs them, and the transaction
/// is what makes them one moment.
///
/// **The read takes no range lock, for [`INSERT_MYSQL`]'s reason.** `updlock, holdlock` locked the
/// gap an absent key would occupy, and two pushes of one unseen key each held that range and then
/// waited on the other's to insert: a `1205` deadlock. A plain read lets both insert, and
/// `nvs_jobs_dedupe` refuses the second with `2601` or `2627`. `push_in_tds` retries it, and the
/// second read finds the job that won. At `read committed` that read waits for the winner's commit
/// and then sees its row.
///
/// **`output inserted.id` rather than a second read**, because this driver's answer to
/// "what id did that insert take" is a row the insert itself returns: `scope_identity()` is another
/// statement on a connection this member is already holding inside a transaction, and an identity
/// read that is a statement apart from its insert is a thing a session has to keep right forever.
/// Every bound value is declared `nvarchar` (`nvs_db::tds::rpc`'s parameter encoding), so each one
/// the column table types as a number is cast where it is written — the same job
/// [`INSERT_POSTGRES`]'s `::` casts do.
pub const INSERT_SQLSERVER: Split = Split {
    first: "select top 1 id, token from nvs_jobs where dedupe_pending = @p1",
    then: "insert into nvs_jobs \
           (queue, script, args, state, attempts, max_attempts, backoff_ms, run_at, dedupe_key, \
           dedupe_pending, created_at, tag, grants, limits, non_transactional, token) \
           output inserted.id, inserted.token \
           values (@p1, @p2, @p3, cast(@p4 as smallint), 0, cast(@p5 as int), \
           cast(@p6 as bigint), cast(@p7 as bigint), @p8, @p9, cast(@p10 as bigint), @p11, \
           @p12, @p13, cast(@p14 as smallint), @p15)",
};

/// [`CLAIM_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
///
/// **The `select` answers [`CLAIM_POSTGRES`]'s `returning` list, in its order**, so a worker reads
/// the same column at the same ordinal whichever dialect it claimed with — the slots
/// `crates/nvs-cli/src/worker.rs` names by position, and
/// `all_three_dialects_answer_a_claim_with_the_same_columns` is what holds them together.
/// `attempts + 1 as attempts` is what makes that true across the split: PostgreSQL's `returning`
/// runs after its own `update` and so reads the incremented value, while here the `update` has not
/// run yet, so the column is read as the value it is about to have. A claim answering the
/// pre-increment count would stop the backoff ladder one rung short of `max_attempts`.
///
/// **`skip locked` is on the `select` and the mutual exclusion is unchanged**: the same row lock,
/// asked for by the same clause, held now by an explicit transaction instead of by a single
/// statement — two workers still cannot come back with one row. MySQL has had it since 8.0 and
/// MariaDB since 10.6, which is the floor [`schema`]'s tables already sit on: `for update skip
/// locked` is a row lock, and InnoDB is the engine that has them.
///
/// The `update` is keyed by `id` rather than by a subquery, because [`Split::first`] has already
/// named the row and holds its lock: PostgreSQL's `where id in (select id from due)` exists to
/// reach its own CTE, and there is no CTE here to reach.
///
/// **The two arms are [`CLAIM_POSTGRES`]'s, each a locked `limit 1` in parentheses**, and the outer
/// `select` keeps the earlier of the two. A `?` is a position and cannot be named twice, so
/// [`Split::first`] binds four values where the other dialects bind three: the queue, now, the
/// queue again, and the cutoff.
pub const CLAIM_MYSQL: Split = Split {
    first: "select id, script, args, attempts + 1 as attempts, max_attempts, backoff_ms, errors, \
            grants, limits \
            from (\
            (select id, script, args, attempts, max_attempts, backoff_ms, errors, grants, limits, \
            run_at from nvs_jobs \
            where queue = ? and state = 0 and run_at <= ? \
            order by run_at, id limit 1 for update skip locked) \
            union all \
            (select id, script, args, attempts, max_attempts, backoff_ms, errors, grants, limits, \
            run_at from nvs_jobs \
            where queue = ? and state = 1 and claimed_at <= ? \
            order by run_at, id limit 1 for update skip locked)\
            ) as arms \
            order by run_at, id limit 1",
    then: "update nvs_jobs set state = 1, attempts = attempts + 1, claimed_at = ?, \
           dedupe_pending = null where id = ?",
};

/// [`CLAIM_MYSQL`]'s two statements in SQLite's dialect, and it is
/// `rule:concurrency/claiming-is-one-statement`'s immediate transaction that makes them a claim.
///
/// The columns are [`CLAIM_POSTGRES`]'s `returning` list in its order, `attempts + 1 as attempts`
/// included and for [`CLAIM_MYSQL`]'s reason — the `update` has not run when the `select` answers,
/// so the column is read as the value it is about to have.
/// `all_three_dialects_answer_a_claim_with_the_same_columns` is what holds all three lists together.
///
/// **There is no locking clause, and the mutual exclusion is stronger rather than weaker.** SQLite
/// has one writer: inside a `nvs_db::sqlite::SqliteConn::begin_immediate` transaction no second
/// connection is writing at all, so two workers cannot come back with one row — which is what
/// `for update skip locked` buys on a backend that has row locks and concurrent writers to need
/// them from. A `skip locked` here would be a syntax error, and the reason not to reach for one is
/// that there is nothing left for it to do. `crates/nvs-db/src/sqlite.rs`'s `begin_immediate` owns
/// why the transaction has to be an immediate one: a deferred transaction that reads and then
/// writes asks to upgrade a shared lock, and SQLite refuses an upgrade without honouring the busy
/// timeout, so the pair below would fail under exactly the concurrency it exists to survive.
///
/// The `update` is keyed by `id` for [`CLAIM_MYSQL`]'s reason as well: [`Split::first`] has named
/// the row, and there is no CTE to reach back into.
///
/// **The two arms are [`CLAIM_POSTGRES`]'s**, each a `limit 1` inside its own subquery because a
/// compound `select` here takes no `order by` on an arm. `?1` to `?3` name the three values, so the
/// queue is bound once and read by both arms, and a caller sends what it sends every other dialect.
pub const CLAIM_SQLITE: Split = Split {
    first: "select id, script, args, attempts + 1 as attempts, max_attempts, backoff_ms, errors, \
            grants, limits \
            from (\
            select * from (select id, script, args, attempts, max_attempts, backoff_ms, errors, \
            grants, limits, run_at from nvs_jobs \
            where queue = ?1 and state = 0 and run_at <= ?2 \
            order by run_at, id limit 1) \
            union all \
            select * from (select id, script, args, attempts, max_attempts, backoff_ms, errors, \
            grants, limits, run_at from nvs_jobs \
            where queue = ?1 and state = 1 and claimed_at <= ?3 \
            order by run_at, id limit 1)\
            ) as arms \
            order by run_at, id limit 1",
    then: "update nvs_jobs set state = 1, attempts = attempts + 1, claimed_at = ?, \
           dedupe_pending = null where id = ?",
};

/// `rule:concurrency/claiming-is-one-statement`'s claim in T-SQL, and one statement rather than a
/// [`Split`] — which is the one place this dialect follows [`CLAIM_POSTGRES`] where the enqueue
/// beside it could not.
///
/// **The shape [`CLAIM_POSTGRES`] takes survives the crossing**: the CTE picks the one due row and
/// the update marks it, in a single statement the server cannot be interrupted inside. What crosses
/// with it is the ordering — `order by run_at, id` needs a `top` to be legal inside a CTE or a
/// derived table, and one row is what a claim takes anyway.
///
/// **`updlock, readpast, rowlock` is `for update skip locked` in this dialect's spelling**, and the
/// three hints are one decision: `updlock` takes the lock the update is about to need, `readpast`
/// steps over a row another worker already holds rather than queueing behind it, and `rowlock`
/// keeps the engine from escalating to a page and stepping over rows nobody holds. Without
/// `readpast` every worker in a fleet serialises on the oldest due row, which is the failure
/// `rule:concurrency/claiming-is-one-statement` exists to refuse.
///
/// **`output inserted.<column>` answers the list a `returning` does**, and the columns are the ones
/// `crates/nvs-cli/src/worker.rs` reads by position — `inserted` is the row *after* the update, so
/// `attempts` is the incremented count, which is what the other dialects answer too.
///
/// **The two arms are [`CLAIM_POSTGRES`]'s, each a `top 1` carrying the three hints**, and the CTE
/// keeps the earlier of the two. A CTE over a `union all` cannot be updated, so the `update` names
/// the table and finds the row by `id`, whose lock the arm that read it already holds.
pub const CLAIM_SQLSERVER: &str = "with due as (\
     select top 1 id from (\
     select * from (select top 1 id, run_at from nvs_jobs with (updlock, readpast, rowlock) \
     where queue = @p1 and state = 0 and run_at <= cast(@p2 as bigint) \
     order by run_at, id) as pending \
     union all \
     select * from (select top 1 id, run_at from nvs_jobs with (updlock, readpast, rowlock) \
     where queue = @p1 and state = 1 and claimed_at <= cast(@p3 as bigint) \
     order by run_at, id) as expired\
     ) as arms order by run_at, id\
 ) update nvs_jobs set state = 1, attempts = attempts + 1, claimed_at = cast(@p2 as bigint), \
   dedupe_pending = null \
   output inserted.id, inserted.script, inserted.args, inserted.attempts, \
   inserted.max_attempts, inserted.backoff_ms, inserted.errors, inserted.grants, \
   inserted.limits \
   where id in (select id from due)";

/// [`DEAD_LETTER_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
///
/// **The copy runs before the delete, which is the reverse of PostgreSQL's order**, and it is the
/// only order there is once the `delete` cannot answer with what it removed: the columns have to be
/// read while they still exist. The move's property is unchanged — the row is in both tables or in
/// neither — and here it is the transaction that holds it where one statement held it by
/// construction.
///
/// **Both halves are keyed on the lease**, exactly as [`DEAD_LETTER_POSTGRES`] is and for its
/// reason: a worker that overran the visibility window matches no row in either half, so it can
/// neither copy nor delete a job the claim that replaced it is still running. Keying only the copy
/// would take a row out from under its new owner.
///
/// The `insert … select` reads `nvs_jobs` and writes `nvs_dead_jobs`, which are two tables, so
/// nothing here meets MySQL's refusal to read the table a statement is writing.
pub const DEAD_LETTER_MYSQL: Split = Split {
    first: "insert into nvs_dead_jobs \
            (id, queue, script, args, attempts, max_attempts, backoff_ms, run_at, tag, \
            dedupe_key, created_at, failed_at, errors, token, grants, limits) \
            select id, queue, script, args, \
            case when attempts > max_attempts then max_attempts else attempts end as attempts, \
            max_attempts, backoff_ms, run_at, tag, \
            dedupe_key, created_at, ?, ?, token, grants, limits from nvs_jobs \
            where id = ? and claimed_at = ?",
    then: "delete from nvs_jobs where id = ? and claimed_at = ?",
};

/// [`DEAD_LETTER_MYSQL`]'s pair, which SQLite runs unchanged.
///
/// **The text is that constant rather than a copy of it, and this is the first of four.** Two
/// literals that must stay identical are two chances to drift, and the module already answers that
/// the same way for MariaDB: what a backend runs unchanged it is given, not sent a transcription
/// of. What differs between these two backends here is the send path and not the SQL — a [`Split`]
/// is bound as owned values on this driver and as encoded wire bytes on that one — and the type of
/// a binding is not a dialect. The day a change belongs to one of them alone is the day this
/// becomes its own literal, and naming the alias is what makes that day's edit a visible one.
///
/// The copy runs before the delete and both halves are keyed on the lease, for
/// [`DEAD_LETTER_MYSQL`]'s reasons. What holds the two as one moment here is the immediate
/// transaction every [`Split`] on this backend runs inside ([`CLAIM_SQLITE`]).
pub const DEAD_LETTER_SQLITE: Split = DEAD_LETTER_MYSQL;

/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s move in T-SQL, as the pair the
/// second dialect runs rather than the `delete … output … into` this one could spell.
///
/// **The copy is written from the table it is read from**, which is the whole of why the pair is
/// safe to split: both halves are keyed on the lease as well as on the id, so a row another worker
/// has since re-claimed matches neither, and the transaction around them is what makes the insert
/// and the delete one moment. A `delete … output deleted.* into nvs_dead_jobs` would be one
/// statement and is refused for a plainer reason than elegance: the two columns the dead-letter row
/// adds are not columns of the row being deleted, so the shape that reads as one statement is one
/// statement with two of its values smuggled through an `output` expression list, and the pair
/// [`DEAD_LETTER_MYSQL`] already proves is the same work said once.
pub const DEAD_LETTER_SQLSERVER: Split = Split {
    first: "insert into nvs_dead_jobs \
            (id, queue, script, args, attempts, max_attempts, backoff_ms, run_at, tag, \
            dedupe_key, created_at, failed_at, errors, token, grants, limits) \
            select id, queue, script, args, \
            case when attempts > max_attempts then max_attempts else attempts end as attempts, \
            max_attempts, backoff_ms, run_at, tag, \
            dedupe_key, created_at, cast(@p1 as bigint), @p2, token, grants, limits from nvs_jobs \
            where id = cast(@p3 as bigint) and claimed_at = cast(@p4 as bigint)",
    then: "delete from nvs_jobs where id = cast(@p1 as bigint) \
           and claimed_at = cast(@p2 as bigint)",
};

/// [`QUEUES_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
///
/// **Not a [`Split`], for [`STATUS_MYSQL`]'s reason**: one statement in both dialects. Its two
/// values are that statement's two, in its order — the instant now, and the instant
/// `[queue] visibility` before it.
///
/// **A `group by` and not [`QUEUES_POSTGRES`]'s recursive step**, because MySQL seeks neither a
/// range nor a `min` on a value from the outer row inside a dependent subquery: the step there reads
/// every pending row once per name, which is O(queues · n). A `group by state, queue` under
/// `state = 0` is what MySQL and MariaDB answer by skipping through `nvs_jobs_roster` instead — one
/// seek per name — so the cost is [`QUEUES_POSTGRES`]'s.
pub const QUEUES_MYSQL: &str = "select pending.queue from (\
        select queue from nvs_jobs where state = 0 group by state, queue\
    ) as pending where exists (\
        select 1 from nvs_jobs due where due.queue = pending.queue \
        and due.state = 0 and due.run_at <= ?\
    ) union select queue from nvs_jobs where state = 1 and claimed_at <= ?";

/// [`QUEUES_POSTGRES`] with SQLite's markers: SQLite seeks the range in the recursive step, and has
/// no skip scan for [`QUEUES_MYSQL`]'s `group by` to use.
pub const QUEUES_SQLITE: &str = "with recursive pending (queue) as (\
        select min(queue) from nvs_jobs where state = 0 \
        union all \
        select (select min(later.queue) from nvs_jobs later \
            where later.state = 0 and later.queue > pending.queue) \
        from pending where pending.queue is not null\
    ) select queue from pending where queue is not null and exists (\
        select 1 from nvs_jobs due where due.queue = pending.queue \
        and due.state = 0 and due.run_at <= ?\
    ) union select queue from nvs_jobs where state = 1 and claimed_at <= ?";

/// The same roster in T-SQL, with a cast at each marker because a bound value arrives declared
/// `nvarchar` and both columns it is compared against are `bigint`.
///
/// **The step is a `row_number() = 1` over a join**, because T-SQL's recursive member allows no
/// subquery, aggregate or `top`. SQL Server turns that filter into a seek for the next name, so the
/// cost is [`QUEUES_POSTGRES`]'s. `maxrecursion 0` lifts the default limit of 100 steps, which
/// would otherwise fail a deployment with more than 100 queues holding pending work.
pub const QUEUES_SQLSERVER: &str = "with pending (queue) as (\
        select min(queue) from nvs_jobs where state = 0 \
        union all \
        select later.queue from (\
            select step.queue, row_number() over (order by step.queue) as place \
            from pending join nvs_jobs step on step.state = 0 and step.queue > pending.queue\
        ) as later where later.place = 1\
    ) select queue from pending where queue is not null and exists (\
        select 1 from nvs_jobs due where due.queue = pending.queue \
        and due.state = 0 and due.run_at <= cast(@p1 as bigint)\
    ) union select queue from nvs_jobs where state = 1 and claimed_at <= cast(@p2 as bigint) \
    option (maxrecursion 0)";

/// [`SUCCEEDED_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
///
/// **The lease keying survives the transcription intact**, which is the whole of what makes this
/// the same write-back rather than a weaker one: `id` and `claimed_at` are bound here in the order
/// they are `$1` and `$2` there, so a worker that overran the visibility window matches no row in
/// either dialect and cannot cancel the attempt that replaced it.
///
/// A statement matching no row therefore stays an ordinary outcome rather than an error, and the
/// affected count is what says which happened — the same reading [`CANCEL_MYSQL`]'s doc makes of a
/// dialect that has no `returning` to answer with.
pub const SUCCEEDED_MYSQL: &str = "update nvs_jobs set state = 2, claimed_at = null, \
    dedupe_pending = null \
    where id = ? and claimed_at = ?";

/// [`SUCCEEDED_MYSQL`], which SQLite runs unchanged — one keyed `update` and no construct behind
/// it, so the lease keying survives with the text. [`DEAD_LETTER_SQLITE`] owns why an alias and not
/// a copy.
///
/// It is one statement, so it needs no transaction of its own: what stage 2's rule requires a
/// transaction for is a pair.
pub const SUCCEEDED_SQLITE: &str = SUCCEEDED_MYSQL;

/// The same write-back in T-SQL, keyed on the lease as every dialect's is: a worker that lost its
/// row to the visibility timeout writes nothing, because `claimed_at` moved under it.
pub const SUCCEEDED_SQLSERVER: &str = "update nvs_jobs set state = 2, claimed_at = null, \
    dedupe_pending = null \
    where id = cast(@p1 as bigint) and claimed_at = cast(@p2 as bigint)";

/// [`RETRY_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
///
/// **Its values go out in a different order from [`RETRY_POSTGRES`]'s, and that is forced rather
/// than chosen.** A `$n` is named where its value is wanted and may be named anywhere; a `?` is
/// bound by the position it occupies in the text. The `run_at` and the `errors` array this writes
/// are in the `set` clause, which is left of the `where`, so this binds `run_at`, `errors`, `id`,
/// `claimed_at` where PostgreSQL binds `id`, `claimed_at`, `run_at`, `errors`. Reordering
/// PostgreSQL's `$n`s to match would be editing a landed text to make a new one resemble it, and
/// the caller is where the two orders are reconciled anyway — once, beside the connection it
/// already had to branch on.
///
/// The delay stays a bound value for [`RETRY_POSTGRES`]'s reason: the backoff ladder is exponential
/// and jittered, and neither is something SQL should be deciding on a row it is already updating.
/// The `0` is `Core\Queue\State::Pending`'s ordinal, held to the enum beside its twin by
/// `queue_statements_agree_with_the_state_enum`.
pub const RETRY_MYSQL: &str = "update nvs_jobs set state = 0, run_at = ?, errors = ?, \
    claimed_at = null, dedupe_pending = dedupe_key \
    where id = ? and claimed_at = ?";

/// [`RETRY_MYSQL`], which SQLite runs unchanged — including its binding order, `run_at`, `errors`,
/// `id`, `claimed_at`, which the `set` clause standing left of the `where` forces in any dialect
/// binding by position. [`DEAD_LETTER_SQLITE`] owns why an alias and not a copy.
///
/// The `0` is `Core\Queue\State::Pending`'s ordinal here as well, and it is the same literal, so
/// `queue_statements_agree_with_the_state_enum` holds it against the enum without a third list to
/// read.
pub const RETRY_SQLITE: &str = RETRY_MYSQL;

/// The same re-arming in T-SQL, and it takes [`RETRY_POSTGRES`]'s numbering rather than
/// [`RETRY_MYSQL`]'s: a marker here carries its own number, so the values go out in the order the
/// keyed dialect sends them — the new `run_at` third rather than first, and the `errors` array after
/// it. `@p4` takes no `cast`, being the text the column already is.
pub const RETRY_SQLSERVER: &str = "update nvs_jobs set state = 0, run_at = cast(@p3 as bigint), \
    errors = @p4, claimed_at = null, dedupe_pending = dedupe_key \
    where id = cast(@p1 as bigint) and claimed_at = cast(@p2 as bigint)";

/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s `errors` array, grown by the attempt that just failed.
///
/// **The one place an entry is appended**, and both write-backs go through it: [`RETRY_POSTGRES`]
/// binds the answer onto the row that is being armed again and [`DEAD_LETTER_POSTGRES`] binds it
/// onto the row leaving [`JOBS_TABLE`], so a job that exhausts its attempts carries their
/// errors without either statement knowing how the array is built. `prior` is the column as the
/// claim answered with it — `None` for a job that has not failed yet.
///
/// The entry's shape: `at` is when the attempt started, which is the lease the write-back is keyed
/// on, so the row says how long that attempt ran for against the `failed_at` beside it, and `class`
/// and `message` are what the isolate answered with — data rather than an exception object, per
/// `rule:security/isolate-shares-nothing`. `message` is truncated at [`MESSAGE_CAP`], and the
/// array keeps its newest [`ERRORS_KEPT`] entries. The two bound the column: a thrown message is
/// arbitrary text under the program's control, and a job may fail any number of times.
///
/// **A `prior` that is not an array is replaced rather than parsed around.** Nothing but this
/// function writes the column, so a value that does not read back as one is a hand edit or
/// corruption — and the alternative to starting a fresh array is dropping the attempt that just
/// failed, which is the one entry a reader is certain to want.
///
/// Built through `serde_json` rather than formatted, because a thrown message is arbitrary text and
/// a hand-rolled array is one unescaped quote away from a column no reader can parse.
///
/// An entry with no retry hint, which is every caller but the worker's. [`attempt_errors`] is the
/// same with the hint.
pub fn dead_errors(prior: Option<&str>, at: i64, class: &str, message: &str) -> String {
    attempt_errors(prior, at, class, message, None)
}

/// [`dead_errors`], with the retry hint the error gave recorded beside the class and the message:
/// `retryAfter` in milliseconds for [`Retry::After`], `giveUp: true` for [`Retry::GiveUp`], and
/// neither for an error with no hint. One fixed-size field, so an entry stays bounded.
pub fn attempt_errors(
    prior: Option<&str>,
    at: i64,
    class: &str,
    message: &str,
    retry: Option<Retry>,
) -> String {
    let mut entry = serde_json::Map::new();
    entry.insert("at".to_string(), at.into());
    entry.insert("class".to_string(), class.into());
    entry.insert("message".to_string(), capped(message).into());
    match retry {
        Some(Retry::After(millis)) => {
            entry.insert("retryAfter".to_string(), millis.into());
        }
        Some(Retry::GiveUp) => {
            entry.insert("giveUp".to_string(), true.into());
        }
        None => {}
    }
    let entry = serde_json::Value::Object(entry);
    let entry = entry.to_string();
    // The earlier entries stay the text they are. They are checked and not built again.
    let mut earlier = std::collections::VecDeque::with_capacity(ERRORS_KEPT);
    let read = prior.and_then(|text| {
        each_entry(text, |one| {
            if earlier.len() + 1 == ERRORS_KEPT {
                earlier.pop_front();
            }
            earlier.push_back(one.get());
        })
    });
    if read.is_none() {
        earlier.clear();
    }
    let room = earlier.iter().map(|one| one.len() + 1).sum::<usize>() + entry.len() + 2;
    let mut errors = String::with_capacity(room);
    errors.push('[');
    for one in earlier {
        errors.push_str(one);
        errors.push(',');
    }
    errors.push_str(&entry);
    errors.push(']');
    errors
}

/// How much of a thrown message an [`dead_errors`] entry keeps.
///
/// Counted in characters and cut on a character boundary, because the column is `utf8mb4` text a
/// reader parses and half a code point is not text.
/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` owns why there is a cap at all;
/// the number is the width at which a message still says what went wrong — a stack of
/// frames or a rendered document does not, and a job row is not where either belongs.
pub const MESSAGE_CAP: usize = 1_024;

/// How many entries a job's `errors` array keeps, the newest ones.
///
/// `maximumAttempts` may be any `uint`, and `Core\Queue::retry` starts the attempts again and keeps
/// the array. So the attempts alone do not bound it. Each failed attempt writes the whole array
/// again, in a worker that has no memory limit.
/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` has the reason for the number.
pub const ERRORS_KEPT: usize = 100;

/// The message an attempt's error keeps: every character [`crate::printable::unprintable`] names
/// replaced by U+FFFD, then [`MESSAGE_CAP`] applied. It borrows when the message is clean and
/// already fits.
///
/// Cleaned before it is cut, so the cap counts the characters a reader sees. A thrown message is
/// text the program wrote, often from what a request sent, and the stored one is printed by
/// `nvs queue`, by a log reader and by a dashboard. Cleaned, it cannot move a terminal's cursor,
/// start a second log line or turn the text after it around. What it spends: one pass over the
/// message per failed attempt, and one copy only where a character is replaced or cut.
fn capped(message: &str) -> std::borrow::Cow<'_, str> {
    let clean = !message.chars().any(crate::printable::unprintable);
    match (clean, message.char_indices().nth(MESSAGE_CAP)) {
        (true, None) => std::borrow::Cow::Borrowed(message),
        (true, Some((at, _))) => std::borrow::Cow::Owned(message[..at].to_string()),
        (false, _) => std::borrow::Cow::Owned(
            message
                .chars()
                .take(MESSAGE_CAP)
                .map(|c| {
                    if crate::printable::unprintable(c) {
                        '\u{FFFD}'
                    } else {
                        c
                    }
                })
                .collect(),
        ),
    }
}

/// The ceiling `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` asks for and names no number for.
///
/// Five minutes, and the two directions it is chosen between: a cap long enough to be worth having
/// spares a queue nothing once the outage it is waiting out is over, and a cap short enough to
/// retry promptly costs a persistently failing job one attempt every cap rather than a doubling
/// sequence that reaches days. Five minutes is the longest delay an operator watching a recovered
/// dependency would still call prompt, and the rung a one-second base reaches on its ninth attempt
/// — past `[queue] max_attempts`'s own default, so an ordinary job never meets it at all.
const RETRY_CAP_MS: i64 = 300_000;

/// When a job whose attempt failed becomes due again: the exponential backoff, jittered and capped,
/// of `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`, over the base `push`
/// recorded on the row.
///
/// **Exponential in the attempts already made**, so the base is the *first* retry's delay and each
/// one after it doubles until [`RETRY_CAP_MS`]. `attempts` is the column [`CLAIM_POSTGRES`] returns, which
/// the claim itself has already incremented, so the first failed attempt arrives here as `1` and
/// waits one base.
///
/// **Jittered by the job's own id rather than by a clock or a random source.** The rule asks for
/// jitter because the failure that matters is the shared one — a hundred jobs against an endpoint
/// that went down retry at the instant it comes back, and land on it together. Spreading them needs
/// their delays to *differ*, not to be unpredictable, and the id is the one thing they do not
/// share; deriving the spread from it keeps this a pure function, which is what lets
/// `a_retry_is_exponential_jittered_and_capped` assert the ladder rather than sample it. The result
/// lies in the top half of the rung — `[full/2, full]`, the "equal jitter" shape — so the ladder
/// still grows with every attempt instead of a late rung landing before an early one.
pub fn retry_at(now: i64, attempts: i64, backoff_ms: i64, id: i64) -> i64 {
    // Clamped before the shift rather than after: 30 rungs is already past the cap for any base a
    // `push` could write, and a shift by 64 is undefined rather than saturating.
    let rungs = u32::try_from(attempts.saturating_sub(1))
        .unwrap_or(0)
        .min(30);
    let full = backoff_ms
        .max(0)
        .saturating_mul(1_i64 << rungs)
        .min(RETRY_CAP_MS);
    let half = full / 2;
    let span = u64::try_from(half).unwrap_or(0).saturating_add(1);
    let spread = i64::try_from(jitter(id, attempts) % span).unwrap_or(0);
    now.saturating_add(half).saturating_add(spread)
}

/// The longest a hint's wait grows to by doubling: one hour. A hint longer than this is the wait
/// itself (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`).
const HINT_CAP_MS: i64 = 3_600_000;

/// The shortest hint [`retry_after_hint`] reads: [`AFTER_MIN_NANOS`] in milliseconds.
const HINT_MIN_MS: i64 = AFTER_MIN_NANOS / 1_000_000;

/// The longest hint [`retry_after_hint`] reads: [`AFTER_MAX_NANOS`] in milliseconds.
const HINT_MAX_MS: i64 = AFTER_MAX_NANOS / 1_000_000;

/// When a job becomes due again after an error that gave a retry hint of `retry_after_ms`: the
/// rule's formula, beside [`retry_at`]'s ladder for an error with none.
///
/// With `attempts` the column the claim incremented (1 for the first failure), `base` is the larger
/// of the hint and `backoff_ms`, and the wait is `base × 2^(attempts-1)`, capped at the larger of
/// one hour and the hint. The jitter is added on top, up to a quarter of that wait, so the wait is
/// never shorter than the hint. The spread comes from the job's id for [`retry_at`]'s reason.
///
/// **The hint is held between one second and one day**, the bounds a `Core\Queue\TryLater`'s own
/// `after` is checked against ([`AFTER_MIN_NANOS`], [`AFTER_MAX_NANOS`]). `TryLater` cannot give a
/// hint outside them, and a `Core\Mail\SendError` or a row written by hand can. A hint of a year
/// would park the job for a year, which is the unbounded wait the rule forbids, and a hint of zero
/// would retry at once.
pub fn retry_after_hint(
    now: i64,
    attempts: i64,
    backoff_ms: i64,
    retry_after_ms: u64,
    id: i64,
) -> i64 {
    let hint = i64::try_from(retry_after_ms)
        .unwrap_or(i64::MAX)
        .clamp(HINT_MIN_MS, HINT_MAX_MS);
    let base = hint.max(backoff_ms).max(0);
    let rungs = u32::try_from(attempts.saturating_sub(1))
        .unwrap_or(0)
        .min(30);
    let full = base
        .saturating_mul(1_i64 << rungs)
        .min(HINT_CAP_MS.max(hint));
    let quarter = full / 4;
    let span = u64::try_from(quarter).unwrap_or(0).saturating_add(1);
    let spread = i64::try_from(jitter(id, attempts) % span).unwrap_or(0);
    now.saturating_add(full).saturating_add(spread)
}

/// The spread [`retry_at`] takes off one job's id, as SplitMix64's finalizer.
///
/// A mixing function and not a hash of anything: what it owes is that two adjacent ids land far
/// apart, which the shift-multiply-shift sequence gives and `id % span` — the obvious spelling —
/// does not, since a queue's ids are consecutive and would then retry in the order they were
/// pushed. The attempt is mixed in with it so that two jobs colliding on one rung do not collide on
/// the next.
fn jitter(id: i64, attempts: i64) -> u64 {
    let mut z = id
        .unsigned_abs()
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(attempts.unsigned_abs());
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// `rule:concurrency/queue-members`'s `status`, as one statement over both of the queue's
/// tables.
///
/// **Two tables and not one**, because
/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` *moves* a job that has
/// exhausted its attempts into the dead-letter table rather than deleting it, and a caller asking
/// what became of its job is owed `Dead` rather than a refusal. The `union all` is
/// [`INSERT_POSTGRES`]'s shape for [`INSERT_POSTGRES`]'s reason: two statements would be two
/// moments, and one is what makes the answer a fact about a single instant. A job cannot be in both
/// arms at once, because moving it is one transaction of the worker's.
///
/// The `3` in the second arm is `Core\Queue\State::Dead`'s ordinal, written as a literal because no
/// `const` can reach inside a SQL string; `queue_statements_agree_with_the_state_enum` is what holds
/// it to [`STATE`]. That arm also costs nothing under a design where a dead job stays in
/// [`JOBS_TABLE`] with its state written instead of moving — the first arm is tried first and the
/// `limit 1` takes it — so the statement is correct either way and the worker is free to choose.
///
/// **Public for the reason the statements a worker sends are**, and it is the same reason twice
/// over: nothing outside this module *runs* a `status` — [`crate::queue`]'s member is the only
/// caller — but `crates/nvs-stdlib/tests/queue.rs` sends both spellings to a real server, and a
/// statement no server has ever parsed is exactly what that target exists to catch.
///
/// **Six columns, in [`STATUS_COLUMNS`]' order**: the state, the attempts used and allowed, the
/// next run, the time the job died, and the `errors` document `Core\Queue\JobStatus` reads its
/// last entry from. A live job has no `failed_at`, so its arm answers `null` there, and the
/// `errors` of a job that never failed is `null` too.
pub const STATUS_POSTGRES: &str = "select state, attempts, max_attempts, run_at, \
    cast(null as bigint) as failed_at, errors from nvs_jobs \
    where id = $1::bigint and queue = $2::text and token = $3::text \
    union all \
    select 3, attempts, max_attempts, run_at, failed_at, errors from nvs_dead_jobs \
    where id = $1::bigint and queue = $2::text and token = $3::text \
    limit 1";

/// [`STATUS_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged for [`INSERT_MYSQL`]'s
/// reason.
///
/// **Not a [`Split`], and that is the difference between this member and the push, the claim and
/// the move**: nothing here rests on a construct MySQL lacks — a `union all` of two `select`s is
/// the same statement in both dialects — so what changes is the placeholder spelling and the casts
/// PostgreSQL needs to type a text-format parameter at all.
///
/// **Four placeholders where PostgreSQL has two.** `$1` can be named as often as a statement likes
/// and a `?` cannot, so the id and the queue each go out twice: the same two values bound twice,
/// not two more arguments for a caller to get wrong. [`counted_row`] is where that pair is doubled,
/// once, rather than in each of the two members that send it.
pub const STATUS_MYSQL: &str = "select state, attempts, max_attempts, run_at, \
    null as failed_at, errors from nvs_jobs \
    where id = ? and queue = ? and token = ? \
    union all \
    select 3, attempts, max_attempts, run_at, failed_at, errors from nvs_dead_jobs \
    where id = ? and queue = ? and token = ? \
    limit 1";

/// [`STATUS_MYSQL`], which SQLite runs unchanged — a `union all` of two `select`s under one `limit`,
/// in a placeholder spelling both backends share. [`DEAD_LETTER_SQLITE`] owns why an alias and not a
/// copy.
///
/// **Its four placeholders stay four**, because a `?` is bound by the position it occupies here as
/// well: the id and the queue each go out twice, and [`counted_row`] doubles that pair once for every
/// backend that spells a parameter this way. The `limit` binds to the compound rather than to its
/// second arm, which is what makes the member's one answer one row — a dead-lettered job is moved,
/// so the two arms never hold it at the same moment anyway.
pub const STATUS_SQLITE: &str = STATUS_MYSQL;

/// How many columns every `status` statement answers, in this order: `state`, `attempts`,
/// `max_attempts`, `run_at`, `failed_at` and `errors`.
const STATUS_COLUMNS: usize = 6;

/// The same reader in T-SQL, with the bound of the union outside it.
///
/// `select top 1 … union all …` bounds the first arm alone in this dialect, where `limit` after the
/// last arm bounds the whole of it in the other two, so the union is a derived table and the `top`
/// is over that. The arm over the dead-letter table answers the `Dead` ordinal as a literal for
/// [`STATUS_POSTGRES`]'s reason: a row is dead by being in that table, and the union's first arm is
/// what names the column both arms are read as.
pub const STATUS_SQLSERVER: &str = "select top 1 state, attempts, max_attempts, run_at, \
     failed_at, errors from (\
     select state, attempts, max_attempts, run_at, cast(null as bigint) as failed_at, \
     errors from nvs_jobs \
     where id = cast(@p1 as bigint) and queue = @p2 and token = @p3 \
     union all \
     select 3, attempts, max_attempts, run_at, failed_at, errors from nvs_dead_jobs \
     where id = cast(@p1 as bigint) and queue = @p2 and token = @p3\
 ) as found";

/// `rule:concurrency/queue-members`'s `cancel`, as one conditional update.
///
/// **`and state = 0` is the whole of the member's semantics, and it is in the statement rather than
/// in a check before it.** A job is cancellable only while it is pending, so reading its state and
/// then writing it would be two moments with a worker's claim free to land between them — and the
/// answer this hands back would then be about the first moment. Written this way the database
/// decides, one row is affected or none is, and `returning id` is how many.
///
/// **An update and not a delete**, because a program that cancels a job and then asks `status`
/// about it is owed an answer rather than a refusal; [`STATE`]'s `Cancelled` case is the answer.
/// The `4` is that case's ordinal, held to the enum by
/// `queue_statements_agree_with_the_state_enum` for the reason [`STATUS_POSTGRES`]'s `3` is.
///
/// **`dedupe_pending` is cleared here and nowhere else on this path**, because this is the one
/// transition out of `Pending` that no claim precedes: a cancelled job never reaches
/// [`SUCCEEDED_POSTGRES`], so leaving the column set would hold a key against a job nothing will
/// ever run.
const CANCEL_POSTGRES: &str = "update nvs_jobs set state = 4, dedupe_pending = null \
    where id = $1::bigint and queue = $2::text and token = $3::text and state = 0 \
    returning id";

/// [`CANCEL_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
///
/// **No `returning`, and the member's answer is the affected count instead** — not a weaker
/// reading of the same question. `set state = 4 where … and state = 0` changes every row it
/// matches, so the count of rows the server says it changed and the count PostgreSQL returns are
/// one number, and [`Counted::touched`] is where the two spellings are read as one fact. MariaDB
/// answers `returning` for an `insert` and a `delete` and not for an `update`, so this is the text
/// both drivers run rather than a MySQL-only concession.
pub const CANCEL_MYSQL: &str = "update nvs_jobs set state = 4, dedupe_pending = null \
    where id = ? and queue = ? and token = ? and state = 0";

/// [`CANCEL_MYSQL`], which SQLite runs unchanged — one conditional `update` whose `and state = 0`
/// carries the whole of the member's semantics. [`DEAD_LETTER_SQLITE`] owns why an alias and not a
/// copy.
///
/// **The answer is the affected count here as well, and that is what makes the alias whole rather
/// than a text that merely parses.** [`Counted::touched`] reads a changed count and a returned row as
/// one fact, so a member on this backend answers the number this text already produces. A `returning
/// id` of its own would be a third literal saying what [`Counted`] can already read, kept in step
/// with the two beside it for nothing.
///
/// It is one statement, so it needs no transaction of its own: the reading is the `where`, which is
/// [`CANCEL_POSTGRES`]'s reason unchanged rather than a property of this backend.
pub const CANCEL_SQLITE: &str = CANCEL_MYSQL;

/// The same cancel in T-SQL, decided by the statement and read off the affected count — this driver
/// has an `output` clause to answer with and does not use it, because what the member owes is
/// whether one row moved and every dialect but the first already answers that with a count.
pub const CANCEL_SQLSERVER: &str = "update nvs_jobs set state = 4, dedupe_pending = null \
    where id = cast(@p1 as bigint) and queue = @p2 and token = @p3 and state = 0";

/// `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s `delete`, as one statement over both
/// of the queue's tables.
///
/// **`and state <> 1` is the member's whole refusal, and it is in the `where` rather than in a check
/// above it.** A claimed job is not removable at all — a worker holds a lease on that row and there
/// is no protocol for interrupting work in flight — and reading the state and then deleting would be
/// two moments with a claim free to land in between, so the answer would be about the first one.
/// Written this way the database decides, one row comes back or none does, and that is what the
/// member's `bool` means. The `1` is [`STATE`]'s `Claimed` ordinal, a literal for [`PENDING`]'s
/// reason and held to the enum by `queue_statements_agree_with_the_state_enum`.
///
/// **`<>` and not a list of the states that may go**, because the states that may go are every one
/// but that one: a caller naming the receipt removes a job that is pending, succeeded or cancelled
/// alike. A positive list would have to be extended by every case [`STATE`] ever grows, and it would
/// fail silently — a row in a state the list had forgotten answers `false`, which reads as a job
/// something else had already removed.
///
/// **Both tables in one statement, as [`STATUS_POSTGRES`] reads both**, because a `Queue\Id` names a
/// job across the dead-letter move and a member that stopped working the moment a job exhausted its
/// attempts would be a receipt that expires without saying so. Running the two arms together costs
/// nothing: the move takes a row out of one table into the other, so an id is in one of the tables
/// and never in both, and a data-modifying CTE runs whatever the outer `select` reads — which is
/// what makes this one moment rather than an attempt and a second attempt.
///
/// **The dead-letter arm names no state**, and not because a dead job is exempt from the rule above:
/// [`DEAD_TABLE`] has no `state` column at all, since being in that table is what `Dead` *is*. That
/// is the same reading [`STATUS_POSTGRES`] makes when it answers the ordinal there as a literal.
///
/// **Public for the reason the statements a worker sends are**: nothing outside this module runs a
/// `delete`, and `crates/nvs-stdlib/tests/queue.rs` sends both spellings to a real server, where a
/// statement no server has ever parsed is exactly what that target exists to catch.
pub const DELETE_POSTGRES: &str = "with gone as (\
     delete from nvs_jobs \
     where id = $1::bigint and queue = $2::text and token = $3::text and state <> 1 \
     returning id\
 ), buried as (\
     delete from nvs_dead_jobs \
     where id = $1::bigint and queue = $2::text and token = $3::text \
     returning id\
 ) select id from gone union all select id from buried limit 1";

/// [`DELETE_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged for [`INSERT_MYSQL`]'s
/// reason.
///
/// **A multi-table delete and not a [`Split`]**, which is this dialect's answer to the
/// data-modifying CTE it does not have: `delete j, d from …` names both of the queue's tables as
/// targets of one statement, so the two arms are decided in one moment exactly as
/// [`DELETE_POSTGRES`]'s are. A pair of ordinary deletes would be two moments needing a transaction
/// to mean what one statement means by itself, and the second of them could remove a job that the
/// first had just refused as claimed — a worker moves an exhausted job while a caller stands
/// between the two round trips, and the one row this member exists to leave alone is gone.
///
/// **The receipt arrives as a one-row derived table, and that is what makes the two arms
/// independent.** A multi-table delete removes out of whatever its join produced, so driving it from
/// `nvs_jobs` would answer nothing at all for a job already dead-lettered: there would be no left
/// side to hang the dead-letter row on. `r` is a row that exists whatever the tables hold, and the
/// two `left join`s attach whichever one holds the receipt.
///
/// **The state predicate is on the join and not in a `where`**, which is the same refusal put where
/// this shape has room for it. A trailing `where j.state <> 1` is read after the join and drops the
/// driving row for a claimed job, taking the dead-letter arm down with it; on the `on` clause it
/// fails to attach `j` alone and `d` is still judged on its own terms.
///
/// **Two placeholders where [`STATUS_MYSQL`] needs four**, and `r` is why. A `?` is a position that
/// cannot be named twice, so every other framed statement here binds a value once per mention;
/// naming the pair once in the derived table and reading `r.jid` afterwards is what a `$1` does on
/// the other dialect.
pub const DELETE_MYSQL: &str = "delete j, d \
    from (select ? as jid, ? as qname, ? as tok) r \
    left join nvs_jobs j on j.id = r.jid and j.queue = r.qname and j.token = r.tok \
        and j.state <> 1 \
    left join nvs_dead_jobs d on d.id = r.jid and d.queue = r.qname and d.token = r.tok";

/// [`DELETE_POSTGRES`] on SQLite, which is the one member here with no single-statement shape: two
/// deletes, one per table, inside stage 2's transaction.
///
/// **Neither other dialect's construct exists on this backend.** [`DELETE_POSTGRES`] is a
/// data-modifying CTE, which SQLite has no spelling for at all, and [`DELETE_MYSQL`] is a
/// multi-table `delete j, d`, which it has no spelling for either. What is left is one `delete` per
/// table, and a pair is a [`Split`] — the type exists for exactly this, and its doc owns why the
/// transaction is what the two texts *mean* rather than a caller's convenience.
///
/// **This is the one [`Split`] whose second statement is not keyed on the first's row.** A claim, a
/// push and a dead-letter move each read something the next statement then acts on; here both texts
/// are the member's own arms, so [`Split::then`] runs whatever [`Split::first`] answered and the
/// member's `bool` is either arm having removed a row. At most one of them can: a dead-lettered
/// job is *moved*, so an id is in one of the two tables and never in both, which is the same fact
/// [`DELETE_POSTGRES`]'s `union all` rests on.
///
/// **The transaction is load-bearing even so, and the dead-letter move is what makes it so.** The
/// first arm refuses a claimed job; the dead-letter table has no state to refuse anything by. Run
/// as two moments, a worker that exhausts that job's attempts between them moves the row it just
/// refused into the second arm's reach, and the one row this member exists to leave alone is
/// removed by the call that had already declined to remove it. That is [`DELETE_MYSQL`]'s argument
/// for a multi-table delete, reaching the same property with the mechanism this backend does have.
///
/// **The answer is the two affected counts and not a `returning`**, for [`CANCEL_SQLITE`]'s reason:
/// [`Counted::touched`] reads a count as the same fact a returned row states, and a text that
/// answered a row would be a spelling the other two dialects' texts do not need.
///
/// `state <> 1` is [`STATE`]'s `Claimed` ordinal, a literal for [`PENDING`]'s reason and held to the
/// enum by `queue_statements_agree_with_the_state_enum`; the dead-letter arm names no state for
/// [`PURGE_DEAD_POSTGRES`]'s reason. Each arm binds its own receipt, so the pair takes the id and
/// the queue twice — two statements, two positions each, which is what a dialect binding by position
/// costs a member that reads both tables.
pub const DELETE_SQLITE: Split = Split {
    first: "delete from nvs_jobs where id = ? and queue = ? and token = ? and state <> 1",
    then: "delete from nvs_dead_jobs where id = ? and queue = ? and token = ?",
};

/// The same receipt-shaped delete in T-SQL, as the pair [`DELETE_SQLITE`] is: a CTE cannot delete
/// here, and the multi-table `delete j, d` [`DELETE_MYSQL`] spells is MySQL's alone, so what is
/// left is one statement per table inside one transaction. Both halves bind the same two values,
/// and the arm over the dead-letter table names no ordinal at all for [`DELETE_SQLITE`]'s reason.
pub const DELETE_SQLSERVER: Split = Split {
    first: "delete from nvs_jobs where id = cast(@p1 as bigint) and queue = @p2 \
            and token = @p3 and state <> 1",
    then: "delete from nvs_dead_jobs where id = cast(@p1 as bigint) and queue = @p2 \
           and token = @p3",
};

/// `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s `purge` over [`JOBS_TABLE`]: the
/// state set the call selected, narrowed by an optional tag and an optional age, and never more rows
/// than the call's `limit`.
///
/// **The bound is the rule and this spelling is not.**
/// `rule:concurrency/queue-deletion-is-explicit-and-bounded` is why there is a `limit` at all —
/// the first `purge` a deployment runs is against the table that has been growing since it was
/// deployed, and an unbounded `delete` there holds a lock on the connection the application enqueues
/// through for as long as it takes. PostgreSQL has no `delete … limit`, so the bound is carried by a
/// subquery that selects the ids and the outer statement removes those; [`PURGE_MYSQL`] writes the
/// same bound as the `limit` its own dialect takes on a single-table delete. Which shape a dialect
/// takes is a session's choice; dropping the bound is the one answer that is not available.
///
/// **`order by id` and not `order by created_at`**, though the age is what the caller thinks in.
/// `id` is [`schema`]'s identity column, so rows are numbered in the order they were enqueued and
/// that is `created_at`'s order without a sort — over the one table in the runtime that grows
/// without bound, a sort is the whole cost of the call. Ordering at all is what makes the
/// caller's `while (purge(…) > 0) {}` loop drain from the oldest end rather than from wherever the
/// scan happened to start.
///
/// **The default set is two literals here rather than a set the member binds.** A `purge` naming no
/// state removes what has finished — `Succeeded` and `Cancelled` — and writing that as `state in (2,
/// 4)` makes it a property of the statement rather than of the argument handling in front of it.
/// `Dead` and `Pending` are opt-in for the reasons the rule gives, and a call naming either binds
/// `$2` instead; [`PURGE_DEAD_POSTGRES`] is where `Dead` goes, since that selection is a different
/// table. The ordinals are literals for [`PENDING`]'s reason and are held to [`STATE`] by
/// `queue_statements_agree_with_the_state_enum`.
///
/// **`state <> 1` is carried here as well as in front of it.** `purge` refuses `State::Claimed` at
/// the call, which is where a caller finds out; the text refusing it too is what keeps *a claimed
/// job is not removable* a property of the system rather than of one layer of it, and it is the same
/// reading [`DELETE_POSTGRES`] makes. A `limit` spent on rows the statement then declines would be
/// the alternative, and it is worse in the only case that matters.
///
/// **`before` reads `created_at`, which is the job's age.** It is the one instant every row in
/// either of the queue's tables carries and nothing afterwards rewrites: `run_at` moves with the
/// retry ladder, so a sweep keyed on it would remove a row for a reason the caller never named, and
/// `failed_at` is on [`DEAD_TABLE`] alone, so `before` would ask a different question depending on
/// which of the two statements ran.
///
/// **`limit` is the one option with no null arm.** Its default is a number rather than an absence
/// (`rule:concurrency/queue-deletion-is-explicit-and-bounded`), so the member always binds one and
/// there is nothing here to branch on; the other two are absent far more often than they are named,
/// and `$n is null or …` is how a single text serves both without a second spelling for the
/// statement cache to hold.
///
/// **Public for the reason the statements a worker sends are**: nothing outside this module runs a
/// `purge`, and `crates/nvs-stdlib/tests/queue.rs` sends both spellings to a real server, where a
/// statement no server has ever parsed is exactly what that target exists to catch.
pub const PURGE_POSTGRES: &str = "delete from nvs_jobs where id in (\
     select id from nvs_jobs \
     where queue = $1::text and state <> 1 \
     and (($2::smallint is null and state in (2, 4)) or state = $2::smallint) \
     and ($3::text is null or tag = $3::text) \
     and ($4::bigint is null or created_at < $4::bigint) \
     order by id limit $5::bigint\
 )";

/// [`PURGE_POSTGRES`]'s `state: Dead` selection, which is a different table and therefore a
/// different statement.
///
/// **It names no state**, and not because a dead job is exempt from the selection: [`DEAD_TABLE`]
/// has no `state` column at all, since being in that table is what `Dead` *is*. That is the same
/// reading [`DELETE_POSTGRES`]'s dead-letter arm and [`STATUS_POSTGRES`]'s literal `3` make.
///
/// **The tag and the age are asked of this table in the same words**, because the dead-letter
/// move carries both columns: a group tagged at enqueue is still that group after the job exhausted
/// its attempts, which is what makes a purge of a batch's dead rows expressible at all.
pub const PURGE_DEAD_POSTGRES: &str = "delete from nvs_dead_jobs where id in (\
     select id from nvs_dead_jobs \
     where queue = $1::text \
     and ($2::text is null or tag = $2::text) \
     and ($3::bigint is null or created_at < $3::bigint) \
     order by id limit $4::bigint\
 )";

/// [`PURGE_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged for [`INSERT_MYSQL`]'s
/// reason.
///
/// **The bound needs no subquery here**, because a single-table `delete` in this dialect takes
/// `order by … limit` itself. That is the same bound and not a weaker one, and it is why neither of
/// these is a [`Split`]: one statement removes what it selected, so a caller's loop counts rows the
/// server actually removed rather than rows something else had listed a round trip earlier.
///
/// **Eight placeholders where [`PURGE_POSTGRES`] binds five**, for [`STATUS_MYSQL`]'s reason: a `$n`
/// may be named as often as a statement likes and a `?` is a position that cannot, so the two
/// null-checked options cost two slots each. The order is the order they are read in — queue, the
/// state twice, the tag twice, the age twice, then the bound.
pub const PURGE_MYSQL: &str = "delete from nvs_jobs \
    where queue = ? and state <> 1 \
    and ((? is null and state in (2, 4)) or state = ?) \
    and (? is null or tag = ?) \
    and (? is null or created_at < ?) \
    order by id limit ?";

/// [`PURGE_DEAD_POSTGRES`] in MySQL's dialect, carrying [`PURGE_MYSQL`]'s bound and that constant's
/// placeholder arithmetic — six slots for the four [`PURGE_DEAD_POSTGRES`] binds.
pub const PURGE_DEAD_MYSQL: &str = "delete from nvs_dead_jobs \
    where queue = ? \
    and (? is null or tag = ?) \
    and (? is null or created_at < ?) \
    order by id limit ?";

/// [`PURGE_POSTGRES`]'s shape with [`PURGE_MYSQL`]'s placeholders, which is what SQLite runs: the
/// bound carried by a subquery, and the binds in the order a dialect naming positions reads them.
///
/// **The bound is the rule and this spelling is not, and here the spelling is forced.** `delete …
/// order by … limit` — the shape [`PURGE_MYSQL`] takes — parses on SQLite only when the library was
/// compiled with `SQLITE_ENABLE_UPDATE_DELETE_LIMIT`, which `libsqlite3-sys`'s bundled build does
/// not set. A statement that parses only under a non-default build of a dependency is a statement
/// that stops parsing the day the dependency moves, so the bound is carried the way
/// [`PURGE_POSTGRES`] carries it, in a subquery that selects the ids the outer statement removes.
/// Dropping the bound is the one answer that is not available:
/// `rule:concurrency/queue-deletion-is-explicit-and-bounded` is why there is a `limit` at all.
///
/// **Eight placeholders in [`PURGE_MYSQL`]'s order**, so the value array a caller builds for that
/// dialect is the one this text takes as well — the two null-checked options cost two slots each for
/// [`STATUS_MYSQL`]'s reason, and the order is queue, the state twice, the tag twice, the age twice,
/// then the bound.
///
/// `order by id` carries over with the subquery for [`PURGE_POSTGRES`]'s reason — it is
/// `created_at`'s order without a sort, over the one table in the runtime that grows without
/// bound — and the default set is that constant's two literals, held to [`STATE`] by
/// `queue_statements_agree_with_the_state_enum`.
pub const PURGE_SQLITE: &str = "delete from nvs_jobs where id in (\
     select id from nvs_jobs \
     where queue = ? and state <> 1 \
     and ((? is null and state in (2, 4)) or state = ?) \
     and (? is null or tag = ?) \
     and (? is null or created_at < ?) \
     order by id limit ?\
 )";

/// The same bounded purge in T-SQL: [`PURGE_POSTGRES`]'s subquery with `top` where that one writes
/// `limit`, which is the only difference the shape has. `top` takes an expression in parentheses,
/// so the bound is still the caller's and still bound rather than pasted.
///
/// The optional filters are one marker each rather than the pair [`PURGE_MYSQL`] needs, because a
/// marker here carries its own number: `@p2 is null` and `state = cast(@p2 as smallint)` are the
/// same value read twice, which is what makes this dialect's bound array
/// `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s five values rather than nine.
pub const PURGE_SQLSERVER: &str = "delete from nvs_jobs where id in (\
     select top (cast(@p5 as bigint)) id from nvs_jobs \
     where queue = @p1 and state <> 1 \
     and ((@p2 is null and state in (2, 4)) or state = cast(@p2 as smallint)) \
     and (@p3 is null or tag = @p3) \
     and (@p4 is null or created_at < cast(@p4 as bigint)) \
     order by id\
 )";

/// [`PURGE_SQLITE`]'s `state: Dead` selection, which is a different table and therefore a different
/// statement, carrying that constant's bound and [`PURGE_DEAD_MYSQL`]'s six slots for the four
/// values [`PURGE_DEAD_POSTGRES`] binds.
///
/// It names no state for [`PURGE_DEAD_POSTGRES`]'s reason, and asks the tag and the age of this
/// table in the same words for that constant's.
pub const PURGE_DEAD_SQLITE: &str = "delete from nvs_dead_jobs where id in (\
     select id from nvs_dead_jobs \
     where queue = ? \
     and (? is null or tag = ?) \
     and (? is null or created_at < ?) \
     order by id limit ?\
 )";

/// The purge's other table in T-SQL, and what it does not carry is the point: there is no state to
/// filter on, because being in this table is what `Dead` is.
pub const PURGE_DEAD_SQLSERVER: &str = "delete from nvs_dead_jobs where id in (\
     select top (cast(@p4 as bigint)) id from nvs_dead_jobs \
     where queue = @p1 \
     and (@p2 is null or tag = @p2) \
     and (@p3 is null or created_at < cast(@p3 as bigint)) \
     order by id\
 )";

/// `Core\Queue::jobs` over [`JOBS_TABLE`]: at most `$3` of one queue's jobs in one state, newest
/// first.
///
/// **[`STATUS_POSTGRES`]'s six columns in its order, then the row's `id` and `token`**, so one
/// reader builds a `Core\Queue\JobStatus` out of either member's row, and the two trailing columns
/// are the receipt [`ID`] carries. The queue is the call's own and needs no column.
///
/// **`order by id desc`**, because `id` is [`schema`]'s identity column and so the enqueue order:
/// newest first without a sort key of its own. `nvs_jobs_purge` is `(queue, id)`, which is the
/// index that walks it.
///
/// **The bound is the member's, never absent.** The call refuses a `$limit` outside
/// `1..=`[`JOBS_LIMIT_MAX`] before this runs, so one call holds at most that many rows.
///
/// **Public for the reason the statements a worker sends are**: `crates/nvs-stdlib/tests` sends
/// the texts to real servers.
pub const JOBS_POSTGRES: &str = "select state, attempts, max_attempts, run_at, \
    cast(null as bigint) as failed_at, errors, id, token from nvs_jobs \
    where queue = $1::text and state = $2::smallint \
    order by id desc limit $3::bigint";

/// [`JOBS_POSTGRES`]'s `State::Dead` selection, which is [`DEAD_TABLE`] and therefore a different
/// statement. It answers the `Dead` ordinal as a literal for [`STATUS_POSTGRES`]'s reason: a row is
/// dead by being in that table, which has no `state` column.
pub const JOBS_DEAD_POSTGRES: &str = "select 3, attempts, max_attempts, run_at, failed_at, \
    errors, id, token from nvs_dead_jobs \
    where queue = $1::text \
    order by id desc limit $2::bigint";

/// [`JOBS_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged for [`INSERT_MYSQL`]'s
/// reason. Each value is read once, so the three placeholders bind the same three values in the
/// same order.
pub const JOBS_MYSQL: &str = "select state, attempts, max_attempts, run_at, \
    null as failed_at, errors, id, token from nvs_jobs \
    where queue = ? and state = ? \
    order by id desc limit ?";

/// [`JOBS_DEAD_POSTGRES`] in MySQL's dialect.
pub const JOBS_DEAD_MYSQL: &str = "select 3, attempts, max_attempts, run_at, failed_at, \
    errors, id, token from nvs_dead_jobs \
    where queue = ? \
    order by id desc limit ?";

/// [`JOBS_MYSQL`], which SQLite runs unchanged. [`DEAD_LETTER_SQLITE`] owns why an alias and not
/// a copy.
pub const JOBS_SQLITE: &str = JOBS_MYSQL;

/// [`JOBS_DEAD_MYSQL`], which SQLite runs unchanged.
pub const JOBS_DEAD_SQLITE: &str = JOBS_DEAD_MYSQL;

/// [`JOBS_POSTGRES`] in T-SQL, with `top` where the other dialects write `limit`, as
/// [`PURGE_SQLSERVER`] does.
pub const JOBS_SQLSERVER: &str = "select top (cast(@p3 as bigint)) state, attempts, \
    max_attempts, run_at, cast(null as bigint) as failed_at, errors, id, token from nvs_jobs \
    where queue = @p1 and state = cast(@p2 as smallint) \
    order by id desc";

/// [`JOBS_DEAD_POSTGRES`] in T-SQL.
pub const JOBS_DEAD_SQLSERVER: &str = "select top (cast(@p2 as bigint)) 3 as state, attempts, \
    max_attempts, run_at, failed_at, errors, id, token from nvs_dead_jobs \
    where queue = @p1 \
    order by id desc";

/// How many columns every `jobs` statement answers: [`STATUS_COLUMNS`], then `id` and `token`.
const JOBS_COLUMNS: usize = STATUS_COLUMNS + 2;

/// The column of every `jobs` statement that holds the row's `id`.
const JOBS_ID_AT: usize = STATUS_COLUMNS;

/// The column of every `jobs` statement that holds the row's `token`.
const JOBS_TOKEN_AT: usize = STATUS_COLUMNS + 1;

/// `Core\Queue::retry`'s move: one dead job out of [`DEAD_TABLE`] and back into [`JOBS_TABLE`] as
/// pending, in one statement. It is [`DEAD_LETTER_POSTGRES`] in the other direction.
///
/// **Matched by the receipt, as [`DELETE_POSTGRES`]'s dead-letter arm is**: the id, the queue and
/// the token, so a changed or guessed receipt moves nothing.
///
/// **What the row keeps and what starts again.** The job keeps its `id`, so every receipt for it
/// still works, and its queue, script, payload, tag, token, `max_attempts`, backoff, `created_at`,
/// `grants`, `limits` and its `errors` array. `attempts` is `0`, `run_at` is `$4` (the call's now)
/// and `claimed_at` is `null`, so the next claim takes it as a new job. The `errors` array stays,
/// so `lastError` still shows why it died until a new attempt fails.
///
/// **The dedupe key comes back only when no pending job holds it.** `dedupe_pending` is what
/// [`DEDUPE_KEY`] covers, and another push may have taken the key while this job was dead. Writing
/// it then would make the insert fail on the unique key and the job would stay dead, so the row
/// comes back with `dedupe_pending = null` and is pending without a key. `dedupe_key` itself is
/// kept, so nothing forgets which key the job was pushed with. A push of the same key that races
/// this statement can still win the unique key first; the statement then fails as a whole and
/// moves nothing, which the call reports as an `IOError`.
///
/// **One statement, for [`DEAD_LETTER_POSTGRES`]'s reason**: the `delete … returning` feeds the
/// `insert`, so there is no instant where the job is in both tables or in neither. `returning id`
/// is what makes the move observable, and [`Counted::touched`] reads it.
pub const REQUEUE_POSTGRES: &str = "with moved as (\
     delete from nvs_dead_jobs \
     where id = $1::bigint and queue = $2::text and token = $3::text \
     returning id, queue, script, args, max_attempts, backoff_ms, tag, dedupe_key, created_at, \
     errors, token, grants, limits\
 ) insert into nvs_jobs \
 (id, queue, script, args, state, attempts, max_attempts, backoff_ms, run_at, tag, dedupe_key, \
 dedupe_pending, created_at, errors, grants, limits, token) \
 select id, queue, script, args, 0, 0, max_attempts, backoff_ms, $4::bigint, tag, dedupe_key, \
 case when exists (select 1 from nvs_jobs held where held.dedupe_pending = moved.dedupe_key) \
 then null else moved.dedupe_key end, \
 created_at, errors, grants, limits, token from moved \
 returning id";

/// [`REQUEUE_POSTGRES`] in MySQL's dialect, as the pair [`DEAD_LETTER_MYSQL`] is in the other
/// direction: the copy first, while the row still exists, then the delete, inside one transaction.
///
/// **Both halves are matched by the receipt**, so the copy and the delete name the same row or
/// none. The insert reads [`DEAD_TABLE`] and writes [`JOBS_TABLE`], and the dedupe test reads
/// [`JOBS_TABLE`] as a subquery, which an `insert … select` may do.
///
/// The first half binds the call's now ahead of the receipt, because `run_at`'s `?` comes before
/// the `where`: `[now, id, queue, token]`, then `[id, queue, token]`.
pub const REQUEUE_MYSQL: Split = Split {
    first: "insert into nvs_jobs \
            (id, queue, script, args, state, attempts, max_attempts, backoff_ms, run_at, tag, \
            dedupe_key, dedupe_pending, created_at, errors, grants, limits, token) \
            select d.id, d.queue, d.script, d.args, 0, 0, d.max_attempts, d.backoff_ms, ?, d.tag, \
            d.dedupe_key, \
            case when exists (select 1 from nvs_jobs held \
            where held.dedupe_pending = d.dedupe_key) then null else d.dedupe_key end, \
            d.created_at, d.errors, d.grants, d.limits, d.token from nvs_dead_jobs d \
            where d.id = ? and d.queue = ? and d.token = ?",
    then: "delete from nvs_dead_jobs where id = ? and queue = ? and token = ?",
};

/// [`REQUEUE_MYSQL`]'s pair, which SQLite runs unchanged. [`DEAD_LETTER_SQLITE`] owns why an alias
/// and not a copy, and the immediate transaction every [`Split`] on this backend runs inside is
/// what makes the two one moment ([`CLAIM_SQLITE`]).
pub const REQUEUE_SQLITE: Split = REQUEUE_MYSQL;

/// [`REQUEUE_POSTGRES`] in T-SQL, as a pair for [`DEAD_LETTER_SQLSERVER`]'s reason.
///
/// **`identity_insert` is on for the insert alone.** `id` is an `identity` column on this backend,
/// and the job keeps its id, so the insert writes one explicitly. The setting is per session and
/// one table at a time, so the same text turns it off again. It needs the `alter` permission on
/// [`JOBS_TABLE`], which the user that ran `nvs queue migrate` has as the table's owner.
///
/// Both halves bind one array, `[id, queue, token, now]`: a marker carries its own number, so the
/// delete reads the first three and the insert all four.
pub const REQUEUE_SQLSERVER: Split = Split {
    first: "set identity_insert nvs_jobs on; \
            insert into nvs_jobs \
            (id, queue, script, args, state, attempts, max_attempts, backoff_ms, run_at, tag, \
            dedupe_key, dedupe_pending, created_at, errors, grants, limits, token) \
            select d.id, d.queue, d.script, d.args, 0, 0, d.max_attempts, d.backoff_ms, \
            cast(@p4 as bigint), d.tag, d.dedupe_key, \
            case when exists (select 1 from nvs_jobs held \
            where held.dedupe_pending = d.dedupe_key) then null else d.dedupe_key end, \
            d.created_at, d.errors, d.grants, d.limits, d.token from nvs_dead_jobs d \
            where d.id = cast(@p1 as bigint) and d.queue = @p2 and d.token = @p3; \
            set identity_insert nvs_jobs off",
    then: "delete from nvs_dead_jobs where id = cast(@p1 as bigint) and queue = @p2 \
           and token = @p3",
};

/// `nvs queue retry`'s first statement: the token of one dead job, found by its id and queue.
///
/// **The operator's retry has no receipt, so it reads one.** The command runs as the person who
/// runs the server, on the connection `nvs queue migrate` opens, so the id and the queue are
/// enough to name the job. The token it reads is then sent with [`REQUEUE_POSTGRES`], so there is
/// one move and not a second one without a token. A row moved or deleted between the two
/// statements makes the move match nothing, and the command reports that no dead job has the id.
pub const DEAD_TOKEN_POSTGRES: &str =
    "select token from nvs_dead_jobs where id = $1::bigint and queue = $2::text";

/// [`DEAD_TOKEN_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
pub const DEAD_TOKEN_MYSQL: &str = "select token from nvs_dead_jobs where id = ? and queue = ?";

/// [`DEAD_TOKEN_MYSQL`], which SQLite runs unchanged.
pub const DEAD_TOKEN_SQLITE: &str = DEAD_TOKEN_MYSQL;

/// [`DEAD_TOKEN_POSTGRES`] in T-SQL.
pub const DEAD_TOKEN_SQLSERVER: &str =
    "select token from nvs_dead_jobs where id = cast(@p1 as bigint) and queue = @p2";

/// `rule:concurrency/queue-members` and `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s `stats`, as one aggregate over one queue.
///
/// **Named for what it reads rather than for the member**, because [`STATS`] is the class that
/// member answers with and two constants cannot both be `STATS`.
///
/// **One row and not five**, which is the whole reason `stats` answers a record instead of
/// answering a number five times: an aggregate with no `group by` is exactly one row however empty
/// the table is, so the counters describe one instant rather than five of them with a worker's
/// claim free to land in between. That is [`STATUS_POSTGRES`]'s one-instant reading applied to a
/// whole queue.
///
/// **The `0` and the `1` are [`STATE`]'s `Pending` and `Claimed` ordinals**, literals for
/// [`PENDING`]'s reason — no `const` reaches inside a SQL string — and held to the enum by
/// `queue_statements_agree_with_the_state_enum`. The two counters that read [`DEAD_TABLE`] are
/// scalar subqueries rather than arms of the aggregate because they read the rows of the *other*
/// table: an exhausted job is moved there carrying the attempts it used, so the depth and those
/// attempts are counted where the row now is while the aggregate's own `attempts` sums
/// [`JOBS_TABLE`] alone. Every attempt the queue has ever made is therefore in exactly one of the
/// two sums, and a caller wanting the total adds them rather than reading one that spans both.
///
/// **The sixth column counts the jobs `push` wrote outside the caller's transaction**
/// (`rule:concurrency/foreign-connection-enqueue-is-counted`). `count` over the column skips its
/// `null`s, so the same `count(non_transactional)` is the counter in every dialect, and it counts
/// [`JOBS_TABLE`] alone: the dead-letter move does not carry the column.
///
/// Every column is cast to `bigint` so all six decode the same way whatever widths `nvs queue
/// migrate` gives their columns, and `filter` is PostgreSQL's spelling of the filtered count the
/// dialects without it write as a `case` inside a `count`.
const COUNTS_POSTGRES: &str = "select \
    (count(*) filter (where state = 0))::bigint, \
    (count(*) filter (where state = 1))::bigint, \
    (coalesce(sum(attempts), 0))::bigint, \
    (select count(*) from nvs_dead_jobs where queue = $1::text)::bigint, \
    (select coalesce(sum(attempts), 0) from nvs_dead_jobs where queue = $1::text)::bigint, \
    (count(non_transactional))::bigint \
    from nvs_jobs where queue = $1::text";

/// [`COUNTS_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
///
/// **`count(case when … then 1 end)` is the aggregate filter PostgreSQL spells `filter (where …)`**,
/// and it counts rather than sums for the empty queue: `count` ignores the `null` the `case` falls
/// through to and answers `0` over no rows at all, where a `sum` of ones would answer `null` and
/// the counter means zero. That is the same reading [`COUNTS_POSTGRES`]'s `coalesce` makes of each
/// of its two sums.
///
/// **The sums are cast and the counts are not**, which is `rule:core-classes/db-column-types`
/// rather than an inconsistency: MySQL answers `sum` over an integer column as a `decimal`, so the
/// cast is what keeps all five columns one type for one reader, while `count` is already a
/// `bigint`.
///
/// **The queue is bound three times**, where [`COUNTS_POSTGRES`] names `$1` three times and binds
/// it once: the two dead-letter subqueries and the aggregate's own `where` are three `?` positions
/// asking about one queue.
pub const COUNTS_MYSQL: &str = "select \
    count(case when state = 0 then 1 end), \
    count(case when state = 1 then 1 end), \
    cast(coalesce(sum(attempts), 0) as signed), \
    (select count(*) from nvs_dead_jobs where queue = ?), \
    (select cast(coalesce(sum(attempts), 0) as signed) from nvs_dead_jobs where queue = ?), \
    count(non_transactional) \
    from nvs_jobs where queue = ?";

/// [`COUNTS_MYSQL`], which SQLite runs unchanged — the same five counters, the same two ordinals,
/// and the same two scalar subqueries over the dead-letter table. [`DEAD_LETTER_SQLITE`] owns why an
/// alias and not a copy.
///
/// **`count(case when … then 1 end)` is the portable spelling and that is why the alias is MySQL's
/// rather than PostgreSQL's** — what rules [`COUNTS_POSTGRES`]'s text out here is its `::bigint`
/// casts and its `$1`, neither of which is about the aggregate filter. The empty queue answers `0`
/// for the same reason it does on MySQL: `count` ignores the `null` the `case` falls through to and
/// answers over no rows at all.
///
/// **The cast over each sum is inert on this backend rather than absent from it.** MySQL needs it
/// because `sum` over an integer column comes back a `decimal`; SQLite answers that `sum` as an
/// integer already, and it reads a type name it does not have by its own affinity rules — `signed`
/// carries none of the spellings that name a text, blob or real affinity, so the cast is numeric,
/// and a numeric cast of an integer is that integer. An inert cast is not a dialect difference,
/// which is what keeps this one text rather than two.
pub const COUNTS_SQLITE: &str = COUNTS_MYSQL;

/// The same five counters in T-SQL, each widened to the type the other four answer in.
///
/// **`count` is `int` on this backend alone**, and `sum` over an `int` column is an `int` that
/// overflows at a depth a busy queue reaches, so the widening is a correctness fix rather than a
/// tidiness one: `attempts` is cast before it is summed on either table, and the counters after it
/// so that all five values arrive as one type whichever backend answered.
/// `rule:core-classes/db-one-api`'s one API is what that buys — a program reading `stats` reads the
/// same value everywhere.
pub const COUNTS_SQLSERVER: &str = "select \
    cast(count(case when state = 0 then 1 end) as bigint), \
    cast(count(case when state = 1 then 1 end) as bigint), \
    coalesce(sum(cast(attempts as bigint)), 0), \
    (select cast(count(*) as bigint) from nvs_dead_jobs where queue = @p1), \
    (select coalesce(sum(cast(attempts as bigint)), 0) from nvs_dead_jobs where queue = @p1), \
    cast(count(non_transactional) as bigint) \
    from nvs_jobs where queue = @p1";

/// The counts a running server's debug snapshot of its queues lists, one row per queue
/// (`rule:testing/the-schedule-and-the-queues-are-snapshots`): the queue's name, its pending jobs,
/// the pending jobs due at `$1`, the pending jobs that failed at least once, and its dead-letter
/// jobs.
///
/// **Two grouped reads in one `union all`**, so the whole roster of queues is one statement and
/// one instant. A queue with jobs in both tables answers two rows, and the reader adds them. The
/// `0` is `Core\Queue\State`'s `Pending` ordinal, a literal for [`PENDING`]'s reason.
///
/// **What it spends:** one read of both tables, at most once a minute per connection, and only
/// where the server keeps debug records. The worker sends it, and nothing a program calls does.
pub const SNAPSHOT_POSTGRES: &str = "select queue, \
    (count(*) filter (where state = 0))::bigint, \
    (count(*) filter (where state = 0 and run_at <= $1::bigint))::bigint, \
    (count(*) filter (where state = 0 and attempts > 0))::bigint, \
    0::bigint \
    from nvs_jobs group by queue \
    union all select queue, 0::bigint, 0::bigint, 0::bigint, count(*)::bigint \
    from nvs_dead_jobs group by queue";

/// [`SNAPSHOT_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
pub const SNAPSHOT_MYSQL: &str = "select queue, \
    count(case when state = 0 then 1 end), \
    count(case when state = 0 and run_at <= ? then 1 end), \
    count(case when state = 0 and attempts > 0 then 1 end), \
    0 \
    from nvs_jobs group by queue \
    union all select queue, 0, 0, 0, count(*) \
    from nvs_dead_jobs group by queue";

/// [`SNAPSHOT_MYSQL`], which SQLite runs unchanged.
pub const SNAPSHOT_SQLITE: &str = SNAPSHOT_MYSQL;

/// [`SNAPSHOT_POSTGRES`] in T-SQL, each count widened to `bigint` for [`COUNTS_SQLSERVER`]'s
/// reason, and the bound instant cast for [`QUEUES_SQLSERVER`]'s.
pub const SNAPSHOT_SQLSERVER: &str = "select queue, \
    cast(count(case when state = 0 then 1 end) as bigint), \
    cast(count(case when state = 0 and run_at <= cast(@p1 as bigint) then 1 end) as bigint), \
    cast(count(case when state = 0 and attempts > 0 then 1 end) as bigint), \
    cast(0 as bigint) \
    from nvs_jobs group by queue \
    union all select queue, cast(0 as bigint), cast(0 as bigint), cast(0 as bigint), \
    cast(count(*) as bigint) \
    from nvs_dead_jobs group by queue";

/// The newest 20 dead-letter jobs of the queue `$1`, newest first: the id, the script, when it
/// failed, its attempts and its errors, for the same debug snapshot as [`SNAPSHOT_POSTGRES`].
///
/// The worker sends it only for a queue that has dead-letter jobs, and only when a count in the
/// snapshot changed. The `20` is `nvs_runtime::spool::QUEUE_DEAD_MAX`, a literal for
/// [`PENDING`]'s reason. Spends: one sort of the queue's dead-letter rows per send.
pub const SNAPSHOT_DEAD_POSTGRES: &str = "select id, script, failed_at, attempts, errors \
    from nvs_dead_jobs where queue = $1::text order by failed_at desc, id desc limit 20";

/// [`SNAPSHOT_DEAD_POSTGRES`] in MySQL's dialect, which MariaDB runs unchanged.
pub const SNAPSHOT_DEAD_MYSQL: &str = "select id, script, failed_at, attempts, errors \
    from nvs_dead_jobs where queue = ? order by failed_at desc, id desc limit 20";

/// [`SNAPSHOT_DEAD_MYSQL`], which SQLite runs unchanged.
pub const SNAPSHOT_DEAD_SQLITE: &str = SNAPSHOT_DEAD_MYSQL;

/// [`SNAPSHOT_DEAD_POSTGRES`] in T-SQL, which bounds with `top`.
pub const SNAPSHOT_DEAD_SQLSERVER: &str = "select top 20 id, script, failed_at, \
    cast(attempts as bigint), errors \
    from nvs_dead_jobs where queue = @p1 order by failed_at desc, id desc";

/// The newest error in a dead-letter row's `errors` column, as [`dead_errors`] wrote it:
/// `Class: message`. A column that is not that shape is returned as it is.
#[must_use]
pub fn last_error(errors: &str) -> String {
    let newest = last_entry(errors)
        .and_then(|entry| serde_json::from_str::<serde_json::Value>(entry.get()).ok());
    let Some(serde_json::Value::Object(entry)) = newest else {
        return errors.to_owned();
    };
    let text = |key: &str| {
        entry
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    match (text("class"), text("message")) {
        (class, message) if class.is_empty() => message,
        (class, message) if message.is_empty() => class,
        (class, message) => format!("{class}: {message}"),
    }
}

/// Every statement the queue sends on one driver, as `(member, sql)`, each [`Split`] flattened to
/// its two halves.
///
/// **One roster rather than a list per case that wants one**, which is the same argument the
/// statements themselves make: a member added to the queue is covered by every property asserted
/// over this list on the day it lands, rather than on the day somebody remembers to extend a
/// literal. The match is exhaustive for [`runs`]'s reason — a sixth driver is a build failure here
/// instead of a roster that silently answers for four of five.
///
/// `pub` for the reason [`CLAIM_POSTGRES`] is: `crates/nvs-stdlib/tests/queue.rs` asks this crate
/// what it sends, and a test target is another crate. What it answers is the text alone, so a
/// reader cannot mistake it for a way to send one.
#[must_use]
pub fn texts(driver: nvs_db::Driver) -> Vec<(&'static str, &'static str)> {
    fn flattened(
        pairs: &[(&'static str, Split)],
        singles: &[(&'static str, &'static str)],
    ) -> Vec<(&'static str, &'static str)> {
        let mut texts: Vec<(&'static str, &'static str)> = Vec::new();
        for (member, split) in pairs {
            texts.push((*member, split.first));
            texts.push((*member, split.then));
        }
        texts.extend_from_slice(singles);
        texts
    }
    match driver {
        nvs_db::Driver::Postgres => flattened(
            &[],
            &[
                ("push", INSERT_POSTGRES),
                ("push", PENDING_POSTGRES),
                ("claim", CLAIM_POSTGRES),
                ("move", DEAD_LETTER_POSTGRES),
                ("delete", DELETE_POSTGRES),
                ("status", STATUS_POSTGRES),
                ("cancel", CANCEL_POSTGRES),
                ("stats", COUNTS_POSTGRES),
                ("snapshot", SNAPSHOT_POSTGRES),
                ("snapshot dead", SNAPSHOT_DEAD_POSTGRES),
                ("roster", QUEUES_POSTGRES),
                ("succeeded", SUCCEEDED_POSTGRES),
                ("retry", RETRY_POSTGRES),
                ("purge", PURGE_POSTGRES),
                ("purge dead", PURGE_DEAD_POSTGRES),
                ("jobs", JOBS_POSTGRES),
                ("jobs dead", JOBS_DEAD_POSTGRES),
                ("dead token", DEAD_TOKEN_POSTGRES),
                ("requeue", REQUEUE_POSTGRES),
            ],
        ),
        nvs_db::Driver::MySql | nvs_db::Driver::MariaDb => flattened(
            &[
                ("push", INSERT_MYSQL),
                ("claim", CLAIM_MYSQL),
                ("move", DEAD_LETTER_MYSQL),
                ("requeue", REQUEUE_MYSQL),
            ],
            &[
                ("push", REREAD_MYSQL),
                ("delete", DELETE_MYSQL),
                ("status", STATUS_MYSQL),
                ("cancel", CANCEL_MYSQL),
                ("stats", COUNTS_MYSQL),
                ("snapshot", SNAPSHOT_MYSQL),
                ("snapshot dead", SNAPSHOT_DEAD_MYSQL),
                ("roster", QUEUES_MYSQL),
                ("succeeded", SUCCEEDED_MYSQL),
                ("retry", RETRY_MYSQL),
                ("purge", PURGE_MYSQL),
                ("purge dead", PURGE_DEAD_MYSQL),
                ("jobs", JOBS_MYSQL),
                ("jobs dead", JOBS_DEAD_MYSQL),
                ("dead token", DEAD_TOKEN_MYSQL),
            ],
        ),
        nvs_db::Driver::Sqlite => flattened(
            &[
                ("push", INSERT_SQLITE),
                ("claim", CLAIM_SQLITE),
                ("move", DEAD_LETTER_SQLITE),
                ("delete", DELETE_SQLITE),
                ("requeue", REQUEUE_SQLITE),
            ],
            &[
                ("status", STATUS_SQLITE),
                ("cancel", CANCEL_SQLITE),
                ("stats", COUNTS_SQLITE),
                ("snapshot", SNAPSHOT_SQLITE),
                ("snapshot dead", SNAPSHOT_DEAD_SQLITE),
                ("roster", QUEUES_SQLITE),
                ("succeeded", SUCCEEDED_SQLITE),
                ("retry", RETRY_SQLITE),
                ("purge", PURGE_SQLITE),
                ("purge dead", PURGE_DEAD_SQLITE),
                ("jobs", JOBS_SQLITE),
                ("jobs dead", JOBS_DEAD_SQLITE),
                ("dead token", DEAD_TOKEN_SQLITE),
            ],
        ),
        nvs_db::Driver::SqlServer => flattened(
            &[
                ("push", INSERT_SQLSERVER),
                ("move", DEAD_LETTER_SQLSERVER),
                ("delete", DELETE_SQLSERVER),
                ("requeue", REQUEUE_SQLSERVER),
            ],
            &[
                ("claim", CLAIM_SQLSERVER),
                ("status", STATUS_SQLSERVER),
                ("cancel", CANCEL_SQLSERVER),
                ("stats", COUNTS_SQLSERVER),
                ("snapshot", SNAPSHOT_SQLSERVER),
                ("snapshot dead", SNAPSHOT_DEAD_SQLSERVER),
                ("roster", QUEUES_SQLSERVER),
                ("succeeded", SUCCEEDED_SQLSERVER),
                ("retry", RETRY_SQLSERVER),
                ("purge", PURGE_SQLSERVER),
                ("purge dead", PURGE_DEAD_SQLSERVER),
                ("jobs", JOBS_SQLSERVER),
                ("jobs dead", JOBS_DEAD_SQLSERVER),
                ("dead token", DEAD_TOKEN_SQLSERVER),
            ],
        ),
    }
}

/// A [`ID`]'s first slot: the primary key the insert returned.
const ID_SLOT: &str = "id";

/// Its second: the queue the job is in, so a `cancel` or a `status` written against this value knows
/// which queue to look in without asking the row again.
const ID_QUEUE_SLOT: &str = "queue";

/// [`ID_SLOT`]'s index, which is what [`crate::instance::slot`] takes.
const ID_AT: usize = 0;

/// [`ID_QUEUE_SLOT`]'s.
const ID_QUEUE_AT: usize = 1;

/// Its third: the job's random token, as [`fresh_token`] wrote it into the row. `status`, `cancel`
/// and `delete` match the row on it beside the id and the queue, so a changed or guessed one finds
/// no job. Empty for a job written before the column, which matches no row.
const ID_TOKEN_SLOT: &str = "token";

/// [`ID_TOKEN_SLOT`]'s.
const ID_TOKEN_AT: usize = 2;

/// The slots `==` compares on two [`ID`]s: all three, so two values for one job are equal however
/// each was got, from `push`, `jobs`, `parse` or `tryParse`
/// (`rule:expressions/object-identity-equality`). `crate::registry::value_slots` lists it beside
/// the `Core\Time` classes. **What it spends:** one integer and two short strings compared per `==`
/// of two different `Id` objects, in place of one pointer compare.
pub(crate) const ID_VALUE_SLOTS: (&str, &[usize]) = (ID_NAME, &[ID_AT, ID_QUEUE_AT, ID_TOKEN_AT]);

/// A [`STATS`]'s first slot: how many of the queue's jobs are waiting for a worker.
///
/// Every slot name is its member's name, which is not decoration:
/// `every_stats_counter_reads_the_slot_its_member_is_named_for` asserts it, because a swapped pair
/// still type-checks, still runs, and answers the wrong number.
const STATS_PENDING_SLOT: &str = "pending";

/// Its second: how many a worker currently holds.
const STATS_CLAIMED_SLOT: &str = "claimed";

/// Its third: how many attempts the jobs still in [`JOBS_TABLE`] have used between them.
const STATS_ATTEMPTS_SLOT: &str = "attempts";

/// Its fourth: how many of the queue's jobs are in [`DEAD_TABLE`].
const STATS_DEAD_SLOT: &str = "deadLettered";

/// Its fifth: how many attempts those buried jobs used between them, summed over the `attempts`
/// column [`DEAD_TABLE`] keeps for them.
const STATS_DEAD_ATTEMPTS_SLOT: &str = "deadAttempts";

/// Its sixth: how many of the jobs still in [`JOBS_TABLE`] were pushed while the caller's
/// transaction was on a different connection, so each committed on its own.
const STATS_NON_TRANSACTIONAL_SLOT: &str = "nonTransactional";

/// [`STATS_PENDING_SLOT`]'s index, and [`COUNTS_POSTGRES`]'s first column.
const STATS_PENDING_AT: usize = 0;

/// [`STATS_CLAIMED_SLOT`]'s.
const STATS_CLAIMED_AT: usize = 1;

/// [`STATS_ATTEMPTS_SLOT`]'s.
const STATS_ATTEMPTS_AT: usize = 2;

/// [`STATS_DEAD_SLOT`]'s.
const STATS_DEAD_AT: usize = 3;

/// [`STATS_DEAD_ATTEMPTS_SLOT`]'s.
const STATS_DEAD_ATTEMPTS_AT: usize = 4;

/// [`STATS_NON_TRANSACTIONAL_SLOT`]'s.
const STATS_NON_TRANSACTIONAL_AT: usize = 5;

/// `$script`'s argument slot.
const SCRIPT_ARG: usize = 0;

/// `{ arguments: … }`'s. Every option below is flattened to one slot in the order [`CLASS`] declares them.
const ARGS_ARG: usize = 1;

/// `{ queue: … }`'s. See [`ARGS_ARG`].
const QUEUE_ARG: usize = 2;

/// `{ runAt: … }`'s. See [`ARGS_ARG`].
const RUN_AT_ARG: usize = 3;

/// `{ maximumAttempts: … }`'s. See [`ARGS_ARG`].
const MAX_ATTEMPTS_ARG: usize = 4;

/// `{ backoff: … }`'s. See [`ARGS_ARG`].
const BACKOFF_ARG: usize = 5;

/// `{ key: … }`'s. See [`ARGS_ARG`].
const KEY_ARG: usize = 6;

/// `{ tag: … }`'s. See [`ARGS_ARG`].
const TAG_ARG: usize = 7;

/// `push`'s `{ grants: … }`.
const GRANTS_ARG: usize = 8;

/// `push`'s first `[limits]` option: [`LIMIT_OPTIONS`]' order is the slot order from here.
const LIMITS_ARG: usize = 9;

/// The `[limits]` sub-caps `push` writes one option each — the option's name, and the directive
/// `nvs_config::Request::set` writes it under.
///
/// One option each rather than one `limits:` shape, because `rule:core-api/shape-parameter` has a
/// shape only ever a whole parameter and `rule:concurrency/queue-members` gives `push` one
/// trailing bag: a `{…}` here would have to be the bag itself. The directives are
/// [`RECORDED_LIMITS`]', which is what the row records and what the worker sets back, and the
/// option names are `rule:core-api/identifier-casing`'s camelCase of them —
/// `push_refuses_a_grant_the_enqueuing_request_does_not_hold` holds the two lists to the same four
/// in the same order, since a slot here is read by position.
const LIMIT_OPTIONS: [(&str, &str); 4] = [
    ("memory", "memory"),
    ("cpuTime", "cpu_time"),
    ("wallTime", "wall_time"),
    ("maximumOutput", "max_output"),
];

/// `purge`'s queue name, which is the whole of its positional half.
const PURGE_QUEUE_ARG: usize = 0;

/// `purge`'s `{ state: … }`.
const PURGE_STATE_ARG: usize = 1;

/// `purge`'s `{ tag: … }`.
const PURGE_TAG_ARG: usize = 2;

/// `purge`'s `{ before: … }`.
const PURGE_BEFORE_ARG: usize = 3;

/// `purge`'s `{ limit: … }`.
const PURGE_LIMIT_ARG: usize = 4;

/// How many rows a `purge` that wrote no `{ limit: … }` removes.
///
/// `rule:concurrency/queue-deletion-is-explicit-and-bounded` makes the bound finite with nothing
/// written and names no number, so the number is
/// this module's: it is what one statement may hold a lock for on the connection the application
/// enqueues through without the enqueues behind it noticing, and it is large enough that draining a
/// table which has been growing since the deployment is a loop of calls rather than a conversation.
/// A caller with a maintenance window of its own writes its own bound; what it cannot write is no
/// bound at all, which is `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`.
const DEFAULT_PURGE_LIMIT: u64 = 1_000;

/// `rule:concurrency/queue-members`'s `Core\Queue` — the request's `push`, `status`, `cancel` and
/// `stats`, and the operator's `delete`, `purge`, `jobs` and `retry`.
///
/// `rule:concurrency/queue-members`'s durable background job, immediately after the database classes
/// because that is what it is made of: a job is a row in one of these connections,
/// which is the whole of why an enqueue can commit with the write that caused it
/// (`rule:concurrency/enqueue-commits-with-your-write`). All eight of its members are landed, and
/// [`crate::queue`]'s known gaps say what that surface still owes around them.
// rank: 1730
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&QUEUE_CARD),
    methods: &[
        CoreMethod {
            name: "push",
            names: &["script"],
            params: &[
                // A **path**, so a relative one given as a string literal is joined to the folder
                // of the file that wrote the call
                // (`rule:programs/relative-paths-resolve-from-their-file`), and the row stores the
                // absolute path a worker in any folder runs.
                //
                // A **sink**, and for `rule:core-classes/process-is-argv-only`'s reason rather than `rule:security/tainted-qualifier`'s usual one: the argument
                // selects which file a worker will execute, so a `tainted` one would let a request pick
                // the program that runs on its behalf.
                CoreTy::Path(Qual::Sink),
                CoreTy::Options(&[
                    CoreOption {
                        name: "arguments",
                        ty: CoreTy::Mixed,
                        // `mixed` admits a written `null` without spelling it, so the omission
                        // fill is the never-written marker rather than a null — otherwise the
                        // two arrive as one argument
                        // (`rule:core-api/a-nullable-field-omits-as-the-never-written-marker`).
                        // Both still mean *no payload* here: `rule:core-api/a-written-null-removes`
                        // makes a written `null` a removal, and there is nothing to remove but
                        // the payload. [`payload_of`] reads the pair.
                        //
                        // `mixed` admits a `secret` without spelling it either, and that one
                        // is refused rather than carried: the module doc above names the
                        // call-site rule, because no type written in this cell could.
                        default: Const::NeverWritten,
                    },
                    CoreOption {
                        name: "queue",
                        // **Neutral, so a queue name may come from a request.** It is a bound
                        // parameter and reaches no statement text, and what it answers with —
                        // an opaque id — carries none of it. What a `tainted` one can do is
                        // choose which named queue the job waits in, which is a routing
                        // decision over data and not an instruction: a name no worker is
                        // configured for is claimed by nobody, which is the same outcome as
                        // not pushing at all.
                        ty: CoreTy::Text(Qual::Neutral),
                        default: Const::Str("default"),
                    },
                    CoreOption {
                        name: "runAt",
                        ty: CoreTy::Instance(crate::time::INSTANT_NAME),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "maximumAttempts",
                        ty: CoreTy::Uint,
                        // Not given is not zero: the bound falls back to `[queue] max_attempts`, which
                        // `nvs_config::queue` has already refused a `0` for.
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "backoff",
                        ty: CoreTy::Instance(crate::time::DURATION_NAME),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "key",
                        // Neutral for `queue`'s reason and more plainly: a dedupe key is
                        // compared against a column and read by nothing else, so the
                        // commonest key there is — one derived from the request that caused
                        // the job — is exactly the one a `string` would have refused.
                        ty: CoreTy::Text(Qual::Neutral),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "tag",
                        // Neutral for `key`'s reason exactly: a tag is compared against a column
                        // and read by nothing else, and the commonest one there is — a tenant or a
                        // batch named by the request that created the work — is the one a `string`
                        // would have refused.
                        ty: CoreTy::Text(Qual::Neutral),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "grants",
                        // A **sink**, for the `script` parameter's reason one line up rather than
                        // `rule:security/tainted-qualifier`'s usual one: these names select the
                        // authorities the job's isolate may reach, so a `tainted` one would let a
                        // request's own input choose what its background work can do. The spelling
                        // is the one `nvs.toml` grants them under, which is what the door already
                        // asks against (`rule:security/capability-check-at-the-door`) and what a
                        // `spawn script … with(grants: …)` writes.
                        ty: CoreTy::Array(&CoreTy::Text(Qual::Sink)),
                        // Not given is not the empty list. `null` records the narrowing the
                        // enqueuing context is already under, and `[]` is a job that may ask for
                        // nothing — [`grants_of`] reads the pair.
                        default: Const::Null,
                    },
                    // [`LIMIT_OPTIONS`]' four sub-caps, one option each and each the text
                    // `nvs.toml` writes the same directive as, because `nvs_config::Request::set`
                    // is the one reader that parses a ceiling and the one that bounds it by
                    // `[limits.hard]`.
                    //
                    // Neutral for `queue`'s reason: a ceiling is a quantity and not an
                    // instruction, the answer carries none of it, and what a request's own input
                    // could choose by writing one is bounded above by `[limits.hard]` — a block
                    // only an operator may write and no request may move. `grants` is the option
                    // beside these that is a sink, and it is one because an authority is not a
                    // quantity.
                    CoreOption {
                        name: "memory",
                        ty: CoreTy::Text(Qual::Neutral),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "cpuTime",
                        ty: CoreTy::Text(Qual::Neutral),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "wallTime",
                        ty: CoreTy::Text(Qual::Neutral),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "maximumOutput",
                        ty: CoreTy::Text(Qual::Neutral),
                        default: Const::Null,
                    },
                ]),
            ],
            defaults: &[],
            return_ty: CoreTy::Instance(ID_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_push",
            doc: Some(&PUSH_DOC),
        },
        // The receipt in, a state out, and nothing between them that a program has to
        // spell: at-least-once delivery (`rule:concurrency/delivery-is-at-least-once`) is
        // why this is a state to be read rather than a completion to be handed, and
        // [`STATE`] is where that reading lives.
        CoreMethod {
            name: "status",
            names: &["job"],
            // The receipt itself and not the row's number, which is the whole of why
            // `push` answers a class: `status` has to know the queue as well.
            params: &[CoreTy::Instance(ID_NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(JOB_STATUS_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_status",
            doc: Some(&STATUS_DOC),
        },
        // The same receipt, and an answer that is a `bool`: what a caller of this member needs to
        // know is whether it got there first, and there is no other way for it to find out.
        // [`CANCEL_POSTGRES`] owns why that race is the ordinary case rather than an unlucky one.
        CoreMethod {
            name: "cancel",
            names: &["job"],
            params: &[CoreTy::Instance(ID_NAME)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_cancel",
            doc: Some(&CANCEL_DOC),
        },
        // The one member of the four asked about a *queue* rather than about a job,
        // because what wants watching is a population and not a row. It answers a
        // class for the reason [`STATS`] gives, which is the same rule [`ID`] rests
        // on read the other way round.
        CoreMethod {
            name: "stats",
            names: &["queue"],
            // Neutral for the reason `push`'s own `queue` option is: a queue name is
            // compared against a column and read by nothing else.
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Instance(STATS_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_stats",
            doc: Some(&STATS_DOC),
        },
        // Beside the four rather than among them, which is
        // `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s own reading:
        // this is the operator's half of the class, and the first member here to
        // take a capability at all. It is asked with the same receipt `cancel` is
        // and answers the same `bool` for the same reason — a job a worker holds
        // is not removable, and finding that out is the ordinary case rather than
        // an exceptional one.
        CoreMethod {
            name: "delete",
            names: &["job"],
            params: &[CoreTy::Instance(ID_NAME)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_delete",
            doc: Some(&DELETE_DOC),
        },
        // The other half of the operator's pair, taking the same grant for
        // `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s reason: a capability
        // answers *may this program remove queue records*, and one row at a time in a loop is
        // that same answer at a different rate. Its subject is a queue's name rather than a
        // receipt, which makes it `stats`' twin rather than `cancel`'s — the member asked about
        // a population — and what it answers is the count that rule's drain loop reads.
        CoreMethod {
            name: "purge",
            names: &["queue"],
            params: &[
                // **Neutral, by `rule:security/sink-predicate` and for `push`'s `queue`
                // option's reason**: the name is a bound parameter the wire protocol frames
                // and a column compares, never text a parser executes. What keeps a request
                // from choosing which queue is swept is the grant this member is scoped by,
                // and a qualifier here would be a second answer to that question that the
                // operator cannot see.
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(&[
                    CoreOption {
                        name: "state",
                        ty: CoreTy::Enum(STATE_NAME),
                        // Absent rather than a default case, because the default is a *set* of
                        // two and no enum case names a set: [`PURGE_POSTGRES`] writes it as
                        // its own two literals and [`purge_state_of`] reads `Tag::Null` for
                        // the call that named none.
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "tag",
                        // Neutral for `push`'s `tag`'s reason exactly, and it is that column:
                        // a group named by the request that created the work is the commonest
                        // tag there is, and it selects among rows the grant already covers.
                        ty: CoreTy::Text(Qual::Neutral),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "before",
                        ty: CoreTy::Instance(crate::time::INSTANT_NAME),
                        default: Const::Null,
                    },
                    CoreOption {
                        name: "limit",
                        // The one option whose omission is a number rather than an absence,
                        // which is [`DEFAULT_PURGE_LIMIT`]'s whole subject.
                        ty: CoreTy::Uint,
                        default: Const::Uint(DEFAULT_PURGE_LIMIT),
                    },
                ]),
            ],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_purge",
            doc: Some(&PURGE_DOC),
        },
        // The operator's half again, under `delete`'s grant: each `JobStatus` it returns carries
        // the job's receipt, and a receipt is what `cancel` and `delete` act on. A request that
        // could list another's jobs without the grant could cancel them.
        CoreMethod {
            name: "jobs",
            names: &["queue", "state", "limit"],
            params: &[
                // Neutral for `purge`'s `queue`'s reason: a bound parameter a column compares,
                // and the grant is what decides which queue a call may list.
                CoreTy::Text(Qual::Neutral),
                CoreTy::Enum(STATE_NAME),
                // Required and checked against `1..=`[`JOBS_LIMIT_MAX`] at the call, so a
                // listing is always a bounded page.
                CoreTy::Int,
            ],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Instance(JOB_STATUS_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_jobs",
            doc: Some(&JOBS_DOC),
        },
        // `delete`'s receipt and `delete`'s grant: what it changes is a dead job's row, and the
        // grant answers *may this program change the queue's records*.
        CoreMethod {
            name: "retry",
            names: &["job"],
            params: &[CoreTy::Instance(ID_NAME)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_retry",
            doc: Some(&RETRY_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Queue`'s class card — `rule:core-api/reference-card`.
const QUEUE_CARD: ClassDoc = ClassDoc {
    short: "Runs work in the background. `push` saves a job as a row in the database set by \
            `[queue] connection`, and a worker runs the job later. Inside a transaction on that \
            connection, the job is saved only when the transaction commits. `status`, `cancel`, \
            `delete` and `retry` work on one job. `stats`, `purge` and `jobs` work on a whole \
            queue.",
};

/// `Core\Queue::push`'s reference card — `rule:core-api/reference-card`.
const PUSH_DOC: MethodDoc = MethodDoc {
    short: "Adds a job that runs `$script` in the background. The job is a row in the database set \
            by `[queue] connection`. Inside a transaction on that connection, the job is saved only \
            when the transaction commits. If the transaction rolls back, the job is not saved.",
    params: &[
        ParamDoc {
            name: "script",
            desc: "The path of the Novis file that a worker runs, such as `jobs/send-mail.nvs`. \
                   A relative path starts at the folder of the file that calls `push`. \
                   The job cannot use the variables of the code that calls `push`. Pass the \
                   values it needs in `arguments`.",
            shape: &[],
        },
        ParamDoc {
            name: "arguments",
            desc: "The data the job receives. It is copied into the row and decoded into the types \
                   the job declares. It is never passed by reference, because the worker usually \
                   runs in another process.",
            shape: &[],
        },
        ParamDoc {
            name: "queue",
            desc: "The name of the queue the job goes in. Each worker takes jobs from the queues it \
                   is configured for, so you can keep slow work and fast work apart.",
            shape: &[],
        },
        ParamDoc {
            name: "runAt",
            desc: "The earliest time a worker may start the job. The default is now.",
            shape: &[],
        },
        ParamDoc {
            name: "maximumAttempts",
            desc: "How many times the job may run before it moves to the dead-letter table (the \
                   table of jobs that failed too often). The default is `[queue] max_attempts`. \
                   The number is always finite, so a job cannot retry forever.",
            shape: &[],
        },
        ParamDoc {
            name: "backoff",
            desc: "The base wait between two attempts. The wait grows after each failed attempt, \
                   and the worker adds a small random amount. The default is one second.",
            shape: &[],
        },
        ParamDoc {
            name: "key",
            desc: "A key that stops duplicate jobs. While a job with this key is still pending, a \
                   second `push` with the same key to the same queue adds nothing. It returns the \
                   id of the pending job. Another queue can have a job with the same key.",
            shape: &[],
        },
        ParamDoc {
            name: "tag",
            desc: "A group name for the job. Many jobs can have the same tag. Only `purge` reads it, \
                   to delete one group of jobs. You cannot add a tag after the `push`.",
            shape: &[],
        },
        ParamDoc {
            name: "grants",
            desc: "The capabilities the job may use, written the way `nvs.toml` grants them. A \
                   capability is a permission that the server configuration gives your program. The \
                   list may only contain capabilities this request has. The default is what this \
                   request has. `[]` gives the job no capabilities.",
            shape: &[],
        },
        ParamDoc {
            name: "memory",
            desc: "The memory limit for the job, written like `[limits] memory`. `[limits.hard]` \
                   sets the highest value allowed. The default is the limit of this request.",
            shape: &[],
        },
        ParamDoc {
            name: "cpuTime",
            desc: "The CPU time limit for the job, written like `[limits] cpu_time`. It follows the \
                   same rules as `memory`.",
            shape: &[],
        },
        ParamDoc {
            name: "wallTime",
            desc: "The real time limit for the job, written like `[limits] wall_time`. It follows \
                   the same rules as `memory`.",
            shape: &[],
        },
        ParamDoc {
            name: "maximumOutput",
            desc: "The limit on the output the job may print, written like `[limits] max_output`. \
                   It follows the same rules as `memory`.",
            shape: &[],
        },
    ],
    ret: "A `Core\\Queue\\Id` for the new job. You pass it to `status`, `cancel` and `delete`. When \
          `key` finds a pending job, it is the id of that job.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration has no `[queue]` block. It is also thrown when `grants` \
                   contains a capability this request does not have.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`maximumAttempts` is `0`, or `backoff` is negative. It is also thrown when \
                   `grants` contains a name that is not a capability. It is also thrown when a \
                   limit, such as `memory`, is not valid or is higher than `[limits.hard]` allows.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection to the database failed, or the database rejected the insert. The \
                   most common cause is that `nvs queue migrate` has not created the table yet.",
        },
    ],
};

/// `Core\Queue::status`'s reference card — `rule:core-api/reference-card`.
const STATUS_DOC: MethodDoc = MethodDoc {
    short: "Returns what is known about one job: its state, its attempts, when it runs next and \
            the error of its last failed attempt. Every call reads the job from the database.",
    params: &[ParamDoc {
        name: "job",
        desc: "The `Core\\Queue\\Id` that `push` returned. It identifies the job and its queue.",
        shape: &[],
    }],
    ret: "A `Core\\Queue\\JobStatus`. Its `state()` is `Pending` while the job waits, and \
          `Claimed` while a worker (the part of the server that runs queued jobs) runs it. It is \
          `Succeeded` after the job ran without an error, and `Dead` after its last attempt \
          failed. It is also `Dead` at once after the job threw \
          `Core\\Queue\\GiveUp`, or a `Core\\Mail\\SendError` whose `$kind` is not `TryLater`. \
          It is `Cancelled` after `cancel` removed the waiting job. `nextRunAt()` and \
          `lastError()` say when a failed job tries again and why it failed.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration has no `[queue]` block. It is also thrown when the database \
                   has no job with this id, for example because `delete` deleted it.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection to the database failed, or the database rejected the query. The \
                   most common cause is that `nvs queue migrate` has not created the tables yet.",
        },
    ],
};

/// `Core\Queue::cancel`'s reference card — `rule:core-api/reference-card`.
const CANCEL_DOC: MethodDoc = MethodDoc {
    short: "Removes one job from the queue if it is waiting. A job that a worker is running now \
            keeps running, because `cancel` does not stop work in progress.",
    params: &[ParamDoc {
        name: "job",
        desc: "The `Core\\Queue\\Id` that `push` returned. It identifies the job and its queue.",
        shape: &[],
    }],
    ret: "`true` if this call cancelled the job. `false` if the job was no longer waiting: a worker \
          took it, it already ran, or an earlier `cancel` removed it. After `true`, `status` returns \
          `Cancelled`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration has no `[queue]` block.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection to the database failed, or the database rejected the update. The \
                   most common cause is that `nvs queue migrate` has not created the table yet.",
        },
    ],
};

/// `Core\Queue::stats`'s reference card — `rule:core-api/reference-card`.
const STATS_DOC: MethodDoc = MethodDoc {
    short: "Counts the jobs of one queue. The result has six numbers, all read at the same moment. \
            `pending` counts the waiting jobs, and `claimed` counts the running jobs. `attempts` \
            is how many attempts the jobs in the jobs table used. `deadLettered` counts the jobs \
            in the dead-letter table (the table of jobs that failed too often). `deadAttempts` is \
            how many attempts those jobs used. `nonTransactional` counts the jobs that were pushed \
            inside a transaction of a different database connection.",
    params: &[ParamDoc {
        name: "queue",
        desc: "The name of the queue, the same name `push` used in its `queue` option. Each call \
               counts one queue.",
        shape: &[],
    }],
    ret: "A `Core\\Queue\\Stats`. Each number is a method, so you write `$stats->pending()`, not \
          `$stats->pending`.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration has no `[queue]` block.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection to the database failed, or the database rejected the query. The \
                   most common cause is that `nvs queue migrate` has not created the tables yet.",
        },
    ],
};

/// `Core\Queue::delete`'s reference card — `rule:core-api/reference-card`.
const DELETE_DOC: MethodDoc = MethodDoc {
    short: "Deletes the row of one job. The row can be in the jobs table or in the dead-letter \
            table (the table of jobs that failed too often). A job that a worker is running is not \
            deleted. You need the `queue.purge` capability for the queue of the job. A capability \
            is a permission that the server configuration gives your program.",
    params: &[ParamDoc {
        name: "job",
        desc: "The `Core\\Queue\\Id` that `push` returned. It still works after the job moves to \
               the dead-letter table.",
        shape: &[],
    }],
    ret: "`true` if this call deleted the row. `false` if there was nothing to delete: a worker is \
          running the job, the job is not in this queue, or an earlier `delete` deleted it. After \
          `true`, the row is gone, so `status` throws an error for this job.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration grants no `queue.purge` for the queue of the job. A server \
                   has no such grant until the person who runs it adds one. It is also thrown when \
                   there is no `[queue]` block.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection to the database failed, or the database rejected the delete. The \
                   most common cause is that `nvs queue migrate` has not created the tables yet.",
        },
    ],
};

/// `Core\Queue::purge`'s reference card — `rule:core-api/reference-card`.
const PURGE_DOC: MethodDoc = MethodDoc {
    short: "Deletes the finished jobs of a queue and returns how many rows it deleted. Without \
            `state`, it deletes the `Succeeded` and `Cancelled` jobs. `Dead` and `Pending` jobs are \
            deleted only when you pass that state. `Claimed` jobs are never deleted. One call \
            deletes at most `limit` rows, so you call it again until it returns `0`. You need the \
            `queue.purge` capability for the queue.",
    params: &[
        ParamDoc {
            name: "queue",
            desc: "The name of the queue. It must match the name `push` used exactly. The \
                   `queue.purge` capability is checked for this name.",
            shape: &[],
        },
        ParamDoc {
            name: "state",
            desc: "The `Core\\Queue\\State` of the jobs to delete. Without it, `purge` deletes the \
                   `Succeeded` and `Cancelled` jobs. `Dead` deletes from the dead-letter table (the \
                   table of jobs that failed too often). `Pending` deletes jobs that have not run yet. \
                   `Claimed` throws an error, because a worker is running those jobs.",
            shape: &[],
        },
        ParamDoc {
            name: "tag",
            desc: "Deletes only the jobs that `push` gave this tag.",
            shape: &[],
        },
        ParamDoc {
            name: "before",
            desc: "Deletes only the jobs added before this time. This is the time of the `push`, \
                   not the time of the next attempt.",
            shape: &[],
        },
        ParamDoc {
            name: "limit",
            desc: "The most rows one call deletes, oldest first. The default is `1000`. A delete \
                   without a limit can lock the table for a long time, and every `push` waits \
                   for it.",
            shape: &[],
        },
    ],
    ret: "The number of rows this call deleted, and `0` when nothing matched. \
          `while (Core\\Queue::purge('email') > 0) {}` deletes all of them, one batch at a time.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`state` is `Core\\Queue\\State::Claimed`. A worker is running those jobs, so \
                   their rows cannot be deleted.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration grants no `queue.purge` for this queue. A server has no such \
                   grant until the person who runs it adds one. It is also thrown when there is no \
                   `[queue]` block.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection to the database failed, or the database rejected the delete. The \
                   most common cause is that `nvs queue migrate` has not created the tables yet.",
        },
    ],
};

/// `Core\Queue::jobs`'s reference card — `rule:core-api/reference-card`.
const JOBS_DOC: MethodDoc = MethodDoc {
    short: "Lists the jobs of one queue that are in one state, newest first. Each job is a \
            `Core\\Queue\\JobStatus`, and its `id()` is the id that `push` returned. You need the \
            `queue.purge` capability for the queue. A capability is a permission that the server \
            configuration gives your program.",
    params: &[
        ParamDoc {
            name: "queue",
            desc: "The name of the queue. It must match the name `push` used exactly. The \
                   `queue.purge` capability is checked for this name.",
            shape: &[],
        },
        ParamDoc {
            name: "state",
            desc: "The `Core\\Queue\\State` of the jobs to list. `Dead` lists the jobs that \
                   failed and do not run again.",
            shape: &[],
        },
        ParamDoc {
            name: "limit",
            desc: "The most jobs one call returns, from `1` to `1000`.",
            shape: &[],
        },
    ],
    ret: "An array of `Core\\Queue\\JobStatus`, newest job first. It is empty when no job \
          matches. For a `Dead` job, `lastError()` says why it failed.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`limit` is less than `1` or more than `1000`.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration grants no `queue.purge` for this queue. A server has no such \
                   grant until the person who runs it adds one. It is also thrown when there is no \
                   `[queue]` block.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection to the database failed, or the database rejected the query. The \
                   most common cause is that `nvs queue migrate` has not created the tables yet. \
                   It is also thrown when one row of the list cannot be read, because somebody \
                   changed the table by hand. The message names the queue, the table and the \
                   column.",
        },
    ],
};

/// `Core\Queue::retry`'s reference card — `rule:core-api/reference-card`.
const RETRY_DOC: MethodDoc = MethodDoc {
    short: "Moves one dead job back to the queue, so a worker (the part of the server that runs \
            queued jobs) runs it again. A dead job is a job \
            that failed on every attempt, or that threw `Core\\Queue\\GiveUp`. A \
            `Core\\Mail\\SendError` whose `$kind` is not `TryLater` also makes a job dead. The \
            job keeps its id, its arguments and its errors. Its attempts start again at `0`, and \
            it can run now. You need the `queue.purge` capability for the queue of the job.",
    params: &[ParamDoc {
        name: "job",
        desc: "The `Core\\Queue\\Id` that `push` returned, or the `id()` of a job that `jobs` \
               listed.",
        shape: &[],
    }],
    ret: "`true` if this call moved the job back. `false` if no dead job has this id. For example, \
          the job is still in the queue, an earlier `retry` moved it, or it was deleted. If the \
          job was pushed with the option `key`, it has that key again. If another waiting job has \
          the same key now, the job runs again without a key.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The configuration grants no `queue.purge` for the queue of the job. A server \
                   has no such grant until the person who runs it adds one. It is also thrown when \
                   there is no `[queue]` block.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The connection to the database failed, or the database rejected the move. The \
                   most common cause is that `nvs queue migrate` has not created the tables yet.",
        },
    ],
};

/// `Core\Queue\Stats`'s class card — `rule:core-api/reference-card`.
const STATS_CARD: ClassDoc = ClassDoc {
    short: "The numbers that `Core\\Queue::stats` returns for one queue. All of them are read at the \
            same moment. Each number is a method, so you write `$stats->pending()`, not \
            `$stats->pending`.",
};

/// `Core\Queue\Stats::pending`'s reference card — `rule:core-api/reference-card`.
const STATS_PENDING_DOC: MethodDoc = MethodDoc {
    short: "The number of jobs that wait for a worker. This includes jobs whose `runAt` time is \
            still in the future, and jobs that wait between two attempts.",
    params: &[],
    ret: "A `uint`. It is `0` for a new queue and for a queue with no work left.",
    errors: &[],
};

/// `Core\Queue\Stats::claimed`'s reference card — `rule:core-api/reference-card`.
const STATS_CLAIMED_DOC: MethodDoc = MethodDoc {
    short: "The number of jobs that a worker is running now. A job whose worker stopped is still \
            counted here. After the `[queue] visibility` time, another worker can start it again.",
    params: &[],
    ret: "A `uint`. When it equals the number of jobs your workers can run at once, the queue is \
          busy but not stuck.",
    errors: &[],
};

/// `Core\Queue\Stats::attempts`'s reference card — `rule:core-api/reference-card`.
const STATS_ATTEMPTS_DOC: MethodDoc = MethodDoc {
    short: "The total number of attempts the jobs of this queue have used. If this number grows and \
            `pending` does not, jobs are failing and running again.",
    params: &[],
    ret: "A `uint` for the jobs table only. The jobs in the dead-letter table are counted by \
          `deadLettered` and `deadAttempts`.",
    errors: &[],
};

/// `Core\Queue\Stats::deadLettered`'s reference card — `rule:core-api/reference-card`.
const STATS_DEAD_LETTERED_DOC: MethodDoc = MethodDoc {
    short: "The number of jobs of this queue in the dead-letter table (the table of jobs that \
            failed and do not run again). A job moves there when its last attempt fails, or at \
            once after it threw \
            `Core\\Queue\\GiveUp`. A `Core\\Mail\\SendError` whose `$kind` is not `TryLater` also \
            moves it at once. These jobs did not finish, so this is a good number to alert on.",
    params: &[],
    ret: "A `uint`. It goes down when `purge` or `delete` deletes a job from the dead-letter \
          table, or when `retry` moves one back to the jobs table.",
    errors: &[],
};

/// `Core\Queue\Stats::deadAttempts`'s reference card — `rule:core-api/reference-card`.
const STATS_DEAD_ATTEMPTS_DOC: MethodDoc = MethodDoc {
    short: "The total number of attempts the jobs in the dead-letter table used. Divide it by \
            `deadLettered` to see how many attempts a job uses before it fails for good.",
    params: &[],
    ret: "A `uint` for the dead-letter table only. Every attempt is counted in this number or in \
          `attempts`, never in both. Add the two to get the total.",
    errors: &[],
};

/// `Core\Queue\Stats::nonTransactional`'s reference card — `rule:core-api/reference-card`.
const STATS_NON_TRANSACTIONAL_DOC: MethodDoc = MethodDoc {
    short: "The number of jobs that `push` saved while a transaction was open on a different \
            database connection. Such a job is saved at once, so a rollback of that transaction \
            does not remove it.",
    params: &[],
    ret: "A `uint` for the jobs table only. It is `0` when every transaction that pushes a job \
          runs on the connection that `[queue] connection` names.",
    errors: &[],
};

/// `push`'s receipt (`rule:concurrency/queue-members`): the row `push` wrote, the queue it is
/// in, and the row's random token.
///
/// A class rather than a bare `uint` because the three members that take one — `cancel`, `delete`
/// and `status` — have to know the queue and the token as well, and a caller holding an integer
/// would have to carry them beside. [`CoreTy::Instance`](crate::registry::CoreTy::Instance)'s own
/// rule about a `Core` instance's properties is why it is a class and not a shape.
///
/// **Its three members are its string form and the way back** (`rule:expressions/try-parse`,
/// `rule:classes/stringable`). `toString` makes the class one that renders, so `echo $id` and
/// interpolation write the string; `parse` and `tryParse` read it back in a later request.
/// [`id_text`] owns the format, and [`read_id`] is the one parse both statics run.
// rank: 1740
pub(crate) const ID: CoreClass = CoreClass {
    properties: &[],
    name: ID_NAME,
    doc: Some(&ID_CARD),
    methods: &[
        CoreMethod {
            name: "parse",
            names: &["s"],
            // `Qual::Neutral` for `Core\Uuid::parse`'s reason: the text arrived from a client, so
            // the parameter admits a `tainted` one, and the Id that comes back has no text a
            // program can read.
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Instance(ID_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_id_parse",
            doc: Some(&ID_PARSE_DOC),
        },
        CoreMethod {
            name: "tryParse",
            names: &["s"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(ID_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_id_try_parse",
            doc: Some(&ID_TRY_PARSE_DOC),
        },
    ],
    instance: &[
        CoreMethod {
            name: "toString",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Clean("A queue id is printed as digits the runtime chose."),
            symbol: "nvs_core_queue_id_to_string",
            doc: Some(&ID_TO_STRING_DOC),
        },
        CoreMethod {
            name: "format",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Clean("A queue id is printed as digits the runtime chose."),
            symbol: "nvs_core_queue_id_format",
            doc: Some(&ID_FORMAT_DOC),
        },
    ],
    slots: &[ID_SLOT, ID_QUEUE_SLOT, ID_TOKEN_SLOT],
    constants: &[],
};

/// `Core\Queue\Id`'s class card — `rule:core-api/reference-card`.
const ID_CARD: ClassDoc = ClassDoc {
    short: "The id of one background job, as `Core\\Queue::push` returns it. It identifies the job \
            and the queue the job is in. You pass it to `status`, `cancel` and `delete`. \
            `toString` gives a string that you can send to a client. `Core\\Queue\\Id::parse` \
            reads that string back in a later request.",
};

/// `Core\Queue\Id::parse`'s reference card — `rule:core-api/reference-card`.
const ID_PARSE_DOC: MethodDoc = MethodDoc {
    short: "Reads the string `$s` as a job id. The string must come from `toString`. A string \
            that somebody changed or guessed gives an id that finds no job. `status` then throws \
            an error, and `cancel` returns `false`.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to read, such as a value from the URL. It may be `tainted`.",
        shape: &[],
    }],
    ret: "The `Core\\Queue\\Id` that the string gives. Any user who has the string can use the \
          id. Store the string with the user who started the job. Check that user before you \
          call `status` or `cancel`.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$s` is not in the form that `toString` writes. The message does not quote `$s`.",
    }],
};

/// `Core\Queue\Id::tryParse`'s reference card — `rule:core-api/reference-card`.
const ID_TRY_PARSE_DOC: MethodDoc = MethodDoc {
    short: "Reads the string `$s` as a job id, like `Core\\Queue\\Id::parse`. When the string is \
            not in the form that `toString` writes, it returns `null`. It does not throw an \
            error.",
    params: &[ParamDoc {
        name: "s",
        desc: "The string to read, such as a value from the URL. It may be `tainted`.",
        shape: &[],
    }],
    ret: "The `Core\\Queue\\Id` that the string gives, or `null`. A changed or guessed string in \
          the correct form gives an id that finds no job.",
    errors: &[],
};

/// `$id->format`'s reference card — `rule:core-api/reference-card`.
const ID_FORMAT_DOC: MethodDoc = MethodDoc {
    short: "Returns the string that `Core\\Queue\\Id::parse` reads. It is the same string as \
            `toString`. `Core\\Router::url` and `Core\\Uri::buildQuery` write an id in a link \
            with this method.",
    params: &[],
    ret: "A string of letters, digits, `.`, `-` and `_`. Keep it secret like a password.",
    errors: &[],
};

/// `$id->toString`'s reference card — `rule:core-api/reference-card`.
const ID_TO_STRING_DOC: MethodDoc = MethodDoc {
    short: "Returns the id as a string. You can put the string in a URL, a header, a cookie or \
            JSON without escaping it. `echo $id` writes the same string.",
    params: &[],
    ret: "A string of letters, digits, `.`, `-` and `_`. `Core\\Queue\\Id::parse` reads it back \
          as an id for the same job. Keep the string secret like a password. Anybody who has it \
          can check or cancel the job.",
    errors: &[],
};

/// `stats`, as the record it answers with — `rule:concurrency/queue-members` and
/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`.
///
/// **The counters are members rather than a shape's fields**, and they have to be: a
/// `Core`-owned instance has no property a program can reach ([`CoreTy::Instance`] is the home of
/// that rule), so `$stats->pending` would resolve a class, find no member, and reach `nvs-ir` with
/// nothing to call. The other answer — a shape returned by value — needs a spelling this registry
/// has not got, and `rule:core-api/shape-parameter` is why that is not worth waiting for: a shape
/// is only ever a whole parameter. `Core\Db\Write` is the same shape for the same reason, and
/// `rule:concurrency/queue-members` now carries the annotation so there is one home for it.
///
/// **Six counters, because a queue is watched as two populations and one risk**: what is waiting,
/// what is held and what the live jobs have attempted, then how deep the dead-letter table is and
/// what the jobs in it attempted before they got there, and last how many jobs committed apart
/// from the write that caused them. [`COUNTS_POSTGRES`] is the one home for which six and for why
/// the two attempt counters are disjoint rather than one sum spanning both tables.
///
/// The slots are filled once, by [`nvs_core_queue_stats`], out of a single row — which is the
/// whole reason a member answers a record instead of answering a number five times.
///
/// What `stats` answers with, and the same rule read the other way round: counters
/// a program has to reach are members here, precisely because that rule leaves a
/// `Core` instance's properties unreachable. [`crate::queue::STATS`] owns which
/// counters they are and why the two that sum attempts are disjoint.
// rank: 1750
pub(crate) const STATS: CoreClass = CoreClass {
    properties: &[],
    name: STATS_NAME,
    doc: Some(&STATS_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "pending",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_stats_pending",
            doc: Some(&STATS_PENDING_DOC),
        },
        CoreMethod {
            name: "claimed",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_stats_claimed",
            doc: Some(&STATS_CLAIMED_DOC),
        },
        CoreMethod {
            name: "attempts",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_stats_attempts",
            doc: Some(&STATS_ATTEMPTS_DOC),
        },
        CoreMethod {
            name: "deadLettered",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_stats_dead_lettered",
            doc: Some(&STATS_DEAD_LETTERED_DOC),
        },
        CoreMethod {
            name: "deadAttempts",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_stats_dead_attempts",
            doc: Some(&STATS_DEAD_ATTEMPTS_DOC),
        },
        CoreMethod {
            name: "nonTransactional",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_stats_non_transactional",
            doc: Some(&STATS_NON_TRANSACTIONAL_DOC),
        },
    ],
    slots: &[
        STATS_PENDING_SLOT,
        STATS_CLAIMED_SLOT,
        STATS_ATTEMPTS_SLOT,
        STATS_DEAD_SLOT,
        STATS_DEAD_ATTEMPTS_SLOT,
        STATS_NON_TRANSACTIONAL_SLOT,
    ],
    constants: &[],
};

/// What `Core\Queue::status` returns, and what `Core\Queue::jobs` returns per row: one job's
/// state, its attempts, the next run, the time it died, its last error and its receipt, all read
/// by one statement.
///
/// **A record of methods, for [`STATS`]' reason.** A `Core` instance's properties are not
/// reachable, so each fact is a method.
///
/// **What it spends:** one object per job read, plus one [`ATTEMPT_ERROR`] built from the last
/// `errors` entry, whose message [`MESSAGE_CAP`] bounds, and one [`ID`] for the receipt.
// rank: 1751
pub(crate) const JOB_STATUS: CoreClass = CoreClass {
    properties: &[],
    name: JOB_STATUS_NAME,
    doc: Some(&JOB_STATUS_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "state",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Enum(STATE_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_job_status_state",
            doc: Some(&JOB_STATUS_STATE_DOC),
        },
        CoreMethod {
            name: "attempts",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_job_status_attempts",
            doc: Some(&JOB_STATUS_ATTEMPTS_DOC),
        },
        CoreMethod {
            name: "maximumAttempts",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Uint,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_job_status_maximum_attempts",
            doc: Some(&JOB_STATUS_MAX_ATTEMPTS_DOC),
        },
        CoreMethod {
            name: "nextRunAt",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(crate::time::INSTANT_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_job_status_next_run_at",
            doc: Some(&JOB_STATUS_NEXT_RUN_AT_DOC),
        },
        CoreMethod {
            name: "failedAt",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(crate::time::INSTANT_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_job_status_failed_at",
            doc: Some(&JOB_STATUS_FAILED_AT_DOC),
        },
        CoreMethod {
            name: "lastError",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(ATTEMPT_ERROR_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_job_status_last_error",
            doc: Some(&JOB_STATUS_LAST_ERROR_DOC),
        },
        CoreMethod {
            name: "id",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(ID_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_job_status_id",
            doc: Some(&JOB_STATUS_ID_DOC),
        },
    ],
    slots: &[
        "state",
        "attempts",
        "maximumAttempts",
        "nextRunAt",
        "failedAt",
        "lastError",
        "id",
    ],
    constants: &[],
};

/// One failed attempt of a job, as `Core\Queue\JobStatus::lastError` returns it: the last entry
/// of the job's `errors` document.
///
/// **The message is `tainted`**, because a server or a client may have written part of it, as a
/// `Core\Mail\SendError`'s reply text is.
// rank: 1752
pub(crate) const ATTEMPT_ERROR: CoreClass = CoreClass {
    properties: &[],
    name: ATTEMPT_ERROR_NAME,
    doc: Some(&ATTEMPT_ERROR_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "errorClass",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Clean(
                "An error class name is the name of a class the program or `Core` declares.",
            ),
            symbol: "nvs_core_queue_attempt_error_error_class",
            doc: Some(&ATTEMPT_ERROR_CLASS_DOC),
        },
        CoreMethod {
            name: "message",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Source,
            symbol: "nvs_core_queue_attempt_error_message",
            doc: Some(&ATTEMPT_ERROR_MESSAGE_DOC),
        },
        CoreMethod {
            name: "startedAt",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(crate::time::INSTANT_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_attempt_error_started_at",
            doc: Some(&ATTEMPT_ERROR_STARTED_AT_DOC),
        },
        CoreMethod {
            name: "retryAfter",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Instance(crate::time::DURATION_NAME)),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_queue_attempt_error_retry_after",
            doc: Some(&ATTEMPT_ERROR_RETRY_AFTER_DOC),
        },
    ],
    slots: &["errorClass", "message", "startedAt", "retryAfter"],
    constants: &[],
};

/// `Core\Queue\JobStatus`'s class card — `rule:core-api/reference-card`.
const JOB_STATUS_CARD: ClassDoc = ClassDoc {
    short: "What `Core\\Queue::status` returns for one job, and what `Core\\Queue::jobs` returns \
            for each job. All values are read at the same moment. Each value is a method, so you \
            write `$status->state()`.",
};

/// `Core\Queue\JobStatus::id`'s reference card.
const JOB_STATUS_ID_DOC: MethodDoc = MethodDoc {
    short: "The id of the job. It is the same id that `push` returned for the job.",
    params: &[],
    ret: "A `Core\\Queue\\Id`. You can pass it to `status`, `cancel`, `delete` or `retry`.",
    errors: &[],
};

/// `Core\Queue\JobStatus::state`'s reference card.
const JOB_STATUS_STATE_DOC: MethodDoc = MethodDoc {
    short: "The state of the job.",
    params: &[],
    ret: "A `Core\\Queue\\State` case: `Pending`, `Claimed`, `Succeeded`, `Dead` or `Cancelled`.",
    errors: &[],
};

/// `Core\Queue\JobStatus::attempts`'s reference card.
const JOB_STATUS_ATTEMPTS_DOC: MethodDoc = MethodDoc {
    short: "The number of times a worker started the job.",
    params: &[],
    ret: "A `uint`. It is `0` for a job that no worker has started yet.",
    errors: &[],
};

/// `Core\Queue\JobStatus::maximumAttempts`'s reference card.
const JOB_STATUS_MAX_ATTEMPTS_DOC: MethodDoc = MethodDoc {
    short: "The number of attempts the job may use, from `push`'s `maximumAttempts` option or \
            `[queue] max_attempts`.",
    params: &[],
    ret: "A `uint`. When `attempts()` reaches it after a failure, the job is `Dead`.",
    errors: &[],
};

/// `Core\Queue\JobStatus::nextRunAt`'s reference card.
const JOB_STATUS_NEXT_RUN_AT_DOC: MethodDoc = MethodDoc {
    short: "The earliest time a worker may start the job.",
    params: &[],
    ret: "A `Core\\Time\\Instant` while the job is `Pending`. After a failed attempt, it is the \
          time of the next try. In every other state, the result is `null`.",
    errors: &[],
};

/// `Core\Queue\JobStatus::failedAt`'s reference card.
const JOB_STATUS_FAILED_AT_DOC: MethodDoc = MethodDoc {
    short: "The time the job moved to the dead-letter table.",
    params: &[],
    ret: "A `Core\\Time\\Instant` while the job is `Dead`. In every other state, the result is \
          `null`.",
    errors: &[],
};

/// `Core\Queue\JobStatus::lastError`'s reference card.
const JOB_STATUS_LAST_ERROR_DOC: MethodDoc = MethodDoc {
    short: "The error of the last failed attempt.",
    params: &[],
    ret: "A `Core\\Queue\\AttemptError`, or `null` when no attempt has failed yet.",
    errors: &[],
};

/// `Core\Queue\AttemptError`'s class card — `rule:core-api/reference-card`.
const ATTEMPT_ERROR_CARD: ClassDoc = ClassDoc {
    short: "One failed attempt of a job, as `Core\\Queue\\JobStatus::lastError` returns it. It \
            has the class and the message of the error, when the attempt started, and how long \
            the queue waits before the next try.",
};

/// `Core\Queue\AttemptError::errorClass`'s reference card.
const ATTEMPT_ERROR_CLASS_DOC: MethodDoc = MethodDoc {
    short: "The name of the error class the job threw.",
    params: &[],
    ret: "A `string`, for example `Core\\Mail\\SendError`.",
    errors: &[],
};

/// `Core\Queue\AttemptError::message`'s reference card.
const ATTEMPT_ERROR_MESSAGE_DOC: MethodDoc = MethodDoc {
    short: "The message of the error. The queue keeps the first 1024 characters, and replaces \
            each control character, such as a line break, with `\u{FFFD}`.",
    params: &[],
    ret: "A `tainted string`. A server or a client may have written part of it, so escape it \
          before you show it on a page.",
    errors: &[],
};

/// `Core\Queue\AttemptError::startedAt`'s reference card.
const ATTEMPT_ERROR_STARTED_AT_DOC: MethodDoc = MethodDoc {
    short: "The time the failed attempt started.",
    params: &[],
    ret: "A `Core\\Time\\Instant`.",
    errors: &[],
};

/// `Core\Queue\AttemptError::retryAfter`'s reference card.
const ATTEMPT_ERROR_RETRY_AFTER_DOC: MethodDoc = MethodDoc {
    short: "The wait the error asked for before the next try. The queue waits at least this \
            long. `Core\\Mail\\SendError` and `Core\\Queue\\TryLater` give one.",
    params: &[],
    ret: "A `Core\\Time\\Duration`, or `null` when the error gave no wait.",
    errors: &[],
};

/// `rule:concurrency/claiming-is-one-statement` and
/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s job lifecycle, as
/// `Core\Queue\State`.
///
/// **`rule:concurrency/a-job-between-attempts-is-pending` is the home of the roster and of why
/// there is no `Failed`**; this is the home of what a
/// case *is* here, which is a stored number. Each case is a resting state of a row rather than an
/// event: a job whose `runAt` has not come round is `Pending`, because waiting for a worker and
/// waiting for a clock are one thing to everything that reads this column, and a case separating
/// them would be a distinction no claim statement makes. `Cancelled` is what a cancel *is* on a
/// table nobody polls twice — [`CANCEL_POSTGRES`] writes it in place of `Pending`, and every claim statement
/// reads `Pending`, so a job leaves the queue by changing one column.
///
/// **The values are declaration ordinals and mean nothing else**, as they are for every enum here
/// ([`CoreEnum::cases`]' rule) — but these ones are additionally *stored*: the jobs table writes
/// this ordinal in its `state` column, so the enum and the column are one representation and not
/// two, and each case's number is part of the schema `nvs queue migrate` will create. Renumbering
/// one is therefore a migration and not an edit. `queue_statements_agree_with_the_state_enum` pins
/// them for that reason: [`PENDING`] and the ordinals written inside [`INSERT_POSTGRES`] and [`STATUS_POSTGRES`] are
/// uses of this table that no `const` can reach.
pub(crate) const STATE: CoreEnum = CoreEnum {
    name: STATE_NAME,
    cases: &[
        ("Pending", 0),
        ("Claimed", 1),
        ("Succeeded", 2),
        ("Dead", 3),
        ("Cancelled", 4),
    ],
    doc: Some(&STATE_DOC),
};

/// [`STATE`]'s reference card — `rule:core-api/reference-card`.
const STATE_DOC: EnumDoc = EnumDoc {
    short: "The state of a background job, as `Core\\Queue\\JobStatus::state` returns it. There are \
            five states and no `Failed` state. After a failed attempt, the job goes back to \
            `Pending`, or it is `Dead`.",
    cases: &[
        CaseDoc {
            name: "Pending",
            desc: "The job waits for a worker (the part of the server that runs queued jobs). This \
                   includes jobs whose `runAt` time is still in the future, and jobs that wait \
                   between two attempts.",
        },
        CaseDoc {
            name: "Claimed",
            desc: "A worker is running the job. If that worker stops, the job goes back to \
                   `Pending` after the time in the setting `[queue] visibility`. The default is 5 \
                   minutes.",
        },
        CaseDoc {
            name: "Succeeded",
            desc: "The job ran without an error. A job can run more than once, so this means the \
                   work happened at least once. It does not mean the work happened exactly once.",
        },
        CaseDoc {
            name: "Dead",
            desc: "The job failed and does not run again. This happens when its last attempt \
                   fails, or at once after it threw `Core\\Queue\\GiveUp`. A \
                   `Core\\Mail\\SendError` whose `$kind` is not `TryLater` also makes the job \
                   `Dead` at once. The job is now in \
                   the dead-letter table, which keeps its data and the errors of its \
                   newest 100 failed attempts. The job is deleted only when you call \
                   `Core\\Queue::purge` or `Core\\Queue::delete`.",
        },
        CaseDoc {
            name: "Cancelled",
            desc: "`cancel` removed the job while it was `Pending`, so no worker runs it. The job \
                   may have had failed attempts before that. `cancel` does not change a job that \
                   a worker is running.",
        },
    ],
};

/// Milliseconds since the epoch, now.
///
/// Saturating rather than fallible: a clock before 1970 is not a condition an enqueue should refuse
/// over, and the row it would write is `run_at` in the past, which means *claimable immediately* —
/// the same answer the caller asked for.
#[must_use]
pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

/// One of a `Core\Time\Instant`'s two slots as a number, whichever integer tag it carries.
///
/// The slots are written by [`crate::time`] and read here, and this tolerates either tag rather than
/// asserting one, because which of `int` and `uint` a component is held under is that module's
/// business and not a fact this one should pin from outside.
fn units_of(value: Value) -> Option<i64> {
    value
        .as_int()
        .or_else(|| value.as_uint().and_then(|held| i64::try_from(held).ok()))
}

/// `{ runAt: … }` as epoch milliseconds, or `None` for the call that left it out.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot that is not an integer, which the class's own layout rules out.
fn run_at_of(args: &[Value]) -> Result<Option<i64>, Fault> {
    if matches!(args[RUN_AT_ARG].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    let receiver = crate::instance::receiver(args[RUN_AT_ARG], &crate::time::INSTANT, "push")?;
    let seconds = units_of(crate::instance::slot(
        receiver,
        crate::time::INSTANT_SECONDS_SLOT,
    ));
    let nanos = units_of(crate::instance::slot(
        receiver,
        crate::time::INSTANT_NANOS_SLOT,
    ));
    let (Some(seconds), Some(nanos)) = (seconds, nanos) else {
        return Err(Fault::fatal(format!(
            "{PUSH}: `runAt` is a `Core\\Time\\Instant` whose components are not both integers"
        )));
    };
    // Milliseconds, so the row is one column and every backend reads it the same way — the module
    // doc owns why an instant is a `bigint` here at all. Saturating at both ends, since an instant
    // far enough out to overflow is one no worker will ever reach either way.
    Ok(Some(
        seconds
            .saturating_mul(1_000)
            .saturating_add(nanos / 1_000_000),
    ))
}

/// The base delay a `push` that wrote no `{ backoff: … }` agreed to, in milliseconds.
///
/// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` asks for exponential backoff
/// with jitter and a cap and names no number, and the `[queue]` block has no key for one — the
/// base is a property of the *job*, which is why `rule:concurrency/queue-members` puts it on
/// `push`'s options shape beside
/// `maximumAttempts` and not in the deployment's block. So the default lives here, and it is not
/// nothing: [`schema`]'s `backoff_ms` is `not null`, so there is no row that means "retry at
/// once", and a job whose first attempt failed against a database or an endpoint would otherwise
/// make its second one at the same instant. One second is long enough for that not to be a second
/// failure of the same outage and short enough to be invisible on a queue that is merely busy.
const DEFAULT_BACKOFF_MS: i64 = 1_000;

/// `{ backoff: … }` as milliseconds, or [`DEFAULT_BACKOFF_MS`] for the call that left it out.
///
/// # Errors
///
/// A thrown `LogicError` for a negative duration — a backoff that runs the next attempt before the
/// one that failed.
fn backoff_of(args: &[Value]) -> Result<i64, Fault> {
    if matches!(args[BACKOFF_ARG].tag(), Some(Tag::Null)) {
        return Ok(DEFAULT_BACKOFF_MS);
    }
    let nanos = crate::time::nanos_of(args, BACKOFF_ARG, "push")?;
    if nanos < 0 {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!("{PUSH}: `backoff` cannot be negative, and this one is {nanos}ns"),
        ));
    }
    Ok(nanos / 1_000_000)
}

/// `{ maximumAttempts: … }`, or the `[queue] max_attempts` the operator configured.
///
/// # Errors
///
/// A thrown `LogicError` for `0`. The configured value cannot be `0` — `nvs_config::queue` refuses
/// one at boot as `E0617` — so this only ever fires for a call site that wrote it.
fn max_attempts_of(args: &[Value], configured: u32) -> Result<u32, Fault> {
    if matches!(args[MAX_ATTEMPTS_ARG].tag(), Some(Tag::Null)) {
        return Ok(configured);
    }
    let written = args[MAX_ATTEMPTS_ARG].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "{PUSH}: expected a `uint` for `maximumAttempts`, got tag {}",
            args[MAX_ATTEMPTS_ARG].tag_byte()
        ))
    })?;
    if written == 0 {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{PUSH}: `maximumAttempts` of 0 asks for a job that is dead-lettered by the enqueue \
                 that created it. A job needs at least one attempt"
            ),
        ));
    }
    Ok(u32::try_from(written).unwrap_or(u32::MAX))
}

/// The `[limits]` keys [`limits_recorded`] records, which are the `Runtime` half of that block
/// something enforces.
///
/// `max_tasks` is `Runtime` too, and `push`'s bag has no option for it ([`LIMIT_OPTIONS`]), so a
/// job's tree runs under the `max_tasks` the worker's own configuration states, and a row naming it
/// is refused. The reserves and the recursion ceiling are `System`, which a request may not set and
/// so a narrowing may not carry.
const RECORDED_LIMITS: &[&str] = &["memory", "cpu_time", "wall_time", "max_output"];

/// The capability names the enqueuing context may still ask for, as the JSON array the row's
/// `grants` column holds — `None` for a context no spawn narrowed.
///
/// **The narrowing, and not an enumeration of what the context holds.**
/// `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue` has a job's grants narrowed
/// from the enqueuing context's and never widened, and a name list is what narrows: applied over
/// the configuration the worker's own context carries, it can only ever subtract, exactly as
/// `spawn script`'s `grants:` does (`rule:security/isolate-shares-nothing`). A list of
/// capabilities read *out* of one configuration and applied against another would carry none of
/// the scopes that made them safe — `fs.read` recorded off a request granted one directory, and
/// applied where the file grants two, is the widening this member exists to refuse. So `None` is a
/// job held to the deployment's own grants, which is the ceiling a narrowing sits under.
fn grants_recorded(kept: Option<&[nvs_config::capability::Cap]>) -> Option<String> {
    let names = kept?
        .iter()
        .map(|cap| serde_json::Value::from(cap.name()))
        .collect();
    Some(serde_json::Value::Array(names).to_string())
}

/// Why a written `grants:` stopped [`grant_written`], and the name that stopped it.
///
/// Two answers rather than one, because they are two different mistakes and the caller throws them
/// as two classes. A name no capability has is a misspelling — the narrowing the program asked for
/// and did not get, which is what `nvs_types::expr::isolate` refuses a misspelled `limits:` key
/// for — and a name this request does not hold is the widening
/// `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue` exists to refuse.
#[derive(Debug, PartialEq, Eq)]
enum GrantRefused<'a> {
    /// A name no [`nvs_config::Cap`] spells.
    Unknown(&'a str),
    /// A capability the enqueuing request does not itself hold.
    NotHeld(&'a str),
}

/// The capability a name in a written `grants:` is, or the reason the name must be refused instead
/// of recorded.
///
/// **Every name is checked against what the request itself holds**, which is
/// `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue` read in the one direction it
/// goes: a job's grants come *from* the enqueuing request, so a name that request cannot ask for is
/// not a narrowing of anything and the row never carries it. `held` is
/// [`nvs_runtime::capability::granted`]'s own question, which is the door
/// `rule:security/capability-check-at-the-door` names rather than a second reading of the same
/// configuration.
///
/// **It is asked unscoped**, because the scopes a job will use are not known here and a request
/// holding a capability for no scope at all has none of it to pass on. The narrowing the worker
/// applies is a name list over its own configuration ([`grants_recorded`] says why it cannot be
/// anything else), so a scope recorded here would be a scope applied against the wrong tree.
///
/// The written list replaces the context's own in [`grants_recorded`] rather than joining it, and is
/// still a narrowing: every name in it has just been shown to be one the request holds.
fn grant_written<'a>(
    name: &'a str,
    held: &dyn Fn(nvs_config::Cap) -> bool,
) -> Result<nvs_config::Cap, GrantRefused<'a>> {
    let cap = nvs_config::Cap::parse(name).ok_or(GrantRefused::Unknown(name))?;
    if held(cap) {
        Ok(cap)
    } else {
        Err(GrantRefused::NotHeld(name))
    }
}

/// `{ grants: … }` as the row's column: the call site's list where it wrote one, the enqueuing
/// context's own narrowing ([`grants_recorded`]) where it did not.
///
/// Each capability is recorded once, in the order the list first names it. **What it spends:** a
/// `Vec` never longer than `Cap::ALL`, however long the list is, and no copy of a name.
///
/// # Errors
///
/// A thrown `RuntimeError` for a capability this request does not hold, which is a denial and
/// catchable for `rule:security/denial-is-a-runtime-error`'s reason; and a `LogicError` for a name
/// no capability has, which is a mistake in the program rather than a verdict on the world.
fn grants_of(ctx: &nvs_runtime::Ctx, args: &[Value]) -> Result<Option<String>, Fault> {
    if matches!(args[GRANTS_ARG].tag(), Some(Tag::Null)) {
        return Ok(grants_recorded(ctx.grant_filter()));
    }
    // Unreachable from source: the row types this option `array<string>`, so anything else is
    // refused at `E0401` first — [`max_attempts_of`]'s guard states the same judgement.
    let written = args[GRANTS_ARG].array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{PUSH}: expected an `array<string>` for `grants`, got tag {}",
            args[GRANTS_ARG].tag_byte()
        ))
    })?;
    let held = |cap: nvs_config::Cap| {
        nvs_runtime::capability::granted(ctx, cap, nvs_config::capability::Scope::Unscoped)
    };
    let mut kept: Vec<nvs_config::Cap> = Vec::new();
    for value in crate::str::Elements::of(written) {
        let name = value.as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "{PUSH}: expected a `string` capability name in `grants`, got tag {}",
                value.tag_byte()
            ))
        })?;
        let cap = grant_written(name, &held).map_err(grant_refused)?;
        if !kept.contains(&cap) {
            kept.push(cap);
        }
    }
    Ok(grants_recorded(Some(&kept)))
}

/// The error `push` throws for a name in `grants` that [`grant_written`] refused.
fn grant_refused(refused: GrantRefused<'_>) -> Fault {
    match refused {
        GrantRefused::Unknown(name) => Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{PUSH}: `grants` names `{name}`, which is no capability — the spelling is the one \
                 `nvs.toml` grants it under, and a name nothing grants narrows nothing",
                name = nvs_runtime::quoted(name)
            ),
        ),
        GrantRefused::NotHeld(name) => Fault::thrown(format!(
            "{PUSH}: `grants` names `{name}`, which this request does not hold — a job's grants \
             are narrowed from the request that enqueued it and never widened\nhelp: grant it in \
             nvs.toml under `{}`, or drop it from `grants`",
            nvs_config::Cap::parse(name).map_or_else(
                || format!("[capabilities.{name}]"),
                |cap| cap.header("capabilities")
            )
        )),
    }
}

/// The `limits` column for a call site that wrote at least one ceiling: the enqueuing request's own
/// configuration with each written value set on a copy of it, read back by [`limits_recorded`].
///
/// **`nvs_config::Request::set` is the check, and no second one is written here.** It is what
/// parses the quantity and bounds it by `[limits.hard]` — the block an operator alone may write —
/// so a ceiling written at a call site is judged by the same reader that judges `Core\Config::set`
/// and the same one the worker sets the column back through; its own module doc is the whole list
/// of what it refuses. A comparison of this value against the one in force would be a second parser
/// for sizes and durations, which is what recording the written words rather than the resolved
/// numbers exists to avoid — and it would refuse a job the request could have run itself, since
/// `[limits]` is `Runtime` and a request may already set its own ceilings either way under the hard
/// bound.
///
/// Each entry is the option's name, the directive it writes and the text the call site wrote. The
/// answer for a value `set` refuses is that option and that text, which is the whole of what the
/// refusal prints.
///
/// **What it spends:** one [`nvs_config::Request`] clone per push that wrote a ceiling — an `Arc`
/// bump and a copy of whatever this request had set for itself — released once the column is built.
fn limits_narrowed<'a>(
    config: &nvs_config::Request,
    written: &[(&'a str, &'a str, &'a str)],
) -> Result<Option<String>, (&'a str, &'a str)> {
    let mut narrowed = config.clone();
    for &(option, key, value) in written {
        if !narrowed.set(key, value) {
            return Err((option, value));
        }
    }
    Ok(limits_recorded(Some(&narrowed)))
}

/// The four [`LIMIT_OPTIONS`] as the row's `limits` column: the request's own ceilings narrowed by
/// what the call site wrote, [`limits_recorded`]'s plain reading of them where it wrote nothing.
///
/// # Errors
///
/// A thrown `LogicError` for a value [`limits_narrowed`] could not set, and for a written ceiling
/// on a context carrying no configuration at all — which is the same refusal with nothing to set it
/// on.
fn limits_of(ctx: &nvs_runtime::Ctx, args: &[Value]) -> Result<Option<String>, Fault> {
    let written: Vec<(&str, &str, &str)> = LIMIT_OPTIONS
        .iter()
        .enumerate()
        .filter_map(|(at, (option, key))| {
            args[LIMITS_ARG + at]
                .as_text()
                .map(|value| (*option, *key, value))
        })
        .collect();
    if written.is_empty() {
        return Ok(limits_recorded(ctx.config()));
    }
    let Some(config) = ctx.config() else {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{PUSH}: `{}` sets a ceiling, and this context carries no configuration to set one \
                 on",
                written[0].0
            ),
        ));
    };
    limits_narrowed(config, &written).map_err(|(option, value)| {
        Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{PUSH}: `{option}` of `{value}` is not a ceiling this request may set, so it is \
                 not one it may hand a job\nhelp: `[limits.hard]` is what bounds it",
                value = nvs_runtime::quoted(value)
            ),
        )
    })
}

/// The `[limits]` keys in force on the enqueuing context and the text each is written as, as the
/// JSON object the row's `limits` column holds — `None` for a context under no cap at all.
///
/// **Text, through the reader `Core\Config::get` already is.** A sub-cap crosses to an isolate in
/// the spelling `nvs.toml` writes the same directive in ([`nvs_runtime::host::Narrowing`]), and
/// `nvs_config::Request::set` is what refuses a value wider than the one in force — so a row
/// carrying the written words is applied by the same one reader that applies a spawn site's
/// `limits:`, and no quantity is rendered, parsed or carved into a reserve twice on the way. The
/// context's own resolved ceilings are the wrong number to record for the same reason they are the
/// wrong number to carry: `Ctx::memory_limit` is `[limits] memory` less the tier-1 handler's
/// reserve, and recording it would narrow every job by that slice again.
fn limits_recorded(config: Option<&nvs_config::Request>) -> Option<String> {
    let config = config?;
    let mut written = serde_json::Map::new();
    for key in RECORDED_LIMITS {
        if let Some(value) = config.get(key) {
            written.insert((*key).to_owned(), serde_json::Value::from(value));
        }
    }
    (!written.is_empty()).then(|| serde_json::Value::Object(written).to_string())
}

/// The row's `grants` and `limits` columns as the narrowing the isolate running the job is built
/// with — [`grants_recorded`] and [`limits_recorded`] read back — and `None` for a pair that is not
/// the shape they write.
///
/// **`None` is a refusal and not an empty narrowing**, which is the whole security content of this
/// direction. `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue` has the job run
/// under what the enqueuing context had narrowed itself to, so a column this cannot read is a
/// narrowing that would be silently dropped — and a dropped narrowing runs the job at the
/// deployment's own ceiling, handing it the authority the request meant to give up. The caller
/// reports it as a failed attempt instead, which the bound on attempts already covers. A column
/// that is *null* is a different answer: that context narrowed that half of nothing, and the
/// ceiling is where it belongs.
///
/// **A key outside [`RECORDED_LIMITS`] is refused for the same reason**, rather than skipped: the
/// enqueue writes those keys and no others, so a key here is a value some other writer put on the
/// row, and reading the rest of the object around it is reading a narrowing this runtime does not
/// understand. The pairs come back in that constant's order, which is an order rather than the
/// object's because each key sets a different directive and `nvs_config::Request::set` takes them
/// one at a time.
///
/// **What it spends**: one short `Vec` per claimed job, released once the child's context is built,
/// which is what [`nvs_runtime::host::Narrowing`] already costs a `spawn script` that wrote an
/// option.
#[must_use]
pub fn narrowing(
    grants: Option<&str>,
    limits: Option<&str>,
) -> Option<nvs_runtime::host::Narrowing> {
    let kept = match grants {
        None => None,
        Some(text) => {
            let parsed: serde_json::Value = serde_json::from_str(text).ok()?;
            let serde_json::Value::Array(names) = parsed else {
                return None;
            };
            Some(
                names
                    .iter()
                    .map(|name| name.as_str().map(str::to_owned))
                    .collect::<Option<Vec<String>>>()?,
            )
        }
    };
    let mut written = Vec::new();
    if let Some(text) = limits {
        let parsed: serde_json::Value = serde_json::from_str(text).ok()?;
        let serde_json::Value::Object(keys) = parsed else {
            return None;
        };
        for key in RECORDED_LIMITS {
            if let Some(value) = keys.get(*key) {
                written.push(((*key).to_owned(), value.as_str()?.to_owned()));
            }
        }
        if written.len() != keys.len() {
            return None;
        }
    }
    Some(nvs_runtime::host::Narrowing {
        limits: written,
        grants: kept,
    })
}

/// `{ arguments: … }` as the JSON the row holds, or `None` for a payload that was not given.
///
/// Two tags mean `None` and they are two different requests that arrive at the same place: an
/// omitted `arguments` is the never-written marker
/// (`rule:core-api/a-nullable-field-omits-as-the-never-written-marker`) and a written `{ arguments: null }`
/// is `rule:core-api/a-written-null-removes`'s removal, which for this option is the payload
/// itself. The distinction the marker buys is spent by `Core\Uri::with`, not here; what it buys
/// here is that the row can be declared `mixed` at all.
///
/// [`crate::json`]'s own encoder and not a second one, so a `float` or a nested array is spelled in
/// a job's payload exactly as `Core\Json::encode` spells it — the same reason that type is
/// `pub(crate)` for [`crate::log`].
///
/// # Errors
///
/// A thrown `RuntimeError` for a payload JSON cannot hold, which is what the encoder refuses: an
/// infinite `float`, or nesting past its depth bound. A thrown `LogicError` for a payload with a
/// class value at any depth, in an array, an anonymous object or a property of an object
/// ([`crate::json::stored`]). A job would read that value back as a `string`.
fn payload_of(ctx: &mut nvs_runtime::Ctx, args: &[Value]) -> Result<Option<String>, Fault> {
    if matches!(args[ARGS_ARG].tag(), Some(Tag::Null | Tag::Unset)) {
        return Ok(None);
    }
    let class_refused = format!(
        "{PUSH}: `arguments` cannot be stored: it contains a class. Convert it with `as string`"
    );
    crate::json::stored(ctx, args[ARGS_ARG], class_refused, |refused| {
        Fault::thrown(format!("{PUSH}: `arguments` cannot be stored: {refused}"))
    })
    .map(Some)
}

/// The other half of [`payload_of`]: the `args` column of a claimed row, as the value the job's
/// isolate is handed.
///
/// **One reference is handed over**, which is exactly what [`nvs_host::Isolate::new`] consumes, so
/// the caller passes this straight into the isolate and owes no release on the ordinary path.
///
/// `None` for a document that does not parse. That cannot be a row this module wrote — the encoder
/// above produces one document per row and the column is written by nothing else — so it is a row
/// some other writer put in the table, and a job whose payload is not the payload it was enqueued
/// with is not run with a guess at what was meant. The depth bound is
/// [`crate::json::STORED_MAX_DEPTH_U32`], the one the encoder refused past, so every payload
/// `push` stored is read back.
///
/// `pub` because the worker that runs a claimed job lives in `nvs-cli` — the crate that owns the
/// scheduler a worker is a task on — while the payload's encoding is this module's, and a column's
/// two halves belong beside each other.
#[must_use]
pub fn payload(text: &str) -> Option<Value> {
    crate::json::read(text, crate::json::STORED_MAX_DEPTH_U32).ok()
}

/// The `[queue]` block this deployment resolved at boot, and the bounds it carries.
///
/// One reading of the `[queue]` block for every member that needs it, for the reason
/// [`crate::db::open_named`] is one reading of `[db.<name>]`: what `[queue] connection` names is a
/// single question, and a second answer to it here would be a second place for it to be answered
/// differently.
///
/// # Errors
///
/// A thrown `RuntimeError` for a deployment that configures no `[queue]` block at all, which is a
/// real tree and not a broken one — a deployment says it runs no jobs by leaving the block out. A
/// [`Fault::fatal`] for a block that does not resolve here, because `nvs_config::resolve` ran this
/// same pass at boot and a tree that failed it never started a request; reaching that arm means the
/// two passes disagree, which is this crate's bug rather than anything a program can catch.
fn configured_queue(
    ctx: &mut nvs_runtime::Ctx,
    member: &str,
) -> Result<nvs_config::queue::QueueBounds, Fault> {
    // The snapshot is cloned rather than borrowed for `Core\Db::connect`'s reason: the tree, the
    // bounds read out of it and the `ctx` that files the connection are all live at once. It is an
    // `Arc` shared by every request on the core, so the clone is one refcount.
    let snapshot = ctx
        .config()
        .map(|config| std::sync::Arc::clone(config.snapshot()))
        .ok_or_else(|| {
            Fault::thrown(format!(
                "{member}: this program is running with no configuration at all, so there is no \
                 `[queue]` block to say which database a job would live in"
            ))
        })?;
    nvs_config::queue::queue_for(&snapshot.config, &BTreeMap::new())
        .map_err(|_| {
            Fault::fatal(format!(
                "{member}: the `[queue]` block did not resolve here, and boot accepted it"
            ))
        })?
        .ok_or_else(|| {
            Fault::thrown(format!(
                "{member}: this deployment writes no `[queue]` block, so nothing names the \
                 database a job would live in. Add a `[queue]` block to `nvs.toml` and set its \
                 `connection` field"
            ))
        })
}

/// The most copies of one name that a member of `Core\Queue` has at once: its own, the bytes the
/// wire drivers borrow, the values SQLite binds, which have it up to three times, and the text of
/// an error.
const COPIES_OF_A_NAME: usize = 6;

/// Asks the request's memory limit for every copy a member makes of `names`: a queue, a script, a
/// key, a tag or a token, each as long as the program or a visitor wrote it.
///
/// Each member calls this before its first copy, so a refused call opens no connection and sends no
/// statement. A value that is no text counts nothing. **Cost:** one addition per name.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s.
fn afford_names(names: &[Value], member: &str) -> Result<(), Fault> {
    let bytes = names.iter().fold(0usize, |bytes, name| {
        bytes.saturating_add(name.as_text().map_or(0, str::len))
    });
    nvs_runtime::affordable(Some(bytes.saturating_mul(COPIES_OF_A_NAME)), member).map(drop)
}

/// The row and the queue one `Core\Queue\Id` names.
///
/// # Errors
///
/// A [`Fault::fatal`] for a value that is not an id, or whose slots hold the wrong tags: both slots
/// are written by [`nvs_core_queue_push`] and by nothing else, so either is a paste error in this
/// crate rather than anything a program can produce — `Core\Db`'s `connection_of` states the same
/// reading of the identical pair. [`afford_names`]'s for an id whose copies do not fit in the
/// request's memory limit.
fn job_of(value: Value, member: &str) -> Result<(u64, String, String), Fault> {
    let held = value.obj_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{member}: expected a `{ID_NAME}`, got tag {}",
            value.tag_byte()
        ))
    })?;
    let id = crate::instance::slot(held, ID_AT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{member}: expected {:?} in the `{ID_SLOT}` slot of a `{ID_NAME}`",
                Tag::Uint
            ))
        })?;
    let names = [ID_QUEUE_AT, ID_TOKEN_AT].map(|at| crate::instance::slot(held, at));
    afford_names(&names, member)?;
    let queue = crate::instance::slot(held, ID_QUEUE_AT)
        .as_text()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{member}: expected text in the `{ID_QUEUE_SLOT}` slot of a `{ID_NAME}`"
            ))
        })?
        .to_owned();
    let token = crate::instance::slot(held, ID_TOKEN_AT)
        .as_text()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{member}: expected text in the `{ID_TOKEN_SLOT}` slot of a `{ID_NAME}`"
            ))
        })?
        .to_owned();
    Ok((id, queue, token))
}

/// The text `$id->format()` writes for `value`, or `None` when `value` is not a
/// `Core\Queue\Id`. [`crate::uri::parses_text`] reads it, so a link writes the
/// id without a call through the program's method table.
///
/// # Errors
///
/// [`job_of`]'s fatal for an id whose slots hold the wrong tags.
pub(crate) fn id_format_text(value: Value) -> Result<Option<String>, Fault> {
    if !crate::instance::is_instance(value, &ID) {
        return Ok(None);
    }
    let (id, queue, token) = job_of(value, "Core\\Queue\\Id::format")?;
    Ok(Some(id_text(id, &queue, &token)))
}

/// How many base64url characters a token's [`TOKEN_BYTES`] take with no padding.
const ID_TOKEN_CHARS: usize = (TOKEN_BYTES * 4).div_ceil(3);

/// The most bytes a queue name can take: [`KEY_WIDTH`] characters of at most four UTF-8 bytes
/// each, which is what the `queue` column admits on every backend.
const QUEUE_NAME_BYTES: usize = 4 * KEY_WIDTH as usize;

/// The longest string [`id_text`] writes: a `u64` in decimal, a dot, the token, a dot, and the
/// longest queue name in base64url. [`read_id`] throws on anything longer before it decodes a
/// byte, so a client cannot make a parse read more than this.
const ID_TEXT_MAX: usize = 20 + 1 + ID_TOKEN_CHARS + 1 + (QUEUE_NAME_BYTES * 4).div_ceil(3);

/// One `Core\Queue\Id` as the string `toString` writes (`rule:concurrency/queue-members`).
///
/// **The format is `<row number>.<token>.<queue>`, and only [`read_id`] reads it.** The row number
/// is decimal, the token is its 16 bytes as 22 base64url characters, and the queue name is its UTF-8
/// bytes as base64url, all with no padding. Every character is in `[A-Za-z0-9._-]`, so the string
/// goes into a URL, a header, a cookie or JSON with no escaping, and the dots cannot be confused
/// with anything base64url writes.
///
/// A token that is not 32 hex digits is a job written before the `token` column, whose slot is
/// empty. It renders as sixteen zero bytes, and that token matches no row a `push` wrote, so the
/// string reads back as an Id that finds no job — which is what the empty token already did.
fn id_text(id: u64, queue: &str, token: &str) -> String {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let raw = token_bytes(token).unwrap_or([0; TOKEN_BYTES]);
    format!(
        "{id}.{}.{}",
        URL_SAFE_NO_PAD.encode(raw),
        URL_SAFE_NO_PAD.encode(queue.as_bytes())
    )
}

/// The [`TOKEN_BYTES`] bytes [`token_text`] wrote as `hex`, or `None` for any other text.
fn token_bytes(hex: &str) -> Option<[u8; TOKEN_BYTES]> {
    let digits = hex.as_bytes();
    if digits.len() != 2 * TOKEN_BYTES {
        return None;
    }
    let nibble = |digit: u8| match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    };
    let mut raw = [0_u8; TOKEN_BYTES];
    for (byte, [high, low]) in raw.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = (nibble(*high)? << 4) | nibble(*low)?;
    }
    Some(raw)
}

/// The row number, the queue and the token's hex text that one [`id_text`] string names, or the
/// reason it names none.
///
/// **The checks run in order: the length, the characters, then the three parts.** The length comes
/// first, so a string of a million characters costs one comparison. Each part has exactly one
/// written form: the row number has no sign and no leading zero, and the base64url decoder refuses
/// trailing bits, so two different strings never read as one Id. The reason quotes none of the
/// string, because a real Id is a bearer value and a log should not keep it.
fn read_id(text: &str) -> Result<(u64, String, String), &'static str> {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    if text.len() > ID_TEXT_MAX {
        return Err("it is longer than any job id");
    }
    if !text
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        return Err("it has a character that no job id has");
    }
    let mut parts = text.split('.');
    let (Some(row), Some(token), Some(queue), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("it does not have three parts joined by dots");
    };
    let canonical_row = !row.is_empty()
        && row.bytes().all(|byte| byte.is_ascii_digit())
        && (row == "0" || !row.starts_with('0'));
    let id = canonical_row
        .then(|| row.parse::<u64>().ok())
        .flatten()
        .ok_or("its first part is not a row number")?;
    let raw: [u8; TOKEN_BYTES] = (token.len() == ID_TOKEN_CHARS)
        .then(|| URL_SAFE_NO_PAD.decode(token).ok())
        .flatten()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or("its second part is not a job token")?;
    let queue = URL_SAFE_NO_PAD
        .decode(queue)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or("its third part is not a queue name")?;
    Ok((id, queue, token_text(&raw)))
}

/// The text in argument slot 0, for `parse` and `tryParse`.
///
/// # Errors
///
/// A [`Fault::fatal`] for any other tag: the checker placed a `string` there, so anything else is a
/// runtime-contract violation.
fn id_text_arg<'a>(args: &'a [Value], member: &str) -> Result<&'a str, Fault> {
    args[0].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{ID_NAME}::{member} expected a `string`, got tag {}",
            args[0].tag_byte()
        ))
    })
}

/// A new `Core\Queue\Id` over the three slots [`read_id`] gave.
fn built_id((id, queue, token): (u64, String, String)) -> Value {
    crate::instance::build(
        &ID,
        [Value::uint(id), Value::text(&queue), Value::text(&token)],
    )
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue\Id::parse(string $s): Core\Queue\Id` — the Id [`id_text`] wrote, read back in a
    /// later request.
    ///
    /// **A well-formed string is all it checks.** Whether a job has this row number, queue and
    /// token is the statement's question, asked by `status`, `cancel` and `delete`, so a changed
    /// or guessed string gives an Id that finds no job, exactly as a deleted job's does.
    ///
    /// **What it spends:** at most [`ID_TEXT_MAX`] bytes read, and one Id.
    fn nvs_core_queue_id_parse(_ctx, args: [1]) {
        parse_id(id_text_arg(args, "parse")?).map(built_id)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue\Id::tryParse(string $s): ?Core\Queue\Id` — `rule:expressions/try-parse`:
    /// [`parse_id`] exactly, with `null` where `parse` throws.
    fn nvs_core_queue_id_try_parse(_ctx, args: [1]) {
        Ok(parse_id(id_text_arg(args, "tryParse")?).map_or_else(|_| Value::null(), built_id))
    }
}

/// `Core\Queue\Id::parse` over one text value, for a route or a command value typed
/// `Core\Queue\Id`. Those binding sites call a `parse` by its class name, and a `Core` class is
/// not in the program's class table, so [`crate::registry::core_parse`] calls this instead.
///
/// # Errors
///
/// What `parse` throws, or a [`Fault::fatal`] for a value that is not text.
pub(crate) fn parse_id_value(text: Value) -> Result<Value, Fault> {
    parse_id(id_text_arg(&[text], "parse")?).map(built_id)
}

/// `parse`'s whole answer for `text`: [`read_id`]'s slots, or the `RuntimeError` it throws.
///
/// # Errors
///
/// A [`Fault::thrown`] naming the reason and quoting none of `text`.
fn parse_id(text: &str) -> Result<(u64, String, String), Fault> {
    read_id(text).map_err(|reason| {
        Fault::thrown(format!(
            "{ID_NAME}::parse(): the string is not a job id, because {reason}. A job id is the \
             string that `toString` writes"
        ))
    })
}

nvs_runtime::nvs_helper! {
    /// `$id->toString(): string` — [`id_text`] over the receiver's three slots.
    ///
    /// Named `toString` so that it is the member `Stringable` declares (`rule:classes/stringable`),
    /// which is what makes `echo $id` and interpolation render an Id.
    ///
    /// **What it spends:** one string of at most [`ID_TEXT_MAX`] bytes per call, nothing cached.
    fn nvs_core_queue_id_to_string(_ctx, args: [1]) {
        let (id, queue, token) = job_of(args[0], "Core\\Queue\\Id::toString")?;
        Ok(Value::text(&id_text(id, &queue, &token)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$id->format(): string` — the text `parse` reads, which is
    /// [`nvs_core_queue_id_to_string`]'s text. It is the member `Parses`
    /// requires, and what `Core\Router::url` and `Core\Uri::buildQuery` write.
    ///
    /// **What it spends:** one string of at most [`ID_TEXT_MAX`] bytes per call, nothing cached.
    fn nvs_core_queue_id_format(_ctx, args: [1]) {
        let (id, queue, token) = job_of(args[0], "Core\\Queue\\Id::format")?;
        Ok(Value::text(&id_text(id, &queue, &token)))
    }
}

/// Whether `Core\Queue`'s four members run over a driver at all, which is this module's roster and
/// not `nvs-db`'s.
///
/// **It answers `true` for every driver, and that is a claim rather than a constant.** Every
/// statement the queue sends has a text in each of the four dialects ([`texts`]) and
/// [`queue_connection`] has an arm that sends each of them, so there is no backend `Core\Queue`
/// opens a connection to and then refuses; the wider question — can a statement be sent at all — is
/// `rule:core-classes/db-drivers-are-an-enum`'s and is answered one crate down.
///
/// **A predicate and not a `bool` constant**, because the roster is what a reader that cannot hold
/// a connection asks: `crates/nvs-stdlib/tests/queue.rs`'s leg gate is the one that does, and
/// `queue_runs_on_every_driver` beside it is what holds this answer to the seam. The match is
/// exhaustive for [`queue_connection`]'s reason — a sixth driver is a build failure here rather
/// than a silent `true` for a dialect nobody wrote.
#[must_use]
pub fn runs(driver: nvs_db::Driver) -> bool {
    match driver {
        nvs_db::Driver::Postgres
        | nvs_db::Driver::MySql
        | nvs_db::Driver::MariaDb
        | nvs_db::Driver::Sqlite
        | nvs_db::Driver::SqlServer => true,
    }
}

/// The queue's connection, as the send path the member's statements go out over.
///
/// **Four arms where the module has four dialects**, and one of them is a *binding* rather than a
/// spelling: the queue's statements are PostgreSQL's single texts, MySQL's — some of them
/// [`Split`]s — and T-SQL's, and SQLite runs the second set, [`STATUS_SQLITE`] and its siblings
/// being those constants aliased. What it does not share is how a value reaches the statement, and
/// [`Sent`] is where that is argued. The MySQL and MariaDB arm is [`crate::db::Framed`] for the
/// opposite reason, and that type's doc owns why a driver difference that is only the type of the
/// borrow is flattened at the call sites. [`runs`] is the same roster as a predicate, for the
/// readers that need to ask without holding a connection.
///
/// Every driver is spelled rather than left to a `_`, so a sixth arrives as a build failure here
/// instead of as a refusal written wherever the last session happened to leave one.
///
/// # Errors
///
/// A [`Fault::fatal`] for a key the request's own table does not hold: a connection a child task
/// returned, since handle keys are unique in the process.
fn queue_connection<'a>(
    ctx: &'a mut nvs_runtime::Ctx,
    key: u64,
    member: &str,
) -> Result<Queued<'a>, Fault> {
    let filed = ctx.open_connection_mut(key).ok_or_else(|| {
        Fault::fatal(format!(
            "`{member}` was called on a connection from another task. A connection works only \
             in the task that called `Core\\Db::connect`."
        ))
    })?;
    let connection = filed
        .as_any_mut()
        .downcast_mut::<nvs_db::Connection>()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{member}: the connection filed under the key {key} is not `nvs-db`'s"
            ))
        })?;
    Ok(queued_of(connection))
}

/// The queue's connection, borrowed as the driver whose dialect the member holds.
///
/// [`crate::db`]'s `filed_connection` one module over, and separate rather than shared because that
/// one narrows to the three transaction commands (`rule:core-classes/db-transactions`) and this one
/// to the queue's statements — the same downcast asked
/// two different questions.
enum Queued<'a> {
    /// [`INSERT_POSTGRES`], [`CLAIM_POSTGRES`] and [`DEAD_LETTER_POSTGRES`], each answering in one
    /// statement.
    Postgres(&'a mut nvs_db::PgConn),
    /// [`INSERT_MYSQL`], [`CLAIM_MYSQL`] and [`DEAD_LETTER_MYSQL`], each a [`Split`] the caller
    /// runs inside one transaction — and MariaDB runs every one of them unchanged.
    Framed(crate::db::Framed<'a>),
    /// The same texts, and a different way of reaching them: [`INSERT_SQLITE`] is its own literal,
    /// [`STATUS_SQLITE`] and the rest are MySQL's aliased, and every one of them binds owned
    /// [`nvs_db::SqliteValue`]s rather than encoded octets ([`Sent`]). The [`Split`]s among them run
    /// inside the immediate transaction `rule:concurrency/claiming-is-one-statement` names.
    Sqlite(&'a mut nvs_db::SqliteConn),
    /// [`INSERT_SQLSERVER`], [`STATUS_SQLSERVER`] and the rest of the queue's T-SQL, binding the
    /// array PostgreSQL binds: a `@pN` carries its own number, so a value the text reads twice goes
    /// out once, where a `?` is a position and cannot. What this dialect has instead of a
    /// data-modifying common table expression is a transaction, so the two [`Split`]s among its
    /// texts — the enqueue's dedupe read and [`DELETE_SQLSERVER`] — run inside one.
    SqlServer(&'a mut nvs_db::TdsConn),
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue::push(string $script, {…}): Queue\Id` — `rule:concurrency/queue-members` and `rule:concurrency/enqueue-commits-with-your-write`.
    ///
    /// **The order of the work is the point, not an accident of writing.** Every argument is read
    /// and judged before the connection is reached, so a call that wrote `maximumAttempts: 0` refuses
    /// without opening anything — the same ordering `Core\Db::connect` states between its options
    /// and its grant, and for the same reason: a refusal about the caller's own arguments should
    /// not depend on whether a database was reachable.
    ///
    /// **The connection is reached through the memo first**, which is the whole of
    /// `rule:concurrency/enqueue-commits-with-your-write`. If this request has already opened
    /// `[queue] connection` — because it is the application's own database, which
    /// `rule:core-classes/queue-storage-is-a-table` calls the recommended configuration — then this
    /// insert runs on that connection, inside whatever transaction it is in, and commits with it.
    /// If it has not, the insert is its own committed statement, and the rule says exactly that.
    ///
    /// **What it spends:** one statement, plus the connection if the request had not already opened
    /// one — which is then held for the rest of the request like any other, and pooled after it.
    ///
    /// A recorded request files one `queue` event for the call
    /// (`rule:observability/trace-events-carry-a-kind`), with the queue, the job's script and its
    /// delay, and never the job's arguments.
    fn nvs_core_queue_push(ctx, args: [13]) {
        let pushed = Cell::new(Outcome::default());
        crate::site::watched_with(
            ctx,
            Value::null(),
            TraceKind::Queue,
            PUSH,
            None,
            |ctx| push(ctx, args, &pushed),
            |_| pushed.take(),
        )
    }
}

/// `Core\Queue::push`'s body, which [`nvs_core_queue_push`] files the event around. When the
/// request is recorded, `pushed` is given the queue and the script once both are read, and the
/// delay once the clock is.
fn push(
    ctx: &mut nvs_runtime::Ctx,
    args: &[Value],
    pushed: &Cell<Outcome>,
) -> Result<Value, Fault> {
    let names = [SCRIPT_ARG, QUEUE_ARG, KEY_ARG, TAG_ARG].map(|at| args[at]);
    afford_names(&names, PUSH)?;
    // Unreachable from source: the row types this parameter `string`, so a non-text argument is
    // refused at `E0401` first — `Core\Db::connect`'s guard states the same judgement.
    let script = args[SCRIPT_ARG].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{PUSH}: expected a `string` script, got tag {}",
            args[SCRIPT_ARG].tag_byte()
        ))
    })?;
    // `rule:programs/relative-paths-resolve-from-their-file`: a relative string literal arrives
    // joined to its file's folder, so a relative script here was built while the program ran.
    // It throws before any other argument is read, and the row only ever stores an absolute
    // path.
    if let Some(message) =
        nvs_runtime::capability::relative(std::path::Path::new(script), &format!("`{PUSH}`"))
    {
        return Err(Fault::thrown_as(ThrownClass::Runtime, message));
    }
    // `rule:security/script-spawn-capability`: a job is a script this caller starts. The worker
    // asks its own grants before it runs one, which are not the caller's, so an isolate started
    // without `script.spawn` is stopped here.
    nvs_runtime::capability::require(
        ctx,
        nvs_config::Cap::ScriptSpawn,
        nvs_config::capability::Scope::Path(std::path::Path::new(script)),
        PUSH,
    )?;
    let queue = args[QUEUE_ARG].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{PUSH}: expected a `string` for `queue`, got tag {}",
            args[QUEUE_ARG].tag_byte()
        ))
    })?;
    if ctx.records_spans() {
        // The event has the start of a long name, because its spool line copies each one again.
        let named = nvs_runtime::server_text(queue).to_string();
        pushed.set(Outcome {
            peer: Some(named.clone()),
            queue: Some(named),
            job: Some(nvs_runtime::server_text(script).to_string()),
            ..Outcome::default()
        });
    }
    let key = args[KEY_ARG].as_text().map(str::to_owned);
    let tag = args[TAG_ARG].as_text().map(str::to_owned);
    let payload = payload_of(ctx, args)?;
    let run_at = run_at_of(args)?;
    let backoff = backoff_of(args)?;

    let configured = configured_queue(ctx, PUSH)?;
    let max_attempts = max_attempts_of(args, configured.max_attempts)?;
    // `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`'s two facts, read off
    // the enqueuing context beside its arguments and before anything is opened: what the job
    // may ask for is a property of the request that enqueued it, so the reading belongs at the
    // one instant that request is certainly still the one running. A call site that wrote
    // either option narrows that reading — and is refused here, still before the connection,
    // where what it wrote would widen it instead.
    let granted = grants_of(ctx, args)?;
    let limited = limits_of(ctx, args)?;
    // Drawn before the connection, like every other value the row gets. A push that finds a
    // pending job under its `key` returns that job's token instead, and this one is dropped.
    let token = fresh_token(ctx);

    // Under `nvs test` the job is kept in the test's list and no row is written, so a test never
    // reaches the real queue (`rule:testing/a-test-reads-its-logs-and-mail`). Every argument,
    // the `[queue]` block and the grants were checked above, as they are in production.
    if let Some(records) = ctx.test_records().cloned() {
        let now = crate::time::wall_clock(ctx).map_or_else(now_millis, |at| at.as_millisecond());
        let (id, token) = records.push_job(nvs_runtime::test_records::KeptJob {
            id: 0,
            token,
            queue: queue.to_owned(),
            script: script.to_owned(),
            payload,
            key,
            tag,
            run_at: run_at.unwrap_or(now),
        });
        return Ok(crate::instance::build(
            &ID,
            [Value::uint(id), Value::text(queue), Value::text(&token)],
        ));
    }

    // Shared, and that is `rule:concurrency/enqueue-commits-with-your-write` rather than an
    // economy: `{ shared: false }` would open a second connection, outside whatever
    // transaction the request has open on the first, and the enqueue would commit on its
    // own. The memo is what makes the property hold.
    let handle = crate::db::open_named(ctx, &configured.connection, true, None, PUSH)?;
    // `rule:concurrency/foreign-connection-enqueue-is-counted`: no level open on the queue's
    // connection and one open on another means the job commits now and the caller's write
    // later, so the row says so. Read before the statements, so a transaction this member
    // opens for its own pair is not mistaken for the caller's.
    // The same depth says whether a deadlock would end the caller's own writes, which is
    // [`push_row`]'s `in_callers_transaction`.
    let in_callers_transaction = crate::db::open_levels(ctx, handle, PUSH)? > 0;
    let foreign = !in_callers_transaction && crate::db::foreign_level_open(ctx, handle);
    let committed_alone = foreign.then_some(b"1".as_slice());
    // The wall clock the request reads, so under `#[Test(at: …)]` a job's
    // creation and its default due time are on the test clock
    // (`rule:testing/task-tree-and-virtual-clock`).
    let now = crate::time::wall_clock(ctx).map_or_else(now_millis, |at| at.as_millisecond());
    if let Some(run_at) = run_at
        && ctx.records_spans()
    {
        let mut outcome = pushed.take();
        outcome.delay_ms = u64::try_from(run_at.saturating_sub(now)).ok().or(Some(0));
        pushed.set(outcome);
    }
    // Encoded once, in [`INSERT_MYSQL`]'s column order, with the key twice because it writes
    // two columns and a `?` cannot repeat. [`push_row`] reorders the same borrows for
    // [`INSERT_POSTGRES`], which names the key first as `$1`, rather than encoding the
    // integers a second time. A text parameter's octets are the string's own on both dialects, so the four
    // strings are borrowed and only the numbers are rendered; SQLite takes neither form, and
    // [`Sent`] is where its own values are built.
    let slot = key.as_deref().map(|key| dedupe_slot(queue, key));
    let dedupe = slot.as_deref().map(str::as_bytes);
    let tagged = tag.as_deref().map(str::as_bytes);
    let queued = queue.as_bytes();
    let scripted = script.as_bytes();
    let payloaded = payload.as_deref().map(str::as_bytes);
    let state = PENDING.to_string().into_bytes();
    let attempts = max_attempts.to_string().into_bytes();
    let backing = backoff.to_string().into_bytes();
    let due = run_at.unwrap_or(now).to_string().into_bytes();
    let created = now.to_string().into_bytes();
    let granting = granted.as_deref().map(str::as_bytes);
    let limiting = limited.as_deref().map(str::as_bytes);
    let tokened = token.as_bytes();

    let block = configured.connection.clone();
    // `rule:observability/a-query-is-a-trace-event`'s event belongs to a *statement*, not to `Core\Db`, so this one files it
    // on the same terms as that class's own — read before the connection takes the context,
    // for the reason [`crate::db::QueryWatch`] gives. The split dialect runs up to four
    // statements, so what a driver hands back is a *list* of spans, filed once the connection
    // has let the context go.
    let mut spans = Spans::of(ctx, &block);
    // [`INSERT_MYSQL`]'s slots, which [`INSERT_SQLSERVER`] takes unchanged: the two texts write
    // the same columns in the same order, so the array is one binding rather than one per
    // dialect that happens to agree.
    let framed_order: [Option<&[u8]>; 15] = [
        Some(queued),
        Some(scripted),
        payloaded,
        Some(&state),
        Some(&attempts),
        Some(&backing),
        Some(&due),
        // `dedupe_key` and `dedupe_pending`: one value in two columns, which `INSERT_MYSQL`'s
        // doc owns and `INSERT_POSTGRES` spells as `$1` twice.
        dedupe,
        dedupe,
        Some(&created),
        tagged,
        granting,
        limiting,
        committed_alone,
        Some(tokened),
    ];
    // [`push_row`] reorders the slots for [`INSERT_POSTGRES`], and [`INSERT_SQLSERVER`] takes them
    // as they are: `@p1` onwards are written over the same columns in the same order.
    let server = |conn: PushConn<'_>, spans: &mut Spans| {
        push_row(conn, &framed_order, in_callers_transaction, &block, spans)
            .map_err(|refused| refused.fault(&block))
    };
    let (id, pending_token) = match queue_connection(ctx, handle, PUSH)? {
        Queued::Postgres(postgres) => server(PushConn::Postgres(postgres), &mut spans)?,
        Queued::Framed(crate::db::Framed::MySql(mysql)) => {
            server(PushConn::MySql(mysql), &mut spans)?
        }
        Queued::Framed(crate::db::Framed::MariaDb(maria)) => {
            server(PushConn::MariaDb(maria), &mut spans)?
        }
        Queued::SqlServer(tds) => server(PushConn::SqlServer(tds), &mut spans)?,
        // [`INSERT_SQLITE`]'s slots, which are the framed dialect's in the framed dialect's
        // order — the same value in `dedupe_key` and `dedupe_pending` among them.
        Queued::Sqlite(sqlite) => {
            // A wire driver asks for its own message. SQLite binds copies, so the payload's is
            // asked for here, and [`afford_names`] counted those of the names.
            nvs_runtime::affordable(Some(payload.as_deref().map_or(0, str::len)), PUSH)?;
            let keyed = sqlite_text(slot.as_deref());
            let values = vec![
                sqlite_text(Some(queue)),
                sqlite_text(Some(script)),
                sqlite_text(payload.as_deref()),
                nvs_db::SqliteValue::Int(i64::from(PENDING)),
                nvs_db::SqliteValue::Int(i64::from(max_attempts)),
                nvs_db::SqliteValue::Int(backoff),
                nvs_db::SqliteValue::Int(run_at.unwrap_or(now)),
                keyed.clone(),
                keyed,
                nvs_db::SqliteValue::Int(now),
                sqlite_text(tag.as_deref()),
                sqlite_text(granted.as_deref()),
                sqlite_text(limited.as_deref()),
                if foreign {
                    nvs_db::SqliteValue::Int(1)
                } else {
                    nvs_db::SqliteValue::Null
                },
                sqlite_text(Some(&token)),
            ];
            push_in_sqlite(sqlite, slot.as_deref(), values, &block, &mut spans)?
        }
    };
    spans.file(ctx);
    announce(ctx, handle)?;
    // A dedupe hit returns the pending job's token with its id. A row written before the
    // column has none, and its `Queue\Id` then matches nothing.
    let token = pending_token.unwrap_or(token);
    Ok(crate::instance::build(
        &ID,
        [Value::uint(id), Value::text(queue), Value::text(&token)],
    ))
}

/// Tells this process's idle workers about the job `push` has just written on the connection
/// filed under `key`, now or at the commit that makes it durable
/// (`rule:concurrency/a-push-wakes-an-idle-worker`).
///
/// **The connection's own depth is the whole question.** With no level open the insert is its own
/// committed statement, so the bell rings here. That covers a push while a transaction is open on
/// some *other* connection too: the queue's connection is not in it, so the job is committed
/// already (`rule:concurrency/foreign-connection-enqueue-is-counted`). With a level open the job is
/// the caller's transaction's, and a worker told now would ask for a row no other connection can
/// see, find nothing, and go back to waiting. So the level is recorded on the context instead and
/// [`level_closed`] rings when the outermost one commits.
///
/// Asked after the statements rather than before them, so a transaction this member opened for
/// its own pair has closed by now and the depth read is the caller's alone.
///
/// # Errors
///
/// As [`crate::db::open_levels`].
pub(crate) fn announce(ctx: &mut nvs_runtime::Ctx, key: u64) -> Result<(), Fault> {
    match crate::db::open_levels(ctx, key, PUSH)? {
        0 => Bell::process().ring(),
        open => ctx.note_enqueued_under(key, open),
    }
    Ok(())
}

/// [`announce`]'s other half: transaction `level` of the connection filed under `key` has closed,
/// and the bell rings if that made a job this request enqueued durable.
///
/// Called by `Core\Db\Connection::runTransaction` for every level it closes, committed or not.
/// [`nvs_runtime::Ctx::transaction_level_closed`] is where a nested level and a rollback are told
/// apart from the outermost commit, so a rollback rings nothing.
pub(crate) fn level_closed(ctx: &mut nvs_runtime::Ctx, key: u64, level: u32, committed: bool) {
    if ctx.transaction_level_closed(key, level, committed) {
        Bell::process().ring();
    }
}

/// The refusal an enqueue the server would not run earns, in one wording for both dialects.
///
/// The table is named rather than the statement, because what an operator does about it is the
/// same whichever dialect was sent and whichever of a [`Split`]'s two halves came back: the
/// migration has not been applied here.
fn insert_refused(block: &str, refused: &dyn std::fmt::Display) -> Fault {
    Fault::thrown_as(
        ThrownClass::Io,
        format!(
            "{PUSH}: the insert into `{JOBS_TABLE}` on `[db.{block}]` was refused: {refused} — \
             `nvs queue migrate` is what creates that table"
        ),
    )
}

/// How many times a keyed push runs its statements before a refusal is the caller's.
///
/// A push that loses the race to another push of its key reads the key again and returns the job
/// that won (`rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`). Three attempts cover the
/// case the second one exists for, a winner whose job was claimed before the loser read it, and
/// still end a loop against a server that refuses every insert for another reason.
pub const PUSH_ATTEMPTS: u32 = 3;

/// One connection a push runs on, borrowed as the driver it is.
///
/// `pub` with [`push_row`], so `crates/nvs-stdlib/tests/queue.rs` runs the push's own statements
/// and its own retry on a connection it opened. SQLite has no arm: its push runs inside one
/// immediate transaction, which no second writer can enter.
pub enum PushConn<'a> {
    /// [`INSERT_POSTGRES`], one statement.
    Postgres(&'a mut nvs_db::PgConn),
    /// [`INSERT_MYSQL`], a pair inside one transaction.
    MySql(&'a mut nvs_db::MySqlConn),
    /// The same pair, framed as MariaDB.
    MariaDb(&'a mut nvs_db::MariaConn),
    /// [`INSERT_SQLSERVER`], a pair inside one transaction.
    SqlServer(&'a mut nvs_db::TdsConn),
}

impl std::fmt::Debug for PushConn<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PushConn::Postgres(_) => "PushConn::Postgres",
            PushConn::MySql(_) => "PushConn::MySql",
            PushConn::MariaDb(_) => "PushConn::MariaDb",
            PushConn::SqlServer(_) => "PushConn::SqlServer",
        })
    }
}

/// Why [`push_row`] stored no job.
#[derive(Debug)]
pub enum PushRefused {
    /// The server refused a statement, or refused the keyed insert [`PUSH_ATTEMPTS`] times.
    Refused(std::io::Error),
    /// A deadlock or a serialization failure inside the caller's own transaction. The server
    /// ended that whole transaction, the caller's writes with it, so the push cannot repeat it
    /// alone, and the caller runs the transaction again.
    RolledBack(std::io::Error),
    /// Every attempt lost to a push of the same key whose job had left `Pending` before this one
    /// could read it.
    Contended,
    /// The server answered in a shape [`schema`] rules out.
    Malformed(String),
}

impl PushRefused {
    /// The throw `Core\Queue::push` makes of it.
    fn fault(self, block: &str) -> Fault {
        match self {
            PushRefused::Refused(refused) => insert_refused(block, &refused),
            PushRefused::RolledBack(refused) => {
                // The server's own kind, which is `Deadlock` for every code but `40001`.
                let kind = nvs_db::ServerError::of(&refused)
                    .map_or(nvs_db::DbErrorKind::Deadlock, |server| server.kind);
                let message = format!(
                    "{PUSH}: the database stopped your transaction because another push of \
                     the same `key` ran at the same time. It rolled back the whole \
                     transaction, with your own writes. You can run the transaction again."
                );
                let slots = vec![(nvs_runtime::KIND_SLOT, crate::db::error_kind_value(kind))];
                #[expect(
                    unsafe_code,
                    reason = "a `DbError::Kind` for `kind`, the one slot of `DbError` that is \
                              not `?T`"
                )]
                unsafe {
                    Fault::thrown_with_slots(ThrownClass::DbError, message, slots)
                }
            }
            PushRefused::Contended => Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{PUSH}: another push of the same `key` won {PUSH_ATTEMPTS} times, and its job \
                     had already started each time. Push the job again."
                ),
            ),
            PushRefused::Malformed(said) => Fault::fatal(said),
        }
    }
}

/// `push`'s statements for one job, on the connection `conn`, and the id and token of the job it
/// stored or found pending under its key.
///
/// `row` is the job's values in [`INSERT_MYSQL`]'s order, which [`INSERT_SQLSERVER`] takes
/// unchanged and [`INSERT_POSTGRES`] reorders here: slot 7 and slot 8 are the key, in
/// `dedupe_key` and `dedupe_pending`. `in_callers_transaction` says a transaction of the caller's
/// is open on `conn`, read before this runs.
///
/// **A keyed push that loses the race to another push of its key returns the job that won.** A
/// unique violation, a deadlock or a serialization failure on the keyed insert is that loss. The
/// push reads the key again and returns the pending job, or inserts again when that job has left
/// `Pending`, at most [`PUSH_ATTEMPTS`] times. Inside the caller's transaction a deadlock is
/// [`PushRefused::RolledBack`] instead, because the server ended the caller's writes with it.
///
/// # Errors
///
/// As [`PushRefused`] says.
pub fn push_row(
    conn: PushConn<'_>,
    row: &[Option<&[u8]>; 15],
    in_callers_transaction: bool,
    block: &str,
    spans: &mut Spans,
) -> Result<(u64, Option<String>), PushRefused> {
    let key = row[7];
    if let PushConn::Postgres(postgres) = conn {
        // `$1` is the key, which three places in the text read, and then the columns in
        // their order with the second key slot left out.
        let bound: [Option<&[u8]>; 14] = [
            row[7], row[0], row[1], row[2], row[3], row[4], row[5], row[6], row[9], row[10],
            row[11], row[12], row[13], row[14],
        ];
        return push_in_one(postgres, key, &bound, in_callers_transaction, block, spans);
    }
    // The queue and the tag, in the form these servers compare exactly.
    let queue = row[0].map(stored_name);
    let tag = row[10].map(stored_name);
    let mut named = *row;
    named[0] = queue.as_deref();
    named[10] = tag.as_deref();
    let row = &named;
    match conn {
        PushConn::Postgres(_) => unreachable!("PostgreSQL returned above"),
        PushConn::MySql(mysql) => push_in_two(
            crate::db::Framed::MySql(mysql),
            key,
            row,
            in_callers_transaction,
            block,
            spans,
        ),
        PushConn::MariaDb(maria) => push_in_two(
            crate::db::Framed::MariaDb(maria),
            key,
            row,
            in_callers_transaction,
            block,
            spans,
        ),
        PushConn::SqlServer(tds) => {
            push_in_tds(tds, key, row, in_callers_transaction, block, spans)
        }
    }
}

/// Whether a push whose attempt `attempt` ended in `failed` runs its statements again.
///
/// `Ok` is "again". Only a keyed push retries, and only over the three refusals a concurrent push
/// of its key causes. `savepoint_kept` says a unique violation inside the caller's transaction
/// undid only the push's own level, which holds on the two dialects that run the push as a pair.
/// On PostgreSQL any error ends the caller's transaction, and the insert's `on conflict` clause is
/// what keeps the race from raising one there.
///
/// # Errors
///
/// `failed` itself, or [`PushRefused::RolledBack`] for a deadlock inside the caller's transaction.
fn retry_after(
    failed: PushRefused,
    key: Option<&[u8]>,
    in_callers_transaction: bool,
    savepoint_kept: bool,
    attempt: u32,
) -> Result<(), PushRefused> {
    use nvs_db::DbErrorKind::{Deadlock, SerializationFailure, UniqueViolation};
    let kind = match &failed {
        PushRefused::Refused(refused) => nvs_db::ServerError::of(refused).map(|server| server.kind),
        _ => None,
    };
    let Some(kind) =
        kind.filter(|kind| matches!(kind, UniqueViolation | Deadlock | SerializationFailure))
    else {
        return Err(failed);
    };
    if key.is_none() {
        return Err(failed);
    }
    if in_callers_transaction && kind != UniqueViolation {
        return Err(match failed {
            PushRefused::Refused(refused) => PushRefused::RolledBack(refused),
            other => other,
        });
    }
    if (in_callers_transaction && !savepoint_kept) || attempt >= PUSH_ATTEMPTS {
        return Err(failed);
    }
    Ok(())
}

/// [`INSERT_POSTGRES`]: `push`'s enqueue as the one statement that dedupes and inserts, and the id
/// it answers with.
///
/// **A push that loses the race to another push of its key reads the key again.** Two pushes of an
/// unseen key both find `existing` empty, and the second insert waits on the first one's entry in
/// `nvs_jobs_dedupe`. Its `on conflict` clause makes it insert nothing once the first commits, so
/// the statement answers no row and [`PENDING_POSTGRES`] reads the job that won. No error is
/// raised and no transaction is aborted, so this holds inside the caller's transaction too.
///
/// # Errors
///
/// As [`push_row`].
fn push_in_one(
    postgres: &mut nvs_db::PgConn,
    key: Option<&[u8]>,
    bound: &[Option<&[u8]>],
    in_callers_transaction: bool,
    block: &str,
    spans: &mut Spans,
) -> Result<(u64, Option<String>), PushRefused> {
    let mut attempt = 0;
    while attempt < PUSH_ATTEMPTS {
        attempt += 1;
        let answered =
            pg_first(postgres, INSERT_POSTGRES, bound, block, spans).and_then(|inserted| {
                match (inserted, key) {
                    (Some(found), _) => Ok(Some(found)),
                    (None, Some(key)) => {
                        pg_first(postgres, PENDING_POSTGRES, &[Some(key)], block, spans)
                    }
                    (None, None) => Err(PushRefused::Malformed(format!(
                        "{PUSH}: the insert into `{JOBS_TABLE}` answered no id at all"
                    ))),
                }
            });
        match answered {
            Ok(Some(found)) => return Ok(found),
            // The job that won left `Pending` before the read, so the key is free again.
            Ok(None) => {}
            Err(failed) => retry_after(failed, key, in_callers_transaction, false, attempt)?,
        }
    }
    Err(PushRefused::Contended)
}

/// The first row's `id` and `token` off one PostgreSQL statement, or `None` for no row.
///
/// Every row is read before the id is asked for, exactly as `Core\Db\Connection::execute` does
/// it: the connection has to be back at a message boundary before this returns, or the next
/// statement on it, the caller's own inside the same transaction, meets a busy one. A pending row
/// written before the `token` column has none, and its token reads as the empty string.
///
/// # Errors
///
/// [`PushRefused::Refused`] for anything the server refused.
fn pg_first(
    postgres: &mut nvs_db::PgConn,
    sql: &str,
    bound: &[Option<&[u8]>],
    block: &str,
    spans: &mut Spans,
) -> Result<Option<(u64, Option<String>)>, PushRefused> {
    let mut answered = postgres.query(sql, bound).map_err(PushRefused::Refused)?;
    crate::db::name_span(&mut answered, Some(block));
    let mut token: Option<String> = None;
    while let Some(row) = answered.next_row().map_err(PushRefused::Refused)? {
        if token.is_none() {
            let held = row.column(1).map_err(PushRefused::Refused)?;
            token = Some(String::from_utf8_lossy(held.unwrap_or_default()).into_owned());
        }
    }
    // `rule:core-classes/db-statement-members`'s `lastId`: the first `id` column the statement
    // answered, decoded by the driver.
    let last = answered.last_id();
    // Taken after the drain, so the span carries what the caller waited for, and filed after the
    // rows have let the context go: a `PgRows` holds `ctx` until it is dropped.
    spans.note(answered.span());
    Ok(last.map(|id| (id, token)))
}

/// [`INSERT_MYSQL`]: the same enqueue as the pair one transaction runs, and the id it answers with.
///
/// **A push with no `key` runs the insert alone, outside a transaction of this member's own.**
/// [`Split::first`] is the dedupe read and there is nothing to dedupe against, so the pair is one
/// statement — and that is not only an economy of two round trips. `dedupe_pending = ?` with a
/// `null` parameter is never true, but it is also not an equality InnoDB can answer from the
/// unique index, and a scan of it is work every enqueue would pay.
///
/// **A keyed push holds `rule:concurrency/enqueue-commits-with-your-write` with a transaction where
/// PostgreSQL held it by construction**, which is what [`Split`] means. Where the request already
/// has one open on this connection — the recommended configuration of
/// `rule:core-classes/queue-storage-is-a-table`, and the whole point of the memo — `begin` is a
/// `SAVEPOINT` and `commit` its release, so the enqueue still commits with the write that caused
/// it and never on its own.
///
/// **The read takes no lock, and the unique key decides a race.** Two pushes of an unseen key both
/// read nothing and both insert, and `nvs_jobs_dedupe` refuses the second with `1062`, or with a
/// deadlock behind an entry a claim has just cleared. [`retry_after`] runs the pair again, and the
/// second read finds the job that won. Inside the caller's transaction that read is
/// [`REREAD_MYSQL`], for its reason.
///
/// **A refusal rolls back before it propagates.** The caller's transaction is the one thing this
/// member must not leave changed on its way out: an enqueue that failed inside a savepoint and
/// left it open would fail the caller's next statement instead, blaming the wrong write.
///
/// # Errors
///
/// As [`push_row`].
fn push_in_two(
    mut framed: crate::db::Framed<'_>,
    key: Option<&[u8]>,
    bound: &[Option<&[u8]>],
    in_callers_transaction: bool,
    block: &str,
    spans: &mut Spans,
) -> Result<(u64, Option<String>), PushRefused> {
    let Some(key) = key else {
        return Ok((inserted(&mut framed, bound, block, spans)?, None));
    };
    let mut attempt = 0;
    loop {
        attempt += 1;
        let opened = framed.begin(None, false).map_err(PushRefused::Refused)?;
        spans.named(block, opened);
        let read = if attempt > 1 && in_callers_transaction {
            REREAD_MYSQL
        } else {
            INSERT_MYSQL.first
        };
        match deduped(&mut framed, read, key, bound, block, spans) {
            Ok(found) => {
                let closed = framed.commit().map_err(PushRefused::Refused)?;
                spans.named(block, closed);
                return Ok(found);
            }
            Err(failed) => {
                // Best effort, and the enqueue's own refusal is what the caller hears: a rollback
                // that fails has poisoned the connection in `nvs-db` already, and a second message
                // about it would replace the one that says what went wrong.
                let _undone = framed.roll_back();
                retry_after(failed, Some(key), in_callers_transaction, true, attempt)?;
            }
        }
    }
}

/// [`push_in_two`] in T-SQL, where the pair is two statements for a reason of the dialect's own.
///
/// **A common table expression cannot modify data here**, so there is no transcription of
/// [`INSERT_POSTGRES`]'s single statement at all and the dedupe read is its own round trip —
/// [`INSERT_SQLSERVER`] owns that. The transaction is therefore what the pair *means*, exactly as
/// on the framed dialect, and a race is decided by the unique key and retried as it is there.
///
/// **The id comes off the insert's own row.** `output inserted.id` answers what a `RETURNING` does,
/// which is why nothing here reads a `last_id`: `nvs_db::tds::TdsRows` has none, and
/// `scope_identity()` would be a third statement whose agreement with its insert a session has to
/// keep right forever.
///
/// A push naming no key opens nothing, for [`push_in_two`]'s reason.
///
/// # Errors
///
/// As [`push_row`].
fn push_in_tds(
    tds: &mut nvs_db::TdsConn,
    key: Option<&[u8]>,
    bound: &[Option<&[u8]>],
    in_callers_transaction: bool,
    block: &str,
    spans: &mut Spans,
) -> Result<(u64, Option<String>), PushRefused> {
    let Some(key) = key else {
        return tds_inserted(tds, bound, block, spans);
    };
    let mut attempt = 0;
    loop {
        attempt += 1;
        let opened = tds.begin(None, false).map_err(PushRefused::Refused)?;
        spans.named(block, opened);
        let outcome = match tds_id(tds, INSERT_SQLSERVER.first, &[Some(key)], block, spans) {
            // [`INSERT_POSTGRES`]'s trailing `union all` moved into the caller, as [`deduped`]
            // moves it: a pending job under this key is the answer, and the insert stands down.
            Ok(Some(pending)) => Ok(pending),
            Ok(None) => tds_inserted(tds, bound, block, spans),
            Err(failed) => Err(failed),
        };
        match outcome {
            Ok(id) => {
                let closed = tds.commit().map_err(PushRefused::Refused)?;
                spans.named(block, closed);
                return Ok(id);
            }
            Err(failed) => {
                // Best effort, for [`push_in_two`]'s reason.
                let _undone = tds.roll_back();
                retry_after(failed, Some(key), in_callers_transaction, true, attempt)?;
            }
        }
    }
}

/// [`INSERT_SQLSERVER::then`](INSERT_SQLSERVER): the insert, and the id its `output` clause hands
/// back in the same round trip.
///
/// # Errors
///
/// [`PushRefused::Refused`] for anything the server refused, and [`PushRefused::Malformed`] for an
/// insert that answered no row — [`schema`] declares the identity column that makes that
/// impossible.
fn tds_inserted(
    tds: &mut nvs_db::TdsConn,
    bound: &[Option<&[u8]>],
    block: &str,
    spans: &mut Spans,
) -> Result<(u64, Option<String>), PushRefused> {
    tds_id(tds, INSERT_SQLSERVER.then, bound, block, spans)?.ok_or_else(|| {
        PushRefused::Malformed(format!(
            "{PUSH}: the insert into `{JOBS_TABLE}` answered no `output inserted.id` row at all"
        ))
    })
}

/// The first row's `id` and `token` columns, or `None` for a statement that answered no row. A
/// null `token` reads as the empty string, which matches no row.
///
/// One reader for both halves of [`INSERT_SQLSERVER`], because both ask the same question of the
/// same column: the dedupe read answers the pending job's id and the insert answers the new one's,
/// and what a caller does about an absence is the only thing that differs.
///
/// # Errors
///
/// [`PushRefused::Refused`] for anything the server refused, and [`PushRefused::Malformed`] for an
/// `id` that came back as anything but an integer, which is a table some other writer created.
fn tds_id(
    tds: &mut nvs_db::TdsConn,
    sql: &str,
    bound: &[Option<&[u8]>],
    block: &str,
    spans: &mut Spans,
) -> Result<Option<(u64, Option<String>)>, PushRefused> {
    let mut answered = tds.query(sql, bound).map_err(PushRefused::Refused)?;
    crate::db::name_span(&mut answered, Some(block));
    // Described before the first row, for [`deduped`]'s reason: this driver measures a value by the
    // column it arrived under, and the definitions are lent out of a shared borrow while the rows
    // are read out of a mutable one.
    let described: Vec<nvs_db::tds::TdsColumn> = answered.columns().to_vec();
    let mut first: Option<(u64, Option<String>)> = None;
    while let Some(row) = answered.next_row().map_err(PushRefused::Refused)? {
        // Every row is read whatever the first one said: the connection owes the transaction around
        // it a message boundary, and each of these statements answers at most one row anyway.
        if first.is_some() {
            continue;
        }
        let Some(column) = described.first() else {
            return Err(PushRefused::Malformed(format!(
                "{PUSH}: the row read back from `{JOBS_TABLE}` has no first column"
            )));
        };
        // Unreachable from source: `nvs-db` decodes one value per described column, so a row is
        // exactly as wide as the result set said.
        let body = row.column(0).ok_or_else(|| {
            PushRefused::Malformed(format!(
                "{PUSH}: the row read back from `{JOBS_TABLE}` has no first column"
            ))
        })?;
        let scalar = nvs_db::tds::scalar(column, body).map_err(PushRefused::Refused)?;
        let id = match scalar {
            nvs_db::tds::TdsScalar::Int(id) => u64::try_from(id).ok(),
            other => {
                return Err(PushRefused::Malformed(format!(
                    "{PUSH}: `{JOBS_TABLE}`.`id` read back as {other:?}, not an integer"
                )));
            }
        };
        let token = match (described.get(1), row.column(1)) {
            (Some(column), Some(body)) => {
                match nvs_db::tds::scalar(column, body).map_err(PushRefused::Refused)? {
                    nvs_db::tds::TdsScalar::Text(text) => Some(text.into_owned()),
                    _ => Some(String::new()),
                }
            }
            _ => Some(String::new()),
        };
        first = id.map(|id| (id, token));
    }
    spans.note(answered.span());
    Ok(first)
}

/// [`push_in_two`] on the backend whose parameters are values, and whose transaction is the mutual
/// exclusion itself.
///
/// **The transaction is what makes the read and the insert one moment**, and [`INSERT_SQLITE`] owns
/// why a deferred one would fail under exactly the concurrency the pair exists to survive:
/// [`sqlite_opened`] is which level this opens and why.
///
/// A push naming no key opens nothing, for [`push_in_two`]'s reason: there is no read for the
/// insert to be keyed on, so one statement is the whole enqueue.
///
/// # Errors
///
/// [`insert_refused`] for anything SQLite refused, including the transaction commands, and a
/// [`Fault::fatal`] for a pending row whose id is not an integer.
fn push_in_sqlite(
    sqlite: &nvs_db::SqliteConn,
    dedupe: Option<&str>,
    values: Vec<nvs_db::SqliteValue>,
    block: &str,
    spans: &mut Spans,
) -> Result<(u64, Option<String>), Fault> {
    let refused = |failed: &dyn std::fmt::Display| insert_refused(block, failed);
    let Some(key) = dedupe else {
        let mut ran = Vec::new();
        let landed = sqlite_inserted(sqlite, values, &mut ran);
        spans.all_named(block, ran);
        return landed
            .map(|id| (id, None))
            .map_err(|failed| failed.fault(&refused));
    };
    let key = key.to_owned();
    sqlite_transaction(sqlite, block, &refused, spans, move |runs, ran| {
        sqlite_deduped(runs, &key, values, ran)
    })
}

/// Why a statement of a SQLite [`Split`] failed: SQLite refused it, or a row came back in a shape
/// this module's own schema does not allow.
///
/// The two are kept apart because the first is worded by the member that ran it and the second is
/// a [`Fault::fatal`], and a transaction run as one pool job cannot carry a [`Fault`] back.
enum SqliteFailed {
    /// What SQLite refused, for the member's `refused` to word.
    Refused(std::io::Error),
    /// A row this module's schema rules out, as the fatal error's message.
    Malformed(String),
}

impl From<std::io::Error> for SqliteFailed {
    fn from(refused: std::io::Error) -> Self {
        SqliteFailed::Refused(refused)
    }
}

impl SqliteFailed {
    /// The fault the member throws: `refused`'s wording of a refusal, or a fatal error.
    fn fault(self, refused: &dyn Fn(&dyn std::fmt::Display) -> Fault) -> Fault {
        match self {
            SqliteFailed::Refused(failed) => refused(&failed),
            SqliteFailed::Malformed(message) => Fault::fatal(message),
        }
    }
}

/// The transaction a [`Split`] runs inside, at whichever level the request left the connection
/// at, with `steps` run inside it.
///
/// **An immediate transaction run as one pool job where there is none, and a savepoint inside
/// one.** `nvs_db::SqliteConn::in_one_job` opens with `BEGIN IMMEDIATE`, which takes the write lock
/// up front, and `rule:concurrency/claiming-is-one-statement` rests on that here. The whole
/// transaction is one job on one pool thread, so the lock holder never waits for a thread behind
/// writers waiting for its lock (`rule:core-classes/a-sqlite-transaction-holds-one-pool-thread`).
/// A member called inside the request's own transaction opens the nested level on the connection
/// instead. The write lock is already held by then, the pair is still undone as one by a rollback
/// to it, and `rule:concurrency/enqueue-commits-with-your-write` still commits it with the caller's
/// own write.
///
/// Each statement's span is named after the job, because [`Spans`] stays on the core.
///
/// # Errors
///
/// Whatever `refused` makes of a refusal, including the transaction commands', and a
/// [`Fault::fatal`] for a row `steps` found malformed.
fn sqlite_transaction<T: Send + 'static>(
    sqlite: &nvs_db::SqliteConn,
    block: &str,
    refused: &dyn Fn(&dyn std::fmt::Display) -> Fault,
    spans: &mut Spans,
    steps: impl FnOnce(
        &dyn nvs_db::sqlite::RunsStatements,
        &mut Vec<nvs_db::QuerySpan>,
    ) -> Result<T, SqliteFailed>
    + Send
    + 'static,
) -> Result<T, Fault> {
    if sqlite.depth() > 0 {
        let opened = sqlite
            .begin(None, false)
            .map_err(|failed| refused(&failed))?;
        spans.named(block, opened);
        let mut ran = Vec::new();
        let done = steps(sqlite, &mut ran);
        spans.all_named(block, ran);
        return match done {
            Ok(answer) => {
                let closed = sqlite.commit().map_err(|failed| refused(&failed))?;
                spans.named(block, closed);
                Ok(answer)
            }
            Err(failed) => {
                // Best effort, and the member's own refusal is what the caller hears, for
                // [`push_in_two`]'s reason.
                let _undone = sqlite.roll_back();
                Err(failed.fault(refused))
            }
        };
    }
    let job = sqlite.in_one_job(true, move |statements| {
        let mut ran = Vec::new();
        match steps(statements, &mut ran) {
            Ok(answer) => Ok((true, (ran, Ok(answer)))),
            Err(SqliteFailed::Refused(failed)) => Err(failed),
            Err(SqliteFailed::Malformed(message)) => Ok((false, (ran, Err(message)))),
        }
    });
    let nvs_db::sqlite::InOneJob {
        answer: (ran, done),
        begun,
        ended,
    } = job.map_err(|failed| refused(&failed))?;
    spans.named(block, begun);
    spans.all_named(block, ran);
    spans.named(block, ended);
    done.map_err(Fault::fatal)
}

/// [`deduped`] on SQLite: the pending key read first, and the insert only if nothing holds it.
///
/// # Errors
///
/// What SQLite refused, and [`SqliteFailed::Malformed`] for a `first` whose row answered no
/// integer id — [`deduped`]'s reading of the same column.
fn sqlite_deduped(
    runs: &dyn nvs_db::sqlite::RunsStatements,
    key: &str,
    values: Vec<nvs_db::SqliteValue>,
    ran: &mut Vec<nvs_db::QuerySpan>,
) -> Result<(u64, Option<String>), SqliteFailed> {
    // Scoped, because `nvs_db::SqliteRows` borrows the connection until it is dropped and the
    // insert below is the second statement of this transaction.
    let pending = {
        let mut span = nvs_db::QuerySpan::opened(nvs_db::Driver::Sqlite, INSERT_SQLITE.first);
        let mut answered = runs.query(
            INSERT_SQLITE.first,
            vec![nvs_db::SqliteValue::Text(key.to_owned())],
        )?;
        let mut pending: Option<(u64, Option<String>)> = None;
        while let Some(row) = answered.next_row() {
            span.row();
            if pending.is_some() {
                continue;
            }
            let Some(nvs_db::SqliteValue::Int(id)) = row.first() else {
                return Err(SqliteFailed::Malformed(format!(
                    "{PUSH}: `{JOBS_TABLE}`.`id` came back as something other than an integer, and \
                     this module's own schema is what declares it one"
                )));
            };
            // A pending row written before the column has no token, and reads as one that
            // matches nothing.
            let token = match row.get(1) {
                Some(nvs_db::SqliteValue::Text(token)) => token.clone(),
                _ => String::new(),
            };
            pending = u64::try_from(*id).ok().map(|id| (id, Some(token)));
        }
        span.finished(None);
        ran.push(span);
        pending
    };
    if let Some(already) = pending {
        return Ok(already);
    }
    Ok((sqlite_inserted(runs, values, ran)?, None))
}

/// [`INSERT_SQLITE`]'s insert, and the id the connection reports for it.
///
/// **The id is `sqlite3_last_insert_rowid` and not a `returning` clause**, for [`CANCEL_SQLITE`]'s
/// reason: this driver already answers what the text would have to spell, and a clause of its own
/// would be a difference between [`INSERT_SQLITE`] and the statement it is otherwise a
/// transcription of.
///
/// # Errors
///
/// What SQLite refused, and [`SqliteFailed::Malformed`] for an insert the connection reports no
/// row id for.
fn sqlite_inserted(
    runs: &dyn nvs_db::sqlite::RunsStatements,
    values: Vec<nvs_db::SqliteValue>,
    ran: &mut Vec<nvs_db::QuerySpan>,
) -> Result<u64, SqliteFailed> {
    let mut span = nvs_db::QuerySpan::opened(nvs_db::Driver::Sqlite, INSERT_SQLITE.then);
    let mut answered = runs.query(INSERT_SQLITE.then, values)?;
    // Drained rather than skipped, for `Core\Db`'s reason: the result set is what holds the
    // connection until it is done with, and this transaction has a commit after it.
    while answered.next_row().is_some() {}
    let landed = answered.last_insert_id();
    span.finished(Some(answered.affected()));
    ran.push(span);
    landed.and_then(|id| u64::try_from(id).ok()).ok_or_else(|| {
        SqliteFailed::Malformed(format!(
            "{PUSH}: the insert into `{JOBS_TABLE}` reported no row id, which this driver \
                 answers for a statement that inserted no row at all"
        ))
    })
}

/// `read` — [`Split::first`] or [`REREAD_MYSQL`] — and then [`Split::then`], inside the
/// transaction [`push_in_two`] opened.
///
/// # Errors
///
/// [`PushRefused::Refused`] for anything the server refused, and [`PushRefused::Malformed`] for a
/// read whose row answered no integer id — which is the column [`schema`] declares as its
/// identity, so anything else is a table some other writer created.
fn deduped(
    framed: &mut crate::db::Framed<'_>,
    read: &str,
    key: &[u8],
    bound: &[Option<&[u8]>],
    block: &str,
    spans: &mut Spans,
) -> Result<(u64, Option<String>), PushRefused> {
    let reading: [Option<&[u8]>; 1] = [Some(key)];
    let mut answered = framed.query(read, &reading).map_err(PushRefused::Refused)?;
    crate::db::name_span(&mut answered, Some(block));
    // Described before the first row, for `Core\Db`'s reason: a value is read against the
    // definition it arrived under, and the definitions are lent out of a shared borrow while the
    // rows are read out of a mutable one.
    let columns = answered.columns().to_vec();
    let mut pending: Option<(u64, Option<String>)> = None;
    while let Some(row) = answered.next_row().map_err(PushRefused::Refused)? {
        // `limit 1`, so the guard is about the shape of the loop and not about a second row —
        // every row is still read, because draining is what ends the statement on this driver.
        if pending.is_some() {
            continue;
        }
        let body = row.value(0).ok_or_else(|| {
            PushRefused::Malformed(format!(
                "{PUSH}: the row read back from `{JOBS_TABLE}` has no first column"
            ))
        })?;
        let scalar = nvs_db::mysql::scalar(&columns[0], body).map_err(PushRefused::Refused)?;
        let id = match scalar {
            nvs_db::MySqlScalar::Int(id) => u64::try_from(id).ok(),
            nvs_db::MySqlScalar::UInt(id) => Some(id),
            other => {
                return Err(PushRefused::Malformed(format!(
                    "{PUSH}: `{JOBS_TABLE}`.`id` read back as {other:?}, not an integer"
                )));
            }
        };
        // A pending row written before the column has no token, and reads as one that matches
        // nothing.
        let token = match (columns.get(1), row.value(1)) {
            (Some(column), Some(body)) => {
                match nvs_db::mysql::scalar(column, body).map_err(PushRefused::Refused)? {
                    nvs_db::MySqlScalar::Text(text) => text.to_owned(),
                    nvs_db::MySqlScalar::Bytes(raw) => String::from_utf8_lossy(raw).into_owned(),
                    _ => String::new(),
                }
            }
            _ => String::new(),
        };
        pending = id.map(|id| (id, Some(token)));
    }
    spans.note(answered.span());
    drop(answered);
    // [`INSERT_POSTGRES`]'s trailing `union all` moved into the caller: a pending job under this
    // key is the answer, and the insert stands down rather than being refused by the index.
    match pending {
        Some(found) => Ok(found),
        None => Ok((inserted(framed, bound, block, spans)?, None)),
    }
}

/// [`Split::then`]: the insert itself, and `rule:core-classes/db-statement-members`'s `lastId` off
/// the write's own OK packet.
///
/// # Errors
///
/// [`PushRefused::Refused`] for anything the server refused, and [`PushRefused::Malformed`] for an
/// insert that generated no `AUTO_INCREMENT` value — [`MySqlRows::last_id`](nvs_db::MySqlRows::last_id) answers
/// `None` for none, and [`schema`] declares the column that makes it impossible.
fn inserted(
    framed: &mut crate::db::Framed<'_>,
    bound: &[Option<&[u8]>],
    block: &str,
    spans: &mut Spans,
) -> Result<u64, PushRefused> {
    let mut answered = framed
        .query(INSERT_MYSQL.then, bound)
        .map_err(PushRefused::Refused)?;
    crate::db::name_span(&mut answered, Some(block));
    // An insert answers no result set, but draining is what ends the statement on this driver and
    // what lets `last_id` be read at all — `Core\Db\Connection::execute` does the same.
    while answered.next_row().map_err(PushRefused::Refused)?.is_some() {}
    let last = answered.last_id();
    spans.note(answered.span());
    drop(answered);
    last.ok_or_else(|| {
        PushRefused::Malformed(format!(
            "{PUSH}: the insert into `{JOBS_TABLE}` answered no id at all"
        ))
    })
}

/// `rule:observability/a-query-is-a-trace-event`'s events one member is holding until the
/// connection lets the context go, and what is reading them.
///
/// **A member's statements are a list here where `Core\Db`'s are one**, which is what a [`Split`]
/// costs the trace: an enqueue on MySQL is up to four statements — the transaction's two commands
/// and the pair itself — and that rule describes statements rather than members, so each of them
/// files its own event. The two fields travel together everywhere because neither is usable without
/// the other: a span nothing is reading is never taken, and a taken span cannot be filed until the
/// rows have let go of `ctx`.
///
/// `pub` with its fields private, so `crates/nvs-stdlib/tests/queue.rs` can hand [`push_row`] the
/// [`Spans::unwatched`] one and nothing else.
pub struct Spans {
    /// What the `query` event and `rule:observability/trace-events-carry-a-kind`'s trace are asking
    /// for, read before the first statement goes out — [`crate::db::QueryWatch`] owns why it cannot
    /// be read at the point the event is filed.
    watch: crate::db::QueryWatch,
    /// One entry per statement that ran, in the order they ran.
    taken: Vec<crate::db::Taken>,
    /// How many statements ran, traced or not. [`Self::file`] counts each taken one as it files
    /// it, and adds the rest to the context's count
    /// (`rule:observability/a-request-counts-its-statements`).
    ran: u64,
}

impl std::fmt::Debug for Spans {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Spans({} taken)", self.taken.len())
    }
}

impl Spans {
    /// What the context and the queue's block say, before the first statement goes out.
    fn of(ctx: &nvs_runtime::Ctx, block: &str) -> Spans {
        Spans {
            watch: crate::db::QueryWatch::named(ctx, Some(block)),
            taken: Vec::new(),
            ran: 0,
        }
    }

    /// Spans that take nothing, for a caller with no context: a test running [`push_row`] on a
    /// connection of its own.
    #[must_use]
    pub fn unwatched() -> Spans {
        Spans {
            watch: crate::db::QueryWatch::unwatched(),
            taken: Vec::new(),
            ran: 0,
        }
    }

    /// A running statement's span, taken while its rows still lend it out.
    fn note(&mut self, span: &nvs_db::QuerySpan) {
        self.ran = self.ran.saturating_add(1);
        if let Some(one) = self.watch.taken(span) {
            self.taken.push(one);
        }
    }

    /// The same, for the three transaction commands, which have no rows to hang a span on and so
    /// carry the block name here — `crate::db`'s `file_span` is this rule for a caller holding a
    /// `Value`.
    fn named(&mut self, block: &str, mut span: nvs_db::QuerySpan) {
        span.name(block);
        self.note(&span);
    }

    /// [`Self::named`] for each span of a list, in its order: the statements a SQLite helper ran,
    /// which carry no block name of their own.
    fn all_named(&mut self, block: &str, ran: Vec<nvs_db::QuerySpan>) {
        for span in ran {
            self.named(block, span);
        }
    }

    /// Files every event held, once the connection has let the context go.
    fn file(self, ctx: &mut nvs_runtime::Ctx) {
        let Spans { watch, taken, ran } = self;
        // Each filing below counts its statement, so only the ones nothing took are added here.
        let filed = u64::try_from(taken.len()).unwrap_or(u64::MAX);
        ctx.add_statements(ran.saturating_sub(filed));
        for one in taken {
            watch.file(ctx, Some(one));
        }
    }
}

/// What one of the reading members got back: its row, as the integers and the text the queue's
/// schema declares, and what the server said the statement touched.
///
/// **Integers, and text only where a column is text** — a state ordinal, a cancel's yes-or-no,
/// the counters, and `status`'s `errors` document — which is what lets [`counted_row`] answer for
/// every one of them over every dialect. A reader that decoded the whole type map
/// (`rule:core-classes/db-column-types`) would be `Core\Db`'s, and that class has one.
///
/// **Every row the statement answered, and the statement is what bounds them.** Each text but
/// `jobs`' answers at most one row by its key or its aggregate, and [`JOBS_POSTGRES`] carries the
/// call's `limit`, so no reader here holds more rows than the member asked for.
///
/// **A row's text may be larger than the limit**: an `errors` document has up to [`ERRORS_KEPT`]
/// entries, and a call lists many rows. So each copy off a wire asks the request's memory limit
/// first ([`row_text`]). SQLite's rows arrive as owned values within that limit, and their texts
/// are moved.
struct Counted {
    /// The rows' requested columns, empty for a statement that answered no row at all.
    rows: Vec<Read>,
    /// `rule:core-classes/db-statement-members`'s affected count, which both drivers define as the rows a write changed or the
    /// rows a read answered with.
    affected: Option<u64>,
}

/// One row of a [`Counted`].
struct Read {
    /// The requested columns. The `Option` is "that column was an integer", judged after the
    /// drain rather than inside it, because the connection owes the caller a message boundary
    /// either way.
    ints: Vec<Option<i64>>,
    /// The row's text columns, by column index. Empty for every statement but `status` and
    /// `jobs`, so the readers of integers allocate nothing for it.
    texts: Vec<(usize, String)>,
}

impl Counted {
    /// Whether the statement touched a row, in whichever way its dialect says so.
    ///
    /// [`CANCEL_POSTGRES`] says it with a returned row and [`CANCEL_MYSQL`] with the count on its
    /// OK packet; a member asking "did this happen" wants the same answer from both, and neither
    /// driver invents one — an `update` that matched nothing answers no row *and* zero.
    fn touched(&self) -> bool {
        !self.rows.is_empty() || self.affected.is_some_and(|rows| rows > 0)
    }

    /// The first row, for the members whose statement answers at most one.
    fn first(self) -> Option<Read> {
        self.rows.into_iter().next()
    }
}

/// A copy of one text column, once the request can afford it beside the row the driver still has.
///
/// A refused copy leaves the rows half read. The drivers of PostgreSQL and MySQL read the rest
/// away as the rows are dropped. A connection that is still not idle never rejoins the pool.
///
/// # Errors
///
/// [`crate::http::text_copy_of`]'s.
fn row_text(text: &str) -> Result<String, Fault> {
    crate::http::text_copy_of(text, "Core\\Queue: the text of a job's row")
}

/// One statement, on whichever dialect the connection speaks, and the first row's integers.
///
/// **Each send path's text and its own binding arrive together**, because a dialect is not only its
/// SQL: [`STATUS_MYSQL`] binds four parameters where [`STATUS_POSTGRES`] binds two, and a signature
/// taking one binding for both would make that impossible to say. T-SQL is handed the array the
/// first dialect binds, which is that same fact in the other direction — a numbered marker is read
/// as often as the text likes. SQLite's arrives as a thunk and not as a value, so a member holding
/// a `String` and an `i64` builds [`Sent`]'s owned values on the connection that takes them and
/// nowhere else. What it is *not* is a rewrite — `nvs_db::sql::rewrite` renders one spelling into
/// another, and these are four statements.
///
/// `columns` is how many of the row's columns to read, so `cancel` asks for none and reads
/// [`Counted::touched`] alone.
///
/// # Errors
///
/// Whatever `refused` makes of a server's refusal — one wording per member, since what an operator
/// does about it depends on what was being asked — and a [`Fault::fatal`] for a row narrower than
/// the result set described it, which is a `nvs-db` bug rather than a program's.
#[expect(
    clippy::too_many_arguments,
    reason = "a text and its own binding per send path, plus the row width, the block, the \
              member's own refusal and the query spans"
)]
fn counted_row(
    queued: Queued<'_>,
    postgres: (&str, &[Option<&[u8]>]),
    framed: Framing<'_>,
    sqlserver: (Tds, &[Option<&[u8]>]),
    sqlite: &dyn Fn() -> Sent,
    columns: usize,
    block: &str,
    refused: &dyn Fn(&dyn std::fmt::Display) -> Fault,
    spans: &mut Spans,
) -> Result<Counted, Fault> {
    match queued {
        Queued::Sqlite(connection) => {
            sqlite_counted(connection, sqlite(), columns, block, refused, spans)
        }
        Queued::SqlServer(connection) => tds_counted(
            connection,
            sqlserver.0,
            sqlserver.1,
            columns,
            block,
            refused,
            spans,
        ),
        Queued::Postgres(connection) => {
            let mut answered = connection
                .query(postgres.0, postgres.1)
                .map_err(|failed| refused(&failed))?;
            crate::db::name_span(&mut answered, Some(block));
            // Described before the first row, as `Core\Db`'s own reader describes it: a `PgRows`
            // lends its columns and its rows out of one borrow, and the rows are read with it held
            // mutably.
            let described: Vec<nvs_db::PgColumn> = answered.columns().to_vec();
            let mut rows: Vec<Read> = Vec::new();
            // Every row is read before the answer is judged: the connection has to be back at a
            // message boundary before this returns, or the next statement on it — the caller's
            // own, inside the same transaction — meets a busy one. The statement bounds how many
            // there are ([`Counted`]).
            while let Some(reading) = answered.next_row().map_err(|failed| refused(&failed))? {
                let mut texts: Vec<(usize, String)> = Vec::new();
                let mut read = Vec::with_capacity(columns);
                for (at, column) in described.iter().enumerate().take(columns) {
                    let body = reading.column(at).map_err(|failed| refused(&failed))?;
                    let scalar = column.scalar(body).map_err(|failed| refused(&failed))?;
                    read.push(match scalar {
                        nvs_db::PgScalar::Int(number) => Some(number),
                        nvs_db::PgScalar::Text(text) => {
                            texts.push((at, row_text(&text)?));
                            None
                        }
                        _ => None,
                    });
                }
                rows.push(Read { ints: read, texts });
            }
            let affected = answered.affected();
            spans.note(answered.span());
            Ok(Counted { rows, affected })
        }
        Queued::Framed(mut connection) => match framed {
            Framing::One(sql, bound) => {
                framed_statement(&mut connection, sql, bound, columns, block, refused, spans)
            }
            Framing::Pair(split, first, then) => {
                framed_pair(&mut connection, &split, first, then, block, refused, spans)
            }
        },
    }
}

/// The queue's statements as MySQL and MariaDB take them: one text and its binding, or a
/// [`Split`] and the binding of each half.
///
/// **Two bindings for a pair, where [`Tds::Pair`] has one**, because a `?` is a position: each half
/// binds the values it names in the order it names them, which is [`Sent::Pair`]'s reading too.
enum Framing<'v> {
    /// One statement, whose rows and count are the member's whole answer.
    One(&'static str, &'v [Option<&'v [u8]>]),
    /// A [`Split`]'s two statements inside one transaction, whose counts add up —
    /// [`REQUEUE_MYSQL`].
    Pair(Split, &'v [Option<&'v [u8]>], &'v [Option<&'v [u8]>]),
}

/// [`counted_row`]'s framed arm for a [`Framing::Pair`], as [`tds_counted`] runs its pair.
///
/// **One moment because of the transaction**, which is [`Split`]'s meaning. Inside the caller's
/// own transaction `begin` is a `SAVEPOINT`, so the pair is still undone as one and still commits
/// with the write around it, for [`push_in_two`]'s reason.
///
/// # Errors
///
/// Whatever `refused` makes of a refusal, including the transaction commands'.
fn framed_pair(
    connection: &mut crate::db::Framed<'_>,
    split: &Split,
    first: &[Option<&[u8]>],
    then: &[Option<&[u8]>],
    block: &str,
    refused: &dyn Fn(&dyn std::fmt::Display) -> Fault,
    spans: &mut Spans,
) -> Result<Counted, Fault> {
    let opened = connection
        .begin(None, false)
        .map_err(|failed| refused(&failed))?;
    spans.named(block, opened);
    let both = framed_statement(connection, split.first, first, 0, block, refused, spans).and_then(
        |head| {
            framed_statement(connection, split.then, then, 0, block, refused, spans).map(|tail| {
                Counted {
                    rows: Vec::new(),
                    affected: Some(
                        head.affected
                            .unwrap_or(0)
                            .saturating_add(tail.affected.unwrap_or(0)),
                    ),
                }
            })
        },
    );
    match both {
        Ok(counted) => {
            let closed = connection.commit().map_err(|failed| refused(&failed))?;
            spans.named(block, closed);
            Ok(counted)
        }
        Err(failed) => {
            // Best effort, and the member's own refusal is what the caller hears, for
            // [`push_in_two`]'s reason.
            let _undone = connection.roll_back();
            Err(failed)
        }
    }
}

/// One MySQL or MariaDB statement, drained, and each row's requested columns.
///
/// # Errors
///
/// Whatever `refused` makes of the server's refusal, and a [`Fault::fatal`] for a row narrower than
/// the result set described it, which is [`counted_row`]'s reading of that as a `nvs-db` bug.
fn framed_statement(
    connection: &mut crate::db::Framed<'_>,
    sql: &str,
    bound: &[Option<&[u8]>],
    columns: usize,
    block: &str,
    refused: &dyn Fn(&dyn std::fmt::Display) -> Fault,
    spans: &mut Spans,
) -> Result<Counted, Fault> {
    let mut answered = connection
        .query(sql, bound)
        .map_err(|failed| refused(&failed))?;
    crate::db::name_span(&mut answered, Some(block));
    // Cloned for the PostgreSQL arm's reason and for one more: this driver reads a value against
    // the definition it arrived under, so the definitions outlive the borrow the rows are read
    // through.
    let described = answered.columns().to_vec();
    let mut rows: Vec<Read> = Vec::new();
    while let Some(reading) = answered.next_row().map_err(|failed| refused(&failed))? {
        let mut texts: Vec<(usize, String)> = Vec::new();
        let mut read = Vec::with_capacity(columns);
        for (at, column) in described.iter().enumerate().take(columns) {
            // Unreachable from source: `nvs-db` decodes one value per definition, so a row is
            // exactly as wide as the result set said, and the statement is this module's own text
            // rather than anything a program wrote. `Core\Db`'s walk states the same reading — it
            // is a `fatal` because a narrower row is that crate disagreeing with itself and not
            // something a statement can ask for.
            let body = reading.value(at).ok_or_else(|| {
                Fault::fatal(format!(
                    "the row has no column {at}, where the result set described {}",
                    described.len()
                ))
            })?;
            let scalar = nvs_db::mysql::scalar(column, body).map_err(|failed| refused(&failed))?;
            read.push(match scalar {
                nvs_db::MySqlScalar::Int(number) => Some(number),
                // The type map's `uint` row: MySQL answers `count` as `bigint unsigned`, so the
                // two counters that are not cast land here rather than above.
                nvs_db::MySqlScalar::UInt(number) => i64::try_from(number).ok(),
                nvs_db::MySqlScalar::Text(text) => {
                    texts.push((at, row_text(text)?));
                    None
                }
                _ => None,
            });
        }
        rows.push(Read { ints: read, texts });
    }
    let affected = answered.affected();
    spans.note(answered.span());
    Ok(Counted { rows, affected })
}

/// The queue's statements as SQL Server takes them: one text, or the pair a dialect with no
/// data-modifying common table expression writes instead.
///
/// **No binding of its own**, where [`Sent`] carries one: this driver's markers are numbered, so
/// both halves of the one pair bind the array their member already built for PostgreSQL, and a
/// variant holding two would be describing a difference the dialect does not have.
enum Tds {
    /// One statement, whose row and count are the member's whole answer.
    One(&'static str),
    /// A [`Split`]'s two statements inside one transaction, whose counts add up —
    /// [`DELETE_SQLSERVER`] and [`REQUEUE_SQLSERVER`], the members with no single-statement shape
    /// on this backend.
    Pair(Split),
}

/// [`counted_row`]'s SQL Server arm, and the one that may open a transaction of its own.
///
/// **A [`Tds::Pair`] is one moment because of the transaction and not because of the text**, which
/// is [`DELETE_SQLSERVER`]'s own argument for why the pair may not be run as two — a receipt that
/// deleted from one table and not the other would leave `status` answering about a job `delete`
/// reported removed. The level is whatever the request left the connection at, for
/// [`push_in_tds`]'s reason: inside the caller's own transaction `begin` is a `SAVE TRANSACTION`,
/// so the pair is still undone as one and still commits with the write around it.
///
/// # Errors
///
/// Whatever `refused` makes of a refusal, including the transaction commands'.
fn tds_counted(
    tds: &mut nvs_db::TdsConn,
    sent: Tds,
    bound: &[Option<&[u8]>],
    columns: usize,
    block: &str,
    refused: &dyn Fn(&dyn std::fmt::Display) -> Fault,
    spans: &mut Spans,
) -> Result<Counted, Fault> {
    let split = match sent {
        Tds::One(sql) => return tds_statement(tds, sql, bound, columns, block, refused, spans),
        Tds::Pair(split) => split,
    };
    let opened = tds.begin(None, false).map_err(|failed| refused(&failed))?;
    spans.named(block, opened);
    let both = match tds_statement(tds, split.first, bound, 0, block, refused, spans) {
        Ok(head) => {
            tds_statement(tds, split.then, bound, 0, block, refused, spans).map(|tail| Counted {
                rows: Vec::new(),
                affected: Some(
                    head.affected
                        .unwrap_or(0)
                        .saturating_add(tail.affected.unwrap_or(0)),
                ),
            })
        }
        Err(failed) => Err(failed),
    };
    match both {
        Ok(counted) => {
            let closed = tds.commit().map_err(|failed| refused(&failed))?;
            spans.named(block, closed);
            Ok(counted)
        }
        Err(failed) => {
            // Best effort, and the member's own refusal is what the caller hears — [`push_in_two`]
            // states the reading, and a poisoned connection is `nvs-db`'s to close either way.
            let _undone = tds.roll_back();
            Err(failed)
        }
    }
}

/// One T-SQL statement, drained, and the first row's requested columns as integers.
///
/// # Errors
///
/// Whatever `refused` makes of the server's refusal, and a [`Fault::fatal`] for a row narrower than
/// the result set described it, which is [`counted_row`]'s reading of that as a `nvs-db` bug.
fn tds_statement(
    tds: &mut nvs_db::TdsConn,
    sql: &str,
    bound: &[Option<&[u8]>],
    columns: usize,
    block: &str,
    refused: &dyn Fn(&dyn std::fmt::Display) -> Fault,
    spans: &mut Spans,
) -> Result<Counted, Fault> {
    let mut answered = tds.query(sql, bound).map_err(|failed| refused(&failed))?;
    crate::db::name_span(&mut answered, Some(block));
    // Cloned before the first row, for [`counted_row`]'s two other wire arms' reason: a value is
    // read against the definition it arrived under, and the definitions outlive the borrow the rows
    // are read through.
    let described: Vec<nvs_db::tds::TdsColumn> = answered.columns().to_vec();
    let mut rows: Vec<Read> = Vec::new();
    // Every row is read before the answer is judged, for the PostgreSQL arm's reason: the
    // connection has to be back at a message boundary before this returns, or the next statement on
    // it — the caller's own, or this member's second half — meets a busy one.
    while let Some(reading) = answered.next_row().map_err(|failed| refused(&failed))? {
        let mut texts: Vec<(usize, String)> = Vec::new();
        let mut read = Vec::with_capacity(columns);
        for (at, column) in described.iter().enumerate().take(columns) {
            // Unreachable from source and fatal for the framed arm's reason: `nvs-db` decodes one
            // value per described column, so a row is exactly as wide as this loop.
            let body = reading.column(at).ok_or_else(|| {
                Fault::fatal(format!(
                    "the row has no column {at}, where the result set described {}",
                    described.len()
                ))
            })?;
            let scalar = nvs_db::tds::scalar(column, body).map_err(|failed| refused(&failed))?;
            read.push(match scalar {
                nvs_db::tds::TdsScalar::Int(number) => Some(number),
                nvs_db::tds::TdsScalar::Text(text) => {
                    texts.push((at, row_text(&text)?));
                    None
                }
                _ => None,
            });
        }
        rows.push(Read { ints: read, texts });
    }
    let affected = answered.affected();
    spans.note(answered.span());
    Ok(Counted { rows, affected })
}

/// The queue's statements as SQLite takes them: the text, and the values typed rather than
/// rendered.
///
/// **A form of its own and not a third `&[Option<&[u8]>]`**, because this driver binds a *value*
/// where the others bind a rendering of one — `nvs_db::SqliteConn::query` takes owned
/// [`nvs_db::SqliteValue`]s and `crates/nvs-db/src/sqlite.rs`'s `encode` is that conversion for
/// `Core\Db`. A `?` still binds by position, so the order and the count are [`STATUS_MYSQL`]'s and
/// the placeholder arithmetic beside it is unchanged.
/// A receipt's id as the storage class SQLite holds it in.
///
/// **Saturating rather than refusing**, where `crates/nvs-db/src/sqlite.rs`'s `encode` refuses: that
/// one is answering for a value a program wrote, and this is the jobs table's `integer primary
/// key`, which this backend cannot have issued past [`i64::MAX`]. A receipt that large names no
/// row, so the statement it goes into answers nothing — which is the member's own *no such job*
/// answer rather than a second wording of it.
fn sqlite_id(id: u64) -> nvs_db::SqliteValue {
    nvs_db::SqliteValue::Int(i64::try_from(id).unwrap_or(i64::MAX))
}

/// A queue, a tag or a payload as SQLite holds it: `TEXT`, or the `NULL` an absent option is.
fn sqlite_text(text: Option<&str>) -> nvs_db::SqliteValue {
    text.map_or(nvs_db::SqliteValue::Null, |held| {
        nvs_db::SqliteValue::Text(held.to_owned())
    })
}

enum Sent {
    /// One statement, whose row and count are the member's whole answer.
    One(&'static str, Vec<nvs_db::SqliteValue>),
    /// A [`Split`]'s two statements and the values each of them binds, whose counts add up —
    /// [`DELETE_SQLITE`] and [`REQUEUE_SQLITE`], the members with no single-statement shape on
    /// this backend.
    Pair(Split, Vec<nvs_db::SqliteValue>, Vec<nvs_db::SqliteValue>),
}

/// [`counted_row`]'s SQLite arm, and the one that may open a transaction of its own.
///
/// **A [`Sent::Pair`] is one moment because of the transaction and not because of the text**, which
/// is `rule:concurrency/claiming-is-one-statement`'s mechanism on this backend and
/// [`DELETE_SQLITE`]'s own argument for why the pair may not be run as two. Which transaction that
/// is, and why a deferred one would fail under exactly the concurrency it exists to survive, is
/// [`sqlite_transaction`]'s.
///
/// # Errors
///
/// Whatever `refused` makes of a refusal, including the transaction commands'.
fn sqlite_counted(
    sqlite: &nvs_db::SqliteConn,
    sent: Sent,
    columns: usize,
    block: &str,
    refused: &dyn Fn(&dyn std::fmt::Display) -> Fault,
    spans: &mut Spans,
) -> Result<Counted, Fault> {
    let (split, first, then) = match sent {
        Sent::One(sql, values) => {
            let mut ran = Vec::new();
            let counted = sqlite_statement(sqlite, sql, values, columns, &mut ran);
            spans.all_named(block, ran);
            return counted.map_err(|failed| refused(&failed));
        }
        Sent::Pair(split, first, then) => (split, first, then),
    };
    let (head, tail) = (split.first, split.then);
    sqlite_transaction(sqlite, block, refused, spans, move |runs, ran| {
        let head = sqlite_statement(runs, head, first, 0, ran)?;
        let tail = sqlite_statement(runs, tail, then, 0, ran)?;
        Ok(Counted {
            rows: Vec::new(),
            affected: Some(
                head.affected
                    .unwrap_or(0)
                    .saturating_add(tail.affected.unwrap_or(0)),
            ),
        })
    })
}

/// One SQLite statement, drained, with its `query` span
/// (`rule:observability/a-query-is-a-trace-event`) opened here rather than by the driver.
///
/// **The count is a write's and never a read's.** `nvs_db::SqliteRows::affected` answers what the
/// last data-changing statement on this *connection* reported, so a `select` would read whatever
/// wrote before it; a member asking for columns is asking for a row, and [`Counted::touched`] is
/// not what it reads. `crates/nvs-stdlib/src/db/execute.rs`'s two SQLite walks split the same way
/// and for the same reason.
///
/// The span is this module's on this backend alone, for that module's reason: there is no round
/// trip for a driver-side one to time, and what it does time is the handoff to `nvs_host::blocking`
/// and back.
///
/// # Errors
///
/// What SQLite refused.
fn sqlite_statement(
    runs: &dyn nvs_db::sqlite::RunsStatements,
    sql: &str,
    values: Vec<nvs_db::SqliteValue>,
    columns: usize,
    ran: &mut Vec<nvs_db::QuerySpan>,
) -> std::io::Result<Counted> {
    let mut span = nvs_db::QuerySpan::opened(nvs_db::Driver::Sqlite, sql);
    let mut answered = runs.query(sql, values)?;
    let mut rows: Vec<Read> = Vec::new();
    // Every row is read for [`counted_row`]'s reason, and here the set is in hand before the first
    // one is looked at: this driver steps the whole result on the blocking pool.
    while let Some(reading) = answered.next_row() {
        span.row();
        let mut texts: Vec<(usize, String)> = Vec::new();
        let ints = reading
            .into_iter()
            .take(columns)
            .enumerate()
            .map(|(at, cell)| match cell {
                nvs_db::SqliteValue::Int(number) => Some(number),
                nvs_db::SqliteValue::Text(text) => {
                    texts.push((at, text));
                    None
                }
                _ => None,
            })
            .collect();
        rows.push(Read { ints, texts });
    }
    let affected = (columns == 0).then(|| answered.affected());
    span.finished(affected);
    ran.push(span);
    Ok(Counted { rows, affected })
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue::status(Queue\Id $job): Queue\State` — `rule:concurrency/queue-members` and `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`.
    ///
    /// **The receipt is the whole argument**, because it carries the queue as well as the row: a
    /// member taking a bare id would have to be told the queue beside it or search every one, and
    /// the first is what [`ID`] exists to spare the caller.
    ///
    /// **One statement over both of the queue's tables**, so the answer describes one instant.
    /// [`STATUS_POSTGRES`] owns why that is two arms rather than two queries, and the reading it
    /// rests on is `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s: a job that
    /// ran out of attempts is moved rather than deleted, so there is a row to answer from until an
    /// operator removes one.
    ///
    /// **What it spends:** one statement, on the connection the request either already held or now
    /// holds for the rest of it. [`nvs_core_queue_push`]'s reading of
    /// `rule:concurrency/enqueue-commits-with-your-write` applies unchanged in the
    /// other direction — a `status` inside a transaction on that connection sees that
    /// transaction's own enqueues, because it is the same connection and not a second one.
    fn nvs_core_queue_status(ctx, args: [1]) {
        let (id, queue, token) = job_of(args[0], STATUS_OF)?;
        let block = configured_queue(ctx, STATUS_OF)?.connection;
        // Shared, for `push`'s reason: reading a job's state on a second connection would be
        // reading it from outside whatever transaction the request has open on the first.
        let handle = crate::db::open_named(ctx, &block, true, None, STATUS_OF)?;
        let sending: [Option<Vec<u8>>; 3] = [
            Some(id.to_string().into_bytes()),
            Some(queue.clone().into_bytes()),
            Some(token.clone().into_bytes()),
        ];
        let bound: Vec<Option<&[u8]>> = sending.iter().map(|one| one.as_deref()).collect();
        let stored = stored_name(queue.as_bytes());
        let named = with_stored(&bound, 1, &stored);
        let twice: Vec<Option<&[u8]>> = named.iter().chain(named.iter()).copied().collect();
        let refused_by_server = |refused: &dyn std::fmt::Display| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{STATUS_OF}: reading job {id} back from `{JOBS_TABLE}` and `{DEAD_TABLE}` on \
                     `[db.{block}]` was refused: {refused} — `nvs queue migrate` is what creates \
                     those tables"
                ),
            )
        };
        // `rule:observability/a-query-is-a-trace-event`'s event, as `push` files it and for the reason given there.
        let mut spans = Spans::of(ctx, &block);
        let counted = counted_row(
            queue_connection(ctx, handle, STATUS_OF)?,
            (STATUS_POSTGRES, &bound),
            // The same two values a second time, which is [`STATUS_MYSQL`]'s whole difference: a
            // `?` cannot be named twice where a `$1` can.
            Framing::One(STATUS_MYSQL, &twice),
            // The array the first dialect binds, for the other half of that difference: a `@p1`
            // carries its own number, so the id and the queue go out once each however often
            // [`STATUS_SQLSERVER`]'s two arms read them.
            (Tds::One(STATUS_SQLSERVER), &named),
            // That text and that order, bound as values rather than as their octets.
            &|| {
                Sent::One(
                    STATUS_SQLITE,
                    vec![
                        sqlite_id(id),
                        sqlite_text(Some(&queue)),
                        sqlite_text(Some(&token)),
                        sqlite_id(id),
                        sqlite_text(Some(&queue)),
                        sqlite_text(Some(&token)),
                    ],
                )
            },
            STATUS_COLUMNS,
            &block,
            &refused_by_server,
            &mut spans,
        )?;
        // Filed as `push` files it, and before the answer is judged for the same reason: the
        // statement ran either way, and a trace showing it is what
        // `rule:observability/a-query-is-a-trace-event` asks for.
        spans.file(ctx);
        let read = counted.first().ok_or_else(|| {
            Fault::thrown(format!(
                "{STATUS_OF}: no job {id} is in the `{queue}` queue on `[db.{block}]`. The job \
                 was deleted, or the id is not one that `push` returned on this database"
            ))
        })?;
        job_status(&read, (id, queue, token), STATUS_OF)
    }
}

/// One `Core\Queue\JobStatus` out of one row of a `status` or a `jobs` statement, whose first
/// [`STATUS_COLUMNS`] columns are [`STATUS_POSTGRES`]'s, and the receipt the row is for.
///
/// # Errors
///
/// A thrown `IOError` for an integer column that is not a whole number, or a state no case names.
fn job_status(
    read: &Read,
    (id, queue, token): (u64, String, String),
    member: &str,
) -> Result<Value, Fault> {
    let column = |at: usize| read.ints.get(at).copied().flatten();
    // Every integer column is thrown about rather than fatal, for the reason the state's
    // refusal below gives.
    let whole = |at: usize| {
        column(at).ok_or_else(|| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{member}: the `{}` of job {id} in `{JOBS_TABLE}` or `{DEAD_TABLE}` is not \
                     a whole number — the table was changed by something other than \
                     `nvs queue migrate` and the workers",
                    STATUS_COLUMN_NAMES[at]
                ),
            )
        })
    };
    let ordinal = whole(0)?;
    // Both refusals of what the column holds are thrown rather than fatal, because the column
    // is written by a worker and read here, and a program holding the connection can write it
    // too: a value no case names is a table this build does not understand, which is a
    // deployment's problem the program may catch and not an invariant of this module.
    let &(name, case) = STATE
        .cases
        .iter()
        .find(|(_, value)| *value == ordinal)
        .ok_or_else(|| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{member}: job {id} is in state {ordinal}, which no `{STATE_NAME}` case \
                     names — `nvs queue migrate` and this runtime are at different versions"
                ),
            )
        })?;
    let count = |at: usize| whole(at).map(|held| Value::uint(u64::try_from(held).unwrap_or(0)));
    let next_run_at = if name == "Pending" {
        instant_of_millis(whole(3)?)
    } else {
        Value::null()
    };
    let failed_at = match (name, column(4)) {
        ("Dead", Some(millis)) => instant_of_millis(millis),
        _ => Value::null(),
    };
    let last_error = read
        .texts
        .iter()
        .find(|(at, _)| *at == STATUS_ERRORS_AT)
        .and_then(|(_, errors)| last_attempt_error(errors))
        .unwrap_or_else(Value::null);
    Ok(crate::instance::build(
        &JOB_STATUS,
        [
            Value::int(case),
            count(1)?,
            count(2)?,
            next_run_at,
            failed_at,
            last_error,
            built_id((id, queue, token)),
        ],
    ))
}

/// The column of every `status` statement that holds the `errors` document.
const STATUS_ERRORS_AT: usize = 5;

/// Each `status` column's name, for a refusal that names the one it could not read.
const STATUS_COLUMN_NAMES: [&str; STATUS_COLUMNS] = [
    "state",
    "attempts",
    "max_attempts",
    "run_at",
    "failed_at",
    "errors",
];

/// A `Core\Time\Instant` at `millis` since the epoch, or `null` for one past the range an
/// `Instant` has, which only a hand-edited row can hold.
fn instant_of_millis(millis: i64) -> Value {
    crate::time::instant_at_nanos(i128::from(millis) * 1_000_000)
        .map_or_else(Value::null, crate::time::instant_built)
}

/// The text of the last entry of a JSON array, or `None` for an empty array or a text that is not
/// an array.
///
/// No entry but the last is built ([`each_entry`]).
fn last_entry(errors: &str) -> Option<&serde_json::value::RawValue> {
    let mut last = None;
    each_entry(errors, |entry| last = Some(entry))?;
    last
}

/// Calls `seen` with the text of each entry of a JSON array, in order, or returns `None` for a text
/// that is not an array. `seen` may have run for the entries before the fault.
///
/// Each entry is checked and borrowed from `errors`. **What it spends:** no allocation. The time
/// grows with the array, which has at most [`ERRORS_KEPT`] entries of at most [`MESSAGE_CAP`]
/// characters each.
fn each_entry<'a>(
    errors: &'a str,
    seen: impl FnMut(&'a serde_json::value::RawValue),
) -> Option<()> {
    use serde::de::{Deserializer as _, SeqAccess, Visitor};
    use serde_json::value::RawValue;

    struct Each<F>(F);
    impl<'de, F: FnMut(&'de RawValue)> Visitor<'de> for Each<F> {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array")
        }
        fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<(), A::Error> {
            while let Some(entry) = seq.next_element::<&'de RawValue>()? {
                (self.0)(entry);
            }
            Ok(())
        }
    }

    let mut reader = serde_json::Deserializer::from_str(errors);
    reader.deserialize_seq(Each(seen)).ok()?;
    reader.end().ok()
}

/// What a status reads of one entry of the `errors` document. Every other field is skipped, and a
/// text with no escape is borrowed, so an entry of any size builds no tree of values.
#[derive(serde::Deserialize)]
struct AttemptEntry<'a> {
    at: i64,
    #[serde(borrow)]
    class: std::borrow::Cow<'a, str>,
    #[serde(borrow)]
    message: std::borrow::Cow<'a, str>,
    /// Read apart, because an entry whose wait is no whole number still has its message.
    #[serde(borrow, default, rename = "retryAfter")]
    retry_after: Option<&'a serde_json::value::RawValue>,
}

/// The last entry of a job's `errors` document as a `Core\Queue\AttemptError`, or `None` when the
/// document has no entry this reader understands.
///
/// **`None` and not a refusal for a document it cannot read.** The worker is the only writer
/// ([`attempt_errors`]), and that function already replaces a document it cannot parse rather
/// than failing on it. A status that threw over its error history would hide the state, which is
/// the part a caller always needs.
fn last_attempt_error(errors: &str) -> Option<Value> {
    let text = last_entry(errors)?.get();
    // A text with an escape is copied once, through a buffer that doubles.
    if !nvs_runtime::budget::affords(text.len().saturating_mul(3)) {
        return None;
    }
    let last: AttemptEntry<'_> = serde_json::from_str(text).ok()?;
    let started_at = crate::time::instant_at_nanos(i128::from(last.at) * 1_000_000)?;
    // Milliseconds, as [`attempt_errors`] writes them, and absent for an error with no hint and
    // for a give-up, which has no wait.
    // A wait below zero is no wait, and only a hand-written row can hold one.
    let retry_after = last
        .retry_after
        .and_then(|wait| wait.get().parse::<i64>().ok())
        .filter(|millis| *millis >= 0)
        .map_or_else(Value::null, |millis| {
            crate::time::duration_of(millis.saturating_mul(1_000_000))
        });
    // The worker caps every message it writes, and the reader caps again, so a row written by
    // hand cannot give a longer one.
    Some(crate::instance::build(
        &ATTEMPT_ERROR,
        [
            Value::text(&last.class),
            Value::text(&capped(&last.message)),
            crate::time::instant_built(started_at),
            retry_after,
        ],
    ))
}

nvs_runtime::nvs_helper! {
    /// `$status->state(): Core\Queue\State`.
    fn nvs_core_queue_job_status_state(_ctx, args: [1]) {
        crate::instance::read_slot(args, &JOB_STATUS, 0, "state")
    }
}

nvs_runtime::nvs_helper! {
    /// `$status->attempts(): uint`.
    fn nvs_core_queue_job_status_attempts(_ctx, args: [1]) {
        crate::instance::read_slot(args, &JOB_STATUS, 1, "attempts")
    }
}

nvs_runtime::nvs_helper! {
    /// `$status->maximumAttempts(): uint`.
    fn nvs_core_queue_job_status_maximum_attempts(_ctx, args: [1]) {
        crate::instance::read_slot(args, &JOB_STATUS, 2, "maximumAttempts")
    }
}

nvs_runtime::nvs_helper! {
    /// `$status->nextRunAt(): ?Core\Time\Instant`.
    fn nvs_core_queue_job_status_next_run_at(_ctx, args: [1]) {
        crate::instance::read_slot(args, &JOB_STATUS, 3, "nextRunAt")
    }
}

nvs_runtime::nvs_helper! {
    /// `$status->failedAt(): ?Core\Time\Instant`.
    fn nvs_core_queue_job_status_failed_at(_ctx, args: [1]) {
        crate::instance::read_slot(args, &JOB_STATUS, 4, "failedAt")
    }
}

nvs_runtime::nvs_helper! {
    /// `$status->lastError(): ?Core\Queue\AttemptError`.
    fn nvs_core_queue_job_status_last_error(_ctx, args: [1]) {
        crate::instance::read_slot(args, &JOB_STATUS, 5, "lastError")
    }
}

nvs_runtime::nvs_helper! {
    /// `$status->id(): Core\Queue\Id` — the receipt [`job_status`] built from the row's id, its
    /// queue and its token.
    fn nvs_core_queue_job_status_id(_ctx, args: [1]) {
        crate::instance::read_slot(args, &JOB_STATUS, 6, "id")
    }
}

nvs_runtime::nvs_helper! {
    /// `$error->errorClass(): string`.
    fn nvs_core_queue_attempt_error_error_class(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ATTEMPT_ERROR, 0, "errorClass")
    }
}

nvs_runtime::nvs_helper! {
    /// `$error->message(): tainted string`.
    fn nvs_core_queue_attempt_error_message(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ATTEMPT_ERROR, 1, "message")
    }
}

nvs_runtime::nvs_helper! {
    /// `$error->startedAt(): Core\Time\Instant`.
    fn nvs_core_queue_attempt_error_started_at(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ATTEMPT_ERROR, 2, "startedAt")
    }
}

nvs_runtime::nvs_helper! {
    /// `$error->retryAfter(): ?Core\Time\Duration`.
    fn nvs_core_queue_attempt_error_retry_after(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ATTEMPT_ERROR, 3, "retryAfter")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue::cancel(Queue\Id $job): bool` — `rule:concurrency/queue-members`.
    ///
    /// **It answers a `bool`**, and that is a decision rather than a liberty: the member's own
    /// semantics are a race it can lose (`rule:concurrency/cancel-is-a-race-it-can-lose`) — a
    /// worker may claim the job at any moment, and it is the *ordinary* outcome for a job cancelled
    /// late, not an unlucky one — so a caller has no other way to learn whether the work is still
    /// going to happen. A `void` spelling would make "cancelled" and "too late" look identical at
    /// the call site, and throwing for the second would make the commonest race an exception.
    /// `rule:concurrency/queue-members` carries the annotation, so there is one home for it.
    ///
    /// **The state test is in [`CANCEL_POSTGRES`] and not here**, which is why nothing in this body reads
    /// the job's state first. The whole member is one statement for the reason `push` is: two would
    /// be two moments and the answer would be about the earlier one.
    ///
    /// **What it spends:** one statement, on the connection the request either already held or now
    /// holds for the rest of it — so a cancel inside a transaction on that connection is undone
    /// with it if that transaction rolls back, exactly as an enqueue commits with it
    /// (`rule:concurrency/enqueue-commits-with-your-write`).
    fn nvs_core_queue_cancel(ctx, args: [1]) {
        let (id, queue, token) = job_of(args[0], CANCEL_OF)?;
        let block = configured_queue(ctx, CANCEL_OF)?.connection;
        // Shared, for `push`'s reason: cancelling on a second connection would be cancelling from
        // outside whatever transaction the request has open on the first, and a rolled-back
        // request would have taken a job out of the queue anyway.
        let handle = crate::db::open_named(ctx, &block, true, None, CANCEL_OF)?;
        let sending: [Option<Vec<u8>>; 3] = [
            Some(id.to_string().into_bytes()),
            Some(queue.clone().into_bytes()),
            Some(token.clone().into_bytes()),
        ];
        let bound: Vec<Option<&[u8]>> = sending.iter().map(|one| one.as_deref()).collect();
        let stored = stored_name(queue.as_bytes());
        let named = with_stored(&bound, 1, &stored);
        let refused_by_server = |refused: &dyn std::fmt::Display| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{CANCEL_OF}: taking job {id} out of `{JOBS_TABLE}` on `[db.{block}]` was \
                     refused: {refused} — `nvs queue migrate` is what creates that table"
                ),
            )
        };
        // `rule:observability/a-query-is-a-trace-event`'s event, as `push` files it and for the reason given there.
        let mut spans = Spans::of(ctx, &block);
        // No column is read: `returning id` is in [`CANCEL_POSTGRES`] to make the affected count
        // observable and nothing reads the id, since the caller already holds it —
        // [`Counted::touched`] is that reading, and the one [`CANCEL_MYSQL`] answers without a
        // row at all.
        let counted = counted_row(
            queue_connection(ctx, handle, CANCEL_OF)?,
            (CANCEL_POSTGRES, &bound),
            Framing::One(CANCEL_MYSQL, &named),
            (Tds::One(CANCEL_SQLSERVER), &named),
            &|| {
                Sent::One(
                    CANCEL_SQLITE,
                    vec![
                        sqlite_id(id),
                        sqlite_text(Some(&queue)),
                        sqlite_text(Some(&token)),
                    ],
                )
            },
            0,
            &block,
            &refused_by_server,
            &mut spans,
        )?;
        // As `push`: taken while the rows still lend the span out, filed once they have let the
        // context go. A cancel that lost the race to a claim is a statement like any other and
        // files one.
        spans.file(ctx);
        Ok(Value::bool(counted.touched()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue::delete(Queue\Id $job): bool` — `rule:concurrency/queue-deletion-is-explicit-and-bounded`.
    ///
    /// **[`nvs_core_queue_cancel`]'s twin, down to the `bool`**, and the difference between them is
    /// the whole of what the two members are for: `cancel` changes a state and leaves a row `status`
    /// can still answer about, and this removes the row.
    /// `rule:concurrency/queue-deletion-is-explicit-and-bounded` is the one home for which states
    /// each of them reaches.
    ///
    /// **The grant is asked first, before the queue's block is read and before anything is
    /// opened.** `rule:security/capability-check-at-the-door` puts the check at the door, and the
    /// ordering here is [`nvs_runtime::capability::pin_host`]'s: a caller outside the grant is
    /// refused whether or not the deployment configures a queue at all, so the difference between
    /// the two refusals cannot be read as a probe for what this program is wired to.
    ///
    /// **The queue it is asked about is the receipt's own**, which is what makes a scope possible
    /// here at all: a `Queue\Id` carries the queue beside the row number ([`ID`]), so the name the
    /// grant is matched against is one the program wrote at its own `push` rather than one this
    /// member had to be handed. There is no static half to this — the name arrives at run time —
    /// and `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s other member is where a
    /// written one is refused while checking.
    ///
    /// **Both tables in one statement, and the claimed row refused inside it.** [`DELETE_POSTGRES`]
    /// owns why the two arms are one moment rather than two, and why the state test is in the text
    /// instead of in a read above it: a job dead-lettered between the two round trips of a
    /// read-then-delete is exactly the row this member exists to leave alone.
    ///
    /// **What it spends:** one statement, on the connection the request either already held or now
    /// holds for the rest of it — so a delete inside a transaction on that connection is undone
    /// with it if that transaction rolls back, exactly as an enqueue commits with it
    /// (`rule:concurrency/enqueue-commits-with-your-write`).
    fn nvs_core_queue_delete(ctx, args: [1]) {
        let (id, queue, token) = job_of(args[0], DELETE_OF)?;
        nvs_runtime::capability::require(
            ctx,
            nvs_config::Cap::QueuePurge,
            nvs_config::capability::Scope::Name(&queue),
            DELETE_OF,
        )?;
        let block = configured_queue(ctx, DELETE_OF)?.connection;
        // Shared, for `push`'s reason: removing on a second connection would be removing from
        // outside whatever transaction the request has open on the first, and a rolled-back
        // request would have destroyed the row anyway.
        let handle = crate::db::open_named(ctx, &block, true, None, DELETE_OF)?;
        let sending: [Option<Vec<u8>>; 3] = [
            Some(id.to_string().into_bytes()),
            Some(queue.clone().into_bytes()),
            Some(token.clone().into_bytes()),
        ];
        let bound: Vec<Option<&[u8]>> = sending.iter().map(|one| one.as_deref()).collect();
        let stored = stored_name(queue.as_bytes());
        let named = with_stored(&bound, 1, &stored);
        let refused_by_server = |refused: &dyn std::fmt::Display| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{DELETE_OF}: removing job {id} from `{JOBS_TABLE}` and `{DEAD_TABLE}` on \
                     `[db.{block}]` was refused: {refused} — `nvs queue migrate` is what creates \
                     those tables"
                ),
            )
        };
        // `rule:observability/a-query-is-a-trace-event`'s event, as `push` files it and for the reason given there.
        let mut spans = Spans::of(ctx, &block);
        // No column is read, for [`nvs_core_queue_cancel`]'s reason: [`DELETE_POSTGRES`]'s
        // `returning id` is there to make the removal observable and the caller already holds the
        // id, so [`Counted::touched`] is the whole answer — and it is what [`DELETE_MYSQL`] gives
        // on the framed dialect, which answers a count and no row at all.
        let counted = counted_row(
            queue_connection(ctx, handle, DELETE_OF)?,
            (DELETE_POSTGRES, &bound),
            Framing::One(DELETE_MYSQL, &named),
            // A pair here too, and both halves bind the one receipt because the markers are
            // numbered: [`DELETE_SQLSERVER`] owns why neither other dialect's construct exists in
            // T-SQL, and the transaction around the two is what makes their counts one answer.
            (Tds::Pair(DELETE_SQLSERVER), &named),
            // A pair on this backend for [`DELETE_SQLITE`]'s own reason, and each arm binds the
            // receipt for itself because a `?` is a position: the two counts add up to the same
            // `bool` a single statement answers with.
            &|| {
                let receipt = vec![
                    sqlite_id(id),
                    sqlite_text(Some(&queue)),
                    sqlite_text(Some(&token)),
                ];
                Sent::Pair(DELETE_SQLITE, receipt.clone(), receipt)
            },
            0,
            &block,
            &refused_by_server,
            &mut spans,
        )?;
        // As `push`: taken while the rows still lend the span out, filed once they have let the
        // context go. A delete that found a claimed job sent a statement like any other.
        spans.file(ctx);
        Ok(Value::bool(counted.touched()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue::jobs(string $queue, Queue\State $state, int $limit): array<Queue\JobStatus>`
    /// — `rule:concurrency/queue-members`.
    ///
    /// **`delete`'s grant, asked first.** Each record carries the job's receipt, and a receipt is
    /// what `cancel` and `delete` act on, so listing another request's jobs is the power to stop
    /// them. The grant is asked before the `[queue]` block is read, for `delete`'s reason.
    ///
    /// **One statement, newest first, and which one is the state's.** A dead job is in
    /// [`DEAD_TABLE`], so `State::Dead` sends [`JOBS_DEAD_POSTGRES`]; every other case sends
    /// [`JOBS_POSTGRES`] with its ordinal.
    ///
    /// **What it spends:** one statement on the queue's connection, and at most `$limit` rows,
    /// which the call holds to `1..=`[`JOBS_LIMIT_MAX`]. Each row becomes one `JobStatus` with its
    /// `AttemptError` and its `Id`, so the answer is O(`$limit`) and nothing is held after it.
    fn nvs_core_queue_jobs(ctx, args: [3]) {
        afford_names(&args[..1], JOBS_OF)?;
        // Unreachable from source: the row types this parameter `string`, so a non-text argument
        // is refused at `E0401` first — [`nvs_core_queue_stats`]'s guard states the same judgement.
        let queue = args[0]
            .as_text()
            .ok_or_else(|| {
                Fault::fatal(format!(
                    "{JOBS_OF}: expected a `string` queue, got tag {}",
                    args[0].tag_byte()
                ))
            })?
            .to_owned();
        nvs_runtime::capability::require(
            ctx,
            nvs_config::Cap::QueuePurge,
            nvs_config::capability::Scope::Name(&queue),
            JOBS_OF,
        )?;
        let ordinal = args[1].as_int().ok_or_else(|| {
            Fault::fatal(format!(
                "{JOBS_OF}: expected a `{STATE_NAME}` case for `state`, got tag {}",
                args[1].tag_byte()
            ))
        })?;
        let (case, _) = STATE
            .cases
            .iter()
            .find(|(_, value)| *value == ordinal)
            .ok_or_else(|| {
                Fault::fatal(format!(
                    "{JOBS_OF}: `state` holds {ordinal}, which names no `{STATE_NAME}` case"
                ))
            })?;
        let dead = *case == "Dead";
        let limit = args[2].as_int().ok_or_else(|| {
            Fault::fatal(format!(
                "{JOBS_OF}: expected an `int` for `limit`, got tag {}",
                args[2].tag_byte()
            ))
        })?;
        if !(1..=JOBS_LIMIT_MAX).contains(&limit) {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{JOBS_OF}: `limit` must be from 1 to {JOBS_LIMIT_MAX}, and this one is {limit}"
                ),
            ));
        }
        let block = configured_queue(ctx, JOBS_OF)?.connection;
        // Shared, for `status`'s reason: a listing on a second connection would not see the jobs
        // the request's own open transaction pushed.
        let handle = crate::db::open_named(ctx, &block, true, None, JOBS_OF)?;
        // `rule:observability/a-query-is-a-trace-event`'s event, as `push` files it and for the reason given there.
        let mut spans = Spans::of(ctx, &block);
        let counted = jobs_counted(
            queue_connection(ctx, handle, JOBS_OF)?,
            (&queue, ordinal, dead, limit),
            &block,
            JOBS_OF,
            &mut spans,
        )?;
        // As `status`: filed before the rows are judged.
        spans.file(ctx);
        let table = if dead { DEAD_TABLE } else { JOBS_TABLE };
        let mut listed = nvs_runtime::NvsArray::with_capacity(counted.rows.len());
        for read in &counted.rows {
            let (id, token) = listed_receipt(read, &queue, table, JOBS_OF)?;
            listed.append(job_status(read, (id, queue.clone(), token), JOBS_OF)?);
        }
        Ok(Value::array(listed))
    }
}

/// The `id` and `token` of one row a `jobs` statement answered.
///
/// # Errors
///
/// An `IOError` for a row whose `id` is not a whole number: a hand-edited table, which `status`'s
/// reading throws about the same way.
fn listed_receipt(
    read: &Read,
    queue: &str,
    table: &str,
    member: &str,
) -> Result<(u64, String), Fault> {
    let id = read
        .ints
        .get(JOBS_ID_AT)
        .copied()
        .flatten()
        .and_then(|id| u64::try_from(id).ok())
        .ok_or_else(|| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{member}: a row of the `{queue}` queue in `{table}` has an `id` that is not \
                     a whole number"
                ),
            )
        })?;
    // A row written before the `token` column has none, and its receipt is the empty token
    // [`ID_TOKEN_SLOT`] describes, which matches no row.
    let token = read
        .texts
        .iter()
        .find(|(at, _)| *at == JOBS_TOKEN_AT)
        .map(|(_, token)| token.clone())
        .unwrap_or_default();
    Ok((id, token))
}

/// One `jobs` statement on `queued`: at most `limit` jobs of `queue` in the state `ordinal`
/// names, read from [`DEAD_TABLE`] when `dead`. `Core\Queue::jobs` and `nvs queue list` both send
/// it, so the command and the member list the same rows.
///
/// # Errors
///
/// An `IOError` naming the table when the server refuses the statement.
fn jobs_counted(
    queued: Queued<'_>,
    (queue, ordinal, dead, limit): (&str, i64, bool, i64),
    block: &str,
    member: &str,
    spans: &mut Spans,
) -> Result<Counted, Fault> {
    let queue_sent = queue.as_bytes().to_vec();
    let limit_sent = limit.to_string().into_bytes();
    let sending: Vec<Option<Vec<u8>>> = if dead {
        vec![Some(queue_sent), Some(limit_sent)]
    } else {
        vec![
            Some(queue_sent),
            Some(ordinal.to_string().into_bytes()),
            Some(limit_sent),
        ]
    };
    let bound: Vec<Option<&[u8]>> = sending.iter().map(|one| one.as_deref()).collect();
    let stored = stored_name(queue.as_bytes());
    let named = with_stored(&bound, 0, &stored);
    let (postgres, framed_text, sqlserver_text, sqlite_sql, table) = if dead {
        (
            JOBS_DEAD_POSTGRES,
            JOBS_DEAD_MYSQL,
            JOBS_DEAD_SQLSERVER,
            JOBS_DEAD_SQLITE,
            DEAD_TABLE,
        )
    } else {
        (
            JOBS_POSTGRES,
            JOBS_MYSQL,
            JOBS_SQLSERVER,
            JOBS_SQLITE,
            JOBS_TABLE,
        )
    };
    let refused_by_server = |refused: &dyn std::fmt::Display| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{member}: listing the `{queue}` queue's jobs in `{table}` on `[db.{block}]` was \
                 refused: {refused} — `nvs queue migrate` is what creates that table"
            ),
        )
    };
    // Every value is read once by every text, so each dialect binds the same values in the same
    // order.
    counted_row(
        queued,
        (postgres, &bound),
        Framing::One(framed_text, &named),
        (Tds::One(sqlserver_text), &named),
        &|| {
            let queued = sqlite_text(Some(queue));
            let bounded = nvs_db::SqliteValue::Int(limit);
            let values = if dead {
                vec![queued, bounded]
            } else {
                vec![queued, nvs_db::SqliteValue::Int(ordinal), bounded]
            };
            Sent::One(sqlite_sql, values)
        },
        JOBS_COLUMNS,
        block,
        &refused_by_server,
        spans,
    )
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue::retry(Queue\Id $job): bool` — `rule:concurrency/queue-members` and
    /// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`.
    ///
    /// **`delete`'s receipt and `delete`'s grant**, asked in `delete`'s order: the grant first,
    /// on the queue the receipt carries, before anything opens.
    ///
    /// **One move, and [`REQUEUE_POSTGRES`] owns what the row keeps.** The member answers whether
    /// a dead row matched the receipt: `false` for a job that is not dead, which is the ordinary
    /// answer for a second `retry` of the same job.
    ///
    /// **What it spends:** one statement on PostgreSQL, and a transaction of two on the other
    /// backends, on the connection the request either already held or now holds for the rest of
    /// it. A retry inside a transaction on that connection is undone with it if it rolls back.
    fn nvs_core_queue_retry(ctx, args: [1]) {
        let (id, queue, token) = job_of(args[0], RETRY_OF)?;
        nvs_runtime::capability::require(
            ctx,
            nvs_config::Cap::QueuePurge,
            nvs_config::capability::Scope::Name(&queue),
            RETRY_OF,
        )?;
        let block = configured_queue(ctx, RETRY_OF)?.connection;
        // Shared, for `delete`'s reason.
        let handle = crate::db::open_named(ctx, &block, true, None, RETRY_OF)?;
        let now = crate::time::wall_clock(ctx).map_or_else(now_millis, |at| at.as_millisecond());
        // `rule:observability/a-query-is-a-trace-event`'s event, as `push` files it and for the reason given there.
        let mut spans = Spans::of(ctx, &block);
        let counted = requeue_counted(
            queue_connection(ctx, handle, RETRY_OF)?,
            (id, &queue, &token),
            now,
            &block,
            RETRY_OF,
            &mut spans,
        )?;
        // As `push`: taken while the rows still lend the span out, filed once they have let the
        // context go.
        spans.file(ctx);
        Ok(Value::bool(counted.touched()))
    }
}

/// [`REQUEUE_POSTGRES`]'s move on `queued`, for the receipt `(id, queue, token)`, with `now` as
/// the job's next run. `Core\Queue::retry` and `nvs queue retry` both send it.
///
/// # Errors
///
/// An `IOError` naming both tables when the server refuses the move.
fn requeue_counted(
    queued: Queued<'_>,
    (id, queue, token): (u64, &str, &str),
    now: i64,
    block: &str,
    member: &str,
    spans: &mut Spans,
) -> Result<Counted, Fault> {
    // The receipt, then the instant: PostgreSQL and T-SQL read `$4` / `@p4` for `run_at`, and a
    // numbered marker carries its own position.
    let sending: [Option<Vec<u8>>; 4] = [
        Some(id.to_string().into_bytes()),
        Some(queue.as_bytes().to_vec()),
        Some(token.as_bytes().to_vec()),
        Some(now.to_string().into_bytes()),
    ];
    let bound: Vec<Option<&[u8]>> = sending.iter().map(|one| one.as_deref()).collect();
    // [`REQUEUE_MYSQL`]'s order: its insert names `run_at`'s `?` before the receipt.
    let stored = stored_name(queue.as_bytes());
    let named = with_stored(&bound, 1, &stored);
    let framed_first: Vec<Option<&[u8]>> = vec![named[3], named[0], named[1], named[2]];
    let refused_by_server = |refused: &dyn std::fmt::Display| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{member}: moving job {id} from `{DEAD_TABLE}` back to `{JOBS_TABLE}` on \
                 `[db.{block}]` was refused: {refused} — `nvs queue migrate` is what creates \
                 those tables"
            ),
        )
    };
    counted_row(
        queued,
        (REQUEUE_POSTGRES, &bound),
        Framing::Pair(REQUEUE_MYSQL, &framed_first, &named[..3]),
        (Tds::Pair(REQUEUE_SQLSERVER), &named),
        &|| {
            let receipt = vec![
                sqlite_id(id),
                sqlite_text(Some(queue)),
                sqlite_text(Some(token)),
            ];
            let mut first = vec![nvs_db::SqliteValue::Int(now)];
            first.extend(receipt.iter().cloned());
            Sent::Pair(REQUEUE_SQLITE, first, receipt)
        },
        0,
        block,
        &refused_by_server,
        spans,
    )
}

/// `bound` with the queue at `at` in the form [`stored_name`] wrote, for the statements MySQL,
/// MariaDB and SQL Server run.
fn with_stored<'a>(
    bound: &[Option<&'a [u8]>],
    at: usize,
    stored: &'a [u8],
) -> Vec<Option<&'a [u8]>> {
    let mut named = bound.to_vec();
    named[at] = Some(stored);
    named
}

/// The driver a plain connection speaks, as the send path the queue's statements take.
///
/// [`queue_connection`] for a caller that holds the connection itself and has no context:
/// `nvs queue list` and `nvs queue retry`, which open the operator's connection the way
/// `nvs queue migrate` does.
fn queued_of(connection: &mut nvs_db::Connection) -> Queued<'_> {
    match connection {
        nvs_db::Connection::Postgres(postgres) => Queued::Postgres(postgres),
        nvs_db::Connection::MySql(mysql) => Queued::Framed(crate::db::Framed::MySql(mysql)),
        nvs_db::Connection::MariaDb(maria) => Queued::Framed(crate::db::Framed::MariaDb(maria)),
        nvs_db::Connection::Sqlite(sqlite) => Queued::Sqlite(sqlite),
        nvs_db::Connection::SqlServer(tds) => Queued::SqlServer(tds),
    }
}

/// One job `nvs queue list` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The job's id, which `nvs queue retry` takes.
    pub id: u64,
    /// The attempts the job has used.
    pub attempts: i64,
    /// The attempts the job may use.
    pub maximum_attempts: i64,
    /// The newest error in the job's `errors` column as [`last_error`] reads it, and empty for a
    /// job that has not failed. The text is the program's, so a printer escapes it.
    pub last_error: String,
}

/// The `[queue]` state an operator names on the command line, as `Core\Queue\State`'s ordinal.
/// The match ignores case, so `dead` and `Dead` both name the dead state. `None` for a name no
/// case has.
#[must_use]
pub fn state_ordinal(name: &str) -> Option<i64> {
    STATE
        .cases
        .iter()
        .find(|(case, _)| case.eq_ignore_ascii_case(name))
        .map(|&(_, ordinal)| ordinal)
}

/// The names of `Core\Queue\State`'s cases, in their order, for a command's help and its refusal.
#[must_use]
pub fn state_names() -> Vec<&'static str> {
    STATE.cases.iter().map(|&(case, _)| case).collect()
}

/// `nvs queue list`: at most `limit` jobs of `queue` in the state `ordinal`, newest first, on a
/// connection the caller opened. The statement is `Core\Queue::jobs`' own.
///
/// **No grant is asked.** The caller is the operator's command, which runs over configuration
/// only a trusted account may write, as `nvs queue migrate` does.
///
/// # Errors
///
/// The text of the refusal: a limit outside `1..=1000`, a state no case names, a server that
/// refused the statement, or a row whose `id` is not a whole number.
pub fn listed(
    connection: &mut nvs_db::Connection,
    block: &str,
    queue: &str,
    ordinal: i64,
    limit: i64,
) -> Result<Vec<Listed>, String> {
    if !(1..=JOBS_LIMIT_MAX).contains(&limit) {
        return Err(format!(
            "the limit must be from 1 to {JOBS_LIMIT_MAX}, and this one is {limit}"
        ));
    }
    let Some(&(case, _)) = STATE.cases.iter().find(|(_, value)| *value == ordinal) else {
        return Err(format!("{ordinal} names no `{STATE_NAME}` case"));
    };
    let dead = case == "Dead";
    let table = if dead { DEAD_TABLE } else { JOBS_TABLE };
    let mut spans = Spans::unwatched();
    let counted = jobs_counted(
        queued_of(connection),
        (queue, ordinal, dead, limit),
        block,
        LIST_OF,
        &mut spans,
    )
    .map_err(|fault| fault_text(&fault))?;
    counted
        .rows
        .iter()
        .map(|read| {
            let (id, _) =
                listed_receipt(read, queue, table, LIST_OF).map_err(|fault| fault_text(&fault))?;
            let whole = |at: usize| read.ints.get(at).copied().flatten().unwrap_or(0);
            let last_error = read
                .texts
                .iter()
                .find(|(at, _)| *at == STATUS_ERRORS_AT)
                .map(|(_, errors)| last_error(errors))
                .unwrap_or_default();
            Ok(Listed {
                id,
                attempts: whole(1),
                maximum_attempts: whole(2),
                last_error,
            })
        })
        .collect()
}

/// `nvs queue retry`: the dead job `id` of `queue` moved back to waiting, on a connection the
/// caller opened. It returns `false` when no dead job of that queue has the id.
///
/// **Matched by the id and the queue alone.** [`DEAD_TOKEN_POSTGRES`] reads the job's token
/// first, and the move is then `Core\Queue::retry`'s own, sent with that token. No grant is asked,
/// for [`listed`]'s reason.
///
/// **What it spends:** two statements on PostgreSQL, and one more on the backends whose move is
/// a transaction of two.
///
/// # Errors
///
/// The text of a server's refusal.
pub fn requeued(
    connection: &mut nvs_db::Connection,
    block: &str,
    queue: &str,
    id: u64,
    now: i64,
) -> Result<bool, String> {
    let mut spans = Spans::unwatched();
    let id_sent = id.to_string().into_bytes();
    let bound: [Option<&[u8]>; 2] = [Some(&id_sent), Some(queue.as_bytes())];
    let stored = stored_name(queue.as_bytes());
    let named = with_stored(&bound, 1, &stored);
    let refused_by_server = |refused: &dyn std::fmt::Display| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{RETRY_COMMAND}: reading job {id} from `{DEAD_TABLE}` on `[db.{block}]` was \
                 refused: {refused} — `nvs queue migrate` is what creates that table"
            ),
        )
    };
    let found = counted_row(
        queued_of(connection),
        (DEAD_TOKEN_POSTGRES, &bound),
        Framing::One(DEAD_TOKEN_MYSQL, &named),
        (Tds::One(DEAD_TOKEN_SQLSERVER), &named),
        &|| {
            Sent::One(
                DEAD_TOKEN_SQLITE,
                vec![sqlite_id(id), sqlite_text(Some(queue))],
            )
        },
        1,
        block,
        &refused_by_server,
        &mut spans,
    )
    .map_err(|fault| fault_text(&fault))?;
    let Some(read) = found.first() else {
        return Ok(false);
    };
    // A row written before the `token` column has none, and the empty token matches no row, as
    // it does for a receipt.
    let token = read
        .texts
        .into_iter()
        .find(|(at, _)| *at == 0)
        .map(|(_, token)| token)
        .unwrap_or_default();
    let moved = requeue_counted(
        queued_of(connection),
        (id, queue, &token),
        now,
        block,
        RETRY_COMMAND,
        &mut spans,
    )
    .map_err(|fault| fault_text(&fault))?;
    Ok(moved.touched())
}

/// What a command prints for a fault one of the queue's statements raised.
fn fault_text(fault: &Fault) -> String {
    fault
        .text()
        .map_or_else(|| String::from("the statement failed"), str::to_owned)
}

/// Which of the queue's two tables a `purge`'s `{ state: … }` selects, and the ordinal that table's
/// statement binds for it.
///
/// A call names at most one state, and a dead-lettered job is in a table of its own
/// (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`) — so the
/// table and the ordinal are one answer rather than two the member would have to keep agreeing
/// about.
#[derive(Clone, Copy)]
enum Selection {
    /// [`JOBS_TABLE`], with the ordinal the call named — or [`None`] for the call that named no
    /// state, whose set [`PURGE_POSTGRES`] writes as two literals of its own.
    Jobs(Option<i64>),
    /// [`DEAD_TABLE`], which is what `State::Dead` selects: being in that table is what the case
    /// *is*, so [`PURGE_DEAD_POSTGRES`] binds no ordinal at all.
    Dead,
}

/// `{ state: … }` as the table it selects and the ordinal that table's statement binds.
///
/// **`State::Claimed` is refused here as well as in [`PURGE_POSTGRES`]'s own text**, and the two
/// are not one check written twice: this is where a caller finds out, naming the case it wrote,
/// and the text refusing it is what keeps *a claimed job is not removable* a property of the system
/// rather than of the layer in front of it.
///
/// # Errors
///
/// A thrown `LogicError` for `State::Claimed`. A [`Fault::fatal`] for a slot holding anything but
/// one of [`STATE`]'s ordinals, which the row typing the option as that enum rules out.
fn purge_state_of(args: &[Value]) -> Result<Selection, Fault> {
    if matches!(args[PURGE_STATE_ARG].tag(), Some(Tag::Null)) {
        return Ok(Selection::Jobs(None));
    }
    let ordinal = args[PURGE_STATE_ARG].as_int().ok_or_else(|| {
        Fault::fatal(format!(
            "{PURGE_OF}: expected a `{STATE_NAME}` case for `state`, got tag {}",
            args[PURGE_STATE_ARG].tag_byte()
        ))
    })?;
    // Named out of [`STATE`] rather than compared against a number written here: the ordinals are
    // the column's, so a literal in front of the statement would be a third place they are spelled.
    let (case, _) = STATE
        .cases
        .iter()
        .find(|(_, value)| *value == ordinal)
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{PURGE_OF}: `state` holds {ordinal}, which names no `{STATE_NAME}` case"
            ))
        })?;
    match *case {
        "Claimed" => Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{PURGE_OF}: `{STATE_NAME}::Claimed` names work a worker is running now, and there \
                 is no protocol for interrupting work in flight — removing the row under it would \
                 leave the job running to completion with nothing to report into"
            ),
        )),
        "Dead" => Ok(Selection::Dead),
        _ => Ok(Selection::Jobs(Some(ordinal))),
    }
}

/// `{ tag: … }` as the group name a statement binds, or [`None`] for the call that left it out.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot that is not text, which the option's declared type rules out.
fn purge_tag_of(args: &[Value]) -> Result<Option<String>, Fault> {
    if matches!(args[PURGE_TAG_ARG].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    Ok(Some(
        args[PURGE_TAG_ARG]
            .as_text()
            .ok_or_else(|| {
                Fault::fatal(format!(
                    "{PURGE_OF}: expected a `string` for `tag`, got tag {}",
                    args[PURGE_TAG_ARG].tag_byte()
                ))
            })?
            .to_owned(),
    ))
}

/// `{ before: … }` as epoch milliseconds, or [`None`] for the call that left it out.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot that is not a `Core\Time\Instant`, which the option's declared
/// type rules out.
fn purge_before_of(args: &[Value]) -> Result<Option<i64>, Fault> {
    if matches!(args[PURGE_BEFORE_ARG].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    let at = crate::time::instant_of(args, PURGE_BEFORE_ARG, "purge")?;
    // Milliseconds, and saturating at both ends, for [`run_at_of`]'s reason: the column is a
    // `bigint` of them, and an age far enough out to overflow selects the same rows either way.
    Ok(Some(at.as_second().saturating_mul(1_000).saturating_add(
        i64::from(at.subsec_nanosecond()) / 1_000_000,
    )))
}

/// Each send path's text for a selection, and the table they remove from.
///
/// A function rather than a `match` inside the member, because *which table a selection reads* is
/// the half of `rule:concurrency/queue-deletion-is-explicit-and-bounded` that a statement's own
/// text cannot state: [`PURGE_DEAD_POSTGRES`] naming [`DEAD_TABLE`] says nothing about which call
/// is routed to it.
fn purge_texts(
    selection: Selection,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match selection {
        Selection::Jobs(_) => (
            PURGE_POSTGRES,
            PURGE_MYSQL,
            PURGE_SQLSERVER,
            PURGE_SQLITE,
            JOBS_TABLE,
        ),
        Selection::Dead => (
            PURGE_DEAD_POSTGRES,
            PURGE_DEAD_MYSQL,
            PURGE_DEAD_SQLSERVER,
            PURGE_DEAD_SQLITE,
            DEAD_TABLE,
        ),
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue::purge(string $queue, {state?, tag?, before?, limit?}): uint` —
    /// `rule:concurrency/queue-deletion-is-explicit-and-bounded`.
    ///
    /// **`stats`' subject and `delete`'s grant.** It is asked about a queue rather than about a
    /// job, because what a retention sweep names is a population; and it takes the same
    /// `queue.purge`, because a capability answers *may this program remove queue records* and one
    /// row at a time in a loop is that answer at a different rate.
    ///
    /// **The grant is asked before the `[queue]` block is read and before anything opens**, so an
    /// ungranted caller cannot read the difference between a deployment that configured no queue
    /// and one that configured a queue it may not sweep.
    ///
    /// **One statement per call, and which one is [`purge_state_of`]'s whole answer.** A
    /// dead-lettered job is in another table, so `state: Dead` is a different text rather than
    /// another arm of the same one; every other selection is [`PURGE_POSTGRES`] with the ordinal
    /// the call named, or without one for the default set that statement writes as two literals.
    ///
    /// **What it spends:** one statement, on the connection the request either already held or now
    /// holds for the rest of it — so a purge inside a transaction on that connection is undone with
    /// it if that transaction rolls back, exactly as an enqueue commits with it
    /// (`rule:concurrency/enqueue-commits-with-your-write`). Nothing is held
    /// between calls and no row is read: the count is the statement's own completion, and how many
    /// rows it may remove is [`DEFAULT_PURGE_LIMIT`] until a caller writes its own bound.
    fn nvs_core_queue_purge(ctx, args: [5]) {
        afford_names(&[args[PURGE_QUEUE_ARG], args[PURGE_TAG_ARG]], PURGE_OF)?;
        // Unreachable from source: the row types this parameter `string`, so a non-text argument is
        // refused at `E0401` first — [`nvs_core_queue_stats`]'s guard states the same judgement.
        let queue = args[PURGE_QUEUE_ARG]
            .as_text()
            .ok_or_else(|| {
                Fault::fatal(format!(
                    "{PURGE_OF}: expected a `string` queue, got tag {}",
                    args[PURGE_QUEUE_ARG].tag_byte()
                ))
            })?
            .to_owned();
        nvs_runtime::capability::require(
            ctx,
            nvs_config::Cap::QueuePurge,
            nvs_config::capability::Scope::Name(&queue),
            PURGE_OF,
        )?;
        let selection = purge_state_of(args)?;
        let tag = purge_tag_of(args)?;
        let before = purge_before_of(args)?;
        // Unreachable from source for the queue name's reason, and an omitting call site
        // materializes the row's own default rather than an absence.
        let limit = args[PURGE_LIMIT_ARG].as_uint().ok_or_else(|| {
            Fault::fatal(format!(
                "{PURGE_OF}: expected a `uint` for `limit`, got tag {}",
                args[PURGE_LIMIT_ARG].tag_byte()
            ))
        })?;
        let block = configured_queue(ctx, PURGE_OF)?.connection;
        // Shared, for `delete`'s reason: removing on a second connection would be removing from
        // outside whatever transaction the request has open on the first.
        let handle = crate::db::open_named(ctx, &block, true, None, PURGE_OF)?;
        let (postgres, framed_text, sqlserver_text, sqlite_sql, table) = purge_texts(selection);
        let queue_sent = queue.clone().into_bytes();
        // Cloned as the queue is, because the values below are one rendering of this option and the
        // SQLite binding is the option itself.
        let tag_sent = tag.clone().map(String::into_bytes);
        let before_sent = before.map(|at| at.to_string().into_bytes());
        let limit_sent = limit.to_string().into_bytes();
        let sending: Vec<Option<Vec<u8>>> = match selection {
            Selection::Jobs(state) => vec![
                Some(queue_sent),
                state.map(|ordinal| ordinal.to_string().into_bytes()),
                tag_sent,
                before_sent,
                Some(limit_sent),
            ],
            Selection::Dead => vec![Some(queue_sent), tag_sent, before_sent, Some(limit_sent)],
        };
        let bound: Vec<Option<&[u8]>> = sending.iter().map(|one| one.as_deref()).collect();
        // [`PURGE_MYSQL`]'s placeholder arithmetic, which is [`STATUS_MYSQL`]'s: a `$n` may be
        // named as often as a statement likes and a `?` is a position that cannot, so every option
        // the text asks about twice is bound twice, in the order it reads them.
        let repeated: &[usize] = match selection {
            Selection::Jobs(_) => &[0, 1, 1, 2, 2, 3, 3, 4],
            Selection::Dead => &[0, 1, 1, 2, 2, 3],
        };
        // The queue, and the tag two slots or one slot after it.
        let tag_at = match selection {
            Selection::Jobs(_) => 2,
            Selection::Dead => 1,
        };
        let stored = stored_name(queue.as_bytes());
        let stored_tag = tag.as_deref().map(|tag| stored_name(tag.as_bytes()));
        let mut named = with_stored(&bound, 0, &stored);
        named[tag_at] = stored_tag.as_deref();
        let framed: Vec<Option<&[u8]>> = repeated.iter().map(|at| named[*at]).collect();
        let refused_by_server = |refused: &dyn std::fmt::Display| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{PURGE_OF}: removing up to {limit} of the `{queue}` queue's rows from \
                     `{table}` on `[db.{block}]` was refused: {refused} — `nvs queue migrate` is \
                     what creates that table"
                ),
            )
        };
        // `rule:observability/a-query-is-a-trace-event`'s event, as `push` files it and for the reason given there.
        let mut spans = Spans::of(ctx, &block);
        // No column is read, for [`nvs_core_queue_delete`]'s reason: a bounded delete says how many
        // rows it removed on the tag that completes it in either dialect, and that count is the
        // whole of what this member has to answer.
        let counted = counted_row(
            queue_connection(ctx, handle, PURGE_OF)?,
            (postgres, &bound),
            Framing::One(framed_text, &framed),
            // The first dialect's five values over this dialect's text, because an optional filter
            // read twice is one numbered marker here — [`PURGE_SQLSERVER`] owns that arithmetic.
            (Tds::One(sqlserver_text), &named),
            // The framed dialect's slots over the framed dialect's text, as values: the `repeated`
            // list above is the same arithmetic, so what changes is what a slot holds.
            &|| {
                let queued = sqlite_text(Some(&queue));
                let tagged = sqlite_text(tag.as_deref());
                let aged = before.map_or(nvs_db::SqliteValue::Null, nvs_db::SqliteValue::Int);
                let bounded = nvs_db::SqliteValue::Int(i64::try_from(limit).unwrap_or(i64::MAX));
                let base = match selection {
                    Selection::Jobs(state) => vec![
                        queued,
                        state.map_or(nvs_db::SqliteValue::Null, nvs_db::SqliteValue::Int),
                        tagged,
                        aged,
                        bounded,
                    ],
                    Selection::Dead => vec![queued, tagged, aged, bounded],
                };
                Sent::One(sqlite_sql, repeated.iter().map(|at| base[*at].clone()).collect())
            },
            0,
            &block,
            &refused_by_server,
            &mut spans,
        )?;
        // As `push`: taken while the rows still lend the span out, filed once they have let the
        // context go.
        spans.file(ctx);
        // A statement that matched nothing answers zero rather than no count at all, which is what
        // makes `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s drain loop terminate.
        Ok(Value::uint(counted.affected.unwrap_or(0)))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Queue::stats(string $queue): Queue\Stats` — `rule:concurrency/queue-members` and
    /// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`.
    ///
    /// **Asked about a queue and not about a job**, which is what makes it the odd member of the
    /// first four: the other three take the receipt [`ID`] is, because they are about one row, and
    /// this one is about a population an operator watches.
    ///
    /// **One statement, so the counters are one fact.** [`COUNTS_POSTGRES`] owns why an aggregate with
    /// no `group by` is the shape, and why what the dead-letter table answers is two scalar
    /// subqueries beside it rather than a second query: five queries would be five instants, and a
    /// caller comparing `pending` against `claimed` across them would be comparing two different
    /// queues.
    ///
    /// **What it spends:** one statement, on the connection the request either already held or now
    /// holds for the rest of it, plus one six-slot record. [`nvs_core_queue_push`]'s reading of
    /// `rule:concurrency/enqueue-commits-with-your-write` applies in the other direction — a
    /// `stats` inside a transaction on that connection counts that transaction's own enqueues,
    /// because it is the same connection and not a second.
    fn nvs_core_queue_stats(ctx, args: [1]) {
        afford_names(&args[..1], STATS_OF)?;
        // Unreachable from source: the row types this parameter `string`, so a non-text argument is
        // refused at `E0401` first — [`nvs_core_queue_push`]'s guard states the same judgement.
        let queue = args[0]
            .as_text()
            .ok_or_else(|| {
                Fault::fatal(format!(
                    "{STATS_OF}: expected a `string` queue, got tag {}",
                    args[0].tag_byte()
                ))
            })?
            .to_owned();
        let block = configured_queue(ctx, STATS_OF)?.connection;
        // Shared, for `push`'s reason: counting on a second connection would be counting from
        // outside whatever transaction the request has open on the first, so a program that
        // enqueues and then asks would be told its own job does not exist.
        let handle = crate::db::open_named(ctx, &block, true, None, STATS_OF)?;
        let sending: [Option<Vec<u8>>; 1] = [Some(queue.clone().into_bytes())];
        let bound: Vec<Option<&[u8]>> = sending.iter().map(|one| one.as_deref()).collect();
        let stored = stored_name(queue.as_bytes());
        let named = with_stored(&bound, 0, &stored);
        let thrice: Vec<Option<&[u8]>> = named.repeat(3);
        let refused_by_server = |refused: &dyn std::fmt::Display| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{STATS_OF}: counting the `{queue}` queue across `{JOBS_TABLE}` and \
                     `{DEAD_TABLE}` on `[db.{block}]` was refused: {refused} — `nvs queue migrate` \
                     is what creates those tables"
                ),
            )
        };
        // `rule:observability/a-query-is-a-trace-event`'s event, as `push` files it and for the reason given there.
        let mut spans = Spans::of(ctx, &block);
        let read = counted_row(
            queue_connection(ctx, handle, STATS_OF)?,
            (COUNTS_POSTGRES, &bound),
            // The queue three times, for [`STATUS_MYSQL`]'s reason: the two dead-letter subqueries
            // and the aggregate's own `where` each bind their own `?`.
            Framing::One(COUNTS_MYSQL, &thrice),
            // The queue once, because `@p1` is read by the aggregate's `where` and by both
            // dead-letter subqueries beside it.
            (Tds::One(COUNTS_SQLSERVER), &named),
            // That text, and the queue three times for its reason.
            &|| {
                Sent::One(
                    COUNTS_SQLITE,
                    vec![
                        sqlite_text(Some(&queue)),
                        sqlite_text(Some(&queue)),
                        sqlite_text(Some(&queue)),
                    ],
                )
            },
            6,
            &block,
            &refused_by_server,
            &mut spans,
        )?;
        // As `push`, and before the row is judged for the reason `status` gives.
        spans.file(ctx);
        let row = read.first().map(|first| first.ints).ok_or_else(|| {
            Fault::fatal(format!(
                "{STATS_OF}: the aggregate over `{JOBS_TABLE}` answered no row at all, and one \
                 with no `group by` answers exactly one however empty the table is"
            ))
        })?;
        // An `IOError` and not a fatal, for `status`'s reason: `attempts` is a column a program
        // can overwrite with text, and SQLite then sums it to a `real` its cast does not turn
        // back into an integer, so this is the database's data rather than this crate's bug.
        let mut counted = [0i64; 6];
        for (at, held) in counted.iter_mut().enumerate() {
            *held = row.get(at).copied().flatten().ok_or_else(|| {
                Fault::thrown_as(
                    ThrownClass::Io,
                    format!(
                        "{STATS_OF}: the `{}` counter of the `{queue}` queue on `[db.{block}]` is \
                         not a whole number, so a row in `{JOBS_TABLE}` or `{DEAD_TABLE}` has a \
                         value in `attempts` that is not a number",
                        STATS.slots[at]
                    ),
                )
            })?;
        }
        // Saturating at zero: a negative count comes only from an `attempts` column a program
        // overwrote with a negative number, and a counter of work done has no reading below zero.
        Ok(crate::instance::build(
            &STATS,
            counted.map(|one| Value::uint(u64::try_from(one).unwrap_or(0))),
        ))
    }
}

/// One of [`STATS`]'s counters, read out of the slot [`nvs_core_queue_stats`] filled.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver that is not a `Core\Queue\Stats`, or for a slot holding
/// anything but a `uint`: every slot is written by [`nvs_core_queue_stats`] and by nothing else, so
/// either is a paste error in this crate rather than anything a program can produce —
/// `Core\Db\Write`'s `write_count` states the same reading of the identical pair.
fn counter(args: &[Value], member: &str, at: usize) -> Result<Value, Fault> {
    let receiver = crate::instance::receiver(args[0], &STATS, member)?;
    let held = crate::instance::slot(receiver, at);
    if held.as_uint().is_none() {
        return Err(Fault::fatal(format!(
            "{STATS_NAME}::{member} found tag {} in its `{}` slot",
            held.tag_byte(),
            STATS.slots[at]
        )));
    }
    Ok(held)
}

nvs_runtime::nvs_helper! {
    /// `$stats->pending(): uint` — how many of the queue's jobs are waiting, as
    /// [`STATS_PENDING_DOC`] states the reading of `Pending` a program gets here.
    fn nvs_core_queue_stats_pending(_ctx, args: [1]) {
        counter(args, "pending", STATS_PENDING_AT)
    }
}

nvs_runtime::nvs_helper! {
    /// `$stats->claimed(): uint` — how many a worker holds right now.
    fn nvs_core_queue_stats_claimed(_ctx, args: [1]) {
        counter(args, "claimed", STATS_CLAIMED_AT)
    }
}

nvs_runtime::nvs_helper! {
    /// `$stats->attempts(): uint` — the attempts the queue's own rows have used, which
    /// [`COUNTS_POSTGRES`] sums over [`JOBS_TABLE`] alone for [`DEAD_TABLE`]'s reason.
    fn nvs_core_queue_stats_attempts(_ctx, args: [1]) {
        counter(args, "attempts", STATS_ATTEMPTS_AT)
    }
}

nvs_runtime::nvs_helper! {
    /// `$stats->deadLettered(): uint` — the dead-letter depth, the counter
    /// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` names outright as the one
    /// an unwatched deployment loses work behind.
    fn nvs_core_queue_stats_dead_lettered(_ctx, args: [1]) {
        counter(args, "deadLettered", STATS_DEAD_AT)
    }
}

nvs_runtime::nvs_helper! {
    /// `$stats->deadAttempts(): uint` — what the buried jobs attempted before they were given up
    /// on, which [`COUNTS_POSTGRES`] sums over [`DEAD_TABLE`] alone so that no attempt is in both
    /// this counter and `attempts`.
    fn nvs_core_queue_stats_dead_attempts(_ctx, args: [1]) {
        counter(args, "deadAttempts", STATS_DEAD_ATTEMPTS_AT)
    }
}

nvs_runtime::nvs_helper! {
    /// `$stats->nonTransactional(): uint` — the jobs still in [`JOBS_TABLE`] that committed apart
    /// from the caller's transaction, which [`COUNTS_POSTGRES`]'s sixth column counts.
    fn nvs_core_queue_stats_non_transactional(_ctx, args: [1]) {
        counter(args, "nonTransactional", STATS_NON_TRANSACTIONAL_AT)
    }
}

/// The symbol the synthesized constructor of `Core\Queue\TryLater` calls to check its `after`
/// option (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`).
///
/// Row-less for [`crate::format::PIECE_SYMBOL`]'s reason: that constructor's lowering is the only
/// thing that reaches it, and a row would make it callable by name.
pub const TRY_LATER_AFTER_SYMBOL: &str = "nvs_core_queue_try_later_after";

/// The shortest `after` a `Core\Queue\TryLater` takes: one second.
const AFTER_MIN_NANOS: i64 = 1_000_000_000;

/// The longest `after` a `Core\Queue\TryLater` takes: one day. A longer wait is the unbounded retry
/// the rule forbids, under another name.
const AFTER_MAX_NANOS: i64 = 86_400 * AFTER_MIN_NANOS;

nvs_runtime::nvs_helper! {
    /// Checks the `after` of a `Core\Queue\TryLater` being built: `null`, or a `Duration` from one
    /// second to one day. Anything else throws a `RuntimeError`. Returns `0`, which the caller does
    /// not read.
    fn nvs_core_queue_try_later_after(_ctx, args: [1]) {
        if matches!(args[0].tag(), Some(Tag::Null)) {
            return Ok(Value::int(0));
        }
        let nanos = crate::time::nanos_of(args, 0, "TryLater::constructor")?;
        if (AFTER_MIN_NANOS..=AFTER_MAX_NANOS).contains(&nanos) {
            return Ok(Value::int(0));
        }
        let written = crate::time::duration_text(args[0])
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| format!("{nanos} nanoseconds"));
        Err(Fault::thrown(format!(
            "`after` of `Core\\Queue\\TryLater` must be between 1 second and 1 day. It is {written}."
        )))
    }
}

/// The address of one of *this* module's symbols, or `None` for a symbol that belongs to another
/// domain. See [`crate::address`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        TRY_LATER_AFTER_SYMBOL => nvs_core_queue_try_later_after::ENTRY,
        "nvs_core_queue_push" => nvs_core_queue_push::ENTRY,
        "nvs_core_queue_id_parse" => nvs_core_queue_id_parse::ENTRY,
        "nvs_core_queue_id_try_parse" => nvs_core_queue_id_try_parse::ENTRY,
        "nvs_core_queue_id_to_string" => nvs_core_queue_id_to_string::ENTRY,
        "nvs_core_queue_id_format" => nvs_core_queue_id_format::ENTRY,
        "nvs_core_queue_status" => nvs_core_queue_status::ENTRY,
        "nvs_core_queue_jobs" => nvs_core_queue_jobs::ENTRY,
        "nvs_core_queue_retry" => nvs_core_queue_retry::ENTRY,
        "nvs_core_queue_job_status_id" => nvs_core_queue_job_status_id::ENTRY,
        "nvs_core_queue_job_status_state" => nvs_core_queue_job_status_state::ENTRY,
        "nvs_core_queue_job_status_attempts" => nvs_core_queue_job_status_attempts::ENTRY,
        "nvs_core_queue_job_status_maximum_attempts" => {
            nvs_core_queue_job_status_maximum_attempts::ENTRY
        }
        "nvs_core_queue_job_status_next_run_at" => nvs_core_queue_job_status_next_run_at::ENTRY,
        "nvs_core_queue_job_status_failed_at" => nvs_core_queue_job_status_failed_at::ENTRY,
        "nvs_core_queue_job_status_last_error" => nvs_core_queue_job_status_last_error::ENTRY,
        "nvs_core_queue_attempt_error_error_class" => {
            nvs_core_queue_attempt_error_error_class::ENTRY
        }
        "nvs_core_queue_attempt_error_message" => nvs_core_queue_attempt_error_message::ENTRY,
        "nvs_core_queue_attempt_error_started_at" => nvs_core_queue_attempt_error_started_at::ENTRY,
        "nvs_core_queue_attempt_error_retry_after" => {
            nvs_core_queue_attempt_error_retry_after::ENTRY
        }
        "nvs_core_queue_cancel" => nvs_core_queue_cancel::ENTRY,
        "nvs_core_queue_delete" => nvs_core_queue_delete::ENTRY,
        "nvs_core_queue_purge" => nvs_core_queue_purge::ENTRY,
        "nvs_core_queue_stats" => nvs_core_queue_stats::ENTRY,
        "nvs_core_queue_stats_pending" => nvs_core_queue_stats_pending::ENTRY,
        "nvs_core_queue_stats_claimed" => nvs_core_queue_stats_claimed::ENTRY,
        "nvs_core_queue_stats_attempts" => nvs_core_queue_stats_attempts::ENTRY,
        "nvs_core_queue_stats_dead_lettered" => nvs_core_queue_stats_dead_lettered::ENTRY,
        "nvs_core_queue_stats_dead_attempts" => nvs_core_queue_stats_dead_attempts::ENTRY,
        "nvs_core_queue_stats_non_transactional" => nvs_core_queue_stats_non_transactional::ENTRY,
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::{
        CANCEL_MYSQL, CANCEL_POSTGRES, CANCEL_SQLITE, CANCEL_SQLSERVER, CLAIM_MYSQL,
        CLAIM_POSTGRES, CLAIM_SQLITE, CLAIM_SQLSERVER, CLASS, COUNTS_MYSQL, COUNTS_POSTGRES,
        COUNTS_SQLITE, COUNTS_SQLSERVER, DEAD_LETTER_MYSQL, DEAD_LETTER_POSTGRES,
        DEAD_LETTER_SQLSERVER, DEAD_TABLE, DEDUPE_KEY, DEFAULT_PURGE_LIMIT, DELETE_MYSQL,
        DELETE_POSTGRES, DELETE_SQLITE, ERRORS_KEPT, Fault, INSERT_MYSQL, INSERT_POSTGRES,
        INSERT_SQLITE, INSERT_SQLSERVER, JOBS_DEAD_MYSQL, JOBS_DEAD_POSTGRES, JOBS_MYSQL,
        JOBS_POSTGRES, JOBS_TABLE, MESSAGE_CAP, PENDING, PURGE_DEAD_MYSQL, PURGE_DEAD_POSTGRES,
        PURGE_DEAD_SQLITE, PURGE_MYSQL, PURGE_POSTGRES, PURGE_SQLITE, PURGE_STATE_ARG,
        QUEUES_MYSQL, QUEUES_POSTGRES, QUEUES_SQLITE, QUEUES_SQLSERVER, REQUEUE_POSTGRES,
        RETRY_CAP_MS, RETRY_MYSQL, RETRY_POSTGRES, RETRY_SQLSERVER, STATE, STATS,
        STATS_ATTEMPTS_AT, STATS_ATTEMPTS_SLOT, STATS_CLAIMED_AT, STATS_CLAIMED_SLOT,
        STATS_DEAD_AT, STATS_DEAD_ATTEMPTS_AT, STATS_DEAD_ATTEMPTS_SLOT, STATS_DEAD_SLOT,
        STATS_NON_TRANSACTIONAL_AT, STATS_NON_TRANSACTIONAL_SLOT, STATS_PENDING_AT,
        STATS_PENDING_SLOT, STATUS_MYSQL, STATUS_POSTGRES, STATUS_SQLITE, STATUS_SQLSERVER,
        SUCCEEDED_MYSQL, SUCCEEDED_POSTGRES, SUCCEEDED_SQLSERVER, Selection, Split, ThrownClass,
        Value, dead_errors, migration, purge_state_of, purge_texts, retry_at,
    };
    use super::{NAME, PURGE_DOC, PUSH_DOC};
    use crate::registry::{CAPABILITIES, Const, CoreTy};

    /// The other direction of the test above, which is not the same assertion: a `?` in a
    /// PostgreSQL text binds nothing and the server cannot say so usefully — it reads the character
    /// as an operator and answers a syntax error naming a statement no `.nvst` case can see. The
    /// two dialects are two whole texts precisely because no rewrite stands between them
    /// ([`Split`]'s doc), so each list owes the check that it is written in its own dialect
    /// throughout rather than in most places.
    #[test]
    fn no_postgresql_statement_binds_the_other_dialects_placeholder() {
        for (name, sql) in [
            ("INSERT_POSTGRES", INSERT_POSTGRES),
            ("CLAIM_POSTGRES", CLAIM_POSTGRES),
            ("DEAD_LETTER_POSTGRES", DEAD_LETTER_POSTGRES),
            ("STATUS_POSTGRES", STATUS_POSTGRES),
            ("CANCEL_POSTGRES", CANCEL_POSTGRES),
            ("COUNTS_POSTGRES", COUNTS_POSTGRES),
            ("QUEUES_POSTGRES", QUEUES_POSTGRES),
            ("SUCCEEDED_POSTGRES", SUCCEEDED_POSTGRES),
            ("RETRY_POSTGRES", RETRY_POSTGRES),
            ("DELETE_POSTGRES", DELETE_POSTGRES),
            ("PURGE_POSTGRES", PURGE_POSTGRES),
            ("PURGE_DEAD_POSTGRES", PURGE_DEAD_POSTGRES),
            ("JOBS_POSTGRES", JOBS_POSTGRES),
            ("JOBS_DEAD_POSTGRES", JOBS_DEAD_POSTGRES),
            ("REQUEUE_POSTGRES", REQUEUE_POSTGRES),
        ] {
            assert!(
                !sql.contains('?'),
                "`{name}` is PostgreSQL's, so every parameter in it is a `$n`: {sql}"
            );
        }
    }

    /// Everything one dialect's DDL says about one of the queue's two tables, joined into one text.
    ///
    /// **A table's share of an emission, not a statement**, because how many statements a table
    /// takes is itself the thing the dialects disagree about: MySQL declares an index inside the
    /// `CREATE TABLE` and the other three write one of their own. Joining them means every
    /// assertion below asks what the table *has* rather than which statement said so, which is the
    /// only form in which one assertion can hold every dialect.
    fn table_ddl(driver: nvs_db::Driver, table: &str) -> String {
        let text = nvs_db::ddl::create_schema(&super::schema(), nvs_db::Dialect::of(driver))
            .into_iter()
            .filter(|statement| statement.contains(table))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            !text.is_empty(),
            "{} builds no `{table}`",
            driver.display_name()
        );
        text
    }

    /// A column as `driver`'s dialect names it in that DDL, delimiters and all.
    ///
    /// `nvs_db::ddl` writes every identifier inside the quotes its dialect reserves for one, so a
    /// declaration is the quoted name and never the bare one. The delimiters are written out here
    /// rather than asked of that crate: what this file asserts is which columns the queue's schema
    /// declares, and a helper that took the emitter's own answer would agree with it about a name
    /// it never wrote.
    fn declared(column: &str, driver: nvs_db::Driver) -> String {
        let (open, close) = match nvs_db::Dialect::of(driver) {
            nvs_db::Dialect::PostgreSql | nvs_db::Dialect::Sqlite => ('"', '"'),
            nvs_db::Dialect::MySql => ('`', '`'),
            nvs_db::Dialect::SqlServer => ('[', ']'),
        };
        format!("{open}{column}{close}")
    }

    /// The `errors` column is text a reader has to parse, and what a job threw is arbitrary text —
    /// so the one thing this owes is that a message able to end the array early does not. Asserted
    /// by parsing the answer back rather than by comparing it to a spelling, since the escaping is
    /// `serde_json`'s business and only the shape is this module's.
    #[test]
    fn a_dead_letter_row_carries_the_exhausting_attempts_error() {
        let written = dead_errors(
            None,
            1_700_000_000_123,
            "RuntimeError",
            "the \"endpoint\" \\ refused",
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&written).expect("`dead_errors` writes a JSON document");
        let entries = parsed
            .as_array()
            .expect("a dead-lettered job's `errors` is an array");
        assert_eq!(
            entries.len(),
            1,
            "a job with no prior failure carries the attempt that exhausted it and nothing else"
        );
        assert_eq!(entries[0]["at"], 1_700_000_000_123_i64);
        assert_eq!(entries[0]["class"], "RuntimeError");
        assert_eq!(
            entries[0]["message"], "the \"endpoint\" \\ refused",
            "the message crosses the column unchanged, quotes and all"
        );
    }

    /// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` has the array gaining an
    /// entry per failed attempt, so what this owes is the growth and the bound that makes it safe:
    /// an entry is appended to what the claim answered with, in the order the attempts ran, and a
    /// message past [`MESSAGE_CAP`] is cut on a character boundary rather than by byte.
    ///
    /// The cap is asserted with a multi-byte character, because a byte-wise cut inside one is the
    /// failure that would produce a column no reader can parse — and that is the whole reason
    /// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` says *character boundary*.
    #[test]
    fn the_errors_array_gains_an_entry_per_attempt_and_caps_each_message() {
        let first = dead_errors(None, 1, "RuntimeError", "the first");
        let second = dead_errors(Some(&first), 2, "LogicError", "the second");
        let parsed: serde_json::Value =
            serde_json::from_str(&second).expect("`dead_errors` writes a JSON document");
        let entries = parsed
            .as_array()
            .expect("a dead-lettered job's `errors` is an array");
        assert_eq!(
            entries.len(),
            2,
            "the attempt that just failed is appended to the attempts before it, not written over \
             them"
        );
        assert_eq!(
            (&entries[0]["message"], &entries[1]["message"]),
            (
                &serde_json::Value::from("the first"),
                &serde_json::Value::from("the second")
            ),
            "the array reads in the order the attempts ran"
        );
        let long = dead_errors(None, 3, "RuntimeError", &"é".repeat(MESSAGE_CAP + 8));
        let parsed: serde_json::Value =
            serde_json::from_str(&long).expect("a capped message is still a JSON document");
        let kept = parsed[0]["message"]
            .as_str()
            .expect("the entry keeps its message as text");
        assert_eq!(
            kept.chars().count(),
            MESSAGE_CAP,
            "an over-long message is cut at the cap, counted in characters"
        );
        assert!(
            kept.chars().all(|one| one == 'é'),
            "the cut lands on a character boundary, so no entry carries half a code point"
        );
        let over_junk = dead_errors(Some("not an array"), 4, "RuntimeError", "kept");
        let parsed: serde_json::Value =
            serde_json::from_str(&over_junk).expect("`dead_errors` writes a JSON document");
        assert_eq!(
            parsed,
            serde_json::json!([{"at": 4, "class": "RuntimeError", "message": "kept"}]),
            "a column that does not read back as an array is replaced, so the attempt that just \
             failed is recorded rather than dropped"
        );
    }

    /// `Core\Queue::retry` keeps the array and starts the attempts again, so a job may fail any
    /// number of times.
    #[test]
    fn a_job_that_keeps_failing_keeps_its_newest_errors() {
        let failures = i64::try_from(ERRORS_KEPT).expect("a small count") + 5;
        // The longest entry: four bytes for each character of the message.
        // Miri takes minutes for so much text, so its messages are short, and it starts from an
        // array that is two entries short of full.
        let message = "\u{1F600}".repeat(if cfg!(miri) { 8 } else { MESSAGE_CAP });
        let first = if cfg!(miri) { failures - 6 } else { 1 };
        let mut errors = (first > 1).then(|| {
            let entries: Vec<String> = (1..first)
                .map(|at| format!(r#"{{"at":{at},"class":"RuntimeError","message":"m"}}"#))
                .collect();
            format!("[{}]", entries.join(","))
        });
        for at in first..=failures {
            errors = Some(dead_errors(errors.as_deref(), at, "RuntimeError", &message));
        }
        let errors = errors.expect("the job failed");
        let kept: Vec<serde_json::Value> =
            serde_json::from_str(&errors).expect("`dead_errors` writes a JSON array");
        let starts: Vec<i64> = kept.iter().filter_map(|one| one["at"].as_i64()).collect();
        assert_eq!(
            starts,
            (6..=failures).collect::<Vec<i64>>(),
            "the newest entries, in the order the attempts ran"
        );
        assert!(
            errors.len() < ERRORS_KEPT * (MESSAGE_CAP * 4 + 128),
            "{} bytes",
            errors.len()
        );
    }

    /// [`migration`] and [`crate::db::rendering_for`] answer about one roster each, and this is the
    /// assertion that the queue's is inside `Core\Db`'s: the queue's schema is only ever sent over
    /// a driver a statement can be bound for.
    ///
    /// **Asked as containment rather than as a list**, because a list here would be the third copy
    /// of the same roster and would go stale silently — a driver gaining a `Dialect` in `nvs-db`
    /// while this file kept its own answer is precisely the drift that would print PostgreSQL's DDL
    /// for a server that cannot run it.
    ///
    /// **One direction and not two**: `Core\Db` binds for all five drivers and the queue's schema
    /// is one value emitted in every dialect, so what is left to hold is the pairing itself — a
    /// driver whose rewriter disagreed with the dialect its schema is emitted in would send the
    /// right columns in the wrong SQL. [`no_dialect`] is where an operator is told that a driver
    /// runs no statement yet, which is a different question from having a schema.
    #[test]
    fn the_schema_has_a_dialect_for_every_driver_that_can_be_sent_one() {
        for driver in nvs_db::Driver::ALL {
            // "Is there an encoder at all" became unconditional when SQLite
            // gained one, so what is left to hold is the pairing: a schema
            // written in one dialect and sent through another's rewriter is
            // the failure this direction was ever about.
            assert_eq!(
                crate::db::rendering_for(driver).0,
                nvs_db::Dialect::of(driver),
                "{driver:?} has the queue's schema, so `Core\\Db` owes it a statement in the dialect \
                 that schema is written in"
            );
        }
        // MariaDB and MySQL are one dialect and so one emission, which is what makes MariaDB's
        // schema MySQL's own rather than a copy of it that something has to keep in step.
        let sql_of = |driver: nvs_db::Driver| -> Vec<String> {
            migration(driver).into_iter().map(|step| step.sql).collect()
        };
        assert_eq!(
            sql_of(nvs_db::Driver::MariaDb),
            sql_of(nvs_db::Driver::MySql),
            "MariaDB's schema is MySQL's own, statement for statement"
        );
    }

    /// [`schema`] is the only place the queue's columns exist and the statements above are its only
    /// readers — one value and one roster of statements in one file, with nothing but this test
    /// between them. A column renamed in the value and nowhere else still compiles, still migrates,
    /// and fails on the first `push` against a database an operator has already built.
    ///
    /// **Every assertion runs against both dialects the statements are written in**, which is what
    /// keeps them one schema rather than two: the constructs around the columns are the emitter's
    /// and differ freely, and the columns themselves may not. A column added to PostgreSQL's push
    /// alone fails here on MySQL's.
    #[test]
    fn the_ddl_creates_every_column_the_statements_name() {
        // `INSERT_POSTGRES`'s parenthesised column list is the widest claim any statement makes about
        // `nvs_jobs`, and the dead-letter move is the same for `nvs_dead_jobs`: every other
        // statement reads a subset of one of the two. Both are cut once and asked of each dialect
        // in turn.
        let written = |statement: &'static str, table: &str| {
            statement
                .split_once(&format!("insert into {table} ("))
                .and_then(|(_, rest)| rest.split_once(')'))
                .expect("the statement names its columns as one parenthesised list")
                .0
        };
        for (driver, push, moving) in [
            (
                nvs_db::Driver::Postgres,
                INSERT_POSTGRES,
                DEAD_LETTER_POSTGRES,
            ),
            (
                nvs_db::Driver::MySql,
                INSERT_MYSQL.then,
                DEAD_LETTER_MYSQL.first,
            ),
        ] {
            // Each dialect is asked about its *own* two statements: the columns are one value and
            // the SQL around them is the emitter's, so a column added to one dialect's push and
            // not to the value fails here rather than against a server an operator has already
            // built.
            let dialect = driver.display_name();
            let inserted = written(push, JOBS_TABLE);
            let moved = written(moving, DEAD_TABLE);
            let jobs = table_ddl(driver, JOBS_TABLE);
            let dead = table_ddl(driver, DEAD_TABLE);
            assert!(
                jobs.contains(JOBS_TABLE) && dead.contains(DEAD_TABLE),
                "{dialect}: each `create table` builds the table its own constant names"
            );

            for column in inserted.split(',').map(str::trim) {
                assert!(
                    jobs.contains(&format!("{} ", declared(column, driver))),
                    "{dialect}: the `jobs` DDL creates `{column}`, which `INSERT_POSTGRES` binds"
                );
            }
            for column in ["state", "attempts", "queue"] {
                assert!(
                    jobs.contains(&format!("{} ", declared(column, driver))),
                    "{dialect}: the `jobs` DDL creates the column `STATUS_POSTGRES` and `COUNTS_POSTGRES` read as \
                     `{column}`"
                );
            }
            // `CLAIM_POSTGRES` is the one statement that reads a column no `INSERT_POSTGRES` writes: a claim's own
            // instant, which is where the visibility timeout is measured from.
            assert!(
                jobs.contains(&format!("{} ", declared("claimed_at", driver))),
                "{dialect}: the `jobs` DDL creates `claimed_at`, which `CLAIM_POSTGRES` writes and reads back"
            );
            assert!(
                jobs.contains(&format!(
                    "({}, {}, {})",
                    declared("queue", driver),
                    declared("state", driver),
                    declared("run_at", driver)
                )),
                "{dialect}: `CLAIM_POSTGRES` seeks by queue, then state, then due-ness, which is the order \
                 of this index"
            );
            // The dedupe constraint, asked as what it must *be*: one uniqueness rule, named
            // `nvs_jobs_dedupe`, over the column the statements maintain. Which rows it covers is
            // not the DDL's business any more — `dedupe_pending` is null for every row that is not
            // pending — and a constraint over `dedupe_key` instead would refuse a second push of a
            // key whose first job is long done.
            assert!(
                jobs.contains("UNIQUE")
                    && jobs.contains("nvs_jobs_dedupe")
                    && jobs.contains("dedupe_pending"),
                "{dialect}: the dedupe constraint is unique over `dedupe_pending`, which is the column \
                 `INSERT_POSTGRES` writes the key into while the job is pending"
            );

            for column in ["id", "queue"] {
                assert!(
                    dead.contains(&format!("{} ", declared(column, driver))),
                    "{dialect}: the `dead_letter` DDL creates `{column}`, which is what \
                     `DEAD_TABLE`'s doc says this module reads of it"
                );
            }
            for column in moved.split(',').map(str::trim) {
                assert!(
                    dead.contains(&format!("{} ", declared(column, driver))),
                    "{dialect}: the `dead_letter` DDL creates `{column}`, which `DEAD_LETTER_POSTGRES` writes"
                );
            }
        }

        // The claim's mutual exclusion is the database's in both dialects, and asked of each
        // because the clause moved: PostgreSQL's sits inside the CTE its `update` reads, MySQL's on
        // the `select` half of a `Split`, and a claim that lost it in either would take a row a
        // second worker is already running.
        for (dialect, claim) in [("postgres", CLAIM_POSTGRES), ("mysql", CLAIM_MYSQL.first)] {
            assert!(
                claim.contains("for update skip locked"),
                "{dialect}: this is the spelling that asks the server for the claim's exclusion"
            );
        }
        // The roster is read off the same table and the same column a claim is then keyed on, which
        // is the whole of why the `[queue]` block needs no fifth key to name a worker's queues.
        // Asked of every dialect, because each spells it itself, so nothing but this would notice
        // one of the texts reading a different column.
        for (dialect, roster) in [
            ("postgres", QUEUES_POSTGRES),
            ("mysql", QUEUES_MYSQL),
            ("sqlite", QUEUES_SQLITE),
            ("sqlserver", QUEUES_SQLSERVER),
        ] {
            assert!(
                (roster.contains(&format!("min(queue) from {JOBS_TABLE} where state = 0"))
                    || roster.contains(&format!("select queue from {JOBS_TABLE} where state = 0")))
                    && roster.contains(&format!("select queue from {JOBS_TABLE} where state = 1")),
                "{dialect}: the roster is read off the column the push writes the queue name into"
            );
        }
        // The lease is what both moves are keyed on, in the two places each dialect spells it: one
        // statement on PostgreSQL, and the copy *and* the delete on MySQL — where keying only the
        // first would take a row out from under the worker that claimed it next.
        assert!(
            DEAD_LETTER_POSTGRES.contains(&format!("delete from {JOBS_TABLE} "))
                && DEAD_LETTER_POSTGRES.contains("claimed_at = $2::bigint"),
            "the move takes the row out of the jobs table keyed on the lease, as `SUCCEEDED_POSTGRES` is"
        );
        assert!(
            DEAD_LETTER_MYSQL
                .then
                .contains(&format!("delete from {JOBS_TABLE} ")),
            "MySQL's move is the half that empties the jobs table, and the copy runs before it"
        );
        for half in [DEAD_LETTER_MYSQL.first, DEAD_LETTER_MYSQL.then] {
            assert!(
                half.contains("claimed_at = ?"),
                "both halves of MySQL's move are keyed on the lease, not just the one that reads"
            );
        }
    }

    /// The second dialect's statements are held to what MySQL *cannot* spell, which is the whole
    /// reason they exist: a text carrying any of these four would have been a transcription of
    /// PostgreSQL's rather than a dialect, and would fail on the first server it reached.
    ///
    /// Asked of [`super::texts`] rather than of the three that happen to be interesting, so a
    /// statement added to this dialect is covered on the day it lands. The readers and the worker's
    /// own statements are not [`Split`]s — nothing in them rests on a construct MySQL lacks — but
    /// they are the same second dialect and owe the same check, and one roster is what says so
    /// without a second list here.
    #[test]
    fn the_mysql_statements_spell_nothing_only_postgresql_has() {
        for (member, sql) in super::texts(nvs_db::Driver::MySql) {
            for absent in ["returning", "::", "$1", "with ", "filter (where"] {
                assert!(
                    !sql.contains(absent),
                    "{member}'s MySQL text spells `{absent}`, which MySQL has no reading for"
                );
            }
            assert!(
                sql.contains('?'),
                "{member}'s MySQL text binds nothing, so it is not the statement it replaces"
            );
        }
    }

    /// The third dialect's texts are held to what a transcription of another one would spell, and
    /// the list is [`DELETE_POSTGRES`]'s own vocabulary plus the clause [`CLAIM_POSTGRES`] carries:
    /// a text spelling any of them came from the first dialect rather than from this one.
    ///
    /// Two of them this backend cannot parse — `::` is a cast operator it does not have, and `for
    /// update` a locking clause it does not need, since the exclusion is the immediate transaction
    /// (`rule:concurrency/claiming-is-one-statement`). The other three it would accept and no
    /// statement here reaches for: `$1` is a name this driver binds nothing into, because a
    /// [`Split`] is sent as owned values by position; an insert's id is
    /// `sqlite3_last_insert_rowid` and a delete's answer is its affected count, both for
    /// [`CANCEL_SQLITE`]'s reason, so nothing needs a `returning`; and the CTE [`DELETE_POSTGRES`]
    /// carries its two tables in is [`DELETE_SQLITE`]'s pair here.
    ///
    /// Asked of [`super::texts`] rather than of the three that are interesting, so a statement
    /// added to this backend is covered on the day it lands. The second half is what the name says
    /// outright: every text binds by position, and one that binds nothing is not the statement it
    /// replaces.
    #[test]
    fn no_sqlite_statement_binds_another_dialects_placeholder() {
        for (member, sql) in super::texts(nvs_db::Driver::Sqlite) {
            // `with recursive` is this backend's own, and [`QUEUES_SQLITE`] steps with it.
            let own = sql.replace("with recursive ", "");
            for absent in ["$1", "::", "returning", "with ", "for update"] {
                assert!(
                    !own.contains(absent),
                    "{member}'s SQLite text spells `{absent}`, which is another dialect's: {sql}"
                );
            }
            assert!(
                sql.contains('?'),
                "{member}'s SQLite text binds nothing, so it is not the statement it replaces"
            );
        }
    }

    /// `delete … limit` is a build option, and this backend's roster asks for none.
    ///
    /// `libsqlite3-sys`'s bundled build does not set `SQLITE_ENABLE_UPDATE_DELETE_LIMIT`, and
    /// turning it on is the answer this goal refuses: a statement that parses only under a
    /// non-default build stops parsing the day the dependency moves, where
    /// [`PURGE_POSTGRES`]'s `where id in (select id … order by id limit ?)` is a shape every
    /// backend already has. So the bound is inside a subquery here, and this is what says it stayed
    /// there.
    ///
    /// **A `limit` inside parentheses is the `select`'s and one after the last of them is the
    /// `delete`'s**, which is the whole of the distinction: [`PURGE_SQLITE`] spells the word and is
    /// correct, and a text that moved it out of the subquery spells the same word and would be
    /// refused by the engine. The second half asserts the bound is still there at all, because a
    /// purge that lost it satisfies the first half by having nothing to move.
    #[test]
    fn no_sqlite_statement_asks_for_a_delete_limit() {
        for (member, sql) in super::texts(nvs_db::Driver::Sqlite) {
            let Some(at) = sql.find("delete from") else {
                continue;
            };
            let tail = sql[at..].rsplit(')').next().unwrap_or(&sql[at..]);
            assert!(
                !tail.contains("limit"),
                "{member}'s SQLite text bounds its `delete` with a `limit`, which parses only \
                 under `SQLITE_ENABLE_UPDATE_DELETE_LIMIT` and this build turns nothing on"
            );
        }

        for (member, sql) in [("purge", PURGE_SQLITE), ("purge dead", PURGE_DEAD_SQLITE)] {
            assert!(
                sql.contains("limit ?"),
                "{member} is still bounded, and on this backend the bound is in the subquery"
            );
        }
    }

    /// A second text that is not a [`Split`] binds exactly as many values as its first names, which
    /// is the one thing a transcription loses silently. The two counts are not equal by
    /// construction: a `$n` may be named as often as a statement likes and a `?` may not, so
    /// [`STATUS_MYSQL`] carries four placeholders for two values and [`COUNTS_MYSQL`] two for one.
    /// A text that dropped or doubled one still parses on the server and binds a value into the
    /// wrong column.
    ///
    /// Asked of the pairs and not of the [`Split`]s, whose two halves divide one PostgreSQL text's
    /// placeholders between them and so answer a different question. The delete is out for a
    /// nearer reason: [`DELETE_MYSQL`] names its pair once in a derived table where
    /// [`DELETE_POSTGRES`] names each of `$1` and `$2` twice, so the two counts disagree by
    /// design and that constant's doc is where it is written down.
    #[test]
    fn each_second_text_binds_a_value_wherever_its_first_names_one() {
        for (member, postgres, mysql) in [
            ("status", STATUS_POSTGRES, STATUS_MYSQL),
            ("cancel", CANCEL_POSTGRES, CANCEL_MYSQL),
            ("stats", COUNTS_POSTGRES, COUNTS_MYSQL),
            ("roster", QUEUES_POSTGRES, QUEUES_MYSQL),
            ("succeeded", SUCCEEDED_POSTGRES, SUCCEEDED_MYSQL),
            ("retry", RETRY_POSTGRES, RETRY_MYSQL),
            ("purge", PURGE_POSTGRES, PURGE_MYSQL),
            ("purge dead", PURGE_DEAD_POSTGRES, PURGE_DEAD_MYSQL),
            ("jobs", JOBS_POSTGRES, JOBS_MYSQL),
            ("jobs dead", JOBS_DEAD_POSTGRES, JOBS_DEAD_MYSQL),
        ] {
            assert_eq!(
                mysql.matches('?').count(),
                postgres.matches('$').count(),
                "{member}'s MySQL text binds a different number of values than its PostgreSQL twin \
                 names, so one list of arguments cannot be right about both"
            );
        }
        // The one place the two orders differ, asserted rather than left to a doc comment: MySQL's
        // retry writes `run_at` in its `set` clause, which is left of the `where`, so its first
        // value is the delay where PostgreSQL's first is the id. A caller sending PostgreSQL's
        // order into this text would push every job's next attempt out to its own id.
        assert!(
            RETRY_MYSQL
                .split_once("run_at = ?")
                .is_some_and(|(before, _)| !before.contains('?')),
            "MySQL's retry binds the delay before the lease it is keyed on"
        );
    }

    /// A worker reads a claimed job's columns **by ordinal**, so the dialects owe each other more
    /// than a column set here: the same names in the same order. Nothing else would notice them
    /// diverging — a claim that swapped `attempts` and `max_attempts` still runs, still answers as
    /// many values, and puts the backoff ladder on the wrong number.
    ///
    /// The alias is stripped rather than matched, because `attempts + 1 as attempts` is exactly the
    /// difference the split forces ([`CLAIM_MYSQL`]'s doc owns why) and it is not a difference in
    /// what the column *is*.
    ///
    /// One case over every dialect rather than a case each: what is asserted is that they **agree**,
    /// and a per-dialect case can only assert what one of them answered.
    #[test]
    fn all_three_dialects_answer_a_claim_with_the_same_columns() {
        fn named(list: &str) -> Vec<&str> {
            list.split(',')
                .map(|one| one.trim().rsplit(" as ").next().unwrap_or(one).trim())
                .collect()
        }
        fn read_by(claim: &Split, dialect: &str) -> Vec<&'static str> {
            named(
                claim
                    .first
                    .strip_prefix("select ")
                    .and_then(|rest| rest.split_once(" from "))
                    .unwrap_or_else(|| {
                        panic!("{dialect}'s claim reads its columns before its table")
                    })
                    .0,
            )
        }
        let returned = CLAIM_POSTGRES
            .split_once("returning ")
            .expect("PostgreSQL's claim answers with a `returning` list")
            .1;
        let selected = read_by(&CLAIM_MYSQL, "MySQL");
        assert_eq!(
            named(returned),
            selected,
            "a worker reads these by position, so the dialects answer one list or none of them does"
        );
        assert_eq!(
            read_by(&CLAIM_SQLITE, "SQLite"),
            selected,
            "a worker reads these by position, so the dialects answer one list or none of them does"
        );
    }

    /// The fourth dialect answers that same list, read off the clause it names its columns in.
    ///
    /// A case of its own rather than a fourth entry above, because the list is somewhere else in
    /// the statement: a [`Split`] names its columns in the `select` its first half reads them with
    /// and PostgreSQL in a `returning`, while T-SQL has neither over an update and writes
    /// `output inserted.<column>` instead. What is asserted is the same thing either way —
    /// `crates/nvs-cli/src/worker.rs` reads a claimed job's columns by position, so every dialect
    /// answers one list or none of them does.
    #[test]
    fn the_sql_server_claim_answers_the_columns_the_other_dialects_do() {
        fn named(list: &str) -> Vec<&str> {
            list.split(',')
                .map(|one| one.trim().rsplit('.').next().unwrap_or(one).trim())
                .collect()
        }
        let returned = CLAIM_POSTGRES
            .split_once("returning ")
            .expect("PostgreSQL's claim answers with a `returning` list")
            .1;
        let output = CLAIM_SQLSERVER
            .split_once("output ")
            .expect("SQL Server's claim answers with an `output` list")
            .1
            .split_once(" where ")
            .expect("the `update` after the list finds its row by `id`")
            .0;
        assert_eq!(
            named(output),
            named(returned),
            "a worker reads these by position, so the dialects answer one list or none of them does"
        );
    }

    /// [`retry_at`] is `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s ladder and this is what makes it one: the delay doubles, it
    /// stops at [`RETRY_CAP_MS`], and two jobs on the same rung are not due at the same instant.
    ///
    /// Asserted as bounds over the whole ladder rather than as numbers, because the jitter has no
    /// number to assert — what it owes is a *spread inside its rung*, which is exactly what the
    /// containment check below says and what a fixed expectation could not.
    #[test]
    fn a_retry_is_exponential_jittered_and_capped() {
        // The three properties `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`
        // names, each asserted over the whole ladder rather than on one
        // rung: a delay read off a single call would pass for a function that had lost the shift.
        for attempt in 1..=12_i64 {
            let full = 1_000_i64
                .saturating_mul(1 << (attempt - 1))
                .min(RETRY_CAP_MS);
            for id in 1..=64 {
                let due = retry_at(0, attempt, 1_000, id);
                assert!(
                    (full / 2..=full).contains(&due),
                    "attempt {attempt} of job {id} is due at {due}, outside its rung's own half"
                );
            }
        }

        // A rung never lands before the one under it, whichever way the two were jittered, which is
        // what the top-half spread buys over a `[0, full]` one. Only up to the cap: past it the two
        // rungs are the same rung, and the jitter is then free to order them either way — which is
        // the cap doing its job rather than the ladder failing.
        for attempt in 1..=8_i64 {
            assert!(
                retry_at(0, attempt + 1, 1_000, 7) >= retry_at(0, attempt, 1_000, 11),
                "attempt {attempt}'s jitter reached past the rung above it"
            );
        }

        // The cap, from far past it: an attempt count no `max_attempts` would allow still answers a
        // delay rather than an overflow, and a base that would overflow the shift by itself does
        // too.
        assert!((RETRY_CAP_MS / 2..=RETRY_CAP_MS).contains(&retry_at(0, 40, 1_000, 3)));
        assert!((RETRY_CAP_MS / 2..=RETRY_CAP_MS).contains(&retry_at(0, 3, i64::MAX, 3)));

        // And the jitter is a spread and not a constant: the whole point is that jobs failing
        // together do not come back together.
        let first = retry_at(0, 4, 1_000, 1);
        assert!(
            (2..=200).any(|id| retry_at(0, 4, 1_000, id) != first),
            "every job on one rung is due at the same instant, so nothing was jittered"
        );
    }

    /// `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s one arm that is not a policy
    /// choice: a claimed job is refused by the statement that would otherwise remove it.
    ///
    /// **What this asserts is where the predicate sits, which no assertion about an answer can
    /// reach.** A `delete` that read the state and then removed the row would answer `false` for a
    /// job that was claimed at the moment it looked, and would still be the two moments
    /// `rule:concurrency/queue-deletion-is-explicit-and-bounded` says are not survivable — the
    /// claim it is racing lands in the gap, and the row goes out from under a worker that then
    /// reports into a void. The one thing a text can be held to is that the statement carrying
    /// the refusal is the statement doing the removing.
    ///
    /// **The two dialects hold it in two places**, and the framed one is the one worth pinning: a
    /// trailing `where` there is read after the join and would take the dead-letter arm with it.
    #[test]
    fn the_delete_statement_excludes_the_claimed_state_in_its_own_where_clause() {
        let arm = |sql: &'static str, from: &str, to: &str| {
            sql.split_once(from)
                .unwrap_or_else(|| panic!("`{from}` is one of the statement's arms"))
                .1
                .split_once(to)
                .unwrap_or_else(|| panic!("that arm ends at `{to}`"))
                .0
        };

        let jobs = arm(DELETE_POSTGRES, "delete from nvs_jobs", "returning");
        assert!(
            jobs.contains("state <> 1"),
            "the refusal is inside the delete it refuses, and not in a read above it: {jobs}"
        );
        let buried = arm(DELETE_POSTGRES, "delete from nvs_dead_jobs", "returning");
        assert!(
            !buried.contains("state"),
            "`DEAD_TABLE` has no `state` column: being in that table is what `Dead` is: {buried}"
        );

        assert!(
            !DELETE_MYSQL.contains(" where "),
            "a `where` is read after the join here, and a claimed job would drop the row the \
             dead-letter arm hangs on"
        );
        let attached = arm(DELETE_MYSQL, "left join nvs_jobs j on ", "left join");
        assert!(
            attached.contains("j.state <> 1"),
            "the refusal is on the join that attaches the jobs table, so it fails to attach that \
             row alone: {attached}"
        );

        assert!(
            !DELETE_POSTGRES.contains("state = ") && !DELETE_MYSQL.contains("state = "),
            "the removable states are every one but `Claimed`, so neither delete names one it \
             will take"
        );
    }

    /// `purge`'s bound (`rule:concurrency/queue-deletion-is-explicit-and-bounded`), asserted where
    /// a machine with no containers still sees it.
    ///
    /// A server case asserts the bound a call *named*; this asserts that there is no way to send
    /// one of these without a bound at all, which is what
    /// `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect` is about and what a
    /// `purge` over several million rows costs when it is missing. The two dialects spell it in
    /// different places — PostgreSQL bounds the subquery the ids come from and MySQL bounds the
    /// delete itself — so what is held here is the ordering and the placeholder each text ends
    /// with, which is the whole of the bound either way.
    #[test]
    fn every_purge_is_bounded_and_takes_the_oldest_rows_first() {
        for (name, purge, bound) in [
            (
                "PURGE_POSTGRES",
                PURGE_POSTGRES,
                "order by id limit $5::bigint",
            ),
            (
                "PURGE_DEAD_POSTGRES",
                PURGE_DEAD_POSTGRES,
                "order by id limit $4::bigint",
            ),
            ("PURGE_MYSQL", PURGE_MYSQL, "order by id limit ?"),
            ("PURGE_DEAD_MYSQL", PURGE_DEAD_MYSQL, "order by id limit ?"),
        ] {
            assert!(
                purge.contains(bound),
                "{name} does not name `{bound}`, and a sweep of the one table that grows without \
                 bound holds a lock for as long as it takes: {purge}"
            );
        }
    }

    /// A `Value` array shaped like the one [`purge_state_of`] reads its `{ state: … }` out of.
    ///
    /// Only that slot is written. The other three options have helpers of their own, and a text
    /// `Value` would carry a reference this array has nothing to release it with.
    fn purge_reading(state: Value) -> [Value; 5] {
        let mut args = [Value::null(); 5];
        args[PURGE_STATE_ARG] = state;
        args
    }

    /// `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s one arm that is not a policy
    /// choice, asserted over the whole enum rather than over the case that is interesting: whatever
    /// a call names, the text this member would send cannot reach a row a worker holds.
    ///
    /// **A sweep and not a line**, because the option is a closed enum: a sixth case added to
    /// [`STATE`] arrives here as a selection nobody classified, and this is what says so. Each case
    /// is either refused before a statement is chosen at all, or lands on a text carrying the
    /// refusal itself — [`PURGE_POSTGRES`]'s `state <> 1`, or [`DEAD_TABLE`], where a claimed row
    /// cannot be at all: a job is moved there only once it has stopped being attempted.
    #[test]
    fn purge_has_no_option_that_reaches_a_claimed_row() {
        for (case, ordinal) in STATE.cases {
            let Ok(selection) = purge_state_of(&purge_reading(Value::int(*ordinal))) else {
                assert_eq!(
                    *case, "Claimed",
                    "the refused case is the one a worker is holding, and it is the only one"
                );
                continue;
            };
            let (postgres, framed, sqlserver, sqlite, table) = purge_texts(selection);
            for (dialect, sql) in [
                ("postgres", postgres),
                ("mysql", framed),
                ("sqlserver", sqlserver),
                ("sqlite", sqlite),
            ] {
                assert!(
                    sql.contains("state <> 1") || table == DEAD_TABLE,
                    "{dialect}: `{case}` selects a text that could remove a claimed row: {sql}"
                );
            }
        }
    }

    /// The refusal a caller meets, which is the half a statement's text cannot carry: the message
    /// is where a program finds out *which* case it wrote is the one with no removal in it.
    ///
    /// Thrown rather than fatal, and `LogicError` rather than the bare `RuntimeError` a
    /// [`Fault::thrown`] would be: naming `Claimed` is a call site that asked for something the
    /// runtime will not do, which is `push`'s `maximumAttempts: 0` one member over.
    #[test]
    fn purge_naming_the_claimed_state_throws_logic_error_and_names_the_case() {
        let claimed = STATE
            .cases
            .iter()
            .find(|(name, _)| *name == "Claimed")
            .expect("`Claimed` is one of the enum's cases")
            .1;
        let refused = purge_state_of(&purge_reading(Value::int(claimed)))
            .err()
            .expect("a purge naming the claimed state removes nothing and says so");
        let Fault::Thrown(class, message) = refused else {
            panic!("a call site error is thrown for a program to catch, not a fatal");
        };
        assert!(
            matches!(class, ThrownClass::Logic),
            "the class is the one `rule:core-api/shape-rules` gives an argument a member refuses"
        );
        assert!(
            message.contains("Claimed"),
            "the message names the case that was written: {message}"
        );
    }

    /// `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s default set, asserted where the
    /// member *reads* it rather than where the
    /// statement writes it.
    ///
    /// [`queue_statements_agree_with_the_state_enum`] holds the two ordinals inside
    /// [`PURGE_POSTGRES`]'s own text; this holds the reading in front of them. A call naming no
    /// state binds no ordinal at all, so the set is the statement's and cannot be one this layer
    /// quietly widened — and each of `Dead` and `Pending` is reachable only by the call that names
    /// it, which is what keeps *nothing is discarded silently* a property of every deployment
    /// rather than of the runtime alone.
    #[test]
    fn purge_with_no_state_takes_succeeded_and_cancelled_and_neither_dead_nor_pending() {
        assert!(
            matches!(
                purge_state_of(&purge_reading(Value::null())),
                Ok(Selection::Jobs(None))
            ),
            "a call naming no state binds no ordinal, so the statement's own two literals are the \
             whole of the default set"
        );
        for (case, ordinal) in STATE.cases {
            if *case == "Claimed" {
                continue;
            }
            let named = purge_state_of(&purge_reading(Value::int(*ordinal)))
                .expect("every case but the claimed one selects something");
            let reached = match named {
                Selection::Jobs(state) => state == Some(*ordinal),
                // Being in the other table is what `Dead` is, so its selection carries no ordinal.
                Selection::Dead => *case == "Dead",
            };
            assert!(
                reached,
                "`{case}` is reached by the call that names it, and the nameless call above \
                 reached none of them"
            );
        }
    }

    /// The dead-letter table, asserted as the member's own routing: one case reads it, and it is
    /// the one being in that table *is*.
    ///
    /// What the statements' texts can say is that [`PURGE_DEAD_POSTGRES`] names [`DEAD_TABLE`] and
    /// no ordinal; what they cannot say is which call arrives there. A selection sending `Pending`
    /// to the dead-letter table would remove the record that work was lost while every statement
    /// in the module still read correctly on its own line.
    #[test]
    fn purge_naming_dead_reads_the_dead_letter_table_and_no_other_selection_does() {
        let mut reading = 0;
        for (case, ordinal) in STATE.cases {
            let Ok(selection) = purge_state_of(&purge_reading(Value::int(*ordinal))) else {
                continue;
            };
            let (postgres, framed, sqlserver, sqlite, table) = purge_texts(selection);
            if *case == "Dead" {
                reading += 1;
                for (dialect, sql) in [
                    ("postgres", postgres),
                    ("mysql", framed),
                    ("sqlserver", sqlserver),
                    ("sqlite", sqlite),
                ] {
                    assert!(
                        table == DEAD_TABLE
                            && sql.contains(DEAD_TABLE)
                            && !sql.contains(&format!("{JOBS_TABLE} ")),
                        "{dialect}: `Dead` removes from the table the dead-letter move put the row into, and \
                         from that one alone: {sql}"
                    );
                }
            } else {
                assert_eq!(
                    table, JOBS_TABLE,
                    "`{case}` is a state of a row in the jobs table, and is removed from there"
                );
            }
        }
        assert_eq!(
            reading, 1,
            "exactly one of the enum's cases reads the dead-letter table"
        );
    }

    /// `purge`'s default bound and its count, asserted on the registry row rather than on a text.
    ///
    /// [`every_purge_is_bounded_and_takes_the_oldest_rows_first`] holds that no statement can be
    /// *sent* without a bound; this holds that no call can be *written* without one, which is a
    /// different claim: the option's default is a number, so an omitting call site materializes
    /// [`DEFAULT_PURGE_LIMIT`] rather than an absence some later reading would have to invent a
    /// bound for. The count beside it is the other half of the same sentence — a `bool` there
    /// would leave `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s drain loop with
    /// nothing to terminate on.
    #[test]
    fn purge_is_bounded_with_nothing_written_and_answers_the_count_it_removed() {
        let row = CLASS
            .methods
            .iter()
            .find(|member| member.name == "purge")
            .expect("`purge` is one of the class's members");
        assert!(
            matches!(row.return_ty, CoreTy::Uint),
            "the answer is how many rows went, which is what a caller's loop reads"
        );
        let CoreTy::Options(options) = &row.params[1] else {
            panic!("the filter is one trailing options shape, as `push`'s is");
        };
        let limit = options
            .iter()
            .find(|option| option.name == "limit")
            .expect("the bound is one of the shape's fields");
        assert!(
            matches!(limit.default, Const::Uint(DEFAULT_PURGE_LIMIT)),
            "an omitting call site materializes the bound itself, not an absence"
        );
        const {
            assert!(
                DEFAULT_PURGE_LIMIT > 0,
                "a bound of zero is a member that removes nothing and a loop that never drains"
            );
        }
    }

    /// `rule:concurrency/queue-members`' roster: what the class declares, and which of its members
    /// `queue.purge` is asked about.
    ///
    /// **The eight are asserted together, because the claim is about the boundary between them.**
    /// A `queue.purge` missing from a removal member would leave the record that work existed
    /// removable by anything that can reach a queue name, and one missing from `jobs` or `retry`
    /// would hand any request every other job's receipt or a dead job's rerun. `push` needs
    /// `script.spawn` alone, which asks no operator list on the application's request path.
    /// Written as an if-and-only-if over every member rather than as one line per member, so a
    /// ninth member added to the class fails here until somebody decides which side of that
    /// boundary it is on.
    #[test]
    fn core_queue_declares_the_operators_four_and_each_declares_the_capability() {
        let declared: Vec<&str> = CLASS.methods.iter().map(|member| member.name).collect();
        assert_eq!(
            declared,
            [
                "push", "status", "cancel", "stats", "delete", "purge", "jobs", "retry"
            ],
            "the operator's four sit beside the four a request asks, and not among them"
        );
        for member in CLASS.methods {
            let (_, _, grant) = CAPABILITIES
                .iter()
                .find(|(class, name, _)| *class == NAME && *name == member.name)
                .unwrap_or_else(|| panic!("`{}` declares what it may reach", member.name));
            assert_eq!(
                matches!(grant, Some(nvs_config::Cap::QueuePurge)),
                matches!(member.name, "delete" | "purge" | "jobs" | "retry"),
                "`{}` is asked for `queue.purge` exactly when it is an operator's member",
                member.name
            );
        }
    }

    /// `rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them` as a reader of the reference
    /// meets it: the two options are opposites at the point they touch, so the card that documents
    /// one documents the other beside it and says which does which.
    ///
    /// **The adjacency is the assertion**, not decoration. A caller reaching for "delete this
    /// batch" finds `key` first — it is the older option — and a card that explained dedupe
    /// without the group name next to it is how a 500-job batch gets tagged with a key and becomes
    /// a 1-job batch at the enqueue that created it.
    #[test]
    fn pushs_reference_card_documents_tag_beside_key_and_says_which_one_groups() {
        let at = |name: &str| {
            PUSH_DOC
                .params
                .iter()
                .position(|param| param.name == name)
                .unwrap_or_else(|| panic!("`{name}` is one of the options the card documents"))
        };
        assert_eq!(
            at("tag"),
            at("key") + 1,
            "the two are read together, so the card documents them together"
        );
        let desc = |name: &str| PUSH_DOC.params[at(name)].desc;
        assert!(
            desc("tag").contains("group") && !desc("key").contains("group"),
            "the card says which of the two names a group: {}",
            desc("tag")
        );
        assert!(
            desc("key").contains("duplicate"),
            "and which admits one pending job: {}",
            desc("key")
        );
    }

    /// One key in two queues is two slots, and so are two pairs whose joined text is equal or
    /// that differ only in case. Every slot fits its column.
    #[test]
    fn a_dedupe_slot_belongs_to_one_queue_and_one_key() {
        let long = "k".repeat(1_000);
        let pairs = [
            ("mail", "7"),
            ("reports", "7"),
            ("mail7", ""),
            ("mail", "a"),
            ("mail", "A"),
            ("mail", long.as_str()),
        ];
        let slots: std::collections::BTreeSet<String> = pairs
            .iter()
            .map(|(queue, key)| super::dedupe_slot(queue, key))
            .collect();
        assert_eq!(slots.len(), pairs.len());
        assert!(slots.iter().all(|slot| slot.len() == 64));
        assert!(slots.contains(&super::dedupe_slot("mail", "7")));
    }

    /// `rule:concurrency/queue-deletion-is-explicit-and-bounded` as the reference states it, which
    /// is the one place a caller reads what a
    /// `purge` naming nothing removes.
    ///
    /// **The default set and the two opt-ins have to be on the card and not only in the rule**,
    /// because the failure they guard against is silent: a caller who believes the default sweeps
    /// the dead-letter table writes a retention job that deletes the record an incident review
    /// reads, and nothing at the call site would have told it otherwise. The count is on the same
    /// card for the same reason — it is what `rule:concurrency/queue-deletion-is-explicit-and-bounded`'s
    /// drain loop reads, and a caller that never learns of it writes one call and believes the
    /// table is empty.
    #[test]
    fn purges_reference_card_names_the_default_set_the_two_opt_ins_and_the_count() {
        for case in ["Succeeded", "Cancelled", "Dead", "Pending"] {
            assert!(
                PURGE_DOC.short.contains(case),
                "the card names `{case}`, which is a state a caller has to know the answer about"
            );
        }
        let state = PURGE_DOC
            .params
            .iter()
            .find(|param| param.name == "state")
            .expect("the option that selects them is documented");
        assert!(
            state.desc.contains("Dead") && state.desc.contains("Pending"),
            "the two opt-ins are explained where they are written: {}",
            state.desc
        );
        assert!(
            PURGE_DOC.ret.contains("deleted") && PURGE_DOC.ret.contains('0'),
            "the answer is the count, and the `0` is what ends the loop: {}",
            PURGE_DOC.ret
        );
        let refused = PURGE_DOC
            .errors
            .iter()
            .find(|thrown| thrown.error == "LogicError")
            .expect("the one state with no removal in it throws, and the card says so");
        assert!(
            refused.desc.contains("Claimed"),
            "the throw names the case that was written: {}",
            refused.desc
        );
    }

    /// The statements in this module write and read [`STATE`]'s ordinals as SQL literals, which no
    /// `const` can reach into. This is the assertion [`PENDING`]'s doc comment owes: the enum a
    /// program compares against and the column a worker claims from are one representation, and
    /// nothing else would notice them drifting apart.
    // covers: Core\Queue\State
    #[test]
    fn queue_statements_agree_with_the_state_enum() {
        let case = |name: &str| {
            STATE
                .cases
                .iter()
                .find(|(spelt, _)| *spelt == name)
                .unwrap_or_else(|| panic!("`{}` declares no `{name}` case", STATE.name))
                .1
        };
        assert_eq!(
            i64::from(PENDING),
            case("Pending"),
            "a pushed row's `state` is what `status` reads back as `Pending`"
        );
        assert_eq!(
            case("Pending"),
            0,
            "`CLAIM_POSTGRES`'s first arm spells this `0`"
        );
        assert!(
            CLAIM_POSTGRES.contains("state = 0") && CLAIM_MYSQL.first.contains("state = 0"),
            "both claims seek pending rows by the ordinal above"
        );
        // Neither push spells the ordinal at all: `dedupe_pending` carries what `state = 0` used to
        // say, in the form a plain unique key can answer, and the statements around it are what
        // maintain it. This is the assertion that both dialects go through that column.
        assert!(
            INSERT_POSTGRES.contains("dedupe_pending = $1::text")
                && INSERT_MYSQL.first.contains("dedupe_pending = ?"),
            "both dedupe arms read the column that carries pending-ness rather than the ordinal"
        );
        assert_eq!(
            case("Dead"),
            3,
            "every `status`'s dead-letter arm spells this `3`"
        );
        for (dialect, status) in [
            ("postgres", STATUS_POSTGRES),
            ("mysql", STATUS_MYSQL),
            ("sqlite", STATUS_SQLITE),
            ("sqlserver", STATUS_SQLSERVER),
        ] {
            assert!(
                status.contains(
                    "select 3, attempts, max_attempts, run_at, failed_at, errors from nvs_dead_jobs"
                ),
                "{dialect}: `status` answers the ordinal above for a dead-lettered job"
            );
            assert!(
                status.contains(JOBS_TABLE) && status.contains(DEAD_TABLE),
                "{dialect}: `status` reads both of the queue's tables"
            );
        }
        assert_eq!(
            case("Cancelled"),
            4,
            "every `cancel` writes this ordinal in place of `Pending`"
        );
        for (dialect, cancel) in [
            ("postgres", CANCEL_POSTGRES),
            ("mysql", CANCEL_MYSQL),
            ("sqlite", CANCEL_SQLITE),
            ("sqlserver", CANCEL_SQLSERVER),
        ] {
            assert!(
                cancel.contains("set state = 4") && cancel.contains("and state = 0"),
                "{dialect}: `cancel` moves a job from the ordinal above to the one before it, and \
                 only that one"
            );
        }
        assert_eq!(
            case("Claimed"),
            1,
            "`DELETE_POSTGRES` refuses this ordinal, and `COUNTS_POSTGRES` counts it"
        );
        assert!(
            DELETE_POSTGRES.contains("state <> 1")
                && DELETE_MYSQL.contains("j.state <> 1")
                && DELETE_SQLITE.first.contains("state <> 1"),
            "every delete leaves the ordinal above where it is, which is the one arm of \
             `rule:concurrency/queue-deletion-is-explicit-and-bounded` that is not a policy choice"
        );
        assert!(
            DELETE_POSTGRES.contains(JOBS_TABLE)
                && DELETE_POSTGRES.contains(DEAD_TABLE)
                && DELETE_MYSQL.contains(JOBS_TABLE)
                && DELETE_MYSQL.contains(DEAD_TABLE)
                && DELETE_SQLITE.first.contains(JOBS_TABLE)
                && DELETE_SQLITE.then.contains(DEAD_TABLE),
            "a receipt names a job across the dead-letter move, so every delete reaches both of the queue's tables"
        );
        assert!(
            !DELETE_SQLITE.then.contains("state"),
            "the arm over the other table names no ordinal at all, because being in that table is \
             what `Dead` is"
        );
        // `purge` selects a set where `delete` names a receipt, so the ordinals are in the text
        // twice over: the set a call selected nothing for, and the one arm no call may select.
        for (dialect, purge) in [
            ("postgres", PURGE_POSTGRES),
            ("mysql", PURGE_MYSQL),
            ("sqlite", PURGE_SQLITE),
        ] {
            assert!(
                purge.contains(&format!(
                    "state in ({}, {})",
                    case("Succeeded"),
                    case("Cancelled")
                )),
                "{dialect}: a purge naming no state removes what has finished, which is those two \
                 ordinals and no others"
            );
            assert!(
                purge.contains("state <> 1"),
                "{dialect}: `purge` has no options that reach a claimed job, and the text refuses \
                 the ordinal as well as the member does"
            );
            assert!(
                !purge.contains(DEAD_TABLE),
                "{dialect}: `State::Dead` is the other table's whole selection, so the statement \
                 every other selection sends never reaches it"
            );
        }
        for (dialect, purge) in [
            ("postgres", PURGE_DEAD_POSTGRES),
            ("mysql", PURGE_DEAD_MYSQL),
            ("sqlite", PURGE_DEAD_SQLITE),
        ] {
            assert!(
                !purge.contains("state"),
                "{dialect}: being in the dead-letter table is what `Dead` is, so its purge names \
                 no ordinal at all"
            );
            assert!(
                purge.contains(DEAD_TABLE) && !purge.contains(JOBS_TABLE),
                "{dialect}: `State::Dead` selects the table the dead-letter move put the row into, and only that \
                 one"
            );
        }
        assert_eq!(
            case("Succeeded"),
            2,
            "`SUCCEEDED_POSTGRES` writes this ordinal for an attempt that returned"
        );
        // Both dialects for each write-back, because each spells the ordinal in its own text: a
        // second text that transcribed the statement and not the number would run everywhere and
        // finish a job into a state nothing reads.
        for (dialect, succeeded) in [("postgres", SUCCEEDED_POSTGRES), ("mysql", SUCCEEDED_MYSQL)] {
            assert!(
                succeeded.contains("set state = 2"),
                "{dialect}: the write-back for a job that ran spells the ordinal above"
            );
        }
        for (dialect, retry) in [("postgres", RETRY_POSTGRES), ("mysql", RETRY_MYSQL)] {
            assert!(
                retry.contains("set state = 0"),
                "{dialect}: a retried job goes back to `Pending`'s own ordinal, which is what makes \
                 it claimable"
            );
        }
        assert!(
            COUNTS_POSTGRES.contains("filter (where state = 0)"),
            "`COUNTS_POSTGRES` counts waiting jobs by `Pending`'s own ordinal"
        );
        for (dialect, counts) in [("mysql", COUNTS_MYSQL), ("sqlite", COUNTS_SQLITE)] {
            assert!(
                counts.contains("case when state = 0") && counts.contains("case when state = 1"),
                "{dialect}: `stats` counts by the two ordinals above, in the spelling a dialect \
                 without `filter` has for a filtered count"
            );
        }
        assert_eq!(
            case("Claimed"),
            1,
            "`COUNTS_POSTGRES`'s second counter spells this `1`"
        );
        // Both dialects, because both spell the ordinals themselves: the arms are in the half that
        // reads and the write is in the half that takes, which is the one place the split moved an
        // ordinal from one text to another.
        for (dialect, takes, arms) in [
            ("postgres", CLAIM_POSTGRES, CLAIM_POSTGRES),
            ("mysql", CLAIM_MYSQL.then, CLAIM_MYSQL.first),
        ] {
            assert!(
                takes.contains("set state = 1") && arms.contains("state = 1 and claimed_at"),
                "{dialect}: a claim writes the ordinal above, and the timeout takes it back"
            );
            assert!(
                arms.contains("state = 0 and run_at"),
                "{dialect}: a claim's first arm takes pending rows by `Pending`'s own ordinal"
            );
        }
        for (dialect, roster) in [
            ("postgres", QUEUES_POSTGRES),
            ("mysql", QUEUES_MYSQL),
            ("sqlite", QUEUES_SQLITE),
            ("sqlserver", QUEUES_SQLSERVER),
        ] {
            assert!(
                roster.contains("due.state = 0 and due.run_at <=")
                    && roster.contains("state = 1 and claimed_at <="),
                "{dialect}: the roster asks the claim's two arms, so a roster entry is a queue with \
                 due work in it"
            );
        }
        assert!(
            COUNTS_POSTGRES.contains("filter (where state = 1)"),
            "`COUNTS_POSTGRES` counts jobs a worker holds by the ordinal above"
        );
        for (dialect, counts) in [
            ("postgres", COUNTS_POSTGRES),
            ("mysql", COUNTS_MYSQL),
            ("sqlite", COUNTS_SQLITE),
        ] {
            assert!(
                counts.contains(JOBS_TABLE) && counts.contains(DEAD_TABLE),
                "{dialect}: `stats` reads both of the queue's tables, taking the depth from the second"
            );
        }
    }

    /// `rule:core-classes/queue-storage-is-a-table`'s guarantee is a plain column under a plain
    /// unique key, which means the statements are what maintain it — so this asks every statement
    /// that moves a job in or out of `Pending`, not the one that reads the column.
    ///
    /// **An agreement test, and that is the shape the guarantee needs.** A dialect that named
    /// `dedupe_pending` in its push and nowhere else would hold a key against a job long since
    /// finished, and the push is the one statement that would still look right on its own line.
    /// What both dialects owe is the same four facts: the insert writes it, the three transitions
    /// out of `Pending` clear it, the retry restores it from `dedupe_key`, and the dead-letter
    /// names it nowhere because the row leaves [`JOBS_TABLE`] entirely.
    #[test]
    fn every_transition_out_of_pending_maintains_the_dedupe_column() {
        for (dialect, push, claim, succeeded, retry, cancel, moving) in [
            (
                "postgres",
                INSERT_POSTGRES,
                CLAIM_POSTGRES,
                SUCCEEDED_POSTGRES,
                RETRY_POSTGRES,
                CANCEL_POSTGRES,
                DEAD_LETTER_POSTGRES,
            ),
            (
                "mysql",
                INSERT_MYSQL.then,
                CLAIM_MYSQL.then,
                SUCCEEDED_MYSQL,
                RETRY_MYSQL,
                CANCEL_MYSQL,
                DEAD_LETTER_MYSQL.first,
            ),
            (
                "sqlserver",
                INSERT_SQLSERVER.then,
                CLAIM_SQLSERVER,
                SUCCEEDED_SQLSERVER,
                RETRY_SQLSERVER,
                CANCEL_SQLSERVER,
                DEAD_LETTER_SQLSERVER.first,
            ),
        ] {
            assert!(
                push.contains("dedupe_pending"),
                "{dialect}: the push writes the column `nvs_jobs_dedupe` is built over"
            );
            for (name, statement) in [
                ("claim", claim),
                ("write-back", succeeded),
                ("cancel", cancel),
            ] {
                assert!(
                    statement.contains("dedupe_pending = null"),
                    "{dialect}: the {name} leaves the job not pending, so it clears the column and \
                     a second push of the key is admitted"
                );
            }
            assert!(
                retry.contains("dedupe_pending = dedupe_key"),
                "{dialect}: the retry arms the job again, so the key it was pushed under is \
                 pending again too"
            );
            assert!(
                !moving.contains("dedupe_pending"),
                "{dialect}: a dead-lettered row leaves `{JOBS_TABLE}`, so nothing has to release \
                 its key and `{DEAD_TABLE}` has no such column"
            );
        }
    }

    /// `rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`, asked of the statements as the
    /// exact mirror of the test above: what the dedupe column owes every transition, the tag owes
    /// none of.
    ///
    /// **The two columns are opposites at the point they touch**, so the assertion that carries the
    /// rule is not that `tag` is written — it is that nothing ever assigns it again. A `tag = null`
    /// in the claim would make every group a group of one pending job the moment a worker took the
    /// first of them, and it is the transition beside it in every one of these statements, so it is
    /// the edit a session lands by symmetry. The dead-letter is the one statement that names the
    /// column, and there it is copied rather than cleared: a purge by tag has to reach the rows
    /// that failed, which is where the record of lost work is.
    #[test]
    fn nothing_releases_a_tag_the_way_a_claim_releases_a_dedupe_key() {
        for (dialect, push, claim, succeeded, retry, cancel, moving) in [
            (
                "postgres",
                INSERT_POSTGRES,
                CLAIM_POSTGRES,
                SUCCEEDED_POSTGRES,
                RETRY_POSTGRES,
                CANCEL_POSTGRES,
                DEAD_LETTER_POSTGRES,
            ),
            (
                "mysql",
                INSERT_MYSQL.then,
                CLAIM_MYSQL.then,
                SUCCEEDED_MYSQL,
                RETRY_MYSQL,
                CANCEL_MYSQL,
                DEAD_LETTER_MYSQL.first,
            ),
        ] {
            assert!(
                push.contains("tag"),
                "{dialect}: the push is the one statement that writes a tag, since grouping is \
                 decided at the enqueue"
            );
            for (name, statement) in [
                ("claim", claim),
                ("write-back", succeeded),
                ("cancel", cancel),
                ("retry", retry),
            ] {
                assert!(
                    !statement.contains("tag"),
                    "{dialect}: the {name} names `tag`, so something releases a group the way a \
                     claim releases a key — and a tag is not a lock"
                );
            }
            assert!(
                moving.contains("tag"),
                "{dialect}: a dead-lettered row leaves `{JOBS_TABLE}` carrying its tag, or a purge \
                 by tag cannot reach the rows that failed"
            );
        }
    }

    /// The half of the rule that is about the *request path*: a tag costs a claim nothing, because
    /// no statement a worker runs to find or re-arm a job reads it.
    ///
    /// Asserted as absence over the whole text rather than over a clause, since the ways to make a
    /// tag cost the claim something are not one construct — a `select` list that carries it, an
    /// `order by` that reads it, a `where` that filters on it. `nvs_jobs_tag` is written for
    /// `purge` alone, and an index the claim's plan reaches for is a second thing every enqueue is
    /// paying to maintain.
    #[test]
    fn the_claim_and_retry_statements_read_no_tag_at_all() {
        for (dialect, statements) in [
            ("postgres", vec![CLAIM_POSTGRES, RETRY_POSTGRES]),
            (
                "mysql",
                vec![CLAIM_MYSQL.first, CLAIM_MYSQL.then, RETRY_MYSQL],
            ),
        ] {
            for statement in statements {
                assert!(
                    !statement.contains("tag"),
                    "{dialect}: a statement on the request path reads `tag`: {statement}"
                );
            }
        }
    }

    /// Three separate places say what order [`STATS`]'s counters are in — [`COUNTS_POSTGRES`]'s select
    /// list, the slot roster, and the `*_AT` index each reader passes — and only the first is
    /// beyond a test's reach. Nothing else would notice the other two disagreeing: a swapped pair
    /// still type-checks, still runs, and answers the wrong number.
    #[test]
    fn every_stats_counter_reads_the_slot_its_member_is_named_for() {
        let members: Vec<&str> = STATS.instance.iter().map(|one| one.name).collect();
        assert_eq!(
            members, STATS.slots,
            "each counter is named for the slot it reads, in `COUNTS_POSTGRES`'s column order"
        );
        for (at, slot) in [
            (STATS_PENDING_AT, STATS_PENDING_SLOT),
            (STATS_CLAIMED_AT, STATS_CLAIMED_SLOT),
            (STATS_ATTEMPTS_AT, STATS_ATTEMPTS_SLOT),
            (STATS_DEAD_AT, STATS_DEAD_SLOT),
            (STATS_DEAD_ATTEMPTS_AT, STATS_DEAD_ATTEMPTS_SLOT),
            (STATS_NON_TRANSACTIONAL_AT, STATS_NON_TRANSACTIONAL_SLOT),
        ] {
            assert_eq!(
                STATS.slots[at], slot,
                "the index `{slot}`'s reader passes is the slot of that name"
            );
        }
    }

    /// The counter the dead-letter move would leave a queue without: a job's attempts leave
    /// [`JOBS_TABLE`] with the row that exhausted them, so a deployment reading `attempts` alone
    /// watches the number *fall* as work is given up on. The fifth counter is where those attempts
    /// are counted instead.
    ///
    /// **Asserted on the statement and on the record together**, because either half alone reads
    /// as done: a record with a fifth member whose column nothing selects answers whatever the row
    /// is short of, and a select list with a fifth column no slot reads answers it to nobody.
    ///
    /// **And asserted as two subqueries over [`DEAD_TABLE`] in every dialect**, which is the shape
    /// that makes the two attempt counters disjoint. A sum written over both tables would answer
    /// plausibly on a queue that has never lost a job and would double-count nothing until the
    /// first one moved, which is the moment an operator reads `stats` for.
    #[test]
    fn queue_stats_has_a_fifth_counter() {
        assert_eq!(
            STATS
                .instance
                .get(STATS_DEAD_ATTEMPTS_AT)
                .map(|one| one.name),
            Some(STATS_DEAD_ATTEMPTS_SLOT),
            "the fifth counter is a member for the reason the other four are"
        );
        assert_ne!(
            STATS_ATTEMPTS_AT, STATS_DEAD_ATTEMPTS_AT,
            "the live sum and the buried sum are two counters and not one read twice"
        );
        for (dialect, counts, summed) in [
            (
                "postgres",
                COUNTS_POSTGRES,
                "(select coalesce(sum(attempts), 0) from nvs_dead_jobs",
            ),
            (
                "mysql",
                COUNTS_MYSQL,
                "(select cast(coalesce(sum(attempts), 0) as signed) from nvs_dead_jobs",
            ),
            (
                "sqlite",
                COUNTS_SQLITE,
                "(select cast(coalesce(sum(attempts), 0) as signed) from nvs_dead_jobs",
            ),
            (
                "sqlserver",
                COUNTS_SQLSERVER,
                "(select coalesce(sum(cast(attempts as bigint)), 0) from nvs_dead_jobs",
            ),
        ] {
            assert!(
                counts.contains(summed),
                "{dialect}: `stats` sums no attempts over `{DEAD_TABLE}`, so a job's attempts are \
                 lost the moment the dead-letter move takes it"
            );
            assert_eq!(
                counts.matches(DEAD_TABLE).count(),
                2,
                "{dialect}: the depth and the buried attempts are one subquery each over \
                 `{DEAD_TABLE}`"
            );
        }
    }

    /// `rule:concurrency/foreign-connection-enqueue-is-counted`'s two halves: every dialect's
    /// insert writes the column, and every dialect's count reads it as the record's last counter.
    ///
    /// **Asserted on both statements and on the record together**, for the fifth counter's reason:
    /// a column the insert writes and no count reads is a fact nobody can see, and a count over a
    /// column no insert writes answers `0` forever.
    #[test]
    fn queue_stats_counts_the_pushes_outside_the_callers_transaction() {
        assert_eq!(
            STATS.slots.len(),
            6,
            "the record carries the non-transactional count beside the five it had"
        );
        assert_eq!(
            STATS.instance.last().map(|one| one.name),
            Some(STATS_NON_TRANSACTIONAL_SLOT),
            "the sixth counter is a member for the reason the other five are"
        );
        for (dialect, insert) in [
            ("postgres", INSERT_POSTGRES),
            ("mysql", INSERT_MYSQL.then),
            ("sqlite", INSERT_SQLITE.then),
            ("sqlserver", INSERT_SQLSERVER.then),
        ] {
            assert!(
                insert.contains("limits, non_transactional, token)"),
                "{dialect}: the insert writes `non_transactional` after the narrowing, and only the \
                 token after it"
            );
        }
        for (dialect, counts) in [
            ("postgres", COUNTS_POSTGRES),
            ("mysql", COUNTS_MYSQL),
            ("sqlite", COUNTS_SQLITE),
            ("sqlserver", COUNTS_SQLSERVER),
        ] {
            let at = counts
                .find("count(non_transactional)")
                .unwrap_or_else(|| panic!("{dialect}: `stats` does not count `non_transactional`"));
            assert!(
                counts[..at].matches(DEAD_TABLE).count() == 2,
                "{dialect}: the count is the sixth column, after both `{DEAD_TABLE}` subqueries"
            );
        }
    }

    /// [`schema`] as a server holds it: every table rebuilt through the builders that declared it,
    /// with each name in `dropped` — a table's or a key's — left out, and each pair in `renamed`
    /// re-declaring a key under a different identifier over the same columns.
    ///
    /// Rebuilt rather than written out because a hand-written copy of the queue's seventeen columns
    /// would be a second schema to keep right, and a test asking what a database *lacks* has to
    /// start from one that lacks nothing.
    fn as_held(dropped: &[&str], renamed: &[(&str, &str)]) -> nvs_db::Schema {
        fn names(columns: &[nvs_db::Ident]) -> Vec<&str> {
            columns.iter().map(nvs_db::Ident::as_str).collect()
        }
        let under = |name: &str| -> Option<String> {
            if dropped.contains(&name) {
                return None;
            }
            Some(
                renamed
                    .iter()
                    .find(|(from, _)| *from == name)
                    .map_or_else(|| name.to_owned(), |(_, to)| (*to).to_owned()),
            )
        };

        let wanted = super::schema();
        let mut tables = Vec::new();
        for want in wanted.tables() {
            if dropped.contains(&want.name().as_str()) {
                continue;
            }
            let mut table =
                nvs_db::schema::Table::new(want.name().as_str(), want.columns().to_vec())
                    .expect("a table rebuilds from the columns it already carries");
            table = table
                .primary_key(&names(want.primary_key_columns()))
                .expect("a table's own primary key names its own columns");
            for key in want.unique_keys() {
                if let Some(name) = under(key.name().as_str()) {
                    table = table
                        .unique(&name, &names(key.columns()))
                        .expect("a unique key rebuilds over the columns it already covers");
                }
            }
            for key in want.indexes() {
                if let Some(name) = under(key.name().as_str()) {
                    table = table
                        .index(&name, &names(key.columns()))
                        .expect("an index rebuilds over the columns it already covers");
                }
            }
            tables.push(table);
        }
        nvs_db::Schema::new(tables).expect("the rebuilt tables are the ones `schema` named apart")
    }

    /// `rule:core-classes/queue-storage-is-a-table`'s guarantee asked of the *database*, before a
    /// queue is served at all, rather than of the statement while a request runs.
    ///
    /// **Asserted on the empty answer as hard as on the full one.** A judgement that names
    /// something missing on a converged database refuses every boot there is, which is the worse
    /// failure of the two: a queue that will not start is an outage where a queue missing its key
    /// is a race. So the converged case, the renamed key and a database two things behind are one
    /// test — each of the three is what the other two would not catch.
    ///
    /// **And on the order**, because the line an operator reads first is the point of it:
    /// [`DEDUPE_KEY`] is the absence a running queue cannot see, where a missing column or index
    /// fails the first statement that names it.
    #[test]
    fn a_queue_whose_schema_is_behind_is_refused_at_boot() {
        assert!(
            super::schema_shortfall(&as_held(&[], &[])).is_empty(),
            "a database converged to `schema` is behind on nothing, so nothing refuses its boot"
        );

        let renamed = super::schema_shortfall(&as_held(&[], &[(DEDUPE_KEY, "pending_once")]));
        assert!(
            renamed.is_empty(),
            "the guarantee is the uniqueness over `dedupe_pending`, not the identifier it was \
             created under: {renamed:?}"
        );

        let no_key = super::schema_shortfall(&as_held(&[DEDUPE_KEY], &[]));
        assert_eq!(
            no_key.len(),
            1,
            "a database short of the dedupe key alone is short of exactly that: {no_key:?}"
        );
        assert!(
            no_key[0].contains(DEDUPE_KEY) && no_key[0].contains("dedupe_pending"),
            "the line names the key and the column it is over, which is what an operator migrates \
             towards: {no_key:?}"
        );

        let behind = super::schema_shortfall(&as_held(&[DEDUPE_KEY, DEAD_TABLE], &[]));
        assert!(
            behind[0].contains(DEDUPE_KEY),
            "the dedupe key leads the answer whatever else is missing: {behind:?}"
        );
        assert_eq!(
            behind.len(),
            2,
            "a missing table is one line and not one per column and index under it: {behind:?}"
        );
        assert!(
            behind[1].contains(DEAD_TABLE),
            "the table a server has not got is named as a table: {behind:?}"
        );
    }

    /// `rule:core-classes/queue-storage-is-a-table`: every driver has a schema, where two of them
    /// had no dialect at all.
    ///
    /// The lists this replaces are keyed on the dialect, so [`migration`] answers `None` for SQL
    /// Server and SQLite and `nvs queue migrate` refuses those two backends before it opens
    /// anything. A schema *value* is keyed on nothing: the dialect is `nvs_db::ddl`'s to choose, so
    /// the question this asks is the one the retirement makes answerable — not "which drivers have
    /// a list" but "does the one value emit both tables in every dialect", which is what makes the
    /// roster of supported backends stop being a roster.
    #[test]
    fn every_driver_has_a_queue_schema_and_none_answers_none() {
        let schema = super::schema();
        for driver in nvs_db::Driver::ALL.iter().copied() {
            let statements = nvs_db::ddl::create_schema(&schema, nvs_db::Dialect::of(driver));
            assert!(
                !statements.is_empty(),
                "{} emits no statement for a schema that has two tables",
                driver.display_name()
            );
            for table in [JOBS_TABLE, DEAD_TABLE] {
                assert!(
                    statements.iter().any(|statement| statement.contains(table)),
                    "{} builds no `{table}`",
                    driver.display_name()
                );
            }
        }
    }

    /// `rule:core-classes/queue-storage-is-a-table`: the dedupe constraint the queue asks for has
    /// **one** spelling, and every dialect emits that one key over that one column.
    ///
    /// This is the retirement's own open question asserted rather than argued. The two lists reach
    /// the dedupe guarantee by two constructs the vocabulary refuses — a partial index and a stored
    /// generated column — so the assertion that matters is not that the constraint exists but that
    /// what carries it is a plain column and a plain unique key, asked for once and emitted by
    /// exactly one statement per dialect. A queue that grew its own spelling again fails here.
    ///
    /// **SQL Server's statement is a filtered `CREATE UNIQUE INDEX` and the other three write a
    /// clause inside the `CREATE TABLE`**, which is `nvs_db::ddl` reading
    /// `rule:core-classes/a-unique-key-reads-nulls-as-distinct` for every schema on that backend
    /// and not this one asking for anything. It is the difference between a queue that works around
    /// a dialect and a dialect brought into line: a `UNIQUE` constraint there would read this
    /// column's nulls as equal and cap the whole queue at one released job, so the predicate is
    /// what makes `dedupe_pending` mean the same thing on all five.
    #[test]
    fn the_queues_dedupe_constraint_is_one_column_in_every_dialect() {
        let schema = super::schema();
        for driver in nvs_db::Driver::ALL.iter().copied() {
            let dialect = nvs_db::Dialect::of(driver);
            let statements = nvs_db::ddl::create_schema(&schema, dialect);
            let jobs = statements
                .iter()
                .find(|statement| statement.contains(JOBS_TABLE))
                .expect("the jobs table is created in every dialect");
            for construct in ["dedupe_key", "dedupe_pending"] {
                assert!(
                    jobs.contains(construct),
                    "{}'s `{JOBS_TABLE}` does not declare `{construct}`",
                    driver.display_name()
                );
            }

            let key: Vec<&String> = statements
                .iter()
                .filter(|statement| statement.contains("nvs_jobs_dedupe"))
                .collect();
            assert_eq!(
                key.len(),
                1,
                "{} emits `nvs_jobs_dedupe` other than once",
                driver.display_name()
            );
            assert_eq!(
                key[0].starts_with("CREATE UNIQUE INDEX"),
                dialect == nvs_db::Dialect::SqlServer,
                "{} spells the dedupe key as `{}`",
                driver.display_name(),
                key[0]
            );
            assert!(
                !key[0].contains("where state") && !key[0].contains("GENERATED ALWAYS AS ("),
                "{} reached the dedupe guarantee by a construct the vocabulary does not hold",
                driver.display_name()
            );
        }
    }

    /// `rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`: `tag` is nullable on both
    /// tables, indexed with the queue it belongs to, and has no `_pending` twin.
    ///
    /// The absence is the half worth asserting. A column *named* `tag` is what a session writing
    /// this from the rule's first sentence would land; what the rule actually decides is that
    /// nothing releases it, so a `tag_pending` maintained by the claim — the shape `dedupe_key`
    /// already has beside it, and therefore the shape a later session is most likely to copy —
    /// would cap a group at one pending job while every other assertion here still passed.
    #[test]
    fn the_schema_declares_tag_nullable_on_both_tables_and_indexes_it_with_its_queue() {
        let schema = super::schema();
        for table in schema.tables() {
            let tag = table
                .columns()
                .iter()
                .find(|column| column.name().as_str() == "tag")
                .unwrap_or_else(|| panic!("`{}` declares no `tag`", table.name()));
            assert!(
                tag.is_nullable(),
                "`{}`'s `tag` is not nullable, so no live queue can converge onto it",
                table.name()
            );
            assert_eq!(
                tag.ty(),
                &nvs_db::schema::ScalarType::Text {
                    max: Some(super::KEY_WIDTH)
                },
                "`{}`'s `tag` is not the width every indexed text column of this schema is",
                table.name()
            );
            assert!(
                table
                    .columns()
                    .iter()
                    .all(|column| column.name().as_str() != "tag_pending"),
                "`{}` releases a tag, and a tag is not a lock",
                table.name()
            );
        }
        let jobs = schema
            .tables()
            .iter()
            .find(|table| table.name().as_str() == JOBS_TABLE)
            .expect("the jobs table is one of the two");
        let tagged = jobs
            .indexes()
            .iter()
            .find(|key| key.name().as_str() == "nvs_jobs_tag")
            .expect("`tag` is indexed for `purge` to select on");
        let columns: Vec<&str> = tagged
            .columns()
            .iter()
            .map(nvs_db::schema::Ident::as_str)
            .collect();
        assert_eq!(
            columns,
            ["queue", "tag"],
            "a tag is scoped to its queue, so the queue leads the key"
        );
        assert!(
            jobs.unique_keys()
                .iter()
                .all(|key| key.columns().iter().all(|column| column.as_str() != "tag")),
            "a unique key over `tag` admits one job per group, which is `key`'s job and not this one"
        );
    }

    /// The converge this column had to be declared for: a database on the pre-`tag` schema takes
    /// one **`Safe`** add per table, and the index is the one step that is not.
    ///
    /// Asked of the live value with `tag` filtered back out of it, rather than of a hand-written
    /// pair, because what is being proved is that *this* schema is reachable from a deployment
    /// already running — a transcription of the columns here would prove it of a schema nobody has.
    /// The index is asserted rather than hidden: it is built over every row already there and
    /// `rule:core-classes/schema-plan` grades a build no v1 emitter runs concurrently as `Locking`,
    /// so `nvs queue migrate` takes the columns unasked and the index with `--including-risky`.
    #[test]
    fn the_pre_tag_queue_schema_converges_by_one_safe_column_add_per_table() {
        use nvs_db::schema::{Ident, Table};

        fn without_tag(table: &Table) -> Table {
            let columns = table
                .columns()
                .iter()
                .filter(|column| column.name().as_str() != "tag")
                .cloned()
                .collect();
            let mut built = Table::new(table.name().as_str(), columns)
                .expect("a table minus one column is still a table");
            let key: Vec<&str> = table
                .primary_key_columns()
                .iter()
                .map(Ident::as_str)
                .collect();
            built = built
                .primary_key(&key)
                .expect("the primary key names no column this dropped");
            for unique in table.unique_keys() {
                let over: Vec<&str> = unique.columns().iter().map(Ident::as_str).collect();
                built = built
                    .unique(unique.name().as_str(), &over)
                    .expect("the unique keys name no column this dropped");
            }
            for index in table.indexes() {
                if index.name().as_str() == "nvs_jobs_tag" {
                    continue;
                }
                let over: Vec<&str> = index.columns().iter().map(Ident::as_str).collect();
                built = built
                    .index(index.name().as_str(), &over)
                    .expect("the other indexes name no column this dropped");
            }
            built
        }

        let want = super::schema();
        let have = nvs_db::Schema::new(want.tables().iter().map(without_tag).collect())
            .expect("the same two tables, named apart");
        for driver in nvs_db::Driver::ALL.iter().copied() {
            let dialect = nvs_db::Dialect::of(driver);
            let plan = nvs_db::diff(&want, &have, dialect);
            let added: Vec<&nvs_db::Step> = plan
                .steps()
                .iter()
                .filter(|step| matches!(step.change(), nvs_db::Change::AddColumn { .. }))
                .collect();
            assert_eq!(
                added.len(),
                2,
                "{} plans {:?} where the difference is one column on each table",
                driver.display_name(),
                plan.steps()
                    .iter()
                    .map(|step| step.change().to_string())
                    .collect::<Vec<_>>()
            );
            for step in added {
                assert_eq!(
                    step.grade(),
                    nvs_db::Grade::Safe,
                    "{} grades `{}` above the catalog write a nullable column with no default is",
                    driver.display_name(),
                    step.change()
                );
            }
            let refused = plan
                .first_refused()
                .expect("the index is built over every row already there");
            assert_eq!(
                refused.change().to_string(),
                format!("add index nvs_jobs_tag on {JOBS_TABLE}"),
                "{} refuses a step that is not the index build",
                driver.display_name()
            );
        }
    }

    /// `rule:core-classes/queue-storage-is-a-table`: the queue's schema is one value, and no
    /// dialect holds a list of its own for a column to be added to.
    ///
    /// **Asked as sameness rather than as absence.** A second home for what the queue's columns are
    /// is not a constant a test could look for; it is a dialect answering the question differently.
    /// So the assertion is that every dialect declares the same columns in the value's own order —
    /// four emissions of one value cannot disagree, and two hand-written lists eventually always
    /// do. It is also what makes SQL Server and SQLite first-class here rather than the backends
    /// whose list nobody wrote.
    #[test]
    fn the_queues_schema_is_one_value_and_no_dialect_list() {
        let schema = super::schema();
        for (table, name) in schema.tables().iter().zip([JOBS_TABLE, DEAD_TABLE]) {
            let columns: Vec<String> = table
                .columns()
                .iter()
                .map(|column| column.name().to_string())
                .collect();
            for driver in nvs_db::Driver::ALL.iter().copied() {
                let ddl = table_ddl(driver, name);
                // Walked from where the last column was found, so this is the value's *order* and
                // not its set: a dialect that declared the same columns in another order would be
                // a second answer to the same question, which is the thing being refused.
                let mut at = 0;
                for column in &columns {
                    let found = ddl[at..]
                        .find(&format!("{} ", declared(column, driver)))
                        .unwrap_or_else(|| {
                        panic!(
                            "{}'s `{name}` does not declare `{column}` where the one schema value \
                             puts it",
                            driver.display_name()
                        )
                    });
                    at += found + column.len();
                }
            }
        }
    }

    /// [`migration`]'s label is total, and it is only total because every statement the emitter
    /// writes names one of the queue's two tables.
    ///
    /// The label is what `nvs queue migrate` prints and what an operator reads a refusal against, so
    /// a statement filed under the wrong table names the wrong half of the schema. Asked of every
    /// driver, because how many statements a table takes is the dialect's own business: MySQL
    /// declares an index inside the `CREATE TABLE` and the other three write one of their own.
    #[test]
    fn every_statement_of_the_schema_names_one_of_the_two_tables() {
        for driver in nvs_db::Driver::ALL.iter().copied() {
            let steps = migration(driver);
            assert!(
                !steps.is_empty(),
                "{} emits no statement for a schema that has two tables",
                driver.display_name()
            );
            for step in &steps {
                let dead = step.sql.contains(DEAD_TABLE);
                assert!(
                    dead || step.sql.contains(JOBS_TABLE),
                    "{}: `{}` names neither of the queue's two tables",
                    driver.display_name(),
                    step.sql
                );
                assert_eq!(
                    step.label,
                    if dead { "dead_letter" } else { "jobs" },
                    "{}: a statement is labelled for the table it builds",
                    driver.display_name()
                );
            }
            assert_eq!(
                steps.first().map(|step| step.label),
                Some("jobs"),
                "{}: the jobs table is built first, which is the schema value's own order",
                driver.display_name()
            );
        }
    }

    /// `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`: the row carries what
    /// the enqueuing request held, so a claim reads it back rather than inferring it.
    ///
    /// **One case over three places, because they are one fact and a case each would let two of
    /// them drift.** The schema declares the pair, every dialect's enqueue writes it at the end of
    /// its own column list and binds a value for it, and the two readers render what a context
    /// carries. The end of the list is where a value a claim will answer with has to sit — a
    /// worker reads a claim's columns by ordinal, which
    /// `all_three_dialects_answer_a_claim_with_the_same_columns` is the other half of.
    #[test]
    fn push_records_its_grants_and_limits_on_the_row() {
        use nvs_config::capability::Cap;

        let schema = super::schema();
        let jobs = schema
            .tables()
            .iter()
            .find(|table| table.name().as_str() == JOBS_TABLE)
            .expect("the schema declares the table a push writes");
        for name in ["grants", "limits"] {
            let column = jobs
                .columns()
                .iter()
                .find(|column| column.name().as_str() == name)
                .unwrap_or_else(|| panic!("the jobs table declares `{name}`"));
            assert!(
                column.is_nullable(),
                "`{name}` is null for a context that narrowed that half of nothing, which is a job \
                 held to the deployment's own ceiling"
            );
        }

        for (dialect, sql) in [
            ("postgres", INSERT_POSTGRES),
            ("mysql", INSERT_MYSQL.then),
            ("sqlite", INSERT_SQLITE.then),
            ("sqlserver", INSERT_SQLSERVER.then),
        ] {
            let columns = sql
                .split_once(&format!("insert into {JOBS_TABLE} ("))
                .and_then(|(_, rest)| rest.split_once(')'))
                .expect("the enqueue names its columns as one parenthesised list")
                .0;
            assert!(
                columns.contains("tag, grants, limits"),
                "{dialect}: the narrowing is written right after `tag`, the last of the job's own \
                 values — `{columns}`"
            );
        }
        // Each dialect binds a value for both, in the count the caller's array holds: a `?` is a
        // position, and a numbered slot is read as often as its text names it.
        for (dialect, sql) in [("mysql", INSERT_MYSQL.then), ("sqlite", INSERT_SQLITE.then)] {
            assert_eq!(
                sql.matches('?').count(),
                15,
                "{dialect}: the enqueue binds one value per column it names"
            );
        }
        // The pair is followed by `non_transactional` and the token, the two values bound after it.
        assert!(
            INSERT_POSTGRES.contains("$11::text, $12::text, $13::smallint")
                && INSERT_POSTGRES.contains("$14::text")
                && !INSERT_POSTGRES.contains("$15"),
            "PostgreSQL binds the pair just before its last two numbered values"
        );
        assert!(
            INSERT_SQLSERVER
                .then
                .contains("@p12, @p13, cast(@p14 as smallint), @p15)")
                && !INSERT_SQLSERVER.then.contains("@p16"),
            "T-SQL binds the pair just before its last two numbered values"
        );

        assert_eq!(
            super::grants_recorded(None),
            None,
            "a context no spawn narrowed records no list, and is a job held to the deployment's own"
        );
        assert_eq!(
            super::grants_recorded(Some(&[Cap::FsRead, Cap::QueuePurge])).as_deref(),
            Some(r#"["fs.read","queue.purge"]"#),
            "the names are the spelling `nvs.toml` grants them under, which is what a narrowing \
             carries either side of the row"
        );
        assert_eq!(
            super::grants_recorded(Some(&[])).as_deref(),
            Some("[]"),
            "an empty list is a job that may ask for nothing, which is not no narrowing at all"
        );

        assert_eq!(
            super::limits_recorded(None),
            None,
            "a context holding no configuration is under no ceiling for a row to record"
        );
        let capped = nvs_config::Request::new(crate::tests::granting(
            "[limits]\nmemory = \"64m\"\ncpu_time = \"2s\"\n",
        ));
        assert_eq!(
            super::limits_recorded(Some(&capped)).as_deref(),
            Some(r#"{"cpu_time":"2s","memory":"64m"}"#),
            "each key in force crosses as the text it was written as, which is the spelling \
             `nvs_config::Request::set` narrows a child with"
        );
        let untracked =
            nvs_config::Request::new(crate::tests::granting("[limits]\nmax_tasks = 4\n"));
        assert_eq!(
            super::limits_recorded(Some(&untracked)).as_deref(),
            Some(r#"{"memory":"128M"}"#),
            "`push` has no option for `max_tasks`, so the row leaves it to the worker's own \
             configuration; the memory default is in force, so it is recorded"
        );
    }

    /// `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`'s other half: what the
    /// row recorded is what the isolate running the job is narrowed by.
    ///
    /// **A round trip through the recorders rather than over hand-written text**, because what the
    /// rule asks is that the pair the enqueue *wrote* is the pair the run applies — a case over a
    /// literal would keep passing on the day one side changed spelling and the other did not.
    /// [`super::narrowing`] has one caller, `crates/nvs-cli/src/worker.rs`'s `run`, which hands
    /// what comes back to `nvs_host::Isolate::narrowed_by` unchanged.
    ///
    /// **The refusals below are the security half**, and each is a column that is not the shape the
    /// recorders write. Reading one as *no narrowing* would run the job at the deployment's own
    /// ceiling, which is the widening the columns exist to prevent, so the answer is `None` and the
    /// caller reports a failed attempt.
    #[test]
    fn a_job_runs_under_the_grants_and_limits_recorded_at_enqueue() {
        use nvs_config::capability::Cap;
        use nvs_runtime::host::Narrowing;

        assert_eq!(
            super::narrowing(None, None),
            Some(Narrowing::default()),
            "a context that narrowed neither half is a job at the deployment's own ceiling, which \
             is the narrowing that narrows nothing"
        );

        let capped = nvs_config::Request::new(crate::tests::granting(
            "[limits]\nmemory = \"64m\"\ncpu_time = \"2s\"\n",
        ));
        let recorded_grants = super::grants_recorded(Some(&[Cap::FsRead, Cap::QueuePurge]));
        let recorded_limits = super::limits_recorded(Some(&capped));
        assert_eq!(
            super::narrowing(recorded_grants.as_deref(), recorded_limits.as_deref()),
            Some(Narrowing {
                limits: vec![
                    ("memory".to_owned(), "64m".to_owned()),
                    ("cpu_time".to_owned(), "2s".to_owned()),
                ],
                grants: Some(vec!["fs.read".to_owned(), "queue.purge".to_owned()]),
            }),
            "the row's two columns are the spawn site's two options, read back in the spelling \
             `nvs_config::Request::set` applies"
        );

        assert_eq!(
            super::narrowing(super::grants_recorded(Some(&[])).as_deref(), None),
            Some(Narrowing {
                limits: Vec::new(),
                grants: Some(Vec::new()),
            }),
            "an empty list is a job that may ask for nothing, and it crosses the row as that \
             rather than as no narrowing at all"
        );

        for (what, grants, limits) in [
            (
                "a `grants` column that is not an array",
                Some(r#"{"fs.read":true}"#),
                None,
            ),
            ("a capability name that is not a string", Some("[1]"), None),
            ("text that is not JSON at all", Some("fs.read"), None),
            (
                "a `limits` column that is not an object",
                None,
                Some(r#"["memory"]"#),
            ),
            (
                "a written value that is not text",
                None,
                Some(r#"{"memory":64}"#),
            ),
            (
                "a key `push` cannot write",
                None,
                Some(r#"{"max_tasks":"4"}"#),
            ),
        ] {
            assert_eq!(
                super::narrowing(grants, limits),
                None,
                "{what} is refused rather than read as no narrowing, which would run the job at \
                 the deployment's own ceiling"
            );
        }
    }

    /// One `push` of `script` with every option left unwritten, as the call site fills them.
    fn pushed(ctx: &mut nvs_runtime::Ctx, script: &str) -> Result<Value, i32> {
        let mut args = [Value::null(); 13];
        args[super::SCRIPT_ARG] = Value::text(script);
        args[super::QUEUE_ARG] = Value::text("default");
        let answered = nvs_runtime::call(super::nvs_core_queue_push::HELPER, ctx, &args);
        #[expect(
            unsafe_code,
            reason = "the case owns the two references it made for the arguments, and the call \
                      borrows rather than takes them"
        )]
        // SAFETY: the case owns the one reference to each of the two strings it built, and
        // each handle adopts that reference and frees it here.
        unsafe {
            drop(nvs_runtime::OwnedValue::from_raw(args[super::SCRIPT_ARG]));
            drop(nvs_runtime::OwnedValue::from_raw(args[super::QUEUE_ARG]));
        }
        answered
    }

    /// `rule:programs/relative-paths-resolve-from-their-file`: the row a `push` writes holds the
    /// script exactly as the call passed it, and the compiler has made a literal absolute, so a
    /// worker started in any folder runs the same file.
    ///
    /// Over a real SQLite database, shared in memory with a connection this case keeps open so
    /// the row can be read back after the push's own connection is gone.
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_pushed_job_stores_an_absolute_script_path() {
        // The push rings the process's bell, which another case counts.
        let _alone = crate::queue::bell::tests::process_bell_alone();
        const URI: &str = "file:queue-stores-an-absolute-script?mode=memory&cache=shared";
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(URI)),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("the block resolves");
        let held = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        for step in migration(nvs_db::Driver::Sqlite) {
            let mut ran = held
                .query(&step.sql, Vec::new())
                .expect("the migration runs");
            while ran.next_row().is_some() {}
        }

        let dir = nvs_repo::scratch("jobs");
        let script = dir.join("report.nvs");
        let script = script.to_str().expect("a scratch path is UTF-8");
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(crate::tests::granting(&format!(
            "[capabilities]\nscript.spawn = true\n\n\
             [db.jobs]\ndriver = \"sqlite\"\npath = \"{URI}\"\n\n[queue]\nconnection = \"jobs\"\n"
        )));
        let id = pushed(&mut ctx, script);
        assert!(id.is_ok(), "the push lands a row: {:?}", ctx.take_pending());
        // The id is the case's to release, as a program's local would be.
        #[expect(unsafe_code, reason = "the case owns the id the push returned")]
        // SAFETY: the case owns the one reference to the id, and the handle adopts it and frees
        // it here.
        unsafe {
            drop(nvs_runtime::OwnedValue::from_raw(
                id.expect("checked above"),
            ));
        }
        drop(ctx);

        let mut stored = held
            .query("select script from nvs_jobs", Vec::new())
            .expect("the row can be read back");
        let row = stored.next_row().expect("the push wrote one row");
        assert_eq!(
            row.first(),
            Some(&nvs_db::SqliteValue::Text(script.to_owned())),
            "the row stores the absolute path the call passed"
        );
    }

    /// `rule:core-classes/a-sqlite-transaction-holds-one-pool-thread`: a push with a key on SQLite
    /// is one blocking job, its `BEGIN IMMEDIATE`, its read, its insert and its `COMMIT` together.
    /// Before, it was one job per statement. A second push of the same key is one job too, and
    /// returns the first push's id.
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_queue_push_on_sqlite_is_one_pool_job() {
        const URI: &str = "file:queue-push-is-one-job?mode=memory&cache=shared";
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(URI)),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("the block resolves");
        let held = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        for step in migration(nvs_db::Driver::Sqlite) {
            let mut ran = held
                .query(&step.sql, Vec::new())
                .expect("the migration runs");
            while ran.next_row().is_some() {}
        }
        let ctx = nvs_runtime::Ctx::buffered();
        let pushed = |token: &str| {
            let text = |text: &str| nvs_db::SqliteValue::Text(text.to_owned());
            let values = vec![
                text("default"),
                text("/jobs/report.nvs"),
                nvs_db::SqliteValue::Null,
                nvs_db::SqliteValue::Int(i64::from(super::PENDING)),
                nvs_db::SqliteValue::Int(3),
                nvs_db::SqliteValue::Int(1000),
                nvs_db::SqliteValue::Int(0),
                text("nightly"),
                text("nightly"),
                nvs_db::SqliteValue::Int(0),
                nvs_db::SqliteValue::Null,
                nvs_db::SqliteValue::Null,
                nvs_db::SqliteValue::Null,
                nvs_db::SqliteValue::Null,
                text(token),
            ];
            let mut spans = super::Spans::of(&ctx, "jobs");
            let before = nvs_host::counts::Counts::now();
            let landed = super::push_in_sqlite(&held, Some("nightly"), values, "jobs", &mut spans)
                .map_err(|fault| format!("{fault:?}"))
                .expect("the push lands");
            (
                landed,
                nvs_host::counts::Counts::now().since(before).blocking_jobs,
            )
        };

        let ((first, _), jobs) = pushed("first");
        assert_eq!(jobs, 1, "the whole transaction is one job");
        let ((again, token), jobs) = pushed("second");
        assert_eq!(jobs, 1, "a deduped push is one job too");
        assert_eq!(again, first, "the key returns the pending job's id");
        assert_eq!(token.as_deref(), Some("first"));
    }

    /// A `push` of `script` under `key` on `ctx`, and the id's number and token, the id released.
    fn kept_push(ctx: &mut nvs_runtime::Ctx, script: &str, key: Option<&str>) -> (u64, String) {
        let mut args = [Value::null(); 13];
        args[super::SCRIPT_ARG] = Value::text(script);
        args[super::QUEUE_ARG] = Value::text("default");
        if let Some(key) = key {
            args[super::KEY_ARG] = Value::text(key);
        }
        let answered = nvs_runtime::call(super::nvs_core_queue_push::HELPER, ctx, &args);
        let id = answered.unwrap_or_else(|_| panic!("the push is kept: {:?}", ctx.take_pending()));
        let receiver = crate::instance::receiver(id, &super::ID, "test").expect("an id");
        let number = crate::instance::slot(receiver, 0)
            .as_uint()
            .expect("the id's number");
        let token = crate::instance::slot(receiver, 2)
            .as_text()
            .expect("the id's token")
            .to_owned();
        #[expect(
            unsafe_code,
            reason = "the case owns the strings it made for the arguments and the id the push \
                      returned"
        )]
        // SAFETY: the case owns the one reference to each string and to the id, and each handle
        // adopts one of them and frees it here.
        unsafe {
            for slot in [super::SCRIPT_ARG, super::QUEUE_ARG, super::KEY_ARG] {
                drop(nvs_runtime::OwnedValue::from_raw(args[slot]));
            }
            drop(nvs_runtime::OwnedValue::from_raw(id));
        }
        (number, token)
    }

    /// A context under `nvs test` whose `[queue]` names the shared in-memory SQLite database `uri`,
    /// migrated, and the connection that keeps it open.
    fn under_test(uri: &str) -> (nvs_runtime::Ctx, nvs_db::SqliteConn) {
        let block = nvs_config::tree::Database {
            driver: Some(String::from("sqlite")),
            path: Some(String::from(uri)),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::SqliteTarget::resolve(&block).expect("the block resolves");
        let held = nvs_db::sqlite::open(&target).expect("an in-memory database opens");
        for step in migration(nvs_db::Driver::Sqlite) {
            let mut ran = held
                .query(&step.sql, Vec::new())
                .expect("the migration runs");
            while ran.next_row().is_some() {}
        }
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(crate::tests::granting(&format!(
            "[capabilities]\nscript.spawn = true\n\n\
             [db.jobs]\ndriver = \"sqlite\"\npath = \"{uri}\"\n\n[queue]\nconnection = \"jobs\"\n"
        )));
        ctx.set_test_records(nvs_runtime::test_records::TestRecords::new());
        (ctx, held)
    }

    /// Each member copies the texts of its job for the statement: the payload, the script, the
    /// queue, the tag. All of the copies are asked of the memory limit before the first one.
    // covers: Core\Queue::push
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn the_copies_of_a_job_stop_at_the_memory_limit() {
        // The push rings the process's bell, which another case counts.
        let _alone = crate::queue::bell::tests::process_bell_alone();
        const URI: &str = "file:queue-copies-stop-at-the-limit?mode=memory&cache=shared";
        const LENGTH: usize = 4 << 20;
        let (_, held) = under_test(URI);
        let config = crate::tests::granting(&format!(
            "[capabilities]\nscript.spawn = true\nqueue.purge = true\n\n\
             [db.jobs]\ndriver = \"sqlite\"\npath = \"{URI}\"\n\n[queue]\nconnection = \"jobs\"\n"
        ));

        let long = Value::text(&"q".repeat(LENGTH));
        let short = Value::text("default");
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let script = Value::text(&format!("{root}jobs/report.nvs"));
        let long_script = Value::text(&format!("{root}{}", "s".repeat(LENGTH)));
        #[expect(unsafe_code, reason = "this case holds the text until its end")]
        // SAFETY: `long` is released after `receipt`, and the receipt takes this reference.
        let queue_of_receipt = unsafe { nvs_runtime::OwnedValue::retained(long) };
        let receipt = crate::instance::build(
            &super::ID,
            [
                Value::uint(1),
                queue_of_receipt.into_raw(),
                Value::text("t"),
            ],
        );
        let push = |filled: &[(usize, Value)]| {
            let mut args = [Value::null(); 13];
            args[super::SCRIPT_ARG] = script;
            args[super::QUEUE_ARG] = short;
            for (at, value) in filled {
                args[*at] = *value;
            }
            args.to_vec()
        };
        let pushes = super::nvs_core_queue_push::HELPER;
        let purges = super::nvs_core_queue_purge::HELPER;
        let limit = Value::uint(10);
        let calls = [
            ("a payload", pushes, push(&[(super::ARGS_ARG, long)])),
            (
                "a script",
                pushes,
                push(&[(super::SCRIPT_ARG, long_script)]),
            ),
            ("a queue", pushes, push(&[(super::QUEUE_ARG, long)])),
            ("a key", pushes, push(&[(super::KEY_ARG, long)])),
            ("a tag", pushes, push(&[(super::TAG_ARG, long)])),
            (
                "jobs",
                super::nvs_core_queue_jobs::HELPER,
                vec![long, Value::int(0), Value::int(10)],
            ),
            (
                "purge of a queue",
                purges,
                vec![long, Value::null(), Value::null(), Value::null(), limit],
            ),
            (
                "purge of a tag",
                purges,
                vec![short, Value::null(), long, Value::null(), limit],
            ),
            ("stats", super::nvs_core_queue_stats::HELPER, vec![long]),
            (
                "status",
                super::nvs_core_queue_status::HELPER,
                vec![receipt],
            ),
            (
                "cancel",
                super::nvs_core_queue_cancel::HELPER,
                vec![receipt],
            ),
            (
                "delete",
                super::nvs_core_queue_delete::HELPER,
                vec![receipt],
            ),
            ("retry", super::nvs_core_queue_retry::HELPER, vec![receipt]),
        ];
        let mut past = Vec::new();
        for (name, helper, args) in &calls {
            // With room for its copies the member runs to its end, so the measure below is not
            // of a call that stops early for another reason.
            let mut ctx = nvs_runtime::Ctx::buffered();
            ctx.set_config(std::sync::Arc::clone(&config));
            if let Ok(answer) = nvs_runtime::call(*helper, &mut ctx, args) {
                #[expect(unsafe_code, reason = "the call gave this case the one reference")]
                // SAFETY: the call gave this case the one reference to its result.
                drop(unsafe { nvs_runtime::OwnedValue::from_raw(answer) });
            } else {
                // No job has the receipt, which `status` alone says with an error. The long
                // script is past the bound of a path.
                let why = ctx.take_pending().unwrap_or_default();
                let start: String = why.chars().take(80).collect();
                let expected = match *name {
                    "a script" => "cannot use a path with",
                    _ => "status: no job 1",
                };
                assert!(start.contains(expected), "{name} stopped: {start}");
            }
            drop(ctx);
            let most = crate::tests::limit::most_past_the_limit_under(&config, *helper, args);
            past.push((*name, most));
            // The rows of this call are not carried into the next one.
            drop(held.query("delete from nvs_jobs", Vec::new()));
        }
        for value in [receipt, long, short, script, long_script] {
            #[expect(unsafe_code, reason = "this case made each value and still owns it")]
            // SAFETY: no call holds an argument past its return, and nothing reads these again.
            drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
        }
        assert!(
            past.iter().all(|(_, past)| *past < 512 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// Many entries of `grants` may share one long text, and each is copied.
    #[test]
    fn the_names_of_grants_stop_at_the_memory_limit() {
        let long = nvs_runtime::OwnedValue::text(&"a".repeat(512 << 10));
        let mut names = nvs_runtime::NvsArray::new();
        for _ in 0..64 {
            names.append(long.clone().into_raw());
        }
        let names = nvs_runtime::OwnedValue::from(names);
        let mut args = [Value::null(); 13];
        args[super::GRANTS_ARG] = names.get();
        let past = crate::tests::limit::most_past_the_limit_in(|ctx| {
            super::grants_of(ctx, &args).expect_err("no capability has that name");
        });
        assert!(past < 512 << 10, "{past} bytes past the limit");
    }

    /// A list may repeat a name that the request has, and the row stores each name once.
    #[test]
    fn a_long_list_of_granted_names_stops_at_the_memory_limit() {
        let config = crate::tests::granting("[capabilities.fs]\nread = [\"/srv\"]\n");
        let name = nvs_runtime::OwnedValue::text("fs.read");
        let mut names = nvs_runtime::NvsArray::new();
        let count = if cfg!(miri) { 100 } else { 100_000 };
        for _ in 0..count {
            names.append(name.clone().into_raw());
        }
        let names = nvs_runtime::OwnedValue::from(names);
        let mut args = [Value::null(); 13];
        args[super::GRANTS_ARG] = names.get();
        let past = crate::tests::limit::most_past_each_limit(Some(&config), |ctx| {
            drop(super::grants_of(ctx, &args));
        });
        assert!(past < 512 << 10, "{past} bytes past the limit");

        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_config(config);
        assert_eq!(
            super::grants_of(&ctx, &args).ok(),
            Some(Some(r#"["fs.read"]"#.to_owned()))
        );
    }

    /// Zeros before a size are part of its number, so a visitor's text may be long and still name
    /// a size.
    #[test]
    fn a_long_limit_of_a_job_stops_at_the_memory_limit() {
        let config = crate::tests::granting("[limits.hard]\nmemory = \"1g\"\n");
        let long = nvs_runtime::OwnedValue::text(&format!("{}1m", "0".repeat(4 << 20)));
        let mut args = [Value::null(); 13];
        args[super::LIMITS_ARG] = long.get();
        let past = crate::tests::limit::most_past_each_limit(Some(&config), |ctx| {
            drop(super::limits_of(ctx, &args));
        });
        assert!(past < 512 << 10, "{past} bytes past the limit");
    }

    /// A row's text is copied while the driver still has the row, and a job that failed many
    /// times has a long one.
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn the_errors_of_listed_jobs_stop_at_the_memory_limit() {
        use std::io::Write as _;
        use std::sync::atomic::{AtomicBool, Ordering};

        const ROWS: usize = 3;
        let errors = "e".repeat(3 << 20);
        let reply = crate::tests::postgres::text_rows("errors", &[errors.as_str(); ROWS]);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let address = listener.local_addr().expect("a bound listener has one");
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let ended = std::sync::Arc::clone(&done);
        let server = std::thread::spawn(move || {
            loop {
                let mut stream = crate::tests::postgres::started(&listener);
                while crate::tests::postgres::statement_arrived(&mut stream) {
                    // A client that met its limit closes before it has read every row.
                    if stream.write_all(&reply).is_err() {
                        break;
                    }
                }
                if ended.load(Ordering::Acquire) {
                    return;
                }
            }
        });

        let block = nvs_config::tree::Database {
            driver: Some(String::from("postgres")),
            host: Some(String::from("127.0.0.1")),
            user: Some(String::from("app")),
            database: Some(String::from("shop")),
            password: Some(String::from("secret")),
            ..nvs_config::tree::Database::default()
        };
        let target = nvs_db::PgTarget::resolve(&block).expect("a `postgres` block resolves");
        let connected =
            || nvs_db::PgConn::connect(address, &target, None).expect("the startup completes");
        let listed = |connection: &mut nvs_db::PgConn| {
            super::jobs_counted(
                super::Queued::Postgres(connection),
                ("mail", i64::from(PENDING), false, 10),
                "main",
                super::JOBS_OF,
                &mut super::Spans::unwatched(),
            )
            .map(|counted| counted.rows.len())
        };
        let past = crate::tests::limit::most_past_the_limit_in(|_| drop(listed(&mut connected())));

        // With room for its copies the call reads every row, so the measure above is not of a
        // call that stops early for another reason.
        let mut last = connected();
        // The server has accepted this connection, so it reads the flag only after this one.
        done.store(true, Ordering::Release);
        assert_eq!(
            listed(&mut last).ok(),
            Some(ROWS),
            "the rows of a call with no limit"
        );
        drop(last);
        server.join().expect("the scripted server ended");
        assert!(past < 512 << 10, "{past} bytes past the limit");
    }

    /// The number of rows in the jobs table.
    fn rows(held: &nvs_db::SqliteConn) -> usize {
        let mut stored = held
            .query("select id from nvs_jobs", Vec::new())
            .expect("the table can be read");
        let mut count = 0;
        while stored.next_row().is_some() {
            count += 1;
        }
        count
    }

    /// `rule:testing/a-test-reads-its-logs-and-mail`: under `nvs test` a push writes no row and
    /// keeps the job in the test's list, in the order pushed, with the id it returned.
    // covers: Core\Queue::push
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_push_under_nvs_test_is_kept_for_the_test() {
        let (mut ctx, held) =
            under_test("file:queue-push-kept-for-the-test?mode=memory&cache=shared");
        let dir = nvs_repo::scratch("kept-jobs");
        let report = dir.join("report.nvs");
        let report = report.to_str().expect("a scratch path is UTF-8");
        let receipt = dir.join("receipt.nvs");
        let receipt = receipt.to_str().expect("a scratch path is UTF-8");

        let (first, first_token) = kept_push(&mut ctx, report, None);
        let (second, second_token) = kept_push(&mut ctx, receipt, None);
        assert_eq!(
            (first, second),
            (1, 2),
            "each job gets the next id of the list"
        );
        assert_ne!(first_token, second_token, "each job has its own token");
        assert_eq!(rows(&held), 0, "no row is written under `nvs test`");

        let records = ctx
            .test_records()
            .cloned()
            .expect("the context is a test's");
        let jobs = records.jobs();
        let scripts: Vec<&str> = jobs.iter().map(|job| job.script.as_str()).collect();
        assert_eq!(
            scripts,
            [report, receipt],
            "the jobs are kept in the order pushed"
        );
        assert_eq!(
            jobs[0].token, first_token,
            "the kept job has the id the push returned"
        );
        assert_eq!(jobs[0].queue, "default");
    }

    /// `rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them` under `nvs test`: a second push
    /// of a key returns the first job's id and token, and the list has the job once.
    // covers: Core\Queue::push
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_keyed_push_under_nvs_test_dedupes_within_the_test() {
        let (mut ctx, held) =
            under_test("file:queue-push-dedupes-in-the-test?mode=memory&cache=shared");
        let dir = nvs_repo::scratch("kept-keyed-jobs");
        let report = dir.join("report.nvs");
        let report = report.to_str().expect("a scratch path is UTF-8");

        let first = kept_push(&mut ctx, report, Some("nightly"));
        let again = kept_push(&mut ctx, report, Some("nightly"));
        let other = kept_push(&mut ctx, report, Some("weekly"));
        assert_eq!(
            again, first,
            "a second push of the key returns the first job"
        );
        assert_eq!(other.0, 2, "another key is another job");
        assert_eq!(rows(&held), 0, "no row is written under `nvs test`");
        let records = ctx
            .test_records()
            .cloned()
            .expect("the context is a test's");
        assert_eq!(records.jobs().len(), 2, "the deduped push keeps nothing");
    }

    /// A payload as deep as the encoder writes is read back, so a worker and
    /// `Core\Test\PushedJob::arguments` read every job `push` stored.
    // covers: Core\Queue::push, Core\Test\PushedJob::arguments
    #[cfg_attr(miri, ignore = "a thousand nested levels is minutes under Miri")]
    #[test]
    fn a_payload_as_deep_as_the_encoder_writes_is_read_back() {
        let depth = usize::try_from(crate::json::DEPTH_CEILING).expect("the ceiling fits a usize");
        let text = format!("{}1{}", "[".repeat(depth - 1), "]".repeat(depth - 1));
        let value = super::payload(&text).expect("a payload the encoder could write is read back");
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        unsafe {
            drop(nvs_runtime::OwnedValue::from_raw(value));
        }
    }

    /// `rule:programs/relative-paths-resolve-from-their-file`: a relative script built while the
    /// program ran throws a `RuntimeError` at the push, before the configuration is read.
    ///
    /// The context has no configuration at all, so a push that read it first would throw a
    /// sentence about the missing `[queue]` block instead.
    #[test]
    fn a_relative_script_built_at_run_time_throws_at_the_push() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        assert!(pushed(&mut ctx, "jobs/report.nvs").is_err());
        let message = ctx
            .take_pending()
            .expect("a refusal is a throw, and it carries a sentence")
            .into_owned();
        assert!(
            message.contains(r"`Core\Queue::push` needs an absolute path")
                && message.contains("jobs/report.nvs"),
            "the doors' own message, naming the member and the path: {message}"
        );
    }

    /// `rule:concurrency/a-jobs-budget-and-grants-are-recorded-at-enqueue`'s call-site half: what a
    /// `push` may write for a job is what the request enqueuing it already holds.
    ///
    /// **Over the two deciders rather than through a call**, because a `push` that got this far
    /// needs a request with a configuration and a grant filter behind it, and what is being decided
    /// is a property of neither the database nor the row.
    /// `tests/conformance/core/queue-push-refuses-a-grant-the-request-does-not-hold.nvst` is the
    /// end-to-end half and carries the ordering claim with it: it pushes at a port nothing is
    /// listening on, so a refusal that reached the connection first would say something else.
    ///
    /// The options ride along because the refusal is what they were waiting on. A declared `grants`
    /// the enqueue recorded unchecked would be
    /// `rule:concurrency/an-upgrades-options-are-spawn-scripts`'s accepted-and-dropped narrowing
    /// with the sign flipped — the job keeping authority the request had given up — and their
    /// order is load-bearing twice over, since [`super::LIMITS_ARG`] reads a ceiling by position
    /// and [`super::narrowing`] sets one back by name.
    #[test]
    fn push_refuses_a_grant_the_enqueuing_request_does_not_hold() {
        use nvs_config::Cap;

        let push = super::CLASS
            .methods
            .iter()
            .find(|method| method.name == "push")
            .expect("`Core\\Queue` declares `push`");
        let bags: Vec<&[crate::registry::CoreOption]> = push
            .params
            .iter()
            .filter_map(|param| match param {
                crate::registry::CoreTy::Options(options) => Some(*options),
                _ => None,
            })
            .collect();
        assert_eq!(
            bags.len(),
            1,
            "`push` carries the one trailing bag `rule:concurrency/queue-members` gives it, \
             which is where both halves of the narrowing land"
        );
        let declared: Vec<&str> = bags[0].iter().map(|option| option.name).collect();
        let narrowing: Vec<&str> = std::iter::once("grants")
            .chain(super::LIMIT_OPTIONS.iter().map(|(option, _)| *option))
            .collect();
        assert_eq!(
            declared[declared.len() - narrowing.len()..],
            narrowing[..],
            "the narrowing is the end of the bag, in the order its slots are read by"
        );
        assert_eq!(
            super::LIMIT_OPTIONS
                .iter()
                .map(|(_, key)| *key)
                .collect::<Vec<&str>>(),
            super::RECORDED_LIMITS,
            "a written ceiling and a recorded one are the same four directives, in one order"
        );

        // Held is the whole of the question, and what comes back is the list as written: every
        // name in it has been shown to be one this request could have asked for itself.
        let held = |cap: Cap| matches!(cap, Cap::FsRead | Cap::QueuePurge);
        assert_eq!(
            super::grant_written("fs.read", &held),
            Ok(Cap::FsRead),
            "a name the request holds is a narrowing of what it holds, which is what the row takes"
        );
        assert_eq!(
            super::grant_written("net.connect", &held),
            Err(super::GrantRefused::NotHeld("net.connect")),
            "a capability the request cannot ask for itself is not a narrowing of anything, so the \
             row never records it"
        );
        assert_eq!(
            super::grant_written("fs.reed", &held),
            Err(super::GrantRefused::Unknown("fs.reed")),
            "a name no capability has is the narrowing the program asked for and did not get"
        );

        let capped = nvs_config::Request::new(crate::tests::granting(
            "[limits]\nmemory = \"64m\"\n\n[limits.hard]\nmemory = \"128m\"\n",
        ));
        assert_eq!(
            super::limits_narrowed(&capped, &[("memory", "memory", "16m")]),
            Ok(Some(r#"{"memory":"16m"}"#.to_owned())),
            "a written ceiling is what the row records, in the words the worker sets it back with"
        );
        assert_eq!(
            super::limits_narrowed(&capped, &[("memory", "memory", "1g")]),
            Err(("memory", "1g")),
            "`[limits.hard]` is the bound, and a ceiling this request may not set is not one it \
             may hand a job"
        );
        assert_eq!(
            super::limits_narrowed(&capped, &[("cpuTime", "cpu_time", "2s")]),
            Ok(Some(r#"{"cpu_time":"2s","memory":"64m"}"#.to_owned())),
            "a ceiling the call site did not write is the one the request is under, which is what \
             makes a written one a narrowing of this context rather than a replacement of it"
        );
    }

    /// The `Core\Db::open` half of the same blocker, read against this one.
    ///
    /// Both members wanted a `{…}` an option could carry, and `rule:core-api/shape-parameter`
    /// answers them once: a shape is only ever a whole parameter. `open` took that answer — its
    /// settings object *is* the parameter — and `push` cannot, because
    /// `rule:concurrency/queue-members` puts its knobs in the one trailing bag. So the two
    /// agree by there being no third spelling, which is asserted over every registered row rather
    /// than over these two: an option carrying a shape anywhere would mean one half had settled it
    /// differently, and `Core\Queue` would be the class that read it that way.
    #[test]
    fn the_core_db_open_half_of_the_same_blocker_and_this_one_agree_on_the_spelling() {
        let db = crate::registry::CLASSES
            .iter()
            .find(|class| class.name == crate::db::NAME)
            .expect("`Core\\Db` is registered");
        let open = db
            .methods
            .iter()
            .find(|method| method.name == "open")
            .expect("`Core\\Db` declares `open`");
        assert!(
            open.params
                .iter()
                .any(|param| matches!(param, crate::registry::CoreTy::Shape(_))),
            "`Core\\Db::open`'s settings object is the whole parameter that lifted its half of the \
             blocker, and this test reads the other half against it"
        );
        for class in crate::registry::CLASSES {
            for method in class.methods.iter().chain(class.instance) {
                for param in method.params {
                    let crate::registry::CoreTy::Options(options) = param else {
                        continue;
                    };
                    for option in *options {
                        assert!(
                            !matches!(option.ty, crate::registry::CoreTy::Shape(_)),
                            "{}::{}'s `{}` carries a shape, so the two halves of one blocker \
                             settled it differently",
                            class.name,
                            method.name,
                            option.name
                        );
                    }
                }
            }
        }
    }

    /// One token's hex text, as [`super::token_text`] writes a fresh one.
    fn some_token() -> String {
        super::token_text(&[
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ])
    }

    /// `rule:concurrency/queue-members`'s string form, read back: every slot `toString` writes
    /// is the slot `parse` gives, for an ordinary queue, a queue name outside ASCII, the longest
    /// row number and a queue name of the most bytes the column admits.
    // covers: Core\Queue\Id::toString
    // covers: Core\Queue\Id::parse
    #[test]
    fn id_to_string_parses_back_to_the_same_id() {
        let token = some_token();
        let widest = "é".repeat(super::QUEUE_NAME_BYTES / 2);
        for (id, queue) in [
            (1, "default"),
            (42, "mail/ünïcode"),
            (u64::MAX, ""),
            (7, widest.as_str()),
        ] {
            let text = super::id_text(id, queue, &token);
            assert_eq!(
                super::read_id(&text),
                Ok((id, queue.to_owned(), token.clone())),
                "{text}"
            );
        }
    }

    /// `format` writes the text `toString` writes, and [`super::parse_id_value`], which a route
    /// or a command value typed `Core\Queue\Id` is bound through, reads it back to the same Id.
    // covers: Core\Queue\Id::format
    #[test]
    fn id_format_writes_the_text_parse_reads() {
        let written = super::id_text(42, "mail/ünïcode", &some_token());
        let subject = nvs_runtime::Value::text(&written);
        let id = super::parse_id_value(subject).expect("that is a job id");
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        let formatted = nvs_runtime::call(super::nvs_core_queue_id_format::HELPER, &mut ctx, &[id])
            .expect("a built Id formats");
        assert_eq!(formatted.as_text(), Some(written.as_str()));
        assert!(super::parse_id_value(nvs_runtime::Value::null()).is_err());
        #[expect(
            unsafe_code,
            reason = "this test owns each reference it built, and every helper borrowed \
                      rather than consumed its arguments"
        )]
        unsafe {
            drop(nvs_runtime::OwnedValue::from_raw(subject));
            drop(nvs_runtime::OwnedValue::from_raw(id));
            drop(nvs_runtime::OwnedValue::from_raw(formatted));
        }
    }

    /// `lastError` reads the newest entry of the `errors` document and nothing before it: its
    /// class, its message capped at [`super::MESSAGE_CAP`], its start, and its wait, which is
    /// `null` when absent or below zero. A document it cannot read gives no error.
    // covers: Core\Queue\AttemptError::errorClass, Core\Queue\AttemptError::message, Core\Queue\AttemptError::startedAt, Core\Queue\AttemptError::retryAfter
    #[test]
    fn the_last_error_is_the_newest_entry_capped_and_checked() {
        let long = "é".repeat(super::MESSAGE_CAP + 50);
        let errors = format!(
            r#"[{{"at":1,"class":"RuntimeError","message":"old","retryAfter":5}},
                {{"at":1767225000000,"class":"Core\\Mail\\SendError","message":"{long}","retryAfter":300000}}]"#
        );
        let error = super::last_attempt_error(&errors).expect("the newest entry reads");
        let mut ctx = nvs_runtime::Ctx::new(nvs_runtime::OutputSink::Sink);
        let read = |helper, ctx: &mut nvs_runtime::Ctx| {
            nvs_runtime::call(helper, ctx, &[error]).expect("a built AttemptError reads")
        };
        let class = read(
            super::nvs_core_queue_attempt_error_error_class::HELPER,
            &mut ctx,
        );
        let message = read(
            super::nvs_core_queue_attempt_error_message::HELPER,
            &mut ctx,
        );
        let started = read(
            super::nvs_core_queue_attempt_error_started_at::HELPER,
            &mut ctx,
        );
        let wait = read(
            super::nvs_core_queue_attempt_error_retry_after::HELPER,
            &mut ctx,
        );
        assert_eq!(class.as_text(), Some("Core\\Mail\\SendError"));
        assert_eq!(
            message.as_text().map(|text| text.chars().count()),
            Some(super::MESSAGE_CAP)
        );
        assert_eq!(
            crate::time::nanos_of(&[wait], 0, "retryAfter").ok(),
            Some(300_000 * 1_000_000)
        );
        assert_ne!(started.bits(), nvs_runtime::Value::null().bits());

        let negative = super::last_attempt_error(
            r#"[{"at":1,"class":"RuntimeError","message":"m","retryAfter":-300000}]"#,
        )
        .expect("an entry with a negative wait still reads");
        let no_wait = nvs_runtime::call(
            super::nvs_core_queue_attempt_error_retry_after::HELPER,
            &mut ctx,
            &[negative],
        )
        .expect("a built AttemptError reads");
        assert_eq!(no_wait.bits(), nvs_runtime::Value::null().bits());

        // An entry that somebody else wrote may have a large field that no status reads.
        let wide = format!(
            r#"[{{"at":1,"class":"X","message":"a\nb","retryAfter":"soon","more":[{}1]}}]"#,
            "1,".repeat(if cfg!(miri) { 500 } else { 500_000 })
        );
        let past = crate::tests::limit::most_past_the_limit_in(|_| {
            if let Some(error) = super::last_attempt_error(&wide) {
                #[expect(unsafe_code, reason = "the reader gave this test the one reference")]
                drop(unsafe { nvs_runtime::OwnedValue::from_raw(error) });
            }
        });
        assert!(past < 64 << 10, "{past} bytes past the limit");
        let loose =
            super::last_attempt_error(&wide).expect("an entry with more fields still reads");

        for unreadable in ["", "[]", "{}", "[1]", "[{\"class\":\"X\"}]", "[{}] x"] {
            assert!(
                super::last_attempt_error(unreadable).is_none(),
                "{unreadable}"
            );
        }
        #[expect(
            unsafe_code,
            reason = "this test owns each reference it built, and every helper borrowed \
                      rather than consumed its arguments"
        )]
        unsafe {
            for value in [
                error, class, message, started, wait, negative, no_wait, loose,
            ] {
                drop(nvs_runtime::OwnedValue::from_raw(value));
            }
        }
    }

    /// Decision 4's character set, over the widest Id and one whose base64url uses both `-` and
    /// `_`, and the bound [`super::ID_TEXT_MAX`] held to the `queue` column it is computed from.
    // covers: Core\Queue\Id::toString
    #[test]
    fn id_string_uses_only_url_safe_characters() {
        let longest = super::id_text(
            u64::MAX,
            &"\u{10FFFF}".repeat(super::QUEUE_NAME_BYTES / 4),
            &super::token_text(&[0xff; super::TOKEN_BYTES]),
        );
        assert_eq!(
            longest.len(),
            super::ID_TEXT_MAX,
            "the bound is the longest Id"
        );
        for text in [
            longest.as_str(),
            &super::id_text(9, "\u{fbff}\u{3fe}", &some_token()),
        ] {
            assert!(
                text.bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)),
                "{text}"
            );
        }
        let queue = super::schema()
            .tables()
            .iter()
            .flat_map(|table| table.columns())
            .find(|column| column.name().as_str() == "queue")
            .map(|column| column.ty().clone())
            .expect("the jobs table has a `queue` column");
        assert_eq!(
            queue,
            nvs_db::schema::ScalarType::Text {
                max: Some(super::KEY_WIDTH)
            },
            "`ID_TEXT_MAX` is computed from `KEY_WIDTH` characters of the `queue` column"
        );
    }

    /// The length is the first check, so a string one byte past the longest Id throws before a
    /// character is looked at, and the reason says so.
    // covers: Core\Queue\Id::parse
    #[test]
    fn id_parse_throws_on_a_string_longer_than_the_longest_id() {
        let over = "1".repeat(super::ID_TEXT_MAX + 1);
        assert_eq!(super::read_id(&over), Err("it is longer than any job id"));
        // Every character here is one no Id has, so the length is what throws.
        let unreadable = "!".repeat(super::ID_TEXT_MAX + 1);
        assert_eq!(
            super::read_id(&unreadable),
            Err("it is longer than any job id")
        );
    }

    /// A real Id is a bearer value, so the message for each kind of bad string quotes none of it.
    // covers: Core\Queue\Id::parse
    #[test]
    fn id_parse_message_quotes_none_of_the_string() {
        let good = super::id_text(12, "mail", &some_token());
        let (_, token_part) = good.split_once('.').expect("the string has dots");
        for bad in [
            format!("{good}#"),
            format!("{good}.extra"),
            format!("012.{token_part}"),
            good.replace('.', "!"),
            "x".repeat(super::ID_TEXT_MAX + 1),
        ] {
            let Err(Fault::Thrown(_, message)) = super::parse_id(&bad) else {
                panic!("`{bad}` is not an Id, so `parse` throws");
            };
            assert!(!message.contains(&bad), "{message}");
            assert!(!message.contains(token_part), "{message}");
            assert!(!message.contains("mail"), "{message}");
        }
    }

    /// `rule:expressions/try-parse`: `tryParse` is `parse` with the throw caught, so the two agree
    /// on every string, and each changed part of a real Id is one `parse` throws on.
    // covers: Core\Queue\Id::tryParse
    #[test]
    fn id_try_parse_returns_null_where_parse_throws() {
        let good = super::id_text(5, "default", &some_token());
        let parts: Vec<&str> = good.split('.').collect();
        let cases = [
            good.clone(),
            String::new(),
            format!("{}.{}", parts[0], parts[1]),
            format!("-5.{}.{}", parts[1], parts[2]),
            format!("5.{}A.{}", parts[1], parts[2]),
            format!("5.{}.{}=", parts[1], parts[2]),
            format!("18446744073709551616.{}.{}", parts[1], parts[2]),
            format!("5.{}.{}", parts[1], "_w"),
        ];
        for case in &cases {
            let parsed = super::parse_id(case);
            let tried = super::read_id(case).ok();
            assert_eq!(parsed.is_ok(), tried.is_some(), "{case}");
            if let Ok(slots) = parsed {
                assert_eq!(Some(slots), tried, "{case}");
            }
        }
        assert!(super::parse_id(&cases[0]).is_ok(), "a real Id parses");
        assert!(
            cases[1..].iter().all(|case| super::parse_id(case).is_err()),
            "every changed string throws"
        );
    }

    /// `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`'s wait after an error
    /// with a retry hint, and the entry that records it.
    mod retry_hint {
        use super::super::{Retry, attempt_errors, retry_after_hint, retry_at};

        const MINUTE: i64 = 60_000;
        const HOUR: i64 = 60 * MINUTE;

        /// The wait `retry_after_hint` gives, for every id in a spread of them, as `(least, most)`.
        fn waits(attempts: i64, backoff: i64, hint: u64) -> (i64, i64) {
            let all: Vec<i64> = (1..200)
                .map(|id| retry_after_hint(0, attempts, backoff, hint, id))
                .collect();
            (
                *all.iter().min().expect("a wait"),
                *all.iter().max().expect("a wait"),
            )
        }

        #[test]
        fn a_try_later_waits_at_least_its_retry_after() {
            let (least, most) = waits(1, 250, 5 * 60_000);
            assert!(least >= 5 * MINUTE, "{least}");
            assert!(most <= 5 * MINUTE + 5 * MINUTE / 4, "{most}");
            assert!(least < most, "the jitter spreads the jobs");
        }

        #[test]
        fn a_try_later_wait_doubles_up_to_one_hour() {
            let five = 5 * 60_000;
            assert!(waits(2, 250, five).0 >= 10 * MINUTE);
            assert!(waits(3, 250, five).0 >= 20 * MINUTE);
            assert!(waits(4, 250, five).0 >= 40 * MINUTE);
            let (least, most) = waits(5, 250, five);
            assert!(least >= HOUR, "{least}");
            assert!(most <= HOUR + HOUR / 4, "{most}");
            let (least, most) = waits(30, 250, five);
            assert!(least >= HOUR && most <= HOUR + HOUR / 4, "{least}..{most}");
        }

        #[test]
        fn a_retry_after_over_one_hour_is_the_wait_itself() {
            let three_hours = 3 * HOUR;
            let hint = u64::try_from(three_hours).expect("positive");
            for attempts in [1, 2, 6] {
                let (least, most) = waits(attempts, 250, hint);
                assert!(least >= three_hours, "{least}");
                assert!(most <= three_hours + three_hours / 4, "{most}");
            }
        }

        #[test]
        fn a_longer_backoff_wins_over_retry_after() {
            let (least, _) = waits(1, 20 * MINUTE, 5 * 60_000);
            assert!(least >= 20 * MINUTE, "{least}");
        }

        #[test]
        fn an_error_without_a_hint_keeps_the_ladder() {
            // The ladder is unchanged: half the rung at least, the five-minute cap at most.
            for id in 1..200 {
                let due = retry_at(0, 1, 1_000, id);
                assert!((500..=1_000).contains(&due), "{due}");
                let capped = retry_at(0, 30, 1_000, id);
                assert!((150_000..=300_000).contains(&capped), "{capped}");
            }
            let entry = attempt_errors(None, 1, "RuntimeError", "busy", None);
            assert!(
                !entry.contains("retryAfter") && !entry.contains("giveUp"),
                "{entry}"
            );
        }

        #[test]
        fn the_errors_entry_records_the_retry_after() {
            let after = attempt_errors(
                None,
                1,
                "Core\\Queue\\TryLater",
                "busy",
                Some(Retry::After(600_000)),
            );
            let parsed: serde_json::Value = serde_json::from_str(&after).expect("JSON");
            assert_eq!(parsed[0]["retryAfter"], 600_000);
            let gave_up = attempt_errors(
                Some(&after),
                2,
                "Core\\Queue\\GiveUp",
                "gone",
                Some(Retry::GiveUp),
            );
            let parsed: serde_json::Value = serde_json::from_str(&gave_up).expect("JSON");
            assert_eq!(parsed[1]["giveUp"], true);
            assert_eq!(parsed.as_array().map(Vec::len), Some(2));
        }

        #[test]
        fn the_runtime_reads_the_try_later_ordinal() {
            let try_later = crate::mail::SEND_ERROR_KIND
                .cases
                .iter()
                .find(|(name, _)| *name == "TryLater")
                .map(|(_, ordinal)| *ordinal);
            assert_eq!(try_later, Some(nvs_runtime::throwable::SEND_KIND_TRY_LATER));
        }

        #[test]
        fn the_runtime_reads_the_conflict_ordinals() {
            for (kind, copy) in [
                (
                    nvs_db::DbErrorKind::Deadlock,
                    nvs_runtime::throwable::DB_KIND_DEADLOCK,
                ),
                (
                    nvs_db::DbErrorKind::SerializationFailure,
                    nvs_runtime::throwable::DB_KIND_SERIALIZATION_FAILURE,
                ),
            ] {
                assert_eq!(crate::db::error_kind_value(kind).as_int(), Some(copy));
            }
        }
    }
}
