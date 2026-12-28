use nvs_stdlib::fuzz::{FTP_REPLY_LINE, FTP_REPLY_LINES, FTP_REPLY_MAX, FtpReply};

/// The FTP control connection's reader of replies must not panic on any
/// bytes, and every reply it accepts has the shape RFC 959 gives one.
///
/// A reply's first line starts with its three-digit code. A reply of one line
/// has no `-` after the code; a reply of more lines has one, and its last line
/// starts with the same code and a space or nothing. No line holds a line
/// break or is longer than [`FTP_REPLY_LINE`]. A reply has at most
/// [`FTP_REPLY_LINES`] lines, which together are at most [`FTP_REPLY_MAX`]. The
/// replies written back with CR LF read as the same replies.
pub fn ftp_reply(data: &[u8]) {
    let (replies, _) = nvs_stdlib::fuzz::ftp_replies(data);
    for FtpReply { code, lines } in &replies {
        let digits = format!("{code:03}");
        assert_eq!(
            digits.len(),
            3,
            "the code {code} has more than three digits"
        );
        let (first, last) = match (lines.first(), lines.last()) {
            (Some(first), Some(last)) => (first, last),
            _ => panic!("reply {code} has no line"),
        };
        assert!(first.starts_with(&digits));
        let more = first.as_bytes().get(3) == Some(&b'-');
        assert_eq!(more, lines.len() > 1, "reply {code}: {lines:?}");
        if more {
            assert!(last.starts_with(&digits));
            assert!(last.len() == 3 || last.as_bytes().get(3) == Some(&b' '));
        }
        assert!(
            lines.len() <= FTP_REPLY_LINES,
            "a reply of {} lines",
            lines.len()
        );
        let mut total = 0;
        for line in lines {
            assert!(!line.contains('\n'), "a line holds a line break");
            // A byte that is not UTF-8 is one U+FFFD, so a line has at most
            // as many characters as it had bytes.
            let characters = line.chars().count();
            assert!(characters <= FTP_REPLY_LINE, "a line of {characters}");
            total += characters;
        }
        assert!(total <= FTP_REPLY_MAX, "a reply of {total}");
    }
    let mut written = Vec::new();
    for FtpReply { lines, .. } in &replies {
        for line in lines {
            written.extend_from_slice(line.as_bytes());
            written.extend_from_slice(b"\r\n");
        }
    }
    let fits = replies.iter().all(|reply| {
        reply.lines.iter().all(|line| line.len() <= FTP_REPLY_LINE)
            && reply.lines.iter().map(String::len).sum::<usize>() <= FTP_REPLY_MAX
    });
    if fits {
        assert_eq!(nvs_stdlib::fuzz::ftp_replies(&written), (replies, true));
    }
}
