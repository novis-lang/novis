//! `Core\Mail\SendError` — every failure of `Core\Mail::send` that a mail server or the network
//! causes (`rule:core-classes/mail-send-error`), and its `Kind`.
//!
//! **The kind answers one question: would the same send work later with nothing changed?** A
//! 4xx reply, a refused connection and a connection lost before the final `.` are
//! [`Kind::TryLater`]. A 5xx reply, and a setting the server cannot meet (TLS, `AUTH`, `SIZE`),
//! are [`Kind::Rejected`]. A connection lost after the final `.` and before the reply is
//! [`Kind::Unknown`], because the message may have been delivered. The rule's table is the home
//! of the full list, and [`super::smtp`] is where each path picks its kind.
//!
//! **The message names the fix.** Each one says what the server said, then "Nothing was sent." or
//! "The mail may have been delivered.", and for a `TryLater` when a queued job tries again.
//!
//! **What it spends:** a `SendError` is built only on a failure: one object, a `Duration` for a
//! `TryLater`, and a `rejected` array as long as the refused recipients. A send that succeeds does
//! no new work.

use std::time::Duration;

use nvs_runtime::{Fault, NvsArray, ThrownClass, Value};

use crate::registry::{CaseDoc, CoreEnum, EnumDoc};

/// [`SEND_ERROR_KIND`]'s fully-qualified name.
///
/// `nvs_types::error_lib` spells it a second time, because that crate seeds
/// `Core\Mail\SendError::$kind`'s type and cannot reach this const.
/// `the_send_error_kind_property_names_a_registered_enum` holds the two spellings together.
pub(crate) const SEND_ERROR_KIND_NAME: &str = r"Core\Mail\SendError::Kind";

/// Whether the same send works later. The values are [`Kind`]'s discriminants.
///
/// `Unknown` is last, and it is the kind a `SendError` a program builds itself starts at
/// (`nvs_ir::lower::exception`'s `SEND_KIND_UNKNOWN` restates the ordinal).
pub(crate) const SEND_ERROR_KIND: CoreEnum = CoreEnum {
    name: SEND_ERROR_KIND_NAME,
    cases: &[
        ("TryLater", Kind::TryLater as i64),
        ("Rejected", Kind::Rejected as i64),
        ("Unknown", Kind::Unknown as i64),
    ],
    doc: Some(&SEND_ERROR_KIND_DOC),
};

/// [`SEND_ERROR_KIND`]'s reference card — `rule:core-api/reference-card`.
const SEND_ERROR_KIND_DOC: EnumDoc = EnumDoc {
    short: "Why `Core\\Mail::send` failed, and whether the same send can work later. \
            `Core\\Mail\\SendError::$kind` is one of these.",
    cases: &[
        CaseDoc {
            name: "TryLater",
            desc: "The server or the network had a short problem, and nothing was sent. The same \
                   send can work later. `$retryAfter` is how long to wait. A queued job waits at \
                   least that long and then tries again.",
        },
        CaseDoc {
            name: "Rejected",
            desc: "The server refused the message, and nothing was sent. The same send fails \
                   again until somebody changes a setting, an address or the message. A queued \
                   job does not try again.",
        },
        CaseDoc {
            name: "Unknown",
            desc: "The connection ended after the whole message was sent and before the server \
                   replied. The mail may have been delivered. A queued job does not try again, \
                   so the mail is not sent twice. A `SendError` you create yourself has this \
                   kind.",
        },
    ],
};

/// `Core\Mail\SendError::Kind`, as the SMTP code picks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The same send can work later.
    TryLater = 0,
    /// The same send fails again until a setting, an address or the message changes.
    Rejected = 1,
    /// The message may have been delivered.
    Unknown = 2,
}

/// How long a `TryLater` from a server or the network says to wait
/// (`rule:core-classes/mail-send-error`). There is no setting for it: `push`'s `backoff` gives a
/// longer wait.
pub(super) const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

/// The kind a reply code gives: a 4xx is [`Kind::TryLater`] and a 5xx [`Kind::Rejected`]. Any
/// other code is the fallback: `TryLater` while nothing after `DATA` was written, and
/// [`Kind::Unknown`] once the final `.` was.
pub(super) fn kind_of_code(code: i64, after_dot: bool) -> Kind {
    match code {
        400..=499 => Kind::TryLater,
        500..=599 => Kind::Rejected,
        _ if after_dot => Kind::Unknown,
        _ => Kind::TryLater,
    }
}

/// The enhanced status (RFC 3463) at the start of a reply line's text, such as `4.7.1` in
/// `451 4.7.1 Try again later`, or `None` where the line has none.
///
/// A status is a class `2`, `4` or `5`, a subject of one to three digits and a detail of one to
/// three digits, joined by dots and followed by a space or the end of the line.
pub(super) fn enhanced_status(line: &str) -> Option<&str> {
    let text = line.get(4..)?;
    let token = text.split(' ').next()?;
    let mut parts = token.split('.');
    let class = parts.next()?;
    let subject = parts.next()?;
    let detail = parts.next()?;
    let digits =
        |part: &str| (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    let valid = matches!(class, "2" | "4" | "5")
        && digits(subject)
        && digits(detail)
        && parts.next().is_none();
    valid.then_some(token)
}

/// A wait as the message writes it: `5 minutes`, `1 hour`, `30 seconds`.
fn wait_text(wait: Duration) -> String {
    let seconds = wait.as_secs().max(1);
    let (count, unit) = if seconds.is_multiple_of(3600) {
        (seconds / 3600, "hour")
    } else if seconds.is_multiple_of(60) {
        (seconds / 60, "minute")
    } else {
        (seconds, "second")
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural}")
}

/// What one failure says, before it becomes a [`Fault`]: [`Self::fault`] builds it.
pub(super) struct SendError<'a> {
    /// The kind.
    pub(super) kind: Kind,
    /// How long to wait. Read only for [`Kind::TryLater`], where `None` is [`RETRY_AFTER`].
    pub(super) wait: Option<Duration>,
    /// The reply code, or `0` where no reply came.
    pub(super) code: i64,
    /// The last line of the reply, which the status is read from.
    pub(super) line: Option<&'a str>,
    /// The refused recipient addresses.
    pub(super) rejected: &'a [&'a str],
}

impl<'a> SendError<'a> {
    /// A failure of `kind` with no reply behind it.
    pub(super) fn of(kind: Kind) -> Self {
        Self {
            kind,
            wait: None,
            code: 0,
            line: None,
            rejected: &[],
        }
    }

    /// A failure the reply `code` and its last `line` gave.
    pub(super) fn of_reply(code: i64, line: &'a str, after_dot: bool) -> Self {
        Self {
            kind: kind_of_code(code, after_dot),
            wait: None,
            code,
            line: Some(line),
            rejected: &[],
        }
    }

    /// The `Core\Mail\SendError` this failure throws, with `text` as the start of its message.
    /// `text` says what happened, and ends with a full stop. The rest of the message says what
    /// was sent and, for a `TryLater`, when a queued job tries again.
    pub(super) fn fault(self, text: &str) -> Fault {
        let wait = (self.kind == Kind::TryLater).then(|| self.wait.unwrap_or(RETRY_AFTER));
        let outcome = match self.kind {
            Kind::TryLater => format!(
                "Nothing was sent. A queued job tries again in {}.",
                wait_text(wait.unwrap_or(RETRY_AFTER))
            ),
            Kind::Rejected => "Nothing was sent.".to_owned(),
            Kind::Unknown => "The mail may have been delivered.".to_owned(),
        };
        let message = format!("{text} {outcome}");
        let mut slots = vec![
            (
                nvs_runtime::SEND_ERROR_KIND_SLOT,
                Value::enum_int(self.kind as i64),
            ),
            (nvs_runtime::SEND_ERROR_CODE_SLOT, Value::int(self.code)),
        ];
        if let Some(wait) = wait {
            let nanos = i64::try_from(wait.as_nanos()).unwrap_or(i64::MAX);
            slots.push((
                nvs_runtime::SEND_ERROR_RETRY_AFTER_SLOT,
                crate::time::duration_of(nanos),
            ));
        }
        if let Some(status) = self.line.and_then(enhanced_status) {
            slots.push((nvs_runtime::SEND_ERROR_STATUS_SLOT, Value::text(status)));
        }
        let mut rejected = NvsArray::new();
        for address in self.rejected {
            rejected.append(Value::text(address));
        }
        slots.push((
            nvs_runtime::SEND_ERROR_REJECTED_SLOT,
            Value::array(rejected),
        ));
        #[expect(
            unsafe_code,
            reason = "each value was made above for its slot with the type `SendError` \
                      declares there, and `kind`, `code` and `rejected`, the slots that \
                      are not `?T`, are always among them"
        )]
        unsafe {
            Fault::thrown_with_slots(ThrownClass::MailSendError, message, slots)
        }
    }
}

/// The reply code of a line `Core\Test::answerMail` may give: three digits from `400` to `599`,
/// then a space or the end of the line, and no line break anywhere. `None` for any other line.
pub(crate) fn answer_code(line: &str) -> Option<i64> {
    let code = line.get(..3)?.parse::<i64>().ok()?;
    let ends = matches!(line.as_bytes().get(3), None | Some(b' '));
    let one_line = !line.contains(['\r', '\n']);
    (ends && one_line && (400..=599).contains(&code)).then_some(code)
}

/// The `SendError` a test's answer throws: the error the same reply after the final `.` gives in
/// [`super::smtp`], with the same message. `None` is a connection that closed before the reply.
pub(super) fn answered(reply: Option<&str>, member: &str) -> Fault {
    match reply {
        Some(line) => SendError::of_reply(answer_code(line).unwrap_or(0), line, true).fault(
            &format!("{member}: the server refused the message and replied `{line}`."),
        ),
        None => SendError::of(Kind::Unknown).fault(&format!(
            "{member}: the endpoint closed the connection during the message."
        )),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// What a `SendError` fault carries, read back for a test.
    #[derive(Debug)]
    pub(in crate::mail) struct Seen {
        pub(in crate::mail) kind: Kind,
        pub(in crate::mail) retry_after: Option<Duration>,
        pub(in crate::mail) code: i64,
        pub(in crate::mail) status: Option<String>,
        pub(in crate::mail) rejected: Vec<String>,
        pub(in crate::mail) message: String,
    }

    /// The `SendError` `fault` is, or a panic naming what it is instead.
    pub(in crate::mail) fn seen(fault: &Fault) -> Seen {
        let Fault::ThrownWithSlots(ThrownClass::MailSendError, message, slots) = fault else {
            panic!("not a `Core\\Mail\\SendError`: {fault:?}");
        };
        let at = |slot: usize| slots.iter().find(|(at, _)| *at == slot).map(|(_, v)| *v);
        let kind_bits = at(nvs_runtime::SEND_ERROR_KIND_SLOT)
            .expect("a kind")
            .bits();
        let kind = [Kind::TryLater, Kind::Rejected, Kind::Unknown]
            .into_iter()
            .find(|kind| Value::enum_int(*kind as i64).bits() == kind_bits)
            .expect("a registered kind");
        let retry_after = at(nvs_runtime::SEND_ERROR_RETRY_AFTER_SLOT).map(|duration| {
            let object = duration.obj_ptr().expect("a `Duration` object");
            let nanos = crate::instance::slot(object, 0)
                .as_int()
                .expect("a duration's nanoseconds");
            Duration::from_nanos(u64::try_from(nanos).expect("a positive wait"))
        });
        let code = at(nvs_runtime::SEND_ERROR_CODE_SLOT)
            .and_then(|value| value.as_int())
            .expect("a code");
        let status = at(nvs_runtime::SEND_ERROR_STATUS_SLOT)
            .and_then(|value| value.as_text().map(str::to_owned));
        let list = at(nvs_runtime::SEND_ERROR_REJECTED_SLOT).expect("a rejected list");
        let array = list.as_array().expect("an array");
        let rejected = (0..array.count())
            .filter_map(|index| array.get_index(i64::try_from(index).ok()?))
            .filter_map(|value| value.as_text().map(str::to_owned))
            .collect();
        Seen {
            kind,
            retry_after,
            code,
            status,
            rejected,
            message: message.as_str().to_owned(),
        }
    }

    #[test]
    fn the_enhanced_status_is_read_only_where_the_line_has_one() {
        assert_eq!(enhanced_status("451 4.7.1 Try again later"), Some("4.7.1"));
        assert_eq!(enhanced_status("550-5.1.1 no such user"), Some("5.1.1"));
        assert_eq!(enhanced_status("250 2.0.0"), Some("2.0.0"));
        assert_eq!(enhanced_status("451 Try again later"), None);
        assert_eq!(enhanced_status("451 3.1.1 not a class"), None);
        assert_eq!(enhanced_status("451 4.1234.1 too long"), None);
        assert_eq!(enhanced_status("451 4.7.1.2 four parts"), None);
        assert_eq!(enhanced_status("451"), None);
    }

    #[test]
    fn an_answer_code_is_a_4xx_or_5xx_on_one_line() {
        assert_eq!(answer_code("451 4.7.1 Try again later"), Some(451));
        assert_eq!(answer_code("550"), Some(550));
        assert_eq!(answer_code("250 2.0.0 Ok"), None);
        assert_eq!(answer_code("600 no such class"), None);
        assert_eq!(answer_code("451-more to come"), None);
        assert_eq!(answer_code("451 one\r\n250 two"), None);
        assert_eq!(answer_code("try later"), None);
        assert_eq!(answer_code(""), None);
    }

    #[test]
    fn a_wait_is_written_in_its_largest_whole_unit() {
        assert_eq!(wait_text(RETRY_AFTER), "5 minutes");
        assert_eq!(wait_text(Duration::from_secs(3600)), "1 hour");
        assert_eq!(wait_text(Duration::from_secs(30)), "30 seconds");
        assert_eq!(wait_text(Duration::from_secs(60)), "1 minute");
    }
}
