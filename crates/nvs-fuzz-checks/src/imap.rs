use nvs_stdlib::fuzz::{
    IMAP_MAX_FOLDERS, ImapCommand, ImapReply, folder_name_decoded, folder_name_encoded, imap_reply,
};

/// The shortest response that lists a folder.
const SHORTEST_LIST: &[u8] = b"* LIST () NIL a\r\n";

/// The reader of an IMAP server's responses must not panic on any bytes, and
/// what it gives is no larger than the bytes it was read from.
///
/// The first byte chooses the command, and the rest is what the server sends.
/// A fetch takes two bytes more: the UID, and the most bytes the message may
/// have in units of 16. The last choice reads the rest as a folder's name.
///
/// The result is the same for any cut of the bytes. Two errors count as the same
/// result, because their texts may name different lengths.
pub fn imap(data: &[u8]) {
    let Some((choice, rest)) = data.split_first() else {
        return;
    };
    match choice % 6 {
        0 => responses(rest, ImapCommand::Open),
        1 => responses(rest, ImapCommand::Folders),
        2 => responses(rest, ImapCommand::Select),
        3 => responses(rest, ImapCommand::Search),
        4 => {
            if let [uid, units, sent @ ..] = rest {
                let uid = u32::from(*uid);
                let ceiling = u64::from(*units) * 16;
                responses(sent, ImapCommand::Fetch { uid, ceiling });
            }
        }
        _ => folder_name(&String::from_utf8_lossy(rest)),
    }
}

/// Reads `sent` as the response to `command`, whole and in small pieces.
fn responses(sent: &[u8], command: ImapCommand) {
    let whole = imap_reply(sent, usize::MAX, command);
    if let Ok(reply) = &whole {
        accepted(reply, sent, command);
    }
    for chunk in [1, 7] {
        let cut = imap_reply(sent, chunk, command);
        match (&whole, &cut) {
            (Err(_), Err(_)) => {}

            _ => assert_eq!(cut, whole, "pieces of {chunk} change the result"),
        }
    }
}

/// What holds for every `reply` to `command` that was read from `sent`.
fn accepted(reply: &ImapReply, sent: &[u8], command: ImapCommand) {
    match reply {
        ImapReply::Capabilities(words) => {
            // A space comes before each word.
            let held: usize = words.iter().map(|word| word.len() + 1).sum();
            assert!(held <= sent.len(), "{held} bytes out of {}", sent.len());
            for word in words {
                assert!(!word.is_empty());
                assert!(!word.bytes().any(|byte| byte.is_ascii_lowercase()));
            }
        }
        ImapReply::Folders(names) => {
            assert!(names.len() <= IMAP_MAX_FOLDERS);
            assert!(names.len() * SHORTEST_LIST.len() <= sent.len());
            // A byte that is not UTF-8 becomes a character of three bytes.
            let held: usize = names.iter().map(String::len).sum();
            assert!(held <= sent.len() * 3, "{held} bytes out of {}", sent.len());
        }
        ImapReply::Validity(value) => assert_ne!(*value, 0),
        ImapReply::Uids(uids) => {
            assert_ne!(uids.first(), Some(&0));
            assert!(uids.is_sorted_by(|a, b| a < b), "{uids:?}");
            // Each UID is a space and at least one digit.
            assert!(uids.len() * 2 <= sent.len());
        }
        ImapReply::Message(message) => {
            assert!(message.len() <= sent.len());
            let ImapCommand::Fetch { uid, ceiling } = command else {
                panic!("{command:?} gave a message");
            };
            assert_ne!(uid, 0);
            assert!(
                message.len() as u64 <= ceiling,
                "a message of {} bytes is over the ceiling of {ceiling}",
                message.len()
            );
        }
    }
}

/// Encodes `name` and reads it back, and decodes `name` as a server's text.
fn folder_name(name: &str) {
    let encoded = folder_name_encoded(name);
    assert!(
        encoded.bytes().all(|byte| matches!(byte, b' '..=b'~')),
        "{encoded:?} is not printable ASCII"
    );
    assert_eq!(folder_name_decoded(&encoded), name);

    // Eight base64 characters are three UTF-16 units, which are at most nine
    // bytes of UTF-8. All other text keeps its length or gets shorter.
    let decoded = folder_name_decoded(name);
    assert!(
        decoded.len() * 8 <= name.len() * 9,
        "{} bytes came out of {}",
        decoded.len(),
        name.len()
    );
}
