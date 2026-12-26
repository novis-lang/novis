//! What a test reads back of what it caused: the log records written, the mail sent and the jobs
//! pushed by the test, its requests and its runs (`rule:testing/a-test-reads-its-logs-and-mail`).
//!
//! One [`TestRecords`] is made per test and shared by its task tree and every request and run it
//! starts, which all run on the test's own thread ([`crate::Ctx::test_records`]). A request's
//! values belong to the request's isolate and may not cross into the test's
//! (`rule:security/isolate-shares-nothing`), so a record is kept as owned text: the level's name,
//! the message, and the fields as the JSON object a `[log]` line writes for them. `nvs_stdlib`
//! builds the test's own values from that text when the test reads it.
//!
//! It also keeps the mail server replies `Core\Test::answerMail` gave, oldest first. Each send
//! takes the oldest one left and throws the error that reply gives, in place of keeping the mail.
//!
//! A job is kept in place of the row `Core\Queue::push` writes outside a test, and a keyed push
//! finds an earlier job of its key here as it would in the jobs table ([`TestRecords::push_job`]).
//!
//! **What it spends:** the records, messages, jobs and replies of one test, freed with it. Nothing
//! on a context no test armed.

use std::cell::{Ref, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// One log record, as the test reads it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptLog {
    /// The level's name as a `[log]` line writes it, such as `"warn"`.
    pub level: &'static str,
    /// The message.
    pub message: String,
    /// The fields as one JSON object, or empty for a record with none.
    pub fields: String,
}

/// One message `Core\Mail::send` was given, as the test reads it back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeptMail {
    /// The `[mail.<name>]` block named.
    pub endpoint: String,
    /// The `to` addresses, in order.
    pub to: Vec<String>,
    /// The subject.
    pub subject: String,
    /// The plain-text body.
    pub text: String,
    /// The `cc` addresses, in order.
    pub cc: Vec<String>,
    /// The `bcc` addresses, in order.
    pub bcc: Vec<String>,
    /// The `replyTo` address, if one was given.
    pub reply_to: Option<String>,
    /// The HTML body as sent, its CSS inlined, if the body was HTML.
    pub html: Option<String>,
    /// The `Message-ID` the send returned, without angle brackets.
    pub message_id: String,
    /// The display name `From:` carries: the call's `fromName`, else the block's `from_name`.
    pub from_name: Option<String>,
    /// The attachments, in the order given.
    pub attachments: Vec<KeptPart>,
    /// The `inReplyTo` message id, if one was given.
    pub in_reply_to: Option<String>,
    /// The `references` message ids, in order.
    pub references: Vec<String>,
    /// The `unsubscribe` URL, if one was given.
    pub unsubscribe: Option<String>,
    /// Whether the message carries `Auto-Submitted: auto-generated`.
    pub auto_submitted: bool,
    /// The `bounceTag`, if one was given.
    pub bounce_tag: Option<String>,
}

/// One attachment of a [`KeptMail`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPart {
    /// The file name.
    pub name: String,
    /// The media type.
    pub media_type: String,
    /// The bytes.
    pub data: Vec<u8>,
    /// The Content-ID, without angle brackets, for an inline attachment.
    pub content_id: Option<String>,
}

/// One job `Core\Queue::push` was given, as the test reads it back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeptJob {
    /// The job's id, counted from 1 in the test's own list.
    pub id: u64,
    /// The token the `Core\Queue\Id` carries.
    pub token: String,
    /// The `queue` option.
    pub queue: String,
    /// The script's absolute path.
    pub script: String,
    /// The `arguments` as the JSON text the row would store, or `None` for none.
    pub payload: Option<String>,
    /// The `key` option.
    pub key: Option<String>,
    /// The `tag` option.
    pub tag: Option<String>,
    /// When the job is due, in epoch milliseconds: `runAt`, else the time of the push.
    pub run_at: i64,
}

/// What the next `Core\Mail::send` of a test meets in place of a server that accepts the mail:
/// one `Core\Test::answerMail` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailAnswer {
    /// The server replied this line after the final `.`, such as `451 4.7.1 Try again later`.
    /// Its code is a 4xx or a 5xx, checked where the answer was given.
    Reply(String),
    /// The connection closed after the final `.` and before any reply.
    Lost,
}

/// The log records, mail and jobs of one test, in the order each was written, and the mail answers
/// not yet taken.
#[derive(Debug, Default)]
pub struct TestRecords {
    logs: RefCell<Vec<KeptLog>>,
    mail: RefCell<Vec<KeptMail>>,
    jobs: RefCell<Vec<KeptJob>>,
    mail_answers: RefCell<VecDeque<MailAnswer>>,
    /// Each mail account a throttle answer paused in this test: its key, the end of the pause and
    /// its length.
    mail_paused: RefCell<Vec<(String, Instant, Duration)>>,
}

impl TestRecords {
    /// An empty store, for one test.
    #[must_use]
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    /// Keeps one log record.
    pub fn log(&self, record: KeptLog) {
        self.logs.borrow_mut().push(record);
    }

    /// Keeps one message.
    pub fn mail(&self, message: KeptMail) {
        self.mail.borrow_mut().push(message);
    }

    /// Keeps one job and returns its id and token. `job.id` is ignored: the job gets the next id
    /// of the test's list. A job whose `key` an earlier job of this test in the same
    /// queue has is not kept, and the earlier job's id and token are returned. Nothing claims a job under `nvs test`, so every
    /// kept job is pending, as the unique key over pending jobs reads it.
    pub fn push_job(&self, mut job: KeptJob) -> (u64, String) {
        let mut jobs = self.jobs.borrow_mut();
        if let Some(key) = job.key.as_deref()
            && let Some(pending) = jobs
                .iter()
                .find(|kept| kept.queue == job.queue && kept.key.as_deref() == Some(key))
        {
            return (pending.id, pending.token.clone());
        }
        job.id = u64::try_from(jobs.len()).map_or(u64::MAX, |count| count.saturating_add(1));
        let kept = (job.id, job.token.clone());
        jobs.push(job);
        kept
    }

    /// Every job kept so far, in the order pushed.
    #[must_use]
    pub fn jobs(&self) -> Ref<'_, Vec<KeptJob>> {
        self.jobs.borrow()
    }

    /// Adds one answer, after every answer not yet taken.
    pub fn answer_mail(&self, answer: MailAnswer) {
        self.mail_answers.borrow_mut().push_back(answer);
    }

    /// Removes and returns the oldest answer not yet taken. `None` means every answer was taken,
    /// and the send keeps its mail.
    pub fn take_mail_answer(&self) -> Option<MailAnswer> {
        self.mail_answers.borrow_mut().pop_front()
    }

    /// The end and the length of the last pause of mail `account` in this test, if it has one.
    #[must_use]
    pub fn mail_paused(&self, account: &str) -> Option<(Instant, Duration)> {
        self.mail_paused
            .borrow()
            .iter()
            .find(|(key, _, _)| key == account)
            .map(|(_, until, length)| (*until, *length))
    }

    /// Pauses mail `account` until `until`, for the rest of this test.
    pub fn pause_mail(&self, account: &str, until: Instant, length: Duration) {
        let mut paused = self.mail_paused.borrow_mut();
        match paused.iter_mut().find(|(key, _, _)| key == account) {
            Some(entry) => {
                entry.1 = until;
                entry.2 = length;
            }
            None => paused.push((account.to_owned(), until, length)),
        }
    }

    /// Every record kept so far, in the order written.
    #[must_use]
    pub fn logs(&self) -> Ref<'_, Vec<KeptLog>> {
        self.logs.borrow()
    }

    /// Every message kept so far, in the order sent.
    #[must_use]
    pub fn sent(&self) -> Ref<'_, Vec<KeptMail>> {
        self.mail.borrow()
    }
}
