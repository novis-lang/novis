use nvs_stdlib::fuzz::{ReplyBody, ReplyFrame, reply_body as read};

/// The most bytes the reader keeps of a chunk header or a trailer line that has
/// no line end yet.
const LINE_MAX: usize = 64 * 1024;

/// The HTTP client's reader of a reply's body must not panic on any bytes, and
/// must find the body's end where the framing puts it.
///
/// Byte 0 chooses the framing, and byte 1 is the share of the reply that
/// arrives beside the head. `Content-Length` takes its value from the next two
/// bytes. The rest is what the server sends before it closes the connection.
///
/// The body and the count of bytes after it are the ones a second, strict
/// reader here gives. They are the same for any cut of the bytes. The one
/// difference is a line longer than [`LINE_MAX`], which the reader refuses only
/// where a piece ends inside it.
pub fn reply_body(data: &[u8]) {
    let [kind, share, rest @ ..] = data else {
        return;
    };
    let mut long = false;
    let (frame, sent, expected) = match kind % 3 {
        0 => (ReplyFrame::Chunked, rest, chunked(rest, &mut long)),
        1 => {
            let [high, low, sent @ ..] = rest else {
                return;
            };
            let length = u16::from_be_bytes([*high, *low]);
            let body = sent.len().min(usize::from(length));
            (
                ReplyFrame::Sized(u64::from(length)),
                sent,
                Some(split(sent, body)),
            )
        }
        _ => (ReplyFrame::UntilClose, rest, Some(split(rest, rest.len()))),
    };
    let beside = sent.len() * usize::from(*share) / 255;
    // Each read clears 64 KiB of the reader's buffer and searches for the line
    // end again, so an input over 512 bytes is cut into larger pieces. Smaller
    // ones would leave a search only a few inputs per second.
    let piece = 1 + sent.len() / 512;
    for (beside, chunk) in [
        (0, usize::MAX),
        (beside, usize::MAX),
        (0, piece),
        (0, 7 * piece),
        (beside, 7 * piece),
    ] {
        let given = read(sent, frame, beside, chunk);
        if long && given.is_none() {
            continue;
        }
        assert_eq!(
            given, expected,
            "{frame:?}, {beside} bytes beside the head, then pieces of {chunk}"
        );
    }
}

/// The first `body` bytes of `sent` as the body, and the others after it.
fn split(sent: &[u8], body: usize) -> ReplyBody {
    ReplyBody {
        body: sent[..body].to_vec(),
        after: sent.len() - body,
    }
}

/// The chunked body in `sent`, or `None` where its framing is wrong or stops
/// before the last chunk. Sets `long` for a line the reader may refuse for its
/// length.
///
/// A connection that closes inside the trailer still ends a whole body. The
/// unfinished trailer line then counts as bytes after it.
fn chunked(sent: &[u8], long: &mut bool) -> Option<ReplyBody> {
    let mut rest = sent;
    let mut body = Vec::new();
    loop {
        let header = std::str::from_utf8(line(&mut rest, long)?).ok()?;
        let size = hex(header.split(';').next()?.trim())?;
        if size == 0 {
            break;
        }
        let (data, after) = rest.split_at_checked(size)?;
        body.extend_from_slice(data);
        rest = after.strip_prefix(b"\r\n")?;
    }
    loop {
        match line(&mut rest, long) {
            Some([]) => break,
            Some(_) => {}
            None if rest.len() > LINE_MAX => return None,
            None => break,
        }
    }
    Some(ReplyBody {
        body,
        after: rest.len(),
    })
}

/// Takes one line and its CRLF off `rest`, or `None` where it has no CRLF.
/// Sets `long` where a piece can end with more than [`LINE_MAX`] bytes of it,
/// the CR included.
fn line<'a>(rest: &mut &'a [u8], long: &mut bool) -> Option<&'a [u8]> {
    let bytes = *rest;
    let end = bytes.windows(2).position(|pair| pair == b"\r\n")?;
    *rest = &bytes[end + 2..];
    *long |= end >= LINE_MAX;
    Some(&bytes[..end])
}

/// The number `digits` writes in base 16, or `None` for anything but one or more
/// hex digits. A number too large for `usize` gives `usize::MAX`, which is more
/// than any input has.
fn hex(digits: &str) -> Option<usize> {
    if digits.is_empty() {
        return None;
    }
    digits.chars().try_fold(0_usize, |size, digit| {
        let digit = usize::try_from(digit.to_digit(16)?).ok()?;
        Some(size.saturating_mul(16).saturating_add(digit))
    })
}
