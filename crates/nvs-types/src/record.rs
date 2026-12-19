//! The codec of a file's check output: [`FileOutput::encode`] writes it with
//! no process's ids in it, and [`FileOutput::decode`] reads it into another
//! process's interner (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! # The format
//!
//! ```text
//! record = FORMAT: u32 | types: u32 | ty* | output
//! ```
//!
//! Every integer is little-endian, and a `usize` is written as a `u64`. A
//! length is a `u32`. Each value is written field by field, in the order its
//! type declares them, and an enum writes its variant's tag first.
//!
//! **A type is written as its structure.** The record opens with every type
//! the output names, each once, children before parents. A [`TypeId`] in the
//! output is its index in that list. The decoder interns each type into the
//! reading process's interner in that order, so a child's id is known before
//! its parent is interned. A union and an intersection are made again with
//! [`TypeInterner::make_union`] and [`TypeInterner::make_intersection`],
//! because their members are ordered by id, and the ids are new.
//!
//! **A stored output is written in three parts** ([`FileOutput::encode_parts`]), each a record
//! of this format. The first is what the file's check looked up and failed to find
//! (`nvs_hir::Uses`), which is all a caller reads to compare the file's reads. The second is
//! every other field, with the expression table's program rows: what a pass over the whole
//! program, another file's lowering or the runtime reads by a class label or by iterating it.
//! The third is the table's per-span facts, which the lowering of the file the span is in looks
//! up (`ExprTypeTable::put_facts` names each). A caller decodes the second and third only for a
//! file whose reads did not move, so a file it checks again costs no decode of its expression
//! table. Each part is its own record, so a later caller can skip the facts of a file it does
//! not lower.
//!
//! **A file is named by its index in a list the caller gives.** Each
//! [`Span`] and [`SourceId`] is written as that index and its offsets. The
//! caller writes the files' paths beside the record, and gives the reading
//! process's ids in the same order. A span in a file not on the list fails
//! the encode.
//!
//! **A `&'static str` is written as its text** and read back from the closed
//! list of texts a check output can hold (`static_text`). A diagnostic code
//! is read back from [`nvs_diagnostics::code::ALL`]. A text not on its list
//! fails the decode.
//!
//! # Decision: every field is written by an exhaustive destructuring
//!
//! `codec_struct!`, `codec_tuple!` and `codec_enum!` write a type's
//! codec from the list of its fields or variants. The list is a pattern with
//! no `..`, so a field or variant added to the type does not compile until
//! the list names it. No contributor has to remember the codec. A type with
//! private fields invokes the macro in its own module.
//!
//! **Another crate writes its own types' codecs with the same parts.**
//! [`Codec`], [`Writer`], [`Reader`] and the three macros are public and
//! hidden from the docs, so `nvs-ir` writes a file's lowered part with
//! [`encode_with`] and [`decode_with`], under this module's format and checks.
//!
//! **[`FORMAT`] moves with every change to a type the codec writes**: a new
//! field, a removed one, a new variant or a changed tag. The store's header
//! carries the build's hash too, so a record written by another build is
//! never read. The format number guards a build that changed a type and kept
//! its hash.
//!
//! # A record that does not decode is a miss
//!
//! [`FileOutput::decode`] returns `None` for a wrong format number, a short
//! or long buffer, a tag or a text it does not know, a file index outside the
//! list, and an expression id outside its table. It never panics on its
//! input. The caller checks the file again
//! (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`).
//!
//! # What it costs
//!
//! Encoding: one pass over the output, one hash-map entry per distinct type
//! and per file, and a buffer about the size of the output in memory.
//! Decoding: one pass over the buffer, one intern per distinct type, and the
//! output itself. Nothing is kept after the call.

use std::collections::BTreeSet;
use std::hash::Hash;
use std::sync::Arc;

use nvs_diagnostics::{SourceId, Span};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::partial::FileOutput;
use crate::ty::{Ty, TypeId, TypeInterner};

/// The version of the record's format. It moves with every change to a type
/// the codec writes.
pub const FORMAT: u32 = 23;

/// A check output's record in its three parts ([`FileOutput::encode_parts`]), each a record of
/// this format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parts {
    /// What the file's check looked up and failed to find.
    pub uses: Vec<u8>,
    /// Every other field, with the expression table's program rows.
    pub output: Vec<u8>,
    /// The expression table's per-span facts.
    pub facts: Vec<u8>,
}

/// A value the record can hold.
#[doc(hidden)]
pub trait Codec: Sized {
    /// Writes the value.
    fn put(&self, w: &mut Writer<'_>);
    /// Reads a value, or `None` where the bytes are not one.
    fn take(r: &mut Reader<'_>) -> Option<Self>;
}

/// Where a record is written.
#[doc(hidden)]
#[derive(Debug)]
pub struct Writer<'a> {
    out: Vec<u8>,
    interner: &'a TypeInterner,
    files: FxHashMap<SourceId, u32>,
    /// Each type written so far, by its index in the record's type list.
    types: FxHashMap<TypeId, u32>,
    /// The record's type list, written so far.
    table: Vec<u8>,
    /// Emptied buffers a type's entry is written into, one per level of a type naming a type,
    /// so a record's types take their room once, not once each.
    spare: Vec<Vec<u8>>,
    count: u32,
    /// Set when a value cannot be written, such as a span in a file that is
    /// not on the list.
    broken: bool,
}

impl Writer<'_> {
    /// Fails the encode: the value cannot be written in a record, such as a
    /// lowered function that still has blocks.
    pub fn fail(&mut self) {
        self.broken = true;
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    fn len(&mut self, len: usize) {
        match u32::try_from(len) {
            Ok(len) => self.raw(&len.to_le_bytes()),
            Err(_) => self.broken = true,
        }
    }

    /// Writes a list of `len` texts, as a `Vec<String>` is written, from texts a caller keeps
    /// in another form. Each text is written as a `String` is.
    pub fn texts<'t>(&mut self, len: usize, texts: impl IntoIterator<Item = &'t str>) {
        self.len(len);
        for text in texts {
            self.len(text.len());
            self.raw(text.as_bytes());
        }
    }

    fn file(&mut self, file: SourceId) {
        match self.files.get(&file) {
            Some(&index) => self.raw(&index.to_le_bytes()),
            None => self.broken = true,
        }
    }

    /// The index of `id` in the record's type list. A type not written yet
    /// is written now, after the types it names.
    fn type_index(&mut self, id: TypeId) -> u32 {
        if let Some(&index) = self.types.get(&id) {
            return index;
        }
        let interner = self.interner;
        let fresh = self.spare.pop().unwrap_or_default();
        let outer = std::mem::replace(&mut self.out, fresh);
        interner.get(id).put(self);
        let mut entry = std::mem::replace(&mut self.out, outer);
        self.table.extend_from_slice(&entry);
        entry.clear();
        self.spare.push(entry);
        let index = self.count;
        self.count += 1;
        self.types.insert(id, index);
        index
    }
}

/// Where a record is read from.
#[doc(hidden)]
#[derive(Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    interner: &'a mut TypeInterner,
    files: &'a [SourceId],
    /// The reading process's id of each type in the record's type list.
    types: Vec<TypeId>,
}

impl<'a> Reader<'a> {
    fn raw(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(len)?;
        let bytes = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(bytes)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.raw(N)?.try_into().ok()
    }

    fn len(&mut self) -> Option<usize> {
        usize::try_from(u32::from_le_bytes(self.array()?)).ok()
    }

    /// A capacity for `len` items that a short buffer cannot inflate: never
    /// more items than bytes are left.
    fn capacity(&self, len: usize) -> usize {
        len.min(self.bytes.len() - self.at)
    }

    fn file(&mut self) -> Option<SourceId> {
        let index = usize::try_from(u32::from_le_bytes(self.array()?)).ok()?;
        self.files.get(index).copied()
    }
}

/// The record `put` writes, with each type written as its structure and each
/// file as its index in `files`, under [`FORMAT`].
///
/// `interner` is the one the value's types belong to. `None` where `put`
/// failed the encode, a span names a file not in `files`, or a list is longer
/// than a `u32`.
#[doc(hidden)]
#[must_use]
pub fn encode_with(
    interner: &TypeInterner,
    files: &[SourceId],
    put: impl FnOnce(&mut Writer<'_>),
) -> Option<Vec<u8>> {
    let spare = SPARE.with(|spare| std::mem::take(&mut *spare.borrow_mut()));
    let mut w = Writer {
        out: spare.out,
        interner,
        files: spare.files,
        types: spare.types,
        table: spare.table,
        spare: spare.spare,
        count: 0,
        broken: false,
    };
    w.files.extend(
        files
            .iter()
            .enumerate()
            .filter_map(|(index, id)| Some((*id, u32::try_from(index).ok()?))),
    );
    put(&mut w);
    let record = (!w.broken).then(|| {
        let mut record = Vec::with_capacity(8 + w.table.len() + w.out.len());
        record.extend_from_slice(&FORMAT.to_le_bytes());
        record.extend_from_slice(&w.count.to_le_bytes());
        record.extend_from_slice(&w.table);
        record.extend_from_slice(&w.out);
        record
    });
    if w.out.capacity() + w.table.capacity() <= SPARE_BYTES {
        w.out.clear();
        w.table.clear();
        w.files.clear();
        w.types.clear();
        let kept = Spare {
            out: w.out,
            files: w.files,
            types: w.types,
            table: w.table,
            spare: w.spare,
        };
        SPARE.with(|spare| *spare.borrow_mut() = kept);
    }
    record
}

/// The emptied lists and maps of the last [`Writer`] on this thread, so the next record
/// writes into room an earlier one took.
///
/// **What it spends:** per thread that writes records, the largest record's lists and maps
/// up to [`SPARE_BYTES`], until the thread ends or frees them at its rest
/// ([`crate::free_thread_spares`]).
#[derive(Default)]
struct Spare {
    out: Vec<u8>,
    files: FxHashMap<SourceId, u32>,
    types: FxHashMap<TypeId, u32>,
    table: Vec<u8>,
    spare: Vec<Vec<u8>>,
}

/// The most bytes of record lists a thread keeps for its next record.
const SPARE_BYTES: usize = 1 << 20;

thread_local! {
    static SPARE: std::cell::RefCell<Spare> = std::cell::RefCell::default();
}

/// Frees the thread's spare record lists and maps.
pub(crate) fn free_spares() {
    SPARE.take();
}

/// The value `take` reads from a record [`encode_with`] wrote, with its types
/// interned into `interner` and its files given the ids in `files`, in the
/// order the record was written with. `None` where the record does not decode
/// whole, and then `interner` may hold types the record named.
#[doc(hidden)]
pub fn decode_with<T>(
    bytes: &[u8],
    interner: &mut TypeInterner,
    files: &[SourceId],
    take: impl FnOnce(&mut Reader<'_>) -> Option<T>,
) -> Option<T> {
    let mut r = Reader {
        bytes,
        at: 0,
        interner,
        files,
        types: Vec::new(),
    };
    if u32::take(&mut r)? != FORMAT {
        return None;
    }
    let count = r.len()?;
    r.types.reserve(r.capacity(count));
    for _ in 0..count {
        let id = match Ty::take(&mut r)? {
            Ty::Union(members) => r.interner.make_union(members.iter().copied()),
            Ty::Intersection(members) => r.interner.make_intersection(members.iter().copied()),
            ty => r.interner.intern(ty),
        };
        r.types.push(id);
    }
    let value = take(&mut r)?;
    (r.at == bytes.len()).then_some(value)
}

impl FileOutput {
    /// The record of this output: every field, with each type written as its
    /// structure and each file as its index in `files`.
    ///
    /// `interner` is the one the output was checked with. `None` where a
    /// span names a file not in `files`, or a list is longer than a `u32`.
    #[must_use]
    pub fn encode(&self, interner: &TypeInterner, files: &[SourceId]) -> Option<Vec<u8>> {
        encode_with(interner, files, |w| self.put(w))
    }

    /// The output a record holds, with its types interned into `interner`
    /// and its files given the ids in `files`, in the order the record was
    /// written with.
    ///
    /// An empty interner is first layered over the native types, as a check
    /// would layer it. `None` where the record does not decode whole, and then
    /// `interner` may hold types the record named.
    pub fn decode(bytes: &[u8], interner: &mut TypeInterner, files: &[SourceId]) -> Option<Self> {
        if interner.is_empty() {
            interner.layer_over(&crate::core_lib::base().interner);
        }
        decode_with(bytes, interner, files, Self::take).filter(|output| output.exprs.ids_in_range())
    }

    /// This output's record in three parts: first what it looked up and failed to find, which
    /// is all a caller reads to compare its reads, then every other field with the expression
    /// table's program rows, then the table's per-span facts. Each part is a record of its own,
    /// so the first decodes without the others ([`decode_uses`](Self::decode_uses)). `None`
    /// where [`encode`](Self::encode) would give `None`.
    #[must_use]
    pub fn encode_parts(&self, interner: &TypeInterner, files: &[SourceId]) -> Option<Parts> {
        Some(Parts {
            uses: encode_with(interner, files, |w| self.uses.put(w))?,
            output: encode_with(interner, files, |w| self.put_rest(w))?,
            facts: encode_with(interner, files, |w| self.exprs.put_facts(w))?,
        })
    }

    /// The first part [`encode_parts`](Self::encode_parts) wrote. It names no type and no
    /// file, so it needs no interner. `None` where it does not decode whole.
    #[must_use]
    pub fn decode_uses(bytes: &[u8]) -> Option<nvs_hir::Uses> {
        decode_with(bytes, &mut TypeInterner::new(), &[], nvs_hir::Uses::take)
    }

    /// The output whose second and third parts [`encode_parts`](Self::encode_parts) wrote, with
    /// `uses` decoded from its first part, as [`decode`](Self::decode) reads a whole record.
    pub fn decode_rest(
        output: &[u8],
        facts: &[u8],
        uses: nvs_hir::Uses,
        interner: &mut TypeInterner,
        files: &[SourceId],
    ) -> Option<Self> {
        if interner.is_empty() {
            interner.layer_over(&crate::core_lib::base().interner);
        }
        let mut decoded = decode_with(output, interner, files, |r| Self::take_rest(r, uses))?;
        decode_with(facts, interner, files, |r| decoded.exprs.take_facts(r))?;
        decoded.exprs.ids_in_range().then_some(decoded)
    }

    /// The output whose second part [`encode_parts`](Self::encode_parts) wrote, with `uses`
    /// decoded from its first part and no expression facts. Its table has the program rows
    /// alone, so only a caller that lowers none of the file's code may read it, until
    /// [`decode_facts`](crate::expr_table::ExprTypeTable::decode_facts) gives the facts and
    /// [`fold_facts`](crate::expr_table::ExprTypeTable::fold_facts) adds
    /// them.
    pub fn decode_output(
        output: &[u8],
        uses: nvs_hir::Uses,
        interner: &mut TypeInterner,
        files: &[SourceId],
    ) -> Option<Self> {
        if interner.is_empty() {
            interner.layer_over(&crate::core_lib::base().interner);
        }
        decode_with(output, interner, files, |r| Self::take_rest(r, uses))
            .filter(|decoded| decoded.exprs.ids_in_range())
    }

    /// Writes every field but `uses`. The pattern has no `..`, so a new field does not compile
    /// until it is written here.
    fn put_rest(&self, w: &mut Writer<'_>) {
        let Self {
            exprs,
            diags,
            routes,
            commands,
            links,
            codec_sites,
            row_sites,
            json_sites,
            decode_sites,
            encode_sites,
            cap_sites,
            operator_sites,
            uses: _,
            stamps,
        } = self;
        exprs.put_rows(w);
        diags.put(w);
        routes.put(w);
        commands.put(w);
        links.put(w);
        codec_sites.put(w);
        row_sites.put(w);
        json_sites.put(w);
        decode_sites.put(w);
        encode_sites.put(w);
        cap_sites.put(w);
        operator_sites.put(w);
        stamps.put(w);
    }

    /// Reads what [`put_rest`](Self::put_rest) wrote, with `uses` as the output's.
    fn take_rest(r: &mut Reader<'_>, uses: nvs_hir::Uses) -> Option<Self> {
        Some(Self {
            exprs: crate::expr_table::ExprTypeTable::take_rows(r)?,
            diags: Codec::take(r)?,
            routes: Codec::take(r)?,
            commands: Codec::take(r)?,
            links: Codec::take(r)?,
            codec_sites: Codec::take(r)?,
            row_sites: Codec::take(r)?,
            json_sites: Codec::take(r)?,
            decode_sites: Codec::take(r)?,
            encode_sites: Codec::take(r)?,
            cap_sites: Codec::take(r)?,
            operator_sites: Codec::take(r)?,
            uses,
            stamps: Codec::take(r)?,
        })
    }
}

/// Writes the codec of a struct with named fields from the list of its
/// fields. The list is a pattern with no `..`, so it names every field.
#[macro_export]
macro_rules! codec_struct {
    ($ty:ty { $($field:ident),* $(,)? }) => {
        impl $crate::record::Codec for $ty {
            fn put(&self, w: &mut $crate::record::Writer<'_>) {
                let Self { $($field),* } = self;
                $( $crate::record::Codec::put($field, w); )*
            }
            fn take(r: &mut $crate::record::Reader<'_>) -> Option<Self> {
                $( let $field = $crate::record::Codec::take(r)?; )*
                Some(Self { $($field),* })
            }
        }
    };
}

/// Writes the codec of a tuple struct from a name for each of its fields.
#[macro_export]
macro_rules! codec_tuple {
    ($ty:ident ( $($field:ident),* $(,)? )) => {
        impl $crate::record::Codec for $ty {
            fn put(&self, w: &mut $crate::record::Writer<'_>) {
                let Self ( $($field),* ) = self;
                $( $crate::record::Codec::put($field, w); )*
            }
            fn take(r: &mut $crate::record::Reader<'_>) -> Option<Self> {
                $( let $field = $crate::record::Codec::take(r)?; )*
                Some(Self ( $($field),* ))
            }
        }
    };
}

/// Writes the codec of an enum from a tag and a pattern for each variant.
/// The match has no wildcard, so it names every variant, and each pattern
/// names every field.
#[macro_export]
macro_rules! codec_enum {
    ($ty:ty {
        $( $tag:literal => $variant:ident
            $( ( $($tuple:ident),* $(,)? ) )?
            $( { $($field:ident),* $(,)? } )?
        ),* $(,)?
    }) => {
        impl $crate::record::Codec for $ty {
            fn put(&self, w: &mut $crate::record::Writer<'_>) {
                match self {
                    $( Self::$variant $( ( $($tuple),* ) )? $( { $($field),* } )? => {
                        let tag: u8 = $tag;
                        $crate::record::Codec::put(&tag, w);
                        $( $( $crate::record::Codec::put($tuple, w); )* )?
                        $( $( $crate::record::Codec::put($field, w); )* )?
                    } )*
                }
            }
            fn take(r: &mut $crate::record::Reader<'_>) -> Option<Self> {
                match <u8 as $crate::record::Codec>::take(r)? {
                    $( $tag => {
                        $( $( let $tuple = $crate::record::Codec::take(r)?; )* )?
                        $( $( let $field = $crate::record::Codec::take(r)?; )* )?
                        Some(Self::$variant $( ( $($tuple),* ) )? $( { $($field),* } )?)
                    } )*
                    _ => None,
                }
            }
        }
    };
}

#[doc(hidden)]
pub use crate::{codec_enum, codec_struct, codec_tuple};

impl<const N: usize> Codec for [u8; N] {
    fn put(&self, w: &mut Writer<'_>) {
        w.raw(self);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        r.array()
    }
}

macro_rules! codec_int {
    ($($int:ty),*) => {$(
        impl Codec for $int {
            fn put(&self, w: &mut Writer<'_>) {
                w.raw(&self.to_le_bytes());
            }
            fn take(r: &mut Reader<'_>) -> Option<Self> {
                Some(Self::from_le_bytes(r.array()?))
            }
        }
    )*};
}

codec_int!(u8, u16, u32, u64, u128, i64, i128);

impl Codec for usize {
    fn put(&self, w: &mut Writer<'_>) {
        (*self as u64).put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        Self::try_from(u64::take(r)?).ok()
    }
}

impl Codec for bool {
    fn put(&self, w: &mut Writer<'_>) {
        u8::from(*self).put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        match u8::take(r)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

impl Codec for f64 {
    fn put(&self, w: &mut Writer<'_>) {
        self.to_bits().put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        Some(Self::from_bits(u64::take(r)?))
    }
}

impl Codec for String {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        w.raw(self.as_bytes());
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let len = r.len()?;
        std::str::from_utf8(r.raw(len)?).ok().map(str::to_owned)
    }
}

impl Codec for Box<str> {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        w.raw(self.as_bytes());
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        String::take(r).map(String::into_boxed_str)
    }
}

/// Written as a [`String`] is, so a record's bytes do not depend on which of the two a
/// field is.
impl Codec for Arc<str> {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        w.raw(self.as_bytes());
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let len = r.len()?;
        std::str::from_utf8(r.raw(len)?).ok().map(Self::from)
    }
}

impl Codec for &'static str {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        w.raw(self.as_bytes());
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let len = r.len()?;
        static_text(std::str::from_utf8(r.raw(len)?).ok()?)
    }
}

/// The `&'static str` of `text`, from the closed list of texts a check
/// output holds: the symbols of the native classes' members, the carriers'
/// concatenation symbols, an API key's locations and the OAuth2 flows.
fn static_text(text: &str) -> Option<&'static str> {
    const FIXED: &[&str] = &[
        crate::CORE_HTML_MARKUP_CONCAT,
        crate::CORE_HTML_MARKUP_APPEND,
        crate::CORE_CLI_TEXT_CONCAT,
        crate::CORE_CLI_TEXT_APPEND,
        "query",
        "header",
        "cookie",
    ];
    FIXED
        .iter()
        .copied()
        .chain(crate::routes::oauth_flow_kinds())
        .chain(
            nvs_stdlib::registry::CLASSES
                .iter()
                .flat_map(|class| class.members().map(|method| method.symbol)),
        )
        .find(|known| *known == text)
}

impl Codec for nvs_diagnostics::Code {
    fn put(&self, w: &mut Writer<'_>) {
        self.as_str().put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let text = String::take(r)?;
        nvs_diagnostics::code::ALL
            .iter()
            .copied()
            .find(|code| code.as_str() == text)
    }
}

/// A capability by its name, so a record holds when the roster's order moves.
impl Codec for nvs_config::Cap {
    fn put(&self, w: &mut Writer<'_>) {
        self.name().put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        Self::parse(&String::take(r)?)
    }
}

/// Writes a list of pairs as two lists, every second item first and then every first item,
/// so the bytes are those of a `Vec<B>` and then a `Vec<A>`.
pub(crate) fn put_unzipped<A: Codec, B: Codec>(pairs: &[(A, B)], w: &mut Writer<'_>) {
    w.len(pairs.len());
    for (_, b) in pairs {
        b.put(w);
    }
    w.len(pairs.len());
    for (a, _) in pairs {
        a.put(w);
    }
}

/// Reads what [`put_unzipped`] wrote. `None` where the two lists differ in length.
pub(crate) fn take_unzipped<A: Codec, B: Codec>(r: &mut Reader<'_>) -> Option<Vec<(A, B)>> {
    let seconds = Vec::<B>::take(r)?;
    if r.len()? != seconds.len() {
        return None;
    }
    let mut pairs = Vec::with_capacity(seconds.len());
    for b in seconds {
        pairs.push((A::take(r)?, b));
    }
    Some(pairs)
}

impl<T: Codec> Codec for Vec<T> {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        for item in self {
            item.put(w);
        }
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let len = r.len()?;
        let mut items = Self::with_capacity(r.capacity(len));
        for _ in 0..len {
            items.push(T::take(r)?);
        }
        Some(items)
    }
}

/// A shared list of a signature's parameter facts is written as a `Vec` is, so
/// the two read each other's bytes. One impl per element type, because
/// `Arc<[u8]>` has its own encoding below.
macro_rules! codec_shared_list {
    ($($elem:ty),* $(,)?) => {$(
        impl Codec for std::sync::Arc<[$elem]> {
            fn put(&self, w: &mut Writer<'_>) {
                w.len(self.len());
                for item in self.iter() {
                    item.put(w);
                }
            }
            fn take(r: &mut Reader<'_>) -> Option<Self> {
                Vec::<$elem>::take(r).map(Self::from)
            }
        }
    )*};
}

codec_shared_list!(
    crate::ty::TypeId,
    String,
    bool,
    Option<crate::defaults::ConstArg>,
    nvs_stdlib::registry::ParamText,
    crate::expr_table::ArgSlot,
    crate::ty::CoreShapeField,
    std::sync::Arc<[crate::ty::CoreShapeField]>,
    crate::ty::ShapeField,
);

impl<T: Codec> Codec for Option<T> {
    fn put(&self, w: &mut Writer<'_>) {
        match self {
            None => 0u8.put(w),
            Some(value) => {
                1u8.put(w);
                value.put(w);
            }
        }
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        match u8::take(r)? {
            0 => Some(None),
            1 => Some(Some(T::take(r)?)),
            _ => None,
        }
    }
}

impl<T: Codec> Codec for Box<T> {
    fn put(&self, w: &mut Writer<'_>) {
        (**self).put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        T::take(r).map(Self::new)
    }
}

impl Codec for Arc<[u8]> {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        w.raw(self);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let len = r.len()?;
        r.raw(len).map(Self::from)
    }
}

impl<A: Codec, B: Codec> Codec for (A, B) {
    fn put(&self, w: &mut Writer<'_>) {
        self.0.put(w);
        self.1.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        Some((A::take(r)?, B::take(r)?))
    }
}

impl<A: Codec, B: Codec, C: Codec> Codec for (A, B, C) {
    fn put(&self, w: &mut Writer<'_>) {
        self.0.put(w);
        self.1.put(w);
        self.2.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        Some((A::take(r)?, B::take(r)?, C::take(r)?))
    }
}

impl<K: Codec + Eq + Hash, V: Codec> Codec for FxHashMap<K, V> {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        for (key, value) in self {
            key.put(w);
            value.put(w);
        }
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let len = r.len()?;
        let mut map = Self::with_capacity_and_hasher(r.capacity(len), Default::default());
        for _ in 0..len {
            let key = K::take(r)?;
            map.insert(key, V::take(r)?);
        }
        Some(map)
    }
}

impl<T: Codec + Eq + Hash> Codec for FxHashSet<T> {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        for item in self {
            item.put(w);
        }
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let len = r.len()?;
        let mut set = Self::with_capacity_and_hasher(r.capacity(len), Default::default());
        for _ in 0..len {
            set.insert(T::take(r)?);
        }
        Some(set)
    }
}

impl<T: Codec + Ord> Codec for BTreeSet<T> {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.len());
        for item in self {
            item.put(w);
        }
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let len = r.len()?;
        let mut set = Self::new();
        for _ in 0..len {
            set.insert(T::take(r)?);
        }
        Some(set)
    }
}

impl Codec for TypeId {
    fn put(&self, w: &mut Writer<'_>) {
        let index = w.type_index(*self);
        index.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let index = usize::try_from(u32::take(r)?).ok()?;
        r.types.get(index).copied()
    }
}

impl Codec for SourceId {
    fn put(&self, w: &mut Writer<'_>) {
        w.file(*self);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        r.file()
    }
}

impl Codec for Span {
    fn put(&self, w: &mut Writer<'_>) {
        let Self { file, start, end } = self;
        w.file(*file);
        start.put(w);
        end.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let file = r.file()?;
        let start = u32::take(r)?;
        let end = u32::take(r)?;
        (start <= end).then(|| Self::new(file, start, end))
    }
}

impl Codec for nvs_hir::QName {
    fn put(&self, w: &mut Writer<'_>) {
        w.len(self.segment_count());
        for segment in self.segments() {
            w.len(segment.len());
            w.raw(segment.as_bytes());
        }
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let segments = Vec::<String>::take(r)?;
        (!segments.is_empty()).then(|| Self::from_segments(segments))
    }
}

impl Codec for nvs_hir::Uses {
    fn put(&self, w: &mut Writer<'_>) {
        let (on, used, missed) = self.parts();
        on.put(w);
        used.put(w);
        missed.put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let on = bool::take(r)?;
        let used = <FxHashSet<Arc<str>> as Codec>::take(r)?;
        let missed = <FxHashSet<Arc<str>> as Codec>::take(r)?;
        Some(Self::from_parts(on, used, missed))
    }
}

codec_struct!(nvs_diagnostics::Diagnostic {
    severity,
    code,
    message,
    labels,
    notes,
    suggestions,
});
codec_enum!(nvs_diagnostics::Severity {
    0 => Note,
    1 => Help,
    2 => Warning,
    3 => Error,
    4 => Bug,
    5 => Info,
});
codec_struct!(nvs_diagnostics::Label {
    span,
    message,
    style
});
codec_enum!(nvs_diagnostics::LabelStyle {
    0 => Primary,
    1 => Secondary,
});
codec_struct!(nvs_diagnostics::Suggestion {
    span,
    replacement,
    message,
    safe,
    alternative,
});
codec_struct!(nvs_syntax::ast::DocComment {
    span,
    lines,
    tags,
    todos
});
codec_struct!(nvs_syntax::ast::DocTag {
    kind,
    span,
    argument,
    target,
    text,
});
codec_enum!(nvs_syntax::ast::DocTagKind {
    0 => See,
    1 => Example,
    2 => Param,
    3 => Return,
    4 => Throws,
});
codec_enum!(nvs_stdlib::registry::Keying {
    0 => Chain,
    1 => Str,
    2 => Int,
    3 => Object,
});
codec_enum!(nvs_stdlib::regex::Tier {
    0 => Linear,
    1 => Backtracking,
});
codec_enum!(nvs_stdlib::registry::Qual {
    0 => Contagious,
    1 => Sink,
    2 => Neutral,
    3 => Launder,
    4 => Reveal,
});
codec_enum!(nvs_stdlib::registry::ParamText {
    0 => Plain,
    1 => Path,
    2 => Program,
    3 => ClassName,
    4 => Dispatched,
    5 => Keys(origin),
});
codec_enum!(nvs_stdlib::registry::KeyOrigin {
    0 => Values,
    1 => Cells,
});
codec_enum!(nvs_runtime::object::CodecTy {
    0 => Bool,
    1 => Int,
    2 => Uint,
    3 => Float,
    4 => Decimal,
    5 => Str,
    6 => Bytes,
    7 => ValueText,
    8 => Mixed,
    9 => Class,
    10 => List,
    11 => Enum,
    12 => Shape,
    13 => Opaque,
});
codec_struct!(nvs_runtime::object::CodecElement {
    ty,
    element,
    nullable
});
codec_struct!(nvs_runtime::object::EnumCases { unsigned, values });
codec_enum!(nvs_runtime::object::AllowedValues {
    0 => Str(texts),
    1 => Int(numbers),
});
codec_struct!(nvs_runtime::object::CodecField {
    key,
    slot,
    param,
    ty,
    element,
    class,
    cases,
    allowed,
    shape,
    nullable,
    required,
    default,
});

/// A `decimal` as its sign, mantissa and scale. Parts that are no `decimal` fail the decode.
impl Codec for nvs_runtime::Decimal {
    fn put(&self, w: &mut Writer<'_>) {
        self.is_negative().put(w);
        self.mantissa().put(w);
        self.scale().put(w);
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        let negative = Codec::take(r)?;
        let mantissa = Codec::take(r)?;
        let scale = Codec::take(r)?;
        Self::new(negative, mantissa, scale)
    }
}

/// A default's recipe. A class reference holds a descriptor's address, which only the process
/// that built the descriptor knows, so it fails the encode.
impl Codec for nvs_runtime::FieldDefault {
    fn put(&self, w: &mut Writer<'_>) {
        let tag: u8 = match self {
            Self::Bool(_) => 0,
            Self::Int(_) => 1,
            Self::Uint(_) => 2,
            Self::EnumInt(_) => 3,
            Self::EnumUint(_) => 4,
            Self::Float(_) => 5,
            Self::Decimal(_) => 6,
            Self::Str(_) => 7,
            Self::EmptyArray => 8,
            Self::Array(_) => 9,
            Self::Null => 10,
            Self::Unset => 11,
            Self::Class(_) => {
                w.fail();
                return;
            }
            // A linked row holds an address, as a class reference does.
            Self::Found(row) if row.built.is_some() => {
                w.fail();
                return;
            }
            Self::Found(_) => 12,
        };
        tag.put(w);
        match self {
            Self::Bool(v) => v.put(w),
            Self::Int(v) | Self::EnumInt(v) => v.put(w),
            Self::Uint(v) | Self::EnumUint(v) => v.put(w),
            Self::Float(v) => v.put(w),
            Self::Decimal(v) => v.put(w),
            Self::Str(v) => v.put(w),
            Self::Array(entries) => entries.put(w),
            Self::Found(row) => row.name.put(w),
            Self::EmptyArray | Self::Null | Self::Unset | Self::Class(_) => {}
        }
    }
    fn take(r: &mut Reader<'_>) -> Option<Self> {
        Some(match u8::take(r)? {
            0 => Self::Bool(Codec::take(r)?),
            1 => Self::Int(Codec::take(r)?),
            2 => Self::Uint(Codec::take(r)?),
            3 => Self::EnumInt(Codec::take(r)?),
            4 => Self::EnumUint(Codec::take(r)?),
            5 => Self::Float(Codec::take(r)?),
            6 => Self::Decimal(Codec::take(r)?),
            7 => Self::Str(Codec::take(r)?),
            8 => Self::EmptyArray,
            9 => Self::Array(Codec::take(r)?),
            10 => Self::Null,
            11 => Self::Unset,
            12 => Self::Found(nvs_runtime::FoundRow {
                name: Codec::take(r)?,
                built: None,
            }),
            _ => return None,
        })
    }
}
