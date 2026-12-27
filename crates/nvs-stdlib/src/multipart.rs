//! `rule:http-server/an-upload-is-received-only-through-files` and `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`
//! 's multipart body: the parse that turns what arrived on the wire into
//! the parts `Core\Request::files()` yields and the form fields
//! `Core\Request::formField()` reads.
//!
//! It pulls the same [`nvs_runtime::RequestBody`] `Core\Request::bodyStream`
//! walks, so nothing here accumulates a body: a file part's bytes are handed out
//! as spans of a buffer that holds one wire chunk plus, at most, one delimiter's
//! worth of held-back tail. The laziness `rule:http-server/an-upload-is-received-only-through-files`
//! states is that property rather than a
//! promise — there is no shape in this module that could hold a whole upload.
//!
//! **It takes the body per call rather than borrowing it once.** The parse
//! outlives any one call into `Core`, while the body lives on the request's
//! [`nvs_runtime::Inbound`] and is re-borrowed out of the context each time; the
//! shape is `crate::request`'s `body_stream_step`, one layer up. A parser
//! holding `&mut dyn RequestBody` would have to be stored beside the very thing
//! it borrows.
//!
//! # Three bounds, and the one that is not here
//!
//! - `[limits] max_multipart_parts` — `rule:errors/multipart-part-count`'s part count, which
//!   bounds *bookkeeping*: a body far inside every byte cap can still hold a million parts. The
//!   request's own value is given to [`Multipart::new`].
//! - [`PART_HEADERS`] — one part's header block, so a part that never ends its
//!   headers cannot grow the buffer.
//! - `[limits] request_body` — the buffered form fields of
//!   `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`, their names and their values, which are bytes parsed into
//!   memory and are charged exactly as `body()`'s are. The request's own value
//!   is given to [`Multipart::new`].
//!
//! **Time is bounded too.** `rule:http-server/time-is-bounded-inside-a-helper`
//! makes a walk that scales with the body poll the request's deadline. A held
//! body arrives in pieces that never park, so one `post()` can scan all of it
//! in one call. [`Multipart::fill`] counts one step of the
//! [`nvs_runtime::DeadlineBatch`] given to [`Multipart::new`] per KiB pulled, so
//! the deadline is read at least once per 256 KiB. A passed deadline fails the
//! walk as [`Failure::Deadline`], and the member turns that into the deadline's
//! FATAL.
//!
//! **`upload_total` is not one of them.** `rule:http-server/request-body-and-upload-total-are-two-caps` puts that cap on the
//! wire, in `nvs_server::body`, which is where a body is refused before dispatch
//! and where a chunked one is stopped mid-stream. Charging it a second time here
//! would be a bound this layer cannot enforce for the bytes it never sees — the
//! parts it drains are still the server's to count.
//!
//! **What it spends:** one buffer, holding one wire chunk plus at most one
//! delimiter's worth of tail, plus one part's header block while it is being
//! read, plus the buffered form fields under `request_body`. All of it is
//! O(in-flight) and none of it grows with the size of an upload.
//!
//! # Refused, never repaired
//!
//! Every ambiguity below is an error rather than a guess, under
//! `rule:errors/ambiguous-input-refused`: a
//! header line with no colon or a folded one, a part with no
//! `Content-Disposition` or no `name`, a parameter declared twice, a quoted
//! value with no closing quote, a boundary that is not RFC 2046's, and a body
//! that ends anywhere but after its closing delimiter.
//!
//! # A failure is kept
//!
//! The first error a walk meets is kept and returned by every later call. A
//! program that caught the throw from one reader and calls another gets the
//! same throw, never the part of the form that arrived before the failure.
//!
//! # What it costs
//!
//! Linear time in the body, whatever its chunking. A part's header block is
//! searched for its blank line from three bytes before where the last search
//! stopped, so a block that arrives a byte at a time is still searched a
//! bounded number of times per byte.

use std::ops::Range;

use nvs_runtime::RequestBody;

/// The most one part's header block may hold before it is refused: its header
/// lines, without the blank line that ends them. The limit is the same
/// however the wire split the block, and the buffer holds at most three bytes
/// more of an unfinished block before it refuses.
///
/// Not a directive of its own: it is the shape of `rule:errors/multipart-part-count`'s per-part
/// accounting applied to the one thing in a part that is read into memory
/// whatever the part turns out to be. Without it a peer that opens a part and
/// then never writes the blank line grows this buffer for as long as it cares
/// to, which no byte cap over the *body* would notice.
pub(crate) const PART_HEADERS: usize = 16 * 1024;

/// The most transport padding accepted between a boundary and its line ending.
///
/// RFC 2046 allows linear whitespace there and says nothing about how much. A
/// number is needed because the alternative is a buffer that grows while the
/// parse is still deciding whether it is looking at a delimiter.
const PADDING: usize = 64;

/// The name an ask of the memory limit takes. The walk drops that message, and
/// the member that called it names itself.
const WALK: &str = "a multipart body";

/// A multipart body being read, one part at a time.
///
/// Single-pass by construction: the cursor only moves forward and nothing that
/// has been handed out is kept, so the type cannot answer the same part twice.
/// That is `rule:http-server/an-upload-is-received-only-through-files`'s "single-pass" stated as a representation rather than
/// as a rule a caller has to keep.
#[derive(Debug)]
pub(crate) struct Multipart {
    /// `CRLF--boundary`, built once: every part ends at one of these, and so
    /// does the preamble.
    delimiter: Vec<u8>,
    /// The wire bytes that have arrived and not yet been passed.
    ///
    /// It opens holding a synthetic `CRLF` so that the *first* delimiter — which
    /// RFC 2046 writes without one, being at the start of the body — is the same
    /// byte sequence as every later one. One shape rather than two, and the
    /// preamble path then differs from the between-parts path only in that it
    /// discards what it walks over.
    buf: Vec<u8>,
    /// The read cursor into [`Self::buf`]. **No index survives a
    /// [`Self::fill`]**, which compacts the buffer by dropping everything before
    /// this point; every loop below recomputes from `at` after one.
    at: usize,
    state: State,
    /// Parts opened so far, against [`Self::max_parts`].
    parts: usize,
    /// The request's `[limits] max_multipart_parts`, which bounds [`Self::parts`].
    /// It counts *every* part: a field part costs the same bookkeeping as a
    /// file one, which is what the cap is about.
    max_parts: usize,
    /// The first error this parse returned, which every later call returns
    /// again.
    failed: Option<Box<str>>,
    /// Bytes the header search has looked at, which a test holds to a
    /// multiple of the bytes it was given.
    #[cfg(test)]
    searched: usize,
    /// The buffered form fields, in arrival order, for `Core\Request::formField()`.
    fields: Vec<(Vec<u8>, Vec<u8>)>,
    /// Bytes of [`Self::fields`] held, against [`Self::cap`].
    buffered: usize,
    /// The request's `[limits] request_body`, which bounds [`Self::buffered`].
    cap: usize,
    /// Whether the supplier has answered its last chunk.
    ended: bool,
    /// Whether the last error this parse answered came **out of the supplier**
    /// rather than out of the bytes.
    ///
    /// The two are one `Box<str>` here on purpose — this module classifies
    /// nothing — but the member reading it has to classify: a connection that
    /// failed under an upload is an `IOError` and a body that is not the
    /// multipart one it declared is a `ParseError`, and those are different
    /// `catch` names for the caller. Recording the source at the one place it
    /// is known costs a `bool` and saves the reader from guessing at a message.
    from_the_wire: bool,
    /// The request's deadline. [`Self::fill`] reads it at least once per
    /// [`nvs_runtime::DEADLINE_POLL_BATCH`] KiB it pulls.
    ///
    /// **What it spends:** one reference count when the parse is made, one
    /// decrement per KiB pulled, and one relaxed load per 256 KiB.
    deadline: nvs_runtime::DeadlineBatch,
    /// Whether the walk stopped because the request's deadline passed. Like
    /// [`Self::failed`], it stays set, so every later call fails the same way.
    out_of_time: bool,
    /// Whether the walk stopped because the request's memory limit has no room
    /// for the bytes it keeps. It stays set, as [`Self::out_of_time`] does.
    out_of_memory: bool,
    /// The start of the current part, read by a prefix or random read and not
    /// yet given to a forward read. [`Self::next_chunk`] gives these bytes
    /// first, and [`Self::next_part`] frees them.
    held: Vec<u8>,
    /// How much of [`Self::held`] a forward read has given.
    held_at: usize,
    /// Whether a forward read of the current part has begun. A prefix or
    /// random read after that point would miss the bytes already given.
    consumed: bool,
    /// The most bytes [`Self::buf`] has held at once, which the fuzz check
    /// holds to one chunk, [`PART_HEADERS`] and the delimiter.
    ///
    /// **What it spends:** one word per parse and one compare per pull.
    peak: usize,
}

/// Where the cursor stands between calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Before the first delimiter. RFC 2046's preamble, which is discarded.
    Preamble,
    /// Exactly at a delimiter, with what follows it not yet classified.
    AtDelimiter,
    /// At the blank line that ends a part's headers, whose `CRLF` is also the
    /// first two bytes of the delimiter where the part has no body at all.
    Opening,
    /// Inside a part's body, which is handed out chunk by chunk.
    Body,
    /// The closing delimiter has been read. The epilogue is never pulled.
    Done,
}

/// A file part's header block, parsed.
///
/// Only a *file* part reaches a caller:
/// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` makes `filename` the whole
/// distinction, and a part without one is an ordinary form field this module
/// buffers into [`Multipart::fields`] instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PartHead {
    /// The form field name, from `Content-Disposition`.
    pub(crate) name: Vec<u8>,
    /// The client's claimed file name — a claim, never a path.
    pub(crate) filename: Vec<u8>,
    /// The part's declared `Content-Type`, where it declared one.
    pub(crate) content_type: Option<Vec<u8>>,
}

/// What one header block turned out to describe.
#[derive(Debug)]
enum Head {
    /// A file part, its `filename` being present.
    File(PartHead),
    /// An ordinary form field, carrying its name.
    Field(Vec<u8>),
}

/// What the bytes after a delimiter say about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Follow {
    /// `--` follows: this delimiter closes the body.
    Closed,
    /// A part follows, this many bytes after the delimiter's own end.
    Next(usize),
    /// Neither: the bytes only looked like a delimiter and are part of a body.
    Body,
    /// Not enough has arrived to tell which of the three this is.
    Need,
}

/// What caused a failed walk, for the member that turns it into a throw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The request's deadline passed during the walk.
    Deadline,
    /// The request's memory limit has no room for a form field or for the held
    /// start of a part.
    Memory,
    /// The connection failed under the body.
    Wire,
    /// The bytes are not a multipart body this parse reads.
    Body,
}

/// What a scan for the next delimiter found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scan {
    /// A real delimiter begins here.
    Ends(usize),
    /// Everything before this index is body; what follows needs more bytes.
    More(usize),
}

impl Multipart {
    /// A parse of a body delimited by `boundary`, before anything is pulled,
    /// whose form fields may hold at most `cap` bytes and which may open at
    /// most `max_parts` parts. The walk polls `deadline`, which a request
    /// member makes from its own context.
    pub(crate) fn new(
        boundary: &[u8],
        cap: usize,
        max_parts: usize,
        deadline: nvs_runtime::DeadlineBatch,
    ) -> Self {
        let mut delimiter = Vec::with_capacity(boundary.len() + 4);
        delimiter.extend_from_slice(b"\r\n--");
        delimiter.extend_from_slice(boundary);
        Self {
            delimiter,
            buf: b"\r\n".to_vec(),
            at: 0,
            state: State::Preamble,
            parts: 0,
            max_parts,
            failed: None,
            #[cfg(test)]
            searched: 0,
            fields: Vec::new(),
            buffered: 0,
            cap,
            ended: false,
            from_the_wire: false,
            deadline,
            out_of_time: false,
            out_of_memory: false,
            held: Vec::new(),
            held_at: 0,
            consumed: false,
            peak: 0,
        }
    }

    /// The most wire bytes this parse has held at once, and the form-field
    /// bytes it holds now, which only grow.
    pub(crate) fn most_held(&self) -> (usize, usize) {
        (self.peak, self.buffered)
    }

    /// How many parts this parse has opened, field parts included.
    ///
    /// The identity `rule:http-server/a-part-is-consumed-in-one-of-three-ways`'s "valid only while this part is the
    /// iterator's current one" is checked against: a `Core\Request\Part` is
    /// stamped with this at the moment it is answered, so a program holding an
    /// older one is refused rather than handed the current part's bytes. It
    /// counts field parts too, because what it identifies is a position in the
    /// body and not a position among the parts that were answered.
    pub(crate) fn opened(&self) -> usize {
        self.parts
    }

    /// What caused the error this parse last returned.
    ///
    /// Meaningful only immediately after an `Err`. The deadline comes first: a
    /// walk that stopped there pulled nothing more.
    pub(crate) fn failure(&self) -> Failure {
        if self.out_of_time {
            Failure::Deadline
        } else if self.out_of_memory {
            Failure::Memory
        } else if self.from_the_wire {
            Failure::Wire
        } else {
            Failure::Body
        }
    }

    /// The buffered form fields, in the order they arrived.
    ///
    /// Arrival order rather than a map, for `crate::request`'s own reason: a
    /// repeated field name is a value a form is allowed to send twice, and the
    /// order of the two is part of what it sent.
    /// Complete after a [`Self::drain`], and a prefix of the form before one:
    /// a field is buffered as the walk passes it, so `Core\Request::formField()`
    /// drains before it reads.
    pub(crate) fn fields(&self) -> &[(Vec<u8>, Vec<u8>)] {
        &self.fields
    }

    /// Walks what is left of the body, buffering every field part it passes and
    /// draining every file part.
    ///
    /// `Core\Request::formField()`'s whole reading, and the reason `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename` can
    /// promise *every* field rather than the ones that happened to arrive first:
    /// a form is free to write a text input after a file input, and a `post()`
    /// answering what the walk had reached would report that field absent.
    ///
    /// It costs one pass and no memory beyond the fields themselves — the drain
    /// is [`Self::next_part`]'s own, which walks a file part's bytes without
    /// copying them.
    ///
    /// # Errors
    ///
    /// As [`Self::next_part`].
    pub(crate) fn drain(&mut self, body: &mut dyn RequestBody) -> Result<(), Box<str>> {
        while self.next_part(body)?.is_some() {}
        Ok(())
    }

    /// The next **file** part, `Ok(None)` at the closing delimiter.
    ///
    /// Advancing past a part whose body was not consumed **drains it**
    /// (`rule:http-server/an-upload-is-received-only-through-files`): skipping an
    /// upload the application does not recognise is simply not touching it. The
    /// drained bytes were charged on the wire on
    /// their way in, so this costs a walk and no memory.
    ///
    /// Field parts are consumed here rather than answered: each is buffered into
    /// [`Self::fields`] and the walk continues, so a caller sees the file-or-field split
    /// without having to know it.
    ///
    /// # Errors
    ///
    /// A body that cannot be completed, whether because the supplier failed
    /// under it or because what arrived is not a multipart body this parse will
    /// guess at. The message is for the member reading it to turn into its own
    /// throw; nothing here classifies. After one error, every call returns it
    /// again.
    pub(crate) fn next_part(
        &mut self,
        body: &mut dyn RequestBody,
    ) -> Result<Option<PartHead>, Box<str>> {
        if let Some(why) = &self.failed {
            return Err(why.clone());
        }
        // The part being left takes what was held of it along.
        self.held = Vec::new();
        self.held_at = 0;
        self.consumed = false;
        let walked = self.walk(body);
        self.keep(walked)
    }

    /// [`Self::next_part`] before its first error is kept.
    fn walk(&mut self, body: &mut dyn RequestBody) -> Result<Option<PartHead>, Box<str>> {
        loop {
            match self.state {
                State::Done => return Ok(None),
                State::Preamble => self.find_first(body)?,
                // The drain. `chunk` leaves the cursor at the delimiter, so
                // this is the same walk a consuming caller makes, minus the copy.
                State::Opening | State::Body => while self.chunk(body)?.is_some() {},
                State::AtDelimiter => {
                    if !self.open(body)? {
                        return Ok(None);
                    }
                    match self.headers(body)? {
                        Head::File(part) => {
                            self.state = State::Opening;
                            return Ok(Some(part));
                        }
                        Head::Field(name) => self.buffer(body, name)?,
                    }
                }
            }
        }
    }

    /// The next run of the current part's body, `Ok(None)` at its end.
    ///
    /// The bytes a prefix or random read held come first, in one run, and are
    /// freed by the call after it.
    ///
    /// The slice is borrowed from this parse's own buffer and is **invalidated
    /// by the next call**, which is [`RequestBody::next_chunk`]'s contract one
    /// layer up and for the same reason: a reader that keeps bytes copies them
    /// into the bound it chose, and a reader writing them to a destination
    /// copies nothing at all.
    ///
    /// # Errors
    ///
    /// As [`Self::next_part`].
    pub(crate) fn next_chunk(
        &mut self,
        body: &mut dyn RequestBody,
    ) -> Result<Option<&[u8]>, Box<str>> {
        if let Some(why) = &self.failed {
            return Err(why.clone());
        }
        self.consumed = true;
        if self.held_at < self.held.len() {
            let from = self.held_at;
            self.held_at = self.held.len();
            return Ok(Some(&self.held[from..]));
        }
        if !self.held.is_empty() {
            self.held = Vec::new();
            self.held_at = 0;
        }
        let span = self.chunk(body);
        let span = self.keep(span)?;
        Ok(span.map(|span| &self.buf[span]))
    }

    /// The current part's first bytes: at least `want` of them, or the whole
    /// part where it is shorter. Nothing is consumed, since
    /// [`Self::next_chunk`] gives the held bytes first.
    ///
    /// The pull is whole wire runs, so what is held may pass `want` by one run.
    /// **What it spends:** the held bytes, until the walk opens the next part
    /// or a forward read has given them.
    ///
    /// # Errors
    ///
    /// As [`Self::next_part`]. A caller checks [`Self::consumed`] first.
    pub(crate) fn hold(
        &mut self,
        body: &mut dyn RequestBody,
        want: usize,
    ) -> Result<&[u8], Box<str>> {
        if let Some(why) = &self.failed {
            return Err(why.clone());
        }
        while self.held.len() < want {
            let span = self.chunk(body);
            match self.keep(span)? {
                None => break,
                Some(span) => {
                    if crate::regex::grow_bytes(&mut self.held, span.len(), WALK).is_err() {
                        let refused = Err(self.no_room());
                        return self.keep(refused);
                    }
                    self.held.extend_from_slice(&self.buf[span]);
                }
            }
        }
        Ok(&self.held)
    }

    /// The error of a walk that the request's memory limit stops, noted for
    /// [`Self::failure`].
    fn no_room(&mut self) -> Box<str> {
        self.out_of_memory = true;
        "the request's memory limit has no room for the rest of its body".into()
    }

    /// Whether a forward read of the current part has begun.
    pub(crate) fn consumed(&self) -> bool {
        self.consumed
    }

    /// Records `result`'s error as the one every later call returns.
    ///
    /// A walk that stopped part-way has its cursor inside a part or a header
    /// block, so a later call that went on from there would read bytes out of
    /// place. Returning the first error again is the only answer that is true.
    fn keep<T>(&mut self, result: Result<T, Box<str>>) -> Result<T, Box<str>> {
        if let Err(why) = &result {
            self.failed = Some(why.clone());
        }
        result
    }

    /// [`Self::next_chunk`] as a span, because a `&mut self` method that hands
    /// back a piece of `self` cannot also keep looping over it.
    fn chunk(&mut self, body: &mut dyn RequestBody) -> Result<Option<Range<usize>>, Box<str>> {
        if self.state == State::Opening {
            self.open_body(body)?;
        }
        if self.state != State::Body {
            return Ok(None);
        }
        loop {
            match self.scan(self.at)? {
                Scan::Ends(end) => {
                    let span = self.at..end;
                    self.at = end;
                    self.state = State::AtDelimiter;
                    return Ok(if span.is_empty() { None } else { Some(span) });
                }
                Scan::More(upto) => {
                    if upto > self.at {
                        let span = self.at..upto;
                        self.at = upto;
                        return Ok(Some(span));
                    }
                    if !self.fill(body)? {
                        return Err("the body ended before the part's closing boundary".into());
                    }
                }
            }
        }
    }

    /// Steps past the blank line that ends a part's headers, or ends the part
    /// there when a delimiter begins on that line's own `CRLF`.
    ///
    /// RFC 2046 makes a part's body optional, so `headers CRLF` followed by the
    /// delimiter `CRLF--boundary` is an empty part. Stepping over all four bytes
    /// first would leave `--boundary` looking like content, and the part would
    /// swallow the next one whole. That is a field a proxy in front of this
    /// server saw and `post()` would not, so the two readings must agree.
    fn open_body(&mut self, body: &mut dyn RequestBody) -> Result<(), Box<str>> {
        loop {
            match self.delimiter_at(self.at)? {
                Some(true) => {
                    self.state = State::AtDelimiter;
                    return Ok(());
                }
                Some(false) => {
                    self.at += 2;
                    self.state = State::Body;
                    return Ok(());
                }
                None => {
                    if !self.fill(body)? {
                        return Err("the body ended before the part's closing boundary".into());
                    }
                }
            }
        }
    }

    /// Walks to the first delimiter, discarding RFC 2046's preamble.
    ///
    /// The preamble is unbounded on purpose and costs nothing: [`Self::fill`]
    /// drops everything before the cursor, so what is held is one chunk however
    /// long the peer takes to reach its first boundary. What bounds the *time*
    /// is the wire cap, one layer down.
    fn find_first(&mut self, body: &mut dyn RequestBody) -> Result<(), Box<str>> {
        loop {
            match self.scan(self.at)? {
                Scan::Ends(start) => {
                    self.at = start;
                    self.state = State::AtDelimiter;
                    return Ok(());
                }
                Scan::More(upto) => {
                    self.at = upto;
                    if !self.fill(body)? {
                        return Err("the body carried no opening boundary".into());
                    }
                }
            }
        }
    }

    /// Consumes the delimiter the cursor is sitting on, answering whether a part
    /// follows it.
    fn open(&mut self, body: &mut dyn RequestBody) -> Result<bool, Box<str>> {
        let skip = loop {
            // Recomputed every turn: `fill` compacts, so the index this is
            // derived from is only valid until one runs.
            let after = self.at + self.delimiter.len();
            match self.follows(after)? {
                Follow::Closed => {
                    self.state = State::Done;
                    return Ok(false);
                }
                Follow::Next(skip) => break after + skip,
                Follow::Body => {
                    return Err("a boundary is followed by neither a line ending nor `--`".into());
                }
                Follow::Need => {
                    if !self.fill(body)? {
                        return Err("the body ended at a boundary rather than after one".into());
                    }
                }
            }
        };
        self.at = skip;
        self.parts += 1;
        if self.parts > self.max_parts {
            return Err(format!(
                "the body holds more than `[limits] max_multipart_parts` ({}) parts",
                self.max_parts
            )
            .into());
        }
        Ok(true)
    }

    /// Reads one part's header block and says what it describes.
    fn headers(&mut self, body: &mut dyn RequestBody) -> Result<Head, Box<str>> {
        // A block of no headers at all is the blank line by itself, and it has
        // to be recognised *before* the search for that blank line: `\r\n\r\n`
        // would otherwise be looked for inside the part's own body, and found
        // there by anything that happens to carry one. Either way the cursor is
        // left on the blank line, which `open_body` steps over.
        //
        // `searched` is how much of the block, counted from the cursor, holds
        // no blank line. A fill appends, and the compaction it does drops only
        // bytes before the cursor, so the count stays true across one. The next
        // search starts three bytes before the old end, where a blank line split
        // by the fill can begin, so the block is searched in linear time.
        let mut searched = 0;
        let end = loop {
            let rest = &self.buf[self.at..];
            if rest.starts_with(b"\r\n") {
                return head_of(&[]);
            }
            let held = rest.len();
            let found = find(&rest[searched..], b"\r\n\r\n");
            #[cfg(test)]
            {
                self.searched += held - searched;
            }
            if let Some(off) = found {
                break self.at + searched + off;
            }
            // Three held bytes may be the start of the blank line, so a block
            // still within the limit holds at most three more than it.
            if held > PART_HEADERS + 3 {
                return Err(over_part_headers());
            }
            searched = held.saturating_sub(3);
            if !self.fill(body)? {
                return Err("the body ended inside a part's headers".into());
            }
        };
        // A block that arrived inside one wire chunk was never measured above,
        // so the limit is checked here as well, the same for every chunking.
        if end - self.at > PART_HEADERS {
            return Err(over_part_headers());
        }
        let head = head_of(&self.buf[self.at..end])?;
        self.at = end + 2;
        Ok(head)
    }

    /// Reads a field part's body into [`Self::fields`]: the server buffers it, and
    /// `post()` reads it exactly as it reads a urlencoded form.
    ///
    /// **The bound is checked before the copy**, as `Core\Request::body`'s is:
    /// a chunk that would carry the total past [`Self::cap`] is refused while
    /// it is still a span of the wire buffer, so what this holds never exceeds
    /// the number it was given.
    ///
    /// **The field's name counts too**, before any of its value. A name is
    /// kept as long as the value is, so a body of many fields with long names
    /// and empty values is held to the same number.
    ///
    /// **The request's memory limit is asked too**, before the value grows and
    /// before the list of fields does. The ask for the list also stops a body
    /// of many long names, because each name is counted by then.
    fn buffer(&mut self, body: &mut dyn RequestBody, name: Vec<u8>) -> Result<(), Box<str>> {
        self.state = State::Opening;
        self.charge(name.len())?;
        let room = if self.fields.len() == self.fields.capacity() {
            self.fields.capacity().saturating_mul(2).max(4)
        } else {
            1
        };
        if !nvs_runtime::budget::affords(room.saturating_mul(size_of::<(Vec<u8>, Vec<u8>)>())) {
            return Err(self.no_room());
        }
        let mut value = Vec::new();
        while let Some(span) = self.chunk(body)? {
            self.charge(span.len())?;
            if crate::regex::grow_bytes(&mut value, span.len(), WALK).is_err() {
                return Err(self.no_room());
            }
            value.extend_from_slice(&self.buf[span]);
        }
        self.fields.push((name, value));
        Ok(())
    }

    /// Adds `bytes` to [`Self::buffered`], or refuses them where the total
    /// would pass [`Self::cap`].
    fn charge(&mut self, bytes: usize) -> Result<(), Box<str>> {
        if self.buffered.saturating_add(bytes) > self.cap {
            return Err(format!(
                "this body's form fields hold more than `[limits] request_body` ({} bytes)",
                self.cap
            )
            .into());
        }
        self.buffered += bytes;
        Ok(())
    }

    /// The first real delimiter at or after `from`, reading the bytes between as
    /// body.
    ///
    /// A delimiter is only a delimiter where RFC 2046 says so — `--` or a line
    /// ending has to follow it — so a body carrying `CRLF--boundary` inside a
    /// longer token keeps those bytes rather than ending at them. Getting this
    /// wrong truncates an upload whose content happens to quote its own
    /// boundary, which is the one corruption a client cannot detect from the
    /// outside.
    ///
    /// The search is a byte scan for the delimiter's own lead rather than a
    /// substring search: the delimiter is short, the body is not, and a
    /// window-by-window comparison would be the body's length times the
    /// boundary's.
    fn scan(&self, from: usize) -> Result<Scan, Box<str>> {
        let mut i = from;
        while let Some(off) = self.buf[i..].iter().position(|&byte| byte == b'\r') {
            let start = i + off;
            match self.delimiter_at(start)? {
                None => return Ok(Scan::More(start)),
                Some(true) => return Ok(Scan::Ends(start)),
                Some(false) => i = start + 1,
            }
        }
        Ok(Scan::More(self.buf.len()))
    }

    /// Whether a real delimiter begins at `start`, or `None` where not enough
    /// has arrived to tell.
    fn delimiter_at(&self, start: usize) -> Result<Option<bool>, Box<str>> {
        let rest = &self.buf[start..];
        if rest.len() < self.delimiter.len() {
            return Ok(if self.delimiter.starts_with(rest) {
                None
            } else {
                Some(false)
            });
        }
        if !rest.starts_with(&self.delimiter) {
            return Ok(Some(false));
        }
        Ok(match self.follows(start + self.delimiter.len())? {
            Follow::Need => None,
            Follow::Closed | Follow::Next(_) => Some(true),
            Follow::Body => Some(false),
        })
    }

    /// Classifies the bytes at `after`, which is one past a delimiter's end.
    fn follows(&self, after: usize) -> Result<Follow, Box<str>> {
        match self.buf.get(after) {
            None => return Ok(Follow::Need),
            Some(b'-') => {
                return Ok(match self.buf.get(after + 1) {
                    None => Follow::Need,
                    Some(b'-') => Follow::Closed,
                    Some(_) => Follow::Body,
                });
            }
            Some(_) => {}
        }
        let mut i = after;
        while let Some(b' ' | b'\t') = self.buf.get(i) {
            i += 1;
            if i - after > PADDING {
                return Err(
                    format!("a boundary carries more than {PADDING} bytes of padding").into(),
                );
            }
        }
        Ok(match (self.buf.get(i), self.buf.get(i + 1)) {
            (None, _) | (Some(b'\r'), None) => Follow::Need,
            (Some(b'\r'), Some(b'\n')) => Follow::Next(i + 2 - after),
            _ => Follow::Body,
        })
    }

    /// Pulls one chunk off the supplier, answering `false` at the end of the
    /// body.
    ///
    /// **This compacts**, dropping everything before the cursor, which is what
    /// keeps the buffer O(one chunk) over a body of any size — and what makes
    /// every index taken before a call to it stale afterwards.
    fn fill(&mut self, body: &mut dyn RequestBody) -> Result<bool, Box<str>> {
        if self.ended {
            return Ok(false);
        }
        let pulled = body.next_chunk().inspect_err(|_| {
            // The one place a failure is known to be the supplier's rather than
            // the body's, which is what [`Self::from_the_wire`] exists to carry
            // out to a member that has to pick a `catch` name.
            self.from_the_wire = true;
        })?;
        let Some(chunk) = pulled else {
            self.ended = true;
            return Ok(false);
        };
        // One step per KiB, and one for the pull itself, so a body of small
        // pieces is polled as often as one of large pieces.
        for _ in 0..=chunk.len() / 1024 {
            if self.deadline.stopped() {
                self.out_of_time = true;
                return Err("the request's time limit passed while its body was read".into());
            }
        }
        if self.at > 0 {
            self.buf.drain(..self.at);
            self.at = 0;
        }
        self.buf.extend_from_slice(chunk);
        self.peak = self.peak.max(self.buf.len());
        Ok(true)
    }
}

/// Whether `content_type` declares a `multipart/form-data` body at all — the
/// question that comes *before* [`boundary_of`]'s.
///
/// The two are apart because the answers are different facts for the member
/// asking them. A request that is not multipart carries no file parts, and
/// `Core\Request::files()` walks it empty rather than refusing it: "this
/// request sent no files" is exactly true of a `GET`, and a throw there would
/// make every handler write the content-type check the runtime has already
/// done. A request that *says* it is multipart and then does not say how is
/// `rule:errors/ambiguous-input-refused`'s ambiguity and is refused. One `Err` covering both would have
/// forced `files()` to choose between refusing every `GET` and swallowing a
/// body whose boundary it could not find.
pub(crate) fn is_multipart(content_type: &[u8]) -> bool {
    media_type(content_type).eq_ignore_ascii_case(b"multipart/form-data")
}

/// The `boundary` a `Content-Type` declares, checked against RFC 2046's own
/// grammar for one.
///
/// # Errors
///
/// A header that is not `multipart/form-data`, declares no boundary, declares
/// two, or declares one no conforming sender would have written. A boundary is
/// the one token this parse trusts to appear inside a body, so a repaired one
/// would be a truncation rule chosen by the peer.
pub(crate) fn boundary_of(content_type: &[u8]) -> Result<Vec<u8>, Box<str>> {
    if !is_multipart(content_type) {
        return Err("the request body is not `multipart/form-data`".into());
    }
    let boundary = parameter(content_type, b"boundary")?
        .ok_or_else(|| Box::<str>::from("the `Content-Type` declared no `boundary`"))?;
    // RFC 2046: 1 to 70 characters from a closed set, and never a trailing
    // space, which no sender can round-trip through a header anyway.
    if boundary.is_empty() || boundary.len() > 70 {
        return Err("the `boundary` is not between 1 and 70 characters".into());
    }
    if boundary.ends_with(b" ") {
        return Err("the `boundary` ends with a space".into());
    }
    if !boundary.iter().all(|&byte| is_bchar(byte)) {
        return Err("the `boundary` carries a character RFC 2046 does not allow".into());
    }
    Ok(boundary)
}

/// One header block's lines, read as the file-or-field question.
/// The refusal of a header block over [`PART_HEADERS`].
fn over_part_headers() -> Box<str> {
    format!("a part's headers hold more than {PART_HEADERS} bytes").into()
}

fn head_of(lines: &[u8]) -> Result<Head, Box<str>> {
    let mut disposition: Option<&[u8]> = None;
    let mut content_type: Option<&[u8]> = None;
    let mut rest = lines;
    while !rest.is_empty() {
        let (line, tail) = match find(rest, b"\r\n") {
            Some(at) => (&rest[..at], &rest[at + 2..]),
            None => (rest, &rest[rest.len()..]),
        };
        rest = tail;
        let colon = line
            .iter()
            .position(|&byte| byte == b':')
            .ok_or_else(|| Box::<str>::from("a part's header line carries no `:`"))?;
        let name = &line[..colon];
        // An empty name, a name with a space in it, or a line beginning with
        // whitespace — RFC 5322's obsolete folding — are all the same refusal:
        // two readers would disagree about where the header ends.
        if name.is_empty() || name.iter().any(u8::is_ascii_whitespace) {
            return Err("a part's header line does not begin with a field name".into());
        }
        if line.contains(&b'\n') {
            return Err("a part's header line carries a bare line feed".into());
        }
        let value = trim(&line[colon + 1..]);
        let seen = if name.eq_ignore_ascii_case(b"content-disposition") {
            &mut disposition
        } else if name.eq_ignore_ascii_case(b"content-type") {
            &mut content_type
        } else {
            continue;
        };
        if seen.is_some() {
            return Err("a part declares one of its headers twice".into());
        }
        *seen = Some(value);
    }
    let disposition =
        disposition.ok_or_else(|| Box::<str>::from("a part declared no `Content-Disposition`"))?;
    if !media_type(disposition).eq_ignore_ascii_case(b"form-data") {
        return Err("a part's `Content-Disposition` is not `form-data`".into());
    }
    let name = parameter(disposition, b"name")?
        .ok_or_else(|| Box::<str>::from("a part's `Content-Disposition` declared no `name`"))?;
    // `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`: a part is a
    // file part iff `filename` is there, which is RFC 7578's own distinction.
    // RFC 5987's `filename*` is deliberately not a second one — inventing a rule
    // the senders do not share is what that rule refuses.
    Ok(match parameter(disposition, b"filename")? {
        Some(filename) => Head::File(PartHead {
            name,
            filename,
            content_type: content_type.map(<[u8]>::to_vec),
        }),
        None => Head::Field(name),
    })
}

/// The media type a header opens with: everything before its first parameter.
fn media_type(header: &[u8]) -> &[u8] {
    match header.iter().position(|&byte| byte == b';') {
        Some(at) => trim(&header[..at]),
        None => trim(header),
    }
}

/// The value of the `; want=…` parameter of `header`, unquoted.
///
/// # Errors
///
/// A parameter with no value, an unterminated quoted value, or `want` declared
/// twice — the last because two values for one name is precisely the ambiguity
/// a reader would otherwise resolve by picking, and the two readers that pick
/// differently is the whole of a smuggling bug.
fn parameter(header: &[u8], want: &[u8]) -> Result<Option<Vec<u8>>, Box<str>> {
    let Some(at) = header.iter().position(|&byte| byte == b';') else {
        return Ok(None);
    };
    let mut found: Option<Vec<u8>> = None;
    let mut rest = &header[at + 1..];
    loop {
        let (name, value, tail) = split_parameter(rest)?;
        if !name.is_empty() && name.eq_ignore_ascii_case(want) {
            if found.is_some() {
                return Err(format!(
                    "`{}` is declared twice in one header",
                    String::from_utf8_lossy(want)
                )
                .into());
            }
            found = Some(value);
        }
        match tail {
            None => break,
            Some(tail) => rest = tail,
        }
    }
    Ok(found)
}

/// One parameter read off a header: its name, its value with the quoting
/// undone, and whatever follows the `;` that ended it.
type Parameter<'a> = (&'a [u8], Vec<u8>, Option<&'a [u8]>);

/// One `name=value` parameter off the front of `rest`, and what follows its
/// `;`.
fn split_parameter(rest: &[u8]) -> Result<Parameter<'_>, Box<str>> {
    let rest = trim_start(rest);
    if rest.is_empty() {
        return Ok((&[], Vec::new(), None));
    }
    let stop = rest
        .iter()
        .position(|&byte| byte == b'=' || byte == b';')
        .filter(|&at| rest[at] == b'=')
        .ok_or_else(|| Box::<str>::from("a header parameter carries no value"))?;
    let name = trim(&rest[..stop]);
    let after = trim_start(&rest[stop + 1..]);
    if after.first() != Some(&b'"') {
        let (value, tail) = match after.iter().position(|&byte| byte == b';') {
            Some(at) => (&after[..at], Some(&after[at + 1..])),
            None => (after, None),
        };
        return Ok((name, trim(value).to_vec(), tail));
    }
    // RFC 2045's quoted string, where a backslash quotes the byte after it —
    // which is how a filename carrying a quote or a semicolon arrives.
    let mut value = Vec::new();
    let mut i = 1;
    loop {
        match after.get(i) {
            None => return Err("a quoted header parameter has no closing quote".into()),
            Some(b'"') => {
                i += 1;
                break;
            }
            Some(b'\\') => {
                let quoted = after
                    .get(i + 1)
                    .ok_or_else(|| Box::<str>::from("a quoted header parameter ends in a `\\`"))?;
                value.push(*quoted);
                i += 2;
            }
            Some(byte) => {
                value.push(*byte);
                i += 1;
            }
        }
    }
    let tail = trim_start(&after[i..]);
    match tail.first() {
        None => Ok((name, value, None)),
        Some(b';') => Ok((name, value, Some(&tail[1..]))),
        Some(_) => Err("a quoted header parameter is followed by something other than `;`".into()),
    }
}

/// Whether `byte` is RFC 2046's `bchars`.
fn is_bchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&byte)
}

/// `bytes` without its leading spaces and tabs.
fn trim_start(bytes: &[u8]) -> &[u8] {
    let at = bytes
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t'))
        .unwrap_or(bytes.len());
    &bytes[at..]
}

/// `bytes` without its leading or trailing spaces and tabs.
fn trim(bytes: &[u8]) -> &[u8] {
    let bytes = trim_start(bytes);
    let end = bytes
        .iter()
        .rposition(|byte| !matches!(byte, b' ' | b'\t'))
        .map_or(0, |at| at + 1);
    &bytes[..end]
}

/// The first index at which `needle` occurs in `hay`.
///
/// The needles here are two and four bytes long and the haystacks are one header
/// block, so the obvious walk is the right one; the body scan, which is neither,
/// is [`Multipart::scan`] instead.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&at| hay[at..].starts_with(needle))
}

#[cfg(test)]
mod tests {
    use super::{Failure, Multipart, PART_HEADERS, PartHead, boundary_of};
    use nvs_runtime::RequestBody;

    /// The `[limits] request_body` every parse here is given.
    const REQUEST_BODY: usize = 1024 * 1024;

    /// The `[limits] max_multipart_parts` every parse here is given.
    const PARTS: usize = nvs_config::defaults::LIMITS_MAX_MULTIPART_PARTS;

    /// A [`RequestBody`] handing one body out in fixed-size pieces, because a
    /// chunk boundary is the wire's and means nothing: every parse below has to
    /// answer the same thing at every piece size.
    struct Wire {
        body: Vec<u8>,
        at: usize,
        piece: usize,
    }

    impl Wire {
        fn new(body: &[u8], piece: usize) -> Self {
            Self {
                body: body.to_vec(),
                at: 0,
                piece,
            }
        }
    }

    impl RequestBody for Wire {
        fn next_chunk(&mut self) -> Result<Option<&[u8]>, Box<str>> {
            if self.at >= self.body.len() {
                return Ok(None);
            }
            let end = (self.at + self.piece).min(self.body.len());
            let span = self.at..end;
            self.at = end;
            Ok(Some(&self.body[span]))
        }
    }

    /// A deadline that has not passed and never will: its context is gone.
    fn unbounded() -> nvs_runtime::DeadlineBatch {
        nvs_runtime::DeadlineBatch::new(&nvs_runtime::Ctx::buffered())
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: a drain over a large
    /// body polls the deadline as it pulls. Under a passed deadline the walk
    /// fails as [`Failure::Deadline`], and every later call fails the same way.
    #[test]
    #[cfg_attr(miri, ignore = "walks a 1 MiB body, which Miri runs for minutes")]
    fn a_walk_past_its_deadline_fails_and_stays_failed() {
        let content = "a".repeat(1024 * 1024);
        let wire = body(&[("upload", Some("f.bin"), content.as_str())]);
        let ctx = nvs_runtime::Ctx::buffered();
        ctx.expire_deadline();
        let mut parse = Multipart::new(
            b"bnd",
            REQUEST_BODY,
            PARTS,
            nvs_runtime::DeadlineBatch::new(&ctx),
        );
        let mut supplier = Wire::new(&wire, 64 * 1024);
        let first = parse
            .drain(&mut supplier)
            .expect_err("a 1 MiB walk reads the deadline at least once");
        assert_eq!(parse.failure(), Failure::Deadline);
        assert_eq!(parse.next_part(&mut supplier), Err(first));
        assert_eq!(parse.failure(), Failure::Deadline);

        // The same body under a deadline that has not passed walks to its end.
        let (read, _) = walk(&wire, 64 * 1024).expect("the body parses in time");
        assert_eq!(read.len(), 1);
    }

    /// A body over `--bnd`, one entry per part: a name, the file name it claims
    /// where it is a file part, and its content.
    fn body(parts: &[(&str, Option<&str>, &str)]) -> Vec<u8> {
        let mut wire = Vec::new();
        for (name, filename, content) in parts {
            wire.extend_from_slice(b"--bnd\r\nContent-Disposition: form-data; name=\"");
            wire.extend_from_slice(name.as_bytes());
            wire.push(b'"');
            if let Some(filename) = filename {
                wire.extend_from_slice(b"; filename=\"");
                wire.extend_from_slice(filename.as_bytes());
                wire.push(b'"');
            }
            wire.extend_from_slice(b"\r\n\r\n");
            wire.extend_from_slice(content.as_bytes());
            wire.extend_from_slice(b"\r\n");
        }
        wire.extend_from_slice(b"--bnd--\r\n");
        wire
    }

    /// Every file part of a body, read whole, beside the parse that read them —
    /// which is where the field parts went.
    type Walked = (Vec<(PartHead, Vec<u8>)>, Multipart);

    /// Every file part of `wire`, read whole, at the given piece size.
    fn walk(wire: &[u8], piece: usize) -> Result<Walked, Box<str>> {
        walk_under(wire, piece, REQUEST_BODY)
    }

    /// [`walk`], with `bound` as the `[limits] request_body` the parse is given.
    fn walk_under(wire: &[u8], piece: usize, bound: usize) -> Result<Walked, Box<str>> {
        walk_parse(
            wire,
            piece,
            Multipart::new(b"bnd", bound, PARTS, unbounded()),
        )
    }

    /// [`walk`], with `parse` as the parse that reads the body.
    fn walk_parse(wire: &[u8], piece: usize, mut parse: Multipart) -> Result<Walked, Box<str>> {
        let mut supplier = Wire::new(wire, piece);
        let mut read = Vec::new();
        while let Some(head) = parse.next_part(&mut supplier)? {
            let mut content = Vec::new();
            while let Some(chunk) = parse.next_chunk(&mut supplier)? {
                content.extend_from_slice(chunk);
            }
            read.push((head, content));
        }
        Ok((read, parse))
    }

    /// `rule:http-server/a-part-is-a-file-iff-it-carries-a-filename`: `filename` is the whole distinction, so the same part
    /// shape answers as a file or as a form field depending on one parameter —
    /// and the fields go where `post()` will read them rather than to the
    /// caller.
    #[test]
    fn a_part_is_a_file_part_iff_content_disposition_carries_a_filename() {
        let wire = body(&[
            ("title", None, "a report"),
            ("upload", Some("report.pdf"), "%PDF-1.7"),
            ("tags", None, "one"),
        ]);
        let (read, parse) = walk(&wire, 7).expect("the body parses");
        assert_eq!(read.len(), 1, "only the part claiming a filename is a file");
        assert_eq!(read[0].0.name, b"upload");
        assert_eq!(read[0].0.filename, b"report.pdf");
        assert_eq!(read[0].1, b"%PDF-1.7");
        let fields: Vec<_> = parse
            .fields()
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        assert_eq!(
            fields,
            vec![
                (b"title".to_vec(), b"a report".to_vec()),
                (b"tags".to_vec(), b"one".to_vec()),
            ],
            "the two field parts are buffered in arrival order"
        );
    }

    /// A chunk boundary is the wire's and means nothing: the same body pulled
    /// one byte at a time and in one piece has to answer identically.
    ///
    /// Asserted as an invariance over the whole sweep rather than at one size,
    /// because a parse that assumes a delimiter arrives whole is right at every
    /// size but the ones that split it.
    #[test]
    fn a_part_is_read_across_whatever_chunk_boundaries_the_wire_chose() {
        let wire = body(&[
            ("title", None, "a report"),
            ("upload", Some("report.pdf"), "0123456789abcdef"),
        ]);
        let (want, _) = walk(&wire, wire.len()).expect("the body parses in one piece");
        for piece in [1, 2, 3, 5, 8, 13, 64, 4096] {
            let (read, parse) = walk(&wire, piece).unwrap_or_else(|why| {
                panic!("the body parses at {piece} bytes a chunk: {why}");
            });
            assert_eq!(read, want, "at {piece} bytes a chunk");
            assert_eq!(parse.fields()[0].1, b"a report", "at {piece} bytes a chunk");
        }
    }

    /// An empty part may end at the blank line after its headers, because RFC
    /// 2046 makes a body optional and that line's `CRLF` then begins the
    /// delimiter. A browser writes one more `CRLF` for an empty file, and both
    /// forms answer the same parts: the empty file, and the field after it.
    ///
    /// The first form once read the next part as the empty file's content, so
    /// the field after it reached no `post()`. A proxy reading the body the
    /// RFC's way would have seen that field and this server would not.
    #[test]
    fn an_empty_part_ends_at_the_delimiter_on_its_own_blank_line() {
        let head = b"--bnd\r\nContent-Disposition: form-data; name=\"empty\"; filename=\"\"\r\n";
        let tail =
            b"--bnd\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nafter\r\n--bnd--\r\n";
        for blank in [&b"\r\n"[..], b"\r\n\r\n"] {
            let mut wire = head.to_vec();
            wire.extend_from_slice(blank);
            wire.extend_from_slice(tail);
            for piece in [1, 2, 3, 5, 8, 64, 4096] {
                let (read, parse) = walk(&wire, piece).unwrap_or_else(|why| {
                    panic!("the body parses at {piece} bytes a chunk: {why}");
                });
                assert_eq!(read.len(), 1, "at {piece} bytes a chunk");
                assert_eq!(read[0].0.name, b"empty");
                assert_eq!(read[0].1, b"", "the empty file stays empty at {piece}");
                assert_eq!(
                    parse.fields(),
                    [(b"note".to_vec(), b"after".to_vec())],
                    "the field after it is buffered at {piece}"
                );
            }
        }
    }

    /// A part whose content quotes its own boundary keeps those bytes: RFC 2046
    /// ends a part at a delimiter only where `--` or a line ending follows it.
    ///
    /// The failure this pins is silent — the part would be handed over
    /// truncated, and nothing downstream could tell.
    #[test]
    fn a_delimiter_the_bytes_only_look_like_stays_inside_the_part() {
        let content = "before\r\n--bndish\r\nafter\r\n--bn\r\nend";
        let wire = body(&[("upload", Some("f.bin"), content)]);
        for piece in [1, 4, 9, 4096] {
            let (read, _) = walk(&wire, piece).unwrap_or_else(|why| {
                panic!("the body parses at {piece} bytes a chunk: {why}");
            });
            assert_eq!(read.len(), 1);
            assert_eq!(
                read[0].1,
                content.as_bytes(),
                "the part kept its whole content at {piece} bytes a chunk"
            );
        }
    }

    /// `rule:http-server/an-upload-is-received-only-through-files`: advancing past a part nobody consumed drains it, so
    /// ignoring an upload is not touching it rather than a call.
    #[test]
    fn advancing_past_an_unconsumed_part_drains_it() {
        let wire = body(&[
            ("a", Some("a.bin"), "first"),
            ("b", Some("b.bin"), "second"),
            ("c", Some("c.bin"), "third"),
        ]);
        let mut supplier = Wire::new(&wire, 3);
        let mut parse = Multipart::new(b"bnd", REQUEST_BODY, PARTS, unbounded());
        let mut names = Vec::new();
        while let Some(head) = parse.next_part(&mut supplier).expect("the body parses") {
            names.push(head.filename);
        }
        assert_eq!(
            names,
            vec![b"a.bin".to_vec(), b"b.bin".into(), b"c.bin".into()]
        );
    }

    /// `rule:errors/multipart-part-count`'s part count, asserted on both sides: the cap is a cap only
    /// if the last accepted body and the first refused one are one part apart. The cap is the
    /// parse's argument, so a small one tests the same code the default does.
    #[test]
    fn the_part_count_cap_is_asserted_at_the_last_accepted_and_the_first_refused() {
        let cap = 12;
        for (parts, accepted) in [(cap, true), (cap + 1, false)] {
            let rows: Vec<_> = (0..parts).map(|_| ("f", None, "x")).collect();
            let wire = body(&rows);
            let walked = walk_parse(
                &wire,
                7,
                Multipart::new(b"bnd", REQUEST_BODY, cap, unbounded()),
            );
            assert_eq!(
                walked.is_ok(),
                accepted,
                "a body of {parts} parts against a cap of {cap}"
            );
        }
    }

    /// A part's header lines may hold [`PART_HEADERS`] bytes, and one byte
    /// more is refused. Both hold a byte at a time and with the whole block
    /// in one wire chunk. The parse has no `unsafe` code, so Miri has nothing
    /// to check here, and four 16 KiB blocks run past CI's 300 s bound under it
    /// even in 61-byte pieces.
    #[cfg_attr(
        miri,
        ignore = "four 16 KiB header blocks take more than 300 s under Miri, and the parse has \
                  no unsafe code"
    )]
    #[test]
    fn a_part_header_block_one_byte_over_its_limit_is_refused() {
        const SMALL: usize = 1;
        let start = b"Content-Disposition: form-data; name=\"f\"\r\nX-Pad: ";
        let with_lines = |bytes: usize| {
            let mut wire = b"--bnd\r\n".to_vec();
            wire.extend_from_slice(start);
            wire.resize(wire.len() + bytes - start.len(), b'x');
            wire.extend_from_slice(b"\r\n\r\nv\r\n--bnd--\r\n");
            wire
        };
        for piece in [SMALL, 64 * 1024] {
            let (_, parse) = walk(&with_lines(PART_HEADERS), piece).unwrap_or_else(|err| {
                panic!("a block at the limit, in {piece}-byte pieces: {err}")
            });
            assert_eq!(parse.fields().len(), 1);
            let refused = walk(&with_lines(PART_HEADERS + 1), piece)
                .err()
                .map(|err| err.to_string());
            assert_eq!(
                refused.as_deref(),
                Some(format!("a part's headers hold more than {PART_HEADERS} bytes").as_str()),
                "a block one byte over the limit, in {piece}-byte pieces"
            );
        }
    }

    /// A header block that arrives a byte at a time is searched in linear time. Each search
    /// starts three bytes before the last one stopped, so each byte is looked at four times at
    /// most. A search from the block's start after every byte would look at each byte once per
    /// byte after it.
    #[cfg_attr(
        miri,
        ignore = "the case is a thousand parts read a byte at a time, which takes minutes under \
                  Miri"
    )]
    #[test]
    fn a_thousand_header_blocks_in_one_byte_chunks_are_each_searched_in_linear_time() {
        // Each part's headers are as large as one part may have.
        let padding = "x".repeat(PART_HEADERS - 64);
        let mut wire = Vec::new();
        for _ in 0..PARTS {
            wire.extend_from_slice(
                b"--bnd\r\nContent-Disposition: form-data; name=\"f\"\r\nX-Pad: ",
            );
            wire.extend_from_slice(padding.as_bytes());
            wire.extend_from_slice(b"\r\n\r\nv\r\n");
        }
        wire.extend_from_slice(b"--bnd--\r\n");
        let (_, parse) = walk(&wire, 1).expect("a thousand parts at the size limit parse");
        assert_eq!(parse.fields().len(), PARTS);
        assert!(
            parse.searched <= 4 * wire.len(),
            "the header search looked at {} bytes of a {}-byte body",
            parse.searched,
            wire.len()
        );
    }

    /// The first error a walk meets is returned by every later call, so a program that caught
    /// the throw never reads the fields that arrived before it.
    #[test]
    fn a_walk_that_failed_returns_the_same_error_to_every_later_call() {
        let rows: Vec<_> = (0..3).map(|_| ("f", None, "x")).collect();
        let wire = body(&rows);
        let mut supplier = Wire::new(&wire, 5);
        let mut parse = Multipart::new(b"bnd", REQUEST_BODY, 2, unbounded());
        let first = parse
            .drain(&mut supplier)
            .expect_err("a third part is over the cap");
        assert_eq!(parse.drain(&mut supplier), Err(first.clone()));
        assert_eq!(parse.next_part(&mut supplier), Err(first.clone()));
        assert_eq!(parse.next_chunk(&mut supplier), Err(first));
    }

    /// Buffered form fields are bytes parsed into memory, so they are charged
    /// against the same number `Core\Request::body` is — and the check is made
    /// before the copy, which is what makes it a bound rather than a report.
    #[test]
    fn a_field_part_is_buffered_against_the_in_memory_bound() {
        // The parse is given its bound, so a small one tests the same check.
        // The field spans four pieces, so the bound is checked across reads.
        let (bound, piece) = (16 * 1024, 4 * 1024);
        // The name `note` counts against the bound beside the value.
        let held = "x".repeat(bound - 4);
        let wire = body(&[("note", None, &held)]);
        let (read, parse) =
            walk_under(&wire, piece, bound).expect("a field at the bound is buffered");
        assert!(read.is_empty());
        assert_eq!(parse.fields()[0].1.len(), bound - 4);

        let over = "x".repeat(bound - 3);
        let wire = body(&[("note", None, &over)]);
        assert!(
            walk_under(&wire, piece, bound).is_err(),
            "one byte past the bound is refused"
        );
    }

    /// A field's name is buffered as its value is, so it counts against the
    /// same bound. Many fields with long names and empty values are refused
    /// once their names pass it.
    #[test]
    fn a_field_name_counts_against_the_in_memory_bound() {
        let bound = 4 * 1024;
        let name = "n".repeat(1024);
        let rows: Vec<_> = (0..4).map(|_| (name.as_str(), None, "")).collect();
        let (_, parse) = walk_under(&body(&rows), 512, bound)
            .expect("four names of a quarter of the bound each are buffered");
        assert_eq!(parse.fields().len(), 4);

        let rows: Vec<_> = (0..5).map(|_| (name.as_str(), None, "")).collect();
        assert!(
            walk_under(&body(&rows), 512, bound).is_err(),
            "a fifth name passes the bound with no value at all"
        );
    }

    /// A body that stops anywhere but after its closing delimiter is refused
    /// rather than reported as a short read, which is the whole of `rule:errors/ambiguous-input-refused`
    /// applied to a transfer that did not finish.
    ///
    /// Both sides, because the cut that is *not* a truncation is one byte from
    /// the ones that are: RFC 2046's epilogue follows the closing delimiter and
    /// is never read, so a body ending at `--bnd--` arrived whole while one
    /// ending at `--bnd-` did not.
    #[test]
    fn a_body_that_does_not_end_at_its_closing_boundary_is_refused() {
        let whole = body(&[("upload", Some("f.bin"), "0123456789")]);
        assert!(
            walk(&whole[..whole.len() - 2], 5).is_ok(),
            "a closing delimiter with no epilogue after it ends the body"
        );
        for cut in [
            whole.len() - 3,
            whole.len() - 4,
            whole.len() - 12,
            whole.len() / 2,
            8,
        ] {
            assert!(
                walk(&whole[..cut], 5).is_err(),
                "a body cut at {cut} of {} bytes is refused",
                whole.len()
            );
        }
        assert!(walk(b"nothing like a multipart body", 5).is_err());
    }

    /// A part that does not say what it is, in each of the ways it can fail to,
    /// is refused rather than guessed at.
    #[test]
    fn a_part_that_declares_nothing_usable_is_refused() {
        for block in [
            "\r\n",
            "Content-Disposition: form-data\r\n\r\n",
            "Content-Disposition: attachment; name=\"a\"\r\n\r\n",
            "Content-Disposition form-data; name=\"a\"\r\n\r\n",
            " Content-Disposition: form-data; name=\"a\"\r\n\r\n",
            "Content-Disposition: form-data; name=\"a\r\n\r\n",
            "Content-Disposition: form-data; name=\"a\"; name=\"b\"\r\n\r\n",
            "Content-Disposition: form-data; name\r\n\r\n",
        ] {
            let mut wire = Vec::from("--bnd\r\n");
            wire.extend_from_slice(block.as_bytes());
            wire.extend_from_slice(b"body\r\n--bnd--\r\n");
            assert!(
                walk(&wire, 4096).is_err(),
                "a part opening with {block:?} is refused"
            );
        }
    }

    /// RFC 2046's own grammar for a boundary, and the four ways a header can
    /// fail to carry one.
    #[test]
    fn a_boundary_is_read_off_content_type_and_a_malformed_one_is_refused() {
        assert_eq!(
            boundary_of(b"multipart/form-data; boundary=abc").expect("a plain boundary"),
            b"abc"
        );
        assert_eq!(
            boundary_of(b"MULTIPART/FORM-DATA ; BOUNDARY=\"a b\"").expect("a quoted boundary"),
            b"a b"
        );
        assert_eq!(
            boundary_of(b"multipart/form-data; charset=utf-8; boundary=abc")
                .expect("a boundary after another parameter"),
            b"abc"
        );
        let long = format!("multipart/form-data; boundary={}", "x".repeat(71));
        for header in [
            "application/json",
            "multipart/form-data",
            "multipart/form-data; boundary=",
            "multipart/form-data; boundary=a; boundary=b",
            "multipart/form-data; boundary=\"abc",
            "multipart/form-data; boundary=a\"b",
            &long,
        ] {
            assert!(
                boundary_of(header.as_bytes()).is_err(),
                "`{header}` declares no usable boundary"
            );
        }
    }

    /// A quoted `filename` carrying the two bytes that would otherwise end it,
    /// which is the case the quoted-string escape exists for.
    #[test]
    fn a_quoted_filename_may_carry_a_semicolon_and_a_quote() {
        let wire = concat!(
            "--bnd\r\n",
            "Content-Disposition: form-data; name=\"f\"; filename=\"a;b\\\"c.txt\"\r\n",
            "Content-Type: text/plain\r\n",
            "\r\n",
            "held\r\n",
            "--bnd--\r\n"
        );
        let (read, _) = walk(wire.as_bytes(), 6).expect("the body parses");
        assert_eq!(read[0].0.filename, b"a;b\"c.txt");
        assert_eq!(read[0].0.content_type.as_deref(), Some(&b"text/plain"[..]));
    }
}
