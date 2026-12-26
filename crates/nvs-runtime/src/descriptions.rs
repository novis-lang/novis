//! The storage for `Core\Reflect`'s descriptions: built once when a unit is
//! finished, owned by its [`ClassTable`](crate::ClassTable), and read by every
//! core.
//!
//! A description is a pure function of the compiled unit, as a string literal
//! is. So `nvs_stdlib::reflect::build_descriptions` writes every class's and
//! every enum's description once, before the table is shared, and
//! `forClass`, `forObject` and `EnumInfo::of` return the object built here.
//! This module owns the bytes and the layout of what is stored. What a row
//! *says* is `nvs_stdlib::reflect`'s, and its module doc is the home of the
//! design.
//!
//! # Decision: every object here is immortal, and holds no array
//!
//! [`ImmortalArena`] writes each description and each row as an immortal
//! instance ([`crate::immortal_object_bytes`]) and each string as an immortal
//! string ([`crate::immortal_header_bytes`]). Every core reads them at once, so
//! `crate::object`'s § *An immortal instance is on no list at all* is the
//! soundness argument: no word two cores can reach is ever written. An array
//! read writes its borrow flag, so no slot holds an array. A roster is a
//! `Vec<Value>` here instead, and a roster member builds the array it returns
//! from it.
//!
//! # Decision: a description names its rows by index and by stamp
//!
//! No slot holds an address. A class's description holds its index in the
//! table and its own [`ClassDescription::stamp`], and a member finds the rows
//! through the calling request's own table. A copy of a description, sent to a
//! task or kept past a reload, keeps both numbers. When the stamp is not the
//! one of the class at that index in the calling unit, the member throws,
//! because the index would name another class. An enum's description carries
//! the table's [`Descriptions::stamp`] the same way. Stamp `0` is never handed
//! out: it marks a description built per call, for a `Core` class that no unit
//! table describes.
//!
//! # Decision: an unchanged class shares its description with the last unit
//!
//! A class's description lives in its own [`ClassDescription`], behind an
//! `Arc`, with its own arena. The builder is handed the last unit's list, and
//! a class at the same index whose [`ClassDescription::key`] is the same takes
//! the last unit's description as it is: no row, string or stamp is made
//! again. The key is a digest of everything the rows say and the index, so a
//! shared description says exactly what a new one would. A copy kept past a
//! reload still works for such a class, because its stamp is still the one at
//! its index. An arena of its own per class is what keeps a shared description
//! from holding the last unit's other rows alive.
//!
//! **What it spends:** the bytes of every description, row and string, held
//! once per process for each loaded unit and freed with the last table that
//! shares it, plus 32 bytes of key per class. A class's arena starts with a
//! small chunk and doubles up to [`CHUNK`], so the unused tail is at most the
//! last chunk per class. [`ImmortalArena::bytes`] counts the bytes written.

use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::fmt;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::object::{ClassDesc, OBJ_ALIGN, OBJ_CLASS_OFFSET, OBJ_REFCOUNT_OFFSET, field_offset};
use crate::string::{HEADER_ALIGN, PAYLOAD_OFFSET, immortal_header_bytes};
use crate::value::{Tag, Value};

/// The last stamp handed out. Starts at `0`, which no table is given.
static LAST_STAMP: AtomicU64 = AtomicU64::new(0);

/// A stamp no other set of descriptions in this process has, and never `0`.
///
/// `Relaxed` is enough: the only property needed is that two calls return two
/// different numbers, and every read-modify-write on one atomic is ordered.
#[must_use]
pub fn next_stamp() -> u64 {
    LAST_STAMP.fetch_add(1, Ordering::Relaxed) + 1
}

/// The memory every immortal description, row and string of one unit lives in.
///
/// Each value is cut from a chunk, and every chunk is freed when the arena is
/// dropped. No value is freed alone, because each is immortal. The first chunk
/// is [`FIRST_CHUNK`] bytes and each next one doubles, up to [`CHUNK`]. So a
/// class's thousands of rows cost one allocation per chunk, not one per value,
/// and a small class wastes at most a small chunk's tail. The arena is owned by
/// a [`ClassDescription`] or by [`Descriptions`], which the unit's table owns,
/// so the bytes live exactly as long as every descriptor a request of a unit
/// that shares them can reach.
#[derive(Default)]
pub struct ImmortalArena {
    chunks: Vec<(NonNull<u8>, Layout)>,
    /// The offset of the first free byte in the last chunk.
    used: usize,
    bytes: usize,
}

/// The largest size of one chunk. A value larger than this gets a chunk of its
/// own size.
pub const CHUNK: usize = 64 * 1024;

/// The size of an arena's first chunk, which is enough for a small class's
/// description and rows.
pub const FIRST_CHUNK: usize = 1024;

/// The alignment every chunk starts at, which is enough for a string header
/// and for an object header.
const CHUNK_ALIGN: usize = 16;

const _: () = assert!(OBJ_ALIGN <= CHUNK_ALIGN && HEADER_ALIGN <= CHUNK_ALIGN);

impl fmt::Debug for ImmortalArena {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImmortalArena")
            .field("chunks", &self.chunks.len())
            .field("bytes", &self.bytes)
            .finish()
    }
}

impl ImmortalArena {
    /// An empty arena.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many bytes the arena's values take, summed over every value.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// How many chunks the arena allocated.
    #[must_use]
    pub fn chunks(&self) -> usize {
        self.chunks.len()
    }

    /// A block of `size` bytes at `align`, which the caller writes whole before
    /// it reads any of it.
    fn block(&mut self, size: usize, align: usize) -> NonNull<u8> {
        debug_assert!(align <= CHUNK_ALIGN, "a value's alignment fits a chunk's");
        let size = size.max(1);
        let at = self.used.next_multiple_of(align);
        let fits = self.chunks.last().is_some_and(|(_, layout)| {
            at.checked_add(size).is_some_and(|end| end <= layout.size())
        });
        let ptr = if fits {
            let (base, _) = self.chunks[self.chunks.len() - 1];
            self.used = at + size;
            #[expect(
                unsafe_code,
                reason = "`at + size` is within the last chunk, which `fits` checked"
            )]
            unsafe {
                NonNull::new_unchecked(base.as_ptr().add(at))
            }
        } else {
            let next = self
                .chunks
                .last()
                .map_or(FIRST_CHUNK, |(_, layout)| (layout.size() * 2).min(CHUNK));
            let layout = Layout::from_size_align(size.max(next), CHUNK_ALIGN)
                .expect("a description's size is far below `isize::MAX`");
            #[expect(
                unsafe_code,
                reason = "the layout has a non-zero size, which is `alloc`'s one obligation"
            )]
            let base = unsafe { alloc(layout) };
            let Some(base) = NonNull::new(base) else {
                handle_alloc_error(layout);
            };
            self.chunks.push((base, layout));
            self.used = size;
            base
        };
        self.bytes += size;
        ptr
    }

    /// An immortal `string` with `text` as its payload.
    ///
    /// The value is a borrowed one (`Value`'s *Ownership* section), and the
    /// arena is what has it: nothing reads a copy after the arena is dropped.
    pub fn string(&mut self, text: &str) -> Value {
        let header = immortal_header_bytes(text.as_bytes());
        let ptr = self.block(PAYLOAD_OFFSET + text.len(), HEADER_ALIGN);
        #[expect(
            unsafe_code,
            reason = "the block is `PAYLOAD_OFFSET + len` bytes, so the header and \
                      the payload both fit, and the two sources do not overlap it"
        )]
        unsafe {
            std::ptr::copy_nonoverlapping(header.as_ptr(), ptr.as_ptr(), PAYLOAD_OFFSET);
            std::ptr::copy_nonoverlapping(
                text.as_ptr(),
                ptr.as_ptr().add(PAYLOAD_OFFSET),
                text.len(),
            );
        }
        #[expect(
            unsafe_code,
            reason = "the address is a whole string header followed by UTF-8 text, \
                      and it is live until the arena is dropped"
        )]
        unsafe {
            Value::from_parts(Tag::Str, ptr.as_ptr() as usize as u64)
        }
    }

    /// An immortal instance of `class` with `slots` in its slots, in order.
    ///
    /// # Safety
    ///
    /// `class` must outlive the arena, and must have exactly `slots.len()`
    /// slots. Every slot must be a scalar or an immortal string or object,
    /// because nothing ever releases what this object holds. Each such string
    /// and object must live as long as the arena.
    #[expect(
        unsafe_code,
        reason = "the caller vouches for the class pointer and the slot count, \
                  which this function cannot check"
    )]
    pub unsafe fn object(&mut self, class: *const ClassDesc, slots: &[Value]) -> Value {
        debug_assert!(
            slots
                .iter()
                .all(|slot| slot.tag().is_none_or(|tag| !tag.is_refcounted())
                    || slot.str_ptr().is_some()
                    || slot.obj_ptr().is_some()),
            "a description's slot is a scalar, a string or an object"
        );
        // The bytes `crate::immortal_object_bytes` gives, written in place: a
        // zero header with the immortal count, then each slot's whole value,
        // which carries its own tag.
        let header = field_offset(0);
        let ptr = self.block(field_offset(slots.len()), OBJ_ALIGN);
        #[expect(
            unsafe_code,
            reason = "the block is exactly the instance's size, the class word and \
                      every slot are inside it, and nothing else holds the block yet"
        )]
        unsafe {
            std::ptr::write_bytes(ptr.as_ptr(), 0, header);
            ptr.as_ptr()
                .add(OBJ_REFCOUNT_OFFSET)
                .cast::<usize>()
                .write_unaligned(crate::IMMORTAL_REFCOUNT);
            ptr.as_ptr()
                .add(OBJ_CLASS_OFFSET)
                .cast::<*const ClassDesc>()
                .write_unaligned(class);
            for (index, slot) in slots.iter().enumerate() {
                ptr.as_ptr()
                    .add(field_offset(index))
                    .cast::<Value>()
                    .write_unaligned(*slot);
            }
            Value::from_parts(Tag::Object, ptr.as_ptr() as usize as u64)
        }
    }
}

impl Drop for ImmortalArena {
    fn drop(&mut self) {
        for (ptr, layout) in self.chunks.drain(..) {
            #[expect(
                unsafe_code,
                reason = "each chunk was allocated by `block` with this layout and is \
                          freed once, here; nothing reads it after its table is gone"
            )]
            unsafe {
                dealloc(ptr.as_ptr(), layout);
            }
        }
    }
}

/// One method's row and its parameters' rows.
#[derive(Debug)]
pub struct MethodRows {
    /// The method's row.
    pub info: Value,
    /// One row per parameter, in declaration order.
    pub parameters: Vec<Value>,
}

/// One attach site's row and its payload, field by field.
#[derive(Debug)]
pub struct AttributeRows {
    /// The attach site's row.
    pub info: Value,
    /// Each payload field as its name, a string, and its folded value, which a
    /// request builds when it reads the field. A row holds no array and no
    /// object, so the value is kept as the descriptor gives it.
    pub fields: Vec<(Value, crate::ConstantValue)>,
}

/// One class's description and every roster's rows.
///
/// When it is built per call for a `Core` class, every value is an owned
/// reference instead, and its builder releases each one.
#[derive(Debug)]
pub struct ClassRows {
    /// The description itself.
    pub info: Value,
    /// One row per property.
    pub properties: Vec<Value>,
    /// One entry per method.
    pub methods: Vec<MethodRows>,
    /// One row per constant.
    pub constants: Vec<Value>,
    /// One entry per attach site.
    pub attributes: Vec<AttributeRows>,
}

/// One enum's description and its cases.
#[derive(Debug)]
pub struct EnumRows {
    /// The description itself.
    pub info: Value,
    /// Each case as its name, a string, and its value.
    pub cases: Vec<(Value, Value)>,
}

/// One class's description, its rows and the arena they live in, which units
/// share while the class's [`Self::key`] stays the same.
#[derive(Debug)]
pub struct ClassDescription {
    stamp: u64,
    key: [u8; 32],
    rows: ClassRows,
    // Declared last, so it is dropped after every row that points into it.
    arena: ImmortalArena,
}

/// A class's description crosses threads on its own, because the next unit's
/// table shares it with the last one's, and the code that keeps it between
/// two compiles may run on another thread.
///
/// Every value here is immortal and is never written after it is built: a
/// retain and a release compare its count and write nothing, and no member
/// writes a slot (`crate::object`'s § *An immortal instance is on no list at
/// all*). Every string and object is in this description's own arena, which
/// the `Arc` keeps alive, and each object's class word names a `Core`
/// descriptor the process keeps for its lifetime.
///
/// An attribute's payload is the exception: a class reference and an anonymous
/// object in it have the address of a descriptor of the unit
/// ([`crate::ConstantValue::Class`]). It is a plain number to this type, which
/// never reads through it. A member reads it through the calling request's own
/// table, and the address is of a class in that table wherever two units share
/// the description. The [`Self::key`] has the address in it. A class shared
/// with no key pass is shared together with every class its payloads name
/// (`nvs_codegen`'s `class_links`).
#[expect(
    unsafe_code,
    reason = "frozen immortal values in an arena this value owns, and plain numbers; the \
              paragraphs above are the argument"
)]
// SAFETY: see the doc comment above.
unsafe impl Send for ClassDescription {}

#[expect(
    unsafe_code,
    reason = "shared reads of frozen immortal values, on `Send`'s argument above"
)]
// SAFETY: as `Send` above. `&ClassDescription` exposes reads only.
unsafe impl Sync for ClassDescription {}

impl ClassDescription {
    /// The description `rows`, every value in `arena`, built under `stamp`
    /// from inputs whose digest is `key`.
    ///
    /// # Safety
    ///
    /// Every value in `rows` must be a scalar, or an immortal string or object
    /// that `arena` made. This type reads them for as long as it lives, sends
    /// them to other threads and never releases one.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "that the rows are `arena`'s own immortal values is the caller's obligation \
                  and cannot be expressed in the signature"
    )]
    pub const unsafe fn new(
        stamp: u64,
        key: [u8; 32],
        arena: ImmortalArena,
        rows: ClassRows,
    ) -> Self {
        Self {
            stamp,
            key,
            rows,
            arena,
        }
    }

    /// The stamp every row here carries.
    #[must_use]
    pub const fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The digest of everything the rows say, and of the class's index.
    #[must_use]
    pub const fn key(&self) -> &[u8; 32] {
        &self.key
    }

    /// The description and its rows.
    #[must_use]
    pub const fn rows(&self) -> &ClassRows {
        &self.rows
    }

    /// How many bytes the rows and strings here take.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.arena.bytes()
    }
}

/// Every description of one unit, and the arena of its enums' descriptions.
#[derive(Debug)]
pub struct Descriptions {
    stamp: u64,
    classes: Vec<Arc<ClassDescription>>,
    enums: Vec<EnumRows>,
    // Declared last, so it is dropped after every row that points into it.
    arena: ImmortalArena,
}

impl Descriptions {
    /// The descriptions of one unit: `classes` by class index and `enums` by
    /// enum index, every enum's value in `arena` and built under `stamp`.
    ///
    /// # Safety
    ///
    /// Every value in `enums` must be a scalar, or an immortal string or
    /// object that `arena` made. The table these go into
    /// ([`crate::ClassTable::set_descriptions`]) is read by every core, and
    /// nothing releases one.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "that the enums' values are `arena`'s own immortal ones is the caller's \
                  obligation and cannot be expressed in the signature"
    )]
    pub const unsafe fn new(
        stamp: u64,
        arena: ImmortalArena,
        classes: Vec<Arc<ClassDescription>>,
        enums: Vec<EnumRows>,
    ) -> Self {
        Self {
            stamp,
            classes,
            enums,
            arena,
        }
    }

    /// The stamp every enum's description here carries.
    #[must_use]
    pub const fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The class at `index`, or `None` past the last one.
    #[must_use]
    pub fn class(&self, index: usize) -> Option<&ClassDescription> {
        self.classes.get(index).map(|class| &**class)
    }

    /// Every class's description, by class index, for the next unit to share.
    #[must_use]
    pub fn classes(&self) -> &[Arc<ClassDescription>] {
        &self.classes
    }

    /// The enum at `index`, or `None` past the last one.
    #[must_use]
    pub fn enum_rows(&self, index: usize) -> Option<&EnumRows> {
        self.enums.get(index)
    }

    /// How many bytes every description, row and string here takes, a shared
    /// class's included.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.arena.bytes()
            + self
                .classes
                .iter()
                .map(|class| class.bytes())
                .sum::<usize>()
    }
}

/// One `Core\Program\FoundClass` row of a class query (`rule:programs/classes`),
/// built once per unit and read by every core.
///
/// The row is an immortal instance in its own arena: its name is an immortal
/// string beside it, and its class is a descriptor, which is not counted. A
/// row has no slot a program can write and no array, so § *Decision: every
/// object here is immortal, and holds no array* is the whole soundness
/// argument, as it is for a description. A constant array of the query holds
/// the row's address, and the recipe holds this, so the arena lives as long as
/// every core's array that points into it
/// ([`crate::array::ConstantArrays`] drops its arrays before its recipes).
///
/// **What it spends:** one instance and one string per listed class per
/// distinct query, for the unit's lifetime, shared by every core.
pub struct ImmortalRow {
    row: Value,
    // Declared last, so it is dropped after the value that points into it.
    arena: ImmortalArena,
}

impl ImmortalRow {
    /// The row `row`, which `arena` holds with everything it points to.
    ///
    /// # Safety
    ///
    /// `row` must be an object [`ImmortalArena::object`] wrote into `arena`,
    /// whose class outlives the arena.
    #[expect(
        unsafe_code,
        reason = "the caller vouches that the row lives in the arena it hands over"
    )]
    #[must_use]
    pub const unsafe fn new(arena: ImmortalArena, row: Value) -> Self {
        Self { row, arena }
    }

    /// The row, which costs nothing to retain or release.
    #[must_use]
    pub const fn value(&self) -> Value {
        self.row
    }

    /// How many bytes the row and its name take.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.arena.bytes()
    }
}

impl fmt::Debug for ImmortalRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImmortalRow")
            .field("bytes", &self.arena.bytes())
            .finish()
    }
}

#[expect(
    unsafe_code,
    reason = "an immortal row is written once, before it is shared, and no word of it \
              is written again; `crate::object`'s § *An immortal instance is on no list \
              at all* is the argument"
)]
// SAFETY: every word of the row and its name was written before the value was
// wrapped, a retain or release of an immortal compares and writes nothing, and
// the arena frees its blocks only when the last owner drops it.
unsafe impl Send for ImmortalRow {}

#[expect(
    unsafe_code,
    reason = "shared reads of a row no thread writes, on `Send`'s argument above"
)]
// SAFETY: as `Send` above. `&ImmortalRow` exposes reads only.
unsafe impl Sync for ImmortalRow {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes of the object at `value`, `slots` slots long.
    #[expect(
        unsafe_code,
        reason = "the value is an arena object with exactly `slots` slots"
    )]
    fn object_bytes(value: Value, slots: usize) -> Vec<u8> {
        let ptr = value.obj_ptr().expect("an object").cast::<u8>();
        unsafe { std::slice::from_raw_parts(ptr, field_offset(slots)) }.to_vec()
    }

    /// The `unsafe impl`s of this module and of [`crate::ClassTable`] hide
    /// from the compiler what each field is. This names every field, so a new
    /// one does not compile here until its line says what it is: something
    /// that crosses threads on its own, a [`Value`] that an arena made, or the
    /// arena.
    #[test]
    fn every_field_of_a_description_crosses_threads() {
        const fn crosses<T: Send + Sync>(_: &T) {}
        const fn immortal(_: &Value) {}
        const fn owner(_: &ImmortalArena) {}

        let _: fn(&Descriptions) = |all| {
            let Descriptions {
                stamp,
                classes,
                enums,
                arena,
            } = all;
            crosses(stamp);
            crosses(classes);
            for EnumRows { info, cases } in enums {
                immortal(info);
                for (name, value) in cases {
                    immortal(name);
                    immortal(value);
                }
            }
            owner(arena);
        };
        let _: fn(&ClassDescription) = |class| {
            let ClassDescription {
                stamp,
                key,
                rows,
                arena,
            } = class;
            crosses(stamp);
            crosses(key);
            owner(arena);
            let ClassRows {
                info,
                properties,
                methods,
                constants,
                attributes,
            } = rows;
            immortal(info);
            properties.iter().chain(constants).for_each(immortal);
            for MethodRows { info, parameters } in methods {
                immortal(info);
                parameters.iter().for_each(immortal);
            }
            for AttributeRows { info, fields } in attributes {
                immortal(info);
                for (name, value) in fields {
                    immortal(name);
                    crosses(value);
                }
            }
        };
        let _: fn(&ImmortalRow) = |found| {
            let ImmortalRow { row, arena } = found;
            immortal(row);
            owner(arena);
        };
        let _: fn(&ImmortalArena) = |arena| {
            let ImmortalArena {
                chunks,
                used,
                bytes,
            } = arena;
            // A chunk is plain memory, written only through `&mut` and freed
            // by the arena's drop, on whichever thread that is.
            let _: &Vec<(NonNull<u8>, Layout)> = chunks;
            crosses(used);
            crosses(bytes);
        };
    }

    #[test]
    fn an_arena_object_is_the_immortal_bytes_with_its_class_and_slots() {
        let mut arena = ImmortalArena::new();
        let name = arena.string("name");
        let slots = [name, Value::int(7), Value::bool(true), Value::null()];
        #[expect(
            unsafe_code,
            reason = "the class word is only compared here, never read as a class"
        )]
        let object = unsafe { arena.object(std::ptr::null(), &slots) };
        let mut expected =
            crate::immortal_object_bytes(&[Tag::Str, Tag::Int, Tag::Bool, Tag::Null]);
        for (index, slot) in slots.iter().enumerate() {
            #[expect(
                unsafe_code,
                reason = "a `Value` is plain bytes, and the slice is one whole `Value`"
            )]
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    std::ptr::from_ref(slot).cast::<u8>(),
                    std::mem::size_of::<Value>(),
                )
            };
            expected[field_offset(index)..field_offset(index + 1)].copy_from_slice(bytes);
        }
        assert_eq!(object_bytes(object, slots.len()), expected);
    }

    #[test]
    fn thousands_of_values_take_one_allocation_per_chunk() {
        let mut arena = ImmortalArena::new();
        let mut last = Vec::new();
        for index in 0..4_000_u64 {
            let text = arena.string("a method name");
            #[expect(unsafe_code, reason = "the class word is never read as a class here")]
            let row = unsafe { arena.object(std::ptr::null(), &[text, Value::uint(index)]) };
            last = object_bytes(row, 2);
        }
        assert!(!last.is_empty());
        // Each pair takes under 256 bytes, so 8,000 values fit in 16 chunks of
        // 64 KiB.
        assert!(arena.chunks() <= 16, "{} chunks", arena.chunks());
        assert!(arena.bytes() <= arena.chunks() * CHUNK);
    }
}
