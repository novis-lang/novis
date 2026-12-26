//! `rule:errors/a-record-names-where-it-was-produced`'s carrier: the bytes a
//! producer's own call site was compiled with, and the [`Source`] they decode
//! back to.
//!
//! A record says where it was produced, and the compiler is the only thing that
//! knows. `nvs_ir::lower::Lowering::source` derives that datum once, an
//! `nvs_ir::ir::InstKind::SourceConst` carries it, `nvs-codegen` bakes
//! [`encode`]'s bytes into the unit's own data section, and the producer is
//! handed their address as one more operand of the fixed
//! `rule:errors/propagation` signature. [`decode`] is what it reads back.
//!
//! **The format lives here because it is one agreement with two ends that
//! cannot see each other** — `nvs-codegen` writes it and `nvs-stdlib` reads it,
//! and this crate is below both. A second spelling of it is exactly the failure
//! the rule exists to rule out.
//!
//! **What it spends:** one read-only object per producer call site in the
//! artifact, and nothing on the heap until a record is actually built. A file
//! name repeats across the producers in a unit, which is bytes in a data
//! section and no run-time cost at all. A path that produces no record pays for
//! none of it, which is where `rule:errors/propagation` already puts this cost.

use std::ptr;
use std::slice;

use nvs_render::Source;

use crate::Value;

/// The bytes ahead of the two strings: the line word, a little-endian `u64`,
/// then the file's length and the member's, each a little-endian `u32`, with
/// the file's bytes and then the member's laid out immediately after. The line
/// is the word's low 31 bits, and its high half is always zero.
///
/// The line word is eight bytes so that a loader can write it with one 8-byte
/// relocation ([`take_line`]).
///
/// Little-endian rather than the host's order because the unit that carries a
/// blob and the runtime that reads it are two builds, and one fixed order means
/// they cannot disagree about which. The swap, where a machine needs one, is
/// paid at a producer's call and nowhere else.
const HEADER: usize = 16;

/// Where the line word starts in a blob, for the relocation [`take_line`]
/// leaves to the loader.
pub const LINE_AT: u32 = 0;

/// `u32::MAX` in the member's length slot is **no member** — a producer at file
/// scope. That is not the same fact as a member whose name is empty, and the
/// envelope omits an absent field rather than rendering it, so the two cannot
/// share a spelling.
const NO_MEMBER: u32 = u32::MAX;

/// Bit 31 of the line word: a restricted-act list follows the member's bytes.
/// No source file has 2^31 lines, so the bit is never part of a line.
const RESTRICTED: u32 = 1 << 31;

/// What a `Core\Reflect\ClassInfo` member does to a member, as a call site's
/// restricted-act list names it
/// (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Act {
    /// `call`, on a method.
    Call = 0,
    /// `get` or `set`, on a property.
    Property = 1,
    /// `constant`, on a class constant.
    Constant = 2,
    /// `construct`, on the class; its member is empty.
    Construct = 3,
}

/// The restricted-act list one call site carries: each act on `class::member`
/// that a `[[restrict]]` entry does not allow at that site, and the message
/// its refusal throws. `nvs_types::restrict` computes it, and
/// [`encode_site`] appends it to the site's blob.
///
/// The layout is a little-endian `u32` count, then per act its [`Act`] byte
/// and three `u32` lengths, and the class's, the member's and the message's
/// bytes.
///
/// # Panics
///
/// Panics on a list or a string past `u32::MAX`, which no program declares.
#[must_use]
pub fn encode_restricted(acts: &[(Act, &str, &str, &str)]) -> Vec<u8> {
    let count = u32::try_from(acts.len()).expect("far fewer than u32::MAX restricted members");
    let mut out = count.to_le_bytes().to_vec();
    for (act, class, member, message) in acts {
        out.push(*act as u8);
        for text in [class, member, message] {
            out.extend_from_slice(&length(text.as_bytes()).to_le_bytes());
        }
        for text in [class, member, message] {
            out.extend_from_slice(text.as_bytes());
        }
    }
    out
}

/// The blob for a call site of a `Core\Reflect\ClassInfo` acting member:
/// [`encode`]'s bytes, with the [`encode_restricted`] list behind them when
/// the site has one. A site with no source (a callable reference's thunk) is
/// encoded with an empty file and no member, which reads as outside every
/// class.
#[must_use]
pub fn encode_site(source: Option<&Source>, restricted: Option<&[u8]>) -> Vec<u8> {
    let empty = Source {
        file: String::new(),
        line: 0,
        member: None,
    };
    let mut out = encode(source.unwrap_or(&empty));
    if let Some(restricted) = restricted {
        let line = u32::from_le_bytes([out[0], out[1], out[2], out[3]]) | RESTRICTED;
        out[..4].copy_from_slice(&line.to_le_bytes());
        out.extend_from_slice(restricted);
    }
    out
}

/// The blob `nvs-codegen` bakes for one producer call site.
///
/// # Panics
///
/// Panics on a file name or member label past `u32::MAX` bytes, which is far
/// more than a source file this compiler read can hold.
#[must_use]
pub fn encode(source: &Source) -> Vec<u8> {
    encode_parts(&source.file, source.line, source.member.as_deref())
}

/// [`encode`]'s blob from a source's three parts, for a caller that keeps
/// them apart, such as `nvs_ir::ir::Site`.
///
/// # Panics
///
/// As [`encode`].
#[must_use]
pub fn encode_parts(file: &str, line: u32, member: Option<&str>) -> Vec<u8> {
    let file = file.as_bytes();
    let member = member.map(str::as_bytes);
    let mut out = Vec::with_capacity(HEADER + file.len() + member.map_or(0, <[u8]>::len));
    out.extend_from_slice(&u64::from(line).to_le_bytes());
    out.extend_from_slice(&length(file).to_le_bytes());
    out.extend_from_slice(&member.map_or(NO_MEMBER, length).to_le_bytes());
    out.extend_from_slice(file);
    if let Some(member) = member {
        out.extend_from_slice(member);
    }
    out
}

/// Zeroes the line word of `blob` and returns what a loader adds to `base` to
/// write it again: the line minus `base`, with the word's flag bit kept.
///
/// Code placed per source file keeps every line out of its bytes. The blob's
/// line word is then an 8-byte relocation at [`LINE_AT`], against the
/// function's base line, with this addend. A line added above the function
/// moves only the base line, so the blob's bytes and its relocation stay the
/// same.
///
/// # Panics
///
/// Panics on a blob shorter than its line word, which [`encode`] never writes.
#[must_use]
pub fn take_line(blob: &mut [u8], base: u32) -> i64 {
    let word = blob.get_mut(..8).expect("a blob starts with its line word");
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(word);
    word.fill(0);
    let line = i64::try_from(u64::from_le_bytes(bytes)).unwrap_or(i64::MAX);
    line - i64::from(base)
}

/// One string's length as the header holds it.
fn length(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).expect("a name far longer than a source file can hold")
}

/// The [`Source`] `blob` carries, or `None` for the zero word — the producer
/// that was handed no call site, whose field the envelope omits.
///
/// # Safety
///
/// `blob` is null or an address [`encode`]'s bytes were baked at, readable for
/// the whole blob's length. A unit's data section is exactly that and outlives
/// every request served from it, which is why nothing here copies less than the
/// strings it returns.
#[must_use]
#[expect(
    unsafe_code,
    reason = "the blob's liveness is the caller's obligation to state — it is a compiled unit's own data section"
)]
pub unsafe fn decode(blob: *const u8) -> Option<Source> {
    // SAFETY: forwarding the caller's own contract, which is `parts`' whole one.
    let (line, file, member) = unsafe { parts(blob) }?;
    Some(Source {
        file: String::from_utf8_lossy(file).into_owned(),
        line,
        member: member.map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
    })
}

/// A blob read in place: the line, the file's bytes, and the member's bytes or
/// `None` for a producer at file scope.
type Parts<'a> = (u32, &'a [u8], Option<&'a [u8]>);

/// The line, the file's bytes and the member's bytes `blob` carries, borrowed
/// in place, or `None` for the zero word.
///
/// # Safety
///
/// [`decode`]'s, and the caller picks `'a` no longer than the blob lives.
#[expect(
    unsafe_code,
    reason = "the blob's liveness is the caller's obligation to state — it is a compiled unit's own data section"
)]
unsafe fn parts<'a>(blob: *const u8) -> Option<Parts<'a>> {
    if blob.is_null() {
        return None;
    }
    // SAFETY: the caller's contract is that `blob` addresses `encode`'s bytes,
    // whose header is the first `HEADER` of them. `read_unaligned` because
    // nothing asked the data section for an alignment the header's `u32`s would
    // want, and a byte array has none to violate.
    let header: [u8; HEADER] = unsafe { ptr::read_unaligned(blob.cast::<[u8; HEADER]>()) };
    let line = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) & !RESTRICTED;
    let file_len = usize::try_from(u32::from_le_bytes([
        header[8], header[9], header[10], header[11],
    ]))
    .ok()?;
    let member_len = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    // SAFETY: the same contract — the file's bytes follow the header, and its
    // length is what the header just said.
    let file = unsafe { slice::from_raw_parts(blob.add(HEADER), file_len) };
    let member = if member_len == NO_MEMBER {
        None
    } else {
        let len = usize::try_from(member_len).ok()?;
        // SAFETY: and the member's bytes follow the file's, by the same
        // contract and the same header.
        Some(unsafe { slice::from_raw_parts(blob.add(HEADER + file_len), len) })
    };
    Some((line, file, member))
}

/// The [`Source`] a producer's argument 0 carries, or `None` where that slot
/// holds the zero word — the producer the compiler had no call site for, whose
/// field the envelope omits rather than rendering empty.
///
/// The one reader a `Core` member wants: `nvs_stdlib::registry`'s
/// `SOURCE_MEMBERS` is what puts the operand there, and this is what turns it
/// back into the datum, so no producer spells the two steps for itself.
///
/// # Safety
///
/// `operand` is a slot a `nvs_ir::ir::InstKind::SourceConst` materialized —
/// [`encode`]'s bytes in the compiled unit's own data section, which outlives
/// every request served from that unit, or the zero word.
#[must_use]
#[expect(
    unsafe_code,
    reason = "the blob's liveness is the caller's obligation to state, and `decode`'s contract is the whole of it"
)]
pub unsafe fn of_operand(operand: Value) -> Option<Source> {
    // SAFETY: forwarding the caller's own contract, narrowed by the tag check
    // — a slot that is not an engine-owned address answers `None` before any
    // read happens at all.
    unsafe { decode(operand.as_source_const()?) }
}

/// The member label a producer's argument 0 carries, borrowed from the blob:
/// [`of_operand`]'s `member` with no copy of it and none of the file.
///
/// The reader a visibility check wants. `nvs_stdlib::reflect` asks it on every
/// reflective read and call and keeps nothing, so a copy per call would be an
/// allocation on the request path that buys nothing. `None` for the zero word,
/// for a producer at file scope, and for a label that is not UTF-8, which
/// `encode` never writes; each of the three reads as a site outside every class.
///
/// # Safety
///
/// [`of_operand`]'s, and the caller picks `'a` no longer than the compiled unit
/// that baked the blob lives.
#[must_use]
#[expect(
    unsafe_code,
    reason = "the blob's liveness is the caller's obligation to state, and `parts`' contract is the whole of it"
)]
pub unsafe fn member_of_operand<'a>(operand: Value) -> Option<&'a str> {
    // SAFETY: forwarding the caller's own contract, narrowed by the tag check.
    let (_, _, member) = unsafe { parts(operand.as_source_const()?) }?;
    std::str::from_utf8(member?).ok()
}

/// Whether the call site `operand` carries a restricted-act list. A site with
/// none, the zero word included, answers `false` after one read of its header.
///
/// # Safety
///
/// [`of_operand`]'s.
#[must_use]
#[expect(
    unsafe_code,
    reason = "the blob's liveness is the caller's obligation to state, and `parts`' contract is the whole of it"
)]
pub unsafe fn restricts(operand: Value) -> bool {
    let Some(blob) = operand.as_source_const() else {
        return false;
    };
    if blob.is_null() {
        return false;
    }
    // SAFETY: the caller's contract: `blob` addresses `encode`'s bytes, whose
    // first four are the line word.
    let word: [u8; 4] = unsafe { ptr::read_unaligned(blob.cast::<[u8; 4]>()) };
    u32::from_le_bytes(word) & RESTRICTED != 0
}

/// The message the call site `operand` throws for `act` on `class::member`,
/// or `None` when its restricted-act list does not name that act, or it has
/// no list. Cost: one scan of the site's list, which only a program with a
/// `[[restrict]]` table has.
///
/// # Safety
///
/// [`of_operand`]'s, and the caller picks `'a` no longer than the compiled unit
/// that baked the blob lives.
#[must_use]
#[expect(
    unsafe_code,
    reason = "the blob's liveness is the caller's obligation to state, and `parts`' contract is the whole of it"
)]
pub unsafe fn restricted<'a>(
    operand: Value,
    act: Act,
    class: &str,
    member: &str,
) -> Option<&'a str> {
    // SAFETY: forwarding the caller's own contract.
    if !unsafe { restricts(operand) } {
        return None;
    }
    let blob = operand.as_source_const()?;
    // SAFETY: the same contract; `restricts` saw a blob with a list.
    let (_, file, own) = unsafe { parts::<'a>(blob) }?;
    let mut at = HEADER + file.len() + own.map_or(0, <[u8]>::len);
    // SAFETY: `encode_site` wrote the list right behind the member's bytes, and
    // every offset below is one its own lengths give.
    let word = |at: usize| unsafe { ptr::read_unaligned(blob.add(at).cast::<[u8; 4]>()) };
    let count = u32::from_le_bytes(word(at));
    at += 4;
    for _ in 0..count {
        // SAFETY: as above.
        let kind = unsafe { *blob.add(at) };
        let lens = [
            u32::from_le_bytes(word(at + 1)),
            u32::from_le_bytes(word(at + 5)),
            u32::from_le_bytes(word(at + 9)),
        ]
        .map(|len| usize::try_from(len).unwrap_or(usize::MAX));
        at += 13;
        // SAFETY: as above: each string's bytes follow, at the lengths just read.
        let text = |from: usize, len: usize| unsafe { slice::from_raw_parts(blob.add(from), len) };
        let (held_class, held_member) = (text(at, lens[0]), text(at + lens[0], lens[1]));
        let message = text(at + lens[0] + lens[1], lens[2]);
        at += lens[0] + lens[1] + lens[2];
        if kind == act as u8 && held_class == class.as_bytes() && held_member == member.as_bytes() {
            return std::str::from_utf8(message).ok();
        }
    }
    None
}

/// The `Throwable::$location` spelling of a [`Source`]: the file as the program
/// named it and its one-based line, `file:line`.
///
/// The property is a *position*, and the enclosing member is deliberately not
/// repeated in it — the record's envelope carries all three parts beside it,
/// and every frame label the backtrace collects already reads
/// `Class::member() at file:line`. What the rule asks for is one construction
/// rather than one spelling, and this renders the constant the compiler baked
/// at the throw.
#[must_use]
pub fn location(source: &Source) -> String {
    format!("{}:{}", source.file, source.line)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode, member_of_operand, of_operand};

    use nvs_render::Source;

    /// The datum survives the section it was baked into: one construction, two
    /// ends, and the rule's own reason for there being only one.
    #[test]
    fn a_source_round_trips_through_the_bytes_a_unit_bakes() {
        let source = Source {
            file: "app/Http/Handler.nvs".to_owned(),
            line: 118,
            member: Some("Handler::respond".to_owned()),
        };
        let bytes = encode(&source);
        // SAFETY: the blob is this frame's own, and outlives the call.
        #[expect(unsafe_code, reason = "reading back what this test just baked")]
        let back = unsafe { decode(bytes.as_ptr()) };
        assert_eq!(back, Some(source));
    }

    /// A file-scope producer has no member, and that is a different answer from
    /// a member whose name is empty — the two share no spelling.
    #[test]
    fn a_file_scope_producer_decodes_to_no_member_and_an_empty_name_does_not() {
        let scope = Source {
            file: "script.nvs".to_owned(),
            line: 1,
            member: None,
        };
        let empty = Source {
            member: Some(String::new()),
            ..scope.clone()
        };
        let (baked_scope, baked_empty) = (encode(&scope), encode(&empty));
        #[expect(unsafe_code, reason = "reading back what this test just baked")]
        // SAFETY: both blobs are this frame's own, and outlive the calls.
        let (read_scope, read_empty) =
            unsafe { (decode(baked_scope.as_ptr()), decode(baked_empty.as_ptr())) };
        assert_eq!(read_scope, Some(scope));
        assert_eq!(read_empty, Some(empty));
    }

    /// The borrowed reader and the copying one agree on the member, including
    /// the file-scope producer that has none.
    #[test]
    fn the_borrowed_member_is_the_decoded_one() {
        for member in [Some("Handler::respond"), Some(""), None] {
            let source = Source {
                file: "app/Handler.nvs".to_owned(),
                line: 7,
                member: member.map(str::to_owned),
            };
            let bytes = encode(&source);
            #[expect(unsafe_code, reason = "reading back what this test just baked")]
            // SAFETY: the blob is this frame's own, and outlives both calls.
            let (borrowed, decoded) = unsafe {
                let operand = crate::Value::source_const(bytes.as_ptr());
                (member_of_operand(operand), of_operand(operand))
            };
            assert_eq!(borrowed, member);
            assert_eq!(decoded.and_then(|source| source.member).as_deref(), member);
        }
    }

    /// A restricted-act list behind a site's bytes names each act it carries,
    /// and leaves the line and the member as they were.
    #[test]
    fn a_restricted_act_list_round_trips_and_leaves_the_source_alone() {
        use super::{Act, encode_restricted, encode_site, restricted, restricts};
        let source = Source {
            file: "app/Main.nvs".to_owned(),
            line: 12,
            member: Some("Main::run".to_owned()),
        };
        let acts = encode_restricted(&[
            (Act::Call, "App\\Vault", "open", "not here"),
            (Act::Property, "App\\Vault", "open", "nor this"),
        ]);
        let bytes = encode_site(Some(&source), Some(&acts));
        let plain = encode(&source);
        #[expect(unsafe_code, reason = "reading back what this test just baked")]
        // SAFETY: both blobs are this frame's own, and outlive every call.
        unsafe {
            let operand = crate::Value::source_const(bytes.as_ptr());
            let bare = crate::Value::source_const(plain.as_ptr());
            assert_eq!(decode(bytes.as_ptr()), Some(source.clone()));
            assert!(restricts(operand) && !restricts(bare));
            assert_eq!(
                restricted(operand, Act::Call, "App\\Vault", "open"),
                Some("not here")
            );
            assert_eq!(
                restricted(operand, Act::Property, "App\\Vault", "open"),
                Some("nor this")
            );
            assert_eq!(
                restricted(operand, Act::Constant, "App\\Vault", "open"),
                None
            );
            assert_eq!(restricted(operand, Act::Call, "App\\Vault", "close"), None);
            assert_eq!(restricted(bare, Act::Call, "App\\Vault", "open"), None);
        }
    }

    /// The zero word is the producer that was handed no call site at all, and
    /// it decodes to nothing rather than to an empty source.
    #[test]
    fn the_zero_word_decodes_to_nothing() {
        #[expect(unsafe_code, reason = "null is in `decode`'s contract")]
        // SAFETY: null is the one address the contract admits without bytes.
        let read = unsafe { decode(std::ptr::null()) };
        assert_eq!(read, None);
    }
}
