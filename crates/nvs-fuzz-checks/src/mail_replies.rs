use nvs_stdlib::fuzz::{
    SMTP_LINE_MAX, SMTP_REPLY_LINES, TOKEN_REPLY_MAX, TokenReply, smtp_replies, token_reply,
};

/// The largest input that is also read one byte at a time. Both readers look at
/// what has arrived again after each piece, so the time grows with the square
/// of the input's length.
const SINGLE_BYTES_MAX: usize = 2048;

/// The two readers `Core\Mail` has for a remote server's bytes must not panic
/// on any input: the reader of SMTP replies, and the reader of the reply a
/// token server sends.
///
/// Both read the whole input, so each saved input tests both.
pub fn mail_replies(data: &[u8]) {
    smtp(data);
    token(data);
}

/// Every SMTP reply is within its limits, starts each line with three digits
/// and has no control character. Any cut of the bytes gives the same replies.
fn smtp(data: &[u8]) {
    let whole = smtp_replies(data, usize::MAX);
    for (code, lines) in &whole {
        smtp_reply(*code, lines);
    }

    let lines = whole.iter().map(|(_, lines)| lines.len()).sum::<usize>();
    let sent = data.iter().filter(|byte| **byte == b'\n').count();
    assert!(lines <= sent, "{lines} lines came out of {sent}");

    // One byte that is not UTF-8, or one control byte, becomes U+FFFD, which
    // takes three bytes.
    let held = whole
        .iter()
        .flat_map(|(_, lines)| lines)
        .map(String::len)
        .sum::<usize>();
    assert!(
        held <= data.len() * 3,
        "{held} bytes of text came out of {}",
        data.len()
    );

    assert_eq!(smtp_replies(data, 7), whole, "pieces of 7 read differently");
    if data.len() <= SINGLE_BYTES_MAX {
        assert_eq!(
            smtp_replies(data, 1),
            whole,
            "single bytes read differently"
        );
    }
}

/// What holds for one SMTP reply. Its code is the one on its last line, and
/// only the lines before the last have `-` as their fourth byte.
fn smtp_reply(code: i64, lines: &[String]) {
    assert!(
        lines.len() <= SMTP_REPLY_LINES,
        "one reply has {} lines",
        lines.len()
    );
    assert!((0..=999).contains(&code), "the code is {code}");
    let (last, before) = lines.split_last().expect("a reply has no line");
    assert_eq!(
        last.get(..3).and_then(|digits| digits.parse().ok()),
        Some(code),
        "the last line is {last:?}"
    );
    assert_ne!(last.as_bytes().get(3), Some(&b'-'), "{last:?} is not last");
    for line in before {
        assert_eq!(line.as_bytes().get(3), Some(&b'-'), "{line:?} is last");
    }
    for line in lines {
        assert!(
            line.bytes().take(3).all(|byte| byte.is_ascii_digit()),
            "{line:?} does not start with a code"
        );
        assert!(
            !line.chars().any(char::is_control),
            "{line:?} has a control character"
        );
        assert!(
            line.len() <= SMTP_LINE_MAX * 3,
            "one line has {} bytes",
            line.len()
        );
    }
}

/// A token server's reply has the body its head describes, and its token can be
/// sent as it is. Any cut of the bytes gives the same reply.
///
/// The limit is compared with all the bytes that have arrived, and the bytes
/// after the reply count when they arrive with its last piece. So a cut may
/// change whether an input over [`TOKEN_REPLY_MAX`] is refused. It never
/// changes what an accepted one gives.
fn token(data: &[u8]) {
    let whole = token_reply(data, usize::MAX);
    if let Some(read) = &whole {
        token_accepted(read, data);
    }

    // A large input is read in larger pieces only, for the time it takes.
    let cuts: &[usize] = if data.len() <= SINGLE_BYTES_MAX {
        &[1, 7]
    } else {
        &[509]
    };
    for chunk in cuts {
        let cut = token_reply(data, *chunk);
        if data.len() <= TOKEN_REPLY_MAX {
            assert!(cut.is_some(), "an input within the limit was refused");
            assert_eq!(cut, whole, "pieces of {chunk} read differently");
        } else if let Some(read) = &cut {
            token_accepted(read, data);
            if whole.is_some() {
                assert_eq!(cut, whole, "pieces of {chunk} read differently");
            }
        }
    }
}

/// What holds for the reply `read` out of `data`.
fn token_accepted(read: &TokenReply, data: &[u8]) {
    if let Some((status, body)) = &read.reply {
        assert!(
            body.len() <= data.len(),
            "a body of {} bytes came out of {}",
            body.len(),
            data.len()
        );
        assert_eq!(
            framed(data).as_ref(),
            Some(&(*status, body.clone())),
            "the body is not the one the head describes"
        );
    }
    if let Some((token, _)) = &read.token {
        let status = read.reply.as_ref().map(|(status, _)| *status);
        assert_eq!(status, Some(200), "a token came with this status");
        assert!(!token.is_empty(), "the token is empty");
        assert!(
            token.bytes().all(|byte| (0x21..=0x7e).contains(&byte)),
            "{token:?} has a byte a token may not have"
        );
    }
}

/// The status and the body of the HTTP reply at the front of `data`, read
/// without the reader under test. The last header of a name is the one that
/// counts, and a chunked body is read whatever `Content-Length` says.
fn framed(data: &[u8]) -> Option<(u16, Vec<u8>)> {
    let end = data.windows(4).position(|bytes| bytes == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&data[..end]).ok()?;
    let rest = &data[end + 4..];
    // `HTTP/1.1 ` is nine bytes, and the status is the next three.
    let status = head.get(9..12)?.parse().ok()?;
    let header = |wanted: &str| {
        head.split("\r\n")
            .skip(1)
            .filter_map(|line| line.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map(|(_, value)| value.trim())
            .last()
    };
    let chunked =
        header("transfer-encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked"));
    let body = if chunked {
        chunks(rest)?
    } else {
        let length = header("content-length")?.parse::<usize>().ok()?;
        rest.get(..length)?.to_vec()
    };
    Some((status, body))
}

/// The content of the chunked body at the front of `rest`, up to its first
/// chunk of size 0. The trailer after that chunk is not read.
///
/// A size has only hexadecimal digits, and CRLF follows the data of each chunk.
fn chunks(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let end = rest.windows(2).position(|pair| pair == b"\r\n")?;
        let line = std::str::from_utf8(&rest[..end]).ok()?;
        let size = line.split(';').next()?.trim();
        if !size.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        // An empty size does not parse.
        let size = usize::from_str_radix(size, 16).ok()?;
        rest = &rest[end + 2..];
        if size == 0 {
            return Some(body);
        }
        let (chunk, after) = rest.split_at_checked(size)?;
        body.extend_from_slice(chunk);
        rest = after.strip_prefix(b"\r\n")?;
    }
}
