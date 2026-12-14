use nvs_stdlib::fuzz::{Held, MULTIPART_PART_HEADERS, multipart_boundary};

/// The form-field cap each read runs under, far above anything libFuzzer
/// writes by default, so a refusal is the parser's and never the cap's.
const CAP: usize = 1 << 20;

/// The multipart reader behind `Core\Request::files()` and `post()` must not
/// panic on any body, and how the body is cut into wire chunks must not change
/// what it reads.
///
/// The first byte picks a chunk size from 1 to 16 and the rest is the body,
/// under the fixed boundary `B` so the fuzzer reaches delimiters quickly. The
/// same body is read again as one chunk, and both reads must give the same
/// parts and fields, or both refuse: a parse whose answer depends on where the
/// packets broke is two readers of one message
/// (`rule:errors/ambiguous-input-refused`). The whole input is also offered to
/// the `Content-Type` boundary reader.
///
/// Each read must also stay bounded, whether it reads the body or refuses it:
/// its buffer holds at most one chunk, a part's header block and the
/// delimiter (`CRLF--` and the boundary), and its fields at most `CAP`. So a
/// body of any size costs one chunk plus a fixed amount, past the fields.
pub fn multipart(data: &[u8]) {
    let _ = multipart_boundary(data);
    let Some((&first, body)) = data.split_first() else {
        return;
    };
    let chunk = usize::from(first % 16) + 1;
    let (pieces, small) = nvs_stdlib::fuzz::multipart(BOUNDARY, body, chunk, CAP);
    let (whole, large) = nvs_stdlib::fuzz::multipart(BOUNDARY, body, body.len(), CAP);
    within_bound(small, chunk);
    within_bound(large, body.len());
    match (pieces, whole) {
        (Ok(pieces), Ok(whole)) => assert_eq!(pieces, whole, "chunking changed the parts"),
        (Err(_), Err(_)) => {}
        (pieces, whole) => panic!(
            "chunks of {chunk} and one chunk disagree: {:?} against {:?}",
            pieces.map(drop),
            whole.map(drop)
        ),
    }
}

/// The boundary every read uses, short so the fuzzer reaches delimiters quickly.
const BOUNDARY: &[u8] = b"B";

/// Panics where a read under pieces of `chunk` held more than its bound.
fn within_bound(held: Held, chunk: usize) {
    let wire = chunk + MULTIPART_PART_HEADERS + BOUNDARY.len() + b"\r\n--".len();
    assert!(
        held.wire <= wire,
        "the reader held {} wire bytes under chunks of {chunk}, past {wire}",
        held.wire
    );
    assert!(
        held.fields <= CAP,
        "the reader held {} field bytes, past {CAP}",
        held.fields
    );
}
