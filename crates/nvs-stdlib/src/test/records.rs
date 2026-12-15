//! `Core\Test::logs`, `Core\Test::sentMail` and `Core\Test::pushedJobs`, with
//! `Core\Test\LogRecord`, `Core\Test\SentMail` and `Core\Test\PushedJob`: a test reads the log
//! records written, the mail sent and the jobs pushed by the test, its requests and its runs
//! (`rule:testing/a-test-reads-its-logs-and-mail`).
//!
//! The records are kept in `nvs_runtime::test_records`, as owned text, because a
//! request's values may not cross into the test's isolate. This module builds the
//! test's own instances from that text each time the test reads them.
//!
//! `Core\Test::answerMail` is here too: it adds a server reply to the same store, and the
//! next send throws the `Core\Mail\SendError` that reply gives.
//!
//! **What it spends:** per call, one instance for each record or message kept, freed
//! with the list it returns. An answer is one line of text, freed with the test or the
//! send that takes it.

use nvs_runtime::test_records::MailAnswer;
use nvs_runtime::{Fault, NvsArray, ThrownClass, Value};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    TextOrigin,
};

/// `Core\Test\LogRecord`'s fully-qualified name.
pub(crate) const LOG_RECORD_NAME: &str = r"Core\Test\LogRecord";

/// `Core\Test\SentMail`'s fully-qualified name.
pub(crate) const SENT_MAIL_NAME: &str = r"Core\Test\SentMail";

/// [`LOG_RECORD`]'s slots: the level's name, the message, and the fields as the
/// JSON text a `[log]` line writes for them, or empty for none.
const LEVEL_SLOT: usize = 0;
/// See [`LEVEL_SLOT`].
const MESSAGE_SLOT: usize = 1;
/// See [`LEVEL_SLOT`].
const FIELDS_SLOT: usize = 2;

/// One reader: a member with no parameter.
const fn reader(
    name: &'static str,
    return_ty: CoreTy,
    symbol: &'static str,
    doc: &'static MethodDoc,
) -> CoreMethod {
    CoreMethod {
        name,
        names: &[],
        params: &[],
        defaults: &[],
        return_ty,
        text: TextOrigin::Clean(
            "A test's own program wrote this text, and the test reads it back.",
        )
        .on(&return_ty),
        symbol,
        doc: Some(doc),
    }
}

/// One log record a test caused. A `Core`-owned instance beside `Core\Test`
/// for the reason `Core\Test\Response` is one.
// rank: 476
pub(crate) const LOG_RECORD: CoreClass = CoreClass {
    properties: &[],
    name: LOG_RECORD_NAME,
    doc: Some(&LOG_RECORD_CARD),
    methods: &[],
    instance: &[
        reader(
            "level",
            CoreTy::Str,
            "nvs_core_test_log_record_level",
            &LEVEL_DOC,
        ),
        reader(
            "message",
            CoreTy::Str,
            "nvs_core_test_log_record_message",
            &MESSAGE_DOC,
        ),
        reader(
            "fields",
            CoreTy::Array(&CoreTy::Mixed),
            "nvs_core_test_log_record_fields",
            &FIELDS_DOC,
        ),
    ],
    slots: &["level", "message", "fields"],
    constants: &[],
};

/// [`SENT_MAIL`]'s slots, in the order of its readers.
const SENT_MAIL_SLOTS: &[&str] = &[
    "endpoint",
    "to",
    "subject",
    "text",
    "cc",
    "bcc",
    "replyTo",
    "html",
    "messageId",
    "fromName",
    "attachments",
    "inReplyTo",
    "references",
    "unsubscribe",
    "autoSubmitted",
    "bounceTag",
];

/// One message `Core\Mail::send` was given in a test. Its readers are the
/// parameters of `Core\Mail::send`, read back.
// rank: 477
pub(crate) const SENT_MAIL: CoreClass = CoreClass {
    properties: &[],
    name: SENT_MAIL_NAME,
    doc: Some(&SENT_MAIL_CARD),
    methods: &[],
    instance: &[
        reader(
            "endpoint",
            CoreTy::Str,
            "nvs_core_test_sent_mail_endpoint",
            &ENDPOINT_DOC,
        ),
        reader(
            "to",
            CoreTy::Array(&CoreTy::Str),
            "nvs_core_test_sent_mail_to",
            &TO_DOC,
        ),
        reader(
            "subject",
            CoreTy::Str,
            "nvs_core_test_sent_mail_subject",
            &SUBJECT_DOC,
        ),
        reader(
            "text",
            CoreTy::Str,
            "nvs_core_test_sent_mail_text",
            &TEXT_DOC,
        ),
        reader(
            "cc",
            CoreTy::Array(&CoreTy::Str),
            "nvs_core_test_sent_mail_cc",
            &CC_DOC,
        ),
        reader(
            "bcc",
            CoreTy::Array(&CoreTy::Str),
            "nvs_core_test_sent_mail_bcc",
            &BCC_DOC,
        ),
        reader(
            "replyTo",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_test_sent_mail_reply_to",
            &REPLY_TO_DOC,
        ),
        reader(
            "html",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_test_sent_mail_html",
            &HTML_DOC,
        ),
        reader(
            "messageId",
            CoreTy::Str,
            "nvs_core_test_sent_mail_message_id",
            &MESSAGE_ID_DOC,
        ),
        reader(
            "fromName",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_test_sent_mail_from_name",
            &FROM_NAME_DOC,
        ),
        reader(
            "attachments",
            CoreTy::Array(&CoreTy::Instance(crate::mail::ATTACHMENT_NAME)),
            "nvs_core_test_sent_mail_attachments",
            &ATTACHMENTS_DOC,
        ),
        reader(
            "inReplyTo",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_test_sent_mail_in_reply_to",
            &IN_REPLY_TO_DOC,
        ),
        reader(
            "references",
            CoreTy::Array(&CoreTy::Str),
            "nvs_core_test_sent_mail_references",
            &REFERENCES_DOC,
        ),
        reader(
            "unsubscribe",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_test_sent_mail_unsubscribe",
            &UNSUBSCRIBE_DOC,
        ),
        reader(
            "isAutoSubmitted",
            CoreTy::Bool,
            "nvs_core_test_sent_mail_auto_submitted",
            &AUTO_SUBMITTED_DOC,
        ),
        reader(
            "bounceTag",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_test_sent_mail_bounce_tag",
            &BOUNCE_TAG_DOC,
        ),
    ],
    slots: SENT_MAIL_SLOTS,
    constants: &[],
};

/// `Core\Test\PushedJob`'s fully-qualified name.
pub(crate) const PUSHED_JOB_NAME: &str = r"Core\Test\PushedJob";

/// [`PUSHED_JOB`]'s slots, in the order of its readers.
const PUSHED_JOB_SLOTS: &[&str] = &["id", "queue", "script", "arguments", "key", "tag", "runAt"];

/// One job `Core\Queue::push` was given in a test. Its readers are the parameters of the push,
/// read back, and the id it returned.
// rank: 478
pub(crate) const PUSHED_JOB: CoreClass = CoreClass {
    properties: &[],
    name: PUSHED_JOB_NAME,
    doc: Some(&PUSHED_JOB_CARD),
    methods: &[],
    instance: &[
        reader(
            "id",
            CoreTy::Instance(crate::queue::ID_NAME),
            "nvs_core_test_pushed_job_id",
            &JOB_ID_DOC,
        ),
        reader(
            "queue",
            CoreTy::Str,
            "nvs_core_test_pushed_job_queue",
            &JOB_QUEUE_DOC,
        ),
        reader(
            "script",
            CoreTy::Str,
            "nvs_core_test_pushed_job_script",
            &JOB_SCRIPT_DOC,
        ),
        reader(
            "arguments",
            CoreTy::Mixed,
            "nvs_core_test_pushed_job_arguments",
            &JOB_ARGUMENTS_DOC,
        ),
        reader(
            "key",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_test_pushed_job_key",
            &JOB_KEY_DOC,
        ),
        reader(
            "tag",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_test_pushed_job_tag",
            &JOB_TAG_DOC,
        ),
        reader(
            "runAt",
            CoreTy::Instance(crate::time::INSTANT_NAME),
            "nvs_core_test_pushed_job_run_at",
            &JOB_RUN_AT_DOC,
        ),
    ],
    slots: PUSHED_JOB_SLOTS,
    constants: &[],
};

/// `Core\Test::pushedJobs`' reference card — `rule:core-api/reference-card`.
pub(crate) const PUSHED_JOBS_DOC: MethodDoc = MethodDoc {
    short: "Returns every job `Core\\Queue::push` stored since this test started. This includes \
            the jobs of every request and run the test made. Under `nvs test`, `Core\\Queue::push` \
            writes nothing to the database, and no worker runs the job.",
    params: &[],
    ret: "One `Core\\Test\\PushedJob` for each job, in the order pushed. A push with a `key` that \
          an earlier job of the test has returns that job, and the list has it once. The list is \
          empty when nothing was pushed.",
    errors: &[],
};

/// `Core\Test\PushedJob`'s class card — `rule:core-api/reference-card`.
const PUSHED_JOB_CARD: ClassDoc = ClassDoc {
    short: "One job that a test, or a request or run it made, gave to `Core\\Queue::push`. Each \
            method returns one parameter of that call, or the id it returned. \
            `Core\\Test::pushedJobs` returns them. You cannot create one yourself.",
};

/// `Core\Test\PushedJob::id`'s reference card.
const JOB_ID_DOC: MethodDoc = MethodDoc {
    short: "Returns the id of the job.",
    params: &[],
    ret: "The `Core\\Queue\\Id` that `Core\\Queue::push` returned for this job.",
    errors: &[],
};

/// `Core\Test\PushedJob::queue`'s reference card.
const JOB_QUEUE_DOC: MethodDoc = MethodDoc {
    short: "Returns the name of the queue the job was pushed to.",
    params: &[],
    ret: "The `queue` option, or `default` when none was given.",
    errors: &[],
};

/// `Core\Test\PushedJob::script`'s reference card.
const JOB_SCRIPT_DOC: MethodDoc = MethodDoc {
    short: "Returns the path of the script the job runs.",
    params: &[],
    ret: "The absolute path of the `$script` given to `Core\\Queue::push`.",
    errors: &[],
};

/// `Core\Test\PushedJob::arguments`' reference card.
const JOB_ARGUMENTS_DOC: MethodDoc = MethodDoc {
    short: "Returns the arguments of the job, as the job's script reads them.",
    params: &[],
    ret: "The `arguments` option after a JSON round trip, or `null` when none was given.",
    errors: &[],
};

/// `Core\Test\PushedJob::key`'s reference card.
const JOB_KEY_DOC: MethodDoc = MethodDoc {
    short: "Returns the key of the job.",
    params: &[],
    ret: "The `key` option, or `null` when none was given.",
    errors: &[],
};

/// `Core\Test\PushedJob::tag`'s reference card.
const JOB_TAG_DOC: MethodDoc = MethodDoc {
    short: "Returns the tag of the job.",
    params: &[],
    ret: "The `tag` option, or `null` when none was given.",
    errors: &[],
};

/// `Core\Test\PushedJob::runAt`'s reference card.
const JOB_RUN_AT_DOC: MethodDoc = MethodDoc {
    short: "Returns the time when the job is due to run.",
    params: &[],
    ret: "The `runAt` option, or the time of the push when none was given. Under \
          `#[Test(at: …)]`, that time is on the test clock.",
    errors: &[],
};

/// `Core\Test::logs`'s reference card — `rule:core-api/reference-card`.
pub(crate) const LOGS_DOC: MethodDoc = MethodDoc {
    short: "Returns every log record written since this test started. This includes the records \
            of every request and run the test made. Each record in the list is also written to \
            the `[log] target`, the same as outside a test.",
    params: &[],
    ret: "One `Core\\Test\\LogRecord` for each call to `Core\\Log::write`, in the order written. A \
          `Core\\Task::runAfterResponse` function that prints output also writes one record, \
          with all of its output. A \
          record below `[log] level` is not written anywhere, so it is not in the list either. \
          The list is empty \
          when nothing was written.",
    errors: &[],
};

/// `Core\Test::sentMail`'s reference card — `rule:core-api/reference-card`.
pub(crate) const SENT_MAIL_DOC: MethodDoc = MethodDoc {
    short: "Returns every message `Core\\Mail::send` was given since this test started. This \
            includes the messages of every request and run the test made. Under `nvs test`, \
            `Core\\Mail::send` sends nothing and opens no connection.",
    params: &[],
    ret: "One `Core\\Test\\SentMail` for each message, in the order sent. The list is empty when \
          nothing was sent.",
    errors: &[],
};

/// `Core\Test::answerMail`'s one option: the connection closed before the reply.
pub(crate) const ANSWER_MAIL: &[CoreOption] = &[CoreOption {
    name: "lost",
    ty: CoreTy::Bool,
    default: Const::Bool(false),
}];

/// `Core\Test::answerMail`'s reference card — `rule:core-api/reference-card`.
pub(crate) const ANSWER_MAIL_DOC: MethodDoc = MethodDoc {
    short: "Makes the next `Core\\Mail::send` in this test fail with a reply from the mail \
            server. The send throws the `Core\\Mail\\SendError` that a real server's reply \
            gives. The mail is not in `Core\\Test::sentMail`.",
    params: &[
        ParamDoc {
            name: "reply",
            desc: "The line the server replies after the whole message was sent, such as \
                   `451 4.7.1 Try again later`. It starts with a code from `400` to `599`. A \
                   `4xx` code gives the kind `TryLater`, and a `5xx` code gives `Rejected`. \
                   With `lost: true`, the reply must be the empty string `''`.",
            shape: &[],
        },
        ParamDoc {
            name: "lost",
            desc: "With `true`, the connection closes before the server replies. The send \
                   throws a `SendError` of kind `Unknown`, because the mail may have been \
                   delivered.",
            shape: &[],
        },
    ],
    ret: "Nothing. Each call adds one more reply. Each send uses the oldest reply that is left. \
          When no reply is left, sends are kept in `Core\\Test::sentMail` again.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "The call does not run under `nvs test`. Or `reply` is not one line that starts \
               with a code from `400` to `599`. Or the call gives `lost: true` and a `reply` \
               that is not empty.",
    }],
};

nvs_runtime::nvs_helper! {
    /// `Core\Test::answerMail(string $reply, {lost?: bool}): void` — adds one answer to the
    /// test's list in [`nvs_runtime::test_records::TestRecords`]. The send that takes it throws
    /// what `crate::mail`'s classifier builds from the reply, as if the server sent the reply
    /// after the final `.`.
    ///
    /// **Only under `nvs test`.** A context with no test records has no test to scope the answer
    /// to, so the call throws.
    fn nvs_core_test_answer_mail(ctx, args: [2]) {
        let member = "Core\\Test::answerMail";
        let reply = args[0].as_text().ok_or_else(|| {
            // Unreachable from source: the row's parameter is `CoreTy::Text`.
            Fault::fatal(format!("{member} expected a `string` reply, got tag {}", args[0].tag_byte()))
        })?;
        let lost = args[1].as_bool().ok_or_else(|| {
            Fault::fatal(format!("{member} expected a `bool` for `lost`, got tag {}", args[1].tag_byte()))
        })?;
        let logic = |text: String| Fault::thrown_as(ThrownClass::Logic, text);
        let Some(records) = ctx.test_records() else {
            return Err(logic(format!(
                "{member}(): this runs only under `nvs test`. Outside a test, a send goes to the \
                 mail server."
            )));
        };
        let answer = if lost {
            if !reply.is_empty() {
                return Err(logic(format!(
                    "{member}(): with `lost: true` the server sends no reply, so `$reply` is `''`. \
                     It is `{reply}`."
                )));
            }
            MailAnswer::Lost
        } else {
            if crate::mail::answer_code(reply).is_none() {
                return Err(logic(format!(
                    "{member}(): `{reply}` is not a reply that fails a send. A reply is one line \
                     that starts with a code from 400 to 599, such as `451 4.7.1 Try again later`."
                )));
            }
            MailAnswer::Reply(reply.to_owned())
        };
        records.answer_mail(answer);
        Ok(Value::null())
    }
}

/// `Core\Test\LogRecord`'s class card — `rule:core-api/reference-card`.
const LOG_RECORD_CARD: ClassDoc = ClassDoc {
    short: "One log record that a test, or a request or run it made, wrote with \
            `Core\\Log::write`. `Core\\Test::logs` returns them. You cannot create one yourself.",
};

/// `Core\Test\LogRecord::level`'s reference card.
const LEVEL_DOC: MethodDoc = MethodDoc {
    short: "Returns the level of the record, in lower case.",
    params: &[],
    ret: "`\"debug\"`, `\"info\"`, `\"warn\"`, `\"error\"` or `\"critical\"`. This is the \
          `level` a JSON log line has.",
    errors: &[],
};

/// `Core\Test\LogRecord::message`'s reference card.
const MESSAGE_DOC: MethodDoc = MethodDoc {
    short: "Returns the message of the record.",
    params: &[],
    ret: "The `$message` given to `Core\\Log::write`.",
    errors: &[],
};

/// `Core\Test\LogRecord::fields`'s reference card.
const FIELDS_DOC: MethodDoc = MethodDoc {
    short: "Returns the extra fields of the record, as the log wrote them.",
    params: &[],
    ret: "The `$fields` given to `Core\\Log::write`, in the order given. A string, a number, a \
          `bool` and `null` keep their value. JSON has no type for some values, such as `bytes`. \
          Such a value is the same as in a JSON log line. For `bytes`, that is an array with one \
          key, `$bytes`, and the bytes as hex digits. A very long or deeply nested value is cut \
          down the same way the log line cuts it. The array is empty when the record has no \
          fields.",
    errors: &[],
};

/// `Core\Test\SentMail`'s class card — `rule:core-api/reference-card`.
const SENT_MAIL_CARD: ClassDoc = ClassDoc {
    short: "One message that a test, or a request or run it made, gave to `Core\\Mail::send`. \
            Each method returns one parameter of that call. `Core\\Test::sentMail` returns them. \
            You cannot create one yourself.",
};

/// `Core\Test\SentMail::endpoint`'s reference card.
const ENDPOINT_DOC: MethodDoc = MethodDoc {
    short: "Returns the name of the `[mail.<name>]` block the message was sent through.",
    params: &[],
    ret: "The `$endpoint` given to `Core\\Mail::send`.",
    errors: &[],
};

/// `Core\Test\SentMail::to`'s reference card.
const TO_DOC: MethodDoc = MethodDoc {
    short: "Returns the addresses the message was sent to.",
    params: &[],
    ret: "The `$to` addresses, in the order given.",
    errors: &[],
};

/// `Core\Test\SentMail::subject`'s reference card.
const SUBJECT_DOC: MethodDoc = MethodDoc {
    short: "Returns the subject of the message.",
    params: &[],
    ret: "The `$subject` given to `Core\\Mail::send`.",
    errors: &[],
};

/// `Core\Test\SentMail::text`'s reference card.
const TEXT_DOC: MethodDoc = MethodDoc {
    short: "Returns the plain-text body of the message.",
    params: &[],
    ret: "The plain text that was sent: a `string` body, the `text` option, or the text made from \
          the HTML body.",
    errors: &[],
};

/// `Core\Test\SentMail::cc`'s reference card.
const CC_DOC: MethodDoc = MethodDoc {
    short: "Returns the `cc` addresses of the message.",
    params: &[],
    ret: "The `cc` addresses, in the order given. The list is empty when none were given.",
    errors: &[],
};

/// `Core\Test\SentMail::bcc`'s reference card.
const BCC_DOC: MethodDoc = MethodDoc {
    short: "Returns the `bcc` addresses of the message.",
    params: &[],
    ret: "The `bcc` addresses, in the order given. The list is empty when none were given.",
    errors: &[],
};

/// `Core\Test\SentMail::replyTo`'s reference card.
const REPLY_TO_DOC: MethodDoc = MethodDoc {
    short: "Returns the `replyTo` address of the message.",
    params: &[],
    ret: "The `replyTo` address, or `null` when none was given.",
    errors: &[],
};

/// `Core\Test\SentMail::html`'s reference card.
const HTML_DOC: MethodDoc = MethodDoc {
    short: "Returns the HTML body of the message, as it is sent. The CSS of its `<style>` \
            elements is already copied into the elements.",
    params: &[],
    ret: "The HTML that is sent, or `null` when the body was a `string`.",
    errors: &[],
};

/// `Core\Test\SentMail::messageId`'s reference card.
const MESSAGE_ID_DOC: MethodDoc = MethodDoc {
    short: "Returns the `Message-ID` of the message, without angle brackets.",
    params: &[],
    ret: "The same string `Core\\Mail::send` returned for this message.",
    errors: &[],
};

/// `Core\Test\SentMail::fromName`'s reference card.
const FROM_NAME_DOC: MethodDoc = MethodDoc {
    short: "Returns the sender name in the `From:` header.",
    params: &[],
    ret: "The `fromName` option, or else the `from_name` of the `[mail.<name>]` block. `null` \
          when neither is set.",
    errors: &[],
};

/// `Core\Test\SentMail::attachments`' reference card.
const ATTACHMENTS_DOC: MethodDoc = MethodDoc {
    short: "Returns the attachments of the message, including inline images.",
    params: &[],
    ret: "One `Core\\Mail\\Attachment` for each attachment, in the order given. The list is \
          empty when there were none.",
    errors: &[],
};

/// `Core\Test\SentMail::inReplyTo`'s reference card.
const IN_REPLY_TO_DOC: MethodDoc = MethodDoc {
    short: "Returns the message id in the `In-Reply-To` header.",
    params: &[],
    ret: "The `inReplyTo` option, or `null` when none was given.",
    errors: &[],
};

/// `Core\Test\SentMail::references`' reference card.
const REFERENCES_DOC: MethodDoc = MethodDoc {
    short: "Returns the message ids in the `References` header.",
    params: &[],
    ret: "The `references` option, in the order given. The list is empty when none were given.",
    errors: &[],
};

/// `Core\Test\SentMail::unsubscribe`'s reference card.
const UNSUBSCRIBE_DOC: MethodDoc = MethodDoc {
    short: "Returns the URL in the `List-Unsubscribe` header.",
    params: &[],
    ret: "The `unsubscribe` option, or `null` when none was given.",
    errors: &[],
};

/// `Core\Test\SentMail::isAutoSubmitted`'s reference card.
const AUTO_SUBMITTED_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the message has the header `Auto-Submitted: auto-generated`.",
    params: &[],
    ret: "The `autoSubmitted` option. It is `true` when the option was not given.",
    errors: &[],
};

/// `Core\Test\SentMail::bounceTag`'s reference card.
const BOUNCE_TAG_DOC: MethodDoc = MethodDoc {
    short: "Returns the bounce tag of the message.",
    params: &[],
    ret: "The `bounceTag` option, or `null` when none was given.",
    errors: &[],
};

/// `addresses` as an `array<string>` list.
fn list_of(addresses: &[String]) -> Value {
    let mut out = NvsArray::new();
    for address in addresses {
        out.append(Value::text(address));
    }
    Value::array(out)
}

/// `parts` as an `array<Core\Mail\Attachment>` list, each a new instance.
fn attachments_of(parts: &[nvs_runtime::test_records::KeptPart]) -> Value {
    let mut out = NvsArray::new();
    for part in parts {
        out.append(crate::mail::attachment(
            &part.name,
            &part.media_type,
            &part.data,
            part.content_id.as_deref(),
        ));
    }
    Value::array(out)
}

/// `text` as a `?string`.
fn optional(text: Option<&str>) -> Value {
    text.map_or_else(Value::null, Value::text)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::logs(): array<Core\Test\LogRecord>` —
    /// `rule:testing/a-test-reads-its-logs-and-mail`.
    fn nvs_core_test_logs(ctx, args: [0]) {
        let _ = args;
        let mut out = NvsArray::new();
        if let Some(records) = ctx.test_records() {
            for record in records.logs().iter() {
                out.append(crate::instance::build(
                    &LOG_RECORD,
                    [
                        Value::text(record.level),
                        Value::text(&record.message),
                        Value::text(&record.fields),
                    ],
                ));
            }
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::sentMail(): array<Core\Test\SentMail>` —
    /// `rule:testing/a-test-reads-its-logs-and-mail`.
    fn nvs_core_test_sent_mail(ctx, args: [0]) {
        let _ = args;
        let mut out = NvsArray::new();
        if let Some(records) = ctx.test_records() {
            for mail in records.sent().iter() {
                out.append(crate::instance::build(
                    &SENT_MAIL,
                    [
                        Value::text(&mail.endpoint),
                        list_of(&mail.to),
                        Value::text(&mail.subject),
                        Value::text(&mail.text),
                        list_of(&mail.cc),
                        list_of(&mail.bcc),
                        optional(mail.reply_to.as_deref()),
                        optional(mail.html.as_deref()),
                        Value::text(&mail.message_id),
                        optional(mail.from_name.as_deref()),
                        attachments_of(&mail.attachments),
                        optional(mail.in_reply_to.as_deref()),
                        list_of(&mail.references),
                        optional(mail.unsubscribe.as_deref()),
                        Value::bool(mail.auto_submitted),
                        optional(mail.bounce_tag.as_deref()),
                    ],
                ));
            }
        }
        Ok(Value::array(out))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\LogRecord::level(): string`.
    fn nvs_core_test_log_record_level(_ctx, args: [1]) {
        crate::instance::read_slot(args, &LOG_RECORD, LEVEL_SLOT, "level")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\LogRecord::message(): string`.
    fn nvs_core_test_log_record_message(_ctx, args: [1]) {
        crate::instance::read_slot(args, &LOG_RECORD, MESSAGE_SLOT, "message")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\LogRecord::fields(): array<mixed>`, read from the JSON text
    /// the record kept. Each call builds a new array.
    fn nvs_core_test_log_record_fields(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &LOG_RECORD, "fields")?;
        let held = crate::instance::slot(receiver, FIELDS_SLOT);
        // Unreachable from source: `nvs_core_test_logs` fills the slot with a
        // `string` and nothing else writes it.
        let text = held.as_text().ok_or_else(|| {
            Fault::fatal(format!("{LOG_RECORD_NAME}::fields found a non-`string` slot"))
        })?;
        if text.is_empty() {
            return Ok(Value::array(NvsArray::new()));
        }
        // Unreachable from source: the text is a JSON object `serde_json` wrote.
        crate::json::read(text, crate::json::DEFAULT_MAX_DEPTH_U32).map_err(|why| {
            Fault::fatal(format!("{LOG_RECORD_NAME}::fields could not read its fields: {why}"))
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test::pushedJobs(): array<Core\Test\PushedJob>` —
    /// `rule:testing/a-test-reads-its-logs-and-mail`.
    fn nvs_core_test_pushed_jobs(ctx, args: [0]) {
        let _ = args;
        let mut out = NvsArray::new();
        if let Some(records) = ctx.test_records().cloned() {
            for job in records.jobs().iter() {
                // Unreachable from source: the text is the JSON `Core\Queue::push` encoded.
                let arguments = match job.payload.as_deref() {
                    None => Value::null(),
                    Some(text) => crate::json::read(text, crate::json::STORED_MAX_DEPTH_U32)
                        .map_err(|why| {
                            Fault::fatal(format!(
                                "{PUSHED_JOB_NAME}::arguments could not read the job's arguments: {why}"
                            ))
                        })?,
                };
                let run_at = jiff::Timestamp::from_millisecond(job.run_at).map_err(|why| {
                    Fault::fatal(format!("{PUSHED_JOB_NAME}::runAt is out of range: {why}"))
                })?;
                out.append(crate::instance::build(
                    &PUSHED_JOB,
                    [
                        crate::instance::build(
                            &crate::queue::ID,
                            [
                                Value::uint(job.id),
                                Value::text(&job.queue),
                                Value::text(&job.token),
                            ],
                        ),
                        Value::text(&job.queue),
                        Value::text(&job.script),
                        arguments,
                        optional(job.key.as_deref()),
                        optional(job.tag.as_deref()),
                        crate::time::instant_built(run_at),
                    ],
                ));
            }
        }
        Ok(Value::array(out))
    }
}

/// One [`PUSHED_JOB`] reader: the slot named `name`.
fn pushed_job_slot(args: &[Value], name: &str) -> Result<Value, Fault> {
    let index = PUSHED_JOB_SLOTS
        .iter()
        .position(|slot| *slot == name)
        .ok_or_else(|| Fault::fatal(format!("{PUSHED_JOB_NAME} has no slot `{name}`")))?;
    crate::instance::read_slot(args, &PUSHED_JOB, index, name)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\PushedJob::id(): Core\Queue\Id`.
    fn nvs_core_test_pushed_job_id(_ctx, args: [1]) {
        pushed_job_slot(args, "id")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\PushedJob::queue(): string`.
    fn nvs_core_test_pushed_job_queue(_ctx, args: [1]) {
        pushed_job_slot(args, "queue")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\PushedJob::script(): string`.
    fn nvs_core_test_pushed_job_script(_ctx, args: [1]) {
        pushed_job_slot(args, "script")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\PushedJob::arguments(): mixed`.
    fn nvs_core_test_pushed_job_arguments(_ctx, args: [1]) {
        pushed_job_slot(args, "arguments")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\PushedJob::key(): ?string`.
    fn nvs_core_test_pushed_job_key(_ctx, args: [1]) {
        pushed_job_slot(args, "key")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\PushedJob::tag(): ?string`.
    fn nvs_core_test_pushed_job_tag(_ctx, args: [1]) {
        pushed_job_slot(args, "tag")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\PushedJob::runAt(): Core\Time\Instant`.
    fn nvs_core_test_pushed_job_run_at(_ctx, args: [1]) {
        pushed_job_slot(args, "runAt")
    }
}

/// One [`SENT_MAIL`] reader: the slot named `name`.
fn sent_mail_slot(args: &[Value], name: &str) -> Result<Value, Fault> {
    let index = SENT_MAIL_SLOTS
        .iter()
        .position(|slot| *slot == name)
        .ok_or_else(|| Fault::fatal(format!("{SENT_MAIL_NAME} has no slot `{name}`")))?;
    crate::instance::read_slot(args, &SENT_MAIL, index, name)
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::endpoint(): string`.
    fn nvs_core_test_sent_mail_endpoint(_ctx, args: [1]) {
        sent_mail_slot(args, "endpoint")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::to(): array<string>`.
    fn nvs_core_test_sent_mail_to(_ctx, args: [1]) {
        sent_mail_slot(args, "to")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::subject(): string`.
    fn nvs_core_test_sent_mail_subject(_ctx, args: [1]) {
        sent_mail_slot(args, "subject")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::text(): string`.
    fn nvs_core_test_sent_mail_text(_ctx, args: [1]) {
        sent_mail_slot(args, "text")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::cc(): array<string>`.
    fn nvs_core_test_sent_mail_cc(_ctx, args: [1]) {
        sent_mail_slot(args, "cc")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::bcc(): array<string>`.
    fn nvs_core_test_sent_mail_bcc(_ctx, args: [1]) {
        sent_mail_slot(args, "bcc")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::replyTo(): ?string`.
    fn nvs_core_test_sent_mail_reply_to(_ctx, args: [1]) {
        sent_mail_slot(args, "replyTo")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::html(): ?string`.
    fn nvs_core_test_sent_mail_html(_ctx, args: [1]) {
        sent_mail_slot(args, "html")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::messageId(): string`.
    fn nvs_core_test_sent_mail_message_id(_ctx, args: [1]) {
        sent_mail_slot(args, "messageId")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::fromName(): ?string`.
    fn nvs_core_test_sent_mail_from_name(_ctx, args: [1]) {
        sent_mail_slot(args, "fromName")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::attachments(): array<Core\Mail\Attachment>`.
    fn nvs_core_test_sent_mail_attachments(_ctx, args: [1]) {
        sent_mail_slot(args, "attachments")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::inReplyTo(): ?string`.
    fn nvs_core_test_sent_mail_in_reply_to(_ctx, args: [1]) {
        sent_mail_slot(args, "inReplyTo")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::references(): array<string>`.
    fn nvs_core_test_sent_mail_references(_ctx, args: [1]) {
        sent_mail_slot(args, "references")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::unsubscribe(): ?string`.
    fn nvs_core_test_sent_mail_unsubscribe(_ctx, args: [1]) {
        sent_mail_slot(args, "unsubscribe")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::isAutoSubmitted(): bool`.
    fn nvs_core_test_sent_mail_auto_submitted(_ctx, args: [1]) {
        sent_mail_slot(args, "autoSubmitted")
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Test\SentMail::bounceTag(): ?string`.
    fn nvs_core_test_sent_mail_bounce_tag(_ctx, args: [1]) {
        sent_mail_slot(args, "bounceTag")
    }
}

/// Where each member's helper lives.
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_test_sent_mail_message_id" => {
            (nvs_core_test_sent_mail_message_id as *const ()).cast()
        }
        "nvs_core_test_sent_mail_from_name" => {
            (nvs_core_test_sent_mail_from_name as *const ()).cast()
        }
        "nvs_core_test_sent_mail_attachments" => {
            (nvs_core_test_sent_mail_attachments as *const ()).cast()
        }
        "nvs_core_test_sent_mail_in_reply_to" => {
            (nvs_core_test_sent_mail_in_reply_to as *const ()).cast()
        }
        "nvs_core_test_sent_mail_references" => {
            (nvs_core_test_sent_mail_references as *const ()).cast()
        }
        "nvs_core_test_sent_mail_unsubscribe" => {
            (nvs_core_test_sent_mail_unsubscribe as *const ()).cast()
        }
        "nvs_core_test_sent_mail_auto_submitted" => {
            (nvs_core_test_sent_mail_auto_submitted as *const ()).cast()
        }
        "nvs_core_test_sent_mail_bounce_tag" => {
            (nvs_core_test_sent_mail_bounce_tag as *const ()).cast()
        }
        "nvs_core_test_logs" => (nvs_core_test_logs as *const ()).cast(),
        "nvs_core_test_sent_mail" => (nvs_core_test_sent_mail as *const ()).cast(),
        "nvs_core_test_answer_mail" => (nvs_core_test_answer_mail as *const ()).cast(),
        "nvs_core_test_log_record_level" => (nvs_core_test_log_record_level as *const ()).cast(),
        "nvs_core_test_log_record_message" => {
            (nvs_core_test_log_record_message as *const ()).cast()
        }
        "nvs_core_test_log_record_fields" => (nvs_core_test_log_record_fields as *const ()).cast(),
        "nvs_core_test_sent_mail_endpoint" => {
            (nvs_core_test_sent_mail_endpoint as *const ()).cast()
        }
        "nvs_core_test_sent_mail_to" => (nvs_core_test_sent_mail_to as *const ()).cast(),
        "nvs_core_test_sent_mail_subject" => (nvs_core_test_sent_mail_subject as *const ()).cast(),
        "nvs_core_test_sent_mail_text" => (nvs_core_test_sent_mail_text as *const ()).cast(),
        "nvs_core_test_sent_mail_cc" => (nvs_core_test_sent_mail_cc as *const ()).cast(),
        "nvs_core_test_sent_mail_bcc" => (nvs_core_test_sent_mail_bcc as *const ()).cast(),
        "nvs_core_test_sent_mail_reply_to" => {
            (nvs_core_test_sent_mail_reply_to as *const ()).cast()
        }
        "nvs_core_test_sent_mail_html" => (nvs_core_test_sent_mail_html as *const ()).cast(),
        "nvs_core_test_pushed_jobs" => (nvs_core_test_pushed_jobs as *const ()).cast(),
        "nvs_core_test_pushed_job_id" => (nvs_core_test_pushed_job_id as *const ()).cast(),
        "nvs_core_test_pushed_job_queue" => (nvs_core_test_pushed_job_queue as *const ()).cast(),
        "nvs_core_test_pushed_job_script" => (nvs_core_test_pushed_job_script as *const ()).cast(),
        "nvs_core_test_pushed_job_arguments" => {
            (nvs_core_test_pushed_job_arguments as *const ()).cast()
        }
        "nvs_core_test_pushed_job_key" => (nvs_core_test_pushed_job_key as *const ()).cast(),
        "nvs_core_test_pushed_job_tag" => (nvs_core_test_pushed_job_tag as *const ()).cast(),
        "nvs_core_test_pushed_job_run_at" => (nvs_core_test_pushed_job_run_at as *const ()).cast(),
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_runtime::Ctx;
    use nvs_runtime::test_records::{KeptJob, KeptLog, KeptMail, TestRecords};

    /// Releases the reference a member's answer carries.
    fn dropped(value: Value) {
        #[expect(
            unsafe_code,
            reason = "the member transferred exactly the one reference it answered"
        )]
        // SAFETY: a member's answer carries a reference of its own, and this
        // driver is the caller that would otherwise hold it.
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// The element of `list` at `index`, borrowed from the list.
    fn at(list: Value, index: i64) -> Value {
        list.as_array()
            .expect("the member returns an array")
            .get_index(index)
            .expect("the list has this element")
    }

    /// The number of elements in `list`.
    fn count(list: Value) -> usize {
        list.as_array()
            .expect("the member returns an array")
            .count()
    }

    /// `list`'s elements as owned text, in order.
    fn texts(list: Value) -> Vec<String> {
        let length = i64::try_from(count(list)).expect("a short list");
        (0..length)
            .map(|index| {
                at(list, index)
                    .as_text()
                    .expect("each element is a string")
                    .to_owned()
            })
            .collect()
    }

    /// Calls `member` on `record`, passes the answer to `with`, and releases it.
    fn read<T>(
        ctx: &mut Ctx,
        member: nvs_runtime::Helper,
        record: Value,
        with: impl FnOnce(Value) -> T,
    ) -> T {
        let answer = nvs_runtime::call(member, ctx, &[record]).expect("a reader cannot fail");
        let out = with(answer);
        dropped(answer);
        out
    }

    /// `level` and `message` return the text the record kept, `fields` reads the
    /// kept JSON object back into an array with its keys in order and a record
    /// with no fields has an empty one, every read is the same, and a receiver
    /// that is not a record throws.
    // covers: Core\Test\LogRecord::level, Core\Test\LogRecord::message, Core\Test\LogRecord::fields
    #[test]
    fn log_record_members_read_the_kept_record_and_no_fields_is_an_empty_array() {
        let mut ctx = Ctx::buffered();
        let records = TestRecords::new();
        records.log(KeptLog {
            level: "warn",
            message: "login failed".to_owned(),
            fields: r#"{"user":"ada","tries":3,"locked":false,"ip":null}"#.to_owned(),
        });
        records.log(KeptLog {
            level: "info",
            message: "started".to_owned(),
            fields: String::new(),
        });
        ctx.set_test_records(records);

        let logs =
            nvs_runtime::call(nvs_core_test_logs::HELPER, &mut ctx, &[]).expect("logs cannot fail");
        assert_eq!(count(logs), 2, "one record for each write");
        let warning = at(logs, 0);
        let started = at(logs, 1);
        let text = |value: Value| value.as_text().expect("a string").to_owned();
        for _ in 0..2 {
            assert_eq!(
                read(
                    &mut ctx,
                    nvs_core_test_log_record_level::HELPER,
                    warning,
                    text
                ),
                "warn"
            );
            assert_eq!(
                read(
                    &mut ctx,
                    nvs_core_test_log_record_message::HELPER,
                    warning,
                    text
                ),
                "login failed"
            );
        }
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_log_record_level::HELPER,
                started,
                text
            ),
            "info"
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_log_record_message::HELPER,
                started,
                text
            ),
            "started"
        );

        let fields = nvs_runtime::call(
            nvs_core_test_log_record_fields::HELPER,
            &mut ctx,
            &[warning],
        )
        .expect("the kept fields are a JSON object");
        {
            let array = fields.as_array().expect("fields are an array");
            assert_eq!(array.count(), 4, "every field is kept");
            assert_eq!(
                array
                    .get(b"user")
                    .and_then(|value| value.as_text().map(str::to_owned)),
                Some("ada".to_owned())
            );
            assert_eq!(array.get(b"tries").and_then(Value::as_int), Some(3));
            assert_eq!(array.get(b"locked").and_then(Value::as_bool), Some(false));
            assert!(
                array
                    .get(b"ip")
                    .is_some_and(|value| value.tag() == Some(nvs_runtime::Tag::Null)),
                "a `null` field keeps its value"
            );
        }
        dropped(fields);
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_log_record_fields::HELPER,
                started,
                count
            ),
            0,
            "a record with no fields has an empty array"
        );

        assert!(
            nvs_runtime::call(
                nvs_core_test_log_record_level::HELPER,
                &mut ctx,
                &[Value::int(7)]
            )
            .is_err(),
            "a receiver that is not a record throws"
        );
        let _ = ctx.take_pending();
        dropped(logs);
    }

    /// Each `SentMail` reader returns the parameter of `Core\Mail::send` it is
    /// named after: a list keeps its order, an absent list is empty and an
    /// absent `replyTo` or `html` is `null`. A context with no records returns
    /// an empty list.
    // covers: Core\Test\SentMail::endpoint, Core\Test\SentMail::to, Core\Test\SentMail::subject, Core\Test\SentMail::text
    // covers: Core\Test\SentMail::cc, Core\Test\SentMail::bcc, Core\Test\SentMail::replyTo, Core\Test\SentMail::html
    // covers: Core\Test\SentMail::messageId, Core\Test\SentMail::fromName, Core\Test\SentMail::attachments
    // covers: Core\Test\SentMail::inReplyTo, Core\Test\SentMail::references, Core\Test\SentMail::unsubscribe
    // covers: Core\Test\SentMail::isAutoSubmitted, Core\Test\SentMail::bounceTag
    // covers: Core\Mail\Attachment::name, Core\Mail\Attachment::type, Core\Mail\Attachment::bytes, Core\Mail\Attachment::isInline
    #[test]
    fn sent_mail_members_read_each_parameter_and_an_absent_part_is_empty_or_null() {
        let mut ctx = Ctx::buffered();
        let none = nvs_runtime::call(nvs_core_test_sent_mail::HELPER, &mut ctx, &[])
            .expect("sentMail cannot fail");
        assert_eq!(count(none), 0, "outside a test, nothing is kept");
        dropped(none);

        let records = TestRecords::new();
        records.mail(KeptMail {
            endpoint: "site".to_owned(),
            to: vec!["ada@example.com".to_owned(), "bo@example.com".to_owned()],
            subject: "News".to_owned(),
            text: "The news in text.".to_owned(),
            cc: vec!["editor@example.com".to_owned()],
            bcc: vec![
                "archive@example.com".to_owned(),
                "audit@example.com".to_owned(),
            ],
            reply_to: Some("desk@example.com".to_owned()),
            html: Some("<p>The news.</p>".to_owned()),
            message_id: "1f2e@example.com".to_owned(),
            from_name: Some("Shop".to_owned()),
            attachments: vec![nvs_runtime::test_records::KeptPart {
                name: "logo.png".to_owned(),
                media_type: "image/png".to_owned(),
                data: vec![1, 2, 3],
                content_id: Some("ab@inline".to_owned()),
            }],
            in_reply_to: Some("0a@example.com".to_owned()),
            references: vec!["09@example.com".to_owned(), "0a@example.com".to_owned()],
            unsubscribe: Some("https://example.com/unsubscribe".to_owned()),
            auto_submitted: true,
            bounce_tag: Some("order-7".to_owned()),
        });
        records.mail(KeptMail {
            endpoint: "alerts".to_owned(),
            to: vec!["ops@example.com".to_owned()],
            subject: "Disk full".to_owned(),
            message_id: "2a@example.com".to_owned(),
            ..KeptMail::default()
        });
        ctx.set_test_records(records);

        let sent = nvs_runtime::call(nvs_core_test_sent_mail::HELPER, &mut ctx, &[])
            .expect("sentMail cannot fail");
        assert_eq!(count(sent), 2, "one message for each send, in order");
        let news = at(sent, 0);
        let alert = at(sent, 1);
        let text = |value: Value| value.as_text().map(str::to_owned);

        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_endpoint::HELPER,
                news,
                text
            )
            .as_deref(),
            Some("site")
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_sent_mail_to::HELPER, news, texts),
            ["ada@example.com", "bo@example.com"]
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_subject::HELPER,
                news,
                text
            )
            .as_deref(),
            Some("News")
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_sent_mail_text::HELPER, news, text).as_deref(),
            Some("The news in text.")
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_sent_mail_cc::HELPER, news, texts),
            ["editor@example.com"]
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_sent_mail_bcc::HELPER, news, texts),
            ["archive@example.com", "audit@example.com"]
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_reply_to::HELPER,
                news,
                text
            )
            .as_deref(),
            Some("desk@example.com")
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_sent_mail_html::HELPER, news, text).as_deref(),
            Some("<p>The news.</p>")
        );

        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_endpoint::HELPER,
                alert,
                text
            )
            .as_deref(),
            Some("alerts")
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_sent_mail_text::HELPER, alert, text).as_deref(),
            Some("")
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_sent_mail_cc::HELPER, alert, count),
            0
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_sent_mail_bcc::HELPER, alert, count),
            0
        );
        let is_null = |value: Value| value.tag() == Some(nvs_runtime::Tag::Null);
        assert!(read(
            &mut ctx,
            nvs_core_test_sent_mail_reply_to::HELPER,
            alert,
            is_null
        ));
        assert!(read(
            &mut ctx,
            nvs_core_test_sent_mail_html::HELPER,
            alert,
            is_null
        ));

        // The parts `send` added: the id, the name, the thread, the attachments.
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_message_id::HELPER,
                news,
                text
            )
            .as_deref(),
            Some("1f2e@example.com")
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_from_name::HELPER,
                news,
                text
            )
            .as_deref(),
            Some("Shop")
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_in_reply_to::HELPER,
                news,
                text
            )
            .as_deref(),
            Some("0a@example.com")
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_references::HELPER,
                news,
                texts
            ),
            ["09@example.com", "0a@example.com"]
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_unsubscribe::HELPER,
                news,
                text
            )
            .as_deref(),
            Some("https://example.com/unsubscribe")
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_auto_submitted::HELPER,
                news,
                |value| value.as_bool()
            ),
            Some(true)
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_bounce_tag::HELPER,
                news,
                text
            )
            .as_deref(),
            Some("order-7")
        );
        let attachments = nvs_runtime::call(
            nvs_core_test_sent_mail_attachments::HELPER,
            &mut ctx,
            &[news],
        )
        .expect("a reader cannot fail");
        assert_eq!(count(attachments), 1);
        let logo = at(attachments, 0);
        assert_eq!(
            read(
                &mut ctx,
                crate::mail::nvs_core_mail_attachment_name::HELPER,
                logo,
                text
            )
            .as_deref(),
            Some("logo.png")
        );
        assert_eq!(
            read(
                &mut ctx,
                crate::mail::nvs_core_mail_attachment_type::HELPER,
                logo,
                text
            )
            .as_deref(),
            Some("image/png")
        );
        assert_eq!(
            read(
                &mut ctx,
                crate::mail::nvs_core_mail_attachment_bytes::HELPER,
                logo,
                |value| value.as_bytes().map(<[u8]>::to_vec)
            ),
            Some(vec![1, 2, 3])
        );
        assert_eq!(
            read(
                &mut ctx,
                crate::mail::nvs_core_mail_attachment_is_inline::HELPER,
                logo,
                |value| value.as_bool()
            ),
            Some(true)
        );
        dropped(attachments);

        // A message that set none of them: `null`, empty, and `Auto-Submitted` off.
        assert!(read(
            &mut ctx,
            nvs_core_test_sent_mail_from_name::HELPER,
            alert,
            is_null
        ));
        assert!(read(
            &mut ctx,
            nvs_core_test_sent_mail_in_reply_to::HELPER,
            alert,
            is_null
        ));
        assert!(read(
            &mut ctx,
            nvs_core_test_sent_mail_unsubscribe::HELPER,
            alert,
            is_null
        ));
        assert!(read(
            &mut ctx,
            nvs_core_test_sent_mail_bounce_tag::HELPER,
            alert,
            is_null
        ));
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_references::HELPER,
                alert,
                count
            ),
            0
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_attachments::HELPER,
                alert,
                count
            ),
            0
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_sent_mail_auto_submitted::HELPER,
                alert,
                |value| value.as_bool()
            ),
            Some(false)
        );

        assert!(
            nvs_runtime::call(
                nvs_core_test_sent_mail_to::HELPER,
                &mut ctx,
                &[Value::int(7)]
            )
            .is_err(),
            "a receiver that is not a message throws"
        );
        let _ = ctx.take_pending();
        dropped(sent);
    }

    /// Each `PushedJob` reader returns the parameter of `Core\Queue::push` it is named after, or
    /// the id the push returned. Absent arguments, `key` and `tag` are `null`, and a context with
    /// no records returns an empty list.
    // covers: Core\Test::pushedJobs, Core\Test\PushedJob::id, Core\Test\PushedJob::queue
    // covers: Core\Test\PushedJob::script, Core\Test\PushedJob::arguments, Core\Test\PushedJob::key
    // covers: Core\Test\PushedJob::tag, Core\Test\PushedJob::runAt
    #[test]
    fn pushed_job_members_read_each_parameter_and_an_absent_one_is_null() {
        let mut ctx = Ctx::buffered();
        let none = nvs_runtime::call(nvs_core_test_pushed_jobs::HELPER, &mut ctx, &[])
            .expect("pushedJobs cannot fail");
        assert_eq!(count(none), 0, "outside a test, nothing is kept");
        dropped(none);

        let records = TestRecords::new();
        records.push_job(KeptJob {
            token: "0123456789abcdef0123456789abcdef".to_owned(),
            queue: "mail".to_owned(),
            script: "/app/jobs/receipt.nvs".to_owned(),
            payload: Some(r#"{"order":7}"#.to_owned()),
            key: Some("order-7".to_owned()),
            tag: Some("shop".to_owned()),
            run_at: 1_500,
            ..KeptJob::default()
        });
        records.push_job(KeptJob {
            token: "fedcba9876543210fedcba9876543210".to_owned(),
            queue: "default".to_owned(),
            script: "/app/jobs/report.nvs".to_owned(),
            ..KeptJob::default()
        });
        ctx.set_test_records(records);

        let jobs = nvs_runtime::call(nvs_core_test_pushed_jobs::HELPER, &mut ctx, &[])
            .expect("pushedJobs cannot fail");
        assert_eq!(count(jobs), 2, "one job for each push, in order");
        let receipt = at(jobs, 0);
        let report = at(jobs, 1);
        let text = |value: Value| value.as_text().map(str::to_owned);
        let is_null = |value: Value| value.tag() == Some(nvs_runtime::Tag::Null);

        let id = |value: Value| {
            let receiver =
                crate::instance::receiver(value, &crate::queue::ID, "id").expect("an id");
            (
                crate::instance::slot(receiver, 0).as_uint(),
                crate::instance::slot(receiver, 2)
                    .as_text()
                    .map(str::to_owned),
            )
        };
        assert_eq!(
            read(&mut ctx, nvs_core_test_pushed_job_id::HELPER, receipt, id),
            (Some(1), Some("0123456789abcdef0123456789abcdef".to_owned()))
        );
        assert_eq!(
            read(&mut ctx, nvs_core_test_pushed_job_id::HELPER, report, id).0,
            Some(2)
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_pushed_job_queue::HELPER,
                receipt,
                text
            )
            .as_deref(),
            Some("mail")
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_pushed_job_script::HELPER,
                report,
                text
            )
            .as_deref(),
            Some("/app/jobs/report.nvs")
        );
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_pushed_job_arguments::HELPER,
                receipt,
                |args| {
                    args.as_array()
                        .and_then(|array| array.get(b"order"))
                        .and_then(Value::as_int)
                }
            ),
            Some(7),
            "the arguments are read back from their JSON"
        );
        assert!(read(
            &mut ctx,
            nvs_core_test_pushed_job_arguments::HELPER,
            report,
            is_null
        ));
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_pushed_job_key::HELPER,
                receipt,
                text
            )
            .as_deref(),
            Some("order-7")
        );
        assert!(read(
            &mut ctx,
            nvs_core_test_pushed_job_key::HELPER,
            report,
            is_null
        ));
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_pushed_job_tag::HELPER,
                receipt,
                text
            )
            .as_deref(),
            Some("shop")
        );
        assert!(read(
            &mut ctx,
            nvs_core_test_pushed_job_tag::HELPER,
            report,
            is_null
        ));
        assert_eq!(
            read(
                &mut ctx,
                nvs_core_test_pushed_job_run_at::HELPER,
                receipt,
                |at| { crate::time::instant_iso(at) }
            )
            .as_deref(),
            Some("1970-01-01T00:00:01.5Z")
        );
        let _ = ctx.take_pending();
        dropped(jobs);
    }
}
