use nvs_stdlib::fuzz::{REDIS_REPLY_MAX, RedisReply, redis_reply};

/// The shared store's reader of replies must not panic on any bytes, however
/// deep they nest and whatever length they state.
///
/// A reply it accepts is no larger than the bytes it was read from, and the
/// reply written back reads as the same reply. The reply is the same for any
/// cut of the bytes. The one difference is a byte after the reply, which the
/// reader sees only where it arrives with the reply's last piece.
pub fn redis(data: &[u8]) {
    let whole = redis_reply(data, usize::MAX);
    for chunk in [1, 7] {
        let cut = redis_reply(data, chunk);
        if cut == whole {
            continue;
        }
        let refused = whole.as_ref().expect_err("a cut changed an accepted reply");
        assert!(
            refused.contains("more than one reply"),
            "pieces of {chunk} read as {cut:?}, and the whole is refused: {refused}"
        );
        accepted(&cut.expect("a cut changed the refusal"), data);
    }
    if let Ok(reply) = &whole {
        accepted(reply, data);
    }
}

/// What holds for every `reply` that was read from `data`.
fn accepted(reply: &RedisReply, data: &[u8]) {
    let (written, held) = written(reply);
    assert!(
        held <= data.len(),
        "{held} bytes came out of {}",
        data.len()
    );
    if written.len() <= REDIS_REPLY_MAX {
        assert_eq!(redis_reply(&written, usize::MAX).as_ref(), Ok(reply));
    }
}

/// `reply` as a store writes it, and how many bytes of text and values it has.
fn written(reply: &RedisReply) -> (Vec<u8>, usize) {
    let bulk = |out: &mut Vec<u8>, bytes: &[u8]| {
        out.extend_from_slice(format!("${}\r\n", bytes.len()).as_bytes());
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\r\n");
    };
    let mut out = Vec::new();
    let held = match reply {
        RedisReply::Simple(word) => {
            out.extend_from_slice(format!("+{word}\r\n").as_bytes());
            word.len()
        }
        RedisReply::Error(why) => {
            out.extend_from_slice(format!("-{why}\r\n").as_bytes());
            why.len()
        }
        RedisReply::Bulk(bytes) => {
            bulk(&mut out, bytes);
            bytes.len()
        }
        RedisReply::Nil => {
            out.extend_from_slice(b"$-1\r\n");
            0
        }
        RedisReply::Number(n) => {
            out.extend_from_slice(format!(":{n}\r\n").as_bytes());
            0
        }
        RedisReply::Array(numbers) => {
            out.extend_from_slice(format!("*{}\r\n", numbers.len()).as_bytes());
            for n in numbers {
                out.extend_from_slice(format!(":{n}\r\n").as_bytes());
            }
            // Each integer takes at least its marker, a digit and a line end.
            numbers.len() * 4
        }
        RedisReply::Strings(strings) => {
            out.extend_from_slice(format!("*{}\r\n", strings.len()).as_bytes());
            for bytes in strings {
                bulk(&mut out, bytes);
            }
            strings.iter().map(Vec::len).sum()
        }
    };
    (out, held)
}
