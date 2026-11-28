use nvs_ssh::sftp::{Framer, MAX_MESSAGE, Reply, Request, Session};

/// How many requests the session has waiting before the bytes arrive, so
/// replies to ids `0` to `7` are accepted.
const WAITING: u32 = 8;

/// The SFTP client's reader of the server's messages must not panic on any
/// bytes, and what it holds and gives stays bounded and consistent.
///
/// A [`Framer`] that has given every whole message holds less than one
/// message of [`MAX_MESSAGE`] and its length. A [`Session`] with
/// [`WAITING`] requests sent gives each reply once, to a request that was
/// waiting, and a reply it gives reads back the same once encoded again. The
/// bytes read in two pieces, split where the first byte says, give the same
/// replies and the same verdict as the bytes read whole.
pub fn sftp_message(data: &[u8]) {
    framer(data);
    let whole = session(&[data]);
    let at = usize::from(data.first().copied().unwrap_or(0)).min(data.len());
    let (head, tail) = data.split_at(at);
    let split = session(&[head, tail]);
    assert_eq!(whole, split, "the replies depend on how the bytes arrive");
    for (id, reply) in &whole.0 {
        assert!(*id < WAITING, "a reply names request {id}");
        round_trip(*id, reply);
    }
    let mut ids: Vec<u32> = whole.0.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), whole.0.len(), "a request has two replies");
}

/// Reads every whole message of `data` and checks what the framer still holds.
fn framer(data: &[u8]) {
    let mut framer = Framer::default();
    framer.feed(data);
    loop {
        match framer.next_message() {
            Ok(Some(message)) => {
                assert!(!message.is_empty() && message.len() <= MAX_MESSAGE);
            }
            Ok(None) => break,
            Err(_) => return,
        }
    }
    assert!(
        framer.held() < 4 + MAX_MESSAGE,
        "the framer holds {} bytes",
        framer.held()
    );
}

/// The replies a session with [`WAITING`] requests sent gives for `pieces`
/// read one after another, and whether every piece was accepted. A piece
/// after a refused one is not read: the refusal ends the session.
fn session(pieces: &[&[u8]]) -> (Vec<(u32, Reply)>, bool) {
    let mut session = Session::new();
    for _ in 0..WAITING {
        session.request(&Request::Close(b"handle"));
    }
    let mut replies = Vec::new();
    let mut accepted = true;
    for piece in pieces {
        accepted = session.feed(piece).is_ok();
        while let Some(reply) = session.next_reply() {
            replies.push(reply);
        }
        if !accepted {
            break;
        }
    }
    let answered = u32::try_from(replies.len()).unwrap_or(u32::MAX);
    assert_eq!(
        u32::try_from(session.in_flight()).unwrap_or(u32::MAX),
        WAITING - answered
    );
    (replies, accepted)
}

/// `reply`, encoded again as request `id`'s, reads back as `reply`, where the
/// encoding fits in one message.
fn round_trip(id: u32, reply: &Reply) {
    let bytes = reply.encode(id);
    if bytes.len() > 4 + MAX_MESSAGE {
        return;
    }
    let mut session = Session::new();
    for _ in 0..WAITING {
        session.request(&Request::Close(b"handle"));
    }
    let mut version = vec![0, 0, 0, 5, 2, 0, 0, 0, 3];
    version.extend_from_slice(&bytes);
    assert_eq!(session.feed(&version), Ok(()));
    assert_eq!(session.next_reply(), Some((id, reply.clone())));
}
