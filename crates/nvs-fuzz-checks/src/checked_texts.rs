use nvs_stdlib::fuzz::{
    JOB_ID_MAX, job_id_read, job_id_text, job_token, valid_domain, valid_email, valid_mac,
};

/// The longest email address, domain name and MAC address.
const EMAIL_MAX: usize = 254;
const DOMAIN_MAX: usize = 253;
const MAC_MAX: usize = 17;

/// `Core\Queue\Id::tryParse` and the checks of `Core\Validate` must not panic on
/// any text.
///
/// An attacker chooses the text of a form's field and the id of a job in a URL.
/// A program puts an address it checked into a mail's head and a domain it checked
/// into a URL, so a line feed, a space or a `/` in one would change what is sent.
/// Two texts of one job's id would pass a list of the ids already used. So:
///
/// - an accepted id is the only text of its row number, queue and token, and it is
///   at most `JOB_ID_MAX` bytes long;
/// - each row number, token and queue name of up to 1,020 bytes has a text that
///   reads as the same three;
/// - an accepted address, domain or MAC address has only the characters of its
///   kind, and is not longer than its kind allows;
/// - the domain of an accepted address is an accepted domain.
///
/// The input is the text. An input of 24 bytes or more is also a row number, a
/// token and the name of a queue.
pub fn checked_texts(data: &[u8]) {
    written_id(data);
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Some((row, queue, token)) = job_id_read(text) {
        assert!(text.len() <= JOB_ID_MAX, "an id of {} bytes", text.len());
        assert_eq!(
            job_id_text(row, &queue, &token),
            text,
            "a second text of one id"
        );
    }
    if valid_domain(text) {
        assert!(
            text.len() <= DOMAIN_MAX && text.bytes().all(in_domain),
            "{text:?} is no domain"
        );
    }
    if valid_mac(text) {
        assert!(
            text.len() <= MAC_MAX
                && text
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() || matches!(byte, b':' | b'-' | b'.')),
            "{text:?} is no MAC address"
        );
    }
    if valid_email(text) {
        let (local, domain) = text.split_once('@').expect("an address has an `@`");
        assert!(
            text.len() <= EMAIL_MAX
                && local
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() && !br#"()<>[]:;@\,""#.contains(&byte)),
            "{text:?} is no address"
        );
        assert!(valid_domain(domain), "{domain:?} is no domain");
    }
}

/// Whether a domain name can have `byte`.
fn in_domain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.')
}

/// Writes the id of the row number, the token and the queue in `data`, and reads it.
fn written_id(data: &[u8]) {
    let Some((row, rest)) = data.split_first_chunk::<8>() else {
        return;
    };
    let Some((token, queue)) = rest.split_first_chunk::<16>() else {
        return;
    };
    let Ok(queue) = std::str::from_utf8(queue) else {
        return;
    };
    let (row, token) = (u64::from_le_bytes(*row), job_token(token));
    let text = job_id_text(row, queue, &token);
    // The queue name of a stored job is at most this long.
    if queue.len() <= 1020 {
        assert_eq!(
            job_id_read(&text),
            Some((row, queue.to_owned(), token)),
            "the id {text:?}"
        );
    }
}
