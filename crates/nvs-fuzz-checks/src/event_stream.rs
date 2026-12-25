use nvs_stdlib::fuzz::{EVENT_DATA_MAX, STREAM_LINE_MAX, StreamEvent, stream_events, stream_lines};

/// The most bytes of a body that is also read in small pieces. Each read clears
/// as many bytes of the reader's buffer as are left of the body, so the work of
/// reading byte by byte grows with the square of the length.
const CUT_MAX: usize = 1024;

/// The two walks over a streamed reply, `events()` and `lines()`, must not
/// panic on any body.
///
/// Both give the same elements and the same end for any cut of the body. This
/// is checked for bodies of at most 1 KiB.
pub fn event_stream(data: &[u8]) {
    let events = stream_events(data, usize::MAX);
    let lines = stream_lines(data, usize::MAX);
    if data.len() <= CUT_MAX {
        for chunk in [1, 7] {
            assert_eq!(
                stream_events(data, chunk),
                events,
                "pieces of {chunk} changed the events"
            );
            assert_eq!(
                stream_lines(data, chunk),
                lines,
                "pieces of {chunk} changed the lines"
            );
        }
    }
    check_events(&events.0, events.1, data);
    check_lines(&lines.0, lines.1, data);
}

/// What holds for the `events` of the body `data`. `ended` says whether the
/// walk came to the end of the body.
fn check_events(events: &[StreamEvent], ended: bool, data: &[u8]) {
    let blank = blank_lines(data);
    assert!(
        events.len() <= blank,
        "{} events came out of {blank} blank lines",
        events.len()
    );
    let mut held = 0;
    for event in events {
        let name = event.name.as_deref().unwrap_or_default();
        let id = event.id.as_deref().unwrap_or_default();
        assert!(event.data.len() <= EVENT_DATA_MAX, "an event is too long");
        assert!(!event.data.contains('\r'), "a line end is in {event:?}");
        assert!(!name.contains(['\r', '\n']), "a line end is in {event:?}");
        assert!(!id.contains(['\r', '\n', '\0']), "a bad id is in {event:?}");
        // An id stays in force for later events, so it is counted per event.
        assert!(id.len() <= data.len(), "an id is longer than the body");
        held += event.data.len() + name.len();
    }
    assert!(
        held <= data.len(),
        "{held} bytes came out of {}",
        data.len()
    );
    // A body no longer than one line may be is under every cap.
    assert!(
        ended || data.len() > STREAM_LINE_MAX || std::str::from_utf8(data).is_err(),
        "the events of a short body of text did not come to its end"
    );
}

/// How many blank lines `data` has, where `\r\n`, `\r` and `\n` each end a line.
fn blank_lines(data: &[u8]) -> usize {
    let mut blank = 0;
    let mut at_start = true;
    let mut bytes = data.iter().peekable();
    while let Some(byte) = bytes.next() {
        let ends = matches!(byte, b'\r' | b'\n');
        if *byte == b'\r' {
            bytes.next_if(|next| **next == b'\n');
        }
        blank += usize::from(ends && at_start);
        at_start = ends;
    }
    blank
}

/// What holds for the `lines` of the body `data`. They are the body cut at each
/// `\n`, without one `\r` before it. A last line needs no `\n`, and loses a `\r`
/// at its end too.
///
/// Where the walk did not come to the end, the next line is too long or is not
/// text.
fn check_lines(lines: &[String], ended: bool, data: &[u8]) {
    let mut sent = data
        .split_inclusive(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\n").unwrap_or(line));
    for line in lines {
        assert!(line.len() <= STREAM_LINE_MAX, "a line is too long");
        let sent = sent.next().expect("more lines came out than were sent");
        let sent = sent.strip_suffix(b"\r").unwrap_or(sent);
        assert_eq!(line.as_bytes(), sent, "a line is not the one sent");
    }
    match sent.next() {
        None => assert!(ended, "every line was read, and the walk threw"),
        Some(next) => assert!(
            !ended && (next.len() > STREAM_LINE_MAX || std::str::from_utf8(next).is_err()),
            "the walk stopped before a good line"
        ),
    }
}
