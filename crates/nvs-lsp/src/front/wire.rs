//! The framing between `nvs lsp`'s front, the editor and the analysis child.
//!
//! One message is a `Content-Length` header, a blank line and that many bytes
//! of JSON. [`read`] gives the bytes and [`write`] frames them again, so a
//! message the front forwards leaves it as the bytes it arrived as. The front
//! does not use `lsp_server::Message`: that type parses each message into a
//! tree and writes the tree again, and the largest answers, such as the
//! semantic tokens of a big file, would pay for both on every hop.
//!
//! [`Header::of`] is the one look the front takes at a forwarded message: the
//! top-level `id`, the `method`, and, for `$/progress`, the token and the kind
//! of its value. Every other field is skipped as it is scanned and builds
//! nothing. A message the front keeps for a replacement is parsed in full by
//! `super::mirror`.
//!
//! **A message has a cap.** [`read`] refuses a `Content-Length` over [`CAP`],
//! and below it grows the buffer in steps of at most 1 MiB as bytes arrive.
//! A peer that names a large length and sends nothing costs one step.
//!
//! **Cost:** one scan of each message's bytes, and the bytes themselves: one
//! allocation for a message under 1 MiB, and a buffer that doubles as it
//! grows for a longer one.

use std::borrow::Cow;
use std::io::{self, BufRead, Read as _, Write};

use serde::Deserialize;
use serde_json::value::RawValue;

/// The longest header line the front reads. A real header is under 40 bytes.
const LONGEST_HEADER: usize = 1024;

/// Reads one framed message from `input`, and returns its bytes. `None` is
/// the end of the stream between two messages.
///
/// # Errors
///
/// When the stream ends inside a message, a header is malformed, or the read
/// fails. The stream's position is then not known, so the caller stops.
pub(crate) fn read(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let read = (&mut *input)
            .take(LONGEST_HEADER as u64)
            .read_line(&mut line)?;
        if read == 0 {
            return if length.is_none() {
                Ok(None)
            } else {
                Err(invalid("the stream ended inside a header"))
            };
        }
        if !line.ends_with('\n') {
            return Err(invalid("a header line is too long"));
        }
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        let (name, value) = header
            .split_once(':')
            .ok_or_else(|| invalid("a header line has no colon"))?;
        if name.trim().eq_ignore_ascii_case("Content-Length") {
            length = Some(
                value
                    .trim()
                    .parse()
                    .map_err(|_| invalid("the Content-Length is not a number"))?,
            );
        }
    }
    let length = length.ok_or_else(|| invalid("a message has no Content-Length"))?;
    if length > CAP {
        return Err(io::Error::new(io::ErrorKind::InvalidData, TooLong(length)));
    }
    // The buffer grows as the bytes arrive, so a peer that names a large
    // length and sends nothing costs no memory.
    let mut body = Vec::with_capacity(length.min(STEP));
    while body.len() < length {
        let start = body.len();
        body.resize(start + (length - start).min(STEP), 0);
        input.read_exact(&mut body[start..])?;
    }
    Ok(Some(body))
}

/// The longest message the front reads: 256 MiB. A real message is far
/// smaller: the largest, the semantic tokens of a big file, is under 1 MB.
pub(crate) const CAP: usize = 256 << 20;

/// The most bytes one step of [`read`] adds to a message's buffer.
const STEP: usize = 1 << 20;

/// The error of a `Content-Length` over [`CAP`].
#[derive(Debug)]
pub(crate) struct TooLong(pub(crate) usize);

impl std::fmt::Display for TooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "nvs lsp: a message is {} bytes long. The limit is {CAP} bytes, \
             so the language server stops.",
            self.0
        )
    }
}

impl std::error::Error for TooLong {}

/// The [`TooLong`] that `error` is, when it is one.
pub(crate) fn too_long(error: &io::Error) -> Option<&TooLong> {
    error.get_ref()?.downcast_ref::<TooLong>()
}

/// Writes `body` to `output` as one framed message, and flushes it.
///
/// # Errors
///
/// When the write fails, which is a reader that is gone.
pub(crate) fn write(output: &mut impl Write, body: &[u8]) -> io::Result<()> {
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(body)?;
    output.flush()
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// A request's or a progress token's id: a number or a string, as LSP allows
/// both.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, serde::Serialize)]
#[serde(untagged)]
pub(crate) enum Id {
    /// A number.
    Number(i64),
    /// A string.
    String(String),
}

/// What kind of message a [`Header`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// It has a `method` and an `id`.
    Request,
    /// It has a `method` and no `id`.
    Notification,
    /// It has an `id` and no `method`.
    Response,
}

/// The fields of one message the front reads. Everything else is skipped.
#[derive(Debug)]
pub(crate) struct Header<'a> {
    /// The message's `id`.
    pub(crate) id: Option<Id>,
    /// The message's `method`.
    pub(crate) method: Option<Cow<'a, str>>,
    /// Whether a response carries an `error`.
    pub(crate) failed: bool,
    /// For `$/progress`, the token and the value's `kind`.
    pub(crate) progress: Option<(Id, Option<Cow<'a, str>>)>,
}

/// The shape [`Header`] is read through. `params` is borrowed as raw JSON,
/// which skips it without building anything, and is read again only for
/// `$/progress`.
#[derive(Deserialize)]
struct Fields<'a> {
    #[serde(default)]
    id: Option<Id>,
    #[serde(default, borrow)]
    method: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    params: Option<&'a RawValue>,
    #[serde(default)]
    error: Option<serde::de::IgnoredAny>,
}

/// The fields of `$/progress`'s params the front reads.
#[derive(Deserialize)]
struct Progress<'a> {
    token: Id,
    #[serde(default, borrow)]
    value: Option<ProgressValue<'a>>,
}

#[derive(Deserialize)]
struct ProgressValue<'a> {
    #[serde(default, borrow)]
    kind: Option<Cow<'a, str>>,
}

impl<'a> Header<'a> {
    /// Reads the header fields of the message `body`.
    ///
    /// # Errors
    ///
    /// When `body` is not a JSON object.
    pub(crate) fn of(body: &'a [u8]) -> serde_json::Result<Self> {
        let fields: Fields<'a> = serde_json::from_slice(body)?;
        let progress = match (&fields.method, fields.params) {
            (Some(method), Some(params)) if method == "$/progress" => {
                serde_json::from_str::<Progress<'a>>(params.get())
                    .ok()
                    .map(|progress| (progress.token, progress.value.and_then(|value| value.kind)))
            }
            _ => None,
        };
        Ok(Self {
            id: fields.id,
            method: fields.method,
            failed: fields.error.is_some(),
            progress,
        })
    }

    /// Whether this is a request, a notification or a response.
    pub(crate) fn kind(&self) -> Kind {
        match (&self.method, &self.id) {
            (Some(_), Some(_)) => Kind::Request,
            (Some(_), None) => Kind::Notification,
            (None, _) => Kind::Response,
        }
    }

    /// Whether the `method` is `method`.
    pub(crate) fn is(&self, method: &str) -> bool {
        self.method.as_deref() == Some(method)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_read_as_the_bytes_it_was_written_as() {
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"x","params":{"a":[1,2]}}"#;
        let mut framed = Vec::new();
        write(&mut framed, body).expect("a vector takes every byte");
        let mut input = io::Cursor::new(framed);
        assert_eq!(
            read(&mut input).expect("a whole frame").as_deref(),
            Some(&body[..])
        );
        assert_eq!(read(&mut input).expect("the end between two frames"), None);
    }

    #[test]
    fn a_length_past_the_cap_is_an_error_and_a_long_message_arrives_whole() {
        let past = format!("Content-Length: {}\r\n\r\n", CAP + 1);
        let error = read(&mut io::Cursor::new(past)).expect_err("over the cap");
        assert_eq!(too_long(&error).map(|too| too.0), Some(CAP + 1));
        // A length the stream does not carry ends inside the message, after
        // at most one step of buffer.
        let short = format!("Content-Length: {CAP}\r\n\r\nabc");
        let error = read(&mut io::Cursor::new(short)).expect_err("cut off");
        assert!(too_long(&error).is_none(), "{error}");
        let body = vec![b'x'; 3 * STEP + 5];
        let mut framed = Vec::new();
        write(&mut framed, &body).expect("a vector takes every byte");
        assert_eq!(
            read(&mut io::Cursor::new(framed)).expect("a whole frame"),
            Some(body)
        );
    }

    /// Every message `input` gives, and the kind of the error that ended it.
    fn messages(mut input: impl BufRead) -> (Vec<Vec<u8>>, Option<io::ErrorKind>) {
        let mut found = Vec::new();
        loop {
            match read(&mut input) {
                Ok(Some(body)) => found.push(body),
                Ok(None) => return (found, None),
                Err(err) => return (found, Some(err.kind())),
            }
        }
    }

    /// Messages with changed bytes give no more than the bytes that arrived, and the same messages
    /// where each byte arrives alone. The header of each is read or refused.
    #[test]
    fn changed_bytes_of_a_message_read_the_same_in_any_pieces() {
        let mut valid = Vec::new();
        for body in [
            &br#"{"jsonrpc":"2.0","id":1,"method":"x","params":{"a":[1,2]}}"#[..],
            br#"{"params":{"value":{"kind":"end"},"token":"t"},"method":"$/progress"}"#,
        ] {
            write(&mut valid, body).expect("a vector takes every byte");
        }
        let mut changed = nvs_repo::Changed::new(7);
        for _ in 0..4000 {
            let bytes = changed.of(&valid);
            let whole = messages(&bytes[..]);
            assert!(whole.0.iter().map(Vec::len).sum::<usize>() <= bytes.len());
            for body in &whole.0 {
                let _ = Header::of(body);
            }
            assert_eq!(whole, messages(io::BufReader::with_capacity(1, &bytes[..])));
        }
    }

    #[test]
    fn the_header_reads_the_id_the_method_and_a_progress_token() {
        let body = br#"{"params":{"value":{"kind":"end","x":[1]},"token":"t/1.2"},"method":"$/progress","jsonrpc":"2.0"}"#;
        let header = Header::of(body).expect("an object");
        assert_eq!(header.kind(), Kind::Notification);
        let (token, kind) = header.progress.expect("a progress");
        assert_eq!(token, Id::String("t/1.2".to_owned()));
        assert_eq!(kind.as_deref(), Some("end"));
        let answer = Header::of(br#"{"jsonrpc":"2.0","id":7,"error":{"code":1,"message":"m"}}"#)
            .expect("an object");
        assert_eq!(answer.kind(), Kind::Response);
        assert_eq!(answer.id, Some(Id::Number(7)));
        assert!(answer.failed);
    }
}
